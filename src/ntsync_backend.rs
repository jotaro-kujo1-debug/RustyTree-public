//! NTSYNC dispatcher backend for nanokrnl event objects.
//!
//! Relevance: NT events in the membrane must have real NT
//! semantics (manual/auto-reset, atomic wait acquisition).
//! The production backend is the Linux ntsync driver
//! (`/dev/ntsync`, uAPI `linux/ntsync.h`): the kernel owns the
//! signaled state and wait acquisition. When the device is
//! absent (this container: no `/dev/ntsync`, verified by probe
//! at runtime, never assumed) the dispatcher falls back to the
//! proven eventfd mechanics and says so in the selection
//! record. No ioctl is ever claimed to have run without the
//! device: `selection()` reports the exact backend + reason,
//! and strict mode (`RUSTYTREE_NTSYNC=1`) refuses to create an
//! event instead of silently downgrading. `RUSTYTREE_NTSYNC=0`
//! forces eventfd even on a host with the device.
//!
//! Ioctl encodings are the kernel uAPI (`linux/ntsync.h`,
//! verified against the header itself, not pre-merge patch
//! docs): type 'N' (0x4e), CREATE_SEM _IOW 0x80 /
//! SEM_RELEASE _IOWR 0x81 / WAIT_ANY _IOWR 0x82 /
//! WAIT_ALL _IOWR 0x83 / CREATE_MUTEX _IOW 0x84 /
//! MUTEX_UNLOCK _IOWR 0x85 / MUTEX_KILL _IOW 0x86 /
//! CREATE_EVENT _IOW 0x87 / EVENT_SET _IOR 0x88 /
//! EVENT_RESET _IOR 0x89 / EVENT_PULSE _IOR 0x8a /
//! SEM_READ _IOR 0x8b / MUTEX_READ _IOR 0x8c /
//! EVENT_READ _IOR 0x8d, with the documented
//! arg structs (verified against kernel docs
//! userspace-api/ntsync: sem {count,max}, mutex {owner,count},
//! event {manual,signaled}, wait {timeout,objs,count,index,
//! flags,owner,alert,pad}). Event, mutant and semaphore are
//! all wired: on ntsync the kernel owns count/owner/abandoned
//! state (MUTEX_KILL marks abandoned; a wait acquiring an
//! abandoned mutant returns EOWNERDEAD, mapped to
//! STATUS_ABANDONED_WAIT_0, and the mutant is then owned by
//! the waiter with count 1). Without the device, mutant and
//! semaphore stay on the dispatcher's table (create returns
//! fd -1, the honest table-only marker; no eventfd is faked
//! for them) and strict mode refuses instead.

use std::os::raw::{c_char, c_int, c_long, c_void};
use std::sync::OnceLock;

pub type NtStatus = u32;
pub const STATUS_SUCCESS: NtStatus = 0x0000_0000;
pub const STATUS_TIMEOUT: NtStatus = 0x0000_0102;
pub const STATUS_INVALID_HANDLE: NtStatus = 0xC000_0008;
pub const STATUS_INVALID_PARAMETER: NtStatus = 0xC000_000D;
pub const STATUS_NO_MEMORY: NtStatus = 0xC000_0017;
pub const STATUS_NOT_IMPLEMENTED: NtStatus = 0xC000_0002;
pub const STATUS_INSUFFICIENT_RESOURCES: NtStatus = 0xC000_009A;
pub const STATUS_ABANDONED_WAIT_0: NtStatus = 0x0000_0080;
pub const STATUS_MUTANT_NOT_OWNED: NtStatus = 0xC000_00A6;
pub const STATUS_SEMAPHORE_LIMIT_EXCEEDED: NtStatus = 0xC000_0047;

const O_RDWR: c_int = 0o2;
const O_CLOEXEC: c_int = 0o2000000;
const EFD_CLOEXEC: c_int = 0o2000000;
const POLLIN: i16 = 0x1;
const CLOCK_MONOTONIC: c_int = 1;
const SYS_GETTID: c_long = 186;

const ENOTTY: i32 = 25;
const EINVAL: i32 = 22;
const ETIMEDOUT: i32 = 110;
const EINTR: i32 = 4;
const EPERM: i32 = 1;
const EOVERFLOW: i32 = 75;
const EOWNERDEAD: i32 = 130;

extern "C" {
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn ioctl(fd: c_int, request: c_ulong, arg: *mut c_void) -> c_int;
    fn eventfd(initval: u32, flags: c_int) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    fn poll(fds: *mut PollFd, nfds: u64, timeout: c_int) -> c_int;
    fn clock_gettime(clk: c_int, ts: *mut Timespec) -> c_int;
    fn syscall(num: c_long, ...) -> c_long;
    fn __errno_location() -> *mut c_int;
}
use std::os::raw::c_ulong;

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}
#[repr(C)]
#[derive(Default)]
struct Timespec {
    tv_sec: i64,
    tv_nsec: i64,
}

