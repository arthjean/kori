#!/bin/sh
# SPDX-FileCopyrightText: 2026 Arthur Jean
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Installs a built .rpm or .deb on a distribution booted with systemd, the way
# an operator who clicked a download button would, and checks the machine ends
# up served: the service enabled and running, reachable by root, refused to a
# user with no session at the machine, an earlier per-user configuration
# carried over, and nothing left running after removal.
#
#   scripts/package-boot-test.sh dist/kori-0.3.0-1.x86_64.rpm fedora:43
#   scripts/package-boot-test.sh dist/kori_0.3.0-1_amd64.deb debian:13
#
# The release workflow's other install checks run inside a container with no
# init, which cannot tell a service that starts from one that never does. That
# is how 0.2.0 shipped a daemon nothing enabled. Needs podman.

set -eu

package=$(realpath "$1")
image=$2
name=kori-boot-$$
tag=localhost/kori-boot-base:$(printf '%s' "$image" | tr -c 'a-zA-Z0-9.\n' -)

case $package in
    *.rpm)
        prepare='dnf --assumeyes install systemd dbus-broker procps-ng shadow-utils util-linux && dnf clean all'
        install='dnf --assumeyes install --nogpgcheck /pkg.rpm'
        remove='dnf --assumeyes remove kori'
        mount=/pkg.rpm
        ;;
    *.deb)
        prepare='apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install --yes systemd systemd-sysv dbus procps passwd'
        install='DEBIAN_FRONTEND=noninteractive apt-get install --yes /pkg.deb'
        remove='DEBIAN_FRONTEND=noninteractive apt-get remove --yes kori'
        mount=/pkg.deb
        ;;
    *)
        echo "package-boot-test: $package is neither a .rpm nor a .deb" >&2
        exit 2
        ;;
esac

# A base image with systemd and an ordinary user, built once per distribution.
printf 'FROM %s\nRUN %s && useradd --create-home alice && useradd --create-home mallory\nCMD ["/sbin/init"]\n' \
    "$image" "$prepare" | podman build --quiet --tag "$tag" --file - . >/dev/null

# --privileged grants the container's systemd the capabilities a host's systemd
# has. Without them, rootless podman refuses the namespaces the unit's sandbox
# asks for and the service dies at `status=217/USER`, a failure no real machine
# would show.
podman run --detach --rm --name "$name" --systemd=always --privileged \
    --volume "$package:$mount:ro,Z" "$tag" >/dev/null
trap 'podman rm --force --time 0 "$name" >/dev/null 2>&1 || true' EXIT
inside() { podman exec "$name" sh -c "$1"; }

fail() {
    echo "FAIL: $1" >&2
    inside 'journalctl --no-pager -u korid.service | tail -30' >&2 || true
    exit 1
}

booted=no
for _ in $(seq 100); do
    case $(inside 'systemctl is-system-running' 2>/dev/null || true) in
        running | degraded) booted=yes && break ;;
    esac
    sleep 0.2
done
[ "$booted" = yes ] || fail "the container never finished booting"

# What 0.2.0 left in a user's home, which the service cannot read.
inside 'install -d -o alice -g alice /home/alice/.config/kori &&
    printf "schema_version = 4\nactive_profile = \"Onboard safe\"\n" >/home/alice/.config/kori/config.toml &&
    chown alice:alice /home/alice/.config/kori/config.toml'
# And a newer one that is a link to a file only root can read, which the
# install script runs as root and must not copy.
inside 'sleep 1 && install -d -o mallory -g mallory /home/mallory/.config/kori &&
    ln -s /etc/shadow /home/mallory/.config/kori/config.toml &&
    chown -h mallory:mallory /home/mallory/.config/kori/config.toml'

inside "$install" >/dev/null || fail "the package did not install"

# The service is enabled and running, with no step left for the operator.
[ "$(inside 'systemctl is-enabled korid.service')" = enabled ] || fail "korid.service is not enabled"
running=no
for _ in $(seq 150); do
    if inside 'systemctl is-active --quiet korid.service && test -S /run/kori/kori.sock'; then
        running=yes && break
    fi
    sleep 0.2
done
[ "$running" = yes ] || fail "korid.service never answered on /run/kori/kori.sock"
[ "$(inside 'ps -o user= -C korid')" = korid ] || fail "korid does not run as the korid user"

# The link was not followed: no file the service holds carries /etc/shadow,
# whether it loaded it or set it aside as unparseable.
inside 'grep -qs "^root:" /var/lib/kori/*' &&
    fail "the install script followed a user's link and copied /etc/shadow"

# Root reaches it, and it carried the earlier configuration over and loaded it.
status=$(inside 'korictl status') || fail "korictl status as root did not answer: $status"
printf '%s' "$status" | grep -q '"socket_path": *"/run/kori/kori.sock"' ||
    fail "the service does not report the system socket: $status"
[ "$(inside 'stat -c %U:%a /var/lib/kori/config.toml')" = korid:600 ] ||
    fail "the per-user configuration was not carried over to /var/lib/kori"
printf '%s' "$status" | grep -q '"loaded"' || fail "the carried configuration did not load: $status"

# A user with no session at the machine is turned away, not served.
code=0
refused=$(inside 'runuser -u alice -- korictl status') || code=$?
[ "$code" = 1 ] || fail "korictl as a user away from the machine exited $code, 1 expected: $refused"
printf '%s' "$refused" | grep -q 'peer_rejected' || fail "the refusal is not peer_rejected: $refused"

# Removal stops it and leaves nothing running.
inside "$remove" >/dev/null || fail "the package did not remove"
if inside 'pgrep -x korid' >/dev/null; then fail "korid still runs after removal"; fi
inside 'test ! -e /run/kori/kori.sock' || fail "the socket outlived the service"

echo "package-boot-test: $(basename "$package") on $image: served, then removed cleanly"
