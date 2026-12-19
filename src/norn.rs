//! norn — NornNT integration glue.
//!
//! Routes live NT dispatch events to the owning Norn, applies verified
//! syntheses, and feeds outcomes back for learning. The Norns are
//! machinery underneath the NT subsystem, not the product: Windows
//! applications see ordinary NT behavior, and the subsystem falls back
//! to its ordinary implementation whenever an adaptation is untrusted
//! (principle 3).
//!
//! RELEVANCE, in plain words: this moves RustyTree toward running
//! Windows apps natively on Linux — the Norns are the adaptive layer
//! inside the NT subsystem, and this module puts them to work on real
//! dispatch. The Windows code does the work; the Norns learn how to
//! close the gap between RustyTree and Windows.
//!
//! BOUNDED VISIBILITY (user rule): each Norn only ever sees its own
//! subsystem's events. Sync events go only to the Sync Norn; memory
//! events only to the Memory Norn. A Norn never sees another
//! subsystem's internals. Pieces that normally work together (a mutex
//! guarding an allocation) collaborate through the Social channel: the
//! glue posts a short signal to the registry when it sees a
//! cross-subsystem pattern from the same caller, and the signals are
//! visible in the stats (the engineering window). The Norn trait has no
//! receive-signal method yet, so signals are recorded, not yet fed into
//! the brain — that is a later step, not this one.
//!
//! SAFETY: the Norn is consulted with `try_lock`. If the lock is held
//! (re-entrant dispatch), the Norn is skipped and the ordinary handler
//! runs. Correctness never depends on a Norn. A synthesis is applied
//! only if the owning Norn proposed it, its own Verifier approved it,
//! AND the glue re-validates it against ground truth (handle liveness
//! in the object manager for sync; the live region table for memory).
//! Anything else falls through to the real handler.

use std::os::raw::{c_int, c_void};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use nornnt::kernel::crash::{CrashSys, CRASH_DESCRIPTOR};
use nornnt::kernel::event_bus::{
    Event, EventPayload, SpikeMsg, BROADCAST, PRIORITY_SPIKE,
};
use nornnt::kernel::limbic::{LimbicSys, LIMBIC_DESCRIPTOR};
use nornnt::kernel::pfc::{PfcSys, PFC_DESCRIPTOR};
use nornnt::kernel::time::{region, Kernel, Subsystem};
use nornnt::registry::NornRegistry;
use nornnt::{ApiEvent, Norn, NornDecision};
use nornnt_mem::subsystem::MEM_DESCRIPTOR;
use nornnt_mem::MemNorn;
use nornnt_sync::subsystem::SYNC_DESCRIPTOR;
use nornnt_sync::SyncNorn;

use crate::norn_trace::{Difference, Trace, TraceEvent, TraceSource};
use crate::ob;
use crate::sud::{
    NtArgs, NtSyscall, GUEST_BUMP, GUEST_WINDOW_BASE, GUEST_WINDOW_SIZE, MAP_ANONYMOUS, MAP_FAILED,
    MAP_FIXED, MAP_PRIVATE, PROT_READ, PROT_WRITE, REGION_BASES, REGION_COUNT, REGION_SIZES,
    STATUS_OBJECT_NAME_EXISTS, STATUS_SUCCESS,
};
use crate::win32k;

// ------------------------------------------------------------------ FFI

extern "C" {
    fn mmap(
        addr: *mut c_void,
        length: usize,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        offset: i64,
    ) -> *mut c_void;
}

// ------------------------------------------------------------------ ownership

/// Which Norn owns a syscall. A syscall has exactly one owner (or none).
/// This is the bounded-visibility enforcement: the dispatch routes each
/// event to the Norn that owns that subsystem, and no other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owner {
    Sync,
    Mem,
}

/// Map a syscall number to its API name and owning Norn, if any.
/// Only the syscalls with real handlers AND a Norn are routed. Notably
/// NtProtectVirtualMemory / NtReadVirtualMemory / NtWriteVirtualMemory
/// have no handler in the dispatcher, so the Memory Norn never sees
/// them live (it only ever synthesizes allocate, and only observes the
/// rest when a handler exists).
fn api_for(nr: u64) -> Option<(&'static str, Owner)> {
    match NtSyscall::from_number(nr) {
        NtSyscall::NtCreateMutant => Some(("NtCreateMutant", Owner::Sync)),
        NtSyscall::NtCreateEvent => Some(("NtCreateEvent", Owner::Sync)),
        NtSyscall::NtCreateSemaphore => Some(("NtCreateSemaphore", Owner::Sync)),
        NtSyscall::NtAllocateVirtualMemory => Some(("NtAllocateVirtualMemory", Owner::Mem)),
        NtSyscall::NtFreeVirtualMemory => Some(("NtFreeVirtualMemory", Owner::Mem)),
        NtSyscall::NtQueryVirtualMemory => Some(("NtQueryVirtualMemory", Owner::Mem)),
        _ => None,
    }
}

