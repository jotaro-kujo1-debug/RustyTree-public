# openshell-wine — real menu/bar face behind Plasma Start widget

Relevance: one shell, real menu behavior not widget pretending.
Mikal 2026-12-23 ~20:36 PST "openshell stubs route on wine may be
better", ~20:39 "retrobar under wine could replace this", stub
widget lol. PC proof: Start widget click opens Olive Power on
Windows popup, placeholder face only.

`established=false`. Membrane/container only. No Wine, Open-Shell,
or RetroBar run here. No PC/VM touched. No donor/Microsoft
binaries in repo. Not driver-ready, not fully built.

## Pieces (`openshell_wine.py`, tests 21 checks)

- Dedicated prefix shape `~/.local/share/rustytree/wineprefix-shell`,
  launcher argv `wine <exe>` + `WINEPREFIX`, no shell string.
- Open-Shell install shape: `wine OpenShellSetup.exe /qn
  ADDLOCAL=StartMenu NOSTART=1` (StartMenu-only, no Classic
  Explorer/IE). Current exe `StartMenu.exe`, older
  `ClassicStartMenu.exe` both accepted, others refused.
- Stub COM/shell-folder entries: Linux Programs direct, WinApps
  shortcuts guest, one state-aware power entry (asleep "Power on
  Windows" power-on-available; awake "Shut down Windows" seat
  svc84 clean shutdown, never hard-kill). Duplicate/empty/
  control/`|`/>128 refused whole.
- Seat click intent: plasma-shell Start click record from
  `~/.local/share/rustytree/clicks.log` + guest state from
  `shell-state.txt` -> `menu-open host-wine` + guest intent awake,
  fail-closed power-on-available asleep. Widget route claim never
  trusted, unknown records refused, missing/duplicate guest line
  refused whole.

## Face verdict: Open-Shell menu wins, RetroBar host twin unproven

- Open-Shell: native C++ Win32/COM, MIT, StartMenu component
  installs alone, settings import `StartMenu.exe -xml <file>`.
  Wine's own explorer already walks IShellFolder/PIDL Start Menu
  folders, so shell-folder stubs have a real COM floor under Wine.
  No Explorer replacement needed host-side; guest Open-Shell keeps
  real COM. Risk: hooks/taskbar-button integration expects real
  Explorer tray; standalone menu-open trigger unproven under Wine.
- RetroBar host twin: C# WPF, net6.0-windows / net10.0-windows,
  needs Microsoft .NET Desktop Runtime in prefix. Wine Mono is a
  .NET Framework replacement; its WPF fork is incomplete/evolving,
  Mono upstream does not implement WPF. ManagedShell expects real
  Explorer Shell_TrayWnd/AppBar/tray. Guest RetroBar already works
  over RAIL and stays truth source. Host twin candidate only if
  WPF-in-prefix proves on PC; do not replace widget face on hope.
- Bar face stays Plasma widgets + guest RetroBar truth. Menu face
  becomes Open-Shell under Wine. Same seat state both.

## Sources (searched 2026-12-23, Tavily absent in container)

- https://github.com/Open-Shell/Open-Shell-Menu/discussions/1011
  (high: ADDLOCAL=StartMenu, NOSTART=1, StartMenu.exe -xml import)
- https://github.com/Open-Shell/Open-Shell-Menu
  (high: MIT, classic two-column style, components)
- https://gitlab.winehq.org/wine/wine/-/blob/448fcbc0c60d7228ed52f1f5d90f62be0a58289a/programs/explorer/startmenu.c
  (high: Wine explorer IShellFolder/PIDL start menu walk)
- https://github.com/dremin/RetroBar
  (high: ManagedShell, .NET Desktop Runtime requirement)
- https://github.com/dremin/RetroBar/releases
  (high: .NET 10 on Win10+, portable builds)
- https://retrobar.dev/faq/
  (medium: no Linux/Mac, Windows taskbar interfaces only)
- https://learn.microsoft.com/en-us/answers/questions/950270/can-i-run-net-6-0-wpf-app-on-linux
  (medium: WPF Windows-only, Wine theoretical)
- https://bugs.winehq.org/show_bug.cgi?format=multiple&id=32195
  (medium: Mono does not implement WPF)
- No WineHQ AppDB entry for Open-Shell/Classic Shell found in
  search (low confidence absence; PC run is the proof).

Unresolved: StartMenu.exe standalone under Wine without Explorer
taskbar, menu positioning over KWin panel, Wine COM merged-folder
Programs enumeration, RetroBar WPF in prefix with Desktop Runtime.

## Next PC step (Mikal exact yes only)

Pull, create dedicated prefix, install Open-Shell StartMenu-only
into it, run `wine StartMenu.exe`, click Plasma Start, see real
two-column Olive menu or exact Wine error. Rollback: delete
prefix dir, widget stub face unchanged.
