#!/usr/bin/env bash
# One command, then buttons. Starts the GUI if needed, opens it in Brave.
set -uo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PORT="${RT_POD_GUI_PORT:-18765}"
URL="http://127.0.0.1:$PORT/"
if ! curl -sf -o /dev/null "$URL"; then
  nohup python3 "$HERE/server.py" >"$HERE/gui.log" 2>&1 &
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    curl -sf -o /dev/null "$URL" && break
    sleep 0.5
  done
fi
if command -v brave >/dev/null 2>&1; then brave "$URL" >/dev/null 2>&1 &
elif command -v brave-browser >/dev/null 2>&1; then brave-browser "$URL" >/dev/null 2>&1 &
else xdg-open "$URL" >/dev/null 2>&1 & fi
echo "RustyTree Pod GUI: $URL"
