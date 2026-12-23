# Weave map — already-built arms off NK

2026-12-22. Mikal: "everything you need to weave together is already
pretty much built and no one's noticed it... There's more too."
Arms off NK: NK already runs NT, upstream NK is not fixed here.
UE-V + parts of NK + Wine Mono; do what Wine sucks at for Wine.
Rope: appcompat launch-plan -> NK mediator hive -> UE-V apply ->
Mono/.NET launch -> UE-V capture on exit -> seat fence svc79.

Status key: INTEGRATED = glue in tree, container-proven (membrane).
CANDIDATE = verified piece, not grabbed. Nothing here is PC-proven;
Mikal is the bare-metal tester.

## Integrated this lane

| Piece | Verb | License / activity | Weave point | Blocker |
|---|---|---|---|---|
| WinPriv (NoMoreFood/WinPriv) | Finished launcher, Detours-fork intercepts registry reads (`/RegOverride`, `/RegBlock`, `/PolicyBlock`), file access (`/FileRedirect`), admin membership (`/AdminImpersonate`), server edition, privileges, clock, MAC/host, in target + descendants | MIT (Bryan Berns), C++, commits 2026-12-22, v1.7.0.0 | `nk-stack winpriv-argv` turns applied launch-plan + explicit overrides into WinPrivCmd argv; admin-spoof/elevate -> `/AdminImpersonate` (no UAC claimed); unmapped actions reported, never faked | Donor not vendored/built: upstream needs VS v145 + Windows SDK, container has MinGW only, donor tree failed execution-risk check (read as text only). Running it is a guest/PC step. Version-lie has no WinPriv switch |

Evidence: nk-stack 24/24 tests; real CLI run
`launch-plan oldgame.exe --layers '~ RUNASADMIN WINXPSP3'` then
`winpriv-argv` printed `/AdminImpersonate /RegOverride ... oldgame.exe
-windowed`, unmapped `version-lie(WINXPSP3)`; malformed override
refused exit 1. Membrane only.

## Shim application / per-app redirection candidates

| Piece | Verb | License / activity | Weave point | Blocker |
|---|---|---|---|---|
| Microsoft PSF (microsoft/MSIX-PackageSupportFramework) | PsfLauncher + Detours fixup DLLs: FileRedirection, RegLegacy (HKCU access), EnvVar, DynamicLibrary, config.json per app | MIT, C++; Microsoft fork stale, TimMangan fork active (wiki, ~3y newer) | Same slot as WinPriv, MSIX-shaped; fixup config generated from launch-plan | No registry-value override (RegLegacy is access-shape only); MSIX container assumptions |
| Sandboxie-Plus core (sandboxie-plus/Sandboxie) | SbieDrv+SbieSvc+SbieDll: per-box file/registry copy-on-write, private hive per box, merged view | GPL-3.0 core, custom Plus UI license; active, v1.18.8 | Fence semantics donor: box = mediator root shape, UE-V capture = box diff | Kernel driver signing; GPL core; Windows-only |
| EasyHook | Managed .NET hooks over unmanaged APIs, inject Framework assemblies/native DLLs | MIT, old (Framework 3.5/4.0 era) | .NET shim handlers under Mono | Stale; injection model |
| Reloaded.Hooks | Managed native-function hooks, custom calling conventions, hook-the-hooks, mid-function asm hooks | LGPL-3.0, C#, updated 2026-11-06; Hooks-rs no_std Rust rewrite WIP not usable | Hard-case hooking arm; Rust rewrite fits trunk when usable | LGPL; C# today |
| Detours / MinHook / SafetyHook | Native inline hooking libraries | MIT / BSD-2 / MIT-ish | Library under PSF/WinPriv-class arms | Library, not finished verb |

## Profile / settings / registry candidates