// ------------------------------------------------------------------ state

/// Live counters for Phase 4 measurement. All atomics: readable without
/// taking the Norn lock.
pub struct NornStats {
    pub events_seen: u64,
    pub sync_events: u64,
    pub mem_events: u64,
    pub synth_proposed: u64,
    pub synth_applied: u64,
    pub synth_rejected_verifier: u64,
    pub synth_rejected_validation: u64,
    pub fallbacks: u64,
    pub social_signals: u64,
}

struct Counters {
    events_seen: AtomicU64,
    sync_events: AtomicU64,
    mem_events: AtomicU64,
    synth_proposed: AtomicU64,
    synth_applied: AtomicU64,
    synth_rejected_verifier: AtomicU64,
    synth_rejected_validation: AtomicU64,
    fallbacks: AtomicU64,
    social_signals: AtomicU64,
}

impl Counters {
    const fn new() -> Self {
        Counters {
            events_seen: AtomicU64::new(0),
            sync_events: AtomicU64::new(0),
            mem_events: AtomicU64::new(0),
            synth_proposed: AtomicU64::new(0),
            synth_applied: AtomicU64::new(0),
            synth_rejected_verifier: AtomicU64::new(0),
            synth_rejected_validation: AtomicU64::new(0),
            fallbacks: AtomicU64::new(0),
            social_signals: AtomicU64::new(0),
        }
    }
}

static COUNTERS: Counters = Counters::new();

/// Monotonic event sequence number (the ApiEvent timestamp). A counter,
/// not a clock: it is signal-safe and orders events.
static EVENT_SEQ: AtomicU64 = AtomicU64::new(1);

/// RustyTree-side trace buffer (Phase 3). Every event the glue routes
/// to a Norn is recorded here, so a run can be dumped as a trace and
/// compared against a real Win10 reference trace.
/// Max trace events kept. The buffer is pre-allocated to this
/// capacity; once full, further events are dropped rather than
/// reallocating (the push runs in SIGSYS signal context).
const TRACE_CAP: usize = 4096;

static TRACE_BUF: OnceLock<Mutex<Vec<TraceEvent>>> = OnceLock::new();

fn trace_buf() -> &'static Mutex<Vec<TraceEvent>> {
    TRACE_BUF.get_or_init(|| Mutex::new(Vec::with_capacity(TRACE_CAP)))
}

/// The Norn instances, the registry (ownership + social channel), and
/// the last cross-subsystem pattern seen (for the Social signal).
struct NornState {
    sync: SyncNorn,
    mem: MemNorn,
    /// The brain kernel: owns the bus, the clock, and the schedule.
    /// The Norns tick through it (PR5) instead of being ticked
    /// directly, so min_interval + event-mask wake govern them.
    kernel: Kernel,
    /// LIMBIC.sys, loaded by the kernel (PR6, additive).
    limbic: LimbicSys,
    /// CRASH.sys, loaded by the kernel (PR7, additive).
    crash: CrashSys,
    /// PFC.sys, loaded by the kernel (PR8, additive).
    pfc: PfcSys,
    nk_supervisor: crate::nk_adapter::NkSupervisor,
    registry: NornRegistry,
    /// Last caller that did a sync create, and when (for the
    /// mutex-guarding-an-allocation social signal).
    last_sync_caller: u32,
    last_sync_seq: u64,
}

impl NornState {
    fn new() -> Self {
        let mut registry = NornRegistry::new();
        registry.register_api("NtCreateMutant", "sync");
        registry.register_api("NtCreateEvent", "sync");
        registry.register_api("NtCreateSemaphore", "sync");
        registry.register_api("NtAllocateVirtualMemory", "mem");
        registry.register_api("NtFreeVirtualMemory", "mem");
        registry.register_api("NtQueryVirtualMemory", "mem");
        let mut kernel = Kernel::new();
        kernel.register(SYNC_DESCRIPTOR);
        kernel.register(MEM_DESCRIPTOR);
        kernel.register(LIMBIC_DESCRIPTOR);
        kernel.register(CRASH_DESCRIPTOR);
        kernel.register(PFC_DESCRIPTOR);
        kernel.register(crate::nk_adapter::NK_SUPERVISOR_DESCRIPTOR);
        NornState {
            sync: SyncNorn::new(*b"sync"),
            mem: MemNorn::new(*b"memo"),
            kernel,
            limbic: LimbicSys::new(),
            crash: CrashSys::new(),
            pfc: PfcSys::new(),
            nk_supervisor: crate::nk_adapter::NkSupervisor::new(),
            registry,
            last_sync_caller: 0,
            last_sync_seq: 0,
        }
    }

