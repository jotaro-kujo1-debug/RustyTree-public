#!/bin/bash
# Open-Shell (Classic Shell successor) install+run proof on
# translator-on-Wine 12.0-rc2 shell prefix. Neko local label, not
# heart-backed, no VM runtime. Ultimate shape: open Windows programs
# in a unified shell without VM on Linux; pod/headless VM fallback
# only if translator imperfect. This tests whether the classic
# Start-menu shell app installs and paints on the Wine shell.
#
# Env: WINE (required), INSTALLER (required, OpenShellSetup exe),
# WINEPREFIX, DISPLAY, OUT, WOW64_BUILD (populate syswow64/system32
# builtins, packaging step for 32-bit MSI custom-action server),
# FRESH=1 rm prefix first.
set -u
WINE=${WINE:?set WINE}
INSTALLER=${INSTALLER:?set INSTALLER}
export WINEPREFIX=${WINEPREFIX:-/tmp/prefix-openshell}
export DISPLAY=${DISPLAY:-:97}
export WINEDLLOVERRIDES="mscoree,mshtml="
OUT=${OUT:-/tmp/openshell-out}
mkdir -p "$OUT"
: > "$OUT/counters.txt"
say() { echo "$*" | tee -a "$OUT/counters.txt"; }

if [ "${START_XVFB:-1}" = 1 ]; then
  Xvfb "$DISPLAY" -screen 0 1280x720x24 >"$OUT/xvfb.log" 2>&1 &
  XVFB=$!
  sleep 2
else
  XVFB=""
fi
[ "${FRESH:-0}" = 1 ] && rm -rf "$WINEPREFIX"

WINEDEBUG=-all timeout 180 "$WINE" wineboot --init >"$OUT/wineboot.log" 2>&1
say "wineboot_exit=$?"
"${WINE%/*}/../server/wineserver" -k 2>/dev/null || true
sleep 2

if [ -n "${WOW64_BUILD:-}" ]; then
  mkdir -p "$WINEPREFIX/drive_c/windows/syswow64" "$WINEPREFIX/drive_c/windows/system32"
  cp "$WOW64_BUILD"/dlls/*/i386-windows/*.dll "$WINEPREFIX/drive_c/windows/syswow64/" 2>/dev/null || true
  cp "$WOW64_BUILD"/programs/*/i386-windows/*.exe "$WINEPREFIX/drive_c/windows/syswow64/" 2>/dev/null || true
  cp "$WOW64_BUILD"/dlls/*/x86_64-windows/*.dll "$WINEPREFIX/drive_c/windows/system32/" 2>/dev/null || true
  cp "$WOW64_BUILD"/programs/*/x86_64-windows/*.exe "$WINEPREFIX/drive_c/windows/system32/" 2>/dev/null || true
  say "wow64_populated=yes"
fi

# Silent install, Start menu component only. Setup stub is 32-bit and
# extracts the 64-bit MSI; container seccomp SIGSYS-kills it locally
# (exit 159), Actions allows 32-bit.
WINEDEBUG=err+all timeout 300 "$WINE" "$INSTALLER" /qn ADDLOCAL=ClassicStartMenu \
  /l*v 'C:\openshell-install.log' >"$OUT/install.log" 2>&1
say "install_exit=$?"
"${WINE%/*}/../server/wineserver" -k 2>/dev/null || true
sleep 2
grep -E "Return value [0-9]" "$WINEPREFIX/drive_c/openshell-install.log" 2>/dev/null | tail -3 | tee -a "$OUT/counters.txt" || true
ls -la "$WINEPREFIX/drive_c/Program Files/Open-Shell/" >"$OUT/installed-files.txt" 2>&1 || true
cat "$OUT/installed-files.txt"
if [ -f "$WINEPREFIX/drive_c/Program Files/Open-Shell/StartMenu.exe" ]; then
  say "marker=yes"
else
  say "marker=no"
  find "$WINEPREFIX/drive_c" -iname '*shell*' -o -iname 'StartMenu*' 2>/dev/null | head -20
fi

shot() {
  ffmpeg -y -f x11grab -video_size 1280x720 -i "$DISPLAY" -frames:v 1 "$OUT/$1" 2>/dev/null
  say "shot_$1=$?"
}

# Unified shell: explorer desktop=shell (Start/taskbar) + cmd, then
# Open-Shell StartMenu hooks the Start button; -open paints its menu.
WINEDEBUG=err+all timeout 120 "$WINE" explorer /desktop=shell,1280x720 cmd.exe >"$OUT/shell-run.log" 2>&1 &
sleep 14
shot shell-before-openshell.png
WINEDEBUG=err+all timeout 100 "$WINE" 'C:\Program Files\Open-Shell\StartMenu.exe' >"$OUT/startmenu-run.log" 2>&1 &
sleep 10
shot openshell-hooked.png
WINEDEBUG=err+all timeout 30 "$WINE" 'C:\Program Files\Open-Shell\StartMenu.exe' -open >"$OUT/startmenu-open.log" 2>&1
say "startmenu_open_exit=$?"
sleep 4
shot openshell-startmenu.png
xdotool mousemove 30 705 click 1 2>/dev/null; sleep 4
shot openshell-startclick.png
WINEDEBUG=-all timeout 30 "$WINE" tasklist >"$OUT/tasklist.txt" 2>&1 || true
grep -i -E "startmenu|explorer|cmd" "$OUT/tasklist.txt" | tee -a "$OUT/counters.txt" || true
tail -20 "$OUT/startmenu-run.log" "$OUT/shell-run.log" 2>/dev/null
"${WINE%/*}/../server/wineserver" -k 2>/dev/null || true
sleep 2
[ -n "$XVFB" ] && kill "$XVFB" 2>/dev/null || true
ls -lh "$OUT"/*.png 2>/dev/null
cat "$OUT/counters.txt"
