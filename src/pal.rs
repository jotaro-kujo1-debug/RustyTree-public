//! PAL: the library-OS platform boundary (stitch slice 4).
//!
//! Shape (Mikal order 2026-12-19 ~21:00 PST, "build the PAL
//! first"): Drawbridge cut verified against Microsoft Research —
//! NTUM user-mode NT kernel + Win32 subsystem as user-mode
//! library inside a picoprocess, closed host ABI of 45 downcalls
//! and 3 upcalls (LibOsInitialize, LibOsThreadStart,
//! LibOsExceptionDispatch). SQLPAL is the shipped descendant.
//! RustyTree's Linux-boss translator is that shape: NT semantics
//! in userspace + win32u user-mode win32k in the same process,
//! PAL down to Linux/Wayland. The NK guest + Spectre control
//! channel is bootstrap/oracle; Norns weaver migrates each
//! operation from dirty guest answer to clean library-OS answer.
//!
//! Invariants (docs/STITCH-WIN32K.md, Norns weaver):
//! - Opaque broker-issued tokens, never guest/host pointers.
//!   A token is (id, generation); freeing bumps the generation,
//!   stale tokens fail closed.
//! - Async operations carry correlation ID + generation; stale
//!   completions are rejected.
//! - Per-operation dirty/dual-run/clean dispatch (WeaverTable),
//!   wired to the win32k crossing allowlist: allowlisted
//!   services start Dirty (guest crossing), everything else is
//!   Clean (local). Dual-run compares and fails closed on
//!   divergence. Kill switch = route back to Dirty.
//!
//! Slice 6: full 45-downcall ABI named (DOWN_CALLS), plus 5
//! RustyTree extensions (EXTENSION_DOWN_CALLS). Real Linux
//! implementations for all but ThreadRaiseException (no safe
//! host equivalent for raising SEH in another thread: honest
//! NotImplemented) and ObjectReference on memory/thread tokens
//! (no refcounted region/thread object yet).
//!
//! Real vs stubbed, honestly:
//! - Real Linux: mmap/munmap/mprotect memory, std threads,
//!   eventfd events, futex-backed (std Mutex/Condvar) semaphore,
//!   file streams (attributes/enumerate/rename/delete/setlength/
//!   flush/getevent/map), clock_gettime, /dev/urandom, child
//!   processes (host process, NOT picoprocess isolation yet).
//! - Real queues, no device yet: surface damage notify and
//!   input event read are broker queues; Wayland surface export
//!   and evdev/Wayland input feed are later slices. Nothing here
//!   pretends a frame reached a compositor.

use std::collections::HashMap;
use std::ffi::c_void;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::win32k_crossing::crossing_allowed;

// ---------------------------------------------------------------- tokens

/// Opaque broker-issued handle. Never a pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Token {
    pub id: u64,
    pub generation: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PalError {
    /// Token unknown or generation stale: fail closed.
    StaleToken,
    InvalidArgument,
    OutOfBounds,
    Timeout,
    WouldBlock,
    Io(i32),
    /// Dual-run dirty vs clean divergence: fail closed.
    Divergence,
    NotImplemented(&'static str),
}

struct Slot<T> {
    generation: u32,
    value: Option<T>,
}

/// Broker token table: issue, resolve with generation check,
/// free bumps generation so every outstanding copy goes stale.
pub struct TokenTable<T> {
    slots: HashMap<u64, Slot<T>>,
    next_id: u64,
}

impl<T> Default for TokenTable<T> {
    fn default() -> Self {
        Self { slots: HashMap::new(), next_id: 1 }
    }
}

impl<T> TokenTable<T> {
    pub fn issue(&mut self, value: T) -> Token {
        let id = self.next_id;
        self.next_id += 1;
        self.slots.insert(id, Slot { generation: 1, value: Some(value) });
        Token { id, generation: 1 }
    }

    pub fn get(&self, token: Token) -> Result<&T, PalError> {
        match self.slots.get(&token.id) {
            Some(slot) if slot.generation == token.generation => {
                slot.value.as_ref().ok_or(PalError::StaleToken)
            }
            _ => Err(PalError::StaleToken),
        }
    }

    pub fn get_mut(&mut self, token: Token) -> Result<&mut T, PalError> {
        match self.slots.get_mut(&token.id) {
            Some(slot) if slot.generation == token.generation => {
                slot.value.as_mut().ok_or(PalError::StaleToken)
            }
            _ => Err(PalError::StaleToken),
        }
    }

    pub fn free(&mut self, token: Token) -> Result<T, PalError> {
        match self.slots.get_mut(&token.id) {
            Some(slot) if slot.generation == token.generation => {
                let value = slot.value.take().ok_or(PalError::StaleToken)?;
                slot.generation = slot.generation.wrapping_add(1).max(1);
                Ok(value)
            }
            _ => Err(PalError::StaleToken),
        }
    }

    pub fn live(&self) -> usize {
        self.slots.values().filter(|s| s.value.is_some()).count()
    }
}

// ---------------------------------------------------------------- async ops

/// One in-flight async operation: correlation ID + generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AsyncOp {
    pub correlation: u64,
    pub generation: u32,
}

/// Registry of in-flight ops. Completion must present the exact
/// (correlation, generation); a reused correlation slot bumps
/// generation so a late completion from the previous tenant is
/// rejected, never delivered to the new one.
#[derive(Default)]
pub struct AsyncRegistry {
    slots: HashMap<u64, Slot<()>>,
    next: u64,
}

impl AsyncRegistry {
    pub fn begin(&mut self) -> AsyncOp {
        self.next += 1;
        let correlation = self.next;
        self.slots.insert(correlation, Slot { generation: 1, value: Some(()) });
        AsyncOp { correlation, generation: 1 }
    }

    /// Reuse a correlation slot for a new op (generation bumps).
    pub fn begin_reuse(&mut self, correlation: u64) -> AsyncOp {
        let slot = self
            .slots
            .entry(correlation)
            .or_insert(Slot { generation: 0, value: None });
        slot.generation = slot.generation.wrapping_add(1).max(1);
        slot.value = Some(());
        AsyncOp { correlation, generation: slot.generation }
    }

    pub fn complete(&mut self, op: AsyncOp) -> Result<(), PalError> {
        match self.slots.get_mut(&op.correlation) {
            Some(slot) if slot.generation == op.generation && slot.value.is_some() => {
                slot.value = None;
                Ok(())
            }
            _ => Err(PalError::StaleToken),
        }
    }

    pub fn in_flight(&self) -> usize {
        self.slots.values().filter(|s| s.value.is_some()).count()
    }
}

// ---------------------------------------------------------------- ABI surface

/// Downcalls: library OS -> host. Drawbridge Dk* naming kept so
/// the boundary stays recognisable; this is the RustyTree subset
/// slice 6 completes the named 45.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Downcall {
    VirtualMemoryAlloc,
    VirtualMemoryFree,
    VirtualMemoryProtect,
    ThreadCreate,
    ThreadDelayExecution,
    ThreadYieldExecution,
    ThreadExit,
    ThreadGetParameter,
    ThreadRaiseException,
    ThreadResume,
    NotificationEventCreate,
    SynchronizationEventCreate,
    SemaphoreCreate,
    SemaphoreRelease,
    SemaphorePeek,
    EventSet,
    EventClear,
    EventPeek,
    ObjectsWaitAny,
    AbortEventRegister,
    StreamOpen,
    StreamRead,
    StreamWrite,
    StreamMap,
    StreamMapPeBinary,
    StreamUnmap,
    StreamSetLength,
    StreamFlush,
    StreamDelete,
    StreamGetEvent,
    StreamRename,
    StreamEnumerateChildren,
    StreamAttributesQuery,
    StreamAttributesQueryByHandle,
    SystemTimeQuery,
    RandomBitsRead,
    InstructionCacheFlush,
    ObjectReference,
    ObjectClose,
    InputEventRead,
    FrameBufferNotifyUpdate,
    ProcessCreate,
    ProcessGetExitCode,
    ProcessExit,
    DebugStringPrint,
    // RustyTree extensions beyond the Drawbridge 45.
    NotificationEventSet,
    NotificationEventWait,
    SemaphoreWait,
    StreamClose,
    DisplayMonitorsQuery,
}

