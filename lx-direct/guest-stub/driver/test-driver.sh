#!/usr/bin/env bash
# Driver-form proof: mingw-w64 .sys builds (NT native subsystem,
# ntoskrnl imports; built, never loaded here, no guest claim);
# Linux build of same source runs dispatch-marshal core against
# real seat process. Membrane, container.
set -u
cd "$(dirname "$0")"
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
BIN=../../target/release/lx-direct
SHM="/tmp/lx-driver-test-$$.shm"
HARNESS="/tmp/lxdrv-test-$$"
SYS="/tmp/RustyTreeLX-$$.sys"
PASS=0; FAIL=0
ok() { if [ "$1" = 0 ]; then PASS=$((PASS+1)); echo "PASS $2"; else FAIL=$((FAIL+1)); echo "FAIL $2"; fi; }

gcc -O2 -Wall -Wextra -DRT_LX_LINUX_TEST -o "$HARNESS" lxdrv.c
ok $? "linux harness build (gcc, same source)"

if command -v x86_64-w64-mingw32-gcc >/dev/null; then
  x86_64-w64-mingw32-gcc -O2 -Wall -Wextra \
    -I/usr/x86_64-w64-mingw32/include/ddk \
    -nostdlib -fno-stack-protector -shared \
    -Wl,--subsystem,native -Wl,--entry,DriverEntry \
    -o "$SYS" lxdrv.c -lntoskrnl -lhal \
    && echo "mingw driver $(stat -c%s "$SYS") bytes (built, not loaded)"
  ok $? "mingw .sys build"
  x86_64-w64-mingw32-objdump -p "$SYS" | grep -q '(NT native)'
  ok $? ".sys subsystem NT native"
  x86_64-w64-mingw32-objdump -p "$SYS" | grep -qi 'ntoskrnl.exe'
  ok $? ".sys imports ntoskrnl.exe"
  x86_64-w64-mingw32-objdump -p "$SYS" | grep -qi 'msvcrt'
  [ $? != 0 ]; ok $? ".sys no msvcrt (kernel-clean)"
else
  echo "SKIP mingw not available"
fi

(cd ../.. && "$CARGO" build --release --offline >/dev/null 2>&1)
ok $? "cargo build --release --offline"

# Create-process fixture: allowlisted app.exe script under a root.
FIXTURE="/tmp/lx-driver-root-$$"
mkdir -p "$FIXTURE"
printf '#!/bin/sh\nexit 0\n' > "$FIXTURE/app.exe"
chmod +x "$FIXTURE/app.exe"
RT_LX_CREATE_ROOT="$FIXTURE" RT_LX_CREATE_ALLOW="app.exe" \
  "$BIN" seat "$SHM" >/tmp/lx-driver-seat-$$.log 2>&1 &
SEAT_PID=$!
sleep 0.3

timeout 15 "$HARNESS" "$SHM" >/tmp/lx-driver-harness-$$.log 2>&1; rc=$?
cat /tmp/lx-driver-harness-$$.log
[ $rc = 0 ]; ok $? "harness dispatch vs real seat rc=$rc"
grep -q 'DRIVER-DISPATCH: PASS=10 FAIL=0' /tmp/lx-driver-harness-$$.log
ok $? "harness inner PASS=10"

kill "$SEAT_PID" 2>/dev/null; wait "$SEAT_PID" 2>/dev/null
timeout 5 "$HARNESS" "/tmp/lx-driver-absent-$$.shm" >/dev/null 2>&1; rc=$?
[ $rc != 0 ] && [ $rc != 124 ]; ok $? "absent ring: harness fails closed rc=$rc"

rm -rf "$FIXTURE"
rm -f "$SHM" "$HARNESS" "$SYS" /tmp/lx-driver-*-$$.log
echo "DRIVER TESTS: PASS=$PASS FAIL=$FAIL"
[ $FAIL = 0 ]
