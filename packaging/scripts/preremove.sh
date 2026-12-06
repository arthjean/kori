#!/bin/sh
# SPDX-FileCopyrightText: 2026 Arthur Jean
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Runs as root from the .deb and the .rpm before the files go. On a removal it
# stops and disables the service, so no daemon is left running a binary that is
# about to disappear. On an upgrade it does nothing: the new package's
# postinstall restarts the service onto the new binary.
#
# The two package managers say "removal" differently: dpkg passes `remove`
# (or `purge`), rpm passes the number of versions left installed, 0.

set -eu

case ${1:-} in
    remove | purge | 0) ;;
    *) exit 0 ;;
esac

if command -v systemctl >/dev/null 2>&1; then
    systemctl --no-reload disable korid.service >/dev/null 2>&1 || true
    if [ -d /run/systemd/system ]; then
        systemctl stop korid.service || true
    fi
fi

exit 0
