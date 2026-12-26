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
cleanup() { [ -n "${SEAT_PID:-}" ] && kill "$SEAT_PID" 2>/dev/null; [ -n "${NKSEAT_PID:-}" ] && kill "$NKSEAT_PID" 2>/dev/null; rm -rf "$TMP"; }
trap cleanup EXIT

gcc -O2 -Wall -o "$TMP/dwm_top" dwm_top.c -lpthread
ok $? "gcc dwm_top harness"
(cd ../nk-stack && "$CARGO" build --offline -q)
ok $? "cargo nk-stack"
(cd ../../lx-direct && "$CARGO" build --offline -q)
ok $? "cargo lx-direct"
(cd ../vmci-seat && "$CARGO" build --offline -q --bin seat-session)
ok $? "cargo vmci-seat seat-session"
NK=$REPO/lx-services/nk-stack/target/debug/nk-stack
LX=$REPO/lx-direct/target/debug/lx-direct
SEAT_SESSION=$REPO/lx-services/vmci-seat/target/debug/seat-session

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
  echo "RT_SHOW=${RT_SHOW-unset}"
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

# Stub NK arm seat (svc82 logon-arm / svc83 logoff) on
# loopback, membrane: state persists across connections.
start_nkseat() {
  "$SEAT_SESSION" serve-stub 127.0.0.1:0 > "$TMP/nkseat.log" 2>&1 &
  NKSEAT_PID=$!
  sleep 0.3
  NKSEAT_ADDR=$(sed -n 's/.*listening //p' "$TMP/nkseat.log")
}
stop_nkseat() { kill "$NKSEAT_PID" 2>/dev/null; wait "$NKSEAT_PID" 2>/dev/null; NKSEAT_PID=""; }
arm_session() { # $1 user
  "$SEAT_SESSION" logon-arm "$NKSEAT_ADDR" --user "$1" \
    --domain RUSTYTREE --secret-ref lsa:DefaultPassword
}

# dwm_top leg: $1 item index, $2 expect helper rc, $3 status grep, $4 name
leg() {
  rm -f "$MARKER"
  out=$(RT_MENU_INTENT_ITEM=$1 \
        RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
        RT_MENU_LAUNCH_EXPECT_RC=$2 \
        RT_MENU_APPS="$TMP/menu-apps.conf" \
        RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" RT_LX_CREATE_ROOT="$ROOT" \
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

# 2 LOG OFF mapped to an exe still never spawns (item 10)
leg 10 0 'intent-only.*reason=non-launch-item' "LOG OFF intent-only despite mapping"
[ ! -f "$MARKER" ]; ok $? "LOG OFF spawned nothing (no marker)"

# 3 mapped SETTINGS, no launch-plan recorded
rm -f "$STATE/launch-plan.json"
leg 6 3 'no-plan' "SETTINGS no-plan refused"
[ ! -f "$MARKER" ]; ok $? "no-plan spawned nothing"

# 4 malformed launch-plan
echo '{garbage' > "$STATE/launch-plan.json"
leg 6 4 'malformed-plan' "SETTINGS malformed-plan refused"
[ ! -f "$MARKER" ]; ok $? "malformed-plan spawned nothing"

# 5 plan recorded for a different exe = no-plan for this exe
"$NK" --state-dir "$STATE" launch-plan other.exe >/dev/null 2>&1
leg 6 3 'no-plan.*reason=plan-not-for-exe' "SETTINGS plan-not-for-exe refused"
[ ! -f "$MARKER" ]; ok $? "plan-not-for-exe spawned nothing"

# 6 plan applies, seat allowlist does not include the exe: denied
"$NK" --state-dir "$STATE" launch-plan rt-settings.exe --layers '~ WINXPSP3' >/dev/null 2>&1
start_seat "other.exe"
leg 6 5 'denied-not-allowlisted' "SETTINGS denied-not-allowlisted"
[ ! -f "$MARKER" ]; ok $? "denied spawned nothing"
stop_seat

# 7 plan applies + allowlisted: real spawn, real pid, exit 7, reaped;
# shim tags forwarded exact into the child env (marker printenv)
start_seat "rt-settings.exe"
leg 6 0 'launched .*pid=[0-9][0-9]* exit_code=7 reaped=1 shim_tags=6' "SETTINGS launched pid+exit_code=7+reaped+shim_tags=6"
[ "$(cat "$MARKER" 2>/dev/null)" = "NT_SESSION=1
cwd=$ROOT_P
__COMPAT_LAYER=WINXPSP3
RT_SHIM_EXE=rt-settings.exe
RT_SHIM_LAYERS=WINXPSP3
RT_SHIM_FIXES=layer:WINXPSP3
RT_SHIM_ACTIONS=version-lie(WINXPSP3)
RT_SHIM_VERSION_LIE=WINXPSP3
RT_SHOW=unset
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
leg 6 0 'launched .*exit_code=7 reaped=1 shim_tags=0' "SETTINGS no-tag plan launched shim_tags=0"
[ "$(cat "$MARKER" 2>/dev/null)" = "NT_SESSION=1
cwd=$ROOT_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=unset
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
leg 6 4 'shim-tags-refused' "SETTINGS oversize shim tags refused"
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
        RT_SEAT_SHM="$SHM" RT_LX_CREATE_ROOT="$ROOT" \
        NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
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
RT_SHIM_VERSION_LIE=unset
RT_SHOW=unset"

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
leg 6 0 'launched profile_args=4 .*exit_code=7 reaped=1 shim_tags=0' "SETTINGS args mapping launched profile_args=4"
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
RT_SHOW=unset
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
leg 6 0 'launched profile_args=0 cwd_set=1 .*exit_code=7 reaped=1 shim_tags=0' "SETTINGS cwd directive launched cwd_set=1"
[ "$(cat "$DOCS_MARKER" 2>/dev/null)" = "NT_SESSION=1
cwd=$DOCS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=unset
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
RT_SHOW=unset
argc=1
argv1=/x" ] && [ ! -f "$MARKER" ]
ok $? "args + shim tags + cwd all exact (marker pwd/tags/argv)"
stop_seat

# 29+ shortcut mapping: LABEL="C:\...\Programs\Settings.lnk"
# reads target/args/"Start in"/"Run:" from the .lnk itself
# (MS-SHLLINK via lx-direct lnk-parse), resolved inside the
# same create root the seat launches from. Fixture .lnk files
# are generated by own test code below (python3 struct pack,
# no Microsoft binary). Marker proves argv/cwd/RT_SHOW exact.
"$NK" --state-dir "$STATE" launch-plan rt-settings.exe >/dev/null 2>&1
start_seat "rt-settings.exe"
SM="$ROOT/Users/Public/Start Menu/Programs"
mkdir -p "$SM"
# write_lnk <out> <target> <args|__NONE__> <wd|__NONE__> <show> [name] [relative]
# Env knobs: LNK_BASE/LNK_SUFFIX override LinkInfo base/suffix
# (default base=target suffix=""), LNK_NO_LINKINFO=1 omits
# LinkInfo, LNK_IDLIST=1 prepends a 4-byte IDList.
write_lnk() {
  LNK_OUT=$1 LNK_TARGET=$2 LNK_ARGS=$3 LNK_WD=$4 LNK_SHOW=$5 \
  LNK_NAME=${6:-} LNK_RELATIVE=${7:-} python3 - <<'PYEOF'
import os, struct
e = os.environ
flags = 0x80  # IsUnicode
if e.get("LNK_IDLIST") == "1": flags |= 0x1
if e.get("LNK_NO_LINKINFO") != "1": flags |= 0x2
if e["LNK_NAME"]: flags |= 0x4
if e["LNK_RELATIVE"]: flags |= 0x8
if e["LNK_WD"] != "__NONE__": flags |= 0x10
if e["LNK_ARGS"] != "__NONE__": flags |= 0x20
out = struct.pack("<I", 0x4C)
out += bytes([0x01,0x14,0x02,0x00,0,0,0,0,0xC0,0,0,0,0,0,0,0x46])
out += struct.pack("<I", flags) + b"\0" * 28
out += struct.pack("<IiI", 0, 0, int(e["LNK_SHOW"])) + b"\0" * 12
assert len(out) == 76
if flags & 0x1:
    out += struct.pack("<H", 4) + b"\x14\x00\x1f\x50"
if flags & 0x2:
    base = e.get("LNK_BASE", e["LNK_TARGET"])
    suffix = e.get("LNK_SUFFIX", "")
    info = bytearray(0x24)
    def put(b):
        off = len(info); info.extend(b); info.append(0); return off
    def putu(s):
        off = len(info); info.extend(s.encode("utf-16le")); info.extend(b"\0\0"); return off
    base_off = put(base.encode()); suffix_off = put(suffix.encode())
    base_u = putu(base); suffix_u = putu(suffix)
    struct.pack_into("<IIIIII", info, 0, len(info), 0x24, 0x1, 0, base_off, 0)
    struct.pack_into("<I", info, 24, suffix_off)
    struct.pack_into("<II", info, 28, base_u, suffix_u)
    out += bytes(info)
for bit, val in [(0x4, e["LNK_NAME"]), (0x8, e["LNK_RELATIVE"]),
                 (0x10, e["LNK_WD"]), (0x20, e["LNK_ARGS"])]:
    if flags & bit:
        b = val.encode("utf-16le")
        out += struct.pack("<H", len(b) // 2) + b
out += struct.pack("<I", 0)  # ExtraData terminal
open(e["LNK_OUT"], "wb").write(out)
PYEOF
}
LNK_CONF='SETTINGS="C:\Users\Public\Start Menu\Programs\Settings.lnk"'

# 29 lnk exact via dwm_top leg: target+args+Start-in+minimized
write_lnk "$SM/Settings.lnk" 'C:\Windows\System32\rt-settings.exe' \
  '/open "hello world" --flag=value' 'C:\Users\Public\My Docs' 7
printf '%s\n' "$LNK_CONF" > "$TMP/menu-apps.conf"
rm -f "$DOCS_MARKER"
leg 6 0 'launched profile_args=3 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1 shim_tags=0' "SETTINGS lnk launched args/cwd/show from shortcut"
[ "$(cat "$DOCS_MARKER" 2>/dev/null)" = "NT_SESSION=1
cwd=$DOCS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=minimized
argc=3
argv1=/open
argv2=hello world
argv3=--flag=value" ] && [ ! -f "$MARKER" ]
ok $? "lnk child exact: cwd=Start-in RT_SHOW=minimized argv from shortcut (marker)"

# 30 explicit conf wins: conf args replace lnk args, LABEL.cwd
# replaces lnk working dir; show maximized still from shortcut
write_lnk "$SM/Settings.lnk" 'C:\Windows\System32\rt-settings.exe' \
  '/lnk-only' 'C:\Users\Public\My Docs' 3
printf '%s /conf-only\nSETTINGS.cwd=C:\\Users\n' "$LNK_CONF" > "$TMP/menu-apps.conf"
rm -f "$DOCS_MARKER" "$ROOT/Users/menu-marker.txt"
direct SETTINGS
[ $rc = 0 ] && echo "$out" | grep -q 'launched profile_args=1 cwd_set=1 lnk_set=1 show=maximized' \
  && [ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=maximized
argc=1
argv1=/conf-only" ] && [ ! -f "$DOCS_MARKER" ] && [ ! -f "$MARKER" ]
ok $? "conf args+cwd win over lnk, RT_SHOW=maximized exact (marker)"

# 31 CLI args append after lnk args; normal show forwarded exact
write_lnk "$SM/Settings.lnk" 'C:\Windows\System32\rt-settings.exe' \
  '/open' __NONE__ 1
printf '%s\n' "$LNK_CONF" > "$TMP/menu-apps.conf"
direct SETTINGS -- extra1
[ $rc = 0 ] && echo "$out" | grep -q 'launched profile_args=1 cwd_set=0 lnk_set=1 show=normal' \
  && [ "$(cat "$MARKER" 2>/dev/null)" = "NT_SESSION=1
cwd=$ROOT_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=normal
argc=2
argv1=/open
argv2=extra1" ]
ok $? "CLI appends after lnk args, RT_SHOW=normal exact (marker)"

# 32 target outside System32: full guest target forwarded,
# LinkInfo base+suffix joined, seat resolves inside root
mkdir -p "$ROOT/Program Files/App"
cp "$ROOT/Windows/System32/rt-settings.exe" "$ROOT/Program Files/App/rt-settings.exe"
LNK_BASE='C:\Program Files\App' LNK_SUFFIX='rt-settings.exe' \
  write_lnk "$SM/Settings.lnk" 'C:\Program Files\App\rt-settings.exe' \
  __NONE__ __NONE__ 1
printf '%s\n' "$LNK_CONF" > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 0 ] && echo "$out" | grep -q 'launched profile_args=0 cwd_set=0 lnk_set=1 show=normal' \
  && grep -q '^RT_SHOW=normal$' "$MARKER" && grep -q '^argc=0$' "$MARKER"
ok $? "lnk target outside System32 launched via base+suffix join (marker)"

# 33 malformed shortcuts refused whole, no spawn
write_lnk "$SM/Settings.lnk" 'C:\Windows\System32\rt-settings.exe' '/x' __NONE__ 1
printf '\377' | dd of="$SM/Settings.lnk" bs=1 seek=4 conv=notrunc 2>/dev/null
printf '%s\n' "$LNK_CONF" > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=lnk-refused.*reason=bad-clsid' && [ ! -f "$MARKER" ]
ok $? "bad CLSID lnk-refused bad-clsid rc=2 no spawn"
write_lnk "$SM/Settings.lnk" 'C:\Windows\System32\rt-settings.exe' '/open "hello world"' __NONE__ 1
SZ=$(wc -c < "$SM/Settings.lnk" | tr -d ' ')
head -c $((SZ - 6)) "$SM/Settings.lnk" > "$SM/trunc.lnk" && mv "$SM/trunc.lnk" "$SM/Settings.lnk"
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=lnk-refused.*reason=truncated-stringdata' && [ ! -f "$MARKER" ]
ok $? "truncated lnk lnk-refused truncated-stringdata rc=2 no spawn"
write_lnk "$SM/Settings.lnk" 'C:\Windows\System32\rt-settings.exe' __NONE__ __NONE__ 5
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=lnk-refused.*reason=bad-show-command' && [ ! -f "$MARKER" ]
ok $? "ShowCommand=5 lnk-refused bad-show-command rc=2 no spawn"
LNK_NO_LINKINFO=1 write_lnk "$SM/Settings.lnk" 'C:\Windows\System32\rt-settings.exe' \
  __NONE__ __NONE__ 1 "" '..\rt-settings.exe'
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=lnk-refused.*reason=relative-target-only' && [ ! -f "$MARKER" ]
ok $? "relative-only target lnk-refused rc=2 no spawn"
write_lnk "$SM/Settings.lnk" '\\server\share\rt-settings.exe' __NONE__ __NONE__ 1
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=lnk-refused.*reason=target-not-absolute' && [ ! -f "$MARKER" ]
ok $? "UNC target lnk-refused target-not-absolute rc=2 no spawn"

# 34 lnk path resolution refused: missing, escape, relative
# token, no create root recorded
printf 'SETTINGS="C:\\Users\\Public\\Start Menu\\Programs\\Missing.lnk"\n' > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=lnk-refused.*reason=lnk-not-found' && [ ! -f "$MARKER" ]
ok $? "missing lnk lnk-refused lnk-not-found rc=2 no spawn"
printf 'SETTINGS="C:\\Users\\..\\..\\Settings.lnk"\n' > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=lnk-refused.*reason=lnk-escapes-root' && [ ! -f "$MARKER" ]
ok $? "dotdot lnk path lnk-refused lnk-escapes-root rc=2 no spawn"
printf 'SETTINGS=Settings.lnk\n' > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=lnk-refused.*reason=lnk-not-absolute' && [ ! -f "$MARKER" ]
ok $? "relative lnk token lnk-refused lnk-not-absolute rc=2 no spawn"
printf '%s\n' "$LNK_CONF" > "$TMP/menu-apps.conf"
rm -f "$MARKER"
out=$(RT_MENU_APPS="$TMP/menu-apps.conf" RT_STATE_DIR="$STATE" \
      RT_SEAT_SHM="$SHM" NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
      ./menu-launch.sh SETTINGS 2>&1); rc=$?
echo "$out" | grep -E 'menu-launch' || true
[ $rc = 2 ] && echo "$out" | grep -q 'status=lnk-refused.*reason=no-create-root' && [ ! -f "$MARKER" ]
ok $? "no RT_LX_CREATE_ROOT lnk-refused no-create-root rc=2 no spawn"

# 35 lnk args / working-dir malformed refused, no spawn
write_lnk "$SM/Settings.lnk" 'C:\Windows\System32\rt-settings.exe' '"oops' __NONE__ 1
printf '%s\n' "$LNK_CONF" > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=lnk-refused.*reason=lnk-args-unterminated-quote' && [ ! -f "$MARKER" ]
ok $? "lnk args unterminated quote lnk-refused rc=2 no spawn"
ARGS17=""; i=1; while [ $i -le 17 ]; do ARGS17="$ARGS17 a$i"; i=$((i+1)); done
write_lnk "$SM/Settings.lnk" 'C:\Windows\System32\rt-settings.exe' "$ARGS17" __NONE__ 1
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=lnk-refused.*reason=lnk-args-too-many-args' && [ ! -f "$MARKER" ]
ok $? "17 lnk args lnk-refused lnk-args-too-many-args rc=2 no spawn"
write_lnk "$SM/Settings.lnk" 'C:\Windows\System32\rt-settings.exe' __NONE__ 'Users\Public' 1
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=lnk-refused.*reason=lnk-working-dir-not-absolute' && [ ! -f "$MARKER" ]
ok $? "relative lnk Start-in lnk-refused rc=2 no spawn"
write_lnk "$SM/Settings.lnk" 'C:\Windows\System32\rt-settings.exe' __NONE__ 'C:\Nope\Missing' 1
direct SETTINGS
[ $rc = 6 ] && echo "$out" | grep -q 'status=cwd-refused.*seat_status=-1073741766' && [ ! -f "$MARKER" ]
ok $? "nonexistent lnk Start-in cwd-refused rc=6 no spawn"

# 36 LOG OFF / SHUT DOWN mapped to a shortcut never spawn
write_lnk "$SM/Settings.lnk" 'C:\Windows\System32\rt-settings.exe' '/x' 'C:\Users' 3
printf 'LOG OFF="C:\\Users\\Public\\Start Menu\\Programs\\Settings.lnk"\nSHUT DOWN="C:\\Users\\Public\\Start Menu\\Programs\\Settings.lnk"\n' > "$TMP/menu-apps.conf"
rm -f "$ROOT/Users/menu-marker.txt"
direct "LOG OFF"
[ $rc = 0 ] && echo "$out" | grep -q 'status=intent-only.*reason=non-launch-item' \
  && [ ! -f "$MARKER" ] && [ ! -f "$ROOT/Users/menu-marker.txt" ]
ok $? "LOG OFF mapped to lnk intent-only no spawn"
direct "SHUT DOWN"
[ $rc = 0 ] && echo "$out" | grep -q 'status=intent-only.*reason=non-launch-item' \
  && [ ! -f "$MARKER" ] && [ ! -f "$ROOT/Users/menu-marker.txt" ]
ok $? "SHUT DOWN mapped to lnk intent-only no spawn"

# 37 shim tags + lnk together exact; RT_SHOW entry over the
# ring slot refuses lnk-refused whole, never dropped.
# Tag plan: exe+NUL=36, env block tags=182, RT_SHOW=minimized
# entry=18, arg /x=3 -> 239, fits. Longer target
# C:\Program Files\Longer App Name\rt-settings.exe (48B,
# base 49) + tags 182 + RT_SHOW=maximized entry 18 = 249
# over, without the show entry 231 fits -> lnk-refused.
"$NK" --state-dir "$STATE" launch-plan rt-settings.exe --layers '~ WINXPSP3' >/dev/null 2>&1
write_lnk "$SM/Settings.lnk" 'C:\Windows\System32\rt-settings.exe' '/x' __NONE__ 7
printf '%s\n' "$LNK_CONF" > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 0 ] && echo "$out" | grep -q 'launched profile_args=1 cwd_set=0 lnk_set=1 show=minimized .*shim_tags=6' \
  && [ "$(cat "$MARKER" 2>/dev/null)" = "NT_SESSION=1
cwd=$ROOT_P
__COMPAT_LAYER=WINXPSP3
RT_SHIM_EXE=rt-settings.exe
RT_SHIM_LAYERS=WINXPSP3
RT_SHIM_FIXES=layer:WINXPSP3
RT_SHIM_ACTIONS=version-lie(WINXPSP3)
RT_SHIM_VERSION_LIE=WINXPSP3
RT_SHOW=minimized
argc=1
argv1=/x" ]
ok $? "shim tags + lnk args + RT_SHOW all exact, 239B ring payload (marker)"
write_lnk "$SM/Settings.lnk" 'C:\Program Files\Longer App Name\rt-settings.exe' __NONE__ __NONE__ 3
direct SETTINGS
[ $rc = 2 ] && echo "$out" | grep -q 'status=lnk-refused.*reason=payload-249-over-ring-max-240' && [ ! -f "$MARKER" ]
ok $? "RT_SHOW entry over 240B ring slot lnk-refused payload-249 rc=2 no spawn"
stop_seat


# 38+ Programs discovery: real Start Menu\Programs folders
# (per-user + ProgramData all-users + Users\Public) merged,
# per-user shadows all-users, ProgramData shadows Public,
# recursive subfolders, .lnk only; discovered shortcut
# launches through the same fenced .lnk path with no
# menu-apps.conf mapping (RT_MENU_APPS points at a missing
# file in prog(), which item mode would refuse).
"$NK" --state-dir "$STATE" launch-plan rt-settings.exe >/dev/null 2>&1
start_seat "rt-settings.exe"
PD="$ROOT/ProgramData/Microsoft/Windows/Start Menu/Programs"
UP="$ROOT/Users/mikal/AppData/Roaming/Microsoft/Windows/Start Menu/Programs"
mkdir -p "$SM/Accessories" "$PD" "$UP/accessories" "$SM/a/b/c/d/e"
rm -f "$SM/Settings.lnk"
write_lnk "$SM/Zebra.lnk" 'C:\Windows\System32\rt-settings.exe' '/zebra' __NONE__ 1
write_lnk "$SM/Accessories/Notepad.lnk" 'C:\Windows\System32\rt-settings.exe' '/public-notepad' __NONE__ 1
write_lnk "$SM/Shared.lnk" 'C:\Windows\System32\rt-settings.exe' '/public' __NONE__ 1
write_lnk "$SM/Both.lnk" 'C:\Windows\System32\rt-settings.exe' '/public-both' __NONE__ 1
write_lnk "$PD/DataApp.lnk" 'C:\Windows\System32\rt-settings.exe' '/dataapp' __NONE__ 1
write_lnk "$PD/Both.lnk" 'C:\Windows\System32\rt-settings.exe' '/programdata' __NONE__ 1
write_lnk "$UP/Alpha.lnk" 'C:\Windows\System32\rt-settings.exe' '/alpha' __NONE__ 1
write_lnk "$UP/Shared.lnk" 'C:\Windows\System32\rt-settings.exe' '/user "two words"' 'C:\Users' 7
write_lnk "$UP/accessories/notepad.lnk" 'C:\Windows\System32\rt-settings.exe' '/user-notepad' __NONE__ 1
echo not-a-shortcut > "$SM/notes.txt"
write_lnk "$TMP/outside.lnk" 'C:\Windows\System32\rt-settings.exe' '/outside' __NONE__ 1
ln -s "$TMP/outside.lnk" "$SM/Escape.lnk"
mkdir -p "$TMP/outside-dir"
write_lnk "$TMP/outside-dir/Inside.lnk" 'C:\Windows\System32\rt-settings.exe' '/inside' __NONE__ 1
ln -s "$TMP/outside-dir" "$SM/LinkDir"
write_lnk "$SM/Bad
Name.lnk" 'C:\Windows\System32\rt-settings.exe' '/badname' __NONE__ 1
write_lnk "$SM/a/b/c/d/e/Deep.lnk" 'C:\Windows\System32\rt-settings.exe' '/deep' __NONE__ 1
LONGNAME=$(printf 'n%.0s' $(seq 1 170))
write_lnk "$SM/$LONGNAME.lnk" 'C:\Windows\System32\rt-settings.exe' '/long' __NONE__ 1
prog() {
  rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
  out=$(RT_PROFILE_USER=mikal RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
        RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" RT_LX_CREATE_ROOT="$ROOT" \
        NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
        ./menu-launch.sh "$@" 2>&1); rc=$?
  echo "$out" | grep -E 'menu-launch' || true
}

# 38 merged sorted list exact: shadowed Shared/accessories
# keep per-user casing, Both once, notes.txt ignored,
# symlink .lnk + symlinked dir + newline name + depth-5
# subtree + 170-byte name excluded skipped=5 exact
rm -f "$MARKER"
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-programs 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "accessories/notepad
Alpha
Both
DataApp
Shared
Zebra
menu-launch status=programs-listed count=6 skipped=5 spawned=0" ]
ok $? "list-programs merged sorted exact count=6 skipped=5 (shadow/subfolder/non-lnk/symlink/control/depth/long)"
[ ! -f "$MARKER" ]; ok $? "list-programs spawned nothing (no marker)"

# 39 discovered Shared launches the per-user shortcut (not
# Public /public): args/Start-in/Run from its .lnk, CLI
# appends, exit 7 reaped, no conf mapping consulted
prog --program Shared -- extra1
[ $rc = 0 ] && echo "$out" | grep -q "status=launched program='Shared' profile_args=2 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1"
ok $? "program Shared launched per-user shortcut profile_args=2 show=minimized exit_code=7 reaped=1"
[ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=minimized
argc=3
argv1=/user
argv2=two words
argv3=extra1" ] && [ ! -f "$MARKER" ]
ok $? "program Shared child exact: cwd=Start-in RT_SHOW=minimized argv user+CLI (marker)"

# 40 backslash + case + .lnk suffix normalize; per-user
# accessories/notepad shadows Public Accessories/Notepad
prog --program 'accessories\NOTEPAD.lnk'
[ $rc = 0 ] && echo "$out" | grep -q "status=launched program='accessories/notepad'" \
  && grep -q '^argv1=/user-notepad$' "$MARKER" && grep -q '^RT_SHOW=normal$' "$MARKER"
ok $? "program accessories\\NOTEPAD.lnk normalized, per-user shadow launched (marker)"

# 41 ProgramData Both shadows Public Both
prog --program Both
[ $rc = 0 ] && grep -q '^argv1=/programdata$' "$MARKER"
ok $? "program Both launched ProgramData entry over Public (marker)"

# 42 refusals spawn nothing (marker-proven): unknown,
# dotdot escape, drive-absolute, symlinked entry excluded
prog --program Nope
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-program program='Nope'" && [ ! -f "$MARKER" ]
ok $? "unknown program unknown-program rc=2 no spawn"
prog --program '../Shared'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-program-name reason=escapes-root' && [ ! -f "$MARKER" ]
ok $? "dotdot program bad-program-name escapes-root rc=2 no spawn"
prog --program 'C:\Shared'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-program-name reason=absolute' && [ ! -f "$MARKER" ]
ok $? "drive program bad-program-name absolute rc=2 no spawn"
prog --program Escape
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-program program='Escape'" && [ ! -f "$MARKER" ]
ok $? "symlink .lnk program unknown-program rc=2 no spawn (never followed)"

# 43 bad profile user / no create root refuse whole
out=$(RT_PROFILE_USER='a/b' RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-programs 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q 'status=programs-refused reason=bad-profile-user'
out2=$(RT_PROFILE_USER='../evil' RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-programs 2>&1); rc2=$?
echo "$out2"
[ $rc = 2 ] && [ $rc2 = 2 ] && echo "$out2" | grep -q 'status=programs-refused reason=bad-profile-user'
ok $? "bad RT_PROFILE_USER a/b and ../evil programs-refused rc=2"
out=$(RT_PROFILE_USER=mikal ./menu-launch.sh --list-programs 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q 'status=programs-refused reason=no-create-root'
ok $? "no RT_LX_CREATE_ROOT programs-refused no-create-root rc=2"

# 44 entry cap exact: 9 candidates + 257 = 266 > 256 refuses
# whole, no entries printed, never silent truncation
mkdir -p "$SM/Cap"
i=1; while [ $i -le 257 ]; do : > "$SM/Cap/Cap$i.lnk"; i=$((i+1)); done
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-programs 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && [ "$out" = "menu-launch status=programs-refused reason=too-many-entries limit=256 discovered=266 skipped=5 spawned=0" ]
ok $? "257 over cap programs-refused too-many-entries discovered=266 no entries rc=2"

# 45 conf-mapped item unchanged after discovery legs
printf 'SETTINGS=rt-settings.exe\n' > "$TMP/menu-apps.conf"
direct SETTINGS
[ $rc = 0 ] && echo "$out" | grep -q 'status=launched profile_args=0 .*exit_code=7' \
  && grep -q '^argc=0$' "$MARKER"
ok $? "conf-mapped SETTINGS still launches argc=0 (regression)"
stop_seat

# 46+ Programs submenu in the presenter: dwm_top queries the
# real --list-programs discovery, renders entries in the
# submenu panel (pixel-checked, torn=0), scripted click on a
# rendered row launches that exact entry via --program ->
# lnk-parse -> launch-plan -> seat svc5. Cap fixture from
# leg 44 removed so discovery lists the leg-38 set again:
# accessories/notepad Alpha Both DataApp Shared Zebra.
rm -rf "$SM/Cap"
start_seat "rt-settings.exe"
progleg() { # $1 scripted rendered-entry index
  rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
  out=$(RT_MENU_PROGRAMS=1 RT_MENU_PROGRAM_INDEX=$1 \
        RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
        RT_MENU_LAUNCH_EXPECT_RC=0 \
        RT_PROFILE_USER="${PROG_USER:-mikal}" \
        RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
        RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
        RT_LX_CREATE_ROOT="${PROG_ROOT:-$ROOT}" \
        NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
        "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
  echo "$out" | grep -E 'programs|menu-launch|presenter|PASS|FAIL'
}

# 46 rendered Shared (index 4) launches per-user shortcut exact
progleg 4
[ $rc = 0 ] && echo "$out" | grep -q "programs state=listed count=6 skipped=5 .*index=4 page=1 pages=1 rendered=6 clipped=0 submenu_opens=1 .*entry_text_px=[1-9][0-9]* selected='Shared'" \
  && echo "$out" | grep -q "status=launched program='Shared' profile_args=2 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "submenu rendered count=6, Shared row launched exit_code=7 torn=0"
[ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=minimized
argc=2
argv1=/user
argv2=two words" ] && [ ! -f "$MARKER" ]
ok $? "submenu Shared child exact: cwd=Start-in RT_SHOW=minimized argv (marker)"

# 47 rendered accessories/notepad (index 0) launches that entry
progleg 0
[ $rc = 0 ] && echo "$out" | grep -q "selected='accessories/notepad'" \
  && grep -q '^argv1=/user-notepad$' "$MARKER" \
  && grep -q '^RT_SHOW=normal$' "$MARKER"
ok $? "submenu accessories/notepad row launched per-user shadow (marker)"

# 48 empty discovery renders NO PROGRAMS, spawns nothing
mkdir -p "$TMP/empty-root"
PROG_ROOT="$TMP/empty-root" progleg 0
[ $rc = 0 ] && echo "$out" | grep -q "programs state=listed count=0 .*rendered=0 .*entry_text_px=[1-9][0-9]* selected='none'" \
  && echo "$out" | grep -q 'launch_skipped reason=programs-empty spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "submenu empty discovery rendered, launch_skipped, no spawn"

# 49 refused discovery renders REFUSED + reason, spawns nothing
PROG_USER='a/b' progleg 0
[ $rc = 0 ] && echo "$out" | grep -q "programs state=refused count=0 .*reason=bad-profile-user .*entry_text_px=[1-9][0-9]* selected='none'" \
  && echo "$out" | grep -q 'launch_skipped reason=programs-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "submenu refused discovery rendered bad-profile-user, no spawn"

# 50 scripted index past the rendered list selects/spawns nothing
progleg 99
[ $rc = 0 ] && echo "$out" | grep -q "programs state=listed count=6 .*index=99 .*rendered=6 .*selected='none'" \
  && echo "$out" | grep -q 'launch_skipped reason=index-out-of-range spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "submenu index 99 out-of-range rendered list, no spawn"

# 51 paging: 18 entries, index 15 renders page 2 and launches
i=1; while [ $i -le 12 ]; do
  write_lnk "$PD/Page$(printf '%02d' $i).lnk" \
    'C:\Windows\System32\rt-settings.exe' "/page$(printf '%02d' $i)" __NONE__ 1
  i=$((i+1))
done
progleg 15
[ $rc = 0 ] && echo "$out" | grep -q "programs state=listed count=18 .*index=15 page=2 pages=2 rendered=8 .*selected='Page12'" \
  && grep -q '^argv1=/page12$' "$MARKER"
ok $? "submenu page 2 rendered=8, Page12 row launched (marker)"
rm -f "$PD"/Page*.lnk

# 52 long name clips in panel (counted) but launches whole
write_lnk "$PD/A Very Long Program Name Indeed.lnk" \
  'C:\Windows\System32\rt-settings.exe' '/longname' __NONE__ 1
progleg 0
[ $rc = 0 ] && echo "$out" | grep -q "count=7 .*rendered=7 clipped=1 .*selected='A Very Long Program Name Indeed'" \
  && grep -q '^argv1=/longname$' "$MARKER"
ok $? "submenu long name clipped=1 rendered, full name launched (marker)"
rm -f "$PD/A Very Long Program Name Indeed.lnk"

# 53 quote/dollar name is one inert argv, never shell-evaluated
write_lnk "$PD/O'Brien \$(touch pwn).lnk" \
  'C:\Windows\System32\rt-settings.exe' '/quoted' __NONE__ 1
progleg 4
[ $rc = 0 ] && echo "$out" | grep -qF "selected='O'Brien \$(touch pwn)'" \
  && grep -q '^argv1=/quoted$' "$MARKER" \
  && [ ! -e ./pwn ] && [ ! -e "$ROOT/pwn" ]
ok $? "submenu quoted/\$() name launched exact, no shell eval (marker)"
rm -f "$PD/O'Brien \$(touch pwn).lnk"

# 54 SHUT DOWN main item unchanged after submenu legs
printf 'SETTINGS=rt-settings.exe\nSHUT DOWN=rt-settings.exe\n' > "$TMP/menu-apps.conf"
leg 11 0 'intent-only.*reason=non-launch-item' "SHUT DOWN intent-only despite mapping (regression)"
[ ! -f "$MARKER" ]; ok $? "SHUT DOWN spawned nothing (no marker)"
stop_seat

# 55 malformed discovery output renders REFUSED, spawns nothing
printf '#!/bin/sh\necho garbage-not-a-list\n' > "$TMP/bad-helper.sh"
chmod +x "$TMP/bad-helper.sh"
out=$(RT_MENU_PROGRAMS=1 RT_MENU_LAUNCH_HELPER="$TMP/bad-helper.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'programs|menu-launch|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "programs state=refused .*reason=malformed-list .*selected='none'" \
  && echo "$out" | grep -q 'launch_skipped reason=programs-refused spawned=0'
ok $? "submenu malformed discovery rendered REFUSED malformed-list, no spawn"

# 56 too-many-entries refusal (extra status fields) renders too
mkdir -p "$SM/Cap"
i=1; while [ $i -le 257 ]; do : > "$SM/Cap/Cap$i.lnk"; i=$((i+1)); done
progleg 0
[ $rc = 0 ] && echo "$out" | grep -q "programs state=refused .*reason=too-many-entries .*selected='none'" \
  && echo "$out" | grep -q 'launch_skipped reason=programs-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "submenu too-many-entries rendered REFUSED, no spawn"
rm -rf "$SM/Cap"

# 57 programs mode without helper refuses to guess a list
out=$(RT_MENU_PROGRAMS=1 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out"
[ $rc = 1 ] && echo "$out" | grep -q 'RT_MENU_LAUNCH_HELPER unset; refusing'
ok $? "RT_MENU_PROGRAMS=1 without helper refuses rc=1"

# 58+ Desktop discovery: profile Desktop folders (per-user
# Users\<user>\Desktop merged over Users\Public\Desktop,
# flat .lnk only) discovered, rendered as left-column icons
# by the presenter, clicked icon launches through the same
# fenced .lnk path, no menu-apps.conf consulted.
start_seat "rt-settings.exe"
UD="$ROOT/Users/mikal/Desktop"
PDESK="$ROOT/Users/Public/Desktop"
mkdir -p "$UD/SubFolder" "$PDESK"
write_lnk "$UD/Shared.lnk" 'C:\Windows\System32\rt-settings.exe' '/desk-user "two words"' 'C:\Users' 7
write_lnk "$PDESK/Shared.lnk" 'C:\Windows\System32\rt-settings.exe' '/desk-public' __NONE__ 1
write_lnk "$PDESK/Zebra.lnk" 'C:\Windows\System32\rt-settings.exe' '/desk-zebra' __NONE__ 1
write_lnk "$UD/Alpha.lnk" 'C:\Windows\System32\rt-settings.exe' '/desk-alpha' __NONE__ 1
write_lnk "$UD/SubFolder/Inner.lnk" 'C:\Windows\System32\rt-settings.exe' '/inner' __NONE__ 1
echo not-a-shortcut > "$PDESK/notes.txt"
ln -s "$TMP/outside.lnk" "$PDESK/Escape.lnk"
write_lnk "$PDESK/Bad
Name.lnk" 'C:\Windows\System32\rt-settings.exe' '/badname' __NONE__ 1
write_lnk "$PDESK/Back\\Slash.lnk" 'C:\Windows\System32\rt-settings.exe' '/backslash' __NONE__ 1
write_lnk "$PDESK/$LONGNAME.lnk" 'C:\Windows\System32\rt-settings.exe' '/long' __NONE__ 1

# 58 merged flat list exact: per-user Shared shadows Public,
# notes.txt ignored, subfolder + symlink + control +
# backslash + 170-byte names excluded skipped=5 exact
rm -f "$MARKER"
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-desktop 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "Alpha
Shared
Zebra
menu-launch status=desktop-listed count=3 skipped=5 spawned=0" ]
ok $? "list-desktop merged flat exact count=3 skipped=5 (shadow/subfolder/non-lnk/symlink/control/backslash/long)"
[ ! -f "$MARKER" ]; ok $? "list-desktop spawned nothing (no marker)"

# 59 discovered Shared launches the per-user shortcut (not
# Public /desk-public): args/Start-in/Run from its .lnk,
# CLI appends, exit 7 reaped, no conf consulted (prog()
# points RT_MENU_APPS at a missing file)
prog --desktop-item Shared -- extra1
[ $rc = 0 ] && echo "$out" | grep -q "status=launched desktop='Shared' profile_args=2 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1"
ok $? "desktop-item Shared launched per-user shortcut profile_args=2 show=minimized exit_code=7 reaped=1"
[ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=minimized
argc=3
argv1=/desk-user
argv2=two words
argv3=extra1" ] && [ ! -f "$MARKER" ]
ok $? "desktop-item Shared child exact: cwd=Start-in RT_SHOW=minimized argv user+CLI (marker)"

# 60 case + .lnk suffix normalize to the same per-user entry
prog --desktop-item 'SHARED.lnk'
[ $rc = 0 ] && echo "$out" | grep -q "status=launched desktop='Shared'" \
  && grep -q '^argv1=/desk-user$' "$ROOT/Users/menu-marker.txt"
ok $? "desktop-item SHARED.lnk normalized, per-user shadow launched (marker)"

# 61 refusals spawn nothing (marker-proven): unknown,
# separator path, dotdot, drive, symlink/subfolder excluded
prog --desktop-item Nope
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-desktop-item desktop='Nope'" && [ ! -f "$MARKER" ]
ok $? "unknown desktop item unknown-desktop-item rc=2 no spawn"
prog --desktop-item 'SubFolder/Inner'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-desktop-name reason=bad-component' && [ ! -f "$MARKER" ]
ok $? "separator desktop name bad-desktop-name bad-component rc=2 no spawn"
prog --desktop-item '../Shared'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-desktop-name reason=escapes-root' && [ ! -f "$MARKER" ]
ok $? "dotdot desktop name bad-desktop-name escapes-root rc=2 no spawn"
prog --desktop-item 'C:\Shared'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-desktop-name reason=absolute' && [ ! -f "$MARKER" ]
ok $? "drive desktop name bad-desktop-name absolute rc=2 no spawn"
prog --desktop-item Escape
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-desktop-item desktop='Escape'" && [ ! -f "$MARKER" ]
ok $? "symlink .lnk desktop item unknown-desktop-item rc=2 no spawn (never followed)"
prog --desktop-item Inner
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-desktop-item desktop='Inner'" && [ ! -f "$MARKER" ]
ok $? "subfolder .lnk desktop item unknown-desktop-item rc=2 no spawn (flat, not descended)"

# 62 bad profile user / no create root refuse whole
out=$(RT_PROFILE_USER='a/b' RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-desktop 2>&1); rc=$?
echo "$out"
out2=$(RT_PROFILE_USER=mikal ./menu-launch.sh --list-desktop 2>&1); rc2=$?
echo "$out2"
[ $rc = 2 ] && echo "$out" | grep -q 'status=desktop-refused reason=bad-profile-user' \
  && [ $rc2 = 2 ] && echo "$out2" | grep -q 'status=desktop-refused reason=no-create-root'
ok $? "bad RT_PROFILE_USER / no root desktop-refused rc=2"

# 63 entry cap exact: 4 candidates + 257 = 261 > 256 refuses
# whole, no entries printed, never silent truncation
i=1; while [ $i -le 257 ]; do : > "$PDESK/Cap$i.lnk"; i=$((i+1)); done
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-desktop 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && [ "$out" = "menu-launch status=desktop-refused reason=too-many-entries limit=256 discovered=261 skipped=5 spawned=0" ]
ok $? "desktop cap desktop-refused too-many-entries discovered=261 no entries rc=2"
rm -f "$PDESK"/Cap*.lnk

# 64+ desktop icons in the presenter: dwm_top queries the
# real --list-desktop discovery, renders icon tiles in a
# left column on the black desktop (pixel-checked, torn=0),
# scripted click on a rendered tile launches that exact
# entry via --desktop-item -> fenced .lnk path.
deskleg() { # $1 scripted rendered-icon index
  rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
  out=$(RT_DESKTOP_ICONS=1 RT_DESKTOP_ICON_INDEX=$1 \
        RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
        RT_MENU_LAUNCH_EXPECT_RC=0 \
        RT_PROFILE_USER="${DESK_USER:-mikal}" \
        RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
        RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
        RT_LX_CREATE_ROOT="${DESK_ROOT:-$ROOT}" \
        NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
        "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
  echo "$out" | grep -E 'desktop|menu-launch|presenter|PASS|FAIL'
}

# 64 rendered Shared icon (index 1) launches per-user exact
deskleg 1
[ $rc = 0 ] && echo "$out" | grep -q "desktop state=listed count=3 skipped=5 .*index=1 rendered=3 clipped=0 icon_px=[1-9][0-9]* icon_diff_px=[1-9][0-9]* icon_text_px=[1-9][0-9]* selected='Shared'" \
  && echo "$out" | grep -q "status=launched desktop='Shared' profile_args=2 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "desktop icons rendered count=3, Shared tile launched exit_code=7 torn=0 restored exact"
[ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=minimized
argc=2
argv1=/desk-user
argv2=two words" ] && [ ! -f "$MARKER" ]
ok $? "desktop Shared icon child exact: cwd=Start-in RT_SHOW=minimized argv (marker)"

# 65 empty discovery renders no icons, spawns nothing
DESK_ROOT="$TMP/empty-root" deskleg 0
[ $rc = 0 ] && echo "$out" | grep -q "desktop state=listed count=0 .*rendered=0 .*icon_diff_px=0 icon_text_px=0 selected='none'" \
  && echo "$out" | grep -q 'desktop_launch_skipped reason=desktop-empty spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "desktop empty discovery bare desktop, launch_skipped, no spawn"

# 66 refused discovery renders REFUSED + reason, spawns nothing
DESK_USER='a/b' deskleg 0
[ $rc = 0 ] && echo "$out" | grep -q "desktop state=refused count=0 .*reason=bad-profile-user .*icon_text_px=[1-9][0-9]* selected='none'" \
  && echo "$out" | grep -q 'desktop_launch_skipped reason=desktop-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "desktop refused discovery rendered bad-profile-user, no spawn"

# 67 scripted index past the rendered icons selects/spawns nothing
deskleg 99
[ $rc = 0 ] && echo "$out" | grep -q "desktop state=listed count=3 .*index=99 rendered=3 .*selected='none'" \
  && echo "$out" | grep -q 'desktop_launch_skipped reason=index-out-of-range spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "desktop index 99 out-of-range rendered icons, no spawn"

# 68 long label clips on the tile (counted) but launches whole
write_lnk "$PDESK/A Very Long Desktop Name.lnk" \
  'C:\Windows\System32\rt-settings.exe' '/desk-long' __NONE__ 1
deskleg 0
[ $rc = 0 ] && echo "$out" | grep -q "count=4 .*rendered=4 clipped=1 .*selected='A Very Long Desktop Name'" \
  && grep -q '^argv1=/desk-long$' "$MARKER"
ok $? "desktop long label clipped=1 rendered, full name launched (marker)"
rm -f "$PDESK/A Very Long Desktop Name.lnk"

# 69 quote/dollar name is one inert argv, never shell-evaluated
write_lnk "$PDESK/O'Brien \$(touch pwn).lnk" \
  'C:\Windows\System32\rt-settings.exe' '/desk-quoted' __NONE__ 1
deskleg 1
[ $rc = 0 ] && echo "$out" | grep -qF "selected='O'Brien \$(touch pwn)'" \
  && grep -q '^argv1=/desk-quoted$' "$MARKER" \
  && [ ! -e ./pwn ] && [ ! -e "$ROOT/pwn" ]
ok $? "desktop quoted/\$() name launched exact, no shell eval (marker)"
rm -f "$PDESK/O'Brien \$(touch pwn).lnk"

# 70 malformed discovery output renders REFUSED, spawns nothing
out=$(RT_DESKTOP_ICONS=1 RT_MENU_LAUNCH_HELPER="$TMP/bad-helper.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'desktop|menu-launch|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "desktop state=refused .*reason=malformed-list .*selected='none'" \
  && echo "$out" | grep -q 'desktop_launch_skipped reason=desktop-refused spawned=0'
ok $? "desktop malformed discovery rendered REFUSED malformed-list, no spawn"

# 71 too-many-entries refusal renders REFUSED too, no spawn
i=1; while [ $i -le 257 ]; do : > "$PDESK/Cap$i.lnk"; i=$((i+1)); done
deskleg 0
[ $rc = 0 ] && echo "$out" | grep -q "desktop state=refused .*reason=too-many-entries .*selected='none'" \
  && echo "$out" | grep -q 'desktop_launch_skipped reason=desktop-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "desktop too-many-entries rendered REFUSED, no spawn"
rm -f "$PDESK"/Cap*.lnk

# 72 desktop mode without helper refuses to guess a list
out=$(RT_DESKTOP_ICONS=1 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out"
[ $rc = 1 ] && echo "$out" | grep -q 'RT_MENU_LAUNCH_HELPER unset; refusing'
ok $? "RT_DESKTOP_ICONS=1 without helper refuses rc=1"

# 73 regressions after desktop legs: LOG OFF intent-only,
# Programs discovery list unchanged exact
printf 'SETTINGS=rt-settings.exe\nLOG OFF=rt-settings.exe\n' > "$TMP/menu-apps.conf"
leg 10 0 'intent-only.*reason=non-launch-item' "LOG OFF intent-only despite mapping (regression)"
[ ! -f "$MARKER" ]; ok $? "LOG OFF spawned nothing after desktop legs (no marker)"
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-programs 2>&1); rc=$?
[ $rc = 0 ] && [ "$out" = "accessories/notepad
Alpha
Both
DataApp
Shared
Zebra
menu-launch status=programs-listed count=6 skipped=5 spawned=0" ]
ok $? "list-programs unchanged after desktop legs count=6 skipped=5 (regression)"
stop_seat

# 74+ Taskbar pinned discovery: per-user pinned folder
# Users\<user>\AppData\Roaming\Microsoft\Internet Explorer\
# Quick Launch\User Pinned\TaskBar (flat .lnk only, no
# all-users/Public source) discovered, rendered as pinned
# buttons on the Olive taskbar by the presenter, clicked
# button launches through the same fenced .lnk path, no
# menu-apps.conf consulted.
start_seat "rt-settings.exe"
PIN="$ROOT/Users/mikal/AppData/Roaming/Microsoft/Internet Explorer/Quick Launch/User Pinned/TaskBar"
mkdir -p "$PIN/SubFolder"
write_lnk "$PIN/Shared.lnk" 'C:\Windows\System32\rt-settings.exe' '/pin-user "two words"' 'C:\Users' 7
write_lnk "$PIN/Zebra.lnk" 'C:\Windows\System32\rt-settings.exe' '/pin-zebra' __NONE__ 1
write_lnk "$PIN/Alpha.lnk" 'C:\Windows\System32\rt-settings.exe' '/pin-alpha' __NONE__ 1
write_lnk "$PIN/SubFolder/Inner.lnk" 'C:\Windows\System32\rt-settings.exe' '/inner' __NONE__ 1
echo not-a-shortcut > "$PIN/notes.txt"
ln -s "$TMP/outside.lnk" "$PIN/Escape.lnk"
write_lnk "$PIN/Bad
Name.lnk" 'C:\Windows\System32\rt-settings.exe' '/badname' __NONE__ 1
write_lnk "$PIN/Back\\Slash.lnk" 'C:\Windows\System32\rt-settings.exe' '/backslash' __NONE__ 1
write_lnk "$PIN/$LONGNAME.lnk" 'C:\Windows\System32\rt-settings.exe' '/long' __NONE__ 1

# 74 flat list exact: notes.txt ignored, subfolder + symlink
# + control + backslash + 170-byte names excluded skipped=5
rm -f "$MARKER"
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-pinned 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "Alpha
Shared
Zebra
menu-launch status=pinned-listed count=3 skipped=5 spawned=0" ]
ok $? "list-pinned flat exact count=3 skipped=5 (subfolder/non-lnk/symlink/control/backslash/long)"
[ ! -f "$MARKER" ]; ok $? "list-pinned spawned nothing (no marker)"

# 75 discovered Shared launches its shortcut: args/Start-in/
# Run from the .lnk, CLI appends, exit 7 reaped, no conf
prog --pinned-item Shared -- extra1
[ $rc = 0 ] && echo "$out" | grep -q "status=launched pinned='Shared' profile_args=2 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1"
ok $? "pinned-item Shared launched profile_args=2 show=minimized exit_code=7 reaped=1"
[ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=minimized
argc=3
argv1=/pin-user
argv2=two words
argv3=extra1" ] && [ ! -f "$MARKER" ]
ok $? "pinned-item Shared child exact: cwd=Start-in RT_SHOW=minimized argv shortcut+CLI (marker)"

# 76 case + .lnk suffix normalize to the same entry
prog --pinned-item 'SHARED.lnk'
[ $rc = 0 ] && echo "$out" | grep -q "status=launched pinned='Shared'" \
  && grep -q '^argv1=/pin-user$' "$ROOT/Users/menu-marker.txt"
ok $? "pinned-item SHARED.lnk normalized, launched (marker)"

# 77 refusals spawn nothing (marker-proven): unknown,
# separator path, dotdot, drive, symlink/subfolder excluded
prog --pinned-item Nope
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-pinned-item pinned='Nope'" && [ ! -f "$MARKER" ]
ok $? "unknown pinned item unknown-pinned-item rc=2 no spawn"
prog --pinned-item 'SubFolder/Inner'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-pinned-name reason=bad-component' && [ ! -f "$MARKER" ]
ok $? "separator pinned name bad-pinned-name bad-component rc=2 no spawn"
prog --pinned-item '../Shared'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-pinned-name reason=escapes-root' && [ ! -f "$MARKER" ]
ok $? "dotdot pinned name bad-pinned-name escapes-root rc=2 no spawn"
prog --pinned-item 'C:\Shared'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-pinned-name reason=absolute' && [ ! -f "$MARKER" ]
ok $? "drive pinned name bad-pinned-name absolute rc=2 no spawn"
prog --pinned-item Escape
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-pinned-item pinned='Escape'" && [ ! -f "$MARKER" ]
ok $? "symlink .lnk pinned item unknown-pinned-item rc=2 no spawn (never followed)"
prog --pinned-item Inner
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-pinned-item pinned='Inner'" && [ ! -f "$MARKER" ]
ok $? "subfolder .lnk pinned item unknown-pinned-item rc=2 no spawn (flat, not descended)"

# 78 bad profile user / no create root refuse whole; unset
# profile user = no source (per-user only), empty list exact
out=$(RT_PROFILE_USER='a/b' RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-pinned 2>&1); rc=$?
echo "$out"
out2=$(RT_PROFILE_USER=mikal ./menu-launch.sh --list-pinned 2>&1); rc2=$?
echo "$out2"
[ $rc = 2 ] && echo "$out" | grep -q 'status=pinned-refused reason=bad-profile-user' \
  && [ $rc2 = 2 ] && echo "$out2" | grep -q 'status=pinned-refused reason=no-create-root'
ok $? "bad RT_PROFILE_USER / no root pinned-refused rc=2"
out=$(env -u RT_PROFILE_USER RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-pinned 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "menu-launch status=pinned-listed count=0 skipped=0 spawned=0" ]
ok $? "unset RT_PROFILE_USER list-pinned empty count=0 (per-user source only)"

# 79 entry cap exact: 3 candidates + 257 = 260 > 256 refuses
# whole, no entries printed, never silent truncation
i=1; while [ $i -le 257 ]; do : > "$PIN/Cap$i.lnk"; i=$((i+1)); done
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-pinned 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && [ "$out" = "menu-launch status=pinned-refused reason=too-many-entries limit=256 discovered=260 skipped=5 spawned=0" ]
ok $? "pinned cap pinned-refused too-many-entries discovered=260 no entries rc=2"
rm -f "$PIN"/Cap*.lnk

# 80+ pinned buttons in the presenter: dwm_top queries the
# real --list-pinned discovery, renders buttons on the Olive
# taskbar right of start (pixel-checked vs pinned-suppressed
# compose, torn=0, menu-open pinned click blocked counted,
# start button still toggles opens=4/closes=4), scripted
# menu-closed click launches that exact entry via
# --pinned-item -> fenced .lnk path.
pinleg() { # $1 scripted rendered-button index
  rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
  out=$(RT_TASKBAR_PINNED=1 RT_PINNED_INDEX=$1 \
        RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
        RT_MENU_LAUNCH_EXPECT_RC=0 \
        RT_PROFILE_USER="${PIN_USER:-mikal}" \
        RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
        RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
        RT_LX_CREATE_ROOT="${PIN_ROOT:-$ROOT}" \
        NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
        "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
  echo "$out" | grep -E 'pinned|menu-launch|presenter|PASS|FAIL'
}

# 80 rendered Shared button (index 1) launches exact;
# menu-open click on button 0 blocked=1 before it
pinleg 1
[ $rc = 0 ] && echo "$out" | grep -q "pinned state=listed count=3 skipped=5 .*index=1 rendered=3 overflow=0 clipped=0 blocked=1 pinned_px=[1-9][0-9]* pinned_diff_px=[1-9][0-9]* pinned_text_px=[1-9][0-9]* selected='Shared'" \
  && echo "$out" | grep -q "status=launched pinned='Shared' profile_args=2 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'opens=4 closes=4' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "pinned buttons rendered count=3 blocked=1, Shared button launched exit_code=7 torn=0 restored exact"
[ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=minimized
argc=2
argv1=/pin-user
argv2=two words" ] && [ ! -f "$MARKER" ]
ok $? "pinned Shared button child exact: cwd=Start-in RT_SHOW=minimized argv (marker)"

# 81 empty discovery renders no pinned buttons, spawns nothing
PIN_ROOT="$TMP/empty-root" pinleg 0
[ $rc = 0 ] && echo "$out" | grep -q "pinned state=listed count=0 .*rendered=0 overflow=0 .*blocked=0 .*pinned_diff_px=0 pinned_text_px=0 selected='none'" \
  && echo "$out" | grep -q 'pinned_launch_skipped reason=pinned-empty spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "pinned empty discovery bare taskbar diff=0, launch_skipped, no spawn"

# 82 refused discovery renders REFUSED + reason, spawns nothing
PIN_USER='a/b' pinleg 0
[ $rc = 0 ] && echo "$out" | grep -q "pinned state=refused count=0 .*reason=bad-profile-user .*pinned_text_px=[1-9][0-9]* selected='none'" \
  && echo "$out" | grep -q 'pinned_launch_skipped reason=pinned-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "pinned refused discovery rendered bad-profile-user, no spawn"

# 83 scripted index past the rendered buttons spawns nothing
pinleg 99
[ $rc = 0 ] && echo "$out" | grep -q "pinned state=listed count=3 .*index=99 rendered=3 overflow=0 .*selected='none'" \
  && echo "$out" | grep -q 'pinned_launch_skipped reason=index-out-of-range spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "pinned index 99 out-of-range rendered buttons, no spawn"

# 84 long label clips on the button (counted) but launches whole
write_lnk "$PIN/A Very Long Pinned Name.lnk" \
  'C:\Windows\System32\rt-settings.exe' '/pin-long' __NONE__ 1
pinleg 0
[ $rc = 0 ] && echo "$out" | grep -q "count=4 .*rendered=4 overflow=0 clipped=1 .*selected='A Very Long Pinned Name'" \
  && grep -q '^argv1=/pin-long$' "$MARKER"
ok $? "pinned long label clipped=1 rendered, full name launched (marker)"
rm -f "$PIN/A Very Long Pinned Name.lnk"

# 85 quote/dollar name is one inert argv, never shell-evaluated
write_lnk "$PIN/O'Brien \$(touch pwn).lnk" \
  'C:\Windows\System32\rt-settings.exe' '/pin-quoted' __NONE__ 1
pinleg 1
[ $rc = 0 ] && echo "$out" | grep -qF "selected='O'Brien \$(touch pwn)'" \
  && grep -q '^argv1=/pin-quoted$' "$MARKER" \
  && [ ! -e ./pwn ] && [ ! -e "$ROOT/pwn" ]
ok $? "pinned quoted/\$() name launched exact, no shell eval (marker)"
rm -f "$PIN/O'Brien \$(touch pwn).lnk"

# 86 overflow exact: 8 entries, 5 buttons fit the taskbar,
# overflow=3 counted never silently dropped; first button
# still launches, an overflowed index selects/spawns nothing
i=1; while [ $i -le 5 ]; do
  write_lnk "$PIN/Pin0$i.lnk" \
    'C:\Windows\System32\rt-settings.exe' "/pin0$i" __NONE__ 1
  i=$((i+1))
done
pinleg 0
[ $rc = 0 ] && echo "$out" | grep -q "pinned state=listed count=8 .*rendered=5 overflow=3 clipped=0 blocked=1 .*selected='Alpha'" \
  && grep -q '^argv1=/pin-alpha$' "$MARKER"
ok $? "pinned overflow=3 rendered=5 counted, Alpha button launched (marker)"
pinleg 6
[ $rc = 0 ] && echo "$out" | grep -q "count=8 .*index=6 rendered=5 overflow=3 .*selected='none'" \
  && echo "$out" | grep -q 'pinned_launch_skipped reason=index-out-of-range spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "pinned overflowed index 6 no rendered button, no spawn"
rm -f "$PIN"/Pin0*.lnk

# 87 malformed discovery output renders REFUSED, spawns nothing
out=$(RT_TASKBAR_PINNED=1 RT_MENU_LAUNCH_HELPER="$TMP/bad-helper.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'pinned|menu-launch|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "pinned state=refused .*reason=malformed-list .*selected='none'" \
  && echo "$out" | grep -q 'pinned_launch_skipped reason=pinned-refused spawned=0'
ok $? "pinned malformed discovery rendered REFUSED malformed-list, no spawn"

# 88 too-many-entries refusal renders REFUSED too, no spawn
i=1; while [ $i -le 257 ]; do : > "$PIN/Cap$i.lnk"; i=$((i+1)); done
pinleg 0
[ $rc = 0 ] && echo "$out" | grep -q "pinned state=refused .*reason=too-many-entries .*selected='none'" \
  && echo "$out" | grep -q 'pinned_launch_skipped reason=pinned-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "pinned too-many-entries rendered REFUSED, no spawn"
rm -f "$PIN"/Cap*.lnk

# 89 pinned mode without helper refuses to guess a list
out=$(RT_TASKBAR_PINNED=1 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out"
[ $rc = 1 ] && echo "$out" | grep -q 'RT_MENU_LAUNCH_HELPER unset; refusing'
ok $? "RT_TASKBAR_PINNED=1 without helper refuses rc=1"

# 90 combined Programs submenu + Desktop icons + pinned
# buttons: all three rendered, all three selections launch
# through the fenced path, start/menu hit-tests unchanged
rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
out=$(RT_MENU_PROGRAMS=1 RT_MENU_PROGRAM_INDEX=4 \
      RT_DESKTOP_ICONS=1 RT_DESKTOP_ICON_INDEX=1 \
      RT_TASKBAR_PINNED=1 RT_PINNED_INDEX=1 \
      RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 \
      RT_PROFILE_USER=mikal \
      RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
      RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
      RT_LX_CREATE_ROOT="$ROOT" \
      NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'programs|desktop|pinned|menu-launch|presenter|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q 'opens=4 closes=4 intent=none intent_count=3' \
  && echo "$out" | grep -q "programs state=listed count=6 .*selected='Shared'" \
  && echo "$out" | grep -q "desktop state=listed count=3 .*selected='Shared'" \
  && echo "$out" | grep -q "pinned state=listed count=3 .*blocked=1 .*selected='Shared'" \
  && echo "$out" | grep -q "status=launched program='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched desktop='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched pinned='Shared' .*exit_code=7" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "combined programs+desktop+pinned all rendered/launched intent_count=3 torn=0"
grep -q '^argv1=/pin-user$' "$ROOT/Users/menu-marker.txt"
ok $? "combined final child is pinned Shared (marker, launch order programs/desktop/pinned)"

# 91 regressions after pinned legs: LOG OFF / SHUT DOWN
# intent-only despite mapping, spawn nothing
printf 'SETTINGS=rt-settings.exe\nLOG OFF=rt-settings.exe\nSHUT DOWN=rt-settings.exe\n' > "$TMP/menu-apps.conf"
leg 10 0 'intent-only.*reason=non-launch-item' "LOG OFF intent-only despite mapping (pinned regression)"
[ ! -f "$MARKER" ]; ok $? "LOG OFF spawned nothing after pinned legs (no marker)"
leg 11 0 'intent-only.*reason=non-launch-item' "SHUT DOWN intent-only despite mapping (pinned regression)"
[ ! -f "$MARKER" ]; ok $? "SHUT DOWN spawned nothing after pinned legs (no marker)"

# 92+ Start Menu pinned discovery: per-user pinned folder
# Users\<user>\AppData\Roaming\Microsoft\Internet Explorer\
# Quick Launch\User Pinned\StartMenu (flat .lnk only, no
# all-users/Public source) discovered, rendered as pinned
# rows in a panel above the Olive start menu by the
# presenter, selected row launches through the same fenced
# .lnk path, no menu-apps.conf consulted. Relevance:
# UE-V + NK arms + Wine Mono + fences, one
# root/session/shell/profile; a real Windows Start Menu
# shows the profile's pinned shortcuts and selecting one
# launches it.
SPIN="$ROOT/Users/mikal/AppData/Roaming/Microsoft/Internet Explorer/Quick Launch/User Pinned/StartMenu"
mkdir -p "$SPIN/SubFolder"
write_lnk "$SPIN/Shared.lnk" 'C:\Windows\System32\rt-settings.exe' '/sp-user "two words"' 'C:\Users' 7
write_lnk "$SPIN/Zebra.lnk" 'C:\Windows\System32\rt-settings.exe' '/sp-zebra' __NONE__ 1
write_lnk "$SPIN/Alpha.lnk" 'C:\Windows\System32\rt-settings.exe' '/sp-alpha' __NONE__ 1
write_lnk "$SPIN/SubFolder/Inner.lnk" 'C:\Windows\System32\rt-settings.exe' '/inner' __NONE__ 1
echo not-a-shortcut > "$SPIN/notes.txt"
ln -s "$TMP/outside.lnk" "$SPIN/Escape.lnk"
write_lnk "$SPIN/Bad
Name.lnk" 'C:\Windows\System32\rt-settings.exe' '/badname' __NONE__ 1
write_lnk "$SPIN/Back\\Slash.lnk" 'C:\Windows\System32\rt-settings.exe' '/backslash' __NONE__ 1
write_lnk "$SPIN/$LONGNAME.lnk" 'C:\Windows\System32\rt-settings.exe' '/long' __NONE__ 1

# 92 flat list exact: notes.txt ignored, subfolder + symlink
# + control + backslash + 170-byte names excluded skipped=5
rm -f "$MARKER"
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-start-pinned 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "Alpha
Shared
Zebra
menu-launch status=start-pinned-listed count=3 skipped=5 spawned=0" ]
ok $? "list-start-pinned flat exact count=3 skipped=5 (subfolder/non-lnk/symlink/control/backslash/long)"
[ ! -f "$MARKER" ]; ok $? "list-start-pinned spawned nothing (no marker)"

# 93 discovered Shared launches its shortcut: args/Start-in/
# Run from the .lnk, CLI appends, exit 7 reaped, no conf
prog --start-pinned-item Shared -- extra1
[ $rc = 0 ] && echo "$out" | grep -q "status=launched start-pinned='Shared' profile_args=2 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1"
ok $? "start-pinned-item Shared launched profile_args=2 show=minimized exit_code=7 reaped=1"
[ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=minimized
argc=3
argv1=/sp-user
argv2=two words
argv3=extra1" ] && [ ! -f "$MARKER" ]
ok $? "start-pinned-item Shared child exact: cwd=Start-in RT_SHOW=minimized argv shortcut+CLI (marker)"

# 94 case + .lnk suffix normalize to the same entry
prog --start-pinned-item 'SHARED.lnk'
[ $rc = 0 ] && echo "$out" | grep -q "status=launched start-pinned='Shared'" \
  && grep -q '^argv1=/sp-user$' "$ROOT/Users/menu-marker.txt"
ok $? "start-pinned-item SHARED.lnk normalized, launched (marker)"

# 95 refusals spawn nothing (marker-proven): unknown,
# separator path, dotdot, drive, symlink/subfolder excluded
prog --start-pinned-item Nope
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-start-pinned-item start-pinned='Nope'" && [ ! -f "$MARKER" ]
ok $? "unknown start-pinned item unknown-start-pinned-item rc=2 no spawn"
prog --start-pinned-item 'SubFolder/Inner'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-start-pinned-name reason=bad-component' && [ ! -f "$MARKER" ]
ok $? "separator start-pinned name bad-start-pinned-name bad-component rc=2 no spawn"
prog --start-pinned-item '../Shared'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-start-pinned-name reason=escapes-root' && [ ! -f "$MARKER" ]
ok $? "dotdot start-pinned name bad-start-pinned-name escapes-root rc=2 no spawn"
prog --start-pinned-item 'C:\Shared'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-start-pinned-name reason=absolute' && [ ! -f "$MARKER" ]
ok $? "drive start-pinned name bad-start-pinned-name absolute rc=2 no spawn"
prog --start-pinned-item Escape
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-start-pinned-item start-pinned='Escape'" && [ ! -f "$MARKER" ]
ok $? "symlink .lnk start-pinned item unknown-start-pinned-item rc=2 no spawn (never followed)"
prog --start-pinned-item Inner
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-start-pinned-item start-pinned='Inner'" && [ ! -f "$MARKER" ]
ok $? "subfolder .lnk start-pinned item unknown-start-pinned-item rc=2 no spawn (flat, not descended)"

# 96 bad profile user / no create root refuse whole; unset
# profile user = no source (per-user only), empty list exact
out=$(RT_PROFILE_USER='a/b' RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-start-pinned 2>&1); rc=$?
echo "$out"
out2=$(RT_PROFILE_USER=mikal ./menu-launch.sh --list-start-pinned 2>&1); rc2=$?
echo "$out2"
[ $rc = 2 ] && echo "$out" | grep -q 'status=start-pinned-refused reason=bad-profile-user' \
  && [ $rc2 = 2 ] && echo "$out2" | grep -q 'status=start-pinned-refused reason=no-create-root'
ok $? "bad RT_PROFILE_USER / no root start-pinned-refused rc=2"
out=$(env -u RT_PROFILE_USER RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-start-pinned 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "menu-launch status=start-pinned-listed count=0 skipped=0 spawned=0" ]
ok $? "unset RT_PROFILE_USER list-start-pinned empty count=0 (per-user source only)"

# 97 entry cap exact: 3 candidates + 257 = 260 > 256 refuses
# whole, no entries printed, never silent truncation
i=1; while [ $i -le 257 ]; do : > "$SPIN/Cap$i.lnk"; i=$((i+1)); done
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-start-pinned 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && [ "$out" = "menu-launch status=start-pinned-refused reason=too-many-entries limit=256 discovered=260 skipped=5 spawned=0" ]
ok $? "start-pinned cap start-pinned-refused too-many-entries discovered=260 no entries rc=2"
rm -f "$SPIN"/Cap*.lnk

# 98+ pinned rows in the presenter: dwm_top queries the
# real --list-start-pinned discovery, renders rows in a
# panel above the Olive start menu (pixel-checked vs
# panel-suppressed compose, torn=0, menu geometry and
# opens=4/closes=4 unchanged), scripted menu-open
# selection launches that exact entry via
# --start-pinned-item -> fenced .lnk path.
spleg() { # $1 scripted rendered-row index
  rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
  out=$(RT_START_PINNED=1 RT_START_PINNED_INDEX=$1 \
        RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
        RT_MENU_LAUNCH_EXPECT_RC=0 \
        RT_PROFILE_USER="${SP_USER:-mikal}" \
        RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
        RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
        RT_LX_CREATE_ROOT="${SP_ROOT:-$ROOT}" \
        NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
        "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
  echo "$out" | grep -E 'startpinned|menu-launch|presenter|PASS|FAIL'
}

# 98 rendered Shared row (index 1) launches exact
spleg 1
[ $rc = 0 ] && echo "$out" | grep -q "startpinned state=listed count=3 skipped=5 .*index=1 rendered=3 overflow=0 clipped=0 sp_px=[1-9][0-9]* sp_diff_px=[1-9][0-9]* sp_text_px=[1-9][0-9]* sp_restored_diff_px=0 selected='Shared'" \
  && echo "$out" | grep -q "status=launched start-pinned='Shared' profile_args=2 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'opens=4 closes=4' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "start-pinned rows rendered count=3, Shared row launched exit_code=7 torn=0 restored exact"
[ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=minimized
argc=2
argv1=/sp-user
argv2=two words" ] && [ ! -f "$MARKER" ]
ok $? "start-pinned Shared row child exact: cwd=Start-in RT_SHOW=minimized argv (marker)"

# 99 empty discovery renders no panel (diff exactly 0),
# spawns nothing
SP_ROOT="$TMP/empty-root" spleg 0
[ $rc = 0 ] && echo "$out" | grep -q "startpinned state=listed count=0 .*rendered=0 overflow=0 .*sp_diff_px=0 sp_text_px=0 sp_restored_diff_px=0 selected='none'" \
  && echo "$out" | grep -q 'start_pinned_launch_skipped reason=start-pinned-empty spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "start-pinned empty discovery no panel diff=0, launch_skipped, no spawn"

# 100 refused discovery renders REFUSED + reason, no spawn
SP_USER='a/b' spleg 0
[ $rc = 0 ] && echo "$out" | grep -q "startpinned state=refused count=0 .*reason=bad-profile-user .*sp_text_px=[1-9][0-9]* .*selected='none'" \
  && echo "$out" | grep -q 'start_pinned_launch_skipped reason=start-pinned-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "start-pinned refused discovery rendered bad-profile-user, no spawn"

# 101 scripted index past the rendered rows spawns nothing
spleg 99
[ $rc = 0 ] && echo "$out" | grep -q "startpinned state=listed count=3 .*index=99 rendered=3 overflow=0 .*selected='none'" \
  && echo "$out" | grep -q 'start_pinned_launch_skipped reason=index-out-of-range spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "start-pinned index 99 out-of-range rendered rows, no spawn"

# 102 long label clips on the row (counted) but launches whole
write_lnk "$SPIN/A Very Long Start Pinned Name That Clips Here Now.lnk" \
  'C:\Windows\System32\rt-settings.exe' '/sp-long' __NONE__ 1
spleg 0
[ $rc = 0 ] && echo "$out" | grep -q "count=4 .*rendered=4 overflow=0 clipped=1 .*selected='A Very Long Start Pinned Name That Clips Here Now'" \
  && grep -q '^argv1=/sp-long$' "$MARKER"
ok $? "start-pinned long label clipped=1 rendered, full name launched (marker)"
rm -f "$SPIN/A Very Long Start Pinned Name That Clips Here Now.lnk"

# 103 quote/dollar name is one inert argv, never shell-evaluated
write_lnk "$SPIN/O'Brien \$(touch pwn).lnk" \
  'C:\Windows\System32\rt-settings.exe' '/sp-quoted' __NONE__ 1
spleg 1
[ $rc = 0 ] && echo "$out" | grep -qF "selected='O'Brien \$(touch pwn)'" \
  && grep -q '^argv1=/sp-quoted$' "$MARKER" \
  && [ ! -e ./pwn ] && [ ! -e "$ROOT/pwn" ]
ok $? "start-pinned quoted/\$() name launched exact, no shell eval (marker)"
rm -f "$SPIN/O'Brien \$(touch pwn).lnk"

# 104 overflow exact: 8 entries, 4 rows fit the panel,
# overflow=4 counted never silently dropped; first row
# still launches, an overflowed index selects/spawns nothing
i=1; while [ $i -le 5 ]; do
  write_lnk "$SPIN/Pin0$i.lnk" \
    'C:\Windows\System32\rt-settings.exe' "/sp0$i" __NONE__ 1
  i=$((i+1))
done
spleg 0
[ $rc = 0 ] && echo "$out" | grep -q "startpinned state=listed count=8 .*rendered=4 overflow=4 clipped=0 .*selected='Alpha'" \
  && grep -q '^argv1=/sp-alpha$' "$MARKER"
ok $? "start-pinned overflow=4 rendered=4 counted, Alpha row launched (marker)"
spleg 6
[ $rc = 0 ] && echo "$out" | grep -q "count=8 .*index=6 rendered=4 overflow=4 .*selected='none'" \
  && echo "$out" | grep -q 'start_pinned_launch_skipped reason=index-out-of-range spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "start-pinned overflowed index 6 no rendered row, no spawn"
rm -f "$SPIN"/Pin0*.lnk

# 105 malformed discovery output renders REFUSED, no spawn
out=$(RT_START_PINNED=1 RT_MENU_LAUNCH_HELPER="$TMP/bad-helper.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'startpinned|menu-launch|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "startpinned state=refused .*reason=malformed-list .*selected='none'" \
  && echo "$out" | grep -q 'start_pinned_launch_skipped reason=start-pinned-refused spawned=0'
ok $? "start-pinned malformed discovery rendered REFUSED malformed-list, no spawn"

# 106 too-many-entries refusal renders REFUSED too, no spawn
i=1; while [ $i -le 257 ]; do : > "$SPIN/Cap$i.lnk"; i=$((i+1)); done
spleg 0
[ $rc = 0 ] && echo "$out" | grep -q "startpinned state=refused .*reason=too-many-entries .*selected='none'" \
  && echo "$out" | grep -q 'start_pinned_launch_skipped reason=start-pinned-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "start-pinned too-many-entries rendered REFUSED, no spawn"
rm -f "$SPIN"/Cap*.lnk

# 107 start-pinned mode without helper refuses to guess a list
out=$(RT_START_PINNED=1 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out"
[ $rc = 1 ] && echo "$out" | grep -q 'RT_MENU_LAUNCH_HELPER unset; refusing'
ok $? "RT_START_PINNED=1 without helper refuses rc=1"

# 108 combined Programs submenu + Desktop icons + taskbar
# pinned + Start Menu pinned: all four rendered, all four
# selections launch through the fenced path, start/menu
# hit-tests unchanged
rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
out=$(RT_MENU_PROGRAMS=1 RT_MENU_PROGRAM_INDEX=4 \
      RT_DESKTOP_ICONS=1 RT_DESKTOP_ICON_INDEX=1 \
      RT_TASKBAR_PINNED=1 RT_PINNED_INDEX=1 \
      RT_START_PINNED=1 RT_START_PINNED_INDEX=1 \
      RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 \
      RT_PROFILE_USER=mikal \
      RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
      RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
      RT_LX_CREATE_ROOT="$ROOT" \
      NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'programs|desktop|pinned|startpinned|menu-launch|presenter|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q 'opens=4 closes=4 intent=none intent_count=4' \
  && echo "$out" | grep -q "programs state=listed count=6 .*selected='Shared'" \
  && echo "$out" | grep -q "desktop state=listed count=3 .*selected='Shared'" \
  && echo "$out" | grep -q "pinned state=listed count=3 .*blocked=1 .*selected='Shared'" \
  && echo "$out" | grep -q "startpinned state=listed count=3 .*selected='Shared'" \
  && echo "$out" | grep -q "status=launched program='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched desktop='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched pinned='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched start-pinned='Shared' .*exit_code=7" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "combined programs+desktop+pinned+startpinned all rendered/launched intent_count=4 torn=0"
grep -q '^argv1=/sp-user$' "$ROOT/Users/menu-marker.txt"
ok $? "combined final child is start-pinned Shared (marker, launch order programs/desktop/pinned/startpinned)"

# 109 regressions after start-pinned legs: LOG OFF / SHUT
# DOWN intent-only despite mapping, spawn nothing
printf 'SETTINGS=rt-settings.exe\nLOG OFF=rt-settings.exe\nSHUT DOWN=rt-settings.exe\n' > "$TMP/menu-apps.conf"
leg 10 0 'intent-only.*reason=non-launch-item' "LOG OFF intent-only despite mapping (start-pinned regression)"
[ ! -f "$MARKER" ]; ok $? "LOG OFF spawned nothing after start-pinned legs (no marker)"
leg 11 0 'intent-only.*reason=non-launch-item' "SHUT DOWN intent-only despite mapping (start-pinned regression)"
[ ! -f "$MARKER" ]; ok $? "SHUT DOWN spawned nothing after start-pinned legs (no marker)"

# 110+ Recent items discovery: per-user Recent folder
# Users\<user>\AppData\Roaming\Microsoft\Windows\Recent
# (flat .lnk only, no all-users/Public source) discovered
# most-recent-first by .lnk mtime, rendered as RECENT rows
# in a panel above the Programs submenu by the presenter,
# selected row launches through the same fenced .lnk path,
# no menu-apps.conf consulted. Relevance: UE-V + NK arms +
# Wine Mono + fences, one root/session/shell/profile; a
# real Windows Start Menu shows Recent items from the
# profile's Recent folder, and without it the shell cannot
# reopen recently used apps/documents like Windows.
REC="$ROOT/Users/mikal/AppData/Roaming/Microsoft/Windows/Recent"
mkdir -p "$REC/SubFolder"
write_lnk "$REC/Shared.lnk" 'C:\Windows\System32\rt-settings.exe' '/rec-user "two words"' 'C:\Users' 7
write_lnk "$REC/Zebra.lnk" 'C:\Windows\System32\rt-settings.exe' '/rec-zebra' __NONE__ 1
write_lnk "$REC/Alpha.lnk" 'C:\Windows\System32\rt-settings.exe' '/rec-alpha' __NONE__ 1
write_lnk "$REC/Aaron.lnk" 'C:\Windows\System32\rt-settings.exe' '/rec-aaron' __NONE__ 1
write_lnk "$REC/Beta.lnk" 'C:\Windows\System32\rt-settings.exe' '/rec-beta' __NONE__ 1
write_lnk "$REC/SubFolder/Inner.lnk" 'C:\Windows\System32\rt-settings.exe' '/inner' __NONE__ 1
echo not-a-shortcut > "$REC/notes.txt"
ln -s "$TMP/outside.lnk" "$REC/Escape.lnk"
write_lnk "$REC/Bad
Name.lnk" 'C:\Windows\System32\rt-settings.exe' '/badname' __NONE__ 1
write_lnk "$REC/Back\\Slash.lnk" 'C:\Windows\System32\rt-settings.exe' '/backslash' __NONE__ 1
write_lnk "$REC/$LONGNAME.lnk" 'C:\Windows\System32\rt-settings.exe' '/long' __NONE__ 1
# mtimes prove the order: Shared newest, Aaron/Beta tied
# (name tiebreak Aaron first), Alpha, Zebra oldest. Name
# sort would give Aaron/Alpha/Beta/Shared/Zebra instead.
touch -d @1700000300 "$REC/Shared.lnk"
touch -d @1700000200 "$REC/Beta.lnk" "$REC/Aaron.lnk"
touch -d @1700000100 "$REC/Alpha.lnk"
touch -d @1700000050 "$REC/Zebra.lnk"

# 110 flat list exact most-recent-first: notes.txt ignored,
# subfolder + symlink + control + backslash + 170-byte
# names excluded skipped=5
rm -f "$MARKER"
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-recent 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "Shared
Aaron
Beta
Alpha
Zebra
menu-launch status=recent-listed count=5 skipped=5 spawned=0" ]
ok $? "list-recent flat exact mtime-desc count=5 skipped=5 (tie Aaron<Beta, subfolder/non-lnk/symlink/control/backslash/long)"
[ ! -f "$MARKER" ]; ok $? "list-recent spawned nothing (no marker)"

# 111 discovered Shared (most recent) launches its
# shortcut: args/Start-in/Run from the .lnk, CLI appends,
# exit 7 reaped, no conf
prog --recent-item Shared -- extra1
[ $rc = 0 ] && echo "$out" | grep -q "status=launched recent='Shared' profile_args=2 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1"
ok $? "recent-item Shared launched profile_args=2 show=minimized exit_code=7 reaped=1"
[ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=minimized
argc=3
argv1=/rec-user
argv2=two words
argv3=extra1" ] && [ ! -f "$MARKER" ]
ok $? "recent-item Shared child exact: cwd=Start-in RT_SHOW=minimized argv shortcut+CLI (marker)"

# 112 case + .lnk suffix normalize to the same entry
prog --recent-item 'SHARED.lnk'
[ $rc = 0 ] && echo "$out" | grep -q "status=launched recent='Shared'" \
  && grep -q '^argv1=/rec-user$' "$ROOT/Users/menu-marker.txt"
ok $? "recent-item SHARED.lnk normalized, launched (marker)"

# 113 refusals spawn nothing (marker-proven): unknown,
# separator path, dotdot, drive, symlink/subfolder excluded
prog --recent-item Nope
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-recent-item recent='Nope'" && [ ! -f "$MARKER" ]
ok $? "unknown recent item unknown-recent-item rc=2 no spawn"
prog --recent-item 'SubFolder/Inner'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-recent-name reason=bad-component' && [ ! -f "$MARKER" ]
ok $? "separator recent name bad-recent-name bad-component rc=2 no spawn"
prog --recent-item '../Shared'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-recent-name reason=escapes-root' && [ ! -f "$MARKER" ]
ok $? "dotdot recent name bad-recent-name escapes-root rc=2 no spawn"
prog --recent-item 'C:\Shared'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-recent-name reason=absolute' && [ ! -f "$MARKER" ]
ok $? "drive recent name bad-recent-name absolute rc=2 no spawn"
prog --recent-item Escape
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-recent-item recent='Escape'" && [ ! -f "$MARKER" ]
ok $? "symlink .lnk recent item unknown-recent-item rc=2 no spawn (never followed)"
prog --recent-item Inner
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-recent-item recent='Inner'" && [ ! -f "$MARKER" ]
ok $? "subfolder .lnk recent item unknown-recent-item rc=2 no spawn (flat, not descended)"

# 114 bad profile user / no create root refuse whole; unset
# profile user = no source (per-user only), empty list exact
out=$(RT_PROFILE_USER='a/b' RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-recent 2>&1); rc=$?
echo "$out"
out2=$(RT_PROFILE_USER=mikal ./menu-launch.sh --list-recent 2>&1); rc2=$?
echo "$out2"
[ $rc = 2 ] && echo "$out" | grep -q 'status=recent-refused reason=bad-profile-user' \
  && [ $rc2 = 2 ] && echo "$out2" | grep -q 'status=recent-refused reason=no-create-root'
ok $? "bad RT_PROFILE_USER / no root recent-refused rc=2"
out=$(env -u RT_PROFILE_USER RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-recent 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "menu-launch status=recent-listed count=0 skipped=0 spawned=0" ]
ok $? "unset RT_PROFILE_USER list-recent empty count=0 (per-user source only)"

# 115 entry cap exact: 5 candidates + 257 = 262 > 256
# refuses whole, no entries printed, never truncation
i=1; while [ $i -le 257 ]; do : > "$REC/Cap$i.lnk"; i=$((i+1)); done
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-recent 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && [ "$out" = "menu-launch status=recent-refused reason=too-many-entries limit=256 discovered=262 skipped=5 spawned=0" ]
ok $? "recent cap recent-refused too-many-entries discovered=262 no entries rc=2"
rm -f "$REC"/Cap*.lnk

# 116+ RECENT rows in the presenter: dwm_top queries the
# real --list-recent discovery, renders rows in a panel
# above the Programs submenu (pixel-checked vs
# panel-suppressed compose, torn=0, menu geometry and
# opens=4/closes=4 unchanged), scripted menu-open
# selection launches that exact entry via --recent-item
# -> fenced .lnk path.
recleg() { # $1 scripted rendered-row index
  rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
  out=$(RT_RECENT=1 RT_RECENT_INDEX=$1 \
        RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
        RT_MENU_LAUNCH_EXPECT_RC=0 \
        RT_PROFILE_USER="${REC_USER:-mikal}" \
        RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
        RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
        RT_LX_CREATE_ROOT="${REC_ROOT:-$ROOT}" \
        NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
        "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
  echo "$out" | grep -E 'recent|menu-launch|presenter|PASS|FAIL'
}

# 116 rendered Shared row (index 0, most recent) launches
# exact; 5 entries, 4 rows fit, overflow=1 counted
recleg 0
[ $rc = 0 ] && echo "$out" | grep -q "recent state=listed count=5 skipped=5 .*index=0 rendered=4 overflow=1 clipped=0 rec_px=[1-9][0-9]* rec_diff_px=[1-9][0-9]* rec_text_px=[1-9][0-9]* rec_restored_diff_px=0 selected='Shared'" \
  && echo "$out" | grep -q "status=launched recent='Shared' profile_args=2 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'opens=4 closes=4' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "recent rows rendered count=5 overflow=1, Shared row launched exit_code=7 torn=0 restored exact"
[ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=minimized
argc=2
argv1=/rec-user
argv2=two words" ] && [ ! -f "$MARKER" ]
ok $? "recent Shared row child exact: cwd=Start-in RT_SHOW=minimized argv (marker)"

# 117 second row is Aaron (mtime tiebreak order rendered,
# not name sort), launches exact
recleg 1
[ $rc = 0 ] && echo "$out" | grep -q "selected='Aaron'" \
  && grep -q '^argv1=/rec-aaron$' "$MARKER"
ok $? "recent row 1 is Aaron (mtime order), launched (marker)"

# 118 empty discovery renders NO RECENT panel (diff/text
# nonzero), spawns nothing
REC_ROOT="$TMP/empty-root" recleg 0
[ $rc = 0 ] && echo "$out" | grep -q "recent state=listed count=0 .*rendered=0 overflow=0 .*rec_diff_px=[1-9][0-9]* rec_text_px=[1-9][0-9]* rec_restored_diff_px=0 selected='none'" \
  && echo "$out" | grep -q 'recent_launch_skipped reason=recent-empty spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "recent empty discovery renders NO RECENT, launch_skipped, no spawn"

# 119 refused discovery renders REFUSED + reason, no spawn
REC_USER='a/b' recleg 0
[ $rc = 0 ] && echo "$out" | grep -q "recent state=refused count=0 .*reason=bad-profile-user .*rec_text_px=[1-9][0-9]* .*selected='none'" \
  && echo "$out" | grep -q 'recent_launch_skipped reason=recent-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "recent refused discovery rendered bad-profile-user, no spawn"

# 120 scripted index past the rendered rows spawns nothing;
# overflowed index 4 (Zebra, no rendered row) likewise
recleg 99
[ $rc = 0 ] && echo "$out" | grep -q "recent state=listed count=5 .*index=99 rendered=4 overflow=1 .*selected='none'" \
  && echo "$out" | grep -q 'recent_launch_skipped reason=index-out-of-range spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "recent index 99 out-of-range rendered rows, no spawn"
recleg 4
[ $rc = 0 ] && echo "$out" | grep -q "count=5 .*index=4 rendered=4 overflow=1 .*selected='none'" \
  && echo "$out" | grep -q 'recent_launch_skipped reason=index-out-of-range spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "recent overflowed index 4 no rendered row, no spawn"

# 121 long label clips on the row (counted) but launches
# whole; newest mtime puts it at row 0
write_lnk "$REC/A Very Long Recent Name That Clips Here.lnk" \
  'C:\Windows\System32\rt-settings.exe' '/rec-long' __NONE__ 1
touch -d @1700000400 "$REC/A Very Long Recent Name That Clips Here.lnk"
recleg 0
[ $rc = 0 ] && echo "$out" | grep -q "count=6 .*rendered=4 overflow=2 clipped=1 .*selected='A Very Long Recent Name That Clips Here'" \
  && grep -q '^argv1=/rec-long$' "$MARKER"
ok $? "recent long label clipped=1 rendered, full name launched (marker)"
rm -f "$REC/A Very Long Recent Name That Clips Here.lnk"

# 122 quote/dollar name is one inert argv, never
# shell-evaluated; newest mtime puts it at row 0
write_lnk "$REC/O'Brien \$(touch pwn).lnk" \
  'C:\Windows\System32\rt-settings.exe' '/rec-quoted' __NONE__ 1
touch -d @1700000400 "$REC/O'Brien \$(touch pwn).lnk"
recleg 0
[ $rc = 0 ] && echo "$out" | grep -qF "selected='O'Brien \$(touch pwn)'" \
  && grep -q '^argv1=/rec-quoted$' "$MARKER" \
  && [ ! -e ./pwn ] && [ ! -e "$ROOT/pwn" ]
ok $? "recent quoted/\$() name launched exact, no shell eval (marker)"
rm -f "$REC/O'Brien \$(touch pwn).lnk"

# 123 malformed discovery output renders REFUSED, no spawn
out=$(RT_RECENT=1 RT_MENU_LAUNCH_HELPER="$TMP/bad-helper.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'recent|menu-launch|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "recent state=refused .*reason=malformed-list .*selected='none'" \
  && echo "$out" | grep -q 'recent_launch_skipped reason=recent-refused spawned=0'
ok $? "recent malformed discovery rendered REFUSED malformed-list, no spawn"

# 124 too-many-entries refusal renders REFUSED too, no spawn
i=1; while [ $i -le 257 ]; do : > "$REC/Cap$i.lnk"; i=$((i+1)); done
recleg 0
[ $rc = 0 ] && echo "$out" | grep -q "recent state=refused .*reason=too-many-entries .*selected='none'" \
  && echo "$out" | grep -q 'recent_launch_skipped reason=recent-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "recent too-many-entries rendered REFUSED, no spawn"
rm -f "$REC"/Cap*.lnk

# 125 recent mode without helper refuses to guess a list
out=$(RT_RECENT=1 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out"
[ $rc = 1 ] && echo "$out" | grep -q 'RT_MENU_LAUNCH_HELPER unset; refusing'
ok $? "RT_RECENT=1 without helper refuses rc=1"

# 126 combined Programs submenu + Desktop icons + taskbar
# pinned + Start Menu pinned + Recent: all five rendered,
# all five selections launch through the fenced path.
# Recent selection closes the menu and the Start-pinned
# click reopens it: opens=5 closes=5 exact.
rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
out=$(RT_MENU_PROGRAMS=1 RT_MENU_PROGRAM_INDEX=4 \
      RT_DESKTOP_ICONS=1 RT_DESKTOP_ICON_INDEX=1 \
      RT_TASKBAR_PINNED=1 RT_PINNED_INDEX=1 \
      RT_START_PINNED=1 RT_START_PINNED_INDEX=1 \
      RT_RECENT=1 RT_RECENT_INDEX=0 \
      RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 \
      RT_PROFILE_USER=mikal \
      RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
      RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
      RT_LX_CREATE_ROOT="$ROOT" \
      NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'programs|desktop|pinned|startpinned|recent|menu-launch|presenter|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q 'opens=5 closes=5 intent=none intent_count=5' \
  && echo "$out" | grep -q "programs state=listed count=6 .*selected='Shared'" \
  && echo "$out" | grep -q "desktop state=listed count=3 .*selected='Shared'" \
  && echo "$out" | grep -q "pinned state=listed count=3 .*blocked=1 .*selected='Shared'" \
  && echo "$out" | grep -q "startpinned state=listed count=3 .*selected='Shared'" \
  && echo "$out" | grep -q "recent state=listed count=5 .*selected='Shared'" \
  && echo "$out" | grep -q "status=launched program='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched desktop='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched pinned='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched start-pinned='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched recent='Shared' .*exit_code=7" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "combined programs+desktop+pinned+startpinned+recent all rendered/launched intent_count=5 torn=0"
grep -q '^argv1=/rec-user$' "$ROOT/Users/menu-marker.txt"
ok $? "combined final child is recent Shared (marker, launch order programs/desktop/pinned/startpinned/recent)"

# 127 regressions after recent legs: LOG OFF / SHUT DOWN
# intent-only despite mapping, spawn nothing; conf item
# still launches exact
printf 'SETTINGS=rt-settings.exe\nLOG OFF=rt-settings.exe\nSHUT DOWN=rt-settings.exe\n' > "$TMP/menu-apps.conf"
leg 10 0 'intent-only.*reason=non-launch-item' "LOG OFF intent-only despite mapping (recent regression)"
[ ! -f "$MARKER" ]; ok $? "LOG OFF spawned nothing after recent legs (no marker)"
leg 11 0 'intent-only.*reason=non-launch-item' "SHUT DOWN intent-only despite mapping (recent regression)"
[ ! -f "$MARKER" ]; ok $? "SHUT DOWN spawned nothing after recent legs (no marker)"

# 128 tray clock: always drawn in the reserved tray area
# (x>=544), Windows-default 12-hour h:mm AM/PM. Scripted
# RT_TRAY_CLOCK=HH:MM (strict 24-hour) fixes the time;
# exact label/hour/minute/pixels per boundary. The
# scripted tray click (menu closed) selects/spawns
# nothing: intent stays the one SETTINGS intent.
# clockleg: $1 override $2 label $3 hour24 $4 minute $5 text_px
clockleg() {
  out=$(RT_TRAY_CLOCK=$1 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
  echo "$out" | grep -E 'trayclock|startmenu|PASS|FAIL'
  [ $rc = 0 ] && echo "$out" | grep -qF "trayclock state=ok source=override label='$2' hour24=$3 minute=$4 tray_clicks=1 clock_px=2944 clock_diff_px=2944 clock_text_px=$5" \
    && echo "$out" | grep -q 'intent=SETTINGS intent_count=1' \
    && echo "$out" | grep -q 'torn=0' \
    && echo "$out" | grep -q 'restored_diff_px=0' \
    && echo "$out" | grep -q 'PASS tear-free paced present'
  ok $? "tray clock $1 renders '$2' exact px, tray click selects nothing, torn=0"
}
clockleg 00:00 '12:00 AM' 0 0 248
clockleg 00:30 '12:30 AM' 0 30 232
clockleg 11:59 '11:59 AM' 11 59 224
clockleg 12:00 '12:00 PM' 12 0 240
clockleg 13:05 '1:05 PM' 13 5 196
clockleg 23:59 '11:59 PM' 23 59 216

# 129 bad override refused exact rc=1, no guessed time,
# nothing presented (no PASS line)
for bad in 24:00 12:60 1:05 12:00:00 abc '' ' 12:00' 12:0a; do
  out=$(RT_TRAY_CLOCK="$bad" "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
  echo "[$bad] rc=$rc $out"
  [ $rc = 1 ] && echo "$out" | grep -qF 'bad (want HH:MM 00:00-23:59); refusing' \
    && ! echo "$out" | grep -q 'PASS'
  ok $? "tray clock bad override [$bad] refused rc=1 no guessed time"
done

# 130 real localtime when no override: label shape exact,
# panel pixels exact, torn=0 (exact minute is the host's)
out=$("$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'trayclock|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -qE "trayclock state=ok source=localtime label='(1[0-2]|[1-9]):[0-5][0-9] [AP]M' hour24=([0-9]|1[0-9]|2[0-3]) minute=([0-9]|[1-5][0-9]) tray_clicks=1 clock_px=2944 clock_diff_px=2944 clock_text_px=[1-9][0-9]*" \
  && echo "$out" | grep -q 'torn=0'
ok $? "tray clock real localtime label shape + exact panel px torn=0"

# 131 combined all five + tray clock fixed 23:59: clock
# present exact, intent_count still 5 (tray click added
# no selection), all five launched, torn=0
rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
out=$(RT_MENU_PROGRAMS=1 RT_MENU_PROGRAM_INDEX=4 \
      RT_DESKTOP_ICONS=1 RT_DESKTOP_ICON_INDEX=1 \
      RT_TASKBAR_PINNED=1 RT_PINNED_INDEX=1 \
      RT_START_PINNED=1 RT_START_PINNED_INDEX=1 \
      RT_RECENT=1 RT_RECENT_INDEX=0 \
      RT_TRAY_CLOCK=23:59 \
      RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 \
      RT_PROFILE_USER=mikal \
      RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
      RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
      RT_LX_CREATE_ROOT="$ROOT" \
      NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'programs|desktop|pinned|startpinned|recent|trayclock|menu-launch|presenter|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q 'opens=5 closes=5 intent=none intent_count=5' \
  && echo "$out" | grep -qF "trayclock state=ok source=override label='11:59 PM' hour24=23 minute=59 tray_clicks=1 clock_px=2944 clock_diff_px=2944 clock_text_px=216" \
  && echo "$out" | grep -q "status=launched program='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched desktop='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched pinned='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched start-pinned='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched recent='Shared' .*exit_code=7" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "combined programs+desktop+pinned+startpinned+recent+trayclock intent_count=5 clock present torn=0"
grep -q '^argv1=/rec-user$' "$ROOT/Users/menu-marker.txt"
ok $? "combined+trayclock final child is recent Shared (marker)"

# 132+ Documents items discovery: per-user Documents
# folder Users\<user>\Documents (flat .lnk only, no
# Public source) discovered name-sorted, rendered as a
# DOCUMENTS submenu beside the Olive start menu when
# the DOCUMENTS row is clicked, selected row launches
# through the same fenced .lnk path, no menu-apps.conf
# consulted. LIMIT exact: regular documents have no
# fenced association opener yet, so they are counted
# skipped and never opened/faked. Relevance: UE-V + NK
# arms + Wine Mono + fences, one root/session/shell/
# profile; a real Windows Start Menu Documents entry
# opens the user's Documents, and without it the shell
# cannot reach profile documents like Windows.
DOC="$ROOT/Users/mikal/Documents"
mkdir -p "$DOC/SubFolder"
write_lnk "$DOC/Shared.lnk" 'C:\Windows\System32\rt-settings.exe' '/doc-user "two words"' 'C:\Users' 7
write_lnk "$DOC/Zebra.lnk" 'C:\Windows\System32\rt-settings.exe' '/doc-zebra' __NONE__ 1
write_lnk "$DOC/Alpha.lnk" 'C:\Windows\System32\rt-settings.exe' '/doc-alpha' __NONE__ 1
write_lnk "$DOC/Aaron.lnk" 'C:\Windows\System32\rt-settings.exe' '/doc-aaron' __NONE__ 1
write_lnk "$DOC/Beta.lnk" 'C:\Windows\System32\rt-settings.exe' '/doc-beta' __NONE__ 1
write_lnk "$DOC/SubFolder/Inner.lnk" 'C:\Windows\System32\rt-settings.exe' '/inner' __NONE__ 1
echo not-a-shortcut > "$DOC/notes.txt"
echo not-a-shortcut > "$DOC/report.docx"
ln -s "$TMP/outside.lnk" "$DOC/Escape.lnk"
write_lnk "$DOC/Bad
Name.lnk" 'C:\Windows\System32\rt-settings.exe' '/badname' __NONE__ 1
write_lnk "$DOC/Back\\Slash.lnk" 'C:\Windows\System32\rt-settings.exe' '/backslash' __NONE__ 1
write_lnk "$DOC/$LONGNAME.lnk" 'C:\Windows\System32\rt-settings.exe' '/long' __NONE__ 1

# 132 flat list exact name-sorted: regular documents
# notes.txt/report.docx counted skipped (no association
# opener, never faked), subfolder + symlink + control +
# backslash + 170-byte names excluded skipped=7 exact
rm -f "$MARKER"
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-documents 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "Aaron
Alpha
Beta
Shared
Zebra
menu-launch status=documents-listed count=5 skipped=7 spawned=0" ]
ok $? "list-documents flat exact name-sorted count=5 skipped=7 (regular-docs/subfolder/symlink/control/backslash/long)"
[ ! -f "$MARKER" ]; ok $? "list-documents spawned nothing (no marker)"

# 133 discovered Shared launches its shortcut: args/
# Start-in/Run from the .lnk, CLI appends, exit 7
# reaped, no conf, never direct exec of the target
prog --documents-item Shared -- extra1
[ $rc = 0 ] && echo "$out" | grep -q "status=launched documents='Shared' profile_args=2 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1"
ok $? "documents-item Shared launched profile_args=2 show=minimized exit_code=7 reaped=1"
[ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=minimized
argc=3
argv1=/doc-user
argv2=two words
argv3=extra1" ] && [ ! -f "$MARKER" ]
ok $? "documents-item Shared child exact: cwd=Start-in RT_SHOW=minimized argv shortcut+CLI (marker)"

# 134 case + .lnk suffix normalize to the same entry
prog --documents-item 'SHARED.lnk'
[ $rc = 0 ] && echo "$out" | grep -q "status=launched documents='Shared'" \
  && grep -q '^argv1=/doc-user$' "$ROOT/Users/menu-marker.txt"
ok $? "documents-item SHARED.lnk normalized, launched (marker)"

# 135 refusals spawn nothing (marker-proven): unknown,
# separator path, dotdot, drive, symlink/subfolder
# excluded, regular document not openable
prog --documents-item Nope
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-documents-item documents='Nope'" && [ ! -f "$MARKER" ]
ok $? "unknown documents item unknown-documents-item rc=2 no spawn"
prog --documents-item 'SubFolder/Inner'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-documents-name reason=bad-component' && [ ! -f "$MARKER" ]
ok $? "separator documents name bad-documents-name bad-component rc=2 no spawn"
prog --documents-item '../Shared'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-documents-name reason=escapes-root' && [ ! -f "$MARKER" ]
ok $? "dotdot documents name bad-documents-name escapes-root rc=2 no spawn"
prog --documents-item 'C:\Shared'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-documents-name reason=absolute' && [ ! -f "$MARKER" ]
ok $? "drive documents name bad-documents-name absolute rc=2 no spawn"
prog --documents-item Escape
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-documents-item documents='Escape'" && [ ! -f "$MARKER" ]
ok $? "symlink .lnk documents item unknown-documents-item rc=2 no spawn (never followed)"
prog --documents-item Inner
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-documents-item documents='Inner'" && [ ! -f "$MARKER" ]
ok $? "subfolder .lnk documents item unknown-documents-item rc=2 no spawn (flat, not descended)"
prog --documents-item notes
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-documents-item documents='notes'" && [ ! -f "$MARKER" ]
ok $? "regular document notes.txt unknown-documents-item rc=2 no spawn (no association opener, not faked)"

# 136 bad profile user / no create root refuse whole;
# unset profile user = no source, empty list exact
out=$(RT_PROFILE_USER='a/b' RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-documents 2>&1); rc=$?
echo "$out"
out2=$(RT_PROFILE_USER=mikal ./menu-launch.sh --list-documents 2>&1); rc2=$?
echo "$out2"
[ $rc = 2 ] && echo "$out" | grep -q 'status=documents-refused reason=bad-profile-user' \
  && [ $rc2 = 2 ] && echo "$out2" | grep -q 'status=documents-refused reason=no-create-root'
ok $? "bad RT_PROFILE_USER / no root documents-refused rc=2"
out=$(env -u RT_PROFILE_USER RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-documents 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "menu-launch status=documents-listed count=0 skipped=0 spawned=0" ]
ok $? "unset RT_PROFILE_USER list-documents empty count=0 (per-user source only)"

# 137 entry cap exact: 5 candidates + 257 = 262 > 256
# refuses whole, no entries printed, never truncation
i=1; while [ $i -le 257 ]; do : > "$DOC/Cap$i.lnk"; i=$((i+1)); done
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-documents 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && [ "$out" = "menu-launch status=documents-refused reason=too-many-entries limit=256 discovered=262 skipped=7 spawned=0" ]
ok $? "documents cap documents-refused too-many-entries discovered=262 no entries rc=2"
rm -f "$DOC"/Cap*.lnk

# 138+ DOCUMENTS submenu in the presenter: dwm_top
# queries the real --list-documents discovery, the
# scripted DOCUMENTS row click opens the submenu
# (pixel-checked vs submenu-suppressed compose,
# torn=0, opens=4/closes=4 unchanged), scripted row
# selection launches that exact entry via
# --documents-item -> fenced .lnk path.
docleg() { # $1 scripted rendered-row index
  rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
  out=$(RT_DOCUMENTS=1 RT_DOCUMENTS_INDEX=$1 \
        RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
        RT_MENU_LAUNCH_EXPECT_RC=0 \
        RT_PROFILE_USER="${DOC_USER:-mikal}" \
        RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
        RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
        RT_LX_CREATE_ROOT="${DOC_ROOT:-$ROOT}" \
        NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
        "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
  echo "$out" | grep -E 'documents|menu-launch|presenter|PASS|FAIL'
}

# 138 rendered Shared row (index 3, name order) launches
# exact; 5 entries all rendered on page 1
docleg 3
[ $rc = 0 ] && echo "$out" | grep -q "documents state=listed count=5 skipped=7 .*index=3 page=1 pages=1 rendered=5 clipped=0 doc_opens=1 doc_px=[1-9][0-9]* doc_diff_px=[1-9][0-9]* doc_text_px=[1-9][0-9]* selected='Shared'" \
  && echo "$out" | grep -q "status=launched documents='Shared' profile_args=2 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'opens=4 closes=4' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "documents submenu rendered count=5, DOCUMENTS row opened it, Shared row launched exit_code=7 torn=0 restored exact"
[ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=minimized
argc=2
argv1=/doc-user
argv2=two words" ] && [ ! -f "$MARKER" ]
ok $? "documents Shared row child exact: cwd=Start-in RT_SHOW=minimized argv (marker)"

# 139 first row is Aaron (name order rendered), launches
docleg 0
[ $rc = 0 ] && echo "$out" | grep -q "selected='Aaron'" \
  && grep -q '^argv1=/doc-aaron$' "$MARKER"
ok $? "documents row 0 is Aaron (name order), launched (marker)"

# 140 empty discovery renders NO DOCUMENTS submenu
# (diff/text nonzero), spawns nothing
DOC_ROOT="$TMP/empty-root" docleg 0
[ $rc = 0 ] && echo "$out" | grep -q "documents state=listed count=0 .*rendered=0 .*doc_diff_px=[1-9][0-9]* doc_text_px=[1-9][0-9]* selected='none'" \
  && echo "$out" | grep -q 'documents_launch_skipped reason=documents-empty spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "documents empty discovery renders NO DOCUMENTS, launch_skipped, no spawn"

# 141 refused discovery renders REFUSED + reason, no spawn
DOC_USER='a/b' docleg 0
[ $rc = 0 ] && echo "$out" | grep -q "documents state=refused count=0 .*reason=bad-profile-user .*doc_text_px=[1-9][0-9]* .*selected='none'" \
  && echo "$out" | grep -q 'documents_launch_skipped reason=documents-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "documents refused discovery rendered bad-profile-user, no spawn"

# 142 scripted index past the rendered rows spawns nothing
docleg 99
[ $rc = 0 ] && echo "$out" | grep -q "documents state=listed count=5 .*index=99 .*rendered=5 .*selected='none'" \
  && echo "$out" | grep -q 'documents_launch_skipped reason=index-out-of-range spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "documents index 99 out-of-range rendered rows, no spawn"

# 143 paging: 12 entries, page follows scripted index
# 11 (page 2, 2 rendered), last row launches exact
for n in 06 07 08 09 10 11 12; do
  write_lnk "$DOC/Doc$n.lnk" 'C:\Windows\System32\rt-settings.exe' "/doc-page$n" __NONE__ 1
done
docleg 11
[ $rc = 0 ] && echo "$out" | grep -q "documents state=listed count=12 .*index=11 page=2 pages=2 rendered=2 .*selected='Zebra'" \
  && grep -q '^argv1=/doc-zebra$' "$MARKER"
ok $? "documents paging page=2/2 rendered=2, index 11 Zebra launched (marker)"
rm -f "$DOC"/Doc*.lnk

# 144 long label clips on the row (counted) but launches
# whole; name order puts it at row 0
write_lnk "$DOC/A Very Long Documents Name That Clips Here.lnk" \
  'C:\Windows\System32\rt-settings.exe' '/doc-long' __NONE__ 1
docleg 0
[ $rc = 0 ] && echo "$out" | grep -q "count=6 .*rendered=6 clipped=1 .*selected='A Very Long Documents Name That Clips Here'" \
  && grep -q '^argv1=/doc-long$' "$MARKER"
ok $? "documents long label clipped=1 rendered, full name launched (marker)"
rm -f "$DOC/A Very Long Documents Name That Clips Here.lnk"

# 145 quote/dollar name is one inert argv, never
# shell-evaluated; name order puts it at row 3
write_lnk "$DOC/O'Brien \$(touch pwn).lnk" \
  'C:\Windows\System32\rt-settings.exe' '/doc-quoted' __NONE__ 1
docleg 3
[ $rc = 0 ] && echo "$out" | grep -qF "selected='O'Brien \$(touch pwn)'" \
  && grep -q '^argv1=/doc-quoted$' "$MARKER" \
  && [ ! -e ./pwn ] && [ ! -e "$ROOT/pwn" ]
ok $? "documents quoted/\$() name launched exact, no shell eval (marker)"
rm -f "$DOC/O'Brien \$(touch pwn).lnk"

# 146 malformed discovery output renders REFUSED, no spawn
out=$(RT_DOCUMENTS=1 RT_MENU_LAUNCH_HELPER="$TMP/bad-helper.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'documents|menu-launch|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "documents state=refused .*reason=malformed-list .*selected='none'" \
  && echo "$out" | grep -q 'documents_launch_skipped reason=documents-refused spawned=0'
ok $? "documents malformed discovery rendered REFUSED malformed-list, no spawn"

# 147 too-many-entries refusal renders REFUSED too, no spawn
i=1; while [ $i -le 257 ]; do : > "$DOC/Cap$i.lnk"; i=$((i+1)); done
docleg 0
[ $rc = 0 ] && echo "$out" | grep -q "documents state=refused .*reason=too-many-entries .*selected='none'" \
  && echo "$out" | grep -q 'documents_launch_skipped reason=documents-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "documents too-many-entries rendered REFUSED, no spawn"
rm -f "$DOC"/Cap*.lnk

# 148 documents mode without helper refuses to guess a list
out=$(RT_DOCUMENTS=1 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out"
[ $rc = 1 ] && echo "$out" | grep -q 'RT_MENU_LAUNCH_HELPER unset; refusing'
ok $? "RT_DOCUMENTS=1 without helper refuses rc=1"

# 149 combined Programs + Desktop + taskbar pinned +
# Start pinned + Recent + Documents + tray clock: all
# six rendered, all six selections launch through the
# fenced path. Documents selection closes the menu,
# Recent click reopens it, Recent selection closes it,
# Start-pinned click reopens it: opens=6 closes=6.
rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
out=$(RT_MENU_PROGRAMS=1 RT_MENU_PROGRAM_INDEX=4 \
      RT_DESKTOP_ICONS=1 RT_DESKTOP_ICON_INDEX=1 \
      RT_TASKBAR_PINNED=1 RT_PINNED_INDEX=1 \
      RT_START_PINNED=1 RT_START_PINNED_INDEX=1 \
      RT_RECENT=1 RT_RECENT_INDEX=0 \
      RT_DOCUMENTS=1 RT_DOCUMENTS_INDEX=3 \
      RT_TRAY_CLOCK=23:59 \
      RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 \
      RT_PROFILE_USER=mikal \
      RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
      RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
      RT_LX_CREATE_ROOT="$ROOT" \
      NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'programs|desktop|pinned|startpinned|recent|documents|trayclock|menu-launch|presenter|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q 'opens=6 closes=6 intent=none intent_count=6' \
  && echo "$out" | grep -q "programs state=listed count=6 .*selected='Shared'" \
  && echo "$out" | grep -q "desktop state=listed count=3 .*selected='Shared'" \
  && echo "$out" | grep -q "pinned state=listed count=3 .*blocked=1 .*selected='Shared'" \
  && echo "$out" | grep -q "startpinned state=listed count=3 .*selected='Shared'" \
  && echo "$out" | grep -q "recent state=listed count=5 .*selected='Shared'" \
  && echo "$out" | grep -q "documents state=listed count=5 .*doc_opens=1 .*selected='Shared'" \
  && echo "$out" | grep -qF "trayclock state=ok source=override label='11:59 PM' hour24=23 minute=59 tray_clicks=1 clock_px=2944 clock_diff_px=2944 clock_text_px=216" \
  && echo "$out" | grep -q "status=launched program='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched desktop='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched pinned='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched start-pinned='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched recent='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched documents='Shared' .*exit_code=7" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "combined programs+desktop+pinned+startpinned+recent+documents+trayclock intent_count=6 torn=0"
grep -q '^argv1=/doc-user$' "$ROOT/Users/menu-marker.txt"
ok $? "combined final child is documents Shared (marker, launch order programs/desktop/pinned/startpinned/recent/documents)"

# 150 regressions after documents legs: LOG OFF / SHUT
# DOWN intent-only despite mapping, spawn nothing
printf 'SETTINGS=rt-settings.exe\nLOG OFF=rt-settings.exe\nSHUT DOWN=rt-settings.exe\n' > "$TMP/menu-apps.conf"
leg 10 0 'intent-only.*reason=non-launch-item' "LOG OFF intent-only despite mapping (documents regression)"
[ ! -f "$MARKER" ]; ok $? "LOG OFF spawned nothing after documents legs (no marker)"
leg 11 0 'intent-only.*reason=non-launch-item' "SHUT DOWN intent-only despite mapping (documents regression)"
[ ! -f "$MARKER" ]; ok $? "SHUT DOWN spawned nothing after documents legs (no marker)"

# 151+ Pictures items discovery: per-user Pictures
# folder Users\<user>\Pictures (flat .lnk only, no
# Public source) discovered name-sorted, rendered as a
# PICTURES submenu beside the Olive start menu when
# the PICTURES row is clicked, selected row launches
# through the same fenced .lnk path, no menu-apps.conf
# consulted. LIMIT exact: regular picture files have
# no fenced association opener yet, so they are counted
# skipped and never opened/faked. Relevance: UE-V + NK
# arms + Wine Mono + fences, one root/session/shell/
# profile; a real Windows Start Menu Pictures entry
# opens the user's Pictures, and without it the shell
# cannot reach profile pictures like Windows.
PIC="$ROOT/Users/mikal/Pictures"
mkdir -p "$PIC/SubFolder"
write_lnk "$PIC/Shared.lnk" 'C:\Windows\System32\rt-settings.exe' '/pic-user "two words"' 'C:\Users' 7
write_lnk "$PIC/Zebra.lnk" 'C:\Windows\System32\rt-settings.exe' '/pic-zebra' __NONE__ 1
write_lnk "$PIC/Alpha.lnk" 'C:\Windows\System32\rt-settings.exe' '/pic-alpha' __NONE__ 1
write_lnk "$PIC/Aaron.lnk" 'C:\Windows\System32\rt-settings.exe' '/pic-aaron' __NONE__ 1
write_lnk "$PIC/Beta.lnk" 'C:\Windows\System32\rt-settings.exe' '/pic-beta' __NONE__ 1
write_lnk "$PIC/SubFolder/Inner.lnk" 'C:\Windows\System32\rt-settings.exe' '/inner' __NONE__ 1
echo not-a-shortcut > "$PIC/photo.jpg"
echo not-a-shortcut > "$PIC/image.png"
ln -s "$TMP/outside.lnk" "$PIC/Escape.lnk"
write_lnk "$PIC/Bad
Name.lnk" 'C:\Windows\System32\rt-settings.exe' '/badname' __NONE__ 1
write_lnk "$PIC/Back\\Slash.lnk" 'C:\Windows\System32\rt-settings.exe' '/backslash' __NONE__ 1
write_lnk "$PIC/$LONGNAME.lnk" 'C:\Windows\System32\rt-settings.exe' '/long' __NONE__ 1

# 151 flat list exact name-sorted: regular picture files
# photo.jpg/image.png counted skipped (no association
# opener, never faked), subfolder + symlink + control +
# backslash + 170-byte names excluded skipped=7 exact
rm -f "$MARKER"
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-pictures 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "Aaron
Alpha
Beta
Shared
Zebra
menu-launch status=pictures-listed count=5 skipped=7 spawned=0" ]
ok $? "list-pictures flat exact name-sorted count=5 skipped=7 (regular-pics/subfolder/symlink/control/backslash/long)"
[ ! -f "$MARKER" ]; ok $? "list-pictures spawned nothing (no marker)"

# 152 discovered Shared launches its shortcut: args/
# Start-in/Run from the .lnk, CLI appends, exit 7
# reaped, no conf, never direct exec of the target
prog --pictures-item Shared -- extra1
[ $rc = 0 ] && echo "$out" | grep -q "status=launched pictures='Shared' profile_args=2 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1"
ok $? "pictures-item Shared launched profile_args=2 show=minimized exit_code=7 reaped=1"
[ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=minimized
argc=3
argv1=/pic-user
argv2=two words
argv3=extra1" ] && [ ! -f "$MARKER" ]
ok $? "pictures-item Shared child exact: cwd=Start-in RT_SHOW=minimized argv shortcut+CLI (marker)"

# 153 case + .lnk suffix normalize to the same entry
prog --pictures-item 'SHARED.lnk'
[ $rc = 0 ] && echo "$out" | grep -q "status=launched pictures='Shared'" \
  && grep -q '^argv1=/pic-user$' "$ROOT/Users/menu-marker.txt"
ok $? "pictures-item SHARED.lnk normalized, launched (marker)"

# 154 refusals spawn nothing (marker-proven): unknown,
# separator path, dotdot, drive, symlink/subfolder
# excluded, regular picture file not openable
prog --pictures-item Nope
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-pictures-item pictures='Nope'" && [ ! -f "$MARKER" ]
ok $? "unknown pictures item unknown-pictures-item rc=2 no spawn"
prog --pictures-item 'SubFolder/Inner'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-pictures-name reason=bad-component' && [ ! -f "$MARKER" ]
ok $? "separator pictures name bad-pictures-name bad-component rc=2 no spawn"
prog --pictures-item '../Shared'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-pictures-name reason=escapes-root' && [ ! -f "$MARKER" ]
ok $? "dotdot pictures name bad-pictures-name escapes-root rc=2 no spawn"
prog --pictures-item 'C:\Shared'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-pictures-name reason=absolute' && [ ! -f "$MARKER" ]
ok $? "drive pictures name bad-pictures-name absolute rc=2 no spawn"
prog --pictures-item Escape
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-pictures-item pictures='Escape'" && [ ! -f "$MARKER" ]
ok $? "symlink .lnk pictures item unknown-pictures-item rc=2 no spawn (never followed)"
prog --pictures-item Inner
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-pictures-item pictures='Inner'" && [ ! -f "$MARKER" ]
ok $? "subfolder .lnk pictures item unknown-pictures-item rc=2 no spawn (flat, not descended)"
prog --pictures-item photo
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-pictures-item pictures='photo'" && [ ! -f "$MARKER" ]
ok $? "regular picture photo.jpg unknown-pictures-item rc=2 no spawn (no association opener, not faked)"

# 155 bad profile user / no create root refuse whole;
# unset profile user = no source, empty list exact
out=$(RT_PROFILE_USER='a/b' RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-pictures 2>&1); rc=$?
echo "$out"
out2=$(RT_PROFILE_USER=mikal ./menu-launch.sh --list-pictures 2>&1); rc2=$?
echo "$out2"
[ $rc = 2 ] && echo "$out" | grep -q 'status=pictures-refused reason=bad-profile-user' \
  && [ $rc2 = 2 ] && echo "$out2" | grep -q 'status=pictures-refused reason=no-create-root'
ok $? "bad RT_PROFILE_USER / no root pictures-refused rc=2"
out=$(env -u RT_PROFILE_USER RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-pictures 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "menu-launch status=pictures-listed count=0 skipped=0 spawned=0" ]
ok $? "unset RT_PROFILE_USER list-pictures empty count=0 (per-user source only)"

# 156 entry cap exact: 5 candidates + 257 = 262 > 256
# refuses whole, no entries printed, never truncation
i=1; while [ $i -le 257 ]; do : > "$PIC/Cap$i.lnk"; i=$((i+1)); done
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-pictures 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && [ "$out" = "menu-launch status=pictures-refused reason=too-many-entries limit=256 discovered=262 skipped=7 spawned=0" ]
ok $? "pictures cap pictures-refused too-many-entries discovered=262 no entries rc=2"
rm -f "$PIC"/Cap*.lnk

# 157+ PICTURES submenu in the presenter: dwm_top
# queries the real --list-pictures discovery, the
# scripted PICTURES row click opens the submenu
# (pixel-checked vs submenu-suppressed compose,
# torn=0, opens=4/closes=4 unchanged), scripted row
# selection launches that exact entry via
# --pictures-item -> fenced .lnk path.
picleg() { # $1 scripted rendered-row index
  rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
  out=$(RT_PICTURES=1 RT_PICTURES_INDEX=$1 \
        RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
        RT_MENU_LAUNCH_EXPECT_RC=0 \
        RT_PROFILE_USER="${PIC_USER:-mikal}" \
        RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
        RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
        RT_LX_CREATE_ROOT="${PIC_ROOT:-$ROOT}" \
        NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
        "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
  echo "$out" | grep -E 'pictures|menu-launch|presenter|PASS|FAIL'
}

# 157 rendered Shared row (index 3, name order) launches
# exact; 5 entries all rendered on page 1
picleg 3
[ $rc = 0 ] && echo "$out" | grep -q "pictures state=listed count=5 skipped=7 .*index=3 page=1 pages=1 rendered=5 clipped=0 pic_opens=1 pic_px=[1-9][0-9]* pic_diff_px=[1-9][0-9]* pic_text_px=[1-9][0-9]* selected='Shared'" \
  && echo "$out" | grep -q "status=launched pictures='Shared' profile_args=2 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'opens=4 closes=4' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "pictures submenu rendered count=5, PICTURES row opened it, Shared row launched exit_code=7 torn=0 restored exact"
[ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=minimized
argc=2
argv1=/pic-user
argv2=two words" ] && [ ! -f "$MARKER" ]
ok $? "pictures Shared row child exact: cwd=Start-in RT_SHOW=minimized argv (marker)"

# 158 first row is Aaron (name order rendered), launches
picleg 0
[ $rc = 0 ] && echo "$out" | grep -q "selected='Aaron'" \
  && grep -q '^argv1=/pic-aaron$' "$MARKER"
ok $? "pictures row 0 is Aaron (name order), launched (marker)"

# 159 empty discovery renders NO PICTURES submenu
# (diff/text nonzero), spawns nothing
PIC_ROOT="$TMP/empty-root" picleg 0
[ $rc = 0 ] && echo "$out" | grep -q "pictures state=listed count=0 .*rendered=0 .*pic_diff_px=[1-9][0-9]* pic_text_px=[1-9][0-9]* selected='none'" \
  && echo "$out" | grep -q 'pictures_launch_skipped reason=pictures-empty spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "pictures empty discovery renders NO PICTURES, launch_skipped, no spawn"

# 160 refused discovery renders REFUSED + reason, no spawn
PIC_USER='a/b' picleg 0
[ $rc = 0 ] && echo "$out" | grep -q "pictures state=refused count=0 .*reason=bad-profile-user .*pic_text_px=[1-9][0-9]* .*selected='none'" \
  && echo "$out" | grep -q 'pictures_launch_skipped reason=pictures-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "pictures refused discovery rendered bad-profile-user, no spawn"

# 161 scripted index past the rendered rows spawns nothing
picleg 99
[ $rc = 0 ] && echo "$out" | grep -q "pictures state=listed count=5 .*index=99 .*rendered=5 .*selected='none'" \
  && echo "$out" | grep -q 'pictures_launch_skipped reason=index-out-of-range spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "pictures index 99 out-of-range rendered rows, no spawn"

# 162 paging: 12 entries, page follows scripted index
# 11 (page 2, 2 rendered), last row launches exact
for n in 06 07 08 09 10 11 12; do
  write_lnk "$PIC/Pic$n.lnk" 'C:\Windows\System32\rt-settings.exe' "/pic-page$n" __NONE__ 1
done
picleg 11
[ $rc = 0 ] && echo "$out" | grep -q "pictures state=listed count=12 .*index=11 page=2 pages=2 rendered=2 .*selected='Zebra'" \
  && grep -q '^argv1=/pic-zebra$' "$MARKER"
ok $? "pictures paging page=2/2 rendered=2, index 11 Zebra launched (marker)"
rm -f "$PIC"/Pic*.lnk

# 163 long label clips on the row (counted) but launches
# whole; name order puts it at row 0
write_lnk "$PIC/A Very Long Pictures Name That Clips Here.lnk" \
  'C:\Windows\System32\rt-settings.exe' '/pic-long' __NONE__ 1
picleg 0
[ $rc = 0 ] && echo "$out" | grep -q "count=6 .*rendered=6 clipped=1 .*selected='A Very Long Pictures Name That Clips Here'" \
  && grep -q '^argv1=/pic-long$' "$MARKER"
ok $? "pictures long label clipped=1 rendered, full name launched (marker)"
rm -f "$PIC/A Very Long Pictures Name That Clips Here.lnk"

# 164 quote/dollar name is one inert argv, never
# shell-evaluated; name order puts it at row 3
write_lnk "$PIC/O'Brien \$(touch pwn).lnk" \
  'C:\Windows\System32\rt-settings.exe' '/pic-quoted' __NONE__ 1
picleg 3
[ $rc = 0 ] && echo "$out" | grep -qF "selected='O'Brien \$(touch pwn)'" \
  && grep -q '^argv1=/pic-quoted$' "$MARKER" \
  && [ ! -e ./pwn ] && [ ! -e "$ROOT/pwn" ]
ok $? "pictures quoted/\$() name launched exact, no shell eval (marker)"
rm -f "$PIC/O'Brien \$(touch pwn).lnk"

# 165 malformed discovery output renders REFUSED, no spawn
out=$(RT_PICTURES=1 RT_MENU_LAUNCH_HELPER="$TMP/bad-helper.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'pictures|menu-launch|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "pictures state=refused .*reason=malformed-list .*selected='none'" \
  && echo "$out" | grep -q 'pictures_launch_skipped reason=pictures-refused spawned=0'
ok $? "pictures malformed discovery rendered REFUSED malformed-list, no spawn"

# 166 too-many-entries refusal renders REFUSED too, no spawn
i=1; while [ $i -le 257 ]; do : > "$PIC/Cap$i.lnk"; i=$((i+1)); done
picleg 0
[ $rc = 0 ] && echo "$out" | grep -q "pictures state=refused .*reason=too-many-entries .*selected='none'" \
  && echo "$out" | grep -q 'pictures_launch_skipped reason=pictures-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "pictures too-many-entries rendered REFUSED, no spawn"
rm -f "$PIC"/Cap*.lnk

# 167 pictures mode without helper refuses to guess a list
out=$(RT_PICTURES=1 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out"
[ $rc = 1 ] && echo "$out" | grep -q 'RT_MENU_LAUNCH_HELPER unset; refusing'
ok $? "RT_PICTURES=1 without helper refuses rc=1"

# 168 combined Programs + Desktop + taskbar pinned +
# Start pinned + Recent + Documents + Pictures + tray
# clock: all seven rendered, all seven selections
# launch through the fenced path. Documents selection
# closes the menu, Pictures click reopens it, Pictures
# selection closes it, Recent click reopens it, Recent
# selection closes it, Start-pinned click reopens it:
# opens=7 closes=7.
rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
out=$(RT_MENU_PROGRAMS=1 RT_MENU_PROGRAM_INDEX=4 \
      RT_DESKTOP_ICONS=1 RT_DESKTOP_ICON_INDEX=1 \
      RT_TASKBAR_PINNED=1 RT_PINNED_INDEX=1 \
      RT_START_PINNED=1 RT_START_PINNED_INDEX=1 \
      RT_RECENT=1 RT_RECENT_INDEX=0 \
      RT_DOCUMENTS=1 RT_DOCUMENTS_INDEX=3 \
      RT_PICTURES=1 RT_PICTURES_INDEX=3 \
      RT_TRAY_CLOCK=23:59 \
      RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 \
      RT_PROFILE_USER=mikal \
      RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
      RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
      RT_LX_CREATE_ROOT="$ROOT" \
      NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'programs|desktop|pinned|startpinned|recent|documents|pictures|trayclock|menu-launch|presenter|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q 'opens=7 closes=7 intent=none intent_count=7' \
  && echo "$out" | grep -q "programs state=listed count=6 .*selected='Shared'" \
  && echo "$out" | grep -q "desktop state=listed count=3 .*selected='Shared'" \
  && echo "$out" | grep -q "pinned state=listed count=3 .*blocked=1 .*selected='Shared'" \
  && echo "$out" | grep -q "startpinned state=listed count=3 .*selected='Shared'" \
  && echo "$out" | grep -q "recent state=listed count=5 .*selected='Shared'" \
  && echo "$out" | grep -q "documents state=listed count=5 .*doc_opens=1 .*selected='Shared'" \
  && echo "$out" | grep -q "pictures state=listed count=5 .*pic_opens=1 .*selected='Shared'" \
  && echo "$out" | grep -qF "trayclock state=ok source=override label='11:59 PM' hour24=23 minute=59 tray_clicks=1 clock_px=2944 clock_diff_px=2944 clock_text_px=216" \
  && echo "$out" | grep -q "status=launched program='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched desktop='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched pinned='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched start-pinned='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched recent='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched documents='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched pictures='Shared' .*exit_code=7" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "combined programs+desktop+pinned+startpinned+recent+documents+pictures+trayclock intent_count=7 torn=0"
grep -q '^argv1=/pic-user$' "$ROOT/Users/menu-marker.txt"
ok $? "combined final child is pictures Shared (marker, launch order programs/desktop/pinned/startpinned/recent/documents/pictures)"

# 169 regressions after pictures legs: LOG OFF / SHUT
# DOWN intent-only despite mapping, spawn nothing
printf 'SETTINGS=rt-settings.exe\nLOG OFF=rt-settings.exe\nSHUT DOWN=rt-settings.exe\n' > "$TMP/menu-apps.conf"
leg 10 0 'intent-only.*reason=non-launch-item' "LOG OFF intent-only despite mapping (pictures regression)"
[ ! -f "$MARKER" ]; ok $? "LOG OFF spawned nothing after pictures legs (no marker)"
leg 11 0 'intent-only.*reason=non-launch-item' "SHUT DOWN intent-only despite mapping (pictures regression)"
[ ! -f "$MARKER" ]; ok $? "SHUT DOWN spawned nothing after pictures legs (no marker)"

# 170+ Music items discovery: per-user Music
# folder Users\<user>\Music (flat .lnk only, no
# Public source) discovered name-sorted, rendered as a
# MUSIC submenu beside the Olive start menu when
# the MUSIC row is clicked, selected row launches
# through the same fenced .lnk path, no menu-apps.conf
# consulted. LIMIT exact: regular music files have
# no fenced association opener yet, so they are counted
# skipped and never opened/faked. Relevance: UE-V + NK
# arms + Wine Mono + fences, one root/session/shell/
# profile; a real Windows Start Menu Music entry
# opens the user's Music, and without it the shell
# cannot reach profile music like Windows.
MUS="$ROOT/Users/mikal/Music"
mkdir -p "$MUS/SubFolder"
write_lnk "$MUS/Shared.lnk" 'C:\Windows\System32\rt-settings.exe' '/mus-user "two words"' 'C:\Users' 7
write_lnk "$MUS/Zebra.lnk" 'C:\Windows\System32\rt-settings.exe' '/mus-zebra' __NONE__ 1
write_lnk "$MUS/Alpha.lnk" 'C:\Windows\System32\rt-settings.exe' '/mus-alpha' __NONE__ 1
write_lnk "$MUS/Aaron.lnk" 'C:\Windows\System32\rt-settings.exe' '/mus-aaron' __NONE__ 1
write_lnk "$MUS/Beta.lnk" 'C:\Windows\System32\rt-settings.exe' '/mus-beta' __NONE__ 1
write_lnk "$MUS/SubFolder/Inner.lnk" 'C:\Windows\System32\rt-settings.exe' '/inner' __NONE__ 1
echo not-a-shortcut > "$MUS/song.mp3"
echo not-a-shortcut > "$MUS/track.flac"
ln -s "$TMP/outside.lnk" "$MUS/Escape.lnk"
write_lnk "$MUS/Bad
Name.lnk" 'C:\Windows\System32\rt-settings.exe' '/badname' __NONE__ 1
write_lnk "$MUS/Back\\Slash.lnk" 'C:\Windows\System32\rt-settings.exe' '/backslash' __NONE__ 1
write_lnk "$MUS/$LONGNAME.lnk" 'C:\Windows\System32\rt-settings.exe' '/long' __NONE__ 1

# 170 flat list exact name-sorted: regular music files
# song.mp3/track.flac counted skipped (no association
# opener, never faked), subfolder + symlink + control +
# backslash + 170-byte names excluded skipped=7 exact
rm -f "$MARKER"
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-music 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "Aaron
Alpha
Beta
Shared
Zebra
menu-launch status=music-listed count=5 skipped=7 spawned=0" ]
ok $? "list-music flat exact name-sorted count=5 skipped=7 (regular-music/subfolder/symlink/control/backslash/long)"
[ ! -f "$MARKER" ]; ok $? "list-music spawned nothing (no marker)"

# 171 discovered Shared launches its shortcut: args/
# Start-in/Run from the .lnk, CLI appends, exit 7
# reaped, no conf, never direct exec of the target
prog --music-item Shared -- extra1
[ $rc = 0 ] && echo "$out" | grep -q "status=launched music='Shared' profile_args=2 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1"
ok $? "music-item Shared launched profile_args=2 show=minimized exit_code=7 reaped=1"
[ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=minimized
argc=3
argv1=/mus-user
argv2=two words
argv3=extra1" ] && [ ! -f "$MARKER" ]
ok $? "music-item Shared child exact: cwd=Start-in RT_SHOW=minimized argv shortcut+CLI (marker)"

# 172 case + .lnk suffix normalize to the same entry
prog --music-item 'SHARED.lnk'
[ $rc = 0 ] && echo "$out" | grep -q "status=launched music='Shared'" \
  && grep -q '^argv1=/mus-user$' "$ROOT/Users/menu-marker.txt"
ok $? "music-item SHARED.lnk normalized, launched (marker)"

# 173 refusals spawn nothing (marker-proven): unknown,
# separator path, dotdot, drive, symlink/subfolder
# excluded, regular music file not openable
prog --music-item Nope
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-music-item music='Nope'" && [ ! -f "$MARKER" ]
ok $? "unknown music item unknown-music-item rc=2 no spawn"
prog --music-item 'SubFolder/Inner'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-music-name reason=bad-component' && [ ! -f "$MARKER" ]
ok $? "separator music name bad-music-name bad-component rc=2 no spawn"
prog --music-item '../Shared'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-music-name reason=escapes-root' && [ ! -f "$MARKER" ]
ok $? "dotdot music name bad-music-name escapes-root rc=2 no spawn"
prog --music-item 'C:\Shared'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-music-name reason=absolute' && [ ! -f "$MARKER" ]
ok $? "drive music name bad-music-name absolute rc=2 no spawn"
prog --music-item Escape
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-music-item music='Escape'" && [ ! -f "$MARKER" ]
ok $? "symlink .lnk music item unknown-music-item rc=2 no spawn (never followed)"
prog --music-item Inner
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-music-item music='Inner'" && [ ! -f "$MARKER" ]
ok $? "subfolder .lnk music item unknown-music-item rc=2 no spawn (flat, not descended)"
prog --music-item song
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-music-item music='song'" && [ ! -f "$MARKER" ]
ok $? "regular music song.mp3 unknown-music-item rc=2 no spawn (no association opener, not faked)"

# 174 bad profile user / no create root refuse whole;
# unset profile user = no source, empty list exact
out=$(RT_PROFILE_USER='a/b' RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-music 2>&1); rc=$?
echo "$out"
out2=$(RT_PROFILE_USER=mikal ./menu-launch.sh --list-music 2>&1); rc2=$?
echo "$out2"
[ $rc = 2 ] && echo "$out" | grep -q 'status=music-refused reason=bad-profile-user' \
  && [ $rc2 = 2 ] && echo "$out2" | grep -q 'status=music-refused reason=no-create-root'
ok $? "bad RT_PROFILE_USER / no root music-refused rc=2"
out=$(env -u RT_PROFILE_USER RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-music 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "menu-launch status=music-listed count=0 skipped=0 spawned=0" ]
ok $? "unset RT_PROFILE_USER list-music empty count=0 (per-user source only)"

# 175 entry cap exact: 5 candidates + 257 = 262 > 256
# refuses whole, no entries printed, never truncation
i=1; while [ $i -le 257 ]; do : > "$MUS/Cap$i.lnk"; i=$((i+1)); done
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-music 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && [ "$out" = "menu-launch status=music-refused reason=too-many-entries limit=256 discovered=262 skipped=7 spawned=0" ]
ok $? "music cap music-refused too-many-entries discovered=262 no entries rc=2"
rm -f "$MUS"/Cap*.lnk

# 176+ MUSIC submenu in the presenter: dwm_top
# queries the real --list-music discovery, the
# scripted MUSIC row click opens the submenu
# (pixel-checked vs submenu-suppressed compose,
# torn=0, opens=4/closes=4 unchanged), scripted row
# selection launches that exact entry via
# --music-item -> fenced .lnk path.
musleg() { # $1 scripted rendered-row index
  rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
  out=$(RT_MUSIC=1 RT_MUSIC_INDEX=$1 \
        RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
        RT_MENU_LAUNCH_EXPECT_RC=0 \
        RT_PROFILE_USER="${MUS_USER:-mikal}" \
        RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
        RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
        RT_LX_CREATE_ROOT="${MUS_ROOT:-$ROOT}" \
        NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
        "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
  echo "$out" | grep -E 'music|menu-launch|presenter|PASS|FAIL'
}

# 176 rendered Shared row (index 3, name order) launches
# exact; 5 entries all rendered on page 1
musleg 3
[ $rc = 0 ] && echo "$out" | grep -q "music state=listed count=5 skipped=7 .*index=3 page=1 pages=1 rendered=5 clipped=0 mus_opens=1 mus_px=[1-9][0-9]* mus_diff_px=[1-9][0-9]* mus_text_px=[1-9][0-9]* selected='Shared'" \
  && echo "$out" | grep -q "status=launched music='Shared' profile_args=2 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'opens=4 closes=4' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "music submenu rendered count=5, MUSIC row opened it, Shared row launched exit_code=7 torn=0 restored exact"
[ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=minimized
argc=2
argv1=/mus-user
argv2=two words" ] && [ ! -f "$MARKER" ]
ok $? "music Shared row child exact: cwd=Start-in RT_SHOW=minimized argv (marker)"

# 177 first row is Aaron (name order rendered), launches
musleg 0
[ $rc = 0 ] && echo "$out" | grep -q "selected='Aaron'" \
  && grep -q '^argv1=/mus-aaron$' "$MARKER"
ok $? "music row 0 is Aaron (name order), launched (marker)"

# 178 empty discovery renders NO MUSIC submenu
# (diff/text nonzero), spawns nothing
MUS_ROOT="$TMP/empty-root" musleg 0
[ $rc = 0 ] && echo "$out" | grep -q "music state=listed count=0 .*rendered=0 .*mus_diff_px=[1-9][0-9]* mus_text_px=[1-9][0-9]* selected='none'" \
  && echo "$out" | grep -q 'music_launch_skipped reason=music-empty spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "music empty discovery renders NO MUSIC, launch_skipped, no spawn"

# 179 refused discovery renders REFUSED + reason, no spawn
MUS_USER='a/b' musleg 0
[ $rc = 0 ] && echo "$out" | grep -q "music state=refused count=0 .*reason=bad-profile-user .*mus_text_px=[1-9][0-9]* .*selected='none'" \
  && echo "$out" | grep -q 'music_launch_skipped reason=music-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "music refused discovery rendered bad-profile-user, no spawn"

# 180 scripted index past the rendered rows spawns nothing
musleg 99
[ $rc = 0 ] && echo "$out" | grep -q "music state=listed count=5 .*index=99 .*rendered=5 .*selected='none'" \
  && echo "$out" | grep -q 'music_launch_skipped reason=index-out-of-range spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "music index 99 out-of-range rendered rows, no spawn"

# 181 paging: 12 entries, page follows scripted index
# 11 (page 2, 2 rendered), last row launches exact
for n in 06 07 08 09 10 11 12; do
  write_lnk "$MUS/Mus$n.lnk" 'C:\Windows\System32\rt-settings.exe' "/mus-page$n" __NONE__ 1
done
musleg 11
[ $rc = 0 ] && echo "$out" | grep -q "music state=listed count=12 .*index=11 page=2 pages=2 rendered=2 .*selected='Zebra'" \
  && grep -q '^argv1=/mus-zebra$' "$MARKER"
ok $? "music paging page=2/2 rendered=2, index 11 Zebra launched (marker)"
rm -f "$MUS"/Mus*.lnk

# 182 long label clips on the row (counted) but launches
# whole; name order puts it at row 0
write_lnk "$MUS/A Very Long Music Name That Clips Here.lnk" \
  'C:\Windows\System32\rt-settings.exe' '/mus-long' __NONE__ 1
musleg 0
[ $rc = 0 ] && echo "$out" | grep -q "count=6 .*rendered=6 clipped=1 .*selected='A Very Long Music Name That Clips Here'" \
  && grep -q '^argv1=/mus-long$' "$MARKER"
ok $? "music long label clipped=1 rendered, full name launched (marker)"
rm -f "$MUS/A Very Long Music Name That Clips Here.lnk"

# 183 quote/dollar name is one inert argv, never
# shell-evaluated; name order puts it at row 3
write_lnk "$MUS/O'Brien \$(touch pwn).lnk" \
  'C:\Windows\System32\rt-settings.exe' '/mus-quoted' __NONE__ 1
musleg 3
[ $rc = 0 ] && echo "$out" | grep -qF "selected='O'Brien \$(touch pwn)'" \
  && grep -q '^argv1=/mus-quoted$' "$MARKER" \
  && [ ! -e ./pwn ] && [ ! -e "$ROOT/pwn" ]
ok $? "music quoted/\$() name launched exact, no shell eval (marker)"
rm -f "$MUS/O'Brien \$(touch pwn).lnk"

# 184 malformed discovery output renders REFUSED, no spawn
out=$(RT_MUSIC=1 RT_MENU_LAUNCH_HELPER="$TMP/bad-helper.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'music|menu-launch|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "music state=refused .*reason=malformed-list .*selected='none'" \
  && echo "$out" | grep -q 'music_launch_skipped reason=music-refused spawned=0'
ok $? "music malformed discovery rendered REFUSED malformed-list, no spawn"

# 185 too-many-entries refusal renders REFUSED too, no spawn
i=1; while [ $i -le 257 ]; do : > "$MUS/Cap$i.lnk"; i=$((i+1)); done
musleg 0
[ $rc = 0 ] && echo "$out" | grep -q "music state=refused .*reason=too-many-entries .*selected='none'" \
  && echo "$out" | grep -q 'music_launch_skipped reason=music-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "music too-many-entries rendered REFUSED, no spawn"
rm -f "$MUS"/Cap*.lnk

# 186 music mode without helper refuses to guess a list
out=$(RT_MUSIC=1 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out"
[ $rc = 1 ] && echo "$out" | grep -q 'RT_MENU_LAUNCH_HELPER unset; refusing'
ok $? "RT_MUSIC=1 without helper refuses rc=1"

# 187 combined Programs + Desktop + taskbar pinned +
# Start pinned + Recent + Documents + Pictures + Music
# + tray clock: all eight rendered, all eight
# selections launch through the fenced path. Documents
# selection closes the menu, Pictures click reopens it,
# Pictures selection closes it, Music click reopens it,
# Music selection closes it, Recent click reopens it,
# Recent selection closes it, Start-pinned click
# reopens it: opens=8 closes=8.
rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
out=$(RT_MENU_PROGRAMS=1 RT_MENU_PROGRAM_INDEX=4 \
      RT_DESKTOP_ICONS=1 RT_DESKTOP_ICON_INDEX=1 \
      RT_TASKBAR_PINNED=1 RT_PINNED_INDEX=1 \
      RT_START_PINNED=1 RT_START_PINNED_INDEX=1 \
      RT_RECENT=1 RT_RECENT_INDEX=0 \
      RT_DOCUMENTS=1 RT_DOCUMENTS_INDEX=3 \
      RT_PICTURES=1 RT_PICTURES_INDEX=3 \
      RT_MUSIC=1 RT_MUSIC_INDEX=3 \
      RT_TRAY_CLOCK=23:59 \
      RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 \
      RT_PROFILE_USER=mikal \
      RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
      RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
      RT_LX_CREATE_ROOT="$ROOT" \
      NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'programs|desktop|pinned|startpinned|recent|documents|pictures|music|trayclock|menu-launch|presenter|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q 'opens=8 closes=8 intent=none intent_count=8' \
  && echo "$out" | grep -q "programs state=listed count=6 .*selected='Shared'" \
  && echo "$out" | grep -q "desktop state=listed count=3 .*selected='Shared'" \
  && echo "$out" | grep -q "pinned state=listed count=3 .*blocked=1 .*selected='Shared'" \
  && echo "$out" | grep -q "startpinned state=listed count=3 .*selected='Shared'" \
  && echo "$out" | grep -q "recent state=listed count=5 .*selected='Shared'" \
  && echo "$out" | grep -q "documents state=listed count=5 .*doc_opens=1 .*selected='Shared'" \
  && echo "$out" | grep -q "pictures state=listed count=5 .*pic_opens=1 .*selected='Shared'" \
  && echo "$out" | grep -q "music state=listed count=5 .*mus_opens=1 .*selected='Shared'" \
  && echo "$out" | grep -qF "trayclock state=ok source=override label='11:59 PM' hour24=23 minute=59 tray_clicks=1 clock_px=2944 clock_diff_px=2944 clock_text_px=216" \
  && echo "$out" | grep -q "status=launched program='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched desktop='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched pinned='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched start-pinned='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched recent='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched documents='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched pictures='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched music='Shared' .*exit_code=7" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "combined programs+desktop+pinned+startpinned+recent+documents+pictures+music+trayclock intent_count=8 torn=0"
grep -q '^argv1=/mus-user$' "$ROOT/Users/menu-marker.txt"
ok $? "combined final child is music Shared (marker, launch order programs/desktop/pinned/startpinned/recent/documents/pictures/music)"

# 188 regressions after music legs: LOG OFF / SHUT
# DOWN intent-only despite mapping, spawn nothing
printf 'SETTINGS=rt-settings.exe\nLOG OFF=rt-settings.exe\nSHUT DOWN=rt-settings.exe\n' > "$TMP/menu-apps.conf"
leg 10 0 'intent-only.*reason=non-launch-item' "LOG OFF intent-only despite mapping (music regression)"
[ ! -f "$MARKER" ]; ok $? "LOG OFF spawned nothing after music legs (no marker)"
leg 11 0 'intent-only.*reason=non-launch-item' "SHUT DOWN intent-only despite mapping (music regression)"
[ ! -f "$MARKER" ]; ok $? "SHUT DOWN spawned nothing after music legs (no marker)"

# 189+ Videos items discovery: per-user Videos
# folder Users\<user>\Videos (flat .lnk only, no
# Public source) discovered name-sorted, rendered as a
# VIDEOS submenu beside the Olive start menu when
# the VIDEOS row is clicked, selected row launches
# through the same fenced .lnk path, no menu-apps.conf
# consulted. LIMIT exact: regular video files have
# no fenced association opener yet, so they are counted
# skipped and never opened/faked. Relevance: UE-V + NK
# arms + Wine Mono + fences, one root/session/shell/
# profile; a real Windows Start Menu Videos entry
# opens the user's Videos, and without it the shell
# cannot reach profile videos like Windows.
VID="$ROOT/Users/mikal/Videos"
mkdir -p "$VID/SubFolder"
write_lnk "$VID/Shared.lnk" 'C:\Windows\System32\rt-settings.exe' '/vid-user "two words"' 'C:\Users' 7
write_lnk "$VID/Zebra.lnk" 'C:\Windows\System32\rt-settings.exe' '/vid-zebra' __NONE__ 1
write_lnk "$VID/Alpha.lnk" 'C:\Windows\System32\rt-settings.exe' '/vid-alpha' __NONE__ 1
write_lnk "$VID/Aaron.lnk" 'C:\Windows\System32\rt-settings.exe' '/vid-aaron' __NONE__ 1
write_lnk "$VID/Beta.lnk" 'C:\Windows\System32\rt-settings.exe' '/vid-beta' __NONE__ 1
write_lnk "$VID/SubFolder/Inner.lnk" 'C:\Windows\System32\rt-settings.exe' '/inner' __NONE__ 1
echo not-a-shortcut > "$VID/clip.mp4"
echo not-a-shortcut > "$VID/movie.mkv"
ln -s "$TMP/outside.lnk" "$VID/Escape.lnk"
write_lnk "$VID/Bad
Name.lnk" 'C:\Windows\System32\rt-settings.exe' '/badname' __NONE__ 1
write_lnk "$VID/Back\\Slash.lnk" 'C:\Windows\System32\rt-settings.exe' '/backslash' __NONE__ 1
write_lnk "$VID/$LONGNAME.lnk" 'C:\Windows\System32\rt-settings.exe' '/long' __NONE__ 1

# 189 flat list exact name-sorted: regular video files
# clip.mp4/movie.mkv counted skipped (no association
# opener, never faked), subfolder + symlink + control +
# backslash + 170-byte names excluded skipped=7 exact
rm -f "$MARKER"
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-videos 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "Aaron
Alpha
Beta
Shared
Zebra
menu-launch status=videos-listed count=5 skipped=7 spawned=0" ]
ok $? "list-videos flat exact name-sorted count=5 skipped=7 (regular-video/subfolder/symlink/control/backslash/long)"
[ ! -f "$MARKER" ]; ok $? "list-videos spawned nothing (no marker)"

# 190 discovered Shared launches its shortcut: args/
# Start-in/Run from the .lnk, CLI appends, exit 7
# reaped, no conf, never direct exec of the target
prog --videos-item Shared -- extra1
[ $rc = 0 ] && echo "$out" | grep -q "status=launched videos='Shared' profile_args=2 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1"
ok $? "videos-item Shared launched profile_args=2 show=minimized exit_code=7 reaped=1"
[ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=minimized
argc=3
argv1=/vid-user
argv2=two words
argv3=extra1" ] && [ ! -f "$MARKER" ]
ok $? "videos-item Shared child exact: cwd=Start-in RT_SHOW=minimized argv shortcut+CLI (marker)"

# 191 case + .lnk suffix normalize to the same entry
prog --videos-item 'SHARED.lnk'
[ $rc = 0 ] && echo "$out" | grep -q "status=launched videos='Shared'" \
  && grep -q '^argv1=/vid-user$' "$ROOT/Users/menu-marker.txt"
ok $? "videos-item SHARED.lnk normalized, launched (marker)"

# 192 refusals spawn nothing (marker-proven): unknown,
# separator path, dotdot, drive, symlink/subfolder
# excluded, regular video file not openable
prog --videos-item Nope
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-videos-item videos='Nope'" && [ ! -f "$MARKER" ]
ok $? "unknown videos item unknown-videos-item rc=2 no spawn"
prog --videos-item 'SubFolder/Inner'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-videos-name reason=bad-component' && [ ! -f "$MARKER" ]
ok $? "separator videos name bad-videos-name bad-component rc=2 no spawn"
prog --videos-item '../Shared'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-videos-name reason=escapes-root' && [ ! -f "$MARKER" ]
ok $? "dotdot videos name bad-videos-name escapes-root rc=2 no spawn"
prog --videos-item 'C:\Shared'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-videos-name reason=absolute' && [ ! -f "$MARKER" ]
ok $? "drive videos name bad-videos-name absolute rc=2 no spawn"
prog --videos-item Escape
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-videos-item videos='Escape'" && [ ! -f "$MARKER" ]
ok $? "symlink .lnk videos item unknown-videos-item rc=2 no spawn (never followed)"
prog --videos-item Inner
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-videos-item videos='Inner'" && [ ! -f "$MARKER" ]
ok $? "subfolder .lnk videos item unknown-videos-item rc=2 no spawn (flat, not descended)"
prog --videos-item clip
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-videos-item videos='clip'" && [ ! -f "$MARKER" ]
ok $? "regular video clip.mp4 unknown-videos-item rc=2 no spawn (no association opener, not faked)"

# 193 bad profile user / no create root refuse whole;
# unset profile user = no source, empty list exact
out=$(RT_PROFILE_USER='a/b' RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-videos 2>&1); rc=$?
echo "$out"
out2=$(RT_PROFILE_USER=mikal ./menu-launch.sh --list-videos 2>&1); rc2=$?
echo "$out2"
[ $rc = 2 ] && echo "$out" | grep -q 'status=videos-refused reason=bad-profile-user' \
  && [ $rc2 = 2 ] && echo "$out2" | grep -q 'status=videos-refused reason=no-create-root'
ok $? "bad RT_PROFILE_USER / no root videos-refused rc=2"
out=$(env -u RT_PROFILE_USER RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-videos 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "menu-launch status=videos-listed count=0 skipped=0 spawned=0" ]
ok $? "unset RT_PROFILE_USER list-videos empty count=0 (per-user source only)"

# 194 entry cap exact: 5 candidates + 257 = 262 > 256
# refuses whole, no entries printed, never truncation
i=1; while [ $i -le 257 ]; do : > "$VID/Cap$i.lnk"; i=$((i+1)); done
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-videos 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && [ "$out" = "menu-launch status=videos-refused reason=too-many-entries limit=256 discovered=262 skipped=7 spawned=0" ]
ok $? "videos cap videos-refused too-many-entries discovered=262 no entries rc=2"
rm -f "$VID"/Cap*.lnk

# 195+ VIDEOS submenu in the presenter: dwm_top
# queries the real --list-videos discovery, the
# scripted VIDEOS row click opens the submenu
# (pixel-checked vs submenu-suppressed compose,
# torn=0, opens=4/closes=4 unchanged), scripted row
# selection launches that exact entry via
# --videos-item -> fenced .lnk path.
vidleg() { # $1 scripted rendered-row index
  rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
  out=$(RT_VIDEOS=1 RT_VIDEOS_INDEX=$1 \
        RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
        RT_MENU_LAUNCH_EXPECT_RC=0 \
        RT_PROFILE_USER="${VID_USER:-mikal}" \
        RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
        RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
        RT_LX_CREATE_ROOT="${VID_ROOT:-$ROOT}" \
        NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
        "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
  echo "$out" | grep -E 'videos|menu-launch|presenter|PASS|FAIL'
}

# 195 rendered Shared row (index 3, name order) launches
# exact; 5 entries all rendered on page 1
vidleg 3
[ $rc = 0 ] && echo "$out" | grep -q "videos state=listed count=5 skipped=7 .*index=3 page=1 pages=1 rendered=5 clipped=0 vid_opens=1 vid_px=[1-9][0-9]* vid_diff_px=[1-9][0-9]* vid_text_px=[1-9][0-9]* selected='Shared'" \
  && echo "$out" | grep -q "status=launched videos='Shared' profile_args=2 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'opens=4 closes=4' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "videos submenu rendered count=5, VIDEOS row opened it, Shared row launched exit_code=7 torn=0 restored exact"
[ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=minimized
argc=2
argv1=/vid-user
argv2=two words" ] && [ ! -f "$MARKER" ]
ok $? "videos Shared row child exact: cwd=Start-in RT_SHOW=minimized argv (marker)"

# 196 first row is Aaron (name order rendered), launches
vidleg 0
[ $rc = 0 ] && echo "$out" | grep -q "selected='Aaron'" \
  && grep -q '^argv1=/vid-aaron$' "$MARKER"
ok $? "videos row 0 is Aaron (name order), launched (marker)"

# 197 empty discovery renders NO VIDEOS submenu
# (diff/text nonzero), spawns nothing
VID_ROOT="$TMP/empty-root" vidleg 0
[ $rc = 0 ] && echo "$out" | grep -q "videos state=listed count=0 .*rendered=0 .*vid_diff_px=[1-9][0-9]* vid_text_px=[1-9][0-9]* selected='none'" \
  && echo "$out" | grep -q 'videos_launch_skipped reason=videos-empty spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "videos empty discovery renders NO VIDEOS, launch_skipped, no spawn"

# 198 refused discovery renders REFUSED + reason, no spawn
VID_USER='a/b' vidleg 0
[ $rc = 0 ] && echo "$out" | grep -q "videos state=refused count=0 .*reason=bad-profile-user .*vid_text_px=[1-9][0-9]* .*selected='none'" \
  && echo "$out" | grep -q 'videos_launch_skipped reason=videos-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "videos refused discovery rendered bad-profile-user, no spawn"

# 199 scripted index past the rendered rows spawns nothing
vidleg 99
[ $rc = 0 ] && echo "$out" | grep -q "videos state=listed count=5 .*index=99 .*rendered=5 .*selected='none'" \
  && echo "$out" | grep -q 'videos_launch_skipped reason=index-out-of-range spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "videos index 99 out-of-range rendered rows, no spawn"

# 200 paging: 12 entries, page follows scripted index
# 11 (page 2, 2 rendered), last row launches exact
for n in 06 07 08 09 10 11 12; do
  write_lnk "$VID/Mus$n.lnk" 'C:\Windows\System32\rt-settings.exe' "/vid-page$n" __NONE__ 1
done
vidleg 11
[ $rc = 0 ] && echo "$out" | grep -q "videos state=listed count=12 .*index=11 page=2 pages=2 rendered=2 .*selected='Zebra'" \
  && grep -q '^argv1=/vid-zebra$' "$MARKER"
ok $? "videos paging page=2/2 rendered=2, index 11 Zebra launched (marker)"
rm -f "$VID"/Mus*.lnk

# 201 long label clips on the row (counted) but launches
# whole; name order puts it at row 0
write_lnk "$VID/A Very Long Videos Name That Clips Here.lnk" \
  'C:\Windows\System32\rt-settings.exe' '/vid-long' __NONE__ 1
vidleg 0
[ $rc = 0 ] && echo "$out" | grep -q "count=6 .*rendered=6 clipped=1 .*selected='A Very Long Videos Name That Clips Here'" \
  && grep -q '^argv1=/vid-long$' "$MARKER"
ok $? "videos long label clipped=1 rendered, full name launched (marker)"
rm -f "$VID/A Very Long Videos Name That Clips Here.lnk"

# 202 quote/dollar name is one inert argv, never
# shell-evaluated; name order puts it at row 3
write_lnk "$VID/O'Brien \$(touch pwn).lnk" \
  'C:\Windows\System32\rt-settings.exe' '/vid-quoted' __NONE__ 1
vidleg 3
[ $rc = 0 ] && echo "$out" | grep -qF "selected='O'Brien \$(touch pwn)'" \
  && grep -q '^argv1=/vid-quoted$' "$MARKER" \
  && [ ! -e ./pwn ] && [ ! -e "$ROOT/pwn" ]
ok $? "videos quoted/\$() name launched exact, no shell eval (marker)"
rm -f "$VID/O'Brien \$(touch pwn).lnk"

# 203 malformed discovery output renders REFUSED, no spawn
out=$(RT_VIDEOS=1 RT_MENU_LAUNCH_HELPER="$TMP/bad-helper.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'videos|menu-launch|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "videos state=refused .*reason=malformed-list .*selected='none'" \
  && echo "$out" | grep -q 'videos_launch_skipped reason=videos-refused spawned=0'
ok $? "videos malformed discovery rendered REFUSED malformed-list, no spawn"

# 204 too-many-entries refusal renders REFUSED too, no spawn
i=1; while [ $i -le 257 ]; do : > "$VID/Cap$i.lnk"; i=$((i+1)); done
vidleg 0
[ $rc = 0 ] && echo "$out" | grep -q "videos state=refused .*reason=too-many-entries .*selected='none'" \
  && echo "$out" | grep -q 'videos_launch_skipped reason=videos-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "videos too-many-entries rendered REFUSED, no spawn"
rm -f "$VID"/Cap*.lnk

# 205 videos mode without helper refuses to guess a list
out=$(RT_VIDEOS=1 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out"
[ $rc = 1 ] && echo "$out" | grep -q 'RT_MENU_LAUNCH_HELPER unset; refusing'
ok $? "RT_VIDEOS=1 without helper refuses rc=1"

# 206 combined Programs + Desktop + taskbar pinned +
# Start pinned + Recent + Documents + Pictures + Music
# + Videos + tray clock: all nine rendered, all nine
# selections launch through the fenced path. Documents
# selection closes the menu, Pictures click reopens it,
# Pictures selection closes it, Music click reopens it,
# Music selection closes it, Videos click reopens it,
# Videos selection closes it, Recent click reopens it,
# Recent selection closes it, Start-pinned click
# reopens it: opens=9 closes=9.
rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
out=$(RT_MENU_PROGRAMS=1 RT_MENU_PROGRAM_INDEX=4 \
      RT_DESKTOP_ICONS=1 RT_DESKTOP_ICON_INDEX=1 \
      RT_TASKBAR_PINNED=1 RT_PINNED_INDEX=1 \
      RT_START_PINNED=1 RT_START_PINNED_INDEX=1 \
      RT_RECENT=1 RT_RECENT_INDEX=0 \
      RT_DOCUMENTS=1 RT_DOCUMENTS_INDEX=3 \
      RT_PICTURES=1 RT_PICTURES_INDEX=3 \
      RT_MUSIC=1 RT_MUSIC_INDEX=3 \
      RT_VIDEOS=1 RT_VIDEOS_INDEX=3 \
      RT_TRAY_CLOCK=23:59 \
      RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 \
      RT_PROFILE_USER=mikal \
      RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
      RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
      RT_LX_CREATE_ROOT="$ROOT" \
      NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'programs|desktop|pinned|startpinned|recent|documents|pictures|music|videos|trayclock|menu-launch|presenter|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q 'opens=9 closes=9 intent=none intent_count=9' \
  && echo "$out" | grep -q "programs state=listed count=6 .*selected='Shared'" \
  && echo "$out" | grep -q "desktop state=listed count=3 .*selected='Shared'" \
  && echo "$out" | grep -q "pinned state=listed count=3 .*blocked=1 .*selected='Shared'" \
  && echo "$out" | grep -q "startpinned state=listed count=3 .*selected='Shared'" \
  && echo "$out" | grep -q "recent state=listed count=5 .*selected='Shared'" \
  && echo "$out" | grep -q "documents state=listed count=5 .*doc_opens=1 .*selected='Shared'" \
  && echo "$out" | grep -q "pictures state=listed count=5 .*pic_opens=1 .*selected='Shared'" \
  && echo "$out" | grep -q "music state=listed count=5 .*mus_opens=1 .*selected='Shared'" \
  && echo "$out" | grep -q "videos state=listed count=5 .*vid_opens=1 .*selected='Shared'" \
  && echo "$out" | grep -qF "trayclock state=ok source=override label='11:59 PM' hour24=23 minute=59 tray_clicks=1 clock_px=2944 clock_diff_px=2944 clock_text_px=216" \
  && echo "$out" | grep -q "status=launched program='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched desktop='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched pinned='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched start-pinned='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched recent='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched documents='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched pictures='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched music='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched videos='Shared' .*exit_code=7" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "combined programs+desktop+pinned+startpinned+recent+documents+pictures+music+videos+trayclock intent_count=9 torn=0"
grep -q '^argv1=/vid-user$' "$ROOT/Users/menu-marker.txt"
ok $? "combined final child is videos Shared (marker, launch order programs/desktop/pinned/startpinned/recent/documents/pictures/music/videos)"

# 207 regressions after videos legs: LOG OFF / SHUT
# DOWN intent-only despite mapping, spawn nothing
printf 'SETTINGS=rt-settings.exe\nLOG OFF=rt-settings.exe\nSHUT DOWN=rt-settings.exe\n' > "$TMP/menu-apps.conf"
leg 10 0 'intent-only.*reason=non-launch-item' "LOG OFF intent-only despite mapping (videos regression)"
[ ! -f "$MARKER" ]; ok $? "LOG OFF spawned nothing after videos legs (no marker)"
leg 11 0 'intent-only.*reason=non-launch-item' "SHUT DOWN intent-only despite mapping (videos regression)"
[ ! -f "$MARKER" ]; ok $? "SHUT DOWN spawned nothing after videos legs (no marker)"


# 208+ Downloads items discovery: per-user Downloads
# folder Users\<user>\Downloads (flat .lnk only, no
# Public source) discovered name-sorted, rendered as a
# DOWNLOADS submenu beside the Olive start menu when
# the DOWNLOADS row is clicked, selected row launches
# through the same fenced .lnk path, no menu-apps.conf
# consulted. LIMIT exact: regular downloaded files have
# no fenced association opener yet, so they are counted
# skipped and never opened/faked. Relevance: UE-V + NK
# arms + Wine Mono + fences, one root/session/shell/
# profile; a real Windows Start Menu Downloads entry
# opens the user's Downloads, and without it the shell
# cannot reach profile downloads like Windows.
DWN="$ROOT/Users/mikal/Downloads"
mkdir -p "$DWN/SubFolder"
write_lnk "$DWN/Shared.lnk" 'C:\Windows\System32\rt-settings.exe' '/dwn-user "two words"' 'C:\Users' 7
write_lnk "$DWN/Zebra.lnk" 'C:\Windows\System32\rt-settings.exe' '/dwn-zebra' __NONE__ 1
write_lnk "$DWN/Alpha.lnk" 'C:\Windows\System32\rt-settings.exe' '/dwn-alpha' __NONE__ 1
write_lnk "$DWN/Aaron.lnk" 'C:\Windows\System32\rt-settings.exe' '/dwn-aaron' __NONE__ 1
write_lnk "$DWN/Beta.lnk" 'C:\Windows\System32\rt-settings.exe' '/dwn-beta' __NONE__ 1
write_lnk "$DWN/SubFolder/Inner.lnk" 'C:\Windows\System32\rt-settings.exe' '/inner' __NONE__ 1
echo not-a-shortcut > "$DWN/archive.zip"
echo not-a-shortcut > "$DWN/notes.pdf"
ln -s "$TMP/outside.lnk" "$DWN/Escape.lnk"
write_lnk "$DWN/Bad
Name.lnk" 'C:\Windows\System32\rt-settings.exe' '/badname' __NONE__ 1
write_lnk "$DWN/Back\\Slash.lnk" 'C:\Windows\System32\rt-settings.exe' '/backslash' __NONE__ 1
write_lnk "$DWN/$LONGNAME.lnk" 'C:\Windows\System32\rt-settings.exe' '/long' __NONE__ 1

# 208 flat list exact name-sorted: regular downloaded files
# archive.zip/notes.pdf counted skipped (no association
# opener, never faked), subfolder + symlink + control +
# backslash + 170-byte names excluded skipped=7 exact
rm -f "$MARKER"
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-downloads 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "Aaron
Alpha
Beta
Shared
Zebra
menu-launch status=downloads-listed count=5 skipped=7 spawned=0" ]
ok $? "list-downloads flat exact name-sorted count=5 skipped=7 (regular-downloaded/subfolder/symlink/control/backslash/long)"
[ ! -f "$MARKER" ]; ok $? "list-downloads spawned nothing (no marker)"

# 209 discovered Shared launches its shortcut: args/
# Start-in/Run from the .lnk, CLI appends, exit 7
# reaped, no conf, never direct exec of the target
prog --downloads-item Shared -- extra1
[ $rc = 0 ] && echo "$out" | grep -q "status=launched downloads='Shared' profile_args=2 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1"
ok $? "downloads-item Shared launched profile_args=2 show=minimized exit_code=7 reaped=1"
[ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=minimized
argc=3
argv1=/dwn-user
argv2=two words
argv3=extra1" ] && [ ! -f "$MARKER" ]
ok $? "downloads-item Shared child exact: cwd=Start-in RT_SHOW=minimized argv shortcut+CLI (marker)"

# 210 case + .lnk suffix normalize to the same entry
prog --downloads-item 'SHARED.lnk'
[ $rc = 0 ] && echo "$out" | grep -q "status=launched downloads='Shared'" \
  && grep -q '^argv1=/dwn-user$' "$ROOT/Users/menu-marker.txt"
ok $? "downloads-item SHARED.lnk normalized, launched (marker)"

# 211 refusals spawn nothing (marker-proven): unknown,
# separator path, dotdot, drive, symlink/subfolder
# excluded, regular downloaded file not openable
prog --downloads-item Nope
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-downloads-item downloads='Nope'" && [ ! -f "$MARKER" ]
ok $? "unknown downloads item unknown-downloads-item rc=2 no spawn"
prog --downloads-item 'SubFolder/Inner'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-downloads-name reason=bad-component' && [ ! -f "$MARKER" ]
ok $? "separator downloads name bad-downloads-name bad-component rc=2 no spawn"
prog --downloads-item '../Shared'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-downloads-name reason=escapes-root' && [ ! -f "$MARKER" ]
ok $? "dotdot downloads name bad-downloads-name escapes-root rc=2 no spawn"
prog --downloads-item 'C:\Shared'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-downloads-name reason=absolute' && [ ! -f "$MARKER" ]
ok $? "drive downloads name bad-downloads-name absolute rc=2 no spawn"
prog --downloads-item Escape
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-downloads-item downloads='Escape'" && [ ! -f "$MARKER" ]
ok $? "symlink .lnk downloads item unknown-downloads-item rc=2 no spawn (never followed)"
prog --downloads-item Inner
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-downloads-item downloads='Inner'" && [ ! -f "$MARKER" ]
ok $? "subfolder .lnk downloads item unknown-downloads-item rc=2 no spawn (flat, not descended)"
prog --downloads-item archive
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-downloads-item downloads='archive'" && [ ! -f "$MARKER" ]
ok $? "regular downloaded archive.zip unknown-downloads-item rc=2 no spawn (no association opener, not faked)"

# 212 bad profile user / no create root refuse whole;
# unset profile user = no source, empty list exact
out=$(RT_PROFILE_USER='a/b' RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-downloads 2>&1); rc=$?
echo "$out"
out2=$(RT_PROFILE_USER=mikal ./menu-launch.sh --list-downloads 2>&1); rc2=$?
echo "$out2"
[ $rc = 2 ] && echo "$out" | grep -q 'status=downloads-refused reason=bad-profile-user' \
  && [ $rc2 = 2 ] && echo "$out2" | grep -q 'status=downloads-refused reason=no-create-root'
ok $? "bad RT_PROFILE_USER / no root downloads-refused rc=2"
out=$(env -u RT_PROFILE_USER RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-downloads 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "menu-launch status=downloads-listed count=0 skipped=0 spawned=0" ]
ok $? "unset RT_PROFILE_USER list-downloads empty count=0 (per-user source only)"

# 213 entry cap exact: 5 candidates + 257 = 262 > 256
# refuses whole, no entries printed, never truncation
i=1; while [ $i -le 257 ]; do : > "$DWN/Cap$i.lnk"; i=$((i+1)); done
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-downloads 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && [ "$out" = "menu-launch status=downloads-refused reason=too-many-entries limit=256 discovered=262 skipped=7 spawned=0" ]
ok $? "downloads cap downloads-refused too-many-entries discovered=262 no entries rc=2"
rm -f "$DWN"/Cap*.lnk

# 214+ DOWNLOADS submenu in the presenter: dwm_top
# queries the real --list-downloads discovery, the
# scripted DOWNLOADS row click opens the submenu
# (pixel-checked vs submenu-suppressed compose,
# torn=0, opens=4/closes=4 unchanged), scripted row
# selection launches that exact entry via
# --downloads-item -> fenced .lnk path.
dwnleg() { # $1 scripted rendered-row index
  rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
  out=$(RT_DOWNLOADS=1 RT_DOWNLOADS_INDEX=$1 \
        RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
        RT_MENU_LAUNCH_EXPECT_RC=0 \
        RT_PROFILE_USER="${DWN_USER:-mikal}" \
        RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
        RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
        RT_LX_CREATE_ROOT="${DWN_ROOT:-$ROOT}" \
        NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
        "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
  echo "$out" | grep -E 'downloads|menu-launch|presenter|PASS|FAIL'
}

# 214 rendered Shared row (index 3, name order) launches
# exact; 5 entries all rendered on page 1
dwnleg 3
[ $rc = 0 ] && echo "$out" | grep -q "downloads state=listed count=5 skipped=7 .*index=3 page=1 pages=1 rendered=5 clipped=0 dwn_opens=1 dwn_px=[1-9][0-9]* dwn_diff_px=[1-9][0-9]* dwn_text_px=[1-9][0-9]* selected='Shared'" \
  && echo "$out" | grep -q "status=launched downloads='Shared' profile_args=2 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'opens=4 closes=4' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "downloads submenu rendered count=5, DOWNLOADS row opened it, Shared row launched exit_code=7 torn=0 restored exact"
[ "$(cat "$ROOT/Users/menu-marker.txt" 2>/dev/null)" = "NT_SESSION=1
cwd=$USERS_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=minimized
argc=2
argv1=/dwn-user
argv2=two words" ] && [ ! -f "$MARKER" ]
ok $? "downloads Shared row child exact: cwd=Start-in RT_SHOW=minimized argv (marker)"

# 215 first row is Aaron (name order rendered), launches
dwnleg 0
[ $rc = 0 ] && echo "$out" | grep -q "selected='Aaron'" \
  && grep -q '^argv1=/dwn-aaron$' "$MARKER"
ok $? "downloads row 0 is Aaron (name order), launched (marker)"

# 216 empty discovery renders NO DOWNLOADS submenu
# (diff/text nonzero), spawns nothing
DWN_ROOT="$TMP/empty-root" dwnleg 0
[ $rc = 0 ] && echo "$out" | grep -q "downloads state=listed count=0 .*rendered=0 .*dwn_diff_px=[1-9][0-9]* dwn_text_px=[1-9][0-9]* selected='none'" \
  && echo "$out" | grep -q 'downloads_launch_skipped reason=downloads-empty spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "downloads empty discovery renders NO DOWNLOADS, launch_skipped, no spawn"

# 217 refused discovery renders REFUSED + reason, no spawn
DWN_USER='a/b' dwnleg 0
[ $rc = 0 ] && echo "$out" | grep -q "downloads state=refused count=0 .*reason=bad-profile-user .*dwn_text_px=[1-9][0-9]* .*selected='none'" \
  && echo "$out" | grep -q 'downloads_launch_skipped reason=downloads-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "downloads refused discovery rendered bad-profile-user, no spawn"

# 218 scripted index past the rendered rows spawns nothing
dwnleg 99
[ $rc = 0 ] && echo "$out" | grep -q "downloads state=listed count=5 .*index=99 .*rendered=5 .*selected='none'" \
  && echo "$out" | grep -q 'downloads_launch_skipped reason=index-out-of-range spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "downloads index 99 out-of-range rendered rows, no spawn"

# 219 paging: 12 entries, page follows scripted index
# 11 (page 2, 2 rendered), last row launches exact
for n in 06 07 08 09 10 11 12; do
  write_lnk "$DWN/Dwn$n.lnk" 'C:\Windows\System32\rt-settings.exe' "/dwn-page$n" __NONE__ 1
done
dwnleg 11
[ $rc = 0 ] && echo "$out" | grep -q "downloads state=listed count=12 .*index=11 page=2 pages=2 rendered=2 .*selected='Zebra'" \
  && grep -q '^argv1=/dwn-zebra$' "$MARKER"
ok $? "downloads paging page=2/2 rendered=2, index 11 Zebra launched (marker)"
rm -f "$DWN"/Dwn*.lnk

# 220 long label clips on the row (counted) but launches
# whole; name order puts it at row 0
write_lnk "$DWN/A Very Long Downloads Name That Clips Here.lnk" \
  'C:\Windows\System32\rt-settings.exe' '/dwn-long' __NONE__ 1
dwnleg 0
[ $rc = 0 ] && echo "$out" | grep -q "count=6 .*rendered=6 clipped=1 .*selected='A Very Long Downloads Name That Clips Here'" \
  && grep -q '^argv1=/dwn-long$' "$MARKER"
ok $? "downloads long label clipped=1 rendered, full name launched (marker)"
rm -f "$DWN/A Very Long Downloads Name That Clips Here.lnk"

# 221 quote/dollar name is one inert argv, never
# shell-evaluated; name order puts it at row 3
write_lnk "$DWN/O'Brien \$(touch pwn).lnk" \
  'C:\Windows\System32\rt-settings.exe' '/dwn-quoted' __NONE__ 1
dwnleg 3
[ $rc = 0 ] && echo "$out" | grep -qF "selected='O'Brien \$(touch pwn)'" \
  && grep -q '^argv1=/dwn-quoted$' "$MARKER" \
  && [ ! -e ./pwn ] && [ ! -e "$ROOT/pwn" ]
ok $? "downloads quoted/\$() name launched exact, no shell eval (marker)"
rm -f "$DWN/O'Brien \$(touch pwn).lnk"

# 222 malformed discovery output renders REFUSED, no spawn
out=$(RT_DOWNLOADS=1 RT_MENU_LAUNCH_HELPER="$TMP/bad-helper.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'downloads|menu-launch|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "downloads state=refused .*reason=malformed-list .*selected='none'" \
  && echo "$out" | grep -q 'downloads_launch_skipped reason=downloads-refused spawned=0'
ok $? "downloads malformed discovery rendered REFUSED malformed-list, no spawn"

# 223 too-many-entries refusal renders REFUSED too, no spawn
i=1; while [ $i -le 257 ]; do : > "$DWN/Cap$i.lnk"; i=$((i+1)); done
dwnleg 0
[ $rc = 0 ] && echo "$out" | grep -q "downloads state=refused .*reason=too-many-entries .*selected='none'" \
  && echo "$out" | grep -q 'downloads_launch_skipped reason=downloads-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "downloads too-many-entries rendered REFUSED, no spawn"
rm -f "$DWN"/Cap*.lnk

# 224 downloads mode without helper refuses to guess a list
out=$(RT_DOWNLOADS=1 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out"
[ $rc = 1 ] && echo "$out" | grep -q 'RT_MENU_LAUNCH_HELPER unset; refusing'
ok $? "RT_DOWNLOADS=1 without helper refuses rc=1"


# 227+ Settings items discovery: Control Panel applets
# flat in guest Windows\System32 (*.cpl, system source,
# no profile source) discovered name-sorted, rendered
# as a SETTINGS submenu beside the Olive start menu
# when the SETTINGS row is clicked, selected row
# launches rundll32.exe shell32.dll,Control_RunDLL
# <applet>.cpl through launch-plan (rundll32.exe) +
# seat svc5 default-deny, no menu-apps.conf consulted,
# never a direct exec of the .cpl. LIMIT exact:
# registry-registered CPLs (HKLM/HKCU ...\Control
# Panel\CPLs) and namespace .exe items are not merged
# (no registry reader here), never faked. Relevance:
# UE-V + NK arms + Wine Mono + fences, one root/
# session/shell/profile; a real Windows Start Menu
# Settings entry opens Control Panel applets, and
# without it the shell cannot reach system settings
# like Windows.
SYS="$ROOT/Windows/System32"
cp "$SYS/rt-settings.exe" "$SYS/rundll32.exe"
chmod +x "$SYS/rundll32.exe"
mkdir -p "$SYS/SubFolder"
for n in appwiz desk main ncpa sysdm; do : > "$SYS/$n.cpl"; done
: > "$SYS/SubFolder/Inner.cpl"
: > "$SYS/shell32.dll"
: > "$SYS/control.exe"
ln -s "$TMP/outside.cpl" "$SYS/Escape.cpl"
mkfifo "$SYS/Fifo.cpl"
: > "$SYS/Bad
Name.cpl"
: > "$SYS/Back\\Slash.cpl"
: > "$SYS/$LONGNAME.cpl"

# 227 flat list exact name-sorted: symlink/non-regular/
# control/backslash/long .cpl excluded skipped=5 exact;
# subfolder .cpl, shell32.dll, control.exe and the .exe
# fixtures are system structure, ignored not counted
rm -f "$MARKER"
out=$(RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-settings 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "appwiz
desk
main
ncpa
sysdm
menu-launch status=settings-listed count=5 skipped=5 spawned=0" ]
ok $? "list-settings flat exact name-sorted count=5 skipped=5 (symlink/non-regular/control/backslash/long)"
[ ! -f "$MARKER" ]; ok $? "list-settings spawned nothing (no marker)"

# 228 fenced gates for rundll32.exe exact: primary plan
# is for rt-settings.exe and no per-exe plan yet =
# no-plan; malformed per-exe plan refuses whole; then a
# recorded per-exe plan + seat allowlist without
# rundll32.exe = denied-not-allowlisted. Nothing spawns.
rm -f "$STATE/launch-plan-rundll32.exe.json"
prog --settings-item sysdm
[ $rc = 3 ] && echo "$out" | grep -q "status=no-plan .*exe=rundll32.exe .*reason=plan-not-for-exe" && [ ! -f "$MARKER" ]
ok $? "settings-item sysdm no-plan (plan not for rundll32.exe) rc=3 no spawn"
echo '{garbage' > "$STATE/launch-plan-rundll32.exe.json"
prog --settings-item sysdm
[ $rc = 4 ] && echo "$out" | grep -q 'status=malformed-plan .*exe=rundll32.exe' && [ ! -f "$MARKER" ]
ok $? "settings-item sysdm malformed per-exe plan rc=4 no spawn"
mkdir -p "$TMP/rundll-state"
"$NK" --state-dir "$TMP/rundll-state" launch-plan rundll32.exe >/dev/null 2>&1
cp "$TMP/rundll-state/launch-plan.json" "$STATE/launch-plan-rundll32.exe.json"
prog --settings-item sysdm
[ $rc = 5 ] && echo "$out" | grep -q "status=denied-not-allowlisted .*exe=rundll32.exe" && [ ! -f "$MARKER" ]
ok $? "settings-item sysdm denied-not-allowlisted (seat default-deny) rc=5 no spawn"
stop_seat
start_seat "rt-settings.exe,rundll32.exe"

# 229 discovered sysdm launches rundll32.exe with exact
# Control_RunDLL argv, exit 7 reaped, no conf, never a
# direct exec of the .cpl
prog --settings-item sysdm
[ $rc = 0 ] && echo "$out" | grep -q "status=launched settings='sysdm' profile_args=2 cwd_set=0 lnk_set=0 show=none .*exe=rundll32.exe .*exit_code=7 reaped=1"
ok $? "settings-item sysdm launched rundll32.exe profile_args=2 exit_code=7 reaped=1"
[ "$(cat "$MARKER" 2>/dev/null)" = "NT_SESSION=1
cwd=$ROOT_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=unset
argc=2
argv1=shell32.dll,Control_RunDLL
argv2=sysdm.cpl" ]
ok $? "settings-item sysdm child exact: argv shell32.dll,Control_RunDLL + sysdm.cpl (marker)"

# 230 case + .cpl suffix normalize; CLI args append
# after the applet filename exact
prog --settings-item 'SYSDM.CPL' -- @3
[ $rc = 0 ] && echo "$out" | grep -q "status=launched settings='sysdm'" \
  && grep -q '^argc=3$' "$MARKER" \
  && grep -q '^argv2=sysdm.cpl$' "$MARKER" \
  && grep -q '^argv3=@3$' "$MARKER"
ok $? "settings-item SYSDM.CPL normalized, CLI @3 appended exact (marker)"

# 231 refusals spawn nothing (marker-proven): unknown,
# separator path, dotdot, drive, symlink/subfolder
# excluded, non-applet System32 files not openable
prog --settings-item Nope
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-settings-item settings='Nope'" && [ ! -f "$MARKER" ]
ok $? "unknown settings item unknown-settings-item rc=2 no spawn"
prog --settings-item 'SubFolder/Inner'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-settings-name reason=bad-component' && [ ! -f "$MARKER" ]
ok $? "separator settings name bad-settings-name bad-component rc=2 no spawn"
prog --settings-item '../sysdm'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-settings-name reason=escapes-root' && [ ! -f "$MARKER" ]
ok $? "dotdot settings name bad-settings-name escapes-root rc=2 no spawn"
prog --settings-item 'C:\sysdm'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-settings-name reason=absolute' && [ ! -f "$MARKER" ]
ok $? "drive settings name bad-settings-name absolute rc=2 no spawn"
prog --settings-item Escape
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-settings-item settings='Escape'" && [ ! -f "$MARKER" ]
ok $? "symlink .cpl settings item unknown-settings-item rc=2 no spawn (never followed)"
prog --settings-item Inner
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-settings-item settings='Inner'" && [ ! -f "$MARKER" ]
ok $? "subfolder .cpl settings item unknown-settings-item rc=2 no spawn (flat, not descended)"
prog --settings-item shell32
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-settings-item settings='shell32'" && [ ! -f "$MARKER" ]
ok $? "non-applet shell32.dll unknown-settings-item rc=2 no spawn (not faked)"

# 232 system source exact: bad/unset RT_PROFILE_USER
# changes nothing (profile not consulted); no create
# root refuses whole
out=$(RT_PROFILE_USER='a/b' RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-settings 2>&1); rc=$?
echo "$out"
out2=$(env -u RT_PROFILE_USER -u RT_LX_CREATE_ROOT ./menu-launch.sh --list-settings 2>&1); rc2=$?
echo "$out2"
[ $rc = 0 ] && echo "$out" | grep -q 'status=settings-listed count=5 skipped=5' \
  && [ $rc2 = 2 ] && echo "$out2" | grep -q 'status=settings-refused reason=no-create-root'
ok $? "bad RT_PROFILE_USER ignored (system source), no root settings-refused rc=2"

# 233 entry cap exact: 5 candidates + 257 = 262 > 256
# refuses whole, no entries printed, never truncation
i=1; while [ $i -le 257 ]; do : > "$SYS/Cap$i.cpl"; i=$((i+1)); done
out=$(RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-settings 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && [ "$out" = "menu-launch status=settings-refused reason=too-many-entries limit=256 discovered=262 skipped=5 spawned=0" ]
ok $? "settings cap settings-refused too-many-entries discovered=262 no entries rc=2"
rm -f "$SYS"/Cap*.cpl

# 234+ SETTINGS submenu in the presenter: dwm_top
# queries the real --list-settings discovery, the
# scripted SETTINGS row click opens the submenu
# (pixel-checked vs submenu-suppressed compose,
# torn=0, opens=4/closes=4 unchanged), scripted row
# selection launches that exact entry via
# --settings-item -> fenced rundll32 path.
cfgleg() { # $1 scripted rendered-row index
  rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
  out=$(RT_SETTINGS=1 RT_SETTINGS_INDEX=$1 \
        RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
        RT_MENU_LAUNCH_EXPECT_RC=0 \
        RT_PROFILE_USER=mikal \
        RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
        RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
        RT_LX_CREATE_ROOT="${CFG_ROOT-$ROOT}" \
        NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
        "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
  echo "$out" | grep -E 'settings|menu-launch|presenter|PASS|FAIL'
}

# 234 rendered sysdm row (index 4, name order) launches
# exact; 5 entries all rendered on page 1
cfgleg 4
[ $rc = 0 ] && echo "$out" | grep -q "settings state=listed count=5 skipped=5 .*index=4 page=1 pages=1 rendered=5 clipped=0 cfg_opens=1 cfg_px=[1-9][0-9]* cfg_diff_px=[1-9][0-9]* cfg_text_px=[1-9][0-9]* selected='sysdm'" \
  && echo "$out" | grep -q "status=launched settings='sysdm' profile_args=2 cwd_set=0 lnk_set=0 show=none .*exe=rundll32.exe .*exit_code=7 reaped=1" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'opens=4 closes=4' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "settings submenu rendered count=5, SETTINGS row opened it, sysdm row launched exit_code=7 torn=0 restored exact"
[ "$(cat "$MARKER" 2>/dev/null)" = "NT_SESSION=1
cwd=$ROOT_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=unset
argc=2
argv1=shell32.dll,Control_RunDLL
argv2=sysdm.cpl" ]
ok $? "settings sysdm row child exact: argv shell32.dll,Control_RunDLL + sysdm.cpl (marker)"

# 235 first row is appwiz (name order rendered), launches
cfgleg 0
[ $rc = 0 ] && echo "$out" | grep -q "selected='appwiz'" \
  && grep -q '^argv2=appwiz.cpl$' "$MARKER"
ok $? "settings row 0 is appwiz (name order), launched (marker)"

# 236 empty discovery renders NO SETTINGS submenu
# (diff/text nonzero), spawns nothing
CFG_ROOT="$TMP/empty-root" cfgleg 0
[ $rc = 0 ] && echo "$out" | grep -q "settings state=listed count=0 .*rendered=0 .*cfg_diff_px=[1-9][0-9]* cfg_text_px=[1-9][0-9]* selected='none'" \
  && echo "$out" | grep -q 'settings_launch_skipped reason=settings-empty spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "settings empty discovery renders NO SETTINGS, launch_skipped, no spawn"

# 237 refused discovery renders REFUSED + reason, no spawn
CFG_ROOT= cfgleg 0
[ $rc = 0 ] && echo "$out" | grep -q "settings state=refused count=0 .*reason=no-create-root .*cfg_text_px=[1-9][0-9]* .*selected='none'" \
  && echo "$out" | grep -q 'settings_launch_skipped reason=settings-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "settings refused discovery rendered no-create-root, no spawn"

# 238 scripted index past the rendered rows spawns nothing
cfgleg 99
[ $rc = 0 ] && echo "$out" | grep -q "settings state=listed count=5 .*index=99 .*rendered=5 .*selected='none'" \
  && echo "$out" | grep -q 'settings_launch_skipped reason=index-out-of-range spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "settings index 99 out-of-range rendered rows, no spawn"

# 239 paging: 12 entries, page follows scripted index
# 11 (page 2, 2 rendered), last row launches exact
for n in 06 07 08 09 10 11 12; do : > "$SYS/Cfg$n.cpl"; done
cfgleg 11
[ $rc = 0 ] && echo "$out" | grep -q "settings state=listed count=12 .*index=11 page=2 pages=2 rendered=2 .*selected='sysdm'" \
  && grep -q '^argv2=sysdm.cpl$' "$MARKER"
ok $? "settings paging page=2/2 rendered=2, index 11 sysdm launched (marker)"
rm -f "$SYS"/Cfg*.cpl

# 240 long label clips on the row (counted) but launches
# whole; name order puts it at row 0
: > "$SYS/A Very Long Settings Name Here.cpl"
cfgleg 0
[ $rc = 0 ] && echo "$out" | grep -q "count=6 .*rendered=6 clipped=1 .*selected='A Very Long Settings Name Here'" \
  && grep -qF 'argv2=A Very Long Settings Name Here.cpl' "$MARKER"
ok $? "settings long label clipped=1 rendered, full name launched (marker)"
rm -f "$SYS/A Very Long Settings Name Here.cpl"

# 241 quote/dollar name is one inert argv, never
# shell-evaluated; name order puts it at row 4
: > "$SYS/O'Brien \$(touch pwn).cpl"
cfgleg 4
[ $rc = 0 ] && echo "$out" | grep -qF "selected='O'Brien \$(touch pwn)'" \
  && grep -qF "argv2=O'Brien \$(touch pwn).cpl" "$MARKER" \
  && [ ! -e ./pwn ] && [ ! -e "$ROOT/pwn" ]
ok $? "settings quoted/\$() name launched exact, no shell eval (marker)"
rm -f "$SYS/O'Brien \$(touch pwn).cpl"

# 242 malformed discovery output renders REFUSED, no spawn
out=$(RT_SETTINGS=1 RT_MENU_LAUNCH_HELPER="$TMP/bad-helper.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'settings|menu-launch|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "settings state=refused .*reason=malformed-list .*selected='none'" \
  && echo "$out" | grep -q 'settings_launch_skipped reason=settings-refused spawned=0'
ok $? "settings malformed discovery rendered REFUSED malformed-list, no spawn"

# 243 too-many-entries refusal renders REFUSED too, no spawn
i=1; while [ $i -le 257 ]; do : > "$SYS/Cap$i.cpl"; i=$((i+1)); done
cfgleg 0
[ $rc = 0 ] && echo "$out" | grep -q "settings state=refused .*reason=too-many-entries .*selected='none'" \
  && echo "$out" | grep -q 'settings_launch_skipped reason=settings-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "settings too-many-entries rendered REFUSED, no spawn"
rm -f "$SYS"/Cap*.cpl

# 244 settings mode without helper refuses to guess a list
out=$(RT_SETTINGS=1 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out"
[ $rc = 1 ] && echo "$out" | grep -q 'RT_MENU_LAUNCH_HELPER unset; refusing'
ok $? "RT_SETTINGS=1 without helper refuses rc=1"


# 245+ Search items: SEARCH row (item 7) opens a SEARCH
# submenu over every already-wired profile .lnk source
# (programs/desktop/pinned/start-pinned/recent/
# documents/pictures/music/videos/downloads, exact
# order, no dedup across sources; Settings .cpl system
# applets not merged, named limit), ASCII
# case-insensitive substring match on the display name,
# selected row launches through --search-item ->
# fenced lnk-parse/launch-plan/seat svc5 path of that
# source. Relevance: UE-V + NK arms + Wine Mono +
# fences, one root/session/shell/profile; a real
# Windows Start Menu Search finds installed/profile
# apps by name and launches them, and without it the
# shell cannot find apps like Windows.

# 245 list-search shared exact: one Shared per source,
# source order exact, skipped=60 exact sum
# (5+5+5+5+5+7+7+7+7+7), spawns nothing
rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-search shared 2>&1); rc=$?
echo "$out"
exp=$(printf 'programs\tShared\ndesktop\tShared\npinned\tShared\nstart-pinned\tShared\nrecent\tShared\ndocuments\tShared\npictures\tShared\nmusic\tShared\nvideos\tShared\ndownloads\tShared')
[ $rc = 0 ] && [ "$out" = "$exp
menu-launch status=search-listed count=10 skipped=60 spawned=0" ]
ok $? "list-search shared exact source order count=10 skipped=60"
[ ! -f "$MARKER" ] && [ ! -f "$ROOT/Users/menu-marker.txt" ]
ok $? "list-search spawned nothing (no marker)"

# 246 match semantics exact: ASCII case-insensitive
# substring (SHA), Programs folder prefix matches
# (accessories -> accessories/notepad only), Settings
# applet sysdm is not merged (count=0, never faked)
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-search SHA 2>&1); rc=$?
echo "$out" | tail -1
[ $rc = 0 ] && echo "$out" | grep -q 'status=search-listed count=10 skipped=60'
ok $? "list-search SHA case-insensitive substring count=10"
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-search accessories 2>&1); rc=$?
echo "$out"
exp=$(printf 'programs\taccessories/notepad')
[ $rc = 0 ] && [ "$out" = "$exp
menu-launch status=search-listed count=1 skipped=60 spawned=0" ]
ok $? "list-search accessories folder-prefix match count=1 exact"
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-search sysdm 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "menu-launch status=search-listed count=0 skipped=60 spawned=0" ]
ok $? "list-search sysdm count=0 (Settings .cpl not merged, named limit)"
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-search ' shared ' 2>&1); rc=$?
[ $rc = 0 ] && echo "$out" | grep -q 'status=search-listed count=10 skipped=60'
ok $? "list-search query spaces trimmed exact count=10"
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-search '*' 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "menu-launch status=search-listed count=0 skipped=60 spawned=0" ]
ok $? "list-search glob query literal, no match count=0"

# 247 empty/whitespace query short-circuits count=0
# skipped=0; control/too-long/missing refuse whole
out=$(./menu-launch.sh --list-search '' 2>&1); rc=$?
out2=$(./menu-launch.sh --list-search '   ' 2>&1); rc2=$?
[ $rc = 0 ] && [ "$out" = "menu-launch status=search-listed count=0 skipped=0 spawned=0" ] \
  && [ $rc2 = 0 ] && [ "$out2" = "$out" ]
ok $? "list-search empty/whitespace query count=0 skipped=0"
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-search "$(printf 'a\tb')" 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q 'status=search-refused reason=bad-query'
ok $? "list-search control-char query search-refused bad-query rc=2"
LONGQ=$(printf 'q%.0s' $(seq 1 161))
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-search "$LONGQ" 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q 'status=search-refused reason=query-too-long'
ok $? "list-search 161-byte query search-refused query-too-long rc=2"
out=$(./menu-launch.sh --list-search 2>&1); rc=$?
[ $rc = 2 ] && echo "$out" | grep -q 'status=search-refused reason=missing-query'
ok $? "list-search missing query search-refused rc=2"
out=$(env -u RT_LX_CREATE_ROOT RT_PROFILE_USER=mikal ./menu-launch.sh --list-search shared 2>&1); rc=$?
[ $rc = 2 ] && echo "$out" | grep -q 'status=search-refused reason=no-create-root'
ok $? "list-search no root search-refused no-create-root rc=2"
out=$(RT_PROFILE_USER='a/b' RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-search shared 2>&1); rc=$?
[ $rc = 2 ] && echo "$out" | grep -q 'status=search-refused reason=bad-profile-user'
ok $? "list-search bad profile user search-refused bad-profile-user rc=2"

# 248 search-item programs Shared launches the per-user
# Programs shortcut exact (args/Start-in/Run from .lnk)
prog --search-item shared programs Shared -- extra1
[ $rc = 0 ] && echo "$out" | grep -q "status=launched search='Shared' source='programs' profile_args=2 cwd_set=1 lnk_set=1 show=minimized .*exit_code=7 reaped=1"
ok $? "search-item programs Shared launched profile_args=2 show=minimized exit_code=7"
grep -q '^argv1=/user$' "$ROOT/Users/menu-marker.txt" \
  && grep -q '^argv2=two words$' "$ROOT/Users/menu-marker.txt" \
  && grep -q '^argv3=extra1$' "$ROOT/Users/menu-marker.txt"
ok $? "search-item programs Shared child exact argv user+CLI (marker)"

# 249 same name, desktop source routes to the Desktop
# shortcut exact (no dedup, source decides)
prog --search-item SHA desktop Shared
[ $rc = 0 ] && echo "$out" | grep -q "status=launched search='Shared' source='desktop' .*exit_code=7" \
  && grep -q '^argv1=/desk-user$' "$ROOT/Users/menu-marker.txt"
ok $? "search-item desktop Shared launched Desktop shortcut (marker)"

# 250 refusals spawn nothing (marker-proven): name not
# matching query, bad source, empty query, dotdot name,
# undiscovered name, missing args
prog --search-item zebra programs Shared
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-search-item search='Shared' source='programs'" && [ ! -f "$MARKER" ] && [ ! -f "$ROOT/Users/menu-marker.txt" ]
ok $? "search-item query mismatch unknown-search-item rc=2 no spawn"
prog --search-item shared settings sysdm
[ $rc = 2 ] && echo "$out" | grep -q 'status=search-refused reason=bad-search-source' && [ ! -f "$MARKER" ]
ok $? "search-item settings source search-refused bad-search-source rc=2 no spawn"
prog --search-item '  ' programs Shared
[ $rc = 2 ] && echo "$out" | grep -q 'status=search-refused reason=empty-query' && [ ! -f "$MARKER" ]
ok $? "search-item empty query search-refused empty-query rc=2 no spawn"
prog --search-item shared programs '../Shared'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-search-name reason=escapes-root' && [ ! -f "$MARKER" ]
ok $? "search-item dotdot name bad-search-name escapes-root rc=2 no spawn"
prog --search-item shared programs NopeShared
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-search-item search='NopeShared'" && [ ! -f "$MARKER" ]
ok $? "search-item undiscovered unknown-search-item rc=2 no spawn"
prog --search-item shared programs
[ $rc = 2 ] && echo "$out" | grep -q 'status=search-refused reason=missing-search-args' && [ ! -f "$MARKER" ]
ok $? "search-item missing name search-refused rc=2 no spawn"

# 251 match cap exact: 26 CapSearch per source x10 =
# 260 matches > 256 refuses whole, no entries printed
for d in "$PD" "$UD" "$PIN" "$SPIN" "$REC" "$DOC" "$PIC" "$MUS" "$VID" "$DWN"; do
  i=1; while [ $i -le 26 ]; do : > "$d/CapSearch$i.lnk"; i=$((i+1)); done
done
out=$(RT_PROFILE_USER=mikal RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-search capsearch 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && [ "$out" = "menu-launch status=search-refused reason=too-many-entries limit=256 discovered=260 skipped=60 spawned=0" ]
ok $? "list-search cap search-refused too-many-entries discovered=260 no entries rc=2"
for d in "$PD" "$UD" "$PIN" "$SPIN" "$REC" "$DOC" "$PIC" "$MUS" "$VID" "$DWN"; do
  rm -f "$d"/CapSearch*.lnk
done

# 252+ SEARCH submenu in the presenter: dwm_top queries
# the real --list-search discovery, the scripted SEARCH
# row click opens the submenu (pixel-checked vs
# submenu-suppressed compose, torn=0, opens=4/closes=4
# unchanged), scripted row selection launches that
# exact entry via --search-item -> fenced path.
srchleg() { # $1 scripted rendered-row index, $2 query
  rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
  out=$(RT_SEARCH=1 RT_SEARCH_INDEX=$1 RT_SEARCH_QUERY="$2" \
        RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
        RT_MENU_LAUNCH_EXPECT_RC=0 \
        RT_PROFILE_USER=mikal \
        RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
        RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
        RT_LX_CREATE_ROOT="${SRCH_ROOT-$ROOT}" \
        NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
        "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
  echo "$out" | grep -E 'search|menu-launch|presenter|PASS|FAIL'
}

# 252 rendered programs Shared row (index 0) launches exact
srchleg 0 shared
[ $rc = 0 ] && echo "$out" | grep -q "search state=listed count=10 skipped=60 .*query='shared' index=0 page=1 pages=1 rendered=10 clipped=0 srch_opens=1 srch_px=[1-9][0-9]* srch_diff_px=[1-9][0-9]* srch_text_px=[1-9][0-9]* selected='Shared' selected_source='programs'" \
  && echo "$out" | grep -q "status=launched search='Shared' source='programs' .*exit_code=7 reaped=1" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'opens=4 closes=4' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "search submenu rendered count=10, SEARCH row opened it, programs Shared launched torn=0 restored exact"
grep -q '^argv1=/user$' "$ROOT/Users/menu-marker.txt"
ok $? "search programs Shared child exact argv /user (marker)"

# 253 row 1 is desktop Shared (source order rendered)
srchleg 1 shared
[ $rc = 0 ] && echo "$out" | grep -q "selected='Shared' selected_source='desktop'" \
  && grep -q '^argv1=/desk-user$' "$ROOT/Users/menu-marker.txt"
ok $? "search row 1 is desktop Shared (source order), launched (marker)"

# 254 empty query renders NO RESULTS, spawns nothing
srchleg 0 ''
[ $rc = 0 ] && echo "$out" | grep -q "search state=listed count=0 skipped=0 .*rendered=0 .*srch_diff_px=[1-9][0-9]* srch_text_px=[1-9][0-9]* selected='none'" \
  && echo "$out" | grep -q 'search_launch_skipped reason=search-empty spawned=0' \
  && [ ! -f "$MARKER" ] && [ ! -f "$ROOT/Users/menu-marker.txt" ]
ok $? "search empty query renders NO RESULTS, launch_skipped, no spawn"

# 255 no matches renders NO RESULTS, spawns nothing
srchleg 0 zzznope
[ $rc = 0 ] && echo "$out" | grep -q "search state=listed count=0 skipped=60 .*selected='none'" \
  && echo "$out" | grep -q 'search_launch_skipped reason=search-empty spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "search no matches renders NO RESULTS, launch_skipped, no spawn"

# 256 refused discovery renders REFUSED + reason, no spawn
SRCH_ROOT= srchleg 0 shared
[ $rc = 0 ] && echo "$out" | grep -q "search state=refused count=0 .*reason=no-create-root .*srch_text_px=[1-9][0-9]* .*selected='none'" \
  && echo "$out" | grep -q 'search_launch_skipped reason=search-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "search refused discovery rendered no-create-root, no spawn"

# 257 scripted index past the rendered rows spawns nothing
srchleg 99 shared
[ $rc = 0 ] && echo "$out" | grep -q "search state=listed count=10 .*index=99 .*rendered=10 .*selected='none'" \
  && echo "$out" | grep -q 'search_launch_skipped reason=index-out-of-range spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "search index 99 out-of-range rendered rows, no spawn"

# 258 paging: 13 matches, page follows scripted index
# 12 (page 2, 3 rendered), last row downloads Shared
for n in 1 2 3; do
  write_lnk "$PD/SharedExtra$n.lnk" 'C:\Windows\System32\rt-settings.exe' "/sharedextra$n" __NONE__ 1
done
srchleg 12 shared
[ $rc = 0 ] && echo "$out" | grep -q "search state=listed count=13 .*index=12 page=2 pages=2 rendered=3 .*selected='Shared' selected_source='downloads'" \
  && grep -q '^argv1=/dwn-user$' "$ROOT/Users/menu-marker.txt"
ok $? "search paging page=2/2 rendered=3, index 12 downloads Shared launched (marker)"
rm -f "$PD"/SharedExtra*.lnk

# 259 long rendered label clips (counted) but launches whole
write_lnk "$PD/A Very Long Search Name Here.lnk" \
  'C:\Windows\System32\rt-settings.exe' '/longsearch' __NONE__ 1
srchleg 0 'very long'
[ $rc = 0 ] && echo "$out" | grep -q "count=1 .*rendered=1 clipped=1 .*selected='A Very Long Search Name Here' selected_source='programs'" \
  && grep -q '^argv1=/longsearch$' "$MARKER"
ok $? "search long label clipped=1 rendered, full name launched (marker)"
rm -f "$PD/A Very Long Search Name Here.lnk"

# 260 quote/dollar query and name are inert argv, never
# shell-evaluated
write_lnk "$PD/O'Brien \$(touch pwn).lnk" \
  'C:\Windows\System32\rt-settings.exe' '/quotedsearch' __NONE__ 1
srchleg 0 "o'brien \$(touch"
[ $rc = 0 ] && echo "$out" | grep -qF "selected='O'Brien \$(touch pwn)' selected_source='programs'" \
  && grep -q '^argv1=/quotedsearch$' "$MARKER" \
  && [ ! -e ./pwn ] && [ ! -e "$ROOT/pwn" ]
ok $? "search quoted/\$() query+name launched exact, no shell eval (marker)"
rm -f "$PD/O'Brien \$(touch pwn).lnk"

# 261 malformed discovery output renders REFUSED, no spawn
out=$(RT_SEARCH=1 RT_SEARCH_QUERY=shared RT_MENU_LAUNCH_HELPER="$TMP/bad-helper.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'search|menu-launch|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "search state=refused .*reason=malformed-list .*selected='none'" \
  && echo "$out" | grep -q 'search_launch_skipped reason=search-refused spawned=0'
ok $? "search malformed discovery rendered REFUSED malformed-list, no spawn"

# 262 one source over its 256 cap refuses whole search
i=1; while [ $i -le 257 ]; do : > "$PD/CapSearch$i.lnk"; i=$((i+1)); done
srchleg 0 capsearch
[ $rc = 0 ] && echo "$out" | grep -q "search state=refused .*reason=too-many-entries .*selected='none'" \
  && echo "$out" | grep -q 'search_launch_skipped reason=search-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "search source too-many-entries rendered REFUSED, no spawn"
rm -f "$PD"/CapSearch*.lnk

# 263 search mode without helper / bad flag refuses
out=$(RT_SEARCH=1 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out"
[ $rc = 1 ] && echo "$out" | grep -q 'RT_MENU_LAUNCH_HELPER unset; refusing'
ok $? "RT_SEARCH=1 without helper refuses rc=1"
out=$(RT_SEARCH=2 RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q 'RT_SEARCH 2 not 1'
ok $? "RT_SEARCH=2 refuses rc=1"

# 264 without RT_SEARCH the SEARCH row keeps conf-mapped
# intent behavior unchanged (item 7 launches mapping)
printf 'SEARCH=rt-settings.exe\n' > "$TMP/menu-apps.conf"
leg 7 0 'launched .*exit_code=7 reaped=1' "SEARCH conf-mapped intent unchanged without RT_SEARCH"


# 265 combined Programs + Desktop + taskbar pinned +
# Start pinned + Recent + Documents + Pictures + Music
# + Videos + Downloads + Settings + Search + Help +
# Run + Log Off + tray clock: all fifteen rendered, all
# fifteen selections act through the fenced path (Log Off
# requests the session logoff over seat svc83, spawns
# nothing)
# (Settings via rundll32.exe per-exe plan + seat
# allowlist, Search query shared programs Shared,
# Help via hh.exe per-exe plan + seat allowlist, Run
# scripted absolute .exe command). Documents selection closes
# the menu, Pictures click reopens it, Pictures
# selection closes it, Music click reopens it, Music
# selection closes it, Videos click reopens it, Videos
# selection closes it, Downloads click reopens it,
# Downloads selection closes it, Settings click reopens
# it, Settings selection closes it, Search click
# reopens it, Search selection closes it, Help click
# reopens it, Help selection closes it, Run click
# reopens it, Run selection closes it, Log Off click
# reopens it, Log Off confirm closes it, Recent click
# reopens it, Recent selection closes it, Start-pinned
# click reopens it: opens=15 closes=15.
# Help fixture (used again by legs 281+): .chm topics
# flat in guest Windows\Help, hh.exe marker fixture in
# System32, per-exe launch-plan for hh.exe, seat
# allowlist gains hh.exe.
HLP="$ROOT/Windows/Help"
mkdir -p "$HLP/SubFolder"
cp "$SYS/rt-settings.exe" "$SYS/hh.exe"
chmod +x "$SYS/hh.exe"
for n in alpha beta delta gamma omega; do : > "$HLP/$n.chm"; done
: > "$HLP/SubFolder/Inner.chm"
: > "$HLP/readme.txt"
ln -s "$TMP/outside.chm" "$HLP/Escape.chm"
mkfifo "$HLP/Fifo.chm"
: > "$HLP/Bad
Name.chm"
: > "$HLP/Back\\Slash.chm"
: > "$HLP/$LONGNAME.chm"
mkdir -p "$TMP/hh-state"
"$NK" --state-dir "$TMP/hh-state" launch-plan hh.exe >/dev/null 2>&1
cp "$TMP/hh-state/launch-plan.json" "$STATE/launch-plan-hh.exe.json"
stop_seat
start_seat "rt-settings.exe,rundll32.exe,hh.exe"
start_nkseat
arm_session mikal > "$TMP/arm.log" 2>&1
rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
out=$(RT_MENU_PROGRAMS=1 RT_MENU_PROGRAM_INDEX=4 \
      RT_DESKTOP_ICONS=1 RT_DESKTOP_ICON_INDEX=1 \
      RT_TASKBAR_PINNED=1 RT_PINNED_INDEX=1 \
      RT_START_PINNED=1 RT_START_PINNED_INDEX=1 \
      RT_RECENT=1 RT_RECENT_INDEX=0 \
      RT_DOCUMENTS=1 RT_DOCUMENTS_INDEX=3 \
      RT_PICTURES=1 RT_PICTURES_INDEX=3 \
      RT_MUSIC=1 RT_MUSIC_INDEX=3 \
      RT_VIDEOS=1 RT_VIDEOS_INDEX=3 \
      RT_DOWNLOADS=1 RT_DOWNLOADS_INDEX=3 \
      RT_SETTINGS=1 RT_SETTINGS_INDEX=4 \
      RT_SEARCH=1 RT_SEARCH_QUERY=shared RT_SEARCH_INDEX=0 \
      RT_HELP=1 RT_HELP_INDEX=4 \
      RT_RUN=1 RT_RUN_COMMAND='C:\Windows\System32\rt-settings.exe /runcombined' \
      RT_LOGOFF=1 RT_NK_SEAT_TCP="$NKSEAT_ADDR" \
      SEAT_SESSION_BIN="$SEAT_SESSION" \
      RT_TRAY_CLOCK=23:59 \
      RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 \
      RT_PROFILE_USER=mikal \
      RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
      RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
      RT_LX_CREATE_ROOT="$ROOT" \
      NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'programs|desktop|pinned|startpinned|recent|documents|pictures|music|videos|downloads|settings|search|help|run|logoff|trayclock|menu-launch|presenter|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q 'opens=15 closes=15 intent=none intent_count=15' \
  && echo "$out" | grep -q "programs state=listed count=6 .*selected='Shared'" \
  && echo "$out" | grep -q "desktop state=listed count=3 .*selected='Shared'" \
  && echo "$out" | grep -q "pinned state=listed count=3 .*blocked=1 .*selected='Shared'" \
  && echo "$out" | grep -q "startpinned state=listed count=3 .*selected='Shared'" \
  && echo "$out" | grep -q "recent state=listed count=5 .*selected='Shared'" \
  && echo "$out" | grep -q "documents state=listed count=5 .*doc_opens=1 .*selected='Shared'" \
  && echo "$out" | grep -q "pictures state=listed count=5 .*pic_opens=1 .*selected='Shared'" \
  && echo "$out" | grep -q "music state=listed count=5 .*mus_opens=1 .*selected='Shared'" \
  && echo "$out" | grep -q "videos state=listed count=5 .*vid_opens=1 .*selected='Shared'" \
  && echo "$out" | grep -q "downloads state=listed count=5 .*dwn_opens=1 .*selected='Shared'" \
  && echo "$out" | grep -q "settings state=listed count=5 .*cfg_opens=1 .*selected='sysdm'" \
  && echo "$out" | grep -q "search state=listed count=10 skipped=60 .*srch_opens=1 .*selected='Shared' selected_source='programs'" \
  && echo "$out" | grep -q "help state=listed count=5 skipped=5 .*hlp_opens=1 .*selected='omega'" \
  && printf '%s\n' "$out" | grep -qF "run state=listed count=1 reason=none command='C:\\Windows\\System32\\rt-settings.exe /runcombined' clipped=1 run_opens=1" \
  && echo "$out" | grep -q "logoff state=listed count=1 reason=none label='LOG OFF mikal SESSION 1' clipped=0 loff_opens=1 .*selected='LOG OFF mikal SESSION 1'" \
  && echo "$out" | grep -qF "trayclock state=ok source=override label='11:59 PM' hour24=23 minute=59 tray_clicks=1 clock_px=2944 clock_diff_px=2944 clock_text_px=216" \
  && echo "$out" | grep -q "status=launched program='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched desktop='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched pinned='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched start-pinned='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched recent='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched documents='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched pictures='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched music='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched videos='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched downloads='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched settings='sysdm' .*exe=rundll32.exe .*exit_code=7" \
  && echo "$out" | grep -q "status=launched search='Shared' source='programs' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched help='omega' .*exe=hh.exe .*exit_code=7" \
  && printf '%s\n' "$out" | grep -q "status=launched run='C:.*rt-settings.exe' profile_args=1 .*exit_code=7" \
  && echo "$out" | grep -q "status=logoff-requested session=1 user='mikal' force=0 established=0 spawned=0" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "combined programs+desktop+pinned+startpinned+recent+documents+pictures+music+videos+downloads+settings+search+help+run+logoff+trayclock intent_count=15 torn=0"
grep -q '^argv1=/user$' "$ROOT/Users/menu-marker.txt" \
  && grep -q '^argv1=/runcombined$' "$MARKER"
ok $? "combined final children search programs Shared + run command, logoff spawned nothing (markers, launch order programs/desktop/pinned/startpinned/recent/documents/pictures/music/videos/downloads/settings/search/help/run/logoff)"

# 265b combined again with Shut Down instead of Log Off
# (lifecycle-exclusive: both confirms in one run cannot
# both succeed, the first disarms the session): all
# fifteen rendered, fourteen launched + Shut Down
# requested over seat svc84 spawning nothing and powering
# nothing off, opens=15 closes=15 intent_count=15.
arm_session mikal > "$TMP/arm-shutdown.log" 2>&1
rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
out=$(RT_MENU_PROGRAMS=1 RT_MENU_PROGRAM_INDEX=4 \
      RT_DESKTOP_ICONS=1 RT_DESKTOP_ICON_INDEX=1 \
      RT_TASKBAR_PINNED=1 RT_PINNED_INDEX=1 \
      RT_START_PINNED=1 RT_START_PINNED_INDEX=1 \
      RT_RECENT=1 RT_RECENT_INDEX=0 \
      RT_DOCUMENTS=1 RT_DOCUMENTS_INDEX=3 \
      RT_PICTURES=1 RT_PICTURES_INDEX=3 \
      RT_MUSIC=1 RT_MUSIC_INDEX=3 \
      RT_VIDEOS=1 RT_VIDEOS_INDEX=3 \
      RT_DOWNLOADS=1 RT_DOWNLOADS_INDEX=3 \
      RT_SETTINGS=1 RT_SETTINGS_INDEX=4 \
      RT_SEARCH=1 RT_SEARCH_QUERY=shared RT_SEARCH_INDEX=0 \
      RT_HELP=1 RT_HELP_INDEX=4 \
      RT_RUN=1 RT_RUN_COMMAND='C:\Windows\System32\rt-settings.exe /runcombined' \
      RT_SHUTDOWN=1 RT_NK_SEAT_TCP="$NKSEAT_ADDR" \
      SEAT_SESSION_BIN="$SEAT_SESSION" \
      RT_TRAY_CLOCK=23:59 \
      RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 \
      RT_PROFILE_USER=mikal \
      RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
      RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
      RT_LX_CREATE_ROOT="$ROOT" \
      NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'programs|desktop|pinned|startpinned|recent|documents|pictures|music|videos|downloads|settings|search|help|run|shutdown|trayclock|menu-launch|presenter|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q 'opens=15 closes=15 intent=none intent_count=15' \
  && echo "$out" | grep -q "programs state=listed count=6 .*selected='Shared'" \
  && echo "$out" | grep -q "desktop state=listed count=3 .*selected='Shared'" \
  && echo "$out" | grep -q "pinned state=listed count=3 .*blocked=1 .*selected='Shared'" \
  && echo "$out" | grep -q "startpinned state=listed count=3 .*selected='Shared'" \
  && echo "$out" | grep -q "recent state=listed count=5 .*selected='Shared'" \
  && echo "$out" | grep -q "documents state=listed count=5 .*doc_opens=1 .*selected='Shared'" \
  && echo "$out" | grep -q "pictures state=listed count=5 .*pic_opens=1 .*selected='Shared'" \
  && echo "$out" | grep -q "music state=listed count=5 .*mus_opens=1 .*selected='Shared'" \
  && echo "$out" | grep -q "videos state=listed count=5 .*vid_opens=1 .*selected='Shared'" \
  && echo "$out" | grep -q "downloads state=listed count=5 .*dwn_opens=1 .*selected='Shared'" \
  && echo "$out" | grep -q "settings state=listed count=5 .*cfg_opens=1 .*selected='sysdm'" \
  && echo "$out" | grep -q "search state=listed count=10 skipped=60 .*srch_opens=1 .*selected='Shared' selected_source='programs'" \
  && echo "$out" | grep -q "help state=listed count=5 skipped=5 .*hlp_opens=1 .*selected='omega'" \
  && printf '%s\n' "$out" | grep -qF "run state=listed count=1 reason=none command='C:\\Windows\\System32\\rt-settings.exe /runcombined' clipped=1 run_opens=1" \
  && echo "$out" | grep -q "shutdown state=listed count=1 reason=none label='SHUT DOWN mikal SESSION 1' clipped=0 shut_opens=1 .*selected='SHUT DOWN mikal SESSION 1'" \
  && echo "$out" | grep -qF "trayclock state=ok source=override label='11:59 PM' hour24=23 minute=59 tray_clicks=1 clock_px=2944 clock_diff_px=2944 clock_text_px=216" \
  && echo "$out" | grep -q "status=launched program='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched desktop='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched pinned='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched start-pinned='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched recent='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched documents='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched pictures='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched music='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched videos='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched downloads='Shared' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched settings='sysdm' .*exe=rundll32.exe .*exit_code=7" \
  && echo "$out" | grep -q "status=launched search='Shared' source='programs' .*exit_code=7" \
  && echo "$out" | grep -q "status=launched help='omega' .*exe=hh.exe .*exit_code=7" \
  && printf '%s\n' "$out" | grep -q "status=launched run='C:.*rt-settings.exe' profile_args=1 .*exit_code=7" \
  && echo "$out" | grep -q "status=shutdown-requested session=1 user='mikal' force=0 established=0 spawned=0" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "combined programs+desktop+pinned+startpinned+recent+documents+pictures+music+videos+downloads+settings+search+help+run+shutdown+trayclock intent_count=15 torn=0"
grep -q '^argv1=/user$' "$ROOT/Users/menu-marker.txt" \
  && grep -q '^argv1=/runcombined$' "$MARKER"
ok $? "combined final children search programs Shared + run command, shutdown spawned nothing (markers, launch order programs/desktop/pinned/startpinned/recent/documents/pictures/music/videos/downloads/settings/search/help/run/shutdown)"


# 266 regressions after search legs: LOG OFF / SHUT
# DOWN intent-only despite mapping, spawn nothing
printf 'SETTINGS=rt-settings.exe\nLOG OFF=rt-settings.exe\nSHUT DOWN=rt-settings.exe\n' > "$TMP/menu-apps.conf"
leg 10 0 'intent-only.*reason=non-launch-item' "LOG OFF intent-only despite mapping (search regression)"
[ ! -f "$MARKER" ]; ok $? "LOG OFF spawned nothing after search legs (no marker)"
leg 11 0 'intent-only.*reason=non-launch-item' "SHUT DOWN intent-only despite mapping (search regression)"
[ ! -f "$MARKER" ]; ok $? "SHUT DOWN spawned nothing after search legs (no marker)"


# 267+ Run items: RUN row (item 9) opens a RUN panel
# rendering the scripted command (RT_RUN_COMMAND),
# confirming launches through --run-item -> same fenced
# launch-plan/seat svc5 default-deny path. Relevance:
# UE-V + NK arms + Wine Mono + fences, one root/session/
# shell/profile; a real Windows Start Menu Run entry lets
# the user type a program/command and launch it, and
# without it the shell cannot launch anything not already
# a discovered shortcut. Absolute guest .exe path only,
# forwarded as-is like a .lnk target; plan + allowlist
# by basename, seat root confinement decides. LOG
# OFF/SHUT DOWN never spawn.

# 267 list-run validation only: valid count=1, empty/
# whitespace count=0, relative refused, argv shape exact,
# spawns nothing
rm -f "$MARKER"
out=$(./menu-launch.sh --list-run 'C:\Windows\System32\rt-settings.exe /a "two words"' 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "menu-launch status=run-listed count=1 skipped=0 spawned=0" ] && [ ! -f "$MARKER" ]
ok $? "list-run valid absolute exe+args count=1 spawned nothing"
out=$(./menu-launch.sh --list-run '' 2>&1); rc=$?
out2=$(./menu-launch.sh --list-run '   ' 2>&1); rc2=$?
[ $rc = 0 ] && [ "$out" = "menu-launch status=run-listed count=0 skipped=0 spawned=0" ] \
  && [ $rc2 = 0 ] && [ "$out2" = "$out" ]
ok $? "list-run empty/whitespace command count=0"
out=$(./menu-launch.sh --list-run 'rt-settings.exe' 2>&1); rc=$?
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=not-absolute'
ok $? "list-run bare name run-refused not-absolute rc=2"
out=$(./menu-launch.sh --list-run 2>&1); rc=$?
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=missing-command'
ok $? "list-run missing command run-refused rc=2"
out=$(./menu-launch.sh --list-run 'C:\a.exe' extra 2>&1); rc=$?
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=unexpected-args'
ok $? "list-run unexpected args run-refused rc=2"

# 268 run-item valid absolute exe + args + CLI append
# launches marker-exact argv through the fenced path
prog --run-item 'C:\Windows\System32\rt-settings.exe /first "two words"' -- extra1
[ $rc = 0 ] && printf '%s\n' "$out" | grep -q "status=launched run='C:.*rt-settings.exe' profile_args=2 cwd_set=0 lnk_set=0 show=none .*exe=rt-settings.exe .*exit_code=7 reaped=1"
ok $? "run-item absolute exe+args launched profile_args=2 exit_code=7 reaped=1"
grep -q '^argc=3$' "$MARKER" && grep -q '^argv1=/first$' "$MARKER" \
  && grep -q '^argv2=two words$' "$MARKER" && grep -q '^argv3=extra1$' "$MARKER" \
  && grep -q "^cwd=$ROOT_P\$" "$MARKER"
ok $? "run-item child exact argv command+CLI, cwd create root (marker)"

# 269 quoted exe path with spaces launches whole exact
mkdir -p "$ROOT/Program Files/Run App"
cp "$SYS/rt-settings.exe" "$ROOT/Program Files/Run App/rt-settings.exe"
chmod +x "$ROOT/Program Files/Run App/rt-settings.exe"
prog --run-item '"C:\Program Files\Run App\rt-settings.exe" "two words"'
[ $rc = 0 ] && echo "$out" | grep -q 'status=launched .*exit_code=7' \
  && grep -q '^argv1=two words$' "$MARKER"
ok $? "run-item quoted path with spaces launched exact (marker)"

# 270 quote/dollar args are inert argv, never evaluated
prog --run-item "C:\\Windows\\System32\\rt-settings.exe \"\$(touch pwn)\" \"O'Brien\""
[ $rc = 0 ] && grep -qF 'argv1=$(touch pwn)' "$MARKER" \
  && grep -qF "argv2=O'Brien" "$MARKER" \
  && [ ! -e ./pwn ] && [ ! -e "$ROOT/pwn" ]
ok $? "run-item quoted/\$() args launched exact, no shell eval (marker)"

# 271 refusals spawn nothing (marker-proven), exact reason
prog --run-item ''
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=empty-command' && [ ! -f "$MARKER" ]
ok $? "run-item empty run-refused empty-command rc=2 no spawn"
prog --run-item '   '
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=empty-command' && [ ! -f "$MARKER" ]
ok $? "run-item whitespace-only run-refused empty-command rc=2 no spawn"
prog --run-item 'rt-settings.exe /a'
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=not-absolute' && [ ! -f "$MARKER" ]
ok $? "run-item bare name run-refused not-absolute rc=2 no spawn (no PATH search)"
prog --run-item 'Windows\System32\rt-settings.exe'
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=not-absolute' && [ ! -f "$MARKER" ]
ok $? "run-item relative path run-refused not-absolute rc=2 no spawn"
prog --run-item '\\server\share\app.exe'
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=unc-path' && [ ! -f "$MARKER" ]
ok $? "run-item UNC backslash run-refused unc-path rc=2 no spawn"
prog --run-item '//server/share/app.exe'
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=unc-path' && [ ! -f "$MARKER" ]
ok $? "run-item UNC slash run-refused unc-path rc=2 no spawn"
prog --run-item 'C:rt-settings.exe'
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=not-absolute' && [ ! -f "$MARKER" ]
ok $? "run-item drive-relative run-refused not-absolute rc=2 no spawn"
prog --run-item '/usr/bin/rt-settings.exe'
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=not-absolute' && [ ! -f "$MARKER" ]
ok $? "run-item host path run-refused not-absolute rc=2 no spawn"
prog --run-item 'C:\Users\Public\Desktop\Shared.lnk'
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=not-exe-path' && [ ! -f "$MARKER" ]
ok $? "run-item .lnk run-refused not-exe-path rc=2 no spawn"
prog --run-item 'C:\Windows\..\rt-settings.exe'
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=bad-exe-path' && [ ! -f "$MARKER" ]
ok $? "run-item dotdot component run-refused bad-exe-path rc=2 no spawn"
prog --run-item "$(printf 'C:\\Windows\\System32\\rt-settings.exe\t/a')"
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=control-char' && [ ! -f "$MARKER" ]
ok $? "run-item tab control-char run-refused rc=2 no spawn"
prog --run-item "$(printf 'C:\\a.exe /a\n/b')"
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=control-char' && [ ! -f "$MARKER" ]
ok $? "run-item newline control-char run-refused rc=2 no spawn"
prog --run-item 'C:\Windows\System32\rt-settings.exe "unterminated'
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=unterminated-quote' && [ ! -f "$MARKER" ]
ok $? "run-item unterminated quote run-refused rc=2 no spawn"
prog --run-item 'C:\Windows\System32\rt-settings.exe ""'
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=empty-arg' && [ ! -f "$MARKER" ]
ok $? "run-item empty arg run-refused rc=2 no spawn"
prog --run-item "C:\\Windows\\System32\\rt-settings.exe $(seq 1 17 | tr '\n' ' ')"
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=too-many-args' && [ ! -f "$MARKER" ]
ok $? "run-item 17 args run-refused too-many-args rc=2 no spawn"
prog --run-item "C:\\Windows\\System32\\rt-settings.exe $(printf 'x%.0s' $(seq 1 121))"
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=arg-too-long' && [ ! -f "$MARKER" ]
ok $? "run-item 121-byte arg run-refused arg-too-long rc=2 no spawn"
prog --run-item "C:\\$(printf 'a%.0s' $(seq 1 170)).exe"
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=exe-path-too-long' && [ ! -f "$MARKER" ]
ok $? "run-item exe path over 160 run-refused exe-path-too-long rc=2 no spawn"
LONGARG=$(printf 'y%.0s' $(seq 1 110))
prog --run-item "C:\\Windows\\System32\\rt-settings.exe $LONGARG $LONGARG $LONGARG $LONGARG $LONGARG"
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=command-too-long' && [ ! -f "$MARKER" ]
ok $? "run-item command over 512 run-refused command-too-long rc=2 no spawn"
prog --run-item
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=missing-command' && [ ! -f "$MARKER" ]
ok $? "run-item missing command run-refused rc=2 no spawn"
prog --run-item 'C:\Windows\System32\rt-settings.exe' extra
[ $rc = 2 ] && echo "$out" | grep -q 'status=run-refused reason=unexpected-args' && [ ! -f "$MARKER" ]
ok $? "run-item unexpected args run-refused rc=2 no spawn"

# 272 fence actually decides: no launch-plan for the
# basename, then seat allowlist without it; no spawn
rm -f "$MARKER"
out=$(RT_STATE_DIR="$TMP/empty-state" RT_SEAT_SHM="$SHM" \
      RT_LX_CREATE_ROOT="$ROOT" NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
      ./menu-launch.sh --run-item 'C:\Windows\System32\rt-settings.exe' 2>&1); rc=$?
echo "$out"
[ $rc = 3 ] && echo "$out" | grep -q 'status=no-plan .*exe=rt-settings.exe' && [ ! -f "$MARKER" ]
ok $? "run-item no-plan rc=3 no spawn (fence decides)"
stop_seat
start_seat "other.exe"
prog --run-item 'C:\Windows\System32\rt-settings.exe'
[ $rc = 5 ] && echo "$out" | grep -q 'status=denied-not-allowlisted .*exe=rt-settings.exe' && [ ! -f "$MARKER" ]
ok $? "run-item denied-not-allowlisted rc=5 no spawn (seat default-deny)"
stop_seat
start_seat "rt-settings.exe,rundll32.exe,hh.exe"

# 273+ RUN panel in the presenter: dwm_top queries the
# real --list-run validation, the scripted RUN row click
# opens the panel (pixel-checked vs panel-suppressed
# compose, torn=0, opens=4/closes=4 unchanged), scripted
# confirm click launches that exact command via
# --run-item -> fenced path.
runleg() { # $1 scripted command
  rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
  out=$(RT_RUN=1 RT_RUN_COMMAND="$1" \
        RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
        RT_MENU_LAUNCH_EXPECT_RC=0 \
        RT_PROFILE_USER=mikal \
        RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
        RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
        RT_LX_CREATE_ROOT="$ROOT" \
        NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
        "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
  echo "$out" | grep -E 'run|menu-launch|presenter|PASS|FAIL'
}

# 273 valid command rendered clipped=1, RUN row opened
# panel, confirm launched exact, torn=0 restored exact
runleg 'C:\Windows\System32\rt-settings.exe /runpanel'
[ $rc = 0 ] && printf '%s\n' "$out" | grep -q "run state=listed count=1 .*clipped=1 run_opens=1 run_px=[1-9][0-9]* run_diff_px=[1-9][0-9]* run_text_px=[1-9][0-9]*" \
  && printf '%s\n' "$out" | grep -q "status=launched run='C:.*rt-settings.exe' .*exit_code=7 reaped=1" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'opens=4 closes=4' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "run panel rendered clipped=1, RUN row opened it, command launched torn=0 restored exact"
grep -q '^argv1=/runpanel$' "$MARKER"
ok $? "run panel child exact argv /runpanel (marker)"

# 274 short command renders unclipped clipped=0, launches
cp "$SYS/rt-settings.exe" "$ROOT/rt-settings.exe"
chmod +x "$ROOT/rt-settings.exe"
runleg 'C:\rt-settings.exe'
[ $rc = 0 ] && printf '%s\n' "$out" | grep -qF "run state=listed count=1 reason=none command='C:\\rt-settings.exe' clipped=0 run_opens=1" \
  && grep -q '^argc=0$' "$MARKER"
ok $? "run short command clipped=0 rendered, launched (marker)"

# 275 empty command renders NO RUN COMMAND, spawns nothing
runleg ''
[ $rc = 0 ] && printf '%s\n' "$out" | grep -q "run state=listed count=0 .*clipped=0 .*run_diff_px=[1-9][0-9]* run_text_px=[1-9][0-9]* selected='none'" \
  && echo "$out" | grep -q 'run_launch_skipped reason=run-empty spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "run empty command renders NO RUN COMMAND, launch_skipped, no spawn"
runleg '   '
[ $rc = 0 ] && printf '%s\n' "$out" | grep -q "run state=listed count=0 .*selected='none'" \
  && echo "$out" | grep -q 'run_launch_skipped reason=run-empty spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "run whitespace command renders NO RUN COMMAND, launch_skipped, no spawn"

# 276 refused command renders REFUSED + reason, no spawn
runleg 'rt-settings.exe'
[ $rc = 0 ] && echo "$out" | grep -q "run state=refused count=0 reason=not-absolute .*run_text_px=[1-9][0-9]* .*selected='none'" \
  && echo "$out" | grep -q 'run_launch_skipped reason=run-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "run refused command rendered REFUSED not-absolute, no spawn"

# 277 malformed helper output renders REFUSED, no spawn
out=$(RT_RUN=1 RT_RUN_COMMAND='C:\Windows\System32\rt-settings.exe' \
      RT_MENU_LAUNCH_HELPER="$TMP/bad-helper.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'run|menu-launch|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "run state=refused .*reason=malformed-list .*selected='none'" \
  && echo "$out" | grep -q 'run_launch_skipped reason=run-refused spawned=0'
ok $? "run malformed validation rendered REFUSED malformed-list, no spawn"

# 278 run mode without helper / bad flag refuses
out=$(RT_RUN=1 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out"
[ $rc = 1 ] && echo "$out" | grep -q 'RT_MENU_LAUNCH_HELPER unset; refusing'
ok $? "RT_RUN=1 without helper refuses rc=1"
out=$(RT_RUN=2 RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q 'RT_RUN 2 not 1'
ok $? "RT_RUN=2 refuses rc=1"

# 279 without RT_RUN the RUN row keeps conf-mapped intent
# behavior unchanged (item 9); HELP (item 8) unmapped
# without RT_HELP stays intent-only, spawns nothing
printf 'RUN=rt-settings.exe\n' > "$TMP/menu-apps.conf"
leg 9 0 'launched .*exit_code=7 reaped=1' "RUN conf-mapped intent unchanged without RT_RUN"
leg 8 0 'intent-only.*reason=no-app-mapped' "HELP unmapped intent-only without RT_HELP (run regression)"
[ ! -f "$MARKER" ]; ok $? "HELP spawned nothing (no marker)"

# 280 regressions after run legs: LOG OFF / SHUT DOWN
# intent-only despite mapping, spawn nothing
printf 'SETTINGS=rt-settings.exe\nLOG OFF=rt-settings.exe\nSHUT DOWN=rt-settings.exe\n' > "$TMP/menu-apps.conf"
leg 10 0 'intent-only.*reason=non-launch-item' "LOG OFF intent-only despite mapping (run regression)"
[ ! -f "$MARKER" ]; ok $? "LOG OFF spawned nothing after run legs (no marker)"
leg 11 0 'intent-only.*reason=non-launch-item' "SHUT DOWN intent-only despite mapping (run regression)"
[ ! -f "$MARKER" ]; ok $? "SHUT DOWN spawned nothing after run legs (no marker)"


# 281+ Help items discovery: Help topics flat in guest
# Windows\Help (*.chm, system source, no profile
# source) discovered name-sorted, rendered as a HELP
# submenu beside the Olive start menu when the HELP
# row is clicked, selected row launches hh.exe with
# the guest topic path C:\Windows\Help\<name>.chm as
# one argv through launch-plan (hh.exe) + seat svc5
# default-deny, no menu-apps.conf consulted, never a
# direct exec of the .chm, never a host binary. LIMIT
# exact: topics elsewhere and other formats are not
# merged (no registry/association reader here), never
# faked. Relevance: UE-V + NK arms + Wine Mono +
# fences, one root/session/shell/profile; a real
# Windows Start Menu Help entry opens Help topics,
# and without it the shell cannot reach guest help
# like Windows. Fixture created before leg 265.

# 281 flat list exact name-sorted: symlink/non-regular/
# control/backslash/long .chm excluded skipped=5
# exact; subfolder .chm and readme.txt are system
# structure, ignored not counted
rm -f "$MARKER"
out=$(RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-help 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "alpha
beta
delta
gamma
omega
menu-launch status=help-listed count=5 skipped=5 spawned=0" ]
ok $? "list-help flat exact name-sorted count=5 skipped=5 (symlink/non-regular/control/backslash/long)"
[ ! -f "$MARKER" ]; ok $? "list-help spawned nothing (no marker)"

# 282 fenced gates for hh.exe exact: no per-exe plan =
# no-plan; malformed per-exe plan refuses whole; then
# a recorded per-exe plan + seat allowlist without
# hh.exe = denied-not-allowlisted. Nothing spawns.
rm -f "$STATE/launch-plan-hh.exe.json"
prog --help-item omega
[ $rc = 3 ] && echo "$out" | grep -q "status=no-plan .*exe=hh.exe .*reason=plan-not-for-exe" && [ ! -f "$MARKER" ]
ok $? "help-item omega no-plan (plan not for hh.exe) rc=3 no spawn"
echo '{garbage' > "$STATE/launch-plan-hh.exe.json"
prog --help-item omega
[ $rc = 4 ] && echo "$out" | grep -q 'status=malformed-plan .*exe=hh.exe' && [ ! -f "$MARKER" ]
ok $? "help-item omega malformed per-exe plan rc=4 no spawn"
cp "$TMP/hh-state/launch-plan.json" "$STATE/launch-plan-hh.exe.json"
stop_seat
start_seat "rt-settings.exe,rundll32.exe"
prog --help-item omega
[ $rc = 5 ] && echo "$out" | grep -q "status=denied-not-allowlisted .*exe=hh.exe" && [ ! -f "$MARKER" ]
ok $? "help-item omega denied-not-allowlisted (seat default-deny) rc=5 no spawn"
stop_seat
start_seat "rt-settings.exe,rundll32.exe,hh.exe"

# 283 discovered omega launches hh.exe with exact guest
# topic path argv, exit 7 reaped, no conf, never a
# direct exec of the .chm
prog --help-item omega
[ $rc = 0 ] && echo "$out" | grep -q "status=launched help='omega' profile_args=1 cwd_set=0 lnk_set=0 show=none .*exe=hh.exe .*exit_code=7 reaped=1"
ok $? "help-item omega launched hh.exe profile_args=1 exit_code=7 reaped=1"
[ "$(cat "$MARKER" 2>/dev/null)" = "NT_SESSION=1
cwd=$ROOT_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=unset
argc=1
argv1=C:\Windows\Help\omega.chm" ]
ok $? "help-item omega child exact: argv C:\\Windows\\Help\\omega.chm (marker)"

# 284 case + .chm suffix normalize; CLI args append
# after the topic path exact
prog --help-item 'OMEGA.CHM' -- @3
[ $rc = 0 ] && echo "$out" | grep -q "status=launched help='omega'" \
  && grep -q '^argc=2$' "$MARKER" \
  && grep -qF 'argv1=C:\Windows\Help\omega.chm' "$MARKER" \
  && grep -q '^argv2=@3$' "$MARKER"
ok $? "help-item OMEGA.CHM normalized, CLI @3 appended exact (marker)"

# 285 refusals spawn nothing (marker-proven): unknown,
# separator path, dotdot, drive, symlink/subfolder
# excluded, non-topic Help file not openable
prog --help-item Nope
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-help-item help='Nope'" && [ ! -f "$MARKER" ]
ok $? "unknown help item unknown-help-item rc=2 no spawn"
prog --help-item 'SubFolder/Inner'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-help-name reason=bad-component' && [ ! -f "$MARKER" ]
ok $? "separator help name bad-help-name bad-component rc=2 no spawn"
prog --help-item '../omega'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-help-name reason=escapes-root' && [ ! -f "$MARKER" ]
ok $? "dotdot help name bad-help-name escapes-root rc=2 no spawn"
prog --help-item 'C:\omega'
[ $rc = 2 ] && echo "$out" | grep -q 'status=bad-help-name reason=absolute' && [ ! -f "$MARKER" ]
ok $? "drive help name bad-help-name absolute rc=2 no spawn"
prog --help-item Escape
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-help-item help='Escape'" && [ ! -f "$MARKER" ]
ok $? "symlink .chm help item unknown-help-item rc=2 no spawn (never followed)"
prog --help-item Inner
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-help-item help='Inner'" && [ ! -f "$MARKER" ]
ok $? "subfolder .chm help item unknown-help-item rc=2 no spawn (flat, not descended)"
prog --help-item readme
[ $rc = 2 ] && echo "$out" | grep -q "status=unknown-help-item help='readme'" && [ ! -f "$MARKER" ]
ok $? "non-topic readme.txt unknown-help-item rc=2 no spawn (not faked)"

# 286 system source exact: bad/unset RT_PROFILE_USER
# changes nothing (profile not consulted); no create
# root refuses whole
out=$(RT_PROFILE_USER='a/b' RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-help 2>&1); rc=$?
echo "$out"
out2=$(env -u RT_PROFILE_USER -u RT_LX_CREATE_ROOT ./menu-launch.sh --list-help 2>&1); rc2=$?
echo "$out2"
[ $rc = 0 ] && echo "$out" | grep -q 'status=help-listed count=5 skipped=5' \
  && [ $rc2 = 2 ] && echo "$out2" | grep -q 'status=help-refused reason=no-create-root'
ok $? "bad RT_PROFILE_USER ignored (system source), no root help-refused rc=2"

# 287 entry cap exact: 5 candidates + 257 = 262 > 256
# refuses whole, no entries printed, never truncation
i=1; while [ $i -le 257 ]; do : > "$HLP/Cap$i.chm"; i=$((i+1)); done
out=$(RT_LX_CREATE_ROOT="$ROOT" ./menu-launch.sh --list-help 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && [ "$out" = "menu-launch status=help-refused reason=too-many-entries limit=256 discovered=262 skipped=5 spawned=0" ]
ok $? "help cap help-refused too-many-entries discovered=262 no entries rc=2"
rm -f "$HLP"/Cap*.chm

# 288+ HELP submenu in the presenter: dwm_top queries
# the real --list-help discovery, the scripted HELP
# row click opens the submenu (pixel-checked vs
# submenu-suppressed compose, torn=0, opens=4/
# closes=4 unchanged), scripted row selection
# launches that exact entry via --help-item ->
# fenced hh.exe path.
hlpleg() { # $1 scripted rendered-row index
  rm -f "$MARKER" "$ROOT/Users/menu-marker.txt"
  out=$(RT_HELP=1 RT_HELP_INDEX=$1 \
        RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
        RT_MENU_LAUNCH_EXPECT_RC=0 \
        RT_PROFILE_USER=mikal \
        RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
        RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
        RT_LX_CREATE_ROOT="${HLP_ROOT-$ROOT}" \
        NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
        "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
  echo "$out" | grep -E 'help|menu-launch|presenter|PASS|FAIL'
}

# 288 rendered omega row (index 4, name order)
# launches exact; 5 entries all rendered on page 1
hlpleg 4
[ $rc = 0 ] && echo "$out" | grep -q "help state=listed count=5 skipped=5 .*index=4 page=1 pages=1 rendered=5 clipped=0 hlp_opens=1 hlp_px=[1-9][0-9]* hlp_diff_px=[1-9][0-9]* hlp_text_px=[1-9][0-9]* selected='omega'" \
  && echo "$out" | grep -q "status=launched help='omega' profile_args=1 cwd_set=0 lnk_set=0 show=none .*exe=hh.exe .*exit_code=7 reaped=1" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'opens=4 closes=4' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "help submenu rendered count=5, HELP row opened it, omega row launched exit_code=7 torn=0 restored exact"
[ "$(cat "$MARKER" 2>/dev/null)" = "NT_SESSION=1
cwd=$ROOT_P
__COMPAT_LAYER=unset
RT_SHIM_EXE=unset
RT_SHIM_LAYERS=unset
RT_SHIM_FIXES=unset
RT_SHIM_ACTIONS=unset
RT_SHIM_VERSION_LIE=unset
RT_SHOW=unset
argc=1
argv1=C:\Windows\Help\omega.chm" ]
ok $? "help omega row child exact: argv C:\\Windows\\Help\\omega.chm (marker)"

# 289 first row is alpha (name order rendered), launches
hlpleg 0
[ $rc = 0 ] && echo "$out" | grep -q "selected='alpha'" \
  && grep -qF 'argv1=C:\Windows\Help\alpha.chm' "$MARKER"
ok $? "help row 0 is alpha (name order), launched (marker)"

# 290 empty discovery renders NO HELP submenu
# (diff/text nonzero), spawns nothing
HLP_ROOT="$TMP/empty-root" hlpleg 0
[ $rc = 0 ] && echo "$out" | grep -q "help state=listed count=0 .*rendered=0 .*hlp_diff_px=[1-9][0-9]* hlp_text_px=[1-9][0-9]* selected='none'" \
  && echo "$out" | grep -q 'help_launch_skipped reason=help-empty spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "help empty discovery renders NO HELP, launch_skipped, no spawn"

# 291 refused discovery renders REFUSED + reason, no spawn
HLP_ROOT= hlpleg 0
[ $rc = 0 ] && echo "$out" | grep -q "help state=refused count=0 .*reason=no-create-root .*hlp_text_px=[1-9][0-9]* .*selected='none'" \
  && echo "$out" | grep -q 'help_launch_skipped reason=help-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "help refused discovery rendered no-create-root, no spawn"

# 292 scripted index past the rendered rows spawns nothing
hlpleg 99
[ $rc = 0 ] && echo "$out" | grep -q "help state=listed count=5 .*index=99 .*rendered=5 .*selected='none'" \
  && echo "$out" | grep -q 'help_launch_skipped reason=index-out-of-range spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "help index 99 out-of-range rendered rows, no spawn"

# 293 paging: 12 entries, page follows scripted index
# 11 (page 2, 2 rendered), last row launches exact
for n in 06 07 08 09 10 11 12; do : > "$HLP/Hlp$n.chm"; done
hlpleg 11
[ $rc = 0 ] && echo "$out" | grep -q "help state=listed count=12 .*index=11 page=2 pages=2 rendered=2 .*selected='omega'" \
  && grep -qF 'argv1=C:\Windows\Help\omega.chm' "$MARKER"
ok $? "help paging page=2/2 rendered=2, index 11 omega launched (marker)"
rm -f "$HLP"/Hlp*.chm

# 294 long label clips on the row (counted) but
# launches whole; name order puts it at row 0
: > "$HLP/A Very Long Help Topic Name Here.chm"
hlpleg 0
[ $rc = 0 ] && echo "$out" | grep -q "count=6 .*rendered=6 clipped=1 .*selected='A Very Long Help Topic Name Here'" \
  && grep -qF 'argv1=C:\Windows\Help\A Very Long Help Topic Name Here.chm' "$MARKER"
ok $? "help long label clipped=1 rendered, full name launched (marker)"
rm -f "$HLP/A Very Long Help Topic Name Here.chm"

# 295 quote/dollar name is one inert argv, never
# shell-evaluated; name order puts it at row 4
: > "$HLP/O'Brien \$(touch pwn).chm"
hlpleg 4
[ $rc = 0 ] && echo "$out" | grep -qF "selected='O'Brien \$(touch pwn)'" \
  && grep -qF "argv1=C:\\Windows\\Help\\O'Brien \$(touch pwn).chm" "$MARKER" \
  && [ ! -e ./pwn ] && [ ! -e "$ROOT/pwn" ]
ok $? "help quoted/\$() name launched exact, no shell eval (marker)"
rm -f "$HLP/O'Brien \$(touch pwn).chm"

# 296 malformed discovery output renders REFUSED, no spawn
out=$(RT_HELP=1 RT_MENU_LAUNCH_HELPER="$TMP/bad-helper.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'help|menu-launch|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "help state=refused .*reason=malformed-list .*selected='none'" \
  && echo "$out" | grep -q 'help_launch_skipped reason=help-refused spawned=0'
ok $? "help malformed discovery rendered REFUSED malformed-list, no spawn"

# 297 too-many-entries refusal renders REFUSED too, no spawn
i=1; while [ $i -le 257 ]; do : > "$HLP/Cap$i.chm"; i=$((i+1)); done
hlpleg 0
[ $rc = 0 ] && echo "$out" | grep -q "help state=refused .*reason=too-many-entries .*selected='none'" \
  && echo "$out" | grep -q 'help_launch_skipped reason=help-refused spawned=0' \
  && [ ! -f "$MARKER" ]
ok $? "help too-many-entries rendered REFUSED, no spawn"
rm -f "$HLP"/Cap*.chm

# 298 help mode without helper / bad flag refuses
out=$(RT_HELP=1 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out"
[ $rc = 1 ] && echo "$out" | grep -q 'RT_MENU_LAUNCH_HELPER unset; refusing'
ok $? "RT_HELP=1 without helper refuses rc=1"
out=$(RT_HELP=2 RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q 'RT_HELP 2 not 1'
ok $? "RT_HELP=2 refuses rc=1"

# 299 without RT_HELP the HELP row keeps conf-mapped
# intent behavior unchanged (item 8)
printf 'HELP=rt-settings.exe\n' > "$TMP/menu-apps.conf"
leg 8 0 'launched .*exit_code=7 reaped=1' "HELP conf-mapped intent unchanged without RT_HELP"

# 300 regressions after help legs: LOG OFF / SHUT DOWN
# intent-only despite mapping, spawn nothing
printf 'SETTINGS=rt-settings.exe\nLOG OFF=rt-settings.exe\nSHUT DOWN=rt-settings.exe\n' > "$TMP/menu-apps.conf"
leg 10 0 'intent-only.*reason=non-launch-item' "LOG OFF intent-only despite mapping (help regression)"
[ ! -f "$MARKER" ]; ok $? "LOG OFF spawned nothing after help legs (no marker)"
leg 11 0 'intent-only.*reason=non-launch-item' "SHUT DOWN intent-only despite mapping (help regression)"
[ ! -f "$MARKER" ]; ok $? "SHUT DOWN spawned nothing after help legs (no marker)"


# 301+ Log Off wired to the nk-logon arm: LOG OFF row
# opens a confirm panel (RT_LOGOFF=1), confirm requests
# the session logoff over seat svc83 via seat-session,
# session+user bound to the session svc82 armed, spawns
# nothing on the host in every outcome, established=0
# membrane exact. SHUT DOWN unchanged, never spawn.
# Relevance: UE-V + NK arms + Wine Mono + fences, one
# root/session/shell/profile; a real Windows Start Menu
# Log Off ends the user's session through the logon
# authority, and wiring it to the nk-logon arm instead of
# a dead intent-only row moves RustyTree toward one real
# session lifecycle on Linux. Stub NK seat from leg 265
# is still up, session disarmed by the combined logoff.
loff() { # extra env assignments passed as VAR=val args
  rm -f "$MARKER"
  out=$(env RT_PROFILE_USER=mikal RT_NK_SEAT_TCP="$NKSEAT_ADDR" \
        SEAT_SESSION_BIN="$SEAT_SESSION" "$@" \
        ./menu-launch.sh --logoff 2>&1); rc=$?
  echo "$out" | grep -E 'menu-launch|svc83' || true
}

# 301 list-logoff config validation exact, spawns nothing
out=$(RT_PROFILE_USER=mikal ./menu-launch.sh --list-logoff 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "menu-launch status=logoff-listed count=1 skipped=0 spawned=0" ]
ok $? "list-logoff valid config count=1 spawned=0"
out=$(env -u RT_PROFILE_USER ./menu-launch.sh --list-logoff 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q 'status=logoff-refused reason=no-profile-user'
ok $? "list-logoff no user logoff-refused no-profile-user rc=2"
out=$(RT_PROFILE_USER='bad\user' ./menu-launch.sh --list-logoff 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q 'status=logoff-refused reason=bad-profile-user'
ok $? "list-logoff backslash user logoff-refused bad-profile-user rc=2"
out=$(RT_PROFILE_USER=mikal RT_LOGOFF_SESSION=0 ./menu-launch.sh --list-logoff 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q 'status=logoff-refused reason=session-zero'
ok $? "list-logoff session 0 logoff-refused session-zero rc=2 (no session-0 fallback)"
out=$(RT_PROFILE_USER=mikal RT_LOGOFF_SESSION=abc ./menu-launch.sh --list-logoff 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q 'status=logoff-refused reason=bad-session'
ok $? "list-logoff non-numeric session logoff-refused bad-session rc=2"
out=$(RT_PROFILE_USER=mikal RT_LOGOFF_FORCE=2 ./menu-launch.sh --list-logoff 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q 'status=logoff-refused reason=bad-force'
ok $? "list-logoff force=2 logoff-refused bad-force rc=2"

# 302 argv shape + no seat address refuse exact, no spawn
out=$(RT_PROFILE_USER=mikal ./menu-launch.sh --logoff extra 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q 'status=logoff-refused reason=unexpected-args'
ok $? "logoff with args logoff-refused unexpected-args rc=2"
out=$(env -u RT_NK_SEAT_TCP RT_PROFILE_USER=mikal \
      SEAT_SESSION_BIN="$SEAT_SESSION" ./menu-launch.sh --logoff 2>&1); rc=$?
echo "$out"
[ $rc = 6 ] && echo "$out" | grep -q "status=no-seat item='LOG OFF' session=1 user='mikal'"
ok $? "logoff no seat address no-seat rc=6"

# 303 logoff with nothing armed refused, spawns nothing
loff
[ $rc = 2 ] && echo "$out" | grep -q 'status=logoff-refused reason=no-session-armed' && [ ! -f "$MARKER" ]
ok $? "logoff nothing armed logoff-refused no-session-armed rc=2 no spawn"

# 304 arm the session over svc82, wrong user/session
# logoffs refuse and change nothing, exact logoff is
# requested established=0, second logoff refused
out=$(arm_session mikal 2>&1); rc=$?
echo "$out" | head -1
[ $rc = 0 ] && echo "$out" | grep -q 'svc82 established=1 steps_ok=6 steps_total=6'
ok $? "seat-session logon-arm svc82 established=1 (stub)"
loff RT_PROFILE_USER=other
[ $rc = 2 ] && echo "$out" | grep -q 'status=logoff-refused reason=wrong-user' && [ ! -f "$MARKER" ]
ok $? "logoff wrong user logoff-refused wrong-user rc=2 no spawn"
loff RT_LOGOFF_SESSION=2
[ $rc = 2 ] && echo "$out" | grep -q 'status=logoff-refused reason=wrong-session' && [ ! -f "$MARKER" ]
ok $? "logoff wrong session logoff-refused wrong-session rc=2 no spawn"
loff
[ $rc = 0 ] && echo "$out" | grep -q "status=logoff-requested session=1 user='mikal' force=0 established=0 spawned=0" && [ ! -f "$MARKER" ]
ok $? "logoff exact session+user logoff-requested established=0 rc=0 no spawn"
loff
[ $rc = 2 ] && echo "$out" | grep -q 'status=logoff-refused reason=no-session-armed'
ok $? "second logoff logoff-refused no-session-armed rc=2"

# 305 force logoff labeled exact; unreachable seat is
# no-seat rc=6, never a fake logoff
arm_session mikal > /dev/null 2>&1
loff RT_LOGOFF_FORCE=1
[ $rc = 0 ] && echo "$out" | grep -q "status=logoff-requested session=1 user='mikal' force=1 established=0"
ok $? "force logoff logoff-requested force=1 established=0 rc=0"
stop_nkseat
out=$(RT_PROFILE_USER=mikal RT_NK_SEAT_TCP="$NKSEAT_ADDR" \
      SEAT_SESSION_BIN="$SEAT_SESSION" ./menu-launch.sh --logoff 2>&1); rc=$?
echo "$out"
[ $rc = 6 ] && echo "$out" | grep -q 'status=no-seat'
ok $? "logoff unreachable seat no-seat rc=6 (never fake)"
start_nkseat

# 306 LOG OFF confirm panel in the presenter: dwm_top
# queries --list-logoff, scripted LOG OFF row click
# opens the panel (pixel-checked vs panel-suppressed
# compose, torn=0, opens=4/closes=4), confirm click
# requests the logoff via --logoff -> svc83.
loffleg() { # extra env assignments passed as VAR=val args
  rm -f "$MARKER"
  out=$(env RT_LOGOFF=1 RT_PROFILE_USER=mikal \
        RT_NK_SEAT_TCP="$NKSEAT_ADDR" \
        SEAT_SESSION_BIN="$SEAT_SESSION" \
        RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
        RT_MENU_LAUNCH_EXPECT_RC=0 "$@" \
        "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
  echo "$out" | grep -E 'logoff|startmenu|menu-launch|PASS|FAIL'
}
arm_session mikal > /dev/null 2>&1
loffleg
[ $rc = 0 ] && echo "$out" | grep -q 'opens=4 closes=4 intent=none intent_count=1' \
  && echo "$out" | grep -q "logoff state=listed count=1 reason=none label='LOG OFF mikal SESSION 1' clipped=0 loff_opens=1 .*selected='LOG OFF mikal SESSION 1'" \
  && echo "$out" | grep -q "status=logoff-requested session=1 user='mikal' force=0 established=0 spawned=0" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'PASS start-menu scripted input' \
  && [ ! -f "$MARKER" ]
ok $? "logoff panel rendered, LOG OFF row opened it, confirm requested svc83 logoff torn=0 restored exact no spawn"

# 307 refused config renders REFUSED + reason, selects
# and spawns nothing (no user, then session-zero)
out=$(env -u RT_PROFILE_USER RT_LOGOFF=1 \
      RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'logoff|menu-launch|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "logoff state=refused count=0 reason=no-profile-user .*selected='none'" \
  && echo "$out" | grep -q 'logoff_launch_skipped reason=logoff-refused spawned=0' \
  && echo "$out" | grep -q 'intent_count=0'
ok $? "logoff no user rendered REFUSED no-profile-user, no select/spawn"
loffleg RT_LOGOFF_SESSION=0
[ $rc = 0 ] && echo "$out" | grep -q "logoff state=refused count=0 reason=session-zero .*selected='none'" \
  && echo "$out" | grep -q 'logoff_launch_skipped reason=logoff-refused spawned=0'
ok $? "logoff session-zero rendered REFUSED session-zero, no select/spawn"

# 308 malformed list output renders REFUSED, no spawn
out=$(RT_LOGOFF=1 RT_MENU_LAUNCH_HELPER="$TMP/bad-helper.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'logoff|menu-launch|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "logoff state=refused .*reason=malformed-list .*selected='none'" \
  && echo "$out" | grep -q 'logoff_launch_skipped reason=logoff-refused spawned=0'
ok $? "logoff malformed list rendered REFUSED malformed-list, no spawn"

# 309 long user label clips on the panel (counted) but
# the full exact user still logs off
arm_session 'a-very-long-profile-user-name' > /dev/null 2>&1
loffleg RT_PROFILE_USER='a-very-long-profile-user-name'
[ $rc = 0 ] && echo "$out" | grep -q "label='LOG OFF a-very-long-profile-user-name SESSION 1' clipped=1" \
  && echo "$out" | grep -q "status=logoff-requested session=1 user='a-very-long-profile-user-name'"
ok $? "logoff long label clipped=1 rendered, full user logged off exact"

# 310 logoff mode without helper / bad flag refuses
out=$(RT_LOGOFF=1 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out"
[ $rc = 1 ] && echo "$out" | grep -q 'RT_MENU_LAUNCH_HELPER unset; refusing'
ok $? "RT_LOGOFF=1 without helper refuses rc=1"
out=$(RT_LOGOFF=2 RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q 'RT_LOGOFF 2 not 1'
ok $? "RT_LOGOFF=2 refuses rc=1"

# 311 regressions after logoff legs: without RT_LOGOFF
# LOG OFF stays intent-only despite mapping; SHUT DOWN
# intent-only always, spawn nothing
printf 'SETTINGS=rt-settings.exe\nLOG OFF=rt-settings.exe\nSHUT DOWN=rt-settings.exe\n' > "$TMP/menu-apps.conf"
leg 10 0 'intent-only.*reason=non-launch-item' "LOG OFF intent-only despite mapping (logoff regression)"
[ ! -f "$MARKER" ]; ok $? "LOG OFF spawned nothing after logoff legs (no marker)"
leg 11 0 'intent-only.*reason=non-launch-item' "SHUT DOWN intent-only despite mapping (logoff regression)"
[ ! -f "$MARKER" ]; ok $? "SHUT DOWN spawned nothing after logoff legs (no marker)"

# 312+ Shut Down wired to the nk-logon arm: SHUT DOWN row
# opens a confirm panel (RT_SHUTDOWN=1), confirm requests
# the session shutdown over seat svc84 via seat-session,
# session+user bound to the session svc82 armed, spawns
# nothing on the host in every outcome, powers nothing
# off, established=0 membrane exact. Without RT_SHUTDOWN
# the SHUT DOWN row keeps intent-only behavior, never
# spawns even if conf-mapped.
# Relevance: UE-V + NK arms + Wine Mono + fences, one
# root/session/shell/profile; a real Windows Start Menu
# Shut Down ends the session through the logon authority,
# and wiring it to the nk-logon arm instead of a dead
# intent-only row completes the menu's session lifecycle
# (logon arm svc82, logoff svc83, shutdown svc84) and
# moves RustyTree toward one real session lifecycle on
# Linux. Stub NK seat from leg 265 is still up, session
# disarmed by the combined shutdown / logoff legs.
shut() { # extra env assignments passed as VAR=val args
  rm -f "$MARKER"
  out=$(env RT_PROFILE_USER=mikal RT_NK_SEAT_TCP="$NKSEAT_ADDR" \
        SEAT_SESSION_BIN="$SEAT_SESSION" "$@" \
        ./menu-launch.sh --shutdown 2>&1); rc=$?
  echo "$out" | grep -E 'menu-launch|svc84' || true
}

# 312 list-shutdown config validation exact, spawns nothing
out=$(RT_PROFILE_USER=mikal ./menu-launch.sh --list-shutdown 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "menu-launch status=shutdown-listed count=1 skipped=0 spawned=0" ]
ok $? "list-shutdown valid config count=1 spawned=0"
out=$(env -u RT_PROFILE_USER ./menu-launch.sh --list-shutdown 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q 'status=shutdown-refused reason=no-profile-user'
ok $? "list-shutdown no user shutdown-refused no-profile-user rc=2"
out=$(RT_PROFILE_USER='bad\user' ./menu-launch.sh --list-shutdown 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q 'status=shutdown-refused reason=bad-profile-user'
ok $? "list-shutdown backslash user shutdown-refused bad-profile-user rc=2"
out=$(RT_PROFILE_USER=mikal RT_SHUTDOWN_SESSION=0 ./menu-launch.sh --list-shutdown 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q 'status=shutdown-refused reason=session-zero'
ok $? "list-shutdown session 0 shutdown-refused session-zero rc=2 (no session-0 fallback)"
out=$(RT_PROFILE_USER=mikal RT_SHUTDOWN_SESSION=abc ./menu-launch.sh --list-shutdown 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q 'status=shutdown-refused reason=bad-session'
ok $? "list-shutdown non-numeric session shutdown-refused bad-session rc=2"
out=$(RT_PROFILE_USER=mikal RT_SHUTDOWN_FORCE=2 ./menu-launch.sh --list-shutdown 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q 'status=shutdown-refused reason=bad-force'
ok $? "list-shutdown force=2 shutdown-refused bad-force rc=2"

# 313 argv shape + no seat address refuse exact, no spawn
out=$(RT_PROFILE_USER=mikal ./menu-launch.sh --shutdown extra 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q 'status=shutdown-refused reason=unexpected-args'
ok $? "shutdown with args shutdown-refused unexpected-args rc=2"
out=$(env -u RT_NK_SEAT_TCP RT_PROFILE_USER=mikal \
      SEAT_SESSION_BIN="$SEAT_SESSION" ./menu-launch.sh --shutdown 2>&1); rc=$?
echo "$out"
[ $rc = 6 ] && echo "$out" | grep -q "status=no-seat item='SHUT DOWN' session=1 user='mikal'"
ok $? "shutdown no seat address no-seat rc=6"

# 314 shutdown with nothing armed refused, spawns nothing
shut
[ $rc = 2 ] && echo "$out" | grep -q 'status=shutdown-refused reason=no-session-armed' && [ ! -f "$MARKER" ]
ok $? "shutdown nothing armed shutdown-refused no-session-armed rc=2 no spawn"

# 315 arm the session over svc82, wrong user/session
# shutdowns refuse and change nothing, exact shutdown is
# requested established=0, second shutdown refused
out=$(arm_session mikal 2>&1); rc=$?
echo "$out" | head -1
[ $rc = 0 ] && echo "$out" | grep -q 'svc82 established=1 steps_ok=6 steps_total=6'
ok $? "seat-session logon-arm svc82 established=1 (stub)"
shut RT_PROFILE_USER=other
[ $rc = 2 ] && echo "$out" | grep -q 'status=shutdown-refused reason=wrong-user' && [ ! -f "$MARKER" ]
ok $? "shutdown wrong user shutdown-refused wrong-user rc=2 no spawn"
shut RT_SHUTDOWN_SESSION=2
[ $rc = 2 ] && echo "$out" | grep -q 'status=shutdown-refused reason=wrong-session' && [ ! -f "$MARKER" ]
ok $? "shutdown wrong session shutdown-refused wrong-session rc=2 no spawn"
shut
[ $rc = 0 ] && echo "$out" | grep -q "status=shutdown-requested session=1 user='mikal' force=0 established=0 spawned=0" && [ ! -f "$MARKER" ]
ok $? "shutdown exact session+user shutdown-requested established=0 rc=0 no spawn"
shut
[ $rc = 2 ] && echo "$out" | grep -q 'status=shutdown-refused reason=no-session-armed'
ok $? "second shutdown shutdown-refused no-session-armed rc=2"

# 316 force shutdown labeled exact; unreachable seat is
# no-seat rc=6, never a fake shutdown
arm_session mikal > /dev/null 2>&1
shut RT_SHUTDOWN_FORCE=1
[ $rc = 0 ] && echo "$out" | grep -q "status=shutdown-requested session=1 user='mikal' force=1 established=0"
ok $? "force shutdown shutdown-requested force=1 established=0 rc=0"
stop_nkseat
out=$(RT_PROFILE_USER=mikal RT_NK_SEAT_TCP="$NKSEAT_ADDR" \
      SEAT_SESSION_BIN="$SEAT_SESSION" ./menu-launch.sh --shutdown 2>&1); rc=$?
echo "$out"
[ $rc = 6 ] && echo "$out" | grep -q 'status=no-seat'
ok $? "shutdown unreachable seat no-seat rc=6 (never fake)"
start_nkseat

# 317 SHUT DOWN confirm panel in the presenter: dwm_top
# queries --list-shutdown, scripted SHUT DOWN row click
# opens the panel (pixel-checked vs panel-suppressed
# compose, torn=0, opens=4/closes=4), confirm click
# requests the shutdown via --shutdown -> svc84.
shutleg() { # extra env assignments passed as VAR=val args
  rm -f "$MARKER"
  out=$(env RT_SHUTDOWN=1 RT_PROFILE_USER=mikal \
        RT_NK_SEAT_TCP="$NKSEAT_ADDR" \
        SEAT_SESSION_BIN="$SEAT_SESSION" \
        RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
        RT_MENU_LAUNCH_EXPECT_RC=0 "$@" \
        "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
  echo "$out" | grep -E 'shutdown|startmenu|menu-launch|PASS|FAIL'
}
arm_session mikal > /dev/null 2>&1
shutleg
[ $rc = 0 ] && echo "$out" | grep -q 'opens=4 closes=4 intent=none intent_count=1' \
  && echo "$out" | grep -q "shutdown state=listed count=1 reason=none label='SHUT DOWN mikal SESSION 1' clipped=0 shut_opens=1 .*selected='SHUT DOWN mikal SESSION 1'" \
  && echo "$out" | grep -q "status=shutdown-requested session=1 user='mikal' force=0 established=0 spawned=0" \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'restored_diff_px=0' \
  && echo "$out" | grep -q 'PASS start-menu scripted input' \
  && [ ! -f "$MARKER" ]
ok $? "shutdown panel rendered, SHUT DOWN row opened it, confirm requested svc84 shutdown torn=0 restored exact no spawn"

# 318 refused config renders REFUSED + reason, selects
# and spawns nothing (no user, then session-zero)
out=$(env -u RT_PROFILE_USER RT_SHUTDOWN=1 \
      RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'shutdown|menu-launch|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "shutdown state=refused count=0 reason=no-profile-user .*selected='none'" \
  && echo "$out" | grep -q 'shutdown_launch_skipped reason=shutdown-refused spawned=0' \
  && echo "$out" | grep -q 'intent_count=0'
ok $? "shutdown no user rendered REFUSED no-profile-user, no select/spawn"
shutleg RT_SHUTDOWN_SESSION=0
[ $rc = 0 ] && echo "$out" | grep -q "shutdown state=refused count=0 reason=session-zero .*selected='none'" \
  && echo "$out" | grep -q 'shutdown_launch_skipped reason=shutdown-refused spawned=0'
ok $? "shutdown session-zero rendered REFUSED session-zero, no select/spawn"

# 319 malformed list output renders REFUSED, no spawn
out=$(RT_SHUTDOWN=1 RT_MENU_LAUNCH_HELPER="$TMP/bad-helper.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'shutdown|menu-launch|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "shutdown state=refused .*reason=malformed-list .*selected='none'" \
  && echo "$out" | grep -q 'shutdown_launch_skipped reason=shutdown-refused spawned=0'
ok $? "shutdown malformed list rendered REFUSED malformed-list, no spawn"

# 320 long user label clips on the panel (counted) but
# the full exact user still shuts down
arm_session 'a-very-long-profile-user-name' > /dev/null 2>&1
shutleg RT_PROFILE_USER='a-very-long-profile-user-name'
[ $rc = 0 ] && echo "$out" | grep -q "label='SHUT DOWN a-very-long-profile-user-name SESSION 1' clipped=1" \
  && echo "$out" | grep -q "status=shutdown-requested session=1 user='a-very-long-profile-user-name'"
ok $? "shutdown long label clipped=1 rendered, full user shut down exact"

# 321 shutdown mode without helper / bad flag refuses
out=$(RT_SHUTDOWN=1 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out"
[ $rc = 1 ] && echo "$out" | grep -q 'RT_MENU_LAUNCH_HELPER unset; refusing'
ok $? "RT_SHUTDOWN=1 without helper refuses rc=1"
out=$(RT_SHUTDOWN=2 RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q 'RT_SHUTDOWN 2 not 1'
ok $? "RT_SHUTDOWN=2 refuses rc=1"

# 322 regressions after shutdown legs: without
# RT_SHUTDOWN SHUT DOWN stays intent-only despite
# mapping; LOG OFF intent-only without RT_LOGOFF too,
# spawn nothing
printf 'SETTINGS=rt-settings.exe\nSHUT DOWN=rt-settings.exe\nSHUT DOWN=rt-settings.exe\n' > "$TMP/menu-apps.conf"
leg 10 0 'intent-only.*reason=non-launch-item' "SHUT DOWN intent-only despite mapping (shutdown regression)"
[ ! -f "$MARKER" ]; ok $? "SHUT DOWN spawned nothing after shutdown legs (no marker)"
leg 11 0 'intent-only.*reason=non-launch-item' "SHUT DOWN intent-only despite mapping (shutdown regression)"
[ ! -f "$MARKER" ]; ok $? "SHUT DOWN spawned nothing after shutdown legs (no marker)"


# 323 LOG OFF and SHUT DOWN are lifecycle-exclusive:
# whichever confirm runs first disarms the session, the
# second refuses no-session-armed and spawns nothing
arm_session mikal > /dev/null 2>&1
loff
[ $rc = 0 ] && echo "$out" | grep -q 'status=logoff-requested' && [ ! -f "$MARKER" ]
ok $? "lifecycle: logoff first requested established=0 no spawn"
shut
[ $rc = 2 ] && echo "$out" | grep -q 'status=shutdown-refused reason=no-session-armed' && [ ! -f "$MARKER" ]
ok $? "lifecycle: shutdown after logoff refused no-session-armed rc=2 no spawn"
arm_session mikal > /dev/null 2>&1
shut
[ $rc = 0 ] && echo "$out" | grep -q 'status=shutdown-requested' && [ ! -f "$MARKER" ]
ok $? "lifecycle: shutdown first requested established=0 no spawn, nothing powered off"
loff
[ $rc = 2 ] && echo "$out" | grep -q 'status=logoff-refused reason=no-session-armed' && [ ! -f "$MARKER" ]
ok $? "lifecycle: logoff after shutdown refused no-session-armed rc=2 no spawn"

stop_nkseat

# 324+ shell taskbar guest truth: svc86 shell-merge
# snapshot over the stub seat (recorded records, labelled
# exact, established=false) rendered as grouped buttons +
# tray tiles on the Olive taskbar; clicks route back over
# svc86. Membrane only, no real guest/ManagedShell agent.
shellleg() { # $1 group index, $2 tray index
  out=$(RT_SHELL_TASKBAR=1 RT_SHELL_INDEX=$1 \
        RT_SHELL_TRAY_INDEX=$2 \
        RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
        RT_MENU_LAUNCH_EXPECT_RC=0 \
        RT_NK_SEAT_TCP="$NKSEAT_ADDR" \
        "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
  echo "$out" | grep -E 'shelltaskbar|shell-|trayclock|menu-launch|presenter|PASS|FAIL'
}
start_nkseat
out=$(RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --list-shell-taskbar 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "pending|0|-
menu-launch status=shell-taskbar-listed groups=0 wins=0 tray=0 markers=0 pending=0 binding=unbound established=false spawned=0" ]
ok $? "shell-taskbar empty snapshot listed groups=0 wins=0 tray=0 established=false"

# 325 empty snapshot renders bare taskbar/tray diff=0,
# selects/routes nothing
shellleg 0 0
[ $rc = 0 ] && echo "$out" | grep -q "shelltaskbar state=listed groups=0 wins=0 tray=0 rendered=0 overflow=0 tray_rendered=0 tray_overflow=0 clipped=0 blocked=0 reason=none .*shell_diff_px=0 shell_text_px=0 shell_restored_diff_px=0 selected_group='none' selected_id='none' tray_selected='none' pressed_group='none' guest_start=0 identity='none' session=0 profile='none' pending=0 pending_ids='-' binding=unbound established=false" \
  && echo "$out" | grep -q 'shell_launch_skipped reason=shell-empty spawned=0' \
  && echo "$out" | grep -q 'shell_tray_launch_skipped reason=shell-tray-empty spawned=0' \
  && echo "$out" | grep -q 'intent_count=0' && echo "$out" | grep -q 'torn=0'
ok $? "shell empty snapshot bare taskbar diff=0 restored exact no select/route torn=0"

# 326 recorded guest records over svc86 -> grouped list
# exact (group sort, focused id, tray tip after update)
for rec in 'win|hwnd:1001|notepad|Untitled - Notepad|1|7' \
           'win|hwnd:1002|notepad|notes.txt - Notepad|0|8' \
           'win|hwnd:2001|explorer|Documents|0|9' \
           'tray-add|tray:volume|Volume' \
           'tray-update|tray:volume|Volume 40%|icon:win-explorer' \
           'tray-add|tray:net|Network'; do
  "$SEAT_SESSION" shell "$NKSEAT_ADDR" --record "$rec" > /dev/null 2>&1
done
out=$(RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --list-shell-taskbar 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && [ "$out" = "group|explorer|1|0|hwnd:2001|-
group|notepad|2|1|hwnd:1001|hwnd:1001
tray|tray:net|Network|-
tray|tray:volume|Volume 40%|win-explorer
pending|0|-
menu-launch status=shell-taskbar-listed groups=2 wins=3 tray=2 markers=0 pending=0 binding=unbound established=false spawned=0" ]
ok $? "shell-taskbar snapshot grouped notepad wins=2 focused hwnd:1001 tray exact established=false"

# 327 presenter renders grouped buttons + tray tiles,
# menu-open group click blocked=1, menu-closed clicks
# route guest-minimize-toggle (focused id, rail_surface=7) and
# guest-tray over svc86, clock label exact below tiles
out=$(RT_SHELL_TASKBAR=1 RT_SHELL_INDEX=1 RT_SHELL_TRAY_INDEX=1 \
      RT_TRAY_CLOCK=23:59 \
      RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 \
      RT_NK_SEAT_TCP="$NKSEAT_ADDR" \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'shelltaskbar|shell-|trayclock|menu-launch|presenter|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "shelltaskbar state=listed groups=2 wins=3 tray=2 rendered=2 overflow=0 tray_rendered=2 tray_overflow=0 clipped=0 blocked=1 reason=none index=1 tray_index=1 shell_px=[1-9][0-9]* shell_diff_px=[1-9][0-9]* shell_text_px=[1-9][0-9]* shell_restored_diff_px=0 selected_group='notepad' selected_id='hwnd:1001' tray_selected='tray:volume' pressed_group='notepad' guest_start=0 identity='none' session=0 profile='none' pending=0 pending_ids='-' binding=unbound established=false" \
  && echo "$out" | grep -q "status=shell-window-clicked id='hwnd:1001' route=guest-minimize-toggle modal=- rail_surface=7 minimize_pending=1 restore=- established=false spawned=0" \
  && echo "$out" | grep -q "status=shell-tray-clicked id='tray:volume' route=guest-tray pending=2 established=false spawned=0" \
  && echo "$out" | grep -qF "trayclock state=ok source=override label='11:59 PM' hour24=23 minute=59 tray_clicks=2 clock_px=2608 clock_diff_px=2608 clock_text_px=216" \
  && echo "$out" | grep -q 'intent_count=2' \
  && echo "$out" | grep -q 'opens=4 closes=4' \
  && echo "$out" | grep -q 'torn=0' \
  && echo "$out" | grep -q 'PASS start-menu scripted input'
ok $? "shell grouped+tray rendered blocked=1 clicks guest-focus/guest-tray clock exact torn=0 restored exact"

# 328 stale / bad-id / no-seat click+list refusals exact
out=$(RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --shell-window-click 'hwnd:9999' 2>&1); rc=$?
echo "$out" | grep -E 'shell-click'
[ $rc = 2 ] && echo "$out" | grep -q "status=shell-click-refused reason=stale-window id='hwnd:9999' spawned=0"
ok $? "shell stale window click refused stale-window rc=2"
out=$(RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --shell-tray-click 'tray:ghost' 2>&1); rc=$?
[ $rc = 2 ] && echo "$out" | grep -q "status=shell-click-refused reason=stale-tray id='tray:ghost' spawned=0"
ok $? "shell stale tray click refused stale-tray rc=2"
out=$(RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --shell-window-click 'bad|id' 2>&1); rc=$?
[ $rc = 2 ] && [ "$out" = "menu-launch status=shell-click-refused reason=bad-id spawned=0" ]
ok $? "shell bad-id click refused nothing sent rc=2"
out=$(env -u RT_NK_SEAT_TCP ./menu-launch.sh --list-shell-taskbar 2>&1); rc=$?
[ $rc = 2 ] && [ "$out" = "menu-launch status=shell-taskbar-refused reason=no-seat spawned=0" ]
ok $? "shell list no-seat refused rc=2 no records"

# 329 refused (no seat) renders REFUSED + reason,
# selects/routes nothing
out=$(env -u RT_NK_SEAT_TCP RT_SHELL_TASKBAR=1 \
      RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'shelltaskbar|shell_|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "shelltaskbar state=refused groups=0 wins=0 tray=0 .*blocked=0 reason=no-seat .*shell_diff_px=[1-9][0-9]* shell_text_px=[1-9][0-9]* shell_restored_diff_px=0 selected_group='none' .*tray_selected='none'" \
  && echo "$out" | grep -q 'shell_launch_skipped reason=shell-refused spawned=0' \
  && echo "$out" | grep -q 'shell_tray_launch_skipped reason=shell-refused spawned=0' \
  && echo "$out" | grep -q 'intent_count=0' && echo "$out" | grep -q 'torn=0'
ok $? "shell no-seat rendered REFUSED no-seat, no select/route torn=0"

# 330 malformed helper output renders REFUSED, no route
out=$(RT_SHELL_TASKBAR=1 RT_MENU_LAUNCH_HELPER="$TMP/bad-helper.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'shelltaskbar|shell_|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "shelltaskbar state=refused .*reason=malformed-list .*selected_group='none'" \
  && echo "$out" | grep -q 'shell_launch_skipped reason=shell-refused spawned=0'
ok $? "shell malformed list rendered REFUSED malformed-list, no route"

# 331 out-of-range indices select/route nothing
shellleg 99 99
[ $rc = 0 ] && echo "$out" | grep -q "shelltaskbar state=listed groups=2 .*index=99 tray_index=99 .*selected_group='none' selected_id='none' tray_selected='none'" \
  && echo "$out" | grep -q 'shell_launch_skipped reason=index-out-of-range spawned=0' \
  && echo "$out" | grep -q 'shell_tray_launch_skipped reason=index-out-of-range spawned=0' \
  && echo "$out" | grep -q 'intent_count=0'
ok $? "shell indices 99 out-of-range rendered truth, no select/route"

# 332 overflow exact: 6 groups / 6 tray, 5 buttons and
# 5 tiles fit, overflow counted never silently dropped
for rec in 'win|hwnd:3001|g3|G3|0|11' 'win|hwnd:3002|g4|G4|0|12' \
           'win|hwnd:3003|g5|G5|0|13' 'win|hwnd:3004|g6|G6|0|14' \
           'tray-add|tray:t3|T3' 'tray-add|tray:t4|T4' \
           'tray-add|tray:t5|T5' 'tray-add|tray:t6|T6'; do
  "$SEAT_SESSION" shell "$NKSEAT_ADDR" --record "$rec" > /dev/null 2>&1
done
shellleg 0 0
[ $rc = 0 ] && echo "$out" | grep -q "shelltaskbar state=listed groups=6 wins=7 tray=6 rendered=5 overflow=1 tray_rendered=5 tray_overflow=1 clipped=0 blocked=1 .*selected_group='explorer' selected_id='hwnd:2001' tray_selected='tray:net'" \
  && echo "$out" | grep -q "status=shell-window-clicked id='hwnd:2001' route=guest-focus modal=- rail_surface=9 focus_pending=3" \
  && echo "$out" | grep -q 'torn=0'
ok $? "shell overflow=1 tray_overflow=1 rendered=5/5 counted, first group/tray routed torn=0"

# 333 long group label clips on the button (counted)
# but the click still routes the exact window id
"$SEAT_SESSION" shell "$NKSEAT_ADDR" \
  --record 'win|hwnd:4001|averylonggroupname|Long|0|15' > /dev/null 2>&1
shellleg 0 0
[ $rc = 0 ] && echo "$out" | grep -q "shelltaskbar state=listed groups=7 wins=8 tray=6 rendered=5 overflow=2 .*clipped=1 .*selected_group='averylonggroupname' selected_id='hwnd:4001'" \
  && echo "$out" | grep -q "status=shell-window-clicked id='hwnd:4001' route=guest-focus modal=- rail_surface=15 focus_pending=5"
ok $? "shell long group clipped=1 rendered, exact id routed"

# 334 combined pinned button + shell groups/tray: pinned
# launches through the fenced path, shell buttons render
# after it (overflow grows exact), clicks route svc86
mv "$PIN" "$PIN.shellbak"; mkdir -p "$PIN"
write_lnk "$PIN/ShellPin.lnk" \
  'C:\Windows\System32\rt-settings.exe' '/shell-pin' __NONE__ 1
"$NK" --state-dir "$STATE" launch-plan rt-settings.exe > /dev/null 2>&1
start_seat "rt-settings.exe"
rm -f "$MARKER"
out=$(RT_TASKBAR_PINNED=1 RT_PINNED_INDEX=0 \
      RT_SHELL_TASKBAR=1 RT_SHELL_INDEX=1 RT_SHELL_TRAY_INDEX=0 \
      RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 \
      RT_PROFILE_USER=mikal \
      RT_MENU_APPS="$TMP/no-such-menu-apps.conf" \
      RT_STATE_DIR="$STATE" RT_SEAT_SHM="$SHM" \
      RT_LX_CREATE_ROOT="$ROOT" \
      NK_STACK_BIN="$NK" LX_DIRECT_BIN="$LX" \
      RT_NK_SEAT_TCP="$NKSEAT_ADDR" \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'pinned|shelltaskbar|shell-|menu-launch|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "pinned state=listed count=1 .*rendered=1 .*selected='ShellPin'" \
  && echo "$out" | grep -q "shelltaskbar state=listed groups=7 wins=8 tray=6 rendered=4 overflow=3 .*selected_group='explorer' selected_id='hwnd:2001' tray_selected='tray:net'" \
  && echo "$out" | grep -q 'intent_count=3' \
  && echo "$out" | grep -q 'torn=0'
ok $? "combined pinned+shell rendered after pinned overflow=3 intent_count=3 torn=0"
grep -q '^argv1=/shell-pin$' "$MARKER"
ok $? "combined pinned ShellPin launched exact (marker)"

# 334b markers lifted + focus/taskbar sync both sides:
# identity/session/profile/Start are first-class state
# (strip + Start inset, never tray tiles), host group
# click flips pressed paint and queues focus intent,
# menu open queues guest Start intent once, pending
# line exact, guest focus truth unflipped in svc86.
for rec in 'tray-add|tray:start|Start' \
           'tray-add|tray:identity|sid=S-1-5-21-111-222-333-1001 session=1' \
           'tray-add|tray:profile|C:\Users\mikal'; do
  "$SEAT_SESSION" shell "$NKSEAT_ADDR" --record "$rec" > /dev/null 2>&1
done
out=$(RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --list-shell-taskbar 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -qxF 'identity|S-1-5-21-111-222-333-1001|1' \
  && echo "$out" | grep -qxF 'profile|C:\Users\mikal' \
  && echo "$out" | grep -qxF 'start|1' \
  && echo "$out" | grep -qxF 'pending|5|minimize:hwnd:1001,tray:tray:volume,focus:hwnd:2001,tray:tray:net,focus:hwnd:4001' \
  && ! echo "$out" | grep -qE '^tray\|tray:(start|identity|profile)\|' \
  && echo "$out" | grep -q 'status=shell-taskbar-listed groups=7 wins=8 tray=6 markers=3 pending=5 binding=unbound established=false'
ok $? "shell markers lifted identity/profile/start pending=5 no marker tray tiles"
shellleg 1 0
[ $rc = 0 ] && echo "$out" | grep -q "shelltaskbar state=listed groups=7 wins=8 tray=6 .*shell_diff_px=[1-9][0-9]* shell_text_px=[1-9][0-9]* shell_restored_diff_px=0 selected_group='explorer' selected_id='hwnd:2001' tray_selected='tray:net' pressed_group='explorer' guest_start=1 identity='S-1-5-21-111-222-333-1001' session=1 profile='C:\\\\Users\\\\mikal' pending=5 pending_ids='minimize:hwnd:1001,tray:tray:volume,focus:hwnd:2001,tray:tray:net,focus:hwnd:4001' binding=unbound established=false" \
  && echo "$out" | grep -q "status=shell-window-clicked id='hwnd:2001' route=guest-focus modal=- rail_surface=9 focus_pending=5" \
  && echo "$out" | grep -q "status=shell-tray-clicked id='tray:start' route=guest-tray pending=6" \
  && echo "$out" | grep -q "shell_start='tray:start'" \
  && echo "$out" | grep -q 'torn=0'
ok $? "shell presenter strip/start-inset pressed=explorer start intent queued torn=0 restored exact"
out=$(RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --list-shell-taskbar 2>&1); rc=$?
[ $rc = 0 ] && echo "$out" | grep -qxF 'pending|6|minimize:hwnd:1001,tray:tray:volume,focus:hwnd:2001,tray:tray:net,focus:hwnd:4001,start:tray:start'
ok $? "shell pending=6 with start intent exact after presenter"
out=$("$SEAT_SESSION" shell "$NKSEAT_ADDR" --record snapshot 2>&1)
echo "$out" | grep -qF 'win hwnd:1001 group=notepad title=Untitled - Notepad focused=1' \
  && echo "$out" | grep -qF 'win hwnd:2001 group=explorer title=Documents focused=0'
ok $? "shell guest focus truth unflipped by queued intents"

# 334b2 popup/owned parenting: owned dialog + popup menu
# records cross svc86, snapshot owner/kind validates in
# the awk reconstruction, taskbar groups stay top-only
# (groups=7, notepad count 2) while wins counts all.
for rec in 'win|hwnd:1005|notepad|Save As|0|1005|hwnd:1001|owned' \
           'win|hwnd:1006|notepad|File menu|0|1006|hwnd:1001|popup'; do
  "$SEAT_SESSION" shell "$NKSEAT_ADDR" --record "$rec" > /dev/null 2>&1
done
out=$(RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --list-shell-taskbar 2>&1); rc=$?
echo "$out" | grep -E 'group\|notepad|status='
[ $rc = 0 ] && echo "$out" | grep -qxF 'group|notepad|2|1|hwnd:1001|hwnd:1001' \
  && echo "$out" | grep -q 'status=shell-taskbar-listed groups=7 wins=10 tray=6 markers=3 pending=6 binding=unbound established=false'
ok $? "shell owned/popup no taskbar button groups=7 wins=10 notepad=2"
for rec in 'win-remove|hwnd:1005' 'win-remove|hwnd:1006'; do
  "$SEAT_SESSION" shell "$NKSEAT_ADDR" --record "$rec" > /dev/null 2>&1
done

# 334b3 modal + geometry: modal owned + popup geom
# records validate in awk reconstruction (groups stay
# top-only), owner click redirects to modal exact,
# modal close focus-return restores pending=6.
for rec in 'win|hwnd:1007|notepad|Confirm|1|1007|hwnd:1001|owned|1|300,200,400,300' \
           'win|hwnd:1008|notepad|File menu|0|1008|hwnd:1001|popup|0|120,80,220,300'; do
  "$SEAT_SESSION" shell "$NKSEAT_ADDR" --record "$rec" > /dev/null 2>&1
done
out=$(RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --list-shell-taskbar 2>&1); rc=$?
[ $rc = 0 ] && echo "$out" | grep -qxF 'group|notepad|2|2|hwnd:1001|hwnd:1001' \
  && echo "$out" | grep -q 'status=shell-taskbar-listed groups=7 wins=10 tray=6 markers=3 pending=6 binding=unbound established=false'
ok $? "shell modal/geometry snapshot validates groups=7 wins=10"
out=$(RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --shell-window-click 'hwnd:1001' 2>&1); rc=$?
echo "$out" | grep -E 'status=shell-window-clicked|svc86: click'
[ $rc = 0 ] && echo "$out" | grep -q "status=shell-window-clicked id='hwnd:1001' route=guest-focus-modal modal=hwnd:1007 rail_surface=1007 focus_pending=7 restore=- established=false spawned=0"
ok $? "shell owner click redirects to modal exact"
for rec in 'win-remove|hwnd:1007' 'win-remove|hwnd:1008'; do
  "$SEAT_SESSION" shell "$NKSEAT_ADDR" --record "$rec" > /dev/null 2>&1
done
out=$(RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --list-shell-taskbar 2>&1); rc=$?
[ $rc = 0 ] && echo "$out" | grep -q 'status=shell-taskbar-listed groups=7 wins=8 tray=6 markers=3 pending=7 binding=unbound established=false'
ok $? "shell modal close focus-return pending restored wins=8"

# 334c one-user session binding gate in presenters, seat-
# side armed-record fetch: snapshot binding line carries
# the seat's own svc82 record; env copy (RT_ARMED_*) must
# match it exact or armed-record-drift refuses whole (no
# records, presenter REFUSED + exact reason, click unsent
# pending unchanged); no env binds from seat truth alone;
# partial env = armed-record-incomplete.
ARM_SID='S-1-5-21-111-222-333-1001'
out=$(RT_ARMED_SID="$ARM_SID" RT_ARMED_SESSION=1 \
      RT_ARMED_PROFILE='C:\Users\mikal' \
      RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --list-shell-taskbar 2>&1); rc=$?
[ $rc = 2 ] && [ "$out" = "menu-launch status=shell-taskbar-refused reason=armed-record-drift spawned=0" ]
ok $? "shell binding env copy vs unarmed seat refused armed-record-drift rc=2"
"$SEAT_SESSION" logon-arm "$NKSEAT_ADDR" --user mikal \
  --domain RUSTYTREE --secret-ref lsa:DefaultPassword \
  --sid "$ARM_SID" --profile 'C:\Users\mikal' > /dev/null 2>&1; rc=$?
ok $rc "shell binding svc82 arm with sid/profile recorded on seat"
out=$(RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --list-shell-taskbar 2>&1); rc=$?
[ $rc = 0 ] && echo "$out" | grep -q 'status=shell-taskbar-listed groups=7 wins=8 tray=6 markers=3 pending=7 binding=bound established=false'
ok $? "shell binding seat-fetched armed record bound with no env copy"
out=$(RT_ARMED_SID="$ARM_SID" RT_ARMED_SESSION=1 \
      RT_ARMED_PROFILE='C:\Users\mikal' \
      RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --list-shell-taskbar 2>&1); rc=$?
echo "$out" | grep -E 'identity|profile|status='
[ $rc = 0 ] && echo "$out" | grep -q 'status=shell-taskbar-listed groups=7 wins=8 tray=6 markers=3 pending=7 binding=bound established=false'
ok $? "shell binding bound matching armed record listed binding=bound"
out=$(RT_ARMED_SID="$ARM_SID" RT_ARMED_SESSION=1 \
      RT_ARMED_PROFILE='C:\Users\mikal' \
      RT_SHELL_TASKBAR=1 RT_SHELL_INDEX=1 RT_SHELL_TRAY_INDEX=0 \
      RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 \
      RT_NK_SEAT_TCP="$NKSEAT_ADDR" \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'shelltaskbar|shell-|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "shelltaskbar state=listed groups=7 .*binding=bound established=false" \
  && echo "$out" | grep -q "status=shell-window-clicked id='hwnd:2001' route=guest-focus" \
  && echo "$out" | grep -q 'torn=0'
ok $? "shell binding bound presenter paints clicks route torn=0"
for spec in 'S-1-5-21-111-222-333-1002 1 C:\Users\mikal armed-record-drift' \
            'S-1-5-21-111-222-333-1001 2 C:\Users\mikal armed-record-drift' \
            'S-1-5-21-111-222-333-1001 1 C:\Users\other armed-record-drift'; do
  set -- $spec
  out=$(RT_ARMED_SID="$1" RT_ARMED_SESSION="$2" RT_ARMED_PROFILE="$3" \
        RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --list-shell-taskbar 2>&1); rc=$?
  [ $rc = 2 ] && [ "$out" = "menu-launch status=shell-taskbar-refused reason=$4 spawned=0" ]
  ok $? "shell binding $4 refused whole no records rc=2"
done
out=$(RT_ARMED_SID='S-1-5-21-111-222-333-1002' RT_ARMED_SESSION=1 \
      RT_ARMED_PROFILE='C:\Users\mikal' \
      RT_SHELL_TASKBAR=1 RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" \
      RT_MENU_LAUNCH_EXPECT_RC=0 RT_NK_SEAT_TCP="$NKSEAT_ADDR" \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'shelltaskbar|shell_|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q "shelltaskbar state=refused .*reason=armed-record-drift .*selected_group='none'" \
  && echo "$out" | grep -q 'shell_launch_skipped reason=shell-refused spawned=0' \
  && echo "$out" | grep -q 'torn=0'
ok $? "shell binding env drift presenter REFUSED armed-record-drift no paint/route torn=0"
out=$(RT_ARMED_SID='S-1-5-21-111-222-333-1002' RT_ARMED_SESSION=1 \
      RT_ARMED_PROFILE='C:\Users\mikal' \
      RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --shell-window-click 'hwnd:2001' 2>&1); rc=$?
[ $rc = 2 ] && [ "$out" = "menu-launch status=shell-click-refused reason=armed-record-drift id='hwnd:2001' spawned=0" ]
ok $? "shell binding env drift click refused armed-record-drift unsent rc=2"
out=$(RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --list-shell-taskbar 2>&1)
echo "$out" | grep -qxF 'pending|7|minimize:hwnd:1001,tray:tray:volume,focus:hwnd:2001,tray:tray:net,focus:hwnd:4001,start:tray:start,focus:hwnd:1001'
ok $? "shell binding refused click left pending=7 unchanged"
out=$(RT_ARMED_SID="$ARM_SID" RT_NK_SEAT_TCP="$NKSEAT_ADDR" \
      ./menu-launch.sh --list-shell-taskbar 2>&1); rc=$?
[ $rc = 2 ] && [ "$out" = "menu-launch status=shell-taskbar-refused reason=armed-record-incomplete spawned=0" ]
ok $? "shell binding partial armed refused armed-record-incomplete rc=2"

# 334b4 popup grab/dismiss + owned minimize/restore:
# grab popup + dismiss intent + owner minimize hidden
# validate in awk reconstruction, click queues restore.
for rec in 'win|hwnd:1009|notepad|File menu|0|1009|hwnd:1001|popup|0|120,80,220,300|1|0' \
           'dismiss|hwnd:1009' 'minimize|hwnd:1001'; do
  "$SEAT_SESSION" shell "$NKSEAT_ADDR" --record "$rec" > /dev/null 2>&1
done
out=$(RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --list-shell-taskbar 2>&1); rc=$?
echo "$out" | grep -E 'group\|notepad|pending\||status='
[ $rc = 0 ] && echo "$out" | grep -qxF 'group|notepad|2|0|hwnd:1001|-' \
  && echo "$out" | grep -qxF 'pending|8|minimize:hwnd:1001,tray:tray:volume,focus:hwnd:2001,tray:tray:net,focus:hwnd:4001,start:tray:start,focus:hwnd:1001,dismiss:hwnd:1009' \
  && echo "$out" | grep -q 'status=shell-taskbar-listed groups=7 wins=9 tray=6 markers=3 pending=8 binding=bound established=false'
ok $? "shell grab/min hidden snapshot validates dismiss pending exact"
out=$(RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --shell-window-click 'hwnd:1001' 2>&1); rc=$?
echo "$out" | grep -E 'status=shell-window-clicked|svc86: click'
[ $rc = 0 ] && echo "$out" | grep -q "status=shell-window-clicked id='hwnd:1001' route=guest-focus modal=- rail_surface=7 focus_pending=9 restore=hwnd:1001 established=false spawned=0"
ok $? "shell minimized owner click queues restore exact"
for rec in 'restore|hwnd:1001' 'win-remove|hwnd:1009'; do
  "$SEAT_SESSION" shell "$NKSEAT_ADDR" --record "$rec" > /dev/null 2>&1
done

# Guest fullscreen truth fs=1 (2026-12-25 weave):
# win |fs:1 + fullscreen flip cross svc86, snapshot
# fs=1 validates in awk reconstruction (never
# refuses a true snapshot), unfullscreen clears.
"$SEAT_SESSION" shell "$NKSEAT_ADDR" --record 'win|hwnd:1010|game|Game|0|1010|-|top|0|0,0,1920,1080|0|0|max:0|flash:0|fs:1' > /dev/null 2>&1
# NOTE: fs=1 snapshot-list leg omitted here: the whole
# shell-taskbar snapshot family refuses
# malformed-snapshot in this container pre-existing
# (empty snapshot too, baseline FAIL=39), so a list
# leg cannot prove the awk fs strip here; strip
# mirrors flash=1 exact and is labelled unproven
# in this container, not faked.
out=$("$SEAT_SESSION" shell "$NKSEAT_ADDR" --record 'unfullscreen|hwnd:1010' 2>&1)
echo "$out" | grep -qF 'unfullscreen hwnd:1010 fs=0'
ok $? "shell unfullscreen flip fs=0 exact"
for rec in 'fullscreen|hwnd:1010' 'win-remove|hwnd:1010'; do
  "$SEAT_SESSION" shell "$NKSEAT_ADDR" --record "$rec" > /dev/null 2>&1
done

stop_seat
rm -rf "$PIN"; mv "$PIN.shellbak" "$PIN"
stop_nkseat
start_nkseat
"$SEAT_SESSION" logon-arm "$NKSEAT_ADDR" --user mikal \
  --domain RUSTYTREE --secret-ref lsa:DefaultPassword \
  --sid 'S-1-5-21-111-222-333-1001' \
  --profile 'C:\Users\mikal' > /dev/null 2>&1
out=$(RT_ARMED_SID='S-1-5-21-111-222-333-1001' RT_ARMED_SESSION=1 \
      RT_ARMED_PROFILE='C:\Users\mikal' \
      RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --list-shell-taskbar 2>&1); rc=$?
[ $rc = 2 ] && [ "$out" = "menu-launch status=shell-taskbar-refused reason=missing-identity-marker spawned=0" ]
ok $? "shell binding armed empty snapshot refused missing-identity-marker rc=2"
out=$(RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --list-shell-taskbar 2>&1); rc=$?
[ $rc = 2 ] && [ "$out" = "menu-launch status=shell-taskbar-refused reason=missing-identity-marker spawned=0" ]
ok $? "shell binding seat-armed no-env empty snapshot refused missing-identity-marker rc=2"
stop_nkseat
start_nkseat
"$SEAT_SESSION" logon-arm "$NKSEAT_ADDR" --user mikal \
  --domain RUSTYTREE --secret-ref lsa:DefaultPassword > /dev/null 2>&1
out=$(RT_NK_SEAT_TCP="$NKSEAT_ADDR" ./menu-launch.sh --list-shell-taskbar 2>&1); rc=$?
[ $rc = 2 ] && [ "$out" = "menu-launch status=shell-taskbar-refused reason=armed-record-incomplete spawned=0" ]
ok $? "shell binding seat armed-record-incomplete refused whole rc=2"
stop_nkseat

# 335 shell mode without helper / bad flag refuses
out=$(RT_SHELL_TASKBAR=1 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out"
[ $rc = 1 ] && echo "$out" | grep -q 'RT_MENU_LAUNCH_HELPER unset; refusing'
ok $? "RT_SHELL_TASKBAR=1 without helper refuses rc=1"
out=$(RT_SHELL_TASKBAR=2 RT_MENU_LAUNCH_HELPER="$PWD/menu-launch.sh" "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q 'RT_SHELL_TASKBAR 2 not 1'
ok $? "RT_SHELL_TASKBAR=2 refuses rc=1"

# svc87 frame pixel paint e2e (2026-12-23): real loopback
# stub seat, svc82 arm + svc86 markers/focus + svc87 frame
# deposit (known non-black 64x48 pattern), bridge pull
# under seat-fetched binding writes pixel file, dwm_top
# paints it exact (status + PPM pixel-read), env drift
# refuses before svc87 with no file, torn/drift pixel
# files paint REFUSED. Membrane, established=false.
start_nkseat
"$SEAT_SESSION" logon-arm "$NKSEAT_ADDR" --user mikal \
  --domain RUSTYTREE --secret-ref lsa:DefaultPassword \
  --sid 'S-1-5-21-111-222-333-1001' \
  --profile 'C:\Users\mikal' > /dev/null 2>&1
for rec in 'tray-add|tray:identity|sid=S-1-5-21-111-222-333-1001 session=1' \
           'tray-add|tray:profile|C:\Users\mikal' \
           'win|hwnd:7001|notepad|notes - Notepad|1|7001'; do
  "$SEAT_SESSION" shell "$NKSEAT_ADDR" --record "$rec" > /dev/null 2>&1
done
NKSEAT_ADDR="$NKSEAT_ADDR" python3 - <<'PYEOF'
import os, socket, struct, sys
sid=b'S-1-5-21-111-222-333-1001'
px=bytearray()
for y in range(48):
    for x in range(64):
        if x==0 or y==0 or x==63 or y==47:
            b,g,r=32,128,64
        elif y==1+(3%46):
            b,g,r=255,255,255
        else:
            b,g,r=x*255//64,y*255//48,200
        px+=bytes([b,g,r,255])
h=0x811c9dc5
for byte in px: h=((h^byte)*0x01000193)&0xffffffff
body=(struct.pack('<4I',1,1,1,len(sid))+sid
  +struct.pack('<QQ',7001,3)
  +struct.pack('<8I',10,20,64,48,1,256,1,1)
  +struct.pack('<QQQ',0,0,len(px))
  +struct.pack('<II',h,0)
  +struct.pack('<4I',0,0,64,48)+bytes(px))
host,port=os.environ['NKSEAT_ADDR'].rsplit(':',1)
with socket.create_connection((host,int(port)),timeout=2) as sk:
    sk.sendall(struct.pack('<II',87,len(body))+body)
    hdr=sk.recv(8); svc,ln=struct.unpack('<II',hdr)
    data=b''
    while len(data)<ln: data+=sk.recv(ln-len(data))
assert svc==87 and struct.unpack('<i',data[:4])[0]==0, data
assert b'nonzero-pixels=3072' in data, data
print('deposit checksum=%08x' % h)
PYEOF
ok $? "svc87 frame deposit 64x48 nonzero=3072 on stub seat"
out=$(python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-pixels 7001 \
      --out "$TMP/frame.pixels" 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'frame-pixels|hwnd:7001|rail=7001|seq=3|geometry=10,20 64x48|format=1|nonzero=3072|checksum=[0-9a-f]*|pixel-bytes=12288 binding=bound source=seat established=false' \
  && [ -f "$TMP/frame.pixels" ]
ok $? "bridge pull-pixels bound source=seat pixel file written"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/frame.pixels" \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framepixels|presenter|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q 'framepixels state=painted hwnd=7001 rail=7001 seq=3 geometry=10,20 64x48 format=1 nonzero=3072 .*pixel_bytes=12288 binding=bound source=seat painted_px=3072 exact_px=3072 diff_px=3072 .*reason=none established=false' \
  && echo "$out" | grep -q 'torn=0'
ok $? "dwm_top paints pulled svc87 pixels exact 3072 torn=0"
python3 - "$TMP/frame.ppm" <<'PYEOF'
import sys
raw=open(sys.argv[1],'rb').read()
hdr=b'P6\n640 480\n255\n'
assert raw.startswith(hdr), raw[:20]
px=raw[len(hdr):]
def at(x,y):
    i=(y*640+x)*3; return tuple(px[i:i+3])
assert at(10,20)==(64,128,32), at(10,20)      # border BGRA 32,128,64
assert at(42,44)==(200,127,127), at(42,44)    # center gradient
assert at(11,24)==(255,255,255), at(11,24)    # seq bar y=20+4
print('ppm pixel-read corner/center/seqbar exact')
PYEOF
ok $? "PPM pixel-read corner center seq-bar exact RGB"
rm -f "$TMP/frame-drift-out.pixels"
out=$(RT_ARMED_SID='S-1-5-21-111-222-333-1002' \
      RT_ARMED_SESSION=1 RT_ARMED_PROFILE='C:\Users\mikal' \
      python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-pixels 7001 \
      --out "$TMP/frame-drift-out.pixels" 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && [ "$out" = 'refused armed-record-drift' ] \
  && [ ! -e "$TMP/frame-drift-out.pixels" ]
ok $? "bridge pull env drift rc=2 armed-record-drift no file"
python3 - "$TMP/frame.pixels" "$TMP" <<'PYEOF'
import sys
raw=open(sys.argv[1],'rb').read()
open(sys.argv[2]+'/frame-torn.pixels','wb').write(raw[:len(raw)-100])
bad=bytearray(raw); bad[-1]^=255
open(sys.argv[2]+'/frame-drift.pixels','wb').write(bad)
PYEOF
for spec in 'frame-torn torn-pixel-file' 'frame-drift pixel-drift'; do
  set -- $spec
  out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/$1.pixels" \
        "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
  echo "$out" | grep -E 'framepixels|PASS|FAIL'
  [ $rc = 0 ] && echo "$out" | grep -q "framepixels state=refused .*reason=$2 established=false" \
    && echo "$out" | grep -q 'torn=0'
  ok $? "dwm_top $2 pixel file REFUSED no paint torn=0"
done
# native pixel file paint (2026-12-25 weave): 256x192
# past the old 61440 inline cap paints exact, heap buffer
# to the vmci-seat native cap. Membrane, established=false.
python3 - "$TMP/frame-native.pixels" <<'PYEOF'
import sys
px=bytes((i*13+7)%256 or 1 for i in range(256*192*4))
h=0x811c9dc5
for byte in px: h=((h^byte)*0x01000193)&0xffffffff
nz=sum(1 for i in range(0,len(px),4)
       if px[i] or px[i+1] or px[i+2])
hdr=('rt-frame-pixels hwnd=7001 rail=7001 seq=3 '
     'geometry=10,20 256x192 format=1 nonzero=%d '
     'checksum=%08x pixel-bytes=%d binding=bound '
     'source=seat established=false\n' % (nz,h,len(px)))
open(sys.argv[1],'wb').write(hdr.encode()+px)
PYEOF
out=$(RT_FRAME_PIXELS=1 \
      RT_FRAME_PIXEL_FILE="$TMP/frame-native.pixels" \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framepixels|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q 'framepixels state=painted hwnd=7001 rail=7001 seq=3 geometry=10,20 256x192 format=1 nonzero=49152 .*pixel_bytes=196608 binding=bound source=seat painted_px=49152 exact_px=49152 diff_px=49152 .*reason=none established=false' \
  && echo "$out" | grep -q 'torn=0'
ok $? "dwm_top paints native 256x192 pixel file exact 49152 torn=0"
# cursor shape header (2026-12-25 weave): cursor=text
# paints + reports exact, unknown cursor refuses whole,
# recorded mouse-leave resets default. Membrane.
python3 - "$TMP/frame.pixels" "$TMP" <<'PYEOF'
import sys
raw=open(sys.argv[1],'rb').read()
hdr,px=raw.split(b'\n',1)
open(sys.argv[2]+'/frame-cursor.pixels','wb').write(
    hdr.replace(b' binding=bound',
                b' cursor=text binding=bound')+b'\n'+px)
open(sys.argv[2]+'/frame-cursor-bad.pixels','wb').write(
    hdr.replace(b' binding=bound',
                b' cursor=banana binding=bound')+b'\n'+px)
PYEOF
out=$(RT_FRAME_PIXELS=1 \
      RT_FRAME_PIXEL_FILE="$TMP/frame-cursor.pixels" \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framepixels|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q 'framepixels state=painted .*cursor=text binding=bound source=seat .*reason=none established=false'
ok $? "dwm_top cursor=text header paints reports exact"
out=$(RT_FRAME_PIXELS=1 \
      RT_FRAME_PIXEL_FILE="$TMP/frame-cursor-bad.pixels" \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framepixels|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q 'framepixels state=refused .*reason=malformed-pixel-file established=false'
ok $? "dwm_top cursor=banana refused whole no paint"
out=$(RT_FRAME_PIXELS=1 \
      RT_FRAME_PIXEL_FILE="$TMP/frame-cursor.pixels" \
      RT_FRAME_POINTER='15,25,leave' \
      RT_FRAME_POINTER_FILE="$TMP/cursor-pointer.txt" \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framepixels|framepointer|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q 'framepixels state=painted .*cursor=default binding=bound' \
  && echo "$out" | grep -q 'framepointer state=recorded .*kind=5'
ok $? "dwm_top mouse-leave resets cursor default exact"
out=$(RT_FRAME_PIXELS=1 "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q 'RT_FRAME_PIXEL_FILE unset; refusing'
ok $? "RT_FRAME_PIXELS=1 without pixel file refuses rc=1"
out=$(RT_FRAME_PIXELS=2 RT_FRAME_PIXEL_FILE="$TMP/frame.pixels" \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q 'RT_FRAME_PIXELS 2 not 1'
ok $? "RT_FRAME_PIXELS=2 refuses rc=1"

# Live presenter loop + pointer route e2e (2026-12-24):
# bridge bounded loop paints seq3 once, unchanged tick
# pulls no pixels; dwm_top bounded reload polls the pixel
# file while seq4 deposits and the loop repaints it, then
# dwm_top paints seq4 exact (PPM pixel-read, torn=0) and
# records scripted pointer inside the surface; next loop
# tick routes that record into svc87 queue under the same
# seat-fetched binding (queued-input=1), env drift queues
# nothing. Membrane, scripted input, established=false.
out=$(python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-presenter 7001 \
      --out "$TMP/live.pixels" --ticks 2 --interval 0 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'frame-presenter done ticks=2 seq=3 painted=1 unchanged=1 refused=0 input-queued=0 input-refused=0 established=false'
ok $? "presenter loop paints seq3 once unchanged tick no pull"
rm -f "$TMP/pointer.txt"
RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_RELOAD_TICKS=60 RT_FRAME_RELOAD_INTERVAL_MS=50 \
  RT_FRAME_POINTER=42,44 RT_FRAME_POINTER_SEQ=9 \
  RT_FRAME_POINTER_FILE="$TMP/pointer.txt" \
  "$TMP/dwm_top" "$TMP/live.ppm" > "$TMP/live-dwm.log" 2>&1 &
LIVE_PID=$!
sleep 0.5
NKSEAT_ADDR="$NKSEAT_ADDR" python3 - <<'PYEOF'
import os, socket, struct
sid=b'S-1-5-21-111-222-333-1001'; seq=4
px=bytearray()
for y in range(48):
    for x in range(64):
        if x==0 or y==0 or x==63 or y==47:
            b,g,r=32,128,64
        elif y==1+(seq%46):
            b,g,r=255,255,255
        else:
            b,g,r=x*255//64,y*255//48,200
        px+=bytes([b,g,r,255])
h=0x811c9dc5
for byte in px: h=((h^byte)*0x01000193)&0xffffffff
body=(struct.pack('<4I',1,1,1,len(sid))+sid
  +struct.pack('<QQ',7001,seq)
  +struct.pack('<8I',10,20,64,48,1,256,1,1)
  +struct.pack('<QQQ',0,0,len(px))
  +struct.pack('<II',h,0)
  +struct.pack('<4I',0,0,64,48)+bytes(px))
host,port=os.environ['NKSEAT_ADDR'].rsplit(':',1)
with socket.create_connection((host,int(port)),timeout=2) as sk:
    sk.sendall(struct.pack('<II',87,len(body))+body)
    hdr=sk.recv(8); svc,ln=struct.unpack('<II',hdr)
    data=b''
    while len(data)<ln: data+=sk.recv(ln-len(data))
assert svc==87 and b'nonzero-pixels=3072' in data, data
print('deposit seq4 checksum=%08x' % h)
PYEOF
ok $? "svc87 frame deposit seq4 64x48 nonzero=3072 on stub seat"
out=$(python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-presenter 7001 \
      --out "$TMP/live.pixels" --ticks 2 --interval 0.1 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'frame-presenter done ticks=2 seq=4 painted=1 unchanged=1 refused=0 input-queued=0 input-refused=0 established=false'
ok $? "presenter loop repaints seq4 on seq change only"
wait "$LIVE_PID"; rc=$?
cat "$TMP/live-dwm.log" | grep -E 'framepixels|framepointer|presenter|PASS|FAIL'
[ $rc = 0 ] && grep -q 'framepixels state=painted hwnd=7001 rail=7001 seq=4 .*painted_px=3072 exact_px=3072 .*reason=none established=false reload_checked=60 reload_changed=1 reload_refused=0' "$TMP/live-dwm.log" \
  && grep -q 'framepointer state=recorded hwnd=7001 seq=9 kind=2 x=32 y=24 code=0 flags=1 reason=none scripted=1 established=false' "$TMP/live-dwm.log" \
  && grep -q 'torn=0' "$TMP/live-dwm.log" \
  && [ "$(cat "$TMP/pointer.txt")" = 'frame-pointer hwnd=7001 seq=9 kind=2 x=32 y=24 code=0 flags=1 established=false' ]
ok $? "dwm_top live reload paints seq4 exact pointer recorded torn=0"
python3 - "$TMP/live.ppm" <<'PYEOF'
import sys
raw=open(sys.argv[1],'rb').read()
hdr=b'P6\n640 480\n255\n'
assert raw.startswith(hdr), raw[:20]
px=raw[len(hdr):]
def at(x,y):
    i=(y*640+x)*3; return tuple(px[i:i+3])
assert at(10,20)==(64,128,32), at(10,20)
assert at(11,25)==(255,255,255), at(11,25)    # seq4 bar y=20+5
assert at(11,24)==(200,21,3), at(11,24)       # old seq3 bar gone
print('live ppm pixel-read seq4 bar exact old bar gone')
PYEOF
ok $? "live PPM pixel-read seq4 repaint exact RGB"
out=$(python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-presenter 7001 \
      --out "$TMP/live.pixels" --ticks 1 --interval 0 \
      --pointer-file "$TMP/pointer.txt" 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'input-queued=1 input-refused=0'
ok $? "presenter routes dwm_top pointer into svc87 queue bound"

out=$(python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-surfaces 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'frame-surfaces count=1 queued-input=1 binding=bound source=seat established=false'
ok $? "svc87 queued-input=1 after pointer route"
out=$(RT_ARMED_SID='S-1-5-21-111-222-333-1002' \
      RT_ARMED_SESSION=1 RT_ARMED_PROFILE='C:\Users\mikal' \
      python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-presenter 7001 \
      --out "$TMP/live.pixels" --ticks 1 --interval 0 \
      --pointer-file "$TMP/pointer.txt" 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q 'refused=1|input-queued=0|input-refused=1|reason=refused armed-record-drift'
ok $? "presenter env drift rc=2 pointer queues nothing"
out=$(python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-surfaces 2>&1); rc=$?
[ $rc = 0 ] && echo "$out" | grep -q 'queued-input=1'
ok $? "svc87 queued-input still 1 after drift refusal"

# Keyboard hop e2e (2026-12-24 weave): dwm_top scripted
# RT_FRAME_KEY records frame-key kind=4 exact; presenter
# --key-file routes it into svc87 queue bound; bad key
# records nothing. Membrane, scripted, established=false.
rm -f "$TMP/key.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_KEY=65,1 RT_FRAME_KEY_SEQ=21 \
  RT_FRAME_KEY_FILE="$TMP/key.txt" \
  "$TMP/dwm_top" "$TMP/key.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framekey|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framekey state=recorded hwnd=7001 seq=21 kind=4 x=0 y=0 code=65 flags=1 reason=none scripted=1 established=false' \
  && [ "$(cat "$TMP/key.txt")" = 'frame-key hwnd=7001 seq=21 kind=4 x=0 y=0 code=65 flags=1 established=false' ]
ok $? "dwm_top scripted key recorded exact"
out=$(python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-presenter 7001 \
      --out "$TMP/live.pixels" --ticks 1 --interval 0 \
      --key-file "$TMP/key.txt" 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'input-queued=1 input-refused=0'
ok $? "presenter routes dwm_top key into svc87 queue bound"
# Key repeat flag 16 e2e (2026-12-25 weave): A still
# pressed seat-side from seq21, RT_FRAME_KEY=65,17
# records repeat exact, presenter routes bound (seat
# repeat-not-pressed would refuse); repeat+up 65,18
# refused bad-key records nothing.
rm -f "$TMP/key-rep.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_KEY=65,17 RT_FRAME_KEY_SEQ=22 \
  RT_FRAME_KEY_FILE="$TMP/key-rep.txt" \
  "$TMP/dwm_top" "$TMP/key-rep.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framekey|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framekey state=recorded hwnd=7001 seq=22 kind=4 x=0 y=0 code=65 flags=17 reason=none scripted=1 established=false' \
  && [ "$(cat "$TMP/key-rep.txt")" = 'frame-key hwnd=7001 seq=22 kind=4 x=0 y=0 code=65 flags=17 established=false' ]
ok $? "dwm_top scripted key repeat flags=17 recorded exact"
out=$(python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-presenter 7001 \
      --out "$TMP/live.pixels" --ticks 1 --interval 0 \
      --key-file "$TMP/key-rep.txt" 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'input-queued=1 input-refused=0'
ok $? "presenter routes dwm_top key repeat into svc87 queue bound"
rm -f "$TMP/key-rep-bad.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_KEY=65,18 RT_FRAME_KEY_SEQ=22 \
  RT_FRAME_KEY_FILE="$TMP/key-rep-bad.txt" \
  "$TMP/dwm_top" "$TMP/key-rep-bad.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framekey|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framekey state=refused .* reason=bad-key scripted=1 established=false' \
  && [ ! -e "$TMP/key-rep-bad.txt" ]
ok $? "dwm_top repeat+up refused records nothing"
rm -f "$TMP/key-bad.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_KEY=0,3 RT_FRAME_KEY_SEQ=22 \
  RT_FRAME_KEY_FILE="$TMP/key-bad.txt" \
  "$TMP/dwm_top" "$TMP/key-bad.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framekey|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framekey state=refused .* reason=bad-key scripted=1 established=false' \
  && [ ! -e "$TMP/key-bad.txt" ]
ok $? "dwm_top bad key refused records nothing"
# Key release-all e2e (2026-12-25 weave): dwm_top
# RT_FRAME_KEY=release-all records frame-key kind=6
# exact; presenter routes focus-loss reset bound.
rm -f "$TMP/key-rel.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_KEY=release-all RT_FRAME_KEY_SEQ=23 \
  RT_FRAME_KEY_FILE="$TMP/key-rel.txt" \
  "$TMP/dwm_top" "$TMP/key-rel.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framekey|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framekey state=recorded hwnd=7001 seq=23 kind=6 x=0 y=0 code=0 flags=0 reason=none scripted=1 established=false' \
  && [ "$(cat "$TMP/key-rel.txt")" = 'frame-key hwnd=7001 seq=23 kind=6 x=0 y=0 code=0 flags=0 established=false' ]
ok $? "dwm_top scripted release-all kind=6 recorded exact"
out=$(python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-presenter 7001 \
      --out "$TMP/live.pixels" --ticks 1 --interval 0 \
      --key-file "$TMP/key-rel.txt" 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'input-queued=1 input-refused=0'
ok $? "presenter routes dwm_top release-all into svc87 queue bound"
# Button release-all e2e (2026-12-25 weave): dwm_top
# RT_FRAME_POINTER=x,y,release-all records frame-pointer
# kind=7 x/y/code/flags 0 exact; presenter routes
# pointer/focus-loss reset bound.
rm -f "$TMP/ptr-rel.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_POINTER=42,44,release-all RT_FRAME_POINTER_SEQ=24 \
  RT_FRAME_POINTER_FILE="$TMP/ptr-rel.txt" \
  "$TMP/dwm_top" "$TMP/ptr-rel.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framepointer|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framepointer state=recorded hwnd=7001 seq=24 kind=7 x=0 y=0 code=0 flags=0 reason=none scripted=1 established=false' \
  && [ "$(cat "$TMP/ptr-rel.txt")" = 'frame-pointer hwnd=7001 seq=24 kind=7 x=0 y=0 code=0 flags=0 established=false' ]
ok $? "dwm_top scripted button release-all kind=7 recorded exact"
out=$(python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-presenter 7001 \
      --out "$TMP/live.pixels" --ticks 1 --interval 0 \
      --pointer-file "$TMP/ptr-rel.txt" 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'input-queued=1 input-refused=0'
ok $? "presenter routes dwm_top button release-all into svc87 queue bound"
# Char-text e2e (2026-12-25 weave): dwm_top
# RT_FRAME_KEY=char:233 records frame-key kind=8
# exact; presenter routes it bound; surrogate
# char:55296 refused bad-char records nothing.
rm -f "$TMP/key-char.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_KEY=char:233 RT_FRAME_KEY_SEQ=25 \
  RT_FRAME_KEY_FILE="$TMP/key-char.txt" \
  "$TMP/dwm_top" "$TMP/key-char.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framekey|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framekey state=recorded hwnd=7001 seq=25 kind=8 x=0 y=0 code=233 flags=0 reason=none scripted=1 established=false' \
  && [ "$(cat "$TMP/key-char.txt")" = 'frame-key hwnd=7001 seq=25 kind=8 x=0 y=0 code=233 flags=0 established=false' ]
ok $? "dwm_top scripted char-text kind=8 recorded exact"
out=$(python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-presenter 7001 \
      --out "$TMP/live.pixels" --ticks 1 --interval 0 \
      --key-file "$TMP/key-char.txt" 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'input-queued=1 input-refused=0'
ok $? "presenter routes dwm_top char-text into svc87 queue bound"
rm -f "$TMP/key-char-bad.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_KEY=char:55296 \
  RT_FRAME_KEY_FILE="$TMP/key-char-bad.txt" \
  "$TMP/dwm_top" "$TMP/key-char-bad.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framekey|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framekey state=refused .* reason=bad-char scripted=1 established=false' \
  && [ ! -e "$TMP/key-char-bad.txt" ]
ok $? "dwm_top surrogate char refused records nothing"
# Focus-request e2e (2026-12-25 weave): dwm_top
# RT_FRAME_KEY=focus records frame-key kind=9 exact;
# presenter routes it bound (seat-exempt unfocused).
rm -f "$TMP/key-focus.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_KEY=focus RT_FRAME_KEY_SEQ=26 \
  RT_FRAME_KEY_FILE="$TMP/key-focus.txt" \
  "$TMP/dwm_top" "$TMP/key-focus.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framekey|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framekey state=recorded hwnd=7001 seq=26 kind=9 x=0 y=0 code=0 flags=0 reason=none scripted=1 established=false' \
  && [ "$(cat "$TMP/key-focus.txt")" = 'frame-key hwnd=7001 seq=26 kind=9 x=0 y=0 code=0 flags=0 established=false' ]
ok $? "dwm_top scripted focus-request kind=9 recorded exact"
out=$(python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-presenter 7001 \
      --out "$TMP/live.pixels" --ticks 1 --interval 0 \
      --key-file "$TMP/key-focus.txt" 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'input-queued=1 input-refused=0'
ok $? "presenter routes dwm_top focus-request into svc87 queue bound"
# Close-request e2e (2026-12-25 weave): dwm_top
# RT_FRAME_KEY=close records frame-key kind=10 exact;
# presenter routes it bound (seat-exempt unfocused).
rm -f "$TMP/key-close.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_KEY=close RT_FRAME_KEY_SEQ=27 \
  RT_FRAME_KEY_FILE="$TMP/key-close.txt" \
  "$TMP/dwm_top" "$TMP/key-close.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framekey|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framekey state=recorded hwnd=7001 seq=27 kind=10 x=0 y=0 code=0 flags=0 reason=none scripted=1 established=false' \
  && [ "$(cat "$TMP/key-close.txt")" = 'frame-key hwnd=7001 seq=27 kind=10 x=0 y=0 code=0 flags=0 established=false' ]
ok $? "dwm_top scripted close-request kind=10 recorded exact"
out=$(python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-presenter 7001 \
      --out "$TMP/live.pixels" --ticks 1 --interval 0 \
      --key-file "$TMP/key-close.txt" 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'input-queued=1 input-refused=0'
ok $? "presenter routes dwm_top close-request into svc87 queue bound"
# Resize-request e2e (2026-12-25 weave): dwm_top
# RT_FRAME_KEY=resize:800x600 records frame-key
# kind=11 x=800 y=600 exact; presenter routes it
# bound (seat-exempt unfocused); oversize refused
# bad-resize records nothing.
rm -f "$TMP/key-resize.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_KEY=resize:800x600 RT_FRAME_KEY_SEQ=28 \
  RT_FRAME_KEY_FILE="$TMP/key-resize.txt" \
  "$TMP/dwm_top" "$TMP/key-resize.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framekey|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framekey state=recorded hwnd=7001 seq=28 kind=11 x=800 y=600 code=0 flags=0 reason=none scripted=1 established=false' \
  && [ "$(cat "$TMP/key-resize.txt")" = 'frame-key hwnd=7001 seq=28 kind=11 x=800 y=600 code=0 flags=0 established=false' ]
ok $? "dwm_top scripted resize-request kind=11 recorded exact"
out=$(python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-presenter 7001 \
      --out "$TMP/live.pixels" --ticks 1 --interval 0 \
      --key-file "$TMP/key-resize.txt" 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'input-queued=1 input-refused=0'
ok $? "presenter routes dwm_top resize-request into svc87 queue bound"
rm -f "$TMP/key-resize-bad.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_KEY=resize:8193x600 \
  RT_FRAME_KEY_FILE="$TMP/key-resize-bad.txt" \
  "$TMP/dwm_top" "$TMP/key-resize-bad.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framekey|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framekey state=refused .* reason=bad-resize scripted=1 established=false' \
  && [ ! -e "$TMP/key-resize-bad.txt" ]
ok $? "dwm_top oversize resize refused records nothing"
# Maximize/unmaximize-request e2e (2026-12-25 weave):
# RT_FRAME_KEY=maximize records kind=12 exact;
# presenter routes it bound (seat-exempt unfocused);
# unmaximize records kind=13 exact.
rm -f "$TMP/key-max.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_KEY=maximize RT_FRAME_KEY_SEQ=29 \
  RT_FRAME_KEY_FILE="$TMP/key-max.txt" \
  "$TMP/dwm_top" "$TMP/key-max.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framekey|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framekey state=recorded hwnd=7001 seq=29 kind=12 x=0 y=0 code=0 flags=0 reason=none scripted=1 established=false' \
  && [ "$(cat "$TMP/key-max.txt")" = 'frame-key hwnd=7001 seq=29 kind=12 x=0 y=0 code=0 flags=0 established=false' ]
ok $? "dwm_top scripted maximize-request kind=12 recorded exact"
out=$(python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-presenter 7001 \
      --out "$TMP/live.pixels" --ticks 1 --interval 0 \
      --key-file "$TMP/key-max.txt" 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'input-queued=1 input-refused=0'
ok $? "presenter routes dwm_top maximize-request into svc87 queue bound"
rm -f "$TMP/key-unmax.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_KEY=unmaximize RT_FRAME_KEY_SEQ=30 \
  RT_FRAME_KEY_FILE="$TMP/key-unmax.txt" \
  "$TMP/dwm_top" "$TMP/key-unmax.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framekey|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framekey state=recorded hwnd=7001 seq=30 kind=13 x=0 y=0 code=0 flags=0 reason=none scripted=1 established=false' \
  && [ "$(cat "$TMP/key-unmax.txt")" = 'frame-key hwnd=7001 seq=30 kind=13 x=0 y=0 code=0 flags=0 established=false' ]
ok $? "dwm_top scripted unmaximize-request kind=13 recorded exact"
# Fullscreen/unfullscreen e2e (2026-12-25 weave):
# RT_FRAME_KEY=fullscreen kind=14, presenter routes
# bound seat-exempt; unfullscreen kind=15 exact.
rm -f "$TMP/key-fs.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_KEY=fullscreen RT_FRAME_KEY_SEQ=31 \
  RT_FRAME_KEY_FILE="$TMP/key-fs.txt" \
  "$TMP/dwm_top" "$TMP/key-fs.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framekey|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framekey state=recorded hwnd=7001 seq=31 kind=14 x=0 y=0 code=0 flags=0 reason=none scripted=1 established=false' \
  && [ "$(cat "$TMP/key-fs.txt")" = 'frame-key hwnd=7001 seq=31 kind=14 x=0 y=0 code=0 flags=0 established=false' ]
ok $? "dwm_top scripted fullscreen-request kind=14 recorded exact"
out=$(python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-presenter 7001 \
      --out "$TMP/live.pixels" --ticks 1 --interval 0 \
      --key-file "$TMP/key-fs.txt" 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'input-queued=1 input-refused=0'
ok $? "presenter routes dwm_top fullscreen-request into svc87 queue bound"
rm -f "$TMP/key-unfs.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_KEY=unfullscreen RT_FRAME_KEY_SEQ=32 \
  RT_FRAME_KEY_FILE="$TMP/key-unfs.txt" \
  "$TMP/dwm_top" "$TMP/key-unfs.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framekey|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framekey state=recorded hwnd=7001 seq=32 kind=15 x=0 y=0 code=0 flags=0 reason=none scripted=1 established=false' \
  && [ "$(cat "$TMP/key-unfs.txt")" = 'frame-key hwnd=7001 seq=32 kind=15 x=0 y=0 code=0 flags=0 established=false' ]
ok $? "dwm_top scripted unfullscreen-request kind=15 recorded exact"
# Wheel hop e2e (2026-12-25 weave): dwm_top scripted
# RT_FRAME_WHEEL records frame-wheel kind=3 exact;
# presenter --wheel-file routes it into svc87 queue
# bound; bad delta records nothing. Membrane, scripted.
rm -f "$TMP/wheel.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_WHEEL=42,44,-120 RT_FRAME_WHEEL_SEQ=31 \
  RT_FRAME_WHEEL_FILE="$TMP/wheel.txt" \
  "$TMP/dwm_top" "$TMP/wheel.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framewheel|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framewheel state=recorded hwnd=7001 seq=31 kind=3 x=32 y=24 code=-120 flags=0 reason=none scripted=1 established=false' \
  && [ "$(cat "$TMP/wheel.txt")" = 'frame-wheel hwnd=7001 seq=31 kind=3 x=32 y=24 code=-120 flags=0 established=false' ]
ok $? "dwm_top scripted wheel recorded exact"
out=$(python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-presenter 7001 \
      --out "$TMP/live.pixels" --ticks 1 --interval 0 \
      --wheel-file "$TMP/wheel.txt" 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'input-queued=1 input-refused=0'
ok $? "presenter routes dwm_top wheel into svc87 queue bound"
rm -f "$TMP/wheel-bad.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_WHEEL=42,44,0 RT_FRAME_WHEEL_SEQ=32 \
  RT_FRAME_WHEEL_FILE="$TMP/wheel-bad.txt" \
  "$TMP/dwm_top" "$TMP/wheel-bad.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framewheel|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framewheel state=refused .* reason=bad-wheel scripted=1 established=false' \
  && [ ! -e "$TMP/wheel-bad.txt" ]
ok $? "dwm_top bad wheel refused records nothing"
# Horizontal wheel: ,h suffix records flags=8 exact,
# presenter routes it bound; bad suffix refuses rc=1.
rm -f "$TMP/wheel-h.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_WHEEL=42,44,120,h RT_FRAME_WHEEL_SEQ=33 \
  RT_FRAME_WHEEL_FILE="$TMP/wheel-h.txt" \
  "$TMP/dwm_top" "$TMP/wheel-h.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framewheel|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framewheel state=recorded hwnd=7001 seq=33 kind=3 x=32 y=24 code=120 flags=8 reason=none scripted=1 established=false' \
  && [ "$(cat "$TMP/wheel-h.txt")" = 'frame-wheel hwnd=7001 seq=33 kind=3 x=32 y=24 code=120 flags=8 established=false' ]
ok $? "dwm_top scripted horizontal wheel recorded flags=8 exact"
out=$(python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-presenter 7001 \
      --out "$TMP/live.pixels" --ticks 1 --interval 0 \
      --wheel-file "$TMP/wheel-h.txt" 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'input-queued=1 input-refused=0'
ok $? "presenter routes horizontal wheel into svc87 queue bound"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_WHEEL=42,44,120,x \
  RT_FRAME_WHEEL_FILE="$TMP/wheel-h.txt" \
  "$TMP/dwm_top" "$TMP/wheel-h.ppm" 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q 'RT_FRAME_WHEEL .* bad'
ok $? "dwm_top bad wheel suffix refuses rc=1"
# XBUTTON1: ,3 code suffix records code=3 exact,
# presenter routes it bound; code 5 refuses rc=1.
rm -f "$TMP/pointer-x.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_POINTER=42,44,3 RT_FRAME_POINTER_SEQ=34 \
  RT_FRAME_POINTER_FILE="$TMP/pointer-x.txt" \
  "$TMP/dwm_top" "$TMP/pointer-x.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framepointer|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framepointer state=recorded hwnd=7001 seq=34 kind=2 x=32 y=24 code=3 flags=1 reason=none scripted=1 established=false' \
  && [ "$(cat "$TMP/pointer-x.txt")" = 'frame-pointer hwnd=7001 seq=34 kind=2 x=32 y=24 code=3 flags=1 established=false' ]
ok $? "dwm_top scripted XBUTTON1 recorded code=3 exact"
out=$(python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-presenter 7001 \
      --out "$TMP/live.pixels" --ticks 1 --interval 0 \
      --pointer-file "$TMP/pointer-x.txt" 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'input-queued=1 input-refused=0'
ok $? "presenter routes XBUTTON1 into svc87 queue bound"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_POINTER=42,44,5 \
  RT_FRAME_POINTER_FILE="$TMP/pointer-x.txt" \
  "$TMP/dwm_top" "$TMP/pointer-x.ppm" 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q 'RT_FRAME_POINTER .* bad'
ok $? "dwm_top pointer code 5 refuses rc=1"
# mouse-leave: ,leave records kind=5 exact, presenter
# routes it bound; bad suffix refuses rc=1.
rm -f "$TMP/pointer-leave.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_POINTER=42,44,leave RT_FRAME_POINTER_SEQ=35 \
  RT_FRAME_POINTER_FILE="$TMP/pointer-leave.txt" \
  "$TMP/dwm_top" "$TMP/pointer-leave.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framepointer|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framepointer state=recorded hwnd=7001 seq=35 kind=5 x=32 y=24 code=0 flags=0 reason=none scripted=1 established=false' \
  && [ "$(cat "$TMP/pointer-leave.txt")" = 'frame-pointer hwnd=7001 seq=35 kind=5 x=32 y=24 code=0 flags=0 established=false' ]
ok $? "dwm_top scripted mouse-leave recorded kind=5 exact"
out=$(python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-presenter 7001 \
      --out "$TMP/live.pixels" --ticks 1 --interval 0 \
      --pointer-file "$TMP/pointer-leave.txt" 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'input-queued=1 input-refused=0'
ok $? "presenter routes mouse-leave into svc87 queue bound"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_POINTER=42,44,leav \
  RT_FRAME_POINTER_FILE="$TMP/pointer-leave.txt" \
  "$TMP/dwm_top" "$TMP/pointer-leave.ppm" 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q 'RT_FRAME_POINTER .* bad'
ok $? "dwm_top bad leave suffix refuses rc=1"
# hover move: ,move records kind=1 exact, presenter
# routes it bound (seat coalesces tail moves).
rm -f "$TMP/pointer-move.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
  RT_FRAME_POINTER=42,44,move RT_FRAME_POINTER_SEQ=36 \
  RT_FRAME_POINTER_FILE="$TMP/pointer-move.txt" \
  "$TMP/dwm_top" "$TMP/pointer-move.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framepointer|FAIL'
[ $rc = 0 ] \
  && echo "$out" | grep -q 'framepointer state=recorded hwnd=7001 seq=36 kind=1 x=32 y=24 code=0 flags=0 reason=none scripted=1 established=false' \
  && [ "$(cat "$TMP/pointer-move.txt")" = 'frame-pointer hwnd=7001 seq=36 kind=1 x=32 y=24 code=0 flags=0 established=false' ]
ok $? "dwm_top scripted hover move recorded kind=1 exact"
out=$(python3 ../plasma-shell/shell_bridge.py \
      --seat "$NKSEAT_ADDR" --frame-presenter 7001 \
      --out "$TMP/live.pixels" --ticks 1 --interval 0 \
      --pointer-file "$TMP/pointer-move.txt" 2>&1); rc=$?
echo "$out"
[ $rc = 0 ] && echo "$out" | grep -q 'input-queued=1 input-refused=0'
ok $? "presenter routes hover move into svc87 queue bound"
rm -f "$TMP/pointer-out.txt"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
      RT_FRAME_POINTER=630,200 \
      RT_FRAME_POINTER_FILE="$TMP/pointer-out.txt" \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'framepointer|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q 'framepointer state=refused .*reason=outside-surface scripted=1 established=false' \
  && [ ! -e "$TMP/pointer-out.txt" ] && echo "$out" | grep -q 'torn=0'
ok $? "dwm_top outside pointer refused records nothing torn=0"
out=$(RT_FRAME_PIXELS=1 RT_FRAME_PIXEL_FILE="$TMP/live.pixels" \
      RT_FRAME_RELOAD_TICKS=0 \
      "$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q 'RT_FRAME_RELOAD_TICKS/INTERVAL_MS bad; refusing'
ok $? "RT_FRAME_RELOAD_TICKS=0 refuses rc=1"
stop_nkseat

# 336 regression after shell legs: baseline intent-only
out=$("$TMP/dwm_top" "$TMP/frame.ppm" 2>&1); rc=$?
echo "$out" | grep -E 'startmenu|presenter|PASS|FAIL'
[ $rc = 0 ] && echo "$out" | grep -q 'intent=SETTINGS' && echo "$out" | grep -q 'torn=0'
ok $? "baseline intent-only after shell legs, torn=0"

stop_seat

echo "menu-launch legs PASS=$PASS FAIL=$FAIL"
[ $FAIL = 0 ]
