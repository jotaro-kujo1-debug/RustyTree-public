# userspace-ntos main-root splice

Label: membrane, boot attempted 2026-12-20 TCG timeout before Explorer seal (docs/USERSPACE-NTOS-BOOT.md). NOT READY. No PC instruction.

## Order
If userspace-ntos desktop works and plug-in feasible, make it main root,
plug Wine in to run better. Glue only. One prefix/root/session/profile/
registry. Windowed default, fullscreen explicit only, no trap.

## Why
Real LiberNT Explorer/icons/taskbar/Start beats shell-host stand-in.
NT personality in Rust userspace services on seL4; LiberNT userspace
genuine to itself. Wine arm supplies large DLL/app surface where better,
answers routed through userspace-ntos/LiberNT win32k/session where that
answer is truer. No Wine-open shortcut, no separate worlds.

## Splice shape
- Root: one WinRoot — C:\Windows, profile Mikal Walton, registry hives,
  session/window-station/desktop, object/handle namespace shared.
- Main arm: userspace-ntos executive + LiberNT Winlogon/Userinit/Explorer.
- Wine arm: same root/profile/registry, DLL/app answers only; wineserver
  final deny where already wired; no Wine prefix island.
- LiberNT/NekoNT arm: existing one-root acceptance legs stay regression gate.
- GPU: avgpu/Vulkan direct leg same run; GTX identity PC-only later.
- NK arm: token/session/registry authority seam, fail closed.

## Acceptance gate (all same run, windowed)
1. Vulkan avgpu direct PASS
2. LiberNT app PASS
3. Shell Explorer/taskbar PASS, icons click/dblclick/right-click proper
4. Start menu paints + launches PASS
5. Reboot persistence same disk PASS
6. Screenshot pixel proof, membrane/heart label plain

Any leg missing = NOT READY, named blocker, no test instruction.

## Current state 2026-12-20
- Donor registered, licenses credited Apache-2.0 OR MIT; LiberNT GPL-3.0.
- Local clone exists in container cache, incremental, not re-downloaded.
- Desktop test BLOCKED: clone content failed execution-risk check;
  running/building it needs Mikal explicit go-ahead in plain words.
- Upstream evidence: Explorer sealed, interaction 3/19 pointer settle
  failure 2026-12-17; hardening remains. Not our proof.

## Next wire after approval
Bounded headless desktop run, screenshot, Start interaction, reboot
persistence, then Wine-arm routing into same root, acceptance rerun.
