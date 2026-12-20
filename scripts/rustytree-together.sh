#!/bin/bash
# RustyTree SMACK IT TOGETHER: one integrated run path, glue only.
# Builds translator bridge, starts clean bridge (Norns weaver
# dual-run when NK guest frames are present, clean otherwise),
# starts crossing bridge serving NK guest frames when present,
# probes monitor+window answers, launches Wine shell desktop
# with crossing env + a program, screenshots, prints counters.
# No refactoring, no optimizing donor code. Pieces as they are.
#
# Usage: scripts/rustytree-together.sh [guest-frames-dir] [program.exe]
#   guest-frames-dir: dir with crossing-response.bin (+ optional
#     crossing-create-response.bin / crossing-destroy-response.bin)
#     extracted from NK guest (heart-backed Actions run frames).
#     Default: $RT_GUEST_FRAMES or /tmp. Absent = membrane clean.
#   program.exe: Windows program to launch in shell (default cmd.exe)
# Env: RT_WINE, WINEPREFIX, RT_OUT, RT_GEOMETRY (default 1280x800,
#   matches proven NK guest monitor), RT_SKIP_WINE=1
set -uo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
export PATH="$HOME/.cargo/bin:$PATH"
FRAMES_DIR=${1:-${RT_GUEST_FRAMES:-/tmp}}
PROG=${2:-cmd.exe}
GEOM=${RT_GEOMETRY:-1280x800}
OUT=${RT_OUT:-/tmp/rustytree-together}
mkdir -p "$OUT"
LOG="$OUT/together.log"; : > "$LOG"
say() { echo "$*" | tee -a "$LOG"; }
PIDS=()
cleanup() { for p in "${PIDS[@]:-}"; do kill "$p" 2>/dev/null || true; done; }
trap cleanup EXIT

say "== RustyTree together: build translator bridge =="
(cd "$ROOT" && cargo build --bin rt-clean-bridge) >>"$LOG" 2>&1 \
  || { say "FAIL cargo build (see $LOG)"; exit 1; }
CLEAN_BIN="$ROOT/target/debug/rt-clean-bridge"
say "built $CLEAN_BIN"

MON_FRAME="$FRAMES_DIR/crossing-response.bin"
CREATE_FRAME="$FRAMES_DIR/crossing-create-response.bin"
DESTROY_FRAME="$FRAMES_DIR/crossing-destroy-response.bin"
GUEST=0; [ -f "$MON_FRAME" ] && GUEST=1
# Dual-run must compare same geometry: derive from guest frame
# monitor rect unless caller pinned RT_GEOMETRY.
if [ "$GUEST" = 1 ] && [ -z "${RT_GEOMETRY:-}" ]; then
  GEOM=$(python3 - "$MON_FRAME" <<'PY'
import struct, sys
d = open(sys.argv[1], 'rb').read()
left, top, right, bottom = struct.unpack_from('<4q', d, 44)
print(f"{right-left}x{bottom-top}")
PY
)
  say "geometry from guest frame: $GEOM"
fi
if [ "$GUEST" = 1 ]; then
  say "guest frame files: $FRAMES_DIR (provenance = caller; heart-backed only if extracted from NK guest run)"
else
  say "guest frames: absent in $FRAMES_DIR (membrane clean route, not heart-backed)"
fi

# --- crossing bridge: NK guest answers (dirty thread) ---
if [ "$GUEST" = 1 ]; then
  FRAMES=("$MON_FRAME")
  [ -f "$CREATE_FRAME" ] && FRAMES+=("$CREATE_FRAME")
  [ -f "$DESTROY_FRAME" ] && FRAMES+=("$DESTROY_FRAME")
  rm -f "$OUT/crossing.sock" "$OUT/crossing.sock.client"
  python3 "$ROOT/scripts/win32k-crossing-bridge.py" \
    "$OUT/crossing.sock" "${FRAMES[@]}" >"$OUT/crossing-bridge.log" 2>&1 &
  PIDS+=($!); sleep 1
  say "== crossing probe: guest monitor+window =="
  python3 "$ROOT/scripts/win32k-crossing-client.py" "$OUT/crossing.sock" 1 \
    2>&1 | tee -a "$LOG" || say "crossing probe FAILED"
