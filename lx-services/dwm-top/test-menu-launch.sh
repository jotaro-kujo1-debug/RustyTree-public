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
  echo "cwd=$(pwd -P)"
  echo "__COMPAT_LAYER=${__COMPAT_LAYER-unset}"
  echo "RT_SHIM_EXE=${RT_SHIM_EXE-unset}"
  echo "RT_SHIM_LAYERS=${RT_SHIM_LAYERS-unset}"
  echo "RT_SHIM_FIXES=${RT_SHIM_FIXES-unset}"
  echo "RT_SHIM_ACTIONS=${RT_SHIM_ACTIONS-unset}"
  echo "RT_SHIM_VERSION_LIE=${RT_SHIM_VERSION_LIE-unset}"
  echo "argc=$#"
  i=1; for a in "$@"; do printf 'argv%s=%s\n' "$i" "$a"; i=$((i+1)); done
} > menu-marker.txt
echo "rt-settings ran"
exit 7
EOF
chmod +x "$ROOT/Windows/System32/rt-settings.exe"
printf 'SETTINGS=rt-settings.exe\nLOG OFF=rt-settings.exe\n' > "$TMP/menu-apps.conf"
MARKER=$ROOT/menu-marker.txt
ROOT_P=$(cd "$ROOT" && pwd -P)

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
cwd=$ROOT_P
__COMPAT_LAYER=WINXPSP3
RT_SHIM_EXE=rt-settings.exe
RT_SHIM_LAYERS=WINXPSP3
RT_SHIM_FIXES=layer:WINXPSP3
RT_SHIM_ACTIONS=version-lie(WINXPSP3)
RT_SHIM_VERSION_LIE=WINXPSP3
argc=0" ]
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
cwd=$ROOT_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
argc=0" ]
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

# 14+ profile args: menu-apps.conf item mapping carries child
# args through menu-launch -> lx-direct -> seat svc5 to the real
# child argv. No-tag plan, seat allowlisted, direct helper calls
# except one dwm_top leg. Marker proves argv exact / no-spawn.
"$NK" --state-dir "$STATE" launch-plan rt-settings.exe >/dev/null 2>&1
start_seat "rt-settings.exe"
direct() { # extra args passed to menu-launch.sh after SETTINGS
  rm -f "$MARKER"
  out=$(RT_MENU_APPS="$TMP/menu-apps.conf" RT_STATE_DIR="$STATE" \
        RT_SEAT_SHM="$SHM" NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
        ./menu-launch.sh "$@" 2>&1); rc=$?
  echo "$out" | grep -E 'menu-launch|exit_code' || true
}
CLEAN_ENV="NT_SESSION=1
cwd=$ROOT_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset"