| Piece | Verb | License / activity | Weave point | Blocker |
|---|---|---|---|---|
| SuperGrate (belowaverage-org) | GUI driving USMT ScanState/LoadState, remote/local profile migration | GPL-3.0, C#, updated 2026-12-18, v1.5.1.0 | USMT catalog seeding profile, UE-V live-syncs after | Needs genuine USMT binaries; GPL |
| nt-hive (ColinFinck) | Rust read of REGF hives NT4-Win10, no_std | GPL-2.0-or-later, 0.3.0 2025-01-21 | Host-side hive read beside in-tree nk-registry | Read-only by design; GPL |
| nt_hive2 | Rust forensic hive parser, deleted-cell recovery | GPL-3.0, 4.2.5 2026-12-21 | Hive diff/forensics for capture verification | GPL-3.0 |
| WiX Dark | Decompile MSI -> WiX XML + payload files | WiX 6+ Open Source Maintenance Fee; v3 MS-RL | Unpack installers without Windows Installer service Wine is weak at; registry map -> mediator | License change v6; custom actions decompile as stubs |
| PSAppDeployToolkit | PowerShell deployment wrapper | LGPL | Installer arm scripting shape | PowerShell in guest |
| UE-V itself | Settings templates, apply/capture HKCU+Roaming | Closed, Windows Enterprise/MDOP (extended support ended 2026-04-14) | Already rope knot; genuine binaries copied off install, never committed | No open variant; agent driver import closure unproven in NK |
| UE-VUtils (xenoguy) | PowerShell/WPF GUI for UE-V .pkgx settings packages, restore specific packages | GPL-3.0 | Package inspection/restore shape for uev-bridge | PowerShell in guest; GUI only |

## Transport / ivshmem / seat candidates

| Piece | Verb | License / activity | Weave point | Blocker |
|---|---|---|---|---|
| virtio-win ivshmem+viosock+viofs+viogpu | Signed-driver family: shared ring, vsock seat channel, fs, gpu | BSD-3-Clause, active | viosock replaces TCP 27351 control (no NAT/firewall); ivshmem ring for frames/data | Self-built unsigned/test-signed; stock ivshmem single-client |
| QEMU ivshmem-plain / doorbell | Shared-memory BAR, MSI doorbell wake | GPL-2.0 device | Plain = poll ring (1.1-2us class), doorbell = wake without polling | Doorbell needs ivshmem-server + MSI-X; driver signing. Driver-conflict note: one ivshmem device per consumer, do not share BAR across Looking Glass + seat |
| Looking Glass / kvmfr | ivshmem frame ring + host client | GPL-2.0, B7 | Frame transport pattern | Assumes passed GPU/IDD; kvmfr Linux host module |
| SharedGL (dmaivel) | ivshmem command ring, multi-client KMDF driver mapping BAR2 to userspace | License unverified, ~2026-04 | Exact seat-ring driver shape | OpenGL-only, test-signed, Win10-only |
| WinFsp / Dokany | Userspace filesystem driver | GPLv3+FLOSS exception / LGPL+MIT, active | Host share/prefix/profile as guest drive, virtio-fs alternative | Signing (WinFsp ships signed) |
| WinSW | Wrap any exe as Windows service | MIT, C#, v3 dev | Seat agent/UE-V sync/Mono launcher as guest services | .NET Framework dep; session-0 vs interactive split still needed |
| SPICE vdagent pattern | System service + per-session agent over virtio-serial | LGPL | Seat service topology template | Protocol baggage |

## GPU / D3DKMT candidates