/// The Drawbridge 45, named in full (slice 6). Sources: MSR
/// Drawbridge page (45 downcalls) + VEE14 ABI slide categories
/// (memory 3, threading, stream 14, other) + Graphene/Gramine
/// PAL map for ThreadResume/ProcessExit spellings.
pub const DOWN_CALLS: &[Downcall] = &[
    Downcall::VirtualMemoryAlloc,
    Downcall::VirtualMemoryFree,
    Downcall::VirtualMemoryProtect,
    Downcall::ThreadCreate,
    Downcall::ThreadDelayExecution,
    Downcall::ThreadYieldExecution,
    Downcall::ThreadExit,
    Downcall::ThreadGetParameter,
    Downcall::ThreadRaiseException,
    Downcall::ThreadResume,
    Downcall::NotificationEventCreate,
    Downcall::SynchronizationEventCreate,
    Downcall::SemaphoreCreate,
    Downcall::SemaphoreRelease,
    Downcall::SemaphorePeek,
    Downcall::EventSet,
    Downcall::EventClear,
    Downcall::EventPeek,
    Downcall::ObjectsWaitAny,
    Downcall::AbortEventRegister,
    Downcall::StreamOpen,
    Downcall::StreamRead,
    Downcall::StreamWrite,
    Downcall::StreamMap,
    Downcall::StreamMapPeBinary,
    Downcall::StreamUnmap,
    Downcall::StreamSetLength,
    Downcall::StreamFlush,
    Downcall::StreamDelete,
    Downcall::StreamGetEvent,
    Downcall::StreamRename,
    Downcall::StreamEnumerateChildren,
    Downcall::StreamAttributesQuery,
    Downcall::StreamAttributesQueryByHandle,
    Downcall::SystemTimeQuery,
    Downcall::RandomBitsRead,
    Downcall::InstructionCacheFlush,
    Downcall::ObjectReference,
    Downcall::ObjectClose,
    Downcall::InputEventRead,
    Downcall::FrameBufferNotifyUpdate,
    Downcall::ProcessCreate,
    Downcall::ProcessGetExitCode,
    Downcall::ProcessExit,
    Downcall::DebugStringPrint,
];

/// RustyTree extensions: convenience/answer-source calls that
/// are not part of the Drawbridge 45 and never pretend to be.
pub const EXTENSION_DOWN_CALLS: &[Downcall] = &[
    Downcall::NotificationEventSet,
    Downcall::NotificationEventWait,
    Downcall::SemaphoreWait,
    Downcall::StreamClose,
    Downcall::DisplayMonitorsQuery,
];

/// Upcalls: host -> library OS. The Drawbridge three.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Upcall {
    LibOsInitialize,
    LibOsThreadStart,
    LibOsExceptionDispatch,
}

pub const UP_CALLS: &[Upcall] = &[
    Upcall::LibOsInitialize,
    Upcall::LibOsThreadStart,
    Upcall::LibOsExceptionDispatch,
];

/// What the library OS must provide. Default bodies are honest
/// errors, never fake success.
pub trait LibOsUpcalls: Send + Sync {
    fn lib_os_initialize(&self) -> Result<(), PalError> {
        Err(PalError::NotImplemented("LibOsInitialize"))
    }
    fn lib_os_thread_start(&self, _thread: Token) -> Result<(), PalError> {
        Err(PalError::NotImplemented("LibOsThreadStart"))
    }
    fn lib_os_exception_dispatch(&self, _code: u32) -> Result<(), PalError> {
        Err(PalError::NotImplemented("LibOsExceptionDispatch"))
    }
}

// ---------------------------------------------------------------- Norns weaver

/// Per-operation migration route. Dirty = guest crossing answer,
/// Clean = library-OS local answer, DualRun = both, compare,
/// fail closed on divergence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpRoute {
    Dirty,
    DualRun,
    Clean,
}

/// Weaver dispatch table keyed by win32k service number, wired
/// to the crossing allowlist: allowlisted services start Dirty,
/// all others Clean (they never cross). Migration moves a
/// service Dirty -> DualRun -> Clean; kill switch moves it back.
#[derive(Debug, Default)]
pub struct WeaverTable {
    routes: HashMap<u32, OpRoute>,
    divergences: u64,
    dual_run_matches: u64,
    dirty_served: u64,
    clean_served: u64,
    dual_served: u64,
}

impl WeaverTable {
    pub fn route_for(&self, service: u32) -> OpRoute {
        if let Some(route) = self.routes.get(&service) {
            return *route;
        }
        if crossing_allowed(service) {
            OpRoute::Dirty
        } else {
            OpRoute::Clean
        }
    }

    pub fn set_route(&mut self, service: u32, route: OpRoute) {
        self.routes.insert(service, route);
    }

    /// Kill switch: back to the dirty guest answer.
    pub fn kill_switch(&mut self, service: u32) {
        self.routes.insert(service, OpRoute::Dirty);
    }

    /// Dual-run verdict. Equal values pass and count a match;
    /// divergence counts and fails closed.
    pub fn dual_run_check<T: PartialEq>(
        &mut self,
        dirty: &T,
        clean: &T,
    ) -> Result<(), PalError> {
        if dirty == clean {
            self.dual_run_matches += 1;
            Ok(())
        } else {
            self.divergences += 1;
            Err(PalError::Divergence)
        }
    }

    pub fn divergences(&self) -> u64 {
        self.divergences
    }

    pub fn dual_run_matches(&self) -> u64 {
        self.dual_run_matches
    }

    pub fn record_dirty_served(&mut self) { self.dirty_served += 1; }
    pub fn record_clean_served(&mut self) { self.clean_served += 1; }
    pub fn record_dual_served(&mut self) { self.dual_served += 1; }
    pub fn dirty_served(&self) -> u64 { self.dirty_served }
    pub fn clean_served(&self) -> u64 { self.clean_served }
    pub fn dual_served(&self) -> u64 { self.dual_served }
}

// ---------------------------------------------------------------- display

/// One host display as the clean library-OS answer source sees
/// it. Same rect shape NtUserEnumDisplayMonitors marshals, so
/// dual-run comparison is value equality, no translation fudge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayMonitor {
    pub left: i64,
    pub top: i64,
    pub right: i64,
    pub bottom: i64,
    pub primary: bool,
}

/// Parse "1920x1080+0+0,1280x720+1920+0" (shell geometry config).
pub fn parse_display_monitors(spec: &str) -> Result<Vec<DisplayMonitor>, PalError> {
    let mut out = Vec::new();
    for (i, part) in spec.split(',').filter(|p| !p.trim().is_empty()).enumerate() {
        let part = part.trim();
        let (size, pos) = part.split_once('+').ok_or(PalError::InvalidArgument)?;
        let (w, h) = size.split_once('x').ok_or(PalError::InvalidArgument)?;
        let (x, y) = pos.split_once('+').ok_or(PalError::InvalidArgument)?;
        let parse = |v: &str| v.trim().parse::<i64>().map_err(|_| PalError::InvalidArgument);
        let (w, h, x, y) = (parse(w)?, parse(h)?, parse(x)?, parse(y)?);
        if w <= 0 || h <= 0 {
            return Err(PalError::InvalidArgument);
        }
        out.push(DisplayMonitor {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
            primary: i == 0,
        });
    }
    if out.is_empty() {
        return Err(PalError::InvalidArgument);
    }
    Ok(out)
}

/// Clean local monitor answer: real host display info.
/// Order: RUSTYTREE_DISPLAY_MONITORS shell geometry config if
/// set, else connected DRM outputs from /sys/class/drm (first
/// advertised mode per connector, laid out left to right).
/// Headless with neither: honest NotImplemented, never an
/// invented 1920x1080.
pub fn host_display_monitors() -> Result<Vec<DisplayMonitor>, PalError> {
    if let Ok(spec) = std::env::var("RUSTYTREE_DISPLAY_MONITORS") {
        if !spec.trim().is_empty() {
            return parse_display_monitors(&spec);
        }
    }
    let mut monitors = Vec::new();
    let mut x: i64 = 0;
    if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
        let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            // Connector dirs look like card0-HDMI-A-1; skip card0 itself.
            if !name.contains('-') {
                continue;
            }
            let status = std::fs::read_to_string(path.join("status")).unwrap_or_default();
            if status.trim() != "connected" {
                continue;
            }
            let modes = std::fs::read_to_string(path.join("modes")).unwrap_or_default();
            let first = modes.lines().next().unwrap_or("").trim();
            let Some((w, h)) = first.split_once('x') else { continue };
            let (Ok(w), Ok(h)) = (w.parse::<i64>(), h.parse::<i64>()) else { continue };
            if w <= 0 || h <= 0 {
                continue;
            }
            monitors.push(DisplayMonitor {
                left: x,
                top: 0,
                right: x + w,
                bottom: h,
                primary: monitors.is_empty(),
            });
            x += w;
        }
    }
    if monitors.is_empty() {
        return Err(PalError::NotImplemented(
            "DisplayMonitorsQuery: no connected DRM output (headless)",
        ));
    }
    Ok(monitors)
}

// ---------------------------------------------------------------- Linux PAL

