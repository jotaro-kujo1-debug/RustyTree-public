# QEMU

- URL: https://gitlab.com/qemu-project/qemu
- License: GPL-2.0 emulator whole; per-file LGPL-2.1/BSD/MIT parts, TCG mostly BSD/MIT
- Status: pattern_only
- Mapping: heart substrate invoke separate process; snapshot explicit rollback only
- Blocker: GPL whole; invoke, do not link/copy into private core; GPU state not snapshot-faithful
- Pieces: TCG software CPU emulation, QMP stop/cont/snapshot-save/load, migration dirty-page iteration shape
- Jobs: Tiny10 heart substrate, Pacer freeze/capture primitives
