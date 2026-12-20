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
# No ADDLOCAL: ADDLOCAL=ClassicStartMenu installed nothing on 4.4.198
# (install_exit=0 INSTALL Return 1, marker absent, run 50553681503).
WINEDEBUG=err+all timeout 300 "$WINE" "$INSTALLER" /qn \
  /l*v 'C:\openshell-install.log' >"$OUT/install.log" 2>&1
say "install_exit=$?"
"${WINE%/*}/../server/wineserver" -k 2>/dev/null || true
sleep 2
cp "$WINEPREFIX/drive_c/openshell-install.log" "$OUT/openshell-install.log" 2>/dev/null || true
grep -E "Return value [0-9]|ADDLOCAL|Feature:.*(StartMenu|Classic)" "$OUT/openshell-install.log" 2>/dev/null | tail -20 | tee -a "$OUT/counters.txt" || true
find "$WINEPREFIX/drive_c" \( -iname 'StartMenu.exe' -o -iname '*Open-Shell*' -o -iname 'ClassicExplorer*' \) 2>/dev/null | tee "$OUT/installed-files.txt"
STARTMENU=$(find "$WINEPREFIX/drive_c" -iname 'StartMenu.exe' -print -quit 2>/dev/null)
if [ -n "$STARTMENU" ]; then
  say "marker=yes"
  say "startmenu_path=$STARTMENU"
  ls -la "$(dirname "$STARTMENU")/"
else
  say "marker=no"
fi

# Helper diagnostics: install log showed regsvr32 failed to load
# StartMenuHelper64.dll; record presence/imports/re-register result.
ls -lh "$WINEPREFIX/drive_c/windows/system32/StartMenuHelper64.dll" \
       "$WINEPREFIX/drive_c/windows/syswow64/StartMenuHelper32.dll" >"$OUT/helper-files.txt" 2>&1 || true
cat "$OUT/helper-files.txt"
objdump -p "$WINEPREFIX/drive_c/windows/system32/StartMenuHelper64.dll" 2>/dev/null | grep -E 'DLL Name' >"$OUT/helper-imports.txt" || true
cat "$OUT/helper-imports.txt"
# 64-bit regsvr32 only, explicit system32 path: bare `wine regsvr32`
# can pick the syswow64 32-bit regsvr32, which cannot load the 64-bit
# helper. 32-bit helper registration is bypassed entirely.
WINEDEBUG=err+all,loaddll timeout 60 "$WINE" 'C:\windows\system32\regsvr32.exe' /s 'C:\windows\system32\StartMenuHelper64.dll' >"$OUT/helper-regsvr32.log" 2>&1
say "helper64_regsvr32_exit=$?"
tail -20 "$OUT/helper-regsvr32.log"

shot() {
  ffmpeg -y -f x11grab -video_size 1280x720 -i "$DISPLAY" -frames:v 1 "$OUT/$1" 2>/dev/null
  say "shot_$1=$?"
}

# Open-Shell startup log on, for hook diagnostics.
WINEDEBUG=-all timeout 30 "$WINE" reg add 'HKCU\Software\OpenShell\StartMenu\Settings' /v LogStartup /t REG_DWORD /d 1 /f >"$OUT/reg-logstartup.log" 2>&1
say "reg_logstartup_exit=$?"
# Seed version/settings before launch (helper is optional COM pin
# only; core is StartMenu.exe Progman->Shell_TrayWnd hook).
# WinVersion = 16777216*10+19045 (Win10 19045), HKLM OpenShell key.
for kv in \
  "HKLM\\Software\\OpenShell\\OpenShell|WinVersion|REG_DWORD|167791205" \
  "HKCU\\Software\\OpenShell\\StartMenu\\Settings|MenuStyle|REG_DWORD|1" \
  "HKCU\\Software\\OpenShell\\StartMenu\\Settings|EnableStartButton|REG_DWORD|0" \
  "HKCU\\Software\\OpenShell\\StartMenu\\Settings|CustomTaskbar|REG_DWORD|0" \
  "HKCU\\Software\\OpenShell\\StartMenu\\Settings|GlassOverride|REG_DWORD|0" \
  "HKCU\\Software\\OpenShell\\StartMenu\\Settings|SkinW7|REG_SZ|Windows XP Luna" \
  "HKCU\\Software\\OpenShell\\StartMenu\\Settings|SkinVariationC1|REG_SZ|Olive green" \
  "HKCU\\Software\\OpenShell\\StartMenu\\Settings|SkinVariationC2|REG_SZ|Olive green" \
  "HKCU\\Software\\OpenShell\\StartMenu\\Settings|SkinVariationW7|REG_SZ|Olive green" \
  "HKCU\\Software\\OpenShell\\StartMenu\\Settings|SkinC1|REG_SZ|Windows XP Luna" \
  "HKCU\\Software\\OpenShell\\StartMenu\\Settings|SkinC2|REG_SZ|Windows XP Luna" \
  "HKCU\\Software\\OpenShell\\StartMenu\\Settings|AlignToWorkArea|REG_DWORD|1" ; do
  IFS='|' read -r k v t d <<<"$kv"
  WINEDEBUG=-all timeout 30 "$WINE" reg add "$k" /v "$v" /t "$t" /d "$d" /f >>"$OUT/reg-seed.log" 2>&1
  say "reg_seed_${v}_exit=$?"
