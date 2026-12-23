#!/usr/bin/env bash
# Two-process proof: seat background, client queries over the ring,
# kill seat, client fails closed bounded. Membrane, container.
set -u
cd "$(dirname "$0")"
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
BIN=target/release/lx-direct
SHM="/tmp/lx-direct-test-$$.shm"
PASS=0; FAIL=0
ok() { if [ "$1" = 0 ]; then PASS=$((PASS+1)); echo "PASS $2"; else FAIL=$((FAIL+1)); echo "FAIL $2"; fi; }

"$CARGO" build --release --offline >/dev/null 2>&1
ok $? "cargo build --release --offline"

# Create-process fixture: allowlisted rt-hello.exe under a root.
ROOT="/tmp/lx-direct-root-$$"
mkdir -p "$ROOT/Windows/System32"
printf '#!/bin/sh\necho "$NT_SESSION $1" > marker.txt\n' > "$ROOT/Windows/System32/rt-hello.exe"
chmod +x "$ROOT/Windows/System32/rt-hello.exe"
mkdir -p "$ROOT/profile/users/mikal"
RT_PROFILE_DIR="$ROOT/profile/users/mikal" RT_LX_CREATE_ROOT="$ROOT" RT_LX_CREATE_ALLOW="rt-hello.exe" \
  "$BIN" seat "$SHM" >/tmp/lx-direct-seat-$$.log 2>&1 &
SEAT_PID=$!
sleep 0.3

out=$("$BIN" client "$SHM" reg-set OliverTree RustyTree); rc=$?
[ $rc = 0 ] && echo "$out" | grep -q "^status=0 payload= "; ok $? "reg-set ($out)"

out=$("$BIN" client "$SHM" reg-query OliverTree); rc=$?
[ $rc = 0 ] && echo "$out" | grep -q "^status=0 payload=RustyTree "; ok $? "reg-query ($out)"

out=$("$BIN" client "$SHM" event-wait-check ev1); rc=$?
echo "$out" | grep -q "^status=258 payload= "; ok $? "event-wait-check before signal = WAIT_TIMEOUT ($out)"

out=$("$BIN" client "$SHM" event-signal ev1); rc=$?
[ $rc = 0 ]; ok $? "event-signal ($out)"

out=$("$BIN" client "$SHM" event-wait-check ev1); rc=$?
[ $rc = 0 ] && echo "$out" | grep -q "^status=0 payload= "; ok $? "event-wait-check after signal ($out)"

out=$("$BIN" client "$SHM" create-process 'C:\Windows\System32\rt-hello.exe' 'C:\Windows\System32' oliver); rc=$?
[ $rc = 0 ] && echo "$out" | grep -qE '^status=0 payload=pid=[0-9]+ '; ok $? "create-process real pid ($out)"
for i in 1 2 3 4 5 6 7 8 9 10; do [ -f "$ROOT/Windows/System32/marker.txt" ] && break; sleep 0.2; done
[ "$(cat "$ROOT/Windows/System32/marker.txt" 2>/dev/null)" = "1 oliver" ]; ok $? "create-process child ran in guest cwd, NT_SESSION=1, arg passed"

rm -f "$ROOT/Windows/System32/marker.txt"
out=$("$BIN" client "$SHM" create-process 'C:\Windows\System32\rt-hello.exe' --cwd 'C:\Windows\System32' -- oliver); rc=$?
[ $rc = 0 ] && echo "$out" | grep -qE '^status=0 payload=pid=[0-9]+ '; ok $? "create-process --cwd real pid ($out)"
for i in 1 2 3 4 5 6 7 8 9 10; do [ -f "$ROOT/Windows/System32/marker.txt" ] && break; sleep 0.2; done
[ "$(cat "$ROOT/Windows/System32/marker.txt" 2>/dev/null)" = "1 oliver" ]; ok $? "create-process --cwd child ran in guest cwd, arg passed"

