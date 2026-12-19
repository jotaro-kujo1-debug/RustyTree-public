//! dxgkrnl-stub — the dxgkrnl.sys STUB (the body) for RustyTree.
//!
//! Thin by design: PCI ID, DriverEntry, and DDI entry points as shells that
//! forward to the norn (.brn, the brain). This crate does NO GPU work.
//! The norn decides; the .elf (a later piece) executes via DXVK.
//!
//! Data flow: Windows DLLs -> SUD -> dxgkrnl.sys STUB -> norn (.brn) ->
//! dxgkrnl.elf -> DXVK -> Vulkan -> GPU. SUD traps strays.
//!
//! The miniport contract is one WDK function-pointer table
//! (DRIVER_INITIALIZATION_DATA / KMDDOD_INITIALIZATION_DATA), copied at
//! registration, NULL-tolerant. DOD (display-only) needs 4 functions;
//! full WDDM needs 13. See the DDI review (libernt-ddi-review.md).
//!
//! Biggest risk (carried from the review): the interrupt -> DPC ->
//! fence-signal completion loop. Submit/Render/Present are fire-and-forget;
//! completion comes later via DxgkCbNotifyInterrupt -> DPC ->
//! DxgkCbSignalEvent. `signal_fence` models that half. The .elf must
//! emulate the whole loop from a Vulkan fence with correct ordering and no
//! lost wakeups. TDR recovery is unwired in LiberNT's dxgkrnl, so a stall
//! has no recovery.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, OnceLock};

/// NTSTATUS (Windows LONG, signed).
pub type NtStatus = i32;
/// Success.
pub const STATUS_SUCCESS: NtStatus = 0;
/// Generic failure.
pub const STATUS_UNSUCCESSFUL: NtStatus = 0xC0000001u32 as NtStatus;
/// Not implemented (also the signal for "no brain attached").
pub const STATUS_NOT_IMPLEMENTED: NtStatus = 0xC0000002u32 as NtStatus;

/// The DDI operations the stub can forward. Each maps to a DxgkDdi* entry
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
    CreateAllocation,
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
    SignalMonitoredFence,
    QueryCurrentFence,
}

/// What the norn can decide for a DDI call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NornResponse {
    /// Go ahead (the normal path).
    Proceed,
    /// Refuse the call.
    Deny,
    /// Try again later.
    Retry,
    /// Back off (the drive lobe fired; pain).
    BackOff,
}

/// A norn decision: what to do, and the NTSTATUS the DDI shell returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NornDecision {
    pub response: NornResponse,
    pub status: NtStatus,
}

impl NornDecision {
    /// Proceed, STATUS_SUCCESS.
    pub fn proceed() -> Self {
        Self {
            response: NornResponse::Proceed,
            status: STATUS_SUCCESS,
        }
    }
    /// Deny, STATUS_UNSUCCESSFUL.
    pub fn deny() -> Self {
        Self {
            response: NornResponse::Deny,
            status: STATUS_UNSUCCESSFUL,
        }
    }
    /// Back off, STATUS_SUCCESS (the call itself is fine; the norn retreats).
    pub fn back_off() -> Self {
        Self {
            response: NornResponse::BackOff,
            status: STATUS_SUCCESS,
        }
    }
}

/// Fault kinds the norn's drive lobe reacts to.
/// (Creatures parallel: hunger/pain/fear/sleep -> timeout/interrupt storm/
/// MMIO poison/GPU hang.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FaultKind {
    /// A GPU operation timed out.
    Timeout,
    /// Interrupts arriving faster than the DPC can drain them.
    InterruptStorm,
    /// An MMIO access returned poisoned / garbage data.
    MmioPoison,
    /// The GPU hung (the compile being torn).
    GpuHang,
}

/// The norn (.brn, the brain). The stub forwards every DDI call here; the
/// norn decides. It never touches hardware.
pub trait Norn: Send + Sync {
    /// Decide a DDI call. `args` is the DXGKARG_* struct pointer (opaque
    /// here; the .elf interprets it). `handle` identifies the device.
    fn on_ddi(&self, kind: DdiKind, handle: u64, args: *mut c_void) -> NornDecision;
    /// React to a fault. The drive lobe fires; the norn backs off and the
    /// mid-update weights get weakened or rolled back (via `learn`).
    fn on_fault(&self, kind: FaultKind, handle: u64) -> NornDecision;
    /// Record an outcome for a (kind, response) pair. Success strengthens,
    /// failure weakens. Default: no-op (a norn that does not learn).
    fn learn(&self, _kind: DdiKind, _response: NornResponse, _success: bool) {}

