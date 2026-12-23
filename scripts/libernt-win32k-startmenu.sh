#!/bin/bash
# Rusty Wine fork tendril: LiberNT win32k arm (NekoNT ntlayer/SUD,
# ntview-wl Wayland) + Open-Shell StartMenu plug-in screenshot test.
# Minimal plug only. Wine shell remains cleaner today; genuine
# Microsoft win32k remains NK guest heart-backed. Membrane arm:
# LiberNT is ReactOS-derived, not genuine Windows.
# Credits: NekoNT GPL-3.0 (m0nnnna/NekoNT), LiberNT GPL-3.0 /
# ReactOS-inherited headers, Open-Shell (Open-Shell-Menu).
# No Microsoft binaries: LiberNT image + Open-Shell setup are
# fetched at run time into scratch, never committed.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
WORK=${LIBERNT_WORK:-"$ROOT/.libernt-work"}
mkdir -p "$WORK/shots"

# 1. Build NekoNT core+viewer from vendored donor code (scratch
# copy; donor code itself is not changed). Container glibc 2.39
# lacks TRAP_PERF enum (value 6, asm-generic/siginfo.h): scratch
# sed only. GPU bridge gen needs vulkan python module; skip GPU,
# sysroot only after core/viewer compile.
# Stale-binary hash stamp: rebuild only when donor source
# changed; mtime/missing-binary checks test old code and lie.
SRC_HASH=$(cd "$ROOT/donors/code/nekont" && find . -type f \
  \( -name '*.c' -o -name '*.h' -o -name '*.inc' -o -name 'build.sh' \) \
  -print0 | sort -z | xargs -0 sha256sum | sha256sum | cut -d' ' -f1)
STAMP="$WORK/nekont/.rt-source.sha"
if [ ! -x "$WORK/nekont/ntlayer" ] || [ ! -f "$STAMP" ] \
   || [ "$(cat "$STAMP")" != "$SRC_HASH" ]; then
  echo "ntlayer source stamp mismatch: rebuilding (hash ${SRC_HASH:0:12})"
  # Overlay donor sources onto work copy; never delete it, so
  # .cache (230MB LiberNT image), sysroot, openshell survive rebuilds.
  # Prune source files deleted upstream (stale overlay trap),
  # preserving cache/sysroot/openshell/shim and built outputs.
  mkdir -p "$WORK/nekont"
  python3 - "$ROOT/donors/code/nekont" "$WORK/nekont" <<'PYEOF'
import os,sys
src,dst=sys.argv[1],sys.argv[2]
keep={'.cache','sysroot','openshell','shim','ntlayer','ntview-wl','cmlib.o','.rt-source.sha'}
for root,dirs,files in os.walk(dst):
    rel=os.path.relpath(root,dst)
    dirs[:]=[d for d in dirs if not (rel=='.' and d in keep)]
    for f in files:
        if rel=='.' and f in keep: continue
        if f.endswith(('-code.c','-client.h')): continue
        if not os.path.exists(os.path.join(src,rel,f)):
            os.remove(os.path.join(root,f))
