#!/bin/bash
# cross_e2e.sh — cross-implementation seat E2E regression.
#
# Host Rust (rope-launch --seat-tcp, seat-arm-probe,
# seat-session) talking to the real guest C core (seat_core.c)
# over a real loopback TCP socket, svc82 logon-arm then svc81
# fence-establish, plus the svc83 logoff / svc84 shutdown
# session lifecycle, the svc85 clipboard state machine,
# and svc86 shell-merge guest records against the same
# guest C state. The two
# implementations were only ever tested against their own
# stubs; this catches wire drift here instead of on Mikal's PC.
#
# Honest outcome: guest answers established=false on both arms
# (no NK hive mount / SOFTWARE merge / LSA secret / autologon
# wired guest-side yet), rope refuses launch fail-closed at the
# logon-arm stage and never sends svc81; seat-arm-probe sends
# svc82 then svc81 on one connection (rope order) and checks
# both replies parse host-side with established=false.
# seat-session lifecycle (separate connections, guest state
# persistent): logoff/shutdown before arm refuse
# no-session-armed, svc82 arm records (established=false),
# wrong-user/wrong-session/session-zero logoff refuse exact,
# logoff accepted logged_off=1 established=0, shutdown after
# logoff refuses (exclusive), re-arm then shutdown accepted
# shut_down=1 established=0 (powers nothing off), logoff
# after shutdown refuses. seat-session clipboard (separate
# connections, guest state persistent): advertise before arm
# and session-zero arm refuse, arm binds the one
# session+user (second owner refused), advertise/request/
# supply delayed-render round-trip parses host-side
# (ticket=1, bytes=12, payload never echoed), stale/
# pending/wrong-ticket/reused-ticket refusals exact,
# CF_HDROP canonical file-list legs (relative supply
# refuses bad-file-list ticket consumed, absolute guest
# path list supplies bytes=21), bad-hex and
# plaintext-password-field legs answer
# STATUS_INVALID_PARAMETER un-echoed with no state change,
# clear increments generation and renders then refuse.
# Membrane exact: established=false always, ends no NK
# guest session, no real clipboard touched, guest run
# unproven. seat-session shell (separate connections,
# guest state persistent): recorded shell-merge records
# (stub agent payload) win/tray-add/tray-update accepted
# established=0, duplicate/stale/unknown/zero-surface
# refused exact, snapshot reads merged guest truth back
# (grouped taskbar line), click/tray-click route
# guest-focus/guest-tray, stale click refused. No real
# ManagedShell agent or guest window touched.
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
    "$HERE/seat_tcp_linux.c" "$HERE/seat_core.c" \
    "$HERE/clip_listener.c" "$HERE/clip_source.c"

echo "== build host Rust (rope-launch + seat-arm-probe + seat-session) =="
(cd "$ROOT/lx-services/rope-launch" && cargo build --quiet)
(cd "$ROOT/lx-services/vmci-seat" && cargo build --quiet --bin seat-arm-probe --bin seat-session)
ROPE="$ROOT/lx-services/rope-launch/target/debug/rope-launch"
PROBE="$ROOT/lx-services/vmci-seat/target/debug/seat-arm-probe"
SESSION="$ROOT/lx-services/vmci-seat/target/debug/seat-session"

