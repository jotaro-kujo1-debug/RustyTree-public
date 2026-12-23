#!/bin/sh
# RT-Remote membrane run: Rust core protocol over loopback + host/guest
# PE32+ DLL stubs (exports verified) + Wine Mono P/Invoke host agent.
# Build artifacts live in the work dir, never in the repo.
set -eu
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
WORK="${RT_REMOTE_WORK:-$HOME/workspace/.rt-remote}"
MONO_SRC="${RT_MONO_SRC:-$HOME/workspace/nk-share/wineprefix}"
PREFIX="$WORK/prefix"
CSC="$MONO_SRC/share/wine/mono/wine-mono-9.0.0/lib/mono/4.5/csc.exe"
mkdir -p "$WORK"

echo "== rust core =="
CARGO_TARGET_DIR="$WORK/target" cargo run --quiet --release

echo "== dll stubs =="
x86_64-w64-mingw32-gcc -shared -O2 -Wall -Werror -o "$WORK/rt_remote_host.dll" dll/rt_remote_host.c
x86_64-w64-mingw32-gcc -shared -O2 -Wall -Werror -o "$WORK/rt_remote_guest.dll" dll/rt_remote_guest.c
for dll in rt_remote_host rt_remote_guest; do
  file "$WORK/$dll.dll" | grep -q "PE32+" || { echo "$dll not PE32+ FAIL"; exit 1; }
  for sym in RtRemoteVersion RtRemoteRoute RtRemoteFrameSize RtRemoteCaps RtRemoteDispositionRoute; do
    objdump -p "$WORK/$dll.dll" | grep -q "$sym" || { echo "$dll missing export $sym FAIL"; exit 1; }
  done
  echo "$dll.dll PE32+ exports RtRemoteVersion/RtRemoteRoute/RtRemoteFrameSize/RtRemoteCaps/RtRemoteDispositionRoute PASS"
done
for sym in RtRemoteGuestRegistrySet RtRemoteGuestRegistryGet; do
  objdump -p "$WORK/rt_remote_guest.dll" | grep -q "$sym" || { echo "guest missing $sym FAIL"; exit 1; }
done
echo "rt_remote_guest.dll registry exports PASS"

echo "== mono host agent =="
export WINEDEBUG=-all
if [ ! -d "$PREFIX/drive_c" ]; then
  WINEPREFIX="$PREFIX" timeout 120 wineboot --init >/dev/null 2>&1 || true
  WINEPREFIX="$PREFIX" timeout 60 wineserver -w || true
fi
MONO_WIN="Z:$(echo "$MONO_SRC/share/wine/mono/wine-mono-9.0.0" | sed 's|/|\\\\|g')"
WINEPREFIX="$PREFIX" timeout 60 wine reg add 'HKCU\Software\Wine\Mono' \
  /v RuntimePath /t REG_SZ /d "$MONO_WIN" /f >/dev/null
WINEPREFIX="$PREFIX" timeout 120 wine "$CSC" /nologo /out:"$WORK/RtRemote.exe" RtRemote.cs
echo "built RtRemote.exe (Wine Mono csc)"
set +e
WINEPREFIX="$PREFIX" timeout 60 wine "$WORK/RtRemote.exe"
RC=$?
set -e
WINEPREFIX="$PREFIX" wineserver -k 2>/dev/null || true
echo "rtremote_mono_exit=$RC"
exit "$RC"
