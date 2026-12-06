#!/bin/sh
# SPDX-FileCopyrightText: 2026 Arthur Jean
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Regenerates the signed release fixtures the integration tests verify.
#
#   crates/update/tests/fixtures/sign.sh
#
# Needs python3, which writes the tarballs (including the four malformed ones
# GNU tar will not produce), and the minisign 0.12 command line, which is what the release pipeline
# signs with: the fixtures are made by the same tool, in the same two modes
# (prehashed by default, legacy with -l), that the tests hold the verifier to.
#
# The keys are throwaway: each run makes new ones, signs, keeps the public
# halves and deletes the secret ones, so no secret key of any kind is ever in
# the repository. `current` and `next` stand for the two slots kori-update
# compiles in; `stranger` is a key neither slot holds, and only its signature
# is kept.

set -eu

here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
repo=$(CDPATH='' cd -- "$here/../../../.." && pwd)
cd "$here"

secrets=$(mktemp -d)
trap 'rm -rf "$secrets"' EXIT

rm -rf keys releases
mkdir -p keys releases

for key in current next stranger; do
    minisign -G -W -f -p "$secrets/$key.pub" -s "$secrets/$key.key" >/dev/null
done
cp "$secrets/current.pub" "$secrets/next.pub" keys/

# tarball <directory> <version> <kind>: a release tarball in the shape
# packaging/stage.sh builds, whose programs are scripts printing their version.
# Any kind but `good` adds the one entry `kori-update download` must refuse.
tarball() {
    mkdir -p "releases/$1"
    python3 -I - "releases/$1/kori-$2-x86_64-linux.tar.gz" "$2" "$3" "$repo" <<'PY'
import gzip, io, sys, tarfile
out, version, kind, repo = sys.argv[1:]
top = f"kori-{version}-x86_64-linux"
def add(tar, name, data=b"", mode=0o644, kind=tarfile.REGTYPE, link=""):
    info = tarfile.TarInfo(name)
    info.type, info.mode, info.mtime, info.linkname = kind, mode, 0, link
    info.size = len(data) if kind == tarfile.REGTYPE else 0
    tar.addfile(info, io.BytesIO(data) if kind == tarfile.REGTYPE else None)
raw = io.BytesIO()
with tarfile.open(fileobj=raw, mode="w", format=tarfile.GNU_FORMAT) as tar:
    add(tar, top, kind=tarfile.DIRTYPE, mode=0o755)
    for binary in ["kori", "korid", "korictl", "kori-update"]:
        add(tar, f"{top}/bin/{binary}", f"#!/bin/sh\necho '{binary} {version}'\n".encode(), 0o755)
    for source, target in [
        ("packaging/systemd/korid-session.service", "lib/systemd/user/korid.service"),
        ("packaging/udev/70-kori.rules", "lib/udev/rules.d/70-kori.rules"),
        ("packaging/install.sh", "install.sh"),
    ]:
        add(tar, f"{top}/{target}", open(f"{repo}/{source}", "rb").read(), 0o755 if target.endswith(".sh") else 0o644)
    for shared in ["share/applications/kori.desktop",
                   "share/icons/hicolor/scalable/apps/kori.svg",
                   "share/metainfo/io.github.arthjean.kori.metainfo.xml"]:
        add(tar, f"{top}/{shared}", f"{shared} {version}\n".encode())
    add(tar, f"{top}/VERSION", f"{version}\n".encode())
    if kind == "symlink":
        add(tar, f"{top}/bin/evil", kind=tarfile.SYMTYPE, link="/etc/passwd")
    elif kind == "hardlink":
        add(tar, f"{top}/bin/evil", kind=tarfile.LNKTYPE, link=f"{top}/bin/kori")
    elif kind == "absolute":
        add(tar, "/tmp/kori-update-fixture-evil", b"evil\n")
    elif kind == "dotdot":
        add(tar, f"{top}/../kori-update-fixture-evil", b"evil\n")
with open(out, "wb") as file:
    with gzip.GzipFile(fileobj=file, mode="wb", mtime=0, filename="") as gz:
        gz.write(raw.getvalue())
PY
}

# A manifest in the exact shape `sha256sum ./*` writes in the release job. The
# tarball's digest is its real one when the directory holds it.
manifest() {
    version=$1
    dir=$2
    if [ -f "$dir/kori-$version-x86_64-linux.tar.gz" ]; then
        digest=$(sha256sum "$dir/kori-$version-x86_64-linux.tar.gz" | cut -c1-64)
    else
        digest=$(printf tarball | sha256sum | cut -c1-64)
    fi
    {
        printf '%s  ./kori-%s-x86_64-linux.tar.gz\n' "$digest" "$version"
        printf '%s  ./kori_%s-1_amd64.deb\n' "$(printf deb | sha256sum | cut -c1-64)" "$version"
        printf '%s  ./kori-%s-1.x86_64.rpm\n' "$(printf rpm | sha256sum | cut -c1-64)" "$version"
        printf '%s  ./RELEASE-NOTES.md\n' "$(printf notes | sha256sum | cut -c1-64)"
    }
}

# sign <directory> <key> <trusted comment> <version in the file names> [minisign flags]
sign() {
    dir=releases/$1
    key=$2
    comment=$3
    names=$4
    shift 4
    mkdir -p "$dir"
    manifest "$names" "$dir" >"$dir/SHA256SUMS"
    minisign -S -s "$secrets/$key.key" -m "$dir/SHA256SUMS" -x "$dir/SHA256SUMS.minisig" \
        -t "$comment" "$@" </dev/null >/dev/null
}

sign v1.2.3 current 'kori 1.2.3' 1.2.3
tarball v99.0.0 99.0.0 good
sign v99.0.0 current 'kori 99.0.0' 99.0.0
for kind in symlink hardlink absolute dotdot; do
    tarball "unsafe-$kind" 99.0.0 "$kind"
    sign "unsafe-$kind" current 'kori 99.0.0' 99.0.0
done
sign v0.1.0 current 'kori 0.1.0' 0.1.0
sign legacy current 'kori 1.2.3' 1.2.3 -l
sign unknown-key stranger 'kori 1.2.3' 1.2.3
sign next-key next 'kori 1.2.3' 1.2.3
sign bad-comment current 'kori v1.2.3' 1.2.3
sign version-mismatch current 'kori 1.2.3' 1.2.4

echo "fixtures regenerated under $here"
