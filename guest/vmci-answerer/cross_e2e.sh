#!/bin/bash
# cross_e2e.sh — cross-implementation seat E2E regression.
#
# Host Rust (rope-launch --seat-tcp, seat-arm-probe) talking to
# the real guest C core (seat_core.c) over a real loopback TCP
# socket, svc82 logon-arm then svc81 fence-establish. The two
# implementations were only ever tested against their own
# stubs; this catches wire drift here instead of on Mikal's PC.
#
# Honest outcome: guest answers established=false on both arms
# (no NK hive mount / SOFTWARE merge / LSA secret / autologon
# wired guest-side yet), rope refuses launch fail-closed at the
# logon-arm stage and never sends svc81; seat-arm-probe sends
# svc82 then svc81 on one connection (rope order) and checks
# both replies parse host-side with established=false.
#
# Membrane exact: container/Actions loopback, portable C core
# with no Windows layer (seat_tcp_linux, NULL callbacks). Not
# PC, not vsock/VMCI, not an NK guest, fence/logon NOT
# established, driver not ready to test, RustyTree not built.
#
# Optional Wine leg: CROSS_E2E_WINE=1 also builds
# vmci-answerer.exe with mingw into the temp dir (never the
# tree) and runs it under Wine --tcp <port> --once, then the
# same probe + rope checks against the real Windows exe.
# Needs wine + x86_64-w64-mingw32-gcc; off by default so
# (Wine calls unset TMPDIR: wine 9.0 aborts free()ing when
# TMPDIR points at a non-/tmp dir in this container.)
# Actions runs the portable shape only.
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
TMP="$(mktemp -d "${TMPDIR:-/tmp}/cross-e2e.XXXXXX")"
SRV_PID=""
cleanup() {
    if [ -n "$SRV_PID" ]; then kill "$SRV_PID" 2>/dev/null || true; fi
    if [ -d "$TMP/wineprefix" ]; then
        env -u TMPDIR WINEPREFIX="$TMP/wineprefix" wineserver -k 2>/dev/null || true
        sleep 1
    fi
    rm -rf "$TMP"
}
trap cleanup EXIT

echo "== build guest C core (portable Linux TCP wrapper) =="
gcc -O2 -Wall -Wextra -std=c11 -o "$TMP/seat_tcp_linux" \
    "$HERE/seat_tcp_linux.c" "$HERE/seat_core.c"

echo "== build host Rust (rope-launch + seat-arm-probe) =="
(cd "$ROOT/lx-services/rope-launch" && cargo build --quiet)
(cd "$ROOT/lx-services/vmci-seat" && cargo build --quiet --bin seat-arm-probe)
ROPE="$ROOT/lx-services/rope-launch/target/debug/rope-launch"
PROBE="$ROOT/lx-services/vmci-seat/target/debug/seat-arm-probe"

# start_server <logfile> [wine-exe]
# Sets ADDR and SRV_PID. Portable: ephemeral port read from the
# listening line. Wine exe: main_win.c treats --tcp 0 as VMCI
# mode, so a fixed high loopback port is used there.
start_server() {
    local log="$1" exe="${2:-}"
    : > "$log"
    if [ -n "$exe" ]; then
        local port=$((28000 + ($$ % 1000)))
        ADDR="127.0.0.1:$port"
        env -u TMPDIR WINEARCH=win64 WINEPREFIX="$TMP/wineprefix" WINEDEBUG=-all \
            timeout 60 wine "$exe" --tcp "$port" --once \
            > "$log" 2>&1 &
    else
        "$TMP/seat_tcp_linux" --tcp 0 --once > "$log" 2>&1 &
    fi
    SRV_PID=$!
    local i
    for i in $(seq 1 300); do
        if grep -q "listening TCP" "$log" 2>/dev/null; then
            if [ -z "$exe" ]; then
                ADDR="$(sed -n 's/.*listening TCP \(127\.0\.0\.1:[0-9]*\).*/\1/p' "$log" | head -1)"
            fi
            [ -n "${ADDR:-}" ] && return 0
        fi
        kill -0 "$SRV_PID" 2>/dev/null || break
        sleep 0.1
    done
    echo "FAIL server did not start; log:" >&2
    cat "$log" >&2
    return 1
}

