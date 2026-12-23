#!/usr/bin/env bash
# Container membrane test: syntax, status, seat-first start against a
# temp session dir, restart refusal while pod "runs", page serve loopback.
# Pod GUI launch is stubbed via a fake repo layout? No: cmd_start calls
# the real pod GUI launch.sh, which needs curl/brave. Here we test
# status + seat-restart refusal + page; full start is PC proof.
set -u
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PASS=0; FAIL=0
ok() { if [ "$1" = 0 ]; then PASS=$((PASS+1)); echo "PASS $2"; else FAIL=$((FAIL+1)); echo "FAIL $2"; fi; }

bash -n "$HERE/launch.sh"; ok $? "launch.sh syntax"
python3 -m py_compile "$HERE/server.py"; ok $? "server.py compiles"
grep -q '0\.0\.0\.0' "$HERE/launch.sh" "$HERE/server.py" && rc=1 || rc=0
# the only 0.0.0.0 mention allowed is the "nothing binds" comment
grep -v 'nothing binds\|Nothing here binds' "$HERE/launch.sh" "$HERE/server.py" | grep -q '0\.0\.0\.0' && rc=1 || rc=0
ok $rc "no 0.0.0.0 bind"

TMP="$(mktemp -d)"
export RT_SEAT_DIR="$TMP/session"

out="$(bash "$HERE/launch.sh" status)"; rc=$?
[ $rc = 0 ] && echo "$out" | grep -q "seat: not running" && echo "$out" | grep -q "ring file:"
ok $? "status plain words ($out)"

# seat-restart with pod running must refuse and change nothing
out="$(RT_FAKE_POD_RUNNING=1 bash "$HERE/launch.sh" seat-restart 2>&1)"; rc=$?
[ $rc != 0 ] && echo "$out" | grep -q "REFUSED: pod is running"
ok $? "seat restart refused while pod runs"

# seat start via seat-restart (pod not running), ring file appears
out="$(bash "$HERE/launch.sh" seat-restart 2>&1)"; rc=$?
[ $rc = 0 ] && [ -f "$RT_SEAT_DIR/lx-ring.bin" ] && [ "$(stat -c %s "$RT_SEAT_DIR/lx-ring.bin")" -ge 69632 ]
ok $? "seat starts, ring file present ($out)"

out="$(bash "$HERE/launch.sh" status)"
echo "$out" | grep -q "seat: running"; ok $? "status shows seat running"

# second restart while pod runs: refused, seat pid unchanged
pid_before="$(cat "$RT_SEAT_DIR/lx-seat.pid")"
RT_FAKE_POD_RUNNING=1 bash "$HERE/launch.sh" seat-restart >/dev/null 2>&1; rc=$?
[ $rc != 0 ] && [ "$(cat "$RT_SEAT_DIR/lx-seat.pid")" = "$pid_before" ] && kill -0 "$pid_before"
ok $? "refused restart leaves seat untouched"

kill "$pid_before" 2>/dev/null

# page serve on loopback, big buttons, status API
RT_HOST_LAUNCH_PORT=18799 python3 "$HERE/server.py" >/dev/null 2>&1 &
SRV=$!
sleep 0.5
page="$(curl -sf http://127.0.0.1:18799/)"
echo "$page" | grep -q "Start everything" && echo "$page" | grep -q "background:#000"
ok $? "page serves loopback, black, big buttons"
api="$(curl -sf -X POST http://127.0.0.1:18799/api/status)"
echo "$api" | grep -q "seat:"; ok $? "status API answers ($api)"
kill "$SRV" 2>/dev/null
rm -rf "$TMP"
echo "HOST-LAUNCH TESTS: PASS=$PASS FAIL=$FAIL"
[ $FAIL = 0 ]
