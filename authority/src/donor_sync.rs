//! NT synchronization semantics model (original, std-only).
//!
//! Deterministic, single-threaded dispatcher-object model: mutex,
//! semaphore, and event objects with wait-any / wait-all, abandoned
//! mutexes, and timeouts. No real threads block: an unsatisfiable wait
//! enqueues as a pending waiter, signaling wakes waiters eagerly in
//! FIFO order, and a virtual clock (`advance_time`) expires deadlines,
//! so every interleaving a test can name is reproducible.
//!
//! Rules modeled: mutexes are recursive for their owner, only the owner
//! may release, and owner exit abandons the mutex so the next acquirer
//! gets ownership plus a one-time abandoned indication. Semaphores are
//! signaled while count > 0, a satisfied wait decrements, and release
//! past the maximum fails atomically. Manual-reset events stay signaled
//! and release every waiter; auto-reset events release exactly one and
//! reset as that wait is satisfied. Wait-any consumes only the
//! lowest-index signaled object. Wait-all is atomic: it consumes
//! nothing until every object is signaled, then all at once, so a
//! timed-out wait-all never eats a semaphore unit or auto-reset event.
//! Poll never enqueues; finite deadlines expire consuming nothing.
//! Eager wakes mean a queued waiter beats a later barging arrival,
//! while a wait-all blocked on a second object does not block a later
//! waiter on the first alone (NT per-object queues; starvation is
//! possible). Out of scope: alertable waits/APCs, timers, cross-process
//! handles. Duplicate ids in one wait are rejected as invalid rather
//! than guessed at.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub const STATUS_WAIT_0: u32 = 0x0000_0000;
pub const STATUS_ABANDONED_WAIT_0: u32 = 0x0000_0080;
pub const STATUS_TIMEOUT: u32 = 0x0000_0102;
pub const STATUS_MUTANT_NOT_OWNED: u32 = 0xC000_0046;
pub const STATUS_SEMAPHORE_LIMIT_EXCEEDED: u32 = 0xC000_0047;
pub const STATUS_INVALID_PARAMETER: u32 = 0xC000_000D;
pub const MAXIMUM_WAIT_OBJECTS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ThreadId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncError {
    InvalidParameter, UnknownObject, UnknownThread, WrongKind,
    MutantNotOwned, SemaphoreLimitExceeded,
}

impl SyncError {
    pub fn status(self) -> u32 {
        match self {
            SyncError::MutantNotOwned => STATUS_MUTANT_NOT_OWNED,
            SyncError::SemaphoreLimitExceeded => STATUS_SEMAPHORE_LIMIT_EXCEEDED,
            _ => STATUS_INVALID_PARAMETER,
        }
    }
}

/// How long a wait may pend. `Poll` is NT's zero timeout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Timeout { Poll, Ticks(u64), Infinite }

/// Result of a wait, immediate or delivered later as a completion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitOutcome {
    /// Satisfied. `index` is the satisfied object for wait-any, `None`
    /// for wait-all. `abandoned_index` names an abandoned mutex acquired
    /// by this wait, if any (at most one is reported; see `status_code`).
    Satisfied { index: Option<usize>, abandoned_index: Option<usize> },
    Timeout,
    /// Enqueued; completion will arrive via `take_completions`.
    Pending,
    /// The waiting thread exited while pending.
    Cancelled,
}

impl WaitOutcome {
    /// NTSTATUS-style encoding of a completed wait.
    pub fn status_code(self) -> Option<u32> {
        match self {
            WaitOutcome::Satisfied { index, abandoned_index } => Some(match abandoned_index {
                Some(i) => STATUS_ABANDONED_WAIT_0 + i as u32,
                None => STATUS_WAIT_0 + index.unwrap_or(0) as u32,
            }),
            WaitOutcome::Timeout => Some(STATUS_TIMEOUT),
            WaitOutcome::Pending | WaitOutcome::Cancelled => None,
        }
    }
    pub fn is_abandoned(self) -> bool {
        matches!(self, WaitOutcome::Satisfied { abandoned_index: Some(_), .. })
    }
}

/// A finished pending wait, delivered in completion order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Completion { pub thread: ThreadId, pub outcome: WaitOutcome }

/// Read-only snapshot of one object, for tests and diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectState {
    Mutex { owner: Option<ThreadId>, recursion: u32, abandoned: bool },
    Semaphore { count: i32, maximum: i32 },
    Event { manual_reset: bool, signaled: bool },
}

#[derive(Debug, Clone)]
enum SyncObject {
    Mutex { owner: Option<ThreadId>, recursion: u32, abandoned: bool },
    Semaphore { count: i32, maximum: i32 },
    Event { manual_reset: bool, signaled: bool },
}

