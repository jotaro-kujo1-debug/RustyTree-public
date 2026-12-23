#!/bin/sh
set -eu
PIN=0a4a683962af577b19c70c6f1362bf7b6895d1af
D="${TWIN_DIR:-/tmp/twin-donor}"
if [ ! -f "$D/intp32/dis8086.c" ]; then
  rm -rf "$D"; git clone -q https://github.com/nepx/twin.git "$D"
  git -C "$D" checkout -q "$PIN"
fi
echo "twin_head=$(git -C "$D" rev-parse HEAD)"
cc -O2 -Wall -o /tmp/wabi-twin-harness harness.c "$D/intp32/dis8086.c"
exec /tmp/wabi-twin-harness
