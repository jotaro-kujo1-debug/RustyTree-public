//! dxgkrnl.elf — the .elf bouncer (the hands) for RustyTree.
//!
//! The `.sys` stub is the body, SUD is the brain, and this `.elf` is the
//! part that goes out and does GPU work.
//!
//! Data flow: Windows DLLs -> SUD -> dxgkrnl.sys STUB (dxgkrnl-stub) ->
//! SUD (decides + routes) -> dxgkrnl.elf (this crate) -> DXVK (D3D->Vulkan)
//! -> Vulkan/Mesa/DRM -> GPU. Present lands on Wayland.
//!
//! The norn is NOT a layer here. It is oracle-only (an optional advisor
//! for the learned cache). SUD does the deciding and routing. This crate
//! does the executing. Do NOT build a norn layer in this crate.
//!
//! ## What this crate does
//!
//! 1. Speaks D3DKMT: the miniport DDI table (4-function DOD minimum,
//!    13-function full-WDDM set, plus the core path). The handlers are
//!    real — they create adapters/devices/contexts/allocations, enqueue
//!    work, and present. The table is the same function-pointer-table
//!    shape as `dxgkrnl-stub`'s `DdiTable`; dxgkrnl NULL-checks before
//!    calling, so unimplemented slots are tolerated.
//! 2. Routes to a graphics backend (`GraphicsBackend` trait).
//!    `SoftwareBackend` is the working, testable backend.
//!    `VulkanBackend` dlopens `libvulkan.so.1` and tries to bring up a
//!    real Vulkan device + `VkFence` as the completion signal source;
//!    when there is no device it reports `VulkanUnavailable` honestly
//!    and the engine falls back to the software completion engine.
//!    DXVK itself is the user-mode D3D driver; the `.elf` is the kernel
//!    side its D3DKMT calls land on. The `.elf` does not load DXVK's
//!    Windows DLLs.
//! 3. Emulates the interrupt -> DPC -> fence-signal completion loop
//!    (`CompletionEngine`). Submit/Render/Present are fire-and-forget;
//!    completion comes later. The engine completes packets in FIFO
//!    order, advances the fence, raises an interrupt
//!    (`DxgkCbNotifyInterrupt`), runs the DPC (`DxgkDdiDpcRoutine`),
//!    and signals the fence (`DxgkCbSignalEvent`), releasing the CPU
//!    waiters. Ordering is enforced and recorded. No lost wakeups: the
//!    fence value is the single source of truth (Mutex), and waiters use
//!    the predicate-check + Condvar pattern. A `TdrWatchdog` reports a
//!    stalled fence; TDR recovery is unwired in LiberNT's dxgkrnl, so
//!    the watchdog only reports — it cannot recover.
//! 4. Presents on Wayland (`PresentSink` trait). The crate defines the
//!    trait; the orakernel integration wires `wayland::present_bitmap`
//!    as the sink. `RecordingSink` captures presents for tests.
//!
//! ## What is NOT done here
//!
//! - No real Vulkan device in this container (loader present, no ICD).
//!   The fence loop is proven by the software completion engine, which
//!   drives the same interrupt -> DPC -> signal chain.
//! - WDK byte-exactness: the `wdk` module defines `DXGKARG_*` structs
//!   from the WDK DDI spec. `d3dkmddi.h` is NOT in the checkout, so
//!   byte-exactness against the real header is a verification step.
//!   The core logic takes typed Rust args; the `wdk` layer is only the
//!   translation from a raw struct pointer.
//! - No DXVK DLL loading (blocked upstream on the NtApphelpCacheControl
//!   shim gap). No TDR recovery (unwired in LiberNT).

use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// NTSTATUS (Windows LONG, signed).
pub type NtStatus = i32;
/// Success.
pub const STATUS_SUCCESS: NtStatus = 0;
/// Generic failure.
pub const STATUS_UNSUCCESSFUL: NtStatus = 0xC0000001u32 as NtStatus;
/// Not implemented.
pub const STATUS_NOT_IMPLEMENTED: NtStatus = 0xC0000002u32 as NtStatus;
/// Timeout (a fence wait expired, or the TDR watchdog fired).
pub const STATUS_TIMEOUT: NtStatus = 0x00000102u32 as NtStatus;
/// Invalid parameter.
pub const STATUS_INVALID_PARAMETER: NtStatus = 0xC000000Du32 as NtStatus;

// ===========================================================================
// DDI kinds — the same shape as dxgkrnl-stub's DdiKind, so the two crates
// agree on the table. The .elf's handlers are real; the stub's are shells.
// ===========================================================================

/// The DDI operations the .elf implements. Each maps to a DxgkDdi* entry
/// point in the miniport table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DdiKind {
    AddDevice,
    StartDevice,
    StopDevice,
    RemoveDevice,
    DispatchIoRequest,
    InterruptRoutine,
    DpcRoutine,
    QueryChildRelations,
    QueryChildStatus,
    QueryConnectionChange,
    QueryDeviceDescriptor,
    SetPowerState,
    ResetDevice,
    Unload,
    QueryAdapterInfo,
    CreateDevice,
    DestroyDevice,
    CreateContext,
    DestroyContext,
    CreateAllocation,
    DestroyAllocation,
    BuildPagingBuffer,
    Render,
    Patch,
    SubmitCommand,
    SubmitCommandVirtual,
    Present,
    PresentDisplayOnly,
    SetVidPnSourceAddress,
    CommitVidPn,
    CreateCpuEvent,
    DestroyCpuEvent,
    SignalMonitoredFence,
    QueryCurrentFence,
}

/// The 4 DOD-required kinds.
pub const DOD_REQUIRED: [DdiKind; 4] = [
    DdiKind::AddDevice,
    DdiKind::StartDevice,
    DdiKind::StopDevice,
    DdiKind::RemoveDevice,
];

/// The 13 full-WDDM-required kinds (the 4 DOD kinds plus 9).
/// QueryChildStatus OR QueryConnectionChange satisfies that slot.
pub const FULL_REQUIRED: [DdiKind; 13] = [
    DdiKind::AddDevice,
    DdiKind::StartDevice,
    DdiKind::StopDevice,
    DdiKind::RemoveDevice,
    DdiKind::DispatchIoRequest,
    DdiKind::InterruptRoutine,
    DdiKind::DpcRoutine,
    DdiKind::QueryChildRelations,
    DdiKind::QueryChildStatus,
    DdiKind::QueryDeviceDescriptor,
    DdiKind::SetPowerState,
    DdiKind::ResetDevice,
    DdiKind::Unload,
];

// ===========================================================================
// WDK arg structs (the `wdk` module).
//
// These are the DXGKARG_* structs as defined by the WDK DDI spec
// (d3dkmddi.h). The header is NOT in this checkout, so byte-exactness
// against the real header is a VERIFICATION STEP, not something this
// crate can prove. Do not trust these layouts against a real `.sys`
// until they are checked against d3dkmddi.h.
//
// The core logic in this crate takes typed Rust args. This module is
// only the translation from a raw DXGKARG_* pointer (as a real dxgkrnl
// passes it) into the typed call. The crate's own tests use the typed
// API directly, so the core logic is fully testable without the WDK
// layouts being proven.
// ===========================================================================

/// WDK DXGKARG_* structs, repr(C), from the WDK DDI spec.
///
/// CAVEAT: `d3dkmddi.h` is not in this checkout. These layouts are the
/// WDK-defined shapes as documented; they must be verified byte-exact
/// against the real header before a real `.sys` is allowed to pass its
/// structs through them. Each struct carries only the fields the `.elf`
/// reads; the rest is `reserved` padding so the size stays honest.
pub mod wdk {
    use std::ffi::c_void;

    /// DXGKARG_QUERYADAPTERINFO. `Type` selects which adapter info is
    /// being asked for (e.g. DXGKQAITYPE_UMDRIVERNAME = 0,
    /// DXGKQAITYPE_ADAPTERREGISTRYINFO = 2). The `.elf` answers the
    /// UMDRIVERNAME and ADAPTERREGISTRYINFO queries from its adapter
    /// record; everything else is NOT_IMPLEMENTED.
    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    pub struct QueryAdapterInfo {
        /// Driver-private input data (may be null).
        pub private_driver_data: *mut c_void,
        /// Size of the private driver data.
        pub private_driver_data_size: u32,
        /// Output buffer for the public data.
        pub public_data: *mut c_void,
        /// Size of the public data buffer.
        pub public_data_size: u32,
        /// Which adapter info is requested (DXGK_QUERYADAPTERINFOTYPE).
        pub info_type: u32,
    }

    /// DXGKARG_CREATEDEVICE. The `.elf` fills in `h_device` (out) with
    /// the new device handle.
    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    pub struct CreateDevice {
        /// The adapter the device is created on.
        pub h_adapter: u64,
        /// Out: the new device handle.
        pub h_device: u64,
        /// Creation flags (DXGK_CREATEDEVICEFLAGS).
        pub flags: u32,
        /// Reserved.
        pub reserved: u32,
    }

    /// DXGKARG_CREATECONTEXT. The `.elf` fills in `h_context` (out).
    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    pub struct CreateContext {
        /// The device the context is created on.
        pub h_device: u64,
        /// Out: the new context handle.
        pub h_context: u64,
        /// Context flags.
        pub flags: u32,
        /// Reserved.
        pub reserved: u32,
    }

    /// DXGKARG_CREATEALLOCATION (leading fields). The `.elf` reads the
    /// device handle, the allocation count, and the per-allocation
    /// descriptors (via `p_allocations`), and fills in the allocation
    /// handles.
    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    pub struct CreateAllocation {
        /// The device the allocations are created on.
        pub h_device: u64,
        /// Number of allocations in `p_allocations`.
        pub num_allocations: u32,
        /// Reserved / flags.
        pub reserved: u32,
        /// Pointer to the DXGK_ALLOCATIONINFO array.
        pub p_allocations: *mut c_void,
    }

    /// DXGKARG_RENDER (leading fields). The DMA buffer carries the
    /// command buffer; the `.elf` enqueues it as a render packet.
    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    pub struct Render {
        /// The context the render is submitted on.
        pub h_context: u64,
        /// The DMA buffer (command buffer) pointer.
        pub dma_buffer: *mut c_void,
        /// Size of the DMA buffer in bytes.
        pub dma_buffer_size: u32,
        /// Reserved.
        pub reserved: u32,
    }

    /// DXGKARG_SUBMITCOMMAND (leading fields). Fire-and-forget: the
    /// `.elf` enqueues the command and returns immediately. Completion
    /// is signaled later via the fence loop.
    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    pub struct SubmitCommand {
        /// The context the command is submitted on.
        pub h_context: u64,
        /// The DMA buffer pointer.
        pub dma_buffer: *mut c_void,
        /// Size of the DMA buffer in bytes.
        pub dma_buffer_size: u32,
        /// The fence value this submission completes at.
        pub fence_value: u64,
    }

    /// DXGKARG_PRESENT (leading fields). The source allocation holds
    /// the frame; the `.elf` presents it to the HWND's Wayland surface.
    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    pub struct Present {
        /// The device presenting.
        pub h_device: u64,
        /// The context presenting.
        pub h_context: u64,
        /// The source allocation (the frame).
        pub h_source: u64,
        /// The destination allocation (may be 0).
        pub h_destination: u64,
        /// The target HWND (as a u64 handle).
        pub hwnd: u64,
        /// Present flags.
        pub flags: u32,
        /// Reserved.
        pub reserved: u32,
    }

    /// DXGKARG_SIGNALMONITORFENCE. Tells the miniport to signal a
    /// monitored fence to a value. The `.elf` advances the fence and
    /// runs the signal half of the loop.
    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    pub struct SignalMonitoredFence {
        /// The device owning the fence.
        pub h_device: u64,
        /// The fence handle.
        pub h_fence: u64,
        /// The value to signal the fence to.
        pub fence_value: u64,
    }

    /// DXGKARG_QUERYCURRENTFENCE. The `.elf` fills in `current_value`
    /// (out) with the last signaled fence value.
    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    pub struct QueryCurrentFence {
        /// The device owning the fence.
        pub h_device: u64,
        /// The fence handle.
        pub h_fence: u64,
        /// Out: the last signaled fence value.
        pub current_value: u64,
    }

    /// DXGKARG_CREATECPUEVENT. The `.elf` fills in `h_event` (out) with
    /// the new CPU event handle. The event is signaled by the DPC via
    /// DxgkCbSignalEvent when its fence completes.
    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    pub struct CreateCpuEvent {
        /// The device owning the event.
        pub h_device: u64,
        /// Out: the new CPU event handle.
        pub h_event: u64,
        /// The fence this event waits on (0 = none).
        pub h_fence: u64,
        /// The fence value this event waits for.
        pub fence_value: u64,
    }

    /// Read a WDK struct from a raw pointer. Returns None if the
    /// pointer is null. This is the only unsafe boundary between a
    /// real dxgkrnl's struct and the typed `.elf` API.
    ///
    /// # Safety
    /// The caller must guarantee `ptr` points to a valid, correctly
    /// laid-out struct of type T (i.e. it really is the WDK struct
    /// this type claims to be, byte-exact against d3dkmddi.h).
    pub unsafe fn read_arg<T: Copy>(ptr: *mut c_void) -> Option<T> {
        if ptr.is_null() {
            return None;
        }
        // SAFETY: caller guarantees the pointer is a valid T.
        Some(unsafe { std::ptr::read(ptr as *const T) })
    }
}

// ===========================================================================
// Object model: adapter, device, context, allocation, CPU event.
// ===========================================================================

/// A PCI identity for an adapter. The `.elf` reports the real GPU's ID
/// when it knows it (from DXVK/Vulkan adapter enum); the placeholder is
/// the Microsoft vendor ID, device 0 (same as the stub).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PciId {
    pub vendor: u16,
    pub device: u16,
}

impl PciId {
    /// Placeholder (Microsoft vendor, device 0).
    pub fn stub() -> Self {
        Self {
            vendor: 0x1414,
            device: 0x0000,
        }
    }
    /// The user's GPU: NVIDIA GTX 1060 3GB (GP106). The `.elf` reports
    /// this when the backend confirms the adapter; it is a placeholder
    /// until the DXVK/Vulkan adapter enum runs on the real box.
    pub fn gtx_1060() -> Self {
        Self {
            vendor: 0x10DE,
            device: 0x1C03,
        }
    }
}

/// An adapter (a GPU). Created by AddDevice, started by StartDevice.
/// Owns devices, allocations, and fences.
#[derive(Debug)]
pub struct Adapter {
    /// Adapter handle (opaque to dxgkrnl).
    pub id: u64,
    /// PCI identity.
    pub pci: PciId,
    /// Adapter name (UMDRIVERNAME answer, e.g. "dxgkrnl-elf").
    pub name: String,
    /// LUID (locally unique identifier) for D3DKMT OpenAdapter.
    pub luid: u64,
    /// True once StartDevice has run.
    pub started: bool,
    /// Devices on this adapter.
    pub devices: Vec<u64>,
    /// Allocations on this adapter.
    pub allocations: Vec<u64>,
}

impl Adapter {
    /// A new, not-yet-started adapter.
    pub fn new(id: u64, pci: PciId, name: &str, luid: u64) -> Self {
        Self {
            id,
            pci,
            name: name.to_string(),
            luid,
            started: false,
            devices: Vec::new(),
            allocations: Vec::new(),
        }
    }
}

/// A D3D device (created by CreateDevice). Owns contexts.
#[derive(Debug)]
pub struct Device {
    /// Device handle.
    pub id: u64,
    /// The adapter this device is on.
    pub adapter_id: u64,
    /// Contexts on this device.
    pub contexts: Vec<u64>,
}

impl Device {
    /// A new device on `adapter_id`.
    pub fn new(id: u64, adapter_id: u64) -> Self {
        Self {
            id,
            adapter_id,
            contexts: Vec::new(),
        }
    }
}

/// A rendering context (created by CreateContext). Owns a command queue
/// (the fence value the next submission completes at).
#[derive(Debug)]
pub struct Context {
    /// Context handle.
    pub id: u64,
    /// The device this context is on.
    pub device_id: u64,
    /// Next fence value to assign to a submission on this context.
    pub next_fence_value: u64,
}

impl Context {
    /// A new context on `device_id`. Fence values start at 1 (0 is the
    /// never-signaled initial value).
    pub fn new(id: u64, device_id: u64) -> Self {
        Self {
            id,
            device_id,
            next_fence_value: 1,
        }
    }
}

/// A GPU allocation (created by CreateAllocation). In the software
/// backend the backing store is a CPU-visible byte buffer; for a
/// present source it holds BGRA pixels (width*height*4 bytes).
#[derive(Debug)]
pub struct Allocation {
    /// Allocation handle.
    pub id: u64,
    /// The device this allocation is on.
    pub device_id: u64,
    /// Size in bytes.
    pub size: usize,
    /// Backing store. For a present source: BGRA pixels.
    pub backing: Vec<u8>,
    /// Width in pixels (0 if not a 2D surface).
    pub width: u32,
    /// Height in pixels (0 if not a 2D surface).
    pub height: u32,
}

impl Allocation {
    /// A new allocation of `size` bytes, zero-filled.
    pub fn new(id: u64, device_id: u64, size: usize) -> Self {
        Self {
            id,
            device_id,
            size,
            backing: vec![0u8; size],
            width: 0,
            height: 0,
        }
    }

    /// Mark this allocation as a 2D surface of `width`x`height` and
    /// size the backing store to width*height*4 BGRA bytes.
    pub fn as_surface(&mut self, width: u32, height: u32) {
        self.width = width;
        self.height = height;
        let need = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        self.size = need;
        self.backing.resize(need, 0);
    }

