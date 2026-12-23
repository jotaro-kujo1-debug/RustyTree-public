# Sync suites donor map — better than RDP shape

Date: 2026-12-23. Mikal: are you also looking for suites that would help,
synchronization better than RDP shape. Yes.

Relevance plain: Windows apps native-like on Linux, guest OS as drawbridge,
Linux as DWM. Sync windows, clipboard, input, files, settings, tray, audio
as separate semantic channels; frames as shared surfaces, not encoded RDP
pixels where the machine is the same machine.

Method: official release + code/docs first, browser search. `tvly` missing
in container, no Tavily claim. Dates/versions as official pages/search index
reported 2026-12-23; re-verify at lift. Closed products pattern only.
Companion: `donors/guest-forwarders.md`, `lx-services/drawbridge/`,
`lx-services/shell-merge/`.

## Verdict

No single suite does it. Winning splice:

1. **Window tree sync** — RAIL-shaped lifecycle messages (HWND, geometry,
   z-order, focus, title, icon, show/hide/close) guest to host; host owns
   Wayland surfaces, taskbar, borders. Donor: IronRDP rail crates (Rust,
   MIT OR Apache-2.0), FreeRDP behavior reference (Apache-2.0).
2. **Frame present** — per-window shared surface, IVSHMEM/dmabuf ring,
   damage rects + fence/present-ack. Donors: Qubes per-window grant-mapped
   composition buffers (GPLv2, Xen), Looking Glass KVMFR dmabuf (GPL-2.0,
   whole desktop). This is the better-than-RDP step: no encode/decode.
   Thumbnails host-derived by scaling same surface; no suite ships a
   thumbnail channel, do not design one.
3. **Clipboard** — own seat agent both sides: format advertisement,
   delayed rendering on paste/drop, `CF_HDROP` path list translated to
   `text/uri-list` over virtio-fs shared root, virtual files streamed via
   `FileContents`/`FileGroupDescriptor` on demand. Nobody ships OLE
   virtual-file drag Win<->Linux. Citrix format allow-list + Qubes
   user-intent gate as policy pattern.
4. **Input** — host to guest pointer/keyboard over ring/doorbell, focus
   routed by host compositor. Donors: Looking Glass B8 direct input,
   Lan Mouse Rust Wayland capture (GPL-3.0, no clipboard), Deskflow
   v1.27.0 portal clipboard+input (GPL-2.0+OpenSSL exception).
5. **Tray/toast** — own build. Guest ManagedShell NotificationArea +
   WinRT `UserNotificationListener`, forward icon/tooltip/menu items/
   toast + click-back; host StatusNotifierItem + freedesktop
   notifications. No maintained Win-to-Linux tray+toast suite exists.
   Citrix tray redirection (2212+) and Parallels tray-in-menu-bar are
   pattern proof it belongs in the suite.
6. **Files/associations** — one shared profile root (virtio-fs/WinFsp),
   Parallels shared Desktop/Documents/Downloads UX target, WinPodX
   reverse-open + discovery, WinApps Linux-to-Windows MIME generation
   (license audit per file). Reverse + live association sync own-build.
7. **Settings/profile** — UE-V XML template model (product dead, MDOP
   support ended 2026-04-14; idea live) implemented ourselves over
   Syncthing transport (MPL-2.0, local-only, never live hives) +
   chezmoi declarative apply (MIT) + hivex offline hive work
   (LGPL-2.1 lib). FSLogix profile-container attach + redirections.xml
   exclusion model as pattern; minifilters/license gate not liftable.
8. **Audio** — Scream IVSHMEM guest playback to PipeWire today
   (MS-PL, one-way, no clock sync), ROC Toolkit host transport
   (MPL-2.0, FEC/clock resync, no Windows endpoint), Virtual Audio
   Driver endpoint pair (MIT+MS-PL, beta/test-signing). Mic return
   exists in none as shipped; own second channel.
9. **App bubble** — MSIX/App-V merged-read COW > package > native,
   writes COW only; PSF fixups. Microsoft pattern, sequencer/server
   proprietary, App-V server support to 2029-10-09.
