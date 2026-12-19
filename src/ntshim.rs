//! ntoskrnl import shim — the hosted kernel's stand-in for ntoskrnl.exe,
//! HAL.dll, watchdog.sys, ext-ms-win-ntos-ksr and WMILIB.SYS.
//!
//! The genuine dxgkrnl.sys imports 547 functions from those modules. The
//! loader's `resolve_named_import` consults this table first (see pe.rs):
//! a hit returns the address of a Rust `extern "win64"` function, and the
//! genuine code calls it directly — same address space, same ABI, no
//! syscall involved. Real implementations back the init path (pool, events,
//! spinlocks, Io*, Mm*, Ob*, Ps*, Zw*); everything else is a logging stub
//! that returns 0, so the call trace tells us what to implement next.
//!
//! Guest structs live in a host-mmap'd arena (guest_alloc). All guest
//! memory access goes through the g_rd_*/g_wr_* helpers (un-aligned safe).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use crate::sud::{
    STATUS_BUFFER_TOO_SMALL, STATUS_INVALID_PARAMETER, STATUS_NO_MEMORY, STATUS_PENDING,
    STATUS_SUCCESS, STATUS_TIMEOUT,
};

// ---------------------------------------------------------------------------
// NT struct offsets (x64, from the WDK headers in the LiberNT clone:
// sdk/include/wine/ddk/wdm.h). Verified sizes: DRIVER_OBJECT 0x150,
// DEVICE_OBJECT 0x110, IRP 0xD0, IO_STACK_LOCATION 0x48, FILE_OBJECT 0xB8,
// UNICODE_STRING 0x10, IO_STATUS_BLOCK 0x10, DISPATCHER_HEADER 0x18,
// KEVENT 0x18, KMUTANT 0x38, KSEMAPHORE 0x20, KDPC 0x40, MDL 0x30.

pub const DRIVER_OBJECT_SIZE: usize = 0x150;
pub const DO_DEVICE_OBJECT: u64 = 8;
pub const DO_DRIVER_START: u64 = 24;
pub const DO_DRIVER_SIZE: u64 = 32;
pub const DO_DRIVER_EXTENSION: u64 = 48;
pub const DO_DRIVER_NAME: u64 = 56; // UNICODE_STRING
pub const DO_DRIVER_INIT: u64 = 88;
pub const DO_DRIVER_STARTIO: u64 = 96;
pub const DO_DRIVER_UNLOAD: u64 = 104;
pub const DO_MAJOR_FUNCTION: u64 = 112; // [28] fn pointers

pub const DEVICE_OBJECT_SIZE: usize = 0x110;
pub const DEV_DRIVER_OBJECT: u64 = 8;
pub const DEV_NEXT_DEVICE: u64 = 16;
pub const DEV_ATTACHED_DEVICE: u64 = 24;
pub const DEV_FLAGS: u64 = 48;
pub const DEV_CHARACTERISTICS: u64 = 52;
pub const DEV_DEVICE_EXTENSION: u64 = 64;
pub const DEV_DEVICE_TYPE: u64 = 72;
pub const DEV_STACK_SIZE: u64 = 76;

pub const IRP_SIZE: usize = 0xD0;
pub const IRP_MDL_ADDRESS: u64 = 8;
pub const IRP_FLAGS: u64 = 16;
pub const IRP_ASSOCIATED_IRP: u64 = 24; // SystemBuffer
pub const IRP_IO_STATUS: u64 = 48; // Status @48, Information @56
pub const IRP_STACK_COUNT: u64 = 66;
pub const IRP_CURRENT_LOCATION: u64 = 67;
pub const IRP_USER_IOSB: u64 = 72;
pub const IRP_USER_EVENT: u64 = 80;
pub const IRP_CANCEL_ROUTINE: u64 = 104;
pub const IRP_USER_BUFFER: u64 = 112;
pub const IRP_TAIL_OVERLAY: u64 = 120; // DeviceQueueEntry / Thread / Aux / ListEntry / CurrentStackLocation / OriginalFileObject
pub const IRP_TAIL_CURRENT_STACK_LOCATION: u64 = 120 + 32 + 8 + 8 + 16; // 184
pub const IRP_TAIL_ORIGINAL_FILE_OBJECT: u64 = 120 + 32 + 8 + 8 + 24; // 192

pub const IO_STACK_LOCATION_SIZE: usize = 0x48;
pub const SL_MAJOR: u64 = 0;
pub const SL_MINOR: u64 = 1;
pub const SL_PARAMETERS: u64 = 4; // 32 bytes
pub const SL_DEVICE_OBJECT: u64 = 40;
pub const SL_FILE_OBJECT: u64 = 48;
pub const SL_COMPLETION_ROUTINE: u64 = 56;
pub const SL_CONTEXT: u64 = 64;
// Parameters.Create
pub const SL_CREATE_SECURITY_CONTEXT: u64 = 4;
pub const SL_CREATE_OPTIONS: u64 = 12;
// Parameters.DeviceIoControl — POINTER_ALIGNED ULONGs (verified against
// genuine 19045 dxgkrnl.sys: INTERNAL dispatch 0x1c0165b90 and DEVICE_CONTROL
// dispatch 0x1c0044a00 both read OutputBufferLength at +8, InputBufferLength
// at +16, IoControlCode at +24, Type3InputBuffer at +32). The old packed
// offsets (4/8/12/16) made the genuine dispatch read IoControlCode=0, so
// every IOCTL returned STATUS_INVALID_DEVICE_REQUEST (0xC0000010).
pub const SL_DIOC_OUTPUT_LEN: u64 = 8;
pub const SL_DIOC_INPUT_LEN: u64 = 16;
pub const SL_DIOC_CODE: u64 = 24;
pub const SL_DIOC_TYPE3_INPUT: u64 = 32;
// Parameters.StartDevice
pub const SL_START_RESOURCES: u64 = 4;
pub const SL_START_RESOURCES_TRANSLATED: u64 = 12;