    /// Convenience forwarders (default to `on_ddi` with the right kind).
    fn on_create_device(&self, handle: u64, args: *mut c_void) -> NornDecision {
        self.on_ddi(DdiKind::CreateDevice, handle, args)
    }
    fn on_render(&self, handle: u64, args: *mut c_void) -> NornDecision {
        self.on_ddi(DdiKind::Render, handle, args)
    }
    fn on_submit_command(&self, handle: u64, args: *mut c_void) -> NornDecision {
        self.on_ddi(DdiKind::SubmitCommand, handle, args)
    }
    fn on_present(&self, handle: u64, args: *mut c_void) -> NornDecision {
        self.on_ddi(DdiKind::Present, handle, args)
    }
    fn on_query_adapter_info(&self, handle: u64, args: *mut c_void) -> NornDecision {
        self.on_ddi(DdiKind::QueryAdapterInfo, handle, args)
    }
}

/// Upper bound for a weight. Keeps the table bounded and the compile stable.
pub const MAX_WEIGHT: i32 = 100;

/// Fixed-step Hebbian weight table: the lowest, lightest compile algorithm.
/// One integer per (situation, response). Success: +1. Failure: -1.
/// Clamped to [0, MAX_WEIGHT]. Decision: pick the highest-weight response.
/// Cost: one table lookup + one integer add per event. No floats, no
/// allocation in the hot path. Caching a weight IS compiling.
#[derive(Debug, Default)]
pub struct WeightTable {
    weights: HashMap<(DdiKind, NornResponse), i32>,
}

impl WeightTable {
    /// Empty table (a newborn .brn: all weights zero).
    pub fn new() -> Self {
        Self {
            weights: HashMap::new(),
        }
    }

    /// Record an outcome. Success strengthens (+1), failure weakens (-1).
    /// Clamped to [0, MAX_WEIGHT].
    pub fn learn(&mut self, kind: DdiKind, response: NornResponse, success: bool) {
        let w = self.weights.entry((kind, response)).or_insert(0);
        if success {
            *w = (*w + 1).min(MAX_WEIGHT);
        } else {
            *w = (*w - 1).max(0);
        }
    }

    /// Current weight for a (kind, response) pair. 0 if never learned.
    pub fn weight(&self, kind: DdiKind, response: NornResponse) -> i32 {
        *self.weights.get(&(kind, response)).unwrap_or(&0)
    }

    /// Pick the highest-weight response for a kind. Ties and all-zero
    /// fall back to Proceed (the safe default for a newborn brain).
    pub fn decide(&self, kind: DdiKind) -> NornResponse {
        let mut best = NornResponse::Proceed;
        let mut best_w = 0;
        for r in [
            NornResponse::Proceed,
            NornResponse::Deny,
            NornResponse::Retry,
            NornResponse::BackOff,
        ] {
            let w = self.weight(kind, r);
            if w > best_w {
                best_w = w;
                best = r;
            }
        }
        best
    }
}

/// A norn whose brain is exactly the weight table. It decides by
/// highest weight and backs off on faults.
pub struct WeightTableNorn {
    table: Mutex<WeightTable>,
}

impl WeightTableNorn {
    /// Newborn norn: empty weight table.
    pub fn new() -> Self {
        Self {
            table: Mutex::new(WeightTable::new()),
        }
    }

    /// Read a weight (for tests / inspection).
    pub fn weight(&self, kind: DdiKind, response: NornResponse) -> i32 {
        self.table.lock().unwrap().weight(kind, response)
    }
}

impl Norn for WeightTableNorn {
    fn on_ddi(&self, kind: DdiKind, _handle: u64, _args: *mut c_void) -> NornDecision {
        let response = self.table.lock().unwrap().decide(kind);
        NornDecision {
            response,
            status: if response == NornResponse::Deny {
                STATUS_UNSUCCESSFUL
            } else {
                STATUS_SUCCESS
            },
        }
    }

