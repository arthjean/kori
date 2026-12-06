<!--
SPDX-FileCopyrightText: 2026 Arthur Jean
SPDX-License-Identifier: GPL-3.0-or-later
-->

# Releasing

What a release is, in what order it happens, and what is deliberately not
automated.

## What ships

One tag produces six files, all x86_64:

| Artifact | Reaches |
|---|---|
| `kori_<version>-1_amd64.deb` | Debian, Ubuntu, Mint, Pop!\_OS, elementary |
| `kori-<version>-1.x86_64.rpm` | Fedora, RHEL and rebuilds, openSUSE, Mageia |
| `kori-<version>-x86_64-linux.tar.gz` | everything else, including a machine where no package should be installed at all |
| `RELEASE-NOTES.md` | the `CHANGELOG.md` section of this version, which `kori-update` shows before an update |
| `SHA256SUMS` | the digests of the five files above it, which the attestation is issued over |
| `SHA256SUMS.minisig` | the minisign signature over `SHA256SUMS` that `kori-update` checks, with the trusted comment `kori <version>` |

Arch is served by `packaging/aur/PKGBUILD`, which consumes the tarball above.
The `.deb` and the `.rpm` both come from `packaging/nfpm.yaml`, and everything
in them comes from `dist/root`, which `packaging/stage.sh` writes.

Every artifact carries the same four binaries: `kori`, `korid`, `korictl` and
`kori-update`. `packaging/stage.sh` refuses to stage a layout missing any of
them, and `packaging/check-linked-libraries.sh` refuses a `korictl` or a
`kori-update` whose ELF `NEEDED` list names a GUI, Vulkan, font or NVIDIA
library, because the command line and the updater have to start on a machine
with no display stack at all. The `.deb`, the `.rpm` and the AUR package also
install `/usr/lib/kori/install-method`, holding `deb`, `rpm` or `aur`, which is
how `kori-update` knows a package manager owns the files.

The tarball also carries a `VERSION` file, which `install.sh` reads to name the
directory it installs into. A tarball install is versioned: each release lives
in `<prefix>/lib/kori/<version>/`, `<prefix>/lib/kori/current` is a relative
link to one of them, and every stable path (`<prefix>/bin/kori*`, the desktop
entry, the icon, the metainfo) is a relative link through `current`. One
`rename(2)` of that link is how `kori-update apply` switches every file at once
and keeps the previous version to go back to. `install.sh` turns an earlier
flat install into this layout, and moves `current` last, so a failed install
over a versioned one leaves the previous version live. Over a flat install,
which has no `current` to keep, `current` names the new version before any
link reaches through it, so a failed install still leaves programs that start.

The build runs on `ubuntu-22.04` so the binaries carry glibc 2.35, which is the
oldest GitHub still hosts. That is the floor a user has to clear: Ubuntu 22.04,
Debian 12, Fedora 37, and anything newer.

## What the release proves before it publishes

`release.yml` is three stages: build, install, publish. Nothing reaches the
releases page until every package in it has been installed in a clean container:

| Container | What it settles |
|---|---|
| `ubuntu:22.04`, `debian:12` | apt resolves the `Depends` line from the distribution's own archive, so a package name that exists on only one of them fails here |
| `fedora:41`, `opensuse/tumbleweed` | the same `.rpm` installs on both, which is what the soname `Requires` in `packaging/nfpm.yaml` exist for: `libxkbcommon` on Fedora is `libxkbcommon0` on openSUSE, and depending on the soname is what makes one file serve both |
| `archlinux:base` | the tarball's installer, and the dependency list `packaging/aur/PKGBUILD` declares |

Each of them then asserts the layout, that the postinstall created the `kori`
group, that no binary reports a missing library, that the two libraries the
renderer opens with `dlopen` are actually in the loader cache, that `korid`
runs, and that `korictl version` answers with no daemon present. The deb job
also removes the package and checks the group survives.

