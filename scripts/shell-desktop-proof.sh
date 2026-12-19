#!/bin/bash
# Wine shell desktop proof: translator-on-Wine 12.0-rc2, Neko local, not heart-backed.
# Magic desktop name "shell" enables explorer shell (Start/taskbar/systray) in
# programs/explorer/desktop.c get_default_enable_shell(). No VM runtime.
set -u
WINE=${WINE:-$HOME/workspace/wine12-work/build-x/loader/wine}
export WINEPREFIX=${WINEPREFIX:-$HOME/workspace/wine12-work/prefix-shell}
export DISPLAY=${DISPLAY:-:98} WINEDEBUG=-all WINEDLLOVERRIDES="mscoree,mshtml="
OUT=${OUT:-/tmp}
Xvfb ${DISPLAY} -screen 0 1280x720x24 >$OUT/xvfb-shell.log 2>&1 & XVFB=$!
sleep 1
timeout 90 $WINE wineboot --init >$OUT/shell-wineboot.log 2>&1; echo wineboot=$?
timeout 70 $WINE explorer /desktop=shell,1280x720 cmd.exe >$OUT/shell-run.log 2>&1 &
sleep 14
ffmpeg -y -f x11grab -video_size 1280x720 -i $DISPLAY -frames:v 1 $OUT/shell-desktop.png 2>/dev/null; echo shot_desktop=$?
xdotool mousemove 30 705 click 1; sleep 3
ffmpeg -y -f x11grab -video_size 1280x720 -i $DISPLAY -frames:v 1 $OUT/shell-startmenu.png 2>/dev/null; echo shot_startmenu=$?
xdotool key Escape; sleep 1
timeout 60 $WINE ${OM_PROBE:-$HOME/workspace/wine12-work/om_probe.exe} >$OUT/shell-omprobe.log 2>&1; echo om_probe_exit=$?
grep -E "combined cycle|combined cycles|om_probe fails" $OUT/shell-omprobe.log
$WINE wineserver -k 2>/dev/null; sleep 2; kill $XVFB 2>/dev/null
ls -lh $OUT/shell-desktop.png $OUT/shell-startmenu.png
