#!/bin/bash
# RustyTree unified shell: fullscreen Wine explorer desktop + Open-Shell
# classic menu (+ optional RetroBar XP taskbar), translator-on-Wine
# 12.0-rc2, Neko local, not heart-backed, no VM runtime.
# Linux/KDE stays underneath untouched; closing shell returns to KDE.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
STATE=${RUSTYTREE_HOME:-"$HOME/.local/share/rustytree-shell"}
WINE_SRC="$STATE/wine-12.0-rc2"; WINE_BUILD="$STATE/wine-build"
export WINEPREFIX=${WINEPREFIX:-"$STATE/prefix"}
export WINEDLLOVERRIDES="mscoree,mshtml="
WINE="$WINE_BUILD/loader/wine"
cmd=${1:-run}
prog=${2:-}

openshell_ok() {
  # Uninstalling inside the shell leaves StartMenu.exe behind but
  # removes the DLL/skins/L10N, so existence of the exe alone
  # painted a bare white menu with raw $Menu.* labels (his PC
  # photo 2026-12-19). Require the whole set.
  local d="$WINEPREFIX/drive_c/Program Files/Open-Shell"
  [ -f "$d/StartMenu.exe" ] && [ -f "$d/StartMenuDLL.dll" ] \
    && [ -f "$d/StartMenuL10N.ini" ] \
    && [ -f "$d/Skins/Windows XP Luna.skin" ]
}
fetch() { # url file sha256(optional)
  [ -f "$2" ] || curl -fL "$1" -o "$2"
  [ -z "${3:-}" ] || echo "$3  $2" | sha256sum -c -
}
install_all() {
  mkdir -p "$STATE/downloads"
  for c in curl tar cargo gcc make flex bison gettext; do
    command -v "$c" >/dev/null || { echo "missing dependency: $c (see README)"; exit 1; }
  done
  (cd "$ROOT" && cargo build --release -p rustytree-nk-om --no-default-features)
  if [ ! -d "$WINE_SRC" ]; then
    fetch https://dl.winehq.org/wine/source/12.0/wine-12.0-rc2.tar.xz "$STATE/downloads/wine.tar.xz"
    tar -C "$STATE" -xf "$STATE/downloads/wine.tar.xz"
    (cd "$WINE_SRC" && git init -q && git add -A && git -c user.email=a@b -c user.name=a commit -qm base)
  fi
  # Update path: pulling a newer patch must actually reach the Wine
  # source. Reset to the pristine base commit, reapply, rebuild only
  # changed files. Prefix and downloads are preserved.
  local patch_sha
  patch_sha=$(sha256sum "$ROOT/patches/wine-12.0-rc2-nkom.patch" | awk '{print $1}')
  if [ ! -f "$STATE/.wine-patch-sha" ] || [ "$(cat "$STATE/.wine-patch-sha")" != "$patch_sha" ]; then
    (cd "$WINE_SRC" && git reset --hard -q "$(git rev-list --max-parents=0 HEAD)" \
      && git clean -fdq \
      && git apply "$ROOT/patches/wine-12.0-rc2-nkom.patch" \
      && { grep -rl '/home/hatch/workspace/rustytree-gh' dlls server || true; } \
         | xargs -r sed -i "s|/home/hatch/workspace/rustytree-gh|$ROOT|g")
    printf '%s\n' "$patch_sha" > "$STATE/.wine-patch-sha"
  fi
  mkdir -p "$WINE_BUILD"
  # Configure-args stamp: changing flags must reconfigure an existing
  # build. GStreamer stays auto-detected: wmadmod.dll imports
  # winegstreamer, and --without-gstreamer left it unbuilt while
  # wine.inf still registered it ("wmadmod.dll not found" dialog).
  local cfg_args='--enable-archs=i386,x86_64 --with-x --without-alsa --without-pulse --without-oss --without-cups --without-wayland --without-sdl --without-udev --without-dbus --without-sane --without-v4l2 --without-pcap --without-krb5 --without-capi --without-gphoto'
  if [ ! -f "$WINE_BUILD/Makefile" ] || [ ! -f "$STATE/.wine-configure-args" ] \
     || [ "$(cat "$STATE/.wine-configure-args")" != "$cfg_args" ]; then
    (cd "$WINE_BUILD" && "$WINE_SRC/configure" $cfg_args)
    printf '%s\n' "$cfg_args" > "$STATE/.wine-configure-args"
  fi
  make -C "$WINE_BUILD" -j"$(nproc)"
  # Refresh prefix DLLs on every install: patch rebuilds must reach
  # the prefix even when Open-Shell is already installed.
  mkdir -p "$WINEPREFIX/drive_c/windows/syswow64" "$WINEPREFIX/drive_c/windows/system32"
  cp "$WINE_BUILD"/dlls/*/i386-windows/*.dll "$WINEPREFIX/drive_c/windows/syswow64/" 2>/dev/null || true
  cp "$WINE_BUILD"/programs/*/i386-windows/*.exe "$WINEPREFIX/drive_c/windows/syswow64/" 2>/dev/null || true
  cp "$WINE_BUILD"/dlls/*/x86_64-windows/*.dll "$WINEPREFIX/drive_c/windows/system32/" 2>/dev/null || true
  cp "$WINE_BUILD"/programs/*/x86_64-windows/*.exe "$WINEPREFIX/drive_c/windows/system32/" 2>/dev/null || true
  if ! openshell_ok; then
    fetch https://github.com/Open-Shell/Open-Shell-Menu/releases/download/v4.4.198/OpenShellSetup_4_4_198.exe \
      "$STATE/downloads/OpenShellSetup_4_4_198.exe" \
      a4d2d4459de55b5e962ba2a14f7bb794170511649138173dfa72949837b48c3f
    WINEDEBUG=-all "$WINE" wineboot --init || true
    "$WINE_BUILD/server/wineserver" -k 2>/dev/null || true; sleep 2
    mkdir -p "$WINEPREFIX/drive_c/windows/syswow64" "$WINEPREFIX/drive_c/windows/system32"
    cp "$WINE_BUILD"/dlls/*/i386-windows/*.dll "$WINEPREFIX/drive_c/windows/syswow64/" 2>/dev/null || true
    cp "$WINE_BUILD"/programs/*/i386-windows/*.exe "$WINEPREFIX/drive_c/windows/syswow64/" 2>/dev/null || true
    cp "$WINE_BUILD"/dlls/*/x86_64-windows/*.dll "$WINEPREFIX/drive_c/windows/system32/" 2>/dev/null || true
    cp "$WINE_BUILD"/programs/*/x86_64-windows/*.exe "$WINEPREFIX/drive_c/windows/system32/" 2>/dev/null || true
    "$WINE" "$STATE/downloads/OpenShellSetup_4_4_198.exe" /qn
    "$WINE_BUILD/server/wineserver" -k 2>/dev/null || true; sleep 2
    "$WINE" 'C:\windows\system32\regsvr32.exe' /s 'C:\windows\system32\StartMenuHelper64.dll' || true
  fi
  # RetroBar XP Olive taskbar: on by default (RETROBAR=0 to skip).
  # WPF paint still being proven; Wine taskbar remains under it.
  if [ "${RETROBAR:-1}" = 1 ] && [ ! -f "$WINEPREFIX/drive_c/RetroBar/RetroBar.exe" ]; then
    fetch https://github.com/dremin/RetroBar/releases/download/v1.21.32/RetroBar.Portable.64-bit.zip "$STATE/downloads/retrobar.zip"
    mkdir -p "$WINEPREFIX/drive_c/RetroBar"
    unzip -q -o "$STATE/downloads/retrobar.zip" -d "$WINEPREFIX/drive_c/RetroBar"
    # wine-mono first, then .NET 6 Desktop Runtime: RetroBar 1.21
    # targets net6.0; 1.22 needs .NET 10, whose WPF Wine bug 59041
    # breaks. Clear mscoree override to install.
    fetch https://dl.winehq.org/wine/wine-mono/11.3.0/wine-mono-11.3.0-x86.msi "$STATE/downloads/wine-mono.msi"
    WINEDLLOVERRIDES= "$WINE" msiexec /i "$STATE/downloads/wine-mono.msi" /qn || true
    "$WINE_BUILD/server/wineserver" -k 2>/dev/null || true; sleep 2
    fetch https://aka.ms/dotnet/6.0/windowsdesktop-runtime-win-x64.exe "$STATE/downloads/dotnet-desktop.exe"
    WINEDLLOVERRIDES= "$WINE" "$STATE/downloads/dotnet-desktop.exe" /install /quiet /norestart || true
    "$WINE_BUILD/server/wineserver" -k 2>/dev/null || true
  fi
  seed
  echo "Installed: $STATE"
}
seed() {
  local k='HKCU\Software\OpenShell\StartMenu\Settings'
  # $Menu.PCSettings raw labels = StartMenuL10N.ini language
  # fallback missed. Merge [en-US] into [default] so every
  # $Menu.* key resolves to English text.
  local ini="$WINEPREFIX/drive_c/Program Files/Open-Shell/StartMenuL10N.ini"
  if [ -f "$ini" ] && command -v python3 >/dev/null; then
    python3 - "$ini" <<'PYEOF' || true
import sys
p = sys.argv[1]
raw = open(p, 'rb').read()
for enc in ('utf-8-sig', 'utf-16', 'cp1252'):
    try:
        text = raw.decode(enc); break
    except Exception:
        text = raw.decode('cp1252', 'replace')
lines = text.splitlines()
sec, en, default_keys, def_idx = '', {}, set(), -1
for i, ln in enumerate(lines):
    s = ln.strip()
    if s.startswith('[') and s.endswith(']'):
        sec = s[1:-1]
        if sec == 'default': def_idx = i
        continue
    if '=' in s and not s.startswith(';'):
        key, val = s.split('=', 1)
        if sec == 'en-US': en[key.strip()] = val.strip()
        if sec == 'default': default_keys.add(key.strip())
missing = [f"{k}={v}" for k, v in en.items() if k not in default_keys]
if missing and def_idx >= 0:
    lines[def_idx+1:def_idx+1] = missing
    open(p, 'w', encoding='utf-8-sig').write('\n'.join(lines) + '\n')
PYEOF
  fi
  # Language comes from HKLM DefaultLanguage (Open-Shell
  # UpdateSettings), not HKCU. Raw $Menu.* labels on his PC
  # 2026-12-19 = fallback missed; force en-US both places.
  "$WINE" reg add 'HKLM\Software\OpenShell\OpenShell' /v DefaultLanguage /t REG_SZ /d 'en-US' /f >/dev/null || true
  "$WINE" reg add "$k" /v Language /t REG_SZ /d 'en-US' /f >/dev/null || true
  # Force Wine explorer shell (taskbar/Start/systray) on for the
  # shell desktop; a stale EnableShell=0 hides the whole taskbar.
  "$WINE" reg add 'HKCU\Software\Wine\Explorer\Desktops\shell' /v EnableShell /t REG_DWORD /d 1 /f >/dev/null || true
  "$WINE" reg add 'HKCU\Software\Wine\Explorer\Desktops\Default' /v EnableShell /t REG_DWORD /d 1 /f >/dev/null || true
  "$WINE" reg add 'HKCU\Software\Wine\Explorer' /v ShowSystray /t REG_DWORD /d 1 /f >/dev/null || true
  "$WINE" reg add 'HKLM\Software\OpenShell\OpenShell' /v WinVersion /t REG_DWORD /d 167791205 /f >/dev/null
  "$WINE" reg add "$k" /v MenuStyle /t REG_DWORD /d 1 /f >/dev/null
  # His freedom: Classic Start Menu Settings must open from the
  # UI. Enable it and put a launcher on the desktop.
  "$WINE" reg add "$k" /v EnableSettings /t REG_DWORD /d 1 /f >/dev/null || true
  for u in "$WINEPREFIX"/drive_c/users/*/; do
    mkdir -p "${u}Desktop"
    printf '@echo off\r\nstart "" "C:\\Program Files\\Open-Shell\\StartMenu.exe" -settings\r\n' \
      > "${u}Desktop/Classic Start Menu Settings.bat"
  done
  "$WINE" reg add "$k" /v EnableStartButton /t REG_DWORD /d 0 /f >/dev/null
  "$WINE" reg add "$k" /v CustomTaskbar /t REG_DWORD /d 0 /f >/dev/null
  "$WINE" reg add "$k" /v GlassOverride /t REG_DWORD /d 0 /f >/dev/null
  "$WINE" reg add "$k" /v AlignToWorkArea /t REG_DWORD /d 1 /f >/dev/null
  # He hates the Windows 7 style (2026-12-19). Classic two
  # columns + XP Luna everywhere, no Aero fallback look.
  "$WINE" reg add "$k" /v SkinW7 /t REG_SZ /d 'Windows XP Luna' /f >/dev/null
  "$WINE" reg add "$k" /v SkinC1 /t REG_SZ /d 'Windows XP Luna' /f >/dev/null
  "$WINE" reg add "$k" /v SkinC2 /t REG_SZ /d 'Windows XP Luna' /f >/dev/null
  # His settings photo 2026-12-19: XP Luna skin, Olive Green
  # variation, No icons in second column + Show user picture +
  # Show user name checked, Center user name unchecked.
  "$WINE" reg add "$k" /v SkinVariationC1 /t REG_SZ /d 'Olive green' /f >/dev/null
  "$WINE" reg add "$k" /v SkinVariationC2 /t REG_SZ /d 'Olive green' /f >/dev/null
  "$WINE" reg add "$k" /v SkinOptionsC1 /t REG_MULTI_SZ /d 'NO_ICONS=1\0USER_IMAGE=1\0USER_NAME=1\0CENTER_NAME=0\0SMALL_ICONS=0\0LARGE_FONT=0' /f >/dev/null
  "$WINE" reg add "$k" /v SkinOptionsC2 /t REG_MULTI_SZ /d 'NO_ICONS=1\0USER_IMAGE=1\0USER_NAME=1\0CENTER_NAME=0\0SMALL_ICONS=0\0LARGE_FONT=0' /f >/dev/null
  "$WINE" reg add "$k" /v SkinOptionsW7 /t REG_MULTI_SZ /d 'OPAQUE=1\0DISABLE_MASK=1\0USER_IMAGE=1\0USER_NAME=1\0CENTER_NAME=0' /f >/dev/null
  # WPF FailFast on Wine is often missing Arial/Verdana; map to
  # metric-compatible Liberation fonts so RetroBar can paint.
  "$WINE" reg add 'HKCU\Software\Wine\Fonts\Replacements' /v Arial /t REG_SZ /d 'Liberation Sans' /f >/dev/null || true
  "$WINE" reg add 'HKCU\Software\Wine\Fonts\Replacements' /v Verdana /t REG_SZ /d 'DejaVu Sans' /f >/dev/null || true
  "$WINE" reg add 'HKCU\Software\Wine\Fonts\Replacements' /v Tahoma /t REG_SZ /d 'Liberation Sans' /f >/dev/null || true
  # WPF (RetroBar) on Wine: GDI renderer, no DXVK/Vulkan path.
  "$WINE" reg add 'HKCU\Software\Wine\Direct3D' /v renderer /t REG_SZ /d gdi /f >/dev/null || true
  "$WINE" reg add 'HKCU\Software\Microsoft\Avalon.Graphics' /v DisableHWAcceleration /t REG_DWORD /d 1 /f >/dev/null || true
  "$WINE" reg add 'HKCU\Control Panel\Desktop' /v LogPixels /t REG_DWORD /d 96 /f >/dev/null || true
  # Dark olive desktop, no white background (eye pain). Luna Olive
  # direction; wallpaper empty so the solid color shows.
  "$WINE" reg add 'HKCU\Control Panel\Colors' /v Background /t REG_SZ /d '58 74 38' /f >/dev/null || true
  "$WINE" reg add 'HKCU\Control Panel\Desktop' /v Wallpaper /t REG_SZ /d '' /f >/dev/null || true
  # Folder destinations for existing prefixes (fresh gets wine.inf):
  # open command + DDE ViewFolder topic Shell.
  "$WINE" reg add 'HKCR\Folder\shell\open\command' /ve /t REG_SZ /d '"C:\windows\explorer.exe" "%1"' /f >/dev/null || true
  "$WINE" reg add 'HKCR\Folder\shell\open\ddeexec\topic' /ve /t REG_SZ /d Shell /f >/dev/null || true
  "$WINE" reg add 'HKCR\Directory\shell\open\command' /ve /t REG_SZ /d '"C:\windows\explorer.exe" "%1"' /f >/dev/null || true
  "$WINE" reg add 'HKCR\Directory\shell\open\ddeexec\topic' /ve /t REG_SZ /d Shell /f >/dev/null || true
  for u in "$WINEPREFIX"/drive_c/users/*/; do
    mkdir -p "${u}AppData/Local/RetroBar"
    printf '{"Theme":"Windows XP Olive Green"}' > "${u}AppData/Local/RetroBar/settings.json"
  done
  "$WINE_BUILD/server/wineserver" -k 2>/dev/null || true
}
run_shell() {
  [ -x "$WINE" ] || install_all
  # If Open-Shell was uninstalled inside the shell, put it back
  # before running instead of silently falling back to Wine menu.
  openshell_ok || install_all
  # Seed on every run, not install-only: MenuStyle 1 = Classic
  # two columns (XP), 2 = Windows 7 style. A stale registry or
  # first-run default left the Win7 panels he hates.
  seed || true
  local size=${RUSTYTREE_SIZE:-}
  if [ -z "$size" ] && command -v xrandr >/dev/null; then
    size=$(xrandr --current 2>/dev/null | awk '/\*/{print $1; exit}')
  fi
  size=${size:-1280x720}
  # Pin desktop size in registry too: a stale smaller size leaves
  # the taskbar short of the fullscreen window width.
  "$WINE" reg add 'HKCU\Software\Wine\Explorer\Desktops' /v shell /t REG_SZ /d "$size" /f >/dev/null || true
  "$WINE" reg add 'HKCU\Software\Wine\Explorer\Desktops' /v Default /t REG_SZ /d "$size" /f >/dev/null || true
  # Target look (his FreeRDP photo 2026-12-19): black desktop,
  # icons down the left, XP Luna Olive taskbar. White hurts his
  # eyes. Wine light theme overrides Background, so disable it.
  # ButtonFace olive tints the Wine taskbar until RetroBar paints.
  "$WINE" reg add 'HKCU\Control Panel\Colors' /v Background /t REG_SZ /d '0 0 0' /f >/dev/null || true
  "$WINE" reg add 'HKCU\Control Panel\Colors' /v ButtonFace /t REG_SZ /d '168 190 128' /f >/dev/null || true
  "$WINE" reg add 'HKCU\Control Panel\Colors' /v ButtonHilight /t REG_SZ /d '205 220 175' /f >/dev/null || true
  "$WINE" reg add 'HKCU\Control Panel\Colors' /v ActiveTitle /t REG_SZ /d '107 130 74' /f >/dev/null || true
  "$WINE" reg add 'HKCU\Control Panel\Desktop' /v Wallpaper /t REG_SZ /d '' /f >/dev/null || true
  "$WINE" reg add 'HKCU\Software\Microsoft\Windows\CurrentVersion\ThemeManager' /v ThemeActive /t REG_SZ /d '0' /f >/dev/null || true
  for u in "$WINEPREFIX"/drive_c/users/*/; do
    mkdir -p "${u}Desktop/Documents" "${u}Desktop/Pictures" \
             "${u}Desktop/Music" "${u}Desktop/Downloads" "${u}Desktop/Home"
  done
  # Optional WMA codec: if this build has no wmadmod.dll (no
  # GStreamer dev libs), disable it so no "not found" dialog pops.
  if [ ! -f "$WINEPREFIX/drive_c/windows/system32/wmadmod.dll" ]; then
    "$WINE" reg add 'HKCU\Software\Wine\DllOverrides' /v wmadmod /t REG_SZ /d '' /f >/dev/null || true
  fi
  "$WINE_BUILD/server/wineserver" -k 2>/dev/null || true; sleep 1
  # reg add + wineserver -k loses the color seed (registry saves
  # on clean exit, kill discards). Write user.reg directly while
  # the server is down: black desktop, olive taskbar face.
  RUSTYTREE_SIZE_SEED="$size" python3 - "$WINEPREFIX/user.reg" <<'PYEOF' || true
import os, re, sys
path = sys.argv[1]
try: text = open(path, encoding='utf-8', errors='replace').read()
except OSError: sys.exit(0)
def setval(sec, name, val):
    global text
    pat = re.compile(r'(\[' + re.escape(sec) + r'\][^\[]*?)"' + name + r'"="[^"]*"', re.S)
    if pat.search(text):
        text = pat.sub(lambda m: m.group(1) + f'"{name}"="{val}"', text, count=1)
    elif f'[{sec}]' in text:
        text = text.replace(f'[{sec}]', f'[{sec}]\n"{name}"="{val}"', 1)
    else:
        text += f'\n[{sec}]\n"{name}"="{val}"\n'
setval(r'Control Panel\\Colors', 'Background', '0 0 0')
setval(r'Control Panel\\Colors', 'ButtonFace', '168 190 128')
setval(r'Control Panel\\Desktop', 'Wallpaper', '')
# EnableShell/ShowSystray/desktop size were seeded with reg add
# then discarded by wineserver -k, leaving blue desktop icons
# with no taskbar/Start on Mikal PC 2026-12-20. Persist directly.
def setdword(sec, name, val):
    global text
    pat = re.compile(r'(\[' + re.escape(sec) + r'\][^\[]*?)"' + name + r'"=dword:[0-9a-fA-F]+', re.S)
    if pat.search(text):
        text = pat.sub(lambda m: m.group(1) + f'"{name}"=dword:{val:08x}', text, count=1)
    elif f'[{sec}]' in text:
        text = text.replace(f'[{sec}]', f'[{sec}]\n"{name}"=dword:{val:08x}', 1)
    else:
        text += f'\n[{sec}]\n"{name}"=dword:{val:08x}\n'
setdword(r'Software\\Wine\\Explorer\\Desktops\\shell', 'EnableShell', 1)
setdword(r'Software\\Wine\\Explorer\\Desktops\\Default', 'EnableShell', 1)
setdword(r'Software\\Wine\\Explorer', 'ShowSystray', 1)
size = os.environ.get('RUSTYTREE_SIZE_SEED', '')
if size:
    setval(r'Software\\Wine\\Explorer\\Desktops', 'shell', size)
    setval(r'Software\\Wine\\Explorer\\Desktops', 'Default', size)
open(path, 'w', encoding='utf-8').write(text)
PYEOF
  echo "RustyTree shell $size fullscreen desktop; Start opens Open-Shell menu. Stop with: $0 stop"
  # No cmd keepalive and no auto-opened menu: the shell desktop
  # remains open with no programs running, Start click opens the
  # classic menu. Closing any app must not kill the shell.
  if [ -n "$prog" ] || { [ "${RETROBAR:-1}" = 1 ] && [ -f "$WINEPREFIX/drive_c/RetroBar/RetroBar.exe" ]; }; then
    {
      printf '@echo off\r\nset DOTNET_ROLL_FORWARD=LatestMajor\r\n'
      if [ "${RETROBAR:-1}" = 1 ] && [ -f "$WINEPREFIX/drive_c/RetroBar/64-bit/RetroBar.exe" ]; then
        # Root RetroBar.exe is a launcher that spawned the 32-bit
        # build on Mikal PC; 32-bit hostfxr cannot find the x64
        # .NET runtime (8007007e CLR crash). Start 64-bit direct.
        printf 'start "" "C:\\RetroBar\\64-bit\\RetroBar.exe"\r\n'
      elif [ "${RETROBAR:-1}" = 1 ] && [ -f "$WINEPREFIX/drive_c/RetroBar/RetroBar.exe" ]; then
        printf 'start "" "C:\\RetroBar\\RetroBar.exe"\r\n'
      fi
      if [ -n "$prog" ]; then
        winpath="Z:$(printf '%s' "$prog" | sed 's|/|\\\\|g')"
        windir="Z:$(dirname "$prog" | sed 's|/|\\\\|g')"
        # Games load data relative to cwd; starting from C:\\
        # made e.g. Baseball Stars exit silently (2026-12-19).
        printf 'cd /d "%s"\r\nstart "" "%s"\r\n' "$windir" "$winpath"
      fi
    } > "$WINEPREFIX/drive_c/rustytree-shell.bat"
    WINEDEBUG=${WINEDEBUG:-err+all} "$WINE" explorer "/desktop=shell,$size" cmd.exe /c C:\\rustytree-shell.bat &
  else
    WINEDEBUG=${WINEDEBUG:-err+all} "$WINE" explorer "/desktop=shell,$size" &
  fi
  local pid=$!
  sleep 3
  # No wmctrl fullscreen: shell desktop already sized; forcing
  # fullscreen trapped Mikal in KDE overview 2026-12-20.
  wait "$pid" || true
}
case "$cmd" in
  install) install_all ;;
  run) run_shell ;;
  stop) "$WINE_BUILD/server/wineserver" -k ;;
  *) echo "usage: $0 [install|run [program.exe]|stop]"; exit 2 ;;
esac
