#!/bin/sh
# .NET-to-.NET proof, container membrane.
# Guest prefix: existing nk-share Wine Mono prefix (stands in for real
# .NET Framework on the Windows side -- labelled, not PC-proven).
# Host prefix: separate Wine prefix = separate registry, Mono agent.
set -eu
cd "$(dirname "$0")"
GUEST_PREFIX="${RT_GUEST_PREFIX:-$HOME/workspace/nk-share/wineprefix}"
# NB: work dir on workspace disk, not /tmp -- a Wine prefix fills tmpfs.
WORK="${RT_DOTNET_TALK_WORK:-$HOME/workspace/.rt-dotnet-talk}"
HOST_PREFIX="$WORK/hostprefix"
PORT="${RT_DOTNET_TALK_PORT:-27399}"
CSC="$GUEST_PREFIX/share/wine/mono/wine-mono-9.0.0/lib/mono/4.5/csc.exe"
mkdir -p "$WORK"
export WINEDEBUG=-all

WINEPREFIX="$GUEST_PREFIX" timeout 60 wine "$CSC" /nologo /out:"$WORK/Agent.exe" Agent.cs
echo "built Agent.exe"

if [ ! -d "$HOST_PREFIX/drive_c" ]; then
  WINEPREFIX="$HOST_PREFIX" timeout 120 wineboot --init >/dev/null 2>&1 || true
  WINEPREFIX="$HOST_PREFIX" timeout 60 wineserver -w || true
fi
# Host prefix needs Mono too: RuntimePath registry value is how Wine's
# mscoree finds it (same value the nk-share guest prefix carries).
MONO_WIN="Z:$(echo "$GUEST_PREFIX/share/wine/mono/wine-mono-9.0.0" | sed 's|/|\\|g')"
WINEPREFIX="$HOST_PREFIX" timeout 60 wine reg add 'HKCU\Software\Wine\Mono' \
  /v RuntimePath /t REG_SZ /d "$MONO_WIN" /f >/dev/null

WINEPREFIX="$GUEST_PREFIX" timeout 60 wine "$WORK/Agent.exe" guest "$PORT" >"$WORK/guest.log" 2>&1 &
GUEST_PID=$!
sleep 3
set +e
WINEPREFIX="$HOST_PREFIX" timeout 60 wine "$WORK/Agent.exe" host "$PORT"
HOST_RC=$?
set -e
wait "$GUEST_PID" || true
echo "--- guest log ---"
cat "$WORK/guest.log"
echo "host_exit=$HOST_RC"
exit "$HOST_RC"
