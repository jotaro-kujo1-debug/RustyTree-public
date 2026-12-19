# RustyTree donor repo inventory

Pointed at all of them. One inventory, every donor: URL, license,
pieces, jobs, RustyTree mapping, blocker. No copied code, no
Microsoft binaries, no game assets. Machine-readable twin:
`donors.json`, generated from `../norn-fix/donor_inventory.py`
(the gate that refuses unknown/not-found donors and keeps
derivative components separate from the private core).

Canonical shape every mapping answers to: Linux main shell,
Tiny10 heart VM paused warm owning truth, Wine membrane running
genuine user-provided DLLs, avgpu D3D->Vulkan->Wayland, Norns
learning doors, secondary Windows shell only when absolutely
needed. No donor replaces the heart.

| Donor | URL | License | Pieces | Jobs | RustyTree mapping | Blocker |
|---|---|---|---|---|---|---|
| Wine | https://github.com/wine-mirror/wine | LGPL-2.1-or-later | PE loader, Win32 API libraries, wineserver, prefix/registry shape | load genuine DLLs in main shell; answer Win32 doors membrane-side | membrane (derivative, separate) | fork stays LGPL, separate from private core |
| Proton | https://github.com/ValveSoftware/Proton | BSD-3-Clause top-level; components vary | per-game prefix/runner orchestration, compat config switches, fsync/ntsync toggles | per-app membrane configuration; sync backend selection | membrane orchestration | Steam coupling; Heroic slot-in needs sibling wineserver, auto-DXVK off |
| DXVK | https://github.com/doitsujin/dxvk | zlib | D3D8/9/10/11->Vulkan, DXGI, shader state cache | avgpu D3D11 reference; fallback graphics door | avgpu reference; genuine d3d11/dxgi stay user-provided | its DLLs replace genuine DLLs; default is genuine + avgpu |
| vkd3d-proton | https://github.com/HansKristian-Work/vkd3d-proton | LGPL-2.1-or-later | D3D12->Vulkan, descriptor heap mapping, DXIL->SPIR-V | avgpu D3D12 gap reference | avgpu D3D12 reference | genuine D3D12 avgpu path open; Vulkan 1.3 descriptor floor |
| ntsync | https://docs.kernel.org/userspace-api/ntsync.html | GPL-2.0 kernel driver, uAPI documented | /dev/ntsync, semaphore/mutex/event ioctls, wait-any/all | NT sync semantics at speed; synchronous heart escalation event | membrane sync backend | needs host kernel support; no /dev/ntsync proof in container |
| Drawbridge | https://www.microsoft.com/en-us/research/project/drawbridge | research papers, no public code | picoprocess isolation, library OS (NTUM+Win32 libraries), closed downcall ABI (threads/VM/IO streams) | isolation boundary shape; narrow door ABI discipline | membrane isolation pattern; heart stays a real VM | concluded prototype; pattern only |
| Creatures BRN/SVRules | https://lisdude.com/cdn/25.html | proprietary game/format, public docs | lobes/neurons, tracts/dendrites, chemicals+half-lives, SVRules (16-entry opcode/operand/value), drives/instincts | Norn brain shape: subsystems/tasks/IPC/state/drives/policy | Norns reasoning layer; no assets or .brn/.gen shipped | community format docs; assets not ours |
| ReaFuse | https://github.com/sickpyramid/ReaFuse | MIT | dissect into capability cards, propose hybrids, write fresh code + verify | the donor-mining workflow itself | process, not runtime; proposals graded, original code only | JS/TS alpha; pattern ore, not proof |
| NekoNT | https://github.com/m0nnnna/NekoNT | GPL-3.0; LiberNT parts own headers | SUD-trapped NT syscalls answered by ntlayer userspace; handles/memory/threads/files/registry; win32k host + shared session; ntview-wl Wayland; ntgpu Vulkan bridge/direct; WoW64; Qt manager | membrane NT-door answering shape; HWND->Wayland; GPU bridge tradeoff | membrane pattern only; heart stays truth, genuine DLLs stay genuine | GPL code never copied into private core; LiberNT ReactOS-derived not genuine; experimental one machine; anti-cheat unassessed |
| dockur/windows | https://github.com/dockur/windows | MIT | QEMU/KVM Windows in container, unattended ISO install, CPU/RAM/storage/balloon, NAT/macvlan, web viewer/RDP | heart packaging/provisioning shape | Tiny10 heart packaging; Windows user-provided, never redistributed | needs /dev/kvm (container has none); Docker is packaging, not runtime |
| WSLg | https://learn.microsoft.com/en-us/windows/wsl/opensource | MIT (microsoft/wslg) | Weston + RDP backend, RAIL/VAIL app remoting, clipboard, audio in/out, per-monitor DPI | secondary-shell remoting shape; clipboard/audio/DPI door patterns | secondary shell only; main shell native Wayland | reverse direction; Tiny10 no RDP/TermService, WGC dropped |