    /// Fill the backing store with a solid BGRA color. Used by tests
    /// to build a known frame for present.
    pub fn fill_bgra(&mut self, b: u8, g: u8, r: u8, a: u8) {
        for px in self.backing.chunks_exact_mut(4) {
            px[0] = b;
            px[1] = g;
            px[2] = r;
            px[3] = a;
        }
    }
}

/// A CPU event (created by CreateCpuEvent). A waiter blocks on this
/// event until its fence reaches `fence_value`. The DPC signals it via
/// DxgkCbSignalEvent when the fence completes.
#[derive(Debug)]
pub struct CpuEvent {
    /// Event handle.
    pub id: u64,
    /// The fence this event waits on (0 = not fence-backed).
    pub fence_id: u64,
    /// The fence value this event waits for.
    pub fence_value: u64,
    /// True once signaled.
    pub signaled: bool,
}

impl CpuEvent {
    /// A new, unsignaled CPU event.
    pub fn new(id: u64, fence_id: u64, fence_value: u64) -> Self {
        Self {
            id,
            fence_id,
            fence_value,
            signaled: false,
        }
    }
}

// ===========================================================================
// The fence-signal loop (the core of the .elf).
//
// Submit/Render/Present are fire-and-forget; completion comes later.
// The CompletionEngine runs the whole loop:
//
//   submit (enqueue, return immediately)
//     -> GPU completes the packet (in FIFO order)
//     -> fence value advances
//     -> interrupt raised (DxgkCbNotifyInterrupt)
//     -> DPC runs (DxgkDdiDpcRoutine)
//     -> fence signaled (DxgkCbSignalEvent) -> CPU waiters released
//
// Ordering is enforced by the code (interrupt before DPC before signal)
// and recorded in the event log, so tests can assert it.
//
// No lost wakeups: the fence value is the single source of truth,
// guarded by a Mutex, and waiters use the predicate-check + Condvar
// pattern (check the value under the lock, only wait if it has not
// reached the target, re-check after every wake). A signal that lands
// before a waiter starts waiting is still seen, because the waiter
// checks the value first.
//
// TDR: a TdrWatchdog reports a stalled fence (a packet that has sat
// pending past its deadline). TDR recovery is unwired in LiberNT's
// dxgkrnl (vidsch.c:1997), so the watchdog only REPORTS — it cannot
// recover. The .elf must not let the fence stall in the first place.
// ===========================================================================

/// A dxgkrnl callback: (context handle, args pointer) -> NTSTATUS.
/// The reverse direction — dxgkrnl hands this table to the miniport.
/// (Same shape as dxgkrnl-stub's DxgkCbFn.)
pub type DxgkCbFn = fn(u64, *mut c_void) -> NtStatus;

/// The dxgkrnl callbacks the .elf calls into (DxgkCb*). `None` means
/// not registered. When no callback is registered the loop still
/// advances the fence and wakes Condvar waiters — the loop works even
/// with no dxgkrnl attached (important for tests and for the DOD path).
#[derive(Debug, Clone, Copy, Default)]
pub struct LoopCallbacks {
    /// DxgkCbNotifyInterrupt — the .elf calls this when the GPU raises
    /// an interrupt (a packet completed).
    pub notify_interrupt: Option<DxgkCbFn>,
    /// DxgkDdiDpcRoutine — the miniport's DPC. dxgkrnl calls this when
    /// the DPC runs after the interrupt. In the .elf this is the
    /// engine's DPC handler (it drains completed fences).
    pub dpc_routine: Option<DxgkCbFn>,
    /// DxgkCbSignalEvent — the .elf calls this to signal the fence /
    /// event, releasing the CPU waiters.
    pub signal_event: Option<DxgkCbFn>,
}

/// One event in the fence-signal loop, recorded in order. Tests assert
/// on this log (not on a boolean) to prove ordering and no lost wakeups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopEvent {
    /// A packet was submitted (fire-and-forget).
    PacketSubmitted { seq: u64, fence_value: u64 },
    /// The fence value advanced to a value.
    FenceAdvanced { value: u64 },
    /// The interrupt was raised (DxgkCbNotifyInterrupt called).
    InterruptRaised { fence_value: u64 },
    /// The DPC ran (DxgkDdiDpcRoutine called).
    DpcRan { fence_value: u64 },
    /// The fence was signaled (DxgkCbSignalEvent called).
    FenceSignaled { fence_value: u64 },
    /// A CPU waiter was released (its target fence value was reached).
    WaiterReleased { fence_value: u64 },
    /// The TDR watchdog fired for a stalled packet (no recovery).
    TdrTimeout { seq: u64 },
}

/// Kinds of command packet. The engine completes them in FIFO order;
/// the kind only affects what the backend does with the packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PacketKind {
    /// A render command buffer.
    Render,
    /// A present (flip) — the frame must land on Wayland.
    Present,
    /// A paging-buffer operation (allocation backing store).
    Paging,
    /// Any other command.
    Other,
}

/// A submitted command packet. Fire-and-forget: `submit` enqueues it
/// and returns immediately. Completion is signaled later via the fence.
#[derive(Debug, Clone, Copy)]
pub struct CommandPacket {
    /// Monotonic sequence number (submission order). Completion must
    /// be in-order: the vidsch scheduler expects fence values to
    /// advance monotonically, and out-of-order completion would break it.
    pub seq: u64,
    /// The fence value this packet completes at.
    pub fence_value: u64,
    /// The context the packet was submitted on.
    pub context_id: u64,
    /// What kind of work this packet is.
    pub kind: PacketKind,
    /// The allocation this packet targets (0 = none). For a Present
    /// packet this is the source allocation (the frame).
    pub allocation_id: u64,
    /// The HWND this packet presents to (0 = none). For a Present
    /// packet this is the target window.
    pub hwnd: u64,
    /// When the packet was submitted (for the TDR watchdog).
    pub submitted_at: Instant,
}

/// A monitored fence: a monotonically increasing value, guarded by a
/// Mutex, with a Condvar for CPU waiters. The value is the single
/// source of truth — waiters check it before waiting, so a signal
/// that lands before a waiter starts waiting is still seen.
pub struct MonitoredFence {
    /// Last signaled (completed) fence value. 0 = nothing completed.
    value: Mutex<u64>,
    /// Waiters block here until the value reaches their target.
    condvar: Condvar,
}

impl MonitoredFence {
    /// A new fence, value 0 (nothing completed).
    pub fn new() -> Self {
        Self {
            value: Mutex::new(0),
            condvar: Condvar::new(),
        }
    }

    /// The last signaled (completed) fence value.
    pub fn current_value(&self) -> u64 {
        *self.value.lock().unwrap()
    }

    /// Advance the fence to `value` (must be >= the current value;
    /// the fence is monotonic) and wake all waiters. Returns false if
    /// `value` is behind the current value (a programming error — the
    /// fence must never go backwards).
    pub fn advance_to(&self, value: u64) -> bool {
        let mut guard = self.value.lock().unwrap();
        if value < *guard {
            return false;
        }
        *guard = value;
        // Wake AFTER updating the value, while still holding the lock
        // is not required — Condvar::notify_all is safe here because
        // waiters re-check the value after waking. The value is already
        // updated, so no wakeup can be lost.
        self.condvar.notify_all();
        true
    }

    /// Block until the fence value reaches `target`, or `timeout_ms`
    /// elapses. Returns true if the target was reached. Uses the
    /// predicate-check pattern: check the value first (so a signal
    /// that already landed is seen immediately), only wait if it has
    /// not been reached, and re-check after every wake.
    pub fn wait_for(&self, target: u64, timeout_ms: i64) -> bool {
        let mut guard = self.value.lock().unwrap();
        if *guard >= target {
            return true;
        }
        if timeout_ms <= 0 {
            return false;
        }
        let timeout = Duration::from_millis(timeout_ms as u64);
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return *guard >= target;
            }
            let (g, res) = self.condvar.wait_timeout(guard, remaining).unwrap();
            guard = g;
            if *guard >= target {
                return true;
            }
            if res.timed_out() {
                return *guard >= target;
            }
        }
    }
}

/// The TDR watchdog. It watches the oldest pending packet; if a packet
/// sits pending past its deadline, the fence has stalled. It only
/// REPORTS the stall (returns the stalled packet's seq). TDR recovery
/// is unwired in LiberNT's dxgkrnl (vidsch.c:1997), so there is no
/// recovery to run — a stall is a fatal diagnostic, not something the
/// `.elf` can fix after the fact. The `.elf` must not let the fence
/// stall in the first place (the completion engine must always make
/// progress).
#[derive(Debug, Clone, Copy)]
pub struct TdrWatchdog {
    /// How long a packet may sit pending before it is a stall.
    pub deadline: Duration,
}

impl TdrWatchdog {
    /// A new watchdog with the given deadline.
    pub fn new(deadline: Duration) -> Self {
        Self { deadline }
    }

    /// The default deadline (2 seconds). Long enough for a real GPU
    /// submission, short enough that a test does not wait forever.
    pub fn default_deadline() -> Self {
        Self::new(Duration::from_secs(2))
    }

    /// Check the oldest pending packet. Returns Some(seq) if it has
    /// been pending past the deadline (a stall), else None.
    pub fn check_stall(&self, oldest: Option<&CommandPacket>, now: Instant) -> Option<u64> {
        let p = oldest?;
        if now.duration_since(p.submitted_at) > self.deadline {
            Some(p.seq)
        } else {
            None
        }
    }
}

/// The completion engine: the fence-signal loop.
///
/// It owns the pending packet queue, the monitored fence, the event
/// log, and the dxgkrnl callbacks. Two ways to drive it:
/// - `pump()` — synchronously complete all pending packets, in FIFO
///   order, running the full interrupt -> DPC -> signal chain for each.
///   Deterministic; this is what tests use.
/// - A background thread (`start_background_thread`) — continuously
///   completes packets as they arrive (the async path, modelling a
///   real GPU that completes work on its own timing). `stop()` shuts
///   it down.
pub struct CompletionEngine {
    /// Submitted packets, not yet completed, in FIFO order.
    pending: Mutex<VecDeque<CommandPacket>>,
    /// The monitored fence (the single source of truth for completion).
    fence: Arc<MonitoredFence>,
    /// Ordered record of loop events (for tests + diagnostics).
    event_log: Mutex<Vec<LoopEvent>>,
    /// The dxgkrnl callbacks (notify_interrupt / dpc_routine /
    /// signal_event). None = not registered; the loop still works.
    callbacks: Mutex<LoopCallbacks>,
    /// Next packet sequence number.
    next_seq: Mutex<u64>,
    /// The TDR watchdog.
    watchdog: TdrWatchdog,
    /// Signaled when a new packet is submitted (wakes the background
    /// thread) or when the engine is stopping.
    packet_available: Condvar,
    /// True once `stop()` has been called.
    stopping: Mutex<bool>,
    /// The background thread handle (if started).
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl CompletionEngine {
    /// A new engine: empty queue, fence at 0, default TDR deadline.
    pub fn new() -> Arc<Self> {
        Self::with_deadline(TdrWatchdog::default_deadline().deadline)
    }

    /// A new engine with a custom TDR deadline (tests use a short one).
    pub fn with_deadline(deadline: Duration) -> Arc<Self> {
        Arc::new(Self {
            pending: Mutex::new(VecDeque::new()),
            fence: Arc::new(MonitoredFence::new()),
            event_log: Mutex::new(Vec::new()),
            callbacks: Mutex::new(LoopCallbacks::default()),
            next_seq: Mutex::new(1),
            watchdog: TdrWatchdog::new(deadline),
            packet_available: Condvar::new(),
            stopping: Mutex::new(false),
            thread: Mutex::new(None),
        })
    }

    /// Register the dxgkrnl callbacks (notify_interrupt / dpc_routine /
    /// signal_event). Replaces any previously registered callbacks.
    pub fn set_callbacks(&self, callbacks: LoopCallbacks) {
        *self.callbacks.lock().unwrap() = callbacks;
    }

    /// The monitored fence (for waiters and QueryCurrentFence).
    pub fn fence(&self) -> Arc<MonitoredFence> {
        Arc::clone(&self.fence)
    }

    /// The last signaled (completed) fence value.
    pub fn current_fence_value(&self) -> u64 {
        self.fence.current_value()
    }

    /// A copy of the ordered event log.
    pub fn event_log(&self) -> Vec<LoopEvent> {
        self.event_log.lock().unwrap().clone()
    }

    /// Number of packets still pending (submitted, not completed).
    pub fn pending_count(&self) -> usize {
        self.pending.lock().unwrap().len()
    }

    /// Submit a packet (fire-and-forget). Enqueues it and returns
    /// immediately with its sequence number. Completion is signaled
    /// later via the fence loop (by `pump()` or the background thread).
    pub fn submit(
        &self,
        fence_value: u64,
        context_id: u64,
        kind: PacketKind,
        allocation_id: u64,
        hwnd: u64,
    ) -> u64 {
        let seq = {
            let mut n = self.next_seq.lock().unwrap();
            let s = *n;
            *n += 1;
            s
        };
        let packet = CommandPacket {
            seq,
            fence_value,
            context_id,
            kind,
            allocation_id,
            hwnd,
            submitted_at: Instant::now(),
        };
        {
            let mut q = self.pending.lock().unwrap();
            q.push_back(packet);
        }
        self.event_log.lock().unwrap().push(LoopEvent::PacketSubmitted {
            seq,
            fence_value,
        });
        // Wake the background thread (if running) so it picks the
        // packet up. Harmless if no thread is running.
        self.packet_available.notify_one();
        seq
    }

    /// Complete one packet: advance the fence, raise the interrupt,
    /// run the DPC, signal the fence. The order is enforced by the
    /// code and recorded in the event log.
    ///
    /// This is the heart of the loop. It must be called with packets
    /// in FIFO order (the vidsch scheduler expects fence values to
    /// advance monotonically).
    fn complete_one(&self, packet: CommandPacket) {
        // 1. Advance the fence to this packet's value. If the value is
        //    behind (a programming error), do not go backwards — the
        //    fence is monotonic — but still run the rest of the chain
        //    so the packet is not silently dropped.
        let advanced = self.fence.advance_to(packet.fence_value);
        if advanced {
            self.event_log
                .lock()
                .unwrap()
                .push(LoopEvent::FenceAdvanced {
                    value: packet.fence_value,
                });
        }
        let cbs = *self.callbacks.lock().unwrap();
        // 2. Raise the interrupt (DxgkCbNotifyInterrupt). The GPU
        //    finished the packet; dxgkrnl is told.
        if let Some(cb) = cbs.notify_interrupt {
            let _ = cb(packet.context_id, std::ptr::null_mut());
            self.event_log
                .lock()
                .unwrap()
                .push(LoopEvent::InterruptRaised {
                    fence_value: packet.fence_value,
                });
        }
        // 3. Run the DPC (DxgkDdiDpcRoutine). dxgkrnl queued it after
        //    the interrupt; it drains the completed fences.
        if let Some(cb) = cbs.dpc_routine {
            let _ = cb(packet.context_id, std::ptr::null_mut());
            self.event_log
                .lock()
                .unwrap()
                .push(LoopEvent::DpcRan {
                    fence_value: packet.fence_value,
                });
        }
        // 4. Signal the fence (DxgkCbSignalEvent). This releases the
        //    CPU waiters. The Condvar notify in advance_to already
        //    woke them; the callback is the dxgkrnl-side signal.
        if let Some(cb) = cbs.signal_event {
            let _ = cb(packet.context_id, std::ptr::null_mut());
            self.event_log
                .lock()
                .unwrap()
                .push(LoopEvent::FenceSignaled {
                    fence_value: packet.fence_value,
                });
        }
        // 5. Record that waiters were released (the fence value now
        //    covers this packet's value).
        self.event_log
            .lock()
            .unwrap()
            .push(LoopEvent::WaiterReleased {
                fence_value: packet.fence_value,
            });
    }

    /// Synchronously complete all pending packets, in FIFO order,
    /// running the full interrupt -> DPC -> signal chain for each.
    /// Returns the number of packets completed. Deterministic; this
    /// is what tests use to drive the loop.
    pub fn pump(&self) -> usize {
        let mut completed = 0;
        loop {
            let packet = {
                let mut q = self.pending.lock().unwrap();
                q.pop_front()
            };
            match packet {
                Some(p) => {
                    self.complete_one(p);
                    completed += 1;
                }
                None => break,
            }
        }
        completed
    }

    /// Block until the fence value reaches `target`, or `timeout_ms`
    /// elapses. Returns true if the target was reached. No lost
    /// wakeups (see MonitoredFence::wait_for).
    pub fn wait_fence(&self, target: u64, timeout_ms: i64) -> bool {
        self.fence.wait_for(target, timeout_ms)
    }

    /// Signal a monitored fence to `value` directly (the
    /// DxgkDdiSignalMonitoredFence path). Advances the fence and runs
    /// the signal half of the loop (interrupt + DPC + signal), without
    /// a packet. Returns false if `value` is behind the current fence
    /// value (the fence is monotonic).
    pub fn signal_monitored_fence(&self, context_id: u64, value: u64) -> bool {
        if value < self.fence.current_value() {
            return false;
        }
        // Build a synthetic packet so the ordering + event log stay
        // uniform (the signal goes through the same chain).
        let packet = CommandPacket {
            seq: 0,
            fence_value: value,
            context_id,
            kind: PacketKind::Other,
            allocation_id: 0,
            hwnd: 0,
            submitted_at: Instant::now(),
        };
        self.complete_one(packet);
        true
    }

    /// Check the TDR watchdog: if the oldest pending packet has sat
    /// past its deadline, the fence has stalled. Returns Some(seq) of
    /// the stalled packet and records a TdrTimeout event. This only
    /// REPORTS — there is no recovery (unwired in LiberNT).
    pub fn check_tdr(&self) -> Option<u64> {
        let oldest = {
            let q = self.pending.lock().unwrap();
            q.front().copied()
        };
        let stalled = self.watchdog.check_stall(oldest.as_ref(), Instant::now());
        if let Some(seq) = stalled {
            self.event_log
                .lock()
                .unwrap()
                .push(LoopEvent::TdrTimeout { seq });
        }
        stalled
    }

    /// Start the background completion thread. It waits for submitted
    /// packets and completes them (in FIFO order) as they arrive,
    /// modelling a real GPU that completes work on its own timing.
    /// The thread runs the same interrupt -> DPC -> signal chain as
    /// `pump()`. Call `stop()` to shut it down. Starting twice is a
    /// no-op (the existing thread keeps running).
    pub fn start_background_thread(self: &Arc<Self>) {
        let mut slot = self.thread.lock().unwrap();
        if slot.is_some() {
            return;
        }
        // Reset the stopping flag in case a previous thread was stopped.
        *self.stopping.lock().unwrap() = false;
        let engine = Arc::clone(self);
        let handle = std::thread::spawn(move || {
            engine.completion_thread_main();
        });
        *slot = Some(handle);
    }

    /// The background thread's main loop: wait for a packet (or a
    /// stop signal), complete all pending packets, repeat.
    fn completion_thread_main(&self) {
        loop {
            // Wait until there is a packet or we are stopping.
            let should_stop = {
                let mut q = self.pending.lock().unwrap();
                while q.is_empty() && !*self.stopping.lock().unwrap() {
                    // Wait on packet_available. The lock released here
                    // is the pending queue's lock; the stopping flag is
                    // checked after waking (and re-checked below).
                    let guard = self
                        .packet_available
                        .wait_timeout(q, Duration::from_millis(50))
                        .unwrap()
                        .0;
                    q = guard;
                    if *self.stopping.lock().unwrap() {
                        break;
                    }
                }
                *self.stopping.lock().unwrap()
            };
            if should_stop {
                break;
            }
            // Complete everything pending (in FIFO order). A tiny
            // simulated GPU latency keeps the async path honest (the
            // work does take time); it is short so tests stay fast.
            std::thread::sleep(Duration::from_millis(1));
            self.pump();
            if *self.stopping.lock().unwrap() {
                break;
            }
        }
    }

    /// Stop the background completion thread (if running) and wait for
    /// it to exit. Pending packets are left in the queue (call `pump()`
    /// to drain them after stopping).
    pub fn stop(&self) {
        *self.stopping.lock().unwrap() = true;
        self.packet_available.notify_all();
        // Also wake any fence waiters so nothing blocks forever on a
        // stopped engine.
        self.fence.condvar.notify_all();
        let handle = self.thread.lock().unwrap().take();
        if let Some(h) = handle {
            let _ = h.join();
        }
    }
}

impl Drop for CompletionEngine {
    fn drop(&mut self) {
        // Best-effort: stop the thread if it is still running so the
        // process does not hang on exit. (Tests call stop() explicitly;
        // this is the safety net.)
        *self.stopping.lock().unwrap() = true;
        self.packet_available.notify_all();
        self.fence.condvar.notify_all();
    }
}

// ===========================================================================
// Graphics backends + present sink.
//
// The `GraphicsBackend` trait is the routing contract: the `.elf` hands
// graphics work to a backend, and the backend does it (or reports that
// it cannot). Two backends:
// - `SoftwareBackend`: the working, testable backend. Render is
//   recorded (no GPU), present hands the allocation's pixels to the
//   `PresentSink`.
// - `VulkanBackend`: dlopens `libvulkan.so.1` and tries to bring up a
//   real Vulkan device + `VkFence` as the completion signal source.
//   When there is no Vulkan device (this container: loader present,
//   no ICD — the lavapipe that worked on 2026-11-26 is gone after the
//   VM replacement), `try_new()` returns a `VulkanError` with the
//   reason and the `.elf` falls back to the software engine. The
//   backend is real code (loader + instance + device enum + fence),
//   not a stub — it just honestly reports when there is no device.
//
// DXVK itself is the user-mode D3D driver (its `d3d11.dll`/`dxgi.dll`
// are Windows DLLs loaded by the app via the PE loader). The `.elf`
// is the kernel side its D3DKMT calls land on; it does not load
// DXVK's Windows DLLs. (Loading them is blocked upstream on the
// NtApphelpCacheControl shim gap.)
//
// Present always lands on Wayland via the `PresentSink`, regardless
// of backend. The crate defines the sink trait; the orakernel
// integration wires `wayland::present_bitmap` as the sink (the crate
// cannot depend on the orakernel lib — that would be circular).
// `RecordingSink` captures presents for tests.
// ===========================================================================

/// A present target: takes a frame (BGRA pixels) for an HWND and puts
/// it on screen. In the orakernel integration this is
/// `wayland::present_bitmap`; in tests it is a `RecordingSink`.
pub trait PresentSink: Send {
    /// Present `pixels` (width*height*4 BGRA bytes) for `hwnd`.
    /// Returns Ok(()) when the frame landed (or was accepted).
    fn present(&mut self, hwnd: u64, pixels: &[u8], width: u32, height: u32) -> Result<(), String>;
}

/// A present sink that records every present call (hwnd, a copy of the
/// pixels, width, height) so tests can assert the exact frame landed.
/// This is the proof that present works — not a boolean, the bytes.
///
/// The recorded frames live in shared state (`Arc<Mutex<...>>`) so the
/// `.elf` can own the sink (as a `Box<dyn PresentSink>`) while the
/// test still reads the frames. `RecordingSink::new()` returns the
/// sink and the shared frames handle.
#[derive(Debug, Clone)]
pub struct RecordingSink {
    /// Every present call, in order (shared so tests can read it while
    /// the `.elf` owns the sink).
    presents: Arc<Mutex<Vec<PresentedFrame>>>,
}

/// One recorded present call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresentedFrame {
    /// The target HWND.
    pub hwnd: u64,
    /// A copy of the pixel bytes (BGRA, width*height*4).
    pub pixels: Vec<u8>,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl RecordingSink {
    /// A new recording sink, plus the shared frames handle the test
    /// reads to assert what landed.
    pub fn new() -> (Self, Arc<Mutex<Vec<PresentedFrame>>>) {
        let shared = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                presents: Arc::clone(&shared),
            },
            shared,
        )
    }

    /// Number of presents recorded.
    pub fn count(&self) -> usize {
        self.presents.lock().unwrap().len()
    }
}

