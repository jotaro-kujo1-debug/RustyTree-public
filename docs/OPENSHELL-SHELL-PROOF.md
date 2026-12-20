# Open-Shell (Classic Shell) on translator shell + RustyTree logo

Label: translator-on-Wine 12.0-rc2, Neko local, **not heart-backed**,
no VM runtime, no new seam. Ultimate shape: open Windows programs in
a unified shell without VM on Linux (unified shell, not unified
kernel); pod/headless VM fallback only if translator imperfect.
Classic Shell test is a step toward that shell.

## RustyTree logo on Start button (local, proven paint)

Wine explorer Start button drew the winlogo/Wine icon via
`DrawCaptionTempW(..., DC_ICON)` (`programs/explorer/systray.c`).
Patch now draws `IDI_RUSTYTREE` (`resources/rustytree.ico`, from
`assets/rustytree-logo.ico`, tree-face logo) + "Start" label.
Branding only; Wine credit/licence stays in `patches/NOTICE-WINE.md`
and `donors/CREDITS.md`, per-file Wine notices unchanged.

- `docs/proof/shell-rustytree-logo-wine12.png` — shell desktop,
  taskbar Start button with RustyTree logo, cmd banner/prompt.
- `docs/proof/shell-rustytree-logo-taskbar-zoom.png` — taskbar crop.
- Same run: om_probe fails=0, combined 5 cycles session=1 cfails=0.

## Open-Shell install+run (Actions, install+run proven, menu paint not yet)

Fixture: OpenShellSetup_4_4_198.exe (Classic Shell successor,
MIT, sha256 a4d2d445...c3f verified). Setup stub is 32-bit;
container seccomp SIGSYS-kills it locally (install_exit=159 Bad
system call, verified), so lanes run on public GitHub Actions
(private Actions billing-blocked), installer fetched on runner only.
Workflow `.github/workflows/openshell-shell.yml`, script
`scripts/openshell-shell-proof.sh`.

Run 50553681503: `ADDLOCAL=ClassicStartMenu` installed nothing
(install_exit=0, INSTALL Return value 1, marker=no) — feature name
wrong for 4.4.198 (features: ClassicExplorer, StartMenu, ClassicIE).

Run 50554153336 (no ADDLOCAL, all components):
```
wineboot_exit=0 wow64_populated=yes install_exit=0
INSTALL Return value 1, LaunchStartMenu Return value 1
marker=yes  Program Files/Open-Shell/StartMenu.exe
startmenu_open_exit=0
tasklist: explorer.exe, cmd.exe, StartMenu.exe PID 240, explorer.exe 248
```
Installed: StartMenu.exe, ClassicExplorer32/64.dll,
ClassicExplorerSettings.exe, Open-Shell Start Menu shortcuts.
Start click paints Wine explorer menu now with Programs /
Control Panel / Run... / Exit desktop
(`docs/proof/openshell-startclick-wine12.png`).

**Not claimed:** Open-Shell classic menu itself did not paint.
`StartMenu.exe -open` exit 0, screenshot unchanged
(`docs/proof/openshell-open-wine12.png`, 274 colors = shell before).
Exact blocker clues in logs:
- `regsvr32: Failed to load DLL 'C:\windows\system32\StartMenuHelper64.dll'`
  (32-bit helper registered OK) — hook DLL into explorer suspect.
- `fixme:shell:DllGetClassObject failed CLSID={26ee0668-a00a-44d7-9371-beb064c98683}`
- `fixme:secur32:GetUserNameExW NameFormat 3 not implemented`,
  winbrand BrandingFormatString semi-stub.

Run 50554837340 (logo patch + diagnostics): install marker=yes,
StartMenu.exe running, RustyTree logo on Start button in Actions
frame too (`docs/proof/shell-rustytree-logo-actions-wine12.png`,
389 colors vs 274 pre-logo), Start > Programs > Open-Shell submenu
paints (`docs/proof/openshell-programs-wine12.png`).
`StartMenu.exe -settings` did not paint a settings dialog in frame.
Helper refined: StartMenuHelper64.dll present (446K), imports only
system DLLs, loads native under regsvr32 but registration hangs
(helper64_regsvr32_exit=124 timeout) — DllRegisterServer/hook path
is the exact menu-paint blocker to fix next, no new seam.

## Classic menu paint PROVEN (run 50560431404)

Fixes: explorer Progman window (Open-Shell FindWindow("Progman")
before hooking; Wine shell had none), StartMenu launched inside
shell desktop (cross-desktop FindWindow silently never hooked),
64-bit system32 regsvr32 only for StartMenuHelper64 (hang was
32-bit regsvr32; helper64_regsvr32_exit=0, 32-bit bypassed),
GetUserNameExW NameDisplay, shell32 CLSID_AllControlPanelItems
{26EE0668-A00A-44D7-9371-BEB064C98683} factory, seeded
WinVersion=167791205 + MenuStyle Win7 / EnableStartButton=0 /
CustomTaskbar=0 / GlassOverride=0 / SkinW7 Immersive opaque
(OPAQUE=1 DISABLE_MASK=1 USER_IMAGE=0 USER_NAME=0).