# 14 bare mapping still works exactly, argc=0
printf 'SETTINGS=rt-settings.exe\n' > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 0 ] && echo "$out" | grep -q 'status=launched profile_args=0 .*exit_code=7' \
  && [ "$(cat "$MARKER" 2>/dev/null)" = "$CLEAN_ENV
argc=0" ]
ok $? "bare mapping launched profile_args=0 argc=0 exact"

# 15 args mapping via dwm_top leg: quoted space arg, quoted
# Windows path with spaces, = in arg; marker argv exact
printf 'SETTINGS=rt-settings.exe /open "hello world" "C:\\Program Files\\app.ini" --flag=value\n' \
  > "$TMP/menu-apps.conf"
leg 2 0 'launched profile_args=4 .*exit_code=7 reaped=1 shim_tags=0' "SETTINGS args mapping launched profile_args=4"
[ "$(cat "$MARKER" 2>/dev/null)" = "$CLEAN_ENV
argc=4
argv1=/open
argv2=hello world
argv3=C:\Program Files\app.ini
argv4=--flag=value" ]
ok $? "profile argv exact incl space arg + quoted path + = arg (marker)"

# 16 CLI args append after profile args, order exact
printf 'SETTINGS=rt-settings.exe /open "hello world"\n' > "$TMP/menu-apps.conf"
direct SETTINGS -- extra1 "two words"
[ $rc = 0 ] && echo "$out" | grep -q 'status=launched profile_args=2' \
  && [ "$(cat "$MARKER" 2>/dev/null)" = "$CLEAN_ENV
argc=4
argv1=/open
argv2=hello world
argv3=extra1
argv4=two words" ]
ok $? "CLI args append after profile args, argv order exact"

# 17 quoted escapes + single-quote literal
printf 'SETTINGS=rt-settings.exe "say \\"hi\\" \\\\" %s\n' "'literal'" > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 0 ] && [ "$(cat "$MARKER" 2>/dev/null)" = "$CLEAN_ENV
argc=2
argv1=say \"hi\" \\
argv2='literal'" ]
ok $? "quoted \\\" \\\\ escapes exact, single quotes literal"

# 18 malformed mappings refused, no spawn (marker-proven)
printf 'SETTINGS=rt-settings.exe "oops\n' > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-mapping.*reason=unterminated-quote' && [ ! -f "$MARKER" ]
ok $? "unterminated quote bad-mapping rc=2 no spawn"
printf 'SETTINGS=rt-settings.exe ""\n' > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-mapping.*reason=empty-arg' && [ ! -f "$MARKER" ]
ok $? "empty arg bad-mapping rc=2 no spawn"
{ printf 'SETTINGS=rt-settings.exe'; i=1; while [ $i -le 17 ]; do printf ' a%s' $i; i=$((i+1)); done; printf '\n'; } > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-mapping.*reason=too-many-args' && [ ! -f "$MARKER" ]
ok $? "17 profile args bad-mapping rc=2 no spawn"
LONG=$(printf 'x%.0s' $(seq 1 121))
printf 'SETTINGS=rt-settings.exe %s\n' "$LONG" > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-mapping.*reason=arg-too-long' && [ ! -f "$MARKER" ]
ok $? "121-byte arg bad-mapping rc=2 no spawn"
printf 'SETTINGS=rt-settings.exe bad\001arg\n' > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-mapping.*reason=control-char' && [ ! -f "$MARKER" ]
ok $? "control char in arg bad-mapping rc=2 no spawn"
printf 'SETTINGS=rt-settings.exe a\000b\n' > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-mapping.*reason=nul-in-mapping' && [ ! -f "$MARKER" ]
ok $? "NUL in mapping bad-mapping rc=2 no spawn"

# 19 LOG OFF / SHUT DOWN with args still never spawn
printf 'LOG OFF=rt-settings.exe /x "y z"\nSHUT DOWN=rt-settings.exe /x\n' > "$TMP/menu-apps.conf"
direct "LOG OFF"
[ $rc = 0 ] && echo "$out" | grep -q 'status=intent-only.*reason=non-launch-item' && [ ! -f "$MARKER" ]
ok $? "LOG OFF with args intent-only no spawn"
direct "SHUT DOWN"
[ $rc = 0 ] && echo "$out" | grep -q 'status=intent-only.*reason=non-launch-item' && [ ! -f "$MARKER" ]
ok $? "SHUT DOWN with args intent-only no spawn"

# 20 combined profile+CLI over seat limits refused whole
{ printf 'SETTINGS=rt-settings.exe'; i=1; while [ $i -le 16 ]; do printf ' a%s' $i; i=$((i+1)); done; printf '\n'; } > "$TMP/menu-apps.conf"
direct SETTINGS -- one-more
[ $rc = 2 ] && echo "$out" | grep -q 'status=args-refused.*reason=too-many-args' && [ ! -f "$MARKER" ]
ok $? "16 profile + 1 CLI args args-refused rc=2 no spawn"
A110=$(printf 'y%.0s' $(seq 1 110))
printf 'SETTINGS=rt-settings.exe %s %s\n' "$A110" "$A110" > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=args-refused.*reason=payload-[0-9]*-over-ring-max-240' && [ ! -f "$MARKER" ]
ok $? "args over 240B ring slot args-refused rc=2 no spawn"

# 21 shim tags + profile args both forwarded exact
"$NK" --state-dir "$STATE" launch-plan rt-settings.exe --layers '~ WINXPSP3' >/dev/null 2>&1
printf 'SETTINGS=rt-settings.exe /x\n' > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 0 ] && echo "$out" | grep -q 'status=launched profile_args=1 .*shim_tags=6' \
  && [ "$(cat "$MARKER" 2>/dev/null)" = "NT_SESSION=1
cwd=$ROOT_P
__COMPAT_LAYER=WINXPSP3
RT_SHIM_EXE=rt-settings.exe
RT_SHIM_LAYERS=WINXPSP3
RT_SHIM_FIXES=layer:WINXPSP3
RT_SHIM_ACTIONS=version-lie(WINXPSP3)
RT_SHIM_VERSION_LIE=WINXPSP3
argc=1
argv1=/x" ]
ok $? "shim tags + profile arg both exact (marker)"

# 22+ profile cwd ("Start in"): LABEL.cwd directive forwarded
# menu-launch -> lx-direct --cwd -> seat svc5 cwd field; real
# child starts there (marker pwd -P exact, marker lands in the
# cwd dir, not the root). No-tag plan first.
"$NK" --state-dir "$STATE" launch-plan rt-settings.exe >/dev/null 2>&1
DOCS="$ROOT/Users/Public/My Docs"
mkdir -p "$DOCS"
DOCS_P=$(cd "$DOCS" && pwd -P)
DOCS_MARKER="$DOCS/menu-marker.txt"
printf 'SETTINGS=rt-settings.exe\nSETTINGS.cwd="C:\\Users\\Public\\My Docs"\n' > "$TMP/menu-apps.conf"
rm -f "$DOCS_MARKER"
leg 2 0 'launched profile_args=0 cwd_set=1 .*exit_code=7 reaped=1 shim_tags=0' "SETTINGS cwd directive launched cwd_set=1"
[ "$(cat "$DOCS_MARKER" 2>/dev/null)" = "NT_SESSION=1
cwd=$DOCS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
argc=0" ] && [ ! -f "$MARKER" ]
ok $? "child cwd exact incl spaces path, marker in cwd not root (pwd -P)"

# 23 nonexistent cwd: seat refuses whole, no spawn anywhere
printf 'SETTINGS=rt-settings.exe\nSETTINGS.cwd=C:\\Nope\\Missing\n' > "$TMP/menu-apps.conf"
rm -f "$DOCS_MARKER"
direct SETTINGS
[ $rc = 6 ] && echo "$out" | grep -q 'status=cwd-refused.*seat_status=-1073741766' \
  && [ ! -f "$MARKER" ] && [ ! -f "$DOCS_MARKER" ]
ok $? "nonexistent cwd cwd-refused rc=6 OBJECT_PATH_NOT_FOUND no spawn"

# 24 cwd is a file: same refusal, no spawn
printf 'SETTINGS=rt-settings.exe\nSETTINGS.cwd=C:\\Windows\\System32\\rt-settings.exe\n' > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 6 ] && echo "$out" | grep -q 'status=cwd-refused.*seat_status=-1073741766' && [ ! -f "$MARKER" ]
ok $? "cwd-is-a-file cwd-refused rc=6 no spawn"

# 25 malformed cwd directives refused, no spawn
printf 'SETTINGS=rt-settings.exe\nSETTINGS.cwd=Windows\\System32\n' > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-mapping.*reason=cwd-not-absolute' && [ ! -f "$MARKER" ]
ok $? "relative cwd bad-mapping cwd-not-absolute rc=2 no spawn"
printf 'SETTINGS=rt-settings.exe\nSETTINGS.cwd=C:\\Users\\Public\\My Docs\n' > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-mapping.*reason=cwd-not-single-path' && [ ! -f "$MARKER" ]
ok $? "unquoted spaces cwd bad-mapping cwd-not-single-path rc=2 no spawn"
printf 'SETTINGS=rt-settings.exe\nSETTINGS.cwd=\n' > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-mapping.*reason=cwd-empty' && [ ! -f "$MARKER" ]
ok $? "empty cwd directive bad-mapping cwd-empty rc=2 no spawn"
printf 'SETTINGS=rt-settings.exe\nSETTINGS.cwd="C:\\Users\n' > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-mapping.*reason=cwd-unterminated-quote' && [ ! -f "$MARKER" ]
ok $? "unterminated cwd quote bad-mapping rc=2 no spawn"
LONGCWD=$(printf 'a%.0s' $(seq 1 160))
printf 'SETTINGS=rt-settings.exe\nSETTINGS.cwd=C:\\%s\n' "$LONGCWD" > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-mapping.*reason=cwd-too-long' && [ ! -f "$MARKER" ]
ok $? "162-byte cwd bad-mapping cwd-too-long rc=2 no spawn"
printf 'SETTINGS=rt-settings.exe\nSETTINGS.cwd=C:\\Bad\001Dir\n' > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-mapping.*reason=cwd-control-char' && [ ! -f "$MARKER" ]
ok $? "control char cwd bad-mapping cwd-control-char rc=2 no spawn"

# 26 LOG OFF / SHUT DOWN with cwd directive still never spawn
printf 'LOG OFF=rt-settings.exe\nLOG OFF.cwd="C:\\Users\\Public\\My Docs"\nSHUT DOWN=rt-settings.exe\nSHUT DOWN.cwd=C:\\Windows\\System32\n' > "$TMP/menu-apps.conf"
rm -f "$DOCS_MARKER"
direct "LOG OFF"
[ $rc = 0 ] && echo "$out" | grep -q 'status=intent-only.*reason=non-launch-item' \
  && [ ! -f "$MARKER" ] && [ ! -f "$DOCS_MARKER" ]
ok $? "LOG OFF with cwd intent-only no spawn"
direct "SHUT DOWN"
[ $rc = 0 ] && echo "$out" | grep -q 'status=intent-only.*reason=non-launch-item' && [ ! -f "$MARKER" ]
ok $? "SHUT DOWN with cwd intent-only no spawn"

# 27 ring overflow with cwd+env / args+env+cwd refused exact.
# Tag plan payload: exe+NUL=36, env block=182 (218 total, fits);
# 24-byte cwd makes 242 (cwd marginal -> cwd-refused); 15-byte
# C:\Users\Public cwd makes 233 and a 7-byte arg makes 241
# (args marginal -> args-refused). Nothing spawned either way.
"$NK" --state-dir "$STATE" launch-plan rt-settings.exe --layers '~ WINXPSP3' >/dev/null 2>&1
printf 'SETTINGS=rt-settings.exe\nSETTINGS.cwd=C:\\Users\\Public\\12345678\n' > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=cwd-refused.*reason=payload-242-over-ring-max-240' && [ ! -f "$MARKER" ]
ok $? "cwd+env over 240B ring slot cwd-refused payload-242 rc=2 no spawn"
printf 'SETTINGS=rt-settings.exe /open12\nSETTINGS.cwd=C:\\Users\\Public\n' > "$TMP/menu-apps.conf"
rm -f "$DOCS_MARKER"
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=args-refused.*reason=payload-241-over-ring-max-240' \
  && [ ! -f "$MARKER" ] && [ ! -f "$DOCS_MARKER" ]
ok $? "args+env+cwd over 240B ring slot args-refused payload-241 rc=2 no spawn"

# 28 args + shim tags + cwd together, all exact in one leg
USERS_P=$(cd "$ROOT/Users" && pwd -P)
printf 'SETTINGS=rt-settings.exe /x\nSETTINGS.cwd=C:\\Users\n' > "$TMP/menu-apps.conf"
rm -f "$ROOT/Users/menu-marker.txt"
direct SETTINGS
[ $rc = 0 ] && echo "$out" | grep -q 'status=launched profile_args=1 cwd_set=1 .*exit_code=7 reaped=1 shim_tags=6' \
  && [ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=WINXPSP3
RT_SHIM_EXE=rt-settings.exe
RT_SHIM_LAYERS=WINXPSP3
RT_SHIM_FIXES=layer:WINXPSP3
RT_SHIM_ACTIONS=version-lie(WINXPSP3)
RT_SHIM_VERSION_LIE=WINXPSP3
argc=1
argv1=/x" ] && [ ! -f "$MARKER" ]
ok $? "args + shim tags + cwd all exact (marker pwd/tags/argv)"
stop_seat

echo "menu-launch legs PASS=$PASS FAIL=$FAIL"
[ $FAIL = 0 ]
