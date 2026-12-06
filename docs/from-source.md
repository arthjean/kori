<!--
SPDX-FileCopyrightText: 2026 Arthur Jean
SPDX-License-Identifier: GPL-3.0-or-later
-->

# Building and running from source

What the packages do for you, done by hand. Everything here lands in your own
`~/.local` and your own `systemd --user` instance, so none of it needs root
except the udev rule, which is the one thing that grants a user access to
kernel files.

## Verified environment

| Item | Value |
|---|---|
| Distribution | Fedora 44 |
| Kernel | `7.1.6-201.fc44.x86_64` |
| Build toolchain | Rust 1.97.1, 2024 edition (`rust-toolchain.toml`) |
| Minimum supported Rust | 1.90, verified by compilation |
| Kraken | `1e71:300e` NZXT Kraken Base, `bcdDevice` 0200 |
| RGB | `1e71:2021` NZXT RGB Controller, `bcdDevice` 0105 |
| Thermal driver | `kraken2023` on HID interface 1 |

The driver exposes liquid temperature, two RPM/PWM channels and 40 curve points
per channel. The Kraken also exposes a class `0xff` interface 0 with no kernel
driver: that is the LCD framebuffer transport, validated on firmware `2.0.0`. An
RGB or LCD capability stays blocked until its protocol is validated on the real
hardware, firmware by firmware.

## Build

```bash
cargo build --release

# Record the real capabilities of the machine (read only, no socket).
./target/release/korid --capabilities > docs/capability-record.json

# Start the service, then the interface.
./target/release/korid &
./target/release/kori

# Or drive the same service from a shell or an agent, JSON on stdout.
./target/release/korictl status
```

The build produces three binaries: `korid`, the daemon that owns the hardware;
`kori`, the window; and `korictl`, the command-line client. `korictl` prints one
JSON document per command and exits with a code that says how it went (0
success, 1 refused by the daemon, 2 usage or payload, 3 no daemon, 4 protocol
mismatch, 5 connection lost or timed out). Only commands that start with `set`
or `profile` write. It checks nothing a payload says: the daemon revalidates
every value against its safety floors, exactly as it does for the window.

### Who changed what

Every connection may name itself in its handshake: the window says `kori`,
`korictl` says `korictl` unless `--client NAME` or `KORI_CLIENT` gives another
name. `status` lists every open connection under its number, its name and its
process ID, and every write the daemon records carries a `by` field naming the
connection that made it, or `{"origin":"daemon"}` for what a start restored.

The name is a label the client declares for itself, nothing more. The daemon
checks its shape (1 to 32 characters from `a-z`, `0-9`, `.`, `_` and `-`) and
never its truth, so two clients can give the same name and a script can call
itself `kori`. The process ID and the user come from the kernel (`SO_PEERCRED`
on the socket), and the user is checked on every connection; that check and the
safety floors the daemon applies to every value are what protect the hardware,
not the name.

The window follows what other clients write. Every write it sends expects the
revision its editor was built from, so a change an agent made in between is
refused with `conflict` instead of being written over; the window then shows
the committed state and names who changed it under the control, "Changed by
korictl", or "Changed by another client" for a connection that gave no name,
until the operator edits that control again.

### What the daemon remembers, and how to follow it

`korictl events [--after SEQ] [--limit N]` reads the event log. Every event
carries a `seq` that starts at 1 when the daemon starts and grows by one, so a
reader passes the last `seq` it saw as `--after` and gets what came next;
`missed` counts the events the 512-slot ring dropped before they were asked
for. The log records state changes, not steady states: a write, a refusal, a
device or collector that changed, a panel stream that stopped or started again.
The frames a healthy stream sends are counted in `status.display` instead
(`frames_sent`, `failed_transfers`, `last_frame_at_unix_ms`). A connection that
only reads, and is refused nothing, leaves no event.

