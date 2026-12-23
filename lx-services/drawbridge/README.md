# drawbridge — full guest OS as drawbridge, Linux as DWM (membrane)

Mikal question/order 2026-12-23: how .NET and Qt work together with
App-V-like application virtualization, full OS as drawbridge, light
headless guest install set, guest thinking Linux is DWM.

Relevance plain: Windows apps native-like on Linux. Strong guest OS
semantics carry the load (registry, objects, win32k, services in the
guest); Qt/.NET shell and KWin composition carry presentation; weak
presenter paint boxes carry nothing.

Own code, pattern credits only, no donor code lifted: ManagedShell
Apache-2.0 (Cairo team/dremin), RetroBar Apache-2.0, Open-Shell MIT,
Qt Bridge for C# LGPL-3.0-only/commercial Technology Preview, FreeRDP
RAIL Apache-2.0, SPICE vd_agent GPL pattern (separate process boundary),
App-V/MSIX App Attach/PSF and UE-V Microsoft product patterns only.

## Answer shape

- Guest .NET agent (ManagedShell-shaped) owns window/tray/catalog truth
  in interactive session 1. A session-0 service only spawns/supervises
  the session agent (vd_agent pattern); session 0 never does GUI.
- Headless is not sessionless. Server Core has no desktop shell
  packages; GUI apps still need an interactive session (auto-logon,
  dummy display or RAIL surface). Light guest = small install set
  below on a minimal Windows, not zero session.
- Qt: guest QML shell over C# backend via Qt Bridge for C#
  (Technology Preview; Qt docs table lists Windows x64, .NET 8+,
  Qt 6.10+). Host: same `shell/OliveShell.qml` and Luna Olive theme on
  native Qt QML, layer-shell-qt under KWin, fed by .NET/Mono backend
  records over the channel. Same model rows both sides, hash-checked.
  QWindow embedding cannot cross guest/host; frames cross as surfaces.
- App bubble: App-V virtual registry merged reads COW > package >
  native, writes COW only (Microsoft App-V client docs). MSIX App
  Attach/PSF: VFS merged with native directories, registry.dat merged
  into HKLM\Software, HKCU writes copy-on-write per-user per-app,
  PSF launcher fixups for stubborn apps. Bubble escape refused.
- UE-V: HKCU + AppData Roaming settings captured on close, applied on
  open/logon. Settings only; bubble is app, RAIL/Mono is window.
- Routes: native app launch -> bubble -> guest OS semantics -> RAIL
  surface -> Qt host window. Managed app -> Mono/Qt local rendering,
  guest only for settings/semantics it actually needs.
- Linux as DWM: guest apps think DWM composition/thumbnail/present is
  local. Requests route `linux-dwm`: KWin/Qt host owns composition,
  live thumbnail relationships (DwmRegisterThumbnail/
  DwmUpdateThumbnailProperties shape), present ack, focus, input
  return. Surfaces/input/focus cross the drawbridge; stale surface
  generation, unknown HWND, and session-0 GUI fail closed.

## Guest install set (light headless guest)

Required: `rt-guest-agent` (.NET ManagedShell-shaped, session 1),
`rt-guest-service` (session-0 supervisor, no GUI), `rdp-remoteapp`
(Windows RDP/RemoteApp allowlist, FreeRDP host client),
`appv-msix-bubble` (App Attach/PSF pattern), `uev-agent`,
`dotnet-runtime`.
Optional guest-visible: `retrobar`, `open-shell`,
`qt-bridge-csharp` guest QML shell.

## Run

`./build.sh` — artifacts under `~/workspace/.drawbridge`, never in repo.

## Limits, exact

Membrane records and loopback channel only. No PC/VM touched, no real
guest agent, no real App-V/MSIX/UE-V product, no Qt Bridge run, no
KWin/Wayland present, no RAIL session. Not driver ready, not fully
built. Next real step only on Mikal exact yes: install the guest set
in Mikals guest, agent over seat channel, one native app bubble ->
RAIL surface -> Qt host window with input return.

Sources checked 2026-12-23: Microsoft App-V client interaction docs
(VREG COW > package > native), Microsoft MSIX packaged-app/PSF docs,
Microsoft Server Core vs Desktop Experience, Qt Bridges docs and
qtbridge-csharp repo (LGPL-3.0-only/commercial, Technology Preview,
Windows x64, .NET 8+), Microsoft DWM functions docs. Donor map:
`donors/guest-forwarders.md`.
