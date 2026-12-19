# gogpu/systray — SNI pattern for Shell_NotifyIconW -> KDE (LATER)

Tray is LATER: program first, KDE is the shell, Explorer/tray/sihost
are not the gate for program execution (user 2026-12-14). This card
is pattern audit only — nothing implemented, no Wine/ALPC touched,
container only. Cross-links: [WIN4WINE-SHELL.md](WIN4WINE-SHELL.md)
(opposite direction: Linux icons INTO genuine tray),
[THOR-WIN4WINE-FEDORA.md](THOR-WIN4WINE-FEDORA.md) (genuine tray
needs stobject/services staged, not just Shell_NotifyIcon).

## Verified identity / license (gh API + raw source, 2026-12-14)

- `github.com/gogpu/systray`, pure Go, zero CGO, standalone (no
  gogpu framework dep). Created 2026-04-05, HEAD `6f0aee4ae8d8`
  (2026-12-09), latest release v0.3.0 (2026-08-30), 91 stars /
  17 forks. Young, small — treat as reference, not dependency.
- **MIT** (Copyright 2026 Andrey Kolkov and GoGPU Contributors).
  Pattern copy is license-clean; even code reuse would be legal
  with notice, but RustyTree is Rust — original reimplementation
  of the protocol shape, no Go code transplanted.
- Deps: Linux `godbus/dbus/v5` v5.2.2, Windows `golang.org/x/sys`,
  macOS `go-webgpu/goffi`. Go 1.25+.
- Layout: public API `systray.go`/`menu.go` -> `internal.PlatformTray`
  interface (`Create/SetIcon/SetTooltip/SetMenu/ShowNotification/
  Show/Hide/Bounds/Run/Destroy`, callbacks `OnClick/OnDoubleClick/
  OnRightClick`) -> `internal/platform_windows.go` (~43KB,
  Shell_NotifyIconW), `internal/platform_linux.go` (1029 lines,
  D-Bus SNI + dbusmenu), `internal/platform_darwin.go`.
  Qt6 `QPlatformSystemTrayIcon` three-layer shape, per README.

## Critical shape correction: it is NOT a bridge

gogpu/systray is an **app-side client library**: one Go app calls
one API and it dispatches to Shell_NotifyIconW *on Windows* or to
SNI *on Linux*. It never translates a Windows app's
Shell_NotifyIconW call into an SNI item. RustyTree needs the
inverse server shape:

```
genuine Win app --Shell_NotifyIconW(NIM_ADD/MODIFY/DELETE,
  NOTIFYICONDATAW{hWnd,uID/guidItem,uCallbackMessage,hIcon,szTip,
  dwState,szInfo...})--> membrane intercept (shell32/Wine side,
  LATER lane) --> host tray broker (Rust, session D-Bus)
  --> org.kde.StatusNotifierItem object --> KDE Plasma tray
KDE click --> Activate/SecondaryActivate/ContextMenu(x,y)
  --> broker --> synthesize callback to app hWnd:
  PostMessage(hWnd, uCallbackMessage, wParam, lParam)
```

So only the Linux half transfers as pattern; the Windows half is
useful only as a field-semantics checklist (NIM_*, NIF_*,
NOTIFYICON_VERSION_4 lParam=event/LOWORD + coords, TaskbarCreated
re-add, message-only callback window). The intercept, identity
map, and callback synthesis are ours to design — no donor does it.

## Linux half, verified in source (the transferable pattern)

- Per-tray private session-bus connection; bus name
  `org.kde.StatusNotifierItem-<pid>-<trayid>` (DoNotQueue, must be
  primary owner); objects `/StatusNotifierItem`
  (`org.kde.StatusNotifierItem`) and `/MenuBar`
  (`com.canonical.dbusmenu` v3), full introspection exported.
- Registration: subscribe `NameOwnerChanged` for
  `org.kde.StatusNotifierWatcher` BEFORE first
  `RegisterStatusNotifierItem(busName)`, re-register when watcher
  gets a new owner (Plasma restart = Windows TaskbarCreated
  analog). Initial registration failure non-fatal (watcher may
  start later). **Copy this ordering exactly.**
- Properties: Category=`ApplicationStatus` (hardcoded), Id (stable
  external ID or bus name — Plasma remembers visibility by Id),
  Title, Status Passive/Active, IconName="", IconPixmap,
  ToolTip `(sa(iiay)ss)`, Menu=`/MenuBar`, ItemIsMenu=**true**,
  WindowId=0, IconThemePath="". Show/Hide = Status Active/Passive
  + `NewStatus` signal; Destroy = Passive + ReleaseName + close.
- Icon: PNG bytes -> decode -> single `IconPixmap` entry
  `(iiay)` ARGB32 **network byte order** `[A,R,G,B]`, `NewIcon`
  signal. Tooltip: Title + ToolTip.title, `NewTitle`.
- Clicks: `Activate(x,y)`->OnClick, `SecondaryActivate(x,y)`->
  OnDoubleClick, `ContextMenu(x,y)`->OnRightClick, `Scroll` no-op.
- Menu: app-declared tree served via dbusmenu
  GetLayout/GetGroupProperties/Event/AboutToShow(+Group),
  LayoutUpdated/ItemsPropertiesUpdated signals, stable never-reused
  dbus IDs (stale ID resolves to same item or nothing — good
  discipline, same as our handle rules), checkbox/radio/separator/
  submenu/icon-data.
- Notifications: `org.freedesktop.Notifications.Notify`
  (app_name, replaces_id=0, app_icon, title, body, no actions,
  no hints, expire=-1). Fire-and-forget.
