//! dpc — DPC model and IRQL rules for the hosted NT executive surface.
//!
//! Fresh Rust, semantics from the NT kernel model (KeInsertQueueDpc,
//! KeRaiseIrql / KeLowerIrql / KeGetCurrentIrql, KeSetTimer, DPC + fence
//! completion). No NT source was copied; this is a userspace model of the
//! rules, built on std threads and atomics.
//!
//! Rules modeled here:
//! - DPCs run at DISPATCH_LEVEL, in FIFO order, on a worker thread.
//! - A DPC object cannot be queued twice: the second insert returns false
//!   and the routine runs once.
//! - IRQL is per-thread: PASSIVE_LEVEL (0) < APC_LEVEL (1) <
//!   DISPATCH_LEVEL (2) < DIRQL (3). Raising to a lower level and lowering
//!   to a higher level are both errors.
//! - A thread at DISPATCH_LEVEL or above must not wait. Fence waits refuse
//!   at DISPATCH_LEVEL instead of blocking.
//! - The fence is the only truth: a DPC retires work, publishes a fence
//!   value, and wakes the waiter. A fence nobody publishes never completes
//!   — a wait with a deadline reports timeout distinctly from success
//!   (the TDR shape).
//!
//! The DPC queue itself is protected by a spinlock (the userspace stand-in
//! for the NT DPC spinlock), so KeInsertQueueDpc never blocks and is safe
//! to call at DISPATCH_LEVEL. The worker thread sleeps on a condvar; the
//! insert path never touches that mutex.

use std::cell::{Cell, UnsafeCell};
use std::collections::VecDeque;
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

// ---------------------------------------------------------------------------
// IRQL
// ---------------------------------------------------------------------------

/// Interrupt request level. Ordered: PASSIVE < APC < DISPATCH < DIRQL.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Irql(pub u8);

impl Irql {
    pub fn as_u8(self) -> u8 {
        self.0
    }
}

impl fmt::Display for Irql {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self.0 {
            0 => "PASSIVE_LEVEL",
            1 => "APC_LEVEL",
            2 => "DISPATCH_LEVEL",
            3 => "DIRQL",
            n => return write!(f, "IRQL({})", n),
        };
        write!(f, "{}", name)
    }
}

pub const PASSIVE_LEVEL: Irql = Irql(0);
pub const APC_LEVEL: Irql = Irql(1);
pub const DISPATCH_LEVEL: Irql = Irql(2);
pub const DIRQL: Irql = Irql(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrqlError {
    /// raise_irql to a level below the current one.
    RaiseToLower,
    /// lower_irql to a level above the current one.
    LowerToHigher,
}

impl fmt::Display for IrqlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IrqlError::RaiseToLower => write!(f, "raise_irql to a level below current"),
            IrqlError::LowerToHigher => write!(f, "lower_irql to a level above current"),
        }
    }
}

thread_local! {
    static CURRENT_IRQL: Cell<u8> = Cell::new(0);
}

/// Current IRQL of this thread.
pub fn get_irql() -> Irql {
    Irql(CURRENT_IRQL.with(|c| c.get()))
}

/// Raise this thread's IRQL. Returns the previous level.
/// Errors (and changes nothing) if `new` is below the current level.
pub fn raise_irql(new: Irql) -> Result<Irql, IrqlError> {
    let cur = get_irql();
    if new < cur {
        return Err(IrqlError::RaiseToLower);
    }
    CURRENT_IRQL.with(|c| c.set(new.0));
    Ok(cur)
}

/// Lower this thread's IRQL to `old` (the value a previous raise returned).
/// Errors (and changes nothing) if `old` is above the current level.
pub fn lower_irql(old: Irql) -> Result<(), IrqlError> {
    let cur = get_irql();
    if old > cur {
        return Err(IrqlError::LowerToHigher);
    }
    CURRENT_IRQL.with(|c| c.set(old.0));
    Ok(())
}

/// True when this thread is allowed to block. NT rule: no waiting at
/// DISPATCH_LEVEL or above.
pub fn wait_allowed() -> bool {
    get_irql() < DISPATCH_LEVEL
}

// ---------------------------------------------------------------------------
// SpinLock — the DPC queue lock (userspace stand-in for the NT DPC spinlock)
// ---------------------------------------------------------------------------

pub struct SpinLock<T> {
    locked: AtomicBool,
    data: UnsafeCell<T>,
}

