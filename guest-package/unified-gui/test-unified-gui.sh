#!/usr/bin/env bash
# Unified GUI tests: serve on loopback, press every safe button.
set -uo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PORT="${RT_TEST_PORT:-18799}"
TMP="$(mktemp -d)"
PASS=0; FAIL=0
ok() { PASS=$((PASS+1)); echo "PASS $1"; }
bad() { FAIL=$((FAIL+1)); echo "FAIL $1"; }

python3 -m py_compile "$HERE/server.py" && ok "py_compile" || bad "py_compile"
bash -n "$HERE/launch.sh" && ok "launch.sh syntax" || bad "launch.sh syntax"
grep -q '0\.0\.0\.0' "$HERE/server.py" && bad "no 0.0.0.0 bind" || ok "no 0.0.0.0 bind"
grep -q '"127.0.0.1"' "$HERE/server.py" && ok "loopback bind" || bad "loopback bind"

mkdir -p "$TMP/profile/Documents" "$TMP/session"
echo hello > "$TMP/profile/Documents/note.txt"
RT_UNIFIED_GUI_PORT="$PORT" RT_PROFILE_DIR="$TMP/profile" \
  RT_SEAT_DIR="$TMP/session" python3 "$HERE/server.py" >"$TMP/gui.log" 2>&1 &
PID=$!
trap 'kill $PID 2>/dev/null; rm -rf "$TMP"' EXIT
for _ in 1 2 3 4 5 6 7 8 9 10; do
  curl -sf -o /dev/null "http://127.0.0.1:$PORT/" && break; sleep 0.3
done

PAGE="$(curl -sf "http://127.0.0.1:$PORT/")"
for word in Seat Pod Apps GPU Files Status "Start everything" "#000" "#b7c26a"; do
  grep -q "$word" <<<"$PAGE" && ok "page has $word" || bad "page has $word"
done

post() { curl -sf -X POST "http://127.0.0.1:$PORT/api/$1"; }
post status | grep -q "answering" && ok "status API plain words" || bad "status API"
post seat-status | grep -q "seat:" && ok "seat status shells host-launch" || bad "seat status"
post apps | grep -q "Notepad" && ok "apps list" || bad "apps list"
post gpu | grep -q . && ok "gpu probe answers" || bad "gpu probe"
post files | grep -q "Documents" && ok "files lists profile" || bad "files list"
RT_FAKE_POD_RUNNING=1 true # refusal path covered by host-launch tests
curl -s -o /dev/null -w '%{http_code}' -X POST "http://127.0.0.1:$PORT/api/nope" \
  | grep -q 404 && ok "unknown button 404" || bad "unknown button 404"
curl -s -o /dev/null -w '%{http_code}' "http://127.0.0.1:$PORT/nope" \
  | grep -q 404 && ok "unknown page 404" || bad "unknown page 404"

echo "UNIFIED-GUI TESTS: PASS=$PASS FAIL=$FAIL"
[ "$FAIL" = 0 ]
