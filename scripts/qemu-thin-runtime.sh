#!/bin/sh
# Thin QEMU runtime leg: translator with thin runtime, some QEMU source
# shape to get Windows running supah thin.
# QEMU is a SEPARATE PROCESS, GPL-isolated: invoked, never linked/absorbed.
# WHPX/qemu-ga GPL-2.0-or-later process-isolated only (donors/CREDITS.md);
# virtio-win per-driver. Minimal devices, headless.
# Authority unchanged: wineserver co-located final deny + Rust translator
# downstream at Linux boundary. Guest is oracle/thin runtime only, never
# NT truth for the translator hot path.
# Usage: qemu-thin-runtime.sh [disk.img] [mem_mb] [cpus]
#   no disk = firmware/QMP probe only (not a Windows boot claim)
# Env: RT_QMP (socket path), RT_SERIAL (serial log), RT_SNAPSHOT=1
set -eu
disk=${1:-}
mem=${2:-2048}
cpus=${3:-2}
command -v qemu-system-x86_64 >/dev/null || { echo "BLOCKED qemu absent" >&2; exit 3; }
accel=tcg
[ -e /dev/kvm ] && accel=kvm
qmp=${RT_QMP:-/tmp/rt-thin-qemu.qmp}
serial=${RT_SERIAL:-/tmp/rt-thin-serial.log}
rm -f "$qmp"
echo "thin_qemu accel=$accel mem=$mem cpus=$cpus disk=${disk:-none} qmp=$qmp" >&2
set -- qemu-system-x86_64 \
    -machine "q35,accel=$accel" -cpu qemu64 -m "$mem" -smp "$cpus" \
    -nodefaults -display none -vga std \
    -serial "file:$serial" \
    -qmp "unix:$qmp,server=on,wait=off" \
    -netdev user,id=n0,hostfwd=tcp:127.0.0.1:1445-:445 \
    -device e1000e,netdev=n0 \
    -device ich9-ahci,id=ahci
if [ -n "$disk" ]; then
    snap=""
    [ "${RT_SNAPSHOT:-0}" = 1 ] && snap=",snapshot=on"
    set -- "$@" -drive "if=none,id=root,file=$disk,format=raw$snap" \
        -device ide-hd,drive=root,bus=ahci.0
fi
exec "$@"