None of those containers runs an init, so none can tell a service that starts
from one that nothing ever starts: 0.2.0 passed all of them and installed a
daemon no step enabled. The `boot` job closes that gap. On `fedora:41`,
`debian:12` and `ubuntu:22.04` booted with systemd under podman, it installs
the package the way a download button does and checks, through
`scripts/package-boot-test.sh`, that `korid.service` is enabled, runs as
`korid` and answers root on `/run/kori/kori.sock`, that a user with no session
at the machine is answered `peer_rejected`, that an earlier per-user
configuration was carried over and loaded, and that removal leaves no daemon
behind. The script runs locally with the same two arguments.

That last one is not decoration: `ldd` catches exactly the failure that made
this build run on `ubuntu-22.04`. A binary linked on a newer host installs
cleanly and then reports `version 'GLIBC_2.39' not found` at the first launch,
with the package manager reporting success throughout.

## The release signing key

`kori-update` believes a release only through `SHA256SUMS.minisig`, verified
offline against the public keys compiled in from `packaging/keys/`. The build
fails without `packaging/keys/kori-release.pub`, so no copy of Kori exists that
cannot verify a release. Every step that touches the secret key is the
maintainer's, by hand; where its backup lives is decided outside this
repository.

Once, on the maintainer's machine:

```bash
minisign -G -p packaging/keys/kori-release.pub -s ~/.minisign/kori-release.key
```

minisign asks for the passphrase. Commit the public key, then store two
repository secrets (Settings, Secrets and variables, Actions):

| Secret | Value |
|---|---|
| `MINISIGN_SECRET_KEY` | the whole content of `~/.minisign/kori-release.key`, both lines |
| `MINISIGN_PASSWORD` | its passphrase |

```bash
gh secret set MINISIGN_SECRET_KEY < ~/.minisign/kori-release.key
gh secret set MINISIGN_PASSWORD
```

`release.yml` fails before compiling anything when `MINISIGN_SECRET_KEY` is
missing, rehearsals included. After signing, it runs the built
`kori-update verify-release dist/` and fails unless the answer is `verified`
for the version being released, so a release the updater would refuse never
reaches the smoke jobs, let alone the release page. minisign itself is fetched
at a pinned version and checked against a pinned SHA-256, like nfpm.

**Rotation.** A new key ships as `packaging/keys/kori-release-next.pub`, which
`kori-update` compiles in beside the current key and accepts as well. Release
at least once with both public keys while still signing with the current
secret key, so installed copies learn the new one. Then switch the two
secrets to the new key, move `kori-release-next.pub` over
`kori-release.pub`, and release. A copy that skipped the transition release
refuses the new signature (`unknown_key`) and has to be updated by hand once.

## Cutting one

1. Write the version everywhere it is carried: `version` in `Cargo.toml`
   (then `cargo check --workspace` for `Cargo.lock`), a `## <version> - <date>`
   section at the top of `CHANGELOG.md`, the matching `<release>` entry first in
   `packaging/desktop/io.github.arthjean.kori.metainfo.xml`, and `pkgver` in
   `packaging/aur/PKGBUILD` with `pkgrel=1`. `stage.sh` refuses to run when
   `Cargo.toml`, the `<release>` entry or the changelog section disagrees with
   the tag, because each file is valid on its own while the set is wrong, and
   the result is a software centre listing a version the binary does not carry.
   It does not read the `PKGBUILD`, which is why that line is easy to forget.
   While in the component, check each screenshot's declared `width` and
   `height` against its file in `docs/screenshots/`.
2. Run the four validation commands from `AGENTS.md`, with `korid` stopped for
   `cargo test` as it explains, plus `cargo deny check`.
3. Build the release binaries (`cargo build --release`), start the `korid` they
   produced on the machine that holds the hardware, and run
   `scripts/budgets.sh`. An open window or `korictl watch` is recorded as a
   condition rather than refused. It exits non-zero when a budget is exceeded;
   commit its output in `docs/from-source.md` under "Measured footprint", then
   start the installed `korid` again. CI measures only `korictl`, because a
   runner has no display and no Kraken.
