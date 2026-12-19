//! The dxgkrnl.elf bouncer, wired into orakernel (the GPU adapter backend).
//!
//! The `.elf` is the hands of the adapter: it catches D3DKMT calls from
//! the SUD dispatcher (via own_wddm's adapter surface) and routes them to
//! the right Linux handler — Vulkan when `libvulkan.so.1` loads and a
//! device exists, the software backend otherwise. The present sink is
//! Wayland, so a real present lands on a real surface.
//!
//! How it fits:
//! - `own_wddm` is the adapter driver: it owns `\Device\DxgKrnl`, the
//!   PnP FDO, and the D3DKMT IOCTL surface the UMD talks to. It does
//!   not do GPU work itself — its miniport callbacks are stubs that
//!   record state.
//! - This module is the graphics backend behind that surface. When it
//!   is initialized, own_wddm's RENDER and PRESENT forward here: the
//!   elf hands the packet to the backend (Vulkan or software), drives
//!   the fence loop (interrupt -> DPC -> signal, via `pump()`), and
//!   routes the frame to the Wayland sink.
//! - When it is not initialized, own_wddm behaves exactly as before
//!   (miniport state only, direct `fill_surface` paint). Nothing in
//!   the existing adapter path changes unless the elf is booted.
//!
//! Boot: `elf_adapter_boot()` runs the full PnP registration path
//! (driver init -> PDO -> AddDevice through the DriverExtension entry
//! point -> START_DEVICE as an IRP through the IRP core) and then
//! builds the elf's adapter/device/context/surface stack. nanokrnl
//! calls it behind the `NANOKRNL_GPU_ADAPTER` env gate (off by
//! default); `elf-adapter-test` calls it directly and drives the whole
//! path through the SUD dispatcher.
//!
//! Kinoite: everything here is userspace. No system files, no kernel
//! changes, no CachyOS-only pieces (no BORE scheduler, no CachyOS
//! kernel patches). Vulkan is reached via dlopen, so the absence of a
//! Vulkan ICD is an honest software-backend fallback, not a crash.
//! The `.elf` reports the real adapter (GTX 1060 3GB, PCI 0x10DE/0x1C03)
//! regardless of which backend is active.

use std::sync::{Arc, Mutex};

use dxgkrnl_elf::{
    BackendKind, Elf, PciId, PresentedFrame, PresentSink, SoftwareBackend, VulkanBackend,
};

use crate::own_wddm::{
    own_create_pdo, own_driver_init, own_pnp_add_device, own_pnp_start_device,
    ADAPTER_LUID,
};

/// NTSTATUS values (orakernel's, from the dxgkrnl module's constants).
const STATUS_SUCCESS: u64 = 0;
const STATUS_INVALID_PARAMETER: u64 = 0xC000_000D;
const STATUS_NOT_IMPLEMENTED: u64 = 0xC000_0002;

/// The present surface the elf stack presents from: 1x1, filled with
/// the presented color on every present. The own-WDDM D3DKMT surface
/// carries a solid color, not a framebuffer — the elf's surface is the
/// same shape.
const PRESENT_SURFACE_W: u32 = 1;
const PRESENT_SURFACE_H: u32 = 1;

/// The Wayland present sink: records every frame (the proof — the exact
/// BGRA bytes that landed) and paints the live surface for the HWND.
///
/// Paint is best-effort: headless (no Wayland display) returns Err from
/// the wayland helpers, which is ignored — the recorded frame is the
/// proof, the paint is the display. A failed paint never fails the
/// present.
pub struct WaylandSink {
    frames: Arc<Mutex<Vec<PresentedFrame>>>,
}

impl WaylandSink {
    pub fn new() -> (Self, Arc<Mutex<Vec<PresentedFrame>>>) {
        let shared = Arc::new(Mutex::new(Vec::new()));
        (Self { frames: Arc::clone(&shared) }, shared)
    }
}