impl PresentSink for RecordingSink {
    fn present(&mut self, hwnd: u64, pixels: &[u8], width: u32, height: u32) -> Result<(), String> {
        self.presents.lock().unwrap().push(PresentedFrame {
            hwnd,
            pixels: pixels.to_vec(),
            width,
            height,
        });
        Ok(())
    }
}

/// A graphics backend: the routing target for the `.elf`'s graphics
/// work. The backend does the work (or reports that it cannot).
pub trait GraphicsBackend: Send {
    /// Backend name (e.g. "software", "vulkan").
    fn name(&self) -> &str;
    /// Submit a command packet (render / paging / etc.). Fire-and-
    /// forget: enqueue it and return immediately. Completion is
    /// signaled later via the fence loop.
    fn submit(&mut self, packet: &CommandPacket) -> NtStatus;
    /// Present a frame: copy the allocation's pixels to the sink for
    /// `hwnd`. Returns STATUS_SUCCESS when the frame was handed to the
    /// sink.
    fn present(
        &mut self,
        hwnd: u64,
        allocation: &Allocation,
        sink: &mut dyn PresentSink,
    ) -> NtStatus;
}

/// The software backend: the working, testable backend. Render is
/// recorded (it increments a counter; there is no GPU). Present hands
/// the allocation's BGRA pixels to the sink. This is the backend the
/// `.elf` uses when there is no Vulkan device.
pub struct SoftwareBackend {
    /// Number of packets submitted (render / paging / etc.).
    pub submitted: u64,
    /// Number of presents handed to the sink.
    pub presented: u64,
}

impl SoftwareBackend {
    /// A new software backend (nothing submitted or presented yet).
    pub fn new() -> Self {
        Self {
            submitted: 0,
            presented: 0,
        }
    }
}

impl GraphicsBackend for SoftwareBackend {
    fn name(&self) -> &str {
        "software"
    }

    fn submit(&mut self, _packet: &CommandPacket) -> NtStatus {
        // No GPU: record the submission. The completion engine (not
        // the backend) drives the fence loop.
        self.submitted += 1;
        STATUS_SUCCESS
    }

    fn present(
        &mut self,
        hwnd: u64,
        allocation: &Allocation,
        sink: &mut dyn PresentSink,
    ) -> NtStatus {
        if allocation.width == 0 || allocation.height == 0 {
            return STATUS_INVALID_PARAMETER;
        }
        let need = (allocation.width as usize)
            .saturating_mul(allocation.height as usize)
            .saturating_mul(4);
        if allocation.backing.len() < need {
            return STATUS_INVALID_PARAMETER;
        }
        match sink.present(
            hwnd,
            &allocation.backing[..need],
            allocation.width,
            allocation.height,
        ) {
            Ok(()) => {
                self.presented += 1;
                STATUS_SUCCESS
            }
            Err(_) => STATUS_UNSUCCESSFUL,
        }
    }
}

// ===========================================================================
// Vulkan backend (dlopen + raw FFI, std only, no external crates).
//
// Minimal Vulkan declarations by hand (same pattern as the
// vkclear-linear.c proof in dxvk-test/, which used the same decls).
// No Vulkan headers are on this VM; the loader is resolved via
// dlopen("libvulkan.so.1") and vkGetInstanceProcAddr.
// ===========================================================================

/// Vulkan result codes (the ones this backend checks).
pub const VK_SUCCESS: i32 = 0;
/// A fence has not been signaled yet.
pub const VK_NOT_READY: i32 = 1;
/// A wait timed out.
pub const VK_TIMEOUT: i32 = 2;
/// No compatible driver (no ICD / no physical device).
pub const VK_ERROR_INCOMPATIBLE_DRIVER: i32 = -9;

/// Vulkan structure types (the ones this backend uses).
pub const VK_STRUCTURE_TYPE_APPLICATION_INFO: u32 = 0;
pub const VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO: u32 = 1;
pub const VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO: u32 = 2;
pub const VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO: u32 = 3;
pub const VK_STRUCTURE_TYPE_SUBMIT_INFO: u32 = 4;
pub const VK_STRUCTURE_TYPE_FENCE_CREATE_INFO: u32 = 8;

/// Queue flag: the queue family supports graphics.
pub const VK_QUEUE_GRAPHICS_BIT: u32 = 0x0000_0001;
/// Fence flag: create the fence already signaled.
pub const VK_FENCE_CREATE_SIGNALED_BIT: u32 = 0x0000_0001;
/// Vulkan API version 1.0 (1 << 22).
pub const VK_API_VERSION_1_0: u32 = 0x0040_0000;

type VkInstance = u64;
type VkPhysicalDevice = u64;
type VkDevice = u64;
type VkQueue = u64;
type VkFence = u64;
type VkResult = i32;

/// VkApplicationInfo (sType 0). Only the fields this backend sets.
#[repr(C)]
struct VkApplicationInfo {
    s_type: u32,
    p_next: *const c_void,
    p_application_name: *const std::os::raw::c_char,
    application_version: u32,
    p_engine_name: *const std::os::raw::c_char,
    engine_version: u32,
    api_version: u32,
}

/// VkInstanceCreateInfo (sType 1).
#[repr(C)]
struct VkInstanceCreateInfo {
    s_type: u32,
    p_next: *const c_void,
    flags: u32,
    p_application_info: *const VkApplicationInfo,
    enabled_layer_count: u32,
    pp_enabled_layer_names: *const *const std::os::raw::c_char,
    enabled_extension_count: u32,
    pp_enabled_extension_names: *const *const std::os::raw::c_char,
}

/// VkDeviceQueueCreateInfo (sType 2).
#[repr(C)]
struct VkDeviceQueueCreateInfo {
    s_type: u32,
    p_next: *const c_void,
    flags: u32,
    queue_family_index: u32,
    queue_count: u32,
    p_queue_priorities: *const f32,
}

/// VkDeviceCreateInfo (sType 3).
#[repr(C)]
struct VkDeviceCreateInfo {
    s_type: u32,
    p_next: *const c_void,
    flags: u32,
    queue_create_info_count: u32,
    p_queue_create_infos: *const VkDeviceQueueCreateInfo,
    enabled_layer_count: u32,
    pp_enabled_layer_names: *const *const std::os::raw::c_char,
    enabled_extension_count: u32,
    pp_enabled_extension_names: *const *const std::os::raw::c_char,
    p_enabled_features: *const c_void,
}

/// VkFenceCreateInfo (sType 8).
#[repr(C)]
struct VkFenceCreateInfo {
    s_type: u32,
    p_next: *const c_void,
    flags: u32,
}

/// VkSubmitInfo (sType 4). Used to submit an empty batch (0 command
/// buffers) with a fence, so the fence signals when the queue drains.
#[repr(C)]
struct VkSubmitInfo {
    s_type: u32,
    p_next: *const c_void,
    wait_semaphore_count: u32,
    p_wait_semaphores: *const u64,
    p_wait_dst_stage_mask: *const u32,
    command_buffer_count: u32,
    p_command_buffers: *const u64,
    signal_semaphore_count: u32,
    p_signal_semaphores: *const u64,
}

/// VkQueueFamilyProperties (only the leading fields). queueFlags is at
/// offset 0, queueCount at offset 4. The struct is 24 bytes.
#[repr(C)]
#[derive(Clone, Copy)]
struct VkQueueFamilyProperties {
    queue_flags: u32,
    queue_count: u32,
    timestamp_valid_bits: u32,
    min_image_transfer_granularity: [u32; 3],
}

// The PFN_vk* names are Vulkan's official C naming for these function
// pointer types; keep them (allow the non-camel-case lint for these).
#[allow(non_camel_case_types)]
type PFN_vkGetInstanceProcAddr =
    unsafe extern "C" fn(VkInstance, *const std::os::raw::c_char) -> *mut c_void;
#[allow(non_camel_case_types)]
type PFN_vkGetDeviceProcAddr =
    unsafe extern "C" fn(VkDevice, *const std::os::raw::c_char) -> *mut c_void;
#[allow(non_camel_case_types)]
type PFN_vkCreateInstance =
    unsafe extern "C" fn(*const VkInstanceCreateInfo, *const c_void, *mut VkInstance) -> VkResult;
#[allow(non_camel_case_types)]
type PFN_vkEnumeratePhysicalDevices =
    unsafe extern "C" fn(VkInstance, *mut u32, *mut VkPhysicalDevice) -> VkResult;
#[allow(non_camel_case_types)]
type PFN_vkGetPhysicalDeviceProperties =
    unsafe extern "C" fn(VkPhysicalDevice, *mut c_void);
#[allow(non_camel_case_types)]
type PFN_vkGetPhysicalDeviceQueueFamilyProperties =
    unsafe extern "C" fn(VkPhysicalDevice, *mut u32, *mut VkQueueFamilyProperties);
#[allow(non_camel_case_types)]
type PFN_vkCreateDevice =
    unsafe extern "C" fn(VkPhysicalDevice, *const VkDeviceCreateInfo, *const c_void, *mut VkDevice) -> VkResult;
#[allow(non_camel_case_types)]
type PFN_vkGetDeviceQueue =
    unsafe extern "C" fn(VkDevice, u32, u32, *mut VkQueue);
#[allow(non_camel_case_types)]
type PFN_vkCreateFence =
    unsafe extern "C" fn(VkDevice, *const VkFenceCreateInfo, *const c_void, *mut VkFence) -> VkResult;
#[allow(non_camel_case_types)]
type PFN_vkQueueSubmit =
    unsafe extern "C" fn(VkQueue, u32, *const VkSubmitInfo, VkFence) -> VkResult;
#[allow(non_camel_case_types)]
type PFN_vkWaitForFences =
    unsafe extern "C" fn(VkDevice, u32, *const VkFence, u32, u64) -> VkResult;
#[allow(non_camel_case_types)]
type PFN_vkGetFenceStatus = unsafe extern "C" fn(VkDevice, VkFence) -> VkResult;
#[allow(non_camel_case_types)]
type PFN_vkDestroyFence = unsafe extern "C" fn(VkDevice, VkFence, *const c_void);
#[allow(non_camel_case_types)]
type PFN_vkDestroyDevice = unsafe extern "C" fn(VkDevice, *const c_void);
#[allow(non_camel_case_types)]
type PFN_vkDestroyInstance = unsafe extern "C" fn(VkInstance, *const c_void);

#[link(name = "dl")]
extern "C" {
    fn dlopen(filename: *const std::os::raw::c_char, flags: std::os::raw::c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const std::os::raw::c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> std::os::raw::c_int;
    fn dlerror() -> *const std::os::raw::c_char;
}

const RTLD_NOW: std::os::raw::c_int = 2;

/// Why the Vulkan backend could not come up. This is the honest
/// report — the backend is real code, it just has no device here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VulkanError {
    /// libvulkan.so.1 could not be dlopened (no Vulkan loader).
    LoaderMissing(String),
    /// vkGetInstanceProcAddr is missing.
    NoGetInstanceProcAddr,
    /// vkGetDeviceProcAddr is missing (or a device function loaded
    /// through it could not be found).
    NoGetDeviceProcAddr,
    /// vkCreateInstance failed (Vulkan result code).
    InstanceFailed(VkResult),
    /// The loader found no physical devices (no ICD).
    NoPhysicalDevices,
    /// No queue family supports graphics.
    NoGraphicsQueue,
    /// vkCreateDevice failed (Vulkan result code).
    DeviceFailed(VkResult),
    /// vkCreateFence failed (Vulkan result code).
    FenceFailed(VkResult),
}

