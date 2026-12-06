# AGENTS.md

Rust workspace driving NZXT cooling hardware on Linux. This process owns real
cooling, so the hardware rules below outrank convenience.

## Hardware boundaries

- Touch only the two allowlisted devices, `1e71:300e` (Kraken Base) and
  `1e71:2021` (RGB Controller). The allowlist is `ALLOWLIST` in
  `crates/core/src/lib.rs`; extending it requires validated capability evidence
  from real hardware, not a datasheet.
- Reach the thermal path through the bound `kraken2023` driver and its `hwmon`
  attributes. Never detach a kernel driver. Reach the RGB controller through the
  `hidraw` node `usbhid` already created, for the same reason.
- The panel is reached over two interfaces of the Kraken and neither is
  detached: display commands go through the `hidraw` node `kraken2023` itself
  publishes (it starts with `HID_CONNECT_HIDRAW` so user space can share that
  interface, and the report identifiers do not overlap), and the framebuffer
  goes through interface 0, which is vendor class with no driver bound.
  `usbfs::Usbfs::claim` refuses any interface a driver holds; do not relax that.
- `crates/hardware-linux/src/control.rs` is the only module that writes to
  cooling hardware, and `crates/daemon/src/cooling.rs` is the only caller that
  serializes those writes. `crates/hardware-linux/src/rgb.rs` and
  `crates/daemon/src/lighting.rs` are the same pair for lighting;
  `crates/hardware-linux/src/lcd.rs` and `crates/daemon/src/display.rs` for the
  panel. Add a write there or nowhere.
- No RGB write leaves the process unless the controller answered its topology
  *and* reports a firmware listed in `rgb::VALIDATED_FIRMWARE`. That list is
  filled only from a `--rgb-write-probe` run on real hardware. An empty list
  means every controller is read-only, which is the correct failure direction.
- The same gate guards the panel through `lcd::VALIDATED_FIRMWARE`, filled only
  from a `--lcd-write-probe` run an operator watched. It currently holds
  **`2.0.0`** alone, measured on 2026-08-11 against the owned `1e71:300e`, so
  every other revision stays read-only. Adding an entry means running that probe
  on that firmware, not editing the list. A Kraken that never answers
  `0x31 0x01` may carry no display at all, and is reported that way rather than
  assumed to have one.
- Both gates are resolved in one module, `crates/hardware-linux/src/gates.rs`,
  and they call `rgb::is_validated_firmware` and `lcd::is_validated_firmware`
  rather than testing the lists again. The predicate that decides a write and
  the predicate a test exercises have to be the same function: two spellings of
  it is how the tests keep passing for a gate the write path stopped asking.
  `probe.rs` records what the machine exposes and decides nothing.
- Never make any binary require root. `korid` refuses to start as
  root (`crates/daemon/src/main.rs`). Missing permission degrades to read-only
  with a stated reason; it never escalates.
- A package runs `korid` as the machine's service (`packaging/systemd/korid.service`),
  as the unprivileged `korid` user whose group `kori` the udev rule hands the
  devices to, and its install script leaves it enabled and running: an
  operator who installs by clicking never sees a printed step. Who may connect
  is decided in `crates/daemon/src/access.rs` alone, from `SO_PEERCRED` and
  logind, and asked again on every write. A tarball or source install runs it
  in the user's session instead (`korid-session.service`), and a session
  daemon declines to start while the service answers.
- Keep the safety floors enforced before the write, not at the UI: `MIN_PUMP_DUTY`
  and the rest of `crates/core/src/profile.rs`. The daemon revalidates every
  client value; the client is not a trusted input.
- Normal operation opens zero network sockets and makes zero network requests.
  `kori-update` is the only binary that opens one, and only on an operator
  action (the update button, or a run from a terminal) or the opt-in daily
  check. `korid` and the window never do: the window keeps its offline HTTP
  client and runs `kori-update` as a separate process.
