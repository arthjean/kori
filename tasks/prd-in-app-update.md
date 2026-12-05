[PRD]
# PRD: In-App Update and Restart

## Changelog

| Version | Date | Author | Summary |
|---------|------|--------|---------|
| 1.0 | 2026-12-04 | Arthur Jean | Initial draft |
| 1.1 | 2026-12-04 | Arthur Jean | Rubric review: when `apply` runs, sourced limits, split UI stories, US-012 and US-013 moved ahead of what they gate |
| 1.2 | 2026-12-04 | Arthur Jean | Rubric recheck: state transition table, measured values compiled in and pinned by tests, atomic criteria |
| 1.3 | 2026-12-04 | Arthur Jean | EP-001 implemented: proven criteria ticked; EP-001 DoD aligned with US-002 on a replayed release; `config` output stated as a JSON event; the lock criterion extended to `check`; `ring` deprecation, debug-only test keys and exit codes recorded |
| 1.4 | 2026-12-04 | Arthur Jean | The run lock is declared per command by an exhaustive `match` and taken by the dispatcher, so the US-003 criterion covers every locking command, present and future; the publication becomes draft, verify what GitHub serves, then publish, so a rehearsal proves the US-004 publish criterion and every tag ends with a real-feed `check` |
| 1.5 | 2026-12-04 | Arthur Jean | EP-001 certified by review: `check` compares versions by SemVer precedence (a signed `1.2.3+build` was offered to 1.2.3 as an update); three findings left open as decisions under Open Questions |
| 1.6 | 2026-12-04 | Arthur Jean | EP-002 implemented: `status`, `download` and `apply` exist; the unit's `ExecStart` is quoted and `install.sh` refuses a prefix holding `"` or `\`; `KORI_UPDATE_ROOT` and two fault hooks are debug-only; the leftover sweep runs for commands that take the lock; `--package` is deferred to US-014; `apply` records its `from` before the switch; the Arch smoke assertions proven by a rehearsal |
| 1.7 | 2026-12-04 | Arthur Jean | EP-002 certified by review, after four fixes: `apply` records `unit_changed` before writing the unit, so a retry after a cut no longer reports it unchanged; `apply` of the live version with no switch recorded removes no version; `install.sh` points a missing `current` at the new version before relinking a flat install; legacy detection compares the unit's directory resolved. One finding left open for EP-003 under Open Questions (the new orchestrator cannot apply a legacy install) |
| 1.8 | 2026-12-04 | Arthur Jean | EP-003 implemented: US-012 measured on the Kraken (median 913.5 ms, max 954 ms, window 20 s, `restart_safe: true`), restarts spaced because systemd refuses a sixth start in 10 s; `restart` and `rollback` exist; the window-side spawn criteria of US-010 move to US-019; a legacy install is adopted by `download` (Open Question decided); the new daemon is told from the old by its `MainPID`; an answer with another version is `version_mismatch`, never a rollback; the machine run of the DoD is left to the operator |
| 1.9 | 2026-12-04 | Arthur Jean | EP-003 reviewed: US-010, US-011 and US-012 certified; `restart` now records the device rule's `root_command` in `update.json`, which the reopened window could not read anywhere else; two findings left open under Open Questions; the epic stays in review until the operator's run on the development machine |
| 1.10 | 2026-12-05 | Arthur Jean | EP-003 certified: the Definition of Done run on the development machine (`docs/update-restart-dod.json`): N to N+1 `ok` with the window reopened, a failing N+1 rolled back to N; two findings from that run recorded under Open Questions |
| 1.11 | 2026-12-05 | Arthur Jean | EP-004 implemented: US-013 run on Fedora 45 (`docs/packagekit-install-files-probe.json`): both locations read with no AVC, `staging_dir` is the cache; the probe goes through one D-Bus connection, not `busctl`, which PackageKit refuses ("sender does not match"), and reads AVC records from the journal, since `ausearch` needs root; A3 and A7 settled, A6 narrowed; `download --package` and `install` exist; `manual`, `cancelled` and a PackageKit `failed` exit 1; the Definition of Done is run from a terminal until US-019 gives the window its spawn, with PackageKit masked rather than stopped, because the bus restarts a stopped one on demand |
| 1.12 | 2026-12-05 | Arthur Jean | EP-004 reviewed: US-013 and US-014 certified after one fix: `install` believed a `Finished` or `ErrorCode` from any peer on the system bus, whose default policy lets anyone emit a signal on any path, so a forged `Finished` success reported `installed` and deleted the verified package; it now listens only to the unique name owning `org.freedesktop.PackageKit` and calls that name, and a packagekitd leaving the bus mid-transaction ends in `failed` instead of a wait that held the run lock forever. Two findings left open under Open Questions; the epic stays in review until the operator runs its Definition of Done |
| 1.13 | 2026-12-05 | Arthur Jean | EP-004 certified: the Definition of Done run on the development machine (`docs/packagekit-update-dod.json`): an `.rpm` install of 0.1.1 reached 0.1.2 through one polkit prompt and US-010's restart, and with PackageKit masked the printed `sudo dnf install` command installed 0.1.2; A6 settled; two findings from that run recorded under Open Questions |
| 1.14 | 2026-12-05 | Arthur Jean | EP-005 implemented: proven criteria ticked; three transition rows added; the restart outcome travels in `status.last_outcome` with a window-owned seen mark; a due check does not spin the button; the popover replaces the tooltip; `notes` serves the latest release only; glyph `rotate-clockwise`; sentences added for failures and outcomes the tables had no row for; Settings captures and the ten states recorded under `docs/screenshots/` |
| 1.15 | 2026-12-05 | Arthur Jean | EP-005 certified by review, after three fixes: `notes` no longer takes the run lock, because the popover runs it on hover or focus and the download or restart clicked next answered `busy` (a restart's `busy` reached a window that had already quit, so nothing restarted); a stale signal in `Ready` keeps `Ready`, whose restart is the only one that passes `--apply`; "Restart Kori" is not offered while a step runs, and a restart confirmed while the window's own daily check holds the lock waits for it to end. An operator's `rollback` no longer reads as a failed update. Two findings left open under Open Questions |

## Problem Statement

The operator of a Kori install (today, the maintainer on the development machine; tomorrow, anyone who installed a published `.deb`, `.rpm`, AUR package or tarball) has no way to learn that a newer release exists, install it, or restart onto it from Kori. Read on 2026-12-04 against the working tree at `e7bef8f`:

1. **No update path exists.** No code in the workspace checks, downloads, verifies or installs a release. An operator learns about a release from GitHub and repeats the install by hand: `sudo dnf install ./kori-X.rpm`, `sudo apt install ./kori_X.deb`, or `tar xf` then `./install.sh` (`.github/workflows/release.yml:398-445`).
2. **A manual update leaves stale processes running.** After a package upgrade the running window and `korid` keep executing the replaced binaries, and nothing notices:
   - The client stores `daemon_version` from `Hello` (`crates/core/src/client.rs:133-158`), but the window never compares it with its own `CARGO_PKG_VERSION`.
   - The window never handles an `unsupported_protocol` refusal (`crates/core/src/ipc.rs:778`).

   A window and a daemon from different releases therefore run side by side without notice.
3. **Nothing restarts anything.** No production code spawns a process or calls `systemctl`: `Command::new` appears only in tests. The protocol has no shutdown or restart request (`crates/core/src/ipc.rs`).
4. **Kori's network guarantee is structural, and must survive.**
   - The window replaces GPUI's HTTP client with `NoNetwork`, which refuses every request (`crates/app/src/offline.rs:16-41`).
   - The kernel confines `korid` to `AF_UNIX` (`packaging/systemd/korid.service:35-38`).
   - Settings tells the operator "No network request, no listening TCP or UDP socket." (`crates/app/src/shell/screen/settings.rs:71`).

   An update check inside either process would break both the guarantee and that sentence.

**Why now:** three things changed:
- Version 0.1.1 is published with a tarball, a `.deb`, an `.rpm` and `SHA256SUMS` (`gh release view`, 2026-12-04).
- The release pipeline attests every artifact (`release.yml:148-171`).
- Every release that ships without an update path adds installs that can only ever be updated by hand. The first version carrying this feature is also the last one that has to be installed manually.

## Overview

A new binary, `kori-update`, is the only program in the workspace that opens a network socket. The window spawns it on demand and reads newline-delimited JSON from its stdout. The window keeps `NoNetwork`, and `korid` keeps `RestrictAddressFamilies=AF_UNIX`.

`kori-update` does three things:

1. **Find the latest release without the GitHub REST API.**
   - It downloads `SHA256SUMS` and `SHA256SUMS.minisig` from `https://github.com/arthjean/kori/releases/latest/download/`.
   - It verifies the minisign signature against a public key compiled in from the repository.
   - It reads the release version from the signed trusted comment.

   A tampered, replayed or older release is refused before any artifact is downloaded.
2. **Install the matching artifact by the route the install method allows.**
   - A tarball install under `~/.local` moves to a versioned layout (`~/.local/lib/kori/<version>/`). One atomic `rename` of a `current` symlink switches every file at once, and the previous version is kept.
   - A `.deb` or `.rpm` is handed to PackageKit's `InstallFiles` over D-Bus. PackageKit asks polkit for the administrator password, so Kori never escalates itself.
   - AUR and source builds are only notified.
3. **Orchestrate a validated restart.**
   - The window confirms with the operator, hands off to the *new* `kori-update`, and exits.
   - On a tarball install, that binary first flips `current` to the new version.
   - It then restarts `korid` through systemd's D-Bus `RestartUnit` and waits until the daemon answers `Hello` with the new version, within the window US-012 measures.
   - It then launches the new window.
   - On a tarball install, a daemon that does not come back makes it flip back and restart the previous version.

The sidebar footer gains one icon button beside the Settings gear, modelled on t3code's `SidebarUpdatePill`:

| State | What the button shows |
|---|---|
| Idle | Check for updates |
| Checking | Spinning glyph |
| Available | Download glyph with a dot |
| Downloading or installing | Progress ring |
| Ready | Rotate glyph with a check badge |
| Failed | The glyph of the failed step, with a retry |

A click performs the action the state names. The only extra step is the confirmation before a restart, as in t3code (`desktopUpdate.logic.ts:198-215`).

The same button offers "Restart to finish update" whenever the window or the daemon is stale for any reason, for example after a `dnf upgrade` run in a terminal. The check is manual by default, and an opt-in setting makes it daily while the window is open.

Each key decision and its evidence is in Technical Decisions.

## Non-Goals

- **No automatic download or install.** t3code also downloads only on request (`setAutoDownload(false)`), and here an update restarts the process that drives cooling.
- **No update or restart command in `korictl`.** `korictl` links `kori-core` alone and makes no network request (AGENTS.md, Workspace shape). An agent runs `kori-update` directly; its JSON output is the agent interface.
- **No rollback for `.deb` and `.rpm`.** The package manager owns those files. A downgrade is `dnf downgrade` or `apt install kori=<version>`, run by the operator.
- **No Flatpak, Snap, AppImage or arm64 updates.** None of these is shipped (`docs/releasing.md`).
- **No release channels (nightly, beta), staged rollout or delta updates.** Kori publishes one stable stream of full artifacts.
- **No change to the IPC protocol.** Version comparison uses the existing `Hello.daemon_version` and the existing `unsupported_protocol` refusal.
- **No root write by Kori.** An update never rewrites the udev rule. When a release changes it, the operator is shown the command, as `install.sh` already does (`packaging/install.sh:46-60`).
- **No automatic recovery from a new window that crashes on every launch.** Rollback is decided by the daemon's health. If the window is broken, the operator runs `kori-update rollback` from a terminal (US-011).
- **No release notes fetched from the GitHub API.** Notes come only from a release asset whose digest the signed manifest lists (US-020).

## Quality Gates

These commands must pass for every user story:
- `cargo fmt --all -- --check` - formatting
- `cargo check --workspace --all-targets` - type check, tests and examples included
- `cargo clippy --workspace --all-targets -- -D warnings` - lints; workspace policy denies `panic`, `unimplemented`, `dbg_macro`
- `cargo test --workspace` - full test suite, run with `korid` stopped (AGENTS.md, Validation)
- `cargo deny check` - every licence in the graph is allowed for a GPL-3.0-or-later work
- `reuse lint` - every new file carries copyright and licence

Stories that change the window (US-017 to US-021) must also pass the AGENTS.md interface checks:
- Wayland and X11;
- 920x640 and 1280x720;
- 100% and 200% scale;
- the screen completed by keyboard alone;
- a capture under `docs/screenshots/` showing the change.

## Research Findings

Reference implementations, read from local checkouts: paths starting with `t3code/` are under `/home/arthur/dev/t3code`, and those starting with `paneflow/` are under `/home/arthur/dev/paneflow`. Read the button's look and behavior from t3code (`apps/web/src/components/sidebar/`) and the Linux update engine from Paneflow (`src-app/src/update/`, `src-app/src/app/self_update_flow.rs`), following the decisions below where Kori departs from them.

| Finding | Source |
|---|---|
| t3code's button: icon-only, 32 px, round, at the right end of the footer row; one action per state; progress ring of radius 14 and stroke 1.5; release-notes popover opened on hover after 150 ms or on keyboard focus; confirmation before install | `t3code/apps/web/src/components/sidebar/SidebarUpdatePill.tsx:70, 476-556`, `DesktopUpdateStatusIcon.tsx:43-101`, `desktopUpdate.logic.ts:198-215` |
| t3code's states: `disabled, idle, checking, up-to-date, available, downloading, downloaded, error`, with `errorContext` `check`, `download` or `install`. Transitions are pure reducers. | `t3code/packages/contracts/src/ipc.ts:81-105, 280-302`, `apps/desktop/src/updates/updateMachine.ts` |
| t3code checks only a sha512 read from the same manifest it downloads | electron-updater 6.8.9 patch, `apps/desktop/src/updates/DesktopUpdates.ts:720-734` |
| t3code records `{fromVersion, targetVersion}` before installing, and reports `notAppliedVersion` when the restarted app is still on the old version | `DesktopUpdates.ts:936-943, 1334-1341` |
| Paneflow verifies minisign signatures with keys compiled in plus a `_NEXT` rotation slot, and caps the signature file at 64 KiB. It streams to `.partial`, verifies, then renames. | `paneflow/src-app/src/update/signature.rs:11-17`, `verified_download.rs:77-124` |
| Paneflow takes the release version from the REST API's unsigned `tag_name` | `paneflow/src-app/src/update/checker.rs:12, 362-386` |
| Paneflow bounds a check at 30 s, allows at most 5 redirects, and allows only `github.com`, `objects.githubusercontent.com` and `release-assets.githubusercontent.com`, over https | `paneflow/src-app/src/update/checker.rs:8, 15-20`, `verified_download.rs:128-170` |
| Paneflow extracts refusing links, `..` and absolute paths, and repairs a crash between renames on the next run | `paneflow/src-app/src/update/linux/targz.rs:171-228`, `swap.rs:19-48` |
| Paneflow reaches distro packages through `pkexec` and the distro repository | `paneflow/src-app/src/update/linux/system_package.rs:204-236` |
| Kori publishes no package repository, so a `.deb` or `.rpm` comes from a GitHub download | `docs/releasing.md`; `release.yml:398-445` |
| Kori 0.1.1 artifacts: tarball 10 706 818 B, `.rpm` 10 897 316 B, `.deb` 10 947 454 B, `SHA256SUMS` 282 B | `gh release view`, 2026-12-04 |
| `releases/latest/download/<asset>` answers 302 to `github.com/<o>/<r>/releases/download/<tag>/<asset>`, then 302 to `release-assets.githubusercontent.com`, then 200 | `curl -sIL` against a public repository, 2026-12-04 |
| minisign 0.12 signs prehashed by default (`-l` selects legacy) and sets the trusted comment with `-t` | `minisign -h`, local 0.12 |
| minisign 0.12 reads the secret key's passphrase from stdin when stdin is not a terminal, so CI can sign with `printf '%s\n' "$MINISIGN_PASSWORD" \| minisign -S ...` | Local run of the upstream 0.12 Linux binary, 2026-12-04 |
| The upstream `minisign-0.12-linux.tar.gz` has SHA-256 `9a599b48...957e73` and its `.minisig` verifies against jedisct1's key `RWQf6LRC...7GFO3` | `minisign -Vm`, 2026-12-04; pinned in `release.yml` |
| Against the real feed on 2026-12-04, the release `kori-update check` answers `{"schema":1,"event":"no_release"}`: `releases/latest/download/SHA256SUMS.minisig` redirects (302) and 0.1.1 carries no signature. TLS through rustls-platform-verifier and the redirect handling work against GitHub itself | Local run with a scratch `HOME` |
| rustls 0.23.48 deprecates `crypto::ring::default_provider()` because ring offers no post-quantum key exchange; the provider that does is aws-lc-rs | `rustls-0.23.48/src/crypto/ring/mod.rs:32` |
| `minisign-verify` 0.2.5 verifies the global signature over signature plus trusted comment, and rejects legacy signatures when `allow_legacy` is false | `minisign-verify-0.2.5/src/lib.rs:338-342, 351-371` |
| ureq 3 has no per-hop redirect hook: its only redirect settings are `max_redirects`, `max_redirects_will_error`, `redirect_auth_headers` and `save_redirect_history` | `ureq-3.4.0/src/config.rs:497-532`; docs.rs ureq 3.5.2 |
| ureq reads the OS trust store through its `platform-verifier` feature. webpki-roots enters only through the `rustls-webpki-roots` features. | docs.rs ureq 3.5.2 and its README |
| `ring` 0.17.14 is already in the graph through GPUI, so its licences already pass `cargo deny check` | `Cargo.lock:4759-4760` |
| PackageKit 1.4.1 API (`dnf5` backend on the development machine): `CreateTransaction() -> o`, `SetHints(as)`, `InstallFiles(t transaction_flags, as full_paths)`, property `Percentage` (101 means unknown), signals `Finished(u exit, u runtime)` and `ErrorCode(u, s)` | `busctl`; `/usr/share/dbus-1/interfaces/org.freedesktop.PackageKit*.xml`; [Transaction.xml v1.4.1](https://raw.githubusercontent.com/PackageKit/PackageKit/v1.4.1/src/org.freedesktop.PackageKit.Transaction.xml) |
| PackageKit enum values: `TransactionFlagEnum` NONE 0, ONLY_TRUSTED 1, SIMULATE 2 (each flag is bit `1 << value`); `ExitEnum` SUCCESS 1, FAILED 2, CANCELLED 3 | `PackageKitGlib` introspection, local 1.4.1 |
| Installing a local file without ONLY_TRUSTED checks `org.freedesktop.packagekit.package-install-untrusted`, which is `auth_admin` for every session kind and is never cached | `pkaction --verbose`; [pk-transaction.c v1.4.1](https://raw.githubusercontent.com/PackageKit/PackageKit/v1.4.1/src/pk-transaction.c) |
| packagekitd opens the given path itself, as root | [pk-transaction.c v1.4.1](https://raw.githubusercontent.com/PackageKit/PackageKit/v1.4.1/src/pk-transaction.c) |
| PackageKit `main` (unreleased) renames the interface `org.freedesktop.packagekit1.Transaction` and takes file descriptors (`ah`) instead of paths | [packagekit1.Transaction.xml on main](https://raw.githubusercontent.com/PackageKit/PackageKit/main/src/org.freedesktop.packagekit1.Transaction.xml) |
| GPUI 0.2.2 restarts through a bash script that interpolates the binary path unquoted | `gpui-0.2.2/src/platform/linux/platform.rs:181-215` |
| GPUI's `open_url` goes through the XDG OpenURI portal (ashpd) | `gpui-0.2.2/src/app.rs:1078`, `src/platform/linux/platform.rs:601-604` |
| GPUI links an HTTP client crate unconditionally; Kori neutralizes it at runtime with `NoNetwork` | `crates/app/src/offline.rs:6`, `Cargo.lock:2365` |
| `rustix::process::pidfd_open` (feature `process`, Linux 5.3+) returns a descriptor that becomes readable when an unrelated process exits | docs.rs rustix 1.1.6 |
| zbus 5.19 generates blocking proxies from a `#[proxy]` trait under the `blocking-api` feature | Context7 `/z-galaxy/zbus/zbus-5.19.0` |
| `korid` shuts down in an orderly way on SIGTERM, which is what `RestartUnit` sends | `crates/daemon/src/main.rs:326-360` |
| The packaged unit's `ExecStart` is `/usr/bin/korid`; the tarball unit's is rewritten to `$PREFIX/bin/korid` | `packaging/stage.sh:73-80`, `packaging/install.sh:32-37` |

## Assumptions & Constraints

### Constraints
- `korid` keeps `RestrictAddressFamilies=AF_UNIX` and the window keeps `NoNetwork`. Network code lives in `kori-update` only, and neither `kori-app` nor `kori-daemon` depends on the `kori-update` crate.
- No binary requires root, and Kori never calls `sudo` or `pkexec`. Escalation happens only inside PackageKit and polkit, after the operator authenticates.
- Every hardware write stays in the modules AGENTS.md names. This feature adds none.
- **Licences.** ureq, rustls, rustls-platform-verifier, minisign-verify, rustix, tar and zbus are MIT, Apache-2.0 or Apache-2.0 WITH LLVM-exception (docs.rs, 2026-12-04). rustls uses the `ring` provider already in the graph.
  - webpki-roots (CDLA-Permissive-2.0) must not enter the graph.
  - Neither may aws-lc-rs, whose licences `deny.toml` has never been asked to allow.
- **MSRV 1.90.** ureq 3.5 and rustls-platform-verifier 0.7 require 1.85.

### Assumptions and working limits

| # | Assumption or limit | Basis | Risk | Settled by |
|---|---|---|---|---|
| A1 | `korid` answers `Hello` within 20 s of `RestartUnit` | Unmeasured. `RestartSec=5s` (`korid.service`) leaves room for one failed start inside it. | High | US-012 sets the value US-010 uses |
| A2 | Cooling keeps running across a daemon restart | The restart is the same SIGTERM path systemd already takes on `Restart=on-failure` | High | US-012 |
| A3 | packagekitd can read a package under `~/.cache/kori/` on Fedora 45 with SELinux enforcing | packagekitd opens the path as root; no evidence either way | High | US-013. **Settled 2026-12-05:** a SIMULATE run read it there (label `cache_home_t`) and under `$XDG_RUNTIME_DIR` (`user_tmp_t`), no AVC logged |
| A4 | PackageKit's apt backend (aptcc) implements `InstallFiles` for a local `.deb` | Unverified; no Debian machine available | Medium | Fallback in US-014 |
| A5 | The redirect chain stays inside the three allowlisted hosts | Verified for two of them on 2026-12-04; `objects.githubusercontent.com` is kept as the former asset host | Low | US-002 refuses any other host |
| A6 | A SIMULATE `InstallFiles` run opens the package file the way a real install does, so it settles A3 | packagekitd checks the path before dispatching to the backend (`pk-transaction.c`); whether dnf5 reads it again during a real install is unverified. **Narrowed 2026-12-05:** the simulation emitted `Package(updating, "kori;0.1.1-1;x86_64;@commandline")`, so dnf5 itself read the rpm's header, not only packagekitd the path. **Settled 2026-12-05:** a real `InstallFiles` from `$XDG_CACHE_HOME/kori/updates` installed 0.1.2 with no AVC (`docs/packagekit-update-dod.json`) | Low | EP-004's Definition of Done runs a real install |
| A7 | A SIMULATE `InstallFiles` call may raise the polkit prompt | `package-install-untrusted` is checked per role, simulated or not (unverified) | Low | US-013 is run with the operator present. **Settled 2026-12-05:** it does not; `pk-transaction.c` 1.4.1 skips authorization for SIMULATE (line 3036), and the probe ran without a prompt |
| A8 | A session D-Bus and a systemd user manager are present whenever `korid` runs from its unit | The unit is a user unit (`packaging/systemd/korid.service`) | Low | US-010 detects their absence |
| L1 | 64 KiB cap on `SHA256SUMS`, `.minisig` and `RELEASE-NOTES.md` | Paneflow's cap for signatures; Kori's `SHA256SUMS` is 282 B | Low | none needed |
| L2 | 64 MiB cap on an artifact | About 6 times the largest 0.1.1 artifact (10.9 MB) | Low | Revisit if an artifact exceeds 32 MiB |
| L3 | 30 s for a whole check, at most 5 redirects | Paneflow's values; GitHub uses 2 redirects | Low | none needed |
| L4 | 10 s for the old window to exit before the restart proceeds | Unmeasured. The window holds no hardware and writes no file on quit. | Low | US-010 logs the actual wait |
| L5 | An hourly timer while the window is open runs a due check | Granularity only: a due daily check runs at most 1 h late | Low | none needed |
| L6 | No frame gap above 100 ms while `kori-update` runs | 0.1 s is the classic limit under which a response feels instantaneous (Nielsen, *Usability Engineering*, 1993) | Low | US-015 test |
| L7 | 10 restarts, and a validation window of 20 s or twice the measured maximum | 10 samples give a median and a maximum in about 5 min of hardware time; doubling the worst observed start is a judgment margin, not a measurement | Medium | US-012 records the raw times, so the rule can be revisited |

## Technical Decisions

| Decision | Options considered | Choice and evidence |
|---|---|---|
| Where the socket lives | The window; `korictl`; `korid`; a separate binary | **A separate binary, `kori-update`.** The window's `NoNetwork` and the daemon's `AF_UNIX` filter are per-process guarantees (`offline.rs:16-41`, `korid.service:35-38`), and `korictl` must keep linking `kori-core` alone (AGENTS.md). |
| How the latest release is found | REST `releases/latest` (Paneflow); an electron-updater YAML file (t3code); a signed `SHA256SUMS` at `releases/latest/download` | **The signed `SHA256SUMS`.** Paneflow's version comes from an unsigned field (`checker.rs:362-386`), and t3code's digest comes from the same unsigned manifest. Here no unsigned byte drives a decision. |
| What is signed | Every asset (Paneflow); `SHA256SUMS` only | **`SHA256SUMS` only, with trusted comment `kori <version>`.** The release already hashes every artifact into it (`release.yml:150`), and minisign covers the trusted comment with a second signature (`minisign-verify` `lib.rs:338-342`). |
| Signature scheme | GPG; Sigstore inside the app; minisign | **Minisign.** It verifies offline with one compiled-in key and is already proven in Paneflow. Verifying Sigstore in-process needs an online trust root, so the existing attestation stays for humans (`release.yml:160`). |
| Where the public key lives | A build-time environment variable (Paneflow `option_env!`); a file in the repository | **`packaging/keys/kori-release.pub`, plus an optional `kori-release-next.pub`, read with `include_str!`.** A source build then verifies too, and no build can exist without a key. Paneflow, by contrast, refuses at run time a build that has no key (`self_update_flow.rs:414-424`). |
| How redirects are followed | Let ureq follow them; follow them manually | **Manually**, with `max_redirects(0)` and a hop counter. ureq has no per-hop hook (`config.rs:497-532`). |
| TLS | rustls with webpki-roots; rustls with the OS store; native-tls | **rustls with the `ring` provider and rustls-platform-verifier.** No new licence enters the graph (`Cargo.lock:4759`; `deny.toml` allow list). The trust roots are the distribution's CA bundle, which the distribution updates. The deprecation of the ring provider in rustls 0.23.48 is accepted with a stated `#[allow(deprecated)]` (`crates/update/src/feed.rs`): every fetched byte is public and believed only after its minisign signature verifies, so post-quantum secrecy protects nothing here, while aws-lc-rs would bring licences `deny.toml` does not allow. |
| Tarball layout | Flat files in `~/.local/bin` (today); directory swap (Paneflow); versioned directories with a `current` symlink | **Versioned directories.** A tarball install has four binaries, a unit and three share files. Only a symlink switches all of them in one `rename(2)`, and the previous version stays installable for rollback. Paneflow's swap is two renames with a recovery path (`swap.rs:19-48`). |
| System packages | `pkexec` plus the distro repository (Paneflow); print the command; PackageKit `InstallFiles` | **PackageKit, with the command as fallback.** There is no Kori repository for `pkexec dnf install kori-X` to reach. PackageKit installs a local file, asks polkit itself, and reports progress over D-Bus. |
| Who restarts | The window through `cx.restart()`; the window restarting the daemon then itself; the new `kori-update` orchestrating | **The new `kori-update`.** It is the newer code, so it speaks the new protocol. It waits for the old window with a pidfd instead of GPUI's unquoted bash loop (`platform.rs:181-215`), and it can apply and roll back. |
| How the daemon is restarted | A `systemctl --user restart` subprocess; D-Bus `RestartUnit` | **D-Bus through zbus**, already in the lock at 5.19: no subprocess and no `PATH` lookup. |
| Check cadence | Every 4 h (t3code, Paneflow); daily; manual only | **Manual by default, daily when the operator opts in.** Decided with the operator: a check is a network request, and Kori promises none in normal operation. |
| Window-to-updater contract | A Rust library call; a CLI emitting JSON lines | **A CLI emitting JSON lines with `"schema": 1`.** After a package upgrade the window may spawn a `kori-update` newer than itself, so the contract must hold across a version gap. Exit status: 0 done, 1 `failed`, 2 `refused`, 3 `busy`, 64 usage error. Every command prints JSON events, `config` included (`{"schema":1,"event":"config","auto_check":false}`). |
| Which commands hold the run lock | Each command calls the lock itself; the dispatcher takes it for a declared set | **Declared by `Command::needs_lock`, an exhaustive `match` with no wildcard, and taken only by the dispatcher** (`crates/update/src/command.rs`, `main.rs::execute`). A new command does not compile until it states whether it locks. A table test holds the lock and runs every sampled command that declares it; a second test fails when a variant has no sample. Removing the lock from `check` was verified to fail it. |
| How a release is published | Create the release directly on a tag and skip it on a rehearsal; create a draft, verify what GitHub serves, then publish | **Draft, verify, publish, on one path for both.** Both a tag and a rehearsal create a draft (a rehearsal under a throwaway `rehearsal-<run>` tag GitHub does not create), download it back, require exactly the signed files plus the manifest and its signature, check their digests, and run `verify-release` with the `kori-update` extracted from the served tarball. A rehearsal then deletes the draft; a tag makes it public and runs that `kori-update check` against the real feed, which must answer `up_to_date` at the tag's version. The bytes a user receives are the ones verified, and a draft that fails stays invisible. |
| How the tests trust fixture keys | Sign fixtures with the release key; a build-time key path; a run-time override | **`KORI_UPDATE_TEST_PUBKEYS`, compiled only under `debug_assertions`.** The integration tests run the debug binary against fixtures signed by throwaway keys (`crates/update/tests/fixtures/sign.sh`). A release binary has no such variable: it ignores it and does not even contain the string. |
| Button size | t3code's 32 px circle; Kori's rail button | **`RAIL_BUTTON` (36) and `RAIL_BUTTON_RADIUS`**, as for the gear it sits beside. t3code's button also matches its own footer neighbors. The code states the divergence beside the constant, as AGENTS.md requires. |
| How a test produces a full disk, a kill mid-`apply`, or another `/usr` | Real faults (a small tmpfs, `kill` on a timer, a chroot); variables read by a debug build only | **Debug-only variables** (`crates/update/src/hooks.rs`): `KORI_UPDATE_TEST_NO_SPACE_AFTER`, `KORI_UPDATE_TEST_ABORT_AT`, `KORI_UPDATE_ROOT`. A tmpfs needs root or a user namespace, and a timed kill cannot hit each operation in turn. As with the test keys, a release binary neither reads nor contains them. |
| Notes link for AUR and source builds | Embed a browser; copy the URL; `cx.open_url` | **`cx.open_url`.** It goes through the XDG OpenURI portal (`platform.rs:601-604`) and opens no socket in the window. |

## Edge Cases & Error States

| Scenario | Trigger | Expected behavior | Message (tooltip or detail) |
|---|---|---|---|
| Offline | DNS or connect failure | State `Failed { check }` | "Could not check for updates. Click to retry." |
| No signed release yet | `SHA256SUMS.minisig` answers 404 | Event `no_release`; state `UpToDate { detail: no_release }`; nothing downloaded | "No signed release is available yet." |
| Bad signature | Verification fails, or the key is unknown | Event `refused`; nothing downloaded or cached | "The release signature did not verify. Nothing was installed." |
| Replay or downgrade | Signed version not above the running one | Event `up_to_date` | "Kori is up to date" |
| Disk full | `ENOSPC` while downloading or unpacking | Partial files removed; live install untouched | "Not enough disk space to download {v}." |
| Interrupted download | Window closed or `kori-update` killed | Leftovers removed by the next run; live install untouched | none |
| Crash during the switch | Power loss during `apply` | The switch is one `rename(2)`, so `current` names either the old or the new version | none |
| Daemon not managed by systemd | Unit missing or inactive, or no session bus | No restart attempted; window relaunched | "Restart korid yourself: it is not run by systemd." |
| New daemon fails (tarball) | No `Hello` with the new version within the validation window | Switch back to the previous version, restart, relaunch | "Update to {v} did not start. Kori rolled back to {previous}." |
| New daemon fails (package) | Same | No rollback; window relaunched on the new version | "The service did not start on {v}." |
| polkit dismissed | Operator cancels authentication | Package not installed; state back to `Available` | "Update cancelled." |
| PackageKit missing | No `org.freedesktop.PackageKit` on the system bus, or no install-files role | Verified package kept in cache; command copied | "Run this in a terminal (copied): sudo dnf install {path}" (or `sudo apt install`) |
| udev rule changed | The new release's rule differs from the installed one | Update applies; root command shown | "This release changes the device rule. Run (copied): …" |
| Stale after a terminal upgrade | Version mismatch, `unsupported_protocol`, or the stable binary differs from `/proc/self/exe` | State `RestartNeeded`; nothing downloaded | "Restart to finish update" |
| Concurrent runs | A second `kori-update` starts while one holds the lock | Second exits without acting | "Another update is in progress." |
| Updater missing | No `kori-update` at the stable path | State `Unavailable` | "The updater is not installed." |

## Update State Transitions

The window's state is derived only from these events (US-015). Every event line also carries `"schema": 1`.

| Event from `kori-update` | From state | To state |
|---|---|---|
| (spawn of `check`) | `Idle`, `UpToDate`, `Failed { check }` | `Checking` |
| `available { version, route }` | `Checking` | `Available { route }` |
| `up_to_date` | `Checking` | `UpToDate { detail: none }` |
| `no_release` | `Checking` | `UpToDate { detail: no_release }` |
| `refused { reason }` or `failed { reason }` during a check | `Checking` | `Failed { check, reason }` |
| `skipped` | any | unchanged |
| `busy` | `Checking`, `Downloading` or `Installing` | the state held before that spawn, with the tooltip showing the busy message |
| (spawn of `download`) | `Available`, `Failed { download }` | `Downloading { percent: 0 }` |
| `progress { percent }` | `Downloading` or `Installing` | same state with the new percent |
| `downloaded { orchestrator }` with route `self` | `Downloading` | `Ready` |
| `downloaded` with route `packagekit` | `Downloading` | `Installing { percent: null }`, and `install` is spawned |
| `failed { reason }` during a download | `Downloading` | `Failed { download, reason }` |
| `installed` | `Installing` | `RestartNeeded` |
| `cancelled` | `Installing` | `Available { route: packagekit }` |
| `manual { command }` | `Installing` | `Failed { install, reason: manual }`, command on the clipboard |
| `failed { reason }` during an install | `Installing` | `Failed { install, reason }` |
| exit without a final event | any running state | `Failed { context of the step, reason: updater_crashed }` |
| stale signal from the daemon link (US-016) | any state except `Downloading` and `Installing` | `RestartNeeded` |
| stale signal received during `Downloading` or `Installing` | the step's final event | `RestartNeeded`, unless that event leads to `Ready` |

*1.14 (EP-005):* three rows were added where the table left a reachable pair undecided: `up_to_date` during a download (the release was withdrawn) goes to `UpToDate { detail: none }`; a click on `Failed { install }` spawns `install` again and goes to `Installing { percent: null }`; a stale signal in `Unavailable` is ignored, since nothing could restart. `available` carries no `route`: the window reads it from `status`.

*1.15 (EP-005 review):* a stale signal in `Ready` leaves `Ready`, as the last row already decides for a step that ends in `Ready`: its restart ends the staleness too, and it is the only restart that passes `--apply`, so `RestartNeeded` would have restarted onto the old version and dropped the staged one.

## Epics & User Stories

### EP-001: Verified release discovery

`kori-update` exists, can tell from a signed release whether a newer Kori is available, and refuses anything it cannot verify. The release pipeline produces what it verifies.

**Definition of Done:** two runs must succeed.
- Against a loopback fixture feed, `kori-update check` prints `available` for a correctly signed newer release. It prints `refused` for each of three fixtures (a bad signature, an unknown key, mismatched file names), `up_to_date` for a correctly signed older release replayed (as US-002 and Edge Cases state; version 1.2 of this PRD said `refused`), and `failed` with reason `redirect_refused` for a redirect outside the allowlist.
- A `workflow_dispatch` run of `release.yml` produces a `SHA256SUMS.minisig` that `kori-update verify-release` accepts.

#### US-001: Verify a signed release manifest offline
**Description:** As the operator, I want `kori-update` to accept a release only when `SHA256SUMS` carries a valid minisign signature from Kori's key and its signed comment names the version, so that a tampered or replayed release can never be installed.

**Priority:** P0
**Dependencies:** None

**Acceptance Criteria:**
- [x] Given a new crate `crates/update`, when the workspace builds, then it produces a binary named `kori-update`.
- [x] Given `packaging/keys/kori-release.pub` absent, when `kori-update` is built, then the build fails.
- [x] Given a `SHA256SUMS` signed prehashed with trusted comment `kori 1.2.3`, when `kori-update verify-release <dir>` runs, then it prints `{"schema":1,"event":"verified","version":"1.2.3"}`.
- [x] Given the same file signed in legacy mode (`minisign -l`), when verified, then the event is `refused` with reason `legacy_signature`.
- [x] Given a signature by a key that is neither the current nor the `-next` key, when verified, then the event is `refused` with reason `unknown_key`.
- [x] Given `packaging/keys/kori-release-next.pub` present and a manifest signed by its key, when verified, then the event is `verified`.
- [x] Given one byte of `SHA256SUMS` changed after signing, when verified, then the event is `refused` with reason `bad_signature`.
- [x] Given a trusted comment other than exactly `kori <semver>`, when verified, then the event is `refused` with reason `bad_comment`.
- [x] Given a signed manifest whose file names carry a version other than the trusted comment's, when verified, then the event is `refused` with reason `version_mismatch`.
- [x] Given a `.minisig` or `SHA256SUMS` larger than 64 KiB, when read, then the event is `refused` with reason `too_large` and the file is not parsed.

#### US-002: Check for a release over HTTPS with a host allowlist
**Description:** As the operator, I want `kori-update check` to fetch the signed manifest from GitHub over HTTPS only and to follow redirects only inside GitHub's hosts, so that a hijacked redirect cannot feed it content.

**Priority:** P0
**Dependencies:** Blocked by US-001

**Acceptance Criteria:**
- [x] Given `kori-update check` against a recording proxy, when it runs, then the first two requests are `https://github.com/arthjean/kori/releases/latest/download/SHA256SUMS.minisig` and `.../SHA256SUMS`.
  - *A CONNECT proxy sees the host, not the path, so the proof is in three parts: the proxy records `CONNECT github.com:443` first, a loopback feed records `/SHA256SUMS.minisig` then `/SHA256SUMS` and nothing else, and a unit test pins the two default URLs.*
- [x] Given the same run, when the recorded URLs are listed, then none has the host `api.github.com`.
- [x] Given a redirect whose `Location` host is not `github.com`, `objects.githubusercontent.com` or `release-assets.githubusercontent.com`, when received, then the event is `failed` with reason `redirect_refused` and the target is never requested.
- [x] Given a redirect to an `http://` URL, when received, then the event is `failed` with reason `redirect_refused`.
- [x] Given a redirect URL carrying a `user@` part, when received, then the event is `failed` with reason `redirect_refused`.
- [x] Given a sixth consecutive redirect, when received, then the event is `failed` with reason `too_many_redirects`.
- [x] Given a recorded request, when its headers are read, then `User-Agent` is `kori-update/<version>`, and no cookie or authorization header is present.
- [x] Given a loopback server that accepts and never answers, when checked, then the event is `failed` with reason `timeout` within 31 s.
- [x] Given a 404 on `SHA256SUMS.minisig`, when checked, then the event is `no_release`.
- [x] Given a correctly signed version above the running one, when checked, then the event is `available` with that version.
  - *`route` is not emitted yet: it comes from install-method detection, US-007. Adding it is additive under schema 1.*
- [x] Given a signed version at or below the running one, when checked, then the event is `up_to_date`.
  - *Compared by SemVer precedence (`main.rs::is_newer`), which ignores build metadata; semver's `Ord` does not, and the review of 1.5 found `1.2.3+rebuild` offered to 1.2.3 before the fix.*
- [x] Given `KORI_UPDATE_FEED_URL=http://127.0.0.1:<port>`, when checked, then requests go to that base.
- [x] Given `KORI_UPDATE_FEED_URL` set to a non-loopback URL, when checked, then the variable is ignored and stderr carries a warning naming it.
- [x] Given a test that walks `cargo metadata` from `kori-update`, when it runs, then neither `webpki-roots` nor `aws-lc-rs` is among the resolved dependencies.

#### US-003: Opt-in schedule, state and single-run lock
**Description:** As the operator, I want automatic checks off unless I turn them on, and a check that is not due to open no socket, so that Kori's network promise holds by default.

**Priority:** P0
**Dependencies:** Blocked by US-002

**Acceptance Criteria:**
- [x] Given no `$XDG_CONFIG_HOME/kori/update.toml`, when `kori-update config` runs, then it prints `{"schema":1,"event":"config","auto_check":false}`.
- [x] Given `kori-update config --auto-check on`, when it runs, then `update.toml` contains `auto_check = true`.
- [x] Given `auto_check = false`, when `kori-update check --if-due` runs against a loopback listener, then the listener records zero connections and the event is `skipped`.
- [x] Given `auto_check = true` and a last check under 24 h old in `$XDG_STATE_HOME/kori/update.json`, when `check --if-due` runs, then the listener records zero connections and the event is `skipped`.
- [x] Given `auto_check = true` and no recorded check, or one 24 h old or older, when `check --if-due` runs, then one check is made and its time is recorded.
- [x] Given an `update.toml` that does not parse, when read, then `auto_check` is treated as `false` and the file's bytes are unchanged.
- [x] Given one `kori-update` holding `$XDG_STATE_HOME/kori/update.lock`, when a second starts any command whose `Command::needs_lock` is true, then the second prints event `busy` and exits non-zero without acting.
  - *Today that is `check`, with and without `--if-due`. `download`, `install`, `apply`, `restart` and `rollback` enter through the same declaration when EP-002 and EP-003 add them: the exhaustive `match` will not compile until each states its answer, and the table test then covers it.*

#### US-004: Sign releases in the pipeline and prove the round trip
**Description:** As the maintainer, I want every tagged release to publish `SHA256SUMS.minisig` and a `RELEASE-NOTES.md` listed in `SHA256SUMS`, checked by `kori-update`'s own verifier before publishing, so that no release the updater would refuse can go out. The story also adds to `docs/releasing.md` the one-time key generation step and the two repository secrets, `MINISIGN_SECRET_KEY` and `MINISIGN_PASSWORD`.

**Priority:** P0
**Dependencies:** Blocked by US-001

**Acceptance Criteria:**
- [x] Given a release run, when it fetches minisign, then it checks the download against a pinned SHA-256, as it already does for nfpm (`release.yml:132-138`).
- [x] Given tag `v1.2.3`, when the build job runs, then `dist/RELEASE-NOTES.md` holds the `## 1.2.3` section of `CHANGELOG.md`.
- [x] Given the same run, when `SHA256SUMS` is written, then it lists `RELEASE-NOTES.md`.
- [x] Given `SHA256SUMS`, when signed, then `SHA256SUMS.minisig`'s trusted comment is `kori 1.2.3`.
- [x] Given the signed files, when the job continues, then it runs `kori-update verify-release dist/`.
- [x] Given `verify-release` refuses, when it exits, then the job fails before the publish step.
  - *The step compares the answer under `set -eu`, and `publish` needs `build`. The same script, replayed locally on a manifest signed by a throwaway key, got `unknown_key` and exited 1.*
- [x] Given the `MINISIGN_SECRET_KEY` secret absent, when a tag build runs, then the job fails before the publish step.
  - *Proven on 2026-12-04 by run [47359233959](https://github.com/arthjean/kori/actions/runs/47359233959), a `workflow_dispatch` at `2ae1ba4` with no secret set: `build` failed at "Check the signing key is configured", before compiling, and `publish` was skipped. The step has no event condition, so a tag takes it identically.*
- [x] Given the publish job, on a tag or a rehearsal, when it runs, then the draft release carries exactly the files `SHA256SUMS` lists (`RELEASE-NOTES.md` included) plus `SHA256SUMS` and `SHA256SUMS.minisig`, and the `kori-update` extracted from the served tarball answers `verified` for the files GitHub serves.

*Proven on 2026-12-04 by the rehearsal [47360956117](https://github.com/arthjean/kori/actions/runs/47360956117) at `034a783`, with both secrets set: minisign and nfpm passed their pinned digests, `SHA256SUMS` lists `RELEASE-NOTES.md`, the build job's `verify-release` answered `{"schema":1,"event":"verified","version":"0.1.1"}` (so the trusted comment is exactly `kori 0.1.1`), the draft `rehearsal-47360956117-1` was downloaded back with the exact file set and digests, the `kori-update` from the served tarball answered `verified`, and the draft was deleted with no tag left behind. The public key is `packaging/keys/kori-release.pub` (key ID `13AAA66452082795`). The real-feed `check` that ends every tag run is a guard each release passes, recorded under Technical Decisions.*

#### US-005: Ship `kori-update` in every package
**Description:** As the maintainer, I want `kori-update` in the tarball, `.deb`, `.rpm` and AUR package, with an install-method marker in each system package, so that the window can find and identify its updater on every supported install.

**Priority:** P0
**Dependencies:** Blocked by US-002

**Acceptance Criteria:**
- [x] Given `packaging/stage.sh`, when it stages a release, then `kori-update` is in `usr/bin/` and in the tarball's `bin/`.
- [x] Given `target/release/kori-update` missing, when `stage.sh` runs, then it exits non-zero naming the binary.
- [x] Given the `.deb` built by nfpm, when its contents are listed, then `/usr/lib/kori/install-method` contains `deb`.
- [x] Given the `.rpm` built by nfpm, when its contents are listed, then `/usr/lib/kori/install-method` contains `rpm`.
- [x] Given `packaging/aur/PKGBUILD`, when built, then the package installs `/usr/bin/kori-update` and `/usr/lib/kori/install-method` containing `aur`.
  - *Proven by running the PKGBUILD's `package()` against the staged tarball tree; `makepkg` itself needs Arch and a published tarball.*
- [x] Given `kori-update` linking a shared library absent from `packaging/linked-libraries.txt`, when `packaging/check-linked-libraries.sh` runs, then it fails.
- [x] Given the release smoke jobs on Ubuntu, Debian, Fedora and openSUSE, when they assert what the package left behind, then they also assert `/usr/bin/kori-update` and the marker.
  - *Proven by [47360956117](https://github.com/arthjean/kori/actions/runs/47360956117): the deb jobs on Ubuntu 22.04 and Debian 12 and the rpm jobs on Fedora 41 and openSUSE Tumbleweed each asserted `/usr/bin/kori-update`, the marker, resolved libraries and `kori-update --version`; Arch asserted the tarball install.*
- [x] Given the workspace, when a test walks `cargo metadata`, then neither `kori-app` nor `kori-daemon` has `kori-update` or `ureq` among its normal dependencies.

---

### EP-002: Atomic self-update of a tarball install

A tarball install under `~/.local` downloads, verifies and stages a new version beside the live one. The switch to it is one atomic step that keeps the previous version.

**Definition of Done:** in a scratch home directory holding a version-N install, `kori-update download` then `kori-update apply`, run against a fixture feed for N+1, make `~/.local/bin/kori --version` print N+1. An integration test that kills `apply` at each of its steps finds `kori --version` printing N or N+1 every time.

*Both runs are `crates/update/tests/apply.rs`: N is an `install.sh` install of the tested build, N+1 the signed 99.0.0 fixture tarball `tests/fixtures/sign.sh` builds, and every command runs from `~/.local/bin/kori-update` as the window will.*

#### US-006: Versioned tarball layout in the installer
**Description:** As an operator installing from the tarball, I want the installer to put each version in its own directory and link stable paths to it, so that later updates can switch versions atomically.

**Priority:** P0
**Dependencies:** None

**Acceptance Criteria:**
- [x] Given `install.sh` run from `kori-1.2.3-x86_64-linux/` with the default prefix, when it finishes, then the four binaries are in `~/.local/lib/kori/1.2.3/bin/`.
  - *The version comes from a `VERSION` file `packaging/stage.sh` now writes into the tarball, not from the directory name, which an operator may rename.*
- [x] Given the same run, when it finishes, then `~/.local/lib/kori/current` is a relative symlink to `1.2.3`.
- [x] Given the same run, when it finishes, then `~/.local/bin/{kori,korid,korictl,kori-update}` are relative symlinks through `../lib/kori/current/bin/`.
- [x] Given the same run, when it finishes, then the desktop entry, the icon and the metainfo under `~/.local/share` are symlinks through `current`.
- [x] Given the same run, when it finishes, then the user unit's `ExecStart` is the absolute stable path `~/.local/bin/korid`.
  - *Written quoted, `ExecStart="<prefix>/bin/korid"`, with `%` doubled, because systemd splits the line on spaces. `$` is left alone: `systemd-analyze verify` reads `$$` in the command path as two dollar signs.*
- [x] Given a flat install (regular `kori*` files in `~/.local/bin`), when `install.sh` runs, then each is replaced by its symlink through a same-directory `rename`, and no regular `kori*` file remains in `~/.local/bin`.
  - *Review of 1.7: the links were made before `current` existed, so an install that stopped after them (an unwritable unit directory) left every program a link to nothing. A missing `current` now names the new version before any link reaches through it.*
- [x] Given a `PREFIX` containing a space, when `install.sh` runs and then `systemd-analyze --user verify` checks the unit, then it reports no error.
  - *A prefix holding `"` or `\` is refused before any write: systemd rejects those characters in a command path whatever the quoting ("Executable path contains special characters").*
- [x] Given `~/.local/bin` made read-only before a second install of a newer version, when `install.sh` runs, then it exits non-zero and `current` still names the earlier version.
- [x] Given the release smoke job on Arch, when it installs the tarball, then it asserts the layout above.
  - *Proven on 2026-12-04 by the rehearsal [47379446783](https://github.com/arthjean/kori/actions/runs/47379446783) at `40a4bab`: `install.sh` printed "Installed Kori 0.1.1 under /github/home/.local", the `smoke-tarball` job's layout assertions passed, every other smoke job and the publish job passed, and the draft was deleted with no tag left. CI run [47379494696](https://github.com/arthjean/kori/actions/runs/47379494696) at the same commit passed all five jobs, `strace` and `systemd-analyze` tests included.*

#### US-007: Detect the install method
**Description:** As the window, I want `kori-update status` to say how this copy of Kori was installed and which route an update may take, so that the button never offers an action that cannot work.

**Priority:** P0
**Dependencies:** Blocked by US-005, US-006

**Acceptance Criteria:**
- [x] Given a canonical executable path matching `<root>/lib/kori/<semver>/bin/kori-update`, with a writable `<root>/lib/kori/current`, when `status` runs, then it prints `method: tarball` and `route: self`.
  - *Printed as one JSON event, `{"schema":1,"event":"status","method":"tarball","route":"self","version":…,"root":…,"kori":…,"korid":…,"kori_update":…}`. "Writable" is asked of the kernel with `access(2)` on `<root>/lib/kori`, the directory the rename writes.*
- [x] Given a flat install, where `<P>/bin/korid` is a regular file and the user unit's `ExecStart` is exactly `<P>/bin/korid`, when `status` runs, then it prints `method: tarball_legacy` and `route: self`.
  - *"Exactly" is read with the directory resolved and the file name `korid` not: `<P>` comes from this executable's canonical path, so a prefix reached through a symlink failed the text comparison and was reported `source` (review of 1.7).*
- [x] Given `/usr/lib/kori/install-method` containing `deb`, when `status` runs, then it prints `method: deb` and `route: packagekit`.
  - *The marker speaks only for an updater at `/usr/bin/kori-update`: a build in `target/` on a machine that has the package installed is a source build.*
- [x] Given `/usr/lib/kori/install-method` containing `rpm`, when `status` runs, then it prints `method: rpm` and `route: packagekit`.
- [x] Given `/usr/lib/kori/install-method` containing `aur`, when `status` runs, then it prints `method: aur` and `route: notify`.
- [x] Given none of the above, for example a binary in `target/release`, when `status` runs, then it prints `method: source` and `route: notify`.
- [x] Given an unreadable marker or an unknown marker value, when `status` runs, then it prints `method: source` and `route: notify`.
- [x] Given any method, when `status` runs, then it prints the stable paths of `kori`, `korid` and `kori-update` for that install.
- [x] Given `KORI_UPDATE_ROOT` pointing at a fixture tree, when `status` runs in a test, then detection reads that tree instead of `/usr` and `$HOME`.
  - *Compiled only under `debug_assertions`, like `KORI_UPDATE_TEST_PUBKEYS`. It replaces `/` for `/usr` and `/etc`; `$HOME` and the `XDG_*` variables already point every test at its scratch home, so the variable does not redirect them a second time.*

#### US-008: Download and stage a verified tarball
**Description:** As the operator, I want `kori-update download` to fetch the new tarball, check its digest against the verified manifest and unpack it beside the live version, so that nothing live changes until I restart.

**Priority:** P0
**Dependencies:** Blocked by US-003, US-007

**Acceptance Criteria:**
- [x] Given `route: self` and an available version, when `download` runs, then it streams the tarball named in the verified manifest to `$XDG_CACHE_HOME/kori/updates/<version>/<file>.partial`.
  - *The digest is computed while the file streams (ring's SHA-256, already linked through rustls), so it is read once. The whole download has a 15 min budget, a judgment value: a 64 MiB artifact fits it at about 75 kB/s, and a stalled link does not hold the lock for ever.*
- [x] Given the stream, when the received share crosses a whole percent, then one line `{"schema":1,"event":"progress","percent":N}` is printed.
  - *One line per read that passes at least one whole percent, carrying the new percent, so a large read does not print a burst. The share needs the response's `Content-Length`; without one no progress line is printed.*
- [x] Given a completed file whose SHA-256 differs from the manifest's, when checked, then the file is deleted and the event is `failed` with reason `digest_mismatch`.
- [x] Given a stream that exceeds 64 MiB, when read, then it stops and the event is `failed` with reason `too_large`.
  - *Both when the length is announced, refused before the body is read, and when it is not, counted as it arrives. The unpacked total is capped too, at 512 MiB.*
- [x] Given a tar entry that is a symlink, a hard link, an absolute path or contains `..`, when unpacking, then unpacking stops, the staging directory is removed, and the reason is `unsafe_archive`.
  - *Any entry that is neither a regular file nor a directory is refused the same way, and so is an entry outside the archive's `kori-<version>-x86_64-linux/` directory. Files are created with `O_EXCL` and mode 0755 or 0644, never the archive's own bits.*
- [x] Given a valid archive, when unpacked into `<root>/lib/kori/<version>.staging` and renamed to `<root>/lib/kori/<version>`, then the event is `downloaded` with `orchestrator` set to `<root>/lib/kori/<version>/bin/kori-update`.
- [x] Given `ENOSPC` during the download or the unpacking, when it occurs, then partial files are removed, `current` is unchanged, and the reason is `no_space`.
  - *A full disk cannot be produced on demand in a test without root or a user namespace (which Ubuntu's runners restrict), so a debug-only `KORI_UPDATE_TEST_NO_SPACE_AFTER=<bytes>` makes the write past that count fail with `ENOSPC`; the error is mapped from `ErrorKind::StorageFull`, which is what the kernel's `ENOSPC` becomes.*
- [x] Given a `.partial` or `.staging` left by a killed run, when the next `kori-update` command starts, then they are removed before it acts.
  - *Every command that takes the run lock sweeps them, right after taking it. A command that does not take the lock (`status`, `config`, `verify-release`) cannot tell a leftover from a file a running download is still writing, so it leaves them.*
- [x] Given `route` other than `self`, when `download` runs without `--package`, then the event is `failed` with reason `not_self_updatable` and nothing is written under `<root>`.
  - *Refused before any request. `--package` itself is not parsed yet: it arrives with US-014, which is what acts on it.*

#### US-009: Switch versions atomically
**Description:** As the operator, I want `kori-update apply` to switch every Kori file to a staged version in one atomic step and keep the previous version, so that an interruption never leaves a broken mix.

**Priority:** P0
**Dependencies:** Blocked by US-008

**Acceptance Criteria:**
- [x] Given a staged version, when `apply <version>` runs, then `current` names that version afterwards.
- [x] Given a `strace -e trace=rename,renameat2` of the same run, when read, then `current` was replaced by exactly one rename from `current.new`.
  - *The test traces `renameat` too, which glibc may use for `rename(2)`. CI now installs `strace` for it.*
- [x] Given the switch, when it completes, then `update.json` records `from`, `to` and `applied_at`.
  - *`from` and `to` are written before the rename and `applied_at` after it, so a run killed in between still leaves the version a rollback returns to; a retry reads it back instead of recording the live version as `from`.*
- [x] Given directories under `<root>/lib/kori/` older than the previous version, when `apply` succeeds, then they are deleted.
  - *Only when a previous version is known. `apply` of the live version with no switch recorded to it (after `install.sh` put it in place) has `from` equal to `to`, and removed every older version, the one to go back to included, before the review of 1.7.*
- [x] Given the previous version's directory, when `apply` succeeds, then it remains.
- [x] Given a `tarball_legacy` install, when `apply` runs, then the flat binaries are moved into `<root>/lib/kori/<running version>/bin/` and the US-006 layout is in place before the switch.
  - *Moved by hard link (a copy across filesystems), then each stable path replaced by its link through one rename, `kori-update` first: from then on, a run cut short is detected as a tarball install and finishes the layout.*
- [x] Given the new version's unit template, when it differs from the installed user unit after the `ExecStart` rewrite, then the unit is rewritten and `update.json` records `unit_changed: true`.
  - *Recorded before the unit is written. A run cut after the write left a unit equal to the template, and the retry recorded `unit_changed: false` for an update that changed it (review of 1.7); the kill test now checks the flag after every cut.*
- [x] Given the new version's `70-kori.rules` differing from `/etc/udev/rules.d/70-kori.rules`, when `apply` runs, then nothing under `/etc` is written and the event carries the root command block that `install.sh` prints.
  - *`install.sh`'s block now runs `groupadd --force`, so the same five commands can be run again on a machine that already has the group.*
- [x] Given `apply` naming a version that is not staged, when it runs, then the event is `failed` with reason `not_staged` and `current` is unchanged.
- [x] Given a test that kills `apply` after each of its filesystem operations, when `~/.local/bin/kori --version` runs afterwards, then it prints the old or the new version every time.
  - *The cut is a debug-only `KORI_UPDATE_TEST_ABORT_AT=<n>`, which aborts after operation `n`. The test walks `n` up until a run completes, for a tarball and for a legacy install, and after each cut also checks that a second `apply` finishes the update with `from` intact.*

---

### EP-003: Validated restart and rollback

One action applies the staged version, restarts the daemon and the window onto it, proves the daemon came back, and undoes a tarball update whose daemon does not come back.

**Definition of Done:** three things on the development machine:
- A tarball update from N to N+1 ends with `korictl version` reporting N+1 for both the client and the daemon, and with the window reopened.
- A fixture N+1 whose `korid` exits at start ends with N running again, and `update.json` records `outcome: rolled_back`.
- `docs/update-restart-validation.json` records `restart_safe: true`.

*1.8: the first two runs are proven by `crates/update/tests/restart.rs`, which runs the real binaries against a private `dbus-daemon` on which the test plays systemd, starting the unit's `ExecStart` on `RestartUnit` and answering `Hello` over the real socket with the version it printed. The run on the development machine itself, window reopened, is left to the operator (decided 2026-12-04): its `~/.local` holds a flat `korid` with no `kori-update`, so it needs a tarball install there first.*

*1.10: all three proven on the development machine on 2026-12-05, recorded in `docs/update-restart-dod.json`. N = 0.1.1 was installed with `install.sh` from this branch's tarball, N+1 = 0.1.2 from a copy whose version alone was raised. The update ended `ok` in 2 s with `korictl version` reporting 0.1.2 for `korictl` and the daemon, and a `kori` window running from `lib/kori/0.1.2`. A 0.1.3 whose `korid` exits at start ended `rolled_back` after the 20 s window, with 0.1.1 answering again and its window reopened. "Window reopened" is proven by the process's `/proc` exe path, its socket on the Wayland compositor and the daemon listing its pid as a client named `kori`, not by a capture: GPUI exposes no accessibility tree and the session refuses desktop capture. "Onboard safe" stayed active throughout (firmware Kraken Base 2.0.0, RGB Controller 1.5.0), and the original flat install was restored byte for byte.*

#### US-012: Measure the daemon restart on real hardware
**Description:** As the maintainer, I want the daemon restart measured on the owned Kraken before the restart is built on it, so that the validation window and the safety of a restart rest on measurement.

**Priority:** P0
**Dependencies:** None

**Acceptance Criteria:**
- [x] Given `korid` running with a cooling program active, when `systemctl --user restart korid` is issued 10 times, then the time from each call to a successful `korictl version` is recorded.
  - *`scripts/measure-restart.sh`, run on 2026-12-04 against the owned Kraken (Kraken Base firmware 2.0.0, RGB Controller 1.5.0) with "Onboard safe" active. A first run restarting back to back had its fifth restart refused ("start of the service was attempted too often": `StartLimitBurst=5` in `StartLimitIntervalSec=10s`) and left `korid` stopped until it was started again by hand within the minute. The script now spaces restarts by 4 s and, on a refused restart, clears the limit and starts the daemon again before stopping; `restart` calls `ResetFailedUnit` before a rollback restart for the same reason.*
- [x] Given those 10 times, when the run ends, then their median and maximum are recorded.
  - *Median 913.5 ms, maximum 954 ms.*
- [x] Given each restart, when `korictl telemetry` is read before and after, then the pump and fan readings of both reads are recorded.
  - *"After" is the first Kraken sample the new daemon takes after the restart call, waited for up to 10 s.*
- [x] Given a channel reading zero after a restart where it read non-zero before, when recorded, then the result file's `restart_safe` is `false`.
  - *A restart that never answers also makes it `false`. Every recorded pair kept the pump near 2 950 rpm and the fan near 1 750 rpm.*
- [x] Given the run, when it ends, then `docs/update-restart-validation.json` records the firmware, the Kori version and every measurement.
- [x] Given a maximum of at most 10 s, when the file is written, then its `validation_window_s` is 20.
- [x] Given a maximum above 10 s, when the file is written, then its `validation_window_s` is twice the maximum, rounded up to a whole second.
  - *Computed by the script's `jq` program; the branch is not exercised by this run's 954 ms maximum.*
- [x] Given the run, when it ends, then `korictl status` shows the cooling program that was active before it started.
  - *Recorded as `active_profile` before and after ("Onboard safe" both) and `cooling_unchanged: true`, the committed program compared whole.*

#### US-010: Apply and restart from the new `kori-update`
**Description:** As the operator, I want one restart action to switch to the installed version, restart `korid`, and reopen the window only once the daemon proves it runs that version, so that I never end with a window and a daemon from different releases.

**Priority:** P0
**Dependencies:** Blocked by US-007, US-009, US-012

**Acceptance Criteria:**
- [ ] ~~Given a restart request, when the window spawns the orchestrator, then it uses the `orchestrator` path from the last `downloaded` event, or the stable `kori-update` path when there is none.~~ **Moved to US-019** (1.8, decided 2026-12-04): the window holds no update state before US-015, so a spawn written now would have no caller.
- [ ] ~~Given that spawn, when it happens, then its arguments are `restart --wait-pid <window pid>`, followed by `--apply <version>` when the state is `Ready` with route `self`.~~ **Moved to US-019.**
- [ ] ~~Given that spawn, when the window exits, then the orchestrator keeps running, because it was started in its own process group.~~ **Moved to US-019.**
- [x] Given `restart --wait-pid`, when it starts, then it waits for that process to exit through `pidfd_open` for at most 10 s.
  - *A PID that no longer exists counts as exited. `restart.rs` unit tests hold both ends: a process that exits after 0.3 s is waited for 0.3 s, and one that does not is given up on at the limit.*
- [x] Given the wait ends, when the orchestrator logs, then the log carries the observed wait in milliseconds.
  - *The log is `$XDG_STATE_HOME/kori/update.log`, also echoed on stderr: the window that spawned the orchestrator has exited, so its pipes may lead nowhere. `update.json` keeps the same figure as `waited_ms`.*
- [x] Given `--apply <version>`, when the window has exited, then the US-009 switch runs before anything else is restarted.
- [x] Given the user unit's `NeedDaemonReload` is true, when the switch is done, then the systemd Manager's `Reload` is called over the session bus.
  - *Read with property caching off, so the value is the one after `apply` rewrote the unit. Removing the call was verified to fail the test.*
- [x] Given the daemon is restarted, when it happens, then `RestartUnit("korid.service", "replace")` is called over the session bus, and no subprocess is started for it.
  - *Through zbus 5.19, already in the graph through GPUI. The new daemon is told from the old one by the unit's `MainPID`, not by its version: an old daemon answering in the instant before systemd stops it would otherwise pass for a new one reporting the old version.*
- [x] Given the crate's compiled-in validation window, when a test reads `docs/update-restart-validation.json`, then the two values are equal.
  - *`VALIDATION_WINDOW` in `crates/update/src/restart.rs`, 20 s. A debug-only `KORI_UPDATE_TEST_VALIDATION_MS` shortens it for the tests of a daemon that never answers; a release binary neither reads nor contains it.*
- [x] Given `Hello` succeeds with `daemon_version` equal to the orchestrator's version within that window, when validation ends, then the stable-path `kori` is launched without a shell and `update.json` records `outcome: ok`.
  - *Launched with `execve` on the stable path, in its own process group, stdio detached. Every outcome launches it, a failed `apply` included, except a terminal `rollback`. The final event is `restarted`, exit 0 for `ok` and `daemon_unmanaged` and 1 otherwise; a failed `apply` ends instead with its own `failed` event, exit 1, and records no outcome (see Open Questions). `update.json` keeps the outcome and, since the review of 1.8, the `root_command` of a changed device rule, because the `restarted` line goes to a window that has exited.*
- [x] Given `korid.service` not loaded or not active, or no reachable session bus, when `restart` runs, then no process is signalled.
- [x] Given the same condition, when `restart` ends, then `kori` is launched and `outcome: daemon_unmanaged` is recorded.
  - *With `reason` `no_session_bus`, `unit_not_loaded` or `unit_not_active`. A staged version is still applied: the operator restarts the daemon they run by hand.*
- [x] Given `daemon_version` still different after the restart, when validation ends, then no second restart is attempted and `outcome: version_mismatch` records both versions.
  - *As `expected_version` and `daemon_version`. A daemon that refuses this release's protocol is the same case, with `reason: unsupported_protocol` and no version to record. A new daemon that answers is kept even on a tarball update: rolling back is for a daemon that does not answer (US-011).*
- [x] Given the arguments `restart --wait-pid <pid> [--apply <version>]`, when a test parses them, then they are accepted unchanged, pinning them as a contract between versions.
  - *`command.rs` spells the words out rather than building them from the parser, and refuses any other order.*

#### US-011: Roll a tarball update back automatically
**Description:** As the operator, I want a tarball update whose daemon fails to start to return to the previous version on its own, so that an update never leaves my cooling without its daemon.

**Priority:** P0
**Dependencies:** Blocked by US-010

**Acceptance Criteria:**
- [x] Given `method: tarball` and no `Hello` with the new version within the validation window, when validation fails, then `current` is switched back to the `from` version in `update.json`.
  - *"No `Hello` with the new version" is read as no new daemon process answering at all; one that answers another version is US-010's `version_mismatch`. Only a switch this run made is undone: `restart` without `--apply` has nothing to go back to and records `daemon_failed`. The previous version's unit is written back too.*
- [x] Given the switch back, when it completes, then `korid` is restarted and the stable-path `kori` is launched.
  - *After `ResetFailedUnit`, so the start limit US-012 ran into cannot refuse the restart onto the previous version.*
- [x] Given the rollback, when it completes, then `update.json` records `outcome: rolled_back` with `from`, `to` and the failure reason.
- [x] Given the rollback, when it completes, then the failed version's directory remains.
- [x] Given the failed version's directory, when the next `apply` succeeds, then it is deleted.
  - *`update.json` keeps it as `failed_version` until then.*
- [x] Given `method: deb` or `rpm` and a failed validation, when it ends, then no file is changed, `kori` is launched, and `outcome: daemon_failed` is recorded.
- [x] Given a working daemon and a previous version present, when `kori-update rollback` runs from a terminal, then `current` is switched to the previous version and `korid` is restarted.
  - *The previous version is the newest installed one below the live one. The window is not launched: it may be what misbehaves. The event is `rolled_back`, and `update.json` records the undone update with `reason: operator`, so the version left is removed by the next `apply`.*
- [x] Given no previous version directory, when `kori-update rollback` runs, then nothing changes and it exits non-zero with reason `no_previous_version`.

---

### EP-004: System packages through PackageKit

A `.deb` or `.rpm` install updates from the window: Kori downloads and verifies the package, and PackageKit installs it after the operator authenticates.

**Definition of Done:** two runs on Fedora 45:
- From the window, an `.rpm` install of N reaches N+1 through one polkit prompt and US-010's restart, and `korictl version` reports N+1 for the client and the daemon.
- With `packagekit.service` stopped, the same click copies a `sudo dnf install <path>` command, and that command installs N+1 when run.

*1.11: the window has no spawn before US-019 (moved there from US-010 in 1.8), so both runs go through the commands the window will run, from a terminal: `kori-update download --package`, `install`, then `restart --wait-pid <pid>`; the click itself is proven by EP-005. "Stopped" is read as masked: `packagekit.service` is D-Bus activated, so the first call restarts a stopped one, which `systemctl stop` cannot prevent; `systemctl mask packagekit` makes activation fail. `crates/update/tests/package.rs` proves both answers against a private system bus on which the test plays PackageKit. The run on the development machine needs the administrator password and a feed signed with a key the binary trusts, so it is left to the operator.*

*1.13: both runs proven on the development machine on 2026-12-05, recorded in `docs/packagekit-update-dod.json`. N = 0.1.1 and N+1 = 0.1.2 (a copy whose version alone was raised) were built from this branch and packaged with the pinned nfpm; N+1's `SHA256SUMS` was signed with the release key and served on loopback through `KORI_UPDATE_FEED_URL`. Run 1: `download --package` then `install` ended `installed` after one polkit prompt, `restart --wait-pid` ended `ok` with korid answering 0.1.2 after 735 ms and the window reopened from `/usr/bin/kori`, and `korictl version` reported 0.1.2 for both. A first `install` attempt, its prompt answered, had ended `failed` (`packagekit`, code 16, "Transaction failed: ") from dnf5 with no cause logged; it is recorded, not hidden, under Open Questions. Run 2: with `packagekit.service` masked, `install` answered `manual` without a transaction, and the printed command, run unchanged in a terminal, installed 0.1.2 (exit 0). "Onboard safe" stayed active throughout (Kraken Base bcdDevice 0200, RGB Controller 0105), and the original install (kori-0.1.0-1 and the flat `~/.local/bin/korid` unit) was restored.*

#### US-013: Prove PackageKit can read a package from the user cache
**Description:** As the maintainer, I want a simulated `InstallFiles` run on an `.rpm` stored under `~/.cache/kori/` before the install route is built, so that assumption A3 is settled by a recorded result.

**Priority:** P0
**Dependencies:** None

**Acceptance Criteria:**
- [x] Given the published 0.1.1 `.rpm` copied to `$XDG_CACHE_HOME/kori/updates/0.1.1/`, when `InstallFiles` is called with the SIMULATE flag (`1 << 2`) through `busctl`, then the `Finished` exit value and any `ErrorCode` are recorded.
  - *Through one D-Bus connection (`scripts/probe-packagekit.py`, GLib's Gio) instead of `busctl`: PackageKit binds a transaction to the connection that created it, and each `busctl call` opens its own, so `SetHints` was refused with "sender does not match (:1.213 vs :1.212)". Run on 2026-12-05 (PackageKit 1.4.1, dnf5, SELinux enforcing, digest checked against the release's `SHA256SUMS`): `Finished` exit 1 (success), no `ErrorCode`.*
- [x] Given the same file under `$XDG_RUNTIME_DIR/kori/updates/0.1.1/`, when the same call is made, then its result is recorded.
  - *Exit 1, no `ErrorCode`.*
- [x] Given each run, when it ends, then the AVC denials logged during it (`ausearch -m avc -ts recent`) are recorded.
  - *Read from the journal (`journalctl _TRANSPORT=audit --grep AVC` since the run started): `ausearch` reads `/var/log/audit`, which only root opens, and the journal carries the same records to the operator. None was logged.*
- [x] Given both runs, when they end, then `docs/packagekit-install-files-probe.json` records each location's result and `staging_dir`: the first location that succeeded, or `none` when both failed.
  - *`staging_dir` is `$XDG_CACHE_HOME/kori/updates`.*

#### US-014: Install a verified package through PackageKit
**Description:** As an operator who installed Kori from a `.deb` or `.rpm`, I want the update button to install the verified package through my system's software service, so that I enter my password once and never paste a command.

**Priority:** P0
**Dependencies:** Blocked by US-008, US-013

**Acceptance Criteria:**
- [x] Given `route: packagekit`, when `download --package` runs, then it fetches the `.deb` or `.rpm` named in the verified manifest into the compiled-in package staging directory, with US-008's streaming, digest check and size cap.
  - *`crates/update/src/package.rs::download`, through `stage::receive`; it records the file and its digest under `package` in `update.json`, and `downloaded` carries it as `package`, with `orchestrator` the stable `/usr/bin/kori-update` the install replaces in place. On any other route the event is `failed` with the new reason `not_package_install`, before any request.*
- [x] Given the compiled-in package staging directory, when a test reads `docs/packagekit-install-files-probe.json`, then it equals that file's `staging_dir`.
  - *`package::STAGING`, held by `the_compiled_staging_directory_is_the_one_the_probe_recorded`.*
- [x] Given a compiled-in staging directory of `none`, when `install` runs, then the event is `manual` without any D-Bus call.
  - *`none` is reached in a test through the debug-only `KORI_UPDATE_TEST_PACKAGE_STAGING`, as the other hooks: a release binary neither reads nor contains it. The package then waits in the cache, which the command installs from as root.*
- [x] Given a verified file, when `kori-update install` runs, then it calls `CreateTransaction` on the system bus.
  - *"Verified" is checked again first: the digest recorded at download is recomputed, and a file changed since is deleted and refused with `digest_mismatch` before any call.*
- [x] Given the new transaction, when it is configured, then `SetHints(["interactive=true"])` is called on it.
- [x] Given the configured transaction, when it runs, then `InstallFiles(0, [<absolute path>])` is called.
- [x] Given `Percentage` changing to a value from 0 to 100, when observed, then one progress line with that percent is printed.
  - *Read from `org.freedesktop.DBus.Properties.PropertiesChanged` on the transaction, which is how packagekitd 1.4.1 announces every property (observed during US-013's run).*
- [x] Given `Percentage` 101, when observed, then `{"schema":1,"event":"progress","percent":null}` is printed.
- [x] Given `Finished` with exit SUCCESS (1), when received, then the event is `installed` and the cached file is deleted.
- [x] Given the operator dismisses the polkit prompt, when the transaction ends, then the event is `cancelled` and the cached file is kept.
  - *A dismissed prompt is `ErrorCode` `not-authorized` (48) then `Finished` failed (`pk-transaction.c` 1.4.1, lines 2720-2732); `transaction-cancelled` and a `Finished` exit CANCELLED read the same. `cancelled`, `manual` and a PackageKit `failed` exit 1: nothing was installed.*
- [x] Given any other `ErrorCode`, when received, then the event is `failed` with the PackageKit code and details.
  - *`{"event":"failed","reason":"packagekit","code":<PkErrorEnum>,"details":…}`.*
  - *1.12: a signal counts only from the unique name that owns `org.freedesktop.PackageKit` when the transaction is created, filtered by the bus and again on receipt (`a_finished_signal_from_another_peer_is_ignored`). That owner leaving the bus before `Finished` is `failed` with `reason: packagekit` and no `code` (`packagekit_leaving_the_bus_mid_transaction_is_failed`). Both tests were run red against the unfixed path: the first reported `installed`, the second never returned.*
- [x] Given no `org.freedesktop.PackageKit` on the system bus, when `install` runs, then the event is `manual` with `sudo dnf install <path>` for `rpm` or `sudo apt install <path>` for `deb`.
  - *The path is single-quoted when it holds a character a shell reads.*
- [x] Given a backend whose `Roles` lack install-files, when `install` runs, then the event is `manual`.
- [x] Given only `org.freedesktop.packagekit1.Transaction` available, when `install` runs, then the event is `manual`.
  - *Detected by reading `Roles` on the 1.x interface, which such a daemon does not have.*

---

### EP-005: The sidebar update button

The window shows the update state in one button beside the Settings gear, drives `kori-update` from it, and offers a restart whenever the running processes are stale.

**Definition of Done:** each of the ten states of US-015 is reachable in the window against a fixture feed, and is captured under `docs/screenshots/` as the UI quality gates require. The flow from a check to the restart completes by keyboard alone.
  - *1.14: the ten states were reached in the release binary with a stand-in `kori-update` beside it and captured as `docs/screenshots/update-*.png`, with the confirmation, Ready at 1280x720, at 200% and under X11; the keyboard run is `the_flow_from_a_check_to_the_restart_completes_by_keyboard`.*

#### US-015: Update state model and updater process
**Description:** As the window, I want a pure state machine fed by `kori-update`'s JSON lines, so that the button's state is always derived from the updater and testable without a display.

**Priority:** P0
**Dependencies:** Blocked by US-003, US-007

**Acceptance Criteria:**
- [x] Given the reducer, when unit tests feed each event to each state, then each row of Update State Transitions yields its listed next state, and any pair absent from the table leaves the state unchanged.
  - *1.14: three rows added to the table (see the note under it). `available` carries no route, so the window takes the route from `status` (`crates/app/src/update/mod.rs`, `route_of`).*
- [x] Given `kori-update` running, when the window waits for it, then its stdout is read off the UI thread.
- [x] Given `kori-update` running for 5 s in a test, when frame timestamps are compared, then no gap exceeds 100 ms (L6).
- [x] Given a line with an unknown `event`, or a `schema` other than 1, when parsed, then it is logged and the state does not change.
- [x] Given `kori-update` absent from the stable path, when the window starts, then the state is `Unavailable` with reason "The updater is not installed."
- [x] Given `kori-update` exiting non-zero without a final event, when it ends, then the state is `Failed` with the step's context and reason `updater_crashed`.
- [x] Given `auto_check` on, when the window starts and then every hour while it stays open, then `kori-update check --if-due` runs.
  - *1.14: a due check does not turn the button to `Checking`; it moves the state only when it brings a result, so a `skipped` run leaves nothing on screen.*

#### US-016: Stale detection and restart outcomes
**Description:** As the operator, I want the window to notice when it or the daemon no longer matches the installed version, and to tell me how the last restart went, so that a terminal upgrade or a rollback never goes unnoticed.

**Priority:** P0
**Dependencies:** Blocked by US-015, US-010

**Acceptance Criteria:**
- [x] Given `Hello.daemon_version` different from the window's `CARGO_PKG_VERSION`, when the link reports it, then the state becomes `RestartNeeded`.
- [x] Given an `unsupported_protocol` refusal from the daemon, when the link reports it, then the state becomes `RestartNeeded`.
- [x] Given the canonical stable `kori` path resolving to a file other than the target of `/proc/self/exe`, when checked at start and after each `installed` event, then the state becomes `RestartNeeded`.
- [x] Given `method: source`, when the window starts, then the path comparison is skipped and only the version comparisons apply.
- [x] Given `update.json` holding an outcome not yet shown, when the window starts, then that outcome's message appears once in the button's tooltip and the outcome is marked shown.
  - *1.14: the outcome reaches the window through an additive `last_outcome` field of `status`, and the "shown" mark is a file the window owns, `$XDG_STATE_HOME/kori/update-seen`, so `update.json` keeps one writer. Sentences added for `ok` and `version_mismatch`, which Edge Cases has no row for.*
  - *1.15: a `rolled_back` the operator asked for (`kori-update rollback`, reason `operator`) reads "Kori was rolled back to {v}.", not the failed-update row.*
- [x] Given an outcome already marked shown, when the window starts again, then it does not appear.

#### US-017: Render the button in the rail footer
**Description:** As the operator, I want an icon button beside the Settings gear whose glyph shows the update state, so that I see at a glance whether Kori is current and what one click will do.

**Priority:** P0
**Dependencies:** Blocked by US-015

**Acceptance Criteria:**
- [x] Given the rail footer (`crates/app/src/shell.rs:730-738`), when rendered, then the update button sits immediately before the Settings gear on the same row.
- [x] Given the button, when measured on a capture at 100%, then it is `RAIL_BUTTON` square with `RAIL_BUTTON_RADIUS` corners, like the gear.
- [x] Given hover, when the pointer enters the button, then it takes the gear's wash (`TEXT.alpha(NAV_WASH)`).
- [x] Given `Idle`, `UpToDate` or `Failed { context: check }`, when rendered, then the glyph is `refresh` at `RAIL_BUTTON_GLYPH` in `TEXT_MUTED`.
- [x] Given `Checking`, when rendered, then the `refresh` glyph rotates continuously.
- [x] Given `Checking` with reduced motion requested by the desktop, when rendered, then the glyph does not rotate.
- [x] Given `Available` or `Failed { context: download }`, when rendered, then the glyph is `download` with a dot at its top-right corner.
- [x] Given `Downloading` or `Installing` with a percent, when rendered, then a ring at the button's size fills to that percent around the `download` glyph.
- [x] Given `Downloading` or `Installing` with a `null` percent, when rendered, then the ring is a rotating arc.
- [x] Given `Ready`, `RestartNeeded` or `Failed { context: install }`, when rendered, then the glyph is `rotate-cw` with a check badge at its bottom-right corner.
  - *1.14: the Tabler glyph is named `rotate-clockwise`; `rotate-cw` is Lucide's name for the same drawing.*
- [x] Given `Unavailable`, when rendered, then the button is `ControlState::Disabled { reason }`.
- [x] Given the dot, the badge and the ring, when the contrast test runs over `theme.rs`, then each meets the threshold the test already applies to glyphs.
- [x] Given each new glyph SVG under the app assets, when `REUSE.toml` is read, then an annotation names the SVG's upstream copyright and licence.

#### US-018: Tooltip copy per state
**Description:** As the operator, I want the tooltip to say what the button will do or what went wrong, so that the glyph is never the only signal.

**Priority:** P0
**Dependencies:** Blocked by US-017

**Acceptance Criteria:**
- [x] Given `Idle`, when the tooltip shows, then it reads "Check for updates".
- [x] Given `Checking`, when the tooltip shows, then it reads "Checking for updates…".
- [x] Given `UpToDate { detail: none }`, when the tooltip shows, then it reads "Kori is up to date".
- [x] Given `UpToDate { detail: no_release }`, when the tooltip shows, then it reads "No signed release is available yet."
- [x] Given `Available`, when the tooltip shows, then it reads "Update {v} ready to download".
- [x] Given `Available { route: notify }`, when the tooltip shows, then it reads "Update {v} is available. Click to open the release page."
- [x] Given `Downloading`, when the tooltip shows, then it reads "Downloading update ({p}%)".
- [x] Given `Installing`, when the tooltip shows, then it reads "Installing update ({p}%)".
  - *1.14: with a `null` percent both read "Downloading update…" and "Installing update…", rather than a made-up number.*
- [x] Given `Ready`, when the tooltip shows, then it reads "Update {v} downloaded. Click to restart and install."
- [x] Given `RestartNeeded`, when the tooltip shows, then it reads "Restart to finish update".
- [x] Given `Failed` or `Unavailable`, when the tooltip shows, then it reads the message of the matching row in Edge Cases & Error States.
  - *1.14: failures the table has no row for read "Could not download {v}. Click to retry.", "The system could not install {v}. Click to retry." and, for `updater_crashed`, "The updater stopped before it finished. Click to retry."*

#### US-019: One click, one action
**Description:** As the operator, I want each click to perform the action its state names, with a confirmation before any restart, so that nothing restarts my cooling daemon by surprise.

**Priority:** P0
**Dependencies:** Blocked by US-016, US-018, US-010, US-011, US-014

**Acceptance Criteria:**
- [x] Given `Idle`, `UpToDate` or `Failed { context: check }`, when clicked, then `kori-update check` runs.
- [x] Given `Available { route: self }` or `Failed { context: download }`, when clicked, then `kori-update download` runs.
- [x] Given `Available { route: packagekit }`, when clicked, then `kori-update download --package` runs.
- [x] Given that package download, when it ends with `downloaded`, then `kori-update install` runs.
- [x] Given `Available { route: notify }`, when clicked, then `cx.open_url` opens `https://github.com/arthjean/kori/releases/tag/v{v}`.
- [x] Given `Ready` or `RestartNeeded`, when clicked, then a confirmation titled "Restart Kori to finish the update?" opens.
- [x] Given that confirmation, when shown, then its body reads "The window closes and the background service restarts on {v}."
- [x] Given that confirmation, when shown, then its buttons are "Restart" and "Not now".
- [x] Given "Restart" chosen in state `Ready` with route `self`, when the hand-off runs, then it passes `--apply <version>`.
- [x] Given "Restart" chosen in state `RestartNeeded`, when the hand-off runs, then it passes no `--apply`.
- [x] Given a restart request, when the window spawns the orchestrator, then it uses the `orchestrator` path from the last `downloaded` event, or the stable `kori-update` path when there is none.
  - *Moved from US-010 in 1.8, with the two below: this story is the first with a caller for the spawn.*
- [x] Given that spawn, when it happens, then its arguments are `restart --wait-pid <window pid>`, followed by `--apply <version>` when the state is `Ready` with route `self`.
- [x] Given that spawn, when the window exits, then the orchestrator keeps running, because it was started in its own process group.
- [x] Given "Not now", Escape or a click outside, when the confirmation closes, then no process is spawned.
- [x] Given `Checking`, `Downloading` or `Installing`, when clicked, then no process is spawned.
- [x] Given a `manual` event, when received, then the command is on the clipboard and the tooltip shows it.
- [x] Given focus on the button, when Enter or Space is pressed, then the click action for the current state runs.
- [x] Given Tab from the last rail destination, when pressed, then focus lands on the update button before the gear.
  - *1.14: the next stop after the button is "Restart Kori" inside the popover keyboard focus opened, then the gear, as in t3code. The confirmation opens with focus on "Not now" and keeps Tab between its two buttons.*

#### US-020: Versions and release notes popover
**Description:** As the operator, I want the button to show which versions are running and what the new release changes, so that I can decide when to update without opening a browser.

**Priority:** P1
**Dependencies:** Blocked by US-017, US-004

**Acceptance Criteria:**
- [x] Given `kori-update notes <version>`, when it runs, then it downloads `RELEASE-NOTES.md` from that release and prints its text only if its SHA-256 matches the verified manifest.
  - *1.14: `notes` serves only the latest release; any other version is `failed: not_latest`.*
  - *1.15: `notes` does not take the run lock (it writes nothing). Holding it made the download or the restart clicked right after the popover opened answer `busy` (`tests/notes.rs`, `notes_run_beside_another_run_holding_the_lock`).*
- [x] Given a notes digest mismatch or a file larger than 64 KiB, when `notes` runs, then the event is `failed` and no text is printed.
- [x] Given keyboard focus on the button, or a pointer resting on it for 150 ms, when either settles, then a popover opens above the button.
  - *1.14: the popover replaces the tooltip: it carries the US-018 sentence on its first line, as t3code disables its tooltip while the release notes popover is open.*
- [x] Given the popover, when open, then it shows "Window {v}" and "Service {v}", or "Service not connected".
- [x] Given `Available` or `Ready`, when the popover opens, then it shows the verified notes as plain text, with no markup interpreted.
- [x] Given notes that are missing or refused, when the popover opens, then it shows the versions only.
- [x] Given the popover, when open, then it offers "Restart Kori", which opens the US-019 confirmation even with no update pending.
  - *1.15: not while `Checking`, `Downloading` or `Installing`: the orchestrator takes the run lock first and answers `busy` to a window already gone. A restart confirmed while the window's own daily check holds the lock waits for it to end, saying "Restarting once the update check ends…" (`a_restart_waits_for_the_lock_the_window_itself_holds`).*
- [x] Given Escape inside the popover, when pressed, then it closes and does not reopen until focus leaves and returns.

#### US-021: Settings and the network promise
**Description:** As the operator, I want a setting that turns on the daily check, and Settings to describe the network behavior accurately, so that the promise I read matches what Kori does. The story also updates three documents:
- the zero-network line of `AGENTS.md`, which names `kori-update` as the only binary that opens a socket, and only on an operator action or the opt-in daily check;
- the Workspace shape of `AGENTS.md`, which gains `crates/update`;
- `docs/releasing.md`, which describes key rotation through `kori-release-next.pub`.

**Priority:** P0
**Dependencies:** Blocked by US-015

**Acceptance Criteria:**
- [x] Given Settings > Service, when shown, then an "Updates" block holds a segmented control labelled "Check for updates" with the options "Manually" and "Daily".
- [x] Given that control, when shown, then its value is the one `kori-update config` prints.
- [x] Given a choice in that control, when made, then `kori-update config --auto-check on|off` runs.
- [x] Given `kori-update` absent, when Settings shows the control, then it is `ControlState::Disabled { reason }`.
  - *1.14: with no updater installed the Network fact reads "No network request, no listening TCP or UDP socket.", since nothing can check.*
- [x] Given a failed write of the setting, when it occurs, then the control shows its previous value and the reason.
- [x] Given "Manually", when the Network fact (`settings.rs:69-72`) is shown, then it reads "No network request unless you check for updates. No listening TCP or UDP socket."
- [x] Given "Daily", when the Network fact is shown, then it reads "One check a day with GitHub for a signed release. No listening TCP or UDP socket."

## Open Questions

- **Debian and Ubuntu (A4).** Whether aptcc's `InstallFiles` accepts a local unsigned `.deb` is unverified. If it does not, those installs fall back to the copied command. Settling it needs a Debian or Ubuntu desktop session; no story waits on it.
- **PackageKit's next interface.** `main` replaces paths with file descriptors under `org.freedesktop.packagekit1`. Once a distribution ships it, a follow-up story adds descriptor passing; US-014 reports `manual` until then.
- **Key custody.** Where the minisign secret key and its passphrase are backed up is the operator's decision, outside this repository. A leaked key lets an attacker sign a release until a rotation through `kori-release-next.pub` ships. No story can validate custody, so it is recorded here rather than as an assumption.
- **Signing isolation (EP-001 review).** The `build` job compiles the whole dependency graph and then receives `MINISIGN_SECRET_KEY` and `MINISIGN_PASSWORD` in the same job, which also holds `id-token: write`. A compromised build script could leave a process that reads the key from the signing step. Moving signing and attestation into a job that only downloads the artifact, rechecks its digests and signs closes that; it needs a rehearsal with the secrets to prove.
- **One release per check (EP-001 review).** `check` resolves `releases/latest/download/` twice, once per file. A publication landing between the two requests pairs the signature of N with the manifest of N+1 and reports `refused: bad_signature` on a healthy release. Fetching `SHA256SUMS` from the tag path the signature's redirect named would close it, but changes US-002's request criterion.
- **The orchestrator of a legacy install (EP-002 review). Decided 2026-12-04 (1.8):** `download` moves a legacy install into the versioned layout first, under the lock and at the running version, once a newer release is known and before its tarball is fetched. `kori --version` does not change, every stable path becomes a link through `current`, and the staged orchestrator then detects a tarball install (`tests/apply.rs`, `download_adopts_a_legacy_install_so_its_orchestrator_can_apply`). This bends US-008's "nothing live changes" for that one case: the bytes run stay the same, the paths to them do not.
- **A failed `apply` inside `restart` (EP-003 review).** `restart --apply` that cannot switch (`not_staged`, `no_space`, `io`) relaunches the window and prints `failed`, but writes no `outcome` to `update.json`. The reopened window therefore finds nothing to show and offers the same restart again. Recording it as an outcome (for example `apply_failed` with the failure as `reason`) needs a message in Edge Cases & Error States, so it is left to US-016's design rather than added to the contract here.
- **The lock table test runs in-process (EP-003 review).** `every_locked_command_is_busy_while_another_run_holds_the_lock` in `crates/update/src/main.rs` calls `execute` with the test's own environment. If a regression dropped the lock from `restart`, the sample `restart --wait-pid 4242` would reach the developer's real session bus and restart the real `korid` once (a restart US-012 measured as safe) before the test failed. Running that table through the binary with a cleared environment, as `tests/restart.rs` does, would close it.
- **The device rule is compared byte for byte (EP-003 run).** On the development machine, `/etc/udev/rules.d/70-kori.rules` differs from the shipped rule only in three comment lines, so every `apply` carried the five root commands although the rule grants the same access. Comparing the rule without comments, or the rules alone, would spare the operator a needless `sudo`; byte equality is the safe direction, so it stays until decided.
- **`kori --version` does not exist (EP-003 run).** The window has no `--version` flag: run that way, it opens a window. EP-002's Definition of Done reads the version through it, and its tests pass because they stand a script in for `kori`. The EP-003 run identified the window by its executable path instead. Adding the flag, or rewording that DoD to `korictl version`, settles it.
- **A package swapped between the check and the install (EP-004 review).** `install` recomputes the digest, then hands packagekitd a path in a directory the operator's own account can write, and the digest it compares with is the one `update.json` recorded, a file the same account writes too. A process running as the operator can therefore swap the file, or rewrite the record, after the check, and the polkit prompt the operator answers for "the Kori update" installs it as root. Every update route shares this trust in the operator's own account; passing a descriptor instead of a path, which PackageKit's `packagekit1` interface takes, would close the window between check and open. Recorded rather than fixed, because no 1.4 call accepts a descriptor.
- **Packages left in the cache (EP-004 review).** A package whose version is no longer above the running one (the operator upgraded from a terminal) is refused as `not_staged` but neither deleted nor forgotten, and a newer `download --package` replaces the record without removing the older version's directory. Each costs about 11 MB under `$XDG_CACHE_HOME/kori/updates/` until removed by hand. Pruning them belongs with the leftover sweep, which today removes only `.partial` files.
- **A PackageKit install that fails once with no cause (EP-004 run).** The first real `install` of the Definition of Done obtained authorization, then dnf5's transaction run failed in 528 ms with an empty problem list (`TRANSACTION_ERROR` "Transaction failed: "); the identical second attempt, after packagekitd restarted, succeeded. That packagekitd had started while the `dnf` transaction installing N was still running its triggers, so the likeliest cause is a stale view of the rpm database, but dnf5 logs the run result at debug level only and it was not captured. `kori-update` reported it as specified and kept the package, so a retry works; the window's `Failed { install }` tooltip (US-018) is where to say so. Whether to retry once on code 16 is left until the cause is reproduced.
- **`/usr/lib/kori/` outlives the package (EP-004 run, US-005).** The `.rpm` lists `/usr/lib/kori/install-method` but not its directory, so removing or downgrading below 0.1.1 leaves an empty `/usr/lib/kori/` behind (`rpm -qf` names no owner). A `type: dir` entry in `packaging/nfpm.yaml` would make the package own it; the `.deb` likely behaves the same and is unchecked.
- **A restart outcome marked shown before it is seen (EP-005 review).** The window marks the outcome shown as soon as `status` reports it, and shows it as the popover's first line until the next action. A window closed without the popover ever opening loses it, a rollback included. Marking it when the popover first opens, or drawing a mark on the button while it waits, would close that.
- **Every refusal reads as a bad signature (EP-005 review).** The window shows "The release signature did not verify. Nothing was installed." for every `refused`, whose reasons include `too_large`, `bad_manifest` and `version_mismatch`, as Edge Cases maps the event. The statement "nothing was installed" stays true; the cause named can be wrong.
- **Prerelease tags (EP-001 review).** `release.yml` accepts a `1.3.0-rc.1` tag and publishes it without `--prerelease`, so it would become `latest` and every stable install would be offered it. Passing `--prerelease` for a version holding `-` keeps prereleases out of the feed.

## Files NOT to Modify

- `crates/app/src/offline.rs`: the window keeps refusing every HTTP request; the updater lives in another process.
- `packaging/systemd/korid.service`, `RestrictAddressFamilies=AF_UNIX` line: the kernel-enforced guarantee for `korid` stays.
- `crates/hardware-linux/src/control.rs`, `rgb.rs`, `lcd.rs`, `gates.rs`: the only hardware write paths and their gates. This feature writes no hardware.
- `crates/daemon/src/cooling.rs`, `lighting.rs`, `display.rs`: the serialized writers. A restart goes through the existing SIGTERM shutdown, not through them.
- `crates/core/src/profile.rs`, `ALLOWLIST` in `crates/core/src/lib.rs`, and every `VALIDATED_FIRMWARE` list: safety floors and evidence-backed gates.
- `crates/core/src/ipc.rs` and `docs/protocol.schema.json`: this feature changes no protocol.
- `docs/*-write-probe-*.json` and `docs/capability-record.json`: recorded hardware evidence.
[/PRD]