`korictl history [--metric M]... [--window DURATION] [--step DURATION]
[--points]` answers "what happened over the last hour" in one call: per metric
a `min`, `avg`, `max`, `last` and sample count, and with `--points` the series
itself, oldest first. The daemon keeps two tiers in memory, 900 one-second
slots and 1,440 one-minute slots, for ten metrics (`cpu_load`,
`cpu_temperature`, `gpu_load`, `gpu_temperature`, `memory_used`,
`liquid_temperature`, `pump_speed`, `fan_speed`, `pump_duty`, `fan_duty`). A
step under a minute reads the first and covers at most 15 minutes; a step in
whole minutes reads the second and covers at most 24 hours. **The history never
reaches the disk and restarts empty with the daemon.** A longer record is the
client's to keep: `korictl watch --topic telemetry >> telemetry.ndjson`. The
window keeps none either: its temperature chart asks this history for fifteen
minutes in five-second points, so it is full the moment the window opens.

`korictl watch [--topic T]... [--interval DURATION] [--count N] [--for
DURATION]` subscribes and prints one push per line, flushed as it arrives:
`telemetry` every interval, `status` once and then whenever it changes,
`event` as each is recorded, a `heartbeat` after ten quiet seconds. It exits 0
at its count or duration, or when its reader closes the pipe, and 5 after
printing `closing` when the daemon stops. Without `--count` or `--for` it runs
until stopped, like `tail -f`; an agent with a command timeout should pass one.

Each write domain carries a `revision` in `status` (cooling, each lighting
channel, the panel) with the `changed_by` of the last write. `korictl set ...
--if-revision N` refuses with `conflict` instead of overwriting when anything
wrote since revision N, and writes nothing. Revisions restart at 1 with the
daemon, which `status.started_at_unix_ms` makes visible.

While developing, `scripts/dev.sh` does the last two lines for you from the
working tree (`--release` for an optimized build). It builds all three binaries,
stops the `korid` user service if it is running, because only one daemon can
hold the device locks, starts the daemon from source with its output prefixed
`[korid]`, waits for it to report its socket, then opens the window. Closing
the window or pressing Ctrl+C stops the daemon through its orderly shutdown and
starts the user service again.

## Hardware access

No binary ever runs as root, so writing needs the kernel files to be
reachable as your own user. `packaging/udev/70-kori.rules` grants exactly that,
on the two allowlisted devices and nothing else:

```bash
sudo groupadd --system kori
sudo usermod --append --groups kori "$USER"
sudo install -m 0644 packaging/udev/70-kori.rules /etc/udev/rules.d/
sudo udevadm control --reload
sudo udevadm trigger --action=change --subsystem-match=hwmon
```

Log out and back in, because group membership is read when the session starts.
Then restart the daemon: capabilities are resolved when it opens the device, so
a daemon that started before the rule keeps reporting read only.

The two `hidraw` nodes, the Kraken's `usbfs` node and the `hwmon` attributes all
go to the `kori` group, so the group is what every write permission hangs on.
The nodes once also carried `uaccess`, a session ACL for whoever sat at the
machine; it is gone because it let any of their processes write past the
daemon, and because a node carrying that ACL ignores the group's mode bits
(`packaging/udev/70-kori.rules` says how). Only the four PWM
attributes and the eighty curve points change ownership. Every reading attribute
is world-readable already and is left untouched.

Without the rule, the `hwmon` attributes stay read only and the application says
so explicitly instead of failing silently. The daemon refuses to start as root.

## Run it as a user service

```bash
install -Dm0755 target/release/korid ~/.local/bin/korid
install -Dm0644 packaging/systemd/korid-session.service ~/.config/systemd/user/korid.service
systemctl --user daemon-reload
systemctl --user enable --now korid.service
```

This is the session unit. A package installs `packaging/systemd/korid.service`
instead, the machine's service; while that one answers, a daemon run from here
declines to start, so stop it first with `sudo systemctl stop korid`.

`systemctl --user status korid` reports the socket it bound and how many
attributes it found writable on each device. Reinstall the binary and run
`systemctl --user restart korid` after a rebuild, because capabilities are
resolved when the daemon opens the devices.

The unit is wanted by `graphical-session.target`, not `default.target`, so it
starts with your session rather than with the machine. If you enabled an earlier version of the unit, run
`systemctl --user disable korid.service` once before enabling it again, so the
stale `default.target` link goes away.

## Desktop entry and icon

To start the client from the desktop rather than from a shell, install its
entry, its icon and its AppStream component beside the binary.