#[derive(Debug, Clone)]
struct Waiter { thread: ThreadId, objects: Vec<ObjectId>, wait_all: bool, deadline: Option<u64> }

/// The dispatcher model. One instance = one object namespace.
#[derive(Debug, Default)]
pub struct SyncKernel {
    objects: BTreeMap<ObjectId, SyncObject>,
    threads: BTreeSet<ThreadId>,
    waiters: VecDeque<Waiter>,
    completions: VecDeque<Completion>,
    next_object: u32,
    now: u64,
}

impl SyncKernel {
    pub fn new() -> Self { Self::default() }
    pub fn now(&self) -> u64 { self.now }
    pub fn pending_waiters(&self) -> usize { self.waiters.len() }

    // ---- threads -----------------------------------------------------

    pub fn register_thread(&mut self, thread: ThreadId) {
        self.threads.insert(thread);
    }

    /// Thread termination: its pending waits are cancelled and every
    /// mutex it owns becomes abandoned, then waiters are woken — so the
    /// next acquirer of each such mutex observes the abandonment.
    pub fn thread_exit(&mut self, thread: ThreadId) -> Result<(), SyncError> {
        if !self.threads.remove(&thread) {
            return Err(SyncError::UnknownThread);
        }
        let mut kept = VecDeque::new();
        for waiter in self.waiters.drain(..) {
            if waiter.thread == thread {
                self.completions.push_back(Completion { thread, outcome: WaitOutcome::Cancelled });
            } else {
                kept.push_back(waiter);
            }
        }
        self.waiters = kept;
        for object in self.objects.values_mut() {
            if let SyncObject::Mutex { owner, recursion, abandoned } = object {
                if *owner == Some(thread) {
                    *owner = None;
                    *recursion = 0;
                    *abandoned = true;
                }
            }
        }
        self.wake_waiters();
        Ok(())
    }

    // ---- object creation ---------------------------------------------

    fn insert(&mut self, object: SyncObject) -> ObjectId {
        let id = ObjectId(self.next_object);
        self.next_object += 1;
        self.objects.insert(id, object);
        id
    }

    /// `initial_owner` mirrors `CreateMutex(bInitialOwner)` /
    /// `NtCreateMutant(InitialOwner)`: the creator starts owning it with
    /// recursion 1, so others wait until it releases.
    pub fn create_mutex(&mut self, initial_owner: Option<ThreadId>) -> ObjectId {
        if let Some(owner) = initial_owner {
            self.threads.insert(owner);
        }
        self.insert(SyncObject::Mutex { owner: initial_owner,
            recursion: if initial_owner.is_some() { 1 } else { 0 }, abandoned: false })
    }

    pub fn create_semaphore(&mut self, initial: i32, maximum: i32) -> Result<ObjectId, SyncError> {
        if maximum <= 0 || initial < 0 || initial > maximum {
            return Err(SyncError::InvalidParameter);
        }
        Ok(self.insert(SyncObject::Semaphore {
            count: initial,
            maximum,
        }))
    }

    pub fn create_event(&mut self, manual_reset: bool, initially_signaled: bool) -> ObjectId {
        self.insert(SyncObject::Event {
            manual_reset,
            signaled: initially_signaled,
        })
    }

    pub fn state(&self, id: ObjectId) -> Result<ObjectState, SyncError> {
        match self.objects.get(&id).ok_or(SyncError::UnknownObject)? {
            SyncObject::Mutex {
                owner,
                recursion,
                abandoned,
            } => Ok(ObjectState::Mutex {
                owner: *owner,
                recursion: *recursion,
                abandoned: *abandoned,
            }),
            SyncObject::Semaphore { count, maximum } => Ok(ObjectState::Semaphore {
                count: *count,
                maximum: *maximum,
            }),
            SyncObject::Event {
                manual_reset,
                signaled,
            } => Ok(ObjectState::Event {
                manual_reset: *manual_reset,
                signaled: *signaled,
            }),
        }
    }

    /// Signaled-state query without consuming (mutex: free or owned by
    /// `thread`; semaphore: count > 0; event: signaled).
    pub fn is_signaled(&self, thread: ThreadId, id: ObjectId) -> Result<bool, SyncError> {
        if !self.objects.contains_key(&id) {
            return Err(SyncError::UnknownObject);
        }
        Ok(self.satisfiable(thread, id))
    }

    // ---- signaling operations ----------------------------------------

