#![no_std]

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use nk_ntabi::{Handle, NtStatus};

/// Windows NT Interrupt Request Levels (IRQLs).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kirql {
    PassiveLevel = 0,
    ApcLevel = 1,
    DispatchLevel = 2,
    ClockLevel = 13,
    IpiLevel = 14,
    HighLevel = 15,
}

/// Minimal spinlock implementing `KeAcquireSpinLock` / `KeReleaseSpinLock` with IRQL tracking.
pub struct KSpinLock {
    locked: AtomicBool,
}

impl KSpinLock {
    pub const fn new() -> Self {
        Self {
            locked: AtomicBool::new(false),
        }
    }

    pub fn acquire<'a>(&'a self, current_irql: &AtomicU8) -> KSpinLockGuard<'a> {
        let old_irql = current_irql.load(Ordering::Acquire);
        if old_irql < Kirql::DispatchLevel as u8 {
            current_irql.store(Kirql::DispatchLevel as u8, Ordering::Release);
        }
        while self
            .locked
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
        KSpinLockGuard {
            lock: self,
            current_irql,
            old_irql,
        }
    }
}

pub struct KSpinLockGuard<'a> {
    lock: &'a KSpinLock,
    current_irql: &'a AtomicU8,
    old_irql: u8,
}

impl Drop for KSpinLockGuard<'_> {
    fn drop(&mut self) {
        self.lock.locked.store(false, Ordering::Release);
        self.current_irql.store(self.old_irql, Ordering::Release);
    }
}

/// Dispatcher object types matching `KOBJECTS` in Windows NT.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatcherObjectType {
    NotificationEvent = 0, // Manual-reset event
    SynchronizationEvent = 1, // Auto-reset event
    Mutant = 2,
    Process = 3,
    Queue = 4,
    Semaphore = 5,
    Thread = 6,
    TimerNotification = 8,
    TimerSynchronization = 9,
}

/// Common NT `DISPATCHER_HEADER` shared by all waitable kernel objects.
#[derive(Debug)]
pub struct DispatcherHeader {
    pub obj_type: DispatcherObjectType,
    pub signal_state: AtomicU32, // > 0 means signaled
}

impl DispatcherHeader {
    pub const fn new(obj_type: DispatcherObjectType, initial_state: i32) -> Self {
        Self {
            obj_type,
            signal_state: AtomicU32::new(initial_state as u32),
        }
    }

    #[inline]
    pub fn is_signaled(&self) -> bool {
        (self.signal_state.load(Ordering::Acquire) as i32) > 0
    }
}

/// Windows NT `KEVENT`.
#[derive(Debug)]
pub struct KEvent {
    pub header: DispatcherHeader,
}

impl KEvent {
    pub const fn new(manual_reset: bool, initial_state: bool) -> Self {
        let kind = if manual_reset {
            DispatcherObjectType::NotificationEvent
        } else {
            DispatcherObjectType::SynchronizationEvent
        };
        Self {
            header: DispatcherHeader::new(kind, if initial_state { 1 } else { 0 }),
        }
    }

    /// `KeSetEvent`: sets signal state to 1 and returns previous state.
    pub fn set(&self) -> i32 {
        self.header.signal_state.swap(1, Ordering::AcqRel) as i32
    }

    /// `KeResetEvent` / `KeClearEvent`: resets signal state to 0 and returns previous state.
    pub fn reset(&self) -> i32 {
        self.header.signal_state.swap(0, Ordering::AcqRel) as i32
    }

    /// Attempts to satisfy a wait immediately without blocking.
    pub fn try_acquire(&self) -> bool {
        match self.header.obj_type {
            DispatcherObjectType::NotificationEvent => self.header.is_signaled(),
            DispatcherObjectType::SynchronizationEvent => self
                .header
                .signal_state
                .compare_exchange(1, 0, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok(),
            _ => false,
        }
    }
}

/// Windows NT `KMUTANT` (Mutex supporting recursive ownership by the same thread ID).
#[derive(Debug)]
pub struct KMutant {
    pub header: DispatcherHeader,
    pub owner_tid: AtomicU64,
    pub recursion_count: AtomicU32,
}

impl KMutant {
    pub const fn new(initial_owner_tid: Option<u64>) -> Self {
        match initial_owner_tid {
            Some(tid) => Self {
                header: DispatcherHeader::new(DispatcherObjectType::Mutant, 0),
                owner_tid: AtomicU64::new(tid),
                recursion_count: AtomicU32::new(1),
            },
            None => Self {
                header: DispatcherHeader::new(DispatcherObjectType::Mutant, 1),
                owner_tid: AtomicU64::new(0),
                recursion_count: AtomicU32::new(0),
            },
        }
    }