    fn restore_learned() -> Self {
        let mut state = Self::new();
        match crate::learning::load_norn_state() {
            Ok(Some((sync, mem))) => {
                match <SyncNorn as Norn>::load(&sync) {
                    Ok(loaded) => state.sync = loaded,
                    Err(error) => {
                        eprintln!(
                            "orakernel: ignoring invalid saved Sync Norn state: {}",
                            error
                        )
                    }
                }
                match <MemNorn as Norn>::load(&mem) {
                    Ok(loaded) => state.mem = loaded,
                    Err(error) => {
                        eprintln!(
                            "orakernel: ignoring invalid saved Memory Norn state: {}",
                            error
                        )
                    }
                }
                eprintln!("orakernel: restored per-executable Norn learning");
            }
            Ok(None) => {}
            Err(error) => eprintln!("orakernel: saved Norn learning unavailable: {}", error),
        }
        state
    }
}

static NORNS: OnceLock<Mutex<NornState>> = OnceLock::new();

fn norns() -> &'static Mutex<NornState> {
    NORNS.get_or_init(|| Mutex::new(NornState::restore_learned()))
}

/// Whether the Norn integration is enabled. Read once from the
/// `ORAKERNEL_NORN` environment variable ("0" disables it, anything
/// else or unset enables it). Used for Phase 4 before/after
/// measurement: run a workload with `ORAKERNEL_NORN=0` for the
/// baseline, and without it for the Norn-integrated run.
static NORN_ENABLED: OnceLock<bool> = OnceLock::new();

pub fn norn_enabled() -> bool {
    *NORN_ENABLED.get_or_init(|| {
        std::env::var("ORAKERNEL_NORN")
            .map(|v| v != "0")
            .unwrap_or(true)
    })
}

/// Initialize Norn state before SUD can enter the SIGSYS dispatch path.
/// The first access constructs Norn instances and preallocates trace
/// storage, so it must happen during ordinary startup, not in a handler.
pub fn initialize() {
    if norn_enabled() {
        let _ = norns();
        let _ = trace_buf();
    }
}

// ------------------------------------------------------------------ event building

/// Read a u64 from a guest pointer. Returns 0 on a null pointer.
/// The caller must have already decided the pointer is one the real
/// handler would dereference (same null check the handler makes), so a
/// fault here is no more likely than a fault in the handler itself.
unsafe fn read_guest_u64(ptr: u64) -> u64 {
    if ptr == 0 {
        return 0;
    }
    // SAFETY: same dereference the real handler performs, after the
    // same null check. The guest pointer is trusted the way the
    // dispatcher already trusts it.
    unsafe { *(ptr as *const u64) }
}

