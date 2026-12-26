#!/bin/bash
# test_shell_agent.sh — guest shell agent origination
# proof chain (membrane, container only).
#
# Relevance, plain: the seat ring owns shared shell
# truth and both taskbars paint from it, so the guest
# arm must originate real window/tray/focus truth with
# the one user's SID/session/profile into svc86. This
# script proves the joined chain end to end:
#   1. shell_agent_probe (fixture source, labelled
#      stand-in) originates records through the real
#      shell_agent.c diff/sanitize/fail-closed path;
#      session-0 and bad-SID fixtures refuse whole.
#   2. Those records cross the seat wire into the Rust
#      stub answerer (seat-session serve-stub), snapshot
#      reads merged truth back, and the dwm-top
#      presenter path (menu-launch.sh
#      --list-shell-taskbar) validates + reconstruction-
#      checks it byte-exact with identity/session/
#      profile/Start markers lifted out of the tray;
#      host clicks queue focus/start intents back
#      (focus-pending exact, guest focus unflipped),
#      stale and duplicate refuse exact.
#   3. Wine leg (when wine + mingw + xvfb present): the
#      real Windows exe (main_win.c + shell_agent_win.c
#      EnumWindows/token SID/session/profile) runs under
#      Wine with RT_SHELL_AGENT=1 beside a real Wine
#      notepad window, originates into its own svc86
#      state, and the same presenter validation passes
#      against it. RT_SHELL_SESSION=1 is the logical-
#      session override (Wine reports no session id);
#      labelled exact. Agent-off leg: no env, snapshot
#      stays empty.
#
# Membrane exact: established=false everywhere, no PC,
# no VM, no real guest run, driver not ready, RustyTree
# not fully built. Guest run only on Mikal exact yes.
# Scratch lives under $HOME: container /tmp is a 512M
# tmpfs and a Wine prefix does not fit.
set -uo pipefail
export PATH="$HOME/.cargo/bin:$PATH"

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
TMP="$(mktemp -d "$HOME/.shell-agent-test.XXXXXX")"
PASS=0; FAIL=0; SKIP=0
PIDS=""
cleanup() {
    for p in $PIDS; do kill "$p" 2>/dev/null || true; done
    if [ -d "$TMP/wineprefix" ]; then
        env -u TMPDIR WINEPREFIX="$TMP/wineprefix" \
            wineserver -k 2>/dev/null || true
        sleep 1
    fi
    rm -rf "$TMP"
}
trap cleanup EXIT

leg() { # leg <name> <0=pass>
    if [ "$2" = 0 ]; then PASS=$((PASS+1)); echo "PASS $1";
    else FAIL=$((FAIL+1)); echo "FAIL $1"; fi
}
has() { grep -qF "$2" "$1"; }

echo "== build probe + seat-session =="
gcc -O2 -Wall -Wextra -std=c11 -o "$TMP/shell_agent_probe" \
    "$HERE/shell_agent_probe.c" "$HERE/shell_agent.c" \
    || { echo "FAIL probe build"; exit 1; }
(cd "$ROOT/lx-services/vmci-seat" && \
    cargo build --quiet --bin seat-session) \
    || { echo "FAIL seat-session build"; exit 1; }
SESSION="$ROOT/lx-services/vmci-seat/target/debug/seat-session"
MENU="$ROOT/lx-services/dwm-top/menu-launch.sh"

cat > "$TMP/fixture.txt" <<'EOF'
identity|S-1-5-21-111-222-333-1001|1|C:\Users\mikal|1
win|7001|4242|notepad.exe|agent notes - Notepad|1
win|7002|4243|explorer.exe|Documents|0
win|7003|4244|brave.exe|RustyTree - Brave|0
tray|probe|Probe|9301|7|32769|4
EOF
cat > "$TMP/expected-records.txt" <<'EOF'
win|hwnd:7001|notepad|agent notes - Notepad|1|7001|tooltip:agent notes - Notepad
win|hwnd:7002|explorer|Documents|0|7002|tooltip:Documents
win|hwnd:7003|brave|RustyTree - Brave|0|7003|tooltip:RustyTree - Brave
tray-add|tray:probe|Probe|hwnd:9301|uid:7|cb:32769|ver:4|hidden:0|icon:-|px:-|tooltip:-
tray-add|tray:start|Start
tray-add|tray:identity|sid=S-1-5-21-111-222-333-1001 session=1
tray-add|tray:profile|C:\Users\mikal
EOF
"$TMP/shell_agent_probe" < "$TMP/fixture.txt" \
    > "$TMP/records.txt" 2> "$TMP/probe.log"; rc=$?
[ $rc = 0 ] && cmp -s "$TMP/records.txt" \
    "$TMP/expected-records.txt" && \
    has "$TMP/probe.log" "originated=7"
leg "probe originates exact 7 records" $?

# Hidden/overflow fixture icon originates hidden:1 exact.
sed 's/tray|probe|Probe|9301|7|32769|4/tray|probe|Probe|9301|7|32769|4|1/' \
    "$TMP/fixture.txt" | "$TMP/shell_agent_probe" \
    > "$TMP/rec-hidden.txt" 2>/dev/null; rc=$?
[ $rc = 0 ] && grep -qxF \
  'tray-add|tray:probe|Probe|hwnd:9301|uid:7|cb:32769|ver:4|hidden:1|icon:-|px:-|tooltip:-' \
  "$TMP/rec-hidden.txt"
