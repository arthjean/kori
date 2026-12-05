#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Arthur Jean
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Measures how long korid takes to answer again after a restart, on the
# machine's real hardware, and whether cooling survives it. Writes
# docs/update-restart-validation.json, which `kori-update restart` compiles its
# validation window from.
#
#   scripts/measure-restart.sh                 10 restarts, release korictl
#   scripts/measure-restart.sh --runs 3        fewer restarts
#   scripts/measure-restart.sh --korictl PATH  another korictl
#   scripts/measure-restart.sh --out FILE      write elsewhere
#
# Each restart is `systemctl --user restart korid`, the same SIGTERM path the
# unit's Restart=on-failure takes. The time recorded runs from that call to the
# first `korictl version` that carries a daemon_version. `korictl telemetry` is
# read before the restart and again once the new daemon has sampled the
# Kraken; a pump or fan reading zero after a restart where it read non-zero
# before makes `restart_safe` false. Run it only with the operator's consent:
# it stops the process that drives cooling ten times.
#
# Exit status: 0 measured and restart_safe, 1 measured and not safe or a
# restart never answered, 2 usage error, 3 korid not running.

set -euo pipefail
export LC_ALL=C

runs=10
korictl=target/release/korictl
out=docs/update-restart-validation.json
# How long one restart may take to answer before the run gives up on it.
readonly ANSWER_LIMIT_S=60
# How long the new daemon has to publish a Kraken sample after it answers.
readonly SAMPLE_LIMIT_S=10
# The pause between two restarts. systemd refuses a sixth start inside
# StartLimitIntervalSec (10 s by default, StartLimitBurst 5): a first run that
# restarted back to back had its fifth restart refused and left korid stopped.
readonly PACE_S=4

while [ $# -gt 0 ]; do
    case "$1" in
        --runs) runs=$2; shift 2 ;;
        --korictl) korictl=$2; shift 2 ;;
        --out) out=$2; shift 2 ;;
        *) echo "measure-restart: unknown option $1" >&2; exit 2 ;;
    esac
done

if ! systemctl --user is-active --quiet korid; then
    echo "measure-restart: korid.service is not active" >&2
    exit 3
fi

now_ms() { echo $(( $(date +%s%N) / 1000000 )); }

# The pump and fan rpm of a telemetry document, or null when not valid.
readings() {
    jq -c '{pump_rpm: (.kraken.pump.rpm | if .reading == "valid" then .value else null end),
            fan_rpm: (.kraken.fan.rpm | if .reading == "valid" then .value else null end),
            pump_duty: (.kraken.pump.duty | if .reading == "valid" then .value else null end),
            fan_duty: (.kraken.fan.duty | if .reading == "valid" then .value else null end),
            liquid_c: (.kraken.liquid_temperature_c | if .reading == "valid" then .value else null end),
            at_unix_ms: .kraken.at_unix_ms}'
}

# Telemetry sampled after `after_ms`, waiting for the new daemon's first pass.
telemetry_after() {
    local after_ms=$1 deadline=$(( $(now_ms) + SAMPLE_LIMIT_S * 1000 )) doc
    while [ "$(now_ms)" -lt "$deadline" ]; do
        if doc=$("$korictl" telemetry 2>/dev/null) &&
            [ "$(jq -r --argjson after "$after_ms" \
                '(.kraken.at_unix_ms // 0) > $after and .kraken.pump.rpm.reading == "valid"' \
                <<<"$doc")" = true ]; then
            readings <<<"$doc"
            return 0
        fi
        sleep 0.1
    done
    echo null
}

status_before=$("$korictl" status)
profile_before=$(jq -c '.active_profile' <<<"$status_before")
cooling_before=$(jq -c '.cooling.committed' <<<"$status_before")
capabilities=$("$korictl" capabilities)
firmware=$(jq -c '[.devices[] | {id: .usb.id, product: .usb.product.value,
    bcd_device: .usb.firmware.value, rgb: .rgb.firmware.value?, lcd: .lcd.firmware.value?}]' \
    <<<"$capabilities")