    /// Release one recursion level. Non-owner release is an error and
    /// changes nothing. Reaching zero frees the mutex and wakes a waiter.
    pub fn release_mutex(&mut self, thread: ThreadId, id: ObjectId) -> Result<u32, SyncError> {
        let previous = match self.objects.get_mut(&id).ok_or(SyncError::UnknownObject)? {
            SyncObject::Mutex {
                owner,
                recursion,
                abandoned,
            } => {
                if *owner != Some(thread) {
                    return Err(SyncError::MutantNotOwned);
                }
                let previous = *recursion;
                *recursion -= 1;
                if *recursion == 0 {
                    *owner = None;
                    *abandoned = false;
                }
                previous
            }
            _ => return Err(SyncError::WrongKind),
        };
        self.wake_waiters();
        Ok(previous)
    }

    /// Add `release` units; returns the previous count. Overflow past
    /// the maximum fails atomically.
    pub fn release_semaphore(&mut self, id: ObjectId, release: i32) -> Result<i32, SyncError> {
        if release <= 0 {
            return Err(SyncError::InvalidParameter);
        }
        let previous = match self.objects.get_mut(&id).ok_or(SyncError::UnknownObject)? {
            SyncObject::Semaphore { count, maximum } => {
                if release > *maximum - *count {
                    return Err(SyncError::SemaphoreLimitExceeded);
                }
                let previous = *count;
                *count += release;
                previous
            }
            _ => return Err(SyncError::WrongKind),
        };
        self.wake_waiters();
        Ok(previous)
    }

    /// Set an event signaled; returns whether it was already signaled.
    /// Waiters are woken eagerly: manual-reset releases all of them,
    /// auto-reset exactly the first satisfiable one.
    pub fn set_event(&mut self, id: ObjectId) -> Result<bool, SyncError> {
        let previous = match self.objects.get_mut(&id).ok_or(SyncError::UnknownObject)? {
            SyncObject::Event { signaled, .. } => {
                let previous = *signaled;
                *signaled = true;
                previous
            }
            _ => return Err(SyncError::WrongKind),
        };
        self.wake_waiters();
        Ok(previous)
    }

    pub fn reset_event(&mut self, id: ObjectId) -> Result<bool, SyncError> {
        match self.objects.get_mut(&id).ok_or(SyncError::UnknownObject)? {
            SyncObject::Event { signaled, .. } => {
                let previous = *signaled;
                *signaled = false;
                Ok(previous)
            }
            _ => Err(SyncError::WrongKind),
        }
    }

    /// Pulse: wake current waiters as if set, then reset. Manual-reset
    /// wakes every current waiter; auto-reset wakes one. Waiters that
    /// arrive after the pulse see a reset event. (Deprecated in Win32,
    /// still part of NT event semantics, so modeled faithfully.)
    pub fn pulse_event(&mut self, id: ObjectId) -> Result<bool, SyncError> {
        let previous = match self.objects.get_mut(&id).ok_or(SyncError::UnknownObject)? {
            SyncObject::Event { signaled, .. } => {
                let previous = *signaled;
                *signaled = true;
                previous
            }
            _ => return Err(SyncError::WrongKind),
        };
        self.wake_waiters();
        if let Some(SyncObject::Event { signaled, .. }) = self.objects.get_mut(&id) {
            *signaled = false;
        }
        Ok(previous)
    }

    // ---- waiting ------------------------------------------------------

    fn satisfiable(&self, thread: ThreadId, id: ObjectId) -> bool {
        match self.objects.get(&id) {
            Some(SyncObject::Mutex { owner, .. }) => {
                owner.is_none() || *owner == Some(thread)
            }
            Some(SyncObject::Semaphore { count, .. }) => *count > 0,
            Some(SyncObject::Event { signaled, .. }) => *signaled,
            None => false,
        }
    }

    /// Consume one object known to be satisfiable. Returns true if an
    /// abandoned mutex was acquired.
    fn consume(&mut self, thread: ThreadId, id: ObjectId) -> bool {
        match self.objects.get_mut(&id) {
            Some(SyncObject::Mutex {
                owner,
                recursion,
                abandoned,
            }) => {
                if *owner == Some(thread) {
                    *recursion += 1;
                    false
                } else {
                    *owner = Some(thread);
                    *recursion = 1;
                    let was_abandoned = *abandoned;
                    *abandoned = false;
                    was_abandoned
                }
            }
            Some(SyncObject::Semaphore { count, .. }) => {
                *count -= 1;
                false
            }
            Some(SyncObject::Event {
                manual_reset,
                signaled,
            }) => {
                if !*manual_reset {
                    *signaled = false;
                }
                false
            }
            None => false,
        }
    }