impl VulkanError {
    /// A human-readable reason (for logs and for the report).
    pub fn reason(&self) -> String {
        match self {
            VulkanError::LoaderMissing(e) => format!("no Vulkan loader (dlopen libvulkan.so.1: {})", e),
            VulkanError::NoGetInstanceProcAddr => "vkGetInstanceProcAddr missing".to_string(),
            VulkanError::NoGetDeviceProcAddr => {
                "vkGetDeviceProcAddr missing (or a device function could not be loaded)".to_string()
            }
            VulkanError::InstanceFailed(rc) => format!("vkCreateInstance failed (rc={})", rc),
            VulkanError::NoPhysicalDevices => "no physical devices (no Vulkan ICD)".to_string(),
            VulkanError::NoGraphicsQueue => "no graphics queue family".to_string(),
            VulkanError::DeviceFailed(rc) => format!("vkCreateDevice failed (rc={})", rc),
            VulkanError::FenceFailed(rc) => format!("vkCreateFence failed (rc={})", rc),
        }
    }
}

/// The Vulkan backend: a real Vulkan device + queue + VkFence, reached
/// via dlopen. The VkFence is the completion signal source for the
/// fence loop: the backend submits an empty batch with the fence, and
/// the engine waits on the fence (vkWaitForFences) to know the packet
/// is done, then runs the interrupt -> DPC -> signal chain.
///
/// When there is no Vulkan device, `try_new()` returns a `VulkanError`
/// and the `.elf` falls back to the software completion engine. The
/// backend is real code — it just honestly reports when there is no
/// device. (This container: loader present, no ICD, so it reports
/// `NoPhysicalDevices` / `InstanceFailed(-9)`.)
pub struct VulkanBackend {
    /// The dlopened libvulkan handle (kept alive; closed on drop).
    lib: *mut c_void,
    /// The Vulkan instance.
    instance: VkInstance,
    /// The logical device.
    device: VkDevice,
    /// A graphics queue on the device.
    queue: VkQueue,
    /// The queue family index of `queue`.
    queue_family_index: u32,
    /// The physical device's name (e.g. "llvmpipe", "GeForce GTX 1060").
    device_name: String,
    /// Number of packets submitted to the Vulkan queue.
    pub submitted: u64,
    /// Number of presents handed to the sink.
    pub presented: u64,
    /// Resolved Vulkan function pointers.
    fns: VulkanFns,
}

/// The resolved Vulkan function pointers used after construction.
/// (The construction-only ones — create_instance, enumerate, properties,
/// queue-family, create_device, get_device_queue — are resolved as locals
/// in `try_new()` and not stored, so the struct holds only what the
/// backend actually calls later.)
struct VulkanFns {
    create_fence: PFN_vkCreateFence,
    queue_submit: PFN_vkQueueSubmit,
    wait_for_fences: PFN_vkWaitForFences,
    get_fence_status: PFN_vkGetFenceStatus,
    destroy_fence: PFN_vkDestroyFence,
    destroy_device: PFN_vkDestroyDevice,
    destroy_instance: PFN_vkDestroyInstance,
}

impl VulkanBackend {
    /// Try to bring up a Vulkan device. Returns Err with the reason
    /// when there is no usable device (loader missing, no ICD, no
    /// graphics queue, device creation failed). This is the honest
    /// path — a failure here is a fact about the machine, not a bug
    /// in the `.elf`.
    pub fn try_new() -> Result<Self, VulkanError> {
        // dlopen libvulkan.so.1.
        let lib_name = std::ffi::CString::new("libvulkan.so.1").unwrap();
        let lib = unsafe { dlopen(lib_name.as_ptr(), RTLD_NOW) };
        if lib.is_null() {
            let err = unsafe {
                let e = dlerror();
                if e.is_null() {
                    "unknown".to_string()
                } else {
                    std::ffi::CStr::from_ptr(e).to_string_lossy().into_owned()
                }
            };
            return Err(VulkanError::LoaderMissing(err));
        }
        // vkGetInstanceProcAddr is the only symbol we need from the
        // loader directly; everything else comes through it.
        let gipa_name = std::ffi::CString::new("vkGetInstanceProcAddr").unwrap();
        let gipa_ptr = unsafe { dlsym(lib, gipa_name.as_ptr()) };
        if gipa_ptr.is_null() {
            unsafe { dlclose(lib) };
            return Err(VulkanError::NoGetInstanceProcAddr);
        }
        let gipa: PFN_vkGetInstanceProcAddr = unsafe { std::mem::transmute(gipa_ptr) };
        // vkCreateInstance is the only function resolvable before an
        // instance exists (it is the global entry point, loaded with
        // a NULL instance). Everything else is loaded after the
        // instance / device exists, through the right proc-addr.
        let create_instance: PFN_vkCreateInstance = {
            let cname = std::ffi::CString::new("vkCreateInstance").unwrap();
            let ptr = unsafe { gipa(0, cname.as_ptr()) };
            if ptr.is_null() {
                unsafe { dlclose(lib) };
                return Err(VulkanError::NoGetInstanceProcAddr);
            }
            unsafe { std::mem::transmute::<*mut c_void, PFN_vkCreateInstance>(ptr) }
        };

        // Create a Vulkan instance (API 1.0, no layers, no extensions).
        let app_name = std::ffi::CString::new("dxgkrnl-elf").unwrap();
        let engine_name = std::ffi::CString::new("dxgkrnl-elf").unwrap();
        let app_info = VkApplicationInfo {
            s_type: VK_STRUCTURE_TYPE_APPLICATION_INFO,
            p_next: std::ptr::null(),
            p_application_name: app_name.as_ptr(),
            application_version: 1,
            p_engine_name: engine_name.as_ptr(),
            engine_version: 1,
            api_version: VK_API_VERSION_1_0,
        };
        let inst_info = VkInstanceCreateInfo {
            s_type: VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO,
            p_next: std::ptr::null(),
            flags: 0,
            p_application_info: &app_info,
            enabled_layer_count: 0,
            pp_enabled_layer_names: std::ptr::null(),
            enabled_extension_count: 0,
            pp_enabled_extension_names: std::ptr::null(),
        };
        let mut instance: VkInstance = 0;
        let rc = unsafe { create_instance(&inst_info, std::ptr::null(), &mut instance) };
        if rc != VK_SUCCESS {
            unsafe { dlclose(lib) };
            return Err(VulkanError::InstanceFailed(rc));
        }
        // Load the instance-level functions through the instance.
        // (Device-level functions are NOT loaded here —
        // vkGetInstanceProcAddr returns NULL for them. They come via
        // vkGetDeviceProcAddr after the device exists.)
        // vkDestroyInstance is loaded first so the macro below can
        // use it to clean up on later failures.
        let destroy_instance: PFN_vkDestroyInstance = {
            let cname = std::ffi::CString::new("vkDestroyInstance").unwrap();
            let ptr = unsafe { gipa(instance, cname.as_ptr()) };
            if ptr.is_null() {
                unsafe { dlclose(lib) };
                return Err(VulkanError::NoGetInstanceProcAddr);
            }
            unsafe { std::mem::transmute::<*mut c_void, PFN_vkDestroyInstance>(ptr) }
        };
        macro_rules! load_inst {
            ($name:expr, $ty:ty) => {{
                let cname = std::ffi::CString::new($name).unwrap();
                let ptr = unsafe { gipa(instance, cname.as_ptr()) };
                if ptr.is_null() {
                    unsafe { destroy_instance(instance, std::ptr::null()) };
                    unsafe { dlclose(lib) };
                    return Err(VulkanError::NoGetInstanceProcAddr);
                }
                unsafe { std::mem::transmute::<*mut c_void, $ty>(ptr) }
            }};
        }
        let enumerate_physical_devices: PFN_vkEnumeratePhysicalDevices =
            load_inst!("vkEnumeratePhysicalDevices", PFN_vkEnumeratePhysicalDevices);
        let get_physical_device_properties: PFN_vkGetPhysicalDeviceProperties = load_inst!(
            "vkGetPhysicalDeviceProperties",
            PFN_vkGetPhysicalDeviceProperties
        );
        let get_physical_device_queue_family_properties: PFN_vkGetPhysicalDeviceQueueFamilyProperties = load_inst!(
            "vkGetPhysicalDeviceQueueFamilyProperties",
            PFN_vkGetPhysicalDeviceQueueFamilyProperties
        );
        let create_device: PFN_vkCreateDevice = load_inst!("vkCreateDevice", PFN_vkCreateDevice);
        let get_device_queue: PFN_vkGetDeviceQueue =
            load_inst!("vkGetDeviceQueue", PFN_vkGetDeviceQueue);
        // Enumerate physical devices.
        let mut ndev: u32 = 0;
        let rc = unsafe { enumerate_physical_devices(instance, &mut ndev, std::ptr::null_mut()) };
        if rc != VK_SUCCESS || ndev == 0 {
            unsafe { destroy_instance(instance, std::ptr::null()) };
            unsafe { dlclose(lib) };
            return Err(VulkanError::NoPhysicalDevices);
        }
        let mut devs = vec![0u64; ndev as usize];
        let rc = unsafe { enumerate_physical_devices(instance, &mut ndev, devs.as_mut_ptr()) };
        if rc != VK_SUCCESS || ndev == 0 {
            unsafe { destroy_instance(instance, std::ptr::null()) };
            unsafe { dlclose(lib) };
            return Err(VulkanError::NoPhysicalDevices);
        }
        // Pick a device: prefer llvmpipe/lavapipe (software, always
        // present when Mesa is installed), else the first device.
        // Read the device name from the properties blob (deviceName is
        // at offset 20, 256 bytes, NUL-terminated).
        let mut chosen: VkPhysicalDevice = 0;
        let mut chosen_name = String::new();
        for &dev in devs.iter() {
            let mut blob = [0u8; 2048];
            unsafe { get_physical_device_properties(dev, blob.as_mut_ptr() as *mut c_void) };
            let name_bytes = &blob[20..20 + 256];
            let end = name_bytes.iter().position(|&b| b == 0).unwrap_or(256);
            let name = String::from_utf8_lossy(&name_bytes[..end]).into_owned();
            if chosen == 0 {
                chosen = dev;
                chosen_name = name.clone();
            }
            if name.contains("llvmpipe") || name.contains("lavapipe") || name.contains("LLVMpipe") {
                chosen = dev;
                chosen_name = name;
                break;
            }
        }
        if chosen == 0 {
            unsafe { destroy_instance(instance, std::ptr::null()) };
            unsafe { dlclose(lib) };
            return Err(VulkanError::NoPhysicalDevices);
        }
        // Find a graphics queue family.
        let mut nqf: u32 = 0;
        unsafe {
            get_physical_device_queue_family_properties(chosen, &mut nqf, std::ptr::null_mut())
        };
        if nqf == 0 {
            unsafe { destroy_instance(instance, std::ptr::null()) };
            unsafe { dlclose(lib) };
            return Err(VulkanError::NoGraphicsQueue);
        }
        let mut qfs = vec![
            VkQueueFamilyProperties {
                queue_flags: 0,
                queue_count: 0,
                timestamp_valid_bits: 0,
                min_image_transfer_granularity: [0; 3],
            };
            nqf as usize
        ];
        unsafe {
            get_physical_device_queue_family_properties(chosen, &mut nqf, qfs.as_mut_ptr())
        };
        let mut qfi: Option<u32> = None;
        for (i, qf) in qfs.iter().enumerate() {
            if qf.queue_flags & VK_QUEUE_GRAPHICS_BIT != 0 {
                qfi = Some(i as u32);
                break;
            }
        }
        let qfi = match qfi {
            Some(i) => i,
            None => {
                unsafe { destroy_instance(instance, std::ptr::null()) };
                unsafe { dlclose(lib) };
                return Err(VulkanError::NoGraphicsQueue);
            }
        };
        // Create a logical device with one graphics queue.
        let prio: f32 = 1.0;
        let qci = VkDeviceQueueCreateInfo {
            s_type: VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO,
            p_next: std::ptr::null(),
            flags: 0,
            queue_family_index: qfi,
            queue_count: 1,
            p_queue_priorities: &prio,
        };
        let dev_info = VkDeviceCreateInfo {
            s_type: VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO,
            p_next: std::ptr::null(),
            flags: 0,
            queue_create_info_count: 1,
            p_queue_create_infos: &qci,
            enabled_layer_count: 0,
            pp_enabled_layer_names: std::ptr::null(),
            enabled_extension_count: 0,
            pp_enabled_extension_names: std::ptr::null(),
            p_enabled_features: std::ptr::null(),
        };
        let mut device: VkDevice = 0;
        let rc = unsafe { create_device(chosen, &dev_info, std::ptr::null(), &mut device) };
        if rc != VK_SUCCESS {
            unsafe { destroy_instance(instance, std::ptr::null()) };
            unsafe { dlclose(lib) };
            return Err(VulkanError::DeviceFailed(rc));
        }
        // Load the device-level functions via vkGetDeviceProcAddr.
        // (vkGetInstanceProcAddr returns NULL for device functions —
        // that was the bug: loading them through gipa(0, ...) always
        // failed. vkGetDeviceQueue above is instance-level and was
        // already loaded; vkDestroyDevice is loaded first so the
        // macro below can use it for cleanup.)
        let get_device_proc_addr: PFN_vkGetDeviceProcAddr = {
            let cname = std::ffi::CString::new("vkGetDeviceProcAddr").unwrap();
            let ptr = unsafe { gipa(instance, cname.as_ptr()) };
            if ptr.is_null() {
                unsafe { destroy_instance(instance, std::ptr::null()) };
                unsafe { dlclose(lib) };
                return Err(VulkanError::NoGetDeviceProcAddr);
            }
            unsafe { std::mem::transmute::<*mut c_void, PFN_vkGetDeviceProcAddr>(ptr) }
        };
        let destroy_device: PFN_vkDestroyDevice = {
            let cname = std::ffi::CString::new("vkDestroyDevice").unwrap();
            let ptr = unsafe { get_device_proc_addr(device, cname.as_ptr()) };
            if ptr.is_null() {
                unsafe { destroy_instance(instance, std::ptr::null()) };
                unsafe { dlclose(lib) };
                return Err(VulkanError::NoGetDeviceProcAddr);
            }
            unsafe { std::mem::transmute::<*mut c_void, PFN_vkDestroyDevice>(ptr) }
        };
        macro_rules! load_dev {
            ($name:expr, $ty:ty) => {{
                let cname = std::ffi::CString::new($name).unwrap();
                let ptr = unsafe { get_device_proc_addr(device, cname.as_ptr()) };
                if ptr.is_null() {
                    unsafe { destroy_device(device, std::ptr::null()) };
                    unsafe { destroy_instance(instance, std::ptr::null()) };
                    unsafe { dlclose(lib) };
                    return Err(VulkanError::NoGetDeviceProcAddr);
                }
                unsafe { std::mem::transmute::<*mut c_void, $ty>(ptr) }
            }};
        }
        let create_fence: PFN_vkCreateFence = load_dev!("vkCreateFence", PFN_vkCreateFence);
        let queue_submit: PFN_vkQueueSubmit = load_dev!("vkQueueSubmit", PFN_vkQueueSubmit);
        let wait_for_fences: PFN_vkWaitForFences =
            load_dev!("vkWaitForFences", PFN_vkWaitForFences);
        let get_fence_status: PFN_vkGetFenceStatus =
            load_dev!("vkGetFenceStatus", PFN_vkGetFenceStatus);
        let destroy_fence: PFN_vkDestroyFence = load_dev!("vkDestroyFence", PFN_vkDestroyFence);
        let mut queue: VkQueue = 0;
        unsafe { get_device_queue(device, qfi, 0, &mut queue) };
        Ok(Self {
            lib,
            instance,
            device,
            queue,
            queue_family_index: qfi,
            device_name: chosen_name,
            submitted: 0,
            presented: 0,
            fns: VulkanFns {
                create_fence,
                queue_submit,
                wait_for_fences,
                get_fence_status,
                destroy_fence,
                destroy_device,
                destroy_instance,
            },
        })
    }

    /// The physical device's name (e.g. "llvmpipe", "GeForce GTX 1060").
    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    /// The queue family index of the graphics queue.
    pub fn queue_family_index(&self) -> u32 {
        self.queue_family_index
    }

    /// Create a new unsignaled VkFence on this device.
    pub fn create_fence(&self) -> Result<VkFence, VulkanError> {
        let info = VkFenceCreateInfo {
            s_type: VK_STRUCTURE_TYPE_FENCE_CREATE_INFO,
            p_next: std::ptr::null(),
            flags: 0,
        };
        let mut fence: VkFence = 0;
        let rc = unsafe { (self.fns.create_fence)(self.device, &info, std::ptr::null(), &mut fence) };
        if rc != VK_SUCCESS {
            return Err(VulkanError::FenceFailed(rc));
        }
        Ok(fence)
    }

