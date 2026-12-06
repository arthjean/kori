<!--
SPDX-FileCopyrightText: 2026 Arthur Jean
SPDX-License-Identifier: GPL-3.0-or-later
-->

# Changelog

The human-readable history. Two other files carry a version and must agree with
this one at release time: `Cargo.toml` and the AppStream component in
`packaging/desktop/`. `packaging/stage.sh` refuses to build a release when they
disagree, because each file is valid on its own while the set is wrong.

Protocol and schema versions have their own record, with the condition each
deprecated field is still waiting on: [`docs/schema-history.md`](./docs/schema-history.md).

## 0.2.1 - 2026-12-06

### Upgrading

- The packages now run `korid` as the machine's service rather than in your
  session: installing or upgrading leaves it enabled and running as the
  unprivileged `korid` user, with nothing to type. Joining the `kori` group and
  `systemctl --user enable korid.service` are no longer steps; an upgrade stops
  and disables the per-user service an earlier version ran, and carries
  `~/.config/kori/config.toml` over to `/var/lib/kori` once. When more than one
  account holds such a file, none is carried and the service starts on its
  safe defaults.
- A tarball or source install still runs the daemon in your session. Its
  daemon now declines to start while a package's service answers, and exits
  with code 75, which its unit's `RestartPreventExitStatus=75` keeps systemd
  from retrying. The write probes take the same lock and decline the same way:
  stop the service before running one.
- Clients look for the service's socket, `/run/kori/kori.sock`, before their
  session's. A script that names `$XDG_RUNTIME_DIR/kori/kori.sock` no longer
  reaches the service; `korictl` or `KORI_SOCKET` does.

### Fixed

- A package installed from the download page left the window reporting "The
  background service is not running" forever, because no step enabled the
  service and the package's own instructions only printed in a terminal the
  operator never saw.
- Without a daemon, Monitoring and Settings said "No supported NZXT device
  detected." beside a Kraken the kernel had bound. They now say nothing is
  known until the service answers.
- A tarball install no longer writes an icon cache under its prefix. Once the
  install was gone, that cache still named `kori` and hid the packaged icon,
  so the desktop showed none. The window now removes such a cache when it
  starts, only when the cache lists a `kori` icon file that no longer exists,
  and the icon returns at the next login with nothing to type.

### Changed

- The service admits root, its own user and any user with a local session in
  the foreground of a seat, as logind describes it, and asks again on every
  write: a user who switched away keeps reading but cannot write, and an SSH
  login, which has no seat, is refused.
- The window's message for an unreachable service names no command to run.
- `kori-update restart` no longer restarts the machine's service, which the
  package's install script already restarted with `try-restart`: it waits up
  to the same 20 s window for the service to answer with the new version, and
  reports `no_answer` when it does not, since a package has no previous
  version to switch back to. A session daemon is restarted and rolled back as
  before.

### Security

- The udev rule no longer tags the devices `uaccess`. logind's ACL let any
  process of the user at the seat write to the controller past the daemon's
  checks, and it broke the group: a later `chmod` became a change of the ACL
  mask, so the service, in `kori`, was refused `/dev/hidraw14` while `ls -l`
  read `crw-rw----+ root kori` (measured 2026-12-06). The `hidraw` nodes are
  now `GROUP="kori"`, mode `0660`, and the Kraken's usbfs node mode `0664`,
  so `lsusb -v` still reads it. The install script removes any ACL left on
  those nodes and triggers udev again.

## 0.2.0 - 2026-12-05

### Upgrading

- The daemon protocol is version 10. A client and a daemon of different
  versions refuse each other at the handshake, and installing a package does not
  restart the per-user service: run `systemctl --user restart korid.service`
  once, then reopen the window.
- `status.cooling` is now `{committed, revision, changed_by}` instead of the
  committed program itself, and the diagnostics export is schema version 2
  (`seq` on every event, `by` on every write event). A healthy panel stream no
  longer records a `display_applied` per frame; its counters live in
  `status.display`.
- A tarball install takes the new `./install.sh` once. Each version now lives
  in `lib/kori/<version>/` behind the link `lib/kori/current`, which is moved
  last so a failed install leaves the previous version live, and the programs
  in `bin/` become links through it. That single link is what an update renames
  and a rollback renames back.
- The window edits cooling as curves only: the Mode select and the fixed-duty
  slider are gone, since a flat curve is a fixed speed. `korictl set cooling`
  still sets the onboard program or a fixed duty.
- Lighting opens on "All", where an edit copies the shown channel's whole look
  to every channel.

### Added

- `korictl`, a client that prints one JSON document per command and links
  `kori-core` alone, so it validates nothing itself and the daemon refuses
  exactly what it refuses the window. It reads (`status`, `telemetry`,
  `capabilities`, `profiles`, `diagnostics`, `events`, `history`), writes
  (`set cooling|lighting|display`, `profile activate|save|delete`), follows
  (`watch`) and describes itself (`schema`, `describe`, no daemon needed).
  Exit codes 0 to 5 are stable. Shipped in every package.