10. **Shell state** — ManagedShell 0.0.379 (Apache-2.0) guest
    Tasks/NotificationArea, RetroBar 1.22.122 (Apache-2.0) Olive bar,
    Open-Shell 4.4.198 (MIT) classic Start, Qt Bridge for C# 0.5.1
    Technology Preview (LGPL-3.0-only/commercial) shared QML, host
    layer-shell-qt under KWin. Settings files become sync payload.

Best next wiring thread: seat clipboard agent membrane — format
advertisement, delayed render, `CF_HDROP` <-> `text/uri-list` path
translation over shared root, virtual-file `FileContents` stream on
demand, format allow-list, fail-closed stale/unknown. It is the sync
job every suite leaves missing, and it rides existing shell-merge /
drawbridge records. Membrane first; guest run only Mikal exact yes.

## Seamless suites compared

| Suite | License/activity | Guest/host | Sync jobs | Seam/credit/risk |
|---|---|---|---|---|
| XP Mode/Virtual PC ICs | Proprietary, dead Win7/XP | Guest Integration Components+Publisher; host Vmsal/RDP RemoteApp proxy windows | Windows/taskbar/Start, clipboard, host drives, association publishing, tray, input; frames RDP | Pattern checklist only, Microsoft. Still RDP pixels. https://learn.microsoft.com/en-us/archive/blogs/windows_vpc/three-modes-of-windows-xp-mode |
| VMware Unity/Tools | Proprietary Broadcom; Unity removed Workstation 17.6/Fusion 13.6, broken Tools >=12.4.0 | Guest vmtoolsd/SVGA/HGFS; host Unity shell | Apps on host desktop/taskbar, clipboard files, HGFS, drag-drop, guest app menu | Pattern: badge identity, app menu. Dead feature, old-Tools pin trap. https://techdocs.broadcom.com/us/en/vmware-cis/desktop-hypervisors/workstation-pro/17-0/release-notes/vmware-workstation-176-pro-release-notes.html |
| Parallels Coherence | Proprietary, active Desktop 26.x | Guest Tools; host macOS Dock/menu-bar | Windows beside Mac apps, clipboard/drag, shared profile folders, bidirectional associations, tray in menu bar | UX gold standard pattern, Parallels. macOS closed, no seam. https://download.parallels.com/desktop/v18/docs/en_US/Parallels%20Desktop%20User's%20Guide/32835.htm |
| VirtualBox Seamless | GPLv3 base+additions since 7.0; ExtPack PUEL; active 7.2 | Guest VBoxTray/VBoxService/drivers; host GUI+HGCM | Windows beside host, clipboard directional, shared folders, drag-drop, absolute mouse; frame = whole display masked | GPL code donor clipboard/DnD/channels, Oracle. Masked frame anti-pattern: breaks host z-order/focus/DWM. https://docs.oracle.com/en/virtualization/virtualbox/7.2/user/guestadditions.html |
| Citrix seamless/HDX | Proprietary, active DaaS/Workspace | Session VDA; endpoint Workspace, HDX channels | Per-app host windows/taskbar/previews, clipboard format policy incl files, drive mapping, FTA publishing, tray redirection 2212+, IME | Pattern: policy/FTA/tray/format allow-list, Citrix. Encoded pixels, enterprise stack. https://docs.citrix.com/us/en/citrix-virtual-apps-desktops/2607-ltsr/seamless/system-tray-icon-redirection.html |
| Qubes Windows Tools | GPLv2, R4.3/QWT 4.2.2, Win10/11 seamless experimental | Guest GUI agent+video driver+qrexec; host qubes-guid/trusted WM | Per-window host windows trusted borders, secure copy/paste intent-gated, explicit file send, tray in GUI protocol, per-window input; frames grant-mapped composition buffers + damage | Closest real seam, Qubes/Invisible Things Lab. Xen grants, driver signing, Win11 bugs, emulated SVGA. https://doc.qubes-os.org/en/r4.3/user/templates/windows/qubes-windows-tools.html |
| WSLg | MIT repo, Weston/FreeRDP own licenses, active inbox | Linux guest WSLGd/Weston/FreeRDP server; Windows host mstsc+DVC plugin | Linux apps individual Windows windows/Start/taskbar, clipboard, app-list icons, RDP input/audio; RAIL/VAIL frames | Mirror pattern app-list/compositor-agent, Microsoft. Inverted direction, RDP-family frames. https://learn.microsoft.com/en-us/windows/wsl/opensource |