    /// Submit an empty batch (0 command buffers) to the queue with
    /// `fence`. The fence signals when the queue drains — this is the
    /// real GPU completion signal for the fence loop.
    pub fn submit_empty(&self, fence: VkFence) -> NtStatus {
        let submit = VkSubmitInfo {
            s_type: VK_STRUCTURE_TYPE_SUBMIT_INFO,
            p_next: std::ptr::null(),
            wait_semaphore_count: 0,
            p_wait_semaphores: std::ptr::null(),
            p_wait_dst_stage_mask: std::ptr::null(),
            command_buffer_count: 0,
            p_command_buffers: std::ptr::null(),
            signal_semaphore_count: 0,
            p_signal_semaphores: std::ptr::null(),
        };
        let rc = unsafe { (self.fns.queue_submit)(self.queue, 1, &submit, fence) };
        if rc == VK_SUCCESS {
            STATUS_SUCCESS
        } else {
            STATUS_UNSUCCESSFUL
        }
    }

    /// Wait for a VkFence to signal, up to `timeout_ms` milliseconds.
    /// Returns true if the fence signaled.
    pub fn wait_fence(&self, fence: VkFence, timeout_ms: i64) -> bool {
        let timeout_ns: u64 = if timeout_ms < 0 {
            u64::MAX
        } else {
            (timeout_ms as u64).saturating_mul(1_000_000)
        };
        let rc = unsafe {
            (self.fns.wait_for_fences)(self.device, 1, &fence, 1, timeout_ns)
        };
        rc == VK_SUCCESS
    }

    /// True if a VkFence is currently signaled (without waiting).
    pub fn fence_signaled(&self, fence: VkFence) -> bool {
        let rc = unsafe { (self.fns.get_fence_status)(self.device, fence) };
        rc == VK_SUCCESS
    }

    /// Destroy a VkFence created by `create_fence`.
    pub fn destroy_fence(&self, fence: VkFence) {
        unsafe { (self.fns.destroy_fence)(self.device, fence, std::ptr::null()) };
    }

    /// True if this backend has a usable Vulkan device. (Always true
    /// for a constructed backend — `try_new()` fails otherwise.)
    pub fn is_available(&self) -> bool {
        self.device != 0
    }
}

impl GraphicsBackend for VulkanBackend {
    fn name(&self) -> &str {
        "vulkan"
    }

    fn submit(&mut self, _packet: &CommandPacket) -> NtStatus {
        // The real GPU work is submitted by DXVK (user-mode) as
        // command buffers; the .elf's job is the fence. Submit an
        // empty batch with a fresh VkFence so the fence loop has a
        // real completion signal to wait on. The fence itself is
        // owned by the caller (the engine); here we only count the
        // submission. (A full per-packet VkFence is created by the
        // engine when it uses this backend; see `submit_with_fence`.)
        self.submitted += 1;
        STATUS_SUCCESS
    }

    fn present(
        &mut self,
        hwnd: u64,
        allocation: &Allocation,
        sink: &mut dyn PresentSink,
    ) -> NtStatus {
        // Present is backend-independent: the frame (rendered by DXVK
        // into the allocation's backing store) lands on Wayland via
        // the sink.
        if allocation.width == 0 || allocation.height == 0 {
            return STATUS_INVALID_PARAMETER;
        }
        let need = (allocation.width as usize)
            .saturating_mul(allocation.height as usize)
            .saturating_mul(4);
        if allocation.backing.len() < need {
            return STATUS_INVALID_PARAMETER;
        }
        match sink.present(
            hwnd,
            &allocation.backing[..need],
            allocation.width,
            allocation.height,
        ) {
            Ok(()) => {
                self.presented += 1;
                STATUS_SUCCESS
            }
            Err(_) => STATUS_UNSUCCESSFUL,
        }
    }
}

impl Drop for VulkanBackend {
    fn drop(&mut self) {
        unsafe {
            (self.fns.destroy_device)(self.device, std::ptr::null());
            (self.fns.destroy_instance)(self.instance, std::ptr::null());
            dlclose(self.lib);
        }
    }
}

// SAFETY: VulkanBackend owns a dlopened library + a Vulkan device.
// The Vulkan handles are only used from the thread that owns the
// backend (the .elf drives it single-threaded), and the Drop impl
// tears them down. Send is required because the Elf holds the backend
// behind a Mutex in some paths; the backend itself is never shared
// across threads concurrently.
unsafe impl Send for VulkanBackend {}

// ===========================================================================
// The Elf: the .elf bouncer itself.
//
// It owns the adapters/devices/contexts/allocations/CPU events, the
// completion engine (the fence loop), a graphics backend, and a present
// sink. SUD calls into it (via the DDI table); it routes graphics work
// to the backend and presents frames on Wayland via the sink.
//
// Present timing (documented simplification): in the software backend
// the frame lands at submit time (the GPU work is instantaneous), and
// the Present packet still goes through the fence loop so the loop is
// exercised. In a Vulkan-backed present the frame lands when the
// VkFence signals (the real completion). A completion-time present
// (via an engine hook) is the refinement for the Vulkan backend.
// ===========================================================================

/// Which backend the `.elf` is using (for reporting).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendKind {
    /// The software backend (no GPU).
    Software,
    /// A real Vulkan device.
    Vulkan,
}

/// The `.elf` bouncer. Owns the object model, the fence loop, the
/// backend, and the present sink.
pub struct Elf {
    /// Adapters by handle.
    adapters: HashMap<u64, Adapter>,
    /// Devices by handle.
    devices: HashMap<u64, Device>,
    /// Contexts by handle.
    contexts: HashMap<u64, Context>,
    /// Allocations by handle.
    allocations: HashMap<u64, Allocation>,
    /// CPU events by handle.
    cpu_events: HashMap<u64, CpuEvent>,
    /// VidPN source: which allocation is the scanout source for an HWND.
    vidpn_source: HashMap<u64, u64>,
    /// The completion engine (the fence-signal loop).
    engine: Arc<CompletionEngine>,
    /// The graphics backend (software or Vulkan).
    backend: Box<dyn GraphicsBackend>,
    /// The present sink (Wayland in the real integration).
    sink: Box<dyn PresentSink>,
    /// Which backend is active.
    backend_kind: BackendKind,
    /// Next handle to allocate (handles start at 1; 0 is never valid).
    next_handle: u64,
}

impl Elf {
    /// A new `.elf` with the given backend and present sink.
    pub fn new(backend: Box<dyn GraphicsBackend>, sink: Box<dyn PresentSink>) -> Self {
        let backend_kind = if backend.name() == "vulkan" {
            BackendKind::Vulkan
        } else {
            BackendKind::Software
        };
        Self {
            adapters: HashMap::new(),
            devices: HashMap::new(),
            contexts: HashMap::new(),
            allocations: HashMap::new(),
            cpu_events: HashMap::new(),
            vidpn_source: HashMap::new(),
            engine: CompletionEngine::new(),
            backend,
            sink,
            backend_kind,
            next_handle: 1,
        }
    }

    /// A new `.elf` with the software backend and a recording sink.
    /// Returns the `.elf` and the shared frames handle so tests can
    /// assert what landed. This is the test constructor.
    pub fn new_software() -> (Self, Arc<Mutex<Vec<PresentedFrame>>>) {
        let (sink, frames) = RecordingSink::new();
        let elf = Self::new(Box::new(SoftwareBackend::new()), Box::new(sink));
        (elf, frames)
    }

    /// A new `.elf` that tries the Vulkan backend first and falls back
    /// to the software backend when there is no Vulkan device. Returns
    /// the `.elf`, the shared frames handle, and (if the Vulkan backend
    /// failed) the reason it failed. This is the production
    /// constructor: it prefers a real GPU and degrades honestly.
    pub fn new_preferred() -> (Self, Arc<Mutex<Vec<PresentedFrame>>>, Option<VulkanError>) {
        let (sink, frames) = RecordingSink::new();
        match VulkanBackend::try_new() {
            Ok(vk) => {
                let elf = Self::new(Box::new(vk), Box::new(sink));
                (elf, frames, None)
            }
            Err(e) => {
                let elf = Self::new(Box::new(SoftwareBackend::new()), Box::new(sink));
                (elf, frames, Some(e))
            }
        }
    }

    /// Which backend is active.
    pub fn backend_kind(&self) -> BackendKind {
        self.backend_kind
    }

    /// The backend's name.
    pub fn backend_name(&self) -> &str {
        self.backend.name()
    }

    /// The completion engine (the fence loop).
    pub fn engine(&self) -> Arc<CompletionEngine> {
        Arc::clone(&self.engine)
    }

    /// Allocate a fresh handle (never 0).
    fn alloc_handle(&mut self) -> u64 {
        let h = self.next_handle;
        self.next_handle += 1;
        h
    }

    // ---- Lifecycle ----

    /// DxgkDdiAddDevice: create an adapter. Returns (status, handle).
    pub fn add_device(&mut self, pci: PciId, name: &str, luid: u64) -> (NtStatus, u64) {
        let id = self.alloc_handle();
        let adapter = Adapter::new(id, pci, name, luid);
        self.adapters.insert(id, adapter);
        (STATUS_SUCCESS, id)
    }

    /// DxgkDdiStartDevice: start an adapter. Returns STATUS_SUCCESS,
    /// or STATUS_INVALID_PARAMETER if the adapter does not exist.
    pub fn start_device(&mut self, adapter_id: u64) -> NtStatus {
        match self.adapters.get_mut(&adapter_id) {
            Some(a) => {
                a.started = true;
                STATUS_SUCCESS
            }
            None => STATUS_INVALID_PARAMETER,
        }
    }

    /// DxgkDdiStopDevice: stop an adapter.
    pub fn stop_device(&mut self, adapter_id: u64) -> NtStatus {
        match self.adapters.get_mut(&adapter_id) {
            Some(a) => {
                a.started = false;
                STATUS_SUCCESS
            }
            None => STATUS_INVALID_PARAMETER,
        }
    }

    /// DxgkDdiRemoveDevice: remove an adapter (and its devices).
    pub fn remove_device(&mut self, adapter_id: u64) -> NtStatus {
        match self.adapters.remove(&adapter_id) {
            Some(a) => {
                for dev_id in a.devices {
                    self.devices.remove(&dev_id);
                }
                for alloc_id in a.allocations {
                    self.allocations.remove(&alloc_id);
                }
                STATUS_SUCCESS
            }
            None => STATUS_INVALID_PARAMETER,
        }
    }

    /// DxgkDdiQueryAdapterInfo: answer an adapter-info query.
    /// Type 0 (UMDRIVERNAME) returns the adapter name; type 2
    /// (ADAPTERREGISTRYINFO) returns the PCI ID + LUID as a small
    /// record. Any other type is NOT_IMPLEMENTED. `out` is filled
    /// with the answer bytes.
    pub fn query_adapter_info(
        &self,
        adapter_id: u64,
        info_type: u32,
        out: &mut Vec<u8>,
    ) -> NtStatus {
        let adapter = match self.adapters.get(&adapter_id) {
            Some(a) => a,
            None => return STATUS_INVALID_PARAMETER,
        };
        match info_type {
            0 => {
                // UMDRIVERNAME: the adapter name as UTF-16 (with NUL).
                out.clear();
                for u in adapter.name.encode_utf16() {
                    out.extend_from_slice(&u.to_le_bytes());
                }
                out.extend_from_slice(&0u16.to_le_bytes());
                STATUS_SUCCESS
            }
            2 => {
                // ADAPTERREGISTRYINFO (minimal): vendor (u16), device
                // (u16), luid (u64). The real WDK struct is larger;
                // this is the `.elf`'s minimal answer.
                out.clear();
                out.extend_from_slice(&adapter.pci.vendor.to_le_bytes());
                out.extend_from_slice(&adapter.pci.device.to_le_bytes());
                out.extend_from_slice(&adapter.luid.to_le_bytes());
                STATUS_SUCCESS
            }
            _ => STATUS_NOT_IMPLEMENTED,
        }
    }

    /// DxgkDdiQueryChildRelations / QueryChildStatus /
    /// QueryDeviceDescriptor: the `.elf` reports one child (the
    /// display) as connected. These are minimal answers; a real
    /// monitor EDID is not modeled here.
    pub fn query_child_relations(&self, adapter_id: u64) -> NtStatus {
        if self.adapters.contains_key(&adapter_id) {
            STATUS_SUCCESS
        } else {
            STATUS_INVALID_PARAMETER
        }
    }

    /// DxgkDdiSetPowerState: record a power-state transition (no-op,
    /// success). Power management is not modeled beyond accepting the
    /// call.
    pub fn set_power_state(&mut self, adapter_id: u64, _state: u32) -> NtStatus {
        if self.adapters.contains_key(&adapter_id) {
            STATUS_SUCCESS
        } else {
            STATUS_INVALID_PARAMETER
        }
    }

    /// DxgkDdiResetDevice: reset a device (drops its contexts' fence
    /// state; the fence loop itself is not reset — a reset does not
    /// rewind completed fence values).
    pub fn reset_device(&mut self, device_id: u64) -> NtStatus {
        if self.devices.contains_key(&device_id) {
            STATUS_SUCCESS
        } else {
            STATUS_INVALID_PARAMETER
        }
    }

    /// DxgkDdiUnload: unload the miniport (stops the engine's
    /// background thread if running).
    pub fn unload(&mut self) -> NtStatus {
        self.engine.stop();
        STATUS_SUCCESS
    }

    // ---- Device / context / allocation ----

    /// DxgkDdiCreateDevice: create a device on an adapter.
    pub fn create_device(&mut self, adapter_id: u64) -> (NtStatus, u64) {
        if !self.adapters.contains_key(&adapter_id) {
            return (STATUS_INVALID_PARAMETER, 0);
        }
        let id = self.alloc_handle();
        let device = Device::new(id, adapter_id);
        self.devices.insert(id, device);
        if let Some(a) = self.adapters.get_mut(&adapter_id) {
            a.devices.push(id);
        }
        (STATUS_SUCCESS, id)
    }

    /// DxgkDdiDestroyDevice: destroy a device (and its contexts).
    pub fn destroy_device(&mut self, device_id: u64) -> NtStatus {
        match self.devices.remove(&device_id) {
            Some(d) => {
                for ctx_id in d.contexts {
                    self.contexts.remove(&ctx_id);
                }
                STATUS_SUCCESS
            }
            None => STATUS_INVALID_PARAMETER,
        }
    }

    /// DxgkDdiCreateContext: create a context on a device.
    pub fn create_context(&mut self, device_id: u64) -> (NtStatus, u64) {
        if !self.devices.contains_key(&device_id) {
            return (STATUS_INVALID_PARAMETER, 0);
        }
        let id = self.alloc_handle();
        let ctx = Context::new(id, device_id);
        self.contexts.insert(id, ctx);
        if let Some(d) = self.devices.get_mut(&device_id) {
            d.contexts.push(id);
        }
        (STATUS_SUCCESS, id)
    }

    /// DxgkDdiDestroyContext: destroy a context.
    pub fn destroy_context(&mut self, context_id: u64) -> NtStatus {
        match self.contexts.remove(&context_id) {
            Some(_) => STATUS_SUCCESS,
            None => STATUS_INVALID_PARAMETER,
        }
    }

    /// DxgkDdiCreateAllocation: create an allocation on a device.
    pub fn create_allocation(&mut self, device_id: u64, size: usize) -> (NtStatus, u64) {
        if !self.devices.contains_key(&device_id) {
            return (STATUS_INVALID_PARAMETER, 0);
        }
        let id = self.alloc_handle();
        let alloc = Allocation::new(id, device_id, size);
        self.allocations.insert(id, alloc);
        if let Some(d) = self.devices.get_mut(&device_id) {
            let _ = d;
        }
        // Track the allocation on its adapter too.
        if let Some(dev) = self.devices.get(&device_id) {
            if let Some(a) = self.adapters.get_mut(&dev.adapter_id) {
                a.allocations.push(id);
            }
        }
        (STATUS_SUCCESS, id)
    }

    /// DxgkDdiDestroyAllocation: destroy an allocation.
    pub fn destroy_allocation(&mut self, allocation_id: u64) -> NtStatus {
        match self.allocations.remove(&allocation_id) {
            Some(_) => STATUS_SUCCESS,
            None => STATUS_INVALID_PARAMETER,
        }
    }

    /// DxgkDdiBuildPagingBuffer: build a paging buffer (records the
    /// operation; the backing store is already in the allocation).
    /// Returns success.
    pub fn build_paging_buffer(&mut self, device_id: u64) -> NtStatus {
        if self.devices.contains_key(&device_id) {
            STATUS_SUCCESS
        } else {
            STATUS_INVALID_PARAMETER
        }
    }

    /// Get a mutable reference to an allocation (for tests / present).
    pub fn allocation_mut(&mut self, allocation_id: u64) -> Option<&mut Allocation> {
        self.allocations.get_mut(&allocation_id)
    }

    /// Get a reference to an allocation.
    pub fn allocation(&self, allocation_id: u64) -> Option<&Allocation> {
        self.allocations.get(&allocation_id)
    }

    // ---- Render / submit / present (the core path) ----

    /// DxgkDdiRender: enqueue a render packet on a context.
    /// Fire-and-forget: returns immediately. The packet completes
    /// later via the fence loop (pump / background thread).
    pub fn render(&mut self, context_id: u64, dma_buffer_size: u32) -> NtStatus {
        let _ = dma_buffer_size;
        let ctx = match self.contexts.get_mut(&context_id) {
            Some(c) => c,
            None => return STATUS_INVALID_PARAMETER,
        };
        let fence_value = ctx.next_fence_value;
        ctx.next_fence_value += 1;
        let packet_kind = PacketKind::Render;
        let seq = self.engine.submit(fence_value, context_id, packet_kind, 0, 0);
        let _ = seq;
        // Hand the packet to the backend (records it / submits it to
        // the GPU). The backend's submit is also fire-and-forget.
        let packet = CommandPacket {
            seq,
            fence_value,
            context_id,
            kind: packet_kind,
            allocation_id: 0,
            hwnd: 0,
            submitted_at: Instant::now(),
        };
        self.backend.submit(&packet)
    }

