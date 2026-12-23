# Cross-platform free / open-source tools donor map

Date: 2026-12-23. Mikal: what cross platform tools exist that are free
or open source. Context: sync suites better than RDP, drawbridge.

Relevance plain: Windows apps native-like on Linux, one shell, one
profile. Tools below are parts bin, not product. No toolkit solves
drawbridge; seat protocol does: HWND/surface mapping, damage, present
fence, focus, input, clipboard, DPI.

Method: official release + code/docs first, browser search. `tvly`
missing in container. Versions/licenses as reported 2026-12-23;
re-verify at lift, pin exact version. Companion:
`donors/sync-suites.md`, `donors/guest-forwarders.md`,
`lx-services/drawbridge/`, `lx-services/shell-merge/`,
`lx-services/rt-remote/`.

## Verdict: ranked stack

1. **Shell/chrome** — Qt 6 QML host (NanoKernel already Qt-shaped),
   LGPL modules dynamic-linked only, GPL-only modules fenced out.
   Avalonia if shell goes C# for .NET-to-.NET. Slint if pure Rust.
   SDL3 underneath as presenter/input/audio/gamepad substrate.
2. **Guest shell truth** — ManagedShell Tasks/NotificationArea,
   RetroBar Olive bar, Open-Shell classic Start. Windows-only,
   that is the point: guest owns Windows truth.
3. **Seat channel** — NNG transport + Cap'n Proto typed RPC, or
   gRPC/protobuf if guest agent is .NET-first. FlatBuffers for
   zero-copy window/frame/input metadata in shared memory.
   Existing rt-remote RTR1 frames stay until a donor beats them
   in a run; do not stack protocols.
4. **Catalog/profile state** — host-owned SQLite single-writer.
   Guest sends requests/events; never host+guest write same
   SQLite/LMDB/RocksDB file over virtio-fs. LMDB host cache only.
5. **Files/profile** — virtio-fs + WinFsp guest drive, one live
   shared tree. Syncthing local-only where live share impossible,
   never live registry hives. chezmoi/rclone provisioning/backup.
   hivex offline REGF seed/merge host-side.
6. **Windows** — IronRDP Rust crates embed, FreeRDP completeness
   reference/fallback. Looking Glass B8 IDD lowest-latency whole
   desktop, not per-window. Deskflow input/clipboard, Lan Mouse
   Rust input.
7. **Graphics** — DXVK D3D8-11 + VKD3D-Proton D3D12 to Vulkan,
   Mesa host/Venus. SDL3/GLFW presenter. FFmpeg/GStreamer media
   pipelines, OBS plugin pattern only, never embed whole OBS.
8. **Audio** — PipeWire host graph, ROC resilient transport,
   Scream simple guest virtual sound card. Mic return own channel.
9. **.NET** — Wine Mono payload guest-side (.NET Framework
   replacement), modern .NET both sides where native. Avalonia
   MIT shell, Uno Apache WinUI-on-Linux candidate.
10. **Build/package** — Git + CMake + Ninja spine, one of
    vcpkg/Conan, Meson only where donor speaks it. NSIS installer
    built from Linux; WiX only in Windows when real MSI required.

Best next wiring thread: seat clipboard agent membrane (from
sync-suites verdict) typed with FlatBuffers metadata over existing
rt-remote frames, host SQLite clipboard/catalog records,
`CF_HDROP` <-> `text/uri-list` path translation over shared root,
virtual-file stream, allow-list, fail-closed. Membrane first;
guest run only Mikal exact yes.

## UI frameworks and presenter