leg "probe hidden tray originates hidden:1 exact" $?

# Icon-ref fixture originates icon:<ref> trailing exact.
sed 's/tray|probe|Probe|9301|7|32769|4/tray|probe|Probe|9301|7|32769|4|0|win-probe/' \
    "$TMP/fixture.txt" | "$TMP/shell_agent_probe" \
    > "$TMP/rec-icon.txt" 2>/dev/null; rc=$?
[ $rc = 0 ] && grep -qxF \
  'tray-add|tray:probe|Probe|hwnd:9301|uid:7|cb:32769|ver:4|hidden:0|icon:win-probe|px:-|tooltip:-' \
  "$TMP/rec-icon.txt"
leg "probe icon tray originates icon-ref exact" $?

# Tooltip fixture originates tooltip:<text> trailing exact.
sed 's/tray|probe|Probe|9301|7|32769|4/tray|probe|Probe|9301|7|32769|4|0|win-probe|-|Probe hover 40%/' \
    "$TMP/fixture.txt" | "$TMP/shell_agent_probe" \
    > "$TMP/rec-tooltip.txt" 2>/dev/null; rc=$?
[ $rc = 0 ] && grep -qxF \
  'tray-add|tray:probe|Probe|hwnd:9301|uid:7|cb:32769|ver:4|hidden:0|icon:win-probe|px:-|tooltip:Probe hover 40%' \
  "$TMP/rec-tooltip.txt"
leg "probe tooltip tray originates tooltip exact" $?

# Px fixture originates px:<16:hex> trailing exact
# (synthesized 16x16 BGRA pattern, membrane).
PX="16:$(printf '00112233%.0s' $(seq 256))"
sed "s/tray|probe|Probe|9301|7|32769|4/tray|probe|Probe|9301|7|32769|4|0|win-probe|$PX|Probe hover 40%/" \
    "$TMP/fixture.txt" | "$TMP/shell_agent_probe" \
    > "$TMP/rec-px.txt" 2>/dev/null; rc=$?
[ $rc = 0 ] && grep -qxF \
  "tray-add|tray:probe|Probe|hwnd:9301|uid:7|cb:32769|ver:4|hidden:0|icon:win-probe|px:$PX|tooltip:Probe hover 40%" \
  "$TMP/rec-px.txt"
leg "probe px tray originates px exact" $?

# Flashing fixture window originates |flash:1 exact.
sed 's/win|7003|4244|brave.exe|RustyTree - Brave|0/win|7003|4244|brave.exe|RustyTree - Brave|0|1/' \
    "$TMP/fixture.txt" | "$TMP/shell_agent_probe" \
    > "$TMP/rec-flash.txt" 2>/dev/null; rc=$?
[ $rc = 0 ] && grep -qxF \
  'win|hwnd:7003|brave|RustyTree - Brave|0|7003|-|top|0|-|0|0|max:0|flash:1|tooltip:RustyTree - Brave' \
  "$TMP/rec-flash.txt"
leg "probe flashing window originates flash:1 exact" $?

# Task-button tooltip: lone "-" title originates
# tooltip:- explicit none, never the exe/group label.
sed 's/win|7003|4244|brave.exe|RustyTree - Brave|0/win|7003|4244|brave.exe|-|0/' \
    "$TMP/fixture.txt" | "$TMP/shell_agent_probe" \
    > "$TMP/rec-wintooltip.txt" 2>/dev/null; rc=$?
[ $rc = 0 ] && grep -qxF \
  'win|hwnd:7003|brave|-|0|7003|tooltip:-' \
  "$TMP/rec-wintooltip.txt"
leg "probe win tooltip clear originates tooltip:- exact" $?

# Launch fixture registers exact and originates the
# catalog app| record (2026-12-25); target truth stays
# guest-local, other records stay the same 7.
{ cat "$TMP/fixture.txt"
  printf 'launch|Notepad|C:\\Windows\\System32\\notepad.exe||C:\\Users\\mikal\n'
  printf 'launch|Notepad|C:\\Windows\\System32\\notepad.exe||C:\\Users\\mikal\n'
  printf 'launch|Rel|notepad.exe||\n'
} | "$TMP/shell_agent_probe" > "$TMP/rec-launch.txt" \
    2> "$TMP/probe-launch.log"; rc=$?
[ $rc = 0 ] && grep -qxF \
    'app|notepad|Notepad|notepad|-|guest|guest|C:\Users\mikal|save:notepad|1' \
    "$TMP/rec-launch.txt" && \
    has "$TMP/probe-launch.log" "launch=1 launch_skipped=2" && \
    has "$TMP/probe-launch.log" "apps=1 assocs=0"
leg "probe launch registry originates catalog app" $?

# Pinned fixture originates pin-add truth after markers
# (guest pinned-folder stand-in, labelled): Start entry
# + pinned duplicate merge, pinned-only app registers.
{ cat "$TMP/fixture.txt"
  printf 'launch|Notepad|C:\\Windows\\System32\\notepad.exe||C:\\Users\\mikal\n'
  printf 'launch|Notepad|C:\\Windows\\System32\\notepad.exe||C:\\Users\\mikal|1|1\n'
  printf 'launch|WordPad|C:\\Windows\\System32\\wordpad.exe||C:\\Users\\mikal|1|0\n'
} | "$TMP/shell_agent_probe" > "$TMP/rec-pin.txt" \
    2> "$TMP/probe-pin.log"; rc=$?
