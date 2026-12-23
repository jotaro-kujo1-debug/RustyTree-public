#!/bin/bash
# RustyTree ONE ROOT splice: prefix rule them all.
# Mikal 2026-12-20: "The prefix rule them all" / "Splice them
# together like wire." Keep every piece; splice wires between
# them under ONE prefix/root instead of separate worlds:
#   Wine        WINEPREFIX=$RUSTYTREE_ROOT
#   LiberNT     sysroot=$RUSTYTREE_ROOT, c -> drive_c symlink
#   NK arms     crossing socket+frames under $ROOT/session
#   avgpu       SYSROOT=$RUSTYTREE_ROOT (same drive_c)
# One C:\Windows, one drive_c/users/mikal profile, one registry
# (Wine *.reg at prefix root, linked from registry/), one
# session identity (session/session.env, NT_W32K_SESSION=1).
# Glue only. Donor/copied code unchanged. Nothing deleted:
# seeding is hardlink-copy of missing files only (cp -aln),
# idempotent, no rm -rf of user data.
# Credits: NekoNT GPL-3.0, LiberNT GPL-3.0/ReactOS headers,
# Open-Shell, NK (jgarzik) MIT crates via rt-clean-bridge.
# No Microsoft binaries committed; LiberNT sysroot is seeded
# from a local scratch sysroot at run time.
#
# Usage:
#   rustytree-one-root.sh setup          # layout+seed+stamp
#   rustytree-one-root.sh env            # print splice exports
#   rustytree-one-root.sh probe          # NK clean bridge wire
#   rustytree-one-root.sh run 'C:\Windows\system32\notepad.exe' [secs]
#   rustytree-one-root.sh shell [secs]   # shell host + StartMenu
#   rustytree-one-root.sh avgpu [prog]   # avgpu chain, same root
# Env: RUSTYTREE_ROOT (default ~/.local/share/rustytree/root),
#   LIBERNT_SYSROOT (seed source, default scratch sysroot),
#   NEKONT_BIN (dir with ntlayer/ntview-wl/ntlayer-direct),
#   RT_NO_BUILD=1 (fail instead of rebuilding stale ntlayer)
set -uo pipefail
REPO=$(cd "$(dirname "$0")/.." && pwd)
ROOT=${RUSTYTREE_ROOT:-$HOME/.local/share/rustytree/root}
NEKONT_BIN=${NEKONT_BIN:-$HOME/workspace/.nekont-build}
# Seed search: container scratch, repo work dir (PC clone layout),
# root/bin bootstrap. PC test 2026-12-20: default container path
# absent on PC -> layout-only root -> no window, silently.
SEED=${LIBERNT_SYSROOT:-}
if [ -z "$SEED" ]; then
  for cand in "$HOME/workspace/.nekont-build/sysroot" \
              "$REPO/.libernt-work/nekont/sysroot" \
              "$ROOT/bin/sysroot"; do
    [ -f "$cand/c/Windows/system32/ntdll.dll" ] && { SEED=$cand; break; }
  done
  SEED=${SEED:-$ROOT/bin/sysroot}
fi
mkdir -p "$ROOT/drive_c/Windows" "$ROOT/drive_c/users/mikal" \
         "$ROOT/drive_c/Program Files" "$ROOT/registry" \
         "$ROOT/session/frames" "$ROOT/.stamps" "$ROOT/shots"
say() { echo "[one-root] $*"; }
# Windowed default (Mikal 2026-12-20): 1280x720 virtual
# screen, host viewer never fullscreen unless RT_FULLSCREEN=1
# explicit. NT_SESSION=1 (NekoNT 0.3.0): shell host,
# StartMenu and apps share ONE win32k session/arena.
export NT_SCREEN=${NT_SCREEN:-1280x720}
if [ "${RT_FULLSCREEN:-0}" = 1 ]; then
  export NT_WLFULLSCREEN=${NT_WLFULLSCREEN:-1}
else
  export NT_WLFULLSCREEN=0
fi
export NT_SESSION=${NT_SESSION:-1}
# Unified shell presentation (paint tearing fix): ONE host
# window showing the whole NT desktop (ntview-wl desktop
# mode), apps inside the shell. Seamless mode made Progman
# and every app separate host windows whose framebuffer
# crops contain each other -> duplicated desktop/taskbar,
# stale white bands on PC (2026-12-20) and in container
# proofs. Desktop mode commits whole seqlock frames with
# full damage. RT_SEAMLESS=1 opts back for A/B only.
if [ "${RT_SEAMLESS:-0}" = 1 ]; then
  export NT_VIEW_DESKTOP=${NT_VIEW_DESKTOP:-0}
else
  export NT_VIEW_DESKTOP=${NT_VIEW_DESKTOP:-1}
fi
# Guest env wire: ntlayer only passes NTENV_X=Y host vars into
# Windows environment. RT_* knobs must ride NTENV_ or shell-host
# never sees them (prior no-skin test was invalid, 2026-12-20).
for v in RT_FORCE_SEED RT_NO_SKIN RT_MENU_STYLE RT_FULLSCREEN RT_NO_AUTO_MENU RT_MENU_DELAY_MS RT_SHELL_W RT_SHELL_H RT_MENU_LAUNCH_TEST RT_ICON_TEST RT_FOLDER_TEST RT_EXPLORER_FOLDER RT_EXPLORER_IGNORE RT_EXPLORER_ARGS RT_FOLDER_FALLBACK RT_CONTROL_TEST RT_SEAT_APISET RT_SEAT_SOURCE; do
  [ -n "${!v:-}" ] && export "NTENV_$v=${!v}"
done
MINGW=${MINGW:-$(command -v x86_64-w64-mingw32-gcc || command -v x86_64-w64-mingw32-gcc-posix || echo x86_64-w64-mingw32-gcc)}
say "windowed NT_SCREEN=$NT_SCREEN NT_WLFULLSCREEN=$NT_WLFULLSCREEN NT_SESSION=$NT_SESSION NT_VIEW_DESKTOP=$NT_VIEW_DESKTOP"
# Persist windowed default in root session state; explicit
# RT_FULLSCREEN=1 is only fullscreen path, never sticky.
printf 'NT_SCREEN=%s\nNT_WLFULLSCREEN=%s\nRT_FULLSCREEN=%s\nNT_VIEW_DESKTOP=%s\n' \
  "$NT_SCREEN" "$NT_WLFULLSCREEN" "${RT_FULLSCREEN:-0}" "$NT_VIEW_DESKTOP" > "$ROOT/session/window.env"
# Bottles donor shape (GPL-3.0, pattern only, no code copied):
# one prefix = one named bottle manifest naming runner/components/
# env, so a launcher can list/duplicate/snapshot the root without
# guessing. Regenerated each run from live env; user profile kept.
cat > "$ROOT/bottle.yml" <<EOF
Name: RustyTree
Runner: nekont-libernt
Environment: gaming
Arch: win64
Windows: win10
Components:
  DXVK: avgpu-vulkan
  VKD3D: vkd3d-proton
  LiberNT: seeded-sysroot
  Shell: libernt-shell-host+open-shell
Environment_Variables:
  NT_SCREEN: "$NT_SCREEN"
  NT_SESSION: "$NT_SESSION"
  NT_WLFULLSCREEN: "$NT_WLFULLSCREEN"
  NT_VIEW_DESKTOP: "$NT_VIEW_DESKTOP"
Path: "$ROOT"
EOF

# --- splice: LiberNT sysroot c:\ == Wine drive_c, same files ---
if [ ! -e "$ROOT/c" ]; then ln -s drive_c "$ROOT/c"; fi
[ "$(readlink "$ROOT/c")" = drive_c ] || { say "FAIL $ROOT/c is not drive_c symlink"; exit 1; }

# --- one session identity, generated once, never rotated ---
if [ ! -f "$ROOT/session/session.env" ]; then
  { echo "RUSTYTREE_SESSION_ID=$(cat /proc/sys/kernel/random/uuid)"
    echo "NT_W32K_SESSION=1"; } > "$ROOT/session/session.env"
fi
# shellcheck disable=SC1091
. "$ROOT/session/session.env"

# Bootstrap seed when absent (fresh PC clone): donor build.sh
# fetches pinned LiberNT image into $ROOT/bin/.cache (kept across
# rebuilds, incremental) and makes sysroot there. Then Open-Shell
# + advapi32 shim, same proven glue as libernt-win32k-startmenu.sh,
# missing-only. No Microsoft binaries; LiberNT/Open-Shell fetched
# at run time, SHA-pinned, never committed.
bootstrap_seed() {
  if [ -f "$SEED/c/Windows/system32/ntdll.dll" ]; then
    ensure_menu_pieces; return $?
  fi
  if ! command -v 7z >/dev/null; then
    say "FAIL 7z missing: LiberNT image unpack needs it (before 230MB download)"
    say "  Fedora: sudo dnf install p7zip p7zip-plugins"
    return 1
  fi
  say "no seed sysroot: bootstrapping LiberNT sysroot into $ROOT/bin/sysroot"
  mkdir -p "$ROOT/bin"
  cp -a --no-preserve=ownership "$REPO/donors/code/nekont/." "$ROOT/bin/"
  (cd "$ROOT/bin" && NEKONT_ONLY=sysroot ./build.sh) \
    || { say "FAIL LiberNT sysroot bootstrap (network/fetch?)"; return 1; }
  SEED="$ROOT/bin/sysroot"
  [ -f "$SEED/c/Windows/system32/ntdll.dll" ] \
    || { say "FAIL bootstrap made no ntdll.dll"; return 1; }
  ensure_menu_pieces
}