```bash
install -Dm0755 target/release/kori ~/.local/bin/kori
install -Dm0644 packaging/desktop/kori.desktop ~/.local/share/applications/kori.desktop
install -Dm0644 packaging/icons/kori.svg ~/.local/share/icons/hicolor/scalable/apps/kori.svg
install -Dm0644 packaging/desktop/io.github.arthjean.kori.metainfo.xml \
  ~/.local/share/metainfo/io.github.arthjean.kori.metainfo.xml
update-desktop-database ~/.local/share/applications
gtk-update-icon-cache --force --ignore-theme-index ~/.local/share/icons/hicolor
```

The last two commands refresh caches that some desktops read instead of the
directory. Neither is required to exist: if the command is missing, the entry
still appears on the next login.

The icon ships as one SVG under `hicolor/scalable` rather than as a set of PNGs,
which is what every current desktop reads first and what keeps the mark sharp at
whatever size the shell asks for. `StartupWMClass=kori` in the entry is the same
string as the window's own `app_id`; that match is what makes the desktop draw
this icon for the running window instead of a generic one, and
`cargo test --workspace` asserts the two never drift apart.

## Environment variables

| Variable | Role |
|---|---|
| `KORI_SOCKET` | Unix socket path, read by `korid`, `kori` and `korictl` |
| `KORI_CLIENT` | Name `korictl` gives itself in the handshake (default `korictl`; `--client` overrides it) |
| `KORI_CONFIG_DIR` | Configuration directory |
| `KORI_RUNTIME_DIR` | Lock and socket directory |
| `KORI_SYSFS_ROOT` | sysfs root, for tests against a fake tree |
| `KORI_PROC_ROOT` | `/proc` root, for the same tests |
| `KORI_STARTUP_TRACE` | Prints the delay to the first frame |
| `KORI_EXIT_AFTER_FIRST_FRAME` | Exits after the first frame, to measure startup |

## Workspace

```text
crates/
├── app             GPUI, screens, native controls and the client data feed
├── cli             korictl, the JSON command-line client
├── daemon          device ownership, sampling, writes and Unix IPC
├── core            capabilities, telemetry, profiles, IPC protocol and diagnostics
├── hardware-linux  sysfs, hwmon, system sensors and the single write path
└── lcd-renderer    one DisplayPreset to one exact framebuffer, or to frames
```

The `lcd-renderer` crate turns one `DisplayPreset` into the exact framebuffer,
and into the frames an animated picture plays. It has two callers by design: the
client renders a preset to preview it, the daemon renders the same preset to
send it.

The thermal path goes entirely through the `kraken2023` driver: no kernel driver
is detached and no USB endpoint is opened for the thermal side. Telemetry only
reads, and three independent collectors (Kraken, CPU/memory, GPU) sample in
parallel so that one failing sensor does not stop the others. GPU metrics go
through NVML, loaded dynamically: without an NVIDIA driver, the GPU is simply
unavailable.

The daemon stays independent from the window in order to serialize commands,
detect concurrent writers and restore a compatible profile after reconnection or
resume from sleep.

[`AGENTS.md`](../AGENTS.md) holds the boundaries a change has to respect,
device by device and write path by write path.

## Validation