- Bounds() = (0,0,0,0): SNI does not expose icon position.

## Exact split to copy as pattern (when tray lane opens, not now)

Copy (protocol shape, reimplemented in Rust e.g. zbus):
1. Broker-owned SNI object per (app process, hWnd, uID|guidItem):
   private connection or unique bus-name suffix per icon, stable
   Id derived from app identity + uID/guid so Plasma visibility
   prefs survive restarts. NIM_ADD->create+Register, NIM_MODIFY->
   property update + NewIcon/NewTitle/NewStatus, NIM_DELETE->
   Passive + ReleaseName. Process death = connection drop =
   icon auto-removed by watcher (honest lifetime, no orphans).
2. Watcher-restart re-registration with subscribe-before-register
   ordering (above).
3. Icon conversion: HICON -> pixels -> ARGB32 big-endian
   IconPixmap, multiple sizes if HICON carries them (donor sends
   one; we can do better). szTip -> ToolTip/Title. dwState
   NIS_HIDDEN -> Status Passive; NIS_SHAREDICON/NIF_STATE noted.
4. Click callback synthesis: Activate->`WM_LBUTTONUP` (or
   `NIN_SELECT` if app set NOTIFYICON_VERSION_4 via NIM_SETVERSION),
   SecondaryActivate->`WM_MBUTTONUP`, ContextMenu->
   `WM_RBUTTONUP`/`WM_CONTEXTMENU`; wParam = uID (v<4) or
   coords+uID packing (v4), lParam = event. Coordinates from
   Activate(x,y) when host provides them, else honest 0 — never
   fabricate icon rect; Shell_NotifyIconGetRect must answer
   failure/unknown, SNI gives no geometry (donor Bounds proves it).
5. Balloon: NIF_INFO szInfo/szInfoTitle/dwInfoFlags ->
   freedesktop Notify; only claim success if Notify returns.

Do NOT copy / donor defects for our semantics:
- **ItemIsMenu=true (const)**: per SNI spec the host then prefers
  showing the menu / ContextMenu over Activate — left click opens
  dbusmenu and OnClick may never fire on Plasma. Qt's adaptor
  returns false for exactly this reason. Windows apps expect
  left-click callback first. **We must export ItemIsMenu=false.**
- **dbusmenu half mostly unusable**: donor menu is declared ahead
  by the app; a Windows tray app builds its HMENU only inside its
  right-click callback (TrackPopupMenu). Broker cannot serve
  GetLayout for a menu that does not exist yet. Pattern instead:
  `Menu=/NO_DBUSMENU` (KDE sentinel) + ContextMenu(x,y) ->
  synthesize right-click callback -> app pops its own menu as a
  membrane Wayland surface at (x,y). dbusmenu only if a future
  lane intercepts menu construction — not assumed.
- **SecondaryActivate != double-click**: donor maps middle-click
  to OnDoubleClick; SNI has no double-click signal at all. We map
  honestly to WM_MBUTTONUP and synthesize WM_LBUTTONDBLCLK only
  from two Activate calls inside GetDoubleClickTime, if at all.
- Scroll no-op in donor; we can map Scroll(delta,orientation) to
  WM_MOUSEWHEEL callback — optional, later.
- No NeedsAttention status, no AttentionIconPixmap/OverlayIcon,
  Category hardcoded, WindowId=0, IconName empty: balloon/urgency
  (NIF_INFO realtime, dwState) has no donor pattern; design ours
  (Status=NeedsAttention while balloon unacknowledged) or omit
  honestly. Notify has no actions/replaces_id, so
  NIN_BALLOONUSERCLICK/TIMEOUT/SHOW/HIDE callbacks cannot be
  honored from donor shape — do not fake them.
- PNG-only icon input, single pixmap, no theme name: HICON path
  is ours. Go/godbus itself: not a dependency, Rust broker only.

## Direction vs Win4Wine / genuine Explorer (later, optional)

WIN4WINE-SHELL tray bridge is the reverse (Linux SNI/XEmbed icons
into genuine notification area) and THOR card shows genuine Win7
tray needed stobject + audio service + device icon staged before
volume icon appeared. With KDE as shell, SNI-out (this card) is
the primary tray surface; genuine Explorer tray, if ever proven,
is a second consumer of the same broker identity map — never
double-host an icon in both, and never block program execution
on either. sihost/ShellExperienceHost staging is its own later
audit, not implied by this donor.

## Confidence / unresolved

High: identity, MIT, layout, Linux-half behavior, ItemIsMenu and
SecondaryActivate defects (source-read + SNI spec/Qt adaptor
cross-check). Medium: Plasma's exact Activate-vs-menu behavior
with ItemIsMenu=true on current Plasma (spec says prefer menu;
not live-tested, container has no Plasma session — no live claim).
Unresolved by design (later lane): where Shell_NotifyIconW is
intercepted (Wine shell32 patch vs membrane shim vs NK trace),
guidItem identity across app restarts, HICON multi-size
extraction, balloon callback honesty, /NO_DBUSMENU behavior on
non-KDE hosts. No tray code written; program-first stands.

Sources:
- https://github.com/gogpu/systray (README, LICENSE, go.mod,
  internal/platform.go, internal/platform_linux.go,
  internal/platform_windows.go — read via gh API 2026-12-14)
- https://pkg.go.dev/github.com/gogpu/systray@v0.3.0
- SNI ItemIsMenu semantics: Qt qstatusnotifieritemadaptor.cpp
  (returns false, KDE-docs comment), freedesktop xdg-specs SNI
