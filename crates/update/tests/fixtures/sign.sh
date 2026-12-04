#!/bin/sh
# SPDX-FileCopyrightText: 2026 Arthur Jean
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Regenerates the signed release fixtures the integration tests verify.
#
#   crates/update/tests/fixtures/sign.sh
#
# Needs the minisign 0.12 command line, which is what the release pipeline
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
cd "$here"

secrets=$(mktemp -d)
trap 'rm -rf "$secrets"' EXIT

rm -rf keys releases
mkdir -p keys releases

for key in current next stranger; do
    minisign -G -W -f -p "$secrets/$key.pub" -s "$secrets/$key.key" >/dev/null
done
cp "$secrets/current.pub" "$secrets/next.pub" keys/

# A manifest in the exact shape `sha256sum ./*` writes in the release job.
manifest() {
    version=$1
    {
        printf '%s  ./kori-%s-x86_64-linux.tar.gz\n' "$(printf tarball | sha256sum | cut -c1-64)" "$version"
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
    manifest "$names" >"$dir/SHA256SUMS"
    minisign -S -s "$secrets/$key.key" -m "$dir/SHA256SUMS" -x "$dir/SHA256SUMS.minisig" \
        -t "$comment" "$@" </dev/null >/dev/null
}

sign v1.2.3 current 'kori 1.2.3' 1.2.3
sign v99.0.0 current 'kori 99.0.0' 99.0.0
sign v0.1.0 current 'kori 0.1.0' 0.1.0
sign legacy current 'kori 1.2.3' 1.2.3 -l
sign unknown-key stranger 'kori 1.2.3' 1.2.3
sign next-key next 'kori 1.2.3' 1.2.3
sign bad-comment current 'kori v1.2.3' 1.2.3
sign version-mismatch current 'kori 1.2.3' 1.2.4

echo "fixtures regenerated under $here"