pub const FILE_OBJECT_SIZE: usize = 0xB8;
pub const FO_DEVICE_OBJECT: u64 = 8;
pub const FO_FINAL_STATUS: u64 = 56;
pub const FO_FILE_NAME: u64 = 88; // UNICODE_STRING
pub const FO_LOCK: u64 = 128; // KEVENT
pub const FO_EVENT: u64 = 152; // KEVENT

pub const UNICODE_STRING_SIZE: usize = 16;
pub const US_LENGTH: u64 = 0;
pub const US_MAX_LENGTH: u64 = 2;
pub const US_BUFFER: u64 = 8;

pub const DISPATCHER_HEADER_SIZE: usize = 24;
pub const DH_TYPE: u64 = 0;
pub const DH_SIGNAL_STATE: u64 = 4;
pub const DH_WAIT_LIST_HEAD: u64 = 8; // LIST_ENTRY, Flink @8, Blink @16

pub const KEVENT_SIZE: usize = 24;
pub const KMUTANT_SIZE: usize = 56;
pub const KMUTANT_OWNER_THREAD: u64 = 40;
pub const KSEMAPHORE_SIZE: usize = 32;
pub const KSEMAPHORE_LIMIT: u64 = 24;
pub const KSEMAPHORE_COUNT: u64 = 28;

pub const KDPC_SIZE: usize = 64;
pub const KDPC_DEFERRED_ROUTINE: u64 = 24;
pub const KDPC_DEFERRED_CONTEXT: u64 = 32;
pub const KDPC_SYSTEM_ARG1: u64 = 40;
pub const KDPC_SYSTEM_ARG2: u64 = 48;

pub const MDL_SIZE: usize = 48;
pub const MDL_NEXT: u64 = 0;
pub const MDL_MAPPED_SYSTEM_VA: u64 = 24;
pub const MDL_START_VA: u64 = 32;
pub const MDL_BYTE_COUNT: u64 = 40;
pub const MDL_BYTE_OFFSET: u64 = 44;

pub const OBJECT_ATTRIBUTES_SIZE: usize = 48;
pub const OA_ROOT_DIRECTORY: u64 = 8;
pub const OA_OBJECT_NAME: u64 = 16; // PUNICODE_STRING
pub const OA_ATTRIBUTES: u64 = 24;

// DISPATCHER_HEADER Type values
pub const OBJ_TYPE_NOTIFICATION_EVENT: u8 = 0;
pub const OBJ_TYPE_SYNCHRONIZATION_EVENT: u8 = 1;
pub const OBJ_TYPE_MUTANT: u8 = 2;
pub const OBJ_TYPE_SEMAPHORE: u8 = 5;
pub const OBJ_TYPE_DPC: u8 = 19;

// IRP_MJ constants (mirrored from crate::io; the shim uses the same numbers)
pub const IRP_MJ_CREATE: u8 = 0x00;
pub const IRP_MJ_CLOSE: u8 = 0x02;
pub const IRP_MJ_DEVICE_CONTROL: u8 = 0x0e;
pub const IRP_MJ_INTERNAL_DEVICE_CONTROL: u8 = 0x0f;
pub const IRP_MJ_PNP: u8 = 0x1b;
pub const IRP_MJ_POWER: u8 = 0x16;

// IOCTL method bits
pub const METHOD_BUFFERED: u32 = 0;
pub const METHOD_NEITHER: u32 = 3;

// ---------------------------------------------------------------------------
// guest memory access (un-aligned safe)

pub fn g_rd_u8(a: u64) -> u8 {
    if a == 0 {
        return 0;
    }
    unsafe { std::ptr::read_unaligned(a as *const u8) }
}
pub fn g_rd_u16(a: u64) -> u16 {
    if a == 0 {
        return 0;
    }
    unsafe { std::ptr::read_unaligned(a as *const u16) }
}
pub fn g_rd_u32(a: u64) -> u32 {
    if a == 0 {
        return 0;
    }
    unsafe { std::ptr::read_unaligned(a as *const u32) }
}
pub fn g_rd_u64(a: u64) -> u64 {
    if a == 0 {
        return 0;
    }
    unsafe { std::ptr::read_unaligned(a as *const u64) }
}
pub fn g_rd_i32(a: u64) -> i32 {
    g_rd_u32(a) as i32
}
pub fn g_wr_u8(a: u64, v: u8) {
    if a == 0 {
        return;
    }
    unsafe { std::ptr::write_unaligned(a as *mut u8, v) }
}
pub fn g_wr_u16(a: u64, v: u16) {
    if a == 0 {
        return;
    }
    unsafe { std::ptr::write_unaligned(a as *mut u16, v) }
}
pub fn g_wr_u32(a: u64, v: u32) {
    if a == 0 {
        return;
    }
    unsafe { std::ptr::write_unaligned(a as *mut u32, v) }
}
pub fn g_wr_u64(a: u64, v: u64) {
    if a == 0 {
        return;
    }
    unsafe { std::ptr::write_unaligned(a as *mut u64, v) }
}
pub fn g_rd_bytes(a: u64, n: usize) -> Vec<u8> {
    if a == 0 || n == 0 {
        return Vec::new();
    }
    unsafe { std::slice::from_raw_parts(a as *const u8, n).to_vec() }
}
pub fn g_wr_bytes(a: u64, data: &[u8]) {
    if a == 0 || data.is_empty() {
        return;
    }
    unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), a as *mut u8, data.len()) }
}
pub fn g_zero(a: u64, n: usize) {
    if a == 0 || n == 0 {
        return;
    }
    unsafe { std::ptr::write_bytes(a as *mut u8, 0, n) }
}