Hooked phase: startup log "hooking Explorer", StartMenuDLL
InitStartMenuDLL inside explorer, Settings dialog paints
(`docs/proof/openshell-settings-wine12.png`), OK dismisses.
Start click still Wine menu in hooked phase (button intercept
not yet). HOOK_NONE phase `StartMenu.exe -nohook -open`
(-toggle alone exits by design) paints classic Win7 menu:
Documents/Pictures/Music/Recent/My Computer/Settings/
Control Panel/Help and Support/Run/Shut down/Search programs
and files (`docs/proof/openshell-classic-menu-wine12.png`,
213 colors, menu over cmd banner/taskbar). Some <No Text>
entries + empty left Programs column remain.

## Buttons / XP Luna / RetroBar (2026-12-19)

Translator-on-Wine 12.0-rc2, Neko local, not heart-backed. Public Actions
50561181289 (buttons), 50562028912 + 50562964114 (XP/RetroBar).

Button clicks in classic menu, screenshot each:
- Documents: menu stayed, no window — BROKEN/no-op.
- Pictures, Music, My Computer, Settings, Help and Support, Run...:
  menu closed, no window/dialog/process — BROKEN/no-op.
- Recent: hover submenu paints "(Empty)" — works as submenu.
- Control Panel: hover submenu paints Add/Remove Programs, Display
  Settings, Game Controllers, Internet Settings — submenu works;
  clicking Control Panel itself does not open a window. Screenshot
  docs/proof/openshell-controlpanel-submenu-wine12.png.
Root shape: menu items resolve shell folders/CLSID but Wine explorer
has no file-browser window to open them into; Run/Help have no dialog
host in shell desktop. Fix path: explorer file window + Run dialog.

XP/RetroBar attempt: seeded MenuStyle=1 (Classic two columns),
SkinC1/SkinC2=Windows XP Luna, SkinW7=Windows Aero, AlignToWorkArea=1.
RetroBar v1.22.122 portable (64-bit) + .NET 10 Desktop Runtime
installed in prefix on runner only (dotnet_install_exit=0, runtime
loaded mscordaccore), settings.json Theme="Windows XP Blue" seeded.
Result: RetroBar process exited, no XP taskbar painted; XP Luna menu
not captured (timing: Wine Start menu in frame). Screenshot
docs/proof/openshell-xp-retrobar-attempt-wine12.png. NOT proven.
Next: capture RetroBar crash reason (WPF/AppBar), fix script timing
so nohook menu is in frame before clicks.

## Destinations paint + XP Luna (2026-12-19 evening, runs 50565402602, 50566549956, 50567900604, 50568945797, 50570006972)

Translator-on-Wine 12.0-rc2, Neko local, not heart-backed, no VM
runtime, no membrane, no new seam. Public Actions, screenshot per
destination, XP Luna classic menu (MenuStyle=1, SkinC1/C2 XP Luna).

Root causes fixed in patches/wine-12.0-rc2-nkom.patch:
1. Folder DDE: wine.inf Folder/Directory open had ddeexec
   ViewFolder, application Folders, no command, no topic;
   shlexec dde_connect defaulted topic System, shell32 DDE
   requires topic Shell, Shell topic unhandled, and dde_connect
   reported success anyway so explorer fallback never ran.
   Fix: open command + ddeexec topic Shell in wine.inf,
   SHELL_OnExecute ViewFolder/ExploreFolder in dlls/shell32/dde.c.
2. Virtual CLSID explorer root: explorer.exe ::{CLSID} mangled by
   GetFullPathNameW / ShellExecute fallback. Fix in
   programs/explorer/explorer.c: ::{CLSID} and shell:::{CLSID}
   roots open as-is, shell:<name> delegates to shell32.
3. No shell: protocol in shell32. Fix execute_shell_protocol in
   dlls/shell32/shlexec.c: shell:Personal/My Pictures/My Music/
   Downloads/Desktop/Recent/Startup/Programs/AppData/Fonts/
   Windows/System/ProgramFiles etc, shell:MyComputerFolder/
   ControlPanelFolder/PrintersFolder/RecycleBinFolder via
   ::{CLSID}, shell:::{2559a1f3-...} Run dialog hosted by
   rundll32 shell32.dll,RunDlg_RunDLLW (new export, dialogs.c).
4. IShellDispatch FileRun/Help/ControlPanelItem were E_NOTIMPL.
   FileRun launches Run dialog, Help opens %WINDIR%\Help in
   explorer (hh.exe alone launches and exits unpainted),
   ControlPanelItem via cplopen/control.exe.
5. ItemMenu_InvokeCommand string verb "open" unhandled
   (shlview_cmenu.c); added open/explore -> execute_verb.
