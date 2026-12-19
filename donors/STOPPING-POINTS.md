# Donor stopping points — audit 2026-12-19

Wall = why donor was brought in. Live = wired into translator IOCTL/probe
path. Module = authority module + tests only. Pattern = credited pattern,
no code path. Next = concrete wiring step, not new project.

| Donor | Wall | Stopped at | State | Next |
|---|---|---|---|---|
| Wine | Windows DLL surface | fork patch, translator arms | live | widen allowlist per app |
| jgarzik/nk | NT object manager | nk-om object query/close | live | more object classes |
| NekoNT | kernel timing/QPC | donor_neko_qpc IOCTL 0x222070 | live | SUD dispatch real nr table |
| ntsync | sync primitives | selection PASS Actions | live | local /dev/ntsync leg |
| wstrace | syscall trace | donor_ipc_trace IOCTL | live | trace real NT calls |
| tieline | capability grants | grant IOCTL | live | scope real services |
| Perfetto | trace naming | donor_ipc_trace naming | module | export trace file |
| OpenTelemetry | trace naming | donor_ipc_trace naming | module | export spans |
| Proton | game compat config | donor_compat gate IOCTL | live gate | apply config to prefix |
| DXVK | D3D11->Vulkan | donor_compat + donor_graphics gate | live gate | bundle DLLs in bottle |
| vkd3d-proton | D3D12->Vulkan | donor_compat + graphics gate | live gate | bundle DLLs in bottle |
| aurora-proton | Proton variant | donor_compat | module | config import |
| Barrer LSW | PE loader | donor_compat | pattern | loader only if Wine path fails |
| ntlinux | NT on Linux | donor_compat | pattern | none, superseded |
| 2 Ship 2 Harkinian | game port BYOB | donor_compat BYOB | pattern | user assets only |
| Shipwright | game port BYOB | donor_compat BYOB | pattern | user assets only |
| dockur/windows | guest shell | donor_shell gate IOCTL | live gate | provision real guest |
| WinBoat | guest shell | donor_shell gate | live gate | provision real guest |
| WSLg | Wayland guest display | donor_shell | module | surface path |
| acceleration3 LSW | LSW shell | donor_shell | module | shell config |
| microsoft/WSL relay | relay unverified | donor_shell | pattern | verify or drop |
| neptune-win11 | Win11 shell | donor_shell | pattern | none, no license |
| CRIU | checkpoint | donor_checkpoint IOCTL | live gate | freeze real prefix |
| DMTCP | checkpoint | donor_checkpoint | live gate | freeze real prefix |
| Drawbridge | isolation research | donor_checkpoint | pattern | none, paper only |
| ReaFuse | fuse/checkpoint | donor_checkpoint | module | snapshot store |
| SQLite | state store | donor_checkpoint | module | persist epochs |
| Aya | eBPF observer | donor_kernel | module | Tier0 observer only |
| nt61-core | NT6.1 core | donor_kernel | module | service table import |
| Pratech LSW | LSW kernel | donor_kernel | module | SUD table |
| Raven mirkobrombin | Linux runtime | donor_kernel | module | DLL surface compare |
| Raven Project-Colony | runtime | donor_kernel | module | DLL surface compare |
| Xen | guest ABI | donor_kernel | pattern | none, KVM path |
| QEMU | oracle guest | separate process legs | live process | NIC driver, SMB leg |
| Creatures BRN | brain rules | brain/donor_brain | module | cold advisory only |
| openc2e | brain engine | brain | module | cold advisory only |

Finished this pass (module -> live IOCTL + probe): donor_input DPI,
donor_graphics Vulkan floor, donor_file share-access, donor_access MIC,
donor_session name validate, donor_pe header parse, oracle lifecycle.
Oracle dedupe: authority::oracle is single path (re-exports donor_oracle
session); root src/oracle.rs is transport only for reg.rs; brain/hub/
bottle oracle flags are policy checks, not second oracles.

Merge order: OraKernel first, nanokrnl second, translator seam third —
one entity. Copied Wine code labeled LGPL-2.1-or-later per part in
patches/NOTICE-WINE.md; donor adaptations credited per part in CREDITS.md.

Kernel seam compiled into one (2026-12-19): OraKernel + nanokrnl +
NK nk-object/nk-rtl/nk-ntabi + ntlinux classification + nt61 hive
shape + NekoNT SUD/QPC = nk-om/src/kernel_seam.rs KernelSeam, one
entity in translator. Next piece merged too: sync (donor_sync
wait/event in same struct; /dev/ntsync live leg). All donor groups
compat/shell/checkpoint/kernel/trace meet at one Translator entity
in nk-om dispatcher (shared state, per-group counts, every call
traced), not separate gates/statics. IOCTL 0x2220B0: boot mask 255,
dispatch translate=1, unknown deny=4, groups-seen mask 63.
Live Wine12 om_probe exit 0 fails=0, donorgate/combined/nekogate
5 cycles fails=0. Neko local, not heart-backed.
Sources per part in kernel_seam.rs header; Wine LGPL-2.1-or-later
labelled patches/NOTICE-WINE.md.
