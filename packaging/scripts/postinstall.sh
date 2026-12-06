#!/bin/sh
# SPDX-FileCopyrightText: 2026 Arthur Jean
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Runs as root from the .deb and the .rpm, on install and on upgrade. Leaves
# the machine with the service running and nothing for the operator to type:
# whoever installed Kori by clicking a download button never sees this
# script's output, so a step it prints is a step nobody takes. Nothing here is
# a hardware write; the daemon it starts restores the operator's own state.

set -eu

# Whether this machine has run the service before. Read before anything below
# creates the directory, because it decides whether the distribution's preset
# is applied (first time) or the operator's own choice is kept (every upgrade).
if [ -d /var/lib/kori ]; then
    first=no
else
    first=yes
fi

# The `kori` group the udev rule hands the devices to, and the `korid` user the
# service runs as.
if command -v systemd-sysusers >/dev/null 2>&1; then
    systemd-sysusers /usr/lib/sysusers.d/kori.conf
else
    getent group kori >/dev/null 2>&1 || groupadd --system kori
    getent passwd korid >/dev/null 2>&1 ||
        useradd --system --gid kori --no-create-home --home-dir / \
            --shell /usr/sbin/nologin --comment 'Kori cooling daemon' korid
fi

# Drop the ACL an earlier rule's uaccess tag left on the device nodes, before
# the rule is applied again. While a node carries one, the chmod udev makes
# only moves the ACL mask and the `kori` group keeps no access at all; on a
# plain node it sets the group's bits. A node created at boot never had one,
# which is why only an install on a running machine needs this.
if command -v setfacl >/dev/null 2>&1; then
    for class in /sys/class/hidraw/hidraw*; do
        [ -e "$class" ] || continue
        case $(readlink "$class/device") in
            *:1E71:300E.* | *:1E71:2021.*) setfacl --remove-all "/dev/${class##*/}" || true ;;
        esac
    done
    for device in /sys/bus/usb/devices/*; do
        [ -f "$device/idVendor" ] && [ "$(cat "$device/idVendor")" = 1e71 ] || continue
        node=$(printf '/dev/bus/usb/%03d/%03d' "$(cat "$device/busnum")" "$(cat "$device/devnum")")
        [ -e "$node" ] && setfacl --remove-all "$node" || true
    done
fi

# Apply the rule now rather than at the next boot, for the three subsystems it
# names. Re-running a rule is a permission change, not a device command.
if command -v udevadm >/dev/null 2>&1; then
    udevadm control --reload-rules || true
    udevadm trigger --action=change --subsystem-match=hwmon || true
    udevadm trigger --action=change --subsystem-match=hidraw || true
    udevadm trigger --action=change --subsystem-match=usb \
        --attr-match=idVendor=1e71 || true
    udevadm settle --timeout=30 || true
fi

# Carry an earlier per-user configuration over to the service, once. Up to
# 0.2.0 the daemon ran in the operator's session and kept its profiles in
# ~/.config/kori, a directory the service cannot read. The original is left
# where it is, and the daemon validates the copy when it loads it exactly as it
# validates any file: one it cannot trust is set aside and reported, never
# applied.
#
# The path is the user's to control, and this script is root, so three things
# are refused:
# - A choice between users. Each user sets their own file's modification
#   time, so "the most recent" would be whichever one another account says it
#   is. With more than one candidate nothing is carried, and the service starts
#   on its safe defaults until someone at the machine sets it up.
# - A link. It could point at any file on the machine, which root would copy
#   where the service reads it and whose first line a parse error would then
#   quote to every client. The bytes are also read as the home's owner through
#   runuser, so a link swapped in after the check reaches only what that user
#   could read anyway.
# - An unbounded read. A file swapped for a pipe would hang the install, and a
#   link to /dev/zero would fill the disk as root. The read stops after
#   $limit bytes and $seconds seconds, and anything that reaches the limit is
#   dropped.
if [ "$first" = yes ]; then
    install -d -o korid -g kori -m 0700 /var/lib/kori
    limit=1048576
    seconds=10
    found=
    owner=
    candidates=0
    if command -v runuser >/dev/null 2>&1; then
        # Plain shell rather than awk: a minimal openSUSE image has no awk, and
        # a failed assignment stops this script under `set -e`, leaving the
        # service neither enabled nor started. Every branch of the loop body
        # ends true, so the loop's own status never stops it either.
        accounts=$(getent passwd | while IFS=: read -r name _ uid _ _ home _; do
            case $uid in '' | *[!0-9]*) continue ;; esac
            if [ "$uid" -ge 1000 ] && [ "$uid" -lt 60000 ]; then
                printf '%s:%s\n' "$name" "$home"
            fi
        done)
        for account in $accounts; do
            user=${account%%:*}
            candidate=${account#*:}/.config/kori/config.toml
            [ -f "$candidate" ] && [ ! -L "$candidate" ] || continue
            [ "$(stat -c %U -- "$candidate")" = "$user" ] || continue
            candidates=$((candidates + 1))
            found=$candidate
            owner=$user
        done
    fi
    carried=/var/lib/kori/config.toml.carried
    if [ "$candidates" -gt 1 ]; then
        echo "kori: $candidates accounts hold a configuration from an earlier version; none was carried over"
    elif [ "$candidates" = 1 ] &&
        runuser -u "$owner" -- timeout "$seconds" head -c $((limit + 1)) -- "$found" >"$carried" &&
        [ "$(wc -c <"$carried")" -le "$limit" ]; then
        chown korid:kori "$carried"
        chmod 0600 "$carried"
        mv -f "$carried" /var/lib/kori/config.toml
        echo "kori: carried the configuration in $found over to the service"
    fi
    rm -f "$carried"
fi

# Stop any daemon an earlier version ran in a user's session. Two daemons would
# open the same devices, and the session one would hold them first.
if command -v loginctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
    # The second column is the user name. Read in shell, without awk, for the
    # reason given above: here a missing awk would fail silently and leave the
    # session daemon running beside the service.
    loginctl list-users --no-legend 2>/dev/null | while read -r _ user _; do
        [ -n "$user" ] || continue
        systemctl --user --machine="$user@" disable --now korid.service \
            >/dev/null 2>&1 || true
    done
fi

if command -v systemctl >/dev/null 2>&1; then
    # A pure file operation, so it also runs where no systemd is running, such
    # as an image being built.
    if [ "$first" = yes ]; then
        systemctl --no-reload preset korid.service || true
    fi
    if [ -d /run/systemd/system ]; then
        systemctl daemon-reload || true
        if [ "$first" = yes ]; then
            # Starts it when the preset enabled it, which ours does, and
            # leaves it alone where an administrator's preset says otherwise.
            if systemctl is-enabled --quiet korid.service; then
                systemctl start korid.service || true
            fi
        else
            systemctl try-restart korid.service || true
        fi
    fi
fi

# Caches some desktops read instead of the directory. Both are optional: without
# them the entry appears at the next login.
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -qtf /usr/share/icons/hicolor || true
fi

exit 0
