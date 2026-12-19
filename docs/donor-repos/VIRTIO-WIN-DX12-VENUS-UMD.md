# MiRinChan/virtio-win-dx12 (virgl-win) donor check (2026-12-15)

Relevance: RustyTree membrane GPU is local genuine D3D -> avgpu UMD
-> DXVK/vkd3d -> Vulkan -> Wayland, no VM exit in hot path; Norns
do not render. NK heart/Tiny10 guest currently BasicDisplay only.
Pattern only, no code copied/run. Not current gate (profile load).

## Source verified 2026-12-15
- github.com/MiRinChan/virtio-win-dx12 @ c2afac4420a0, fork,
  113 commits, 0 stars/forks/releases, created 2026-11-02.
- Root listing has NO LICENSE file: repo-own glue license unknown,
  all-rights-reserved by default. Pattern only until verified.
  Components keep own licenses: yttrium KMD BSD-3-Clause + MPL-2.0
  where marked, DXVK zlib, vkd3d-proton LGPL, Mesa/Venus MIT.
- Claim: HW D3D9/10/11/12 + Vulkan + OpenGL for Windows QEMU guests,
  rendering on host GPU through Venus.

## Mechanism (README)
1. UMD DDI seam: vgd3d11.dll implements D3D10/11 user-mode driver
   interface on top of DXVK; vgd3d12.dll implements D3D12 DDI on
   top of vkd3d-proton; D3D9 via Windows D3D9On12 over vgd3d12.
   Genuine d3d11/dxgi runtime stays above, translation below.
2. Transport: Mesa Venus guest Vulkan encodes command stream to
   virtio-gpu; virglrenderer host decodes/replays on host Vulkan.
   Vulkan apps via loader, OpenGL via zink.
3. KMD: yttrium viogpu3d.sys WDDM miniport for virtio-gpu: Venus
   contexts, command submission, blob resources, fences, scanout,
   vsync, cursor. Test-signed, Secure Boot off in guest.
4. Tested: QEMU 11.1.1 + virglrenderer 1.3.0 Venus on RADV
   (AMD Strix Halo), guest Win11 x64 25H2. Not Tiny10/Win10,
   not NVIDIA host, not TCG.
5. Status claimed: GravityMark D3D12/GL/Vulkan work, D3D11 lacks a
   rasterization feature in DXVK, Edge WebGL should work, UI
   flawless most of time except SPICE. 3DMark Steel Nomad Light
   D3D12 6500 vs bare-metal 9000-10000 (~65-72%).
6. Display tax: SPICE holds guest GPU commands per frame without
   yttrium QEMU patch; GTK integer-scale only (soft at fractional);
   SDL smooth/pixel-exact, cursor double-scaled.

## RustyTree mapping
- PRIMARY value = UMD DDI pattern for avgpu, membrane-side.
  avgpu_umd wants same seam: genuine dxgi/d3d11 above, DDI below,
  delegate to DXVK/vkd3d-proton instead of hand-rolling D3D.
  Swap their Venus Vulkan backend for local Vulkan/Wayland and
  the shape is exactly membrane canonical. No virtio, no VM exit.
- SECONDARY value = heart-guest GPU without VT-d. Mikal 3770K has
  no VT-d/passthrough; virtio-gpu+Venus is paravirt GPU for the
  genuine Tiny10 heart VM on his PC (KVM) later, and a WDDM
  reference (blob/fence/scanout/vsync/cursor) if NK ever loads a
  real display KMD instead of BasicDisplay. Guest-only driver,
  test-signed: never on his PC host, container has no KVM so
  TCG Venus proof here is pointless.
- NOT a donor for: SPCall/arm-exit, profile/userinit gate,
  membrane present/composite (guest scanout = projection shape,
  IDD card already covers), Norn anything.
- Vs ostrich/neptune-win11 already in INVENTORY: same Venus idea,
  this one cleaner split (UMD DDI + WDDM KMD + installer, standard
  Venus not Neptune wire, D3D12 headline), no Podman packaging.
- Risks before any use: verify glue license per file, Win10/Tiny10
  guest compat unproven, NVIDIA GTX 1060 host Vulkan replay via
  virglrenderer Venus unproven (tested RADV only), QEMU/virgl
  versions newer than container QEMU 8.2.2.

Grade: A- topology (UMD DDI seam), F mechanism for membrane as-is
(virtio/Venus transport is the part we delete). Pull pattern,
rest ours.
