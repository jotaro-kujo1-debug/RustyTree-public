#!/usr/bin/env bash
# Guest stub proof: mingw exe builds for Windows (not run, no Wine
# claim); Linux build of same source runs against real seat process:
# forward reg/event round trip + reverse nt-query-version answer.
# Membrane, container.
set -u
cd "$(dirname "$0")"
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
BIN=../target/release/lx-direct
SHM="/tmp/lx-guest-stub-test-$$.shm"
STUB="/tmp/lxstub-$$"
EXE="/tmp/lxstub-$$.exe"
PASS=0; FAIL=0
ok() { if [ "$1" = 0 ]; then PASS=$((PASS+1)); echo "PASS $2"; else FAIL=$((FAIL+1)); echo "FAIL $2"; fi; }

gcc -O2 -Wall -Wextra -o "$STUB" lxstub.c
ok $? "linux stub build (gcc, same source)"

if command -v x86_64-w64-mingw32-gcc >/dev/null; then
  x86_64-w64-mingw32-gcc -O2 -Wall -Wextra -o "$EXE" lxstub.c -lntdll \
    && echo "mingw guest exe $(stat -c%s "$EXE") bytes (built, not run)"
  ok $? "mingw guest build"
else
  echo "SKIP mingw not available"
fi

(cd .. && "$CARGO" build --release --offline >/dev/null 2>&1)
ok $? "cargo build --release --offline"

"$BIN" seat "$SHM" >/tmp/lx-guest-stub-seat-$$.log 2>&1 &
SEAT_PID=$!
sleep 0.3

timeout 15 "$STUB" "$SHM" demo OliverTree RustyTree ev1 \
  >/tmp/lx-guest-stub-demo-$$.log 2>&1 &
STUB_PID=$!
sleep 0.5
out=$(timeout 10 "$BIN" ask "$SHM" nt-query-version); rc=$?
wait "$STUB_PID"; stub_rc=$?
cat /tmp/lx-guest-stub-demo-$$.log
[ $stub_rc = 0 ]; ok $? "stub demo forward+reverse rc=$stub_rc"
grep -q 'reg-query status=0 payload=RustyTree' /tmp/lx-guest-stub-demo-$$.log
ok $? "stub reg-query round trip"
grep -q 'event-wait-check status=258' /tmp/lx-guest-stub-demo-$$.log
ok $? "stub event wait before signal = 258"
grep -q 'reverse service=101 status=0 payload=.' /tmp/lx-guest-stub-demo-$$.log
ok $? "stub answered reverse nt-query-version"
[ $rc = 0 ] && case "$out" in 'status=0 payload='?*) true;; *) false;; esac
ok $? "seat ask nt-query-version ($out)"

out=$(timeout 5 "$STUB" "$SHM" reg-query OliverTree); rc=$?
[ $rc = 0 ] && [ "$out" = "status=0 payload=RustyTree" ]
ok $? "stub single reg-query ($out)"

kill "$SEAT_PID" 2>/dev/null; wait "$SEAT_PID" 2>/dev/null
timeout 5 "$STUB" "/tmp/lx-guest-stub-absent-$$.shm" reg-query x >/dev/null 2>&1; rc=$?
[ $rc != 0 ] && [ $rc != 124 ]; ok $? "absent ring: stub fails closed rc=$rc"

rm -f "$SHM" "$STUB" "$EXE" /tmp/lx-guest-stub-*-$$.log
echo "GUEST-STUB TESTS: PASS=$PASS FAIL=$FAIL"
[ $FAIL = 0 ]
