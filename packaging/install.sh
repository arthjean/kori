#!/bin/sh
# SPDX-FileCopyrightText: 2026 Arthur Jean
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Installs the release tarball on a distribution that has no package here. Run
# it from the directory the archive unpacked into:
#
#   ./install.sh                 installs under ~/.local
#   PREFIX=/opt/kori ./install.sh
#
# It never asks for root and never runs sudo itself. The one step that needs
# root is the udev rule, and it is printed at the end for the operator to run
# and read first: it is the file that decides which two devices this software is
# allowed to touch.

set -eu

prefix=${PREFIX:-$HOME/.local}
here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
cd "$here"

# Each version lives in its own directory, and every stable path reaches it
# through one symlink, lib/kori/current. An update then switches every file at
# once with a single rename(2) of that link, and the previous version stays on
# disk to go back to. kori-update relies on this layout; it is described in
# crates/update/src/install.rs.
version=$(cat VERSION)
case $version in
    '' | *[!0-9A-Za-z.+-]*)
        echo "install: VERSION holds no version" >&2
        exit 1
        ;;
esac
lib=$prefix/lib/kori

# Checked before anything is written. systemd refuses a command path holding a
# double quote or a backslash (`systemd-analyze verify` calls them special
# characters), and a relative prefix would put the unit's ExecStart nowhere.
case $prefix in
    /*) ;;
    *)
        echo "install: PREFIX must be an absolute path, not $prefix" >&2
        exit 1
        ;;
esac
case $prefix in
    *[\"\\]* | *"
"*)
        echo "install: systemd cannot start a daemon from a path holding \", \\ or a newline: $prefix" >&2
        exit 1
        ;;
esac

# The files every version ships, relative to its directory and to the prefix.
binaries="kori korid korictl kori-update"
shared="share/applications/kori.desktop
share/icons/hicolor/scalable/apps/kori.svg
share/metainfo/io.github.arthjean.kori.metainfo.xml"

# Copied under a temporary name and renamed into place, so a version directory
# is either complete or absent. Reinstalling the version already there keeps it:
# its bytes are the same release.
if [ ! -d "$lib/$version" ]; then
    rm -rf "$lib/$version.staging"
    mkdir -p "$lib/$version.staging"
    for entry in bin lib share LICENSE README.md VERSION install.sh; do
        cp -R "$entry" "$lib/$version.staging/"
    done
    mv "$lib/$version.staging" "$lib/$version"
fi

# Replaces $2 with a symlink to $1 through a rename in the same directory, so a
# flat file from an earlier install, or an older link, is never missing for an
# instant. Fails when the directory cannot be written, before `current` moves.
link() {
    mkdir -p "$(dirname "$2")"
    rm -f "$2.kori-new"
    ln -s "$1" "$2.kori-new"
    mv -fT "$2.kori-new" "$2"
}

# ../lib/kori/current/<path>, climbed up from the directory <path> sits in.
through_current() {
    up=
    rest=$(dirname "$1")
    while [ "$rest" != . ]; do
        up=../$up
        rest=$(dirname "$rest")
    done
    printf '%slib/kori/current/%s' "$up" "$1"
}

# The stable links below reach their files through `current`. With no earlier
# versioned install, nothing reads `current` yet, so it names this version
# before any link does: a run that stops after relinking a flat install leaves
# programs that start, not links to nothing.
if [ ! -e "$lib/current" ] && [ ! -L "$lib/current" ]; then
    link "$version" "$lib/current"
fi

for binary in $binaries; do
    link "$(through_current "bin/$binary")" "$prefix/bin/$binary"
done
printf '%s\n' "$shared" | while IFS= read -r path; do
    link "$(through_current "$path")" "$prefix/$path"
done

# systemd takes an absolute path in ExecStart, so the unit is written against
# the stable path this run installed, not against one guessed when the tarball
# was built. The path is quoted, because systemd splits ExecStart on spaces, and
# % is doubled so it is not read as a specifier. $ is left alone: systemd
# substitutes variables in arguments, never in the command path.
unit=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/korid.service
mkdir -p "$(dirname "$unit")"
exec_start=$(printf '%s' "$prefix/bin/korid" | sed 's/%/%%/g')
# Escaped once more for the replacement side of the sed below, which reads \,
# & and its own delimiter.
exec_start=$(printf '%s' "$exec_start" | sed 's/[\\&|]/\\&/g')
sed "s|^ExecStart=.*|ExecStart=\"$exec_start\"|" "$lib/$version/lib/systemd/user/korid.service" >"$unit.kori-new"
chmod 0644 "$unit.kori-new"
mv -f "$unit.kori-new" "$unit"

# Last, once every other write has succeeded: the switch itself. Over an
# earlier versioned install, this is the first write `current` sees.
link "$version" "$lib/current"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q "$prefix/share/applications" || true
fi
# No icon cache is written under the prefix. GTK and GNOME Shell read a theme
# directory directly when it has none, and a cache there outlives the files it
# indexes: once this install was removed, the cache still listed `kori`, so the
# lookup returned a path that no longer existed and the packaged icon in
# /usr/share was never reached. The desktop showed no icon at all. Measured on
# 2026-12-06 after replacing a tarball install with the .rpm.

rules=$lib/$version/lib/udev/rules.d/70-kori.rules

cat <<EOF

Installed Kori $version under $prefix. Three steps are left.

1. The udev rule, which grants access to exactly two devices, 1e71:300e and
   1e71:2021, and to nothing else. Read $rules
   before running this:

       sudo groupadd --force --system kori
       sudo usermod --append --groups kori "\$USER"
       sudo install -m 0644 '$rules' /etc/udev/rules.d/
       sudo udevadm control --reload
       sudo udevadm trigger --action=change --subsystem-match=hwmon

2. Log out and back in. Group membership is read when the session starts, so
   until then the daemon runs read-only and reports why.

3. Start the daemon with your session:

       systemctl --user daemon-reload
       systemctl --user enable --now korid.service

If $prefix/bin is not on your PATH, add it, or launch the interface from your
desktop: the entry this installed points at the binary directly.

EOF