| WinBoat | https://github.com/winboat-org/winboat | MIT | Electron setup/dashboard over dockur/windows Docker/Podman; Go guest server apps/health/version/metrics/RDP status/icon with loopback bearer auth; FreeRDP RemoteApp/full desktop, sound/mic/scale/multimon/smartcard; QMP, USB, home share, OEM agent seeding | secondary-shell install/launcher UX; heart app discovery/health; fallback individual-window remoting | secondary shell only; main shell Wine membrane/avgpu primary, Norns decide escalation, Tiny10 heart truth | beta; VM-primary contrary canonical; Tiny10 no RDP/TermService/RemoteApp; privileged/NET_ADMIN/whole-home/default credentials/cert-ignore/password-argv refused; KVM + Docker/Podman + FreeRDP 3 |

| WinBoat | https://github.com/winboat-org/winboat | MIT | Electron dashboard over dockur Docker/Podman, Go guest server apps/health/metrics, FreeRDP RemoteApp windows, QMP/USB/home share | secondary-shell launcher/app-discovery shape | secondary shell only; membrane/avgpu primary, heart truth | beta; VM primary contrary canonical; Tiny10 no RDP; privileged container/whole-home/default creds refused |
| acceleration3 LSW | https://github.com/acceleration3/linux-subsystem-windows | Apache-2.0 | Win11 VM libvirt session + guest agent + manager; remotewin per-app Wayland mirror; accel-virt WDDM/patched QEMU host Vulkan DXVK/vkd3d; virtiofs shares, balloon, file-open share-or-copy | secondary per-app windows; heart agent/manager; avgpu boundary reference | heart mirror/secondary pattern; membrane/Norns primary, heart truth | VM primary contrary canonical; test-signed driver/Secure Boot off/Win11 24H2; MCP guest control refused unbounded; early |
| Pratech1015 LSW | https://github.com/Pratech1015/lsw | GPL-3.0 | LSW1 ntll PE/NT/Win32 design branch; LSW2 real-kernel VM branch; comparison policy | two-line architecture comparison | design only; membrane+heart combine both | scaffold, nothing implemented, placeholder CLI; GPL never copied |
| ntlinux | https://github.com/nikitasadoviy-wq/ntlinux | GPL-3.0 | ntinspect PE/.sys analysis imports/exports/relocs/profile, NT API classification, .pdata/Capstone CALL/IAT | driver classification evidence; dependency closure analysis | Norn evidence only; no driver execution, heart truth | analysis only; GPL never copied; host kernel execution refused |
| Barrer LSW | https://github.com/barrersoftware/lsw | BFSL-1.2 custom free-only | PE loader/IAT/relocs/DLL chain; 1235+ Win32 stubs 15 DLLs TEB/PEB/registry; optional kernel module; MSI/.NET bridge claim | membrane loader/stub reference; console target checklist | membrane pattern; genuine DLLs/heart truth | custom license derivative free/attributed; kernel module never straight host; GUI/DX thin, claims unverified |

| 2 Ship 2 Harkinian | https://github.com/2ship2harkinian/2ship2harkinian | CC0-1.0 repo; game assets proprietary user-provided; submodules own licenses | Majora decomp native port separate runtime; supported ROM sha1 verify, no assets included; OTRExporter/ZAPDTR local .o2r/.otr extraction, mods alternate assets; libultraship graphics/input/audio/settings; enhancements/restoration/debug/randomizer/interpolation | BYO proprietary assets hash-gate/local extraction/no redistribution; engine-assets separation/mod overlay; vanilla-default opt-in beta/restoration from user copy | separate pattern donor not RustyTree runtime; BYOB Windows media/DLL provenance/local staging/opt-in doors; heart truth | Nintendo assets/code never copied/shipped; beta/locked local only; no online cheat/anti-cheat |
| Shipwright (Ship of Harkinian) | https://github.com/HarbourMasters/Shipwright | no root code license (source-available); contributor assets CC BY-NC 4.0 + Ship extra permission; game assets Nintendo's | OoT decomp native port on libultraship; no assets shipped, user ROM sha1-checked vs supported list, local .o2r extraction; enhancements/randomizer/cheats toggled, vanilla default; mod .otr/.o2r overlay | BYOB hash-verified user media/local extraction/no redistribution; genuine-default toggle discipline; beta/locked-content evidence offline only | separate pattern donor not RustyTree runtime; BYOB Windows media/DLL provenance/local staging; heart truth | unlicensed decomp code never copied; Nintendo assets never shipped; locked unlock offline only, never online/anti-cheat/aimbot |

| Shipwright (Ship of Harkinian) | https://github.com/HarbourMasters/Shipwright | no root code license; contributor assets CC BY-NC 4.0 + extra permission; game assets Nintendo | OoT decomp native port libultraship; user ROM sha1/local .o2r extraction; enhancements/randomizer/debug toggles vanilla default; mod overlay | BYOB provenance/local extraction/no redistribution; opt-in deviations; beta/locked offline evidence | separate pattern donor not runtime; Windows media/DLL hash/local staging; heart truth | unlicensed decomp code/assets never copied/shipped; offline only, no anti-cheat/aimbot |

## Evidence notes

- Wine: loader + Winelib implementing Windows APIs on Unix,
  GNU LGPL (repo README/LICENSE).