| Piece | Verb | License / activity | Weave point | Blocker |
|---|---|---|---|---|
| Yttrium viogpu3d | WDDM KMD + Mesa UMD: D3D9/10/11, Vulkan/Venus, GL/Zink to host Vulkan | BSD-3+MPL parts, alpha 2025-09 | Guest D3D -> host GTX 1060, no dedication | Alpha, Intel Arc qualified not 1060, test-signed |
| Venera | Win11 D3D9-12/Vulkan/GL via DXVK+vkd3d-proton -> virtio-gpu | Unverified, released 2026-11-29 | Same slot, no host changes claimed | New/small, license/signing unverified, Win11 vs NK Win10 |
| UTM viogpu-wddm/Neptune | Full WDDM + Mesa D3D UMD + Venus ICD | Unverified, active 2026 | Same slot | Fork, VS2022+WDK build, signing |
| LSW accel-virt avgpu | Patched QEMU virtio-gpu-av, host executor, per-app Wayland, D3D12/11/Vulkan/GL | Apache-2.0 root, mixed components, v0.3.5 | Closest shape, already donor | Patched QEMU fork, Win11 guest |
| DXVK + vkd3d-proton | D3D8-11->Vulkan, D3D12->Vulkan DLLs | zlib / LGPL-2.1, active | In guest/prefix feeding Venus ICD | Needs Vulkan 1.3-class ICD under it |
| Mesa Venus/virglrenderer | Vulkan serialization over virtio-gpu to host renderer | MIT, Mesa 26.3.3 | Host side on GTX 1060 | Verify Pascal driver branch vs Venus requirements |
| libdxg/dxgkrnl | D3DKMT-over-ioctl ABI | MIT/GPL-2.0 | ABI shape reference for seat GPU channel | Reversed direction (WSL), VMBus peer needed |

## Logon candidates

| Piece | Verb | License / activity | Weave point | Blocker |
|---|---|---|---|---|
| LSA-secret autologon (Set-AutoLogon pattern) | Winlogon keys + password as LSA secret, no credential provider | MIT gist pattern | Route around NK logon credential wall from our arm, overlay-side | Admin-readable secret; needs admin to set |
| CredProvider.NET | Minimal ICredentialProvider in C# | MIT, archived 2022 | Autologon tile skeleton pulling seat credentials | Archived, .NET COM in LogonUI |
| multiOTP CP | Maintained V2 credential provider Win7-11 | Apache-2.0, 2026-10 | Modern CP plumbing, strip 2FA | PHP payload shape |
| pGina | CP + boot service + pipe plugins | BSD-3, dead 2018 | Architecture template only | Dead upstream |

## Bottom line

Already built, in order of weave value: WinPriv (integrated glue,
guest run pending), PSF TimMangan fork, virtio-win viosock+ivshmem
(seat transport upgrade), Sandboxie core semantics, SuperGrate/USMT
catalog, WiX Dark unpack, Yttrium/Venera GPU arm, LSA autologon.
No new donor code grabbed this lane beyond WinPriv evaluation;
candidates recorded, not vendored.

## Addendum — second search lane

| Piece | Verb | License / activity | Weave point | Blocker |
|---|---|---|---|---|
| hivex (libguestfs) | Read AND write hives, `hivexregedit` merge .reg | LGPL-2.1 lib, C, 1.3.26 Dec 2026 | Only verified offline hive writer: build/merge mediator hive host-side, merge capture back; nt-hive/regipy read-back verify | From-scratch creation vs template, security descriptors, LOG replay unverified |
| Notatin | Rust offline hive parse incl. transaction logs, JSONL export | Apache-2.0, crate 1.0.1 2023 | Capture diff/audit | Read/export only |
| regipy | Forensic hive parse/diff, log apply | MIT, Python, v6.6 Dec 2026 | Capture vs applied diff | Read-only, speed |
| MigrationMerlin | Scriptable USMT wrapper, SMB, AES store, dry-run | MIT, young 2026 | USMT arm alternative to SuperGrate | Needs genuine USMT, admin, SMB 445 |
| msitools / lessmsi | MSI extract tables+files, msitools Linux-native | C libmsi / MIT C#, active | Host-side unpack before launch-plan; extracted tables are claims, not installed truth | No condition/custom-action evaluation |
| sdbtool | Pure-Python SDB -> XML/JSON, no apphelp.dll | MIT, updated 2026-07-04 | Read sysmain.sdb to choose shims at plan time | Read-only |
| CustomShim | Starter custom AppCompat shim DLL | No license found, 2020 | Pattern only: reimplement cleanly, do not lift | Unlicensed, ShimDBC/sdbinst dependent |
| PortableApps Launcher | INI registry/file swap-in/out around launch | Mixed GPL/LGPL/MIT, NSIS | Driverless/hookless fallback if injection fails in NK | Crash leaves host mutated, races, no merged view |
| chezmoi | Declarative file-settings apply/capture, Windows supported | MIT, Go, active | File-settings sync beside UE-V | Files only, no registry |
| MSIX SDK | Cross-platform pack/unpack, Registry.dat/User.dat payloads | MIT, C++, active | Container format donor | Runtime VREG merge is Windows appmodel, not in SDK |
| MinHook / PolyHook 2 | Minimal / full inline+vtable+IAT hooking | BSD-2 v1.3.4 2025 / MIT C++20 | Smallest Detours alternative under custom fixup | No injection, no policy |