PYEOF
  cp -a --no-preserve=ownership "$ROOT/donors/code/nekont/." "$WORK/nekont/"
  (cd "$WORK/nekont" && sed -i 's/si_code != TRAP_PERF/si_code != 6/' ntlayer.c \
    && ./third_party/libernt-cmlib/build.sh "$PWD/cmlib.o" \
    && gcc -O1 -g -w -static -no-pie -Wl,-Ttext-segment=0x7b000000 -o ntlayer.tmp ntlayer.c cmlib.o \
    && mv ntlayer.tmp ntlayer \
    && P=$(pkg-config --variable=pkgdatadir wayland-protocols) \
    && for spec in stable/xdg-shell/xdg-shell:xdg-shell stable/viewporter/viewporter:viewporter stable/presentation-time/presentation-time:presentation-time stable/linux-dmabuf/linux-dmabuf-v1:linux-dmabuf-v1 unstable/xdg-decoration/xdg-decoration-unstable-v1:xdg-decoration staging/xdg-activation/xdg-activation-v1:xdg-activation-v1 unstable/relative-pointer/relative-pointer-unstable-v1:relative-pointer unstable/pointer-constraints/pointer-constraints-unstable-v1:pointer-constraints; do \
         xml="$P/${spec%%:*}.xml"; name=${spec##*:}; \
         wayland-scanner client-header "$xml" "$name-client.h"; \
         wayland-scanner private-code "$xml" "$name-code.c"; done \
    && gcc -O2 -w -Wno-incompatible-pointer-types -o ntview-wl.tmp ntview-wl.c ./*-code.c -lwayland-client -lpthread \
    && mv ntview-wl.tmp ntview-wl \
    && NEKONT_ONLY=sysroot ./build.sh)
  echo "$SRC_HASH" > "$STAMP"
else
  echo "ntlayer stamp match ${SRC_HASH:0:12}: rebuild skipped"
fi
cd "$WORK/nekont"

# 2. Open-Shell files: setup MSI64 is XOR/delta encoded in the
# setup resources; reconstruct, extract cabs, plug into sysroot.
if [ ! -f "sysroot/c/Program Files/Open-Shell/StartMenu.exe" ]; then
  mkdir -p openshell && cd openshell
  [ -f OpenShellSetup.exe ] || curl -fL -o OpenShellSetup.exe \
    https://github.com/Open-Shell/Open-Shell-Menu/releases/download/v4.4.198/OpenShellSetup_4_4_198.exe
  echo "a4d2d4459de55b5e962ba2a14f7bb794170511649138173dfa72949837b48c3f  OpenShellSetup.exe" | sha256sum -c -
  7z x -y OpenShellSetup.exe '.rsrc/MSI_FILE/*' >/dev/null
  python3 - <<'PY'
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
PY
  mkdir -p msi cab
  7z x -y -omsi OpenShell64.msi cshell.cab simple.cab >/dev/null
  7z x -y -ocab msi/cshell.cab >/dev/null; 7z x -y -ocab msi/simple.cab >/dev/null
  cd ..
  mkdir -p "sysroot/c/Program Files/Open-Shell/Skins"
  cp openshell/cab/StartMenu.exe openshell/cab/StartMenuDLL.dll \
     openshell/cab/StartMenuL10N.ini "sysroot/c/Program Files/Open-Shell/"
  cp openshell/cab/WindowsXPLuna.skin \
     "sysroot/c/Program Files/Open-Shell/Skins/Windows XP Luna.skin"
  cp openshell/cab/StartMenuHelper64.dll sysroot/c/Windows/system32/
fi

# 3. Shim: LiberNT advapi32 lacks InitiateShutdownW, the only
# missing StartMenuDLL import (snap fails 0xc0000139). Forwarder
# DLL generated from LiberNT advapi32 exports + honest stub.
if [ ! -f sysroot/c/Windows/system32/advapi32_real.dll ]; then
  mkdir -p shim
  # Parse only [Ordinal/Name Pointer] Table. Export Address Table
  # lines contain +base[ N], which old sed turned into bogus
  # +base[ exports and broke Fedora MinGW ld (2026-12-20).
  x86_64-w64-mingw32-objdump -p sysroot/c/Windows/system32/advapi32.dll \
    | awk '/\[Ordinal\/Name Pointer\] Table/{f=1;next} f&&/^\t\[/{print $NF}' \
    > shim/exports.txt
  { echo "LIBRARY advapi32"; echo EXPORTS
    sed 's/.*/  &=advapi32_real.&/' shim/exports.txt
    echo "  InitiateShutdownW"
    echo "  EnumDynamicTimeZoneInformation"; } > shim/advapi32.def
  x86_64-w64-mingw32-gcc -shared -o shim/advapi32.dll \
    "$ROOT/scripts/libernt-advapi32-shim.c" shim/advapi32.def
  cp sysroot/c/Windows/system32/advapi32.dll \
     sysroot/c/Windows/system32/advapi32_real.dll
  cp shim/advapi32.dll sysroot/c/Windows/system32/advapi32.dll
fi

# 4. Screenshot test: use existing Wayland session (KDE) if present,
# else headless sway if available. Screenshot optional: grim missing
# (Fedora KDE) must not kill run after app paints; log still proves run.
if [ -n "${WAYLAND_DISPLAY:-}" ] && [ -S "${XDG_RUNTIME_DIR:-/nonexistent}/$WAYLAND_DISPLAY" ]; then
  echo "using existing Wayland session $WAYLAND_DISPLAY"
elif command -v sway >/dev/null; then
  export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/tmp/xdg-rt}
  mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
  if [ ! -S "$XDG_RUNTIME_DIR/wayland-1" ]; then
    WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 \
      sway --unsupported-gpu >/tmp/sway-rt.log 2>&1 &
    sleep 3
  fi
  export WAYLAND_DISPLAY=wayland-1
else
  echo "no Wayland session and no sway: running log-only, no screenshot"
fi
shot() { # name timeout-secs windows-path [args...]
  local name=$1 t=$2; shift 2
  (NT_WIN32K=1 NT_W32K_SESSION=1 NT_PRESENT=1 timeout "$t" \
     ./ntlayer "$PWD/sysroot" "$@" >"$WORK/shots/$name.log" 2>&1 &)
  sleep 12
  if command -v grim >/dev/null && [ -n "${WAYLAND_DISPLAY:-}" ]; then
    grim "$WORK/shots/$name.png" && ls -lh "$WORK/shots/$name.png" || echo "grim failed, continuing"
  else
    echo "screenshot skipped (no grim/display); see $WORK/shots/$name.log"
  fi
  grep -E 'fatal|Failed to snap' "$WORK/shots/$name.log" | head -3 || true
  sleep $((t > 12 ? t - 12 + 2 : 2))
}
shot explorer    25 'C:\windows\explorer.exe'
shot notepad     20 'C:\Windows\System32\notepad.exe'
shot startmenu   25 'C:\Program Files\Open-Shell\StartMenu.exe' -nohook -open
echo "shots in $WORK/shots (membrane, not heart-backed)"
