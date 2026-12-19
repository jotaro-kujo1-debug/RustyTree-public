//! I/O completion port (IOCP) core for nanokrnl.
//!
//! Relevance: genuine DLLs (kernel32 GetQueuedCompletionStatus,
//! threadpool, Winsock overlapped I/O) post/remove completion
//! packets through NtCreateIoCompletion / NtSetIoCompletion /
//! NtRemoveIoCompletion(Ex). Mainline ntsync has NO completion
//! port object (semaphore/mutex/event only, uAPI
//! linux/ntsync.h), so -- like the waitable timer -- the
//! nanokrnl table is the sole authority and is labelled as
//! such. The ObjectManager owns identity (handle, type, named
//! namespace, granted access); this module owns only the queue.
//!
//! Wakeup shape (doorbell pattern, GALA-OS-IVSHMEM card): the
//! queue is truth, the knock is not. Post pushes to the queue,
//! notifies the condvar, and writes 1 to a per-port eventfd
//! doorbell. In this container (no /dev/ntsync) that eventfd is
//! the labelled fallback wakeup fd: it exists so a future
//! epoll-based waiter can poll the port alongside ntsync/event
//! fds, and so the wakeup is observable in tests. It is NEVER
//! the queue: draining or losing doorbell counts cannot lose a
//! completion, because remove re-reads queue state. On a host
//! with /dev/ntsync the same slot would pulse a manual-reset
//! ntsync event instead; that variant is NOT implemented and
//! NOT claimed -- no device exists here to prove it against.
//! The doorbell fd is not attached via Object::attach_backend_fd:
//! that slot means "ntsync object fd" to the wait path, and an
//! eventfd there would be issued ntsync ioctls on a device host.
//!
//! Concurrency: NumberOfConcurrentThreads is recorded (query
//! returns it via depth info shape) but NOT enforced as a gate.
//! NT's concurrency throttling wakes at most that many waiters
//! per packet batch; enforcing it here while kernel32's
//! threadpool also throttles would be a second authority.
//! Remove wakes one waiter per post (notify_one), which is the
//! honest subset: no packet is ever delivered twice, none lost.
//!
//! Alertable remove: refused by the dispatcher
//! (STATUS_NOT_IMPLEMENTED), same as timer APC -- no APC queue
//! exists in the membrane yet, silently ignoring alertable
//! would fake APC delivery.

use std::collections::VecDeque;
use std::os::raw::{c_int, c_void};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

extern "C" {
    fn eventfd(initval: u32, flags: c_int) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    fn close(fd: c_int) -> c_int;
}

const EFD_NONBLOCK: c_int = 0o4000;
const EFD_CLOEXEC: c_int = 0o2000000;

/// Hard queue bound. NT queues are effectively unbounded, but a
/// guest posting without removing must not grow host memory
/// without limit; past the bound post fails honestly with
/// STATUS_INSUFFICIENT_RESOURCES instead of faking success.
pub const MAX_QUEUED_COMPLETIONS: usize = 65_536;

/// One completion packet: exactly the NtSetIoCompletion payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Completion {
    pub key_context: u64,
    pub apc_context: u64,
    /// NTSTATUS carried in the packet (IO_STATUS_BLOCK.Status).
    pub status: u64,
    /// IO_STATUS_BLOCK.Information.
    pub information: u64,
}

/// The port state behind one IoCompletion object. Shared by Arc
/// so the dispatcher can clone it out from under the object
/// data lock before blocking in remove (holding obj.data across
/// a blocking wait would wedge post/query behind it).
#[derive(Debug)]
pub struct CompletionPort {
    queue: Mutex<VecDeque<Completion>>,
    nonempty: Condvar,
    /// NumberOfConcurrentThreads from create; 0 = NT default
    /// (number of processors). Recorded, not enforced (above).
    pub concurrency: u32,
    /// eventfd doorbell (fallback wakeup, labelled above).
    /// -1 if eventfd creation failed: queue+condvar still work,
    /// only the pollable knock is absent.
    wake_fd: c_int,
}

impl CompletionPort {
    pub fn new(concurrency: u32) -> Arc<CompletionPort> {
        let wake_fd = unsafe { eventfd(0, EFD_NONBLOCK | EFD_CLOEXEC) };
        Arc::new(CompletionPort {
            queue: Mutex::new(VecDeque::new()),
            nonempty: Condvar::new(),
            concurrency,
            wake_fd,
        })
    }

    /// Borrowed doorbell fd for a future epoll waiter; -1 = none.
    /// Caller must not close it and must not read packets from
    /// it -- it carries a count of knocks, never payload.
    pub fn wake_fd(&self) -> c_int {
        self.wake_fd
    }

    pub fn depth(&self) -> usize {
        self.queue.lock().unwrap().len()
    }

    /// Waitable-object signaled state: queue non-empty. Waiting
    /// on the port handle does not dequeue (NT semantics).
    pub fn is_signaled(&self) -> bool {
        self.depth() > 0
    }

    /// NtSetIoCompletion. Err(()) = queue bound hit.
    pub fn post(&self, packet: Completion) -> Result<(), ()> {
        {
            let mut q = self.queue.lock().unwrap();
            if q.len() >= MAX_QUEUED_COMPLETIONS {
                return Err(());
            }
            q.push_back(packet);
        }
        self.nonempty.notify_one();
        self.ring_doorbell();
        Ok(())
    }

