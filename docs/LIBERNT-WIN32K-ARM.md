# LiberNT win32k arm — StartMenu plug-in screenshot test

2026-12-20. Minimal plug only, per Mikal: don't overdo it.
Framing: Wine shell sucks, shell projects waiting on Wine don't
get support, Wine lacks a Windows piece — this is a Rusty Wine
fork tendril to LiberNT win32k answers, not a stock Wine shell
replacement claim. Wine shell remains cleaner today fast.
Genuine Microsoft win32k remains NK guest heart-backed.
This arm is **membrane, not heart-backed**: LiberNT is
ReactOS-derived, not genuine Windows.

Credits: NekoNT GPL-3.0 (m0nnnna/NekoNT, vendored
`donors/code/nekont`), LiberNT GPL-3.0 / ReactOS-inherited
headers (pinned image nt10.0-043-2555, fetched at run time),
Open-Shell 4.4.198 (Open-Shell/Open-Shell-Menu, fetched at run
time). No Microsoft binaries in repo. Mesa/Vulkan: ntgpu path
exists upstream; GPU bridge build skipped here (missing vulkan
python `base_generator` in container), GDI present used.

Harness: `scripts/libernt-win32k-startmenu.sh`
(+ `scripts/libernt-advapi32-shim.c`). Builds NekoNT
ntlayer/ntview-wl in scratch, makes LiberNT sysroot
(`win32k.syms` present), extracts Open-Shell StartMenu.exe /
StartMenuDLL.dll / StartMenuHelper64.dll / StartMenuL10N.ini /
XP Luna skin into sysroot, screenshots under headless sway+grim.

## Evidence (container, 2026-12-20)

- LiberNT `cmd.exe /c ver` runs Linux userspace:
  `Microsoft Windows [Version 10.0.19045.1]`, exit 0.
- LiberNT `C:\Windows\System32\notepad.exe` paints a real
  window on Wayland via LiberNT win32k + ntview-wl:
  `docs/proof/libernt-notepad-wayland.png`. Explicit System32
  path retested 2026-12-20 03:19 PST; LiberNT Windows and
  System32 copies are byte-identical (SHA-256
  `5e505df9fe3c2348b66191bf24044df1c2aad127cbd4a31100a4aa96e06030a2`),
  and differ from Wine prefix Notepad. The shell tripped
  win32k up: Explorer asserts before Progman/Shell_TrayWnd.
- LiberNT shell itself, `explorer.exe`: window paints, then
  ReactOS C++ assertion `::IsWindow(hWnd)`, `sdk\lib\atl\atlwin.h`
  line 1210, Abort/Retry/Ignore:
  `docs/proof/libernt-explorer-assert.png`.
  `explorer11.exe`: no window painted (empty sway frame).
- Open-Shell StartMenu first plug: import snap fails,
  `Failed to snap ADVAPI32.dll!InitiateShutdownW for
  StartMenuDLL.dll`, `NtRaiseHardError 0xc0000139`. Import audit:
  that is the only missing named import across StartMenu.exe /
  StartMenuDLL.dll / StartMenuHelper64.dll vs LiberNT DLLs
  (rest are ordinal imports).
- Shim landed: generated advapi32 forwarder (1,456 LiberNT
  exports to `advapi32_real.dll`) + `InitiateShutdownW` stub
  returning `ERROR_NOT_SUPPORTED`. Snap then passes, no fatal.
- After shim, `StartMenu.exe -nohook -open` exits clean status 0
  with no menu painted; `-settings` loops
  `NtUserFindWindowEx(...) = 0` retrying — it is looking for the
  Progman/Shell_TrayWnd shell window that LiberNT explorer never
  creates because it asserts first.

## Single highest blocker

No Progman/Shell_TrayWnd: LiberNT explorer asserts
`IsWindow(hWnd)` before creating the shell windows Open-Shell
hooks/places against. StartMenu menu paint is **not proven**
on this arm. Next step if pursued: fix/route around LiberNT
explorer shell-window creation (or provide a minimal Progman/
Shell_TrayWnd host window in the arm), then retest `-nohook -open`.

Container build notes: glibc 2.39 headers lack `TRAP_PERF`
enum (value 6) — scratch sed only, donor code unchanged.
`/tmp` too small for LiberNT image; harness work dir on disk.

## App sweep 2026-12-20 (membrane, not heart-backed)

Harness: `scripts/libernt-app-sweep.sh` (bounded 16s/app,
screenshot at 8s, headless sway + grim). Inventory: LiberNT
sysroot has no `resmon.exe` / `perfmon.exe` / `snippingtool.exe`
/ `narrator.exe`. Contact sheets:
`docs/proof/libernt-sweep-1.png`, `-2.png`, `-3.png`.

Painted real windows through LiberNT win32k on Wayland:
taskmgr (classic), taskmgr11 (Win11-style Processes, dark),
calc, charmap, control (Control Panel), mspaint, wordpad,
write, mmc (gray LiberNT Management Console), eventvwr
(+ "RPC server is unavailable" dialog), devmgmt (Display
adapters), dxdiag (ReactX Diagnostic Tool), magnify, osk,
regedit, notepad (System32), explorer (window, then known
assert). `docs/proof/libernt-taskmgr11.png`.

No window: services.exe (alive, no paint), msinfo32 (fatal
`NtRaiseException 0x6ba` RPC), cmd.exe (console, no paint),
StartMenu `-nohook -open` (exits clean, no menu).

## Shell host attempt 2026-12-20

`scripts/libernt-shell-host.c`: minimal Progman (black) +
Shell_TrayWnd (Luna Olive, "start" label, click/timer launches
Open-Shell `-nohook -open`). Host paints both windows:
`docs/proof/libernt-shell-host.png` (sway tiles them).
StartMenu still does not paint: `NtUserFindWindowEx = 0`
both as separate ntlayer process and as child process launched
by the host — ntlayer child processes do not share the host's
win32k desktop/session, so the shell windows are invisible to
StartMenu. That session-sharing gap is now the single highest
blocker for LiberNT-arm Start menu/taskbar. Wine shell fallback
taskbar+Start reference frame (white desktop, Wine Run/Exit
menu, not Open-Shell): `docs/proof/shell-taskbar-wine-fallback.png`.
