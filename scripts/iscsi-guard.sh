#!/bin/sh
# Single-writer guard for loopback iSCSI root LUN (see ISCSI-PIVOT.md).
# Usage: iscsi-guard.sh <image> <portal> -- <command...>
# Holds exclusive flock on <image>.lock while command runs.
# Refuses: non-loopback portal, image mounted on host, lock contention.
set -eu
image=$1; portal=$2; shift 2
[ "$1" = "--" ] && shift

case "$portal" in
  127.0.0.1|127.0.0.1:*|localhost|localhost:*|\[::1\]|\[::1\]:*) ;;
  *) echo "guard: REFUSED non-loopback portal: $portal" >&2; exit 2 ;;
esac

[ -f "$image" ] || { echo "guard: REFUSED image missing: $image" >&2; exit 2; }
img_abs=$(readlink -f "$image")
if awk -v i="$img_abs" '$1==i{f=1} END{exit !f}' /proc/mounts; then
  echo "guard: REFUSED image mounted on host: $img_abs" >&2; exit 2
fi

exec 9>"$image.lock"
if ! flock -n 9; then
  echo "guard: REFUSED lock held (guest already owns LUN): $image.lock" >&2
  exit 2
fi
echo "guard: lock held, portal loopback, image unmounted: $img_abs"
exec "$@"