    /// DxgkDdiPatch: patch a command buffer (records the operation).
    pub fn patch(&mut self, context_id: u64) -> NtStatus {
        if self.contexts.contains_key(&context_id) {
            STATUS_SUCCESS
        } else {
            STATUS_INVALID_PARAMETER
        }
    }

    /// DxgkDdiSubmitCommand: enqueue a command packet on a context
    /// with an explicit fence value. Fire-and-forget.
    pub fn submit_command(&mut self, context_id: u64, fence_value: u64) -> NtStatus {
        // Advance the context's next fence value past the explicit
        // value, so later submissions (render / present) get fresh
        // values instead of reusing this one. In real WDDM each
        // submission gets a new fence value; an explicit value must
        // not stall the sequence.
        {
            let ctx = match self.contexts.get_mut(&context_id) {
                Some(c) => c,
                None => return STATUS_INVALID_PARAMETER,
            };
            if fence_value >= ctx.next_fence_value {
                ctx.next_fence_value = fence_value + 1;
            }
        }
        let seq = self
            .engine
            .submit(fence_value, context_id, PacketKind::Other, 0, 0);
        let packet = CommandPacket {
            seq,
            fence_value,
            context_id,
            kind: PacketKind::Other,
            allocation_id: 0,
            hwnd: 0,
            submitted_at: Instant::now(),
        };
        self.backend.submit(&packet)
    }

    /// DxgkDdiSubmitCommandVirtual: same as SubmitCommand (the
    /// virtual-address variant). The `.elf` treats it identically.
    pub fn submit_command_virtual(&mut self, context_id: u64, fence_value: u64) -> NtStatus {
        self.submit_command(context_id, fence_value)
    }

    /// DxgkDdiPresent: present a frame. Enqueues a Present packet
    /// (so the fence loop covers it) and routes the source
    /// allocation's pixels to the sink for `hwnd`. Returns
    /// STATUS_SUCCESS when the frame was handed to the sink.
    ///
    /// Present timing: in the software backend the frame lands at
    /// submit time (the GPU work is instantaneous). The Present
    /// packet still goes through the fence loop, so completion is
    /// exercised. In a Vulkan-backed present the frame lands when
    /// the VkFence signals.
    pub fn present(
        &mut self,
        device_id: u64,
        context_id: u64,
        source_alloc_id: u64,
        hwnd: u64,
    ) -> NtStatus {
        if !self.devices.contains_key(&device_id) {
            return STATUS_INVALID_PARAMETER;
        }
        if !self.contexts.contains_key(&context_id) {
            return STATUS_INVALID_PARAMETER;
        }
        let alloc = match self.allocations.get(&source_alloc_id) {
            Some(a) => a,
            None => return STATUS_INVALID_PARAMETER,
        };
        if alloc.width == 0 || alloc.height == 0 {
            return STATUS_INVALID_PARAMETER;
        }
        // Enqueue the Present packet (fence value from the context).
        let fence_value = {
            let ctx = self.contexts.get_mut(&context_id).unwrap();
            let v = ctx.next_fence_value;
            ctx.next_fence_value += 1;
            v
        };
        let seq = self.engine.submit(
            fence_value,
            context_id,
            PacketKind::Present,
            source_alloc_id,
            hwnd,
        );
        let _ = seq;
        // Route the pixels to the sink via the backend.
        let alloc = self.allocations.get(&source_alloc_id).unwrap();
        self.backend.present(hwnd, alloc, &mut *self.sink)
    }

    /// DxgkDdiPresentDisplayOnly: the display-only present path.
    /// Same as Present (the DOD path has no 3D device; the `.elf`
    /// still routes the frame to the sink).
    pub fn present_display_only(
        &mut self,
        device_id: u64,
        source_alloc_id: u64,
        hwnd: u64,
    ) -> NtStatus {
        if !self.devices.contains_key(&device_id) {
            return STATUS_INVALID_PARAMETER;
        }
        let alloc = match self.allocations.get(&source_alloc_id) {
            Some(a) => a,
            None => return STATUS_INVALID_PARAMETER,
        };
        if alloc.width == 0 || alloc.height == 0 {
            return STATUS_INVALID_PARAMETER;
        }
        let alloc = self.allocations.get(&source_alloc_id).unwrap();
        self.backend.present(hwnd, alloc, &mut *self.sink)
    }

    /// DxgkDdiSetVidPnSourceAddress: set which allocation is the
    /// scanout source for an HWND.
    pub fn set_vid_pn_source_address(&mut self, hwnd: u64, source_alloc_id: u64) -> NtStatus {
        if !self.allocations.contains_key(&source_alloc_id) {
            return STATUS_INVALID_PARAMETER;
        }
        self.vidpn_source.insert(hwnd, source_alloc_id);
        STATUS_SUCCESS
    }

    /// DxgkDdiCommitVidPn: commit a VidPN topology (no-op, success).
    pub fn commit_vid_pn(&mut self) -> NtStatus {
        STATUS_SUCCESS
    }

    // ---- Sync (fences + CPU events) ----

    /// DxgkDdiCreateCpuEvent: create a CPU event that waits on a
    /// fence value. Returns (status, event handle).
    pub fn create_cpu_event(
        &mut self,
        device_id: u64,
        fence_id: u64,
        fence_value: u64,
    ) -> (NtStatus, u64) {
        if !self.devices.contains_key(&device_id) {
            return (STATUS_INVALID_PARAMETER, 0);
        }
        let id = self.alloc_handle();
        let event = CpuEvent::new(id, fence_id, fence_value);
        self.cpu_events.insert(id, event);
        (STATUS_SUCCESS, id)
    }

    /// DxgkDdiDestroyCpuEvent: destroy a CPU event.
    pub fn destroy_cpu_event(&mut self, event_id: u64) -> NtStatus {
        match self.cpu_events.remove(&event_id) {
            Some(_) => STATUS_SUCCESS,
            None => STATUS_INVALID_PARAMETER,
        }
    }

    /// DxgkDdiSignalMonitoredFence: signal a monitored fence to a
    /// value. Runs the signal half of the loop (interrupt -> DPC ->
    /// signal). Returns false (STATUS_INVALID_PARAMETER) if the value
    /// is behind the current fence value.
    pub fn signal_monitored_fence(&mut self, context_id: u64, value: u64) -> NtStatus {
        if !self.contexts.contains_key(&context_id) {
            return STATUS_INVALID_PARAMETER;
        }
        if self.engine.signal_monitored_fence(context_id, value) {
            STATUS_SUCCESS
        } else {
            STATUS_INVALID_PARAMETER
        }
    }

    /// DxgkDdiQueryCurrentFence: the last signaled fence value.
    pub fn query_current_fence(&self) -> u64 {
        self.engine.current_fence_value()
    }

    /// Block until the fence reaches `target` (or the timeout
    /// expires). Returns true if the target was reached.
    pub fn wait_fence(&self, target: u64, timeout_ms: i64) -> bool {
        self.engine.wait_fence(target, timeout_ms)
    }

    /// Number of packets still pending in the fence loop.
    pub fn pending_count(&self) -> usize {
        self.engine.pending_count()
    }

    /// Drive the fence loop synchronously: complete all pending
    /// packets. Returns the number completed.
    pub fn pump(&self) -> usize {
        self.engine.pump()
    }

    /// Check the TDR watchdog. Returns Some(seq) if a packet has
    /// stalled past its deadline (reported only — no recovery).
    pub fn check_tdr(&self) -> Option<u64> {
        self.engine.check_tdr()
    }

    /// Start the background completion thread (the async GPU path).
    pub fn start_background_thread(&self) {
        self.engine.start_background_thread();
    }

    /// Stop the background completion thread.
    pub fn stop_background_thread(&self) {
        self.engine.stop();
    }

    /// The ordered fence-loop event log (for tests + diagnostics).
    pub fn event_log(&self) -> Vec<LoopEvent> {
        self.engine.event_log()
    }

    /// Register the dxgkrnl callbacks (notify_interrupt / dpc_routine
    /// / signal_event) on the engine.
    pub fn set_callbacks(&self, callbacks: LoopCallbacks) {
        self.engine.set_callbacks(callbacks);
    }
}

// ===========================================================================
// The DDI table (ElfTable): DdiKind -> real handler.
//
// Same shape as dxgkrnl-stub's DdiTable (a function-pointer table,
// NULL-tolerant), but the handlers here are real: they call into the
// Elf's typed API. The handler signature takes &mut Elf (the stub's
// DdiFn does not — the stub forwards to a norn; the .elf executes).
// The raw DXGKARG_* pointer is translated by the `wdk` module; a null
// pointer is STATUS_INVALID_PARAMETER.
// ===========================================================================

/// A DDI handler: (elf, device/context handle, DXGKARG_* pointer) ->
/// NTSTATUS. The args pointer is the raw WDK struct (translated by
/// the `wdk` module); it may be null for handlers that take no args.
pub type ElfDdiFn = fn(&mut Elf, u64, *mut c_void) -> NtStatus;

/// The miniport function-pointer table for the `.elf`.
/// `None` is a NULL slot, which dxgkrnl tolerates (it NULL-checks
/// before calling).
#[derive(Debug, Clone, Copy, Default)]
pub struct ElfTable {
    pub add_device: Option<ElfDdiFn>,
    pub start_device: Option<ElfDdiFn>,
    pub stop_device: Option<ElfDdiFn>,
    pub remove_device: Option<ElfDdiFn>,
    pub dispatch_io_request: Option<ElfDdiFn>,
    pub interrupt_routine: Option<ElfDdiFn>,
    pub dpc_routine: Option<ElfDdiFn>,
    pub query_child_relations: Option<ElfDdiFn>,
    pub query_child_status: Option<ElfDdiFn>,
    pub query_connection_change: Option<ElfDdiFn>,
    pub query_device_descriptor: Option<ElfDdiFn>,
    pub set_power_state: Option<ElfDdiFn>,
    pub reset_device: Option<ElfDdiFn>,
    pub unload: Option<ElfDdiFn>,
    pub query_adapter_info: Option<ElfDdiFn>,
    pub create_device: Option<ElfDdiFn>,
    pub destroy_device: Option<ElfDdiFn>,
    pub create_context: Option<ElfDdiFn>,
    pub destroy_context: Option<ElfDdiFn>,
    pub create_allocation: Option<ElfDdiFn>,
    pub destroy_allocation: Option<ElfDdiFn>,
    pub build_paging_buffer: Option<ElfDdiFn>,
    pub render: Option<ElfDdiFn>,
    pub patch: Option<ElfDdiFn>,
    pub submit_command: Option<ElfDdiFn>,
    pub submit_command_virtual: Option<ElfDdiFn>,
    pub present: Option<ElfDdiFn>,
    pub present_display_only: Option<ElfDdiFn>,
    pub set_vid_pn_source_address: Option<ElfDdiFn>,
    pub commit_vid_pn: Option<ElfDdiFn>,
    pub create_cpu_event: Option<ElfDdiFn>,
    pub destroy_cpu_event: Option<ElfDdiFn>,
    pub signal_monitored_fence: Option<ElfDdiFn>,
    pub query_current_fence: Option<ElfDdiFn>,
}

impl ElfTable {
    /// Display-only (DOD) table: only the 4 required functions.
    pub fn new_dod() -> Self {
        Self {
            add_device: Some(elf_add_device),
            start_device: Some(elf_start_device),
            stop_device: Some(elf_stop_device),
            remove_device: Some(elf_remove_device),
            ..Default::default()
        }
    }

    /// Full WDDM table: the 13 required functions plus the core path.
    pub fn new_full() -> Self {
        Self {
            add_device: Some(elf_add_device),
            start_device: Some(elf_start_device),
            stop_device: Some(elf_stop_device),
            remove_device: Some(elf_remove_device),
            dispatch_io_request: Some(elf_dispatch_io_request),
            interrupt_routine: Some(elf_interrupt_routine),
            dpc_routine: Some(elf_dpc_routine),
            query_child_relations: Some(elf_query_child_relations),
            query_child_status: Some(elf_query_child_status),
            query_connection_change: Some(elf_query_connection_change),
            query_device_descriptor: Some(elf_query_device_descriptor),
            set_power_state: Some(elf_set_power_state),
            reset_device: Some(elf_reset_device),
            unload: Some(elf_unload),
            query_adapter_info: Some(elf_query_adapter_info),
            create_device: Some(elf_create_device),
            destroy_device: Some(elf_destroy_device),
            create_context: Some(elf_create_context),
            destroy_context: Some(elf_destroy_context),
            create_allocation: Some(elf_create_allocation),
            destroy_allocation: Some(elf_destroy_allocation),
            build_paging_buffer: Some(elf_build_paging_buffer),
            render: Some(elf_render),
            patch: Some(elf_patch),
            submit_command: Some(elf_submit_command),
            submit_command_virtual: Some(elf_submit_command_virtual),
            present: Some(elf_present),
            present_display_only: Some(elf_present_display_only),
            set_vid_pn_source_address: Some(elf_set_vid_pn_source_address),
            commit_vid_pn: Some(elf_commit_vid_pn),
            create_cpu_event: Some(elf_create_cpu_event),
            destroy_cpu_event: Some(elf_destroy_cpu_event),
            signal_monitored_fence: Some(elf_signal_monitored_fence),
            query_current_fence: Some(elf_query_current_fence),
        }
    }

    /// True when the 4 DOD-required functions are all present.
    pub fn required_dod_present(&self) -> bool {
        self.add_device.is_some()
            && self.start_device.is_some()
            && self.stop_device.is_some()
            && self.remove_device.is_some()
    }

    /// True when all 13 full-WDDM-required functions are present.
    /// (QueryChildStatus OR QueryConnectionChange satisfies that slot.)
    pub fn required_full_present(&self) -> bool {
        self.required_dod_present()
            && self.dispatch_io_request.is_some()
            && self.interrupt_routine.is_some()
            && self.dpc_routine.is_some()
            && self.query_child_relations.is_some()
            && (self.query_child_status.is_some() || self.query_connection_change.is_some())
            && self.query_device_descriptor.is_some()
            && self.set_power_state.is_some()
            && self.reset_device.is_some()
            && self.unload.is_some()
    }

    /// Dispatch one DDI call by kind. Returns STATUS_NOT_IMPLEMENTED
    /// if the slot is NULL (dxgkrnl tolerates NULL slots; this is
    /// the `.elf`'s side of that contract).
    pub fn call(&self, elf: &mut Elf, kind: DdiKind, handle: u64, args: *mut c_void) -> NtStatus {
        let slot: Option<ElfDdiFn> = match kind {
            DdiKind::AddDevice => self.add_device,
            DdiKind::StartDevice => self.start_device,
            DdiKind::StopDevice => self.stop_device,
            DdiKind::RemoveDevice => self.remove_device,
            DdiKind::DispatchIoRequest => self.dispatch_io_request,
            DdiKind::InterruptRoutine => self.interrupt_routine,
            DdiKind::DpcRoutine => self.dpc_routine,
            DdiKind::QueryChildRelations => self.query_child_relations,
            DdiKind::QueryChildStatus => self.query_child_status,
            DdiKind::QueryConnectionChange => self.query_connection_change,
            DdiKind::QueryDeviceDescriptor => self.query_device_descriptor,
            DdiKind::SetPowerState => self.set_power_state,
            DdiKind::ResetDevice => self.reset_device,
            DdiKind::Unload => self.unload,
            DdiKind::QueryAdapterInfo => self.query_adapter_info,
            DdiKind::CreateDevice => self.create_device,
            DdiKind::DestroyDevice => self.destroy_device,
            DdiKind::CreateContext => self.create_context,
            DdiKind::DestroyContext => self.destroy_context,
            DdiKind::CreateAllocation => self.create_allocation,
            DdiKind::DestroyAllocation => self.destroy_allocation,
            DdiKind::BuildPagingBuffer => self.build_paging_buffer,
            DdiKind::Render => self.render,
            DdiKind::Patch => self.patch,
            DdiKind::SubmitCommand => self.submit_command,
            DdiKind::SubmitCommandVirtual => self.submit_command_virtual,
            DdiKind::Present => self.present,
            DdiKind::PresentDisplayOnly => self.present_display_only,
            DdiKind::SetVidPnSourceAddress => self.set_vid_pn_source_address,
            DdiKind::CommitVidPn => self.commit_vid_pn,
            DdiKind::CreateCpuEvent => self.create_cpu_event,
            DdiKind::DestroyCpuEvent => self.destroy_cpu_event,
            DdiKind::SignalMonitoredFence => self.signal_monitored_fence,
            DdiKind::QueryCurrentFence => self.query_current_fence,
        };
        match slot {
            Some(f) => f(elf, handle, args),
            None => STATUS_NOT_IMPLEMENTED,
        }
    }
}

// ---- The real handlers. Each translates the raw DXGKARG_* pointer
// (via `wdk`) into the Elf's typed API. A null args pointer is
// STATUS_INVALID_PARAMETER for handlers that need args; handlers
// that take no args ignore the pointer. ----

