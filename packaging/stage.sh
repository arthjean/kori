#!/bin/sh
# SPDX-FileCopyrightText: 2026 Arthur Jean
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Lays out everything a release ships, from binaries already built by
# `cargo build --release`. One script rather than steps inside the workflow, so
# the layout that reaches users can be produced and inspected on a workstation
# with the same command the release runs.
#
#   packaging/stage.sh 0.1.0
#
# Writes:
#   dist/root/                      the filesystem the .deb and .rpm install
#   dist/kori-<version>-x86_64-linux.tar.gz   the same tree, prefix-relative,
#                                             for every distribution without a
#                                             package of its own
#   dist/RELEASE-NOTES.md           this version's changelog section
#   dist/install-method/{deb,rpm}/  the install-method marker of each package

set -eu

version=${1:?usage: packaging/stage.sh <version, without the leading v>}
repo=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$repo"

target=${CARGO_TARGET_DIR:-target}/release
dist=dist

# The version is written in four places and a release where they disagree is a
# package whose software center lists a version the binary does not carry, or a
# changelog describing a release nobody can install. This is the only place that
# can catch it, because each file is individually valid.
manifest_version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
if [ "$manifest_version" != "$version" ]; then
    echo "stage: Cargo.toml declares $manifest_version, release is $version" >&2
    exit 1
fi
metainfo=packaging/desktop/io.github.arthjean.kori.metainfo.xml
if ! grep -q "<release version=\"$version\"" "$metainfo"; then
    echo "stage: $metainfo carries no <release version=\"$version\">" >&2
    exit 1
fi
if ! grep -q "^## $version " CHANGELOG.md; then
    echo "stage: CHANGELOG.md carries no '## $version' section" >&2
    exit 1
fi

# Every binary the packages install, named here once: a release missing one
# would be a package whose documentation names a command that is not there.
binaries="kori korid korictl kori-update"
for binary in $binaries; do
    if [ ! -x "$target/$binary" ]; then
        echo "stage: $target/$binary is missing; run cargo build --release --workspace first" >&2
        exit 1
    fi
done

rm -rf "$dist"
root=$dist/root
for binary in $binaries; do
    install -Dm0755 "$target/$binary" "$root/usr/bin/$binary"
done

# How this copy was installed, read by `kori-update` to pick the route an update
# may take. One file per packager, because nfpm builds both packages from the
# same tree and the marker is the one byte that has to differ between them.
for method in deb rpm; do
    mkdir -p "$dist/install-method/$method"
    printf '%s\n' "$method" >"$dist/install-method/$method/install-method"
done

# The release notes kori-update shows before an update: the changelog section of
# this version and nothing else, listed in SHA256SUMS so the updater can check
# them against the signed manifest. The heading line itself is dropped; the
# section ends at the next version's heading.
awk -v version="$version" '
    index($0, "## " version " ") == 1 { inside = 1; next }
    inside && /^## / { exit }
    inside { print }
' CHANGELOG.md | sed '/./,$!d' >"$dist/RELEASE-NOTES.md"
if ! grep -q '[^[:space:]]' "$dist/RELEASE-NOTES.md"; then
    echo "stage: CHANGELOG.md's '## $version' section is empty" >&2
    exit 1
fi
install -Dm0644 packaging/udev/70-kori.rules "$root/usr/lib/udev/rules.d/70-kori.rules"
install -Dm0644 packaging/desktop/kori.desktop "$root/usr/share/applications/kori.desktop"
install -Dm0644 packaging/icons/kori.svg "$root/usr/share/icons/hicolor/scalable/apps/kori.svg"
install -Dm0644 "$metainfo" "$root/usr/share/metainfo/io.github.arthjean.kori.metainfo.xml"

# The machine's service, its preset and the account it runs as. The unit names
# /usr/bin/korid itself, because it only ever ships in a package; the check is
# there so a unit edited to start something else breaks the release instead of
# shipping a service that fails at every start.
install -Dm0644 packaging/systemd/korid.service "$root/usr/lib/systemd/system/korid.service"
if ! grep -q '^ExecStart=/usr/bin/korid$' "$root/usr/lib/systemd/system/korid.service"; then
    echo "stage: packaging/systemd/korid.service no longer starts /usr/bin/korid" >&2
    exit 1
fi
install -Dm0644 packaging/systemd/80-kori.preset "$root/usr/lib/systemd/system-preset/80-kori.preset"
install -Dm0644 packaging/sysusers/kori.conf "$root/usr/lib/sysusers.d/kori.conf"

# The same payload, prefix-relative, for a distribution with no package here.
# It runs the daemon in the operator's session rather than as the machine's
# service, so it carries the per-user unit; install.sh takes a PREFIX and
# rewrites that unit's home-directory ExecStart accordingly.
name=kori-$version-x86_64-linux
tree=$dist/tarball/$name
for binary in $binaries; do
    install -Dm0755 "$target/$binary" "$tree/bin/$binary"
done
install -Dm0644 packaging/systemd/korid-session.service "$tree/lib/systemd/user/korid.service"
# What a distribution package built from this tarball installs instead: the
# AUR's PKGBUILD takes the machine's service, its preset, its account and the
# same two scripts the .deb and the .rpm run, so all three install alike.
# install.sh leaves them in the version directory unused.
install -Dm0644 packaging/systemd/korid.service "$tree/lib/systemd/system/korid.service"
install -Dm0644 packaging/systemd/80-kori.preset "$tree/lib/systemd/system-preset/80-kori.preset"
install -Dm0644 packaging/sysusers/kori.conf "$tree/lib/sysusers.d/kori.conf"
install -Dm0755 packaging/scripts/postinstall.sh "$tree/lib/kori/postinstall"
install -Dm0755 packaging/scripts/preremove.sh "$tree/lib/kori/preremove"
install -Dm0644 packaging/udev/70-kori.rules "$tree/lib/udev/rules.d/70-kori.rules"
install -Dm0644 packaging/desktop/kori.desktop "$tree/share/applications/kori.desktop"
install -Dm0644 packaging/icons/kori.svg "$tree/share/icons/hicolor/scalable/apps/kori.svg"
install -Dm0644 "$metainfo" "$tree/share/metainfo/io.github.arthjean.kori.metainfo.xml"
install -Dm0644 LICENSE "$tree/LICENSE"
install -Dm0644 README.md "$tree/README.md"
install -Dm0755 packaging/install.sh "$tree/install.sh"
# Read by install.sh to name the version directory it installs into.
printf '%s\n' "$version" >"$tree/VERSION"

# Same bytes for the same input: a fixed member order, no ownership from the
# build host, and an mtime taken from the commit being released rather than from
# the clock. Two runs of this script on the same commit produce the same archive.
epoch=${SOURCE_DATE_EPOCH:-$(git log -1 --pretty=%ct 2>/dev/null || echo 0)}
tar --create --gzip --file "$dist/$name.tar.gz" \
    --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$epoch" \
    --directory "$dist/tarball" "$name"

echo "stage: $dist/$name.tar.gz"
echo "stage: $root"
