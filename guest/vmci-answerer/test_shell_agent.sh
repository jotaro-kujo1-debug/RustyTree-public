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
#   4. svc87 guest input loop (same Wine leg): arm the
#      bound session from the agent-originated identity/
#      profile markers, queue host keyboard verb-2 input
#      for the focused real notepad hwnd, and the guest
#      agent drains it in-process between connections
#      and applies it through SendInput (applied=1 in
#      the answerer log, queue empty on snapshot).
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
win|hwnd:7001|notepad|agent notes - Notepad|1|7001
win|hwnd:7002|explorer|Documents|0|7002
win|hwnd:7003|brave|RustyTree - Brave|0|7003
tray-add|tray:probe|Probe|hwnd:9301|uid:7|cb:32769|ver:4|hidden:0|icon:-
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
  'tray-add|tray:probe|Probe|hwnd:9301|uid:7|cb:32769|ver:4|hidden:1|icon:-' \
  "$TMP/rec-hidden.txt"
leg "probe hidden tray originates hidden:1 exact" $?

# Icon-ref fixture originates icon:<ref> trailing exact.
sed 's/tray|probe|Probe|9301|7|32769|4/tray|probe|Probe|9301|7|32769|4|0|win-probe/' \
    "$TMP/fixture.txt" | "$TMP/shell_agent_probe" \
    > "$TMP/rec-icon.txt" 2>/dev/null; rc=$?
[ $rc = 0 ] && grep -qxF \
  'tray-add|tray:probe|Probe|hwnd:9301|uid:7|cb:32769|ver:4|hidden:0|icon:win-probe' \
  "$TMP/rec-icon.txt"
leg "probe icon tray originates icon-ref exact" $?

# Launch fixture registers exact, originates no record:
# target truth is guest-local, records stay the same 7.
{ cat "$TMP/fixture.txt"
  printf 'launch|Notepad|C:\\Windows\\System32\\notepad.exe||C:\\Users\\mikal\n'
  printf 'launch|Notepad|C:\\Windows\\System32\\notepad.exe||C:\\Users\\mikal\n'
  printf 'launch|Rel|notepad.exe||\n'
} | "$TMP/shell_agent_probe" > "$TMP/rec-launch.txt" \
    2> "$TMP/probe-launch.log"; rc=$?
[ $rc = 0 ] && cmp -s "$TMP/rec-launch.txt" \
    "$TMP/expected-records.txt" && \
    has "$TMP/probe-launch.log" "launch=1 launch_skipped=2"
leg "probe launch registry exact no record" $?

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
      "menu-launch status=shell-taskbar-listed groups=3 wins=3 tray=1 markers=3 pending=0 binding=unbound established=false spawned=0"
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

    # svc87 guest input loop: bound arm from the agent
    # markers, queue keyboard input for the focused
    # notepad, agent drains + SendInput between
    # connections, snapshot queue empty exact.
    WSID="$(sed -n 's/.*tray:identity tip=sid=\([^ ]*\) session=.*/\1/p' \
        "$TMP/wine-snap.txt" | head -1)"
    WPROFILE="$(sed -n 's/.*tray:profile tip=\(.*\)/\1/p' \
        "$TMP/wine-snap.txt" | head -1)"
    WHWND="$(sed -n 's/.*win hwnd:\([0-9]*\) group=notepad.*focused=1.*/\1/p' \
        "$TMP/wine-snap.txt" | head -1)"
    if [ -n "$WSID" ] && [ -n "$WPROFILE" ] && [ -n "$WHWND" ]; then
        "$SESSION" logon-arm "$WADDR" --user mikal \
            --domain RUSTYTREE \
            --secret-ref lsa:DefaultPassword --session 1 \
            --sid "$WSID" --profile "$WPROFILE" \
            > "$TMP/wine-arm.log" 2>&1
        out="$("$SESSION" frame-input "$WADDR" --verb input \
            --sid "$WSID" --session 1 --hwnd "$WHWND" \
            --seq 1 --kind 4 --x 0 --y 0 --code 65 \
            --flags 1 2>&1)"; rc=$?
        [ $rc = 0 ] && printf '%s' "$out" | grep -q \
          "seat-session svc87 verb=input accepted=1 established=0 count=1"
        leg "wine svc87 keyboard input queued bound" $?
        sleep 1
        out="$("$SESSION" frame-input "$WADDR" \
            --verb snapshot --sid "$WSID" --session 1 2>&1)"
        rc=$?
        [ $rc = 0 ] && printf '%s' "$out" | grep -q \
          "queued-input=0" && \
          grep -q "shell agent input hwnd=$WHWND seq=1 kind=4 code=65 flags=1 applied=1" \
            "$TMP/answerer.log"
        leg "wine svc87 agent drains SendInput applied" $?
    else
        SKIP=$((SKIP+1))
        echo "SKIP wine svc87 leg: no focused notepad/markers"
    fi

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
