#!/bin/bash
# qt-shell gate: start the Qt compositor nested on KWin, run wayland-test
# against it, screenshot pixel proof, stop the compositor.
set -u
SHELL_DIR=/home/mikal/workspace/orakernel/qt-shell
BUILD=$SHELL_DIR/build
LOG=/tmp/qt-shell-run.log
SOCK=/run/user/1000/rustytree-0
export HOME=/home/mikal
export XDG_RUNTIME_DIR=/run/user/1000
export DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus

pkill -f "qt-shell/build/qt-shell" 2>/dev/null; sleep 1
rm -f "$SOCK"

sudo -u mikal env HOME=/home/mikal XDG_RUNTIME_DIR=/run/user/1000 WAYLAND_DISPLAY=wayland-1 DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus QT_QPA_PLATFORM=wayland "$BUILD/qt-shell" > "$LOG" 2>&1 &
COMPOSITOR_PID=$!
echo "compositor sudo pid=$COMPOSITOR_PID"

for i in $(seq 1 30); do
  [ -S "$SOCK" ] && break
  sleep 0.5
done
if [ ! -S "$SOCK" ]; then
  echo "FAIL: qt-shell socket $SOCK never appeared"
  echo "--- compositor log ---"; cat "$LOG"
  pkill -f "qt-shell/build/qt-shell" 2>/dev/null
  exit 1
fi
echo "socket up: $SOCK"

cd /home/mikal/workspace/orakernel
WAYLAND_DISPLAY=rustytree-0 ./target/debug/wayland-test > /tmp/qt-shell-gate.log 2>&1
GATE_EXIT=$?
cat /tmp/qt-shell-gate.log

pkill -f "qt-shell/build/qt-shell" 2>/dev/null
wait $COMPOSITOR_PID 2>/dev/null
echo "qt-shell gate exit=$GATE_EXIT"
exit $GATE_EXIT