## Frame/input presenters

| Project | License/activity | Components | Sync/present seam | Credit/risk |
|---|---|---|---|---|
| SPICE vd_agent | Server LGPL-2.1+, protocol BSD, Win agent GPL-2.0+, Linux agent GPL-3.0+; upstream maintenance ended, nefarius fork signed MSI | Guest vdagent+service, host QEMU spice-server/client, virtio-serial | Clipboard text/image, resolution-follow, file transfer, mouse mode; full-desktop frame only | Pattern + agent code, Red Hat/nefarius. QXL dead-end, separate channels model. https://github.com/nefarius/vd_agent/ |
| Looking Glass | GPL-2.0; B7 stable 2025-03-06, B8-rc1 2026-11-06 IDD/HDR/USB audio/direct input | Guest IDD/host service+IVSHMEM driver; host client, optional kvmfr dmabuf | GPU frame to IVSHMEM shared memory, host EGL present, no encode; whole desktop | Best frame-present seam, gnif/HostFission. Version lockstep, kvmfr host kernel module never by Muse hand on PC. https://looking-glass.io/docs/B7/install_libvirt/ |
| WinBoat | MIT, beta v0.9.2 2026-08-25 | Guest server in container VM; host Electron+FreeRDP | App discovery, RemoteApp native windows | Guest-server pattern, winboat-org/TibixDev. RDP ceiling. https://github.com/winboat-org/winboat |
| WinPodX | MIT, beta v0.13.0 active Dec 2026 | Guest dockur KVM + loopback HTTP agent + Rust reverse-open shims; host Python/Qt6+FreeRDP | Discovery registry/Start/UWP, icons, associations both ways, reverse-open, multi-session | Best reverse-open/agent donor, kernalix7. Young, beta, no GPU accel. https://github.com/kernalix7/winpodx |
| Cassowary | GPL-2.0, stale v0.6 Feb 2022 | Guest Python app; host PyQt5+libvirt+FreeRDP | Early RAIL seamless, bidirectional file open, suspend/resume | Pattern only, casualsnek. Dead. https://github.com/casualsnek/cassowary |
| FreeRDP RAIL+GFX | Apache-2.0, 3.34.2 2026-12-07 very active | Guest Windows RDP server; host libfreerdp/SDL, rail/cliprdr/rdpsnd/rdpegfx/rdpdr | Per-HWND lifecycle/z-order/focus/icons, EGFX H.264/AVC444 surfaces, clipboard/audio channels | Semantics reference, FreeRDP Project. C, RAIL quirks, encode latency loopback still pays. https://github.com/FreeRDP/FreeRDP |
| IronRDP | MIT OR Apache-2.0, viewer/agent v0.2.0 2026-12-19 very active | Guest Windows RDP server; host Rust crates/viewer/agent, WASM/.NET | RAIL native windows activate/close/move/resize, EGFX, clipboard/rdpdr DVC | Highest-value Rust donor, Devolutions/Teleport. Pre-1.0 APIs. https://github.com/Devolutions/IronRDP |
| Sunshine/Moonlight | GPL-3.0, Sunshine v2026.914.233613, Moonlight-Qt 6.2.0 | Capture+HW encode service; Qt decode client | Full-desktop/game stream, input return, Opus audio, no upstream clipboard | Encoded fallback donor, LizardByte/Moonlight. Wrong shape per-window. https://github.com/SunshineStream/Sunshine |
| RustDesk | AGPL-3.0, 1.5.x fall 2026 | Rust/Flutter both ends, scrap/enigo/clipboard libs, optional hbbs/hbbr | Full desktop, input, clipboard text/file, audio, file transfer | Rust pattern donor, RustDesk team. AGPL network copyleft, Wayland preview. https://github.com/rustdesk/rustdesk |
| Parsec/AnyDesk | Proprietary active | Host agent+client, cloud signaling, custom UDP/codec | Full-desktop low-latency stream, clipboard/audio AnyDesk | Vendor latency claims pattern only, Unity/AnyDesk GmbH. Closed/account. https://support.parsec.app/hc/en-us/articles/32361354307348-Overview |