done
# WPF RetroBar: GDI renderer; Folder open DDE topic/command for
# existing prefixes (fresh prefix gets it from wine.inf).
WINEDEBUG=-all timeout 30 "$WINE" reg add 'HKCU\Software\Wine\Direct3D' /v renderer /t REG_SZ /d gdi /f >>"$OUT/reg-seed.log" 2>&1
say "reg_seed_gdi_exit=$?"
for kv in \
  "HKCR\\Folder\\shell\\open\\command||REG_SZ|\"C:\\windows\\explorer.exe\" \"%1\"" \
  "HKCR\\Folder\\shell\\open\\ddeexec\\topic||REG_SZ|Shell" \
  "HKCR\\Directory\\shell\\open\\command||REG_SZ|\"C:\\windows\\explorer.exe\" \"%1\"" \
  "HKCR\\Directory\\shell\\open\\ddeexec\\topic||REG_SZ|Shell" ; do
  IFS='|' read -r k v t d <<<"$kv"
  WINEDEBUG=-all timeout 30 "$WINE" reg add "$k" /ve /t "$t" /d "$d" /f >>"$OUT/reg-seed.log" 2>&1
  say "reg_seed_folder_exit=$?"
done
# Opaque skin, no user image/name (avoid GetUserNameEx path in menu)
for v in SkinOptionsC1 SkinOptionsC2; do
  WINEDEBUG=-all timeout 30 "$WINE" reg add 'HKCU\Software\OpenShell\StartMenu\Settings' /v $v /t REG_MULTI_SZ /d 'NO_ICONS=1\0USER_IMAGE=1\0USER_NAME=1\0CENTER_NAME=0\0SMALL_ICONS=0\0LARGE_FONT=0' /f >>"$OUT/reg-seed.log" 2>&1
  say "reg_seed_${v}_exit=$?"
done
WINEDEBUG=-all timeout 30 "$WINE" reg add 'HKCU\Software\OpenShell\StartMenu\Settings' /v SkinOptionsW7 /t REG_MULTI_SZ /d 'OPAQUE=1\0DISABLE_MASK=1\0USER_IMAGE=1\0USER_NAME=1\0CENTER_NAME=0' /f >>"$OUT/reg-seed.log" 2>&1
say "reg_seed_SkinOptionsW7_exit=$?" 
# Seed Programs shortcuts so menu Programs is not empty-folder noise
mkdir -p "$WINEPREFIX/drive_c/users/Public/Start Menu/Programs" \
         "$WINEPREFIX/drive_c/ProgramData/Microsoft/Windows/Start Menu/Programs" 2>/dev/null || true
find "$WINEPREFIX/drive_c" -iname '*.lnk' 2>/dev/null | head -5 | tee "$OUT/lnk-seed.txt"

# Unified shell: explorer desktop=shell (Start/taskbar/Progman) + cmd.
# StartMenu.exe MUST run inside the shell desktop: launched from the
# default desktop it cannot FindWindow("Progman"/"Shell_TrayWnd")
# across desktops and silently never hooks (root cause of no menu
# paint). Launch it from the shell desktop's own cmd via a batch.

# RetroBar XP taskbar (WPF): wine-mono first, then .NET 9 Desktop
# Runtime (Wine bug 59041 breaks .NET 10 WPF casting). Clear the
# mscoree override for both installs.
if [ -n "${MONO_INSTALLER:-}" ] && [ -f "$MONO_INSTALLER" ]; then
  WINEDLLOVERRIDES= WINEDEBUG=err+all timeout 300 "$WINE" msiexec /i "$MONO_INSTALLER" /qn >"$OUT/mono-install.log" 2>&1
  say "mono_install_exit=$?"
  tail -5 "$OUT/mono-install.log"
  "${WINE%/*}/../server/wineserver" -k 2>/dev/null || true; sleep 2
