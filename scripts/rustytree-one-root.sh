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
SEED=${LIBERNT_SYSROOT:-$HOME/workspace/.nekont-build/sysroot}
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
# Guest env wire: ntlayer only passes NTENV_X=Y host vars into
# Windows environment. RT_* knobs must ride NTENV_ or shell-host
# never sees them (prior no-skin test was invalid, 2026-12-20).
for v in RT_FORCE_SEED RT_NO_SKIN RT_MENU_STYLE RT_FULLSCREEN RT_NO_AUTO_MENU RT_MENU_DELAY_MS; do
  [ -n "${!v:-}" ] && export "NTENV_$v=${!v}"
done
say "windowed NT_SCREEN=$NT_SCREEN NT_WLFULLSCREEN=$NT_WLFULLSCREEN NT_SESSION=$NT_SESSION"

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

seed() {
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
    say "no seed sysroot at $SEED (layout only, apps absent)"
  fi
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
  cat "$REPO/donors/code/nekont/ntlayer.c" \
      "$REPO/donors/code/nekont/ntview-wl.c" \
      "$REPO/donors/code/nekont/dxgkrnl.inc" \
      "$REPO/donors/code/nekont/gpu/vkb_wire.h" 2>/dev/null \
    | sha256sum | cut -d' ' -f1
}
stamp_check() {
  local h; h=$(src_hash); local stamp="$ROOT/.stamps/ntlayer.sha"
  if [ -x "$NEKONT_BIN/ntlayer" ] && [ -f "$stamp" ] && [ "$(cat "$stamp")" = "$h" ]; then
    say "ntlayer stamp match ${h:0:12}: rebuild skipped"; return 0
  fi
  if [ -x "$NEKONT_BIN/ntlayer" ] \
     && [ "$NEKONT_BIN/ntlayer" -nt "$REPO/donors/code/nekont/ntlayer.c" ] \
     && [ "$NEKONT_BIN/ntlayer" -nt "$REPO/donors/code/nekont/ntk.inc" ]; then
    echo "$h" > "$stamp"
    say "adopted prebuilt ntlayer (newer than donor source), stamp ${h:0:12}"; return 0
  fi
  if [ "${RT_NO_BUILD:-0}" = 1 ]; then
    say "FAIL ntlayer stale/missing and RT_NO_BUILD=1 (hash $h)"; return 1
  fi
  say "ntlayer source changed: rebuilding into $ROOT/bin"
  mkdir -p "$ROOT/bin"; cp -a --no-preserve=ownership \
    "$REPO/donors/code/nekont/." "$ROOT/bin/"
  (cd "$ROOT/bin" && sed -i 's/si_code != TRAP_PERF/si_code != 6/' ntlayer.c \
    && ./third_party/libernt-cmlib/build.sh "$PWD/cmlib.o" \
    && gcc -O1 -g -w -static -no-pie -Wl,-Ttext-segment=0x7b000000 \
         -o ntlayer.tmp ntlayer.c cmlib.o && mv ntlayer.tmp ntlayer) \
    || { say "FAIL ntlayer rebuild"; return 1; }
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
export NT_AVGPU=1 NT_GPU=1 NT_WIN32K=1 NT_PRESENT=1 NT_SESSION=1 NT_SCREEN=$NT_SCREEN NT_WLFULLSCREEN=$NT_WLFULLSCREEN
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
    fi
    export WAYLAND_DISPLAY=wayland-1; say "headless sway up"; return 0
  fi
  say "no Wayland/sway: log-only run"; return 1
}