## Input, clipboard, tray, association, audio

| Project | License/activity | Exact sync | Seam/credit/risk |
|---|---|---|---|
| Deskflow | GPL-2.0+OpenSSL, v1.27.0 2026-10-01 Wayland portal clipboard | Edge-cross input, clipboard text/image; file drag removed v1.23 | Input+clipboard protocol donor, Deskflow/Synergy origin Schoeneman. No OLE formats. https://github.com/deskflow/deskflow |
| Synergy | Proprietary, core GPL; Dragon alpha file send 2026-08-17 | Input, clipboard to 128MB docs; files alpha only | Reference, Symless. Closed tiers. https://symless.com/synergy/features |
| Input Leap | GPL-2.0+OpenSSL, archived 2026-07-26, v3.0.3 | Input, clipboard not Wayland, no Linux drag | Dead donor. https://github.com/input-leap/input-leap |
| Lan Mouse | GPL-3.0-only, v0.11.0 active Rust | Input only, DTLS, Wayland capture Plasma/GNOME/wlroots, Windows/macOS | Rust capture seam, feschber. No clipboard. https://github.com/feschber/lan-mouse |
| KDE Connect | GPL-2.0/3.0 mixed, active | Clipboard text, file/URL share, Android notification+reply, media, remote input | Plugin protocol reference, KDE. Android-to-desktop notifications, not Windows toast. https://github.com/KDE/kdeconnect-android |
| OLE clipboard/drag | Microsoft API docs current | `IDataObject` delayed rendering, `CF_HDROP` paths only, virtual files `FileContents`+descriptor, async capability handshake | Own seat agent seam above. Path mapping over shared root or bytes never resolve. https://learn.microsoft.com/en-us/windows/win32/shell/clipboard |
| virtio-fs/WinFsp | Host Apache/BSD, WinFsp GPL-3.0+FLOSS exception active | Shared root drive letter both sides, no clipboard semantics | Makes CF_HDROP paths resolvable, Bill Zissimopoulos/Red Hat. Cache coherency, ACL mapping. https://github.com/winfsp/winfsp |
| Tray/toast | Gap verified | No mature Win tray+toast to Linux suite | Own build ManagedShell+WinRT listener to StatusNotifier/freedesktop. Menu re-render, click-back. |
| WinApps associations | AGPL rewritten parts, original Fmstrat all-rights-reserved mixed; active no releases | Linux file to Windows app MIME/URI, no reverse, static scan | MIME generation donor after per-file audit, winapps-org/Fmstrat. https://github.com/winapps-org/winapps |
| Scream | MS-PL, signed builds, latest unverified | Guest virtual sound card PCM UDP/IVSHMEM one-way playback | PipeWire receiver pattern, duncanthrax/MSVAD. Win11 install friction, no mic/clock. https://github.com/duncanthrax/scream |
| Virtual Audio Driver | MIT+MS-PL SysVAD, beta test-signing, 25.7.14 2025-07-14 | Virtual speaker+mic endpoints, no transport | Endpoint donor, MikeTheTech. Signing cost. https://github.com/VirtualDrivers/Virtual-Audio-Driver |
| ROC Toolkit | MPL-2.0, v0.4.0 2024-06-14, pushes Dec 2026 | Real-time audio FEC/clock resync PipeWire/Pulse, no Windows endpoint | Host transport, Roc contributors/Gaydov. OpenFEC license if enabled. https://roc-streaming.org/toolkit/docs/about_project/licensing.html |