Ranking refinement: TimMangan PSF is strongest candidate arm after
WinPriv, gate is proving its Win32 hooks see Mono-app traffic under
NK (if Mono bypasses kernel32/advapi32, hook ntdll via MinHook).
Hive write path is hivex or nothing among verified pieces.

## Addendum — WABI (Mikal order 2026-12-22 ~18:24 PST, "get the WABI somehow")

Relevance, plain: this is an arm off NK, NK untouched, nothing here
fixes upstream NK. WABI is not a Win32/NT runtime and cannot run
RustyTree's target apps; it is a pattern donor for the native
core-library translation seam — replace only the lowest DLLs with
native code answering host calls, let every genuine DLL above them
run unmodified, per-app native windows, no PC hardware emulation.
That is the same shape as NK answering NT semantics under genuine
DLLs, one generation earlier (Win16, not NT).

| Piece | Verb | License / activity | Weave point | Blocker |
|---|---|---|---|---|
| Sun Wabi 2.1/2.2 (Windows Application Binary Interface) | Native translated `user.dll`/`kernel.dll`/`gdi.dll` redirecting Win16 calls to Solaris/X equivalents; all other Windows DLLs genuine, from a required Windows 3.1/3.11 install; app code native on x86, dynamically translated+cached on SPARC/RISC (Hot Chips VIII: translate on first reference, per-segment dispatch, no interpreter hybrid); apps in own X windows, no desktop-in-a-window, no DOS/PC hardware emulation | Closed commercial, SunSoft; discontinued Dec 1997, final 2.2 rev E Solaris 2.6 only; no source leak or open reimplementation found | Pattern only: three-DLL native seam + genuine upper DLLs + native per-app windows validates NK-mediator/genuine-DLL split; translation-cache design is reference if a non-x86 host ever matters | Binaries are SPARC/x86 Solaris, AIX, HP-UX, SCO, Caldera Linux (2.2, $199, 1996, one-user license, no FTP/shareware) — none loadable on x86_64 Linux, Win16 only, needs licensed Windows 3.x. Archive copies exist as listings only: archive.org `SolarisWabi_21` (Wabi 2.1 Rev A Jul 1995, 124.7M ISO, not downloaded), Solaris Desktop bundle with Wabi 2.1, Caldera Wabi 2.2D preinstalled OVA via Virtually Fun. Sun/Microsoft binaries never committed to this repo |
| Willows TWIN / Toolkit | Open counterpart: TWIN16+TWIN32 libraries + platform abstraction layer, binary hosting (`xwin`/`libtwin.so`) and source porting | LGPL-2.0 (GNU Library GPL v2, 1997), source released; mirror survives (github nepx/twin) | Only grabbable code in this family if Win16 seam ever needed; DOSEMU absorbed parts under GPL | 1997 Win16/early-Win32 API, X11-era, unmaintained; still not NT semantics — NK already answers those |

Exact blocker: there is nothing to vendor. WABI-the-binary is
closed, Win16, wrong OS/arch, and needs a Windows 3.x license;
WABI-the-pattern is already RustyTree's shape. Getting it means
recording the seam design here, not integrating code. Membrane:
web/archive listings read only, no ISO downloaded, nothing run.