    /// Attempts to acquire the mutant for `tid`.
    pub fn try_acquire(&self, tid: u64) -> bool {
        if tid == 0 {
            return false;
        }
        // Recursive acquisition by current owner
        if self.owner_tid.load(Ordering::Acquire) == tid {
            self.recursion_count.fetch_add(1, Ordering::AcqRel);
            return true;
        }
        // Unowned acquisition (signal_state == 1 -> 0)
        if self
            .header
            .signal_state
            .compare_exchange(1, 0, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
        {
            self.owner_tid.store(tid, Ordering::Release);
            self.recursion_count.store(1, Ordering::Release);
            return true;
        }
        false
    }

    /// `KeReleaseMutant`: decrements recursion count and signals when released.
    pub fn release(&self, tid: u64) -> Result<i32, NtStatus> {
        if self.owner_tid.load(Ordering::Acquire) != tid {
            return Err(NtStatus::STATUS_ACCESS_DENIED);
        }
        let prev = self.recursion_count.fetch_sub(1, Ordering::AcqRel);
        if prev == 1 {
            self.owner_tid.store(0, Ordering::Release);
            self.header.signal_state.store(1, Ordering::Release);
        }
        Ok((prev as i32) - 1)
    }
}

/// Windows NT `KSEMAPHORE`.
#[derive(Debug)]
pub struct KSemaphore {
    pub header: DispatcherHeader,
    pub limit: i32,
}

impl KSemaphore {
    pub const fn new(count: i32, limit: i32) -> Self {
        Self {
            header: DispatcherHeader::new(DispatcherObjectType::Semaphore, count),
            limit,
        }
    }

    pub fn try_acquire(&self) -> bool {
        let mut cur = self.header.signal_state.load(Ordering::Acquire) as i32;
        while cur > 0 {
            match self.header.signal_state.compare_exchange_weak(
                cur as u32,
                (cur - 1) as u32,
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => return true,
                Err(actual) => cur = actual as i32,
            }
        }
        false
    }

    pub fn release(&self, adjustment: i32) -> Result<i32, NtStatus> {
        if adjustment <= 0 {
            return Err(NtStatus::STATUS_INVALID_PARAMETER);
        }
        let mut cur = self.header.signal_state.load(Ordering::Acquire) as i32;
        loop {
            let next = cur.saturating_add(adjustment);
            if next > self.limit {
                return Err(NtStatus::STATUS_INVALID_PARAMETER);
            }
            match self.header.signal_state.compare_exchange_weak(
                cur as u32,
                next as u32,
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => return Ok(cur),
                Err(actual) => cur = actual as i32,
            }
        }
    }
}

/// Thread scheduling states matching `KTHREAD_STATE`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KThreadState {
    Initialized = 0,
    Ready = 1,
    Running = 2,
    Standby = 3,
    Terminated = 4,
    Waiting = 5,
    Transition = 6,
}

/// Minimal `KTHREAD` control block tracked by the userspace dispatcher.
#[derive(Debug)]
pub struct KThread {
    pub tid: u64,
    pub pid: u64,
    pub teb_va: u64,
    pub entry_point: u64,
    pub state: AtomicU8,
    pub exit_status: AtomicU32,
}

impl KThread {
    pub const fn new(tid: u64, pid: u64, teb_va: u64, entry_point: u64) -> Self {
        Self {
            tid,
            pid,
            teb_va,
            entry_point,
            state: AtomicU8::new(KThreadState::Initialized as u8),
            exit_status: AtomicU32::new(NtStatus::STATUS_PENDING.0 as u32),
        }
    }

    pub fn set_state(&self, st: KThreadState) {
        self.state.store(st as u8, Ordering::Release);
    }

    pub fn terminate(&self, status: NtStatus) {
        self.exit_status.store(status.0 as u32, Ordering::Release);
        self.set_state(KThreadState::Terminated);
    }
}

/// Per-CPU / Per-worker Processor Control Region (`KPCR` / `KPRCB` subset).
pub struct KPcr {
    pub processor_number: u32,
    pub current_irql: AtomicU8,
    pub current_tid: AtomicU64,
    pub tick_count: AtomicU64,
}

impl KPcr {
    pub const fn new(processor_number: u32) -> Self {
        Self {
            processor_number,
            current_irql: AtomicU8::new(Kirql::PassiveLevel as u8),
            current_tid: AtomicU64::new(0),
            tick_count: AtomicU64::new(0),
        }
    }

    pub fn advance_clock_tick(&self) -> u64 {
        self.tick_count.fetch_add(1, Ordering::AcqRel) + 1
    }
}

/// Interior-mutable fixed slot container for `#![no_std]` kernel tables without `alloc`.
pub struct FixedSlot<T> {
    occupied: AtomicBool,
    value: UnsafeCell<Option<T>>,
}

unsafe impl<T: Send> Sync for FixedSlot<T> {}

impl<T> FixedSlot<T> {
    pub const fn empty() -> Self {
        Self {
            occupied: AtomicBool::new(false),
            value: UnsafeCell::new(None),
        }
    }

    pub fn try_insert(&self, item: T) -> Result<(), T> {
        if self
            .occupied
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
.is_err()
{
return Err(item);
}
// SAFETY: occupied transitioned false -> true exclusively for this caller.
unsafe {
*self.value.get() = Some(item);
}
Ok(())
}
pub fn get(&self) -> Option<&T> {
if !self.occupied.load(Ordering::Acquire) {
return None;
}
// SAFETY: Slot remains initialized until remove clears it.
unsafe { (*self.value.get()).as_ref() }
}
pub fn remove(&self) -> Option {
if !self.occupied.load(Ordering::Acquire) {
return None;
}
// SAFETY: Single-owner removal clears value before releasing occupied.
let val = unsafe { (*self.value.get()).take() };
self.occupied.store(false, Ordering::Release);
val
}
}
/// Translates a raw NT handle value into a 0-based table index (NT handles increment by 4).
#[inline]
pub const fn handle_to_index(handle: Handle) -> Option {
if handle.0 == 0 || (handle.0 & 0x3) != 0 {
return None;
}
Some(((handle.0 >> 2) - 1) as usize)
}
#[inline]
pub const fn index_to_handle(index: usize) -> Handle {
Handle(((index as u64) + 1) << 2)
}