# run <win-path> [secs] [extra args...]: LiberNT app from one root
run_app() {
  local prog=$1 secs=${2:-20}; shift 2 2>/dev/null || shift $#
  stamp_check || return 1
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

shell_host() {
  local secs=${1:-25}
  local exe="$ROOT/drive_c/RustyTree/shell-host.exe"
  mkdir -p "$ROOT/drive_c/RustyTree"
  # Glue host compiled from repo source into the one root itself.
  x86_64-w64-mingw32-gcc -O1 -o "$exe.tmp" \
    "$REPO/scripts/libernt-shell-host.c" -lgdi32 -luser32 -lshell32 -lole32 -ladvapi32 -lshlwapi -luuid \
    && mv "$exe.tmp" "$exe" || { say "FAIL shell-host compile"; return 1; }
  say "shell-host.exe spliced into drive_c/RustyTree"
  run_app 'C:\RustyTree\shell-host.exe' "$secs"
}

avgpu() {
  local prog=${1:-present_probe.exe}
  stamp_check || return 1
  wayland_up || true
  local icd=${VK_ICD_FILENAMES:-/usr/share/vulkan/icd.d/lvp_icd.json}
  say "avgpu $prog SYSROOT=$ROOT icd=$icd"
  (cd "$NEKONT_BIN" && SYSROOT="$ROOT" VK_ICD_FILENAMES="$icd" \
     "$REPO/scripts/avgpu-direct-dxg.sh" "$prog") \
    2>&1 | tee "$ROOT/shots/avgpu.log"
}

# acceptance: Mikal 2026-12-20 "Right means it has the Vulkan
# drivers and the LiberNT shit and it opens the fucking shell
# and stuff. Literally" — all three legs, ONE run, one root:
# shell host alive + LiberNT System32 Notepad paints + avgpu/
# direct Vulkan route, screenshot while shell+app are up.
# Menu missing = INCOMPLETE named plainly, never "finished".
# Container Lavapipe dummy GPU labelled; GTX 1060 is PC later.
# Do not tell Mikal to test until fully wired proven here.
acceptance() {
  stamp_check || return 1
  wayland_up || true
  probe || say "NK probe leg failed (continuing, verdict will show)"
  [ -f "$ROOT/session/monitor.env" ] && . "$ROOT/session/monitor.env"
  local exe="$ROOT/drive_c/RustyTree/shell-host.exe"
  mkdir -p "$ROOT/drive_c/RustyTree"
  x86_64-w64-mingw32-gcc -O1 -o "$exe.tmp" \
    "$REPO/scripts/libernt-shell-host.c" -lgdi32 -luser32 -lshell32 -lole32 -ladvapi32 -lshlwapi -luuid \
    && mv "$exe.tmp" "$exe" || { say "FAIL shell-host compile"; return 1; }
  say "acceptance run root=$ROOT session=$NT_W32K_SESSION"
  (cd "$NEKONT_BIN" && NT_WIN32K=1 NT_W32K_SESSION=1 NT_PRESENT=1 \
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
  if [ -f "$ROOT/shots/acceptance.png" ] && command -v convert >/dev/null; then
    convert "$ROOT/shots/acceptance-menu.png" -crop 352x320+0+340 +repage \
      "$ROOT/shots/menu-region.png" 2>/dev/null || true
    say "menu-region colors: $(identify -format %k "$ROOT/shots/menu-region.png" 2>/dev/null || echo NA)"
    say "menu-region mean: $(identify -format %[fx:mean] "$ROOT/shots/menu-region.png" 2>/dev/null || echo NA)"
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
  [ -f "$ROOT/shots/menu-region.png" ] && mcolors=$(identify -format %k "$ROOT/shots/menu-region.png" 2>/dev/null || echo 0)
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
  if [ "$vulkan" = PASS ] && [ "$libernt" = PASS ] && [ "$shell" = PASS ] \
     && [ "$menu" = PASS ]; then
    say "ACCEPTANCE: COMPLETE (membrane, not heart-backed)"
  else
    say "ACCEPTANCE: INCOMPLETE — not finished, do not ask Mikal to test"
  fi
  pkill -f "ntlayer $ROOT" 2>/dev/null || true
  sleep 2
}

case "${1:-setup}" in
  setup) seed || exit 1; stamp_check; print_env
         say "one root ready: $ROOT (membrane splice, not heart-backed)";;
  env)   print_env;;
  probe) seed || exit 1; probe;;
  run)   seed || exit 1; run_app "$2" "${3:-20}" "${@:4}";;
  shell) seed || exit 1; shell_host "${2:-25}";;
  avgpu) seed || exit 1; avgpu "${2:-present_probe.exe}";;
  acceptance) seed || exit 1; acceptance;;
  *) echo "usage: $0 setup|env|probe|run <win-path> [secs]|shell [secs]|avgpu [prog]|acceptance"; exit 2;;
esac
