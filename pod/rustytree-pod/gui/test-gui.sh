#!/usr/bin/env bash
# GUI proof on dummy storage: status JSON, guard refusal over HTTP, page render.
set -uo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TMP="$(mktemp -d)"
PORT=18766
export RT_POD_STORAGE="$TMP/storage" RT_POD_GUI_PORT=$PORT RT_POD_MIN_INSTALLED_BYTES=1024
mkdir -p "$RT_POD_STORAGE/backups/20261221-000000"
head -c 4096 /dev/zero > "$RT_POD_STORAGE/data.img"
touch "$RT_POD_STORAGE/windows.boot"
python3 "$HERE/server.py" >"$TMP/server.log" 2>&1 &
SRV=$!
trap 'kill $SRV 2>/dev/null; rm -rf "$TMP"' EXIT
for _ in 1 2 3 4 5 6 7 8 9 10; do
  curl -sf -o /dev/null "http://127.0.0.1:$PORT/" && break; sleep 0.5
done
fail=0
check() { if eval "$2"; then echo "PASS $1"; else echo "FAIL $1"; fail=1; fi; }

PAGE=$(curl -s "http://127.0.0.1:$PORT/")
check "page black background" 'grep -q "background:#000" <<<"$PAGE"'
check "page big buttons" 'grep -q "Fresh install" <<<"$PAGE"'
STATUS=$(curl -s "http://127.0.0.1:$PORT/api/status")
echo "$STATUS"
check "status installed disk" 'grep -q "\"disk_state\": \"installed\"" <<<"$STATUS"'
check "status marker present" 'grep -q "\"marker\": \"present\"" <<<"$STATUS"'
check "status last backup" 'grep -q "20261221-000000" <<<"$STATUS"'
check "status screen port 8007" 'grep -q "127.0.0.1:8007" <<<"$STATUS"'
BEFORE=$(sha256sum "$RT_POD_STORAGE/data.img" | cut -d" " -f1)
REFUSE=$(curl -s -X POST -H 'Content-Type: application/json' \
  -d '{"action":"fresh","confirm":"nope"}' "http://127.0.0.1:$PORT/api/action")
echo "$REFUSE"
check "fresh refused without FRESH" 'grep -q "REFUSED: fresh install needs FRESH" <<<"$REFUSE"'
AFTER=$(sha256sum "$RT_POD_STORAGE/data.img" | cut -d" " -f1)
check "disk untouched after refusal" '[ "$BEFORE" = "$AFTER" ]'
CHECK=$(curl -s -X POST -H 'Content-Type: application/json' \
  -d '{"action":"check"}' "http://127.0.0.1:$PORT/api/action")
check "check button runs pod.sh" 'grep -q "disk state: installed" <<<"$CHECK"'
echo "GUI TESTS: $([ $fail = 0 ] && echo ALL PASS || echo FAIL)"
exit $fail
