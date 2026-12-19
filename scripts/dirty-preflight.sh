#!/bin/sh
# Read-only dirty preflight: metadata only, NEVER mounts NTFS.
# Usage: dirty-preflight.sh <backing_disk>
# Exit 0 clean/inconclusive-with-warning, 2 dirty (refuse rw), 3 no tool.
# Inconclusive is not clean: caller must also require guest ready
# marker (dirty:false) before rw share access.
set -u
backing=$1
[ -f "$backing" ] || { echo "BLOCKED backing missing $backing" >&2; exit 3; }
if command -v ntfsinfo >/dev/null; then
  out=$(ntfsinfo -m -f "$backing" 2>/dev/null || true)
  case "$out" in
    *[Dd]irty*|*"volume is dirty"*) echo "REFUSED dirty volume; guest replay required" >&2; exit 2;;
    *"Volume is clean"*|*clean*) echo "dirty-preflight clean (ntfsinfo)"; exit 0;;
  esac
  echo "dirty-preflight inconclusive (ntfsinfo: partitioned image?); ready marker required" >&2; exit 0
fi
if command -v ntfsfix >/dev/null; then
  ntfsfix -n "$backing" >/dev/null 2>&1 && { echo "dirty-preflight clean (ntfsfix -n)"; exit 0; }
  echo "REFUSED ntfsfix -n reports problems; guest replay required" >&2; exit 2
fi
echo "BLOCKED no ntfsinfo/ntfsfix for dirty preflight" >&2; exit 3