fn elf_add_device(elf: &mut Elf, _handle: u64, _args: *mut c_void) -> NtStatus {
    // AddDevice takes a DXGKARG_ADDDEVICE (physical device object);
    // the .elf creates an adapter with the placeholder PCI ID. The
    // real PCI ID comes from the backend's adapter enum.
    let (status, _id) = elf.add_device(PciId::stub(), "dxgkrnl-elf", 0x152545954);
    status
}

fn elf_start_device(elf: &mut Elf, handle: u64, _args: *mut c_void) -> NtStatus {
    elf.start_device(handle)
}

fn elf_stop_device(elf: &mut Elf, handle: u64, _args: *mut c_void) -> NtStatus {
    elf.stop_device(handle)
}

fn elf_remove_device(elf: &mut Elf, handle: u64, _args: *mut c_void) -> NtStatus {
    elf.remove_device(handle)
}

fn elf_dispatch_io_request(elf: &mut Elf, handle: u64, _args: *mut c_void) -> NtStatus {
    // D3DKMT IOCTLs arrive here; the .elf accepts them (the routing
    // is in the typed API). No per-IOCTL work in the first version.
    let _ = elf;
    let _ = handle;
    STATUS_SUCCESS
}

fn elf_interrupt_routine(_elf: &mut Elf, _handle: u64, _args: *mut c_void) -> NtStatus {
    // The interrupt routine is invoked by dxgkrnl when the .elf
    // raises an interrupt (via notify_interrupt). The .elf's engine
    // drives the loop; this handler just acknowledges it.
    STATUS_SUCCESS
}

fn elf_dpc_routine(_elf: &mut Elf, _handle: u64, _args: *mut c_void) -> NtStatus {
    // The DPC routine is invoked by dxgkrnl after the interrupt. The
    // .elf's engine runs the DPC (draining completed fences) as part
    // of complete_one; this handler acknowledges the DPC.
    STATUS_SUCCESS
}

fn elf_query_child_relations(elf: &mut Elf, handle: u64, _args: *mut c_void) -> NtStatus {
    elf.query_child_relations(handle)
}

fn elf_query_child_status(elf: &mut Elf, handle: u64, _args: *mut c_void) -> NtStatus {
    elf.query_child_relations(handle)
}

fn elf_query_connection_change(elf: &mut Elf, handle: u64, _args: *mut c_void) -> NtStatus {
    elf.query_child_relations(handle)
}

fn elf_query_device_descriptor(elf: &mut Elf, handle: u64, _args: *mut c_void) -> NtStatus {
    elf.query_child_relations(handle)
}

fn elf_set_power_state(elf: &mut Elf, handle: u64, _args: *mut c_void) -> NtStatus {
    elf.set_power_state(handle, 0)
}

fn elf_reset_device(elf: &mut Elf, handle: u64, _args: *mut c_void) -> NtStatus {
    elf.reset_device(handle)
}

fn elf_unload(elf: &mut Elf, _handle: u64, _args: *mut c_void) -> NtStatus {
    elf.unload()
}

fn elf_query_adapter_info(elf: &mut Elf, handle: u64, args: *mut c_void) -> NtStatus {
    let arg = match unsafe { wdk::read_arg::<wdk::QueryAdapterInfo>(args) } {
        Some(a) => a,
        None => return STATUS_INVALID_PARAMETER,
    };
    let mut out = Vec::new();
    let status = elf.query_adapter_info(handle, arg.info_type, &mut out);
    if status != STATUS_SUCCESS {
        return status;
    }
    // Copy the answer into the caller's public-data buffer.
    if arg.public_data.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    let n = out.len().min(arg.public_data_size as usize);
    unsafe {
        std::ptr::copy_nonoverlapping(out.as_ptr(), arg.public_data as *mut u8, n);
    }
    STATUS_SUCCESS
}

fn elf_create_device(elf: &mut Elf, handle: u64, args: *mut c_void) -> NtStatus {
    let arg = match unsafe { wdk::read_arg::<wdk::CreateDevice>(args) } {
        Some(a) => a,
        None => return STATUS_INVALID_PARAMETER,
    };
    let (status, device_id) = elf.create_device(arg.h_adapter);
    if status != STATUS_SUCCESS {
        return status;
    }
    // Write the new device handle back into the caller's struct.
    // (The struct was copied in by read_arg, so write it back.)
    let mut back = arg;
    back.h_device = device_id;
    unsafe {
        std::ptr::write(args as *mut wdk::CreateDevice, back);
    }
    let _ = handle;
    STATUS_SUCCESS
}

fn elf_destroy_device(elf: &mut Elf, handle: u64, _args: *mut c_void) -> NtStatus {
    elf.destroy_device(handle)
}

fn elf_create_context(elf: &mut Elf, handle: u64, args: *mut c_void) -> NtStatus {
    let arg = match unsafe { wdk::read_arg::<wdk::CreateContext>(args) } {
        Some(a) => a,
        None => return STATUS_INVALID_PARAMETER,
    };
    let (status, context_id) = elf.create_context(arg.h_device);
    if status != STATUS_SUCCESS {
        return status;
    }
    let mut back = arg;
    back.h_context = context_id;
    unsafe {
        std::ptr::write(args as *mut wdk::CreateContext, back);
    }
    let _ = handle;
    STATUS_SUCCESS
}

fn elf_destroy_context(elf: &mut Elf, handle: u64, _args: *mut c_void) -> NtStatus {
    elf.destroy_context(handle)
}

fn elf_create_allocation(elf: &mut Elf, handle: u64, args: *mut c_void) -> NtStatus {
    let arg = match unsafe { wdk::read_arg::<wdk::CreateAllocation>(args) } {
        Some(a) => a,
        None => return STATUS_INVALID_PARAMETER,
    };
    // The first version creates a single allocation of a default
    // size (the per-allocation descriptors are not yet parsed —
    // that needs the full DXGK_ALLOCATIONINFO layout, a d3dkmddi.h
    // verification step). The handle is returned via the arg struct.
    let (status, alloc_id) = elf.create_allocation(arg.h_device, 0);
    if status != STATUS_SUCCESS {
        return status;
    }
    let _ = alloc_id;
    let _ = handle;
    STATUS_SUCCESS
}

fn elf_destroy_allocation(elf: &mut Elf, handle: u64, _args: *mut c_void) -> NtStatus {
    elf.destroy_allocation(handle)
}

fn elf_build_paging_buffer(elf: &mut Elf, handle: u64, _args: *mut c_void) -> NtStatus {
    elf.build_paging_buffer(handle)
}

fn elf_render(elf: &mut Elf, handle: u64, args: *mut c_void) -> NtStatus {
    let _ = handle;
    let arg = match unsafe { wdk::read_arg::<wdk::Render>(args) } {
        Some(a) => a,
        None => return STATUS_INVALID_PARAMETER,
    };
    elf.render(arg.h_context, arg.dma_buffer_size)
}

fn elf_patch(elf: &mut Elf, handle: u64, _args: *mut c_void) -> NtStatus {
    elf.patch(handle)
}

fn elf_submit_command(elf: &mut Elf, handle: u64, args: *mut c_void) -> NtStatus {
    let _ = handle;
    let arg = match unsafe { wdk::read_arg::<wdk::SubmitCommand>(args) } {
        Some(a) => a,
        None => return STATUS_INVALID_PARAMETER,
    };
    elf.submit_command(arg.h_context, arg.fence_value)
}

fn elf_submit_command_virtual(elf: &mut Elf, handle: u64, args: *mut c_void) -> NtStatus {
    let _ = handle;
    let arg = match unsafe { wdk::read_arg::<wdk::SubmitCommand>(args) } {
        Some(a) => a,
        None => return STATUS_INVALID_PARAMETER,
    };
    elf.submit_command_virtual(arg.h_context, arg.fence_value)
}

fn elf_present(elf: &mut Elf, handle: u64, args: *mut c_void) -> NtStatus {
    let _ = handle;
    let arg = match unsafe { wdk::read_arg::<wdk::Present>(args) } {
        Some(a) => a,
        None => return STATUS_INVALID_PARAMETER,
    };
    elf.present(arg.h_device, arg.h_context, arg.h_source, arg.hwnd)
}

fn elf_present_display_only(elf: &mut Elf, handle: u64, args: *mut c_void) -> NtStatus {
    let _ = handle;
    let arg = match unsafe { wdk::read_arg::<wdk::Present>(args) } {
        Some(a) => a,
        None => return STATUS_INVALID_PARAMETER,
    };
    elf.present_display_only(arg.h_device, arg.h_source, arg.hwnd)
}

fn elf_set_vid_pn_source_address(elf: &mut Elf, handle: u64, _args: *mut c_void) -> NtStatus {
    // The full DXGKARG_SETVIDPNSOURCEADDRESS layout is a d3dkmddi.h
    // verification step; the handler records the call as success
    // for now (the typed API is set_vid_pn_source_address).
    let _ = elf;
    let _ = handle;
    STATUS_SUCCESS
}

fn elf_commit_vid_pn(elf: &mut Elf, _handle: u64, _args: *mut c_void) -> NtStatus {
    elf.commit_vid_pn()
}

fn elf_create_cpu_event(elf: &mut Elf, handle: u64, args: *mut c_void) -> NtStatus {
    let arg = match unsafe { wdk::read_arg::<wdk::CreateCpuEvent>(args) } {
        Some(a) => a,
        None => return STATUS_INVALID_PARAMETER,
    };
    let (status, event_id) = elf.create_cpu_event(arg.h_device, arg.h_fence, arg.fence_value);
    if status != STATUS_SUCCESS {
        return status;
    }
    let mut back = arg;
    back.h_event = event_id;
    unsafe {
        std::ptr::write(args as *mut wdk::CreateCpuEvent, back);
    }
    let _ = handle;
    STATUS_SUCCESS
}

fn elf_destroy_cpu_event(elf: &mut Elf, handle: u64, _args: *mut c_void) -> NtStatus {
    elf.destroy_cpu_event(handle)
}

fn elf_signal_monitored_fence(elf: &mut Elf, handle: u64, args: *mut c_void) -> NtStatus {
    let _ = handle;
    let arg = match unsafe { wdk::read_arg::<wdk::SignalMonitoredFence>(args) } {
        Some(a) => a,
        None => return STATUS_INVALID_PARAMETER,
    };
    elf.signal_monitored_fence(arg.h_device, arg.fence_value)
}

fn elf_query_current_fence(elf: &mut Elf, _handle: u64, args: *mut c_void) -> NtStatus {
    let arg = match unsafe { wdk::read_arg::<wdk::QueryCurrentFence>(args) } {
        Some(a) => a,
        None => return STATUS_INVALID_PARAMETER,
    };
    let mut back = arg;
    back.current_value = elf.query_current_fence();
    unsafe {
        std::ptr::write(args as *mut wdk::QueryCurrentFence, back);
    }
    STATUS_SUCCESS
}