[ $rc = 0 ] && grep -qxF 'pin-add|notepad|1' \
    "$TMP/rec-pin.txt" && \
    grep -qxF 'pin-add|wordpad|0' "$TMP/rec-pin.txt" && \
    has "$TMP/probe-pin.log" "launch=2" && \
    has "$TMP/probe-pin.log" "pins=2"
leg "probe pinned truth originates pin-add exact" $?

# Catalog+assoc fixture originates app| then assoc|
# exact after markers (assoc source stand-in, labelled;
# Win32 UserChoice/ProgId seam originates zero).
{ cat "$TMP/fixture.txt"
  printf 'launch|Notepad|C:\\Windows\\System32\\notepad.exe||C:\\Users\\mikal\n'
  printf 'assoc|notepad|txt|10|1|text/plain\n'
} | "$TMP/shell_agent_probe" > "$TMP/rec-assoc.txt" \
    2> "$TMP/probe-assoc.log"; rc=$?
[ $rc = 0 ] && grep -qxF \
    'assoc|notepad|txt|10|1|text/plain' \
    "$TMP/rec-assoc.txt" && \
    has "$TMP/probe-assoc.log" "apps=1 assocs=1"
leg "probe catalog assoc originates exact" $?

# Toast fixture originates toast-add exact host grammar
# after markers (notification source stand-in, labelled;
# Win32 listener seam originates zero, shell_agent_win.h).
{ cat "$TMP/fixture.txt"
  printf 'toast|save|7001|Saved\n'
} | "$TMP/shell_agent_probe" > "$TMP/rec-toast.txt" \
    2> "$TMP/probe-toast.log"; rc=$?
[ $rc = 0 ] && grep -qxF \
    'toast-add|toast:save|hwnd:7001|Saved' \
    "$TMP/rec-toast.txt" && \
    has "$TMP/probe-toast.log" "toasts=1"
leg "probe toast truth originates toast-add exact" $?

# Jump List fixture originates jump-add exact after
# markers (destination source stand-in, labelled;
# Win32 AutomaticDestinations seam originates zero).
{ cat "$TMP/fixture.txt"
  printf 'jump|notepad|recent|0|notes.txt|C:\\Users\\mikal\\notes.txt\n'
  printf 'jump|notepad|task|0|New window|/new\n'
} | "$TMP/shell_agent_probe" > "$TMP/rec-jump.txt" \
    2> "$TMP/probe-jump.log"; rc=$?
[ $rc = 0 ] && grep -qxF \
    'jump-add|notepad|recent|0|notes.txt|C:\Users\mikal\notes.txt' \
    "$TMP/rec-jump.txt" && \
    grep -qxF 'jump-add|notepad|task|0|New window|/new' \
    "$TMP/rec-jump.txt" && \
    has "$TMP/probe-jump.log" "jumps=2"
leg "probe jump truth originates jump-add exact" $?

# Bad jump section refuses whole poll, 0 records.
{ cat "$TMP/fixture.txt"
  printf 'jump|notepad|bogus|0|X|C:\\x\n'
} | "$TMP/shell_agent_probe" > "$TMP/rec-jump0.txt" \
    2>/dev/null; rc=$?
[ $rc = 2 ] && [ ! -s "$TMP/rec-jump0.txt" ]
leg "probe jump bad section refused whole" $?

# Dangling toast owner refuses whole poll, 0 records.
{ cat "$TMP/fixture.txt"
  printf 'toast|save|9999|Saved\n'
} | "$TMP/shell_agent_probe" > "$TMP/rec-toast0.txt" \
    2>/dev/null; rc=$?
[ $rc = 2 ] && [ ! -s "$TMP/rec-toast0.txt" ]
leg "probe toast dangling owner refused whole" $?

sed 's/|1|C:/|0|C:/' "$TMP/fixture.txt" | \
    "$TMP/shell_agent_probe" > "$TMP/rec0.txt" 2>/dev/null
rc=$?
[ $rc = 2 ] && [ ! -s "$TMP/rec0.txt" ]
leg "probe session 0 refused whole, 0 records" $?

sed 's/S-1-5-21/X-9-9/' "$TMP/fixture.txt" | \
    "$TMP/shell_agent_probe" > "$TMP/rec1.txt" 2>/dev/null
rc=$?
[ $rc = 2 ] && [ ! -s "$TMP/rec1.txt" ]
leg "probe bad sid refused whole, 0 records" $?

echo "== agent records -> Rust stub seat -> presenter =="
PORT=$((29000 + ($$ % 900)))
ADDR="127.0.0.1:$PORT"
"$SESSION" serve-stub "$ADDR" > "$TMP/stub.log" 2>&1 &
PIDS="$PIDS $!"
for i in $(seq 1 100); do
    grep -q "stub listening" "$TMP/stub.log" && break
    sleep 0.1
done
while IFS= read -r rec; do
    out="$("$SESSION" shell "$ADDR" --record "$rec" 2>&1)"
    rc=$?
    [ $rc = 0 ] && printf '%s' "$out" | \
        grep -q "accepted=1 established=0"
    leg "seat accepts agent record ${rec%%|*}" $?