    fn on_fault(&self, _kind: FaultKind, _handle: u64) -> NornDecision {
        // The drive lobe fires: back off. The compile is torn; mid-update
        // weights are weakened or rolled back via learn().
        NornDecision::back_off()
    }

    fn learn(&self, kind: DdiKind, response: NornResponse, success: bool) {
        self.table.lock().unwrap().learn(kind, response, success);
    }
}

/// A norn reference (shared, thread-safe). The registry maps a device
/// handle to the norn that owns that GPU's brain.
pub type NornRef = Arc<dyn Norn + Send + Sync>;

static NORN_REGISTRY: OnceLock<Mutex<HashMap<u64, NornRef>>> = OnceLock::new();

fn registry() -> &'static Mutex<HashMap<u64, NornRef>> {
    NORN_REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Attach a norn (brain) to a device handle. The DDI shells forward calls
/// for this handle to this norn.
pub fn register_norn(handle: u64, norn: NornRef) {
    registry().lock().unwrap().insert(handle, norn);
}

/// Detach the norn from a device handle. Later DDI calls for this handle
/// return STATUS_NOT_IMPLEMENTED (no brain attached).
pub fn unregister_norn(handle: u64) {
    registry().lock().unwrap().remove(&handle);
}

fn norn_for(handle: u64) -> Option<NornRef> {
    registry().lock().unwrap().get(&handle).cloned()
}

/// Dispatch one DDI call to the norn registered for `handle`.
/// No norn attached -> STATUS_NOT_IMPLEMENTED (fail loudly, not silently).
fn dispatch_ddi(kind: DdiKind, handle: u64, args: *mut c_void) -> NtStatus {
    match norn_for(handle) {
        Some(norn) => norn.on_ddi(kind, handle, args).status,
        None => STATUS_NOT_IMPLEMENTED,
    }
}

/// A DDI entry point: (device handle, DXGKARG_* pointer) -> NTSTATUS.
/// The args pointer is opaque in the stub; the .elf interprets it.
pub type DdiFn = fn(u64, *mut c_void) -> NtStatus;

/// Generate one forwarding shell per DDI kind. Each shell looks up the
/// norn for the handle and forwards the call. No norn -> NOT_IMPLEMENTED.
macro_rules! ddi_shell {
    ($name:ident, $kind:expr) => {
        fn $name(handle: u64, args: *mut c_void) -> NtStatus {
            dispatch_ddi($kind, handle, args)
        }
    };
}

ddi_shell!(add_device_shell, DdiKind::AddDevice);
ddi_shell!(start_device_shell, DdiKind::StartDevice);
ddi_shell!(stop_device_shell, DdiKind::StopDevice);
ddi_shell!(remove_device_shell, DdiKind::RemoveDevice);
ddi_shell!(dispatch_io_request_shell, DdiKind::DispatchIoRequest);
ddi_shell!(interrupt_routine_shell, DdiKind::InterruptRoutine);
ddi_shell!(dpc_routine_shell, DdiKind::DpcRoutine);
ddi_shell!(
    query_child_relations_shell,
    DdiKind::QueryChildRelations
);
ddi_shell!(query_child_status_shell, DdiKind::QueryChildStatus);
ddi_shell!(
    query_connection_change_shell,
    DdiKind::QueryConnectionChange
);
ddi_shell!(
    query_device_descriptor_shell,
    DdiKind::QueryDeviceDescriptor
);
ddi_shell!(set_power_state_shell, DdiKind::SetPowerState);
ddi_shell!(reset_device_shell, DdiKind::ResetDevice);
ddi_shell!(unload_shell, DdiKind::Unload);
ddi_shell!(query_adapter_info_shell, DdiKind::QueryAdapterInfo);
ddi_shell!(create_device_shell, DdiKind::CreateDevice);
ddi_shell!(destroy_device_shell, DdiKind::DestroyDevice);
ddi_shell!(create_context_shell, DdiKind::CreateContext);
ddi_shell!(create_allocation_shell, DdiKind::CreateAllocation);
ddi_shell!(build_paging_buffer_shell, DdiKind::BuildPagingBuffer);
ddi_shell!(render_shell, DdiKind::Render);
ddi_shell!(patch_shell, DdiKind::Patch);
ddi_shell!(submit_command_shell, DdiKind::SubmitCommand);
ddi_shell!(
    submit_command_virtual_shell,
    DdiKind::SubmitCommandVirtual
);
ddi_shell!(present_shell, DdiKind::Present);
ddi_shell!(present_display_only_shell, DdiKind::PresentDisplayOnly);
ddi_shell!(
    set_vid_pn_source_address_shell,
    DdiKind::SetVidPnSourceAddress
);
ddi_shell!(commit_vid_pn_shell, DdiKind::CommitVidPn);
ddi_shell!(create_cpu_event_shell, DdiKind::CreateCpuEvent);
ddi_shell!(
    signal_monitored_fence_shell,
    DdiKind::SignalMonitoredFence
);
ddi_shell!(query_current_fence_shell, DdiKind::QueryCurrentFence);