fi
if [ -n "${DOTNET_INSTALLER:-}" ] && [ -f "$DOTNET_INSTALLER" ]; then
  WINEDLLOVERRIDES= WINEDEBUG=err+all timeout 300 "$WINE" "$DOTNET_INSTALLER" /install /quiet /norestart >"$OUT/dotnet-install.log" 2>&1
  say "dotnet_install_exit=$?"
  tail -5 "$OUT/dotnet-install.log"
  "${WINE%/*}/../server/wineserver" -k 2>/dev/null || true; sleep 2
fi
RETROBAR_WIN=""
if [ -n "${RETROBAR_DIR:-}" ] && [ -d "$RETROBAR_DIR" ]; then
  mkdir -p "$WINEPREFIX/drive_c/RetroBar"
  cp -r "$RETROBAR_DIR"/. "$WINEPREFIX/drive_c/RetroBar/" 2>/dev/null || true
  find "$WINEPREFIX/drive_c/RetroBar" -iname 'RetroBar.exe' | tee "$OUT/retrobar-files.txt"
  for u in "$WINEPREFIX"/drive_c/users/*/; do
    mkdir -p "${u}AppData/Local/RetroBar"
    printf '{"Theme":"Windows XP Olive Green"}' > "${u}AppData/Local/RetroBar/settings.json"
  done
  RETROBAR_WIN='C:\RetroBar\RetroBar.exe'
  say "retrobar_seeded=yes"
  WINEDEBUG=-all timeout 30 "$WINE" reg add 'HKCU\Software\Microsoft\Avalon.Graphics' /v DisableHWAcceleration /t REG_DWORD /d 1 /f >>"$OUT/reg-seed.log" 2>&1
  WINEDEBUG=-all timeout 30 "$WINE" reg add 'HKCU\Control Panel\Desktop' /v LogPixels /t REG_DWORD /d 96 /f >>"$OUT/reg-seed.log" 2>&1
  say "reg_seed_wpf_sw_exit=$?"
  # Direct diagnostic run first: capture crash/exit reason + paint
  # outside the shell desktop timing.
  WINEDLLOVERRIDES= DOTNET_ROLL_FORWARD=LatestMajor WINEDEBUG=err+all timeout 30 "$WINE" "$RETROBAR_WIN" >"$OUT/retrobar-direct.log" 2>&1 &
  sleep 15
  shot retrobar-direct.png
  say "retrobar_direct_log_tail:"
  tail -20 "$OUT/retrobar-direct.log" | tee -a "$OUT/counters.txt"
  "${WINE%/*}/../server/wineserver" -k 2>/dev/null || true; sleep 2
fi

WIN_STARTMENU='C:\Program Files\Open-Shell\StartMenu.exe'
RETRO_CMD='rem no RetroBar'
[ -n "$RETROBAR_WIN" ] && RETRO_CMD="set DOTNET_ROLL_FORWARD=LatestMajor && start \"\" \"$RETROBAR_WIN\""
printf '@echo off\r\nstart "" "%s"\r\nping -n 11 127.0.0.1 >nul\r\n"%s" -open\r\nping -n 27 127.0.0.1 >nul\r\n"%s" -exit\r\nping -n 5 127.0.0.1 >nul\r\n%s\r\nping -n 11 127.0.0.1 >nul\r\nstart "" "%s" -nohook -open\r\ncmd.exe\r\n' \
  "$WIN_STARTMENU" "$WIN_STARTMENU" "$WIN_STARTMENU" "$RETRO_CMD" "$WIN_STARTMENU" > "$WINEPREFIX/drive_c/openshell-shell.bat"
cat "$WINEPREFIX/drive_c/openshell-shell.bat"
WINEDEBUG=err+all timeout 600 "$WINE" explorer /desktop=shell,1280x720 cmd.exe /c C:\\openshell-shell.bat >"$OUT/shell-run.log" 2>&1 &
sleep 8
shot shell-before-openshell.png
sleep 12
shot openshell-hooked.png
sleep 6
shot openshell-startmenu.png
# First run paints Settings dialog; OK dismisses it (real input),
# then Start click should paint the classic menu, not Wine menu.
xdotool mousemove 825 605 click 1 2>/dev/null; sleep 4
shot openshell-settings-ok.png
xdotool mousemove 30 705 click 1 2>/dev/null; sleep 4
shot openshell-startclick.png
xdotool mousemove 60 618 2>/dev/null; sleep 4
shot openshell-programs.png
xdotool key Escape 2>/dev/null; sleep 1
# HOOK_NONE separate-exe phase: bat exits hooked instance, then
# StartMenu.exe -nohook -open (ToggleStartMenu, no injection).
sleep 34
sleep 12
shot openshell-nohook-toggle.png
shot openshell-xp-luna-olive.png
shot openshell-xp-luna-retrobar.png
# Button-by-button: click each classic-menu entry, screenshot result,
# then reopen menu by typing StartMenu -nohook -open in shell cmd.
reopen_menu() {
  # close destination explorer/dialog window (X at ~625,15), then
  # focus cmd via its taskbar button so typing lands in cmd
  xdotool mousemove 625 15 click 1 2>/dev/null; sleep 1
  xdotool mousemove 110 710 click 1 2>/dev/null; sleep 1
  xdotool mousemove 300 200 click 1 2>/dev/null; sleep 1
  xdotool type --delay 10 '"C:\Program Files\Open-Shell\StartMenu.exe" -nohook -open' 2>/dev/null
  xdotool key Return 2>/dev/null; sleep 5
  shot "openshell-menu-reopen-$1.png"
}
click_button() { # name x y
  say "button_$1_click=$2,$3"
  xdotool mousemove "$2" "$3" 2>/dev/null; sleep 4
  shot "openshell-button-$1-hover.png"
  xdotool click 1 2>/dev/null; sleep 6
  shot "openshell-button-$1.png"
  WINEDEBUG=-all timeout 20 "$WINE" tasklist >"$OUT/tasklist-$1.txt" 2>&1 || true
  grep -i -E "explorer|control|notepad|cmd|startmenu|rundll|hh.exe|winhlp" "$OUT/tasklist-$1.txt" | tee -a "$OUT/counters.txt" || true
  xdotool key Escape 2>/dev/null; sleep 1
  reopen_menu "$1"
}
# XP Luna classic menu coordinates (run 50565402602 frame):
# Documents 338 Pictures 370 MyComputer 402 Recent 432 Settings 472
# ControlPanel 502 Help 627 Run 657 ShutDown 690. No Music item in
# classic style; Music destination via Run dialog shell:My Music.
mkdir -p "$WINEPREFIX/drive_c/users/Public/Documents" "$WINEPREFIX/drive_c/users/Public/Pictures"
click_button documents 260 338
click_button pictures 260 370
click_button computer 260 402
click_button recent 260 432
click_button settings 260 472
click_button controlpanel 260 502
click_button help 260 627
click_button run 260 657
# Music folder through the Run dialog just opened by reopen cycle:
xdotool mousemove 260 657 2>/dev/null; sleep 2; xdotool click 1 2>/dev/null; sleep 4
xdotool type --delay 10 'shell:My Music' 2>/dev/null; xdotool key Return 2>/dev/null; sleep 6
shot openshell-button-music.png
say "button_music_via_run=shell:My Music"
reopen_menu music
# Control Panel submenu item (Add/Remove Programs) from hover submenu
xdotool mousemove 260 502 2>/dev/null; sleep 3
shot openshell-controlpanel-submenu.png
xdotool mousemove 450 470 click 1 2>/dev/null; sleep 6
shot openshell-controlpanel-addremove.png
# Shutdown/Sleep last: Wine InitiateShutdown ends the Wine session
# only (host untouched), SetSuspendState is a stub. Capture the
# Shut down submenu, click Sleep-area item, reopen, click Shut down.
reopen_menu shutdown
xdotool mousemove 308 695 2>/dev/null; sleep 3
shot openshell-shutdown-submenu.png
xdotool mousemove 440 622 2>/dev/null; sleep 2
shot openshell-shutdown-hover.png
xdotool click 1 2>/dev/null; sleep 6
shot openshell-sleep-click.png
say "sleep_click_done=yes"
reopen_menu shutdown2
click_button shutdown 260 690
find "$WINEPREFIX/drive_c/users" -iname 'StartupLog.txt' -exec cp {} "$OUT/openshell-startuplog.txt" \; 2>/dev/null || true
cat "$OUT/openshell-startuplog.txt" 2>/dev/null | tail -30
WINEDEBUG=-all timeout 30 "$WINE" tasklist >"$OUT/tasklist.txt" 2>&1 || true
grep -i -E "startmenu|explorer|cmd" "$OUT/tasklist.txt" | tee -a "$OUT/counters.txt" || true
tail -20 "$OUT/shell-run.log" "$OUT/helper-regsvr32.log" 2>/dev/null
"${WINE%/*}/../server/wineserver" -k 2>/dev/null || true
sleep 2
[ -n "$XVFB" ] && kill "$XVFB" 2>/dev/null || true
ls -lh "$OUT"/*.png 2>/dev/null
cat "$OUT/counters.txt"
