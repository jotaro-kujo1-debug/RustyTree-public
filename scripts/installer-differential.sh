#!/bin/sh
# Differential installer harness (DeepSeek overlap-merge proof shape).
# Lane A: stock Wine        — hard installer MUST fail (fixture valid)
# Lane B: RustyTree translator Wine — installer should succeed
# Lane C: Windows golden reference (optional, RT_GOLDEN_LOG=<log>)
# Neko local label: lane B is translator on Wine, not NK heart-backed.
# wineserver stays authoritative co-located in lane B (not deleted).
#
# Usage: installer-differential.sh <installer.exe|msi> [args...]
# Env: RT_STOCK_WINE (default wine), RT_TRANSLATOR_WINE (required for B),
#      RT_TIMEOUT (default 180), RT_OUT (default /tmp/rt-installer-out),
#      RT_MARKER (path glob under prefix proving install, optional),
#      RT_GOLDEN_LOG (lane C reference log, optional)
set -u
INSTALLER=${1:?usage: installer-differential.sh <installer> [args...]}
shift
OUT=${RT_OUT:-/tmp/rt-installer-out}
TIMEOUT=${RT_TIMEOUT:-180}
mkdir -p "$OUT"

run_lane() {
    lane=$1; winebin=$2; prefix=$3; shift 3
    log="$OUT/lane-$lane.log"
    rm -rf "$prefix"
    echo "lane=$lane wine=$winebin prefix=$prefix"
    case "$INSTALLER" in
        *.msi|*.MSI) set -- msiexec /i "$INSTALLER" "$@" ;;
        *) set -- "$INSTALLER" "$@" ;;
    esac
    WINEPREFIX="$prefix" WINEDEBUG=-all WINEDLLOVERRIDES="mscoree,mshtml=" \
        timeout "$TIMEOUT" "$winebin" "$@" >"$log" 2>&1
    rc=$?
    # stop only this lane's wineserver (never a running installer elsewhere)
    ws="${winebin%/*}/../server/wineserver"
    [ -x "$ws" ] || ws=wineserver
    WINEPREFIX="$prefix" "$ws" -k 2>/dev/null || true
    marker=no
    if [ -n "${RT_MARKER:-}" ]; then
        # shellcheck disable=SC2086
        ls $prefix/$RT_MARKER >/dev/null 2>&1 && marker=yes
    fi
    echo "lane=$lane exit=$rc marker=$marker log=$log"
    echo "lane_${lane}_exit=$rc" >>"$OUT/counters.txt"
    echo "lane_${lane}_marker=$marker" >>"$OUT/counters.txt"
    tail -5 "$log" | sed "s/^/lane-$lane| /"
}

: >"$OUT/counters.txt"
echo "installer=$INSTALLER" >>"$OUT/counters.txt"
run_lane A "${RT_STOCK_WINE:-wine}" "$OUT/prefix-stock" "$@"
if [ -n "${RT_TRANSLATOR_WINE:-}" ]; then
    run_lane B "$RT_TRANSLATOR_WINE" "$OUT/prefix-translator" "$@"
else
    echo "lane=B skipped RT_TRANSLATOR_WINE unset"
    echo "lane_B_exit=skipped" >>"$OUT/counters.txt"
fi
if [ -n "${RT_GOLDEN_LOG:-}" ] && [ -f "$RT_GOLDEN_LOG" ]; then
    echo "lane=C golden log present: $RT_GOLDEN_LOG"
    echo "lane_C_golden=present" >>"$OUT/counters.txt"
else
    echo "lane=C golden absent (optional, not counted)"
    echo "lane_C_golden=absent" >>"$OUT/counters.txt"
fi
cat "$OUT/counters.txt"
