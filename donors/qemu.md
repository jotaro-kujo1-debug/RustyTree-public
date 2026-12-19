# QEMU

- URL: https://gitlab.com/qemu-project/qemu
- License: three ledger entries (see CREDITS.md) — core per-file LGPL-2.1-or-later/BSD/MIT pieces (TCG mostly BSD/MIT, aggregate GPL-2.0); WHPX + qemu-ga GPL-2.0-or-later, WHPX also proprietary Microsoft SDK headers; virtio-win mixed per-driver (BSD-3-Clause/Apache-2.0/GPL/LGPL/Ms-RL)
- Status: pattern_only
- Mapping: two distinct legs, both separate process — (1) TCG heart substrate (q35, Tiny10 guest oracle), (2) QEMU thin microvm+qboot leg (runtime-qemu-thin, vendor/qemu-thin/, GPL firewall, QMP+virtio-serial). Thin leg is NOT the heart substrate and does not boot Windows desktop. Snapshot explicit rollback only
- Blocker: GPL components process-isolated only; WHPX/qemu-ga never statically absorbed (none in tree); invoke, do not link/copy into private core; GPU state not snapshot-faithful
- Pieces: TCG software CPU emulation, QMP stop/cont/snapshot-save/load, migration dirty-page iteration shape
- Jobs: Tiny10 heart substrate, Pacer freeze/capture primitives
