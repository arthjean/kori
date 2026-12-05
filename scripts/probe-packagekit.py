#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Arthur Jean
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Asks PackageKit to simulate installing a package from each place
# `kori-update install` could stage it, and records whether packagekitd, which
# opens the path itself as root, could read it there. Writes
# docs/packagekit-install-files-probe.json, whose `staging_dir` the updater
# compiles in.
#
#   scripts/probe-packagekit.py RPM            probe with this package
#   scripts/probe-packagekit.py RPM --out F    write elsewhere
#
# The package is copied to $XDG_CACHE_HOME/kori/updates/<v>/ and to
# $XDG_RUNTIME_DIR/kori/updates/<v>/, and each copy is handed to
# InstallFiles with the SIMULATE flag (1 << 2), so nothing is installed. The
# calls go through one D-Bus connection rather than `busctl`: PackageKit binds
# a transaction to the connection that created it and refuses any other
# ("sender does not match"), and every `busctl call` opens its own.
#
# A simulation raises no polkit prompt: packagekitd 1.4.1 skips authorization
# for SIMULATE (`pk-transaction.c`, line 3036), and the 2026-12-05 run asked
# for no password.
#
# Exit status: 0 a location worked, 1 none did, 2 usage error.

import argparse
import json
import os
import shutil
import subprocess
import sys
import time

from gi.repository import Gio, GLib

BUS = "org.freedesktop.PackageKit"
ROOT = "/org/freedesktop/PackageKit"
TX = "org.freedesktop.PackageKit.Transaction"
SIMULATE = 1 << 2
TIMEOUT_S = 180
EXIT = {0: "unknown", 1: "success", 2: "failed", 3: "cancelled", 4: "key_required",
        5: "eula_required", 6: "killed", 7: "media_change_required",
        8: "need_untrusted", 9: "cancelled_priority", 10: "skip_transaction",
        11: "repair_required"}


def prop(conn, name):
    reply = conn.call_sync(BUS, ROOT, "org.freedesktop.DBus.Properties", "Get",
                           GLib.Variant("(ss)", (BUS, name)), None,
                           Gio.DBusCallFlags.NONE, -1, None)
    return reply.unpack()[0]


def audit_since(stamp):
    # ausearch reads /var/log/audit, which only root can open; the journal
    # carries the same AVC records to a member of `wheel`.
    out = subprocess.run(
        ["journalctl", "_TRANSPORT=audit", "--since", f"@{int(stamp)}",
         "--grep", "AVC", "-o", "cat", "--no-pager"],
        capture_output=True, text=True)
    return [line for line in out.stdout.splitlines() if line.strip()]


def simulate(conn, path):
    loop = GLib.MainLoop()
    found = {"error_codes": [], "packages": [], "exit": None, "runtime_ms": None}
    tx = conn.call_sync(BUS, ROOT, BUS, "CreateTransaction", None, None,
                        Gio.DBusCallFlags.NONE, -1, None).unpack()[0]

    def on_signal(_c, _s, _p, _i, member, params):
        args = params.unpack()
        if member == "ErrorCode":
            found["error_codes"].append({"code": args[0], "details": args[1]})
        elif member == "Package":
            found["packages"].append({"info": args[0], "package_id": args[1]})
        elif member == "Finished":
            found["exit"] = args[0]
            found["runtime_ms"] = args[1]
            loop.quit()

    sub = conn.signal_subscribe(BUS, TX, None, tx, None,
                                Gio.DBusSignalFlags.NONE, on_signal)
    started = time.time()
    try:
        conn.call_sync(BUS, tx, TX, "SetHints",
                       GLib.Variant("(as)", (["interactive=true"],)), None,
                       Gio.DBusCallFlags.NONE, -1, None)
        conn.call_sync(BUS, tx, TX, "InstallFiles",
                       GLib.Variant("(tas)", (SIMULATE, [path])), None,
                       Gio.DBusCallFlags.NONE, -1, None)
        GLib.timeout_add_seconds(TIMEOUT_S, loop.quit)
        loop.run()
        call_error = None
    except GLib.Error as error:
        call_error = error.message
    finally:
        conn.signal_unsubscribe(sub)
    exit_value = found["exit"]
    return {
        "path": path,
        "transaction": tx,
        "call_error": call_error,
        "finished_exit": exit_value,
        "finished_exit_name": EXIT.get(exit_value) if exit_value is not None else None,
        "runtime_ms": found["runtime_ms"],
        "error_codes": found["error_codes"],
        "packages": found["packages"],
        "avc_denials": audit_since(started - 1),
        "succeeded": call_error is None and exit_value == 1 and not found["error_codes"],
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("package")
    parser.add_argument("--version", default="0.1.1")
    parser.add_argument("--out", default="docs/packagekit-install-files-probe.json")
    args = parser.parse_args()
    if not os.path.isfile(args.package):
        print(f"no such package: {args.package}", file=sys.stderr)
        return 2

    cache = os.environ.get("XDG_CACHE_HOME") or os.path.expanduser("~/.cache")
    runtime = os.environ.get("XDG_RUNTIME_DIR")
    locations = [("$XDG_CACHE_HOME/kori/updates", os.path.join(cache, "kori", "updates"))]
    if runtime:
        locations.append(("$XDG_RUNTIME_DIR/kori/updates", os.path.join(runtime, "kori", "updates")))

    conn = Gio.bus_get_sync(Gio.BusType.SYSTEM, None)
    results = []
    for label, base in locations:
        directory = os.path.join(base, args.version)
        os.makedirs(directory, exist_ok=True)
        target = os.path.join(directory, os.path.basename(args.package))
        if os.path.abspath(args.package) != os.path.abspath(target):
            shutil.copyfile(args.package, target)
        label_out = subprocess.run(["ls", "-Z", target], capture_output=True, text=True)
        result = simulate(conn, target)
        result["location"] = label
        result["selinux_label"] = label_out.stdout.split()[0] if label_out.stdout else None
        results.append(result)
        print(json.dumps({"location": label, "succeeded": result["succeeded"],
                          "exit": result["finished_exit_name"],
                          "error_codes": result["error_codes"]}), file=sys.stderr)

    staging = next((r["location"] for r in results if r["succeeded"]), "none")
    enforce = subprocess.run(["getenforce"], capture_output=True, text=True).stdout.strip()
    os_release = dict(line.split("=", 1) for line in open("/etc/os-release").read().split("\n")
                      if "=" in line)
    record = {
        "schema": 1,
        "measured_at": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
        "os": os_release.get("PRETTY_NAME", "").strip('"'),
        "kernel": os.uname().release,
        "selinux": enforce,
        "packagekit": {
            "version": f"{prop(conn, 'VersionMajor')}.{prop(conn, 'VersionMinor')}.{prop(conn, 'VersionMicro')}",
            "backend": prop(conn, "BackendName"),
        },
        "package": os.path.basename(args.package),
        "transaction_flags": SIMULATE,
        "hints": ["interactive=true"],
        "audit_source": "journalctl _TRANSPORT=audit --grep AVC (ausearch needs root)",
        "results": results,
        "staging_dir": staging,
    }
    with open(args.out, "w") as out:
        json.dump(record, out, indent=2)
        out.write("\n")
    return 0 if staging != "none" else 1


if __name__ == "__main__":
    sys.exit(main())
