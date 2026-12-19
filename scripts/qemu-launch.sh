#!/bin/sh
# QEMU guest (chain-boot): inbox e1000e NIC, ESP on AHCI (storahci),
# guest attaches root LUN itself via msiscsi to guest_portal
# 10.0.2.2:3260. Root backing is NOT attached here and host never
# mounts it. SMB forwarded loopback-only 127.0.0.1:1445->445.
# QMP socket for liveness/teardown. BLOCKED if no /dev/kvm.
# Usage: qemu-launch.sh <backing> <esp_img> <serial_log> [mem] [cpus]
# Env: QMP_SOCKET (default /run/rustytree/qemu.qmp, /tmp fallback)
set -eu
backing=$1; esp=$2; serial=$3; mem=${4:-4096}; cpus=${5:-2}
# Ivy Bridge budget: guest 2-4 vCPU / 4-6GB, host keeps the rest.
case "$cpus" in 2|3|4) ;; *) echo "REFUSED guest cpus $cpus outside 2-4" >&2; exit 2;; esac
[ "$mem" -ge 4096 ] && [ "$mem" -le 6144 ] || { echo "REFUSED guest mem $mem outside 4096-6144" >&2; exit 2; }
[ -e /dev/kvm ] || { echo "BLOCKED /dev/kvm absent" >&2; exit 3; }
command -v qemu-system-x86_64 >/dev/null || { echo "BLOCKED qemu absent" >&2; exit 3; }
qmp=${QMP_SOCKET:-/run/rustytree/qemu.qmp}
mkdir -p "$(dirname "$qmp")" 2>/dev/null || qmp=/tmp/rustytree-qemu.qmp
echo "guest_portal=10.0.2.2:3260 qmp=$qmp smb_fwd=127.0.0.1:1445" >&2
exec qemu-system-x86_64 -machine q35,accel=kvm -cpu host -m "$mem" -smp "$cpus" \
  -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE.fd \
  -netdev user,id=n0,net=10.0.2.0/24,dhcpstart=10.0.2.15,hostfwd=tcp:127.0.0.1:1445-:445 \
  -device e1000e,netdev=n0 \
  -device ich9-ahci,id=ahci \
  -drive if=none,id=esp,file="$esp",format=raw,readonly=on \
  -device ide-hd,drive=esp,bus=ahci.0 \
  -qmp "unix:$qmp,server=on,wait=off" \
  -vga std -serial "file:$serial" -display none