- Report an unproven capability as `Evidenced::Unknown` with the reason. Never
  fabricate a default to fill a gap, because a fabricated default is
  indistinguishable from a validated capability once it reaches a control.
- On live hardware, record the firmware, stay inside the allowlist, and restore
  the previous safe state before finishing.

## Validation

Every story passes all four, in this order:

```bash
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

- `.github/workflows/ci.yml` runs those four on every push, and three more a
  distribution would reject a package over: `cargo deny check` for a licence in
  the graph a GPL-3.0-or-later work cannot absorb, `reuse lint` for a file with
  no copyright, and `desktop-file-validate` plus `appstreamcli validate` for
  metadata a software centre reads. Its `budgets` job runs
  `scripts/budgets.sh --only korictl` against a daemon on an empty sysfs tree;
  the full script, window included, is a release step (`docs/releasing.md`).
- The toolchain is pinned to 1.97.1 in `rust-toolchain.toml`. The declared MSRV
  is 1.90 in `[workspace.package]`, and CI checks the claim with
  `cargo +1.90 check`. Changing either is a deliberate decision, not a side
  effect.
- `[workspace.lints.clippy]` denies `panic`, `unimplemented` and `dbg_macro`,
  and warns on `unwrap_used`, `expect_used` and `unwrap_in_result`. Tests are
  exempt through `clippy.toml` plus the crate-root line
  `#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]`.
  Carry that line into any new crate root; do not add per-call allows.
