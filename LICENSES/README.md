# Licence texts for linked/adapted donors

Root licence: GPL-3.0 (../LICENSE). Per-donor licence + credit:
../donors/CREDITS.md and ../DONORS.toml (source obvious per part,
LGPL parts labelled LGPL).

- LGPL-2.1.txt — Wine (LGPL-2.1-or-later), vkd3d-proton, openc2e
- LGPL-3.0.txt — DMTCP (LGPL-3.0-or-later)
- Apache-2.0.txt — acceleration3 LSW, Aya, OpenTelemetry, Perfetto
- MIT.txt — jgarzik/nk, nt61-core, dockur, WinBoat, WSLg, ReaFuse, tieline
- BSD-3-Clause.txt — Proton top-level, virtio-win BSD drivers (per-driver)
- GPL-3.0.txt — NekoNT, ntlinux, Raven, Pratech LSW, wstrace
- GPL-2.0.txt — QEMU aggregate / WHPX / qemu-ga (separate process only)

GPL-2.0-only donors (CRIU project, Xen whole) stay pattern-only /
process-isolated: never linked into the translator. CRIU is an
external test tool only; Xen headers dual-licensed where stated.

Families 13-23 (struct_connections): pattern only, no code copied,
combined work GPL-3.0, no GPL-2.0-only code linked. Wineserver
remains authority seat (Wine LGPL-2.1-or-later, patch set published).
Family 24 wineserver-shm parked; trigger = proven poll-loop bottleneck.