done < "$TMP/records.txt"

out="$("$SESSION" shell "$ADDR" --record snapshot 2>&1)"
printf '%s' "$out" | grep -qF \
  "svc86: taskbar groups=brave:[hwnd:7003] explorer:[hwnd:7002] notepad:[hwnd:7001] tray=[tray:identity,tray:probe,tray:profile,tray:start] wins=3"
leg "snapshot taskbar reconstruction exact" $?

# Pinned truth through the Rust seat + presenter:
# pin-add lands, unpin queues intent without flipping
# truth, pin-remove purges it, presenter lists pins.
out="$("$SESSION" shell "$ADDR" --record "pin-add|notepad|0" 2>&1)"; rc=$?
[ $rc = 0 ] && printf '%s' "$out" | grep -q "accepted=1"
leg "seat accepts pin-add truth" $?
out="$("$SESSION" shell "$ADDR" --record "unpin|notepad" 2>&1)"; rc=$?
[ $rc = 0 ] && printf '%s' "$out" | grep -q "accepted=1"
leg "seat queues unpin intent" $?
out="$(SEAT_SESSION_BIN="$SESSION" RT_NK_SEAT_TCP="$ADDR" \
    bash "$MENU" --list-shell-taskbar 2>&1)"; rc=$?
[ $rc = 0 ] && printf '%s' "$out" | grep -qF "pinned|notepad|0" && \
    printf '%s' "$out" | grep -qF "pending|1|unpin:notepad" && \
    printf '%s' "$out" | grep -qF "pinned=1"
leg "presenter lists pinned truth + unpin pending" $?
out="$("$SESSION" shell "$ADDR" --record "pin-remove|notepad" 2>&1)"; rc=$?
[ $rc = 0 ] && printf '%s' "$out" | grep -q "accepted=1"
leg "seat pin-remove purges unpin intent" $?

# Toast truth through the Rust seat: toast-add lands
# exact, snapshot carries segment + title line,
# presenter lists toast truth, toast-remove purges.
out="$("$SESSION" shell "$ADDR" --record "toast-add|toast:save|hwnd:7001|Saved" 2>&1)"; rc=$?
[ $rc = 0 ] && printf '%s' "$out" | grep -q \
  "toast-added toast:save owner=hwnd:7001 toasts=1"
leg "seat accepts toast-add truth" $?
out="$("$SESSION" shell "$ADDR" --record snapshot 2>&1)"
printf '%s' "$out" | grep -qF \
  "toasts [toast:save@hwnd:7001]" && \
printf '%s' "$out" | grep -qF \
  "toast toast:save owner=hwnd:7001 title=Saved"
leg "snapshot toasts segment exact" $?
out="$(SEAT_SESSION_BIN="$SESSION" RT_NK_SEAT_TCP="$ADDR" \
    bash "$MENU" --list-shell-taskbar 2>&1)"; rc=$?
[ $rc = 0 ] && printf '%s' "$out" | grep -qF \
  "toast|toast:save|hwnd:7001|Saved"
leg "presenter lists toast truth" $?
out="$("$SESSION" shell "$ADDR" --record "toast-remove|toast:save" 2>&1)"; rc=$?
[ $rc = 0 ] && printf '%s' "$out" | grep -q \
  "toast-removed toast:save toasts=0"
leg "seat toast-remove purges truth" $?

# Jump List truth through the Rust seat: jump-add
# lands exact, host jump| queues kind 16 by key,
# snapshot carries segment + pipe line, presenter
# lists jump truth + pending, jump-remove purges.
out="$("$SESSION" shell "$ADDR" --record "jump-add|notepad|recent|0|notes.txt|C:\\Users\\mikal\\notes.txt" 2>&1)"; rc=$?
[ $rc = 0 ] && printf '%s' "$out" | grep -q \
  "jump-added notepad recent 0 jumps=1"
leg "seat accepts jump-add truth" $?
out="$("$SESSION" shell "$ADDR" --record "jump|notepad|recent|0" 2>&1)"; rc=$?
[ $rc = 0 ] && printf '%s' "$out" | grep -q \
  "jump notepad:recent:0 route=guest-jump pending=1"
leg "seat queues jump intent by key" $?
out="$("$SESSION" shell "$ADDR" --record snapshot 2>&1)"
printf '%s' "$out" | grep -qF \
  "jumps [notepad:recent:0]" && \
printf '%s' "$out" | grep -qF \
  "jump notepad|recent|0|notes.txt|C:\Users\mikal\notes.txt"
leg "snapshot jumps segment exact" $?
out="$(SEAT_SESSION_BIN="$SESSION" RT_NK_SEAT_TCP="$ADDR" \
    bash "$MENU" --list-shell-taskbar 2>&1)"; rc=$?
[ $rc = 0 ] && printf '%s' "$out" | grep -qF \
  "jump|notepad|recent|0|notes.txt" && \
  printf '%s' "$out" | grep -qF \
  "pending|1|jump:notepad:recent:0"
leg "presenter lists jump truth + pending" $?
out="$("$SESSION" shell "$ADDR" --record "jump-remove|notepad|recent|0" 2>&1)"; rc=$?
[ $rc = 0 ] && printf '%s' "$out" | grep -q \
  "jump-removed notepad recent 0 jumps=0"
