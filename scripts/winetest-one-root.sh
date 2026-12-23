#!/bin/bash
# WineTest extracted *_test.exe inside one-root/LiberNT.
# Gate (Mikal 2026-12-20): ready only if WineTest subset AND
# one-root acceptance both pass fully wired. This script is
# the WineTest leg measuring the creature, not system Wine.
# Glue only: seeds cached test EXEs into drive_c/RustyTree/
# tests (missing-only), runs each unit via ntlayer with
# NT_AVGPU gate selectable, bounded timeout, parses the
# "N tests executed" score line. Membrane, container only.
# Usage: winetest-one-root.sh [dll:unit ...]
#   default: dxgi:dxgi d3d11:d3d11 kernel32:version
# Env: RUSTYTREE_ROOT, WINETEST_CACHE (extracted dir),
#   RT_TEST_TIMEOUT (secs/unit, default 120), NT_AVGPU (0/1)
set -uo pipefail
REPO=$(cd "$(dirname "$0")/.." && pwd)
ROOT=${RUSTYTREE_ROOT:-$HOME/workspace/.rt-one-root-test}
CACHE=${WINETEST_CACHE:-$HOME/workspace/.cache-winetest/extracted}
TIMEOUT=${RT_TEST_TIMEOUT:-120}
mkdir -p "$ROOT/drive_c/RustyTree/tests" "$ROOT/shots/winetest"
units=("$@")
[ ${#units[@]} -eq 0 ] && units=(dxgi:dxgi d3d11:d3d11 kernel32:version)
pass=0; fail=0
for du in "${units[@]}"; do
  dll=${du%%:*}; unit=${du##*:}
  exe="$ROOT/drive_c/RustyTree/tests/${dll}_test.exe"
  [ -f "$exe" ] || cp -n "$CACHE/${dll}_test.exe" "$exe" 2>/dev/null
  if [ ! -f "$exe" ]; then echo "WINETEST $du MISSING-EXE"; fail=$((fail+1)); continue; fi
  log="$ROOT/shots/winetest/${dll}-${unit}.log"
  (cd "$ROOT/bin" && NT_WIN32K=1 NT_W32K_SESSION=1 NT_PRESENT=1 \
     NT_SESSION=1 NT_SCREEN=${NT_SCREEN:-1280x720} NT_WLFULLSCREEN=0 \
     NT_QUIET=1 NT_AVGPU=${NT_AVGPU:-0} WINEPREFIX="$ROOT" \
     timeout "$TIMEOUT" ./ntlayer "$ROOT" \
     "C:\\RustyTree\\tests\\${dll}_test.exe" "$unit" >"$log" 2>&1)
  rc=$?
  score=$(grep -aE '[0-9]+ tests executed' "$log" | tail -1)
  echo "WINETEST $du rc=$rc ${score:-NO-SCORE-LINE} log=$log"
  if [ "$rc" = 0 ] && echo "$score" | grep -q ' 0 failures'; then
    pass=$((pass+1)); else fail=$((fail+1)); fi
done
echo "WINETEST-LEG pass=$pass fail=$fail (membrane)"
[ "$fail" = 0 ]