rm -f "$ROOT/Windows/System32/marker.txt" "$ROOT/marker.txt"
out=$("$BIN" client "$SHM" create-process 'C:\Windows\System32\rt-hello.exe' --cwd 'Windows\System32' oliver); rc=$?
[ $rc = 2 ] && echo "$out" | grep -q 'refused=cwd.*spawned=0'; ok $? "create-process relative --cwd refused rc=2 ($out)"
out=$("$BIN" client "$SHM" create-process 'C:\Windows\System32\rt-hello.exe' --cwd 'C:\Nope\Missing' oliver); rc=$?
[ $rc != 0 ] && echo "$out" | grep -q 'status=-1073741766'; ok $? "create-process nonexistent --cwd seat OBJECT_PATH_NOT_FOUND ($out)"
sleep 0.2
[ ! -f "$ROOT/Windows/System32/marker.txt" ] && [ ! -f "$ROOT/marker.txt" ]; ok $? "refused --cwd spawned nothing (no marker)"

out=$("$BIN" client "$SHM" create-process 'C:\Windows\System32\evil.exe' -); rc=$?
[ $rc != 0 ]; ok $? "create-process not allowlisted denied ($out)"

out=$("$BIN" client "$SHM" create-process 'C:\..\..\bin\rt-hello.exe' -); rc=$?
[ $rc != 0 ]; ok $? "create-process traversal outside root denied ($out)"

timeout 5 "$BIN" client "$SHM" create-process 'C:\Windows\System32\rt-hello.exe' - "$(printf 'a%.0s' $(seq 1 200))" >/dev/null 2>&1; rc=$?
[ $rc != 0 ] && [ $rc != 124 ]; ok $? "create-process oversize rejected not truncated rc=$rc"

# Integration services through the real ring (renumbered blocks).
out=$("$BIN" client "$SHM" gpu-adapter); rc=$?
[ $rc = 0 ] && echo "$out" | grep -q "payload_hex=14140000"; ok $? "gpu-adapter 30 dummy vendor 1414 ($out)"
out=$("$BIN" client "$SHM" gpu-capsets); rc=$?
[ $rc = 0 ] && echo "$out" | grep -q "payload_hex=010000000200000001000000"; ok $? "gpu-capsets 31 virgl2 ($out)"
out=$("$BIN" client "$SHM" win-register OliverClass); rc=$?
[ $rc = 0 ] && echo "$out" | grep -q "payload_hex=01c0"; ok $? "win-register 10 atom c001 ($out)"
out=$("$BIN" client "$SHM" win-create 49153 OliverTree); rc=$?
[ $rc = 0 ] && echo "$out" | grep -q "payload_hex=0200010000000000"; ok $? "win-create 11 hwnd 10002 ($out)"
out=$("$BIN" client "$SHM" file-write 'C:\users\mikal\Documents\save.txt' OliverTree); rc=$?
[ $rc = 0 ]; ok $? "file-write 20/22/23 ($out)"
out=$("$BIN" client "$SHM" file-read 'C:\users\mikal\Documents\save.txt'); rc=$?
[ $rc = 0 ] && echo "$out" | grep -q "^status=0 payload=OliverTree"; ok $? "file-read 20/21/23 round trip ($out)"
[ "$(cat "$ROOT/profile/users/mikal/Documents/save.txt" 2>/dev/null)" = "OliverTree" ]; ok $? "file bytes on disk in profile"

kill "$SEAT_PID" 2>/dev/null; wait "$SEAT_PID" 2>/dev/null
start=$(date +%s)
timeout 5 "$BIN" client "$SHM" reg-query OliverTree >/dev/null 2>&1; rc=$?
elapsed=$(( $(date +%s) - start ))
[ $rc != 0 ] && [ $rc != 124 ] && [ $elapsed -le 3 ]; ok $? "seat dead: client fails closed bounded rc=$rc elapsed=${elapsed}s"

timeout 5 "$BIN" client "/tmp/lx-direct-absent-$$.shm" reg-query x >/dev/null 2>&1; rc=$?
[ $rc != 0 ] && [ $rc != 124 ]; ok $? "absent shm: client fails closed rc=$rc"

"$BIN" bench 10000
ok $? "bench 10000 round trips both paths"

rm -rf "$ROOT"
rm -f "$SHM" /tmp/lx-direct-seat-$$.log
echo "LX-DIRECT TESTS: PASS=$PASS FAIL=$FAIL"
[ $FAIL = 0 ]