fn errno() -> i32 {
    unsafe { *__errno_location() }
}

// --- uAPI structs (linux/ntsync.h) -----------------------------------
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct NtsyncEventArgs {
    pub manual: u32,
    pub signaled: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct NtsyncWaitArgs {
    pub timeout: u64,
    pub objs: u64,
    pub count: u32,
    pub index: u32,
    pub flags: u32,
    pub owner: u32,
    pub alert: u32,
    pub pad: u32,
}
pub const NTSYNC_WAIT_REALTIME: u32 = 1;
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct NtsyncSemArgs {
    pub count: u32,
    pub max: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct NtsyncMutexArgs {
    pub owner: u32,
    pub count: u32,
}

const fn ioc(dir: u32, nr: u32, size: u32) -> c_ulong {
    // _IOC(dir, 'N', nr, size): type 'N' = 0x4e.
    (((dir as u64) << 30) | ((size as u64) << 16) | (0x4eu64 << 8) | nr as u64) as c_ulong
}
const IOC_WRITE: u32 = 1;
const IOC_READ: u32 = 2;
pub const NTSYNC_MAX_WAIT_COUNT: usize = 64;
pub const NTSYNC_IOC_CREATE_SEM: c_ulong = ioc(IOC_WRITE, 0x80, 8);
pub const NTSYNC_IOC_SEM_RELEASE: c_ulong = ioc(IOC_READ | IOC_WRITE, 0x81, 4);
pub const NTSYNC_IOC_WAIT_ANY: c_ulong = ioc(IOC_READ | IOC_WRITE, 0x82, 40);
pub const NTSYNC_IOC_WAIT_ALL: c_ulong = ioc(IOC_READ | IOC_WRITE, 0x83, 40);
pub const NTSYNC_IOC_CREATE_MUTEX: c_ulong = ioc(IOC_WRITE, 0x84, 8);
pub const NTSYNC_IOC_MUTEX_UNLOCK: c_ulong = ioc(IOC_READ | IOC_WRITE, 0x85, 8);
pub const NTSYNC_IOC_MUTEX_KILL: c_ulong = ioc(IOC_WRITE, 0x86, 4);
pub const NTSYNC_IOC_CREATE_EVENT: c_ulong = ioc(IOC_WRITE, 0x87, 8);
pub const NTSYNC_IOC_EVENT_SET: c_ulong = ioc(IOC_READ, 0x88, 4);
pub const NTSYNC_IOC_EVENT_RESET: c_ulong = ioc(IOC_READ, 0x89, 4);
pub const NTSYNC_IOC_EVENT_PULSE: c_ulong = ioc(IOC_READ, 0x8a, 4);
pub const NTSYNC_IOC_SEM_READ: c_ulong = ioc(IOC_READ, 0x8b, 8);
pub const NTSYNC_IOC_MUTEX_READ: c_ulong = ioc(IOC_READ, 0x8c, 8);
pub const NTSYNC_IOC_EVENT_READ: c_ulong = ioc(IOC_READ, 0x8d, 8);

// --- backend selection -------------------------------------------------
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncBackend {
    Ntsync,
    EventFd,
}

#[derive(Clone, Copy, Debug)]
pub struct BackendSelection {
    pub backend: SyncBackend,
    pub device_fd: i32,
    /// Exact reason when not ntsync: "no_/dev/ntsync",
    /// "forced_eventfd", or "" when ntsync is live.
    pub fallback_reason: &'static str,
    pub strict: bool,
}

static DEVICE: OnceLock<BackendSelection> = OnceLock::new();

fn probe() -> BackendSelection {
    let env = std::env::var("RUSTYTREE_NTSYNC").unwrap_or_default();
    if env == "0" {
        return BackendSelection {
            backend: SyncBackend::EventFd,
            device_fd: -1,
            fallback_reason: "forced_eventfd",
            strict: false,
        };
    }
    let strict = env == "1";
    let path = b"/dev/ntsync\0";
    let fd = unsafe { open(path.as_ptr() as *const c_char, O_RDWR | O_CLOEXEC) };
    if fd >= 0 {
        BackendSelection {
            backend: SyncBackend::Ntsync,
            device_fd: fd,
            fallback_reason: "",
            strict,
        }
    } else {
        BackendSelection {
            backend: SyncBackend::EventFd,
            device_fd: -1,
            fallback_reason: "no_/dev/ntsync",
            strict,
        }
    }
}

/// The one dispatcher sync backend for this process, probed
/// once. The device fd (when present) is held for the process
/// lifetime: ntsync objects may only wait with objects from
/// the same device instance.
pub fn selection() -> BackendSelection {
    *DEVICE.get_or_init(probe)
}

// --- event operations --------------------------------------------------
/// Create an event. Returns (status, fd); fd is an ntsync
/// event fd on the ntsync backend, an eventfd otherwise.
/// Strict mode with no device refuses (NOT_IMPLEMENTED)
/// instead of downgrading.
pub fn create_event(manual_reset: bool, initial_state: bool) -> (NtStatus, i32) {
    let sel = selection();
    if sel.backend == SyncBackend::Ntsync {
        let mut args = NtsyncEventArgs {
            manual: manual_reset as u32,
            signaled: initial_state as u32,
        };
        let fd = unsafe {
            ioctl(
                sel.device_fd,
                NTSYNC_IOC_CREATE_EVENT,
                &mut args as *mut NtsyncEventArgs as *mut c_void,
            )
        };
        if fd >= 0 {
            return (STATUS_SUCCESS, fd);
        }
        return (STATUS_INSUFFICIENT_RESOURCES, -1);
    }
    if sel.strict {
        return (STATUS_NOT_IMPLEMENTED, -1);
    }
    let fd = unsafe { eventfd(0, EFD_CLOEXEC) };
    if fd < 0 {
        return (STATUS_NO_MEMORY, -1);
    }
    if initial_state {
        let one: u64 = 1;
        if unsafe { write(fd, &one as *const u64 as *const c_void, 8) } != 8 {
            unsafe { close(fd) };
            return (STATUS_INVALID_PARAMETER, -1);
        }
    }
    (STATUS_SUCCESS, fd)
}

// --- mutant / semaphore operations -------------------------------------
/// Create a semaphore. Returns (status, fd): ntsync fd on the
/// ntsync backend; (SUCCESS, -1) on fallback, meaning the
/// dispatcher's table owns count/max (no fd is faked);
/// strict mode with no device refuses (NOT_IMPLEMENTED).
pub fn create_semaphore(initial: i32, maximum: i32) -> (NtStatus, i32) {
    if maximum <= 0 || initial < 0 || initial > maximum {
        return (STATUS_INVALID_PARAMETER, -1);
    }
    let sel = selection();
    if sel.backend == SyncBackend::Ntsync {
        let mut args = NtsyncSemArgs { count: initial as u32, max: maximum as u32 };
        let fd = unsafe { ioctl(sel.device_fd, NTSYNC_IOC_CREATE_SEM,
            &mut args as *mut NtsyncSemArgs as *mut c_void) };
        return if fd >= 0 { (STATUS_SUCCESS, fd) }
               else { (STATUS_INSUFFICIENT_RESOURCES, -1) };
    }
    if sel.strict { return (STATUS_NOT_IMPLEMENTED, -1); }
    (STATUS_SUCCESS, -1)
}

/// Create a mutant. `owner` is the calling thread's TID when
/// initially owned (count 1), ignored otherwise (owner 0,
/// count 0 -- the only other shape CREATE_MUTEX accepts).
/// Fallback/strict contract as `create_semaphore`.
pub fn create_mutant(initial_owner: bool, owner: u32) -> (NtStatus, i32) {
    if initial_owner && owner == 0 {
        return (STATUS_INVALID_PARAMETER, -1);
    }
    let sel = selection();
    if sel.backend == SyncBackend::Ntsync {
        let mut args = NtsyncMutexArgs {
            owner: if initial_owner { owner } else { 0 },
            count: if initial_owner { 1 } else { 0 },
        };
        let fd = unsafe { ioctl(sel.device_fd, NTSYNC_IOC_CREATE_MUTEX,
            &mut args as *mut NtsyncMutexArgs as *mut c_void) };
        return if fd >= 0 { (STATUS_SUCCESS, fd) }
               else { (STATUS_INSUFFICIENT_RESOURCES, -1) };
    }
    if sel.strict { return (STATUS_NOT_IMPLEMENTED, -1); }
    (STATUS_SUCCESS, -1)
}

fn ntsync_live_fd(fd: i32) -> bool {
    fd >= 0 && selection().backend == SyncBackend::Ntsync
}

/// SEM_RELEASE: add `release` to the count; on success the
/// previous count is returned. EOVERFLOW (would pass max)
/// maps to STATUS_SEMAPHORE_LIMIT_EXCEEDED, count unchanged.
/// None = no ntsync fd; the caller uses its table instead.
pub fn release_semaphore(fd: i32, release: i32) -> Option<(NtStatus, u32)> {
    if release <= 0 {
        return Some((STATUS_INVALID_PARAMETER, 0));
    }
    if !ntsync_live_fd(fd) { return None; }
    let mut count = release as u32;
    let r = unsafe { ioctl(fd, NTSYNC_IOC_SEM_RELEASE,
        &mut count as *mut u32 as *mut c_void) };
    if r == 0 { return Some((STATUS_SUCCESS, count)); }
    Some(match errno() {
        EOVERFLOW => (STATUS_SEMAPHORE_LIMIT_EXCEEDED, 0),
        EINVAL => (STATUS_INVALID_PARAMETER, 0),
        _ => (STATUS_INVALID_HANDLE, 0),
    })
}

/// MUTEX_UNLOCK by `owner` (must be the current owner; EPERM
/// maps to STATUS_MUTANT_NOT_OWNED). Previous recursion
/// count on success. None = table fallback.
pub fn unlock_mutant(fd: i32, owner: u32) -> Option<(NtStatus, u32)> {
    if owner == 0 {
        return Some((STATUS_MUTANT_NOT_OWNED, 0));
    }
    if !ntsync_live_fd(fd) { return None; }
    let mut args = NtsyncMutexArgs { owner, count: 0 };
    let r = unsafe { ioctl(fd, NTSYNC_IOC_MUTEX_UNLOCK,
        &mut args as *mut NtsyncMutexArgs as *mut c_void) };
    if r == 0 { return Some((STATUS_SUCCESS, args.count)); }
    Some(match errno() {
        EPERM => (STATUS_MUTANT_NOT_OWNED, 0),
        EOWNERDEAD => (STATUS_ABANDONED_WAIT_0, 0),
        EINVAL => (STATUS_INVALID_PARAMETER, 0),
        _ => (STATUS_INVALID_HANDLE, 0),
    })
}

/// MUTEX_KILL: mark a mutant owned by `owner` abandoned
/// (owner death; the NT emulator must call this, the driver
/// does not track thread death). The next acquiring wait
/// gets STATUS_ABANDONED_WAIT_0. None = table fallback.
pub fn kill_mutant(fd: i32, owner: u32) -> Option<NtStatus> {
    if owner == 0 { return Some(STATUS_INVALID_PARAMETER); }
    if !ntsync_live_fd(fd) { return None; }
    let mut o = owner;
    let r = unsafe { ioctl(fd, NTSYNC_IOC_MUTEX_KILL,
        &mut o as *mut u32 as *mut c_void) };
    if r == 0 { return Some(STATUS_SUCCESS); }
    Some(match errno() {
        EPERM => STATUS_MUTANT_NOT_OWNED,
        EINVAL => STATUS_INVALID_PARAMETER,
        _ => STATUS_INVALID_HANDLE,
    })
}

/// SEM_READ: current (count, max). None = table fallback.
pub fn read_semaphore(fd: i32) -> Option<(u32, u32)> {
    if !ntsync_live_fd(fd) { return None; }
    let mut args = NtsyncSemArgs::default();
    let r = unsafe { ioctl(fd, NTSYNC_IOC_SEM_READ,
        &mut args as *mut NtsyncSemArgs as *mut c_void) };
    if r == 0 { Some((args.count, args.max)) } else { None }
}

/// MUTEX_READ: current (owner, count); an abandoned mutant
/// reads as (0, 0) with STATUS_ABANDONED_WAIT_0. None =
/// table fallback.
pub fn read_mutant(fd: i32) -> Option<(NtStatus, u32, u32)> {
    if !ntsync_live_fd(fd) { return None; }
    let mut args = NtsyncMutexArgs::default();
    let r = unsafe { ioctl(fd, NTSYNC_IOC_MUTEX_READ,
        &mut args as *mut NtsyncMutexArgs as *mut c_void) };
    if r == 0 {
        Some((STATUS_SUCCESS, args.owner, args.count))
    } else if errno() == EOWNERDEAD {
        Some((STATUS_ABANDONED_WAIT_0, 0, 0))
    } else {
        None
    }
}

/// EVENT_READ: current (manual, signaled). None = fallback.
pub fn read_event(fd: i32) -> Option<(bool, bool)> {
    if !ntsync_live_fd(fd) { return None; }
    let mut args = NtsyncEventArgs::default();
    let r = unsafe { ioctl(fd, NTSYNC_IOC_EVENT_READ,
        &mut args as *mut NtsyncEventArgs as *mut c_void) };
    if r == 0 { Some((args.manual != 0, args.signaled != 0)) } else { None }
}

fn event_ioctl(fd: i32, request: c_ulong) -> Option<NtStatus> {
    // Only attempted when the device exists; ENOTTY/EINVAL
    // means this fd is an eventfd from before a backend flip,
    // so the caller falls through to eventfd mechanics.
    if selection().backend != SyncBackend::Ntsync {
        return None;
    }
    let mut prev: u32 = 0;
    let r = unsafe { ioctl(fd, request, &mut prev as *mut u32 as *mut c_void) };
    if r == 0 {
        return Some(STATUS_SUCCESS);
    }
    match errno() {
        ENOTTY | EINVAL => None,
        _ => Some(STATUS_INVALID_HANDLE),
    }
}

pub fn set_event(fd: i32) -> NtStatus {
    if let Some(s) = event_ioctl(fd, NTSYNC_IOC_EVENT_SET) {
        return s;
    }
    let one: u64 = 1;
    if unsafe { write(fd, &one as *const u64 as *const c_void, 8) } == 8 {
        STATUS_SUCCESS
    } else {
        STATUS_INVALID_HANDLE
    }
}

pub fn clear_event(fd: i32) -> NtStatus {
    if let Some(s) = event_ioctl(fd, NTSYNC_IOC_EVENT_RESET) {
        return s;
    }
    let mut buf = [0u8; 8];
    let _ = unsafe { read(fd, buf.as_mut_ptr() as *mut c_void, 8) };
    STATUS_SUCCESS
}

pub fn pulse_event(fd: i32) -> NtStatus {
    if let Some(s) = event_ioctl(fd, NTSYNC_IOC_EVENT_PULSE) {
        return s;
    }
    // eventfd has no pulse: set+drain is the closest honest
    // shape, and waiters already in poll may or may not wake.
    let s = set_event(fd);
    if s == STATUS_SUCCESS {
        clear_event(fd)
    } else {
        s
    }
}

fn monotonic_ns() -> u64 {
    let mut ts = Timespec::default();
    unsafe { clock_gettime(CLOCK_MONOTONIC, &mut ts) };
    (ts.tv_sec as u64) * 1_000_000_000 + ts.tv_nsec as u64
}

fn nt_timeout_to_ntsync(timeout_100ns: *const i64) -> (u64, u32) {
    if timeout_100ns.is_null() {
        (u64::MAX, 0)
    } else {
        let ticks = unsafe { *timeout_100ns };
        if ticks < 0 {
            (monotonic_ns().saturating_add(ticks.unsigned_abs().saturating_mul(100)), 0)
        } else {
            // FILETIME (1601) -> realtime ns (1970).
            const EPOCH_DIFF_NS: u64 = 11_644_473_600_000_000_000;
            (
                (ticks as u64).saturating_mul(100).saturating_sub(EPOCH_DIFF_NS),
                NTSYNC_WAIT_REALTIME,
            )
        }
    }
}

/// WAIT_ANY / WAIT_ALL over ntsync object fds (event, mutant,
/// semaphore from this device instance). `owner` is the
/// acquiring thread's TID: a mutant is acquired for it
/// (recursion if already owner), a semaphore count is
/// decremented, an auto-reset event is designaled -- all
/// atomically by the kernel. Returns (status, index): index
/// is the acquired object for WAIT_ANY. Acquiring an
/// abandoned mutant succeeds with STATUS_ABANDONED_WAIT_0
/// (+ index semantics are the caller's: NT returns
/// STATUS_ABANDONED_WAIT_0 + index for wait-any). No device
/// (or no fds) is STATUS_NOT_IMPLEMENTED: the dispatcher's
/// table wait is the fallback, never a faked ioctl.
pub fn wait_objects(fds: &[i32], wait_all: bool, owner: u32,
                    timeout_100ns: *const i64) -> (NtStatus, u32) {
    if fds.len() > NTSYNC_MAX_WAIT_COUNT {
        // Kernel: count > NTSYNC_MAX_WAIT_COUNT (64) is EINVAL;
        // NT's own wait limit is also 64.
        return (STATUS_INVALID_PARAMETER, u32::MAX);
    }
    let sel = selection();
    if sel.backend != SyncBackend::Ntsync || fds.is_empty() || owner == 0 {
        return (STATUS_NOT_IMPLEMENTED, u32::MAX);
    }
    let (timeout, flags) = nt_timeout_to_ntsync(timeout_100ns);
    let mut args = NtsyncWaitArgs {
        timeout,
        objs: fds.as_ptr() as u64,
        count: fds.len() as u32,
        index: u32::MAX,
        flags,
        owner,
        alert: 0,
        pad: 0,
    };
    let request = if wait_all { NTSYNC_IOC_WAIT_ALL } else { NTSYNC_IOC_WAIT_ANY };
    loop {
        let r = unsafe { ioctl(sel.device_fd, request,
            &mut args as *mut NtsyncWaitArgs as *mut c_void) };
        if r == 0 {
            return (STATUS_SUCCESS, args.index);
        }
        match errno() {
            EINTR => continue,
            ETIMEDOUT => return (STATUS_TIMEOUT, u32::MAX),
            // Acquired, but a mutant was abandoned: owned by
            // `owner` now with count 1, index still set.
            EOWNERDEAD => return (STATUS_ABANDONED_WAIT_0, args.index),
            _ => return (STATUS_INVALID_HANDLE, u32::MAX),
        }
    }
}

fn current_tid() -> u32 {
    (unsafe { syscall(SYS_GETTID) }) as u32
}

/// Wait on one ntsync object fd (mutant/semaphore/event).
/// NT timeout: null = infinite, negative = relative 100ns,
/// positive = absolute FILETIME. STATUS_ABANDONED_WAIT_0
/// when an abandoned mutant is acquired.
pub fn wait_object(fd: i32, timeout_100ns: *const i64) -> NtStatus {
    if !ntsync_live_fd(fd) {
        return STATUS_NOT_IMPLEMENTED;
    }
    wait_objects(&[fd], false, current_tid(), timeout_100ns).0
}

/// Wait on one event fd. On ntsync the kernel acquires
/// atomically (auto-reset consumed by the wait); on the
/// eventfd fallback, poll.
pub fn wait_event(fd: i32, timeout_100ns: *const i64) -> NtStatus {
    if selection().backend == SyncBackend::Ntsync {
        let s = wait_object(fd, timeout_100ns);
        if s != STATUS_INVALID_HANDLE {
            return s;
        }
        // ENOTTY/EINVAL shape: an eventfd from before a
        // backend flip; poll below.
    }
    let timeout_ms: c_int = if timeout_100ns.is_null() {
        -1
    } else {
        let ticks = unsafe { *timeout_100ns };
        if ticks >= 0 {
            return STATUS_NOT_IMPLEMENTED; // absolute: eventfd path
        }
        (((-ticks) * 100) / 1_000_000) as c_int
    };
    let mut pfd = PollFd { fd, events: POLLIN, revents: 0 };
    let r = unsafe { poll(&mut pfd, 1, timeout_ms) };
    if r > 0 {
        STATUS_SUCCESS
    } else if r == 0 {
        STATUS_TIMEOUT
    } else {
        STATUS_INVALID_HANDLE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ioctl_encodings_match_uapi() {
        // linux/ntsync.h, type 'N' (0x4e). Every value below
        // recomputed from _IOC(dir,'N',nr,size); a previous
        // revision used type 0xb4 and grouped nr by object,
        // which made all 14 encodings wrong while this test
        // still passed -- pin against the header, not memory.
        assert_eq!(NTSYNC_IOC_CREATE_SEM, 0x4008_4e80); // _IOW 0x80,8
        assert_eq!(NTSYNC_IOC_SEM_RELEASE, 0xc004_4e81); // _IOWR 0x81,4
        assert_eq!(NTSYNC_IOC_WAIT_ANY, 0xc028_4e82); // _IOWR 0x82,40
        assert_eq!(NTSYNC_IOC_WAIT_ALL, 0xc028_4e83); // _IOWR 0x83,40
        assert_eq!(NTSYNC_IOC_CREATE_MUTEX, 0x4008_4e84); // _IOW 0x84,8
        assert_eq!(NTSYNC_IOC_MUTEX_UNLOCK, 0xc008_4e85); // _IOWR 0x85,8
        assert_eq!(NTSYNC_IOC_MUTEX_KILL, 0x4004_4e86); // _IOW 0x86,4
        assert_eq!(NTSYNC_IOC_CREATE_EVENT, 0x4008_4e87); // _IOW 0x87,8
        assert_eq!(NTSYNC_IOC_EVENT_SET, 0x8004_4e88); // _IOR 0x88,4
        assert_eq!(NTSYNC_IOC_EVENT_RESET, 0x8004_4e89); // _IOR 0x89,4
        assert_eq!(NTSYNC_IOC_EVENT_PULSE, 0x8004_4e8a); // _IOR 0x8a,4
        assert_eq!(NTSYNC_IOC_SEM_READ, 0x8008_4e8b); // _IOR 0x8b,8
        assert_eq!(NTSYNC_IOC_MUTEX_READ, 0x8008_4e8c); // _IOR 0x8c,8
        assert_eq!(NTSYNC_IOC_EVENT_READ, 0x8008_4e8d); // _IOR 0x8d,8
        assert_eq!(NTSYNC_WAIT_REALTIME, 0x1);
        assert_eq!(NTSYNC_MAX_WAIT_COUNT, 64);
        // Struct sizes AND field offsets (uAPI order; pre-merge
        // patch docs had signaled-first / owner-before-index).
        assert_eq!(std::mem::size_of::<NtsyncSemArgs>(), 8);
        assert_eq!(std::mem::offset_of!(NtsyncSemArgs, count), 0);
        assert_eq!(std::mem::offset_of!(NtsyncSemArgs, max), 4);
        assert_eq!(std::mem::size_of::<NtsyncMutexArgs>(), 8);
        assert_eq!(std::mem::offset_of!(NtsyncMutexArgs, owner), 0);
        assert_eq!(std::mem::offset_of!(NtsyncMutexArgs, count), 4);
        assert_eq!(std::mem::size_of::<NtsyncEventArgs>(), 8);
        assert_eq!(std::mem::offset_of!(NtsyncEventArgs, manual), 0);
        assert_eq!(std::mem::offset_of!(NtsyncEventArgs, signaled), 4);
        assert_eq!(std::mem::size_of::<NtsyncWaitArgs>(), 40);
        assert_eq!(std::mem::offset_of!(NtsyncWaitArgs, timeout), 0);
        assert_eq!(std::mem::offset_of!(NtsyncWaitArgs, objs), 8);
        assert_eq!(std::mem::offset_of!(NtsyncWaitArgs, count), 16);
        assert_eq!(std::mem::offset_of!(NtsyncWaitArgs, index), 20);
        assert_eq!(std::mem::offset_of!(NtsyncWaitArgs, flags), 24);
        assert_eq!(std::mem::offset_of!(NtsyncWaitArgs, owner), 28);
        assert_eq!(std::mem::offset_of!(NtsyncWaitArgs, alert), 32);
        assert_eq!(std::mem::offset_of!(NtsyncWaitArgs, pad), 36);
        // count > 64 is EINVAL in-kernel; guard fires before
        // any backend/device check, so this holds in-container.
        let many = [0i32; 65];
        let rel: i64 = -10_000;
        assert_eq!(wait_objects(&many, false, 1, &rel),
                   (STATUS_INVALID_PARAMETER, u32::MAX));
        assert_eq!(wait_objects(&many, true, 1, &rel),
                   (STATUS_INVALID_PARAMETER, u32::MAX));
    }

    #[test]
    fn selection_is_exact_about_device() {
        let sel = selection();
        if std::path::Path::new("/dev/ntsync").exists() {
            // Device present: ntsync unless forced off. No
            // claim either way beyond the probe result.
            if std::env::var("RUSTYTREE_NTSYNC").as_deref() == Ok("0") {
                assert_eq!(sel.backend, SyncBackend::EventFd);
                assert_eq!(sel.fallback_reason, "forced_eventfd");
            } else {
                assert_eq!(sel.backend, SyncBackend::Ntsync);
                assert!(sel.device_fd >= 0);
                assert_eq!(sel.fallback_reason, "");
            }
        } else {
            // Container proof: no device, eventfd fallback,
            // reason named, no ioctl claimed.
            assert_eq!(sel.backend, SyncBackend::EventFd);
            assert_eq!(sel.device_fd, -1);
            let want = if std::env::var("RUSTYTREE_NTSYNC").as_deref()
                == Ok("0") { "forced_eventfd" } else { "no_/dev/ntsync" };
            assert_eq!(sel.fallback_reason, want);
        }
    }

    #[test]
    fn event_roundtrip_on_selected_backend() {
        let (s, fd) = create_event(true, false);
        if selection().strict && selection().backend == SyncBackend::EventFd {
            assert_eq!(s, STATUS_NOT_IMPLEMENTED);
            return;
        }
        assert_eq!(s, STATUS_SUCCESS);
        assert!(fd >= 0);
        let zero: i64 = 0;
        // Poll-once semantics differ: ntsync timeout 0 is
        // relative-now; eventfd path treats >=0 absolute.
        // Use a 1ms relative timeout for the unsignaled check.
        let rel: i64 = -10_000;
        assert_eq!(wait_event(fd, &rel), STATUS_TIMEOUT);
        let _ = zero;
        assert_eq!(set_event(fd), STATUS_SUCCESS);
        assert_eq!(wait_event(fd, &rel), STATUS_SUCCESS);
        assert_eq!(clear_event(fd), STATUS_SUCCESS);
        assert_eq!(wait_event(fd, &rel), STATUS_TIMEOUT);
        unsafe { close(fd) };
    }
    #[test]
    fn mutant_semaphore_backend_contract() {
        // Validation is backend-independent.
        assert_eq!(create_semaphore(2, 1).0, STATUS_INVALID_PARAMETER);
        assert_eq!(create_semaphore(0, 0).0, STATUS_INVALID_PARAMETER);
        assert_eq!(create_mutant(true, 0).0, STATUS_INVALID_PARAMETER);
        assert_eq!(release_semaphore(-1, 0),
                   Some((STATUS_INVALID_PARAMETER, 0)));
        let sel = selection();
        let me = current_tid();
        assert_ne!(me, 0);
        if sel.backend == SyncBackend::EventFd {
            if sel.strict {
                // Strict refuses downgrade for both kinds.
                assert_eq!(create_semaphore(1, 2),
                           (STATUS_NOT_IMPLEMENTED, -1));
                assert_eq!(create_mutant(false, me),
                           (STATUS_NOT_IMPLEMENTED, -1));
            } else {
                // Honest table fallback: success, fd -1 (no
                // faked eventfd), release/unlock/read/wait
                // defer to the dispatcher's table (None /
                // NOT_IMPLEMENTED), no ioctl claimed.
                assert_eq!(create_semaphore(1, 2), (STATUS_SUCCESS, -1));
                assert_eq!(create_mutant(true, me), (STATUS_SUCCESS, -1));
                assert_eq!(release_semaphore(-1, 1), None);
                assert_eq!(unlock_mutant(-1, me), None);
                assert_eq!(kill_mutant(-1, me), None);
                assert_eq!(read_semaphore(-1), None);
                assert_eq!(read_mutant(-1), None);
                let rel: i64 = -10_000;
                assert_eq!(wait_object(-1, &rel), STATUS_NOT_IMPLEMENTED);
                assert_eq!(wait_objects(&[-1], false, me, &rel).0,
                           STATUS_NOT_IMPLEMENTED);
                assert_eq!(wait_objects(&[-1], true, me, &rel).0,
                           STATUS_NOT_IMPLEMENTED);
            }
            return;
        }
        // Device present: real kernel roundtrip.
        let rel: i64 = -10_000;
        let (st, sem) = create_semaphore(1, 2);
        assert_eq!(st, STATUS_SUCCESS);
        assert!(sem >= 0);
        assert_eq!(read_semaphore(sem), Some((1, 2)));
        assert_eq!(wait_object(sem, &rel), STATUS_SUCCESS); // 1->0
        assert_eq!(wait_object(sem, &rel), STATUS_TIMEOUT);
        assert_eq!(release_semaphore(sem, 2), Some((STATUS_SUCCESS, 0)));
        assert_eq!(release_semaphore(sem, 1),
                   Some((STATUS_SEMAPHORE_LIMIT_EXCEEDED, 0)));
        assert_eq!(read_semaphore(sem), Some((2, 2)));
        let (st, mtx) = create_mutant(false, me);
        assert_eq!(st, STATUS_SUCCESS);
        assert!(mtx >= 0);
        assert_eq!(wait_object(mtx, &rel), STATUS_SUCCESS);
        assert_eq!(wait_object(mtx, &rel), STATUS_SUCCESS); // recurse
        assert_eq!(read_mutant(mtx), Some((STATUS_SUCCESS, me, 2)));
        assert_eq!(unlock_mutant(mtx, me), Some((STATUS_SUCCESS, 2)));
        // Abandon: kill while owned, next acquire reports it.
        assert_eq!(kill_mutant(mtx, me), Some(STATUS_SUCCESS));
        assert_eq!(read_mutant(mtx),
                   Some((STATUS_ABANDONED_WAIT_0, 0, 0)));
        assert_eq!(wait_object(mtx, &rel), STATUS_ABANDONED_WAIT_0);
        assert_eq!(read_mutant(mtx), Some((STATUS_SUCCESS, me, 1)));
        assert_eq!(unlock_mutant(mtx, me), Some((STATUS_SUCCESS, 1)));
        assert_eq!(unlock_mutant(mtx, me),
                   Some((STATUS_MUTANT_NOT_OWNED, 0)));
        // WAIT_ALL acquires both atomically.
        let (st, idx) = wait_objects(&[sem, mtx], true, me, &rel);
        assert_eq!(st, STATUS_SUCCESS);
        assert_eq!(idx, 0);
        assert_eq!(read_semaphore(sem), Some((1, 2)));
        assert_eq!(unlock_mutant(mtx, me), Some((STATUS_SUCCESS, 1)));
        unsafe { close(sem); close(mtx); }
    }
}
