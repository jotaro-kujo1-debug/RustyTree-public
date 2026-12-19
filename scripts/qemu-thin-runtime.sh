#!/bin/sh
# Thin QEMU runtime leg: locked subset microvm + qboot.
# GPL firewall: QEMU aggregate GPL-2.0-or-later, SEPARATE PROCESS only,
# invoked never linked/absorbed into the LGPL translator. Publish
# incremental pieces only: upstream tag v8.2.2 + vendor/qemu-thin/
# patches + build recipe + source_offer in DONORS.toml.
# Interfaces: existing QMP unix socket + virtio-serial guest channel.
# Authority unchanged: wineserver co-located final deny + Rust
# translator downstream. Guest is oracle/thin runtime only.
# Paired checkpoint: DMTCP translator image + QEMU savevm, one epoch,
# guest QMP-stopped before savevm (authority qemu_thin spec).
# Usage: qemu-thin-runtime.sh [disk.img] [mem_mb] [cpus]
#   no disk = microvm/QMP probe only (not a Windows boot claim;
#   microvm+qboot cannot boot Windows desktop -- thin runtime/oracle)
# Env: RT_QMP, RT_SERIAL, RT_VSERIAL (virtio-serial socket), RT_SNAPSHOT=1
set -eu
disk=${1:-}
mem=${2:-512}
cpus=${3:-1}
command -v qemu-system-x86_64 >/dev/null || { echo "BLOCKED qemu absent" >&2; exit 3; }
accel=tcg
[ -e /dev/kvm ] && accel=kvm
qmp=${RT_QMP:-/tmp/rt-thin-qemu.qmp}
serial=${RT_SERIAL:-/tmp/rt-thin-serial.log}
vserial=${RT_VSERIAL:-/tmp/rt-thin-vserial.sock}
rm -f "$qmp" "$vserial"
echo "thin_qemu machine=microvm bios=qboot.rom accel=$accel mem=$mem cpus=$cpus disk=${disk:-none} qmp=$qmp" >&2
set -- qemu-system-x86_64 \
    -machine "microvm,pcie=on,accel=$accel" -cpu qemu64 -m "$mem" -smp "$cpus" \
    -nodefaults -display none -no-reboot \
    -serial "file:$serial" \
    -qmp "unix:$qmp,server=on,wait=off" \
    -device virtio-serial-pci,id=vser0 \
    -chardev "socket,id=vserc0,path=$vserial,server=on,wait=off" \
    -device virtserialport,bus=vser0.0,chardev=vserc0,name=rt.guest \
    -netdev user,id=n0,hostfwd=tcp:127.0.0.1:1445-:445 \
    -device virtio-net-pci,netdev=n0
if [ -n "$disk" ]; then
    snap=""
    [ "${RT_SNAPSHOT:-0}" = 1 ] && snap=",snapshot=on"
    set -- "$@" -drive "if=none,id=root,file=$disk,format=raw$snap" \
        -device virtio-blk-pci,drive=root
fi
exec "$@"