```bash
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Stop `korid` before `cargo test --workspace`: the fixtures mirror the machine
down to the `hidraw` numbers, so a running daemon is correctly detected as a
competing writer and the ownership assertions fail. That is the conflict
detector working, not a broken test.

CI runs those four on every push, plus `cargo deny check` for a license the
graph cannot absorb, `reuse lint` for a file with no copyright, and
`desktop-file-validate` with `appstreamcli validate` for the metadata a software
centre reads.

## Measured footprint

Every budget is measured by one command, which prints one JSON document and
exits non-zero when a measured budget is exceeded:

```bash
cargo build --release
scripts/budgets.sh
```

It needs `korid` running as your user and reads only `/proc`. It launches the
window five times to time the first presented frame (`KORI_STARTUP_TRACE`,
`KORI_EXIT_AFTER_FIRST_FRAME`), then once more to sample it at rest for 60
seconds, and runs `korictl telemetry` a hundred times. The only requests it
sends are `status` and `telemetry`. Without a display every window
measurement is reported `skipped` with its reason; the daemon's wakeup budget is
skipped the same way when a panel stream or another client was active during
its window, because the budget is for a daemon with neither. CI runs the
`korictl` part on every push (`--only korictl`, against a daemon on an empty
sysfs tree).

| Budget | Limit |
|---|---|
| `korid` `RssAnon` | ≤ 32 MiB |
| `korid` wakeups, no client and no panel stream | ≤ 6 per second |
| `kori` cold start, median over 5 launches | ≤ 700 ms |
| `kori` `RssAnon` | ≤ 110 MiB |
| `kori` total `VmRSS` | ≤ 320 MiB, a non-regression ceiling |
| `kori` CPU at rest | ≤ 1.5% of one core |
| `korictl` on disk | ≤ 3 MiB |
| `korictl telemetry`, 95th percentile of 100 runs | ≤ 50 ms |

Latest output, recorded on 2026-12-05 on Fedora 45 against the 0.2.0 release
binaries, on the owned hardware: `1e71:300e` (USB release `0200`) and
`1e71:2021` (USB release `0105`), whose panel and lighting write gates the
daemon opened, so both answered the validated firmware `2.0.0` and `1.5.0`. The
panel was streaming and no other client was connected, so the daemon's wakeup
budget is skipped, as the script states; it was last measured at 4.00 per
second on an empty sysfs tree. The load average was 0.29 when the run started.

`kori` CPU at rest is over its budget: 1.60% of one core, after 1.57% on the
run before it. The window redraws about 1.2 times a second at rest, but GPUI
0.2.2 asks the compositor for a new frame callback and commits the surface on
every callback, dirty or not (`src/window.rs`, `on_request_frame`;
`src/platform/linux/wayland/window.rs`, `frame` and `completed_frame`), and
GNOME's compositor answers an empty commit at once: `WAYLAND_DEBUG` counted
about 835 commits a second against 36 buffers attached in 30 seconds. The same
measurement of the window as it was on 2026-11-18, when it read 1.43%, now
reads 1.60% and 1.62% beside this release's 1.55% and 1.58%, so the rise came
with the system, not with the code. 0.2.2 is the latest published GPUI; the
fix is to stop re-arming the callback while nothing is invalidated.

```json
{
  "command": "scripts/budgets.sh",
  "measured_at": "2026-12-05T16:47:11Z",
  "kernel": "7.3.6-300.fc45.x86_64",
  "window_s": 60,
  "conditions": {
    "korid_exe": "~/.cargo-target/kori/release/korid",
    "other_clients": 0,
    "panel_streaming": true
  },
  "measurements": [
    {
      "name": "korid_rss_anon",
      "value": 22.7,
      "unit": "MiB",
      "budget": 32,
      "pass": true
    },
    {
      "name": "korid_cpu",
      "value": 0.05,
      "unit": "percent_of_one_core",
      "budget": null,
      "pass": null
    },
    {
      "name": "korid_wakeups",
      "value": 16.58,
      "unit": "per_second",
      "budget": 6,
      "pass": null,
      "skipped": "a panel stream was active; the budget applies with none"
    },
    {
      "name": "kori_cold_start_median",
      "value": 193.5,
      "unit": "ms",
      "budget": 700,
      "pass": true
    },
    {
      "name": "kori_rss_anon",
      "value": 64.0,
      "unit": "MiB",
      "budget": 110,
      "pass": true
    },
    {
      "name": "kori_vm_rss",
      "value": 253.5,
      "unit": "MiB",
      "budget": 320,
      "pass": true
    },
    {
      "name": "kori_cpu",
      "value": 1.60,
      "unit": "percent_of_one_core",
      "budget": 1.5,
      "pass": false
    },
    {
      "name": "korictl_size",
      "value": 2.57,
      "unit": "MiB",
      "budget": 3,
      "pass": true
    },
    {
      "name": "korictl_telemetry_p95",
      "value": 1.4,
      "unit": "ms",
      "budget": 50,
      "pass": true
    }
  ],
  "pass": false
}
```

**`kori_cpu` sits close to its budget.** This run measured 1.43% of one core on
the host GNOME session. Earlier 60-second samples of the window at rest on
Monitoring gave 1.23%, 1.30%, 1.58%, 1.35%, 1.48% and 1.43%, so a run can fail
on it. The budget the script enforces is 1.5%; the 1.0% target on Monitoring in
`tasks/prd-agent-first-control.md` is not met on the host session. The same
window measured 0.373% over 300 seconds in a nested GNOME Shell (below), which
says the cost depends on the session the window draws for, not on what the
window draws.

Total `VmRSS` is dominated by the graphics driver and shader compiler mappings
linked in by GPUI, shared with the other GPU clients on the machine. It is a
non-regression ceiling, not an optimization target. The metric the project
steers by is `RssAnon`.

## Operator validation

Recorded on 2026-11-18 on the owned hardware for
`tasks/prd-agent-first-control.md` EP-006, against `korid`, `kori` and `korictl`
built from the working tree that fixes US-021, the Settings shortcut and the
chart legend (below). Every window session ran nested inside the host GNOME
session and connected to the real daemon through `KORI_SOCKET`, so the host
desktop was never driven: GNOME Shell 51.1 headless with a virtual monitor for
Wayland, openbox on rootful Xwayland (with picom) or on Xvfb for X11. They were
driven and captured with the nested visual-pass harness Paneflow uses; the
captures stay on the development machine.

### A hidden window draws nothing

The window's CPU share is the change in `utime + stime` from `/proc/PID/stat`,
divided by `getconf CLK_TCK` and by the elapsed time, over 300 seconds per
state, release `kori` on Monitoring at 920x640, panel streaming, load average
under 3:

```bash
pid=$(pgrep -n -x kori); a=$(awk '{print $14+$15}' /proc/$pid/stat); sleep 300
b=$(awk '{print $14+$15}' /proc/$pid/stat)
awk -v a=$a -v b=$b -v hz=$(getconf CLK_TCK) 'BEGIN{printf "%.3f%%\n",(b-a)/hz/300*100}'
```

| Session | Compositor | Visible on Monitoring | Minimized | Fully covered |
|---|---|---|---|---|
| Wayland | GNOME Shell 51.1 (Mutter), headless | 0.373% | 0.023% | 0.023% |
| X11 | openbox 3.6.1 and picom on rootful Xwayland | 0.320% | 0.023% | 0.353% |

Minimized was reached with Super+H on Wayland and `xdotool windowminimize` on
X11; covered with `foot --fullscreen` and with a screen-sized `xmessage`, each
checked on a capture. The assumption holds when the minimized and covered values
are at most 0.2% of one core. It holds on Wayland and fails on X11 for a covered
window: X11 gives the window no occlusion signal, so it keeps drawing every
second. US-024 is the follow-up.

### The agent path on the owned Kraken

One `korictl` session named `agent-ep006`, with the window open on Cooling in
the nested GNOME Shell session.

| Step | Observed |
|---|---|
| Firmware, before any write | `1e71:300e` `2.0.0` (report `0x11 0x01`, `bcdDevice` 0200); `1e71:2021` `1.5.0` (`bcdDevice` 0105). Every other USB device was rejected with nothing opened. |
| `korictl watch --for 10m` | Exit 0 after 601 telemetry, 562 status and 6 event pushes. |
| `korictl history --window 15m` | 900 one-second slots, `available_s` 897, ten metrics. |
| `korictl set cooling --if-revision 1 '{"mode":"fixed","pump":153,"fan":102}'` | `confirmed`, four writes, revision 2. The write's `readback` still showed 255 on both channels, the previous status report. |
| `korictl status` | `cooling.committed` equal to the program sent, `changed_by.client` `agent-ep006`; the same seven seconds later, past the five-second settle, with no `duty_diverged` event. `telemetry` reported pump 153 at 2,151 RPM and fan 102 at 872 RPM in fixed mode. |
| The window | Cooling showed "Changed by agent-ep006", the mode "Fixed duty", and once the next report arrived, PWM 153 (60%) and 102 (40%). |
| Restore with `--if-revision 2` | `confirmed`; `committed` equal to the program read before the session; the hardware back on its curve at 255 and 255 (2,994 and 1,775 RPM). |
| `korictl set cooling --if-revision 3 '{"mode":"fixed","pump":40,"fan":102}'` | Exit 1, `{"error":"validation","kind":"duty_out_of_range","channel":"pump","value":40,"min":51,"max":255}`; revision stayed 3; pump duty 255 at 2,994 RPM before and 2,982 RPM after. |
| Lighting and panel | Every lighting channel and the panel stayed at revision 1, set by the daemon: the session wrote cooling only, and restored it before ending. |

### The event log while the panel streams

The log is a ring of 512 events, and the daemon records a display event only
when the stream changes state: the first failure for each reason, and the first
frame that lands after one. A frame that lands after a frame that landed records
nothing, so how long the panel streams does not decide what the ring keeps.

| Run | Frames | Failed transfers | Events recorded while streaming |
|---|---|---|---|
| `ten_minutes_of_streaming_leave_the_startup_in_the_log`, fake tree | 600 | 0 | one `display_applied`, the command that started the stream |
| Owned Kraken, 2026-11-18 from 17:31 CET, 59 minutes | 3,012 | 0 | client connections of the validation windows, then `daemon_stopping`; none per frame |
| Owned Kraken, 2026-11-19 from 21:48 CET | 2,049 | 0 | 35 events in all, `daemon_started` still first, one `display_applied` |
| Owned Kraken, 2026-12-02 from 12:52 CET, 88 minutes | 3,766 | 0 | 36 events in all, `daemon_started` still first, one `display_applied`; none per frame |

The first run on the owned Kraken stopped a minute short of an hour and the
second has no recorded duration, so the third, read with `korictl status` and
`korictl events` against the installed release `korid` at the epic review,
is the one that covers an hour of streaming. Fewer frames than seconds is the
render skip at work: a frame goes out only when its inputs changed.

Whether the panel keeps updating over many hours is not settled here: a freeze
seen in August after hours of streaming still has no known cause, and only a
long run on the hardware can show it. It stays an open observation.

### Interface matrix

Monitoring and Settings, each at 920x640 and 1280x720 logical pixels:

| Session | 100% | 200% |
|---|---|---|
| Wayland, GNOME Shell 51.1 headless, NVIDIA | pass | pass (2880x1800 virtual monitor) |
| X11, openbox | pass (rootful Xwayland, NVIDIA) | pass (Xvfb 2880x1800, `Xft.dpi` 192, lavapipe) |

At 200% on X11 the window is sized in device pixels (1840x1280 and 2560x1440).
Rootful Xwayland cannot host that: it is capped at the host output, 2560x1400.
By keyboard alone, on both sessions: Tab moves through Monitoring, Cooling,
Lighting and Settings and wraps, Shift+Tab goes back, Return opens the focused
screen. Ctrl+1 and Ctrl+, opened Monitoring and Settings in every combination;
Ctrl+2 and Ctrl+3 were pressed on Wayland and are covered by the same test.
`docs/screenshots/monitoring.png` was replaced by a window-only capture at the
1359x969 the AppStream metadata declares, with client-side decorations.

### Findings

1. **A fixed cooling write was always reported `uncertain`**, because
   `apply_fixed` read `pwmN` before `kraken2023` refreshed it from the device's
   next status report. Fixed by US-021: the write is confirmed on its mode and
   the duty is checked once the report has had time to arrive, as a curve
   already was. Re-observed above.
2. **Ctrl+, did nothing.** The binding was spelled `ctrl-comma`, and GPUI names
   the key `,`. Fixed in `crates/app/src/shell.rs`, with a test that types every
   navigation shortcut.
3. **The chart legend split "Peak" from its value** at 1280x720. A no-break space
   does not help, since GPUI 0.2.2 may break before any character that is not a
   word character; each figure is now its own element that does not wrap.
4. **The `status` topic pushed once per panel frame**, because
   `display.frames_sent` changes with every frame. Fixed by US-022: the two
   frame counters are left out of the comparison that decides a status push,
   and a failed transfer or a fault is still pushed. Re-observed below.
5. **`request_rejected` carried no attribution.** Fixed by US-023: it carries
   the same `by` as `program_applied`, so the log names the client whose
   request was refused.
6. **A covered window kept drawing on X11.** Addressed by US-024: a window
   that is not the active one holds its sample repaints and paints the newest
   state every `INACTIVE_REPAINT` (5 s, `crates/app/src/shell.rs`), and
   repaints in full when it is activated again. Re-observed below.
7. For about one status report after another client's cooling write, Cooling
   shows "Saving. The hardware holds its previous program until this clears.",
   although the window saved nothing. Recorded, not changed.
8. At 200% on X11, `xdotool windowsize 920 640` was accepted, which leaves the
   window 460x320 logical pixels, under its 760x520 minimum: the minimum is
   enforced in device pixels there. Recorded, not changed.

### Findings re-observed on the owned Kraken

Recorded on 2026-12-02 for EP-007, against `korid`, `kori` and `korictl`
built in release from the working tree that fixes US-022, US-023 and US-024,
with that `korid` installed as the user service. Firmware read from sysfs
before the daemon restarted: `1e71:300e` `bcdDevice` 0200 (2.0.0) and
`1e71:2021` `bcdDevice` 0105 (1.5.0). The session wrote nothing: the restart
restored the committed curve and preset, and every domain ended at revision 1,
set by the daemon.

| Finding | Observed |
|---|---|
| 4, US-022 | `korictl --client agent-ep007 watch --topic status --for 60s` exited 0 with one status push, the initial one, and six heartbeats, while `display.frames_sent` went from 8 to 62 with no failed transfer. |
| 5, US-023 | `korictl --client agent-ep007 set cooling '{"mode":"fixed","pump":40,"fan":102}'` exited 1 with `duty_out_of_range`. `korictl events` then held a `request_rejected` whose `by` was `{"origin":"client","client":"agent-ep007",...}`. Cooling stayed at revision 1, pump duty 255 at 2,943 RPM before and after. |
| 6, US-024 | Below. |

The window's CPU share, measured as in "A hidden window draws nothing": 300
seconds per state, release `kori` at 920x640 on Monitoring, panel streaming
(249 to 285 frames per window of 300 seconds), the window the only one
connected. X11 is openbox 3.6.1 with picom v13 (`xrender` backend, the `glx`
one refused by the driver) on rootful Xwayland at 1600x1000; covered is an
`xmessage` of 1600x1000 placed above the window and holding the focus, checked
with `_NET_CLIENT_LIST_STACKING` and `_NET_ACTIVE_WINDOW`. Wayland is GNOME
Shell 51.1 headless on its own session bus. Its screenshot interface refuses an
unlisted caller, so that window was not captured; it opens on Monitoring and
received no input.

| Session | State | Before EP-007 (2026-11-18) | After (2026-12-02) | Load average |
|---|---|---|---|---|
| X11 | Visible on Monitoring | 0.320% | 0.297% | 1.61 |
| X11 | Fully covered | 0.353% | 0.120% | 0.16 |
| X11 | Minimized | 0.023% | 0.017% | 0.15 |
| Wayland | Visible on Monitoring | 0.373% | 0.390% | 2.45 |

A covered window on X11 now costs a third of what it did, under the 0.2%
ceiling: it is inactive there, so it paints once per `INACTIVE_REPAINT` instead
of once per sample. It still costs more than a minimized one, which paints
nothing. A visible window on Monitoring moved within the spread of one run:
it repaints for every telemetry sample, and the status push US-022 removed
arrived on the same tick as that sample, so the window lost a frame to decode,
not a repaint.
The gain of US-022 is for subscribers waiting on `--topic status`, which a
streaming panel no longer wakes.

## Decision history

The [initial exploration of the NZXT GitHub organization and the Linux
ecosystem](../nzxt-linux-github-research.md) is kept as history. Its initial
recommendation of a Web Integrations runtime has been replaced by the
hardware-only direction the project took.

[`docs/releasing.md`](./releasing.md) is how a release is cut, verified and
published, and why Flatpak, Snap, arm64 and a signed repository are not part of
it. [`docs/schema-history.md`](./schema-history.md) records why each schema and
protocol version was bumped.