# start_server <logfile> [wine-exe] [once=1]
# once=0 serves connections until stop_server kills it
# (lifecycle legs are separate seat-session connections
# against persistent guest state).
# Sets ADDR and SRV_PID. Portable: ephemeral port read from the
# listening line. Wine exe: main_win.c treats --tcp 0 as VMCI
# mode, so a fixed high loopback port is used there.
start_server() {
    local log="$1" exe="${2:-}" once="${3:-1}"
    : > "$log"
    if [ -n "$exe" ]; then
        local port=$((28000 + ($$ % 1000)))
        ADDR="127.0.0.1:$port"
        local once_arg=()
        [ "$once" = "1" ] && once_arg=(--once)
        env -u TMPDIR WINEARCH=win64 WINEPREFIX="$TMP/wineprefix" WINEDEBUG=-all \
            timeout 60 wine "$exe" --tcp "$port" "${once_arg[@]}" \
            > "$log" 2>&1 &
    else
        if [ "$once" = "1" ]; then
            "$TMP/seat_tcp_linux" --tcp 0 --once > "$log" 2>&1 &
        else
            "$TMP/seat_tcp_linux" --tcp 0 > "$log" 2>&1 &
        fi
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

# stop_server <logfile>: kill a multi-connection server
# (lifecycle legs); its exit is our kill, not a result.
stop_server() {
    local log="$1"
    kill "$SRV_PID" 2>/dev/null || true
    wait "$SRV_PID" 2>/dev/null || true
    SRV_PID=""
    cat "$log"
}

# session_leg <want-rc> <want-grep> <args...>
session_leg() {
    local want_rc="$1" want="$2"; shift 2
    local out rc=0
    out="$("$SESSION" "$@" 2>&1)" || rc=$?
    echo "$out"
    echo "seat-session $1 exit=$rc"
    [ "$rc" -eq "$want_rc" ] || {
        echo "FAIL seat-session $* exit=$rc want $want_rc" >&2
        return 1; }
    grep -qF "$want" <<<"$out" || {
        echo "FAIL seat-session $* missing: $want" >&2; return 1; }
}

check_lifecycle() {
    local tag="$1"
    echo "== seat-session lifecycle $ADDR ($tag: svc83/84 vs guest C) =="
    session_leg 2 "seat-session svc83 logged_off=0 established=0 steps_ok=0 steps_total=1 session=1 user=mikal force=0 reason=no-session-armed" \
        logoff "$ADDR" --session 1 --user mikal
    session_leg 2 "seat-session svc84 shut_down=0 established=0 steps_ok=0 steps_total=1 session=1 user=mikal force=0 reason=no-session-armed" \
        shutdown "$ADDR" --session 1 --user mikal
    # svc82 arm: guest records, established=0 (exit 2 exact).
    session_leg 2 "seat-session svc82 established=0 steps_ok=1 steps_total=2 unwound=0 session=1 user=mikal" \
        logon-arm "$ADDR" --user mikal --domain RUSTYTREE \
        --secret-ref lsa:DefaultPassword --session 1
    session_leg 2 "reason=wrong-user" \
        logoff "$ADDR" --session 1 --user other
    session_leg 2 "reason=wrong-session" \
        logoff "$ADDR" --session 2 --user mikal
    session_leg 2 "reason=session-zero" \
        logoff "$ADDR" --session 0 --user mikal
    session_leg 0 "seat-session svc83 logged_off=1 established=0 steps_ok=3 steps_total=3 session=1 user=mikal force=0 reason=none" \
        logoff "$ADDR" --session 1 --user mikal
    session_leg 2 "reason=no-session-armed" \
        shutdown "$ADDR" --session 1 --user mikal
    session_leg 2 "seat-session svc82 established=0" \
        logon-arm "$ADDR" --user mikal --domain RUSTYTREE \
        --secret-ref lsa:DefaultPassword --session 1
    session_leg 0 "seat-session svc84 shut_down=1 established=0 steps_ok=3 steps_total=3 session=1 user=mikal force=1 reason=none" \
        shutdown "$ADDR" --session 1 --user mikal --force
    session_leg 2 "reason=no-session-armed" \
        logoff "$ADDR" --session 1 --user mikal
    echo "PASS lifecycle svc82->svc83 + re-arm->svc84 established=false exclusive ($tag)"
}

check_clipboard() {
    local tag="$1"
    echo "== seat-session clipboard $ADDR ($tag: svc85 vs guest C) =="
    session_leg 2 "seat-session svc85 verb=advertise accepted=0 established=0 generation=0 formats=0 session=1 user=mikal reason=not-armed" \
        clipboard "$ADDR" --verb advertise --session 1 --user mikal \
        --formats cf-unicodetext
    session_leg 2 "reason=session-zero" \
        clipboard "$ADDR" --verb arm --session 0 --user mikal
    session_leg 0 "seat-session svc85 verb=arm accepted=1 established=0 generation=0 formats=0 session=1 user=mikal reason=none" \
        clipboard "$ADDR" --verb arm --session 1 --user mikal
    session_leg 2 "reason=owner-armed" \
        clipboard "$ADDR" --verb arm --session 1 --user other
    session_leg 0 "seat-session svc85 verb=advertise accepted=1 established=0 generation=1 formats=2 session=1 user=mikal reason=none" \
        clipboard "$ADDR" --verb advertise --session 1 --user mikal \
        --formats cf-unicodetext,cf-hdrop
    session_leg 2 "verb=advertise accepted=0 established=0 generation=1 formats=2 session=1 user=mikal reason=unknown-format" \
        clipboard "$ADDR" --verb advertise --session 1 --user mikal \
        --formats cf-unicodetext,text/html
    session_leg 2 "reason=stale-generation" \
        clipboard "$ADDR" --verb request --session 1 --user mikal \
        --format cf-unicodetext --generation 0
    session_leg 0 "svc85: clipboard verb=request ticket=1 format=cf-unicodetext generation=1" \
        clipboard "$ADDR" --verb request --session 1 --user mikal \
        --format cf-unicodetext --generation 1
    session_leg 2 "reason=render-pending" \
        clipboard "$ADDR" --verb request --session 1 --user mikal \
        --format cf-hdrop --generation 1
    # Bad-hex supply: STATUS_INVALID_PARAMETER (-1073741811),
    # ticket not consumed (supply below still lands).
    session_leg 6 "svc85 clipboard verb=supply: GuestStatus(-1073741811)" \
        clipboard "$ADDR" --verb supply --session 1 --user mikal \
        --ticket 1 --data-hex zz
    session_leg 2 "reason=no-such-ticket" \
        clipboard "$ADDR" --verb supply --session 1 --user mikal \
        --ticket 99 --data-hex 6800
    local out rc=0
    out="$("$SESSION" clipboard "$ADDR" --verb supply --session 1 \
        --user mikal --ticket 1 \
        --data-hex 680065006c006c006f000000 2>&1)" || rc=$?
    echo "$out"
    echo "seat-session clipboard supply exit=$rc"
    [ "$rc" -eq 0 ] || { echo "FAIL clipboard supply exit" >&2; return 1; }
    grep -qF "svc85: clipboard verb=supply format=cf-unicodetext generation=1 bytes=12" <<<"$out"
    if grep -qF "680065006c006c006f000000" <<<"$out"; then
        echo "FAIL clipboard supply payload echoed" >&2; return 1
    fi
    session_leg 2 "reason=no-such-ticket" \
        clipboard "$ADDR" --verb supply --session 1 --user mikal \
        --ticket 1 --data-hex 6800
    # CF_HDROP canonical seat file list: relative path
    # refuses bad-file-list (ticket consumed), absolute
    # guest path verbatim supplies; payload never echoed.
    session_leg 0 "svc85: clipboard verb=request ticket=2 format=cf-hdrop generation=1" \
        clipboard "$ADDR" --verb request --session 1 --user mikal \
        --format cf-hdrop --generation 1
    session_leg 2 "verb=supply accepted=0 established=0 generation=1 formats=2 session=1 user=mikal reason=bad-file-list" \
        clipboard "$ADDR" --verb supply --session 1 --user mikal \
        --ticket 2 --data-hex 72656c61746976652e7478740a
    session_leg 0 "svc85: clipboard verb=request ticket=3 format=cf-hdrop generation=1" \
        clipboard "$ADDR" --verb request --session 1 --user mikal \
        --format cf-hdrop --generation 1
    session_leg 0 "svc85: clipboard verb=supply format=cf-hdrop generation=1 bytes=21" \
        clipboard "$ADDR" --verb supply --session 1 --user mikal \
        --ticket 3 --data-hex 433a5c55736572735c6d696b616c5c612e7478740a
    # Host-supply (no ticket, host-origin bytes for the
    # guest write): stale generation refuses exact, current
    # generation records; payload never echoed.
    session_leg 2 "verb=host-supply accepted=0 established=0 generation=1 formats=2 session=1 user=mikal reason=stale-generation" \
        clipboard "$ADDR" --verb host-supply --session 1 --user mikal \
        --format cf-hdrop --generation 99 \
        --data-hex 2f7372762f73686172652f612e7478740a
    session_leg 0 "svc85: clipboard verb=host-supply format=cf-hdrop generation=1 bytes=17" \
        clipboard "$ADDR" --verb host-supply --session 1 --user mikal \
        --format cf-hdrop --generation 1 \
        --data-hex 2f7372762f73686172652f612e7478740a
    # Plaintext password field: INVALID, value un-echoed,
    # generation unchanged (clear below lands at 2).
    rc=0
    out="$("$SESSION" clipboard "$ADDR" --verb clear --session 1 \
        --user mikal --extra password=hunter2secret 2>&1)" || rc=$?
    echo "$out"
    echo "seat-session clipboard plaintext exit=$rc"
    [ "$rc" -eq 6 ] || { echo "FAIL clipboard plaintext exit" >&2; return 1; }
    grep -qF "GuestStatus(-1073741811)" <<<"$out"
    if grep -qF "hunter2secret" <<<"$out"; then
        echo "FAIL clipboard plaintext echoed" >&2; return 1
    fi
    session_leg 0 "seat-session svc85 verb=clear accepted=1 established=0 generation=2 formats=0 session=1 user=mikal reason=none" \
        clipboard "$ADDR" --verb clear --session 1 --user mikal
    session_leg 2 "reason=nothing-advertised" \
        clipboard "$ADDR" --verb request --session 1 --user mikal \
        --format cf-unicodetext --generation 2
    # Virtual-file FileContents streaming: descriptor
    # (one file streamed.bin, size 5) host-supplied at
    # generation 3, per-index chunked stream, mismatch
    # aborts whole, clean stream finishes exact.
    session_leg 0 "verb=advertise accepted=1 established=0 generation=3 formats=2" \
        clipboard "$ADDR" --verb advertise --session 1 --user mikal \
        --formats filegroupdescriptorw,filecontents
    local desc_hex
    desc_hex=$(python3 -c '
import struct
d = bytearray(592)
struct.pack_into("<I", d, 0, 0x44)
struct.pack_into("<I", d, 36, 0x80)
struct.pack_into("<I", d, 68, 5)
name = "streamed.bin".encode("utf-16-le")
d[72:72+len(name)] = name
print((struct.pack("<I", 1) + bytes(d)).hex())')
    session_leg 2 "verb=stream-begin accepted=0 established=0 generation=3 formats=2 session=1 user=mikal reason=stream-refused" \
        clipboard "$ADDR" --verb stream-begin --session 1 \
        --user mikal --generation 3 --index 0 --total 5
    session_leg 0 "svc85: clipboard verb=host-supply format=filegroupdescriptorw generation=3 bytes=596" \
        clipboard "$ADDR" --verb host-supply --session 1 \
        --user mikal --format filegroupdescriptorw \
        --generation 3 --data-hex "$desc_hex"
    session_leg 0 "svc85: clipboard verb=stream-begin ticket=" \
        clipboard "$ADDR" --verb stream-begin --session 1 \
        --user mikal --generation 3 --index 0 --total 5
    # Ticket counter: request legs above issued 1..3, this
    # begin is 4. Wrong seq aborts the stream whole.
    session_leg 2 "verb=stream-chunk accepted=0 established=0 generation=3 formats=2 session=1 user=mikal reason=stream-refused" \
        clipboard "$ADDR" --verb stream-chunk --session 1 \
        --user mikal --ticket 4 --seq 1 --offset 0 \
        --data-hex 68656c6c6f
    session_leg 0 "svc85: clipboard verb=stream-begin ticket=5 index=0 generation=3 total=5" \
        clipboard "$ADDR" --verb stream-begin --session 1 \
        --user mikal --generation 3 --index 0 --total 5
    session_leg 0 "svc85: clipboard verb=stream-chunk ticket=5 index=0 seq=0 offset=0 bytes=5 received=5" \
        clipboard "$ADDR" --verb stream-chunk --session 1 \
        --user mikal --ticket 5 --seq 0 --offset 0 \
        --data-hex 68656c6c6f
    session_leg 0 "svc85: clipboard verb=stream-finish index=0 generation=3 bytes=5 hash=" \
        clipboard "$ADDR" --verb stream-finish --session 1 \
        --user mikal --ticket 5 --total 5
    # Host->guest virtual writer gen=4: host descriptor +
    # host-stream queue, guest pull exact + EOF.
    session_leg 0 "verb=advertise accepted=1 established=0 generation=4 formats=2" \
        clipboard "$ADDR" --verb advertise --session 1 --user mikal \
        --formats filegroupdescriptorw,filecontents
    session_leg 0 "svc85: clipboard verb=host-supply format=filegroupdescriptorw generation=4 bytes=596" \
        clipboard "$ADDR" --verb host-supply --session 1 \
        --user mikal --format filegroupdescriptorw \
        --generation 4 --data-hex "$desc_hex"
    session_leg 0 "svc85: clipboard verb=host-stream-begin ticket=6 index=0 generation=4 total=5" \
        clipboard "$ADDR" --verb host-stream-begin --session 1 \
        --user mikal --generation 4 --index 0 --total 5
    session_leg 2 "verb=host-stream-pull accepted=0 established=0 generation=4 formats=2 session=1 user=mikal reason=stream-refused" \
        clipboard "$ADDR" --verb host-stream-pull --session 1 \
        --user mikal --generation 4 --index 0 --offset 0 --total 16384
    session_leg 0 "svc85: clipboard verb=host-stream-chunk ticket=6 index=0 seq=0 offset=0 bytes=5 received=5" \
        clipboard "$ADDR" --verb host-stream-chunk --session 1 \
        --user mikal --ticket 6 --seq 0 --offset 0 \
        --data-hex 68656c6c6f
    session_leg 0 "svc85: clipboard verb=host-stream-finish ticket=6 index=0 generation=4 total=5" \
        clipboard "$ADDR" --verb host-stream-finish --session 1 \
        --user mikal --ticket 6 --total 5
    session_leg 0 "eof=0 data-hex=68656c6c6f" \
        clipboard "$ADDR" --verb host-stream-pull --session 1 \
        --user mikal --generation 4 --index 0 --offset 0 --total 16384
    session_leg 0 "eof=1 data-hex=" \
        clipboard "$ADDR" --verb host-stream-pull --session 1 \
        --user mikal --generation 4 --index 0 --offset 5 --total 16384
    echo "PASS clipboard svc85 arm->advertise->request->supply->clear+virtual-stream+host-virtual established=false ($tag)"
}


check_shell() {
    local tag="$1"
    echo "== seat-session shell $ADDR ($tag: svc86 vs guest C) =="
    session_leg 0 "seat-session svc86 verb=snapshot accepted=1 established=0 wins=0 tray=0 reason=none" \
        shell "$ADDR" --record "snapshot"
    session_leg 0 "seat-session svc86 verb=win accepted=1 established=0 wins=1 tray=0 reason=none" \
        shell "$ADDR" --record "win|hwnd:1001|notepad|Untitled - Notepad|1|7"
    session_leg 0 "svc86: win-added hwnd:1002 group=notepad rail_surface=8" \
        shell "$ADDR" --record "win|hwnd:1002|notepad|notes.txt - Notepad|0|8"
    session_leg 0 "seat-session svc86 verb=win accepted=1 established=0 wins=3 tray=0 reason=none" \
        shell "$ADDR" --record "win|hwnd:2001|explorer|Documents|0|9"
    session_leg 0 "seat-session svc86 verb=tray-add accepted=1 established=0 wins=3 tray=1 reason=none" \
        shell "$ADDR" --record "tray-add|tray:simplewall|simplewall 3.8.7"
    session_leg 0 "svc86: tray-added tray:volume" \
        shell "$ADDR" --record "tray-add|tray:volume|Volume"
    session_leg 0 "seat-session svc86 verb=tray-update accepted=1 established=0 wins=3 tray=2 reason=none" \
        shell "$ADDR" --record "tray-update|tray:volume|Volume 40%"
    session_leg 2 "seat-session svc86 verb=win accepted=0 established=0 wins=3 tray=2 reason=duplicate-window" \
        shell "$ADDR" --record "win|hwnd:1001|notepad|duplicate|0|10"
    session_leg 0 "svc86: tray-updated tray:volume tip=Volume 40% icon=win-explorer" \
        shell "$ADDR" --record "tray-update|tray:volume|Volume 40%|icon:win-explorer"
    session_leg 0 "svc86: tray tray:volume tip=Volume 40% icon=win-explorer" \
        shell "$ADDR" --record "snapshot"
    session_leg 2 "reason=bad-tray-icon" \
        shell "$ADDR" --record "tray-add|tray:bad|Bad|icon:"
    session_leg 2 "reason=bad-tray-icon" \
        shell "$ADDR" --record "tray-add|tray:start|Start|icon:win-explorer"
    session_leg 0 "svc86: tray-updated tray:volume tip=Volume 40% icon=win-explorer tooltip=Volume hover 40%" \
        shell "$ADDR" --record "tray-update|tray:volume|Volume 40%|tooltip:Volume hover 40%"
    session_leg 0 "svc86: tray tray:volume tip=Volume 40% icon=win-explorer tooltip=Volume hover 40%" \
        shell "$ADDR" --record "snapshot"
    session_leg 2 "reason=bad-tray-tooltip" \
        shell "$ADDR" --record "tray-add|tray:bad|Bad|tooltip:"
    session_leg 2 "reason=bad-tray-tooltip" \
        shell "$ADDR" --record "tray-add|tray:start|Start|tooltip:Start"
    # Tray px pixels (2026-12-24): 16x16 BGRA hex
    # update/snapshot exact Rust<->C, bad/marker
    # bad-tray-px, px:- clears keeping icon/tooltip.
    local PX="16:$(printf '00112233%.0s' $(seq 256))"
    session_leg 0 "svc86: tray-updated tray:volume tip=Volume 40% icon=win-explorer px=$PX tooltip=Volume hover 40%" \
        shell "$ADDR" --record "tray-update|tray:volume|Volume 40%|px:$PX"
    session_leg 0 "svc86: tray tray:volume tip=Volume 40% icon=win-explorer px=$PX tooltip=Volume hover 40%" \
        shell "$ADDR" --record "snapshot"
    session_leg 2 "reason=bad-tray-px" \
        shell "$ADDR" --record "tray-add|tray:bad|Bad|px:16:zz"
    session_leg 2 "reason=bad-tray-px" \
        shell "$ADDR" --record "tray-add|tray:start|Start|px:$PX"
    session_leg 0 "svc86: tray-updated tray:volume tip=Volume 40% icon=win-explorer tooltip=Volume hover 40%" \
        shell "$ADDR" --record "tray-update|tray:volume|Volume 40%|px:-"
    session_leg 2 "reason=stale-tray" \
        shell "$ADDR" --record "tray-update|tray:ghost|nope"
    session_leg 2 "reason=unknown-record" \
        shell "$ADDR" --record "bogus|record"
    session_leg 2 "reason=rail-surface-zero" \
        shell "$ADDR" --record "win|hwnd:3001|bad|ZeroSurface|0|0"
    session_leg 0 "svc86: click hwnd:1001 route=guest-minimize-toggle group=notepad rail_surface=7 minimize-pending=1" \
        shell "$ADDR" --record "click|hwnd:1001"
    session_leg 0 "svc86: click hwnd:1002 route=guest-focus group=notepad rail_surface=8 focus-pending=2" \
        shell "$ADDR" --record "click|hwnd:1002"
    session_leg 0 "svc86: focus-pending count=2 ids=[minimize:hwnd:1001,focus:hwnd:1002]" \
        shell "$ADDR" --record "snapshot"
    session_leg 0 "svc86: shell binding state=unarmed established=false" \
        shell "$ADDR" --record "snapshot"
    session_leg 0 "svc86: tray-click tray:volume route=guest-tray pending=3" \
        shell "$ADDR" --record "tray-click|tray:volume"
    session_leg 2 "reason=stale-window" \
        shell "$ADDR" --record "click|hwnd:9999"
    session_leg 0 "seat-session svc86 verb=tray-remove accepted=1 established=0 wins=3 tray=1 reason=none" \
        shell "$ADDR" --record "tray-remove|tray:simplewall"
    session_leg 2 "reason=stale-tray" \
        shell "$ADDR" --record "tray-remove|tray:simplewall"
    session_leg 0 "seat-session svc86 verb=win-remove accepted=1 established=0 wins=2 tray=1 reason=none" \
        shell "$ADDR" --record "win-remove|hwnd:2001"
    session_leg 2 "reason=stale-window" \
        shell "$ADDR" --record "win-remove|hwnd:2001"
    session_leg 0 "svc86: taskbar groups=notepad:[hwnd:1001,hwnd:1002] tray=[tray:volume] wins=2" \
        shell "$ADDR" --record "snapshot"
    session_leg 0 "svc86: win-added hwnd:1005 group=notepad rail_surface=1005 owner=hwnd:1001 kind=owned" \
        shell "$ADDR" --record "win|hwnd:1005|notepad|Save As|0|1005|hwnd:1001|owned"
    session_leg 0 "svc86: win-added hwnd:1006 group=notepad rail_surface=1006 owner=hwnd:1001 kind=popup" \
        shell "$ADDR" --record "win|hwnd:1006|notepad|File menu|0|1006|hwnd:1001|popup"
    session_leg 2 "reason=bad-kind" \
        shell "$ADDR" --record "win|hwnd:1007|notepad|T|0|7|hwnd:1001|child"
    session_leg 2 "reason=bad-owner" \
        shell "$ADDR" --record "win|hwnd:1008|notepad|T|0|7|-|owned"
    session_leg 0 "svc86: taskbar groups=notepad:[hwnd:1001,hwnd:1002] tray=[tray:volume] wins=4" \
        shell "$ADDR" --record "snapshot"
    session_leg 0 "svc86: win hwnd:1005 group=notepad title=Save As focused=0 surface=1005 owner=hwnd:1001 kind=owned" \
        shell "$ADDR" --record "snapshot"
    session_leg 0 "svc86: win-added hwnd:1009 group=notepad rail_surface=1009 owner=hwnd:1001 kind=owned modal=1 geom=300,200,400,300" \
        shell "$ADDR" --record "win|hwnd:1009|notepad|Confirm|1|1009|hwnd:1001|owned|1|300,200,400,300"
    session_leg 2 "reason=bad-modal" \
        shell "$ADDR" --record "win|hwnd:1010|notepad|T|0|7|hwnd:1001|popup|1|-"
    session_leg 2 "reason=bad-geometry" \
        shell "$ADDR" --record "win|hwnd:1011|notepad|T|0|7|hwnd:1001|popup|0|1,2,0,4"
    session_leg 0 "svc86: click hwnd:1001 route=guest-focus-modal modal=hwnd:1009 group=notepad rail_surface=1009 focus-pending=4" \
        shell "$ADDR" --record "click|hwnd:1001"
    session_leg 0 "svc86: win hwnd:1009 group=notepad title=Confirm focused=1 surface=1009 owner=hwnd:1001 kind=owned modal=1 geom=300,200,400,300" \
        shell "$ADDR" --record "snapshot"
    session_leg 0 "svc86: win-removed hwnd:1009 focus-return=hwnd:1001 focus-pending=4" \
        shell "$ADDR" --record "win-remove|hwnd:1009"
    session_leg 0 "svc86: grab hwnd:1006 grab=1" \
        shell "$ADDR" --record "grab|hwnd:1006|1"
    session_leg 2 "reason=bad-grab" \
        shell "$ADDR" --record "grab|hwnd:1001|1"
    session_leg 2 "reason=bad-minimized" \
        shell "$ADDR" --record "win|hwnd:1012|g|T|0|7|-|top|0|-|0|2"
    session_leg 0 "svc86: dismiss hwnd:1006 route=guest-dismiss grab=1 dismiss-pending=5" \
        shell "$ADDR" --record "dismiss|hwnd:1006"
    session_leg 0 "svc86: minimize hwnd:1001 min=1 coupled=2" \
        shell "$ADDR" --record "minimize|hwnd:1001"
    session_leg 0 "svc86: win hwnd:1006 group=notepad title=File menu focused=0 surface=1006 owner=hwnd:1001 kind=popup grab=1 hidden=1" \
        shell "$ADDR" --record "snapshot"
    session_leg 0 "svc86: click hwnd:1001 route=guest-focus group=notepad rail_surface=7 focus-pending=6 restore=[hwnd:1001]" \
        shell "$ADDR" --record "click|hwnd:1001"
    session_leg 0 "svc86: restore hwnd:1001 min=0 coupled=2" \
        shell "$ADDR" --record "restore|hwnd:1001"
    session_leg 0 "svc86: win-added hwnd:1013 group=wordpad rail_surface=1013 max=1" \
        shell "$ADDR" --record "win|hwnd:1013|wordpad|max|0|1013|-|top|0|-|0|0|max:1"
    session_leg 2 "reason=bad-maximized" \
        shell "$ADDR" --record "win|hwnd:1014|g|T|0|7|hwnd:1001|owned|0|-|0|0|max:1"
    session_leg 0 "svc86: task-maximize hwnd:1002 route=guest-maximize maximize-pending=7" \
        shell "$ADDR" --record "task-maximize|hwnd:1002"
    session_leg 2 "reason=seat-refused" \
        shell "$ADDR" --record "task-maximize|hwnd:1013"
    session_leg 0 "svc86: win hwnd:1013 group=wordpad title=max focused=0 surface=1013 max=1" \
        shell "$ADDR" --record "snapshot"
    session_leg 0 "svc86: task-restore hwnd:1013 route=guest-restore task-restore-pending=8" \
        shell "$ADDR" --record "task-restore|hwnd:1013"
    session_leg 0 "svc86: task-restore hwnd:1013 route=guest-restore task-restore-pending=8" \
        shell "$ADDR" --record "task-restore|hwnd:1013"
    session_leg 2 "reason=seat-refused" \
        shell "$ADDR" --record "task-restore|hwnd:1002"
    session_leg 2 "reason=stale-window" \
        shell "$ADDR" --record "task-restore|tray:identity"
    session_leg 0 "task-restore:hwnd:1013" \
        shell "$ADDR" --record "snapshot"
    session_leg 0 "svc86: win-added hwnd:1015 group=chat rail_surface=1015 flash=1" \
        shell "$ADDR" --record "win|hwnd:1015|chat|ping|0|1015|-|top|0|-|0|0|max:0|flash:1"
    session_leg 0 "svc86: win hwnd:1015 group=chat title=ping focused=0 surface=1015 flash=1" \
        shell "$ADDR" --record "snapshot"
    session_leg 2 "reason=bad-flashing" \
        shell "$ADDR" --record "win|hwnd:1016|a|t|1|1016|-|top|0|-|0|0|max:0|flash:1"
    session_leg 0 "svc86: win-removed hwnd:1015" \
        shell "$ADDR" --record "win-remove|hwnd:1015"
    session_leg 0 "svc86: win-added hwnd:1015 group=notepad rail_surface=1015 tooltip=agent notes - Notepad" \
        shell "$ADDR" --record "win|hwnd:1015|notepad|agent notes - Notepad|0|1015|tooltip:agent notes - Notepad"
    session_leg 0 "svc86: win hwnd:1015 group=notepad title=agent notes - Notepad focused=0 surface=1015 tooltip=agent notes - Notepad" \
        shell "$ADDR" --record "snapshot"
    session_leg 2 "reason=bad-win-tooltip" \
        shell "$ADDR" --record "win|hwnd:1016|a|t|0|1016|hwnd:1015|owned|tooltip:X"
    session_leg 2 "reason=bad-win-tooltip" \
        shell "$ADDR" --record "win|hwnd:1016|a|t|0|1016|tooltip: x"
    session_leg 0 "svc86: win-removed hwnd:1015" \
        shell "$ADDR" --record "win-remove|hwnd:1015"
    echo "PASS shell svc86 records->snapshot->click focus-pending popup/owned modal/geometry grab/dismiss minimize/restore established=false ($tag)"
}

start_server "$TMP/srv-rope.log"
check_rope_refuses portable
wait_server "$TMP/srv-rope.log"

start_server "$TMP/srv-probe.log"
check_probe portable
wait_server "$TMP/srv-probe.log"

start_server "$TMP/srv-lifecycle.log" "" 0
check_lifecycle portable
stop_server "$TMP/srv-lifecycle.log"

start_server "$TMP/srv-clipboard.log" "" 0
check_clipboard portable
stop_server "$TMP/srv-clipboard.log"

start_server "$TMP/srv-shell.log" "" 0
check_shell portable
stop_server "$TMP/srv-shell.log"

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
        "$HERE/clip_listener.c" "$HERE/clip_source.c" \
        "$HERE/clip_source_win.c" \
        -lws2_32 -ladvapi32 -luser32 -lole32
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
    start_server "$TMP/srv-wine-lifecycle.log" "$TMP/vmci-answerer.exe" 0
    check_lifecycle wine
    stop_server "$TMP/srv-wine-lifecycle.log"
    start_server "$TMP/srv-wine-clipboard.log" "$TMP/vmci-answerer.exe" 0
    check_clipboard wine
    stop_server "$TMP/srv-wine-clipboard.log"
    start_server "$TMP/srv-wine-shell.log" "$TMP/vmci-answerer.exe" 0
    check_shell wine
    stop_server "$TMP/srv-wine-shell.log"
fi

echo "PASS cross-e2e seat svc82+svc81+svc83+svc84+svc85+svc86 Rust<->C established=false (membrane loopback; fence/logon NOT established, logoff/shutdown end no guest session, nothing powered off, no real clipboard touched, no real ManagedShell agent or guest window touched)"
