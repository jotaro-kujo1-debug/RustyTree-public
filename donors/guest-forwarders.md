# Guest forwarders donor map

Date: 2026-12-23. Mikal order: plenty of Windows applications on the guest could
forward everything to the Linux side and unify everything; find open-source
programs already doing these jobs, mostly needing credit.

Relevance: moves RustyTree toward a unified Windows/Linux shell with the VM
underneath today and native apps later. Guest programs enumerate windows,
tray, apps, registry, files, clipboard, input, frames, and audio; Linux owns
compositor, taskbar surface, focus, workspaces, and associations. No single
program does the whole job. The weave is guest agent plus host presenter plus
one seat channel.

Search method: browser web search, official repo/site first. `tvly` was not on
PATH in the container session, so no Tavily claim. Activity/release dates are
as reported by official pages/search index on 2026-12-23; verify again before
lifting code. Closed products are pattern notes only.

## Ranked actionable pieces

1. **ManagedShell** — guest Tasks + NotificationArea services. This is the
   missing tray/window enumeration seam. Apache-2.0 C#.
2. **RetroBar + Open-Shell** — guest-visible Olive taskbar and classic Start
   menu today; host button invokes guest Start through agent. Apache-2.0/MIT.
3. **Qt Bridge for C# + shared QML + layer-shell-qt** — same shell UI guest
   and KDE host, C# backends both sides. Technology Preview risk exact.
4. **FreeRDP RAIL now, IronRDP next** — proven per-window presenter today;
   Rust-native RAIL crates are the trunk-shaped replacement candidate.
5. **WinBoat guest server shape** — small MIT Go app-catalog agent. WinPodX
   reverse-open is the two-way association pattern. WinApps catalog data needs
   file-level license audit before code lift.
6. **SPICE vd_agent service-to-session pattern** — service spawns per-session
   agent; clipboard/resolution/mouse model on seat channel.
7. **Lan Mouse crate split** — Rust input capture/emulation for host side;
   Deskflow mature fallback with clipboard.
8. **Looking Glass B8 / Virtual Display Driver** — IDD plus shared frame seam;
   versions must match, whole desktop not per-window.
9. **Virtual Audio Driver + Scream/ROC** — guest endpoint plus transport to
   PipeWire. Scream stale; ROC has clock sync, no Windows endpoint.
10. **Syncthing local-only + chezmoi + hivex/python-registry** — profile files
    and settings apply; never sync live hives. No open UE-V replacement found.

Best next wiring thread: ManagedShell headless guest agent serializing
GroupedWindows + NotificationArea icons over existing seat channel to host
presenter records, RetroBar/Open-Shell guest-visible, FreeRDP RAIL frames.
That gives one taskbar list containing Windows windows and tray, click routes
focus guest, Linux windows merge host-side. Membrane first with recorded
ManagedShell-shaped records; guest run only on Mikal exact yes.

## Shell, taskbar, Start menu, windows, tray