impl PresentSink for WaylandSink {
    fn present(&mut self, hwnd: u64, pixels: &[u8], width: u32, height: u32) -> Result<(), String> {
        self.frames.lock().unwrap().push(PresentedFrame {
            hwnd,
            pixels: pixels.to_vec(),
            width,
            height,
        });
        if hwnd == 0 {
            return Ok(());
        }
        if width == 1 && height == 1 && pixels.len() >= 4 {
            // Solid color: BGRA -> RGB for fill_surface.
            let _ = crate::wayland::fill_surface(hwnd, (pixels[2], pixels[1], pixels[0]));
        } else if !pixels.is_empty() {
            // Multi-pixel frame: present_bitmap wants RGBA32, the elf
            // hands us BGRA — swap R and B per pixel.
            let mut rgba = pixels.to_vec();
            for px in rgba.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
            let _ = crate::wayland::present_bitmap(
                hwnd,
                &rgba,
                width as i32,
                height as i32,
            );
        }
        Ok(())
    }
}

/// The live elf stack: the elf plus the handles the bridge routes
/// through, the recorded frames, and the Vulkan failure reason (when
/// the backend fell back to software).
struct ElfStack {
    elf: Elf,
    frames: Arc<Mutex<Vec<PresentedFrame>>>,
    /// Adapter handle (retained: the DDI table routes by it, and a
    /// future RemoveDevice path will need it).
    #[allow(dead_code)]
    adapter: u64,
    device: u64,
    context: u64,
    surface: u64,
    backend_kind: BackendKind,
    vulkan_error: Option<String>,
}

static ELF_STACK: Mutex<Option<ElfStack>> = Mutex::new(None);

/// True once the elf stack is initialized (boot ran).
pub fn elf_ready() -> bool {
    ELF_STACK.lock().unwrap().is_some()
}

/// Which backend the elf is running on (None when not initialized).
pub fn elf_backend_kind() -> Option<BackendKind> {
    ELF_STACK
        .lock()
        .unwrap()
        .as_ref()
        .map(|s| s.backend_kind)
}

/// Why the Vulkan backend was not used (None when Vulkan is active,
/// or when the elf is not initialized).
pub fn elf_vulkan_error() -> Option<String> {
    ELF_STACK
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|s| s.vulkan_error.clone())
}

/// Every frame the elf's sink recorded, in order (the proof of what
/// landed). Empty when not initialized or nothing presented yet.
pub fn elf_presented_frames() -> Vec<PresentedFrame> {
    match ELF_STACK.lock().unwrap().as_ref() {
        Some(s) => s.frames.lock().unwrap().clone(),
        None => Vec::new(),
    }
}

/// The last signaled fence value in the elf's fence loop (0 when not
/// initialized or nothing completed yet).
pub fn elf_fence_value() -> u64 {
    match ELF_STACK.lock().unwrap().as_ref() {
        Some(s) => s.elf.query_current_fence(),
        None => 0,
    }
}

/// Packets still pending in the elf's fence loop (0 when not
/// initialized or fully drained).
pub fn elf_pending_count() -> usize {
    match ELF_STACK.lock().unwrap().as_ref() {
        Some(s) => s.elf.pending_count(),
        None => 0,
    }
}

/// Build the elf stack: try Vulkan first (dlopen), fall back to the
/// software backend with the honest reason recorded. Then create the
/// adapter (GTX 1060, our LUID), start it, and build one
/// device/context plus a 1x1 present surface. Idempotent — a second
/// call returns the existing backend kind.
pub fn elf_adapter_init() -> Result<BackendKind, u64> {
    {
        let g = ELF_STACK.lock().unwrap();
        if let Some(s) = g.as_ref() {
            return Ok(s.backend_kind);
        }
    }
    let (sink, frames) = WaylandSink::new();
    let (backend, vulkan_error): (Box<dyn dxgkrnl_elf::GraphicsBackend>, Option<String>) =
        match VulkanBackend::try_new() {
            Ok(vk) => (Box::new(vk), None),
            Err(e) => {
                let reason = e.reason();
                eprintln!("[elf-adapter] Vulkan unavailable ({}); software backend", reason);
                (Box::new(SoftwareBackend::new()), Some(reason))
            }
        };
    let mut elf = Elf::new(backend, Box::new(sink));
    let (st, adapter) = elf.add_device(PciId::gtx_1060(), "RustyTreeDxg", ADAPTER_LUID);
    if st != dxgkrnl_elf::STATUS_SUCCESS {
        return Err(st as u64);
    }
    let st = elf.start_device(adapter);
    if st != dxgkrnl_elf::STATUS_SUCCESS {
        return Err(st as u64);
    }
    let (st, device) = elf.create_device(adapter);
    if st != dxgkrnl_elf::STATUS_SUCCESS {
        return Err(st as u64);
    }
    let (st, context) = elf.create_context(device);
    if st != dxgkrnl_elf::STATUS_SUCCESS {
        return Err(st as u64);
    }
    let (st, surface) = elf.create_allocation(device, 4);
    if st != dxgkrnl_elf::STATUS_SUCCESS {
        return Err(st as u64);
    }
    if let Some(a) = elf.allocation_mut(surface) {
        a.as_surface(PRESENT_SURFACE_W, PRESENT_SURFACE_H);
    }
    let backend_kind = elf.backend_kind();
    eprintln!(
        "[elf-adapter] elf stack ready: backend {:?}, adapter {:#x}, device {:#x}, context {:#x}",
        backend_kind, adapter, device, context
    );
    ELF_STACK.lock().unwrap().replace(ElfStack {
        elf,
        frames,
        adapter,
        device,
        context,
        surface,
        backend_kind,
        vulkan_error,
    });
    Ok(backend_kind)
}