- Stop `korid` before `cargo test --workspace` (`sudo systemctl stop korid`
  for a package's service, `systemctl --user stop korid` for a session one).
  The fixtures mirror the
  machine down to the `hidraw` numbers, and `usb::hidraw_node` maps a fixture
  node onto the real `/dev` path, so a running daemon is correctly detected as a
  competing writer and the ownership assertions in `crates/daemon/tests/ipc.rs`
  fail. That is the conflict detector working, not a broken test. Stopping it
  also resets the daemon's uptime, history and event ring, so run the suite
  before starting any observation that has to span that uptime, such as a
  long panel run in an operator validation.
- Tests run against a fake tree, never the machine's real sysfs: use
  `kori_hardware_linux::testing::FakeSysfs` (feature `testing`) and the
  `KORI_SYSFS_ROOT` / `KORI_PROC_ROOT` overrides. `crates/daemon/tests/ipc.rs`
  is the reference: exercise the daemon over a real socket from the client entry
  point rather than reaching into internals.
- `./target/release/korid --capabilities` reads sysfs only: no socket,
  no device node, serials redacted. `--rgb-probe` and `--lcd-probe` add one
  device's own answer, at the cost of two query reports that carry no color, no
  mode, no picture and no parameter. `--probe` asks both and is what re-records
  `docs/capability-record.json`, because both topologies belong in it and a
  record regenerated by a focused probe drops the other device's evidence.
- `--rgb-write-probe` is the only command that sends an unvalidated lighting
  command. It takes the same per-device lock the daemon takes, refuses to start
  without a typed confirmation, and records every byte it sent. Run it only with
  the operator watching the hardware.
- `--lcd-write-probe` is the same for the panel: the only command that puts an
  unvalidated frame on the glass. It also takes the per-device lock.
- A frame is not just bytes on an endpoint. Three rules, all measured on the
  glass and all in `LcdLink::send_frame`:
  - **Wait for the panel's answer to every `0x36` command** before moving on.
    It replies `0x37` with the same second byte, in about 12 ms. Streaming the
    framebuffer without waiting made the panel paint a band of each frame and
    keep the rest of the previous picture, while every transfer still reported
    success. liquidctl brackets these commands in `_write_then_read` for this
    reason.
  - **Send the payload in one bulk transfer.** `usbfs::MAX_BULK_CHUNK` is sized
    so a frame is never split; the reference uses a 2 MiB buffer for this
    generation.
  - **Every frame goes out twice**, not just the first. The panel swaps on the
    transfer after the one that filled it. liquidctl's comment saying the
    doubling is "only required once after initialization" ends in a question
    mark, and its code doubles every static image.

  The first rule was found by photographing the glass on 2026-08-08: a solid
  magenta frame, sent and reported `confirmed`, painted a narrow band while the
  rest of the panel kept the previous picture. `confirmed` was honest about
  what it claims, which is that the `ioctl` returned without error for all
  115 200 bytes. The panel was taking a fraction of them.

## Workspace shape

```text
crates/core            shared vocabulary, touches no hardware
crates/hardware-linux  sysfs, hwmon, USB probing, and the single write path
crates/lcd-renderer    one DisplayPreset to one exact framebuffer, or to the
                       frames an animated picture plays
crates/daemon          ownership, sampling, serialized writes, Unix IPC
crates/app             GPUI window, holds no hardware handle
crates/cli             korictl: JSON on stdout, stable exit codes, links
                       kori-core alone and validates no payload
crates/update          kori-update: checks, verifies and stages a signed
                       release, then restarts onto it; JSON lines on stdout,
                       the only binary with network access
```

Do not create a crate or module before something calls it. `lcd-renderer` has
two callers by design: the client renders a preset to preview it and the daemon
renders the same preset to send it, which is how the preview is proven to match
the glass rather than asserted to. Neither extracts pixels from the other.

## Interface

- Take every color, size and font from `crates/app/src/theme.rs`. Contrast is
  tested against those tokens, so a literal in a component escapes the check.
- A control that cannot act is `ControlState::Disabled { reason }` with operator
  language. Disabled is how the product refuses an unproven write; it is never
  decorative.
- Do not restate in a caption what a control already shows: a "Last sent" line
  under a mode switch that marks Off says Off twice.
- UI work also passes: Wayland and X11, 920x640 and 1280x720, 100% and 200%
  scale, the screen completed by keyboard alone, and a capture committed under
  `docs/screenshots/` showing the screen as the change leaves it. A capture that
  outlives the interface it shows is deleted with it, not kept as history: it
  documents an interface nobody can reach.
- The shell reproduces Paneflow's Classic chrome with its Cursor Dark colors.
  Take every value from Paneflow's source (`app/sidebar/`, `settings/chrome.rs`,
  `window_chrome/csd.rs`, `app/constants.rs`), never from a capture or from
  this desktop's settings: the caption buttons once went on the leading edge
  because GNOME's button layout says so, while Paneflow always draws them
  trailing. Check the painted shape against Paneflow's, not the constants:
  every row value once matched while a focus ring reserved inside the row
  kept its wash 4 pixels short, so lit rows stood 6 apart instead of 2. A
  value Kori cannot take as is (a width that breaks 920x640, a control Kori
  has no use for) is a stated divergence in the code beside it.
- Size text with `type_size` from `theme.rs`, never bare `text_size`: it pairs
  the size with an even whole-pixel line. GPUI's default line is 1.618 times
  the size, 19.4 for 12, whose baseline rounds a pixel up at 100%: every tab
  label stood 1.5 above its ring while measuring 0.25 at 200%. Where sizes mix
  on one row, align tops and drop the smaller text by `baseline_drop`, because
  GPUI's `items_baseline` has no baseline to align on. Center a glyph on the
  capitals of the text beside it, and check alignment on captures at both 100%
  and 200%, never one alone.
- An overlay laid beside the shell's root rather than inside it (the update
  confirmation) is outside the dispatch path of the root's `on_action`
  handlers, so Escape and Tab never reach them: register those actions on the
  overlay too. A test proves a key from a drawn frame, pressed and released:
  `simulate_keystrokes` sends only the press, and GPUI clicks a focused
  element on Enter or Space at the release.
- Steer by `RssAnon` (budget 110 MiB) and cold start (700 ms median over 5
  launches). Total `VmRSS` is a non-regression ceiling dominated by the GPU
  driver mappings, not an optimization target.