/// The miniport function-pointer table (DRIVER_INITIALIZATION_DATA for
/// full WDDM, KMDDOD_INITIALIZATION_DATA for display-only). `None` is a
/// NULL slot, which dxgkrnl tolerates (it NULL-checks before calling).
/// The table is copied at registration, so the .elf's code lives entirely
/// behind this interface.
#[derive(Debug, Clone, Copy, Default)]
pub struct DdiTable {
    pub add_device: Option<DdiFn>,
    pub start_device: Option<DdiFn>,
    pub stop_device: Option<DdiFn>,
    pub remove_device: Option<DdiFn>,
    pub dispatch_io_request: Option<DdiFn>,
    pub interrupt_routine: Option<DdiFn>,
    pub dpc_routine: Option<DdiFn>,
    pub query_child_relations: Option<DdiFn>,
    pub query_child_status: Option<DdiFn>,
    pub query_connection_change: Option<DdiFn>,
    pub query_device_descriptor: Option<DdiFn>,
    pub set_power_state: Option<DdiFn>,
    pub reset_device: Option<DdiFn>,
    pub unload: Option<DdiFn>,
    pub query_adapter_info: Option<DdiFn>,
    pub create_device: Option<DdiFn>,
    pub destroy_device: Option<DdiFn>,
    pub create_context: Option<DdiFn>,
    pub create_allocation: Option<DdiFn>,
    pub build_paging_buffer: Option<DdiFn>,
    pub render: Option<DdiFn>,
    pub patch: Option<DdiFn>,
    pub submit_command: Option<DdiFn>,
    pub submit_command_virtual: Option<DdiFn>,
    pub present: Option<DdiFn>,
    pub present_display_only: Option<DdiFn>,
    pub set_vid_pn_source_address: Option<DdiFn>,
    pub commit_vid_pn: Option<DdiFn>,
    pub create_cpu_event: Option<DdiFn>,
    pub signal_monitored_fence: Option<DdiFn>,
    pub query_current_fence: Option<DdiFn>,
}

impl DdiTable {
    /// Display-only (DOD) table: only the 4 required functions are set.
    /// Everything else is NULL, which dxgkrnl tolerates.
    pub fn new_dod() -> Self {
        Self {
            add_device: Some(add_device_shell),
            start_device: Some(start_device_shell),
            stop_device: Some(stop_device_shell),
            remove_device: Some(remove_device_shell),
            ..Default::default()
        }
    }