wait_server() {
    local log="$1" rc=0
    wait "$SRV_PID" || rc=$?
    SRV_PID=""
    cat "$log"
    if [ "$rc" -ne 0 ]; then
        echo "FAIL server exit=$rc" >&2
        return 1
    fi
    echo "server exit=0"
}

check_rope_refuses() {
    local tag="$1"
    echo "== rope-launch --seat-tcp $ADDR ($tag) =="
    local out rc=0
    out="$("$ROPE" oldgame.exe --work "$TMP/work-$tag" \
        --seat-tcp "$ADDR" 2>&1)" || rc=$?
    echo "$out"
    echo "rope exit=$rc"
    [ "$rc" -eq 1 ] || { echo "FAIL rope exit != 1" >&2; return 1; }
    grep -qF "rope: FAILED logon-arm: not established, logon-arm refusal guest answerer recorded the logon arm; SOFTWARE hive merge/LSA secret/autologon not wired in guest answerer yet, launch must not proceed (launch not proceeding)" <<<"$out" || {
        echo "FAIL rope refusal text mismatch" >&2; return 1; }
    [ ! -e "$TMP/work-$tag/package-out" ] || {
        echo "FAIL package-out created after refusal" >&2; return 1; }
    echo "PASS rope refuses launch fail-closed at svc82 ($tag)"
}

check_probe() {
    local tag="$1"
    echo "== seat-arm-probe $ADDR ($tag: svc82 then svc81, one connection) =="
    local out rc=0
    out="$("$PROBE" "$ADDR" "$TMP/work-$tag/profile" 2>&1)" || rc=$?
    echo "$out"
    echo "probe exit=$rc"
    [ "$rc" -eq 0 ] || { echo "FAIL probe exit != 0" >&2; return 1; }
    grep -qF "svc82 logon-arm: established=false" <<<"$out"
    grep -qF "svc81 fence-establish: established=false" <<<"$out"
    grep -qF "PASS seat-arm-probe svc82+svc81 established=false" <<<"$out"
    echo "PASS probe svc82+svc81 established=false ($tag)"
}

start_server "$TMP/srv-rope.log"
check_rope_refuses portable
wait_server "$TMP/srv-rope.log"

start_server "$TMP/srv-probe.log"
check_probe portable
wait_server "$TMP/srv-probe.log"

if [ "${CROSS_E2E_WINE:-0}" = "1" ]; then
    echo "== Wine leg: mingw vmci-answerer.exe --tcp under Wine =="
    command -v wine >/dev/null || { echo "FAIL wine not found" >&2; exit 1; }
    command -v x86_64-w64-mingw32-gcc >/dev/null || {
        echo "FAIL x86_64-w64-mingw32-gcc not found" >&2; exit 1; }
    x86_64-w64-mingw32-gcc -O2 -Wall -Wextra -std=c11 \
        -o "$TMP/vmci-answerer.exe" \
        "$HERE/main_win.c" "$HERE/reg_win.c" "$HERE/win_list.c" \
        "$HERE/spawn_win.c" "$HERE/event_win.c" "$HERE/input_win.c" \
        "$HERE/file_win.c" "$HERE/state_win.c" "$HERE/seat_core.c" \
        -lws2_32 -ladvapi32 -luser32
    # Pre-create the prefix: first-run prefix creation inside
    # the server invocation aborts in some containers
    # (wine 9.0, no wine32); wineboot alone succeeds.
    env -u TMPDIR WINEARCH=win64 WINEPREFIX="$TMP/wineprefix" WINEDEBUG=-all \
        timeout 60 wine wineboot --init >/dev/null 2>&1 || true
    start_server "$TMP/srv-wine-probe.log" "$TMP/vmci-answerer.exe"
    check_probe wine
    wait_server "$TMP/srv-wine-probe.log"
    start_server "$TMP/srv-wine-rope.log" "$TMP/vmci-answerer.exe"
    check_rope_refuses wine
    wait_server "$TMP/srv-wine-rope.log"
fi

echo "PASS cross-e2e seat svc82+svc81 Rust<->C established=false (membrane loopback; fence/logon NOT established)"
