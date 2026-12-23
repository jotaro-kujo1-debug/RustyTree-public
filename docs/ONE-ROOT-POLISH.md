# One-root polish (2026-12-20, membrane)

Container only. Not heart-backed, not genuine Windows.
No PC test instruction until fully wired proven here.

## Search first
- MS DXGKDDI_QUERYADAPTERINFO + Mesa D3DKMT.cpp:
  KMTQAITYPE_UMDRIVERNAME=1, D3DKMT_UMDFILENAMEINFO
  {Version, WCHAR[MAX_PATH]} = 524 bytes, Version DX10=1/DX11=2.
- TrayClockWClass hierarchy: Shell_TrayWnd > TrayNotifyWnd >
  TrayClockWClass (Microsoft Q&A / classic Spy++ shape).
- ReactOS devmgr: TreeView_Expand expands class/device nodes;
  Display adapters child exists only if PnP enumerates it.

## Wired + verified
1. Stale-binary hash stamp: one-root + LiberNT scripts hash
   ALL donor .c/.h/.inc/build.sh. Mtime adoption removed.
   LiberNT overlay prunes upstream-deleted source files,
   preserves .cache/sysroot/openshell/shim. Sleep math guarded.
   Stamp observed: 7688b8fa1ad1, rebuild then skip on match.
2. avgpu UMDRIVERNAME gate landed in donor dxgkrnl.inc:
   NT_AVGPU=1 + type1 size524 version2 ->
   "[dxg] UMDRIVERNAME -> avgpu_umd.dll version=2",
   avgpu_umd.dll mapped, OpenAdapter10_2 called.
   Static gate build; ntlayer-direct rebuild blocked in this
   container (python xml module missing for vkbridge gen),
   labelled fallback, direct route not re-proven this run.
3. Shell host polish: 5 black-desktop icons left column
   (Recycle Bin/Home/Notepad/Task Manager/Control Panel,
   dblclick ShellExecute), TrayClockWClass clock child
   1s timer. HWNDs observed: icons 0x200b6..0x200be,
   clock 0x200c8. No sway/grim this session: no new screenshot,
   pixel proof owed. Prior frame:
   docs/proof/one-root-acceptance-menu.png
4. Menu launch test RT_MENU_LAUNCH_TEST=1: keyboard Down+Enter
   into Open-Shell menu, new window 0x800f2, Control Panel
   .cpl modules mapped (wined3dcfg.cpl etc). Launch path real,
   item identity by module load, not pixel.
5. Device Manager: devmgmt.exe runs, PnP enumerates
   ROOT\BASICDISPLAY\0000 repeatedly. Adapter expand/name
   pixel still unproven (no sway/input this session).
   Prior frame: docs/proof/one-root-acceptance-devmgmt.png
6. Windowed persistence: session/window.env records
   NT_SCREEN=1280x720 NT_WLFULLSCREEN=0 RT_FULLSCREEN=0;
   fullscreen only explicit, never sticky.

## Still incomplete
- New screenshot with icons/clock/menu (sway/grim absent).
- ntlayer-direct rebuild with gate (vkbridge gen deps).
- Devmgmt adapter expand pixel + GTX 1060 identity (PC).
- Acceptance rerun this session: Vulkan FAIL (direct absent),
  menu HWND_ONLY pixel (no grim), LiberNT+shell PASS.
  Earlier COMPLETE membrane frame stands, not re-proven today.