- Protocol 10: a client name in `hello` and a connection number back; every
  write attributed to its client, with the pid the kernel reports; a
  `revision` per domain and `expect_revision` on writes, refused as `conflict`
  before anything is validated or written; the `events` log, the `history`
  request (15 minutes at one second, 24 hours at one minute, in memory), and
  `subscribe`, which turns a connection into pushes written outside the state
  lock so a slow reader never holds the ticker. The protocol is published as
  JSON Schema in `docs/protocol.schema.json`, and a test fails when it drifts
  from the types.
- `kori-update`, the one binary that may open a network connection, and only
  on an operator action or the opt-in daily check. A release is believed only
  when `SHA256SUMS.minisig` verifies with a key compiled into the binary and
  its trusted comment names the version. Tarball installs download, unpack
  beside the live version and switch with one `rename(2)`; packages go through
  PackageKit `InstallFiles`, which asks for the password. `restart` restarts
  `korid.service` over the session bus and rolls a tarball install back when
  the new daemon does not answer with the new version within 20 s, a window
  set from ten restarts measured on the owned Kraken.
- A sidebar update button that runs `kori-update` as a separate process, so the
  window itself still opens no socket. It shows the signed notes, confirms
  before restarting, and offers a restart when the window and the daemon
  disagree on the version or the protocol.
- The window follows changes made by another client and names who made them,
  and sends its own writes with the revision it last saw, so it no longer
  overwrites an agent's change it never displayed.

### Changed

- The window is redrawn on Paneflow's Classic chrome with a blue palette and
  the bundled Geist typeface, opens at 1280x820, and draws every text line on
  a whole even pixel so baselines no longer round a pixel apart at 100%.
- Monitoring keeps four dials and a Temperatures chart read from the daemon's
  history, so it is full when the window opens; the window keeps no series of
  its own. The load, pump and fan trend charts and the headroom radar are gone.
- The panel sets its values in Noto Sans ExtraBold, a single reading beside an
  open arc, and the paired readings at one shared size divided by a rule. The
  default preset starts on the blue ramp; a saved preset is kept.
- `korid` waits once for each deadline instead of polling every 50 ms, which
  takes it from about 114 wakeups a second to about 4, and skips rendering a
  panel frame whose preset, samples, geometry and brightness all match the
  frame already on the glass.
- An unfocused window repaints for new samples every 5 s.
- The application icon is a white kanji on a blue plate.

### Fixed

- A fixed cooling write is confirmed. `kraken2023` answers `pwmN` from the
  device's periodic status report, so a duty read right after the write is the
  previous one, and every fixed write that changed the duty was called
  uncertain. The write is now judged on its mode, and the duty is compared 5 s
  later within 2 steps; a mismatch records `duty_diverged`.
- A panel stream stopped by a refused transfer starts again on its own, after
  5 s and then doubling up to 60 s, instead of waiting for Apply. Why the panel
  refuses a transfer after hours of streaming is still open.
- `Ctrl+,` opens Settings: GPUI never matched the `ctrl-comma` spelling.
- The frame counters no longer make `status` differ every second, so a
  streaming panel stops pushing `status` once a second.
- The panel preview draws at the frame's own size, so its ring is not
  resampled.

### Security

- `rustls`, `rustls-webpki`, `url`, `libz-sys` and `rustix` are moved past
  RUSTSEC-2026-0418, -0544, -0346 to -0349, -0382, -0592 and -0486.
- Releases carry a minisign signature over `SHA256SUMS` alongside the Sigstore
  attestations.

## 0.1.1 - 2026-08-13

### Fixed

- The application icon. The scalable artwork carried its SPDX header above the
  root element, which pushed `<svg` past the first 256 bytes: the window a
  gdk-pixbuf loader sniffs before it parses. Every lookup of `Icon=kori` failed
  with "couldn't recognize the image file format", so the window ran with no
  icon while the desktop entry, the window's `app_id` and the icon theme cache
  were each correct. The header now sits inside the root element, and
  `crates/app/tests/desktop_entry.rs` holds the offset.

## 0.1.0 - 2026-08-13

First release.

### Added

- Pump and fan control: fixed duties and 40-point curves per channel, written
  through the `kraken2023` driver's `hwmon` attributes, revalidated by the
  daemon against the safety floors before every write.
- Telemetry from three independent collectors sampling in parallel, so one
  failing sensor does not stop the others: liquid temperature and channel speeds
  from the Kraken, CPU and memory from the system, GPU through NVML loaded at
  runtime.
- Lighting control for the RGB controller's channels, gated on a firmware
  revision validated on owned hardware.
- LCD panel presets, rendered by the same crate that feeds the glass, so the
  preview is proven to match the panel rather than asserted to.
- A per-user daemon owning every device write, serializing them, detecting a
  competing writer, and exposing a typed Unix socket.
- A GPUI interface over Wayland and X11, with a desktop entry, a scalable icon
  and an AppStream component.
- Packages for Debian and Fedora families, a tarball with its own installer for
  every other distribution, and an AUR recipe. Every artifact signed through
  Sigstore and installed in a clean container before publication.

### Security

- Neither binary runs as root, and `korid` refuses to start as root.
- Normal operation opens no network socket, enforced by the user unit's
  `RestrictAddressFamilies`.
- Writes reach two allowlisted devices and nothing else. An unproven capability
  is reported as unknown and its control stays disabled with the reason, rather
  than being offered on a guess.
