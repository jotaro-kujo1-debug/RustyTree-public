# libracoder/kiri

- URL: https://github.com/libracoder/kiri
- License: Apache-2.0 (repo LICENSE, verified 2026-12-21)
- Status: donor_candidate_pod_spawner (registered 2026-12-21, Mikal order); upstream young (created 2026-11-02), 663 commits, benchmarks upstream-claimed, unverified by us
- Mapping: tiny Rust container runtime; Linux straight on kernel (small VM only macOS/Windows), Docker Engine API, fast spawn, idle sleep/wake, records survive daemon restart, seccomp/caps/limits, USB device handoff beta. RustyTree job: spawn the NK kernel pod around /dev/ntsync, sleep idle, restart driver tenant without losing session registry; Kiri vs Podman decided by verified ntsync device passthrough.
- Blocker: /dev/ntsync device passthrough unverified; upstream benchmark claims (2.5ms start, 15MB daemon, 31us round trip) not reproduced here; public share-links feature never used for Mikal's private work
- Pieces: fast container lifecycle, daemon record persistence, idle sleep/wake, resource limits, device handoff shape, Rust runtime structure
- Jobs: kernel pod spawner pattern beside ostrich/neptune-win11 Podman packaging; driver tenant restart lifecycle