/// Build the ApiEvent for a syscall, if a Norn owns it. Returns None
/// when no Norn owns the syscall (the dispatch falls through
/// untouched).
///
/// The args vector follows each Norn's expected layout, as proven by
/// its isolated tests:
/// - Sync: [DesiredAccess, ObjectAttributes*, ...] — the handle
///   out-pointer is omitted (the handle comes back in the result).
///   args[1] is the ObjectAttributes pointer; nonzero means the Norn
///   treats it as a named object.
/// - Memory allocate: [ProcessHandle, *BaseAddress, ZeroBits,
///   RegionSize-value, AllocationType, Protect] — *RegionSize is
///   dereferenced to the value, AllocationType/Protect are the stack
///   args. *BaseAddress is passed as the pointer (the Norn does not
///   read it; the allocated base comes back in the result).
/// - Memory free: [ProcessHandle, BaseAddress-value, RegionSize-value,
///   FreeType] — both out-pointers dereferenced to values.
/// - Memory query: [ProcessHandle, BaseAddress, Class, Info, Length,
///   ReturnLength] — the Length is the size the Norn classifies.
pub fn event_for(nr: u64, args: NtArgs) -> Option<ApiEvent> {
    let (api_name, owner) = api_for(nr)?;
    if !norn_enabled() {
        return None;
    }
    let caller = crate::learning::caller_id(win32k::current_thread_id());
    let ts = EVENT_SEQ.fetch_add(1, Ordering::Relaxed);
    // Build the args into a stack array -- no heap allocation.
    // event_for runs in SIGSYS signal context (via dispatch), so
    // it must not allocate. 6 is MAX_NORN_ARGS (nornnt).
    let mut arr = [0u64; 6];
    let n: usize = match owner {
        Owner::Sync => match api_name {
            "NtCreateMutant" => {
                arr[0] = args.arg2;
                arr[1] = args.arg3;
                arr[2] = args.arg4;
                3
            }
            "NtCreateEvent" => {
                arr[0] = args.arg2;
                arr[1] = args.arg3;
                arr[2] = args.arg4;
                arr[3] = args.stack_arg(0);
                4
            }
            "NtCreateSemaphore" => {
                arr[0] = args.arg2;
                arr[1] = args.arg3;
                arr[2] = args.arg4;
                arr[3] = args.stack_arg(0);
                4
            }
            _ => return None,
        },
        Owner::Mem => match api_name {
            "NtAllocateVirtualMemory" => {
                let size = unsafe { read_guest_u64(args.arg4) };
                arr[0] = args.arg1;
                arr[1] = args.arg2;
                arr[2] = args.arg3;
                arr[3] = size;
                arr[4] = args.stack_arg(0);
                arr[5] = args.stack_arg(1);
                6
            }
            "NtFreeVirtualMemory" => {
                let base = unsafe { read_guest_u64(args.arg2) };
                let size = unsafe { read_guest_u64(args.arg3) };
                arr[0] = args.arg1;
                arr[1] = base;
                arr[2] = size;
                arr[3] = args.arg4;
                4
            }
            "NtQueryVirtualMemory" => {
                arr[0] = args.arg1;
                arr[1] = args.arg2;
                arr[2] = args.arg3;
                arr[3] = args.arg4;
                arr[4] = args.stack_arg(0);
                arr[5] = args.stack_arg(1);
                6
            }
            _ => return None,
        },
    };
    Some(ApiEvent::new(api_name, &arr[..n], caller, ts))
}

// ------------------------------------------------------------------ pre / post dispatch

/// Consult the owning Norn before the real handler runs.
/// Returns Some(status) only when the Norn proposed a synthesis AND
/// the glue re-validated it against ground truth. Anything else
/// returns None and the ordinary handler runs.
pub fn pre_dispatch(event: &ApiEvent, nr: u64, args: NtArgs) -> Option<u64> {
    let (_name, owner) = api_for(nr)?;
    let mut st = match norns().try_lock() {
        Ok(g) => g,
        Err(_) => {
            // Re-entrant dispatch: skip the Norn, fall through.
            COUNTERS.fallbacks.fetch_add(1, Ordering::Relaxed);
            return None;
        }
    };
    COUNTERS.events_seen.fetch_add(1, Ordering::Relaxed);
    match owner {
        Owner::Sync => COUNTERS.sync_events.fetch_add(1, Ordering::Relaxed),
        Owner::Mem => COUNTERS.mem_events.fetch_add(1, Ordering::Relaxed),
    };
    let decision = match owner {
        Owner::Sync => st.sync.pre_dispatch(event),
        Owner::Mem => st.mem.pre_dispatch(event),
    };
    match decision {
        NornDecision::Synthesize(v) => {
            COUNTERS.synth_proposed.fetch_add(1, Ordering::Relaxed);
            // The Norn already ran its own Verifier. The glue
            // re-validates against ground truth before applying.
            let applied = match owner {
                Owner::Sync => apply_sync_synthesis(event, args, v),
                Owner::Mem => apply_mem_synthesis(event, args, v),
            };
            match applied {
                Some(status) => {
                    COUNTERS.synth_applied.fetch_add(1, Ordering::Relaxed);
                    Some(status)
                }
                None => {
                    COUNTERS
                        .synth_rejected_validation
                        .fetch_add(1, Ordering::Relaxed);
                    None
                }
            }
        }
        // PassThrough, Observe, ModifyArgs, Reroute: the ordinary
        // handler runs. (ModifyArgs/Reroute are not applied in this
        // phase — the Norns do not propose them for sync/memory, and
        // an untrusted adaptation falls through.)
        _ => None,
    }
}

