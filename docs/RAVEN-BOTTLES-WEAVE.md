# Raven + Bottles weave (2026-12-20, membrane, NOT READY)

Side-by-side, no restart. Bitmap threshold: 98% pass is FINE
(Mikal 2026-12-20); current gdi32 bitmap 98.676% passes.

## Raven (mirkobrombin/raven @8eedc2c, GPL-3.0-or-later runtime,
## MIT guest adapters)
Overlap vs one-root/NekoNT/LiberNT: supervised guest process,
runtime answers NT/user32/shell calls, own guest DLLs
(raven-user32, raven-shell), Wayland/Vulkan DXVK/vkd3d-proton,
prefix with own C:/registry. Same creature shape, different
answerer: Raven reimplements, RustyTree runs LiberNT win32k.
- user32 hang: Raven message/window code is its own user32;
  copying it would replace LiberNT win32k — restart, rejected.
- shell32 shlfileop hang: Raven `shell_api.cpp` implements
  SHFileOperation double-NUL lists host-side. Pattern noted
  (host-side file-op answer), not proven against our hang
  cause; no code copied.
- dxgi modes: Raven `display_mode` is single-mode too
  ("mode numbers above 0 end the enumeration") — does NOT
  close dxgi mode-switch. Honest no.

## Bottles (bottlesdevs/Bottles @fa1f6e0, GPL-3.0)
Overlap: prefix/launcher shape only — bottle manifest,
environments, components, snapshots, library. No kernel,
win32k, user32/shell32/dxgi answers.
- Woven: `bottle.yml` generated in one-root root naming
  runner/components/env (pattern only, no code copied).

## Verdict
Proven overlap woven: Bottles manifest shape. Raven = pattern
donor already registered, updated heads/licenses; its pieces
do not close user32/shell32/dxgi blockers without replacing
LiberNT (restart). Blockers stand: user32/shell32 hangs,
dxgi multi-mode display.

## Proof this run
- `rustytree-one-root.sh setup` RC=0, bottle.yml generated in
  root, RtlReleasePath weave intact, stamp match.
- Acceptance/WineTest rerun BLOCKED this container session:
  no sway/Wayland, no x86_64-w64-mingw32-gcc/objdump. Prior
  acceptance PASS (gate4) stands, not re-proven here.