| Tool | License/activity | Win+Linux | Job/seam/credit/risk |
|---|---|---|---|
| Qt 6 | Commercial OR LGPL-3.0 most modules; Wayland Compositor/Quick3D/Virtual Keyboard/Qml Compiler GPL-3.0-only OSS; 6.11.2 current | Excellent, Wayland/X11+Win32 | Host QML shell/settings, Qt Company/KDE. GPL module use copylefts whole app or forces commercial; LGPL static = relink duty; LTS patches commercial first. Dynamic LGPL only. https://doc.qt.io/qt-6.10/qt-releases.html |
| Qt Bridge for C# | LGPL-3.0-only/commercial, pre-release; 0.5.1 Nov 2026, .NET 8+ | Windows bundles Qt, Linux system Qt | C# logic + QML experiment, Qt Company. Preview churn, do not found shell on it. https://github.com/qt/qtbridge-csharp |
| .NET | MIT; 11.0.1 Dec 2026, 10 LTS to 2028-11-14 | Runtime excellent, no Linux UI own | C# services/.NET-to-.NET, Microsoft/.NET Foundation. UI from Avalonia/Uno/Qt. https://dotnet.microsoft.com/en-us/platform/support/policy |
| Mono original | MIT; frozen, stewardship WineHQ 2024-08-27 | Both, frozen | Legacy payload only, Ximian/Novell/Xamarin/Microsoft/WineHQ. Wine Mono living fork. https://github.com/mono/mono/issues/21796 |
| Avalonia | MIT core; XPF/Accelerate commercial; 11.3 stable, 12.x reported Dec 2026 | Pixel-identical Win/Linux X11+Wayland | Best C# retained shell, AvaloniaUI. Cleanest license; commercial upsell separate. https://avaloniaui.net/faq |
| .NET MAUI | MIT; MAUI 11 Nov 2026 | No Linux/browser | Guest Windows UI only, Microsoft. Disqualified host shell. https://learn.microsoft.com/en-ie/dotnet/maui/supported-platforms?view=net-maui-9.0 |
| Uno Platform | Apache-2.0 core, Studio commercial; 6.x Dec 2026 | Win native/Skia, Linux Skia X11, Wayland weak | WinUI XAML on Linux, nventive. Huge API surface, Studio upsell. https://github.com/unoplatform/uno |
| Slint | GPL-3.0 OR royalty-free proprietary desktop/mobile/web attribution, embedded excluded, OR commercial; 1.19.1 Nov 2026 | Win+Linux own renderer | Best pure-Rust retained shell, SixtyFPS. Royalty-free is not OSS; appliance/embedded falls out. https://docs.rs/crate/slint/latest/source/README.md |
| egui/eframe | MIT OR Apache-2.0; 0.38.x Dec 2026, 0.x churn | Win+Linux+web | Rust debug/diagnostic overlay, Emil Ernerfeldt/Rerun. Never shell. https://github.com/emilk/egui |
| iced | MIT; 0.14.0 Dec 2025, experimental | Win+Linux+web wgpu | Rust Elm UI, iced-rs. No accessibility/tray depth, behind Slint/egui. https://github.com/iced-rs/iced |
| Tauri | MIT OR Apache-2.0; 2.13.1 Dec 2026 | Win WebView2, Linux WebKitGTK, different engines | Rust+web panes/settings, Tauri WG/CrabNebula. Two-browser parity, web latency in shell path. https://tauri.app/release/tauri/ |
| Electron | MIT core, Chromium/Node notices; 45.x Dec 2026, major every 8 weeks | Best web parity, huge RAM/disk | Web panes only, OpenJS. CVE treadmill, worst shell latency/memory. https://releases.electronjs.org |
| wxWidgets | wxWindows Licence LGPL+static exception; 3.2.10 Mar 2026 | Native controls diverge by design | C++ native shell, wxWidgets team. Dated API, one-look fight. https://wxwidgets.org/about/ |
| GTK 4 | LGPL-2.1-or-later; 4.24.x Nov 2026 | Linux first, Windows second-class | Linux widgets/layer-shell add-ons, GNOME/Red Hat/Igalia. HIG fights Olive. https://www.gtk.org/ |
| SDL3 | zlib; 3.4.x, stable Jan 2025 | Excellent Win+Linux Wayland/controllers | Presenter window/input/gamepad/audio/GPU, Sam Lantinga/libsdl-org. No widgets. Top drawbridge substrate. https://www.libsdl.org/ |
| GLFW | zlib/libpng; 3.5.1 Jul 2026 | Win+Linux Wayland | Narrow Vulkan/GL window+input, Camilla Löwy. No audio/gamepad depth vs SDL3. https://www.glfw.org/ |
| Dear ImGui | MIT core, Test Engine separate license; 1.92/1.93 Oct 2026 | Win+Linux via backends | C++ debug overlay, Omar Cornut. Not shell, no accessibility tree. https://github.com/ocornut/imgui |
| CEF | BSD layer, Chromium licenses under; 156.x Nov 2026 | Identical Blink Win+Linux | Embedded browser panes/offscreen, Marshall Greenblatt/Chromium. Own CVE cadence, hundreds MB, codec build. https://github.com/chromiumembedded/cef |
| WebView2 | Proprietary Microsoft, free not open source; in-box Win11 | Windows only | Guest web panes, Microsoft. Never host seam. https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution?tabs=win32cpp |
| WebKitGTK | LGPL-2.1/BSD mix; 2.54.4 Dec 2026 | Linux only | Linux web panes/Tauri engine, Igalia/GNOME/WebKit. Distro lag = security lag. https://www.webkitgtk.org/2026/12/02/webkitgtk2.54.4-released.html |

