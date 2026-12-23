#!/bin/bash
# Headless tests: registry PASS + client compile + plain headless.
set -u
cd "$(dirname "$0")"
PASS=0; FAIL=0
ok(){ if [ "$1" = 0 ]; then PASS=$((PASS+1)); echo "PASS $2"; else FAIL=$((FAIL+1)); echo "FAIL $2"; fi; }

python3 test_window_host.py > /tmp/wh-py.out 2>&1; rc=$?
tail -1 /tmp/wh-py.out
ok $rc "registry python tests"

bash build.sh > /tmp/wh-build.out 2>&1; rc=$?
cat /tmp/wh-build.out
ok $rc "wl_client+wl_probe compile -Wall -Wextra -Werror"

# headless: no display -> exit 2, plain words, no crash
out=$(WAYLAND_DISPLAY= XDG_RUNTIME_DIR=/nonexistent ./build/wl_client --once 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q "no wayland display"; ok $? "wl_client headless exit2 plain"

out=$(WAYLAND_DISPLAY= XDG_RUNTIME_DIR=/nonexistent ./build/wl_probe 2>&1); rc=$?
[ $rc = 2 ]; ok $? "wl_probe headless exit2"

# glue shape present in source: binds + ack + seat listeners
for s in wl_compositor wl_shm xdg_wm_base wl_seat \
         xdg_surface_ack_configure wl_seat_get_pointer \
         wl_seat_get_keyboard wl_surface_frame xdg_wm_base_pong \
         ZXDG_TOPLEVEL_DECORATION_V1_MODE_SERVER_SIDE memfd_create; do
  grep -q "$s" wl_client.c; ok $? "client binds/uses $s"
done
grep -q '0.0.0.0' wl_client.c build.sh; [ $? != 0 ]; ok $? "no 0.0.0.0"
grep -qi 'wine' wl_client.c; [ $? != 0 ]; ok $? "no Wine name in client UI strings"

# real compositor leg when weston exists: headless backend, no seat
if command -v weston >/dev/null; then
  export XDG_RUNTIME_DIR=/tmp/wh-xdg-$$
  mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
  weston --backend=headless-backend.so --socket=wh-test-$$ \
    --idle-time=0 > /tmp/wh-weston-$$.log 2>&1 &
  WPID=$!; sleep 2
  out=$(WAYLAND_DISPLAY=wh-test-$$ timeout 10 ./build/wl_client --once 2>&1); rc=$?
  echo "$out" | grep -E 'bound|configure|frame|once'
  [ $rc = 0 ] && echo "$out" | grep -q "frame 1 committed"; ok $? "weston headless configure+frame"
  kill $WPID 2>/dev/null
else
  echo "SKIP weston leg (not installed)"
fi

echo "WINDOW-HOST TESTS: PASS=$PASS FAIL=$FAIL"
[ $FAIL = 0 ]
