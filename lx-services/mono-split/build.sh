#!/bin/sh
# mono-split membrane run: Wine Mono 9, fresh throwaway prefix,
# Mono runtime read-only from the nk-share prefix (never mutated).
# Build artifacts live in the work dir, never in the repo.
set -eu
cd "$(dirname "$0")"
MONO_SRC="${RT_MONO_SRC:-$HOME/workspace/nk-share/wineprefix}"
WORK="${RT_MONO_SPLIT_WORK:-$HOME/workspace/.rt-mono-split}"
PREFIX="$WORK/prefix"
CSC="$MONO_SRC/share/wine/mono/wine-mono-9.0.0/lib/mono/4.5/csc.exe"
mkdir -p "$WORK"
export WINEDEBUG=-all

if [ ! -d "$PREFIX/drive_c" ]; then
  WINEPREFIX="$PREFIX" timeout 120 wineboot --init >/dev/null 2>&1 || true
  WINEPREFIX="$PREFIX" timeout 60 wineserver -w || true
fi
# RuntimePath is how Wine mscoree finds Mono (same value nk-share carries).
MONO_WIN="Z:$(echo "$MONO_SRC/share/wine/mono/wine-mono-9.0.0" | sed 's|/|\\\\|g')"
WINEPREFIX="$PREFIX" timeout 60 wine reg add 'HKCU\Software\Wine\Mono' \
  /v RuntimePath /t REG_SZ /d "$MONO_WIN" /f >/dev/null

x86_64-w64-mingw32-gcc -shared -O2 -Wall -Werror \
  -o "$WORK/rt_mono_helper.dll" rt_mono_helper.c
echo "built rt_mono_helper.dll (mingw PE32+ native helper)"

WINEPREFIX="$PREFIX" timeout 120 wine "$CSC" /nologo \
  /out:"$WORK/MonoSplit.exe" MonoSplit.cs
echo "built MonoSplit.exe (Wine Mono csc)"

set +e
WINEPREFIX="$PREFIX" timeout 60 wine "$WORK/MonoSplit.exe"
RC=$?
set -e
WINEPREFIX="$PREFIX" wineserver -k 2>/dev/null || true
echo "monosplit_exit=$RC"
exit "$RC"
