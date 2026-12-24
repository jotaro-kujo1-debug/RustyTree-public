#!/bin/sh
# SandwichChannel membrane run: Wine Mono csc, fresh throwaway prefix,
# Mono runtime read-only from nk-share prefix (never mutated).
# Same pattern as build.sh; artifacts in work dir, never committed.
set -eu
cd "$(dirname "$0")"
MONO_SRC="${RT_MONO_SRC:-$HOME/workspace/nk-share/wineprefix}"
WORK="${RT_SANDWICH_WORK:-$HOME/workspace/.rt-dotnet-sandwich}"
PREFIX="$WORK/prefix"
CSC="$MONO_SRC/share/wine/mono/wine-mono-9.0.0/lib/mono/4.5/csc.exe"
mkdir -p "$WORK"
export WINEDEBUG=-all
if [ ! -d "$PREFIX/drive_c" ]; then
  WINEPREFIX="$PREFIX" timeout 120 wineboot --init >/dev/null 2>&1 || true
  WINEPREFIX="$PREFIX" timeout 60 wineserver -w || true
fi
MONO_WIN="Z:$(echo "$MONO_SRC/share/wine/mono/wine-mono-9.0.0" | sed 's|/|\\\\|g')"
WINEPREFIX="$PREFIX" timeout 60 wine reg add 'HKCU\Software\Wine\Mono' \
  /v RuntimePath /t REG_SZ /d "$MONO_WIN" /f >/dev/null
WINEPREFIX="$PREFIX" timeout 120 wine "$CSC" /nologo \
  /out:"$WORK/SandwichChannel.exe" SandwichChannel.cs
echo "built SandwichChannel.exe (Wine Mono csc)"
set +e
WINEPREFIX="$PREFIX" timeout 60 wine "$WORK/SandwichChannel.exe"
RC=$?
set -e
WINEPREFIX="$PREFIX" wineserver -k 2>/dev/null || true
echo "sandwich_exit=$RC"
exit "$RC"
