<img alt="Kori" src="./packaging/icons/kori.svg" width="48" height="48">

[![release](https://img.shields.io/github/v/release/arthjean/kori?style=flat&colorA=000000&colorB=000000)](https://github.com/arthjean/kori/releases)
[![license](https://img.shields.io/badge/license-GPL--3.0--or--later-000000?style=flat&colorA=000000&colorB=000000)](./LICENSE)

NZXT CAM has no Linux build. Kori is what runs instead.

Kori monitors and controls the NZXT hardware plugged into your Linux desktop: CPU, GPU, memory and Kraken readings, pump and fan duty over the onboard liquid-temperature curve, per-channel RGB, and the Kraken LCD. Native Rust and GPUI, so there is no browser engine and no web UI: 231 ms cold start and 64.4 MiB of anonymous resident memory at idle, on Fedora 45.

A control is driven only where the capability was validated on real hardware at a named firmware revision, and the interface shows you which. Everything else is read, never written.

Everything runs locally: no account, no cloud, no telemetry, zero network requests and no network socket: the daemon listens only on a Unix socket in your runtime directory. Neither the interface nor its daemon runs as root.

[Website →](https://kori.arthurjean.com)

![The monitoring screen, showing CPU, GPU, memory and coolant dials over a 15-minute temperature chart](./docs/screenshots/monitoring.png)

## Supported hardware

| Device | VID:PID | Firmware | What Kori drives |
|---|---|---|---|
| NZXT Kraken Base | `1e71:300e` | `2.0.0` | liquid temperature, pump and fan duty, 40 curve points per channel, the LCD |
| NZXT RGB Controller | `1e71:2021` | `1.5.0` | per-channel color and effects |

Any other NZXT device is detected and listed, and nothing on it is opened or written, because support is claimed per device and per firmware, never per product family. A firmware joins that table when a write probe was run on it with an operator watching the hardware, not when a datasheet says it should work.

Your own machine's answer is one command: `korid --capabilities` reads sysfs, opens no socket, and redacts serials. [`docs/capability-record.json`](./docs/capability-record.json) is what it produced here.

![The cooling screen, showing the coolant, pump and fan readings and the curve editor](./docs/screenshots/cooling.png)

![The lighting screen, showing the channel switch with each channel drawn as a small lit ring, the mode switch and the panel preview](./docs/screenshots/lighting.png)

## Install

### 1. Install the package

Releases ship x86_64 packages built against glibc 2.35, which covers Ubuntu 22.04, Debian 12, Fedora 37 and anything newer. Grab them from [the releases page](https://github.com/arthjean/kori/releases).

```bash
sudo apt install ./kori_<version>-1_amd64.deb    # Debian, Ubuntu, Mint, Pop!_OS
sudo dnf install ./kori-<version>-1.x86_64.rpm   # Fedora, RHEL, openSUSE, Mageia
```

Arch and everything else: unpack `kori-<version>-x86_64-linux.tar.gz` and run `./install.sh`, which needs no root and installs under `~/.local`, each version in its own directory under `~/.local/lib/kori/` so `kori-update` can later switch to a new one in a single step. The AUR recipe is written and lives in [`packaging/aur/`](./packaging/aur/), but the package is not published yet, and naming one you cannot install would be worse than offering one route less.

### 2. Open Kori

A package leaves nothing to type. It creates the `korid` account and the `kori` group, installs the udev rule that hands the two devices to that group, and enables and starts `korid.service`, the background service that drives them. The service runs as `korid`, never as root, from boot, and answers whoever is sitting at the machine. A configuration kept by an earlier per-user daemon in `~/.config/kori` is carried over the first time, when only one account on the machine holds one. Launch Kori from your application menu, or run `kori`.

A tarball install runs the daemon in your own session instead, and its installer prints the three commands that set that up. The daemon declines to start beside a package's service, so a machine never has two.

Scripts and agents drive the same daemon with `korictl`, which prints JSON (`korictl status`, `korictl set cooling '{"mode":"onboard"}'`); `korictl describe` lists every command and [docs/agent-guide.md](docs/agent-guide.md) says how an agent should use them. `systemctl status korid` reports the socket the service bound and how many attributes it found writable on each device.

[Building and running from source →](./docs/from-source.md)

## Local by construction

Normal operation opens zero network sockets and makes zero network requests. No account, no cloud, no telemetry, nothing to opt out of.

No binary ever runs as root, and `korid` refuses to start as root. Write access comes from [`packaging/udev/70-kori.rules`](./packaging/udev/70-kori.rules), which grants exactly four PWM attributes and eighty curve points on the two allowlisted devices and nothing else. Every reading attribute is world-readable already and is left untouched. Without that rule the application runs read-only and says so, rather than failing silently.

Every release artifact is signed through Sigstore, over a build provenance statement naming the workflow and commit it came from. This project distributes no key and holds none:

```bash
gh attestation verify kori_<version>-1_amd64.deb --repo arthjean/kori
```

## Out of scope

By decision rather than by omission: web integrations, cloud, accounts, telemetry, firmware updates, a remote API, control of hardware this project has not validated, and non-NZXT hardware.

There is no Flatpak and no Snap either. The daemon writes to `hwmon` attributes under `/sys`, which a Flatpak sandbox mounts read-only with no permission that lifts it, so a sandboxed build would install, show telemetry and silently fail every cooling write. [`docs/releasing.md`](./docs/releasing.md) records that and the rest of what a release does.

## Contributing

[Issues welcome!](https://github.com/arthjean/kori/issues) A Kraken this does not cover is worth an issue with your `lsusb -v` output for the device: that is what turns a product family into a validated entry.

[`AGENTS.md`](./AGENTS.md) holds the rules a change has to respect, and [`docs/from-source.md`](./docs/from-source.md) the workspace layout and the validation a story passes.

Unofficial. Not affiliated with or endorsed by NZXT.

GPL-3.0-or-later
