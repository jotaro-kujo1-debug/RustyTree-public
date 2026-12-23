#!/bin/sh
# Menu intent -> launch legs, end to end, membrane (container,
# scripted input, not PC, not fully built). Each status leg runs
# the real dwm_top harness (scripted menu click, pixel checks,
# torn=0) with menu-launch.sh as the intent helper, except
# unknown-item / unmapped / run-dwm delegation which the menu
# itself cannot produce and are called directly.
# Marker file under the seat root proves spawn / no-spawn: the
# harmless fixture exe writes it and exits 7.
set -u
cd "$(dirname "$0")"
REPO=$(cd ../.. && pwd)
CARGO=${CARGO:-$HOME/.cargo/bin/cargo}
TMP=$(mktemp -d /tmp/menu-launch-test.XXXXXX)
PASS=0; FAIL=0
ok() { if [ "$1" = 0 ]; then PASS=$((PASS+1)); echo "PASS $2";
       else FAIL=$((FAIL+1)); echo "FAIL $2"; fi; }
cleanup() { [ -n "${SEAT_PID:-}" ] && kill "$SEAT_PID" 2>/dev/null; rm -rf "$TMP"; }
trap cleanup EXIT

gcc -O2 -Wall -o "$TMP/dwm_top" dwm_top.c -lpthread
ok $? "gcc dwm_top harness"
(cd ../nk-stack && "$CARGO" build --offline -q)
ok $? "cargo nk-stack"
(cd ../../lx-direct && "$CARGO" build --offline -q)
ok $? "cargo lx-direct"
NK=$REPO/lx-services/nk-stack/target/debug/nk-stack
LX=$REPO/lx-direct/target/debug/lx-direct

ROOT=$TMP/root; STATE=$TMP/state; SHM=$TMP/seat.shm
mkdir -p "$ROOT/Windows/System32" "$STATE"
cat > "$ROOT/Windows/System32/rt-settings.exe" <<'EOF'
#!/bin/sh
{
  echo "NT_SESSION=${NT_SESSION-unset}"
  echo "__COMPAT_LAYER=${__COMPAT_LAYER-unset}"
  echo "RT_SHIM_EXE=${RT_SHIM_EXE-unset}"
  echo "RT_SHIM_LAYERS=${RT_SHIM_LAYERS-unset}"
  echo "RT_SHIM_FIXES=${RT_SHIM_FIXES-unset}"
  echo "RT_SHIM_ACTIONS=${RT_SHIM_ACTIONS-unset}"
  echo "RT_SHIM_VERSION_LIE=${RT_SHIM_VERSION_LIE-unset}"
} > menu-marker.txt
echo "rt-settings ran"
exit 7
EOF
chmod +x "$ROOT/Windows/System32/rt-settings.exe"
printf 'SETTINGS=rt-settings.exe\nLOG OFF=rt-settings.exe\n' > "$TMP/menu-apps.conf"
MARKER=$ROOT/menu-marker.txt

start_seat() { # $1 = allowlist
  rm -f "$SHM"
  RT_LX_CREATE_ROOT="$ROOT" RT_LX_CREATE_ALLOW="$1" \
    "$LX" seat "$SHM" > "$TMP/seat.log" 2>&1 &
  SEAT_PID=$!
  sleep 0.3
}
stop_seat() { kill "$SEAT_PID" 2>/dev/null; wait "$SEAT_PID" 2>/dev/null; SEAT_PID=""; }