## IPC, serialization, data

| Tool | License/activity | Win+Linux | Job/seam/credit/risk |
|---|---|---|---|
| SQLite | Public domain; 3.55.0 Dec 2026 | Excellent same file format | Host catalog/profile/clipboard metadata, WAL/FTS/JSON, Hwaci/SQLite team. Host-owned single writer; shared-file guest+host corruption risk. https://www.sqlite.org/ |
| NNG | MIT; 2.1.0 by Nov 2026, repo Dec 2026 | Strong, AF_UNIX IPC Windows in 2.x, winpipe legacy | Seat req/rep pub/sub push/pull, Garrett D'Amore/Staysail. 2.x breaking API, pin/test or stay 1.12.x. https://nng.nanomsg.org/ref/v2.0/whatsnew/index.html |
| Cap'n Proto | MIT; 1.6.1 Dec 2026 | C++ Linux+Windows VS2022+, Rust/C# separate | Typed seat RPC zero-copy capability/pipelining, Kenton Varda/Cloudflare. KJ async complexity, avoid v2 WIP. https://capnproto.org/ |
| FlatBuffers | Apache-2.0; v26.12.11 Dec 2026 | Excellent C++/Rust/C# | Zero-copy window/frame/input metadata shared memory, Google. No RPC; verifier on untrusted guest buffers; append-only evolution. https://github.com/google/flatbuffers |
| gRPC+Protobuf | Apache-2.0 / BSD-3-Clause; Core 1.86.1, Protobuf 37.x Dec 2026 | Excellent .NET/C++/Go, Rust community tonic | Typed streaming seat RPC if .NET guest, Google/CNCF. HTTP/2/codegen weight, copies, local overkill. https://grpc.io/ |
| LMDB | OpenLDAP Public License 2.8; 1.0.4/0.9.38 Dec 2026 | Linux+Windows tiny C | Host-only hot KV cache, Howard Chu/Symas. 1.0 format incompatible 0.9, fixed map, never shared mmap. https://www.symas.com/lmdb |
| CBOR | RFC 8949 IETF standard, implementations vary | Universal tiny | Deterministic manifests/hashed sync state edges only, Bormann/Hoffman. Schemaless core drift. https://www.rfc-editor.org/rfc/rfc8949.html |
| ZeroMQ | MPL-2.0; libzmq 4.3.5 Oct 2023, activity Oct 2026 | TCP/inproc, IPC parity weaker | Brokerless messaging, ZeroMQ/iMatix. Stale stable, draft types; NNG supersedes here. https://github.com/zeromq/libzmq/releases |
| MessagePack | BSL-1.0 msgpack-c, bindings vary; 2026-08 | Universal | Schemaless binary JSON, msgpack org. No schema/determinism; CBOR better optional. Skip. https://msgpack.org/ |
| RocksDB | GPL-2.0 OR Apache-2.0 choose Apache; 11.x Nov-Dec 2026 exact tag verify | Linux-first, Windows second-class | Write-heavy log/huge catalog only, Meta. Heavy, compaction stalls, overkill vs SQLite/LMDB. https://github.com/meta/rocksdb |
| OpenTelemetry | Apache-2.0; Collector 0.167.0, spec 1.63.0 late 2026, CNCF graduated | SDK Rust/C++/.NET, Collector Win+Linux | Traces/metrics seat/frame latency, CNCF. SDK+local OTLP only, no Collector guest, privacy/cardinality. https://opentelemetry.io/ |

## Sync, files, windows, input, media, graphics