6. ItemMenu_QueryContextMenu CMF_DEFAULTONLY inserted nothing,
   so Open-Shell ACTIVATE_EXECUTE GetMenuDefaultItem found no
   default verb and never invoked. Fix: default verb inserted
   under CMF_DEFAULTONLY. CLSID filetype open -> explorer
   ::{guid}; wine.inf shell\open\command for My Computer
   {20D04FE0-...}, Control Panel {21EC2020-...}, All Control
   Panel Items {26EE0668-...}.
7. InitiateShutdown was ERROR_CALL_NOT_IMPLEMENTED stub;
   local shutdown now ends the Wine session via ExitWindowsEx
   (wineboot --end-session), host never shut down. Remote
   shutdown still honest ERROR_CALL_NOT_IMPLEMENTED.
   IShellDispatch ShutdownWindows likewise ends Wine session.
   SetSuspendState remains Wine stub (Sleep no-op).

Button truth, run 50568945797 + 50570006972 screenshots:
- Documents: BROKEN. Click leaves Luna menu open, no window
  (double-folder user+common item; submenu does not expand).
  shell:Personal destination itself paints locally.
- Pictures: WORKS. Pictures explorer window, Screenshots folder.
  docs/proof/openshell-pictures-wine12.png
- Music: no Music item in classic Luna menu; via Run dialog
  shell:My Music WORKS, Music explorer window.
  docs/proof/openshell-music-wine12.png
- My Computer: WORKS. Control Panel, (C:) 144 GB, (Z:) drives.
  docs/proof/openshell-mycomputer-wine12.png
- Control Panel click: WORKS. Game Controllers, Internet
  Settings, Display Settings, Add/Remove Programs applets.
  docs/proof/openshell-controlpanel-wine12.png
  Hover submenu does not expand in Luna style; Add/Remove
  submenu click no window.
- Settings: click no window, hover submenu does not expand
  in Luna style. BROKEN as destination (Open-Shell settings
  dialog itself painted in hooked phase, earlier proof).
- Recent: hover submenu paints (Empty). Works as submenu.
- Help and Support: WORKS run 50570006972, Help folder window.
  docs/proof/openshell-help-wine12.png
- Run...: WORKS. Run dialog, Open combo, OK/Cancel/Browse.
  docs/proof/openshell-run-wine12.png
- Shut Down submenu: paints Switch user/Log off/Lock/Sleep/
  Hibernate/Restart/Shut down.
  docs/proof/openshell-shutdown-submenu-wine12.png
  Sleep click: session stays alive, no-op stub, honest.
  Shut Down click: Wine shell session ends, black frame,
  host untouched. WORKS as session end.
- XP Luna menu: PAINTS, blue classic two-column.
  docs/proof/openshell-xp-luna-wine12.png

RetroBar: NOT proven, exact blocker chain:
- v1.22.122 requires Microsoft.NETCore.App 10.0.0 (run
  50565402602 direct log: only 9.0.23 found, download dialog).
  Search: RetroBar 1.22 migrated .NET 6 -> .NET 10 on Win10+
  (ntcompatible.com/story/retrobar-122-released-net-10-upgrade,
  techspot.com/downloads/7933-retrobar.html). .NET 10 WPF has
  Wine bug 59041 casting break, so 1.22 is wrong pin for Wine.
- v1.21.32 portable 64-bit targets net6.0 (runtimeconfig in
  single-file exe: Microsoft.WindowsDesktop.App 6.0.0).
  wine-mono 11.3.0 (Wine 12 MONO_VERSION, dl.winehq.org/
  wine/wine-mono/11.3.0/wine-mono-11.3.0-x86.msi) installed
  first, then .NET 6 Desktop Runtime, GDI renderer seed,
  Avalon DisableHWAcceleration=1, LogPixels=96.
- Run 50566549956: RetroBar .NET 6 crashed in ManagedShell
  AppVisibilityHelper, COM CLSID {7E5FE3D9-985F-4908-91F9-
  EE19F9FD1514} REGDB_E_CLASSNOTREG. Search: that CLSID is
  AppVisibility, IID IAppVisibility {2246EA2D-CAEA-4444-A3C4-
  6DE827E44313}, GetAppVisibilityOnMonitor/IsLauncherVisible/
  Advise/Unadvise (autoitscript.com/forum/topic/141876).
  Fix: IAppVisibility implemented in shell32 (shellole.c,
  shell32_classes.idl coclass), reports MAV_NO_APP_VISIBLE,
  launcher hidden, events never fire in Wine shell.
- Runs 50567900604/50568945797/50570006972: RetroBar gets past
  AppVisibility into WPF Window.Show/openTaskbar, then
  Environment.FailFast in HwndSource.SetLayoutSize
  (MS.Internal.Invariant.FailFast), process terminates, no
  XP taskbar paints. Software rendering + DPI seeds did not
  change it. That is the current RetroBar blocker; 3 attempts
  on this wall, stopped per rule. XP Luna menu paints without
  RetroBar; Wine explorer taskbar remains the taskbar.