/// Feed the outcome back to the owning Norn for learning.
/// `status` is the NTSTATUS the caller saw (0 = STATUS_SUCCESS).
/// For a success the value is read back from the out-pointer so the
/// Norn learns the real handle / base address.
pub fn post_dispatch(event: &ApiEvent, nr: u64, args: NtArgs, status: u64) {
    let (_name, owner) = match api_for(nr) {
        Some(x) => x,
        None => return,
    };
    let result: Result<u64, u32> = if status == STATUS_SUCCESS
        || status == STATUS_OBJECT_NAME_EXISTS
    {
        let value = match (owner, event.api_name) {
            (Owner::Sync, _) => unsafe { read_guest_u64(args.arg1) },
            (Owner::Mem, "NtAllocateVirtualMemory") => unsafe { read_guest_u64(args.arg2) },
            // Free/query: the value is the base that was acted on.
            (Owner::Mem, "NtFreeVirtualMemory") => event.args.get(1).copied().unwrap_or(0),
            (Owner::Mem, "NtQueryVirtualMemory") => args.arg2,
            _ => 0,
        };
        Ok(value)
    } else {
        Err(status as u32)
    };
    // Phase 3: record the RustyTree-side event for paired-trace
    // comparison. The value is the out-value the caller saw.
    let trace_value = match &result {
        Ok(v) => *v,
        Err(_) => 0,
    };
    // Record the event for paired-trace comparison. Push only while
    // the pre-allocated buffer has room -- never reallocate in signal
    // context. TraceEvent::new no longer allocates (fixed-size args,
    // &'static str name).
    if let Ok(mut buf) = trace_buf().try_lock() {
        if buf.len() < buf.capacity() {
            buf.push(TraceEvent::new(
                TraceSource::RustyTree,
                event.api_name,
                event.args_slice(),
                status as u32,
                trace_value,
                event.timestamp,
                event.caller_pid,
            ));
        }
    }
    let mut st = match norns().try_lock() {
        Ok(g) => g,
        Err(_) => return,
    };
    match owner {
        Owner::Sync => {
            st.sync.post_dispatch(event, result);
            // Social: a sync create from this caller, followed later
            // by an allocation from the same caller, is the
            // mutex-guarding-an-allocation pattern. Record the caller
            // so the memory side can recognise it.
            if result.is_ok() {
                st.last_sync_caller = event.caller_pid;
                st.last_sync_seq = event.timestamp;
            }
        }
        Owner::Mem => {
            // Social: an allocation from the same caller shortly after
            // a sync create is the shared pattern. Post a signal.
            if event.api_name == "NtAllocateVirtualMemory"
                && result.is_ok()
                && st.last_sync_caller != 0
                && st.last_sync_caller == event.caller_pid
                && event.timestamp.saturating_sub(st.last_sync_seq) <= 1000
            {
                st.registry.post_signal(
                    "mem",
                    "allocation followed a sync create from the same caller (mutex guarding an allocation)",
                );
                COUNTERS.social_signals.fetch_add(1, Ordering::Relaxed);
                st.last_sync_caller = 0;
            }
            st.mem.post_dispatch(event, result);
        }
    }
}

// ------------------------------------------------------------------ applying syntheses

/// Apply a Sync Norn synthesis. The cached handle alone is NOT
/// identity: the pattern key is (api, named, caller), so a different
/// name from the same caller would alias the wrong object, and
/// replaying the same handle value would double-close. Applied
/// only when ground truth proves identity: the ObjectAttributes
/// name resolves (through the Object Manager, the one table) to
/// the very object the cached handle names. Then a NEW handle to
/// that object is duplicated with the requested access and the
/// caller sees STATUS_OBJECT_NAME_EXISTS -- exactly what the real
/// handler returns for a named create of an existing object.
/// Anything else falls through to the real handler.
fn apply_sync_synthesis(event: &ApiEvent, args: NtArgs, handle: u64) -> Option<u64> {
    if handle == 0 || args.arg1 == 0 {
        return None;
    }
    let ty = match event.api_name {
        "NtCreateEvent" => ob::ObjectType::Event,
        "NtCreateMutant" => ob::ObjectType::Mutant,
        "NtCreateSemaphore" => ob::ObjectType::Semaphore,
        _ => return None,
    };
    let (root_handle, name) = crate::sud::object_attrs_name(args.arg3).ok()??;
    let mut mgr = ob::manager().lock().unwrap();
    let cached = mgr.reference_by_handle(handle)?;
    if cached.ty != ty {
        return None;
    }
    let root_obj;
    let root = if root_handle != 0 {
        root_obj = mgr.reference_by_handle(root_handle)?;
        Some(&root_obj)
    } else {
        None
    };
    let resolved = mgr.resolve_from(root, &name, true)?;
    if !std::sync::Arc::ptr_eq(&resolved, &cached) {
        return None;
    }
    let new_handle = mgr
        .duplicate_handle_with_access(handle, Some(args.arg2 as u32))
        .ok()?;
    unsafe {
        *(args.arg1 as *mut u64) = new_handle;
    }
    Some(STATUS_OBJECT_NAME_EXISTS)
}