/// Boot the GPU adapter end to end: the full PnP registration path
/// for the own-WDDM adapter (driver init -> PDO -> AddDevice through
/// the DriverExtension entry point -> START_DEVICE as an IRP through
/// the IRP core), then the elf stack. Idempotent. Returns the active
/// backend kind, or the failing NTSTATUS.
pub fn elf_adapter_boot() -> Result<BackendKind, u64> {
    if elf_ready() {
        return Ok(elf_backend_kind().unwrap());
    }
    let (drv, _dev) = own_driver_init()?;
    let (pdo, _pdo_obj) = own_create_pdo()?;
    let st = own_pnp_add_device(drv, pdo);
    if st != STATUS_SUCCESS {
        return Err(st);
    }
    let st = own_pnp_start_device();
    if st != STATUS_SUCCESS {
        return Err(st);
    }
    elf_adapter_init()
}

/// Route a RENDER through the elf: enqueue the render packet on the
/// elf's context and submit the command with the caller's fence value,
/// then pump the fence loop (interrupt -> DPC -> signal) so the fence
/// advances deterministically. Returns STATUS_NOT_IMPLEMENTED when
/// the elf is not initialized (the caller keeps its own behavior).
/// `dma_size` is the D3DKMT RENDER CommandLength.
pub fn elf_render(dma_size: u32, fence_value: u64) -> u64 {
    let mut g = ELF_STACK.lock().unwrap();
    let s = match g.as_mut() {
        Some(s) => s,
        None => return STATUS_NOT_IMPLEMENTED,
    };
    let rc = s.elf.render(s.context, dma_size);
    if rc != dxgkrnl_elf::STATUS_SUCCESS {
        return rc as u64;
    }
    let rc = s.elf.submit_command(s.context, fence_value);
    if rc == dxgkrnl_elf::STATUS_SUCCESS {
        s.elf.pump();
    }
    rc as u64
}

/// Route a PRESENT through the elf: fill the 1x1 present surface with
/// `color_argb` (0xAARRGGBB, as the D3DKMT PRESENT buffer carries it),
/// present it for `hwnd` through the backend and the Wayland sink,
/// then pump the fence loop. Returns STATUS_NOT_IMPLEMENTED when the
/// elf is not initialized (the caller keeps its own behavior), or
/// STATUS_INVALID_PARAMETER when the elf stack is somehow missing its
/// surface.
pub fn elf_present(color_argb: u32, hwnd: u64) -> u64 {
    let mut g = ELF_STACK.lock().unwrap();
    let s = match g.as_mut() {
        Some(s) => s,
        None => return STATUS_NOT_IMPLEMENTED,
    };
    let (b, gg, r, a) = (
        (color_argb & 0xFF) as u8,
        ((color_argb >> 8) & 0xFF) as u8,
        ((color_argb >> 16) & 0xFF) as u8,
        ((color_argb >> 24) & 0xFF) as u8,
    );
    let a = if a == 0 { 0xFF } else { a };
    match s.elf.allocation_mut(s.surface) {
        Some(alloc) => alloc.fill_bgra(b, gg, r, a),
        None => return STATUS_INVALID_PARAMETER,
    }
    let rc = s.elf.present(s.device, s.context, s.surface, hwnd);
    if rc == dxgkrnl_elf::STATUS_SUCCESS {
        s.elf.pump();
    }
    rc as u64
}
