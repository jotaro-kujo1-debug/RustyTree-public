# WineTest + one-root acceptance (2026-12-20, membrane)

Container only. Not heart-backed, not genuine Windows.
Gate (Mikal): ready for human only if WineTest subset AND
one-root acceptance both pass fully wired. Verdict below:
NOT READY by that gate. No PC test instruction.

## WineTest subset
- Prebuilt daily artifact winetest64.exe, GitLab job 335738,
  tests build c8cb72863a24, 84M, sha256
  3403c2753684c52ff69b940a7dd7fbefbc229830a678f29081888f93bdb0a2a4
  Cached at ~/workspace/.cache-winetest (conditional download,
  incremental; extracted 333 test EXEs preserved).
- Runner: system wine-9.0 (Ubuntu 9.0~repack-4build3), Xvfb,
  Lavapipe ICD. Wine 12.0-rc2 local builds could not run it:
  build-wow64/build-x partial, wsock32.dll missing, rc=53.
  Daily-master tests vs Wine 9.0 mismatch inflates failures;
  score is a floor, not Wine 12 / LiberNT score. WineTest did
  NOT run inside one-root/LiberNT this run.
- Bounded: -w 20 per test unit, 420s cap per dll, all finished.
  Command shape: winetest64.exe -c -w 20 -d tests64
  -o <dll>.report -t rustytree-oneroot <dll>

| dll | units | executed | todo | assertion failures | skipped | crash units | timeout units |
|---|---|---|---|---|---|---|---|
| user32 | 24 | 72139 | 112 | 1179 | 0 | 2 | 11 |
| gdi32 | 14 | 3958651 | 52 | 31 | 4 | 2 | 0 |
| kernel32 | 33 | 4574203 | 151 | 2317 | 9 | 8 | 4 |
| shell32 | 19 | 5321 | 98 | 19 | 2 | 5 | 2 |
| dxgi | 1 | 0 | 0 | 0 | 0 | 1 | 0 |
| d3d11 | 1 | 4 | 0 | 2 | 0 | 0 | 1 |
| TOTAL | 92 | 8610318 | 413 | 3548 | 15 | 18 | 18 |

Pass rate on executed assertions: 99.96%. Still FAIL by gate:
3548 assertion failures, dxgi unit crashed before executing,
d3d11 timed out at 20s after 4 tests. Nonzero units per dll
(winetest "failures" line): user32 20, gdi32 6, kernel32 23,
shell32 12, dxgi 1, d3d11 1.

## One-root acceptance (same session, windowed)
RUSTYTREE_ROOT=~/workspace/.rt-one-root-test
scripts/rustytree-one-root.sh acceptance
sway 1.9 headless 1600x900 + grim installed this session.
- windowed NT_SCREEN=1280x720 NT_WLFULLSCREEN=0 NT_SESSION=1
- ntlayer stamp match 7688b8fa1ad1, rebuild skipped
- NK monitor spliced 1280x800
- LEG Vulkan(avgpu direct, Lavapipe dummy): PASS
- LEG LiberNT(System32 Notepad paints): PASS
- LEG Shell(Progman+Shell_TrayWnd paints): PASS
- LEG StartMenu menu paints: PASS, rect 348x309,
  menu-region 2747 colors, mean 0.376
- ACCEPTANCE: COMPLETE (membrane, not heart-backed)
- Screenshot: docs/proof/one-root-winetest-acceptance-menu.png
  1600x900, windowed frame inside larger desktop.

## Verdict / next
Acceptance PASS, WineTest FAIL => NOT READY, no PC instruction.
Next wires: (1) complete Wine12 build (wsock32) or run extracted
*_test.exe inside one-root/LiberNT so score measures creature,
not system Wine 9; (2) dxgi/d3d11 crash/timeout under avgpu;
(3) user32/kernel32 timeout units (20s cap may be tight).

## Ready-gate attempt 2 (2026-12-20 late, membrane)
Verdict: STILL NOT READY by both-pass gate. Acceptance PASS
again (all 4 legs, menu 348x309, stamp 7688b8fa1ad1).
WineTest leg improved, not zero-failure. No PC instruction.

Fixes landed:
- Wine12 wsock32.dll built (was missing, rc=53); nsi.dll,
  iphlpapi.dll, mountmgr.sys/ndis/nsiproxy also built.
- Root cause dxgi crash/d3d11 timeout under Wine12: build
  configured --without-vulkan --without-opengl --without-x,
  no GPU device ever created (vacuous). build-x
  reconfigured --with-x --with-opengl (GL present, Vulkan
  headers absent), needed targets built, prefix12x booted.
- advapi32 shim: EnumDynamicTimeZoneInformation added
  (registry Time Zones enumeration, ERROR_NO_MORE_ITEMS
  ends loop); kernel32_test then hits next missing export
  ntdll!RtlReleasePath in LiberNT. Whack-a-mole named.
- scripts/winetest-one-root.sh: extracted *_test.exe inside
  one-root/LiberNT, NT_QUIET, NT_AVGPU default 0 (avgpu=1
  crashes dxgi/d3d11 host SEGV rip 0x7b059880).

