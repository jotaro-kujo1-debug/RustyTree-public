#!/bin/bash
# Container membrane test: host fake backend + seat routing.
# Guest proof requires own pod boot on PC (nt_adapter.exe in guest).
set -u
cd "$(dirname "$0")"
PORT=19527
gcc -O2 -Wall -o /tmp/nt_adapter_host nt_adapter.c -lpthread || exit 1
echo "PASS host build"
if command -v x86_64-w64-mingw32-gcc >/dev/null; then
  x86_64-w64-mingw32-gcc -O2 -Wall -o /tmp/nt_adapter.exe nt_adapter.c -lws2_32 \
    && echo "PASS mingw guest build ($(stat -c%s /tmp/nt_adapter.exe) bytes)" \
    || { echo "FAIL mingw guest build"; exit 1; }
else
  echo "SKIP mingw not available"
fi
/tmp/nt_adapter_host $PORT & PID=$!
sleep 0.3
python3 seat_route.py $PORT; RC=$?
kill $PID 2>/dev/null
exit $RC