# Open-Shell StartMenu + advapi32 forwarder shim (menu leg).
# Ensured every seed: fresh bootstrap AND pre-existing seed
# missing shim dies 0xc0000139 InitiateShutdownW (proven fresh).
ensure_menu_pieces() {
  if [ ! -f "$SEED/c/Program Files/Open-Shell/StartMenu.exe" ]; then
    if command -v 7z >/dev/null && command -v curl >/dev/null; then
      local os="$ROOT/bin/openshell"; mkdir -p "$os"
      [ -f "$os/OpenShellSetup.exe" ] || curl -fL -o "$os/OpenShellSetup.exe" \
        https://github.com/Open-Shell/Open-Shell-Menu/releases/download/v4.4.198/OpenShellSetup_4_4_198.exe
      echo "a4d2d4459de55b5e962ba2a14f7bb794170511649138173dfa72949837b48c3f  $os/OpenShellSetup.exe" \
        | sha256sum -c - >/dev/null || { say "FAIL Open-Shell SHA"; return 1; }
      (cd "$os" || exit 1
       7z x -y OpenShellSetup.exe '.rsrc/MSI_FILE/*' >/dev/null || exit 1
       python3 - <<'PYEOF'
import struct
b='.rsrc/MSI_FILE/'
r32=open(b+'132','rb').read(); r64=open(b+'164','rb').read(); chk=open(b+'167','rb').read()
count=struct.unpack('<4I',chk[:16])[3]; off=16; out=bytearray(); start=pos=0
for _ in range(count):
    s1,s2,l=struct.unpack('<3i',chk[off:off+12]); off+=12
    if start<s2: out+=r64[pos:pos+s2-start]
    out+=r32[s1:s1+l]; pos+=s2-start; start=s2+l
if pos<len(r64): out+=r64[pos:]
open('OpenShell64.msi','wb').write(bytes(x^0xFF for x in out))
PYEOF
       mkdir -p msi cab
       7z x -y -omsi OpenShell64.msi cshell.cab simple.cab >/dev/null || exit 1
       7z x -y -ocab msi/cshell.cab >/dev/null || exit 1
       7z x -y -ocab msi/simple.cab >/dev/null || exit 1) \
        || say "WARN Open-Shell extract failed, menu absent"
      if [ -f "$os/cab/StartMenu.exe" ]; then
        mkdir -p "$SEED/c/Program Files/Open-Shell/Skins"
        cp "$os/cab/StartMenu.exe" "$os/cab/StartMenuDLL.dll" \
           "$os/cab/StartMenuL10N.ini" "$SEED/c/Program Files/Open-Shell/"
        cp "$os/cab/WindowsXPLuna.skin" \
           "$SEED/c/Program Files/Open-Shell/Skins/Windows XP Luna.skin"
        cp "$os/cab/StartMenuHelper64.dll" "$SEED/c/Windows/system32/"
      fi
    else
      say "WARN 7z/curl missing: Open-Shell menu absent (shell still paints)"
      say "  Fedora: sudo dnf install p7zip p7zip-plugins"
    fi
  fi
  if [ ! -f "$SEED/c/Windows/system32/advapi32_real.dll" ] \
     && ! command -v x86_64-w64-mingw32-objdump >/dev/null; then
    say "WARN mingw objdump missing: advapi32 shim absent, StartMenu will not snap"
    say "  Fedora: sudo dnf install mingw64-gcc mingw64-binutils"
  fi
  if [ ! -f "$SEED/c/Windows/system32/advapi32_real.dll" ] \
     && command -v x86_64-w64-mingw32-objdump >/dev/null; then
    local shim="$ROOT/bin/shim"; mkdir -p "$shim"
    x86_64-w64-mingw32-objdump -p "$SEED/c/Windows/system32/advapi32.dll" \
      | awk '/\[Ordinal\/Name Pointer\] Table/{f=1;next} f&&/^\t\[/{print $NF}' \
      > "$shim/exports.txt"
    { echo "LIBRARY advapi32"; echo EXPORTS
      sed 's/.*/  &=advapi32_real.&/' "$shim/exports.txt"
      echo "  InitiateShutdownW"
      echo "  EnumDynamicTimeZoneInformation"; } > "$shim/advapi32.def"
    "$MINGW" -shared -o "$shim/advapi32.dll" \
      "$REPO/scripts/libernt-advapi32-shim.c" "$shim/advapi32.def" \
      && cp "$SEED/c/Windows/system32/advapi32.dll" \
            "$SEED/c/Windows/system32/advapi32_real.dll" \
      && cp "$shim/advapi32.dll" "$SEED/c/Windows/system32/advapi32.dll" \
      || say "WARN advapi32 shim failed, StartMenu may not snap"
  fi
}