4. Push, and try the packaging without publishing anything: run the **Release**
   workflow from the Actions tab (`gh workflow run release.yml --ref main`). It
   builds, packages, signs and installs, then creates the release as a draft
   under a throwaway `rehearsal-<run>` tag, downloads it back, checks the files
   GitHub serves against `SHA256SUMS` and with the `kori-update` taken from the
   served tarball, and deletes the draft. What a rehearsal does not do is turn a
   draft public; everything that step depends on has already run. CI has to be green on the
   same commit: `release.yml` runs no test of its own.
5. Tag and push:

   ```bash
   git tag -a v0.1.0 -m "kori 0.1.0" -m "<the release in one paragraph>"
   git push origin v0.1.0
   ```

   The workflow builds, packages and signs, creates the release as a draft,
   verifies what GitHub serves the same way a rehearsal does, and only then
   makes it public. It ends by running the shipped `kori-update check` against
   the real feed, which must answer `up_to_date` at this version: the path
   every installed copy takes, end to end. A draft that fails verification
   stays a draft, invisible to users.
6. Replace the release body. The workflow publishes only the install and
   verification text, so the changes go in with
   `gh release edit v<version> --notes-file <notes>` once the run is green.
7. Update the AUR package, below, once `kori-bin` is published. Until then the
   `PKGBUILD` in this repository is kept at the released version and Arch users
   go through the tarball.

## Verification a user can run

Every artifact is covered by a Sigstore signature over a SLSA build provenance
statement, issued by GitHub's OIDC identity for this workflow. That check needs
no key from this project, and is the one meant for people:

```bash
gh attestation verify kori_0.1.0-1_amd64.deb --repo arthjean/kori
```

`SHA256SUMS` covers the same files for anyone without GitHub's CLI, and
`SHA256SUMS.minisig` signs it with the key `kori-update` trusts:

```bash
minisign -Vm SHA256SUMS -p packaging/keys/kori-release.pub
```

There is no
GPG key and no signed apt or dnf repository: those exist to make a repository's
metadata trustworthy, and this project publishes files rather than a repository.
A distribution that later carries Kori signs its own rebuild with its own key,
which is the correct direction.

## The AUR package

One-time, and manual on purpose: an SSH key that can push to the AUR would be a
credential in this repository that mutates something outside it.

```bash
# once: an AUR account with your SSH key, then
git clone ssh://aur@aur.archlinux.org/kori-bin.git
```

At each release, from the clone:

```bash
cp /path/to/kori/packaging/aur/PKGBUILD /path/to/kori/packaging/aur/kori.install .
updpkgsums                       # downloads the published tarball, writes its digest
makepkg --printsrcinfo > .SRCINFO
makepkg --install                # build it and install it before pushing it
git commit -am "kori-bin 0.1.0" && git push
```

`packaging/aur/PKGBUILD` in this repository is the source of truth; the AUR
repository is a copy plus the generated `.SRCINFO`.

## What is not packaged, and why

**Flatpak and Snap.** The daemon writes to `hwmon` attributes under `/sys`, and
a Flatpak sandbox mounts `/sys` read-only with no permission that lifts it
([flatpak#3291](https://github.com/flatpak/flatpak/issues/3291)). A sandboxed
build would install, start, show telemetry, and silently fail every cooling
write. The udev rule is also a root-owned file outside any sandbox, so even a
GUI-only Flatpak would still need the daemon installed by other means: two
install routes for one product, one of which cannot do the job.

**arm64.** Nothing prevents it, and the matrix is a few lines. It stays out
until somebody reports one of these coolers on an arm64 machine, rather than
doubling every release for a configuration this project has never seen.

**A signed apt or dnf repository.** See the verification section: the artifacts
are signed, the repository is what does not exist.

## Adding a distribution channel

Fedora's COPR and openSUSE's Build Service both build from a spec file and sign
with their own key, which is a better trust story than a `.rpm` on a release
page. Neither is set up. Both would consume the same `dist/root` layout, so the
work is a spec file and an account, not a change to what the release produces.
