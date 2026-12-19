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
