# RustyTree hybrid architecture decision record

ReaFuse pattern: dissect -> capability/spec cards -> hybrid -> fresh original code -> verification. Pattern ore, not proof. No donor code copied, nothing executed.

## Canonical shape

- **host**: linux_main_shell
- **heart**: tiny10_vm_paused_warm_truth
- **heart_owns**: ('registry', 'com', 'services', 'drivers')
- **membrane**: wine_genuine_user_dlls
- **graphics**: avgpu_d3d_vulkan_wayland
- **norns**: learn_doors_pretend_forward_refuse
- **boss_order**: ('safety', 'consent', 'heart', 'budget')
- **secondary_shell**: only_when_absolutely_needed
- **blocked**: ('kernel_driver_load_host', 'network_anti_cheat', 'fake_anti_cheat_or_license_signals', 'activation_tampering', 'windows_redistribution')

## Donor capability cards (18)

| Donor | License | Status | Take | Mapping |
|---|---|---|---|---|
| Wine | LGPL-2.1-or-later | derivative_separate | separate_component_only | membrane |
| Proton | BSD-3-Clause top-level; components vary | pattern_only | pattern_original_code | membrane orchestration |
| DXVK | zlib | pattern_only | pattern_original_code | avgpu reference; genuine d3d11/dxgi stay user-provided, never overwritten by default |
| vkd3d-proton | LGPL-2.1-or-later | pattern_only | pattern_original_code | avgpu D3D12 reference |
| ntsync | GPL-2.0 kernel driver; uAPI documented | pattern_only | pattern_original_code | membrane sync backend |
| Drawbridge | research papers; no public code license | docs_only | pattern_only_no_code | membrane isolation pattern; heart stays a real VM, not a library OS |
| Creatures BRN/SVRules | proprietary game/format; public docs only | docs_only | pattern_only_no_code | Norns reasoning layer; no game assets, no .brn/.gen files shipped |
| ReaFuse | MIT | pattern_only | pattern_original_code | process, not runtime; output graded, original code only |
| NekoNT | GPL-3.0; LiberNT parts keep own headers | pattern_only | pattern_original_code | membrane pattern only; Tiny10 heart stays truth, genuine user DLLs stay genuine, LiberNT DLLs never replace them |
| dockur/windows | MIT | pattern_only | pattern_original_code | Tiny10 heart packaging; heart itself is user-provided Windows, never redistributed |
| WSLg | MIT (microsoft/wslg) | pattern_only | pattern_original_code | secondary shell only; main shell apps stay native Wayland via membrane/avgpu |
| WinBoat | MIT | pattern_only | pattern_original_code | secondary shell only; Linux main shell, Wine membrane and avgpu stay primary, Norns decide escalation, Tiny10 heart stays truth |
| acceleration3 LSW | Apache-2.0 | pattern_only | pattern_original_code | heart mirror/secondary shell pattern; Linux main shell membrane/Norns stay primary, Tiny10 heart stays truth |
| Pratech1015 LSW | GPL-3.0 | pattern_only | pattern_original_code | design comparison only; membrane plus heart already combine both lines, heart stays truth |
| ntlinux | GPL-3.0 | pattern_only | pattern_original_code | Norn driver-classification evidence only; no kernel driver execution, heart stays truth |
| Barrer LSW | BFSL-1.2 custom free-only, attribution, no commercialization | pattern_only | pattern_original_code | membrane pattern only; genuine DLLs and Tiny10 heart stay truth, stubs never replace genuine DLLs by default |
| 2 Ship 2 Harkinian | CC0-1.0 repo; game assets proprietary, user-provided only; submodules own licenses | pattern_only | pattern_original_code | separate pattern donor, not RustyTree runtime; BYOB Windows media/DLL provenance, local staging, opt-in enhancement doors; Tiny10 heart stays truth |
| Shipwright (Ship of Harkinian) | no root code license (source-available, not open source); original contributor assets CC BY-NC 4.0 + Ship-project extra permission; game assets remain Nintendo's | docs_only | pattern_only_no_code | separate pattern donor, not RustyTree runtime; user-provided Windows media/DLLs hash-verified, staged locally, never redistributed; Tiny10 heart stays truth |

## Conflicts resolved canonical