| Tool | License/activity | Parity | Job/seam/credit/risk |
|---|---|---|---|
| virtio-fs/virtiofsd | Apache-2.0 AND BSD-3-Clause; 1.15.0 late 2026 Rust | Linux host, Windows guest virtio-win+WinFsp | One live shared profile tree, Red Hat/virtio-fs. Cache coherency, DAX/mmap, driver stack. https://virtio-fs.gitlab.io/ |
| WinFsp | GPLv3+FLOSS exception/commercial; 2.2.26323 Nov 2026 | Windows only, FUSE API | Guest drive for host tree, Bill Zissimopoulos/Navimatics. Kernel driver signing, GPL/commercial terms. https://winfsp.dev/src/ |
| FUSE/libfuse | LGPL-2.1/GPL-2.0 parts; 3.18.3 Sep 2026 | Linux only | Host user-mode filesystem, libfuse. Maintainer capacity low, high-impact only. https://github.com/libfuse/libfuse |
| Syncthing | MPL-2.0; v2.2.0 Dec 2026 | Win+Linux equal | Continuous folder sync local-only profile/saves, Syncthing Authors. Deletions/corruption sync, never live hives/locked files. https://syncthing.net/ |
| chezmoi | MIT; 2.75.0 Dec 2026 | Win+Linux | Declarative config/secrets apply, Tom Payne. Apply-time not live, single maintainer. https://github.com/twpayne/chezmoi |
| rclone | MIT; v1.76.1 Dec 2026 | Win+Linux | Copy/sync/mount/bisync provisioning backup, Nick Craig-Wood/contributors. Bisync conflicts, mount cache. https://rclone.org/ |
| rsync | GPL-3.0-or-later; 3.5.2 Nov 2026 | Linux native, Windows Cygwin/MSYS/WSL poor | Delta transfer algorithm/one-shot, Tridgell/Davison. Not profile sync. https://rsync.samba.org/ |
| IronRDP | MIT OR Apache-2.0; viewer/agent v0.2.0 Dec 2026 | Win+Linux/WASM/.NET crates | Embed RAIL/RDP Rust shell, Devolutions. Young, less complete FreeRDP. https://github.com/Devolutions/IronRDP |
| FreeRDP | Apache-2.0; 3.35.0 Dec 2026 | Win+Linux | Complete RemoteApp/clipboard/drive/audio fallback, FreeRDP Project. RDP semantics, large C. https://github.com/FreeRDP/FreeRDP |
| Looking Glass | GPL-2.0; B7 Mar 2025, B8-rc1 Nov 2026 IDD | Windows guest+Linux client | Lowest-latency whole desktop/input/clipboard, Geoffrey McRae/HostFission. Version lockstep, kvmfr never Muse hand PC, not per-window. https://github.com/gnif/LookingGlass |
| Deskflow | GPL-2.0+OpenSSL; 1.27.0 Oct 2026 Wayland clipboard | Win+Linux/macOS/BSD | Keyboard/mouse/clipboard bridge, Deskflow/Synergy lineage. Portal/libei variance. https://github.com/deskflow/deskflow |
| Lan Mouse | GPL-3.0; v0.11.0 Jun 2026 Rust | Win+Linux/macOS Wayland capture | Lightweight input DTLS, Ferdinand Schober. No clipboard parity. https://github.com/feschber/lan-mouse |
| KDE Connect | GPL/LGPL family; desktop 26.12.0 Dec 2026 | Win+Linux+Android/iOS, non-Linux weaker | Clipboard/file/notification side channel, KDE. Phone-centric pairing. https://kdeconnect.kde.org/ |
| SPICE | Server LGPL-2.1+, protocol BSD; spice-server 0.16.0 | Linux strongest, Windows agent/client | QEMU console display/input/audio/USB/clipboard, Red Hat/SPICE. QXL desktop not seamless. https://www.spice-space.org/download.html |
| PipeWire | MIT core, LGPL/GPL parts; 1.6.12 Nov 2026 | Linux host only | Audio/video/MIDI graph portal capture, Wim Taymans/Red Hat/freedesktop. WirePlumber policy complexity. https://pipewire.org/ |
| ROC Toolkit | MPL-2.0, OpenFEC deps; 0.4.0 Jun 2024, pushes Dec 2026 | Linux integration strongest, no Windows endpoint | Real-time audio FEC/clock sync, Roc contributors. Old release, dependency licenses. https://roc-streaming.org/ |
| Scream | MS-PL; 4.0 Sep 2022, push Aug 2026 | Windows virtual sound card, Linux receivers | Simple guest PCM out, duncanthrax/MSVAD. Stale release, signing, no loss/clock/mic. https://github.com/duncanthrax/scream/releases |
| FFmpeg | LGPL-2.1-or-later core, GPL if enabled; 9.1 Nov 2026 | Win+Linux, no official Windows binary | Codec/mux/filter encode VAAPI/NVENC/QSV, FFmpeg project. Build license/patent config. https://www.ffmpeg.org/ |
| GStreamer | LGPL-2.1-or-later core, plugins vary; 1.28.10 Dec 2026 | Win+Linux official binaries | Composable capture/WebRTC/PipeWire/VAAPI/D3D pipeline, GStreamer project. Plugin/license matrix. https://gstreamer.freedesktop.org/ |
| OBS pattern | GPL-2.0; 33.0.3 Nov 2026 | Win+Linux capture plugins | Source/filter/encoder/output plugin shape, OBS Project. Embed whole OBS heavy/GPL, pattern/plugin only. https://obsproject.com/ |
| Vulkan | Apache-2.0/MIT/CC-BY docs/headers; spec 1.4.372 Dec 2026 | Win+Linux driver-dependent | Common graphics target, Khronos. Extension variance GTX 1060 era. https://docs.vulkan.org/spec/latest/index.html |
| DXVK | zlib; v3.2.1 Dec 2026 | Windows DLLs for Linux/Wine/Proton, Windows Vulkan too | D3D8-11 to Vulkan drop-in, Philip Rebohle/doitsujin, Valve ecosystem. Vulkan feature/present timing. https://github.com/doitsujin/dxvk |
| VKD3D-Proton | LGPL-2.1; v3.2 Dec 2026 | Windows DLLs on Linux | D3D12 to Vulkan, Hans-Kristian Arntzen/Valve. Vulkan 1.3/descriptor indexing, old GPU deprioritized. https://github.com/HansKristian-Work/vkd3d-proton |
| Mesa | MIT/BSD/SGI mix; 26.3.3 Dec 2026 | Linux primary, not Windows driver replacement | RADV/ANV/NVK/Venus/lavapipe host+guest Vulkan, Mesa/freedesktop. NVK gap vs proprietary NVIDIA. https://www.mesa3d.org/ |