extern "C" {
    fn mmap(
        addr: *mut c_void,
        length: usize,
        prot: i32,
        flags: i32,
        fd: i32,
        offset: i64,
    ) -> *mut c_void;
    fn munmap(addr: *mut c_void, length: usize) -> i32;
    fn mprotect(addr: *mut c_void, length: usize, prot: i32) -> i32;
    fn eventfd(initval: u32, flags: i32) -> i32;
    fn read(fd: i32, buf: *mut c_void, count: usize) -> isize;
    fn write(fd: i32, buf: *const c_void, count: usize) -> isize;
    fn close(fd: i32) -> i32;
    fn poll(fds: *mut PollFd, nfds: u64, timeout: i32) -> i32;
    fn clock_gettime(clk: i32, ts: *mut Timespec) -> i32;
}

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

#[repr(C)]
struct Timespec {
    tv_sec: i64,
    tv_nsec: i64,
}

const PROT_NONE: i32 = 0;
const PROT_READ: i32 = 1;
const PROT_WRITE: i32 = 2;
const PROT_EXEC: i32 = 4;
const MAP_PRIVATE: i32 = 0x02;
const MAP_ANONYMOUS: i32 = 0x20;
const EFD_NONBLOCK: i32 = 0o4000;
const EFD_CLOEXEC: i32 = 0o2000000;
const POLLIN: i16 = 0x1;
const CLOCK_REALTIME: i32 = 0;
const CLOCK_MONOTONIC: i32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemProt(pub u32);
impl MemProt {
    pub const NONE: Self = Self(0);
    pub const READ: Self = Self(1);
    pub const WRITE: Self = Self(2);
    pub const EXEC: Self = Self(4);
    pub const RW: Self = Self(1 | 2);
    fn to_linux(self) -> i32 {
        let mut p = PROT_NONE;
        if self.0 & 1 != 0 {
            p |= PROT_READ;
        }
        if self.0 & 2 != 0 {
            p |= PROT_WRITE;
        }
        if self.0 & 4 != 0 {
            p |= PROT_EXEC;
        }
        p
    }
}

struct MemRegion {
    ptr: usize,
    len: usize,
    prot: MemProt,
}

// Region pointer is only dereferenced through checked PAL calls
// under the table lock; the region itself is Send by construction
// (anonymous mmap owned by this process).
unsafe impl Send for MemRegion {}

struct EventObj {
    fd: i32,
    manual_reset: bool,
    signaled: AtomicBool,
}

struct SemObj {
    state: Mutex<i64>,
    cond: Condvar,
    max: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DamageRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputEvent {
    pub kind: u32,
    pub code: u32,
    pub value: i64,
}

struct SurfaceObj {
    damage: Vec<DamageRect>,
    frames_notified: u64,
}

struct ThreadObj {
    handle: Option<std::thread::JoinHandle<()>>,
    parameter: u64,
    gate: Arc<(Mutex<bool>, Condvar)>,
}

struct StreamObj {
    file: File,
    path: String,
}

/// Stream metadata (DkStreamAttributesQuery[ByHandle]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamAttributes {
    pub len: u64,
    pub is_dir: bool,
    pub readonly: bool,
}

/// Object kinds for DkObjectClose / DkObjectReference. Token
/// ids are per-table, so the kind is part of the address; a
/// kind/token mismatch fails closed as StaleToken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectKind {
    Memory,
    Thread,
    Event,
    Semaphore,
    Stream,
    Surface,
    Process,
}

fn attrs_of(md: &std::fs::Metadata) -> StreamAttributes {
    StreamAttributes {
        len: md.len(),
        is_dir: md.is_dir(),
        readonly: md.permissions().readonly(),
    }
}

/// Linux implementation of the PAL downcall surface. One broker
/// per picoprocess; all object kinds share the token discipline.
pub struct LinuxPal {
    memory: Mutex<TokenTable<MemRegion>>,
    threads: Mutex<TokenTable<ThreadObj>>,
    events: Mutex<TokenTable<Arc<EventObj>>>,
    semaphores: Mutex<TokenTable<Arc<SemObj>>>,
    streams: Mutex<TokenTable<StreamObj>>,
    processes: Mutex<TokenTable<std::process::Child>>,
    abort_events: Mutex<Vec<Token>>,
    surfaces: Mutex<TokenTable<SurfaceObj>>,
    input: Mutex<std::collections::VecDeque<InputEvent>>,
    input_cond: Condvar,
    pub weaver: Mutex<WeaverTable>,
    pub async_ops: Mutex<AsyncRegistry>,
    downcall_counts: Mutex<HashMap<Downcall, u64>>,
    started: Instant,
}

impl Default for LinuxPal {
    fn default() -> Self {
        Self::new()
    }
}

impl LinuxPal {
    pub fn new() -> Self {
        Self {
            memory: Mutex::new(TokenTable::default()),
            threads: Mutex::new(TokenTable::default()),
            events: Mutex::new(TokenTable::default()),
            semaphores: Mutex::new(TokenTable::default()),
            streams: Mutex::new(TokenTable::default()),
            processes: Mutex::new(TokenTable::default()),
            abort_events: Mutex::new(Vec::new()),
            surfaces: Mutex::new(TokenTable::default()),
            input: Mutex::new(std::collections::VecDeque::new()),
            input_cond: Condvar::new(),
            weaver: Mutex::new(WeaverTable::default()),
            async_ops: Mutex::new(AsyncRegistry::default()),
            downcall_counts: Mutex::new(HashMap::new()),
            started: Instant::now(),
        }
    }

    fn count(&self, call: Downcall) {
        *self.downcall_counts.lock().unwrap().entry(call).or_insert(0) += 1;
    }

    pub fn downcall_count(&self, call: Downcall) -> u64 {
        self.downcall_counts.lock().unwrap().get(&call).copied().unwrap_or(0)
    }

    // ---- memory (real mmap/munmap/mprotect)