leg "seat jump-remove purges truth + intent" $?

out="$(SEAT_SESSION_BIN="$SESSION" RT_NK_SEAT_TCP="$ADDR" \
    bash "$MENU" --list-shell-taskbar 2>&1)"; rc=$?
printf '%s\n' "$out" > "$TMP/list.txt"
[ $rc = 0 ] && \
    has "$TMP/list.txt" "group|notepad|1|1|hwnd:7001|hwnd:7001" && \
    has "$TMP/list.txt" "start|1" && \
    has "$TMP/list.txt" \
      "identity|S-1-5-21-111-222-333-1001|1" && \
    has "$TMP/list.txt" 'profile|C:\Users\mikal' && \
    has "$TMP/list.txt" "pending|0|-" && \
    grep -q "^tray|tray:probe|" "$TMP/list.txt" && \
    ! grep -q "^tray|tray:start|" "$TMP/list.txt" && \
    has "$TMP/list.txt" \
      "menu-launch status=shell-taskbar-listed groups=3 wins=3 tray=1 markers=3 pending=0 pinned=0 binding=unbound established=false spawned=0"
leg "presenter lifts markers out of tray exact" $?

out="$(SEAT_SESSION_BIN="$SESSION" RT_NK_SEAT_TCP="$ADDR" \
    bash "$MENU" --shell-window-click hwnd:7002 2>&1)"
rc=$?
[ $rc = 0 ] && printf '%s' "$out" | grep -q \
  "status=shell-window-clicked id='hwnd:7002' route=guest-focus modal=- rail_surface=7002 focus_pending=1"
leg "presenter window click queues focus intent" $?

out="$("$SESSION" shell "$ADDR" --record snapshot 2>&1)"
printf '%s' "$out" | grep -qF \
  "svc86: focus-pending count=1 ids=[focus:hwnd:7002]" && \
printf '%s' "$out" | grep -qF \
  "win hwnd:7001 group=notepad title=agent notes - Notepad focused=1" && \
printf '%s' "$out" | grep -qF \
  "win hwnd:7002 group=explorer title=Documents focused=0"
leg "pending intent exact, guest focus unflipped" $?

out="$(SEAT_SESSION_BIN="$SESSION" RT_NK_SEAT_TCP="$ADDR" \
    bash "$MENU" --shell-tray-click tray:start 2>&1)"
rc=$?
[ $rc = 0 ] && printf '%s' "$out" | grep -q \
  "status=shell-tray-clicked id='tray:start' route=guest-tray pending=2"
leg "presenter start click queues start intent" $?

out="$(SEAT_SESSION_BIN="$SESSION" RT_NK_SEAT_TCP="$ADDR" \
    bash "$MENU" --list-shell-taskbar 2>&1)"; rc=$?
[ $rc = 0 ] && printf '%s' "$out" | grep -qF \
  "pending|2|focus:hwnd:7002,start:tray:start" && \
printf '%s' "$out" | grep -qF "markers=3 pending=2"
leg "presenter list carries pending intents exact" $?

out="$(SEAT_SESSION_BIN="$SESSION" RT_NK_SEAT_TCP="$ADDR" \
    bash "$MENU" --shell-window-click hwnd:9999 2>&1)"
rc=$?
[ $rc = 2 ] && printf '%s' "$out" | grep -q \
  "status=shell-click-refused reason=stale-window"
leg "stale window click refused exact" $?

out="$("$SESSION" shell "$ADDR" --record \
  "win|hwnd:7001|notepad|dup|0|7001" 2>&1)"; rc=$?
[ $rc = 2 ] && printf '%s' "$out" | grep -q \
  "accepted=0 established=0 wins=3 tray=4 reason=duplicate-window"
leg "duplicate agent record refused exact" $?

echo "== guest exe cross-compile (mingw) =="
# System mingw first; workspace mingw-root extract is
# the fallback (container system layer can reset).
MINGW=""; MINGW_FLAGS=""
if command -v x86_64-w64-mingw32-gcc >/dev/null; then
    MINGW=x86_64-w64-mingw32-gcc
elif [ -x "$HOME/workspace/mingw-root/usr/bin/x86_64-w64-mingw32-gcc-posix" ]; then
    MINGW="$HOME/workspace/mingw-root/usr/bin/x86_64-w64-mingw32-gcc-posix"
    MINGW_FLAGS="--sysroot=$HOME/workspace/mingw-root"
fi
if [ -n "$MINGW" ]; then
    # shellcheck disable=SC2086
    "$MINGW" $MINGW_FLAGS -O2 -Wall -Wextra -std=c11 \
        -o "$TMP/vmci-answerer.exe" \
        "$HERE/main_win.c" "$HERE/reg_win.c" \
        "$HERE/win_list.c" "$HERE/spawn_win.c" \
        "$HERE/event_win.c" "$HERE/input_win.c" \
        "$HERE/file_win.c" "$HERE/state_win.c" \
        "$HERE/seat_core.c" "$HERE/clip_listener.c" \
        "$HERE/clip_source.c" "$HERE/clip_source_win.c" \
        "$HERE/shell_agent.c" "$HERE/shell_agent_win.c" \
        -lws2_32 -ladvapi32 -luser32 -lole32 -lshell32 -luuid -luserenv \
        2> "$TMP/mingw.log"
    leg "guest exe cross-compiles with shell agent" $?
