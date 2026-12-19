# QEMU thin — incremental pieces only

Locked subset: microvm machine + qboot.rom. QEMU aggregate is
GPL-2.0-or-later; translator stays LGPL-clean across the process
boundary (separate process, invoked, never linked/copied in).

Publish incremental pieces only — no QEMU source vendored here:
- Upstream tag: v8.2.2 (https://gitlab.com/qemu-project/qemu/-/tags/v8.2.2)
- Patch set: `patches/` (currently empty = zero local QEMU patches;
  any future patch lands here as a numbered .patch with licence header)
- Build recipe: below
- Source offer: DONORS.toml `[donors.qemu-thin] source_offer`

Per-file licence manifest: DONORS.toml `[donors.qemu-thin] files`
(microvm.c/.h, qboot.rom, virtio-serial-bus.c GPL-2.0-or-later;
qapi/qmp.json LGPL-2.1-or-later).

## Build recipe (thin subset only)

    git clone https://gitlab.com/qemu-project/qemu
    cd qemu && git checkout v8.2.2
    for p in ../vendor/qemu-thin/patches/*.patch; do git apply "$p"; done
    ./configure --target-list=x86_64-softmmu --without-default-features \
        --enable-tcg --enable-virtfs=no
    make -j"$(nproc)" qemu-system-x86_64

Or use distro qemu-system-x86_64 8.2.2 (probed shape). Run via
`scripts/qemu-thin-runtime.sh` (microvm+qboot, QMP + virtio-serial
existing interfaces). microvm+qboot is thin runtime/oracle only —
it does not boot a Windows desktop; no such claim.

## Paired checkpoint

DMTCP image (translator) + QEMU savevm (guest), one epoch, guest
QMP-stopped before savevm. Restore: loadvm -> DMTCP restore ->
QMP cont. Spec + validation: authority `qemu_thin` module behind
feature `runtime-qemu-thin`.
