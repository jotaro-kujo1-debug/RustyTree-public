#!/bin/bash
# LiberNT app sweep: run LiberNT GUI apps through NekoNT ntlayer
# (SUD) + LiberNT win32k on headless sway, screenshot each.
# Membrane arm: LiberNT is ReactOS-derived, not genuine Windows,
# not heart-backed. Credits: NekoNT GPL-3.0, LiberNT GPL-3.0 /
# ReactOS-inherited headers, Open-Shell. No Microsoft binaries:
# LiberNT image fetched at run time by libernt-win32k-startmenu.sh
# into scratch, never committed.
# Usage: LIBERNT_WORK=<scratch> scripts/libernt-app-sweep.sh [app...]
# Scratch layout: either <work>/nekont/{ntlayer,sysroot} (script
# layout) or <work>/{ntlayer,sysroot} (container scratch).
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
WORK=${LIBERNT_WORK:-"$ROOT/.libernt-work"}
if [ -x "$WORK/nekont/ntlayer" ]; then NK="$WORK/nekont"; else NK="$WORK"; fi
[ -x "$NK/ntlayer" ] || { echo "no ntlayer in $NK; run scripts/libernt-win32k-startmenu.sh first"; exit 1; }
OUT=${SWEEP_OUT:-"$WORK/sweep"}; mkdir -p "$OUT"
cd "$NK"

export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/tmp/xdg-rt}
mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
if [ ! -S "$XDG_RUNTIME_DIR/wayland-1" ]; then
  WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 \
    sway --unsupported-gpu >/tmp/sway-rt.log 2>&1 &
  sleep 3
fi
export WAYLAND_DISPLAY=wayland-1

# name|windows-path  (inventory verified 2026-12-20 in LiberNT
# sysroot: no resmon.exe/perfmon.exe/snippingtool.exe/narrator.exe)
APPS=(
  'taskmgr|C:\Windows\System32\taskmgr.exe'
  'taskmgr11|C:\Windows\System32\taskmgr11.exe'
  'calc|C:\Windows\System32\calc.exe'
  'charmap|C:\Windows\System32\charmap.exe'
  'control|C:\Windows\System32\control.exe'
  'mspaint|C:\Windows\System32\mspaint.exe'
  'wordpad|C:\Windows\System32\wordpad.exe'
  'write|C:\Windows\System32\write.exe'
  'mmc|C:\Windows\System32\mmc.exe'
  'services|C:\Windows\System32\services.exe'
  'eventvwr|C:\Windows\System32\eventvwr.exe'
  'devmgmt|C:\Windows\System32\devmgmt.exe'
  'dxdiag|C:\Windows\System32\dxdiag.exe'
  'msinfo32|C:\Windows\System32\msinfo32.exe'
  'magnify|C:\Windows\System32\magnify.exe'
  'osk|C:\Windows\System32\osk.exe'
  'regedit|C:\Windows\regedit.exe'
  'cmd|C:\Windows\System32\cmd.exe'
  'notepad|C:\Windows\System32\notepad.exe'
  'explorer|C:\Windows\explorer.exe'
  'startmenu|C:\Program Files\Open-Shell\StartMenu.exe'
)
want=" $* "
: >> "$OUT/results.txt"
for entry in "${APPS[@]}"; do
  name=${entry%%|*}; path=${entry#*|}
  [ "$want" = "  " ] || case "$want" in *" $name "*) ;; *) continue;; esac
  args=(); [ "$name" = startmenu ] && args=(-nohook -open)
  (NT_WIN32K=1 NT_W32K_SESSION=1 NT_PRESENT=1 timeout 16 \
     ./ntlayer "$PWD/sysroot" "$path" "${args[@]}" \
     >"$OUT/$name.log" 2>&1 &)
  sleep 8
  grim "$OUT/$name.png" 2>/dev/null
  # distinct-color count in center crop: painted window >> wallpaper-only
  colors=$(ffmpeg -v error -i "$OUT/$name.png" -vf 'crop=1200:600:360:240,scale=300:150' \
    -f rawvideo -pix_fmt rgb24 - 2>/dev/null | python3 -c '
import sys
d=sys.stdin.buffer.read()
print(len({d[i:i+3] for i in range(0,len(d)-2,3)}))')
  alive=$(pgrep -fc "ntlayer $PWD/sysroot" || true)
  err=$(grep -m1 -E 'fatal|Failed to snap|Assertion|assert' "$OUT/$name.log" || true)
  echo "$name colors=$colors alive=$alive err=${err:-none}" | tee -a "$OUT/results.txt"
  pkill -f "ntlayer $PWD/sysroot" 2>/dev/null; sleep 2
done
echo "sweep shots in $OUT (membrane, not heart-backed)"