daemon_version=$(jq -r '.daemon_version' <<<"$status_before")
korid_exe=$(readlink "/proc/$(systemctl --user show -p MainPID --value korid)/exe")

samples=()
safe=true
for run in $(seq 1 "$runs"); do
    before=$("$korictl" telemetry | readings)
    start=$(now_ms)
    if ! systemctl --user restart korid; then
        # Never leave the machine without its daemon: clear the start limit,
        # start it again, and stop measuring.
        systemctl --user reset-failed korid || true
        systemctl --user start korid || true
        echo "measure-restart: run $run: the restart was refused; korid started again" >&2
        safe=false
        samples+=("$(jq -cn --argjson run "$run" --argjson before "$before" \
            '{run: $run, answered_ms: null, before: $before, after: null, refused: true}')")
        break
    fi
    answered=null
    while [ $(( $(now_ms) - start )) -lt $(( ANSWER_LIMIT_S * 1000 )) ]; do
        if "$korictl" --timeout 1 version 2>/dev/null | jq -e '.daemon_version' >/dev/null; then
            answered=$(( $(now_ms) - start ))
            break
        fi
        sleep 0.05
    done
    if [ "$answered" = null ]; then
        safe=false
        after=null
    else
        after=$(telemetry_after "$start")
    fi
    sample=$(jq -cn --argjson run "$run" --argjson ms "$answered" \
        --argjson before "$before" --argjson after "$after" \
        '{run: $run, answered_ms: $ms, before: $before, after: $after}')
    # A channel that turned non-zero before and reads zero, or nothing, after.
    if [ "$(jq -r '[ "pump_rpm", "fan_rpm" ][] as $k
            | (.before[$k] // 0) > 0 and ((.after // {})[$k] // 0) == 0' <<<"$sample" \
            | grep -c true)" -gt 0 ]; then
        safe=false
    fi
    samples+=("$sample")
    echo "measure-restart: run $run answered in ${answered} ms" >&2
    sleep "$PACE_S"
done

status_after=$("$korictl" status)
profile_after=$(jq -c '.active_profile' <<<"$status_after")
cooling_after=$(jq -c '.cooling.committed' <<<"$status_after")

printf '%s\n' "${samples[@]}" | jq -s \
    --arg measured_at "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
    --arg version "$daemon_version" \
    --arg korid "$korid_exe" \
    --arg pace "$PACE_S" \
    --argjson firmware "$firmware" \
    --argjson safe "$safe" \
    --argjson profile_before "$profile_before" \
    --argjson profile_after "$profile_after" \
    --argjson cooling_before "$cooling_before" \
    --argjson cooling_after "$cooling_after" '
    def median: sort | if length % 2 == 1 then .[length / 2 | floor]
        else (.[length / 2 - 1] + .[length / 2]) / 2 end;
    ([.[].answered_ms | select(. != null)]) as $times
    | ($times | max) as $max
    | {
        measured_at: $measured_at,
        kori_version: $version,
        korid: $korid,
        firmware: $firmware,
        method: "systemctl --user restart korid, timed to the first korictl version carrying daemon_version, restarts spaced by \($pace) s",
        runs: length,
        median_ms: ($times | median),
        max_ms: $max,
        validation_window_s: (if $max == null then null
            elif $max <= 10000 then 20
            else ((2 * $max + 999) / 1000 | floor) end),
        restart_safe: ($safe and ($times | length) == length),
        active_profile: {before: $profile_before, after: $profile_after},
        cooling_unchanged: ($cooling_before == $cooling_after),
        samples: .
    }' > "$out"

jq '{runs, median_ms, max_ms, validation_window_s, restart_safe, active_profile, cooling_unchanged}' "$out" >&2
[ "$(jq -r .restart_safe "$out")" = true ]
