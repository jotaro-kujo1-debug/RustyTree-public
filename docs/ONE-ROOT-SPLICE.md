# One-root splice — prefix rule them all

Mikal, 2026-12-20 12:36 PST: "The prefix rule them all" /
"Splice them together like wire." Keep every piece; splice
wires between them under one prefix/root. Not deletion.

`scripts/rustytree-one-root.sh` — one root
(`RUSTYTREE_ROOT`, default `~/.local/share/rustytree/root`):

- Wine: `WINEPREFIX=$ROOT`
- LiberNT/NekoNT: sysroot=`$ROOT`, `c -> drive_c` symlink,
  so LiberNT `C:\Windows` is Wine `drive_c/Windows`, same files
- NK arms: crossing socket + guest frames under `$ROOT/session/`,
  one session identity in `session/session.env`
  (`NT_W32K_SESSION=1`, generated once, never rotated)
- avgpu: `SYSROOT=$ROOT`, same `drive_c`
- One profile `drive_c/users/mikal`, one registry
  (Wine `*.reg` at prefix root linked from `registry/`,
  LiberNT `registry/config` -> `drive_c/Windows/system32/config`)
- Seeding: hardlink copy of missing files only from a local
  LiberNT scratch sysroot (same inode, zero extra disk).
  Cross-filesystem seed refuses instead of blind-copying
  (blind fallback filled a 512M /tmp in testing);
  `RT_ALLOW_COPY=1` for a real copy. Nothing deleted.
- Sysroot-level wires beside `c/` are spliced too:
  `win32k.syms` hardlinked, `hives/`+`registry.d/` copied
  missing-only. Without them ntlayer dies `0xd0000144`
  before any window (control sysroot painted, bare root
  crashed, same binary, 2026-12-20).
- Hash stamp: ntlayer rebuilds only when donor source hash
  changed (`.stamps/ntlayer.sha`); stamp match skips rebuild.
  Fixes the stale-binary trap from the 2026-12-20 code review.

Actual wires beyond env, same root, container 2026-12-20,
membrane/Neko local, NOT heart-backed, LiberNT is
ReactOS-derived not genuine Windows:

1. NK authority answer consumed: `probe` runs rt-clean-bridge
   on `session/clean.sock`, client `service=0x104a monitors=1
   session=1 ok=1`, `MONITOR 0 0 1280 800`, bridge
   `served=1 clean=1 divergences=0`; answer spliced into
   `session/monitor.env` and exported to Wine/LiberNT runs.
2. LiberNT System32 Notepad paints from the one root on
   headless sway/Wayland: `docs/proof/one-root-notepad.png`
   (1280x720, mean 0.935, 1429 colors, exit status 0).
3. Shell host compiled into `drive_c/RustyTree/shell-host.exe`
   paints black Progman + Luna Olive Shell_TrayWnd "start"
   from the one root: `docs/proof/one-root-shell-host.png`.
   StartMenu child launches (log shows StartMenu.exe load)
   but no menu paints.
4. avgpu chain from the one root: `present_probe.exe`,
   `[gpu] route: direct driver`, `avgpu_umd: loaded`,
   `OpenAdapter10_2`, `vulkan: device ready` (Lavapipe dummy
   GPU). Present frame on Wayland not captured this run.

Single highest blocker: LiberNT session sharing — StartMenu
child process does not share shell host win32k desktop/session
(`NtUserFindWindowEx = 0` family), so Open-Shell menu still
does not paint. Wine arm under the same root is wired by env
only; Wine shell was not run (PC trap history, no blind rerun).
PC proof owed; do not tell Mikal to test until fully wired.

Credits: NekoNT GPL-3.0, LiberNT GPL-3.0/ReactOS headers,
Open-Shell, NK (jgarzik) MIT. No Microsoft binaries committed.

## Acceptance run (Mikal definition, 2026-12-20 12:37 PST)