- **dxvk_overwrites_genuine** (DXVK, vkd3d-proton): donor DLLs replace genuine d3d11/dxgi/d3d12 -> genuine DLLs + avgpu default; DXVK/vkd3d are reference/fallback only, never default install
- **vm_primary_vs_membrane** (WinBoat, acceleration3 LSW, dockur/windows): full Windows VM is the primary runtime -> membrane main shell primary; VM is paused heart truth and secondary shell only when needed
- **library_os_vs_heart** (Drawbridge, Pratech1015 LSW): library OS / NTLL replaces Windows entirely -> isolation pattern only; heart stays a real VM
- **libernt_vs_genuine** (NekoNT, Barrer LSW): reimplemented ntdll/kernel32 stand in for genuine -> SUD door-answering pattern only; genuine user-provided DLLs stay genuine
- **gpl_pattern_only** (NekoNT, Pratech1015 LSW, ntlinux): GPL-3.0 donor code in private core -> pattern/original code only; nothing copied
- **custom_license_barrer** (Barrer LSW): BFSL custom free-only license; optional kernel module -> loader/stub-coverage reference only; kernel module never straight onto host
- **wine_lgpl_separate** (Wine, vkd3d-proton): LGPL component merged into private core -> derivative-separate component; private Norn core stays separate
- **dockur_download_activation** (dockur/windows, WinBoat): downloads Windows, activation key, default credentials, exposed RDP, whole-home share -> user-provided media only, no activation handling, no default creds, local secondary shell, shared winroot symlink only
- **wslg_rdp_vs_tiny10** (WSLg, WinBoat): RAIL/RemoteApp needs RDP/TermService -> Tiny10 has no RDP; individual-window shape is secondary-shell pattern only, membrane apps present via avgpu/Wayland directly
- **proton_steam_coupling** (Proton): Steam-coupled runner/prefix orchestration -> per-app config pattern only; Heroic slot-in with sibling wineserver, auto-DXVK off
- **creatures_proprietary_assets** (Creatures BRN/SVRules): proprietary brain/genome assets -> docs-only brain shape (lobes/tracts/chemicals/SVRules); no assets shipped
- **accel_test_signed_driver** (acceleration3 LSW): test-signed WDDM driver, Secure Boot off -> avgpu boundary reference only; no test-signed driver requirement in canonical shape
- **ntlinux_analysis_not_execution** (ntlinux): NT kernel compatibility could imply running drivers host-side -> static PE evidence pipeline only; no driver execution, classification blocked/private
- **ntsync_host_kernel** (ntsync): needs host kernel /dev/ntsync -> sync semantics pattern; container has no proof, membrane fallback stays honest

## Decisions

- **heart_truth** [heart]: Tiny10 VM paused warm owns registry/COM/services/drivers truth; wakes for shadow verification and installs (donors: dockur/windows, WinBoat, acceleration3 LSW; verify: live heart shadow verification (open))
- **membrane_genuine** [membrane]: Wine membrane runs genuine user-provided DLLs native CPU in main shell; shared winroot symlink only, no duplicated Windows tree (donors: Wine, Proton, NekoNT, Barrer LSW, Pratech1015 LSW; verify: genuine System32 apps real pixels; VLC on user PC user-reported)
- **graphics_avgpu** [graphics]: avgpu genuine D3D -> Vulkan -> Wayland; DXVK/vkd3d reference for gaps, never overwrite genuine (donors: DXVK, vkd3d-proton, acceleration3 LSW; verify: FL11/UAV/compute Wayland exact pixels)
- **norns_doors** [norns]: Norns learn doors from traces + PE evidence; pretend harmless, forward heart truth, refuse unsafe; boss safety>consent>heart>budget; shadow 10, proofs 6, demotion 3, pain 14d (donors: Creatures BRN/SVRules, ntlinux, ReaFuse; verify: norn-fix suite; trace ingestion on real log)
- **secondary_shell** [secondary]: individual-window secondary shell only when absolutely needed and heart offers it; membrane-capable apps never open it (donors: WSLg, WinBoat; verify: heart_shell launch-gate tests)
- **sync_escalation** [membrane]: NT sync semantics + synchronous heart escalation for state-changing/never-guess doors (donors: ntsync, Drawbridge; verify: mechanism tests; /dev/ntsync proof open)
- **mining_process** [process]: ReaFuse dissect -> cards -> hybrid -> fresh original code -> verification; proposals graded, pattern ore not proof (donors: ReaFuse; verify: this gate + full suite)

## Fresh original mechanisms

- **pe_evidence** (pattern: ntlinux): PE sections/imports/exports/relocs/strings/driver profile/NT ABI/.pdata/CALL/IAT evidence, classification, closure, door discovery; parse only
- **donor_inventory** (pattern: ReaFuse): donor license/status take-decision gate
- **reafuse_fuse** (pattern: ReaFuse): capability cards -> hybrid ADR + verification contract
- **heart_shell** (pattern: dockur/windows+WSLg+WinBoat): declarative heart package fences, app-list sync, secondary-shell launch gate
- **winroot_link** (pattern: WSLg): symlink winroot only; serve never writes shared truth
- **trace_ingest** (pattern: Creatures BRN/SVRules): WINEDEBUG lines -> Observed proposals, provenance, kernel-driver Blocked
- **norn_fix mechanisms** (pattern: multiple): scheduler/journal/dependency/shadow/boss/consent/continuation stateful gates

## Verification contract

- **all_donor_cards**: one capability card per donor, license recorded, take decision legal
- **heart_kept**: no donor replaces heart; registry/COM/services/drivers heart-owned
- **genuine_kept**: genuine DLLs default; DXVK/vkd3d/LiberNT never overwrite
- **licenses**: GPL/custom/proprietary/docs donors pattern-or-docs only; LGPL derivative-separate
- **conflicts_resolved**: every conflict has canonical resolution
- **blocked_classes**: kernel driver + network anti-cheat blocked, no fake signals, no stub generated
- **fresh_original**: every mechanism original_code and not copied
- **pe_stages**: PE evidence cards cover all pipeline stages, executed=False, strings hint only
- **suite**: full norn-fix suite passes; counts reported exact
- **open_blocker_named**: live heart shadow verification + membrane serving named open, not claimed

Open blocker: live heart shadow verification + membrane serving.
Validation: {'ok': True, 'problems': []}