- Keep the product identity original: no NZXT logo, CAM asset, vendor wordmark
  or affiliation claim. The shell uses `PRODUCT_NAME` and `UNOFFICIAL_NOTICE`
  from `theme.rs`.

## Delivery

- A write probe run is recorded under `docs/` as
  `<device>-write-probe-<firmware>-<scope>.json`, and the constant it unblocks
  cites that file by name. A firmware in a `VALIDATED_FIRMWARE` list with no
  such file next to it is not evidence, it is an assertion.
- Start every Rust source with the two SPDX header lines. `REUSE.toml` covers
  only the files that cannot carry a comment.
- Verify a dependency's license against GPL-3.0-or-later before importing it,
  and record the finding next to the dependency (see the `nvml-wrapper` note in
  `crates/hardware-linux/Cargo.toml`). `deny.toml` holds the same rule in the
  form a machine re-runs: it allows the licences that graph actually carries and
  nothing kept in reserve, so a new one stops the build and gets read.
- `.github/workflows/release.yml`'s `boot` job installs each built package on
  a distribution booted with systemd through `scripts/package-boot-test.sh`,
  which runs locally too and needs only podman. Its smoke jobs run without an
  init and cannot tell a service that starts from one nothing starts; 0.2.0
  shipped a daemon no step enabled for exactly that reason.
- A release is one tag. `.github/workflows/release.yml` builds it on
  `ubuntu-22.04` for the glibc floor, `packaging/stage.sh` lays out what ships
  and asserts the version in `Cargo.toml`, the AppStream component and the tag
  agree, `packaging/nfpm.yaml` turns that layout into the `.deb` and the `.rpm`,
  and `actions/attest` signs the lot through Sigstore. `docs/releasing.md` is
  the procedure and records what is deliberately not packaged.
- A shared library the binaries link against belongs in
  `packaging/linked-libraries.txt` and in the dependencies
  `packaging/nfpm.yaml` declares. `packaging/check-linked-libraries.sh` fails
  the release otherwise, because that combination is a package which installs
  cleanly and then does not start.
- Commit with conventional messages scoped by crate: `feat(daemon):`,
  `fix(core):`, `docs:`.
- `.claude/` and `.codex/` are gitignored. Shared agent guidance belongs in this
  file, not in a machine-local rules directory.

## Reference

- How a release is cut, verified and published, and why Flatpak, Snap, arm64 and
  a signed repository are not part of it: `docs/releasing.md`
- Why each schema and protocol version was bumped, and which deprecated field
  is still waiting on which condition: `docs/schema-history.md`
- The wire protocol, every request with an example, the push frames, the error
  codes and the limits: `docs/protocol.md`, with the machine-readable form in
  `docs/protocol.schema.json` (generated, never edited by hand; a test names
  the command that regenerates it)
- How an agent should drive Kori through `korictl`: `docs/agent-guide.md`
- Observed device capabilities: `docs/capability-record.json`
- How long `korid` takes to answer after a restart on the owned Kraken, which
  `kori-update restart` compiles its validation window from:
  `docs/update-restart-validation.json`, re-measured with
  `scripts/measure-restart.sh` (restarts spaced, because systemd refuses a
  sixth start inside 10 s)
- Where packagekitd, running as root under SELinux, can read a package the
  operator downloaded, which `kori-update install` compiles its staging
  directory from: `docs/packagekit-install-files-probe.json`, re-measured
  with `scripts/probe-packagekit.py` (one D-Bus connection, because
  PackageKit refuses a transaction to any connection but its creator, which
  rules out `busctl`)
- What each write probe sent and what the operator saw: `docs/lcd-write-probe-2.0.0.json`,
  `docs/rgb-write-probe-1.5.0-fixed-and-off.json`,
  `docs/rgb-write-probe-1.5.0-with-effects.json`,
  `docs/rgb-write-probe-1.5.0-effect-sweep.json`