    /// Full WDDM table: the 13 required functions plus the core-path
    /// forwarding shells. (QueryChildStatus is set; QueryConnectionChange
    /// is the OR-alternative and is also set here.)
    pub fn new_full() -> Self {
        Self {
            add_device: Some(add_device_shell),
            start_device: Some(start_device_shell),
            stop_device: Some(stop_device_shell),
            remove_device: Some(remove_device_shell),
            dispatch_io_request: Some(dispatch_io_request_shell),
            interrupt_routine: Some(interrupt_routine_shell),
            dpc_routine: Some(dpc_routine_shell),
            query_child_relations: Some(query_child_relations_shell),
            query_child_status: Some(query_child_status_shell),
            query_connection_change: Some(query_connection_change_shell),
            query_device_descriptor: Some(query_device_descriptor_shell),
            set_power_state: Some(set_power_state_shell),
            reset_device: Some(reset_device_shell),
            unload: Some(unload_shell),
            query_adapter_info: Some(query_adapter_info_shell),
            create_device: Some(create_device_shell),
            destroy_device: Some(destroy_device_shell),
            create_context: Some(create_context_shell),
            create_allocation: Some(create_allocation_shell),
            build_paging_buffer: Some(build_paging_buffer_shell),
            render: Some(render_shell),
            patch: Some(patch_shell),
            submit_command: Some(submit_command_shell),
            submit_command_virtual: Some(submit_command_virtual_shell),
            present: Some(present_shell),
            present_display_only: Some(present_display_only_shell),
            set_vid_pn_source_address: Some(set_vid_pn_source_address_shell),
            commit_vid_pn: Some(commit_vid_pn_shell),
            create_cpu_event: Some(create_cpu_event_shell),
            signal_monitored_fence: Some(signal_monitored_fence_shell),
            query_current_fence: Some(query_current_fence_shell),
        }
    }

    /// True when the 4 DOD-required functions are all present (non-NULL).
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
}

/// A PCI identity. The stub's is a placeholder (Microsoft vendor ID,
/// device 0) — a real GPU's ID comes from the .elf / DXVK adapter enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PciId {
    pub vendor: u16,
    pub device: u16,
}

impl PciId {
    /// Placeholder stub PCI ID.
    pub fn stub() -> Self {
        Self {
            vendor: 0x1414,
            device: 0x0000,
        }
    }
}

/// The loaded stub driver: its PCI identity, registry path, and DDI table.
/// In a real .sys, DriverEntry hands this table to DxgkInitialize; here
/// the harness (or the .elf, later) performs registration.
#[derive(Debug)]
pub struct StubDriver {
    pub pci_id: PciId,
    pub registry_path: String,
    pub table: DdiTable,
}

/// DriverEntry. Builds the DOD table and returns it with the driver.
/// Always STATUS_SUCCESS here; real hardware probing is the .elf's job.
pub fn driver_entry(pci_id: PciId, registry_path: &str) -> (NtStatus, StubDriver) {
    (
        STATUS_SUCCESS,
        StubDriver {
            pci_id,
            registry_path: registry_path.to_string(),
            table: DdiTable::new_dod(),
        },
    )
}

/// A dxgkrnl callback: (context handle, args pointer) -> NTSTATUS.
/// The reverse direction — dxgkrnl hands this table to the miniport.
pub type DxgkCbFn = fn(u64, *mut c_void) -> NtStatus;

/// DXGKRNL_INTERFACE: the callbacks dxgkrnl provides to the miniport
/// (DxgkCb*). `None` means not registered. Size is pinned in LiberNT
/// (sizeof == 0x240); only the callbacks the stub needs are modelled here.
#[derive(Debug, Clone, Copy, Default)]
pub struct DxgkrnlInterface {
    pub notify_interrupt: Option<DxgkCbFn>,
    pub notify_dpc: Option<DxgkCbFn>,
    pub queue_dpc: Option<DxgkCbFn>,
    pub signal_event: Option<DxgkCbFn>,
    pub map_memory: Option<DxgkCbFn>,
    pub unmap_memory: Option<DxgkCbFn>,
}

impl DxgkrnlInterface {
    /// Empty interface (no callbacks registered).
    pub fn new() -> Self {
        Self::default()
    }
}