    /// NtRemoveIoCompletion: pop one packet, blocking up to
    /// `timeout` (None = infinite, Some(0) = poll). None return
    /// = timed out with an empty queue (STATUS_TIMEOUT upstream).
    pub fn remove(&self, timeout: Option<Duration>) -> Option<Completion> {
        let deadline = timeout.map(|t| Instant::now() + t);
        let mut q = self.queue.lock().unwrap();
        loop {
            if let Some(p) = q.pop_front() {
                if q.is_empty() {
                    self.drain_doorbell();
                }
                return Some(p);
            }
            match deadline {
                None => {
                    q = self.nonempty.wait(q).unwrap();
                }
                Some(d) => {
                    let now = Instant::now();
                    if now >= d {
                        return None;
                    }
                    let (guard, _) = self
                        .nonempty
                        .wait_timeout(q, d - now)
                        .unwrap();
                    q = guard;
                }
            }
        }
    }

    /// NtRemoveIoCompletionEx: pop up to `max` packets. Blocks
    /// only until at least one is available (or timeout), then
    /// takes whatever else is already queued without blocking
    /// again -- NT returns as soon as >=1 entry is removed.
    /// Empty return = timeout.
    pub fn remove_ex(&self, max: usize, timeout: Option<Duration>) -> Vec<Completion> {
        if max == 0 {
            return Vec::new();
        }
        let first = match self.remove(timeout) {
            Some(p) => p,
            None => return Vec::new(),
        };
        let mut out = vec![first];
        let mut q = self.queue.lock().unwrap();
        while out.len() < max {
            match q.pop_front() {
                Some(p) => out.push(p),
                None => break,
            }
        }
        if q.is_empty() {
            self.drain_doorbell();
        }
        out
    }

    fn ring_doorbell(&self) {
        if self.wake_fd >= 0 {
            let one: u64 = 1;
            // Best-effort knock: EAGAIN (count saturated) is
            // harmless, the queue is truth.
            unsafe {
                write(
                    self.wake_fd,
                    &one as *const u64 as *const c_void,
                    8,
                );
            }
        }
    }

    fn drain_doorbell(&self) {
        if self.wake_fd >= 0 {
            let mut buf: u64 = 0;
            unsafe {
                read(self.wake_fd, &mut buf as *mut u64 as *mut c_void, 8);
            }
        }
    }
}

impl Drop for CompletionPort {
    fn drop(&mut self) {
        if self.wake_fd >= 0 {
            unsafe { close(self.wake_fd) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkt(n: u64) -> Completion {
        Completion {
            key_context: n,
            apc_context: n + 100,
            status: 0,
            information: n + 200,
        }
    }

    #[test]
    fn post_remove_fifo_and_timeout() {
        let port = CompletionPort::new(0);
        assert!(!port.is_signaled());
        // Poll on empty: immediate timeout, no packet invented.
        assert_eq!(port.remove(Some(Duration::ZERO)), None);
        port.post(pkt(1)).unwrap();
        port.post(pkt(2)).unwrap();
        assert!(port.is_signaled());
        assert_eq!(port.depth(), 2);
        assert_eq!(port.remove(Some(Duration::ZERO)), Some(pkt(1)));
        assert_eq!(port.remove(Some(Duration::ZERO)), Some(pkt(2)));
        assert!(!port.is_signaled());
        // Finite wait on empty expires honestly.
        let t = Instant::now();
        assert_eq!(port.remove(Some(Duration::from_millis(30))), None);
        assert!(t.elapsed() >= Duration::from_millis(25));
    }

    #[test]
    fn remove_ex_batch_and_blocking_wake() {
        let port = CompletionPort::new(4);
        assert_eq!(port.concurrency, 4);
        for n in 0..5 {
            port.post(pkt(n)).unwrap();
        }
        // Batch takes min(max, queued), FIFO order preserved.
        let batch = port.remove_ex(3, Some(Duration::ZERO));
        assert_eq!(batch, vec![pkt(0), pkt(1), pkt(2)]);
        let batch = port.remove_ex(10, Some(Duration::ZERO));
        assert_eq!(batch, vec![pkt(3), pkt(4)]);
        assert!(port.remove_ex(4, Some(Duration::ZERO)).is_empty());
        // Blocking remove wakes on a post from another thread.
        let p2 = port.clone();
        let th = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            p2.post(pkt(9)).unwrap();
        });
        assert_eq!(port.remove(None), Some(pkt(9)));
        th.join().unwrap();
    }

    #[test]
    fn doorbell_is_knock_not_queue() {
        let port = CompletionPort::new(0);
        // Container eventfd must exist; if it does not, the
        // fallback is absent and this test must say so, not pass
        // vacuously.
        assert!(port.wake_fd() >= 0, "eventfd doorbell unavailable");
        port.post(pkt(1)).unwrap();
        port.post(pkt(2)).unwrap();
        // Two knocks counted, payload still only in the queue.
        let mut buf: u64 = 0;
        let n = unsafe {
            read(
                port.wake_fd(),
                &mut buf as *mut u64 as *mut c_void,
                8,
            )
        };
        assert_eq!(n, 8);
        assert_eq!(buf, 2);
        // Draining every knock loses no packet.
        assert_eq!(port.remove(Some(Duration::ZERO)), Some(pkt(1)));
        assert_eq!(port.remove(Some(Duration::ZERO)), Some(pkt(2)));
    }
}
