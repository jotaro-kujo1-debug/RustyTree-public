# Winlator / GameNative donor gate 2026-12-20

Verdict: donor note only. No patch import. Gate: only if it closes gap
between NekoNT one-root and merge/main root, proven by acceptance.
It does not.

## Why not
- PC is x86_64 native. No FEX/Box64 needed main root; phone ARM
  translation separate later.
- Winlator stack = Wine/Proton + Box64/FEX + DXVK/VKD3D + Turnip on
  Android userspace. Useful pieces are Android-shaped: bionic libc
  builds, in-app X server, ARM64EC, AdrenoTools driver loading.
  None answers NekoNT gap: shared win32k session/desktop, real
  Explorer/icons/taskbar, one prefix/session/profile/registry.
- DXVK/VKD3D already covered by avgpu/Vulkan leg + Wine12 d3d11
  WineTest PASS. Importing Winlator DXVK builds (ARM64EC/bionic)
  adds no PC proof.
- Turnip is Adreno phone driver. Gen8 = Adreno 8xx only; Mikal phone
  Adreno 619 is 6xx (Turnip v27 / DXVK-Sarek 1.11 shape, GameNative
  defaults). PC GTX 1060 uses Mesa/NVIDIA Vulkan, not Turnip.
- Launcher-desktop shape (container list, per-game config, component
  .wcp packages) is UI pattern worth copying later for OmaDeck want,
  not code splice now. No side-lane sprawl.

## Keep for later
- Phone profile: Adreno 619, 960x540, DXVK-Sarek, Turnip v27 6xx,
  TU_DEBUG sysmem only Turnip 25.2/25.3, gamescope renderer shape.
- Component packaging idea: versioned .wcp-style bundles for
  Wine/DXVK/driver swaps inside one root, hash-stamped like stamps.
- Proton gaming patches: evaluate individually against Wine12 fork
  only when a named game/app gap appears, acceptance before/after.

Licenses: Winlator/GameNative GPL-3.0, DXVK zlib, VKD3D-Proton LGPL,
Mesa Turnip MIT. Credited, nothing copied.