## Windows compat, shell, packaging, build

| Tool | License/activity | Parity | Job/seam/credit/risk |
|---|---|---|---|
| Wine Mono | Mixed Mono LGPL/MIT, own MIT, FNA Ms-PL/MIT, zlib/BSD/MS-PL/MPL audit; 11.3.0 Aug 2026 ARM64 | Windows PE payload for Linux/Wine, not Linux-native runtime | .NET Framework <=4.8.1 guest mscoree payload, WineHQ/CodeWeavers/Mono/FNA. Payload only, GPL reference bits must not ship. https://gitlab.winehq.org/mono/wine-mono/-/releases |
| ManagedShell | Apache-2.0; NuGet 0.0.379 Dec 2026 | Windows only WPF/net-windows | Guest AppBar/tray/tasks/Explorer hide engine, Cairo Development Team. Pin version, 0.0.x API churn. https://github.com/cairoshell/ManagedShell/wiki/AppBar |
| RetroBar | Apache-2.0; 1.22.122 Aug 2026, push Dec 2026 | Windows only WPF .NET | Guest Luna Olive taskbar/tray/clock, Sam Johnson/dremin. Taskbar only, unsigned/SmartScreen. https://github.com/dremin/RetroBar |
| Open-Shell | MIT; 4.4.198 May 2026 stable | Windows only Explorer-integrated | Guest classic two-column Start, Ivo Beltchev/Open-Shell Team. Explorer hook fragility, stay >=4.4.196. https://github.com/Open-Shell/Open-Shell-Menu |
| MSIX PSF | MIT; Microsoft 1.0.240212.1 Feb 2024 stale, TimMangan fork 2026.11.14 active | Windows only MSIX container | File/registry redirection Detours fixup pattern, Microsoft/Tim Mangan. Full-trust injection trusted code not sandbox, fork decision explicit. https://github.com/Microsoft/MSIX-PackageSupportFramework/ |
| hivex | Library LGPL-2.1-only, tools GPL-2.0-or-later; 1.3.26 late Nov 2026 | Linux/Unix host, Windows hive format | Offline REGF read/write profile seed/merge, Richard W.M. Jones/libguestfs. Not live registry/callbacks, parser hardening. https://www.libguestfs.org/hivex.3.html |
| NSIS | zlib/libpng core, bzip2/CPL modules; 3.13 Sep 2026 | makensis Linux/BSD/Windows, output Windows installer | Guest agent/installer EXE built Linux, Nullsoft/Amir Szekely/contributors. Elevated script audit, no MSI semantics. https://nsis.sourceforge.io/Docs/AppendixF.html |
| WiX | Source MS-RL, binary Open Source Maintenance Fee EULA; v7.0.1 Oct 2026 | Windows-only build msi.dll | True MSI/Burn authoring, Rob Mensching/FireGiant/.NET Foundation. Fee/EULA, no Linux build host, last rank. https://docs.firegiant.com/wix/ |
| CMake | BSD-3-Clause; 4.5.2 Dec 2026 | Excellent Win+Linux | One build graph/toolchains/CPack, Kitware. CMake4 drops old minimum, donor policy shim. https://cmake.org/download/ |
| Meson | Apache-2.0; 1.13.0 Dec 2026 | Full parity Python+Ninja | Cross-files/wraps mingw guest, Jussi Pakkanen. Second build system second truth. https://mesonbuild.com/Release-notes-for-1-13-0.html |
| Ninja | Apache-2.0; v1.13.2 Nov 2025 | Full parity single binary | Fast executor CMake/Meson, Evan Martin/ninja-build. Generator owns correctness. https://ninja-build.org/ |
| vcpkg | MIT tool/ports, library licenses own; registry Oct 2026 tool Nov 2026 | Win+Linux+macOS | C/C++ ports triplets manifest, Microsoft C++ team/community. Cold source build, self-host binary cache, port audit. https://github.com/microsoft/vcpkg |
| Conan | MIT client; 2.36.0 Dec 2026 | Full parity | C/C++ binary packages profiles/recipes, JFrog/ConanCenter. Private hosting Artifactory, recipe Python trust. Pick vcpkg or Conan one. https://docs.conan.io/2/changelog.html |
| Git | GPL-2.0-only parts compatible; 2.98.0 Dec 2026, Git for Windows 2.56.1(2) Nov 2026 | Full parity Windows lags | Source/provenance donor seams, Git project/Conservancy. 3.0 SHA-256/reftable/Rust pin format. https://git-scm.com/downloads/win.html |