# dwm_top leg: $1 item index, $2 expect helper rc, $3 status grep, $4 name
leg() {
  rm -f "$MARKER"
  out=$(RT_MENU_INTENT_ITEM=$1 \
        RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
        RT_MENU_LAUNCH_EXPECT_RC=$2 \
        RT_MENU_APPS="$TMP/menu-apps.conf" \
        RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
        NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
        "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
  echo "$out" | grep -E 'startmenu|menu-launch|presenter|PASS|FAIL'
  [ $rc = 0 ] && echo "$out" | grep -q "status=$3" \
    && echo "$out" | grep -q 'torn=0' \
    && echo "$out" | grep -q 'PASS start-menu scripted input'
  ok $? "$4"
}

# 1 baseline: no helper, intent-only exactly as before
out=$("$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'startmenu|presenter|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q 'intent=SETTINGS' && echo "$out" | grep -q 'torn=0'
ok $? "baseline intent-only, pixel checks, torn=0"

# 2 LOG OFF mapped to an exe still never spawns (item 6)
leg 6 0 'intent-only.*reason=non-launch-item' "LOG OFF intent-only despite mapping"
[ ! -f "$MARKER" ]; ok $? "LOG OFF spawned nothing (no marker)"

# 3 mapped SETTINGS, no launch-plan recorded
rm -f "$STATE/launch-plan.json"
leg 2 3 'no-plan' "SETTINGS no-plan refused"
[ ! -f "$MARKER" ]; ok $? "no-plan spawned nothing"

# 4 malformed launch-plan
echo '{garbage' > "$STATE/launch-plan.json"
leg 2 4 'malformed-plan' "SETTINGS malformed-plan refused"
[ ! -f "$MARKER" ]; ok $? "malformed-plan spawned nothing"

# 5 plan recorded for a different exe = no-plan for this exe
"$NK" --state-dir "$STATE" launch-plan other.exe >/dev/null 2>&1
leg 2 3 'no-plan.*reason=plan-not-for-exe' "SETTINGS plan-not-for-exe refused"
[ ! -f "$MARKER" ]; ok $? "plan-not-for-exe spawned nothing"

# 6 plan applies, seat allowlist does not include the exe: denied
"$NK" --state-dir "$STATE" launch-plan rt-settings.exe --layers '~ WINXPSP3' >/dev/null 2>&1
start_seat "other.exe"
leg 2 5 'denied-not-allowlisted' "SETTINGS denied-not-allowlisted"
[ ! -f "$MARKER" ]; ok $? "denied spawned nothing"
stop_seat

# 7 plan applies + allowlisted: real spawn, real pid, exit 7, reaped;
# shim tags forwarded exact into the child env (marker printenv)
start_seat "rt-settings.exe"
leg 2 0 'launched .*pid=[0-9][0-9]* exit_code=7 reaped=1 shim_tags=6' "SETTINGS launched pid+exit_code=7+reaped+shim_tags=6"
[ "$(cat "$MARKER" 2>/dev/null)" = "NT_SESSION=1
__COMPAT_LAYER=WINXPSP3
RT_SHIM_EXE=rt-settings.exe
RT_SHIM_LAYERS=WINXPSP3
RT_SHIM_FIXES=layer:WINXPSP3
RT_SHIM_ACTIONS=version-lie(WINXPSP3)
RT_SHIM_VERSION_LIE=WINXPSP3" ]
ok $? "child env exact: NT_SESSION=1 + 6 shim tags incl RT_SHIM_VERSION_LIE=WINXPSP3 (marker)"
stop_seat

# 8 unknown item: menu cannot produce it, helper fails closed
out=$(RT_MENU_APPS="$TMP/menu-apps.conf" ./menu-launch.sh "BOGUS ITEM" 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q 'status=unknown-item'
ok $? "unknown-item refused rc=2"

# 9 unmapped item intent-only
mkdir -p "$TMP/empty-state"
out=$(RT_STATE_DIR="$TMP/empty-state" ./menu-launch.sh SETTINGS 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'status=intent-only.*reason=no-app-mapped'
ok $? "unmapped SETTINGS intent-only"

# 10 run-dwm.sh --menu-item delegates to the same helper
out=$(RT_MENU_APPS="$TMP/menu-apps.conf" ./run-dwm.sh --menu-item "SHUT DOWN" 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'status=intent-only.*reason=non-launch-item'
ok $? "run-dwm --menu-item SHUT DOWN intent-only"

# 11 no-tag plan: child env clean, even with shim vars poisoned
# into the seat's own environment (seat strips inherited tags)
"$NK" --state-dir "$STATE" launch-plan rt-settings.exe >/dev/null 2>&1
rm -f "$SHM"
RT_LX_CREATE_ROOT="$ROOT" RT_LX_CREATE_ALLOW="rt-settings.exe" \
  RT_SHIM_VERSION_LIE=POISON __COMPAT_LAYER=POISON RT_SHIM_EXE=poison.exe \
  "$LX" seat "$SHM" > "$TMP/seat.log" 2>&1 &
SEAT_PID=$!
sleep 0.3
leg 2 0 'launched .*exit_code=7 reaped=1 shim_tags=0' "SETTINGS no-tag plan launched shim_tags=0"
[ "$(cat "$MARKER" 2>/dev/null)" = "NT_SESSION=1
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset" ]
ok $? "no-tag child env clean, seat poison stripped (marker)"

# 12 unknown / malformed / other-exe tags refused, no spawn.
# A valid plan cannot produce these (nk-stack validates first),
# so they are driven at the lx-direct client/seat seam directly.
rm -f "$MARKER"
out=$("$LX" client "$SHM" create-process 'C:\Windows\System32\rt-settings.exe' - \
  --env RT_SHIM_BOGUS=1 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q 'refused=env.*spawned=0'
ok $? "unknown tag RT_SHIM_BOGUS refused rc=2"
out=$("$LX" client "$SHM" create-process 'C:\Windows\System32\rt-settings.exe' - \
  --env LD_PRELOAD=/tmp/x.so 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q 'refused=env.*spawned=0'
ok $? "non-shim tag LD_PRELOAD refused rc=2"
out=$("$LX" client "$SHM" create-process 'C:\Windows\System32\rt-settings.exe' - \
  --env RT_SHIM_EXE=other.exe --env RT_SHIM_VERSION_LIE=WINXPSP3 2>&1); rc=$?
echo "$out"
[ $rc != 0 ] && echo "$out" | grep -q 'status=-1073741811'
ok $? "other-exe RT_SHIM_EXE seat-refused INVALID_PARAMETER"
sleep 0.2
[ ! -f "$MARKER" ]; ok $? "refused tags spawned nothing (no marker)"
stop_seat

# 13 tags too big for the ring slot: refused whole, never
# truncated/dropped to fit, nothing spawned
"$NK" --state-dir "$STATE" launch-plan rt-settings.exe \
  --layers '~ WINXPSP3 RUNASADMIN HIGHDPIAWARE DISABLETHEMES DISABLEDWM' >/dev/null 2>&1
start_seat "rt-settings.exe"
leg 2 4 'shim-tags-refused' "SETTINGS oversize shim tags refused"
[ ! -f "$MARKER" ]; ok $? "oversize tags spawned nothing"
stop_seat

echo "menu-launch legs PASS=$PASS FAIL=$FAIL"
[ $FAIL = 0 ]
