#!/bin/sh
# Differential installer harness (DeepSeek overlap-merge proof shape).
# Lane A: stock Wine        — hard installer MUST fail (fixture valid)
# Lane B: RustyTree translator-on-Wine (NOT native Windows, NOT
# heart-backed) — installer should succeed + run marker
# Lane C: Windows golden reference (optional, RT_GOLDEN_LOG=<log>)
# Neko local label: lane B is translator on Wine, not NK heart-backed.
# wineserver stays authoritative co-located in lane B (not deleted).
# Lanes run SEQUENTIALLY (quiet machine), prefixes PRE-CREATED via
# wineboot --init in a separate step so fresh-prefix hang cannot mask
# the installer result. MSI lanes capture /l*v verbose log.
#
# Usage: installer-differential.sh <installer.exe|msi> [args...]
# Env: RT_STOCK_WINE (default wine), RT_TRANSLATOR_WINE (required for B),
#      RT_TIMEOUT (default 600), RT_BOOT_TIMEOUT (default 300),
#      RT_OUT (default /tmp/rt-installer-out),
#      RT_MARKER (path glob under prefix proving install, optional),
#      RT_RUN (exe path relative to prefix drive_c to smoke-run, optional),
#      RT_RUN_ARGS / RT_RUN_TIMEOUT (smoke-run args/timeout), RT_WINEDEBUG,
#      RT_GOLDEN_LOG (lane C reference log, optional)
set -u
INSTALLER=${1:?usage: installer-differential.sh <installer> [args...]}
shift
OUT=${RT_OUT:-/tmp/rt-installer-out}
TIMEOUT=${RT_TIMEOUT:-600}
BOOT_TIMEOUT=${RT_BOOT_TIMEOUT:-300}
mkdir -p "$OUT"
export DISPLAY=${DISPLAY:-:96}

stop_server() {
    winebin=$1; prefix=$2
    ws="${winebin%/*}/../server/wineserver"
    [ -x "$ws" ] || ws=wineserver
    WINEPREFIX="$prefix" "$ws" -k 2>/dev/null || true
}

run_lane() {
    lane=$1; winebin=$2; prefix=$3; shift 3
    log="$OUT/lane-$lane.log"
    msilog="$OUT/lane-$lane-msi.log"
    rm -rf "$prefix"
    echo "lane=$lane wine=$winebin prefix=$prefix precreate"
    WINEPREFIX="$prefix" WINEDEBUG=${RT_WINEDEBUG:--all} WINEDLLOVERRIDES="mscoree,mshtml=" \
        timeout "$BOOT_TIMEOUT" "$winebin" wineboot --init \
        >"$OUT/lane-$lane-wineboot.log" 2>&1
    boot_rc=$?
    stop_server "$winebin" "$prefix"
    if [ "$lane" = B ] && [ -n "${RT_WOW64_BUILD:-}" ]; then
        # 32-bit MSI custom-action server launches
        # C:\windows\syswow64\msiexec.exe by path; wow64 build tree
        # builtins must be populated into the prefix (packaging step).
        mkdir -p "$prefix/drive_c/windows/syswow64" "$prefix/drive_c/windows/system32"
        cp "$RT_WOW64_BUILD"/dlls/*/i386-windows/*.dll "$prefix/drive_c/windows/syswow64/" 2>/dev/null || true
        cp "$RT_WOW64_BUILD"/programs/*/i386-windows/*.exe "$prefix/drive_c/windows/syswow64/" 2>/dev/null || true
        cp "$RT_WOW64_BUILD"/dlls/*/x86_64-windows/*.dll "$prefix/drive_c/windows/system32/" 2>/dev/null || true
        cp "$RT_WOW64_BUILD"/programs/*/x86_64-windows/*.exe "$prefix/drive_c/windows/system32/" 2>/dev/null || true
        echo "lane=B wow64_populated=$RT_WOW64_BUILD"
    fi
    echo "lane=$lane wineboot_exit=$boot_rc"
    echo "lane_${lane}_wineboot_exit=$boot_rc" >>"$OUT/counters.txt"
    case "$INSTALLER" in
        *.msi|*.MSI)
            winpath="Z:$(printf '%s' "$INSTALLER" | sed 's|/|\\|g')"
            winlog="Z:$(printf '%s' "$msilog" | sed 's|/|\\|g')"
            set -- msiexec /i "$winpath" /l*v "$winlog" "$@" ;;
        *) set -- "$INSTALLER" "$@" ;;
    esac
    WINEPREFIX="$prefix" WINEDEBUG=${RT_WINEDEBUG:--all} WINEDLLOVERRIDES="mscoree,mshtml=" \
        timeout "$TIMEOUT" "$winebin" "$@" >"$log" 2>&1
    rc=$?
    # stop only this lane's wineserver (never a running installer elsewhere)
    stop_server "$winebin" "$prefix"
    marker=no
    if [ -n "${RT_MARKER:-}" ]; then
        find "$prefix" -path "*$RT_MARKER" -print -quit 2>/dev/null | grep -q . && marker=yes
    fi
    run_rc=skipped
    if [ "$marker" = yes ] && [ -n "${RT_RUN:-}" ]; then
        # RT_RUN_ARGS intentionally word-split (e.g. --no-sandbox)
        WINEPREFIX="$prefix" WINEDEBUG=${RT_WINEDEBUG:--all} \
            timeout "${RT_RUN_TIMEOUT:-60}" "$winebin" "C:\\$RT_RUN" ${RT_RUN_ARGS:-} \
            >"$OUT/lane-$lane-run.log" 2>&1
        run_rc=$?
        stop_server "$winebin" "$prefix"
    fi
    echo "lane=$lane exit=$rc marker=$marker run_exit=$run_rc log=$log msilog=$msilog"
    echo "lane_${lane}_exit=$rc" >>"$OUT/counters.txt"
    echo "lane_${lane}_marker=$marker" >>"$OUT/counters.txt"
    echo "lane_${lane}_run_exit=$run_rc" >>"$OUT/counters.txt"
    [ -f "$msilog" ] && tail -5 "$msilog" | sed "s/^/lane-$lane-msi| /"
    tail -5 "$log" | sed "s/^/lane-$lane| /"
}

: >"$OUT/counters.txt"
echo "installer=$INSTALLER" >>"$OUT/counters.txt"
if [ "${RT_SKIP_A:-0}" = 1 ]; then
    echo "lane=A skipped RT_SKIP_A=1 (prior recorded run stands)"
    echo "lane_A_exit=skipped" >>"$OUT/counters.txt"
else
    run_lane A "${RT_STOCK_WINE:-wine}" "$OUT/prefix-stock" "$@"
fi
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
