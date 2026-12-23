#!/bin/sh
# Phase 1 NK boot: nkload+nkkrnl (build-os) bundle ESP + Tiny10 overlay, QEMU/OVMF headless.
# Work dir holds esp-bundle.img, overlay.qcow2 (backing = tiny10.qcow2, never written),
# vars.fd, serial-win10.log. TCG only here (no /dev/kvm in container); -cpu max,-smap
# mirrors donor boot_test.py tcg_no_smap for QEMU < 9.1. Nothing binds a network socket.
set -eu
WORK="${NK_BOOT_WORK:-$HOME/workspace/nk-boot-work}"
cd "$WORK"
cp -f /usr/share/OVMF/OVMF_VARS_4M.fd vars.fd
# Optional virtio-fs share (SDD Phase 2): set NK_VIRTIOFS_SOCK to a
# running virtiofsd vhost-user socket (tag hostshare; guest sees Z:
# once its virtio-fs driver mounts it — guest mount UNPROVEN, NK
# logon credential-path blocker). vhost-user-fs needs guest RAM in
# a shared memfd backend. Unset = previous boot shape unchanged.
VFS_ARGS=""
if [ -n "${NK_VIRTIOFS_SOCK:-}" ]; then
  VFS_ARGS="-object memory-backend-memfd,id=mem,size=2048M,share=on -numa node,memdev=mem -chardev socket,id=char0,path=$NK_VIRTIOFS_SOCK -device vhost-user-fs-pci,chardev=char0,tag=hostshare"
fi
# shellcheck disable=SC2086
exec timeout "${NK_BOOT_TIMEOUT:-600}" qemu-system-x86_64 -machine q35 -cpu max,-smap \
  -m 2048M -smp 2 $VFS_ARGS \
  -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \
  -drive if=pflash,format=raw,file=vars.fd \
  -drive if=none,id=esp,format=raw,file=esp-bundle.img \
  -device virtio-blk-pci,drive=esp,bootindex=0 \
  -drive if=none,id=win10,format=qcow2,file=overlay.qcow2 \
  -device ide-hd,drive=win10,bus=ide.0 \
  -vga std -display none -no-reboot \
  -device qemu-xhci,id=xhci -device usb-kbd,bus=xhci.0,port=1,id=kbd0 \
  -nic none -monitor none -serial file:serial-win10.log