// SAFETY: guarded by the atomic flag; same contract as std Mutex.
unsafe impl<T: Send> Send for SpinLock<T> {}
unsafe impl<T: Send> Sync for SpinLock<T> {}

pub struct SpinLockGuard<'a, T> {
    lock: &'a SpinLock<T>,
}

impl<T> SpinLock<T> {
    pub fn new(data: T) -> Self {
        SpinLock {
            locked: AtomicBool::new(false),
            data: UnsafeCell::new(data),
        }
    }

    pub fn lock(&self) -> SpinLockGuard<'_, T> {
        while self.locked.swap(true, Ordering::Acquire) {
            std::hint::spin_loop();
        }
        SpinLockGuard { lock: self }
    }
}

impl<'a, T> Deref for SpinLockGuard<'a, T> {
    type Target = T;
    fn deref(&self) -> &T {
        unsafe { &*self.lock.data.get() }
    }
}

impl<'a, T> DerefMut for SpinLockGuard<'a, T> {
    fn deref_mut(&mut self) -> &mut T {
        unsafe { &mut *self.lock.data.get() }
    }
}

impl<'a, T> Drop for SpinLockGuard<'a, T> {
    fn drop(&mut self) {
        self.lock.locked.store(false, Ordering::Release);
    }
}

// ---------------------------------------------------------------------------
// DPC
// ---------------------------------------------------------------------------

/// A deferred procedure call: a routine + context, run once at
/// DISPATCH_LEVEL on the DPC worker thread.
pub struct Dpc {
    pub id: u64,
    pub context: u64,
    queued: AtomicBool,
    routine: Mutex<Option<Box<dyn FnOnce(u64) + Send>>>,
}

impl Dpc {
    /// Build a DPC. The routine receives `context` when it runs.
    pub fn new(
        id: u64,
        context: u64,
        routine: Box<dyn FnOnce(u64) + Send>,
    ) -> Arc<Dpc> {
        Arc::new(Dpc {
            id,
            context,
            queued: AtomicBool::new(false),
            routine: Mutex::new(Some(routine)),
        })
    }

    pub fn is_queued(&self) -> bool {
        self.queued.load(Ordering::Acquire)
    }
}

// ---------------------------------------------------------------------------
// DPC queue + worker thread
// ---------------------------------------------------------------------------

/// FIFO DPC queue with a worker thread that drains it. The worker runs each
/// routine at DISPATCH_LEVEL, in insertion order.
pub struct DpcQueue {
    queue: SpinLock<VecDeque<Arc<Dpc>>>,
    pending: AtomicUsize,
    signal: (Mutex<()>, Condvar),
    stopping: AtomicBool,
    worker: Mutex<Option<thread::JoinHandle<()>>>,
}

fn run_dpc(dpc: &Arc<Dpc>) {
    let routine = {
        let mut slot = dpc.routine.lock().unwrap();
        slot.take()
    };
    // No longer queued once dequeued, even if the routine is gone.
    dpc.queued.store(false, Ordering::Release);
    if let Some(routine) = routine {
        let old = raise_irql(DISPATCH_LEVEL).unwrap_or(PASSIVE_LEVEL);
        routine(dpc.context);
        let _ = lower_irql(old);
    }
}

fn worker_loop(queue: &Arc<DpcQueue>) {
    loop {
        // Wait for work or shutdown.
        {
            let mut guard = queue.signal.0.lock().unwrap();
            while queue.pending.load(Ordering::Acquire) == 0
                && !queue.stopping.load(Ordering::Acquire)
            {
                guard = queue.signal.1.wait(guard).unwrap();
            }
        }
        // Drain FIFO.
        loop {
            let dpc = {
                let mut q = queue.queue.lock();
                q.pop_front()
            };
            let Some(dpc) = dpc else { break };
            queue.pending.fetch_sub(1, Ordering::AcqRel);
            run_dpc(&dpc);
        }
        if queue.stopping.load(Ordering::Acquire)
            && queue.pending.load(Ordering::Acquire) == 0
        {
            break;
        }
    }
}

impl DpcQueue {
    /// Create the queue and start its worker thread.
    pub fn new() -> Arc<DpcQueue> {
        let queue = Arc::new(DpcQueue {
            queue: SpinLock::new(VecDeque::new()),
            pending: AtomicUsize::new(0),
            signal: (Mutex::new(()), Condvar::new()),
            stopping: AtomicBool::new(false),
            worker: Mutex::new(None),
        });
        let worker_queue = Arc::clone(&queue);
        let handle = thread::spawn(move || worker_loop(&worker_queue));
        *queue.worker.lock().unwrap() = Some(handle);
        queue
    }