/// True when [base, base+size) overlaps any live region in the
/// dispatcher's ground-truth region table.
fn region_overlaps_live(base: u64, size: u64) -> bool {
    let n = REGION_COUNT.load(Ordering::Relaxed);
    let end = base.saturating_add(size);
    let mut i = 0;
    while i < n {
        let rb = REGION_BASES[i].load(Ordering::Relaxed);
        let rs = REGION_SIZES[i].load(Ordering::Relaxed);
        if rb != 0 && base < rb + rs && end > rb {
            return true;
        }
        i += 1;
    }
    false
}

/// Record a region in the dispatcher's ground-truth region table.
/// Mirrors sud::region_insert (same slot discipline).
fn region_insert(base: u64, size: u64) {
    let n = REGION_COUNT.load(Ordering::Relaxed);
    if n >= 256 {
        return;
    }
    REGION_BASES[n].store(base, Ordering::Relaxed);
    REGION_SIZES[n].store(size, Ordering::Relaxed);
    REGION_COUNT.store(n + 1, Ordering::Relaxed);
}

/// Apply a Memory Norn synthesis: mmap the cached freed base at the
/// requested size, record it, write it back, return STATUS_SUCCESS.
/// Applied only when:
/// - the requested size is nonzero and the base is page-aligned, and
/// - the base lies inside the guest window, and
/// - [base, base+size) does not overlap any live region in the
///   ground-truth region table (re-validated here, not just in the
///   Norn's own model), and
/// - the mmap succeeds.
/// Anything else returns None (fall through to the real handler).
fn apply_mem_synthesis(_event: &ApiEvent, args: NtArgs, base: u64) -> Option<u64> {
    // Only allocate is ever synthesized (the Norn guarantees this).
    if base == 0 || base & 0xFFF != 0 {
        return None;
    }
    if args.arg2 == 0 || args.arg4 == 0 {
        return None;
    }
    let size = unsafe { read_guest_u64(args.arg4) };
    if size == 0 {
        return None;
    }
    let size = (size + 0xFFF) & !0xFFF;
    let win_base = GUEST_WINDOW_BASE.load(Ordering::Relaxed);
    let win_size = GUEST_WINDOW_SIZE.load(Ordering::Relaxed);
    if win_base == 0 || win_size == 0 {
        return None;
    }
    if base < win_base || base.saturating_add(size) > win_base + win_size {
        return None;
    }
    if region_overlaps_live(base, size) {
        return None;
    }
    let mapped = unsafe {
        mmap(
            base as *mut c_void,
            size as usize,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED,
            -1,
            0,
        )
    };
    if mapped == MAP_FAILED {
        return None;
    }
    region_insert(base, size);
    let bump = GUEST_BUMP.load(Ordering::Relaxed);
    if base + size > bump {
        GUEST_BUMP.store(base + size, Ordering::Relaxed);
    }
    unsafe {
        *(args.arg2 as *mut u64) = base;
        *(args.arg4 as *mut u64) = size;
    }
    Some(STATUS_SUCCESS)
}

// ------------------------------------------------------------------ stats / tick / trace

/// Snapshot the Phase 4 counters.
pub fn stats() -> NornStats {
    let load = |a: &AtomicU64| a.load(Ordering::Relaxed);
    NornStats {
        events_seen: load(&COUNTERS.events_seen),
        sync_events: load(&COUNTERS.sync_events),
        mem_events: load(&COUNTERS.mem_events),
        synth_proposed: load(&COUNTERS.synth_proposed),
        synth_applied: load(&COUNTERS.synth_applied),
        synth_rejected_verifier: load(&COUNTERS.synth_rejected_verifier),
        synth_rejected_validation: load(&COUNTERS.synth_rejected_validation),
        fallbacks: load(&COUNTERS.fallbacks),
        social_signals: load(&COUNTERS.social_signals),
    }
}

/// Drain pending social signals (oldest first). The engineering
/// window reads these; the Norns do not consume them yet (no
/// receive-signal method on the trait).
pub fn take_social_signals() -> Vec<(String, String)> {
    match norns().try_lock() {
        Ok(mut st) => st.registry.take_signals(),
        Err(_) => Vec::new(),
    }
}

/// Periodic brain tick (drives decay, consolidation, rest). Call on a
/// timer, not per dispatch — the dispatch path stays fast.
///
/// PR5: the tick goes through the brain kernel (`Kernel::advance`)
/// instead of calling each Norn's tick directly. The kernel drains
/// due bus events first, then ticks only the subsystems whose
/// min_interval elapsed or that were woken early by an event in their
/// mask. Same Norns, same tick logic — the schedule is now the
/// kernel's, not a flat "tick everything" loop.
///
/// pre/post_dispatch deliberately stay synchronous direct calls: a
/// decision is a return value (Synthesize or not), and the async bus
/// cannot return one. The bus carries signals between subsystems; it
/// never carries a dispatch decision.
pub fn tick() {
    // Documented cadence: 100 ms.
    tick_dt(0.1);
}