    /// If the wait can be satisfied now, consume atomically and return
    /// the outcome; otherwise consume nothing and return `None`.
    fn try_satisfy(&mut self, thread: ThreadId, objects: &[ObjectId], wait_all: bool) -> Option<WaitOutcome> {
        if wait_all {
            if !objects.iter().all(|&id| self.satisfiable(thread, id)) {
                return None;
            }
            let mut abandoned_index = None;
            for (i, &id) in objects.iter().enumerate() {
                if self.consume(thread, id) && abandoned_index.is_none() {
                    abandoned_index = Some(i);
                }
            }
            Some(WaitOutcome::Satisfied {
                index: None,
                abandoned_index,
            })
        } else {
            let index = objects
                .iter()
                .position(|&id| self.satisfiable(thread, id))?;
            let abandoned = self.consume(thread, objects[index]);
            Some(WaitOutcome::Satisfied {
                index: Some(index),
                abandoned_index: if abandoned { Some(index) } else { None },
            })
        }
    }

    /// Wait on one or more objects. Immediate satisfaction and poll
    /// timeouts return directly; otherwise the waiter is enqueued and
    /// `Pending` is returned, with the real outcome delivered later
    /// through `take_completions`.
    pub fn wait(&mut self, thread: ThreadId, objects: &[ObjectId], wait_all: bool, timeout: Timeout) -> Result<WaitOutcome, SyncError> {
        if objects.is_empty() || objects.len() > MAXIMUM_WAIT_OBJECTS {
            return Err(SyncError::InvalidParameter);
        }
        let mut seen = BTreeSet::new();
        for &id in objects {
            if !self.objects.contains_key(&id) {
                return Err(SyncError::UnknownObject);
            }
            if !seen.insert(id) {
                return Err(SyncError::InvalidParameter);
            }
        }
        self.threads.insert(thread);
        if let Some(outcome) = self.try_satisfy(thread, objects, wait_all) {
            return Ok(outcome);
        }
        let deadline = match timeout {
            Timeout::Poll => return Ok(WaitOutcome::Timeout),
            Timeout::Ticks(0) => return Ok(WaitOutcome::Timeout),
            Timeout::Ticks(t) => Some(self.now.saturating_add(t)),
            Timeout::Infinite => None,
        };
        self.waiters.push_back(Waiter {
            thread,
            objects: objects.to_vec(),
            wait_all,
            deadline,
        });
        Ok(WaitOutcome::Pending)
    }

    /// Convenience single-object wait (wait-any of one).
    pub fn wait_one(&mut self, thread: ThreadId, id: ObjectId, timeout: Timeout) -> Result<WaitOutcome, SyncError> {
        self.wait(thread, &[id], false, timeout)
    }

    /// Wake every waiter that can now be satisfied, FIFO, restarting
    /// the scan after each satisfaction because consumption changed the
    /// state the next waiter is judged against. Unsatisfiable waiters
    /// are skipped, not head-of-line blocking (see module docs).
    fn wake_waiters(&mut self) {
        loop {
            let mut satisfied_at = None;
            for (pos, waiter) in self.waiters.iter().enumerate() {
                let ready = if waiter.wait_all {
                    waiter
                        .objects
                        .iter()
                        .all(|&id| self.satisfiable(waiter.thread, id))
                } else {
                    waiter
                        .objects
                        .iter()
                        .any(|&id| self.satisfiable(waiter.thread, id))
                };
                if ready {
                    satisfied_at = Some(pos);
                    break;
                }
            }
            let Some(pos) = satisfied_at else { break };
            let waiter = self.waiters.remove(pos).expect("waiter position");
            let outcome = self
                .try_satisfy(waiter.thread, &waiter.objects, waiter.wait_all)
                .expect("waiter checked satisfiable");
            self.completions.push_back(Completion {
                thread: waiter.thread,
                outcome,
            });
        }
    }

    /// Advance the virtual clock, expiring deadlines at or before the
    /// new time. Expiry consumes nothing. Returns the completions
    /// produced by this advance (also queued for `take_completions`
    /// callers that prefer draining; here they are returned directly
    /// and *not* double-queued).
    pub fn advance_time(&mut self, ticks: u64) -> Vec<Completion> {
        self.now = self.now.saturating_add(ticks);
        let mut expired = Vec::new();
        let mut kept = VecDeque::new();
        for waiter in self.waiters.drain(..) {
            if waiter.deadline.map_or(false, |d| d <= self.now) {
                expired.push(Completion {
                    thread: waiter.thread,
                    outcome: WaitOutcome::Timeout,
                });
            } else {
                kept.push_back(waiter);
            }
        }
        self.waiters = kept;
        expired
    }