    /// KeInsertQueueDpc: queue a DPC to run on the worker thread.
    /// Returns false (and queues nothing) if the DPC is already queued or
    /// the queue is shutting down. Safe to call at DISPATCH_LEVEL: the
    /// insert path takes only the spinlock and never blocks.
    pub fn insert(&self, dpc: &Arc<Dpc>) -> bool {
        if self.stopping.load(Ordering::Acquire) {
            return false;
        }
        if dpc.queued.swap(true, Ordering::AcqRel) {
            return false; // already queued — NT: a DPC object queues once
        }
        {
            let mut q = self.queue.lock();
            if self.stopping.load(Ordering::Acquire) {
                dpc.queued.store(false, Ordering::Release);
                return false;
            }
            q.push_back(Arc::clone(dpc));
        }
        self.pending.fetch_add(1, Ordering::AcqRel);
        self.signal.1.notify_one();
        true
    }

    pub fn pending_count(&self) -> usize {
        self.pending.load(Ordering::Acquire)
    }

    /// Stop the worker thread after the queued DPCs have run. Idempotent.
    pub fn shutdown(&self) {
        self.stopping.store(true, Ordering::Release);
        self.signal.1.notify_all();
        if let Some(handle) = self.worker.lock().unwrap().take() {
            let _ = handle.join();
        }
    }
}

/// KeSetTimer equivalent: queue `dpc` after `after` elapses. The timer
/// thread is detached; it only inserts, so a late fire after shutdown is
/// a no-op (insert returns false).
pub fn set_timer(queue: &Arc<DpcQueue>, dpc: Arc<Dpc>, after: Duration) {
    let queue = Arc::clone(queue);
    thread::spawn(move || {
        thread::sleep(after);
        let _ = queue.insert(&dpc);
    });
}

// ---------------------------------------------------------------------------
// Fence — the only truth for completion
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FenceError {
    /// The deadline passed with the fence still below the wanted value.
    /// This is the TDR shape: the DPC never published, so the wait never
    /// completed. Distinct from success — never fake it.
    Timeout,
    /// The calling thread is at DISPATCH_LEVEL or above and must not wait.
    WaitAtDispatch,
}

impl fmt::Display for FenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FenceError::Timeout => write!(f, "fence wait timed out (never published)"),
            FenceError::WaitAtDispatch => {
                write!(f, "cannot wait at DISPATCH_LEVEL or above")
            }
        }
    }
}

/// A monotonic completion counter. A DPC retires work, publishes a fence
/// value, and every waiter on that value wakes. Values only move forward.
pub struct Fence {
    state: Mutex<u64>,
    cv: Condvar,
}

impl Fence {
    pub fn new() -> Self {
        Fence {
            state: Mutex::new(0),
            cv: Condvar::new(),
        }
    }

    pub fn current(&self) -> u64 {
        *self.state.lock().unwrap()
    }

    /// Publish a fence value. Only increases; a lower value is ignored.
    /// Wakes all waiters.
    pub fn publish(&self, value: u64) {
        let mut cur = self.state.lock().unwrap();
        if value > *cur {
            *cur = value;
            self.cv.notify_all();
        }
    }

    /// Block until the fence reaches at least `value`, or until `timeout`
    /// elapses (None = wait forever). Returns the fence value reached.
    /// Returns Err(Timeout) on deadline, Err(WaitAtDispatch) if this
    /// thread is at DISPATCH_LEVEL or above.
    pub fn wait_for(&self, value: u64, timeout: Option<Duration>) -> Result<u64, FenceError> {
        if !wait_allowed() {
            return Err(FenceError::WaitAtDispatch);
        }
        let mut cur = self.state.lock().unwrap();
        match timeout {
            Some(t) => {
                let (guard, _) = self
                    .cv
                    .wait_timeout_while(cur, t, |v| *v < value)
                    .unwrap();
                cur = guard;
                if *cur >= value {
                    Ok(*cur)
                } else {
                    Err(FenceError::Timeout)
                }
            }
            None => {
                while *cur < value {
                    cur = self.cv.wait(cur).unwrap();
                }
                Ok(*cur)
            }
        }
    }
}