else
    SKIP=$((SKIP+1))
    echo "SKIP cross-compile leg: no mingw found"
fi

echo "== Wine leg: real Win32 source in the guest exe =="
if command -v wine >/dev/null && [ -n "$MINGW" ] && \
   command -v xvfb-run >/dev/null; then

    WPORT=$((30000 + ($$ % 900)))
    WADDR="127.0.0.1:$WPORT"
    # Real Wine notepad window first, same prefix/session,
    # so EnumWindows in the answerer sees a real window.
    env -u TMPDIR WINEARCH=win64 \
        WINEPREFIX="$TMP/wineprefix" WINEDEBUG=-all \
        timeout 120 xvfb-run -a wine notepad \
        > "$TMP/notepad.log" 2>&1 &
    PIDS="$PIDS $!"
    sleep 8
    env -u TMPDIR WINEARCH=win64 \
        WINEPREFIX="$TMP/wineprefix" WINEDEBUG=-all \
        RT_SHELL_AGENT=1 RT_SHELL_SESSION=1 \
        timeout 90 xvfb-run -a wine \
        "$TMP/vmci-answerer.exe" --tcp "$WPORT" \
        > "$TMP/answerer.log" 2>&1 &
    PIDS="$PIDS $!"
    for i in $(seq 1 300); do
        grep -q "listening TCP" "$TMP/answerer.log" \
            2>/dev/null && break
        sleep 0.1
    done
    for i in $(seq 1 100); do
        grep -Eq "shell agent poll start rc=0 originated=[2-9]" \
            "$TMP/answerer.log" 2>/dev/null && break
        sleep 0.1
    done
    grep -q "shell agent: real guest source running" \
        "$TMP/answerer.log" && \
        grep -Eq "shell agent poll start rc=0 originated=[2-9]" \
            "$TMP/answerer.log"
    leg "wine agent poll originates at start" $?
    cat "$TMP/answerer.log"

    # Notepad/prefix startup can lag the answerer start
    # poll; agent re-polls between connections, so retry
    # snapshot bounded until the real window originates.
    for i in $(seq 1 60); do
        out="$("$SESSION" shell "$WADDR" --record snapshot 2>&1)"
        printf '%s' "$out" | grep -Eq \
            "win hwnd:[0-9]+ group=notepad" && break
        sleep 0.5
    done
    printf '%s\n' "$out" > "$TMP/wine-snap.txt"
    cat "$TMP/wine-snap.txt"
    grep -Eq "tray tray:identity tip=sid=S-1-5-21-[0-9-]+ session=1" \
        "$TMP/wine-snap.txt" && \
        grep -Eq "tray tray:profile tip=C:\\\\users\\\\" \
            "$TMP/wine-snap.txt"
    leg "wine snapshot carries real sid/session/profile" $?

    # Explorer tray enumeration wired, Wine truth exact:
    # Wine Explorer Shell_TrayWnd has __wine_tray_icon
    # children, no ToolbarWindow32, so enumeration
    # originates zero tray:<owner>-<uid> icons and the
    # poll still lands windows/identity (legs around).
    ! grep -Eq "^tray tray:[0-9]+-[0-9]+ " \
        "$TMP/wine-snap.txt"
    leg "wine tray enumeration zero icons no toolbar" $?

    grep -Eq "win hwnd:[0-9]+ group=notepad title=.*[Nn]otepad focused=[01] surface=[0-9]+" \
        "$TMP/wine-snap.txt"
    leg "wine snapshot carries real notepad window" $?

    out="$(SEAT_SESSION_BIN="$SESSION" \
        RT_NK_SEAT_TCP="$WADDR" \
        bash "$MENU" --list-shell-taskbar 2>&1)"; rc=$?
    [ $rc = 0 ] && printf '%s' "$out" | grep -q \
      "status=shell-taskbar-listed" && \
      printf '%s' "$out" | grep -q "established=false"
    leg "presenter validates wine agent snapshot" $?

    out="$("$SESSION" shell "$WADDR" --record \
        "tray-click|tray:identity" 2>&1)"; rc=$?
    [ $rc = 2 ] && printf '%s' "$out" | grep -q \
      "accepted=0" && printf '%s' "$out" | grep -q \
      "marker-tray"
    leg "wine identity marker click refused" $?

    # Tray owner callback, real Wine owner window:
    # tray_owner_probe registers real Shell_NotifyIcon
    # icons (uid 7 classic, uid 8 VERSION_4); records
    # carrying its hwnd/uid/cb/ver originate into the
    # answerer svc86, host tray-click queues kind 7,
    # agent drains between connections and posts the
    # real callback; owner log is the proof. Membrane:
    # Wine container only. Explorer tray enumeration is
    # wired in the agent (toolbar scrape), but Wine
    # Explorer has no TrayNotifyWnd toolbar, so it
    # originates zero icons here exact (leg above);
    # real-guest enumeration unproven, established=false.
    # shellcheck disable=SC2086
    "$MINGW" $MINGW_FLAGS -O2 -Wall -Wextra -std=c11 \
        -o "$TMP/tray-owner-probe.exe" \
        "$HERE/tray_owner_probe.c" -luser32 -lshell32 \
        2> "$TMP/mingw-tray.log"
    leg "tray owner probe cross-compiles" $?
    env -u TMPDIR WINEARCH=win64 \
        WINEPREFIX="$TMP/wineprefix" WINEDEBUG=-all \
        timeout 90 xvfb-run -a wine \
        "$TMP/tray-owner-probe.exe" \
        > "$TMP/tray-owner.log" 2>&1 &
    PIDS="$PIDS $!"
    for i in $(seq 1 200); do
        grep -q "tray-owner hwnd=" "$TMP/tray-owner.log" \
            2>/dev/null && break
        sleep 0.1
    done
    OHWND="$(grep -oE 'tray-owner hwnd=[0-9]+' \
        "$TMP/tray-owner.log" | head -1 | cut -d= -f2)"
    OCB="$(grep -oE 'cb=[0-9]+' "$TMP/tray-owner.log" \
        | head -1 | cut -d= -f2)"
    OCB4="$(grep -oE 'cbv4=[0-9]+' "$TMP/tray-owner.log" \
        | head -1 | cut -d= -f2)"
    out="$("$SESSION" shell "$WADDR" --record \
        "tray-add|tray:probe|Probe|hwnd:$OHWND|uid:7|cb:$OCB|ver:0" 2>&1)"
    printf '%s' "$out" | grep -q \
      "tray-added tray:probe owner=hwnd:$OHWND uid=7"
    leg "wine tray owner record originated" $?
    out="$("$SESSION" shell "$WADDR" --record \
        "tray-add|tray:probe4|ProbeV4|hwnd:$OHWND|uid:8|cb:$OCB4|ver:4" 2>&1)"
    printf '%s' "$out" | grep -q "accepted=1"
    leg "wine tray v4 owner record originated" $?
    out="$("$SESSION" shell "$WADDR" --record \
        "tray-click|tray:probe" 2>&1)"
    printf '%s' "$out" | grep -q \
      "route=guest-tray pending=1 owner=hwnd:$OHWND"
    leg "wine tray click queues owner intent" $?
    for i in $(seq 1 40); do
        out="$("$SESSION" shell "$WADDR" --record snapshot 2>&1)"
        grep -q "tray-callback classic uid=7 event=514" \
            "$TMP/tray-owner.log" && break
        sleep 0.5
    done
    grep -q "tray-callback classic uid=7 event=514" \
        "$TMP/tray-owner.log" && \
        grep -q "shell agent intent kind=7 id=tray:probe applied=1" \
            "$TMP/answerer.log"
    leg "wine tray classic callback posted exact" $?
    out="$("$SESSION" shell "$WADDR" --record \
        "tray-click|tray:probe4" 2>&1)"
    for i in $(seq 1 40); do
        out="$("$SESSION" shell "$WADDR" --record snapshot 2>&1)"
        grep -q "tray-callback v4 uid=8 event=514" \
            "$TMP/tray-owner.log" && break
        sleep 0.5
    done
    grep -q "tray-callback v4 uid=8 event=514" \
        "$TMP/tray-owner.log" && \
        grep -q "shell agent intent kind=7 id=tray:probe4 applied=1" \
            "$TMP/answerer.log"
    leg "wine tray v4 callback posted exact" $?
    cat "$TMP/tray-owner.log"

    # Classic task menu apply, real Wine window: host
    # task-minimize/task-close queue kinds 5/6, agent
    # drains between connections and applies SW_MINIMIZE
    # / WM_CLOSE to the real notepad; next poll
    # originates min=1 truth, then win-remove. Membrane:
    # Wine container only, not a real guest.
    NPID="$(grep -oE 'win hwnd:[0-9]+ group=notepad' \
        "$TMP/wine-snap.txt" | head -1 | \
        sed 's/win //;s/ group=notepad//')"
    out="$("$SESSION" shell "$WADDR" --record \
        "task-minimize|$NPID" 2>&1)"; rc=$?
    [ $rc = 0 ] && [ -n "$NPID" ] && printf '%s' "$out" | \
        grep -q "route=guest-minimize"
    leg "wine task-minimize queues guest intent" $?
    for i in $(seq 1 40); do
        out="$("$SESSION" shell "$WADDR" --record snapshot 2>&1)"
        printf '%s' "$out" | grep -Eq \
            "win $NPID group=notepad .* min=1" && break
        sleep 0.5
    done
    printf '%s\n' "$out" > "$TMP/wine-min.txt"
    grep -Eq "win $NPID group=notepad .* min=1" \
        "$TMP/wine-min.txt" && \
        grep -q "shell agent intent kind=5 id=$NPID applied=1" \
            "$TMP/answerer.log"
    leg "wine agent applies minimize, min truth exact" $?
    out="$("$SESSION" shell "$WADDR" --record \
        "task-close|$NPID" 2>&1)"; rc=$?
    [ $rc = 0 ] && printf '%s' "$out" | \
        grep -q "route=guest-close"
    leg "wine task-close queues guest intent" $?
    for i in $(seq 1 40); do
        out="$("$SESSION" shell "$WADDR" --record snapshot 2>&1)"
        printf '%s' "$out" | grep -q "win $NPID " || break
        sleep 0.5
    done
    printf '%s\n' "$out" > "$TMP/wine-close.txt"
    ! grep -q "win $NPID " "$TMP/wine-close.txt" && \
        grep -q "shell agent intent kind=6 id=$NPID applied=1" \
            "$TMP/answerer.log"
    leg "wine agent applies close, win-remove truth" $?

    # Guest launcher truth, real Wine Start shortcut:
    # start_shortcut_probe writes a genuine .lnk into
    # the Wine user Start Menu Programs; agent poll
    # enumerates + resolves it (launch= count in poll
    # log), host launch|notepad|guest queues kind 11,
    # agent drains and ShellExecuteA opens the exact
    # target, next poll originates the real notepad
    # window. Unknown id first: applied=0, no window.
    # Membrane: Wine container only, not a real guest.
    # shellcheck disable=SC2086
    "$MINGW" $MINGW_FLAGS -O2 -Wall -Wextra -std=c11 \
        -o "$TMP/start-shortcut-probe.exe" \
        "$HERE/start_shortcut_probe.c" \
        -lole32 -lshell32 -luuid 2> "$TMP/mingw-launch.log"
    leg "start shortcut probe cross-compiles" $?
    env -u TMPDIR WINEARCH=win64 \
        WINEPREFIX="$TMP/wineprefix" WINEDEBUG=-all \
        timeout 60 xvfb-run -a wine \
        "$TMP/start-shortcut-probe.exe" Notepad \
        'C:\windows\system32\notepad.exe' \
        > "$TMP/shortcut.log" 2>&1; rc=$?
    cat "$TMP/shortcut.log"
    [ $rc = 0 ] && grep -q "shortcut written" \
        "$TMP/shortcut.log"
    leg "wine start shortcut written exact" $?
    out="$("$SESSION" shell "$WADDR" --record \
        "launch|nosuchapp|guest" 2>&1)"
    printf '%s' "$out" | grep -q "route=guest-launch"
    leg "wine launch unknown queues kind 11" $?
    out="$("$SESSION" shell "$WADDR" --record snapshot 2>&1)"
    grep -q "shell agent intent kind=11 id=nosuchapp applied=0" \
        "$TMP/answerer.log" && \
        ! printf '%s' "$out" | grep -Eq \
          "win hwnd:[0-9]+ group=notepad"
    leg "wine launch unknown refuses no window" $?
    grep -Eq "launch=[1-9][0-9]* launch_skipped=[0-9]+" \
        "$TMP/answerer.log"
    leg "wine agent registry enumerated shortcut" $?
    out="$("$SESSION" shell "$WADDR" --record \
        "launch|notepad|guest" 2>&1)"
    printf '%s' "$out" | grep -q \
      "launch notepad side=guest route=guest-launch"
    leg "wine launch notepad queues kind 11" $?
    for i in $(seq 1 60); do
        out="$("$SESSION" shell "$WADDR" --record snapshot 2>&1)"
        printf '%s' "$out" | grep -Eq \
            "win hwnd:[0-9]+ group=notepad" && break
        sleep 0.5
    done
    printf '%s\n' "$out" > "$TMP/wine-launch.txt"
    cat "$TMP/wine-launch.txt"
    grep -Eq "win hwnd:[0-9]+ group=notepad title=.*[Nn]otepad" \
        "$TMP/wine-launch.txt" && \
        grep -q "shell agent intent kind=11 id=notepad applied=1" \
            "$TMP/answerer.log"
    leg "wine launch opens exact target window" $?
    # Close the launched window through the same path.
    LPID="$(grep -oE 'win hwnd:[0-9]+ group=notepad' \
        "$TMP/wine-launch.txt" | head -1 | \
        sed 's/win //;s/ group=notepad//')"
    out="$("$SESSION" shell "$WADDR" --record \
        "task-close|$LPID" 2>&1)"
    for i in $(seq 1 40); do
        out="$("$SESSION" shell "$WADDR" --record snapshot 2>&1)"
        printf '%s' "$out" | grep -q "win $LPID " || break
        sleep 0.5
    done
    ! printf '%s' "$out" | grep -q "win $LPID " && [ -n "$LPID" ]
    leg "wine launched window closed exact" $?

    # Agent off: fresh answerer, no RT_SHELL_AGENT, the
    # svc86 state must stay empty (nothing originates).
    OPORT=$((31000 + ($$ % 900)))
    env -u TMPDIR WINEARCH=win64 \
        WINEPREFIX="$TMP/wineprefix" WINEDEBUG=-all \
        timeout 60 xvfb-run -a wine \
        "$TMP/vmci-answerer.exe" --tcp "$OPORT" \
        > "$TMP/answerer-off.log" 2>&1 &
    PIDS="$PIDS $!"
    for i in $(seq 1 300); do
        grep -q "listening TCP" "$TMP/answerer-off.log" \
            2>/dev/null && break
        sleep 0.1
    done
    out="$("$SESSION" shell "127.0.0.1:$OPORT" \
        --record snapshot 2>&1)"
    grep -q "shell agent: RT_SHELL_AGENT unset, stopped" \
        "$TMP/answerer-off.log" && \
        printf '%s' "$out" | grep -q \
          "accepted=1 established=0 wins=0 tray=0"
    leg "agent off originates nothing" $?
else
    SKIP=$((SKIP+1))
    echo "SKIP wine leg: wine/mingw/xvfb not all present"
fi

echo "shell-agent PASS=$PASS FAIL=$FAIL SKIP=$SKIP established=false"
[ "$FAIL" = 0 ]