## Free is not open source: traps

- Free of charge proprietary: WebView2, Slint royalty-free tier,
  Qt commercial, Avalonia XPF/Accelerate, Uno Studio, Dear ImGui
  Test Engine, WinFsp commercial alternative, WiX binary OSMF EULA.
  Source visible under commercial license is not OSS.
- Qt: LGPL dynamic modules safe path. GPL-only module use makes
  whole app GPL or paid license. LTS patches commercial first.
- Slint: royalty-free desktop/mobile/web attribution, embedded
  excluded. Appliance image may fall out to GPL or per-device pay.
- GPL/AGPL donors: separate process/IPC boundary unless combined
  work GPL. Deskflow/Lan Mouse/Looking Glass/OBS/Git/rsync.
- LGPL family linkable dynamic: Qt, GTK, WebKitGTK, hivex lib,
  libfuse, VKD3D-Proton, GStreamer/FFmpeg core. Static duties differ.
- Clean permissive cores: Avalonia/.NET/Uno/Tauri/egui/iced/SDL3/
  GLFW/ImGui/CEF/SQLite public domain/NNG/Cap'n Proto/FlatBuffers/
  gRPC/chezmoi/rclone/ManagedShell/RetroBar/Open-Shell/CMake/Ninja/
  Meson/vcpkg/Conan. Notices/credit still duty.
- Every lifted piece keeps copyright, license, named credit in
  About/notices. Pattern-only closed pieces no code/assets.

## Limits

Search/report only. No donor code lifted, no PC/VM touched, no
guest run, no frame/input/clipboard proof. Exact latest unverified
or secondary: Avalonia 12.2.1, Uno 6.7.462, egui 0.38.1, GTK
4.24.2, ImGui 1.93.0, WebView2 runtime 159, RocksDB exact tag,
SPICE release date, Scream latest. Re-verify license/activity at
lift. Tray/toast, OLE drag, reverse association, mic return,
per-window shared-surface present remain own-build seams.
