#!/bin/sh
# Teardown: unmount share FIRST (lazy fallback), then QMP quit / kill
# guest. Never leave CIFS mounted on a dead/dirty guest.
# Usage: teardown.sh [host_mount]  Env: QMP_SOCKET
set -eu
mount=${1:-/mnt/rustytree-win}
umount "$mount" 2>/dev/null || umount -l "$mount" 2>/dev/null || echo "share not mounted: $mount"
qmp=${QMP_SOCKET:-/run/rustytree/qemu.qmp}
if [ -S "$qmp" ] && command -v socat >/dev/null; then
  printf '{"execute":"qmp_capabilities"}\n{"execute":"quit"}\n' | socat - "UNIX-CONNECT:$qmp" >/dev/null 2>&1 || true
fi
if [ -f /tmp/rustytree-guest.pid ]; then
  kill "$(cat /tmp/rustytree-guest.pid)" 2>/dev/null || true
  rm -f /tmp/rustytree-guest.pid
fi
echo "teardown done (share unmounted first; backing untouched)"