/// Advance the brain kernel by `dt` seconds (measured wall time when
/// the caller has it). Same wiring as `tick()`, explicit dt.
pub fn tick_dt(dt: f64) {
    if let Ok(mut st) = norns().try_lock() {
        let NornState {
            sync,
            mem,
            limbic,
            crash,
            pfc,
            nk_supervisor,
            kernel,
            ..
        } = &mut *st;
        // Forward bounded NK observations into the same Norn event bus before scheduling.
        crate::nk_adapter::adapter().drain_into_kernel(kernel);
        let subs: &mut [&mut dyn Subsystem] = &mut [
            sync as &mut dyn Subsystem,
            mem as &mut dyn Subsystem,
            limbic as &mut dyn Subsystem,
            crash as &mut dyn Subsystem,
            pfc as &mut dyn Subsystem,
            nk_supervisor as &mut dyn Subsystem,
        ];
        kernel.advance(dt, subs);
    }
}

/// Save both Norns' learned state (genome + brain + patterns) to bytes.
pub fn try_save() -> Option<(Vec<u8>, Vec<u8>)> {
    match norns().try_lock() {
        Ok(st) => Some((st.sync.save(), st.mem.save())),
        Err(_) => None,
    }
}

/// Save both Norns' learned state, returning empty buffers if a dispatch
/// currently owns the Norn lock. Background persistence uses `try_save`.
pub fn save() -> (Vec<u8>, Vec<u8>) {
    try_save().unwrap_or_default()
}

// ------------------------------------------------------------------ Phase 3: paired traces

/// The RustyTree-side trace recorded so far (all events the glue has
/// routed to a Norn). Dump this after a run and compare it against a
/// real Win10 reference trace with `norn_trace::compare`.
pub fn recorded_trace() -> Trace {
    let mut t = Trace::new();
    if let Ok(buf) = trace_buf().try_lock() {
        t.events = buf.clone();
    }
    t
}

/// Clear the recorded RustyTree-side trace (start a fresh capture).
pub fn clear_trace() {
    if let Ok(mut buf) = trace_buf().try_lock() {
        buf.clear();
    }
}

/// Persist a successful oracle result as per-EXE registry knowledge, record
/// its provenance, and let the Norn scheduler incorporate the observation.
pub fn oracle_observation(path: &str, name: &str, value: &str) {
    if let Err(error) = crate::learning::record_oracle_value(path, name, value) {
        eprintln!("nanokrnl: oracle learning persistence failed: {}", error);
    }
    let ts = EVENT_SEQ.fetch_add(1, Ordering::Relaxed);
    let path_hash = stable_hash(path.as_bytes());
    let name_hash = stable_hash(name.as_bytes());
    let value_hash = stable_hash(value.as_bytes());
    if let Ok(mut buf) = trace_buf().try_lock() {
        buf.push(TraceEvent::new(
            TraceSource::OracleVm,
            "NtQueryValueKey",
            &[path_hash, name_hash],
            STATUS_SUCCESS as u32,
            value_hash,
            ts,
            0,
        ));
    }
    if let Ok(mut state) = norns().try_lock() {
        state.kernel.post(Event::new(
            0.0,
            PRIORITY_SPIKE,
            region::ORACLE,
            BROADCAST,
            EventPayload::Spike(SpikeMsg {
                src_neuron: path_hash as u32,
                dst_neuron: region::LIMBIC as u32,
                weight: 0.1,
                delay_ms: 0.0,
            }),
        ));
        state.registry.post_signal(
            "oracle",
            &format!(
                "registry value learned for path={:016x} name={:016x}",
                path_hash, name_hash
            ),
        );
    }
    tick();
}

pub fn learned_oracle_value(path: &str, name: &str) -> Option<String> {
    crate::learning::learned_oracle_value(path, name)
}

fn stable_hash(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0xcbf29ce484222325u64, |hash, byte| {
            (hash ^ *byte as u64).wrapping_mul(0x100000001b3)
        })
}

