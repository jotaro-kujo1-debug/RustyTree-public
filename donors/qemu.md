# QEMU

- URL: https://gitlab.com/qemu-project/qemu
- License: three ledger entries (see CREDITS.md) — core per-file LGPL-2.1-or-later/BSD/MIT pieces (TCG mostly BSD/MIT, aggregate GPL-2.0); WHPX + qemu-ga GPL-2.0-or-later, WHPX also proprietary Microsoft SDK headers; virtio-win mixed per-driver (BSD-3-Clause/Apache-2.0/GPL/LGPL/Ms-RL)
- Status: pattern_only
- Mapping: heart substrate invoke separate process; snapshot explicit rollback only
- Blocker: GPL components process-isolated only; WHPX/qemu-ga never statically absorbed (none in tree); invoke, do not link/copy into private core; GPU state not snapshot-faithful
- Pieces: TCG software CPU emulation, QMP stop/cont/snapshot-save/load, migration dirty-page iteration shape
- Jobs: Tiny10 heart substrate, Pacer freeze/capture primitives