/// Read a UNICODE_STRING struct at `a` into a Rust String (lossy).
/// Returns None if the pointer is null or the length is absurd.
pub fn g_rd_unicode_string(a: u64) -> Option<String> {
    if a == 0 {
        return None;
    }
    let len = g_rd_u16(a + US_LENGTH) as usize;
    let buf = g_rd_u64(a + US_BUFFER);
    if buf == 0 {
        return Some(String::new());
    }
    if len > 1 << 20 {
        return None;
    }
    let raw = g_rd_bytes(buf, len);
    let units: Vec<u16> = raw
        .chunks_exact(2)
        .map(|c| u16::from_ne_bytes([c[0], c[1]]))
        .collect();
    Some(String::from_utf16_lossy(&units))
}

/// Read a NUL-terminated UTF-16 string at `a`.
pub fn g_rd_wstr(a: u64) -> String {
    if a == 0 {
        return String::new();
    }
    let mut units = Vec::new();
    let mut p = a;
    for _ in 0..4096 {
        let u = g_rd_u16(p);
        if u == 0 {
            break;
        }
        units.push(u);
        p += 2;
    }
    String::from_utf16_lossy(&units)
}

/// Read a NUL-terminated ASCII string at `a`.
pub fn g_rd_cstr(a: u64) -> String {
    if a == 0 {
        return String::new();
    }
    let mut out = Vec::new();
    let mut p = a;
    for _ in 0..4096 {
        let b = g_rd_u8(p);
        if b == 0 {
            break;
        }
        out.push(b);
        p += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Write a Rust &str as UTF-16 (no NUL) at `a`; returns byte length.
pub fn g_wr_utf16(a: u64, s: &str) -> usize {
    let units: Vec<u16> = s.encode_utf16().collect();
    for (i, u) in units.iter().enumerate() {
        g_wr_u16(a + (i as u64) * 2, *u);
    }
    units.len() * 2
}

// ---------------------------------------------------------------------------
// guest arena allocator (host mmap, bump allocation, zero-filled)

const ARENA_SIZE: usize = 64 * 1024 * 1024;
const ARENA_HINT: u64 = 0x1000_8000_0000;

struct Arena {
    base: u64,
    next: usize,
    size: usize,
}

static ARENAS: OnceLock<Mutex<Vec<Arena>>> = OnceLock::new();

fn arenas() -> &'static Mutex<Vec<Arena>> {
    ARENAS.get_or_init(|| Mutex::new(Vec::new()))
}

extern "C" {
    fn mmap(
        addr: *mut std::ffi::c_void,
        length: usize,
        prot: i32,
        flags: i32,
        fd: i32,
        offset: i64,
    ) -> *mut std::ffi::c_void;
    fn munmap(addr: *mut std::ffi::c_void, length: usize) -> i32;
}

const PROT_READ: i32 = 1;
const PROT_WRITE: i32 = 2;
const MAP_PRIVATE: i32 = 2;
const MAP_ANONYMOUS: i32 = 0x20;
const MAP_FIXED_NOREPLACE: i32 = 0x100000;

/// Allocate `size` bytes of guest memory (16-byte aligned, zeroed).
/// Returns 0 on failure. The arena is never freed (driver objects live
/// for the life of the process, like real kernel objects).
pub fn guest_alloc(size: usize) -> u64 {
    guest_alloc_align(size, 16)
}

pub fn guest_alloc_align(size: usize, align: usize) -> u64 {
    if size == 0 {
        return 0;
    }
    let align = align.max(16);
    let mut list = arenas().lock().unwrap();
    // Try the last arena first.
    if let Some(a) = list.last_mut() {
        let off = (a.next + align - 1) & !(align - 1);
        if off + size <= a.size {
            let addr = a.base + off as u64;
            a.next = off + size;
            g_zero(addr, size);
            return addr;
        }
    }
    // New arena.
    let mapped = unsafe {
        mmap(
            ARENA_HINT as *mut std::ffi::c_void,
            ARENA_SIZE,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE,
            -1,
            0,
        )
    };
    let base = if mapped as u64 == ARENA_HINT {
        ARENA_HINT
    } else {
        // Hint taken (or MAP_FIXED_NOREPLACE refused): any address.
        let m2 = unsafe {
            mmap(
                std::ptr::null_mut(),
                ARENA_SIZE,
                PROT_READ | PROT_WRITE,
                MAP_PRIVATE | MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        if m2 as usize == usize::MAX {
            return 0;
        }
        m2 as u64
    };
    let off = (0usize + align - 1) & !(align - 1);
    let addr = base + off as u64;
    list.push(Arena {
        base,
        next: off + size,
        size: ARENA_SIZE,
    });
    g_zero(addr, size);
    addr
}

/// Allocate a guest UNICODE_STRING for `s` (struct + UTF-16 buffer).
/// Returns the struct address.
pub fn guest_unicode_string(s: &str) -> u64 {
    let units: Vec<u16> = s.encode_utf16().collect();
    let buf = guest_alloc((units.len() * 2).max(2));
    for (i, u) in units.iter().enumerate() {
        g_wr_u16(buf + (i as u64) * 2, *u);
    }
    let us = guest_alloc(UNICODE_STRING_SIZE);
    g_wr_u16(us + US_LENGTH, (units.len() * 2) as u16);
    g_wr_u16(us + US_MAX_LENGTH, (units.len() * 2).max(2) as u16);
    g_wr_u64(us + US_BUFFER, buf);
    us
}

/// Allocate a guest OBJECT_ATTRIBUTES for a path (RootDirectory = 0).
pub fn guest_object_attributes(path: &str) -> u64 {
    let name = guest_unicode_string(path);
    let oa = guest_alloc(OBJECT_ATTRIBUTES_SIZE);
    g_wr_u32(oa, OBJECT_ATTRIBUTES_SIZE as u32);
    g_wr_u64(oa + OA_OBJECT_NAME, name);
    g_wr_u32(oa + OA_ATTRIBUTES, 0x40); // OBJ_CASE_INSENSITIVE
    oa
}

// ---------------------------------------------------------------------------
// dispatcher-object wait table (events / mutants / semaphores)
//
// Every dispatcher object is a guest struct whose DISPATCHER_HEADER
// SignalState (i32 at +4) says whether it is signaled. Waiters block on
// a host Condvar keyed by the object address; setters notify it.

type Waiter = Arc<(Mutex<()>, Condvar)>;

static WAITERS: OnceLock<Mutex<HashMap<u64, Waiter>>> = OnceLock::new();

fn waiters() -> &'static Mutex<HashMap<u64, Waiter>> {
    WAITERS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn waiter_for(addr: u64) -> Waiter {
    let mut m = waiters().lock().unwrap();
    m.entry(addr)
        .or_insert_with(|| Arc::new((Mutex::new(()), Condvar::new())))
        .clone()
}

pub fn notify_object(addr: u64) {
    let w = {
        let m = waiters().lock().unwrap();
        m.get(&addr).cloned()
    };
    if let Some(w) = w {
        w.1.notify_all();
    }
}

/// Initialize a DISPATCHER_HEADER at `addr`: type, size, signal state,
/// self-pointing wait list.
pub fn init_dispatcher_header(addr: u64, ty: u8, size: u8, signal_state: i32) {
    g_wr_u8(addr + DH_TYPE, ty);
    g_wr_u8(addr + DH_TYPE + 1, 0); // Signalling
    g_wr_u8(addr + DH_TYPE + 2, size);
    g_wr_u8(addr + DH_TYPE + 3, 0); // Reserved
    g_wr_u32(addr + DH_SIGNAL_STATE, signal_state as u32);
    g_wr_u64(addr + DH_WAIT_LIST_HEAD, addr + DH_WAIT_LIST_HEAD);
    g_wr_u64(addr + DH_WAIT_LIST_HEAD + 8, addr + DH_WAIT_LIST_HEAD);
}

pub fn set_signaled(addr: u64, signaled: bool) {
    g_wr_u32(addr + DH_SIGNAL_STATE, signaled as u32);
    if signaled {
        notify_object(addr);
    }
}

pub fn is_signaled(addr: u64) -> bool {
    g_rd_i32(addr + DH_SIGNAL_STATE) != 0
}

/// Wait for a dispatcher object to become signaled. `timeout_100ns` is
/// the NT timeout: None = infinite, Some(negative) = relative 100ns
/// units, Some(positive) = absolute FILETIME (treated as infinite).
/// Returns STATUS_SUCCESS or STATUS_TIMEOUT. On success of a
/// synchronization event / mutant / semaphore, the object is acquired
/// (signal state cleared / count decremented).
pub fn wait_object(addr: u64, timeout_100ns: Option<i64>) -> u64 {
    let deadline = match timeout_100ns {
        None => None,
        Some(t) if t < 0 => Some(std::time::Instant::now() + Duration::from_nanos((-t as u64) * 100)),
        Some(_) => None,
    };
    let w = waiter_for(addr);
    let mut guard = w.0.lock().unwrap();
    loop {
        if is_signaled(addr) {
            // Acquire: sync event / mutant -> clear; semaphore -> decrement.
            let ty = g_rd_u8(addr + DH_TYPE);
            match ty {
                OBJ_TYPE_SYNCHRONIZATION_EVENT | OBJ_TYPE_MUTANT => {
                    set_signaled(addr, false);
                    if ty == OBJ_TYPE_MUTANT {
                        g_wr_u64(addr + KMUTANT_OWNER_THREAD, current_kthread());
                    }
                }
                OBJ_TYPE_SEMAPHORE => {
                    let count = g_rd_i32(addr + KSEMAPHORE_COUNT);
                    let new = count - 1;
                    g_wr_u32(addr + KSEMAPHORE_COUNT, new as u32);
                    g_wr_u32(addr + DH_SIGNAL_STATE, new as u32);
                }
                _ => {}
            }
            return STATUS_SUCCESS;
        }
        match deadline {
            None => {
                guard = w.1.wait(guard).unwrap();
            }
            Some(d) => {
                let now = std::time::Instant::now();
                if now >= d {
                    return STATUS_TIMEOUT;
                }
                let (g, r) = w.1.wait_timeout(guard, d - now).unwrap();
                guard = g;
                if r.timed_out() && !is_signaled(addr) {
                    return STATUS_TIMEOUT;
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// IRQL (thread-local, shim-side; the dpc.rs model is the Rust-side one)

thread_local! {
    static IRQL: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

pub fn get_irql() -> u8 {
    IRQL.with(|c| c.get())
}
pub fn set_irql(v: u8) {
    IRQL.with(|c| c.set(v))
}

// ---------------------------------------------------------------------------
// spinlocks — host AtomicBool per guest address (real spin, brief holds)

static SPINLOCKS: OnceLock<Mutex<HashMap<u64, Arc<AtomicBool>>>> = OnceLock::new();

fn spinlocks() -> &'static Mutex<HashMap<u64, Arc<AtomicBool>>> {
    SPINLOCKS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn spinlock_for(addr: u64) -> Arc<AtomicBool> {
    let mut m = spinlocks().lock().unwrap();
    m.entry(addr)
        .or_insert_with(|| Arc::new(AtomicBool::new(false)))
        .clone()
}

pub fn acquire_spinlock(addr: u64) {
    let l = spinlock_for(addr);
    loop {
        if l.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
        {
            return;
        }
        std::hint::spin_loop();
    }
}

pub fn release_spinlock(addr: u64) {
    let l = spinlock_for(addr);
    l.store(false, Ordering::Release);
}

// ---------------------------------------------------------------------------
// pool — host-allocated, leaked, tracked so ExFreePool can drop it

static POOL: OnceLock<Mutex<HashMap<u64, (usize, usize)>>> = OnceLock::new();

fn pool() -> &'static Mutex<HashMap<u64, (usize, usize)>> {
    POOL.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn pool_alloc(size: usize) -> u64 {
    if size == 0 {
        return 0;
    }
    let mut boxed = vec![0u8; size].into_boxed_slice();
    let ptr = boxed.as_mut_ptr();
    let addr = ptr as u64;
    std::mem::forget(boxed);
    pool().lock().unwrap().insert(addr, (size, ptr as usize));
    addr
}

pub fn pool_free(addr: u64) -> bool {
    if addr == 0 {
        return false;
    }
    let entry = pool().lock().unwrap().remove(&addr);
    match entry {
        Some((size, ptr)) => {
            unsafe {
                let _ = Box::from_raw(std::slice::from_raw_parts_mut(ptr as *mut u8, size));
            }
            true
        }
        None => false,
    }
}

// ---------------------------------------------------------------------------
// fake KTHREAD / EPROCESS (thread-local KTHREAD, one fake process)

thread_local! {
    static FAKE_KTHREAD: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub fn current_kthread() -> u64 {
    FAKE_KTHREAD.with(|c| {
        let mut v = c.get();
        if v == 0 {
            v = guest_alloc(0x400);
            c.set(v);
        }
        v
    })
}

static FAKE_EPROCESS: OnceLock<u64> = OnceLock::new();

pub fn fake_eprocess() -> u64 {
    *FAKE_EPROCESS.get_or_init(|| guest_alloc(0x1000))
}

// ---------------------------------------------------------------------------
// guest-object registry: guest DEVICE_OBJECT / DRIVER_OBJECT address ->
// Rust object (for the IoManager bridge and IoGetDeviceObjectPointer)

static GUEST_OBJECTS: OnceLock<Mutex<HashMap<u64, std::sync::Arc<crate::ob::Object>>>> =
    OnceLock::new();

fn guest_objects() -> &'static Mutex<HashMap<u64, std::sync::Arc<crate::ob::Object>>> {
    GUEST_OBJECTS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn register_guest_object(guest_addr: u64, obj: std::sync::Arc<crate::ob::Object>) {
    guest_objects().lock().unwrap().insert(guest_addr, obj);
}

pub fn lookup_guest_object(guest_addr: u64) -> Option<std::sync::Arc<crate::ob::Object>> {
    guest_objects().lock().unwrap().get(&guest_addr).cloned()
}

// ---------------------------------------------------------------------------
// symbolic links: target lives on the ob SymbolicLink object itself
// (one identity); this map is only a legacy fallback for links
// registered before the ob target field existed.

static SYMLINKS: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();

fn symlinks() -> &'static Mutex<HashMap<String, String>> {
    SYMLINKS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn register_symlink(link: &str, target: &str) {
    symlinks()
        .lock()
        .unwrap()
        .insert(link.to_lowercase(), target.to_string());
}

/// Resolve a path through the object manager's symbolic link (the
/// link object's own target), falling back to the legacy map.
/// Returns the target if `path` is a registered symbolic link.
/// Must not be called with the ob manager lock held.
pub fn resolve_symlink(path: &str) -> Option<String> {
    if let Ok(mgr) = crate::ob::manager().try_lock() {
        // Resolve without allocating a handle: opening+closing a
        // temporary link would remove it from the namespace.
        if let Some(obj) = mgr.resolve_from(None, path, false) {
            if let crate::ob::ObjectData::SymbolicLink { target } =
                &*obj.data.lock().unwrap()
            {
                if !target.is_empty() {
                    return Some(target.clone());
                }
            }
        }
    }
    symlinks().lock().unwrap().get(&path.to_lowercase()).cloned()
}

// ---------------------------------------------------------------------------
// bugcheck record (KeBugCheckEx logs, then aborts — a bugcheck is a crash)

static LAST_BUGCHECK: OnceLock<Mutex<Option<(u64, u64, u64, u64, u64)>>> = OnceLock::new();

pub fn last_bugcheck() -> Option<(u64, u64, u64, u64, u64)> {
    *LAST_BUGCHECK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap()
}

pub fn record_bugcheck(code: u64, p1: u64, p2: u64, p3: u64, p4: u64) {
    *LAST_BUGCHECK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap() = Some((code, p1, p2, p3, p4));
}

// ---------------------------------------------------------------------------
// generic stub: log once per name, return 0

static STUB_SEEN: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();

pub fn stub_once(name: &'static str) {
    let mut seen = STUB_SEEN.get_or_init(|| Mutex::new(HashSet::new())).lock().unwrap();
    if seen.insert(name) {
        eprintln!("[ntshim] stub {} called (returns 0)", name);
    }
}

/// Define a generic logging stub: `extern "win64" fn shim_<Name>(8 args) -> u64`.
#[macro_export]
macro_rules! shim_fn {
    ($name:ident) => {
        #[allow(non_snake_case)]
        pub extern "win64" fn $name(
            _a1: u64,
            _a2: u64,
            _a3: u64,
            _a4: u64,
            _a5: u64,
            _a6: u64,
            _a7: u64,
            _a8: u64,
        ) -> u64 {
            $crate::ntshim::stub_once(stringify!($name));
            0
        }
    };
}

// ---------------------------------------------------------------------------
// lookup — the generated table (ntshim_gen.rs) holds every import name.

/// Look up a shimmed import by module + export name. Module is matched
/// case-insensitively; the export name is exact. Returns the host address
/// of the `extern "win64"` Rust function (or, for data imports, the guest
/// address of the dummy storage).
pub fn shim_lookup(module: &str, name: &str) -> Option<u64> {
    crate::ntshim_gen::lookup(&module.to_ascii_lowercase(), name)
}

/// Look up a shimmed import by module + ordinal (ntoskrnl ordinal 2 only).
pub fn shim_lookup_ordinal(module: &str, ordinal: u16) -> Option<u64> {
    crate::ntshim_gen::lookup_ordinal(&module.to_ascii_lowercase(), ordinal)
}

// ---------------------------------------------------------------------------
// DPC queue — guest deferred routines run on a host worker thread at
// DISPATCH_LEVEL (thread-local IRQL 2 while running).

pub struct GuestDpc {
    pub dpc_addr: u64,
    pub routine: u64,
    pub context: u64,
    pub arg1: u64,
    pub arg2: u64,
}

static DPC_QUEUE: OnceLock<Mutex<VecDeque<GuestDpc>>> = OnceLock::new();
static DPC_WORKER_STARTED: AtomicBool = AtomicBool::new(false);

fn dpc_queue() -> &'static Mutex<VecDeque<GuestDpc>> {
    DPC_QUEUE.get_or_init(|| Mutex::new(VecDeque::new()))
}

pub fn queue_guest_dpc(d: GuestDpc) {
    dpc_queue().lock().unwrap().push_back(d);
    if !DPC_WORKER_STARTED.swap(true, Ordering::Relaxed) {
        std::thread::spawn(|| loop {
            let item = {
                let mut q = dpc_queue().lock().unwrap();
                q.pop_front()
            };
            match item {
                Some(d) => {
                    set_irql(2);
                    unsafe {
                        crate::dllmain::call_win64_6(
                            d.routine,
                            d.dpc_addr,
                            d.context,
                            d.arg1,
                            d.arg2,
                            0,
                            0,
                        );
                    }
                    set_irql(0);
                }
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        });
    }
}

/// Run all currently queued DPCs synchronously on the calling thread.
/// The test uses this to force fence completion deterministically.
pub fn drain_dpcs() {
    loop {
        let item = {
            let mut q = dpc_queue().lock().unwrap();
            q.pop_front()
        };
        match item {
            Some(d) => {
                set_irql(2);
                unsafe {
                    crate::dllmain::call_win64_6(d.routine, d.dpc_addr, d.context, d.arg1, d.arg2, 0, 0);
                }
                set_irql(0);
            }
            None => return,
        }
    }
}

pub fn dpc_queue_len() -> usize {
    dpc_queue().lock().unwrap().len()
}

// ---------------------------------------------------------------------------
// interrupt table — IoConnectInterruptEx records the ISR/DPC; the test
// triggers it to simulate the hardware interrupt.

pub struct InterruptInfo {
    pub vector: u32,
    pub isr: u64,
    pub isr_context: u64,
    pub dpc_routine: u64,
    pub dpc_context: u64,
    pub interrupt_object: u64,
}

static INTERRUPTS: OnceLock<Mutex<Vec<InterruptInfo>>> = OnceLock::new();

fn interrupts() -> &'static Mutex<Vec<InterruptInfo>> {
    INTERRUPTS.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn register_interrupt(info: InterruptInfo) {
    interrupts().lock().unwrap().push(info);
}

pub fn interrupt_count() -> usize {
    interrupts().lock().unwrap().len()
}

/// Simulate the hardware interrupt: run each registered ISR, then queue
/// its DPC. Returns the number of ISRs run.
pub fn trigger_interrupt() -> usize {
    let infos: Vec<(u64, u64, u64, u64)> = {
        let list = interrupts().lock().unwrap();
        list.iter()
            .map(|i| (i.isr, i.interrupt_object, i.isr_context, i.dpc_routine))
            .collect()
    };
    let mut n = 0;
    for (isr, int_obj, ctx, dpc_routine) in infos {
        if isr == 0 {
            continue;
        }
        set_irql(3); // device IRQL while in the ISR
        let _handled = unsafe {
            crate::dllmain::call_win64_6(isr, int_obj, ctx, 0, 0, 0, 0)
        };
        set_irql(0);
        n += 1;
        if dpc_routine != 0 {
            // Queue the interrupt DPC (the miniport's DpcRoutine).
            let dpc_addr = guest_alloc(KDPC_SIZE);
            g_wr_u64(dpc_addr + KDPC_DEFERRED_ROUTINE, dpc_routine);
            g_wr_u64(dpc_addr + KDPC_DEFERRED_CONTEXT, ctx);
            queue_guest_dpc(GuestDpc {
                dpc_addr,
                routine: dpc_routine,
                context: ctx,
                arg1: 0,
                arg2: 0,
            });
        }
    }
    n
}

// ---------------------------------------------------------------------------
// BAR / physical-memory map (MmMapIoSpaceEx / MmGetPhysicalAddress)

static BAR_MAP: OnceLock<Mutex<HashMap<u64, u64>>> = OnceLock::new(); // va -> fake pa

fn bar_map() -> &'static Mutex<HashMap<u64, u64>> {
    BAR_MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn bar_fake_pa(va: u64) -> u64 {
    let mut m = bar_map().lock().unwrap();
    if let Some(pa) = m.get(&va) {
        return *pa;
    }
    // Fake PA: the VA with the high bit pattern of a 32-bit bus address.
    let pa = 0xF000_0000u64 | (va & 0x0FFF_FFFF);
    m.insert(va, pa);
    pa
}

pub fn bar_va_for_pa(pa: u64) -> Option<u64> {
    bar_map()
        .lock()
        .unwrap()
        .iter()
        .find(|(_, p)| **p == pa)
        .map(|(v, _)| *v)
}

// Keep the unused-import warnings quiet for the pieces the generated
// table pulls in; the impl module uses them.
#[allow(dead_code)]
fn _unused() {
    let _ = STATUS_BUFFER_TOO_SMALL;
    let _ = STATUS_INVALID_PARAMETER;
    let _ = STATUS_NO_MEMORY;
    let _ = STATUS_PENDING;
    let _ = STATUS_TIMEOUT;
}

// ---------------------------------------------------------------------------
// data imports — dummy guest storage for the 11 imported data symbols.
// (module, name) -> guest address, built once. Object-type dummies also
// record their type name for ObReferenceObjectByHandle's type check.

static DATA_ADDRS: OnceLock<Mutex<HashMap<(&'static str, &'static str), u64>>> =
    OnceLock::new();
static DATA_TYPES: OnceLock<Mutex<HashMap<u64, &'static str>>> = OnceLock::new();

fn data_addrs() -> &'static Mutex<HashMap<(&'static str, &'static str), u64>> {
    DATA_ADDRS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn data_types() -> &'static Mutex<HashMap<u64, &'static str>> {
    DATA_TYPES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn alloc_data(key: (&'static str, &'static str), size: usize, ty: Option<&'static str>) -> u64 {
    let addr = guest_alloc(size);
    if let Some(t) = ty {
        data_types().lock().unwrap().insert(addr, t);
    }
    data_addrs().lock().unwrap().insert(key, addr);
    addr
}

/// HAL_DISPATCH_TABLE, first entries (HAL contract). Version is a ULONG at
/// +0; HalQuerySystemInformation is the first function pointer at +8.
/// dxgkrnl reads [table+8] and calls it as HalQuerySystemInformation.
#[allow(dead_code)]
#[repr(C)]
struct HalDispatchTable {
    version: u32,
    _reserved: u32,
    hal_query_system_information: u64,
    hal_set_system_information: u64,
    hal_query_bus_data: u64,
    hal_set_bus_data: u64,
}

/// Allocate a well-known SID in guest memory: SID_REVISION 1, the
/// 6-byte big-endian identifier authority, and the subauthorities.
fn alloc_sid(auth: u8, subs: &[u32]) -> u64 {
    let sid = guest_alloc(8 + 4 * subs.len());
    g_wr_u8(sid, 1);
    g_wr_u8(sid + 1, subs.len() as u8);
    g_wr_u8(sid + 7, auth);
    for (i, s) in subs.iter().enumerate() {
        g_wr_u32(sid + 8 + (i as u64) * 4, *s);
    }
    sid
}

/// Populate a SE_EXPORTS block (WDK layout, Win10 22H2, sizeof 0x230):
/// LUID privileges, then the well-known SIDs. The privilege LUID values
/// are the SE_*_PRIVILEGE constants, which do NOT run in struct order
/// (SeCreatePagefilePrivilege is 15, SeIncreaseBasePriorityPrivilege is
/// 14, SeSystemProfilePrivilege is 11, ...).
fn populate_se_exports(st: u64) {
    const PRIVS: &[(u64, u64)] = &[
        (0x00, 2), (0x08, 3), (0x10, 4), (0x18, 5), (0x20, 6),
        (0x28, 7), (0x30, 8), (0x38, 9), (0x40, 10), (0x48, 15),
        (0x50, 14), (0x58, 11), (0x60, 12), (0x68, 13), (0x70, 16),
        (0x78, 17), (0x80, 18), (0x88, 19), (0x90, 20), (0x98, 21),
        (0xA0, 22), (0xA8, 23), (0xB0, 24), (0x168, 25), (0x170, 26),
        (0x178, 27), (0x190, 28), (0x198, 29), (0x1A0, 30), (0x1A8, 31),
        (0x1B0, 32), (0x1B8, 33), (0x1C0, 34), (0x1C8, 35), (0x228, 36),
    ];
    for &(off, v) in PRIVS {
        g_wr_u64(st + off, v);
    }
    // (offset, authority, subauthorities)
    let sids: &[(u64, u8, &[u32])] = &[
        (0xB8, 0, &[0]), (0xC0, 1, &[0]), (0xC8, 2, &[0]),
        (0xD0, 3, &[0]), (0xD8, 3, &[1]), (0xE0, 5, &[]),
        (0xE8, 5, &[1]), (0xF0, 5, &[2]), (0xF8, 5, &[3]),
        (0x100, 5, &[4]), (0x108, 5, &[18]),
        (0x110, 5, &[32, 544]), (0x118, 5, &[32, 545]),
        (0x120, 5, &[32, 546]), (0x128, 5, &[32, 547]),
        (0x130, 5, &[32, 548]), (0x138, 5, &[32, 549]),
        (0x140, 5, &[32, 550]), (0x148, 5, &[32, 551]),
        (0x150, 5, &[11]), (0x158, 5, &[12]), (0x160, 5, &[7]),
        (0x180, 5, &[19]), (0x188, 5, &[20]), (0x1D0, 5, &[17]),
        (0x1D8, 16, &[0]), (0x1E0, 16, &[4096]), (0x1E8, 16, &[8192]),
        (0x1F0, 16, &[12288]), (0x1F8, 16, &[16384]),
        (0x200, 3, &[4]), (0x208, 15, &[2, 1]),
        (0x210, 5, &[96, 0, 0, 0, 0, 0]), (0x218, 18, &[1024, 8192]),
        (
            0x220,
            5,
            &[80, 956008885, 3418522649, 1831038044, 1853292631, 2271478464],
        ),
    ];
    for &(off, auth, subs) in sids {
        let sid = alloc_sid(auth, subs);
        g_wr_u64(st + off, sid);
    }
}

/// Address of a data import (module, name). None if not a known data symbol.
pub fn data_addr(module: &str, name: &str) -> Option<u64> {
    let m = module.to_ascii_lowercase();
    let key: (&'static str, &'static str) = match (m.as_str(), name) {
        ("ntoskrnl.exe", "HalDispatchTable") => ("ntoskrnl.exe", "HalDispatchTable"),
        ("ntoskrnl.exe", "SeExports") => ("ntoskrnl.exe", "SeExports"),
        ("ntoskrnl.exe", "ExEventObjectType") => ("ntoskrnl.exe", "ExEventObjectType"),
        ("ntoskrnl.exe", "ExSemaphoreObjectType") => ("ntoskrnl.exe", "ExSemaphoreObjectType"),
        ("ntoskrnl.exe", "IoDeviceObjectType") => ("ntoskrnl.exe", "IoDeviceObjectType"),
        ("ntoskrnl.exe", "IoFileObjectType") => ("ntoskrnl.exe", "IoFileObjectType"),
        ("ntoskrnl.exe", "KiBugCheckData") => ("ntoskrnl.exe", "KiBugCheckData"),
        ("ntoskrnl.exe", "LpcPortObjectType") => ("ntoskrnl.exe", "LpcPortObjectType"),
        ("ntoskrnl.exe", "MmSectionObjectType") => ("ntoskrnl.exe", "MmSectionObjectType"),
        ("ntoskrnl.exe", "PsInitialSystemProcess") => {
            ("ntoskrnl.exe", "PsInitialSystemProcess")
        }
        ("ntoskrnl.exe", "PsProcessType") => ("ntoskrnl.exe", "PsProcessType"),
        _ => return None,
    };
    {
        let map = data_addrs().lock().unwrap();
        if let Some(a) = map.get(&key) {
            return Some(*a);
        }
    }
    let addr = match key {
        ("ntoskrnl.exe", "HalDispatchTable") => {
            let table = alloc_data(key, 0x200, None);
            // Populate +8 with the real HalQuerySystemInformation shim. A
            // zeroed block alone is not enough: dxgkrnl calls [table+8]
            // and a NULL there would crash the same way (jmp *0).
            unsafe {
                (*(table as *mut HalDispatchTable)).hal_query_system_information =
                    crate::ntshim_impl::shim_HalQuerySystemInformation as *const () as u64;
            }
            table
        }
        ("ntoskrnl.exe", "SeExports") => {
            // SeExports is a PSE_EXPORTS (a pointer variable), not the
            // struct: ntoskrnl exports `PSE_EXPORTS SeExports =
            // &SepSeExports`. dxgkrnl does rcx=[SeExports];
            // rbx=[rcx+FIELD_OFFSET] so the IAT slot must hold the
            // address of a pointer cell containing the struct base
            // (PsInitialSystemProcess does the same). SE_EXPORTS is
            // 0x230 bytes on Win10 22H2.
            let st = guest_alloc(0x230);
            populate_se_exports(st);
            let slot = alloc_data(key, 8, None);
            g_wr_u64(slot, st);
            slot
        }
        ("ntoskrnl.exe", "ExEventObjectType") => alloc_data(key, 0x100, Some("Event")),
        ("ntoskrnl.exe", "ExSemaphoreObjectType") => {
            alloc_data(key, 0x100, Some("Semaphore"))
        }
        ("ntoskrnl.exe", "IoDeviceObjectType") => alloc_data(key, 0x100, Some("Device")),
        ("ntoskrnl.exe", "IoFileObjectType") => alloc_data(key, 0x100, Some("File")),
        ("ntoskrnl.exe", "KiBugCheckData") => alloc_data(key, 0x100, None),
        ("ntoskrnl.exe", "LpcPortObjectType") => alloc_data(key, 0x100, Some("Port")),
        ("ntoskrnl.exe", "MmSectionObjectType") => alloc_data(key, 0x100, Some("Section")),
        ("ntoskrnl.exe", "PsInitialSystemProcess") => {
            // A pointer-sized slot holding the fake EPROCESS address.
            let slot = alloc_data(key, 8, Some("Process"));
            g_wr_u64(slot, fake_eprocess());
            slot
        }
        ("ntoskrnl.exe", "PsProcessType") => alloc_data(key, 0x100, Some("Process")),
        _ => return None,
    };
    Some(addr)
}

/// The ob type name a dummy object-type address stands for (if any).
pub fn data_type_name(addr: u64) -> Option<&'static str> {
    data_types().lock().unwrap().get(&addr).copied()
}

// ---------------------------------------------------------------------------
// host mmap helpers (BAR / contiguous memory backing)

pub fn host_mmap(size: usize) -> u64 {
    if size == 0 {
        return 0;
    }
    let page = (size + 0xFFF) & !0xFFF;
    let m = unsafe {
        mmap(
            std::ptr::null_mut(),
            page,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if m as usize == usize::MAX {
        return 0;
    }
    m as u64
}

pub fn host_munmap(addr: u64, size: usize) {
    if addr == 0 || size == 0 {
        return;
    }
    let page = (size + 0xFFF) & !0xFFF;
    unsafe {
        munmap(addr as *mut std::ffi::c_void, page);
    }
}

pub fn bar_map_insert(va: u64, pa: u64) {
    bar_map().lock().unwrap().insert(va, pa);
}