- Proton: Wine-based Steam Play tool; submodules wine/dxvk/
  vkd3d-proton; `PROTON_NO_NTSYNC` toggle exists; dist.LICENSE
  lists Wine LGPL-2.1, DXVK zlib, vkd3d-proton LGPL-2.1.
- DXVK: Vulkan D3D8/9/10/11 for Linux/Wine, zlib; install is
  native DLL overrides for d3d8/d3d9/d3d10core/d3d11/dxgi —
  exactly the genuine-DLL overwrite RustyTree must not default to.
- vkd3d-proton: full D3D12 on Vulkan, LGPL-2.1, native
  d3d12/d3d12core DLLs, no DXGI of its own (shares DXVK's).
- ntsync: kernel docs — software-only NT sync emulation driver,
  semaphores/mutexes/events, /dev/ntsync ioctls, compatibility
  tool only, not general synchronization.
- Drawbridge: Microsoft Research, concluded; picoprocess =
  process address space with OS services removed, closed set of
  downcalls; library OS = Windows enlightened to run inside it.
- Creatures: GEN format docs — brain lobe/tract genes, SV rule =
  16 entries of opcode/operand/value; wiki — ~10 lobes, ~900
  neurons, thousands of dendrites, chemicals via emitters.
- ReaFuse: real repo, MIT, created 2026-10-13; dissect two
  projects, propose three hybrids, write picked one from
  scratch, test it. JS/TS, alpha.
- NekoNT: real repo m0nnnna/NekoNT @
  4c6d1b370fea0b1f42b78b407b2af2d5def4a8b8, GPL-3.0, created
  2026-11-19. README: LiberNT (ReactOS-derived) ntdll/kernel32/
  win32k.sys, NT syscalls trapped with Syscall User Dispatch,
  answered by ordinary Linux process, no VM/kernel module;
  Wayland windows, Vulkan bridge/direct, WoW64, registry hive
  engine. Not Creatures; earlier Bing Nekont claim was this
  NT layer misread. Pattern only, no code copied.
- dockur/windows: MIT, Windows in Docker via QEMU/KVM,
  unattended install, does not distribute Windows itself.
- WSLg: MIT; Weston heart, expanded RDP backend, RAIL/VAIL,
  clipboard + audio; open-source components listed by Microsoft.
- WinBoat: MIT, beta, dockur backend + FreeRDP RemoteApp;
  secondary-shell shape only, fences in gate.
- acceleration3 LSW @ 9fe2cfd 2026-12-12, Apache-2.0: Win11
  VM, remotewin per-app Wayland, accel-virt avgpu.sys WDDM +
  patched QEMU, host Vulkan/DXVK/vkd3d, virtiofs/WinFsp,
  guest agent service, MCP localhost guest control. Same
  mirror lineage RustyTree already knows; pattern only.
- Pratech1015 LSW @ 88f1198 2026-10-18, GPL-3.0: README
  states early scaffold, nothing implemented, placeholder CLI.
  LSW1 ntll branch vs LSW2 VM branch design comparison only.
- ntlinux @ aed600f 2026-09-13, GPL-3.0: ntinspect static
  PE/.sys analysis, NT import classification, .pdata/CALL/IAT;
  explicitly does not execute drivers yet.
- Barrer LSW @ b124ae5 2026-06-01, BFSL-1.2 custom: PE loader
  + 1235+ stubs claimed, console tools claimed tested, optional
  kernel module. Claims are theirs, not our proof.

- Shipwright @ 8cdf1bcd 2026-12-12, no root license
  (GitHub NOASSERTION): README no original game assets,
  user provides supported ROM, sha1 cross-check, assets
  extracted to .o2r; libultraship mimics libultra, depends
  on OoT decompilation source; DX11/OpenGL/Metal; custom
  .otr/.o2r mods. ASSETS-LICENSE.md: contributor assets
  CC BY-NC 4.0 + Ship-project permission, code/game assets
  not covered. Docs/pattern only, separate RustyTree.
- 2 Ship 2 Harkinian @ 99a989d7a697ee551b2ba8bcc12f6624ad2eabf0, CC0-1.0, created 2023-11-15: README says no copyrighted assets, supported user game copy required, sha1 verify, custom .o2r/.otr mods, DX11/OpenGL/Metal. Decomp native port pattern only, separate RustyTree.
- WinBoat: real repo winboat-org/winboat @
  b9a2df2cc33b2a5e2dc95b3f0472d832f44e86d3, MIT, beta Electron
  app. README: Windows VM in Docker/Podman container (dockur),
  guest server for Windows data, FreeRDP + RemoteApp native
  windows, full desktop, home mounted in guest, smartcard and
  resource monitoring. Source: compose uses dockur/windows,
  privileged + NET_ADMIN + /dev/kvm, loopback port forwards;
  guest server endpoints /apps /health /version /metrics
  /rdp/status /get-icon, bearer + loopback-Host auth; app
  discovery registry/Start Menu/UWP/Chocolatey/Scoop + icons.
  Pattern only: RustyTree inverts priority, membrane first.

## Implemented

`../norn-fix/donor_inventory.py` + `test_donor_inventory.py`
(13 tests, 18 donors): inventory validation, take decisions
(pattern/original, separate-component, docs-only-no-code,
refuse unknown/not-found), license records, canonical-mapping
assertions (heart kept, secondary-only WSLg/WinBoat, no
redistribution). `../norn-fix/heart_shell.py` also gained
`secondary_shell_launch_decision` (3 tests): membrane-capable
apps never open secondary shell, RemoteApp fallback only when
absolutely needed + heart offers it + guest healthy, credentials
in argv refused. BYO asset gate added with 2 Ship donor; full suite 1733/1733.

Still open, unchanged: live heart shadow verification and
membrane serving are the blockers; this inventory is the map,
not live wiring.

- Xen (Xen3 guest ABI / Xen Project hypervisor), verified
  2026-12-13: xenbits xen.git, GPL-2.0-only whole (only v2
  unless file states otherwise); xen/include/public headers
  dual GPL + BSD/MIT-style relaxed, some tools/libraries
  LGPL-2.1; XEN NOTICE: guest using normal hypercalls is
  normal use, not derived work. Mechanism: type-1 hypervisor
  with no device drivers; dom0 control/device domain, domU
  guests; split frontend/backend drivers over shared
  descriptor ring + grant-table capability pages + event
  channels, xenstore discovery/watch/state; PV (Xen3 ABI,
  ported guest) vs HVM (unmodified, VT-x/SVM; only mode a
  Windows heart can use, plus optional PV drivers) vs PVH;
  driver/stub domains, XSM/FLASK policy; xl save/restore/
  live migration dirty-page logging. Pattern only: grant =
  capability-scoped continuation page, ring = descriptors,
  event channel = knock/wake, xenstore = door registry;
  disaggregation/XSM = narrow service domains + boss gate.
  Blocker: GPL substrate swap replaces host boot chain
  (Linux becomes dom0 guest), VT-d absent on 3770K for GPU
  passthrough, no container proof; QEMU/KVM heart stays.
  Donors 23 -> 24 in donors.json (gate module still 18).

- Qubes OS GUI/core Windows, verified 2026-12-13 (primary:
  github.com/QubesOS repos + doc.qubes-os.org r4.3 GUI/QWT/license
  pages; text only, no code copied/executed):
  `qubes-gui-agent-windows` (master e32cf3a, root LICENSE,
  GitHub GPL-2.0), `qubes-core-agent-windows` (main 02d51a1,
  root LICENSE, GPL-2.0), `qubes-gui-daemon` (main 4d8c251,
  root LICENSE, GPL-2.0), `qubes-gui-common` (main f8237f6,
  NO root LICENSE / no GitHub license detected; shared headers
  `qubes-gui-protocol.h`+`qubes-xorg-tray-defs.h`, protocol
  header notice GPL version 2 or later = GPL-2.0-or-later for
  that header; Qubes license doc: @QubesOS repos GPLv2 unless
  root LICENSE says otherwise). Only-vs-or-later repo-wide for
  the three LICENSE repos not resolved from GitHub label alone.
  Mechanism: per-VM pair guest `qubes-gui` agent <-> host
  `qubes-guid` daemon (dom0/GuiVM) over Xen vchan, fixed-size
  versioned messages (gui-common): CREATE/MAP/UNMAP/DESTROY/
  CONFIGURE (x/y/w/h, override_redirect, transient_for),
  WMNAME/WMCLASS/hints/flags/cursor/dock, SHMIMAGE damage
  repaint, WINDOW_DUMP grant-refs (old MFNDUMP deprecated)
  for zero-copy composition buffers mapped host-side via
  shmoverride/MIT-SHM; host->guest KEYPRESS/BUTTON/MOTION/
  CROSSING/FOCUS/CLOSE/CONFIGURE/MAP, input only to focused
  VM window; coloured frame + [VM] title prefix (override-
  redirect gets inner frame). Clipboard Linux: user-gated
  Ctrl-Shift-C/V, daemon traps, CLIPBOARD_REQ/DATA, global
  clipboard file, VM cannot force; Windows QWT instead
  requires rpc-clipboard (qubes.ClipboardCopy/Paste qrexec
  services), core-agent-windows = qrexec/RPC agent.
  Windows seamless: GUI agent + custom video driver cutting
  per-window rects from guest display (not true per-window
  composition buffers; polling window tracking, hooks TODO
  in README); QWT docs: Win7 seamless, Win10/11 preliminary
  experimental, driver not fully compatible (double windows
  Win11 25H2, menu/resize/seamless-switch hazards), unsigned
  drivers/testsigning historically. Transfer to RustyTree
  SECONDARY-shell projection only: agent/daemon split,
  per-window lifecycle+configure both ways, damage rects,
  shared-buffer grant/capability instead of pixel copy over
  control channel, focus-gated input, user-gated clipboard
  with explicit copy/paste gesture, origin frame/title
  labelling, fullscreen<->seamless mode switch
  (qubes.SetGuiMode), monitor-layout message. Does NOT
  transfer / must not replace membrane: Xen vchan/grant
  tables/dom0/GuiVM, Xorg dummy+shmoverride host, Windows
  video-driver seamless as primary path, qrexec core agent
  as heart control plane wholesale, GPL code into private
  core. Membrane (Wine+genuine DLLs, HWND->Wayland) remains
  canonical; Qubes pattern only if Tiny10 secondary shell
  must project individual windows. Unresolved: current
  Win10/11 agent stability, exact only/or-later per file,
  Wayland host daemon (upstream X11-tied; qubes-gui-rust
  exists as protocol-library effort, not verified here).

## openc2e donor verify (2026-12-13, pattern only)
- openc2e/openc2e @ dfcd46f2d6748f6fedc8ba61c3269bdf02956786,
  COPYING = LGPL-2.1, per-file headers LGPL-2-or-later.
  No code/assets copied or run; clone inspected in /tmp only.
- Mechanism: Creatures engine (C++/SDL/Qt, CAOS runtime);
  brain fragmented into lobes (c2eLobe neuron grids,
  gene-defined) + tracts (c2eTract dendrites src->dest),
  c2eSVRule per neuron, biochemistry chemicals/decay,
  c2ebraincomponentorder update ordering. Upstream status:
  agents/biochemistry work, C3+ creatures somewhat,
  C1/C2 creatures do not work, serialization incomplete.
- Fragmentation pattern -> NORNBRAIN (norn-fix/norn_brain.py,
  original): perception/concept/drive/attention/decision
  lobes, typed tracts bounded-learned from verified outcomes
  only, dirty-lobe incremental recompute (measured counts),
  pain/reward/fatigue chemical decay. Instinct classes
  (never-guess, hard-refuse) bypass learning; boss order
  safety > consent > heart truth > budget unchanged.
  Donors 24 -> 25.

## Observability donor audit (2026-12-13, pattern only, no code copied)
| Donor | License (verified) | Mechanism | RustyTree fit | Verdict |
|---|---|---|---|---|
| google/perfetto | Apache-2.0 | trace record/visualize/SQL; ingests Chrome JSON/perf/pprof; protobuf rings | door/escalation/present timelines opened locally in Perfetto UI | ADOPT FORMAT ONLY: original flag-gated Chrome JSON exporter norn-fix/trace_export.py; no SDK/daemon |
| aya-rs/aya | MIT OR Apache-2.0 (eBPF template GPL-2.0-or-MIT) | pure-Rust eBPF loader, no libbpf/bcc, BTF, maps | future Tier-0 eBPF observer (syscall/door sensing) | DEFER: needs privileged loader; container/VM first, never straight on Mikal PC; observer-only |
| anyprobe | UNVERIFIED - no canonical project found in search 2026-12-13 (results were unrelated probe/Aprobe/iProbe) | unknown | unknown | REJECT until exact repo/license named; do not adopt on a name |
| SQLite | public domain | embedded ACID, WAL, synchronous=FULL, single-writer | durable orchestration inbox/outbox | ADOPT SHAPE (already chosen): stdlib sqlite3 WAL+FULL, transition before side effect |
| OpenTelemetry | Apache-2.0 | traces/metrics/logs APIs, OTLP, collector pipeline, semconv | attribute naming discipline | PATTERN ONLY: no SDK/collector (daemon+network weight); local export first |

Exporter rollback: RUSTYTREE_TRACE_EXPORT unset = inert no-op;
nothing in live path imports trace_export; delete file = full rollback.
Tests: test_trace_export + test_norn_perf + test_norn_brain 24/24 OK.
Donors 25 -> 29 (anyprobe not added: unverified).

## jgarzik/nk donor verify (2026-12-13, pattern only)
- jgarzik/nk @ 72723f8f1db8953eb3013841432fc1f905ad646e,
  MIT License (repo LICENSE + GitHub license field, verified
  2026-12-13). Created 2026-11-25, 1659 commits, Rust.
  No code copied or run.
- Mechanism: clean-room #![no_std] Rust NT kernel + HAL
  (nkkrnl.exe + nkload UEFI loader), drop-in replacement for
  ntoskrnl.exe/hal.dll x86-64+arm64; unmodified Win10
  19041-19045 drivers/user-mode above kernel boundary
  (smss/csrss/winlogon/win32k/cmd claimed under QEMU);
  SSDT 471 + shadow 1316, ALPC, registry hives, IRQL/SMP/SEH,
  oracle-diffed vs Win10 19045.2006 VM, no-fake-success
  trapped imports, zero external crates, lib/ portable
  state machines host-unit-tested. Not yet: full NTFS
  interactive desktop shell (userinit->explorer), bare metal.
- RustyTree mapping: pattern/reference only. Genuine NT
  mini-nucleus heart stays canonical (Mikal: keep heart,
  no NornNT skeleton replacing it); NK is the shrink-target
  proof shape - which NT responsibilities a Rust kernel can
  own, SSDT/shadow-SSDT/ALPC/registry semantics reference,
  oracle-diff + trapped-import ledger pattern for Norn
  verification. MIT would permit code reuse, but adopting
  NK as heart = replacing genuine NT truth, not adopted.
  Donors 29 -> 30.

## ostrich/neptune-win11 donor verify (2026-12-13, pattern only)
- ostrich/neptune-win11 @ ca0de6d9336a438b3d9355fcf39ed043181eaee7,
  NO LICENSE file in repo root, GitHub license field absent
  (verified 2026-12-13): all-rights-reserved by default,
  pattern only, no code copied/run. 9 commits, v0.2 experimental.
- Mechanism: rootless Podman container, KVM QEMU Win11 VM
  GPU-accelerated without PCI passthrough; virtio-gpu +
  virglrenderer Neptune backend wire protocol 2 (UTM
  macos-next pin), guest Mesa Venus (Vulkan) + Zink (GL4.6)
  drivers cross-compiled with MS SDK/WDK headers, DXVK D3D11
  + VKD3D-Proton D3D12 via directx-native ABI; unattended
  Win11 Pro install from user ISO, drivers at first sign-in,
  Wayland viewer, 8vCPU/8GiB default, 128GiB qcow2.
  Claimed checks NVIDIA 25H2 only; AMD/26H2 pending.
- RustyTree mapping: secondary heart-GPU pattern only
  (Venus/VirGL guest graphics without VT-d, container
  packaging, unattended install shape). Membrane avgpu
  D3D->Vulkan->Wayland canonical; heart is Tiny10 Win10
  not Win11, container here has no KVM. Components keep
  own licenses (QEMU GPL, virglrenderer/Mesa MIT, DXVK zlib,
  vkd3d-proton LGPL) - verify per component before any use.
  Donors 30 -> 31.

## gilnett/wstrace donor verify (2026-12-13, pattern only)
- gilnett/wstrace @ 37b36798fd79b798d0f5f8c67a8b7391eb5595ae
  GPL-3.0-or-later (GitHub license + LICENSE, verified
  2026-12-13), Rust, 68 commits. Derivative-separate:
  pattern only, no code copied/run.
- Mechanism: zero-driver Windows strace/Procmon, 100%
  userland Win32 debug APIs + native ETW consumer
  (I/O, registry, kernel process/network), IP Helper
  sockets, ToolHelp/OpenProcess/VirtualQueryEx; probes ->
  lock-free crossbeam bus -> ratatui TUI / unbuffered
  stream / JSON export; run/attach/all, child tracking;
  standard user default, admin = accelerator unlocking
  system-wide kernel ETW cross-session. Offline, bounded
  in-memory buffer, explicit export only.
- RustyTree mapping: heart-side ETW trace-ingest pattern
  for Norn learning (genuine Windows behavior observed
  userland, no .sys in heart), elevation-as-accelerator
  consent shape, bounded-buffer/explicit-export privacy.
  Membrane trace stays Wine debug channels + trace_export.
  Donors 31 -> 32.

## WSL 3.1 relay pattern (2026-12-13, relay unverified)
- Relay claims, corroborated only by secondary reporting +
  microsoft/WSL localization PR #42444, NOT primary release
  notes read: WSL 3.1.0 pre-release, Keep WSL VM alive
  first-run setting (idle shutdown off, trade idle memory
  for instant start), experimental.memoryPageSize
  small(default)/medium(2MiB host backing, perf vs host
  memory+alloc latency)/large(reserved, rejected),
  WSL2 VM management refactored behind HCS (Host Compute
  System) backend, WSLC shared VM backend interface.
- RustyTree mapping pattern only: heart keep-alive as
  explicit user setting (active cooperating heart, pause
  only when not needed - already canonical), backing page
  size knob for heart VM memory, single VM backend
  interface (QEMU now, KVM/HCS-like later) behind
  VMRuntime. No code, no config copied. Verify against
  primary microsoft/WSL release before any use.

## MobtgZhang/nt61-core donor verify (2026-12-13, pattern)
- MobtgZhang/nt61-core @ bf7fdeab921435ff52fb6c2a1db1f6982d097b49
  MIT License (GitHub + LICENSE, verified 2026-12-13),
  Rust, 818 commits. No code copied/built/run.
- Mechanism: Win7 SP1 NT6.1.7601-inspired OS in Rust:
  UEFI boot, NT-style kernel (proc/thread/sched/VM/handles/
  tokens/syscall dispatch), NTFS/FAT32/ext, generated REGF
  hives, Aero desktop taskbar/start, LogonUI->Explorer,
  built-in apps, VirtIO GPU/block/input; boots QEMU
  x86-64/ARM64/RISC-V64/LoongArch64 desktop (upstream
  screenshots). Win32/WOW64 incomplete: portable x86/x64
  interpreter, checked guest memory, PE load, import link;
  README itself: desktop != arbitrary exe/driver compat.
  Build inputs from user-licensed Win7 SP1 WIM, hash-pinned.
- RustyTree mapping: pattern only - NT subsystem shape,
  registry hive generation, shell/taskbar composition,
  checked-memory PE interpreter bounds. Win7 target, own
  shell/apps; genuine Tiny10 heart remains truth, membrane
  genuine DLLs canonical. Donors 32 -> 33.

## crates tieline donor verify (2026-12-13, pattern only)
- tieline 0.2.2 crates.io, dual MIT OR Apache-2.0
  (verified 2026-12-13). No code copied/run. Distinct
  from npm @nugehs/tieline contract checker.
- Mechanism: capability-scoped local NDJSON IPC tieline/1:
  single JSON line 256KiB bound over Unix socket/Named
  Pipe, compact describe manifest, cursor deltas +
  max_bytes tail, wait/push event frames + in-flight
  cancel, 0700/0600 sockets + SO_PEERCRED/getpeereid +
  per-resource ReadOnly/ReadWrite GrantTable TTL
  constant-time tokens PID binding, discovery under
  $XDG_RUNTIME_DIR/tieline/<tool>-<pid>.sock, Hub pooled
  sessions, optional MCP bridge, serde-only deps.
- RustyTree mapping: membraned/Norn knock IPC pattern -
  capability grants per door, cursor/journal deltas,
  push-not-poll, peercred+PID binding, bounded frames.
  Existing AF_UNIX membraned stays; adopt shapes only.
  Donors 34 -> 35.

## midnattsol/tieline verify attempt (2026-12-13)
- Search "midnattsol tieline github" found NO such repo;
  results were nugehs/tieline (npm contract checker, MIT)
  and knoxgraeme/tieline. crates.io tieline 0.2.2 already
  carded MIT/Apache-2.0 pattern. midnattsol attribution
  UNVERIFIED - do not cite URL/license until primary
  source read. No donor count change.

## aurora-proton 11.9-2 donor verify (2026-12-13, pattern)
- aurora-silicon/alarm-aurora MIT (repo license verified
  in search result 2026-12-13); aurora-proton 11.9-2 is
  an OPEN PR #691, not merged/released at read time.
  No code copied/built/run.
- Mechanism: GE-Proton11-9 native ARM64 (Apple Silicon)
  with rebuilt ntdll SVE/SME signal-frame fix; 11.9-2
  packages matching FEX Wine DLL+Unix pair
  libarm64ecfex/libwow64fex from source pinned to host
  fex-emu 83f95809, llvm-mingw PE + native UnixLib;
  ABI verify exact PE exports/ordinals/imports, Unix
  GLOBAL exports, no added NEEDED/GLIBCXX floor, RPATH;
  manifest per-file SHA256 replacements, per-user
  revision dir with rollback, corresponding source tar.
  Components keep licenses: Wine LGPL, GE-Proton, FEX MIT.
- RustyTree mapping: pattern only - matched DLL/Unix
  pair packaging, ABI-surface verification vs original,
  manifest+rollback revision dirs, source correspondence.
  ARM64/FEX not current x86-64 Ivy path. Donors 35->36.
- Arms NDJSON protocol card: ARMS_NDJSON_PROTOCOL.md
  (unix socket grant TTL PID / named pipe, tieline shape).

## io_uring folio bvec coalescing pattern verify (2026-12-13)
- Verified lore: registered huge-page buffers coalesced
  one bvec per folio (a8edbb424b13 multi-hugepage, 2024);
  bv_offset/bv_len are unsigned int while folio_shift is
  64-bit: buffer >=4G into folio truncates offset, whole
  16G folio bv_len truncates to 0, io_import_fixed skips
  past single folio. Fix 2026-12-11/13 (Axboe, linux-next
  b24e8943f901): don't coalesce folios that don't fit in
  a bvec, fall back one bvec per page. Related aaa55c8f:
  truesize charge offset_in_page(bv_offset) only.
- RustyTree door-buffer pattern: coalesce adjacent door
  buffers into one descriptor ONLY if offset+len fit
  descriptor width; else fallback per-page/per-door
  descriptors, never truncate. Charge/account only
  in-page offset. Falsifier: descriptor len 0 or offset
  wrap = defect, demote coalescing for that door class.
  GPL kernel pattern only, no code.

## QEMU TCG victim TLB interval tree verify (2026-12-13)
- Verified lore: Henderson [PATCH v3 00/51] accel/tcg:
  Convert victim tlb to IntervalTree, 2026-12-12, refresh
  of 2024 RFC 23 / v2 54. Proposal, NOT merged.
- Mechanism: replace 8-entry fully-assoc victim TLB with
  IntervalTreeRoot in CPUTLBDesc caching every active TLB
  page; tlbtree_hit replaces victim_tlb_hit; all targets
  to tlb_fill_align, drop tlb_fill. Goal fewer guest PT
  walks, large pages, user-only softmmu later.
- Perf caveat verified: 2024 Bouvier debian x86_64 boot
  64s -> 82s (1.3x regression), Henderson not reproduced,
  still uninvestigated in refresh reporting.
- Tiny10 pattern: heart is QEMU TCG/MTTCG Nehalem 3vCPU;
  benchmark BEFORE adopting: same Tiny10 boot-to-agent +
  shell-services wall time, stock vs patched QEMU, 3 runs
  each, report median. Do not build/apply 51 patches
  without explicit order; GPL pattern only.

## nativ64 donor pattern (2026-12-13)
- Ybucaille/nativ64, Rust, Apache-2.0 (verified gh api
  2026-12-13, stars18 forks3, pushed 2026-12-13T23:43Z;
  NOT MIT). Windows/Xbox host APIs reimplemented natively
  on Linux, no Wine/Proton, function by function, base-
  agnostic thin adapter, exports Windows x64 calling
  convention lookup module!function, Rust+C entry.
- Scope per README: host APIs (CRT, sync, handles,
  threads, heap, time, modules) + console service stubs,
  PE loader, D3D12 recorded commands replayed Vulkan 1.3
  own backend Wayland swapchain. Historical snapshot
  476/697 host functions 68.3%; early not playable,
  title boots 3D world 90min, final image black lighting
  step 6/8. No game/console files shipped.
- RustyTree pattern: membrane function-by-function native
  Rust WinAPI doors with exact struct layouts (SRWLOCK/
  CRITICAL_SECTION), futex sync, import-map coverage
  accounting per module!function, adapter thin/base-
  agnostic. Apache-2.0 code reuse possible with notice;
  no code copied/run this lane, pattern only until audit.

## native-ipc-core 0.7 donor pattern (2026-12-13)
- native-ipc-core 0.7.0, MIT OR Apache-2.0, ro-ag/native-ipc-rs
  (crates.io 2026-12-14). Modules: layout (canonical
  multi-region layouts + hostile-memory validation), mapping
  (mapping-owned regions, duplicate safe writer binding
  prevented), slot (release/acquire publication, snapshot
  rechecks, acknowledgements). RegionSpec role/writer-endpoint/
  slot_count/payload/ack_count; AckRoute owner/target/slot/cell;
  LayoutLimits mapping/slot/ack/payload caps. Payload in shared
  memory stays hostile: copy out, recheck bounded metadata.
- RustyTree mapping implemented pattern-only, no code copied:
  norn-fix/door_shm_layout.py -- membrane knock region
  (initiator writer), heart/NK answer region (responder),
  norn ack region (broker); locally calculated deterministic
  offsets + layout_id + epoch, hostile header/region-table
  validation whole-refuse, duplicate writer spec+binding
  refused, slot seq odd/even publish, snapshot recheck
  seq/length/tag, ack routes validated vs topology.
  test_door_shm_layout 8/8, +vmruntime_dual 18/18.
  Not live-wired into membraned knock path yet; sealed memfd
  ring in vmruntime_dual remains the live local bridge.

## Lancelotbronner/rust-wine donor pattern (2026-12-13)
- Rust, 0 stars/0 forks, created 2026-05-09, pushed 2026-11-01,
  4 commits, ~28KB, NO LICENSE (all rights reserved; pattern
  only, no code copy). README: in-progress Wine-in-Rust PoC,
  not identical/compatible with Wine.
- Mechanism: workspace protocol/windows-kernel/loader/windows/
  dll/ntdll. Loader reserves low 8GB + top-down areas via
  link_section zero-fill (Wine preloader shape), main exits 1,
  __wine_main dlopen commented out. Protocol: KernelSocket
  UnixStream process socket + per-thread sockets received via
  SCM_RIGHTS fd passing (nightly unix_socket_ancillary_data),
  serde_json WineRequest::Ping/WineReply::Pong only, NT timeout
  types. windows-kernel: clock/fd/net/process/server/thread
  skeleton. ntdll dll: process/thread stubs.
- RustyTree verdict: membrane already far beyond (Wine 12 fork
  + genuine DLLs + NK). Only reusable ideas: per-thread socket
  fd-passing shape (already have membraned/NKVC/grant sockets),
  reserved-area link_section trick. No adoption, no code.

## kernalix7/winpodx heart donor pattern (2026-12-13)
- MIT, Python, 2187 stars/104 forks, created 2026-04-08,
  pushed 2026-12-14, v0.12.1 beta. Windows pod: dockur/windows
  in rootless Podman (Docker/manual RDP alt), KVM required,
  FreeRDP RemoteApp/RAIL per-app native Linux windows with
  icons/WM_CLASS/file associations, bearer-authed HTTP guest
  agent (PowerShell), app discovery Start Menu Win32+UWP ->
  .desktop entries, reverse-open Linux apps in guest Open-with,
  clipboard/audio/printers/tsclient home, USB/PCI passthrough,
  pod auto-pause idle/wake on launch, stalled-guest recovery,
  password rotation, disk grow, doctor/setup wizard, Qt6 GUI.
  Bare-metal disguise opt-in (VM-detection evasion) -- REJECT
  that piece, anti-cheat/stealth fence.
- RustyTree verdict: heart packaging/projection pattern only,
  same class as WinBoat/WinApps/dockur already inventoried.
  Useful: idle pause/wake lifecycle, discovery->desktop-entry
  registration, agent keepalive/respawn, doctor checks,
  reverse-open controlled listener. NOT membrane, NOT NK,
  RemoteApp pixels are secondary projection, never primary.
  MIT code reuse possible with notice; none copied.
