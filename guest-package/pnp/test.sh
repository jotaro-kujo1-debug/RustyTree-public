#!/usr/bin/env bash
# PnP conversion proof: mingw compile + INF/source shape checks.
# Membrane: never loaded in a guest, no MSI delivered.
set -u
cd "$(dirname "$0")"
PASS=0; FAIL=0
ok() { if [ "$1" = 0 ]; then PASS=$((PASS+1)); echo "PASS $2"; else FAIL=$((FAIL+1)); echo "FAIL $2"; fi; }
SYS=/tmp/RustyTreeLXPnP-$$.sys

if command -v x86_64-w64-mingw32-gcc >/dev/null; then
  x86_64-w64-mingw32-gcc -O2 -Wall -Wextra \
    -I/usr/x86_64-w64-mingw32/include/ddk \
    -nostdlib -fno-stack-protector -shared \
    -Wl,--subsystem,native -Wl,--entry,DriverEntry \
    -o "$SYS" rtpnp.c -lntoskrnl 2>/tmp/rtpnp-build-$$.log
  rc=$?; cat /tmp/rtpnp-build-$$.log
  ok $rc "mingw PnP .sys build ($(stat -c%s "$SYS" 2>/dev/null) bytes, not loaded)"
  x86_64-w64-mingw32-objdump -p "$SYS" | grep -q '(NT native)'
  ok $? ".sys subsystem NT native"
  x86_64-w64-mingw32-objdump -p "$SYS" | grep -qi 'ntoskrnl.exe'
  ok $? ".sys imports ntoskrnl.exe"
  x86_64-w64-mingw32-objdump -p "$SYS" | grep -qi 'msvcrt'
  [ $? != 0 ]; ok $? ".sys no msvcrt (kernel-clean)"
  x86_64-w64-mingw32-objdump -p "$SYS" | grep -qi 'hal.dll'
  [ $? != 0 ]; ok $? ".sys no HAL (PnP resources, no PCI scan)"
else
  echo "SKIP mingw not available"
fi

for sym in rt_add_device IRP_MN_START_DEVICE IRP_MN_REMOVE_DEVICE \
           IRP_MN_STOP_DEVICE IRP_MN_SURPRISE_REMOVAL \
           IoAttachDeviceToDeviceStack IoConnectInterruptEx \
           CONNECT_MESSAGE_BASED IoDisconnectInterruptEx \
           AllocatedResourcesTranslated MmMapIoSpace; do
  grep -q "$sym" rtpnp.c; ok $? "source has $sym"
done

grep -q 'PCI\\VEN_1AF4&DEV_1110' RustyTreeLX.inf
ok $? "INF matches 1af4:1110"
grep -q 'MSISupported,0x00010001,1' RustyTreeLX.inf
ok $? "INF MSI supported registry"
grep -q 'MessageNumberLimit,0x00010001,2' RustyTreeLX.inf
ok $? "INF MessageNumberLimit=2"
grep -q 'AddService=RustyTreeLXPnP' RustyTreeLX.inf
ok $? "INF service install"
grep -rq '0\.0\.0\.0' . --exclude=test.sh
[ $? != 0 ]; ok $? "no 0.0.0.0 anywhere"
cmp -s lxdrv.h ../../lx-direct/guest-stub/driver/lxdrv.h
ok $? "lxdrv.h copy in sync with legacy driver"
cmp -s lxring.h ../../lx-direct/guest-stub/driver/lxring.h
ok $? "lxring.h copy in sync with legacy driver"

rm -f "$SYS" /tmp/rtpnp-build-$$.log
echo "PNP TESTS: PASS=$PASS FAIL=$FAIL"
[ $FAIL = 0 ]
