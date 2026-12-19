# IDD / MSBDD / Weston renderer -> avgpu composite pattern (2026-12-14)

Relevance: RustyTree membrane HWNDs -> Wayland surfaces, genuine
D3D11 -> avgpu_umd -> Vulkan -> GPU. Norns above NanoKernel, NOT
in GPU stack; they do not render/make buffers/answer caps.
Pattern only, no code copied. Container evidence only.

## Sources
- MS Learn, Support for Headless Systems (user-supplied URL,
  fetched 2026-12-14): stub display in in-box Microsoft Basic
  Display Driver (MSBDD) when no display devices found; works
  normal + crash; VGA-not-present via FADT IAPC_BOOT_ARCH flag /
  empty VBE mode list; headless should not present UEFI GOP.
- MS Learn IddSample: UMDF IddCx indirect display; Direct3DDevice
  (render GPU via DXGI), SwapChainProcessor dedicated thread,
  IndirectDeviceContext callbacks; sample does nothing with
  frames but shows correct loop + frame-completion notify.
- Weston: libweston core (surface/view/output/paint_node,
  repaint loop), backend vtable (repaint_begin/flush/cancel,
  start_repaint_loop, prepare_repaint, repaint=pageflip),
  renderer vtable (attach, flush_damage, repaint_output,
  create/destroy_renderbuffer); GL/EGL, Pixman (CPU, wl_shm,
  shadow_image + damage-restricted copy_to_hw_buffer), Vulkan,
  Noop renderers; headless backend noop/pixman/GL + 16ms
  finish_frame timer.

## The three shapes, honestly
1. MSBDD stub = existence proof, not a renderer. Windows boots
   and DWM/LogonUI present with NO real display: a stub output
   satisfies VidPN/mode-set. NK Tiny10 already lives here:
   BasicDisplay.sys, GOP fb 1280x800, LogonUI teal distinct
   90-163 presented, dwm alive. Lesson: never block logon/shell
   on a real scanout target; a stub output with honest modes
   is a valid Windows state. Anti-lesson: MSBDD gives no
   acceleration, no per-window surfaces, 640x480-class headless
   defaults; it is the floor, not the composite path.
2. IDD/IddCx = DWM-composited desktop as a swapchain consumer.
   Driver creates IDDCX_ADAPTER + IDDCX_MONITOR (EDID/modes);
   OS creates IDDCX_SWAPCHAIN and hands it to driver
   (EvtIddCxMonitorAssignSwapChain); driver sets D3D device
   (IddCxSwapChainSetDevice), dedicated thread loops
   AcquireBuffer -> consume GPU surface -> FinishedProcessingFrame
   -> ReleaseAndAcquireBuffer. Cursor is separate
   (hardware-cursor callbacks), hot-plug/mode commit explicit.
   This is PROJECTION: whole desktop pixels cross, DWM did the
   compositing inside Windows. Useful only for: heart/NK desktop
   fallback window, timing-bail apps Norns classify as
   projections, shell pieces that cannot be native strings yet.
   Never the default membrane path (that would be WinPodX/RemoteApp
   with extra steps; Mikal: podman shape only, no daemon).
3. Weston renderer/backend split = the composite pattern avgpu
   should mirror on the Linux side. Backend owns output/head,
   repaint scheduling, pageflip/presentation feedback; renderer
   owns attach/flush_damage/repaint_output into a renderbuffer;
   paint_node = per-(view x output) state; damage is tracked
   per-renderbuffer (multi-buffer correct), shadow buffer when
   hw format differs, copy restricted to accumulated damage.
   Direct scanout is a backend decision when a single surface
   covers the output, else renderer composites.