/// Feed one validated difference into the owning Norn's perception
/// and memory (Phase 3, step 5). The Norn is fed the RUSTYTREE-side
/// event with the RUSTYTREE result — never the Win10 result. The
/// Win10 outcome is only the reference the comparator used to find
/// the gap; the Norn learns whether RustyTree's current behavior for
/// that pattern matches the reference (reward) or diverges from it
/// (pain). Win10 results are never replayed as return values and
/// never cached as outputs.
pub fn feed_difference(diff: &Difference) {
    let owner = match diff.api_name.as_str() {
        "NtCreateMutant" | "NtCreateEvent" | "NtCreateSemaphore" => Owner::Sync,
        "NtAllocateVirtualMemory" | "NtFreeVirtualMemory" | "NtQueryVirtualMemory" => Owner::Mem,
        _ => return,
    };
    // ApiEvent needs a &'static str; map the owned name to the
    // matching literal (the set is closed — only these six).
    let api_name: &'static str = match diff.api_name.as_str() {
        "NtCreateMutant" => "NtCreateMutant",
        "NtCreateEvent" => "NtCreateEvent",
        "NtCreateSemaphore" => "NtCreateSemaphore",
        "NtAllocateVirtualMemory" => "NtAllocateVirtualMemory",
        "NtFreeVirtualMemory" => "NtFreeVirtualMemory",
        "NtQueryVirtualMemory" => "NtQueryVirtualMemory",
        _ => return,
    };
    let ts = EVENT_SEQ.fetch_add(1, Ordering::Relaxed);
    let event = ApiEvent::new(api_name, &diff.args, 0, ts);
    let result: Result<u64, u32> = if diff.rustytree_status == STATUS_SUCCESS as u32
        || diff.rustytree_status == STATUS_OBJECT_NAME_EXISTS as u32
    {
        Ok(diff.rustytree_value)
    } else {
        Err(diff.rustytree_status)
    };
    if let Ok(mut st) = norns().try_lock() {
        match owner {
            Owner::Sync => st.sync.post_dispatch(&event, result),
            Owner::Mem => st.mem.post_dispatch(&event, result),
        }
    }
}

#[cfg(test)]
mod synthesis_identity_tests {
    use super::*;
    use crate::sud::{ObjectAttributes, UnicodeString};

    #[test]
    fn synthesis_requires_name_identity_and_duplicates() {
        // One named event in the global manager.
        let (h1, _o) = {
            let mut mgr = ob::manager().lock().unwrap();
            match mgr.create_or_open_object(
                None, ob::ObjectType::Event,
                Some("\\BaseNamedObjects\\Issue14SynthEvent"),
                ob::ObjectData::Event { signaled: false, manual_reset: true },
                ob::SYNCHRONIZE | 0x2,
            ) {
                Ok((h, o, _)) => (h, o),
                Err(s) => panic!("create failed {:#x}", s),
            }
        };
        let make_attrs = |name: &str| {
            let units: Vec<u16> = name.encode_utf16().collect();
            let us = Box::new(UnicodeString {
                length: (units.len() * 2) as u16,
                maximum_length: (units.len() * 2) as u16,
                buffer: units.as_ptr() as *mut u16,
            });
            let attrs = Box::new(ObjectAttributes {
                length: 48, root_directory: 0,
                object_name: &*us as *const UnicodeString as *mut UnicodeString,
                attributes: 0,
                security_descriptor: std::ptr::null_mut(),
                security_qos: std::ptr::null_mut(),
            });
            (units, us, attrs)
        };
        let event = ApiEvent::new("NtCreateEvent", &[0x0010_0000, 1, 0, 0], 7, 1);
        // Same name: synthesis duplicates -> new handle + NAME_EXISTS.
        let (_u, _us, attrs) = make_attrs("\\BaseNamedObjects\\Issue14SynthEvent");
        let mut out: u64 = 0;
        let args = NtArgs {
            arg1: &mut out as *mut u64 as u64,
            arg2: 0x0010_0000,
            arg3: &*attrs as *const ObjectAttributes as u64,
            arg4: 0, rsp: 0,
        };
        assert_eq!(apply_sync_synthesis(&event, args, h1),
                   Some(STATUS_OBJECT_NAME_EXISTS));
        assert_ne!(out, h1);
        assert!(std::sync::Arc::ptr_eq(
            &ob::resolve_handle_global(h1).unwrap(),
            &ob::resolve_handle_global(out).unwrap()));
        let h2 = out;
        // Different name, same caller pattern: must NOT alias.
        let (_u, _us, attrs) = make_attrs("\\BaseNamedObjects\\Issue14OtherEvent");
        let mut out2: u64 = 0;
        let args = NtArgs {
            arg1: &mut out2 as *mut u64 as u64,
            arg2: 0x0010_0000,
            arg3: &*attrs as *const ObjectAttributes as u64,
            arg4: 0, rsp: 0,
        };
        assert_eq!(apply_sync_synthesis(&event, args, h1), None);
        assert_eq!(out2, 0);
        let _ = ob::close_handle_global(h1);
        let _ = ob::close_handle_global(h2);
    }
}