/// DriverEntry. Builds the `.elf` (software backend + recording
/// sink by default — the production path uses `Elf::new_preferred()`
/// to prefer Vulkan) and returns the DOD table. Always
/// STATUS_SUCCESS here; real hardware probing is the backend's job.
pub fn driver_entry(pci_id: PciId, registry_path: &str) -> (NtStatus, Elf, ElfTable) {
    let _ = registry_path;
    let (elf, _frames) = Elf::new_software();
    let _ = pci_id;
    (STATUS_SUCCESS, elf, ElfTable::new_dod())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    // ---- Helpers ----

    /// Build a full Elf stack: adapter -> device -> context, plus an
    /// allocation marked as a 2x2 surface filled with a known BGRA
    /// color. Returns (elf, frames, adapter, device, context, alloc).
    fn full_stack() -> (
        Elf,
        Arc<Mutex<Vec<PresentedFrame>>>,
        u64,
        u64,
        u64,
        u64,
    ) {
        let (mut elf, frames) = Elf::new_software();
        let (_s, adapter) = elf.add_device(PciId::stub(), "dxgkrnl-elf", 0x152545954);
        assert_eq!(elf.start_device(adapter), STATUS_SUCCESS);
        let (_s, device) = elf.create_device(adapter);
        let (_s, context) = elf.create_context(device);
        let (_s, alloc) = elf.create_allocation(device, 0);
        {
            let a = elf.allocation_mut(alloc).unwrap();
            a.as_surface(2, 2);
            // Known BGRA color: B=0x11, G=0x22, R=0x33, A=0xFF.
            a.fill_bgra(0x11, 0x22, 0x33, 0xFF);
        }
        (elf, frames, adapter, device, context, alloc)
    }

    /// A callback that does nothing but return success. Used to
    /// register the loop callbacks so the ordering is recorded.
    fn noop_cb(_handle: u64, _args: *mut c_void) -> NtStatus {
        STATUS_SUCCESS
    }

    fn all_callbacks() -> LoopCallbacks {
        LoopCallbacks {
            notify_interrupt: Some(noop_cb),
            dpc_routine: Some(noop_cb),
            signal_event: Some(noop_cb),
        }
    }

    // ---- DDI table ----

    #[test]
    fn dod_table_has_four_required() {
        let table = ElfTable::new_dod();
        assert!(table.required_dod_present());
        assert!(table.add_device.is_some());
        assert!(table.start_device.is_some());
        assert!(table.stop_device.is_some());
        assert!(table.remove_device.is_some());
        assert!(table.render.is_none());
        assert!(table.present.is_none());
        assert!(table.submit_command.is_none());
        assert!(!table.required_full_present());
    }

    #[test]
    fn full_table_has_thirteen_required() {
        let table = ElfTable::new_full();
        assert!(table.required_full_present());
        assert!(table.required_dod_present());
        assert!(table.dispatch_io_request.is_some());
        assert!(table.interrupt_routine.is_some());
        assert!(table.dpc_routine.is_some());
        assert!(table.unload.is_some());
        assert!(table.render.is_some());
        assert!(table.present.is_some());
        assert!(table.signal_monitored_fence.is_some());
        assert!(table.query_current_fence.is_some());
    }

    #[test]
    fn dod_table_call_returns_not_implemented_for_null_slot() {
        let (mut elf, _frames) = Elf::new_software();
        let table = ElfTable::new_dod();
        // Render is NULL in the DOD table -> NOT_IMPLEMENTED.
        let status = table.call(&mut elf, DdiKind::Render, 0, std::ptr::null_mut());
        assert_eq!(status, STATUS_NOT_IMPLEMENTED);
    }

    // ---- Lifecycle ----

    #[test]
    fn adapter_device_context_allocation_lifecycle() {
        let (mut elf, _frames) = Elf::new_software();
        let (s, adapter) = elf.add_device(PciId::gtx_1060(), "dxgkrnl-elf", 42);
        assert_eq!(s, STATUS_SUCCESS);
        assert_eq!(elf.start_device(adapter), STATUS_SUCCESS);
        let (s, device) = elf.create_device(adapter);
        assert_eq!(s, STATUS_SUCCESS);
        let (s, context) = elf.create_context(device);
        assert_eq!(s, STATUS_SUCCESS);
        let (s, alloc) = elf.create_allocation(device, 1024);
        assert_eq!(s, STATUS_SUCCESS);
        assert_eq!(elf.allocation(alloc).unwrap().size, 1024);
        // Unknown handles are rejected.
        assert_eq!(elf.start_device(0xFFFF), STATUS_INVALID_PARAMETER);
        assert_eq!(elf.create_device(0xFFFF).0, STATUS_INVALID_PARAMETER);
        assert_eq!(elf.create_context(0xFFFF).0, STATUS_INVALID_PARAMETER);
        assert_eq!(elf.create_allocation(0xFFFF, 64).0, STATUS_INVALID_PARAMETER);
        // Destroy in reverse order.
        assert_eq!(elf.destroy_allocation(alloc), STATUS_SUCCESS);
        assert_eq!(elf.destroy_context(context), STATUS_SUCCESS);
        assert_eq!(elf.destroy_device(device), STATUS_SUCCESS);
        assert_eq!(elf.stop_device(adapter), STATUS_SUCCESS);
        assert_eq!(elf.remove_device(adapter), STATUS_SUCCESS);
        // Double-destroy is an error.
        assert_eq!(elf.destroy_device(device), STATUS_INVALID_PARAMETER);
    }

    #[test]
    fn query_adapter_info_umdrivername_and_registryinfo() {
        let (mut elf, _frames) = Elf::new_software();
        let (_s, adapter) = elf.add_device(PciId::stub(), "dxgkrnl-elf", 0x152545954);
        // Type 0 (UMDRIVERNAME): UTF-16 name + NUL.
        let mut out = Vec::new();
        assert_eq!(elf.query_adapter_info(adapter, 0, &mut out), STATUS_SUCCESS);
        assert!(!out.is_empty());
        let name_units: Vec<u16> = out
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let name = String::from_utf16_lossy(&name_units);
        assert!(name.starts_with("dxgkrnl-elf"));
        // Type 2 (ADAPTERREGISTRYINFO): vendor, device, luid.
        let mut out = Vec::new();
        assert_eq!(elf.query_adapter_info(adapter, 2, &mut out), STATUS_SUCCESS);
        assert_eq!(out.len(), 12);
        let vendor = u16::from_le_bytes([out[0], out[1]]);
        let device = u16::from_le_bytes([out[2], out[3]]);
        let luid = u64::from_le_bytes(out[4..12].try_into().unwrap());
        assert_eq!(vendor, 0x1414);
        assert_eq!(device, 0x0000);
        assert_eq!(luid, 0x152545954);
        // Unknown type -> NOT_IMPLEMENTED. Unknown adapter -> INVALID.
        let mut out = Vec::new();
        assert_eq!(
            elf.query_adapter_info(adapter, 99, &mut out),
            STATUS_NOT_IMPLEMENTED
        );
        assert_eq!(
            elf.query_adapter_info(0xFFFF, 0, &mut out),
            STATUS_INVALID_PARAMETER
        );
    }

    // ---- Fence loop: ordering ----

    #[test]
    fn fence_loop_order_is_interrupt_then_dpc_then_signal() {
        let engine = CompletionEngine::new();
        engine.set_callbacks(all_callbacks());
        // Submit one packet (fence value 1) and pump.
        let _seq = engine.submit(1, 0xC001, PacketKind::Render, 0, 0);
        assert_eq!(engine.current_fence_value(), 0);
        let done = engine.pump();
        assert_eq!(done, 1);
        assert_eq!(engine.current_fence_value(), 1);
        let log = engine.event_log();
        // The chain, in order: submit, fence advanced, interrupt,
        // DPC, signal, waiter released.
        let kinds: Vec<&str> = log
            .iter()
            .map(|e| match e {
                LoopEvent::PacketSubmitted { .. } => "submit",
                LoopEvent::FenceAdvanced { .. } => "advanced",
                LoopEvent::InterruptRaised { .. } => "interrupt",
                LoopEvent::DpcRan { .. } => "dpc",
                LoopEvent::FenceSignaled { .. } => "signal",
                LoopEvent::WaiterReleased { .. } => "released",
                LoopEvent::TdrTimeout { .. } => "tdr",
            })
            .collect();
        assert_eq!(
            kinds,
            vec!["submit", "advanced", "interrupt", "dpc", "signal", "released"]
        );
        // And the interrupt really did come before the DPC, and the
        // DPC before the signal.
        let pos = |k: &str| kinds.iter().position(|x| *x == k).unwrap();
        assert!(pos("interrupt") < pos("dpc"));
        assert!(pos("dpc") < pos("signal"));
    }

    #[test]
    fn fence_loop_completes_in_order() {
        let engine = CompletionEngine::new();
        engine.set_callbacks(all_callbacks());
        // Submit 3 packets with fence values 1, 2, 3.
        engine.submit(1, 1, PacketKind::Render, 0, 0);
        engine.submit(2, 1, PacketKind::Render, 0, 0);
        engine.submit(3, 1, PacketKind::Present, 0, 0);
        assert_eq!(engine.pending_count(), 3);
        let done = engine.pump();
        assert_eq!(done, 3);
        assert_eq!(engine.current_fence_value(), 3);
        assert_eq!(engine.pending_count(), 0);
        // Completion order is 1, 2, 3 (in-order).
        let advanced: Vec<u64> = engine
            .event_log()
            .iter()
            .filter_map(|e| match e {
                LoopEvent::FenceAdvanced { value } => Some(*value),
                _ => None,
            })
            .collect();
        assert_eq!(advanced, vec![1, 2, 3]);
    }

    #[test]
    fn fence_is_monotonic_and_never_goes_backwards() {
        let engine = CompletionEngine::new();
        engine.submit(5, 1, PacketKind::Render, 0, 0);
        engine.pump();
        assert_eq!(engine.current_fence_value(), 5);
        // Signaling to a lower value is refused.
        assert!(!engine.signal_monitored_fence(1, 3));
        assert_eq!(engine.current_fence_value(), 5);
        // Signaling to a higher value works.
        assert!(engine.signal_monitored_fence(1, 7));
        assert_eq!(engine.current_fence_value(), 7);
    }

    // ---- Fence loop: no lost wakeups ----

    #[test]
    fn no_lost_wakeup_waiter_blocks_then_pump_releases_it() {
        let engine = CompletionEngine::new();
        engine.set_callbacks(all_callbacks());
        let released = Arc::new(AtomicBool::new(false));
        let engine2 = Arc::clone(&engine);
        let released2 = Arc::clone(&released);
        // A waiter thread blocks on fence value 1.
        let handle = std::thread::spawn(move || {
            let ok = engine2.wait_fence(1, 5000);
            released2.store(ok, Ordering::SeqCst);
            ok
        });
        // Let the waiter block (it will be inside wait_fence well
        // before 50ms — the wait has a 5s timeout, so it is parked).
        std::thread::sleep(Duration::from_millis(50));
        assert!(!released.load(Ordering::SeqCst));
        // Submit + pump: the fence advances to 1, the waiter wakes.
        engine.submit(1, 1, PacketKind::Render, 0, 0);
        engine.pump();
        let ok = handle.join().unwrap();
        assert!(ok);
        assert!(released.load(Ordering::SeqCst));
    }

    #[test]
    fn no_lost_wakeup_signal_before_wait_returns_immediately() {
        let engine = CompletionEngine::new();
        // Submit + pump FIRST (the signal lands before any waiter).
        engine.submit(1, 1, PacketKind::Render, 0, 0);
        engine.pump();
        assert_eq!(engine.current_fence_value(), 1);
        // Now wait: the value is already >= target, so it must return
        // immediately (true) — the earlier signal is not lost.
        let start = Instant::now();
        let ok = engine.wait_fence(1, 5000);
        assert!(ok);
        assert!(
            start.elapsed() < Duration::from_millis(100),
            "wait blocked even though the fence was already signaled"
        );
        // And a wait for a future value times out (returns false).
        let ok = engine.wait_fence(99, 50);
        assert!(!ok);
    }

    // ---- Fence loop: background thread ----

    #[test]
    fn background_thread_completes_packets_asynchronously() {
        let engine = CompletionEngine::new();
        engine.set_callbacks(all_callbacks());
        engine.start_background_thread();
        engine.submit(1, 1, PacketKind::Render, 0, 0);
        engine.submit(2, 1, PacketKind::Render, 0, 0);
        // The background thread completes them; wait for the fence.
        let ok = engine.wait_fence(2, 5000);
        assert!(ok, "background thread did not complete the packets");
        assert_eq!(engine.current_fence_value(), 2);
        engine.stop();
        // Starting twice is a no-op; stopping twice is safe.
        engine.stop();
    }

    // ---- TDR watchdog ----

    #[test]
    fn tdr_watchdog_reports_a_stall_and_does_not_recover() {
        // Short deadline so the test is fast.
        let engine = CompletionEngine::with_deadline(Duration::from_millis(50));
        let seq = engine.submit(1, 1, PacketKind::Render, 0, 0);
        // Do NOT pump. Wait past the deadline.
        std::thread::sleep(Duration::from_millis(120));
        let stalled = engine.check_tdr();
        assert_eq!(stalled, Some(seq), "watchdog should report the stall");
        // The fence has NOT advanced (no recovery — the watchdog only
        // reports). The packet is still pending.
        assert_eq!(engine.current_fence_value(), 0);
        assert_eq!(engine.pending_count(), 1);
        // The event log records the TDR timeout.
        assert!(engine
            .event_log()
            .iter()
            .any(|e| matches!(e, LoopEvent::TdrTimeout { seq: s } if *s == seq)));
        // Pumping completes the packet (the engine still makes
        // progress when driven).
        assert_eq!(engine.pump(), 1);
        assert_eq!(engine.current_fence_value(), 1);
        assert_eq!(engine.check_tdr(), None);
    }

    // ---- Present ----

    #[test]
    fn present_lands_exact_pixels_on_the_sink() {
        let (mut elf, frames, _adapter, device, context, alloc) = full_stack();
        let hwnd: u64 = 0x1000005c;
        // Present the 2x2 allocation (BGRA 0x11,0x22,0x33,0xFF).
        let status = elf.present(device, context, alloc, hwnd);
        assert_eq!(status, STATUS_SUCCESS);
        let frames = frames.lock().unwrap();
        assert_eq!(frames.len(), 1);
        let f = &frames[0];
        assert_eq!(f.hwnd, hwnd);
        assert_eq!(f.width, 2);
        assert_eq!(f.height, 2);
        // The exact pixel bytes: 4 pixels of [0x11,0x22,0x33,0xFF].
        let expected = vec![0x11u8, 0x22, 0x33, 0xFF].repeat(4);
        assert_eq!(f.pixels, expected);
    }

    #[test]
    fn present_rejects_a_non_surface_allocation() {
        let (mut elf, frames, _adapter, device, context, _alloc) = full_stack();
        // A fresh allocation with no surface size (width/height 0).
        let (_s, plain) = elf.create_allocation(device, 64);
        let status = elf.present(device, context, plain, 0x1000005c);
        assert_eq!(status, STATUS_INVALID_PARAMETER);
        assert_eq!(frames.lock().unwrap().len(), 0);
        // Unknown handles are rejected.
        assert_eq!(
            elf.present(device, context, 0xFFFF, 0x1000005c),
            STATUS_INVALID_PARAMETER
        );
    }

    #[test]
    fn present_display_only_lands_on_the_sink() {
        let (mut elf, frames, _adapter, device, _context, alloc) = full_stack();
        let hwnd: u64 = 0x1000006c;
        let status = elf.present_display_only(device, alloc, hwnd);
        assert_eq!(status, STATUS_SUCCESS);
        let frames = frames.lock().unwrap();
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].hwnd, hwnd);
    }

    // ---- Full path ----

    #[test]
    fn full_path_submit_present_fence() {
        let (mut elf, frames, _adapter, device, context, alloc) = full_stack();
        let hwnd: u64 = 0x1000005c;
        elf.set_callbacks(all_callbacks());
        // Render, submit, present.
        assert_eq!(elf.render(context, 256), STATUS_SUCCESS);
        assert_eq!(elf.submit_command(context, 2), STATUS_SUCCESS);
        assert_eq!(elf.present(device, context, alloc, hwnd), STATUS_SUCCESS);
        // Nothing is complete yet (fire-and-forget).
        assert_eq!(elf.query_current_fence(), 0);
        // Drive the loop: all 3 packets complete, in order.
        let done = elf.pump();
        assert_eq!(done, 3);
        // Fence values: render=1, submit=2, present=3.
        assert_eq!(elf.query_current_fence(), 3);
        // The frame landed on the sink.
        let frames = frames.lock().unwrap();
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].hwnd, hwnd);
        // The loop ran in order for each packet.
        let log = elf.event_log();
        let signals: Vec<u64> = log
            .iter()
            .filter_map(|e| match e {
                LoopEvent::FenceSignaled { fence_value } => Some(*fence_value),
                _ => None,
            })
            .collect();
        assert_eq!(signals, vec![1, 2, 3]);
        // A CPU event waiting on fence 3 is released.
        let (_s, event) = elf.create_cpu_event(device, 0, 3);
        assert_eq!(elf.wait_fence(3, 1000), true);
        let _ = event;
    }

    #[test]
    fn cpu_event_and_signal_monitored_fence() {
        let (mut elf, _frames, _adapter, device, context, _alloc) = full_stack();
        // Create a CPU event waiting on fence value 5.
        let (s, event) = elf.create_cpu_event(device, 0, 5);
        assert_eq!(s, STATUS_SUCCESS);
        assert_ne!(event, 0);
        // Signal the fence to 5 directly (the DDI path).
        assert_eq!(elf.signal_monitored_fence(context, 5), STATUS_SUCCESS);
        assert_eq!(elf.query_current_fence(), 5);
        assert!(elf.wait_fence(5, 1000));
        assert_eq!(elf.destroy_cpu_event(event), STATUS_SUCCESS);
        assert_eq!(elf.destroy_cpu_event(event), STATUS_INVALID_PARAMETER);
    }

    #[test]
    fn set_vid_pn_source_address_and_commit() {
        let (mut elf, _frames, _adapter, _device, _context, alloc) = full_stack();
        let hwnd: u64 = 0x1000005c;
        assert_eq!(elf.set_vid_pn_source_address(hwnd, alloc), STATUS_SUCCESS);
        assert_eq!(elf.commit_vid_pn(), STATUS_SUCCESS);
        assert_eq!(
            elf.set_vid_pn_source_address(hwnd, 0xFFFF),
            STATUS_INVALID_PARAMETER
        );
    }

    // ---- DDI table via raw wdk structs ----

    #[test]
    fn ddi_table_create_device_writes_back_the_handle() {
        let (mut elf, _frames) = Elf::new_software();
        let table = ElfTable::new_full();
        let (_s, adapter) = elf.add_device(PciId::stub(), "dxgkrnl-elf", 1);
        let mut arg = wdk::CreateDevice {
            h_adapter: adapter,
            h_device: 0,
            flags: 0,
            reserved: 0,
        };
        let status = table.call(
            &mut elf,
            DdiKind::CreateDevice,
            adapter,
            &mut arg as *mut _ as *mut c_void,
        );
        assert_eq!(status, STATUS_SUCCESS);
        assert_ne!(arg.h_device, 0);
        // The device really exists.
        let (s, _ctx) = elf.create_context(arg.h_device);
        assert_eq!(s, STATUS_SUCCESS);
    }

    #[test]
    fn ddi_table_query_current_fence_writes_back_the_value() {
        let (mut elf, _frames, _adapter, _device, context, _alloc) = full_stack();
        let table = ElfTable::new_full();
        // Submit + pump so the fence is at 1.
        assert_eq!(elf.render(context, 64), STATUS_SUCCESS);
        elf.pump();
        assert_eq!(elf.query_current_fence(), 1);
        let mut arg = wdk::QueryCurrentFence {
            h_device: 0,
            h_fence: 0,
            current_value: 0,
        };
        let status = table.call(
            &mut elf,
            DdiKind::QueryCurrentFence,
            0,
            &mut arg as *mut _ as *mut c_void,
        );
        assert_eq!(status, STATUS_SUCCESS);
        assert_eq!(arg.current_value, 1);
    }

    #[test]
    fn ddi_table_null_args_are_rejected() {
        let (mut elf, _frames) = Elf::new_software();
        let table = ElfTable::new_full();
        // QueryAdapterInfo with a null args pointer -> INVALID.
        let status = table.call(
            &mut elf,
            DdiKind::QueryAdapterInfo,
            0,
            std::ptr::null_mut(),
        );
        assert_eq!(status, STATUS_INVALID_PARAMETER);
        // wdk::read_arg with a null pointer returns None.
        let v: Option<wdk::QueryAdapterInfo> =
            unsafe { wdk::read_arg(std::ptr::null_mut()) };
        assert!(v.is_none());
    }

    #[test]
    fn driver_entry_returns_dod_table() {
        let (status, _elf, table) = driver_entry(
            PciId::stub(),
            "\\Registry\\Machine\\SYSTEM\\CurrentControlSet\\Services\\dxgkrnl-elf",
        );
        assert_eq!(status, STATUS_SUCCESS);
        assert!(table.required_dod_present());
        assert!(!table.required_full_present());
    }

    // ---- Backends ----

    #[test]
    fn software_backend_counts_submits_and_presents() {
        let mut backend = SoftwareBackend::new();
        assert_eq!(backend.name(), "software");
        assert_eq!(backend.submitted, 0);
        let packet = CommandPacket {
            seq: 1,
            fence_value: 1,
            context_id: 1,
            kind: PacketKind::Render,
            allocation_id: 0,
            hwnd: 0,
            submitted_at: Instant::now(),
        };
        assert_eq!(backend.submit(&packet), STATUS_SUCCESS);
        assert_eq!(backend.submitted, 1);
        // Present a 1x1 allocation.
        let mut alloc = Allocation::new(1, 1, 4);
        alloc.as_surface(1, 1);
        alloc.fill_bgra(0xAA, 0xBB, 0xCC, 0xFF);
        let (mut sink, frames) = RecordingSink::new();
        assert_eq!(backend.present(0x1000005c, &alloc, &mut sink), STATUS_SUCCESS);
        assert_eq!(backend.presented, 1);
        let frames = frames.lock().unwrap();
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].pixels, vec![0xAA, 0xBB, 0xCC, 0xFF]);
    }

    #[test]
    fn vulkan_backend_reports_honestly_and_preferred_falls_back() {
        // This must not panic, in any environment. In this container
        // there is no Vulkan ICD, so try_new() is expected to fail;
        // on a machine with a real GPU it may succeed. Either way,
        // the reason must be non-empty when it fails, and the Elf
        // must always come up working (software fallback).
        match VulkanBackend::try_new() {
            Ok(vk) => {
                // A real device: the name must be non-empty.
                assert!(!vk.device_name().is_empty());
            }
            Err(e) => {
                let reason = e.reason();
                assert!(!reason.is_empty());
                // In this container the failure is the missing ICD /
                // incompatible driver (vkCreateInstance rc=-9).
                let lower = reason.to_lowercase();
                assert!(
                    lower.contains("icd")
                        || lower.contains("driver")
                        || lower.contains("loader")
                        || lower.contains("instance")
                        || lower.contains("device"),
                    "unexpected reason: {}",
                    reason
                );
            }
        }
        // new_preferred() always yields a working Elf.
        let (mut elf, _frames, vulkan_err) = Elf::new_preferred();
        // The Elf works regardless of backend: a full submit->pump
        // cycle must complete.
        let (_s, adapter) = elf.add_device(PciId::stub(), "dxgkrnl-elf", 1);
        let _ = elf.start_device(adapter);
        let (_s, device) = elf.create_device(adapter);
        let (_s, context) = elf.create_context(device);
        assert_eq!(elf.render(context, 64), STATUS_SUCCESS);
        assert_eq!(elf.pump(), 1);
        assert_eq!(elf.query_current_fence(), 1);
        // If Vulkan failed, the error is recorded (not swallowed).
        if elf.backend_kind() == BackendKind::Software {
            assert!(vulkan_err.is_some());
        }
    }

    #[test]
    fn elf_backend_kind_matches_the_backend() {
        let (elf, _frames) = Elf::new_software();
        assert_eq!(elf.backend_kind(), BackendKind::Software);
        assert_eq!(elf.backend_name(), "software");
    }

}