## App, settings, profile, shell suites

| Suite | License/activity | Sync job | Seam/credit/risk |
|---|---|---|---|
| MSIX | Proprietary in-box active | Package identity, per-user VFS+registry virtualization, state separate binaries | Bubble descriptor pattern, Microsoft. Signing, drivers/services no package. https://learn.microsoft.com/en-us/windows/msix/msix-containerization-overview |
| App-V | Proprietary MDOP/Enterprise, server support 2029-10-09 | `.appv` virtual VFS/registry bubble, never installed | Bubble model donor, Microsoft. Proprietary sequencer, legacy. https://learn.microsoft.com/en-us/windows/application-management/app-v/appv-for-windows |
| UE-V 2.1 SP1 | Proprietary, MDOP support ended 2026-04-14 | XML templates HKCU+AppData Roaming settings packages on close/sign-out/lock | Best settings-manifest design donor, implement ourselves, Microsoft. Excludes HKLM/Program Files/LocalLow default. https://learn.microsoft.com/en-us/microsoft-desktop-optimization-pack/uev-v2/deploy-ue-v-2x-for-custom-applications-new-uevv2 |
| FSLogix 26.08 | Eligible-license only, active latest-only | Profile VHDX attach sign-in, ODFC container, redirections.xml | One-root profile attach pattern, Microsoft. Minifilters, single-writer lock. https://learn.microsoft.com/en-us/fslogix/concepts-container-types |
| Syncthing v2.2.0 | MPL-2.0, 2026-12-08 very active | Bidirectional folder sync block-level versioning | Local-only transport profile/settings, Syncthing contributors. Never live NTUSER.DAT. https://github.com/syncthing/syncthing |
| chezmoi v2.75.0 | MIT, 2026-12-09 active | Declarative config apply templated, encrypted secrets | Provisioning/apply, Tom Payne. One-way, no registry semantics. https://github.com/twpayne/chezmoi |
| hivex 1.3.26 | Lib LGPL-2.1-only, tools GPL-2.0+ | Host offline REGF hive read/write | Seed/merge HKCU pre-boot, libguestfs. Offline only, live edit corrupts. https://github.com/libguestfs/hivex |
| Qt Bridge C# 0.5.1 | LGPL-3.0-only/commercial, Technology Preview 2026-11-25 | C# models to QML UI, .NET 8+, Qt 6.10+, docs Windows x64 | Shared shell glue, Qt Company. Preview churn, Linux verify. https://doc-snapshots.qt.io/qtbridges-dev/index.html |
| ManagedShell 0.0.379 | Apache-2.0, NuGet 2026-12-05 | Guest task/tray/AppBar enumeration | Guest shell engine seam, Cairo team. WPF/Windows only. https://github.com/cairoshell/ManagedShell |
| RetroBar 1.22.122 | Apache-2.0, 2026-08-02 | Guest classic taskbar/tray/clock | Olive bar donor, dremin/Sam Johnson. Stock taskbar hide breaks Win11 updates. https://github.com/dremin/RetroBar/releases |
| Open-Shell 4.4.198 | MIT, 2026-05-12 stable | Guest classic Start, Classic Explorer hooks, settings export | Two-column Start donor, Open-Shell/Ivo Beltchev. Explorer hook servicing risk. https://github.com/Open-Shell/Open-Shell-Menu/releases |

## Credit rule and limits

Lifted pieces keep copyright, license, named credit. GPL/AGPL separate
process/IPC boundary unless combined work GPL. Apache/MIT/BSD glue closer
with notices. Qt LGPL dynamic-link/relink preserved. Closed suites
pattern only, no code/assets. WinApps per-file audit before lift.

Search/report only. No donor code lifted, no PC/VM touched, no guest run,
no frame/input/clipboard proof. Unverified exact: RustDesk latest patch,
Scream latest version, KDE Connect desktop release. Vendor latency
claims Parsec/AnyDesk not independently verified. Tray/toast, OLE drag,
reverse association, mic return remain own-build seams.