## Mapping to avgpu today (verified state, avgpu-work/RESULT.md)
- avgpu_umd Present/Present1 (DXGI slot0/slot16) -> Vulkan WSI
  swapchain, CmdBlitImage aspect-scale logical->physical
  (HiDPI quadrant fix 37c823c), frame_journal
  Allocated/Recording/Submitted/Rendered/Presented/Committed,
  Committed = WSI present accepted, NOT photons/scanout.
  VLC direct3d11 real frames on Wayland proven (72-627
  Committed, testsrc histogram exact-ish); displayed/scanout
  beyond grim screencopy NOT claimed; input route open.
- That is per-app direct present = Weston direct-scanout analog,
  bypassing a compositor. Correct for fullscreen/single-surface
  membrane apps; wrong shape for Explorer tray/taskbar/start,
  overlapping genuine windows, OSK, sihost flyouts: those need
  a composite step with damage, z-order, alpha, cursor plane.

## Composite pattern to implement (avgpu-composite, membrane side)
- Output object (Weston backend analog): one per Wayland output/
  KDE surface group; owns mode/scale, repaint timer/vblank
  pacing, presentation-feedback lineage (render fence ->
  present token -> compositor commit -> wp_presentation
  presented/discarded; tearing = explicit immediate mode).
  Stub-output mode (MSBDD analog): if no Wayland output yet,
  present to offscreen renderbuffer with honest modes so
  Explorer/dwm-class code never blocks on scanout existence.
- Surface/paint-node registry (renderer analog): each genuine
  HWND/shared D3DKMT resource = attach() import (Vulkan image,
  no CPU copy), flush_damage(rects) from Present1 dirty rects /
  DXGI_PRESENT_PARAMETERS, z-order + alpha + clip from win32u.
  Duplicate resource_id/handle rejected before allocation
  (CVE-2026-6502 guard already in avgpu; keep it in registry).
- repaint_output(damage, renderbuffer): composite only damaged
  region, shadow image when swapchain format/scale differs
  (HiDPI blit becomes one paint-node transform, not whole-frame
  letterbox hack), per-renderbuffer damage accumulation for
  double/triple buffering, cursor as separate plane/node
  (IDD hardware-cursor analog; never bake cursor into desktop
  pixels, grim -c invisibility was this bug class).
- Direct-scanout fast path: single opaque fullscreen paint node
  covering output, format/scale match -> present its image
  directly (current VLC path), journal state stays Committed
  only on WSI accept, Presented only on presentation feedback.
- IDD-projection fallback node: NK/heart desktop swapchain
  consumed IDD-style (acquire -> import as paint node ->
  finished-frame notify) ONLY for projection-classified
  windows/desktop; same registry, so projection and native
  strings composite in one Linux shell, origin-labelled.
  Frame-completion notify must be exactly-once and bounded;
  a stalled projection node must not stall native repaint
  (Weston repaint_cancel analog + per-node timeout -> drop
  node, keep shell alive; IDD session-0 isolation lesson).

## What NOT to do
- No IDD driver inside membrane as default path; no whole-desktop
  pixel crossing for apps that can be native strings.
- No fake Committed/Presented: journal lineage fence->token->
  commit->feedback, else state stays Submitted/Rendered.
- Norns classify projection-vs-native and learn damage/present
  patterns; they never composite, allocate buffers, or answer
  D3DKMT caps. GPU path stays D3D->avgpu/DXVK->Vulkan->GPU.
- No MSBDD mode lies: stub output advertises only modes the
  renderbuffer actually backs; scale/DPI from real output.

## Next exact steps
1. avgpu paint-node registry + damage rects from Present1
   params (log first, verify against VLC/Explorer tray rects).
2. repaint_output composite into existing WSI swapchain image
   (2 nodes: VLC video + Wine tray/Explorer tray placeholder),
   pixel proof distinct/nonblack + grim, input click on top node.
3. Presentation-feedback lineage in frame_journal
   (wp_presentation via winewayland; if unavailable, state
   honestly stops at Committed).
4. Stub-output offscreen mode for headless container runs
   (replace sway dependency for present proof; keep sway grim
   as external check).
5. IDD-style projection node only after NK Explorer boots;
   until then projection node is design, not code.