Scores, Wine 12.0-rc2 build-x + OpenGL/llvmpipe, Xvfb:
- d3d11: 562800 executed, 795 todo, 0 failures, 10 skipped
  PASS (was timeout after 4 tests on Wine9).
- dxgi: 9104 executed, 210 todo, 30 failures, 19 skipped.
  27/30 are mode-switch rect 1280x1024 vs expected 800x600;
  same 30 at Xvfb 800x600. No crash (was crash, 0 executed).
- gdi32 bitmap unit: 1548976 executed, 0 failures.
  brush unit timeout 120s; full unit loop too slow bounded.
- winetest64 harness in Wine12 prefix blocked: mount
  manager service not in prefix created before mountmgr.sys
  built; fresh prefix wineboot hangs >240s. Named blocker.

LiberNT inside one-root, 60s/unit, no unit completed:
kernel32 snap fail (exports above), user32 msg 505-577
failures progressing, gdi32 font crash win32k AV, shell32
shlfileop 104 failures + hang, dxgi/d3d11 no-avgpu
progressing (32/59 failures), avgpu=1 crash both.

Next: complete Wine12 build with mountmgr from first boot
(or register service), run winetest64 subsets; dxgi mode
switch under Xvfb; LiberNT missing exports RtlReleasePath+.

## Ready-gate attempt 3 (2026-12-20 night, membrane)
Verdict: STILL NOT READY. Acceptance PASS fresh (all 4 legs,
menu 348x309, 2747 menu-region colors, NK monitor 1280x800,
screenshot docs/proof/one-root-ready-gate3-menu-region.png).
WineTest leg not zero. No PC instruction.

- Missing-import scan (scripts/winetest-missing-imports.py,
  all 6 extracted *_test.exe vs LiberNT system32 exports):
  exactly ONE static missing export in the whole subset:
  kernel32_test.exe -> ntdll!RtlReleasePath. dxgi/d3d11/
  gdi32/user32 snap clean; shell32 ordinals only.
- ntdll forwarder shim PROVEN WRONG PATH: zero-import shim
  (1991 forwarders to ntdll_real + RtlReleasePath =
  RtlFreeHeap(process heap), Wine loader.c semantics)
  segfaults in ntlayer at ntdll.dll+0xc490 - ntlayer jumps
  into real LiberNT ntdll internals (KiUser*), replacing
  ntdll breaks the loader contract. Restored, sha256
  identical to seed sysroot. Real fix is upstream LiberNT/
  ReactOS ntdll gaining RtlReleasePath export, not a shim.
- winetest64 harness in Wine12 prefix12x (mountmgr.sys now
  present in prefix + service registered) still hangs
  >240s, no report. Extracted *_test.exe direct is the leg.
- dxgi direct Wine12/Xvfb 1280x1024: 9108 executed, 210
  todo, 30 failures, 19 skipped (27 mode-switch rect
  1280x1024 vs 800x600 + refresh rate). Xvfb single-mode
  cannot RandR-switch; virtual desktop 800x600 hangs;
  Xvfb 800x600: 7 failures then death, no score line.
  Needs multi-mode display (Xorg dummy / sway custom mode)
  or Wine win32u mode-switch fix. d3d11 PASS stands
  (562800 executed, 0 failures, attempt 2).
Highest-priority blocker: LiberNT ntdll RtlReleasePath
export upstream (blocks kernel32 leg snap entirely);
dxgi mode-switch display second.

## Ready-gate attempt 4 (2026-12-20 night, membrane)
Verdict: STILL NOT READY. Acceptance PASS fresh all 4 legs
(screenshot docs/proof/one-root-ready-gate4-menu-region.png).
WineTest leg not zero. No PC instruction.

- RtlReleasePath BLOCKER CLOSED by weaving, no shim, no
  upstream wait: Wine semantics RtlReleasePath =
  RtlFreeHeap(process heap, path) (dlls/ntdll/loader.c:4907).
  RtlFreeSid is identical 1-arg heap-free, already exported.
  Unused RtlReleaseMemoryStream export slot sorts exactly
  where RtlReleasePath belongs (ActivationContext < Path <
  PebLock); scripts/libernt-ntdll-rtlreleasepath.py renames
  that slot in the seeded ntdll copy + repoints RVA to
  RtlFreeSid, atomic replace breaks hardlink, seed untouched,
  idempotent, wired into rustytree-one-root.sh seed().
  Missing-import scan now ZERO named missing (shell32
  ordinals only).
- kernel32 leg snaps and completes inside one-root/LiberNT:
  path 202509 executed, 18 failures, 4 skipped (8.3 short
  path + error-3 cases; RtlGetExePath/LdrGetDllPath skipped
  unavailable); version 108 executed, 13 failures;
  file crashes rc=139 no score.
- Other legs bounded 45s: user32 win timeout 19 executed
  5 failures; gdi32 bitmap 1546689 executed 20481 failures
  rc=255 (LiberNT win32k bitmap semantics, vs Wine12 0);
  shell32 shlfileop timeout no score; dxgi rc=5 no score
  (avgpu=0; avgpu=1 crash known attempt 2).
Highest-priority blocker now: gdi32 bitmap semantics in
LiberNT win32k (20481 failures) + user32/shell32 hangs;
dxgi mode-switch display second.
