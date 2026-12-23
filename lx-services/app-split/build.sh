#!/bin/sh
# Build + run the application splitter membrane proof: guest_answerer
# (separate process, membrane stand-in for the VM Windows kernel -
# not a VM) on TCP loopback, test_appsplit host process splitting
# Nt-shaped calls local vs guest over the channel.
set -eu
cd "$(dirname "$0")"
PORT="${RT_APPSPLIT_PORT:-27361}"
TMP="${TMPDIR:-/tmp}"
GUEST="$TMP/rt_appsplit_guest_answerer"
TEST="$TMP/rt_appsplit_test"
LOG="$TMP/rt_appsplit_guest.log"
cc -O2 -Wall -Wextra -Werror -o "$GUEST" guest_answerer.c
cc -O2 -Wall -Wextra -Werror -o "$TEST" \
    rt_appsplit.c ../windroid-seam/rt_wdtrap.c test_appsplit.c
"$GUEST" "$PORT" >"$LOG" 2>&1 &
GUEST_PID=$!
trap 'kill "$GUEST_PID" 2>/dev/null || true' EXIT
i=0
while ! grep -q READY "$LOG" 2>/dev/null; do
    i=$((i + 1))
    if [ "$i" -gt 50 ]; then echo "guest_answerer never ready"; cat "$LOG"; exit 1; fi
    sleep 0.1
done
set +e
RT_APPSPLIT_PORT="$PORT" "$TEST"
RC=$?
set -e
sleep 0.2
echo "--- guest_answerer log ---"
cat "$LOG"
exit "$RC"