| Project | License / language / activity | Exact job and side | Seam, credit, risk |
|---|---|---|---|
| [RetroBar](https://github.com/dremin/RetroBar) | Apache-2.0, C# WPF, v1.22.122 reported 2026-08-02 | Classic 95-Vista taskbar, tasks, tray, clock; guest | Guest Olive taskbar surface. Credit dremin/Sam Johnson. Parallel AppBar, Start needs Open-Shell, .NET guest runtime. |
| [ManagedShell](https://github.com/cairoshell/ManagedShell/wiki/AppBar) | Apache-2.0, C# .NET, updated 2026-09-18 reported | AppBar, task enumeration/focus, notification-area/tray hosting, shell primitives; guest library | Main seam: Tasks + NotificationArea headless, serialize HWND/title/icon/focus/tray clicks over seat. Credit Cairo team/dremin. Tray works when it owns notification area; WPF AppBar UI separable. |
| [Open-Shell](https://github.com/Open-Shell/Open-Shell-Menu) | MIT, C++, 4.4.198 reported 2026-05-12 | Classic/two-column Start menu; guest | Pair RetroBar; host Start invokes guest menu. Credit Ivo Beltchev/Classic Shell and Open-Shell team. Explorer hooks, Windows-update sensitive. |
| [Cairo Shell](https://github.com/cairoshell/cairoshell) | Apache-2.0, C# WPF, active reported | Menu bar, taskbar, Programs menu, tray; guest shell or beside Explorer | ManagedShell usage donor, all-in-one alternative. Credit Cairo Development Team. Layout not Luna Olive. |
| [ExplorerPatcher](https://github.com/valinet/ExplorerPatcher) | GPL-2.0, C, active reported | Win10 taskbar/Start/Alt-Tab on Win11 via Explorer injection; guest | Alt-Tab thumbnail pattern only. Credit valinet. Symbol fragility per build. |
| [LiteStep](https://github.com/lsdev) | GPL-2.0+, C++, stalled | Modular shell replacement; guest | Historical module pattern. Credit LiteStep team. Do not base on it. |
| [VirtualDesktopAccessor](https://github.com/Ciantic/VirtualDesktopAccessor) | MIT, C++ DLL, active reported | Undocumented virtual-desktop COM: switch/move/pin/notify; guest | Map host workspace to guest desktop in agent. Credit Jari Pennanen/Ciantic. COM breaks per Windows build. |
| [SylphyHornPlus](https://github.com/hwtnb/SylphyHornPlus) | MIT, C# | Virtual-desktop hotkeys/move/pin; guest | Host owns gesture, guest translates. Credit Grabacr07/hwtnb. Original dormant. |
| [AutoHotkey](https://github.com/autohotkey/autohotkey) | GPL-2.0, C++, active | Hotkeys, window enumeration/focus/move, tray; guest | Fast glue prototype. Credit AutoHotkey community/Lexikos. Hook conflicts, AV/anti-cheat false positives. |
| [PowerToys](https://github.com/microsoft/PowerToys) | MIT, C/C++/C#, active | FancyZones, Keyboard Manager, Command Palette, Always-on-Top; guest | Zone/remap donor. Credit Microsoft. Guest-local, duplicates host WM. |
| [window-switcher](https://github.com/sigoden/window-switcher) | MIT, Rust, v1.19.0 reported | Same-app Alt+` and Alt+Tab switching; guest | Rust enumeration/focus donor. Credit sigoden. No host forwarding. |
| [KDE Connect](https://github.com/KDE/kdeconnect-kde) | GPL-2.0/3.0, C++ Qt, active | Notification/clipboard/file/input sync paired devices; both | Plugin protocol donor. Credit KDE. Does not forward Windows tray icons or arbitrary toasts; LAN pairing shape must become loopback/seat. |

Missing piece confirmed: no maintained open-source Windows toast plus tray
forwarder to Linux found. ManagedShell tray state plus own toast listener is
build-ourselves work. SnoreToast creates toasts, does not listen.

## Qt and .NET bridge

Mikal addition 2026-12-23: Qt might bridge further with .NET.

| Candidate | License exact | Language/activity | Exact job, side, seam | Credit/risk |
|---|---|---|---|---|
| [Qt 6 QML/Quick/Widgets](https://doc.qt.io/qt-6/licensing.html) | LGPL-3.0-only or GPL or commercial for Core/Gui/Qml/Quick/Controls/Widgets/RemoteObjects | C++/QML, Qt 6.12 LTS reported 2026-09-30 | Same QML shell guest Windows and KDE host; platform backend differs | Qt Company/KDE Free Qt Foundation. LGPL dynamic-link, license/source offer, relink/replace Qt libs. Personal use dormant; public GPL compatible. |
| [Qt Bridge for C#](https://www.qt.io/blog/qt-bridges-technology-preview-rust-csharp) | LicenseRef-Qt-Commercial OR LGPL-3.0-only | C#/.NET 8+, v0.5 Technology Preview Nov 2026 reported, stable planned Q1 2027 | Expose C# objects/properties/methods/events/collections to QML both sides; UI QML, logic C# | Qt Group. Pre-release API risk; Linux Qt version must match KDE Qt. Supersedes Qml.Net/QtSharp. |
| [Qt Remote Objects](https://doc.qt.io/Qt-6.12/qtremoteobjects-index.html) | LGPL-3.0 or GPL-2.0 or commercial | C++/QML in Qt 6.12 | Source-to-Replica object sync processes/machines, both sides if both Qt | Qt Company/Ford origin. No .NET replica, no auth/encryption. Guest-Qt to host-Qt only. |
| [QWindow foreign embedding](https://doc.qt.io/qt-6.12/mixing-qt-with-other-ui-toolkits.html) | LGPL-3.0 QtGui/Widgets/Quick | C++, Qt 6.12 | Embed native HWND/xcb window in Qt or Qt in native, same OS only | Qt Company. Cannot embed guest HWND into host Wayland; frame transport still required. No Wayland foreign-window equivalent. |
| [Qt Wayland Compositor](https://doc.qt.io/Qt-6.12/qtwaylandcompositor-index.html) | GPL-3.0-only or commercial | C++/QML, Qt 6.12 | Write Wayland display server; host only | Qt Company. Replaces KWin, wrong seam under KDE unless RustyTree becomes compositor. GPL-forcing if linked closed. |
| [layer-shell-qt](https://archlinux.org/packages/kde-unstable/x86_64/layer-shell-qt/) + [Kirigami](https://packages.fedoraproject.org/pkgs/kf6-kirigami/kf6-kirigami/) | LayerShellQt LGPL/GPL mix; Kirigami LGPL-2.0-or-later mixed KDE | C++/QML, Plasma 6/KF6 active | Host panel layer surface anchored edge, exclusive zone, KDE QML controls | KDE. Correct host taskbar seam under KWin. Private Qt Wayland API rebuild per Qt bump, distro packages handle. |
| [ManagedShell](https://github.com/cairoshell/ManagedShell/wiki/AppBar) | Apache-2.0 | C#, .NET 6/Core 3.1/Framework 4.7.1 targets reported | Guest Tasks/Tray/AppBar services; AppBarWindow is WPF | Cairo team. Take services headless, serialize to Qt/protobuf; do not take WPF UI for QML shell. |
| [WPF interop](https://learn.microsoft.com/en-us/dotnet/desktop/wpf/advanced/wpf-and-windows-forms-interoperation) | MIT dotnet/wpf | C#/XAML, .NET active | Guest HWND hosting HwndHost/HwndSource | Microsoft/.NET Foundation. Windows-only, airspace always-on-top limits. |
| [Avalonia](https://github.com/AvaloniaUI/Avalonia) | MIT core; XPF WPF-compat commercial | C#/XAML, 12.x reported, native Wayland added | Unified .NET shell both sides without Qt | AvaloniaUI. Clean license, no Kirigami/layer-shell story, second dialect. |
| [Qml.Net](https://github.com/qmlnet/qmlnet) | MIT, Qt LGPL underneath | C#, last push 2022, Qt5-era alpha | .NET types into QML | qmlnet org. Dead versus Qt Bridge, reference only. |
| QtSharp | Apache-2.0 | C# via CppSharp, obsolete 2019 Qt5 MinGW Windows | Full Qt Widgets binding | Dimitar Dobrev. Dead, do not build on it. |
| [gRPC for .NET](https://learn.microsoft.com/en-us/aspnet/core/grpc/supported-platforms) / protobuf | Apache-2.0 grpc-dotnet | C#/C++, active | ManagedShell state to host Qt shell over seat/vsock/TCP | gRPC/Microsoft. Avoid Qt GRPC module GPL-3.0-only. Plain protobuf framing over seat is less machinery. |

Recommended Qt shape: guest ManagedShell services to C# backend to Qt Bridge
shared QML, or skip guest Qt and send protobuf over seat. Host same QML on
layer-shell-qt under KWin, Kirigami plus Luna Olive QML theme. Cross-boundary
state protobuf, not Qt Remote Objects from .NET and not QWindow embedding.

## RemoteApp, RAIL, seamless windows

| Project | License/language/activity | Exact job | Seam, credit, risk |
|---|---|---|---|
| [FreeRDP](https://github.com/FreeRDP/FreeRDP) | Apache-2.0, C, very active 3.x | RDP client/library, RAIL/RemoteApp per-window, clipboard/drive/audio; host client, guest RDP server | Primary presenter today. Credit FreeRDP team. Native Wayland RAIL weak, XWayland proven; guest RemoteApp allowlist policy; no game GPU through RDP pipeline. |
| [IronRDP](https://github.com/Devolutions/IronRDP) | MIT OR Apache-2.0, Rust, very active | Rust RDP client/server crates, viewer/agent, RAIL landing reported 2026 | Best Rust-native seam, embeddable, server donor for NK answerer. Credit Devolutions/Teleport. RAIL new, verify real guest before replacing FreeRDP. |
| [WinBoat](https://github.com/winboat-org/winboat) | MIT, TypeScript/Electron host, Go guest server, beta v0.9.2 reported | Guest server lists apps, FreeRDP RemoteApp windows Linux | Clean catalog-agent shape. Credit winboat-org/TibixDev, dockur underneath. Beta, container VM assumptions, no GPU accel. |
| [WinPodX](https://github.com/kernalix7/winpodx) | MIT, Python/Qt6 host, Rust guest shims, beta active reported | Podman Windows pod, RAIL windows icons, guest agent, reverse-open Linux apps in guest, auto-discovery | Two-way association pattern. Credit kernalix7. Young; do not copy VM-detection evasion, honest VM rule. |
| [WinApps](https://github.com/winapps-org/winapps) | AGPL-3.0 claimed, GitHub NOASSERTION, shell/PowerShell active | Registry app scan, Linux launchers/MIME, FreeRDP seamless | Catalog/launcher donor. Credit Fmstrat/winapps-org. Per-file license audit before lift; RDP edition limits. |
| [Cassowary](https://github.com/casualsnek/cassowary) | GPL-2.0, Python/PyQt5, stale since about 2022 | Guest+host agent, RemoteApp, bidirectional file open, suspend/resume | Reverse association reference. Credit casualsnek. Dead/FreeRDP2 era. |
| [SeamlessRDP/rdesktop](https://github.com/rdesktop/rdesktop) | GPL, C, dead 2019 | Guest seamlessrdpshell plus virtual channel, one X11 window per guest window | Design ancestor: tiny guest shell plus window-list channel. Credit Cendio authors. Never ship. |
| [Qubes Windows Tools](https://doc.qubes-os.org/en/r4.3/user/templates/windows/qubes-windows-tools.html) | GPL, C/C++ driver+agent, Win10/11 seamless experimental | Guest video driver/GUI agent extracts windows to Linux dom0 | Strongest non-RDP seamless architecture. Credit Qubes/Invisible Things Lab. Xen transport, driver signing. |
| [Xpra](https://github.com/Xpra-org/xpra) | GPL-2.0-or-later, Python/Cython active | Linux/X11 per-window forwarding, clipboard/audio/tray, reconnect | Wrong direction, right seat-protocol design donor. Credit Antoine Martin/Nathaniel Smith. |
| WSLg/Weston RAIL | MIT/Apache pieces, C, shipped Windows | Linux guest windows native on Windows host via Weston RDP/RAIL backend | Microsoft proof RAIL is local integration protocol; open RAIL server study. Credit Microsoft. gfxredir spec unpublished. |
| [Apache Guacamole](https://guacamole.apache.org/open-source/) | Apache-2.0, C/Java/JS active | Browser gateway to RDP/VNC/SSH, RemoteApp in canvas | Browser presenter only. Credit Apache/Glyptodon. Extra hop/latency. |
| [xrdp](https://github.com/neutrinolabs/xrdp) | Apache-2.0 parts, C active | RDP server for Linux, inverse | Server/session donor. Credit neutrinolabs. Wrong direction presenter. |
| [dockur/windows](https://github.com/dockur/windows) | MIT, shell, very active | QEMU Windows VM in container, unattended install | Pod provisioning donor. Credit dockur. KVM/NET_ADMIN, Microsoft license user supplied. |
| [RDPWrap](https://github.com/stascorp/rdpwrap) / [rdprrap](https://github.com/kernalix7/rdprrap) | Apache-2.0 dead / MIT Rust new reported | In-memory termsrv policy patch, RDP host/concurrent sessions | Pattern only, labelled policy bypass, never silent default. Credit Stas'M/kernalix7. Microsoft terms unchanged, update treadmill, AV flags. |

Closed pattern only: VMware Unity deprecated, Parallels Coherence,
Thinfinity VirtualUI API redirection, TSplus/Cameyo/GO-Global/Ericom RDP
publishers, StartAllBack/Start11/Dexpot shell UX.

## Clipboard, drag, input, display, audio, screenshot

| Project | License/language/activity | Exact job and side | Seam, credit, risk |
|---|---|---|---|
| [SPICE vd_agent fork](https://github.com/nefarius/vd_agent/) | GPL-2.0-or-later, C++, fork active reported | Guest service+session agent clipboard text/image, file transfer, mouse, resolution | Seat-agent model. Credit Red Hat/SPICE, nefarius fork. Host-to-guest file bias, no OLE drag-out. |
| [Deskflow](https://github.com/deskflow/deskflow) | GPL-2.0+OpenSSL exception, C++/Qt6 active | Software KVM keyboard/mouse edge switch plus clipboard both sides | Wayland portal/libei capture donor. Credit Chris Schoeneman/Synergy origin. No file/video. |
| [Input Leap](https://github.com/input-leap/input-leap) / [Barrier](https://github.com/debauchee/barrier) | GPL-2.0, C++, archived/unmaintained | Barrier/Synergy KVM clipboard | Donor only, dead. |
| [LocalSend](https://github.com/localsend/localsend) | Apache-2.0, Dart/Flutter+Rust CLI active | File/text send drag into app both sides | Permissive file-drop transport. Credit Tien Nam Do. Explicit send, not sync/drag-out. |
| [RustDesk](https://github.com/rustdesk/rustdesk) | AGPL-3.0, Rust/Dart active | Remote desktop screen/input/clipboard file/audio both sides | Clipboard/scrap/enigo decomposition study. Credit Purslane Tech. AGPL, do not link. |
| [Lan Mouse](https://github.com/feschber/lan-mouse) | GPL-3.0, Rust active | Mouse/keyboard sharing DTLS libei/Wayland Windows/macOS/Linux, no clipboard | Best Rust input crate split. Credit Ferdinand Schober. Young, X11 receive-only. |
| [rkvm](https://github.com/htrefil/rkvm) | MIT, Rust slow | Linux evdev/uinput keycodes TLS | Host uinput donor. Credit Jan Trefil. No Windows side. |
| [ViGEmBus](https://github.com/nefarius/ViGEmBus/) | BSD-3, C++ KMDF retired 2023 | Guest virtual Xbox/DS4 gamepads | Pattern only. Credit nefarius. Signing/trademark retirement. |
| [usbip-win2](https://github.com/vadimgrn/usbip-win2) | BSD-2, C++ active signed reported | Guest USB/IP client, Linux USB devices native Windows | Controller/music device forwarding loopback. Credit Vadim Grn. Kernel driver BSOD class. |
| [Looking Glass](https://github.com/gnif/LookingGlass) | GPL-2.0, C/C++ IDD, B8-rc1 reported | Guest IDD/host capture to Linux client IVSHMEM/KVMFR, input/clipboard/audio/HDR B8 | Shared-frame seam. Credit gnif. Whole desktop, version-locked, device required. |
| [Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver) | MIT plus MS-PL sample parts, C++ active signed reported | Guest IddCx virtual monitors HDR/EDID/XML pipe control | Guest monitor matching host window. Credit MikeTheTech/Bud, Microsoft sample lineage. Companion app license check. |
| [SudoVDA](https://github.com/SudoMaker/SudoVDA) | MIT/CC0 claim plus MS sample, C++ | Guest IDD IOCTL/registry auto mode | Apollo virtual-display seam. Credit SudoMaker. Signing/trusted publisher. |
| [virtual-display-rs](https://github.com/MolotovCherry/virtual-display-rs) | MIT, Rust stale 2023 | Guest IDD Rust JSON pipe | UMDF-in-Rust proof donor. Credit MolotovCherry. SDR, stale. |
| [Microsoft driver samples](https://github.com/Microsoft/windows-driver-samples/) | MS-PL, C++ active | IndirectDisplay IDD and SysVAD audio samples guest | Canonical starting point, keep notices. Credit Microsoft. Sample not product. |
| [Sunshine](https://github.com/SunshineStream/Sunshine) + [Moonlight Qt](https://github.com/moonlight-stream/moonlight-qt) | GPL-3.0, C++ active | Capture/HW encode stream, input/audio back-channel; Linux client decode | Encoded fallback remote/phone. Credit LizardByte/Moonlight. Windows virtual HID paid-license risk reported 2026. |
| [Apollo](https://github.com/ClassicOldSong/Apollo) | GPL-3.0, C++ dormant reported | Sunshine fork plus SudoVDA auto virtual display | Auto-resolution pattern. Credit ClassicOldSong. Dormant. |
| [OBS Studio](https://github.com/obsproject/obs-studio) | GPL-2.0, C/C++ active | Display/window/game capture compositing encode virtual camera both sides | win-capture donor, proof frames. Credit OBS Project. Heavy, hook anti-cheat fence. |
| [Scream](https://github.com/duncanthrax/scream) | MS-PL, C++ driver/C receiver stale 2022 | Guest virtual sound card PCM UDP/IVSHMEM to Linux receiver | WASAPI endpoint to PipeWire. Credit duncanthrax/MSVAD sample. Win11 installer broken, no clock sync. |
| [Virtual Audio Driver](https://github.com/VirtualDrivers/Virtual-Audio-Driver) | MIT plus MS-PL SysVAD, C++/C active reported | Guest virtual speaker/microphone endpoints | Endpoint pair, pair transport. Credit MikeTheTech. Verify signed build. |
| [ROC Toolkit](https://github.com/roc-streaming/roc-toolkit) | MPL-2.0, C++ pushes reported | Real-time network audio FEC/clock resync Linux/macOS PipeWire/Pulse | Host transport. Credit Victor Gaydov/Roc authors. No Windows endpoint. |
| [ShareX](https://github.com/ShareX/ShareX) | GPL-3.0, C#/.NET active | Guest region/window/monitor/scrolling capture OCR hotkeys | Guest capture UX donor. Credit ShareX Team/Jaex. |
| [Flameshot](https://github.com/flameshot-org/flameshot) | GPL-3.0, C++/Qt active | Host capture annotate CLI/DBus clipboard/file | Host unified-shell capture/pixel proof CLI. Credit Flameshot org. Wayland portal limits. |

True bidirectional OLE drag-and-drop guest/host exists in none found. Clipboard
file-copy plus virtio-fs path and delayed CF_HDROP rendering is own seam.
Closed pattern: VMware Tools, VirtualBox Guest Additions partly GPL, Mouse
Without Borders, ShareMouse, Parsec VDD, VB-CABLE/VoiceMeeter, AudioRelay.

## Launcher, association, agent RPC, files, registry/profile

| Project | License/language/activity | Exact job and side | Seam, credit, risk |
|---|---|---|---|
| [QEMU Guest Agent](https://github.com/qemu/qemu) | GPL-2.0-or-later files, C active | Guest SYSTEM daemon virtio-serial/vsock exec/file/shutdown/fsfreeze/info | Allowlisted RPC vocabulary. Credit QEMU/Red Hat. Session-0 cannot launch interactive GUI; companion session agent required. |
| [Cloudbase-Init](https://github.com/cloudbase/cloudbase-init) | Apache-2.0, Python active | Guest boot provisioning user/password/hostname/scripts/WinRM | Boot provisioning/MSI service model. Credit Cloudbase Solutions. Init-time only. |
| [open-vm-tools](https://github.com/vmware/open-vm-tools) | GPL/LGPL/BSD mix, C/C++ active | VMware guest RPC/file/power/HGFS, open version Linux guests | Vocabulary reference. Credit VMware/Broadcom. Windows Tools proprietary. |
| [Kata Containers agent](https://github.com/kata-containers/kata-containers) | Apache-2.0, Rust active | Linux guest PID1 ttRPC vsock exec/stdio/signals/mounts | Vsock typed RPC design. Credit Kata/OpenInfra. Linux only pattern. |
| [E2B envd](https://github.com/e2b-dev/runtime) | Apache-2.0, Go active | Linux microVM process/filesystem/PTY/watch/port RPC | Modern guest-agent API shape. Credit E2B. Rebind loopback/vsock. |
| [npiperelay](https://github.com/jstarks/npiperelay) | MIT, Go stale upstream, fork active reported | Windows named pipe to stdio relay | Pipe bridge seam. Credit John Starks/albertony fork. Pipe ACLs govern. |
| [virtiofsd](https://gitlab.com/virtio-fs/virtiofsd) + [virtio-win viofs](https://github.com/virtio-win/kvm-guest-drivers-windows/wiki/Virtiofs:-Shared-file-system) | Apache-2.0 AND BSD-3 host Rust; guest BSD/GPL mix | Host shared tree vhost-user-fs, guest WinFsp service drive letter | One-copy home/profile. Credit virtio-fs/Red Hat. Windows early stage, cache=none near hives. |
| [WinFsp](https://github.com/winfsp/winfsp) | GPL-3.0+FLOSS exception/commercial, C active | Guest user-mode filesystem FUSE-for-Windows | Host-backed tree mount without kernel FS. Credit Bill Zissimopoulos. Driver install, attribution/commercial terms. |
| SPICE WebDAVd/phodav | LGPL-2.1, C | Guest host-shared folder WebDAV localhost over virtio port | Lightweight fallback share. Credit SPICE/GNOME. Weak locking/timestamps. |
| [Syncthing](https://github.com/syncthing/syncthing) | MPL-2.0, Go very active | Continuous folder sync both sides block/version/ignore | Profile files/saves local-only. Credit Syncthing Foundation. Never live NTUSER.DAT/hives; disable discovery/relay. |
| [FreeFileSync](https://www.freefilesync.org/) | Source GPL-3.0, C++/wxWidgets active | Folder compare/sync RealTimeSync both sides | Deterministic mirror jobs. Credit Zenju. Official binary redistribution limits. |
| [chezmoi](https://github.com/twpayne/chezmoi) | MIT, Go very active | Declarative config apply templates/scripts Windows+Linux | Settings-as-code rendering host/guest config and .reg scripts. Credit Tom Payne. Apply-time not live sync. |
| [hivex](https://github.com/libguestfs/hivex) | LGPL-2.1 lib/GPL-2.0 tools, C active | Host offline hive read/write, virt-win-reg | Offline catalog/edit before boot. Credit libguestfs/Richard Jones. Guest shut down/copied hive only. |
| [python-registry](https://github.com/williballenthin/python-registry) | Apache-2.0, Python maintained | Read-only hive parser cross-platform | Safe catalog/association extraction copied hives. Credit Willi Ballenthin. |
| UE-VUtils | GPL-3.0, PowerShell/WPF | Frontend for proprietary UE-V PKGX packages | Wraps Microsoft agent, does not replace. No open UE-V/FSLogix equivalent found. |

## Credit rule

Every lifted piece keeps upstream copyright, license text, and named credit in
README/about surface. GPL/AGPL pieces stay separate process/IPC boundary unless
whole combined work is GPL. Apache/MIT/BSD pieces can glue closer with notices.
Qt LGPL dynamic-link and relink path preserved. WinApps code not lifted until
per-file provenance audit. Closed products pattern only, no code/assets.

## Limits

Search/report only. No donor code lifted in this lane, no PC/VM touched, no
guest run, no frame/input proof. Dates/licenses from official pages/search
index 2026-12-23; re-verify at lift time. Tray/toast forwarding, OLE drag-out,
live registry/profile sync, and Wayland RAIL placement remain build/verify
seams, not solved by catalog alone.