fi

# --- clean bridge: Norns weaver (dual-run vs guest, else clean) ---
rm -f "$OUT/clean.sock" "$OUT/clean.sock.client"
if [ "$GUEST" = 1 ]; then
  RUSTYTREE_WIN32K_ROUTE=dual RUSTYTREE_DISPLAY_MONITORS="${GEOM}+0+0" \
    "$CLEAN_BIN" "$OUT/clean.sock" "$MON_FRAME" >"$OUT/clean-bridge.log" 2>&1 &
else
  RUSTYTREE_WIN32K_ROUTE=clean RUSTYTREE_DISPLAY_MONITORS="${GEOM}+0+0" \
    "$CLEAN_BIN" "$OUT/clean.sock" >"$OUT/clean-bridge.log" 2>&1 &
fi
PIDS+=($!); sleep 1
say "== clean/weaver probe: monitor (route=$([ "$GUEST" = 1 ] && echo dual || echo clean)) =="
python3 "$ROOT/scripts/win32k-crossing-client.py" "$OUT/clean.sock" 1 \
  2>&1 | tee -a "$LOG" || say "clean probe FAILED"
say "weaver counters: $(grep -E 'served=' "$OUT/clean-bridge.log" | tail -1)"

# --- Wine shell + program, crossing env wired in ---
WINE=${RT_WINE:-}
for c in "$WINE" "$HOME/.local/share/rustytree-shell/wine-build/loader/wine" \
         "$HOME/workspace/wine12-work/build-x/loader/wine"; do
  [ -n "$c" ] && [ -x "$c" ] && { WINE=$c; break; }
done
export WINEPREFIX=${WINEPREFIX:-$HOME/workspace/wine12-work/prefix-shell}
if [ "${RT_SKIP_WINE:-0}" = 1 ] || [ -z "${WINE:-}" ] || [ ! -x "$WINE" ]; then
  say "wine shell: SKIPPED (RT_SKIP_WINE or no wine build found)"
else
  say "== wine shell desktop + program: $PROG (wine=$WINE prefix=$WINEPREFIX) =="
  DISP=:99
  Xvfb $DISP -screen 0 "${GEOM}x24" >"$OUT/xvfb.log" 2>&1 &
  PIDS+=($!); sleep 2
  DISPLAY=$DISP WINEDEBUG=-all \
  RUSTYTREE_WIN32K_CROSSING_SOCK="$OUT/clean.sock" \
  RUSTYTREE_WIN32K_CLEAN_MONITORS="${GEOM}+0+0" \
    timeout 45 "$WINE" explorer "/desktop=shell,$GEOM" "$PROG" \
    >"$OUT/wine-shell.log" 2>&1 &
  WINE_PID=$!; PIDS+=($WINE_PID)
  sleep 18
  if kill -0 "$WINE_PID" 2>/dev/null; then
    say "program launch: ALIVE after 18s (pid $WINE_PID)"
  else
    say "program launch: exited early, see $OUT/wine-shell.log"
  fi
  DISPLAY=$DISP import -window root "$OUT/together-shell.png" 2>>"$LOG" \
    && say "screenshot: $OUT/together-shell.png" \
    || say "screenshot FAILED"
  # non-black pixel check, proof standard
  python3 - "$OUT/together-shell.png" >>"$LOG" 2>&1 <<'PY' && say "pixels: non-black frame proven" || say "pixels: BLACK/unknown frame"
import subprocess, sys
out = subprocess.check_output(["convert", sys.argv[1], "-format", "%[fx:mean]", "info:"]).decode()
print(f"frame mean={out}")
sys.exit(0 if float(out) > 0.001 else 1)
PY
  WINEPREFIX="$WINEPREFIX" "$(dirname "$WINE")/../server/wineserver" -k 2>/dev/null || true
fi

say "== together done: guest=$GUEST geom=$GEOM out=$OUT =="
grep -E "MONITOR|WINDOW|DESTROYED|ok=|served=|ALIVE|pixels" "$LOG" || true