    pub fn virtual_memory_alloc(&self, len: usize, prot: MemProt) -> Result<Token, PalError> {
        self.count(Downcall::VirtualMemoryAlloc);
        if len == 0 {
            return Err(PalError::InvalidArgument);
        }
        let page = 4096usize;
        let rounded = len.div_ceil(page) * page;
        let ptr = unsafe {
            mmap(
                std::ptr::null_mut(),
                rounded,
                prot.to_linux(),
                MAP_PRIVATE | MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        if ptr as isize == -1 || ptr.is_null() {
            return Err(PalError::Io(12)); // ENOMEM
        }
        Ok(self.memory.lock().unwrap().issue(MemRegion {
            ptr: ptr as usize,
            len: rounded,
            prot,
        }))
    }

    pub fn virtual_memory_protect(&self, token: Token, prot: MemProt) -> Result<(), PalError> {
        self.count(Downcall::VirtualMemoryProtect);
        let mut table = self.memory.lock().unwrap();
        let region = table.get_mut(token)?;
        let rc = unsafe { mprotect(region.ptr as *mut c_void, region.len, prot.to_linux()) };
        if rc != 0 {
            return Err(PalError::Io(13)); // EACCES
        }
        region.prot = prot;
        Ok(())
    }

    pub fn virtual_memory_free(&self, token: Token) -> Result<(), PalError> {
        self.count(Downcall::VirtualMemoryFree);
        let region = self.memory.lock().unwrap().free(token)?;
        let rc = unsafe { munmap(region.ptr as *mut c_void, region.len) };
        if rc != 0 {
            return Err(PalError::Io(22)); // EINVAL
        }
        Ok(())
    }

    /// Checked write into a region. Bounds + WRITE prot enforced;
    /// the raw pointer never leaves the PAL.
    pub fn memory_write(&self, token: Token, offset: usize, data: &[u8]) -> Result<(), PalError> {
        let table = self.memory.lock().unwrap();
        let region = table.get(token)?;
        if region.prot.0 & MemProt::WRITE.0 == 0 {
            return Err(PalError::Io(13));
        }
        let end = offset.checked_add(data.len()).ok_or(PalError::OutOfBounds)?;
        if end > region.len {
            return Err(PalError::OutOfBounds);
        }
        unsafe {
            std::ptr::copy_nonoverlapping(
                data.as_ptr(),
                (region.ptr + offset) as *mut u8,
                data.len(),
            );
        }
        Ok(())
    }

    pub fn memory_read(&self, token: Token, offset: usize, buf: &mut [u8]) -> Result<(), PalError> {
        let table = self.memory.lock().unwrap();
        let region = table.get(token)?;
        if region.prot.0 & MemProt::READ.0 == 0 {
            return Err(PalError::Io(13));
        }
        let end = offset.checked_add(buf.len()).ok_or(PalError::OutOfBounds)?;
        if end > region.len {
            return Err(PalError::OutOfBounds);
        }
        unsafe {
            std::ptr::copy_nonoverlapping(
                (region.ptr + offset) as *const u8,
                buf.as_mut_ptr(),
                buf.len(),
            );
        }
        Ok(())
    }

    // ---- threads (real std threads; entry runs the LibOsThreadStart upcall shape)

    pub fn thread_create<F>(&self, entry: F) -> Result<Token, PalError>
    where
        F: FnOnce() + Send + 'static,
    {
        self.thread_create_inner(entry, 0, false)
    }

    /// Create with a LibOsThreadStart parameter, retrievable via
    /// thread_get_parameter (DkThreadGetParameter).
    pub fn thread_create_with_parameter<F>(&self, entry: F, parameter: u64) -> Result<Token, PalError>
    where
        F: FnOnce() + Send + 'static,
    {
        self.thread_create_inner(entry, parameter, false)
    }

    /// Create suspended; entry runs only after thread_resume
    /// (DkThreadResume). Real gate, not a flag nobody checks.
    pub fn thread_create_suspended<F>(&self, entry: F, parameter: u64) -> Result<Token, PalError>
    where
        F: FnOnce() + Send + 'static,
    {
        self.thread_create_inner(entry, parameter, true)
    }

    fn thread_create_inner<F>(&self, entry: F, parameter: u64, suspended: bool) -> Result<Token, PalError>
    where
        F: FnOnce() + Send + 'static,
    {
        self.count(Downcall::ThreadCreate);
        let gate = Arc::new((Mutex::new(!suspended), Condvar::new()));
        let gate2 = gate.clone();
        let handle = std::thread::spawn(move || {
            let (lock, cond) = &*gate2;
            let mut open = lock.lock().unwrap();
            while !*open {
                open = cond.wait(open).unwrap();
            }
            drop(open);
            entry();
        });
        Ok(self.threads.lock().unwrap().issue(ThreadObj {
            handle: Some(handle),
            parameter,
            gate,
        }))
    }

    pub fn thread_resume(&self, token: Token) -> Result<(), PalError> {
        self.count(Downcall::ThreadResume);
        let table = self.threads.lock().unwrap();
        let obj = table.get(token)?;
        let (lock, cond) = &*obj.gate;
        *lock.lock().unwrap() = true;
        cond.notify_all();
        Ok(())
    }

    pub fn thread_get_parameter(&self, token: Token) -> Result<u64, PalError> {
        self.count(Downcall::ThreadGetParameter);
        Ok(self.threads.lock().unwrap().get(token)?.parameter)
    }

    /// Honest NotImplemented: raising an SEH exception in
    /// another thread has no safe Linux host equivalent.
    pub fn thread_raise_exception(&self, _token: Token, _code: u32) -> Result<(), PalError> {
        self.count(Downcall::ThreadRaiseException);
        Err(PalError::NotImplemented("ThreadRaiseException"))
    }

    /// Join a created thread. ThreadExit is the entry returning;
    /// there is no forced kill in the PAL ABI.
    pub fn thread_wait(&self, token: Token) -> Result<(), PalError> {
        self.count(Downcall::ThreadExit);
        let mut table = self.threads.lock().unwrap();
        let obj = table.get_mut(token)?;
        let handle = obj.handle.take().ok_or(PalError::StaleToken)?;
        drop(table);
        handle.join().map_err(|_| PalError::Io(3)) // ESRCH-ish: thread panicked
    }

    pub fn thread_yield(&self) {
        self.count(Downcall::ThreadYieldExecution);
        std::thread::yield_now();
    }

    pub fn thread_delay(&self, dur: Duration) {
        self.count(Downcall::ThreadDelayExecution);
        std::thread::sleep(dur);
    }

    // ---- sync (eventfd events, futex-backed semaphore)

    pub fn notification_event_create(&self, manual_reset: bool) -> Result<Token, PalError> {
        self.count(Downcall::NotificationEventCreate);
        let fd = unsafe { eventfd(0, EFD_NONBLOCK | EFD_CLOEXEC) };
        if fd < 0 {
            return Err(PalError::Io(24)); // EMFILE
        }
        Ok(self.events.lock().unwrap().issue(Arc::new(EventObj {
            fd,
            manual_reset,
            signaled: AtomicBool::new(false),
        })))
    }

    pub fn notification_event_set(&self, token: Token) -> Result<(), PalError> {
        self.count(Downcall::NotificationEventSet);
        self.count(Downcall::EventSet);
        let obj = self.events.lock().unwrap().get(token)?.clone();
        obj.signaled.store(true, Ordering::SeqCst);
        let one: u64 = 1;
        unsafe {
            write(obj.fd, &one as *const u64 as *const c_void, 8);
        }
        Ok(())
    }

    pub fn notification_event_wait(
        &self,
        token: Token,
        timeout: Option<Duration>,
    ) -> Result<(), PalError> {
        self.count(Downcall::NotificationEventWait);
        let obj = self.events.lock().unwrap().get(token)?.clone();
        if obj.signaled.load(Ordering::SeqCst) {
            if !obj.manual_reset {
                obj.signaled.store(false, Ordering::SeqCst);
                let mut buf = [0u8; 8];
                unsafe {
                    read(obj.fd, buf.as_mut_ptr() as *mut c_void, 8);
                }
            }
            return Ok(());
        }
        let timeout_ms = timeout.map(|d| d.as_millis() as i32).unwrap_or(-1);
        let mut pfd = PollFd { fd: obj.fd, events: POLLIN, revents: 0 };
        let rc = unsafe { poll(&mut pfd, 1, timeout_ms) };
        if rc == 0 {
            return Err(PalError::Timeout);
        }
        if rc < 0 {
            return Err(PalError::Io(4)); // EINTR
        }
        if !obj.manual_reset {
            obj.signaled.store(false, Ordering::SeqCst);
            let mut buf = [0u8; 8];
            unsafe {
                read(obj.fd, buf.as_mut_ptr() as *mut c_void, 8);
            }
        }
        Ok(())
    }

    pub fn semaphore_create(&self, initial: i64, max: i64) -> Result<Token, PalError> {
        self.count(Downcall::SemaphoreCreate);
        if initial < 0 || max <= 0 || initial > max {
            return Err(PalError::InvalidArgument);
        }
        Ok(self.semaphores.lock().unwrap().issue(Arc::new(SemObj {
            state: Mutex::new(initial),
            cond: Condvar::new(),
            max,
        })))
    }

    pub fn semaphore_release(&self, token: Token, count: i64) -> Result<i64, PalError> {
        self.count(Downcall::SemaphoreRelease);
        let obj = self.semaphores.lock().unwrap().get(token)?.clone();
        let mut state = obj.state.lock().unwrap();
        let prev = *state;
        if prev + count > obj.max {
            return Err(PalError::InvalidArgument);
        }
        *state += count;
        obj.cond.notify_all();
        Ok(prev)
    }

    pub fn semaphore_wait(
        &self,
        token: Token,
        timeout: Option<Duration>,
    ) -> Result<(), PalError> {
        self.count(Downcall::SemaphoreWait);
        let obj = self.semaphores.lock().unwrap().get(token)?.clone();
        let deadline = timeout.map(|d| Instant::now() + d);
        let mut state = obj.state.lock().unwrap();
        loop {
            if *state > 0 {
                *state -= 1;
                return Ok(());
            }
            match deadline {
                None => {
                    state = obj.cond.wait(state).unwrap();
                }
                Some(dl) => {
                    let now = Instant::now();
                    if now >= dl {
                        return Err(PalError::Timeout);
                    }
                    let (guard, _) = obj.cond.wait_timeout(state, dl - now).unwrap();
                    state = guard;
                }
            }
        }
    }

    // ---- streams (real files)

    pub fn stream_open(&self, path: &str, write_access: bool) -> Result<Token, PalError> {
        self.count(Downcall::StreamOpen);
        let file = if write_access {
            std::fs::OpenOptions::new().read(true).write(true).create(true).open(path)
        } else {
            File::open(path)
        }
        .map_err(|e| PalError::Io(e.raw_os_error().unwrap_or(2)))?;
        Ok(self.streams.lock().unwrap().issue(StreamObj {
            file,
            path: path.to_string(),
        }))
    }

    pub fn stream_read(&self, token: Token, buf: &mut [u8]) -> Result<usize, PalError> {
        self.count(Downcall::StreamRead);
        let mut table = self.streams.lock().unwrap();
        let file = &mut table.get_mut(token)?.file;
        file.read(buf).map_err(|e| PalError::Io(e.raw_os_error().unwrap_or(5)))
    }

    pub fn stream_write(&self, token: Token, data: &[u8]) -> Result<usize, PalError> {
        self.count(Downcall::StreamWrite);
        let mut table = self.streams.lock().unwrap();
        let file = &mut table.get_mut(token)?.file;
        file.write(data).map_err(|e| PalError::Io(e.raw_os_error().unwrap_or(5)))
    }

    pub fn stream_seek(&self, token: Token, offset: u64) -> Result<u64, PalError> {
        let mut table = self.streams.lock().unwrap();
        let file = &mut table.get_mut(token)?.file;
        file.seek(SeekFrom::Start(offset))
            .map_err(|e| PalError::Io(e.raw_os_error().unwrap_or(5)))
    }

    pub fn stream_close(&self, token: Token) -> Result<(), PalError> {
        self.count(Downcall::StreamClose);
        let _file = self.streams.lock().unwrap().free(token)?;
        Ok(())
    }

    // ---- time (real clock_gettime)

    /// (realtime_ns, monotonic_ns)
    pub fn system_time_query(&self) -> (i128, i128) {
        self.count(Downcall::SystemTimeQuery);
        fn query(clk: i32) -> i128 {
            let mut ts = Timespec { tv_sec: 0, tv_nsec: 0 };
            unsafe {
                clock_gettime(clk, &mut ts);
            }
            ts.tv_sec as i128 * 1_000_000_000 + ts.tv_nsec as i128
        }
        (query(CLOCK_REALTIME), query(CLOCK_MONOTONIC))
    }

    pub fn uptime(&self) -> Duration {
        self.started.elapsed()
    }

    // ---- surfaces (broker damage queue; Wayland export later slice)

    /// Clean EnumDisplayMonitors answer source (slice 5).
    pub fn display_monitors_query(&self) -> Result<Vec<DisplayMonitor>, PalError> {
        self.count(Downcall::DisplayMonitorsQuery);
        host_display_monitors()
    }

    pub fn surface_create(&self) -> Token {
        self.surfaces.lock().unwrap().issue(SurfaceObj {
            damage: Vec::new(),
            frames_notified: 0,
        })
    }

    pub fn framebuffer_notify_update(
        &self,
        token: Token,
        damage: DamageRect,
    ) -> Result<u64, PalError> {
        self.count(Downcall::FrameBufferNotifyUpdate);
        let mut table = self.surfaces.lock().unwrap();
        let surface = table.get_mut(token)?;
        surface.damage.push(damage);
        surface.frames_notified += 1;
        Ok(surface.frames_notified)
    }

    /// Drain pending damage for the compositor backend. Empty
    /// vec means no frame owed; never invents damage.
    pub fn surface_drain_damage(&self, token: Token) -> Result<Vec<DamageRect>, PalError> {
        let mut table = self.surfaces.lock().unwrap();
        let surface = table.get_mut(token)?;
        Ok(std::mem::take(&mut surface.damage))
    }

    // ---- input (broker queue; evdev/Wayland feed later slice)

    /// Host side: compositor/input backend pushes an event.
    pub fn input_push(&self, event: InputEvent) {
        self.input.lock().unwrap().push_back(event);
        self.input_cond.notify_all();
    }

    pub fn input_event_read(&self, timeout: Option<Duration>) -> Result<InputEvent, PalError> {
        self.count(Downcall::InputEventRead);
        let deadline = timeout.map(|d| Instant::now() + d);
        let mut queue = self.input.lock().unwrap();
        loop {
            if let Some(event) = queue.pop_front() {
                return Ok(event);
            }
            match deadline {
                None => {
                    queue = self.input_cond.wait(queue).unwrap();
                }
                Some(dl) => {
                    let now = Instant::now();
                    if now >= dl {
                        return Err(PalError::Timeout);
                    }
                    let (guard, _) = self.input_cond.wait_timeout(queue, dl - now).unwrap();
                    queue = guard;
                }
            }
        }
    }

    // ---- slice 6: remaining Drawbridge downcalls

    /// DkSynchronizationEventCreate: auto-reset event.
    pub fn synchronization_event_create(&self) -> Result<Token, PalError> {
        self.count(Downcall::SynchronizationEventCreate);
        let fd = unsafe { eventfd(0, EFD_NONBLOCK | EFD_CLOEXEC) };
        if fd < 0 {
            return Err(PalError::Io(24));
        }
        Ok(self.events.lock().unwrap().issue(Arc::new(EventObj {
            fd,
            manual_reset: false,
            signaled: AtomicBool::new(false),
        })))
    }

    /// DkEventClear.
    pub fn event_clear(&self, token: Token) -> Result<(), PalError> {
        self.count(Downcall::EventClear);
        let obj = self.events.lock().unwrap().get(token)?.clone();
        obj.signaled.store(false, Ordering::SeqCst);
        let mut buf = [0u8; 8];
        unsafe {
            read(obj.fd, buf.as_mut_ptr() as *mut c_void, 8);
        }
        Ok(())
    }

    /// DkEventPeek: signaled state without consuming.
    pub fn event_peek(&self, token: Token) -> Result<bool, PalError> {
        self.count(Downcall::EventPeek);
        let obj = self.events.lock().unwrap().get(token)?.clone();
        Ok(obj.signaled.load(Ordering::SeqCst))
    }

    /// DkSemaphorePeek: current count without consuming.
    pub fn semaphore_peek(&self, token: Token) -> Result<i64, PalError> {
        self.count(Downcall::SemaphorePeek);
        let obj = self.semaphores.lock().unwrap().get(token)?.clone();
        let count = *obj.state.lock().unwrap();
        Ok(count)
    }

    /// DkObjectsWaitAny over event tokens. Returns index of the
    /// signaled event; auto-reset winner is consumed.
    pub fn objects_wait_any(
        &self,
        tokens: &[Token],
        timeout: Option<Duration>,
    ) -> Result<usize, PalError> {
        self.count(Downcall::ObjectsWaitAny);
        if tokens.is_empty() {
            return Err(PalError::InvalidArgument);
        }
        let objs: Vec<Arc<EventObj>> = {
            let table = self.events.lock().unwrap();
            tokens.iter().map(|t| table.get(*t).cloned()).collect::<Result<_, _>>()?
        };
        let deadline = timeout.map(|d| Instant::now() + d);
        loop {
            for (i, obj) in objs.iter().enumerate() {
                if obj.signaled.load(Ordering::SeqCst) {
                    if !obj.manual_reset {
                        obj.signaled.store(false, Ordering::SeqCst);
                        let mut buf = [0u8; 8];
                        unsafe {
                            read(obj.fd, buf.as_mut_ptr() as *mut c_void, 8);
                        }
                    }
                    return Ok(i);
                }
            }
            let timeout_ms = match deadline {
                None => -1,
                Some(dl) => {
                    let now = Instant::now();
                    if now >= dl {
                        return Err(PalError::Timeout);
                    }
                    (dl - now).as_millis() as i32
                }
            };
            let mut pfds: Vec<PollFd> = objs
                .iter()
                .map(|o| PollFd { fd: o.fd, events: POLLIN, revents: 0 })
                .collect();
            let rc = unsafe { poll(pfds.as_mut_ptr(), pfds.len() as u64, timeout_ms) };
            if rc == 0 {
                return Err(PalError::Timeout);
            }
            if rc < 0 {
                return Err(PalError::Io(4));
            }
            // A set() may have raced the signaled flag; loop and
            // re-check flags. If poll woke but no flag is set
            // (stale eventfd count), drain and keep waiting
            // until deadline rather than spinning: poll again
            // with the fd drained.
            let mut any_flag = false;
            for (obj, pfd) in objs.iter().zip(pfds.iter()) {
                if pfd.revents & POLLIN != 0 {
                    if obj.signaled.load(Ordering::SeqCst) {
                        any_flag = true;
                    } else {
                        let mut buf = [0u8; 8];
                        unsafe {
                            read(obj.fd, buf.as_mut_ptr() as *mut c_void, 8);
                        }
                    }
                }
            }
            if !any_flag && deadline.is_none() {
                // No deadline and nothing signaled: block in poll
                // again (fds drained above, so no busy spin).
                continue;
            }
        }
    }

    /// DkAbortEventRegister: event fired when the host aborts
    /// the picoprocess. Registry is real; abort_event_trigger
    /// is the host side. No signal handler installed yet, so
    /// SIGABRT does not fire these automatically (honest).
    pub fn abort_event_register(&self, token: Token) -> Result<(), PalError> {
        self.count(Downcall::AbortEventRegister);
        self.events.lock().unwrap().get(token)?;
        self.abort_events.lock().unwrap().push(token);
        Ok(())
    }

    pub fn abort_event_trigger(&self) -> usize {
        let tokens = self.abort_events.lock().unwrap().clone();
        let mut fired = 0;
        for token in tokens {
            if self.notification_event_set(token).is_ok() {
                fired += 1;
            }
        }
        fired
    }

    /// DkStreamAttributesQuery by path.
    pub fn stream_attributes_query(&self, path: &str) -> Result<StreamAttributes, PalError> {
        self.count(Downcall::StreamAttributesQuery);
        let md = std::fs::metadata(path)
            .map_err(|e| PalError::Io(e.raw_os_error().unwrap_or(2)))?;
        Ok(attrs_of(&md))
    }

    /// DkStreamAttributesQueryByHandle.
    pub fn stream_attributes_query_by_handle(
        &self,
        token: Token,
    ) -> Result<StreamAttributes, PalError> {
        self.count(Downcall::StreamAttributesQueryByHandle);
        let table = self.streams.lock().unwrap();
        let obj = table.get(token)?;
        let md = obj
            .file
            .metadata()
            .map_err(|e| PalError::Io(e.raw_os_error().unwrap_or(5)))?;
        Ok(attrs_of(&md))
    }

    /// DkStreamEnumerateChildren: sorted child names of the
    /// directory stream (or of a directory path stream token).
    pub fn stream_enumerate_children(&self, token: Token) -> Result<Vec<String>, PalError> {
        self.count(Downcall::StreamEnumerateChildren);
        let path = self.streams.lock().unwrap().get(token)?.path.clone();
        let mut names: Vec<String> = std::fs::read_dir(&path)
            .map_err(|e| PalError::Io(e.raw_os_error().unwrap_or(20)))?
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        Ok(names)
    }

    /// DkStreamRename.
    pub fn stream_rename(&self, token: Token, new_path: &str) -> Result<(), PalError> {
        self.count(Downcall::StreamRename);
        let mut table = self.streams.lock().unwrap();
        let obj = table.get_mut(token)?;
        std::fs::rename(&obj.path, new_path)
            .map_err(|e| PalError::Io(e.raw_os_error().unwrap_or(5)))?;
        obj.path = new_path.to_string();
        Ok(())
    }

    /// DkStreamDelete: close + unlink. Token goes stale.
    pub fn stream_delete(&self, token: Token) -> Result<(), PalError> {
        self.count(Downcall::StreamDelete);
        let obj = self.streams.lock().unwrap().free(token)?;
        let path = obj.path.clone();
        drop(obj);
        std::fs::remove_file(&path)
            .map_err(|e| PalError::Io(e.raw_os_error().unwrap_or(2)))
    }

    /// DkStreamSetLength.
    pub fn stream_set_length(&self, token: Token, len: u64) -> Result<(), PalError> {
        self.count(Downcall::StreamSetLength);
        let table = self.streams.lock().unwrap();
        let obj = table.get(token)?;
        obj.file
            .set_len(len)
            .map_err(|e| PalError::Io(e.raw_os_error().unwrap_or(5)))
    }

    /// DkStreamFlush: flush + fsync.
    pub fn stream_flush(&self, token: Token) -> Result<(), PalError> {
        self.count(Downcall::StreamFlush);
        let mut table = self.streams.lock().unwrap();
        let obj = table.get_mut(token)?;
        obj.file
            .flush()
            .and_then(|_| obj.file.sync_all())
            .map_err(|e| PalError::Io(e.raw_os_error().unwrap_or(5)))
    }

    /// DkStreamGetEvent: event token signaled iff the stream
    /// fd is readable right now (poll). Snapshot semantics,
    /// documented: not a live readiness subscription yet.
    pub fn stream_get_event(&self, token: Token) -> Result<Token, PalError> {
        self.count(Downcall::StreamGetEvent);
        use std::os::unix::io::AsRawFd;
        let readable = {
            let table = self.streams.lock().unwrap();
            let obj = table.get(token)?;
            let mut pfd = PollFd { fd: obj.file.as_raw_fd(), events: POLLIN, revents: 0 };
            let rc = unsafe { poll(&mut pfd, 1, 0) };
            rc > 0 && pfd.revents & POLLIN != 0
        };
        let ev = self.notification_event_create(true)?;
        if readable {
            self.notification_event_set(ev)?;
        }
        Ok(ev)
    }

    /// DkStreamMap: mmap the stream file MAP_SHARED, issued as
    /// a memory token (checked memory_read/write apply).
    pub fn stream_map(&self, token: Token, prot: MemProt) -> Result<Token, PalError> {
        self.count(Downcall::StreamMap);
        use std::os::unix::io::AsRawFd;
        let (fd, len) = {
            let table = self.streams.lock().unwrap();
            let obj = table.get(token)?;
            let len = obj.file.metadata().map(|m| m.len()).unwrap_or(0);
            (obj.file.as_raw_fd(), len)
        };
        if len == 0 {
            return Err(PalError::InvalidArgument);
        }
        const MAP_SHARED: i32 = 0x01;
        let ptr = unsafe {
            mmap(std::ptr::null_mut(), len as usize, prot.to_linux(), MAP_SHARED, fd, 0)
        };
        if ptr as isize == -1 || ptr.is_null() {
            return Err(PalError::Io(12));
        }
        Ok(self.memory.lock().unwrap().issue(MemRegion {
            ptr: ptr as usize,
            len: len as usize,
            prot,
        }))
    }

    /// DkStreamMapPeBinary: map only if the stream really is a
    /// PE (MZ + PE signature at e_lfanew); else fail closed.
    pub fn stream_map_pe_binary(&self, token: Token) -> Result<Token, PalError> {
        self.count(Downcall::StreamMapPeBinary);
        let mut head = [0u8; 0x40];
        let n = {
            let mut table = self.streams.lock().unwrap();
            let obj = table.get_mut(token)?;
            obj.file.seek(SeekFrom::Start(0))
                .map_err(|e| PalError::Io(e.raw_os_error().unwrap_or(5)))?;
            obj.file.read(&mut head)
                .map_err(|e| PalError::Io(e.raw_os_error().unwrap_or(5)))?
        };
        if n < 0x40 || &head[0..2] != b"MZ" {
            return Err(PalError::InvalidArgument);
        }
        let pe_off = u32::from_le_bytes(head[0x3c..0x40].try_into().unwrap()) as u64;
        let mut sig = [0u8; 4];
        {
            let mut table = self.streams.lock().unwrap();
            let obj = table.get_mut(token)?;
            obj.file.seek(SeekFrom::Start(pe_off))
                .map_err(|e| PalError::Io(e.raw_os_error().unwrap_or(5)))?;
            obj.file.read_exact(&mut sig)
                .map_err(|_| PalError::InvalidArgument)?;
        }
        if &sig != b"PE\0\0" {
            return Err(PalError::InvalidArgument);
        }
        self.stream_map(token, MemProt::READ)
    }

    /// DkStreamUnmap: unmap a stream_map memory token.
    pub fn stream_unmap(&self, token: Token) -> Result<(), PalError> {
        self.count(Downcall::StreamUnmap);
        let region = self.memory.lock().unwrap().free(token)?;
        let rc = unsafe { munmap(region.ptr as *mut c_void, region.len) };
        if rc != 0 {
            return Err(PalError::Io(22));
        }
        Ok(())
    }

    /// DkRandomBitsRead: /dev/urandom.
    pub fn random_bits_read(&self, buf: &mut [u8]) -> Result<(), PalError> {
        self.count(Downcall::RandomBitsRead);
        let mut f = File::open("/dev/urandom").map_err(|e| PalError::Io(e.raw_os_error().unwrap_or(2)))?;
        f.read_exact(buf).map_err(|e| PalError::Io(e.raw_os_error().unwrap_or(5)))
    }

    /// DkInstructionCacheFlush: x86-64 icache is coherent;
    /// SeqCst fence is the real host operation needed.
    pub fn instruction_cache_flush(&self) {
        self.count(Downcall::InstructionCacheFlush);
        std::sync::atomic::fence(Ordering::SeqCst);
    }

    /// DkObjectReference: new token for the same object.
    /// Real for event/semaphore (Arc) and stream (dup fd via
    /// try_clone). Memory/thread/surface/process have no
    /// refcounted host object yet: honest NotImplemented.
    pub fn object_reference(&self, kind: ObjectKind, token: Token) -> Result<Token, PalError> {
        self.count(Downcall::ObjectReference);
        match kind {
            ObjectKind::Event => {
                let obj = self.events.lock().unwrap().get(token)?.clone();
                Ok(self.events.lock().unwrap().issue(obj))
            }
            ObjectKind::Semaphore => {
                let obj = self.semaphores.lock().unwrap().get(token)?.clone();
                Ok(self.semaphores.lock().unwrap().issue(obj))
            }
            ObjectKind::Stream => {
                let (file, path) = {
                    let table = self.streams.lock().unwrap();
                    let obj = table.get(token)?;
                    (obj.file.try_clone().map_err(|e| PalError::Io(e.raw_os_error().unwrap_or(24)))?,
                     obj.path.clone())
                };
                Ok(self.streams.lock().unwrap().issue(StreamObj { file, path }))
            }
            _ => Err(PalError::NotImplemented("ObjectReference: kind not refcounted yet")),
        }
    }

    /// DkObjectClose: kind-addressed close, stale fails closed.
    pub fn object_close(&self, kind: ObjectKind, token: Token) -> Result<(), PalError> {
        self.count(Downcall::ObjectClose);
        match kind {
            ObjectKind::Memory => self.virtual_memory_free(token),
            ObjectKind::Thread => {
                let obj = self.threads.lock().unwrap().free(token)?;
                // Closing a thread token joins it if not waited.
                if let Some(handle) = obj.handle {
                    let (lock, cond) = &*obj.gate;
                    *lock.lock().unwrap() = true;
                    cond.notify_all();
                    handle.join().map_err(|_| PalError::Io(3))?;
                }
                Ok(())
            }
            ObjectKind::Event => {
                self.events.lock().unwrap().free(token)?;
                Ok(())
            }
            ObjectKind::Semaphore => {
                self.semaphores.lock().unwrap().free(token)?;
                Ok(())
            }
            ObjectKind::Stream => self.stream_close(token),
            ObjectKind::Surface => {
                self.surfaces.lock().unwrap().free(token)?;
                Ok(())
            }
            ObjectKind::Process => {
                let mut child = self.processes.lock().unwrap().free(token)?;
                let _ = child.kill();
                let _ = child.wait();
                Ok(())
            }
        }
    }

    /// DkProcessCreate: real host child process. Honest limit:
    /// no picoprocess isolation (seccomp/namespace) yet.
    pub fn process_create(&self, program: &str, args: &[&str]) -> Result<Token, PalError> {
        self.count(Downcall::ProcessCreate);
        let child = std::process::Command::new(program)
            .args(args)
            .spawn()
            .map_err(|e| PalError::Io(e.raw_os_error().unwrap_or(2)))?;
        Ok(self.processes.lock().unwrap().issue(child))
    }

    /// DkProcessGetExitCode: None while running (unless wait).
    pub fn process_get_exit_code(
        &self,
        token: Token,
        wait: bool,
    ) -> Result<Option<i32>, PalError> {
        self.count(Downcall::ProcessGetExitCode);
        let mut table = self.processes.lock().unwrap();
        let child = table.get_mut(token)?;
        if wait {
            let status = child.wait().map_err(|e| PalError::Io(e.raw_os_error().unwrap_or(10)))?;
            Ok(status.code())
        } else {
            match child.try_wait() {
                Ok(Some(status)) => Ok(status.code()),
                Ok(None) => Ok(None),
                Err(e) => Err(PalError::Io(e.raw_os_error().unwrap_or(10))),
            }
        }
    }

    /// DkProcessExit: real process exit. Never returns.
    pub fn process_exit(&self, code: i32) -> ! {
        self.count(Downcall::ProcessExit);
        std::process::exit(code)
    }

    /// DkDebugStringPrint.
    pub fn debug_string_print(&self, msg: &str) {
        self.count(Downcall::DebugStringPrint);
        eprintln!("[pal] {msg}");
    }
}

impl Drop for EventObj {
    fn drop(&mut self) {
        unsafe {
            close(self.fd);
        }
    }
}

// Correlation counter shared shape for callers that mint their
// own async ops outside a registry instance.
pub static NEXT_CORRELATION: AtomicU64 = AtomicU64::new(1);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abi_surface_counts() {
        assert_eq!(DOWN_CALLS.len(), 45);
        assert_eq!(EXTENSION_DOWN_CALLS.len(), 5);
        assert_eq!(UP_CALLS.len(), 3);
        assert_eq!(UP_CALLS[0], Upcall::LibOsInitialize);
    }

    #[test]
    fn token_generation_stale_fails_closed() {
        let mut table: TokenTable<u32> = TokenTable::default();
        let tok = table.issue(7);
        assert_eq!(table.get(tok), Ok(&7));
        assert_eq!(table.free(tok), Ok(7));
        assert_eq!(table.get(tok), Err(PalError::StaleToken));
        assert_eq!(table.free(tok), Err(PalError::StaleToken));
        assert_eq!(table.live(), 0);
    }

    #[test]
    fn async_stale_completion_rejected() {
        let mut reg = AsyncRegistry::default();
        let op1 = reg.begin();
        assert_eq!(reg.complete(op1), Ok(()));
        assert_eq!(reg.complete(op1), Err(PalError::StaleToken));
        let op2 = reg.begin_reuse(op1.correlation);
        assert_ne!(op1.generation, op2.generation);
        assert_eq!(reg.complete(op1), Err(PalError::StaleToken));
        assert_eq!(reg.complete(op2), Ok(()));
        assert_eq!(reg.in_flight(), 0);
    }

    #[test]
    fn weaver_routes_allowlist_dirty_rest_clean() {
        let mut weaver = WeaverTable::default();
        // NtUserEnumDisplayMonitors is allowlisted: starts Dirty.
        assert_eq!(weaver.route_for(0x104a), OpRoute::Dirty);
        // CreateWindowEx/DestroyWindow allowlisted: start Dirty.
        assert_eq!(weaver.route_for(0x1074), OpRoute::Dirty);
        assert_eq!(weaver.route_for(0x109a), OpRoute::Dirty);
        weaver.set_route(0x104a, OpRoute::DualRun);
        assert_eq!(weaver.route_for(0x104a), OpRoute::DualRun);
        assert_eq!(weaver.dual_run_check(&1920u64, &1920u64), Ok(()));
        assert_eq!(weaver.dual_run_check(&1920u64, &1280u64), Err(PalError::Divergence));
        assert_eq!(weaver.dual_run_matches(), 1);
        assert_eq!(weaver.divergences(), 1);
        weaver.kill_switch(0x104a);
        assert_eq!(weaver.route_for(0x104a), OpRoute::Dirty);
    }

    #[test]
    fn memory_real_mmap_roundtrip_and_protect() {
        let pal = LinuxPal::new();
        let tok = pal.virtual_memory_alloc(8192, MemProt::RW).unwrap();
        pal.memory_write(tok, 16, b"rustytree").unwrap();
        let mut buf = [0u8; 9];
        pal.memory_read(tok, 16, &mut buf).unwrap();
        assert_eq!(&buf, b"rustytree");
        assert_eq!(pal.memory_write(tok, 8192, b"x"), Err(PalError::OutOfBounds));
        pal.virtual_memory_protect(tok, MemProt::READ).unwrap();
        assert_eq!(pal.memory_write(tok, 0, b"x"), Err(PalError::Io(13)));
        pal.virtual_memory_free(tok).unwrap();
        assert_eq!(pal.memory_read(tok, 0, &mut buf), Err(PalError::StaleToken));
        assert_eq!(pal.downcall_count(Downcall::VirtualMemoryAlloc), 1);
    }

    #[test]
    fn thread_create_wait_and_delay() {
        let pal = LinuxPal::new();
        let flag = Arc::new(AtomicBool::new(false));
        let flag2 = flag.clone();
        let tok = pal
            .thread_create(move || {
                flag2.store(true, Ordering::SeqCst);
            })
            .unwrap();
        pal.thread_wait(tok).unwrap();
        assert!(flag.load(Ordering::SeqCst));
        pal.thread_yield();
        let t0 = Instant::now();
        pal.thread_delay(Duration::from_millis(5));
        assert!(t0.elapsed() >= Duration::from_millis(5));
    }

    #[test]
    fn event_and_semaphore_real_sync() {
        let pal = LinuxPal::new();
        let ev = pal.notification_event_create(false).unwrap();
        assert_eq!(
            pal.notification_event_wait(ev, Some(Duration::from_millis(10))),
            Err(PalError::Timeout)
        );
        pal.notification_event_set(ev).unwrap();
        pal.notification_event_wait(ev, Some(Duration::from_millis(100))).unwrap();
        // auto-reset consumed it
        assert_eq!(
            pal.notification_event_wait(ev, Some(Duration::from_millis(10))),
            Err(PalError::Timeout)
        );

        let sem = pal.semaphore_create(1, 2).unwrap();
        pal.semaphore_wait(sem, Some(Duration::from_millis(10))).unwrap();
        assert_eq!(
            pal.semaphore_wait(sem, Some(Duration::from_millis(10))),
            Err(PalError::Timeout)
        );
        assert_eq!(pal.semaphore_release(sem, 2), Ok(0));
        assert_eq!(pal.semaphore_release(sem, 1), Err(PalError::InvalidArgument));
        pal.semaphore_wait(sem, None).unwrap();
    }

    #[test]
    fn stream_real_file_roundtrip() {
        let pal = LinuxPal::new();
        let path = std::env::temp_dir().join(format!("rustytree-pal-{}.tmp", std::process::id()));
        let path_str = path.to_string_lossy().to_string();
        let tok = pal.stream_open(&path_str, true).unwrap();
        assert_eq!(pal.stream_write(tok, b"pal-stream").unwrap(), 10);
        pal.stream_seek(tok, 0).unwrap();
        let mut buf = [0u8; 10];
        assert_eq!(pal.stream_read(tok, &mut buf).unwrap(), 10);
        assert_eq!(&buf, b"pal-stream");
        pal.stream_close(tok).unwrap();
        assert_eq!(pal.stream_read(tok, &mut buf), Err(PalError::StaleToken));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn time_query_monotonic_advances() {
        let pal = LinuxPal::new();
        let (real1, mono1) = pal.system_time_query();
        assert!(real1 > 0);
        pal.thread_delay(Duration::from_millis(2));
        let (_, mono2) = pal.system_time_query();
        assert!(mono2 > mono1);
    }

    #[test]
    fn surface_damage_and_input_queues() {
        let pal = LinuxPal::new();
        let surf = pal.surface_create();
        let rect = DamageRect { x: 0, y: 0, width: 1920, height: 1080 };
        assert_eq!(pal.framebuffer_notify_update(surf, rect), Ok(1));
        assert_eq!(pal.surface_drain_damage(surf).unwrap(), vec![rect]);
        assert!(pal.surface_drain_damage(surf).unwrap().is_empty());

        assert_eq!(
            pal.input_event_read(Some(Duration::from_millis(10))),
            Err(PalError::Timeout)
        );
        pal.input_push(InputEvent { kind: 1, code: 30, value: 1 });
        assert_eq!(
            pal.input_event_read(Some(Duration::from_millis(100))).unwrap(),
            InputEvent { kind: 1, code: 30, value: 1 }
        );
    }

    #[test]
    fn display_monitors_parse_and_headless_honest() {
        let m = parse_display_monitors("1920x1080+0+0,1280x720+1920+0").unwrap();
        assert_eq!(m.len(), 2);
        assert_eq!((m[0].right, m[0].bottom, m[0].primary), (1920, 1080, true));
        assert_eq!((m[1].left, m[1].right, m[1].primary), (1920, 3200, false));
        assert_eq!(parse_display_monitors("bogus"), Err(PalError::InvalidArgument));
        assert_eq!(parse_display_monitors("0x0+0+0"), Err(PalError::InvalidArgument));
        // Host query: real monitors or honest headless error,
        // never invented geometry.
        match host_display_monitors() {
            Ok(monitors) => {
                assert!(!monitors.is_empty());
                assert!(monitors.iter().all(|m| m.right > m.left && m.bottom > m.top));
                assert_eq!(monitors.iter().filter(|m| m.primary).count(), 1);
            }
            Err(PalError::NotImplemented(_)) => {}
            Err(other) => panic!("unexpected host_display_monitors error: {other:?}"),
        }
        let pal = LinuxPal::new();
        let _ = pal.display_monitors_query();
        assert_eq!(pal.downcall_count(Downcall::DisplayMonitorsQuery), 1);
    }


    #[test]
    fn slice6_stream_downcalls_real() {
        let pal = LinuxPal::new();
        let dir = std::env::temp_dir().join(format!("rustytree-pal6-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        let path_str = path.to_string_lossy().to_string();
        let tok = pal.stream_open(&path_str, true).unwrap();
        pal.stream_write(tok, b"hello-pal").unwrap();
        pal.stream_flush(tok).unwrap();
        let attrs = pal.stream_attributes_query(&path_str).unwrap();
        assert_eq!(attrs.len, 9);
        assert!(!attrs.is_dir);
        assert_eq!(pal.stream_attributes_query_by_handle(tok).unwrap().len, 9);
        pal.stream_set_length(tok, 5).unwrap();
        assert_eq!(pal.stream_attributes_query_by_handle(tok).unwrap().len, 5);
        // enumerate via directory stream token
        std::fs::write(dir.join("b.txt"), b"x").unwrap();
        let dtok = pal.stream_open(&dir.to_string_lossy(), false).unwrap();
        assert_eq!(pal.stream_enumerate_children(dtok).unwrap(), vec!["a.txt", "b.txt"]);
        // getevent: regular file readable
        let ev = pal.stream_get_event(tok).unwrap();
        assert!(pal.event_peek(ev).unwrap());
        pal.event_clear(ev).unwrap();
        assert!(!pal.event_peek(ev).unwrap());
        // map + unmap
        let mem = pal.stream_map(tok, MemProt::READ).unwrap();
        let mut buf = [0u8; 5];
        pal.memory_read(mem, 0, &mut buf).unwrap();
        assert_eq!(&buf, b"hello");
        pal.stream_unmap(mem).unwrap();
        assert_eq!(pal.memory_read(mem, 0, &mut buf), Err(PalError::StaleToken));
        // map_pe_binary rejects non-PE, accepts MZ+PE
        assert_eq!(pal.stream_map_pe_binary(tok), Err(PalError::InvalidArgument));
        let pe_path = dir.join("fake.exe");
        let mut pe = vec![0u8; 0x100];
        pe[0..2].copy_from_slice(b"MZ");
        pe[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        std::fs::write(&pe_path, &pe).unwrap();
        let ptok = pal.stream_open(&pe_path.to_string_lossy(), false).unwrap();
        let pmem = pal.stream_map_pe_binary(ptok).unwrap();
        pal.stream_unmap(pmem).unwrap();
        // rename then delete
        let renamed = dir.join("renamed.txt");
        pal.stream_rename(tok, &renamed.to_string_lossy()).unwrap();
        assert!(renamed.exists() && !path.exists());
        pal.stream_delete(tok).unwrap();
        assert!(!renamed.exists());
        assert_eq!(pal.stream_flush(tok), Err(PalError::StaleToken));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn slice6_sync_object_process_downcalls_real() {
        let pal = LinuxPal::new();
        // synchronization (auto-reset) event + peek/clear
        let ev = pal.synchronization_event_create().unwrap();
        assert!(!pal.event_peek(ev).unwrap());
        pal.notification_event_set(ev).unwrap();
        assert!(pal.event_peek(ev).unwrap());
        // wait_any consumes auto-reset winner
        let ev2 = pal.notification_event_create(true).unwrap();
        assert_eq!(pal.objects_wait_any(&[ev2, ev], Some(Duration::from_millis(100))).unwrap(), 1);
        assert!(!pal.event_peek(ev).unwrap());
        assert_eq!(
            pal.objects_wait_any(&[ev, ev2], Some(Duration::from_millis(10))),
            Err(PalError::Timeout)
        );
        // abort register/trigger
        pal.abort_event_register(ev2).unwrap();
        assert_eq!(pal.abort_event_trigger(), 1);
        assert!(pal.event_peek(ev2).unwrap());
        // semaphore peek
        let sem = pal.semaphore_create(2, 3).unwrap();
        assert_eq!(pal.semaphore_peek(sem).unwrap(), 2);
        pal.semaphore_wait(sem, None).unwrap();
        assert_eq!(pal.semaphore_peek(sem).unwrap(), 1);
        // object reference + close (event shares state)
        let ev_ref = pal.object_reference(ObjectKind::Event, ev2).unwrap();
        assert!(pal.event_peek(ev_ref).unwrap());
        pal.object_close(ObjectKind::Event, ev_ref).unwrap();
        assert_eq!(pal.event_peek(ev_ref), Err(PalError::StaleToken));
        assert!(pal.event_peek(ev2).unwrap());
        // memory reference honest NI
        let mem = pal.virtual_memory_alloc(4096, MemProt::RW).unwrap();
        assert!(matches!(
            pal.object_reference(ObjectKind::Memory, mem),
            Err(PalError::NotImplemented(_))
        ));
        pal.object_close(ObjectKind::Memory, mem).unwrap();
        // thread parameter + suspended/resume + raise honest NI
        let flag = Arc::new(AtomicBool::new(false));
        let flag2 = flag.clone();
        let th = pal.thread_create_suspended(move || {
            flag2.store(true, Ordering::SeqCst);
        }, 0xBEEF).unwrap();
        assert_eq!(pal.thread_get_parameter(th).unwrap(), 0xBEEF);
        pal.thread_delay(Duration::from_millis(20));
        assert!(!flag.load(Ordering::SeqCst));
        assert!(matches!(
            pal.thread_raise_exception(th, 0xC0000005),
            Err(PalError::NotImplemented(_))
        ));
        pal.thread_resume(th).unwrap();
        pal.thread_wait(th).unwrap();
        assert!(flag.load(Ordering::SeqCst));
        // random + icache + debug print
        let mut rnd = [0u8; 32];
        pal.random_bits_read(&mut rnd).unwrap();
        assert!(rnd.iter().any(|b| *b != 0));
        pal.instruction_cache_flush();
        pal.debug_string_print("slice6 test");
        // process create + exit code (real host child)
        let proc = pal.process_create("/bin/true", &[]).unwrap();
        assert_eq!(pal.process_get_exit_code(proc, true).unwrap(), Some(0));
        pal.object_close(ObjectKind::Process, proc).unwrap();
        let proc2 = pal.process_create("/bin/false", &[]).unwrap();
        assert_eq!(pal.process_get_exit_code(proc2, true).unwrap(), Some(1));
        assert_eq!(pal.downcall_count(Downcall::ProcessCreate), 2);
    }

    #[test]
    fn upcall_defaults_are_honest_errors() {
        struct Bare;
        impl LibOsUpcalls for Bare {}
        let bare = Bare;
        assert_eq!(
            bare.lib_os_initialize(),
            Err(PalError::NotImplemented("LibOsInitialize"))
        );
    }
}
