# stakach/userspace-ntos

- URL: https://github.com/stakach/userspace-ntos
- License: Apache-2.0 OR MIT (repo option); downloaded LiberNT userspace keeps own licenses including GPL-3.0/ReactOS-retained licenses, fetched separately
- Status: built+booted container TCG 2026-12-20, timeout before Explorer seal, NOT main root yet (docs/USERSPACE-NTOS-BOOT.md)
- Mapping: NT kernel personality in Rust user-space services on rust-micro/seL4; pinned LiberNT AMD64 installed filesystem; source-built ntdll connects hosted apps
- Acceptance upstream: genuine Winlogon + Userinit + Explorer, screenshot, reboot + persistence; crate test/image build alone is not desktop acceptance
- Known upstream evidence (2026-12-17 issue): Explorer desktop sealed, interaction stopped 3/19 pointer settle; reliability/persistence hardening remains
- RustyTree role if desktop proof passes: main root arm — real Explorer/icons/taskbar/Start from LiberNT userspace, one prefix/root/session/profile/registry; Wine plugged in as arm answering through userspace-ntos/LiberNT win32k where better, not Wine shell shortcut
- Blocker: seL4/QEMU underneath, not plain Linux process; TCG too slow, KVM run needed for Explorer seal/interaction/reboot; no PC instruction until fully wired
- Pieces: object/process/memory/I/O/registry/graphics contracts, win32k subsystem service, hosted drivers, persistence tail WAL/snapshots, desktop interaction gate
