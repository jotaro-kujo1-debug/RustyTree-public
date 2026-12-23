# Donor credits — all 36 adapted into RustyTree (open, GPL)

Original Rust adaptation; pattern-only where license requires.
GPL donors credited; RustyTree licensed GPL-3.0 (see ../LICENSE).
Licenses open per Mikal 2026-12-19.

| Donor | License | Adapted into |
|---|---|---|
| 2 Ship 2 Harkinian | CC0-1.0 repo; game assets proprietary, user-provided only; submodules own licenses | donor_compat BYOB |
| acceleration3 LSW | Apache-2.0 | donor_shell |
| aurora-silicon aurora-proton 11.9-2 | repo MIT; Wine LGPL GE-Proton FEX MIT components (2026-12-13) | donor_compat |
| Aya (aya-rs/aya) | MIT OR Apache-2.0 (verified README/Cargo.toml via search 2026-12-13); eBPF-side template code GPL-2.0-or-MIT | donor_kernel |
| Barrer LSW | BFSL-1.2 custom free-only, attribution, no commercialization | donor_compat |
| Creatures BRN/SVRules | proprietary game/format; public docs only | brain |
| CRIU | GPL-2.0-only project; lib/ LGPL-2.1; images/ MIT Expat | donor_checkpoint |
| DMTCP | LGPL-3.0-or-later (some Apache-2.0 parts) | donor_checkpoint |
| dockur/windows | MIT | donor_shell |
| Drawbridge | research papers; no public code license | donor_checkpoint |
| DXVK | zlib | donor_compat |
| gilnett/wstrace | GPL-3.0-or-later @37b36798 (verified 2026-12-13) | donor_ipc_trace + live IOCTL |
| jgarzik/nk | MIT (verified repo LICENSE/GitHub 2026-12-13) @72723f8f | nk-om object |
| microsoft/WSL 3.1 relay | relay unverified - secondary reporting only | donor_shell |
| LiberNT LX subsystem | GPL-3.0 (repo), GPL-3.0-or-later headers; interface facts only, no code copied | donors/libernt-lx.md flip-wrapper map |
| MobtgZhang/nt61-core | MIT @bf7fdeab (verified 2026-12-13) | donor_kernel |
| NekoNT | GPL-3.0; LiberNT parts keep own headers | donor_kernel, donor_neko_qpc (qpc_math.h port, live IOCTL 0x222070) |
| ntlinux | GPL-3.0 | donor_compat |
| ntsync | GPL-2.0 kernel driver; uAPI documented | ntsync leg |
| openc2e (Creatures engine reimplementation) | LGPL-2.1 COPYING; per-file headers LGPL-2-or-later (verified clone dfcd46f2d6748f6fedc8ba61c3269bdf02956786) | brain |
| OpenTelemetry | Apache-2.0 spec/SDKs/collector (verified via search 2026-12-13) | donor_ipc_trace |
| ostrich/neptune-win11 | NONE in repo (verified 2026-12-13) @ca0de6d9 - pattern only | donor_shell |
| Perfetto (google/perfetto) | Apache-2.0 (verified README/LICENSE via search 2026-12-13) | donor_ipc_trace |
| Pratech1015 LSW | GPL-3.0 | donor_kernel |
| Proton | BSD-3-Clause top-level; components vary | donor_compat |
| QEMU core (LGPL/BSD pieces) | per-file LGPL-2.1-or-later/BSD-2/3-Clause/MIT parts, TCG mostly BSD/MIT; aggregate emulator GPL-2.0 | pattern only, fork/oracle legs; invoked as separate `qemu-system-x86_64` process, not linked |
| QEMU GPL components (WHPX, qemu-ga) | GPL-2.0-or-later (WHPX `accel/whpx` SPDX headers verified; qemu-ga GPLv2); WHPX also needs proprietary Microsoft SDK headers (`WinHvPlatform.h`/`WinHvEmulation.h`, all rights reserved) | process-isolated only; NOT statically absorbed, no WHPX/qemu-ga code in tree |
| virtio-win | mixed per-driver: BSD-3-Clause drivers, Apache-2.0 (qxldod), GPL-2.0/LGPL/Ms-RL parts; audit per driver, never one license | pattern only; accel-lsw ships viofs/virtiofs.exe BSD-3-Clause (see code/accel-lsw/packaging/licenses/virtio-win-LICENSE) |
| Raven (mirkobrombin) | GPL-3.0-or-later Linux runtime; own Windows libraries MIT; upstream parts own licenses | donor_kernel |
| Raven (Project-Colony) | GPL-3.0 | donor_kernel |
| ReaFuse | MIT | donor_checkpoint |
| Shipwright (Ship of Harkinian) | no root code license (source-available, not open source); original contributor assets CC BY-NC 4.0 + Ship-project extra permission; game assets remain Nintendo's | donor_compat BYOB |
| SQLite | public domain (verified via search 2026-12-13) | donor_checkpoint |
| tieline (crates.io) | MIT OR Apache-2.0 0.2.2 (verified 2026-12-13) | donor_ipc_trace + live IOCTL |
| vkd3d-proton | LGPL-2.1-or-later | donor_compat |
| WinBoat | MIT | donor_shell |
| Wine | LGPL-2.1-or-later (text: LICENSES/LGPL-2.1.txt; notices/source offer: patches/NOTICE-WINE.md) | Wine 12 fork patch + translator |
| WSLg | MIT (microsoft/wslg) | donor_shell |
| Xen (Xen3 guest ABI / Xen Project hypervisor) | GPL-2.0-only whole (only v2, not or-later, unless file states otherwise); xen/include/public interface headers dual GPL + BSD/MIT-style relaxed; some tools/libraries LGPL-2.1; XEN NOTICE: guest OS using normal hypercalls is normal use, not a derived work | donor_kernel |
| GameNative | GPL-3.0 @23668e6 (verified root LICENSE 2026-12-19) | pattern only, parked: donors/gamenative.md |
| Spectre (D4stiny/spectre) | GPL-3.0 @6805ceb (verified root LICENSE 2026-12-19) | kernel control channel techniques, guest-side |
| jgarzik/nk Native & Win32 Subsystem | MIT @d629c20 | nk-native piece, vendored third_party lib crates linked, PAL routing |
| jgarzik/nk Display/GUI/Console | MIT @d629c20 | nk-gui piece, win32k shadow SSDT |
| msuiche/nanokrnl nanox | MIT @c8a1555 | thin emulator pattern, src/nanox_arm.rs arm host, no code copied |
| stakach/userspace-ntos | Apache-2.0 OR MIT; downloaded LiberNT userspace GPL-3.0/ReactOS-retained, fetched separately | donor_candidate_main_root_pending_desktop_proof |
| Winlator | GPL-3.0 | pattern only, donors/winlator-gamenative.md |
| Ataraxy-Labs/weave | MIT OR Apache-2.0 @v0.7.1 | merge tool only, docs/WEAVE-OVERLAP.md |
| Bottles (bottlesdevs) | GPL-3.0 @fa1f6e0 | pattern only, bottle.yml launcher manifest shape |
| cl91/NeptuneOS | GPL-3.0 (verified repo LICENSE 2026-12-21); bundled drivers own licenses | donor_candidate_driver_tenant_pattern, donors/cl91-neptuneos.md |
| libracoder/kiri | Apache-2.0 (verified repo LICENSE 2026-12-21) | donor_candidate_pod_spawner, donors/libracoder-kiri.md |
| Google AI Mode inverted-virt relay | relayed AI design, no license claimed; own Rust re-implementation | pattern only, pod-weave frame/fd/protocol shapes, donors/google-ai-inverted-virt.md |
