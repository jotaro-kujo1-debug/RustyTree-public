#!/bin/sh
# Fail-closed SMB mount guard: guest alive + dirty preflight clean.
# Usage: smb-guard.sh <guest_pid_file> <backing_disk>
set -eu
cd "$(dirname "$0")/.."
pid_file=$1; backing=$2
[ -f "$pid_file" ] || { echo "REFUSED guest not running (no pid file)" >&2; exit 2; }
kill -0 "$(cat "$pid_file")" 2>/dev/null || { echo "REFUSED guest dead" >&2; exit 2; }
./scripts/dirty-preflight.sh "$backing"
echo "smb-guard OK: guest alive, preflight passed"