/// Signal a fence via the DxgkCbSignalEvent callback — the completion half
/// of the interrupt -> DPC -> fence-signal loop. The fence value is carried
/// by the fence object itself (the .elf's job); this stub only invokes the
/// callback. No callback registered -> STATUS_NOT_IMPLEMENTED.
///
/// This is the loop the review flagged as the biggest risk: the .elf must
/// emulate it from a Vulkan fence with correct ordering and no lost
/// wakeups, or the scheduler stalls and TDR fires (and TDR recovery is
/// unwired).
pub fn signal_fence(interface: &DxgkrnlInterface, fence_handle: u64, value: u64) -> NtStatus {
    let _ = value;
    match interface.signal_event {
        Some(cb) => cb(fence_handle, std::ptr::null_mut()),
        None => STATUS_NOT_IMPLEMENTED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr;

    #[test]
    fn weight_learn_success_increments() {
        let mut t = WeightTable::new();
        t.learn(DdiKind::Render, NornResponse::Proceed, true);
        assert_eq!(t.weight(DdiKind::Render, NornResponse::Proceed), 1);
        t.learn(DdiKind::Render, NornResponse::Proceed, true);
        assert_eq!(t.weight(DdiKind::Render, NornResponse::Proceed), 2);
    }

    #[test]
    fn weight_learn_failure_decrements() {
        let mut t = WeightTable::new();
        t.learn(DdiKind::Render, NornResponse::Proceed, true);
        t.learn(DdiKind::Render, NornResponse::Proceed, true);
        t.learn(DdiKind::Render, NornResponse::Proceed, false);
        assert_eq!(t.weight(DdiKind::Render, NornResponse::Proceed), 1);
    }

    #[test]
    fn weight_clamps_at_zero() {
        let mut t = WeightTable::new();
        // Failure on a zero weight must not go negative.
        t.learn(DdiKind::Present, NornResponse::Proceed, false);
        assert_eq!(t.weight(DdiKind::Present, NornResponse::Proceed), 0);
        t.learn(DdiKind::Present, NornResponse::Proceed, false);
        assert_eq!(t.weight(DdiKind::Present, NornResponse::Proceed), 0);
    }

    #[test]
    fn weight_clamps_at_max() {
        let mut t = WeightTable::new();
        for _ in 0..(MAX_WEIGHT + 50) {
            t.learn(DdiKind::SubmitCommand, NornResponse::Proceed, true);
        }
        assert_eq!(
            t.weight(DdiKind::SubmitCommand, NornResponse::Proceed),
            MAX_WEIGHT
        );
    }

    #[test]
    fn weight_decide_picks_max() {
        let mut t = WeightTable::new();
        // Proceed learned 3x, Deny learned 5x -> Deny wins.
        for _ in 0..3 {
            t.learn(DdiKind::Render, NornResponse::Proceed, true);
        }
        for _ in 0..5 {
            t.learn(DdiKind::Render, NornResponse::Deny, true);
        }
        assert_eq!(t.decide(DdiKind::Render), NornResponse::Deny);
    }

    #[test]
    fn weight_decide_default_is_proceed() {
        let t = WeightTable::new();
        // Newborn brain: all weights zero -> Proceed.
        assert_eq!(t.decide(DdiKind::CreateDevice), NornResponse::Proceed);
    }

    #[test]
    fn weight_decide_is_per_kind() {
        let mut t = WeightTable::new();
        for _ in 0..4 {
            t.learn(DdiKind::Render, NornResponse::Retry, true);
        }
        // Render learned Retry; Present untouched -> still Proceed.
        assert_eq!(t.decide(DdiKind::Render), NornResponse::Retry);
        assert_eq!(t.decide(DdiKind::Present), NornResponse::Proceed);
    }

    #[test]
    fn dod_table_has_four_required() {
        let table = DdiTable::new_dod();
        assert!(table.required_dod_present());
        assert!(table.add_device.is_some());
        assert!(table.start_device.is_some());
        assert!(table.stop_device.is_some());
        assert!(table.remove_device.is_some());
        // Everything else is NULL (tolerated by dxgkrnl).
        assert!(table.render.is_none());
        assert!(table.present.is_none());
        assert!(table.submit_command.is_none());
        assert!(!table.required_full_present());
    }

    #[test]
    fn full_table_has_thirteen_required() {
        let table = DdiTable::new_full();
        assert!(table.required_full_present());
        assert!(table.required_dod_present());
        assert!(table.dispatch_io_request.is_some());
        assert!(table.interrupt_routine.is_some());
        assert!(table.dpc_routine.is_some());
        assert!(table.unload.is_some());
        assert!(table.render.is_some());
        assert!(table.present.is_some());
    }

    /// A norn that records every DDI call it receives. Used to prove the
    /// shells actually forward to the norn.
    struct RecordingNorn {
        calls: Mutex<Vec<(DdiKind, u64)>>,
        decision: NornDecision,
    }

    impl RecordingNorn {
        fn new(decision: NornDecision) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                decision,
            }
        }
        fn calls(&self) -> Vec<(DdiKind, u64)> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl Norn for RecordingNorn {
        fn on_ddi(&self, kind: DdiKind, handle: u64, _args: *mut c_void) -> NornDecision {
            self.calls.lock().unwrap().push((kind, handle));
            self.decision
        }
        fn on_fault(&self, _kind: FaultKind, _handle: u64) -> NornDecision {
            NornDecision::back_off()
        }
    }

    #[test]
    fn forwarding_shell_calls_norn_and_returns_its_decision() {
        // Unique handle so parallel tests cannot interfere via the registry.
        let handle: u64 = 0xD011;
        let norn = Arc::new(RecordingNorn::new(NornDecision::proceed()));
        register_norn(handle, norn.clone());
        let table = DdiTable::new_dod();
        let status = table.add_device.unwrap()(handle, ptr::null_mut());
        assert_eq!(status, STATUS_SUCCESS);
        assert_eq!(norn.calls(), vec![(DdiKind::AddDevice, handle)]);
        unregister_norn(handle);
    }

    #[test]
    fn forwarding_shell_returns_norn_deny() {
        let handle: u64 = 0xD012;
        let norn = Arc::new(RecordingNorn::new(NornDecision::deny()));
        register_norn(handle, norn.clone());
        let table = DdiTable::new_full();
        let status = table.create_device.unwrap()(handle, ptr::null_mut());
        assert_eq!(status, STATUS_UNSUCCESSFUL);
        assert_eq!(norn.calls(), vec![(DdiKind::CreateDevice, handle)]);
        unregister_norn(handle);
    }

    #[test]
    fn shell_with_no_norn_returns_not_implemented() {
        // Never registered: no brain attached -> fail loudly.
        let handle: u64 = 0xD013;
        let table = DdiTable::new_dod();
        let status = table.start_device.unwrap()(handle, ptr::null_mut());
        assert_eq!(status, STATUS_NOT_IMPLEMENTED);
    }

    #[test]
    fn weight_table_norn_decides_and_learns() {
        let norn = WeightTableNorn::new();
        let handle: u64 = 0xD014;
        // Newborn: Proceed.
        let d = norn.on_ddi(DdiKind::Render, handle, ptr::null_mut());
        assert_eq!(d.response, NornResponse::Proceed);
        assert_eq!(d.status, STATUS_SUCCESS);
        // Teach it that Deny works for Render, 3 times.
        for _ in 0..3 {
            norn.learn(DdiKind::Render, NornResponse::Deny, true);
        }
        let d = norn.on_ddi(DdiKind::Render, handle, ptr::null_mut());
        assert_eq!(d.response, NornResponse::Deny);
        assert_eq!(d.status, STATUS_UNSUCCESSFUL);
        // Fault -> back off.
        let d = norn.on_fault(FaultKind::GpuHang, handle);
        assert_eq!(d.response, NornResponse::BackOff);
    }

    #[test]
    fn driver_entry_returns_dod_table() {
        let (status, driver) = driver_entry(PciId::stub(), "\\Registry\\Machine\\SYSTEM\\CurrentControlSet\\Services\\dxgkrnl-stub");
        assert_eq!(status, STATUS_SUCCESS);
        assert_eq!(driver.pci_id, PciId::stub());
        assert!(driver.table.required_dod_present());
    }

    #[test]
    fn signal_fence_without_callback_is_not_implemented() {
        let iface = DxgkrnlInterface::new();
        assert_eq!(
            signal_fence(&iface, 0xF001, 42),
            STATUS_NOT_IMPLEMENTED
        );
    }

    #[test]
    fn signal_fence_calls_registered_callback() {
        fn fake_signal_event(handle: u64, _args: *mut c_void) -> NtStatus {
            assert_eq!(handle, 0xF002);
            STATUS_SUCCESS
        }
        let iface = DxgkrnlInterface {
            signal_event: Some(fake_signal_event),
            ..Default::default()
        };
        assert_eq!(signal_fence(&iface, 0xF002, 7), STATUS_SUCCESS);
    }
}