    /// Drain queued completions (wakes and cancellations) in order.
    pub fn take_completions(&mut self) -> Vec<Completion> {
        self.completions.drain(..).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CYCLES: u32 = 5;
    const T1: ThreadId = ThreadId(1);
    const T2: ThreadId = ThreadId(2);
    const T3: ThreadId = ThreadId(3);

    fn satisfied(outcome: WaitOutcome) -> (Option<usize>, Option<usize>) {
        match outcome {
            WaitOutcome::Satisfied {
                index,
                abandoned_index,
            } => (index, abandoned_index),
            other => panic!("expected Satisfied, got {other:?}"),
        }
    }

    #[test]
    fn mutex_recursive_owner_only_release() {
        for _ in 0..CYCLES {
            let mut k = SyncKernel::new();
            let m = k.create_mutex(None);
            assert_eq!(satisfied(k.wait_one(T1, m, Timeout::Poll).unwrap()), (Some(0), None));
            // Recursive acquisition by the owner never blocks.
            assert_eq!(satisfied(k.wait_one(T1, m, Timeout::Poll).unwrap()), (Some(0), None));
            assert_eq!(k.state(m).unwrap(), ObjectState::Mutex { owner: Some(T1), recursion: 2, abandoned: false });
            // Others time out on poll; non-owner release is an error.
            assert_eq!(k.wait_one(T2, m, Timeout::Poll).unwrap(), WaitOutcome::Timeout);
            assert_eq!(k.release_mutex(T2, m), Err(SyncError::MutantNotOwned));
            assert_eq!(k.release_mutex(T1, m).unwrap(), 2);
            assert_eq!(k.wait_one(T2, m, Timeout::Poll).unwrap(), WaitOutcome::Timeout);
            assert_eq!(k.release_mutex(T1, m).unwrap(), 1);
            assert_eq!(satisfied(k.wait_one(T2, m, Timeout::Poll).unwrap()), (Some(0), None));
            assert_eq!(k.release_mutex(T1, m), Err(SyncError::MutantNotOwned));
        }
    }

    #[test]
    fn mutex_initial_owner_blocks_others() {
        for _ in 0..CYCLES {
            let mut k = SyncKernel::new();
            let m = k.create_mutex(Some(T1));
            assert_eq!(k.wait_one(T2, m, Timeout::Poll).unwrap(), WaitOutcome::Timeout);
            assert_eq!(k.release_mutex(T1, m).unwrap(), 1);
            assert_eq!(satisfied(k.wait_one(T2, m, Timeout::Poll).unwrap()), (Some(0), None));
        }
    }

    #[test]
    fn abandoned_mutex_reported_once_to_next_acquirer() {
        for _ in 0..CYCLES {
            let mut k = SyncKernel::new();
            let m = k.create_mutex(None);
            k.wait_one(T1, m, Timeout::Poll).unwrap();
            k.wait_one(T1, m, Timeout::Poll).unwrap(); // recursion 2
            k.thread_exit(T1).unwrap();
            assert_eq!(k.state(m).unwrap(), ObjectState::Mutex { owner: None, recursion: 0, abandoned: true });
            let outcome = k.wait_one(T2, m, Timeout::Poll).unwrap();
            assert_eq!(satisfied(outcome), (Some(0), Some(0)));
            assert!(outcome.is_abandoned());
            assert_eq!(outcome.status_code(), Some(STATUS_ABANDONED_WAIT_0));
            // Recursion reset to 1 for the new owner; flag cleared.
            assert_eq!(k.state(m).unwrap(), ObjectState::Mutex { owner: Some(T2), recursion: 1, abandoned: false });
            k.release_mutex(T2, m).unwrap();
            // Next acquisition is clean, no stale abandonment.
            let outcome = k.wait_one(T3, m, Timeout::Poll).unwrap();
            assert_eq!(satisfied(outcome), (Some(0), None));
        }
    }

    #[test]
    fn abandoned_mutex_wakes_queued_waiter() {
        for _ in 0..CYCLES {
            let mut k = SyncKernel::new();
            let m = k.create_mutex(None);
            k.wait_one(T1, m, Timeout::Poll).unwrap();
            assert_eq!(k.wait_one(T2, m, Timeout::Infinite).unwrap(), WaitOutcome::Pending);
            k.thread_exit(T1).unwrap();
            let done = k.take_completions();
            assert_eq!(done.len(), 1);
            assert_eq!(done[0].thread, T2);
            assert_eq!(satisfied(done[0].outcome), (Some(0), Some(0)));
            assert_eq!(k.pending_waiters(), 0);
        }
    }

    #[test]
    fn semaphore_counts_and_overflow_is_atomic() {
        for _ in 0..CYCLES {
            let mut k = SyncKernel::new();
            assert_eq!(k.create_semaphore(3, 2), Err(SyncError::InvalidParameter));
            assert_eq!(k.create_semaphore(0, 0), Err(SyncError::InvalidParameter));
            let s = k.create_semaphore(2, 3).unwrap();
            assert!(k.is_signaled(T1, s).unwrap());
            k.wait_one(T1, s, Timeout::Poll).unwrap();
            k.wait_one(T2, s, Timeout::Poll).unwrap();
            assert_eq!(k.wait_one(T3, s, Timeout::Poll).unwrap(), WaitOutcome::Timeout);
            assert_eq!(k.release_semaphore(s, 2).unwrap(), 0);
            // 2 + 2 would exceed max 3: fails, count unchanged.
            assert_eq!(k.release_semaphore(s, 2), Err(SyncError::SemaphoreLimitExceeded) );
            assert_eq!(k.state(s).unwrap(), ObjectState::Semaphore { count: 2, maximum: 3 });
            assert_eq!(k.release_semaphore(s, 0), Err(SyncError::InvalidParameter));
            assert_eq!(k.release_semaphore(s, 1).unwrap(), 2);
        }
    }

    #[test]
    fn semaphore_release_wakes_fifo_up_to_count() {
        for _ in 0..CYCLES {
            let mut k = SyncKernel::new();
            let s = k.create_semaphore(0, 4).unwrap();
            for t in [T1, T2, T3] {
                assert_eq!(k.wait_one(t, s, Timeout::Infinite).unwrap(), WaitOutcome::Pending);
            }
            k.release_semaphore(s, 2).unwrap();
            let done = k.take_completions();
            assert_eq!(done.iter().map(|c| c.thread).collect::<Vec<_>>(), vec![T1, T2]);
            assert_eq!(k.pending_waiters(), 1);
            assert_eq!(k.state(s).unwrap(), ObjectState::Semaphore { count: 0, maximum: 4 });
            k.release_semaphore(s, 1).unwrap();
            assert_eq!(k.take_completions()[0].thread, T3);
        }
    }

    #[test]
    fn manual_reset_event_releases_all_and_stays_set() {
        for _ in 0..CYCLES {
            let mut k = SyncKernel::new();
            let e = k.create_event(true, false);
            for t in [T1, T2] {
                assert_eq!(k.wait_one(t, e, Timeout::Infinite).unwrap(), WaitOutcome::Pending);
            }
            assert_eq!(k.set_event(e).unwrap(), false);
            assert_eq!(k.take_completions().len(), 2);
            // Still signaled: late arrivals pass without consuming.
            assert_eq!(satisfied(k.wait_one(T3, e, Timeout::Poll).unwrap()), (Some(0), None));
            assert_eq!(k.set_event(e).unwrap(), true);
            assert_eq!(k.reset_event(e).unwrap(), true);
            assert_eq!(k.wait_one(T3, e, Timeout::Poll).unwrap(), WaitOutcome::Timeout);
            assert_eq!(k.reset_event(e).unwrap(), false);
        }
    }

    #[test]
    fn auto_reset_event_releases_exactly_one() {
        for _ in 0..CYCLES {
            let mut k = SyncKernel::new();
            let e = k.create_event(false, false);
            for t in [T1, T2, T3] {
                assert_eq!(k.wait_one(t, e, Timeout::Infinite).unwrap(), WaitOutcome::Pending);
            }
            k.set_event(e).unwrap();
            let done = k.take_completions();
            assert_eq!(done.len(), 1);
            assert_eq!(done[0].thread, T1);
            assert_eq!(k.state(e).unwrap(), ObjectState::Event { manual_reset: false, signaled: false });
            k.set_event(e).unwrap();
            assert_eq!(k.take_completions()[0].thread, T2);
            assert_eq!(k.pending_waiters(), 1);
        }
    }

    #[test]
    fn wait_any_consumes_only_lowest_signaled() {
        for _ in 0..CYCLES {
            let mut k = SyncKernel::new();
            let sem = k.create_semaphore(1, 1).unwrap();
            let ev = k.create_event(false, true);
            let m = k.create_mutex(None);
            // All three signaled: only index 0 (semaphore) is consumed.
            let outcome = k.wait(T1, &[sem, ev, m], false, Timeout::Poll).unwrap();
            assert_eq!(satisfied(outcome), (Some(0), None));
            assert_eq!(outcome.status_code(), Some(STATUS_WAIT_0));
            assert_eq!(k.state(sem).unwrap(), ObjectState::Semaphore { count: 0, maximum: 1 });
            assert_eq!(k.state(ev).unwrap(), ObjectState::Event { manual_reset: false, signaled: true });
            assert_eq!(k.state(m).unwrap(), ObjectState::Mutex { owner: None, recursion: 0, abandoned: false });
            // Next wait-any takes the event at index 1, status encodes it.
            let outcome = k.wait(T1, &[sem, ev], false, Timeout::Poll).unwrap();
            assert_eq!(satisfied(outcome), (Some(1), None));
            assert_eq!(outcome.status_code(), Some(STATUS_WAIT_0 + 1));
        }
    }

    #[test]
    fn wait_any_pending_wakes_on_first_signal() {
        for _ in 0..CYCLES {
            let mut k = SyncKernel::new();
            let a = k.create_event(false, false);
            let b = k.create_event(false, false);
            assert_eq!(k.wait(T1, &[a, b], false, Timeout::Infinite).unwrap(), WaitOutcome::Pending);
            k.set_event(b).unwrap();
            let done = k.take_completions();
            assert_eq!(satisfied(done[0].outcome), (Some(1), None));
            // The other event was not touched.
            assert_eq!(k.state(a).unwrap(), ObjectState::Event { manual_reset: false, signaled: false });
        }
    }

    #[test]
    fn wait_all_is_atomic_no_partial_consumption() {
        for _ in 0..CYCLES {
            let mut k = SyncKernel::new();
            let sem = k.create_semaphore(1, 1).unwrap();
            let ev = k.create_event(false, false);
            // Semaphore signaled, event not: wait-all pends and must
            // NOT eat the semaphore unit while waiting.
            assert_eq!(k.wait(T1, &[sem, ev], true, Timeout::Ticks(10)).unwrap(), WaitOutcome::Pending);
            assert_eq!(k.state(sem).unwrap(), ObjectState::Semaphore { count: 1, maximum: 1 });
            // Timeout also consumes nothing.
            let expired = k.advance_time(10);
            assert_eq!(expired.len(), 1);
            assert_eq!(expired[0].outcome, WaitOutcome::Timeout);
            assert_eq!(expired[0].outcome.status_code(), Some(STATUS_TIMEOUT));
            assert_eq!(k.state(sem).unwrap(), ObjectState::Semaphore { count: 1, maximum: 1 });
            // Now satisfy both: both consumed in one step.
            k.set_event(ev).unwrap();
            let outcome = k.wait(T1, &[sem, ev], true, Timeout::Poll).unwrap();
            assert_eq!(satisfied(outcome), (None, None));
            assert_eq!(k.state(sem).unwrap(), ObjectState::Semaphore { count: 0, maximum: 1 });
            assert_eq!(k.state(ev).unwrap(), ObjectState::Event { manual_reset: false, signaled: false });
        }
    }

    #[test]
    fn wait_all_pending_completes_when_last_object_signals() {
        for _ in 0..CYCLES {
            let mut k = SyncKernel::new();
            let m = k.create_mutex(Some(T2));
            let ev = k.create_event(true, false);
            assert_eq!(k.wait(T1, &[m, ev], true, Timeout::Infinite).unwrap(), WaitOutcome::Pending);
            k.set_event(ev).unwrap();
            assert_eq!(k.take_completions().len(), 0); // mutex still held
            k.release_mutex(T2, m).unwrap();
            let done = k.take_completions();
            assert_eq!(done.len(), 1);
            assert_eq!(satisfied(done[0].outcome), (None, None));
            assert_eq!(k.state(m).unwrap(), ObjectState::Mutex { owner: Some(T1), recursion: 1, abandoned: false });
        }
    }

    #[test]
    fn wait_all_with_abandoned_mutex_reports_index() {
        for _ in 0..CYCLES {
            let mut k = SyncKernel::new();
            let ev = k.create_event(true, true);
            let m = k.create_mutex(None);
            k.wait_one(T2, m, Timeout::Poll).unwrap();
            k.thread_exit(T2).unwrap();
            let outcome = k.wait(T1, &[ev, m], true, Timeout::Poll).unwrap();
            assert_eq!(satisfied(outcome), (None, Some(1)));
            assert_eq!(outcome.status_code(), Some(STATUS_ABANDONED_WAIT_0 + 1));
        }
    }

    #[test]
    fn timeout_poll_finite_and_infinite() {
        for _ in 0..CYCLES {
            let mut k = SyncKernel::new();
            let e = k.create_event(false, false);
            assert_eq!(k.wait_one(T1, e, Timeout::Poll).unwrap(), WaitOutcome::Timeout);
            assert_eq!(k.wait_one(T1, e, Timeout::Ticks(0)).unwrap(), WaitOutcome::Timeout);
            assert_eq!(k.pending_waiters(), 0);
            assert_eq!(k.wait_one(T1, e, Timeout::Ticks(5)).unwrap(), WaitOutcome::Pending);
            assert_eq!(k.wait_one(T2, e, Timeout::Infinite).unwrap(), WaitOutcome::Pending);
            assert!(k.advance_time(4).is_empty()); // deadline is at t=5
            assert_eq!(k.now(), 4);
            let expired = k.advance_time(1);
            assert_eq!(expired.len(), 1);
            assert_eq!(expired[0].thread, T1);
            // Infinite waiter survives any clock advance, then completes.
            assert!(k.advance_time(1_000_000).is_empty());
            k.set_event(e).unwrap();
            assert_eq!(k.take_completions()[0].thread, T2);
        }
    }

    #[test]
    fn signal_before_deadline_wins() {
        for _ in 0..CYCLES {
            let mut k = SyncKernel::new();
            let e = k.create_event(false, false);
            assert_eq!(k.wait_one(T1, e, Timeout::Ticks(5)).unwrap(), WaitOutcome::Pending);
            k.advance_time(4);
            k.set_event(e).unwrap();
            assert_eq!(k.take_completions().len(), 1);
            assert!(k.advance_time(100).is_empty()); // no phantom timeout
        }
    }

    #[test]
    fn pulse_wakes_current_waiters_then_resets() {
        for _ in 0..CYCLES {
            let mut k = SyncKernel::new();
            let manual = k.create_event(true, false);
            for t in [T1, T2] {
                assert_eq!(k.wait_one(t, manual, Timeout::Infinite).unwrap(), WaitOutcome::Pending);
            }
            k.pulse_event(manual).unwrap();
            assert_eq!(k.take_completions().len(), 2);
            assert_eq!(k.wait_one(T3, manual, Timeout::Poll).unwrap(), WaitOutcome::Timeout);

            let auto = k.create_event(false, false);
            for t in [T1, T2] {
                assert_eq!(k.wait_one(t, auto, Timeout::Infinite).unwrap(), WaitOutcome::Pending);
            }
            k.pulse_event(auto).unwrap();
            let done = k.take_completions();
            assert_eq!(done.len(), 1);
            assert_eq!(done[0].thread, T1);
            assert_eq!(k.pending_waiters(), 1);
        }
    }

    #[test]
    fn thread_exit_cancels_its_waits_only() {
        for _ in 0..CYCLES {
            let mut k = SyncKernel::new();
            let e = k.create_event(true, false);
            assert_eq!(k.wait_one(T1, e, Timeout::Infinite).unwrap(), WaitOutcome::Pending);
            assert_eq!(k.wait_one(T2, e, Timeout::Infinite).unwrap(), WaitOutcome::Pending);
            k.thread_exit(T1).unwrap();
            let done = k.take_completions();
            assert_eq!(done.len(), 1);
            assert_eq!(done[0].outcome, WaitOutcome::Cancelled);
            assert_eq!(k.pending_waiters(), 1);
            k.set_event(e).unwrap();
            assert_eq!(k.take_completions()[0].thread, T2);
            assert_eq!(k.thread_exit(T1), Err(SyncError::UnknownThread));
        }
    }

    #[test]
    fn queued_waiter_beats_later_barger() {
        for _ in 0..CYCLES {
            let mut k = SyncKernel::new();
            let m = k.create_mutex(None);
            k.wait_one(T1, m, Timeout::Poll).unwrap();
            assert_eq!(k.wait_one(T2, m, Timeout::Infinite).unwrap(), WaitOutcome::Pending);
            k.release_mutex(T1, m).unwrap();
            // Eager wake already handed ownership to T2; T3 cannot barge.
            assert_eq!(k.wait_one(T3, m, Timeout::Poll).unwrap(), WaitOutcome::Timeout);
            assert_eq!(k.take_completions()[0].thread, T2);
        }
    }

    #[test]
    fn invalid_waits_are_rejected() {
        for _ in 0..CYCLES {
            let mut k = SyncKernel::new();
            let e = k.create_event(true, true);
            assert_eq!(k.wait(T1, &[], false, Timeout::Poll), Err(SyncError::InvalidParameter));
            assert_eq!(k.wait(T1, &[e, e], true, Timeout::Poll), Err(SyncError::InvalidParameter));
            assert_eq!(k.wait_one(T1, ObjectId(999), Timeout::Poll), Err(SyncError::UnknownObject) );
            let many: Vec<ObjectId> = (0..=MAXIMUM_WAIT_OBJECTS)
                .map(|_| k.create_event(true, true))
                .collect();
            assert_eq!(k.wait(T1, &many, false, Timeout::Poll), Err(SyncError::InvalidParameter));
            assert_eq!(k.release_mutex(T1, e), Err(SyncError::WrongKind));
            assert_eq!(k.set_event(ObjectId(999)), Err(SyncError::UnknownObject));
            assert_eq!(SyncError::MutantNotOwned.status(), STATUS_MUTANT_NOT_OWNED);
            assert_eq!(SyncError::SemaphoreLimitExceeded.status(), STATUS_SEMAPHORE_LIMIT_EXCEEDED );
        }
    }
}