# Reskin (Mikal 2026-12-20 23:46 PST: "Wines logo get it
# out / It's alcohol / I want rustytree as logo / Make
# rustytree a reskin that brings the Microsoft stuff that
# could be showing back"). Visible surface only: tree
# logo as project mark, Microsoft names back (WordPad,
# DirectX Options, Minesweeper), no Wine name/W/wine
# glass in UI. Credit stays in docs/notices. Root copies
# patched atomic-replace; seed never mutated.
reskin() {
  local s32="$ROOT/drive_c/Windows/system32" wow="$ROOT/drive_c/Windows/SysWOW64"
  python3 "$REPO/scripts/libernt-reskin.py" "$REPO/assets/rustytree-logo.png" \
    "$s32/wined3dcfg.cpl" "$s32/wordpad.exe" "$s32/winmine.exe" \
    "$s32/appwiz.cpl" "$wow/wined3dcfg.cpl" "$wow/wordpad.exe" \
    "$wow/winmine.exe" "$wow/appwiz.cpl" \
    || say "WARN reskin failed"
  # Start Menu: WineMine shows as Minesweeper (root copy
  # rename only; seed re-adds WineMine.lnk missing-only,
  # so this runs every seed and converges).
  local lnk
  while IFS= read -r lnk; do
    [ -n "$lnk" ] || continue
    if [ -f "$(dirname "$lnk")/Minesweeper.lnk" ]; then
      rm -f "$lnk"
    else
      mv "$lnk" "$(dirname "$lnk")/Minesweeper.lnk"
    fi
    say "reskin menu: WineMine -> Minesweeper"
  done <<EOF
$(find "$ROOT/drive_c" -name 'WineMine.lnk' 2>/dev/null)
EOF
  # Visible Microsoft names back: LiberNT/ReactX shortcut
  # labels -> Windows Explorer / DirectX Diagnostic.
  # Seed re-adds originals missing-only; rename converges.
  local pair src dst
  for pair in "LiberNT Explorer.lnk|Windows Explorer.lnk" \
              "ReactX Diagnostic.lnk|DirectX Diagnostic.lnk"; do
    src=${pair%%|*}; dst=${pair##*|}
    while IFS= read -r lnk; do
      [ -n "$lnk" ] || continue
      if [ -f "$(dirname "$lnk")/$dst" ]; then rm -f "$lnk";
      else mv "$lnk" "$(dirname "$lnk")/$dst"; fi
      say "reskin menu: $src -> $dst"
    done <<EOF2
$(find "$ROOT/drive_c" -name "$src" 2>/dev/null)
EOF2
  done
  # Host identity: viewer app_id=rustytree (ntview-wl);
  # KDE picks titlebar/taskbar icon from the matching
  # .desktop. Without it KDE fell back to the gold Wine
  # W (PC screenshots 2026-12-20). ntlayer.desktop covers
  # viewers built before the app_id change.
  local icons="$HOME/.local/share/icons/hicolor/256x256/apps"
  local apps="$HOME/.local/share/applications"
  mkdir -p "$icons" "$apps"
  cmp -s "$REPO/assets/rustytree-logo.png" "$icons/rustytree.png" \
    || cp "$REPO/assets/rustytree-logo.png" "$icons/rustytree.png"
  cat > "$apps/rustytree.desktop" <<EOF2
[Desktop Entry]
Type=Application
Name=RustyTree
Comment=Windows programs on Linux, one root
Exec=$REPO/scripts/rustytree-one-root.sh shell 3600
Icon=rustytree
Terminal=false
Categories=System;
StartupWMClass=rustytree
EOF2
  sed 's/^Name=RustyTree/Name=RustyTree\nNoDisplay=true/' \
    "$apps/rustytree.desktop" > "$apps/ntlayer.desktop"
  say "reskin host icon: rustytree.desktop + tree logo installed"
}

seed() {
  bootstrap_seed || return 1
  if [ -d "$SEED/c" ]; then
    # Hardlinks: same inode, zero extra disk, missing files only.
    # Cross-device hardlinks fail and a blind copy fallback filled
    # a 512M /tmp in testing (2026-12-20): refuse, do not fill disk.
    if [ "$(stat -c %d "$SEED/c")" != "$(stat -c %d "$ROOT/drive_c")" ] \
       && [ "${RT_ALLOW_COPY:-0}" != 1 ]; then
      say "FAIL seed and root on different filesystems: hardlink splice"
      say "needs same fs, or RT_ALLOW_COPY=1 for a real ~615M copy"
      return 1
    fi
    if [ "${RT_ALLOW_COPY:-0}" = 1 ]; then
      cp -an "$SEED/c/." "$ROOT/drive_c/" || { say "FAIL seed copy"; return 1; }
    else
      cp -aln "$SEED/c/." "$ROOT/drive_c/" || { say "FAIL seed hardlinks"; return 1; }
    fi
    say "seeded drive_c from $SEED/c (missing files only)"
    # Shim splice into already-seeded root: missing-only copy
    # keeps unshimmed advapi32 hardlink; replace destination
    # (never truncate shared inode / mutate seed).
    if [ -f "$SEED/c/Windows/system32/advapi32_real.dll" ] \
       && [ ! -f "$ROOT/drive_c/Windows/system32/advapi32_real.dll" ]; then
      cp --remove-destination "$SEED/c/Windows/system32/advapi32.dll" \
         "$ROOT/drive_c/Windows/system32/advapi32.dll"
      cp --remove-destination "$SEED/c/Windows/system32/advapi32_real.dll" \
         "$ROOT/drive_c/Windows/system32/advapi32_real.dll"
      say "advapi32 shim spliced into seeded root"
    fi
    if [ -f "$SEED/c/Program Files/Open-Shell/StartMenu.exe" ] \
       && [ ! -f "$ROOT/drive_c/Program Files/Open-Shell/StartMenu.exe" ]; then
      mkdir -p "$ROOT/drive_c/Program Files/Open-Shell/Skins"
      cp -an "$SEED/c/Program Files/Open-Shell/." \
             "$ROOT/drive_c/Program Files/Open-Shell/" 2>/dev/null || true
      say "Open-Shell spliced into seeded root"
    fi
    # Force LiberNT explorer.exe (Mikal 2026-12-21: genuine
    # Microsoft explorer opening trips him out). Missing-only
    # seeding would keep a genuine explorer already in root
    # forever; replace root copy whenever it differs from the
    # LiberNT seed, log both hashes. Never truncate shared
    # inode: --remove-destination breaks the hardlink first.
    if [ -f "$SEED/c/Windows/explorer.exe" ]; then
      local seed_hash root_hash
      seed_hash=$(sha256sum "$SEED/c/Windows/explorer.exe" | cut -d' ' -f1)
      root_hash=$(sha256sum "$ROOT/drive_c/Windows/explorer.exe" 2>/dev/null | cut -d' ' -f1)
      if [ "$seed_hash" != "$root_hash" ]; then
        cp --remove-destination "$SEED/c/Windows/explorer.exe" \
           "$ROOT/drive_c/Windows/explorer.exe"
        say "explorer.exe forced to LiberNT seed (was ${root_hash:-absent}, now $seed_hash)"
      else
        say "explorer.exe is LiberNT seed sha256=$seed_hash"
      fi
    fi
    # ATLASSERT weave: explorer SubclassWindow assert dialog
    # thread crashes in win32k paint, Ignore unclickable;
    # disable assert like ReactOS CORE-18016 source fix.
    if [ -f "$ROOT/drive_c/Windows/explorer.exe" ]; then
      python3 "$REPO/scripts/libernt-explorer-assert.py" \
        "$ROOT/drive_c/Windows/explorer.exe" \
        || say "WARN explorer-assert weave failed"
    fi
    # Linux host state snapshot for Windows tools (Mikal
    # 2026-12-21: tools honor real Linux devices/files).
    # Real sysfs/procfs of this host/container, labelled;
    # container devices are membrane, PC devices are his.
    mkdir -p "$ROOT/drive_c/RustyTree"
    # PnP backing: Linux sysfs/procfs -> Enum\ROOT registry
    # devices devmgmt.exe enumerates + linux-devices.txt.
    python3 "$REPO/scripts/linux-devices-registry.py" "$ROOT" \
      || say "WARN linux-devices registry generation failed"
    # Winlogon Shell = shell-host, not explorer.exe: ReactOS
    # explorer IsExplorerSystemShell() then false, folder
    # launches take StartWithCommandLine (CabinetWClass)
    # instead of StartWithDesktop ignoring the path.
    mkdir -p "$ROOT/registry.d"
    python3 - "$ROOT" <<'PYEOF'
import sys
root=sys.argv[1]
key=r"\Registry\Machine\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon"
val="C:\\RustyTree\\shell-host.exe"
hexsz=(val+"\0").encode("utf-16-le").hex()
with open(root+"/registry.d/07-shell.db","w") as f:
    f.write(f"{key}\t-\t1\t\n{key}\t=Shell\t1\t{hexsz}\n")
PYEOF
    mkdir -p "$ROOT/drive_c/RustyTree"
    "$MINGW" -shared -o "$ROOT/drive_c/RustyTree/rt-progress.dll" \
      "$REPO/scripts/rt-progress-dialog.c" \
      || say "WARN rt-progress compile failed: SHFileOperation progress class absent"
    # browseui cabinet COM registrations missing in seed:
    # ShellWindows {9BA05972...} (internettoolbar registers
    # cabinet window; 80040154 killed Initialize) and
    # MenuBand {5B4DAE26...}. InprocServer per Wine/ReactOS.
    # ProgressDialog {F8383852...}: SHFileOperation creates it
    # for copy/move progress; unregistered it returns
    # 80040154 and the file op aborts (shell32:shlfileop).
    # Wine registers it in browseui, but LiberNT browseui.dll
    # is a forwarder stub with no DllGetClassObject and
    # explorerframe DllGetClassObject says CLSID not supported
    # (proven run). LiberNT shell32 is the implementer, but its
    # real dialog creation crashes the host rc=139 (proven,
    # shell up or not). Seam: RustyTree rt-progress.dll answers
    # IProgressDialog no-progress; shell32 does the real file op.
    python3 - "$ROOT" <<'PYEOF'
import sys
root=sys.argv[1]
def hexsz(s): return (s+"\0").encode("utf-16-le").hex()
lines=[]
for clsid,name,dll,threading in (
  ("{9BA05972-F6A8-11CF-A442-00A0C90A8F39}","ShellWindows",
   "C:\\Windows\\system32\\shdocvw.dll","Apartment"),
  ("{5B4DAE26-B807-11D0-9815-00C04FD91972}","Menu Band",
   "C:\\Windows\\system32\\shell32.dll","Apartment"),
  ("{F8383852-FCD3-11D1-A6B9-006097DF5BD4}","Progress Dialog",
   "C:\\RustyTree\\rt-progress.dll","Apartment"),
  # TaskbarList: progress dialog reports taskbar progress;
  # explorerframe carries its registration script.
  ("{56FDF344-FD6D-11D0-958A-006097C9A090}","Task bar communication",
   "C:\\Windows\\system32\\explorerframe.dll","Apartment")):
    base=rf"\Registry\Machine\SOFTWARE\Classes\CLSID\{clsid}"
    lines.append(f"{base}\t-\t1\t")
    lines.append(f"{base}\t=\t1\t{hexsz(name)}")
    lines.append(f"{base}\\InprocServer32\t-\t1\t")
    lines.append(f"{base}\\InprocServer32\t=\t1\t{hexsz(dll)}")
    lines.append(f"{base}\\InprocServer32\t=ThreadingModel\t1\t{hexsz(threading)}")
with open(root+"/registry.d/08-cabinet-com.db","w") as f:
    f.write("\n".join(lines)+"\n")
PYEOF
    # Weave ntdll!RtlReleasePath into the seeded copy (LiberNT
    # lacks it; blocks kernel32_test snap). Breaks hardlink to
    # seed via atomic replace; seed never mutated. Idempotent.
    if [ -f "$ROOT/drive_c/Windows/system32/ntdll.dll" ]; then
      python3 "$REPO/scripts/libernt-ntdll-rtlreleasepath.py" \
        "$ROOT/drive_c/Windows/system32/ntdll.dll" \
        || say "WARN rtlreleasepath weave failed"
    fi
    reskin
    # Sysroot-level wires beside c/: win32k.syms (read-only,
    # hardlink) + hives/registry state (copied missing-only so
    # one-root writes never mutate the seed scratch). Without
    # these ntlayer dies 0xd0000144 before any window (proven
    # 2026-12-20: control sysroot painted, bare root crashed).
    [ -f "$SEED/win32k.syms" ] && [ ! -e "$ROOT/win32k.syms" ] \
      && ln "$SEED/win32k.syms" "$ROOT/win32k.syms" 2>/dev/null \
      || cp -an "$SEED/win32k.syms" "$ROOT/" 2>/dev/null || true
    for d in hives registry.d dosdevices; do
      [ -d "$SEED/$d" ] && { mkdir -p "$ROOT/$d"; cp -an "$SEED/$d/." "$ROOT/$d/" 2>/dev/null || true; }
    done
    for f in registry.db .nekont-image; do
      [ -f "$SEED/$f" ] && cp -an "$SEED/$f" "$ROOT/" 2>/dev/null || true
    done
  else
    say "FAIL no seed sysroot at $SEED: apps absent, no window possible"
    return 1
  fi
  [ -f "$ROOT/drive_c/Windows/system32/ntdll.dll" ] \
    || { say "FAIL seeded root has no system32/ntdll.dll"; return 1; }
  # One registry: Wine writes *.reg at prefix root; registry/
  # links to those same files, LiberNT config hive dir linked too.
  for r in system.reg user.reg userdef.reg; do
    [ -f "$ROOT/$r" ] && [ ! -e "$ROOT/registry/$r" ] \
      && ln -s "../$r" "$ROOT/registry/$r"
  done
  if [ -d "$ROOT/drive_c/Windows/system32/config" ] && [ ! -e "$ROOT/registry/config" ]; then
    ln -s ../drive_c/Windows/system32/config "$ROOT/registry/config"
  fi
  mkdir -p "$ROOT/drive_c/users/mikal"
  # Start Menu profile folders (menu items source). LiberNT
  # session user resolves to Default today; seed both, one
  # profile shape, missing-only, nothing overwritten.
  for u in mikal Default Public; do
    mkdir -p "$ROOT/drive_c/users/$u/AppData/Roaming/Microsoft/Windows/Start Menu/Programs" \
             "$ROOT/drive_c/users/$u/Desktop" \
             "$ROOT/drive_c/users/$u/Documents"
  done
  mkdir -p "$ROOT/drive_c/ProgramData/Microsoft/Windows/Start Menu/Programs"
  # Real items in every profile Open-Shell may enumerate
  # (session user is Default today) + common ProgramData.
  for sm in "$ROOT/drive_c/ProgramData/Microsoft/Windows/Start Menu/Programs" \
            "$ROOT/drive_c/users/mikal/AppData/Roaming/Microsoft/Windows/Start Menu/Programs" \
            "$ROOT/drive_c/users/Default/AppData/Roaming/Microsoft/Windows/Start Menu/Programs" \
            "$ROOT/drive_c/users/Public/AppData/Roaming/Microsoft/Windows/Start Menu/Programs"; do
    mkdir -p "$sm"
    [ -f "$sm/Notepad.url" ] || printf '[InternetShortcut]\r\nURL=file:///C:/Windows/system32/notepad.exe\r\n' > "$sm/Notepad.url"
    [ -f "$sm/Task Manager.url" ] || printf '[InternetShortcut]\r\nURL=file:///C:/Windows/system32/taskmgr.exe\r\n' > "$sm/Task Manager.url"
    [ -f "$sm/Calculator.url" ] || printf '[InternetShortcut]\r\nURL=file:///C:/Windows/system32/calc.exe\r\n' > "$sm/Calculator.url"
  done
}

# --- hash stamp: rebuild only when donor source changed ---
# Stale-binary trap (code review 2026-12-20): building only when
# binary missing tests old code and lies. Stamp = source hash.
src_hash() {
  # Every donor source that can change ntlayer behavior, not
  # four named files: a changed .inc must invalidate stamp.
  (cd "$REPO/donors/code/nekont" && find . -type f \
     \( -name '*.c' -o -name '*.h' -o -name '*.inc' -o -name 'build.sh' \) \
     -print0 | sort -z | xargs -0 sha256sum) | sha256sum | cut -d' ' -f1
}
# Viewer: ntlayer execs ./ntview-wl beside itself (ntk.inc).
# Rebuild that skipped viewer = shell runs, no window on KDE
# Wayland (PC test 2026-12-20). Build it with every ntlayer.
build_viewer() {
  (cd "$ROOT/bin" \
    && P=$(pkg-config --variable=pkgdatadir wayland-protocols 2>/dev/null) \
    && [ -n "$P" ] && [ -d "$P/stable/xdg-shell" ] \
    && for spec in stable/xdg-shell/xdg-shell:xdg-shell stable/viewporter/viewporter:viewporter stable/presentation-time/presentation-time:presentation-time stable/linux-dmabuf/linux-dmabuf-v1:linux-dmabuf-v1 unstable/xdg-decoration/xdg-decoration-unstable-v1:xdg-decoration staging/xdg-activation/xdg-activation-v1:xdg-activation-v1 unstable/relative-pointer/relative-pointer-unstable-v1:relative-pointer unstable/pointer-constraints/pointer-constraints-unstable-v1:pointer-constraints; do \
         xml="$P/${spec%%:*}.xml"; name=${spec##*:}; \
         wayland-scanner client-header "$xml" "$name-client.h"; \
         wayland-scanner private-code "$xml" "$name-code.c"; done \
    && gcc -O2 -w -Wno-incompatible-pointer-types -o ntview-wl.tmp \
         ntview-wl.c ./*-code.c -lwayland-client -lpthread \
    && mv ntview-wl.tmp ntview-wl) \
    || { say "FAIL ntview-wl build: no window possible"
         say "  Fedora: sudo dnf install wayland-devel wayland-protocols-devel"
         return 1; }
}
stamp_check() {
  local h; h=$(src_hash); local stamp="$ROOT/.stamps/ntlayer.sha"
  # NOTE (2026-12-21): no stamp trust for $NEKONT_BIN scratch
  # binary (~/.nekont-build): stamp describes root/bin build,
  # scratch binary can be stale (seat wire alternating
  # PASS/FAIL root cause). Only root/bin stamp match skips.
  # Direct binary required in stamp match when its gen deps
  # exist now (deps installed after first build must rebuild).
  local direct_deps=0
  python3 -c 'import pyparsing' 2>/dev/null \
    && [ -f /usr/share/vulkan/registry/vk.xml ] \
    && [ -f /usr/share/vulkan/registry/base_generator.py ] && direct_deps=1
  if [ -x "$ROOT/bin/ntlayer" ] && [ -x "$ROOT/bin/ntview-wl" ] \
     && { [ "$direct_deps" = 0 ] || [ -x "$ROOT/bin/ntlayer-direct" ]; } \
     && [ -f "$stamp" ] && [ "$(cat "$stamp")" = "$h" ]; then
    NEKONT_BIN="$ROOT/bin"
    say "ntlayer+viewer stamp match ${h:0:12} in root/bin: rebuild skipped"; return 0
  fi
  # No mtime adoption: newer binary can still be built from
  # different source. Hash mismatch rebuilds (or fails closed).
  if [ "${RT_NO_BUILD:-0}" = 1 ]; then
    say "FAIL ntlayer stale/missing and RT_NO_BUILD=1 (hash $h)"; return 1
  fi
  say "ntlayer source changed: rebuilding into $ROOT/bin"
  mkdir -p "$ROOT/bin"; cp -a --no-preserve=ownership \
    "$REPO/donors/code/nekont/." "$ROOT/bin/"
  # Build BOTH ntlayer and ntlayer-direct from same stamped
  # source: avgpu leg must not run stale direct binary.
  # Direct gen needs pyparsing + vk.xml: precheck, one clean
  # line + exact install command, no traceback wall (PC test).
  local direct_ok=1
  python3 -c 'import pyparsing' 2>/dev/null || direct_ok=0
  [ -f /usr/share/vulkan/registry/vk.xml ] || direct_ok=0
  [ -f /usr/share/vulkan/registry/base_generator.py ] || direct_ok=0
  if [ "$direct_ok" = 1 ]; then
    (cd "$ROOT/bin" && sed -i 's/si_code != TRAP_PERF/si_code != 6/' ntlayer.c \
      && ./tools/wowbench/build-nekont.sh "$ROOT/bin") \
      || { say "FAIL direct ntlayer rebuild"; return 1; }
  else
    say "direct build skipped: pyparsing/vulkan registry missing (avgpu direct leg off)"
    say "  Fedora: sudo dnf install python3-pyparsing vulkan-headers"
    (cd "$ROOT/bin" && sed -i 's/si_code != TRAP_PERF/si_code != 6/' ntlayer.c \
      && ./third_party/libernt-cmlib/build.sh "$PWD/cmlib.o" \
      && gcc -O1 -g -w -static -no-pie -Wl,-Ttext-segment=0x7b000000 \
           -o ntlayer.tmp ntlayer.c cmlib.o && mv ntlayer.tmp ntlayer) \
      || { say "FAIL ntlayer rebuild"; return 1; }
  fi
  build_viewer || return 1
  NEKONT_BIN="$ROOT/bin"; echo "$h" > "$stamp"
  say "ntlayer rebuilt, stamp ${h:0:12}"
}

print_env() {
  cat <<EOF
export RUSTYTREE_ROOT="$ROOT"
export WINEPREFIX="$ROOT"
export LIBERNT_SYSROOT="$ROOT"
export SYSROOT="$ROOT"
export NT_W32K_SESSION=1
export RUSTYTREE_SESSION_ID="$RUSTYTREE_SESSION_ID"
export RUSTYTREE_CROSSING_SOCK="$ROOT/session/clean.sock"
export RUSTYTREE_GUEST_FRAMES="$ROOT/session/frames"
export NT_AVGPU=1 NT_GPU=1 NT_WIN32K=1 NT_PRESENT=1 NT_SESSION=1 NT_SCREEN=$NT_SCREEN NT_WLFULLSCREEN=$NT_WLFULLSCREEN NT_VIEW_DESKTOP=$NT_VIEW_DESKTOP
EOF
  [ -f "$ROOT/session/monitor.env" ] && cat "$ROOT/session/monitor.env"
}

# --- actual wire: NK authority (clean bridge) answer consumed ---
# Bridge socket lives in session/; monitor answer is parsed and
# spliced into session/monitor.env, which env/run/shell export
# to Wine (RUSTYTREE_WIN32K_CLEAN_MONITORS) and LiberNT side.
probe() {
  local bin="$REPO/target/debug/rt-clean-bridge"
  [ -x "$bin" ] || (cd "$REPO" && cargo build --bin rt-clean-bridge) \
    || { say "FAIL rt-clean-bridge build"; return 1; }
  local sock="$ROOT/session/clean.sock"
  rm -f "$sock" "$sock.client"
  RUSTYTREE_WIN32K_ROUTE=clean \
  RUSTYTREE_DISPLAY_MONITORS="${RT_GEOMETRY:-1280x800}+0+0" \
    "$bin" "$sock" >"$ROOT/session/clean-bridge.log" 2>&1 &
  local pid=$!; sleep 1
  local out
  out=$(python3 "$REPO/scripts/win32k-crossing-client.py" "$sock" 1 2>&1) \
    || { echo "$out"; kill $pid 2>/dev/null; say "FAIL NK probe"; return 1; }
  echo "$out" | tee "$ROOT/session/probe.log"
  local mon; mon=$(echo "$out" | awk '/^MONITOR/{print $4-$2"x"$5-$3; exit}')
  { echo "export RUSTYTREE_WIN32K_CLEAN_MONITORS=\"${mon}+0+0\""
    echo "export RUSTYTREE_DISPLAY_MONITORS=\"${mon}+0+0\""; } \
    > "$ROOT/session/monitor.env"
  say "NK monitor answer spliced: $mon -> session/monitor.env"
  grep -E 'served=' "$ROOT/session/clean-bridge.log" | tail -1 || true
  kill $pid 2>/dev/null || true
}

# --- seat wire: rt-google-glue seat answers this session ---
# Same shape as probe() above: socket service in session/,
# answer spliced into session/seat.env, exported to the shell
# session as NTENV_RT_SEAT_* (shell-host logs what it got).
# Questions carry real session state (NT_W32K_SESSION,
# RUSTYTREE_SESSION_ID); answers labeled [google:...] /
# [existing:...] by the seat itself. Google code untouched;
# seat is glue around it. Membrane, not heart-backed.
seat_probe() {
  local bin="$REPO/rt-google-glue/target/release/rt-google-glue"
  export PATH="$HOME/.cargo/bin:$PATH"
  (cd "$REPO/rt-google-glue" && cargo build --release >/dev/null 2>&1) \
    || { say "FAIL rt-google-glue build"; return 1; }
  local sock="$ROOT/session/seat.sock"
  rm -f "$sock"
  "$bin" serve "$sock" >"$ROOT/session/seat-serve.log" 2>&1 &
  local pid=$!
  for _ in $(seq 1 50); do [ -S "$sock" ] && break; sleep 0.1; done
  [ -S "$sock" ] || { kill $pid 2>/dev/null; say "FAIL seat socket never appeared"; return 1; }
  { echo "[seat] session=$NT_W32K_SESSION id=$RUSTYTREE_SESSION_ID root=$ROOT"
    "$bin" client "$sock" apiset api-ms-win-core-file-l1-1-0.dll
    "$bin" client "$sock" object '\GLOBAL??\RustyTree0'
    "$bin" client "$sock" alpc "session-$RUSTYTREE_SESSION_ID"
    "$bin" client "$sock" stats ""
    "$bin" client "$sock" shutdown ""
  } >"$ROOT/session/seat.log" 2>&1
  wait $pid 2>/dev/null || true
  cat "$ROOT/session/seat.log"
  local api src
  api=$(sed -n 's/.*apiset.*result=Some("\([^"]*\)").*/\1/p' "$ROOT/session/seat.log" | head -1)
  src=$(sed -n 's/.*source=\([^ ]*\).*kernelbase.*/\1/p' "$ROOT/session/seat.log" | head -1)
  if [ "$api" != "kernelbase.dll" ]; then
    say "FAIL seat apiset answer: '${api:-none}' (want kernelbase.dll)"
    return 1
  fi
  { echo "export RUSTYTREE_SEAT_SOCK=\"$sock\""
    echo "export RT_SEAT_APISET=\"$api\""
    echo "export RT_SEAT_SOURCE=\"${src:-unknown}\""
  } > "$ROOT/session/seat.env"
  say "seat answer spliced: apiset=$api source=${src:-unknown} -> session/seat.env"
}

wayland_up() {
  if [ -n "${WAYLAND_DISPLAY:-}" ] && [ -S "${XDG_RUNTIME_DIR:-/nonexistent}/$WAYLAND_DISPLAY" ]; then
    say "using existing Wayland $WAYLAND_DISPLAY"; return 0
  fi
  if command -v sway >/dev/null; then
    export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/tmp/xdg-rt-oneroot}
    mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
    if [ ! -S "$XDG_RUNTIME_DIR/wayland-1" ]; then
      # Desktop bigger than the 1280x720 RustyTree window so
      # acceptance frames prove windowed (frame/titlebar/
      # close box inside a larger desktop), not fullscreen.
      printf 'output * resolution 1600x900 bg #202830 solid_color\nbar { mode hide }\n' \
        > "$ROOT/shots/sway.conf"
      WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 \
        sway --unsupported-gpu -c "$ROOT/shots/sway.conf" \
        >"$ROOT/shots/sway.log" 2>&1 &
      sleep 3
      # Multi-mode display (dxgi mode-switch leg): single-mode
      # output makes mode enumeration/switch fail by construction.
      # Add custom modes headless output accepts; log what stuck.
      if command -v swaymsg >/dev/null; then
        local sock; sock=$(ls "$XDG_RUNTIME_DIR"/sway-ipc.*.sock 2>/dev/null | head -1)
        for m in 800x600 1024x768 1280x720 1600x900; do
          swaymsg -s "$sock" "output * mode --custom ${m}@60Hz" >/dev/null 2>&1 || true
        done
        swaymsg -s "$sock" "output * mode 1600x900" >/dev/null 2>&1 || true
        swaymsg -s "$sock" -t get_outputs > "$ROOT/shots/sway-outputs.json" 2>/dev/null || true
        say "sway current_mode: $(grep -A2 '"current_mode"' "$ROOT/shots/sway-outputs.json" 2>/dev/null | tr -d ' \n') (headless modes list empty, custom switch proven separately)"
      fi
    fi
    export WAYLAND_DISPLAY=wayland-1; say "headless sway up"; return 0
  fi
  say "no Wayland/sway: log-only run"; return 1
}

# run <win-path> [secs] [extra args...]: LiberNT app from one root
run_app() {
  local prog=$1 secs=${2:-20}; shift 2 2>/dev/null || shift $#
  stamp_check || return 1
  # Loud gates: silent no-window is the PC failure being fixed.
  [ -f "$ROOT/drive_c/Windows/system32/ntdll.dll" ] \
    || { say "FAIL no system32 in root: seed bootstrap broken"; return 1; }
  [ -x "$NEKONT_BIN/ntview-wl" ] \
    || { say "FAIL no ntview-wl beside ntlayer in $NEKONT_BIN: no window possible"; return 1; }
  wayland_up || true
  [ -f "$ROOT/session/monitor.env" ] && . "$ROOT/session/monitor.env"
  local name; name=$(echo "$prog" | tr '\\' '/' | xargs basename | sed 's/\.exe$//' | tr 'A-Z' 'a-z')
  say "run $prog from root=$ROOT session=$NT_W32K_SESSION"
  (cd "$NEKONT_BIN" && NT_WIN32K=1 NT_W32K_SESSION=1 NT_PRESENT=1 \
     WINEPREFIX="$ROOT" timeout "$secs" ./ntlayer "$ROOT" "$prog" "$@" \
     >"$ROOT/shots/$name.log" 2>&1 &)
  sleep 12
  if command -v grim >/dev/null && [ -n "${WAYLAND_DISPLAY:-}" ]; then
    grim "$ROOT/shots/$name.png" 2>/dev/null \
      && say "screenshot $ROOT/shots/$name.png" || say "grim failed, log only"
  fi
  grep -Ei 'fatal|failed to snap' "$ROOT/shots/$name.log" | head -3 || true
  sleep $((secs > 12 ? secs - 12 + 2 : 2))
  say "log tail:"; tail -5 "$ROOT/shots/$name.log" || true
}

# Glue host compiled from repo source into the one root
# itself, tree logo as its icon resource (reskin order
# 2026-12-20; windres absent = plain compile, named).
build_shell_host() {
  local exe=$1 res=""
  local windres=${MINGW%gcc}windres
  if command -v "$windres" >/dev/null; then
    (cd "$REPO" && "$windres" scripts/libernt-shell-host.rc \
       -O coff -o "$ROOT/shots/shell-host-res.o") \
      && res="$ROOT/shots/shell-host-res.o" \
      || say "WARN shell-host icon resource failed"
  else
    say "WARN $windres absent: shell-host icon resource skipped"
  fi
  "$MINGW" -O1 -o "$exe.tmp" \
    "$REPO/scripts/libernt-shell-host.c" $res \
    -lgdi32 -luser32 -lshell32 -lole32 -ladvapi32 -lshlwapi -luuid \
    && mv "$exe.tmp" "$exe"
}

shell_host() {
  local secs=${1:-25}
  local exe="$ROOT/drive_c/RustyTree/shell-host.exe"
  mkdir -p "$ROOT/drive_c/RustyTree"
  # Glue host compiled from repo source into the one root itself.
  build_shell_host "$exe" || { say "FAIL shell-host compile"; return 1; }
  say "shell-host.exe spliced into drive_c/RustyTree"
  run_app 'C:\RustyTree\shell-host.exe' "$secs"
}

avgpu() {
  local prog=${1:-present_probe.exe}
  stamp_check || return 1
  # avgpu pieces (probe/umd/nekovk) live in scratch sysroot, not
  # donor bootstrap: splice missing-only from NEKONT_BIN sysroot
  # when present; absent = named FAIL leg, never fake PASS.
  for f in "$prog" Windows/system32/avgpu_umd.dll Windows/system32/nekovk.dll; do
    [ -f "$ROOT/drive_c/$f" ] || [ ! -f "$NEKONT_BIN/sysroot/c/$f" ] \
      || { mkdir -p "$ROOT/drive_c/$(dirname "$f")"
           cp -n "$NEKONT_BIN/sysroot/c/$f" "$ROOT/drive_c/$f"
           say "avgpu piece spliced: $f"; }
  done
  [ -f "$ROOT/drive_c/$prog" ] \
    || say "WARN avgpu probe $prog absent in root and $NEKONT_BIN/sysroot"
  wayland_up || true
  local icd=${VK_ICD_FILENAMES:-/usr/share/vulkan/icd.d/lvp_icd.json}
  say "avgpu $prog SYSROOT=$ROOT icd=$icd"
  if [ -x "$NEKONT_BIN/ntlayer-direct" ]; then
    (cd "$NEKONT_BIN" && SYSROOT="$ROOT" VK_ICD_FILENAMES="$icd" \
       "$REPO/scripts/avgpu-direct-dxg.sh" "$prog") \
      2>&1 | tee "$ROOT/shots/avgpu.log"
  else
    say "ntlayer-direct absent in stamped bin: static avgpu gate test (labelled)"
    (cd "$NEKONT_BIN" && SYSROOT="$ROOT" VK_ICD_FILENAMES="$icd" \
       NT_GPU=1 NT_AVGPU=1 NT_WIN32K=1 NT_W32K_SESSION=1 NT_PRESENT=1 \
       NT_DXGLOG=1 timeout 60 ./ntlayer "$ROOT" "C:\\$prog") \
      2>&1 | tee "$ROOT/shots/avgpu.log" || true
  fi
}

# acceptance: Mikal 2026-12-20 "Right means it has the Vulkan
# drivers and the LiberNT shit and it opens the fucking shell
# and stuff. Literally" — all three legs, ONE run, one root:
# shell host alive + LiberNT System32 Notepad paints + avgpu/
# direct Vulkan route, screenshot while shell+app are up.
# Menu missing = INCOMPLETE named plainly, never "finished".
# Container Lavapipe dummy GPU labelled; GTX 1060 is PC later.
# Do not tell Mikal to test until fully wired proven here.
menu_region_colors() {
  local f="$ROOT/shots/menu-region.png"
  [ -f "$f" ] || { echo NA; return; }
  local c
  c=$(python3 -c 'import sys;from PIL import Image;print(len(set(Image.open(sys.argv[1]).convert("RGB").getdata())))' "$f" 2>/dev/null) \
    && { echo "$c"; return; }
  if command -v convert >/dev/null; then
    c=$(convert "$f" -format '%k' info: 2>/dev/null) && { echo "$c"; return; }
  fi
  echo NA
}

acceptance() {
  # Kill leftover ntlayer children from prior runs: they keep
  # writing unimpl lines into this run's logs and race the seat.
  pkill -f "$ROOT/bin/ntlayer" 2>/dev/null || true
  pkill -f "ntlayer $ROOT" 2>/dev/null || true
  sleep 1
  stamp_check || return 1
  wayland_up || true
  probe || say "NK probe leg failed (continuing, verdict will show)"
  [ -f "$ROOT/session/monitor.env" ] && . "$ROOT/session/monitor.env"
  # Seat leg: session asks rt-google-glue seat over
  # session/seat.sock; answer rides NTENV_ into shell-host,
  # which logs it. Failure named in verdict, never hidden.
  local seat=FAIL
  if seat_probe; then seat=PASS; fi
  [ -f "$ROOT/session/seat.env" ] && . "$ROOT/session/seat.env"
  # Trap-path seat wire (2026-12-21): RT_SEAT_TRAP=1 keeps a seat
  # serving during shell/notepad and passes NT_SEAT_SOCK to ntlayer,
  # whose dispatch asks the seat on ST_NOTIMPL candidates
  # (NtPowerInformation, NtQueryInformationToken). Default OFF:
  # ntlayer behavior unchanged. Membrane.
  local seat_trap_pid="" seat_sock_env=""
  if [ "${RT_SEAT_TRAP:-0}" = 1 ]; then
    local sbin="$REPO/rt-google-glue/target/release/rt-google-glue"
    rm -f "$ROOT/session/seat.sock"
    "$sbin" serve "$ROOT/session/seat.sock" \
      >"$ROOT/session/seat-trap-serve.log" 2>&1 &
    seat_trap_pid=$!
    for _ in $(seq 1 50); do [ -S "$ROOT/session/seat.sock" ] && break; sleep 0.1; done
    if [ -S "$ROOT/session/seat.sock" ]; then
      seat_sock_env="$ROOT/session/seat.sock"
      say "seat trap wire ON: NT_SEAT_SOCK=$seat_sock_env pid=$seat_trap_pid"
    else
      say "FAIL seat trap socket never appeared"; kill $seat_trap_pid 2>/dev/null; seat_trap_pid=""
    fi
  fi
  local exe="$ROOT/drive_c/RustyTree/shell-host.exe"
  mkdir -p "$ROOT/drive_c/RustyTree"
  build_shell_host "$exe" || { say "FAIL shell-host compile"; return 1; }
  say "acceptance run root=$ROOT session=$NT_W32K_SESSION"
  (cd "$NEKONT_BIN" && NT_WIN32K=1 NT_W32K_SESSION=1 NT_PRESENT=1 \
     NT_SEAT_SOCK="$seat_sock_env" \
     NTENV_RT_SEAT_TRAP="${RT_SEAT_TRAP:-0}" \
     NTENV_RT_SEAT_APISET="${RT_SEAT_APISET:-}" \
     NTENV_RT_SEAT_SOURCE="${RT_SEAT_SOURCE:-}" \
     WINEPREFIX="$ROOT" timeout 60 ./ntlayer "$ROOT" \
     'C:\RustyTree\shell-host.exe' >"$ROOT/shots/accept-shell.log" 2>&1 &)
  sleep 10
  # Menu auto-opens at 6s and closes on focus loss: capture
  # menu frame BEFORE Notepad steals foreground.
  if command -v grim >/dev/null && [ -n "${WAYLAND_DISPLAY:-}" ]; then
    grim "$ROOT/shots/acceptance-menu.png" 2>/dev/null \
      && say "screenshot $ROOT/shots/acceptance-menu.png" || say "grim menu failed"
  fi
  (cd "$NEKONT_BIN" && NT_WIN32K=1 NT_W32K_SESSION=1 NT_PRESENT=1 \
     NT_SEAT_SOCK="$seat_sock_env" \
     WINEPREFIX="$ROOT" timeout 50 ./ntlayer "$ROOT" \
     'C:\Windows\system32\notepad.exe' >"$ROOT/shots/accept-notepad.log" 2>&1 &)
  sleep 12
  if command -v grim >/dev/null && [ -n "${WAYLAND_DISPLAY:-}" ]; then
    grim "$ROOT/shots/acceptance.png" 2>/dev/null \
      && say "screenshot $ROOT/shots/acceptance.png" || say "grim failed"
  fi
  # Vulkan leg while shell+notepad still alive, same root.
  avgpu present_probe.exe >"$ROOT/shots/accept-avgpu.out" 2>&1 || true
  if command -v grim >/dev/null && [ -n "${WAYLAND_DISPLAY:-}" ]; then
    grim "$ROOT/shots/acceptance-after-vulkan.png" 2>/dev/null || true
  fi
  # Pixel differential: menu region (left 400px below header)
  # distinct colors + non-black count, membrane evidence.
  if [ -f "$ROOT/shots/acceptance-menu.png" ]; then
    # Crop menu region (left 40%, below 45% height). PIL first,
    # ImageMagick fallback (2026-12-21: PIL absent in container
    # made colors NA and menu leg falsely HWND_ONLY while the
    # frame held 5127 colors in region).
    rm -f "$ROOT/shots/menu-region.png"
    python3 - "$ROOT/shots/acceptance-menu.png" "$ROOT/shots/menu-region.png" <<'PYEOF' 2>/dev/null || true
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
w, h = im.size
im.crop((0, int(h*0.45), int(w*0.40), h)).save(sys.argv[2])
PYEOF
    if [ ! -f "$ROOT/shots/menu-region.png" ] && command -v convert >/dev/null; then
      local mw mh
      read mw mh <<<"$(identify -format '%w %h' "$ROOT/shots/acceptance-menu.png" 2>/dev/null)"
      [ -n "${mw:-}" ] && convert "$ROOT/shots/acceptance-menu.png" \
        -crop "$((mw*40/100))x$((mh-mh*45/100))+0+$((mh*45/100))" +repage \
        "$ROOT/shots/menu-region.png" 2>/dev/null || true
    fi
    say "menu-region colors: $(menu_region_colors)"
  fi
  # devmgmt adapter identity (cheap, informational):
  # Display adapters node vs avgpu adapter in same root.
  (cd "$NEKONT_BIN" && NT_WIN32K=1 NT_W32K_SESSION=1 NT_PRESENT=1 \
     WINEPREFIX="$ROOT" timeout 25 ./ntlayer "$ROOT" \
     'C:\Windows\system32\devmgmt.exe' >"$ROOT/shots/accept-devmgmt.log" 2>&1 &)
  sleep 12
  if command -v grim >/dev/null && [ -n "${WAYLAND_DISPLAY:-}" ]; then
    grim "$ROOT/shots/acceptance-devmgmt.png" 2>/dev/null || true
    say "screenshot $ROOT/shots/acceptance-devmgmt.png"
  fi
  grep -a 'EnumAdapters2\|QueryAdapterInfo type=15\|route: direct' \
    "$ROOT/shots/avgpu.log" | head -3 || true
  local vulkan=FAIL libernt=FAIL shell=FAIL menu=MISSING
  grep -aq 'route: direct driver' "$ROOT/shots/avgpu.log" \
    && grep -aq 'device ready' "$ROOT/shots/avgpu.log" && vulkan=PASS
  grep -aq 'NtUserCreateWindowEx' "$ROOT/shots/accept-notepad.log" && libernt=PASS
  grep -aq 'NtUserCreateWindowEx' "$ROOT/shots/accept-shell.log" && shell=PASS
  grep -aq 'ToggleStartMenu(-1,FALSE) menu hwnd = [1-9]' \
      "$ROOT/shots/accept-shell.log" \
    && grep -aq 'FindWindow OpenShell.CMenuContainer = [1-9]' \
      "$ROOT/shots/accept-shell.log" && menu=HWND_ONLY
  # Pixel rule: menu PASS only when menu rect height >=200
  # (items, not 74px header) in the acceptance run log.
  local mtop mbot
  mtop=$(grep -a 'menu rect top =' "$ROOT/shots/accept-shell.log" | head -1 | sed 's/.*= \(-\?[0-9]*\).*/\1/')
  mbot=$(grep -a 'menu rect bottom =' "$ROOT/shots/accept-shell.log" | head -1 | sed 's/.*= \(-\?[0-9]*\).*/\1/')
  local mcolors=0
  mcolors=$(menu_region_colors); [ "$mcolors" = NA ] && mcolors=0
  if [ -n "$mtop" ] && [ -n "$mbot" ] && [ $((mbot - mtop)) -ge 200 ] \
     && [ "${mcolors:-0}" -gt 500 ]; then
    menu=PASS
    say "menu rect height: $((mbot - mtop))px"
  fi
  grep -a '\[shell-host\]' "$ROOT/shots/accept-shell.log" | tail -12 || true
  say "LEG Vulkan(avgpu direct, Lavapipe dummy): $vulkan"
  say "LEG LiberNT(System32 Notepad paints): $libernt"
  say "LEG Shell(Progman+Shell_TrayWnd paints): $shell"
  say "LEG StartMenu menu paints: $menu (NT_SESSION=$NT_SESSION, in-process DLL splice)"
  # Seat leg passes only if the running shell session itself
  # logged the seat's answer from its environment.
  if [ "$seat" = PASS ] && grep -aq 'seat answer apiset=kernelbase.dll' \
       "$ROOT/shots/accept-shell.log"; then
    say "LEG Seat(session asked seat, shell logged answer): PASS"
  else
    seat=FAIL
    say "LEG Seat(session asked seat, shell logged answer): FAIL"
  fi
  # Trap-path leg: only judged when RT_SEAT_TRAP=1. PASS needs a
  # dispatch->seat->answer log line from inside ntlayer dispatch.
  if [ "${RT_SEAT_TRAP:-0}" = 1 ]; then
    # Candidate services (power/token) fire late from the shell
    # session, sometimes after the other legs verdict; keep the
    # seat alive and wait for dispatch lines before judging.
    for _ in $(seq 1 30); do
      grep -aq '\[seat\] dispatch .* -> seat source=' \
        "$ROOT/shots/accept-shell.log" && break
      sleep 1
    done
    grep -ah '\[seat\] dispatch' "$ROOT/shots/accept-shell.log" \
      "$ROOT/shots/accept-notepad.log" 2>/dev/null | head -6 || true
    if grep -aq '\[seat\] dispatch .* -> seat source=' \
         "$ROOT/shots/accept-shell.log" \
       || grep -aq '\[seat\] dispatch .* -> seat source=' \
         "$ROOT/shots/accept-notepad.log"; then
      say "LEG SeatTrap(ntlayer dispatch asked seat, labeled answer used): PASS"
    else
      say "LEG SeatTrap(ntlayer dispatch asked seat, labeled answer used): FAIL"
      seat=FAIL
    fi
    if [ -n "$seat_trap_pid" ]; then
      "$REPO/rt-google-glue/target/release/rt-google-glue" client \
        "$ROOT/session/seat.sock" stats "" || true
      "$REPO/rt-google-glue/target/release/rt-google-glue" client \
        "$ROOT/session/seat.sock" shutdown "" || true
      wait $seat_trap_pid 2>/dev/null || true
    fi
  fi
  local rc=1
  if [ "$vulkan" = PASS ] && [ "$libernt" = PASS ] && [ "$shell" = PASS ] \
     && [ "$menu" = PASS ] && [ "$seat" = PASS ]; then
    say "ACCEPTANCE: COMPLETE (membrane, not heart-backed)"; rc=0
  else
    say "ACCEPTANCE: INCOMPLETE — not finished, do not ask Mikal to test"
  fi
  pkill -f "ntlayer $ROOT" 2>/dev/null || true
  sleep 2
  return $rc
}

icons() {
  stamp_check || return 1
  wayland_up || true
  local exe="$ROOT/drive_c/RustyTree/shell-host.exe"
  mkdir -p "$ROOT/drive_c/RustyTree"
  build_shell_host "$exe" || { say "FAIL shell-host compile"; return 1; }
  say "icons test windowed black desktop, no auto menu"
  (cd "$NEKONT_BIN" && NT_WIN32K=1 NT_W32K_SESSION=1 NT_PRESENT=1 \
     NTENV_RT_NO_AUTO_MENU=1 NTENV_RT_ICON_TEST=1 \
     WINEPREFIX="$ROOT" timeout 35 ./ntlayer "$ROOT" \
     'C:\RustyTree\shell-host.exe' >"$ROOT/shots/icons.log" 2>&1 &)
  sleep 11
  command -v grim >/dev/null && [ -n "${WAYLAND_DISPLAY:-}" ] \
    && grim "$ROOT/shots/icons-context.png" 2>/dev/null \
    && say "screenshot $ROOT/shots/icons-context.png"
  sleep 8
  command -v grim >/dev/null && [ -n "${WAYLAND_DISPLAY:-}" ] \
    && grim "$ROOT/shots/icons-launch.png" 2>/dev/null \
    && say "screenshot $ROOT/shots/icons-launch.png"
  grep -a 'desktop icon\|icon test' "$ROOT/shots/icons.log" | tail -30 || true
  if [ -f "$ROOT/shots/icons-context.png" ] && command -v identify >/dev/null; then
    say "icons-context colors: $(identify -format %k "$ROOT/shots/icons-context.png")"
    say "icons-context mean: $(identify -format %[fx:mean] "$ROOT/shots/icons-context.png")"
  fi
  local rc=1
  if grep -aq 'desktop icon selected' "$ROOT/shots/icons.log" \
     && grep -aq 'desktop icon drag start' "$ROOT/shots/icons.log" \
     && grep -aq 'desktop icon context menu' "$ROOT/shots/icons.log" \
     && grep -aq 'desktop icon ShellExecute result' "$ROOT/shots/icons.log"; then
    say "ICONS: PASS (membrane)"; rc=0
  else
    say "ICONS: INCOMPLETE — see $ROOT/shots/icons.log"
  fi
  pkill -f "ntlayer $ROOT" 2>/dev/null || true
  return $rc
}

folder() {
  stamp_check || return 1
  wayland_up || true
  local exe="$ROOT/drive_c/RustyTree/shell-host.exe"
  mkdir -p "$ROOT/drive_c/RustyTree"
  build_shell_host "$exe" || { say "FAIL shell-host compile"; return 1; }
  say "folder test: dblclick Home, then Documents row, no auto menu"
  (cd "$NEKONT_BIN" && NT_WIN32K=1 NT_W32K_SESSION=1 NT_PRESENT=1 \
     NTENV_RT_NO_AUTO_MENU=1 NTENV_RT_FOLDER_TEST=1 \
     WINEPREFIX="$ROOT" timeout 35 ./ntlayer "$ROOT" \
     'C:\\RustyTree\\shell-host.exe' >"$ROOT/shots/folder.log" 2>&1 &)
  sleep 8
  command -v grim >/dev/null && [ -n "${WAYLAND_DISPLAY:-}" ] \
    && grim "$ROOT/shots/folder-home.png" 2>/dev/null \
    && say "screenshot $ROOT/shots/folder-home.png"
  sleep 7
  command -v grim >/dev/null && [ -n "${WAYLAND_DISPLAY:-}" ] \
    && grim "$ROOT/shots/folder-documents.png" 2>/dev/null \
    && say "screenshot $ROOT/shots/folder-documents.png"
  grep -a 'folder\|desktop icon launch' "$ROOT/shots/folder.log" | tail -30 || true
  local rc=1
  if grep -aq 'LiberNT explorer folder window hwnd' "$ROOT/shots/folder.log" \
     && grep -aq 'folder test complete' "$ROOT/shots/folder.log"; then
    say "FOLDER: PASS (membrane, real LiberNT CabinetWClass default opener)"; rc=0
  elif grep -aq 'folder window path=C:' "$ROOT/shots/folder.log" \
     && grep -aq 'folder entry' "$ROOT/shots/folder.log" \
     && grep -aq 'folder test complete' "$ROOT/shots/folder.log"; then
    say "FOLDER: PASS (membrane, shell-host fallback window)"; rc=0
  else
    say "FOLDER: INCOMPLETE - see $ROOT/shots/folder.log"
  fi
  pkill -f "ntlayer $ROOT" 2>/dev/null || true
  return $rc
}

# folder-explorer: REAL LiberNT explorer.exe opens the folder.
# It asserts atlwin.h:1210 (SubclassWindow toolbar/tooltip)
# and the modal dialog stalls shell-host's loop, so a separate
# same-session probe process clicks Ignore; verdict = real
# CabinetWClass/ExploreWClass window reported by probe +
# screenshot. Shell-host folder window stays default leg.
folder_explorer() {
  stamp_check || return 1
  wayland_up || true
  local exe="$ROOT/drive_c/RustyTree/shell-host.exe"
  mkdir -p "$ROOT/drive_c/RustyTree"
  build_shell_host "$exe" || { say "FAIL shell-host compile"; return 1; }
  say "folder-explorer test: dblclick Home -> LiberNT explorer + ignore probe child"
  (cd "$NEKONT_BIN" && NT_WIN32K=1 NT_W32K_SESSION=1 NT_PRESENT=1 \
     NTENV_RT_NO_AUTO_MENU=1 NTENV_RT_FOLDER_TEST=1 \
     NTENV_RT_EXPLORER_FOLDER=1 \
     WINEPREFIX="$ROOT" timeout 80 ./ntlayer "$ROOT" \
     'C:\\RustyTree\\shell-host.exe' >"$ROOT/shots/folder-explorer.log" 2>&1 &)
  sleep 36
  command -v grim >/dev/null && [ -n "${WAYLAND_DISPLAY:-}" ] \
    && grim "$ROOT/shots/folder-explorer.png" 2>/dev/null \
    && say "screenshot $ROOT/shots/folder-explorer.png"
  sleep 6
  command -v grim >/dev/null && [ -n "${WAYLAND_DISPLAY:-}" ] \
    && grim "$ROOT/shots/folder-explorer2.png" 2>/dev/null || true
  grep -a 'explorer-probe\|LiberNT explorer' \
    "$ROOT/shots/folder-explorer.log" | tail -20 || true
  local rc=1
  if grep -aqE 'explorer-probe. folder window hwnd|explorer folder window hwnd =' \
       "$ROOT/shots/folder-explorer.log"; then
    say "FOLDER-EXPLORER: PASS (membrane, real LiberNT explorer folder window)"
    rc=0
  else
    say "FOLDER-EXPLORER: INCOMPLETE - see $ROOT/shots/folder-explorer.log"
  fi
  pkill -f "ntlayer $ROOT" 2>/dev/null || true
  return $rc
}

# devmgmt: LiberNT Device Manager tree backed by Linux sysfs
# Enum\ROOT devices (registry.d/06-linux-devices.db).
devmgmt() {
  stamp_check || return 1
  wayland_up || true
  say "devmgmt test: Linux sysfs PnP tree (membrane/container devices)"
  cat "$ROOT/drive_c/RustyTree/linux-devices.txt" 2>/dev/null | head -30
  (cd "$NEKONT_BIN" && NT_WIN32K=1 NT_W32K_SESSION=1 NT_PRESENT=1 \
     WINEPREFIX="$ROOT" timeout 40 ./ntlayer "$ROOT" \
     'C:\\Windows\\system32\\devmgmt.exe' >"$ROOT/shots/devmgmt.log" 2>&1 &)
  sleep 13
  command -v grim >/dev/null && [ -n "${WAYLAND_DISPLAY:-}" ] \
    && grim "$ROOT/shots/devmgmt.png" 2>/dev/null \
    && say "screenshot $ROOT/shots/devmgmt.png"
  grep -a 'Enum.ROOT.LINUX' "$ROOT/shots/devmgmt.log" | head -20 || true
  local n; n=$(grep -ac 'Enum.ROOT.LINUX.*found' "$ROOT/shots/devmgmt.log" || true)
  local rc=1
  if [ "${n:-0}" -ge 3 ]; then
    say "DEVMGMT: PASS (membrane, $n Linux Enum device keys enumerated)"
    rc=0
  else
    say "DEVMGMT: INCOMPLETE - $n Linux Enum keys, see $ROOT/shots/devmgmt.log"
  fi
  pkill -f "ntlayer $ROOT" 2>/dev/null || true
  return $rc
}

# paint: Control Panel inside unified shell (desktop-mode
# single host window), paint-heal redraw after resize.
paint() {
  stamp_check || return 1
  wayland_up || true
  local exe="$ROOT/drive_c/RustyTree/shell-host.exe"
  mkdir -p "$ROOT/drive_c/RustyTree"
  build_shell_host "$exe" || { say "FAIL shell-host compile"; return 1; }
  say "paint test: dblclick Control Panel, no auto menu"
  (cd "$NEKONT_BIN" && NT_WIN32K=1 NT_W32K_SESSION=1 NT_PRESENT=1 \
     NTENV_RT_NO_AUTO_MENU=1 NTENV_RT_CONTROL_TEST=1 \
     WINEPREFIX="$ROOT" timeout 40 ./ntlayer "$ROOT" \
     'C:\\RustyTree\\shell-host.exe' >"$ROOT/shots/paint.log" 2>&1 &)
  sleep 16
  command -v grim >/dev/null && [ -n "${WAYLAND_DISPLAY:-}" ] \
    && grim "$ROOT/shots/paint-control.png" 2>/dev/null \
    && say "screenshot $ROOT/shots/paint-control.png"
  sleep 6
  command -v grim >/dev/null && [ -n "${WAYLAND_DISPLAY:-}" ] \
    && grim "$ROOT/shots/paint-control2.png" 2>/dev/null || true
  grep -a 'paint heal\|paint test' "$ROOT/shots/paint.log" | tail -20 || true
  local colors=0
  [ -f "$ROOT/shots/paint-control.png" ] \
    && colors=$(python3 -c 'import sys;from PIL import Image;print(len(set(Image.open(sys.argv[1]).convert("RGB").getdata())))' "$ROOT/shots/paint-control.png" 2>/dev/null || echo 0)
  say "paint-control colors: $colors"
  local rc=1
  if grep -aq 'control panel classic cabinet route' "$ROOT/shots/paint.log" \
     && grep -aq 'paint heal track.*CabinetWClass' "$ROOT/shots/paint.log" \
     && ! grep -aq 'paint heal track.*Control11Frame' "$ROOT/shots/paint.log" \
     && [ "${colors:-0}" -gt 500 ]; then
    say "PAINT: PASS (membrane, desktop-mode single surface, classic Control Panel cabinet icons view, no DUI category tear)"
    say "PAINT NOTE: category DUI view still tears upstream-side; RustyTree route avoids it, no upstream work. Vulkan Lavapipe absent is environmental."
    rc=0
  else
    say "PAINT: INCOMPLETE - see $ROOT/shots/paint.log"
  fi
  pkill -f "ntlayer $ROOT" 2>/dev/null || true
  return $rc
}

case "${1:-setup}" in
  setup) seed || exit 1; stamp_check; print_env
         say "one root ready: $ROOT (membrane splice, not heart-backed)";;
  env)   print_env;;
  probe) seed || exit 1; probe;;
  seat)  seed || exit 1; seat_probe;;
  run)   seed || exit 1; run_app "$2" "${3:-20}" "${@:4}";;
  shell) seed || exit 1; shell_host "${2:-25}";;
  icons) seed || exit 1; icons;;
  folder) seed || exit 1; folder;;
  folder-explorer) seed || exit 1; folder_explorer;;
  devmgmt) seed || exit 1; devmgmt;;
  paint) seed || exit 1; paint;;
  avgpu) seed || exit 1; avgpu "${2:-present_probe.exe}";;
  acceptance) seed || exit 1; acceptance;;
  *) echo "usage: $0 setup|env|probe|run <win-path> [secs]|shell [secs]|icons|folder|folder-explorer|devmgmt|paint|avgpu [prog]|acceptance"; exit 2;;
esac