"Right means it has the Vulkan drivers and the LiberNT shit
and it opens the fucking shell and stuff. Literally"

`scripts/rustytree-one-root.sh acceptance` — one launcher,
one root, all legs same run, container, membrane label:
NK probe first, shell host alive, LiberNT System32 Notepad
alive beside it, avgpu present_probe Vulkan leg while both
still up, screenshot during the run
(`docs/proof/one-root-acceptance.png`: Luna Olive "start"
tray + black Progman + Notepad in one frame, 1280x720,
mean 0.442, 1941 colors).

Verdict 2026-12-20: Vulkan PASS (avgpu direct route, device
ready, Lavapipe dummy — GTX 1060 PC later), LiberNT PASS,
Shell PASS, StartMenu menu MISSING (session-sharing blocker).
ACCEPTANCE: INCOMPLETE — not finished. Per Mikal's rule, do
not tell him to test anything until fully wired proven here.

## Windowed + NT_SESSION update (2026-12-20 12:43-12:53 PST)

Mikal: "Don't start in full screen. Start it in windowed
mode." One-root defaults now `NT_SCREEN=1280x720`,
`NT_WLFULLSCREEN=0` (fullscreen only `RT_FULLSCREEN=1`),
shell host is a captioned 1280x720 window with close box.

NekoNT upstream pulled incrementally (Mikal: "Then pull the
newer code in", "update pull, not wasteful"): 57 diff
entries vs vendored, 30 tracked files changed
(+1964/-255), new tests/patches 0010-0016, cache/sysroot/
Open-Shell preserved, no redownload, hash-stamp rebuild.
Upstream 0.3.0 `NT_SESSION=1` shared win32k arena now in
vendored `ntk.inc`; one-root exports `NT_SESSION=1` for
shell host + Notepad + StartMenu same root.

Session splice also in glue host: shell-host loads
Open-Shell StartMenuDLL.dll in-process (same session),
FindTaskBar(own pid) returns own Shell_TrayWnd,
FindWindow Progman/Shell_TrayWnd succeed,
ToggleStartMenu(-1) returns CMenuContainer hwnd.
LiberNT shell32 ordinal 261 SHGetUserPicturePath raising
stub spliced to honest E_NOTIMPL in glue host only.

Acceptance rerun windowed: Vulkan PASS, LiberNT PASS,
Shell PASS, menu HWND_ONLY — menu window created and
header band paints (docs/proof/one-root-menu-header.png,
no-skin), but menu items/content do not paint in frame
(docs/proof/one-root-acceptance.png, XP Luna skin black).
ACCEPTANCE: INCOMPLETE. Do not tell Mikal to test.
Next blocker: menu content paint (items/skin GDI alpha).

## Menu content paint differentials (2026-12-20 evening)

Membrane, windowed, NT_SESSION=1, one root. Menu window
348x74 header only, 1 child (search Edit), exstyle 0x88
(no WS_EX_LAYERED, layered/alpha ruled out), metrics
healthy (96 DPI, tmHeight 16, SM_CYMENU 19, icon 16/32,
workarea 1280x720 — DPI/font ruled out).

Guest env wire found: ntlayer passes only NTENV_X=Y into
Windows environment; RT_* knobs now ride NTENV_ (prior
no-skin test never reached shell-host, invalid).

Differentials, menu-region pixel counts:
1. Paint-critical seeds (MainMenu/SubMenuAnimation=0,
   EnableGlass=0, GlassOpacity=100, MenuShadow=0,
   OverrideDPI=96, icon sizes, MinMainHeight=480):
   still 74px, colors 2774.
2. No-skin force seed: 64px, colors 718. Skin ruled out.
3. MenuStyle 0 / 2: 74px / 64px. Style ruled out.
4. Explicit MenuItems1/2/7 full classic list + real
   .url items in mikal/Default/Public/ProgramData +
   6s auto-open delay: still 74px, colors 2774.
   Width moved 348->322 with short list, so items seed
   is read; item rows still enumerate/paint empty.

Acceptance rerun all legs same run: Vulkan PASS,
LiberNT PASS, Shell PASS, menu HWND_ONLY,
menu-region colors 186 mean 0.021.
ACCEPTANCE: INCOMPLETE. Do not tell Mikal to test.
Single highest blocker: Open-Shell item enumeration
inside LiberNT returns empty rows (shell namespace /
pinned-recent / programs tree), height collapses to
header+search despite seeded items and MinMainHeight.

## Menu enumeration splice (2026-12-20 evening)

Trace first (glue-host probe, donor DLL unchanged):
SHGetFolderPath CSIDL + SHGetKnownFolderPath/IDList/Item
all return real one-root paths (session user Default);
seeded .url items exist (FindFirstFile count 5/10).
Empty leg is IShellItem::BindToHandler in LiberNT
shell32: BHID_SFObject = E_NOINTERFACE (0x80004002),
BHID_EnumItems = 0x800401e5, every folder. Open-Shell
CShellItemEnumerator (ItemManager.cpp) therefore invalid,
rows empty. Classic namespace works:
SHGetDesktopFolder->BindToObject(Programs pidl)->
EnumObjects returns Notepad/Task Manager/Calculator.

Splices, glue host only:
1. IShellItem vtable BindToHandler slot rewired:
   SFObject -> SHGetIDListFromObject + desktop
   BindToObject; EnumItems -> IEnumShellItems wrapper
   over EnumObjects+ILCombine+SHCreateItemFromIDList.
   Errors pass through, no fake success. After splice
   Programs enum count=3 both paths; Programs tree
   enumerates real .lnk items (Accessories/Games/Admin).
2. CompatibilityFixes=3 seeded (enum shellitem+fix pidls).
3. SHAppBarMessage import rewired: LiberNT
   ABM_GETTASKBARPOS returned 0/empty rect, capping
   classic menu height at 74px header via
   CalculateWorkArea. Answer from real tray rect
   (4,656-1280,696, ABE_BOTTOM); AlignToWorkArea=0.
   Menu rect 4,347-352,656 (348x309).
4. Show seeds Computer/Favorites/Documents/Shutdown=2,
   LogOff=1; MinMainHeight 480->20 (item count, Win7).

Acceptance rerun all legs same run, windowed,
NT_SESSION=1, membrane/Neko local: Vulkan PASS,
LiberNT PASS, Shell PASS, StartMenu PASS — menu items
paint (Programs/Search/Favorites/Computer/Control
Panel/Network/Printers/Run/Shut Down), menu-region
4654 colors mean 0.804, docs/proof/
one-root-acceptance-menu.png. Menu frame captured
before Notepad steals focus (menu closes on deactivate).
ACCEPTANCE: COMPLETE (membrane, not heart-backed,
Lavapipe dummy GPU; GTX 1060 + PC proof still owed,
do not tell Mikal to test until fully wired there).

## Windowed evidence + start label (2026-12-20 13:05 PST)

Mikal: frame looked fullscreen, bottom-left read
"a tart". Cause: headless sway output was 1280x720,
same as RustyTree window, so frame filled screenshot.
Fix: sway output 1600x900 dark background, bar hidden;
1280x720 RustyTree window (titlebar "RustyTree") sits
inside larger desktop in acceptance frames. Start
button inset x=6 w=96 (was x=0 w=90 at edge), double
TextOut removed; "start" fully visible. Menu items are
real Open-Shell paint, not placeholder drawing.
Acceptance also captures devmgmt: LiberNT Device
Manager, Display adapters node present (collapsed;
adapter name not expanded). avgpu leg same run:
route direct driver, EnumAdapters2/QueryAdapterInfo
in avgpu.log; adapter identity software 1414:008c
Lavapipe dummy, LUID low 0x4e544c59 (prior avgpu doc).
All legs PASS again, ACCEPTANCE COMPLETE membrane.
