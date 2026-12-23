#![no_std]

use core::sync::atomic::{AtomicU64, Ordering};
use nk_kcore::{
    handle_to_index, index_to_handle, FixedSlot, KEvent, KMutant, KSemaphore, KThread,
};
use nk_ntabi::{Handle, NtStatus};

pub const MAX_HANDLES: usize = 1024;
pub const MAX_THREADS: usize = 256;
pub const MAX_VM_REGIONS: usize = 512;

/// Windows 10 x86_64 Syscall Service Numbers (SSNs — 20H1/22H2 canonical numbers).
pub mod ssn {
    pub const NT_ACCEPT_CONNECT_PORT: u32 = 0x0002;
    pub const NT_WAIT_FOR_SINGLE_OBJECT: u32 = 0x0004;
    pub const NT_SET_EVENT: u32 = 0x000E;
    pub const NT_CLOSE: u32 = 0x000F;
    pub const NT_ALLOCATE_VIRTUAL_MEMORY: u32 = 0x0018;
    pub const NT_FREE_VIRTUAL_MEMORY: u32 = 0x001E;
    pub const NT_QUERY_INFORMATION_PROCESS: u32 = 0x0019;
    pub const NT_QUERY_SYSTEM_INFORMATION: u32 = 0x0036;
    pub const NT_CREATE_EVENT: u32 = 0x0048;
    pub const NT_CREATE_MUTANT: u32 = 0x00B3;
    pub const NT_RELEASE_MUTANT: u32 = 0x0020;
    pub const NT_CREATE_SEMAPHORE: u32 = 0x00C3;
    pub const NT_RELEASE_SEMAPHORE: u32 = 0x000A;
    pub const NT_TERMINATE_THREAD: u32 = 0x0053;
    pub const NT_TERMINATE_PROCESS: u32 = 0x002C;
    pub const NT_YIELD_EXECUTION: u32 = 0x0046;
}

/// CPU register state captured on a Windows x86_64 `SYSCALL` trap.
/// Windows x64 syscall ABI:
/// - `rax`: System Service Number (SSN)
/// - `r10`: 1st argument (moved from `rcx` by `ntdll.dll` stub)
/// - `rdx`: 2nd argument
/// - `r8`:  3rd argument
/// - `r9`:  4th argument
/// - `stack_args[0..]`: 5th+ arguments at `[rsp + 0x28 + i*8]`
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct SyscallTrapFrame {
    pub rax: u64,
    pub rcx: u64,
    pub rdx: u64,
    pub r8: u64,
    pub r9: u64,
    pub r10: u64,
    pub rsp: u64,
    pub rip: u64,
    pub stack_args: [u64; 8],
}

impl SyscallTrapFrame {
    #[inline]
    pub const fn service_number(&self) -> u32 {
        (self.rax & 0xFFFF) as u32
    }

    #[inline]
    pub const fn arg1(&self) -> u64 {
        self.r10
    }

    #[inline]
    pub const fn arg2(&self) -> u64 {
        self.rdx
    }

    #[inline]
    pub const fn arg3(&self) -> u64 {
        self.r8
    }

    #[inline]
    pub const fn arg4(&self) -> u64 {
        self.r9
    }

    #[inline]
    pub const fn stack_arg(&self, index_from_fifth: usize) -> u64 {
        if index_from_fifth < self.stack_args.len() {
            self.stack_args[index_from_fifth]
        } else {
            0
        }
    }
}

/// Action requested from the Linux userspace host supervisor after an SSDT call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostAction {
    /// Syscall completed synchronously; write `status` into `RAX` and resume thread.
    ReturnToUser(NtStatus),
    /// Host must `mmap` a region at `base_va` of `size` bytes with `protect` flags.
    MapMemory {
        base_va: u64,
        size: u64,
        protect: u32,
    },
    /// Host must `munmap` a region at `base_va` of `size` bytes.
    UnmapMemory { base_va: u64, size: u64 },
    /// Thread is waiting on `handle`; host should yield/poll until signaled or `timeout_100ns`.
    BlockOnHandle {
        handle: Handle,
        timeout_100ns: Option<i64>,
    },
    /// Host should call `sched_yield()`.
    YieldProcessor,
    /// Terminate current thread with `status`.
    ExitThread(NtStatus),
    /// Terminate entire process with `status`.
    ExitProcess(NtStatus),
}

/// Kernel objects stored in the Executive Object Table (`Ob*`).
pub enum ExecutiveObject {
    Event(KEvent),
    Mutant(KMutant),
    Semaphore(KSemaphore),
}

/// Tracked virtual memory allocation (`Mm*` / VAD entry).
#[derive(Debug, Clone, Copy)]
pub struct VmRegion {
    pub base_va: u64,
    pub size: u64,
    pub protect: u32,
}

/// Core NT Executive state (`Ob`, `Mm`, `Ps`, `Ex`, and `KiSystemService` SSDT).
pub struct Executive {
    handles: [FixedSlot<ExecutiveObject>; MAX_HANDLES],
    threads: [FixedSlot<KThread>; MAX_THREADS],
    vm_regions: [FixedSlot<VmRegion>; MAX_VM_REGIONS],
    next_tid: AtomicU64,
    next_user_va: AtomicU64,
}

impl Executive {
    pub const fn new() -> Self {
        const EMPTY_HANDLE: FixedSlot<ExecutiveObject> = FixedSlot::empty();
        const EMPTY_THREAD: FixedSlot<KThread> = FixedSlot::empty();
        const EMPTY_VM: FixedSlot<VmRegion> = FixedSlot::empty();
        Self {
            handles: [EMPTY_HANDLE; MAX_HANDLES],
            threads: [EMPTY_THREAD; MAX_THREADS],
            vm_regions: [EMPTY_VM; MAX_VM_REGIONS],
            next_tid: AtomicU64::new(4),
            next_user_va: AtomicU64::new(0x0000_0001_0000_0000),
        }
    }

    pub fn insert_object(&self, obj: ExecutiveObject) -> Result<Handle, NtStatus> {
        let mut pending = obj;
        for (idx, slot) in self.handles.iter().enumerate() {
            match slot.try_insert(pending) {
                Ok(()) => return Ok(index_to_handle(idx)),
                Err(returned) => pending = returned,
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    pub fn lookup_object(&self, handle: Handle) -> Result<&ExecutiveObject, NtStatus> {
        let idx = handle_to_index(handle).ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
        self.handles
            .get(idx)
            .and_then(|s| s.get())
            .ok_or(NtStatus::STATUS_INVALID_HANDLE)
    }

    pub fn register_thread(&self, pid: u64, teb_va: u64, entry_point: u64) -> Result<u64, NtStatus> {
        let tid = self.next_tid.fetch_add(4, Ordering::AcqRel);
        let mut thread = KThread::new(tid, pid, teb_va, entry_point);
        for slot in &self.threads {
            match slot.try_insert(thread) {
                Ok(()) => return Ok(tid),
                Err(returned) => thread = returned,
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    /// Main SSDT dispatcher (`KiSystemService`).
    pub fn dispatch_syscall(&self, caller_tid: u64, frame: &SyscallTrapFrame) -> HostAction {
        match frame.service_number() {
            ssn::NT_CLOSE => {
                let handle = Handle(frame.arg1());
                HostAction::ReturnToUser(self.zw_close(handle))
            }
            ssn::NT_CREATE_EVENT => {
                // arg3 = EventType (0 = Notification, 1 = Synchronization), arg4 = InitialState
                let manual_reset = frame.arg3() == 0;
                let initial_state = frame.arg4() != 0;
                match self.zw_create_event(manual_reset, initial_state) {
                    Ok(_h) => HostAction::ReturnToUser(NtStatus::STATUS_SUCCESS),
                    Err(st) => HostAction::ReturnToUser(st),
                }
            }
            ssn::NT_SET_EVENT => {
                let handle = Handle(frame.arg1());
                match self.zw_set_event(handle) {
                    Ok(_) => HostAction::ReturnToUser(NtStatus::STATUS_SUCCESS),
                    Err(st) => HostAction::ReturnToUser(st),
                }
            }
            ssn::NT_CREATE_MUTANT => {
                let initial_owner = if frame.arg4() != 0 {
                    Some(caller_tid)
                } else {
                    None
                };
                match self.zw_create_mutant(initial_owner) {
                    Ok(_) => HostAction::ReturnToUser(NtStatus::STATUS_SUCCESS),
                    Err(st) => HostAction::ReturnToUser(st),
                }
            }
            ssn::NT_RELEASE_MUTANT => {
                let handle = Handle(frame.arg1());
                match self.zw_release_mutant(caller_tid, handle) {
                    Ok(_) => HostAction::ReturnToUser(NtStatus::STATUS_SUCCESS),
                    Err(st) => HostAction::ReturnToUser(st),
                }
            }
            ssn::NT_CREATE_SEMAPHORE => {
                let initial = frame.arg3() as i32;
                let max = frame.arg4() as i32;
                match self.zw_create_semaphore(initial, max) {
                    Ok(_) => HostAction::ReturnToUser(NtStatus::STATUS_SUCCESS),
                    Err(st) => HostAction::ReturnToUser(st),
                }
            }
            ssn::NT_RELEASE_SEMAPHORE => {
                let handle = Handle(frame.arg1());
                let count = frame.arg2() as i32;
                match self.zw_release_semaphore(handle, count) {
                    Ok(_) => HostAction::ReturnToUser(NtStatus::STATUS_SUCCESS),
                    Err(st) => HostAction::ReturnToUser(st),
                }
            }
            ssn::NT_WAIT_FOR_SINGLE_OBJECT => {
                let handle = Handle(frame.arg1());
                let timeout_ptr = frame.arg3();
                match self.try_satisfy_wait(caller_tid, handle) {
                    Ok(true) => HostAction::ReturnToUser(NtStatus::STATUS_SUCCESS),
                    Ok(false) => HostAction::BlockOnHandle {
                        handle,
                        timeout_100ns: if timeout_ptr == 0 { None } else { Some(0) },
                    },
                    Err(st) => HostAction::ReturnToUser(st),
                }
            }
            ssn::NT_ALLOCATE_VIRTUAL_MEMORY => {
                let requested_base = frame.arg2();
                let size = frame.arg4();
                let protect = frame.stack_arg(1) as u32;
                match self.zw_allocate_virtual_memory(requested_base, size, protect) {
                    Ok(region) => HostAction::MapMemory {
                        base_va: region.base_va,
                        size: region.size,
                        protect: region.protect,
                    },
                    Err(st) => HostAction::ReturnToUser(st),
                }
            }
            ssn::NT_FREE_VIRTUAL_MEMORY => {
                let base_va = frame.arg2();
                let size = frame.arg3();
                HostAction::UnmapMemory { base_va, size }
            }
            ssn::NT_YIELD_EXECUTION => HostAction::YieldProcessor,
ssn::NT_TERMINATE_THREAD => {
let status = NtStatus(frame.arg2() as i32);
HostAction::ExitThread(status)
}
ssn::NT_TERMINATE_PROCESS => {
let status = NtStatus(frame.arg2() as i32);
HostAction::ExitProcess(status)
}
ssn::NT_QUERY_SYSTEM_INFORMATION | ssn::NT_QUERY_INFORMATION_PROCESS => {
HostAction::ReturnToUser(NtStatus::STATUS_SUCCESS)
}
_ => HostAction::ReturnToUser(NtStatus::STATUS_NOT_IMPLEMENTED),
}
}
pub fn zw_close(&self, handle: Handle) -> NtStatus {
let Some(idx) = handle_to_index(handle) else {
return NtStatus::STATUS_INVALID_HANDLE;
};
match self.handles.get(idx).and_then(|s| s.remove()) {
Some(_) => NtStatus::STATUS_SUCCESS,
None => NtStatus::STATUS_INVALID_HANDLE,
}
}
pub fn zw_create_event(
&self,
manual_reset: bool,
initial_state: bool,
) -> Result<Handle, NtStatus> {
self.insert_object(ExecutiveObject::Event(KEvent::new(
manual_reset,
initial_state,
)))
}
pub fn zw_set_event(&self, handle: Handle) -> Result<i32, NtStatus> {
match self.lookup_object(handle)? {
ExecutiveObject::Event(ev) => Ok(ev.set()),
_ => Err(NtStatus::STATUS_INVALID_HANDLE),
}
}
pub fn zw_create_mutant(&self, initial_owner_tid: Option) -> Result<Handle, NtStatus> {
self.insert_object(ExecutiveObject::Mutant(KMutant::new(initial_owner_tid)))
}
pub fn zw_release_mutant(&self, caller_tid: u64, handle: Handle) -> Result<i32, NtStatus> {
match self.lookup_object(handle)? {
ExecutiveObject::Mutant(m) => m.release(caller_tid),
_ => Err(NtStatus::STATUS_INVALID_HANDLE),
}
}
pub fn zw_create_semaphore(&self, initial: i32, max: i32) -> Result<Handle, NtStatus> {
if max <= 0 || initial < 0 || initial > max {
return Err(NtStatus::STATUS_INVALID_PARAMETER);
}
self.insert_object(ExecutiveObject::Semaphore(KSemaphore::new(initial, max)))
}
pub fn zw_release_semaphore(&self, handle: Handle, count: i32) -> Result<i32, NtStatus> {
match self.lookup_object(handle)? {
ExecutiveObject::Semaphore(sem) => sem.release(count),
_ => Err(NtStatus::STATUS_INVALID_HANDLE),
}
}
pub fn try_satisfy_wait(&self, caller_tid: u64, handle: Handle) -> Result<bool, NtStatus> {
match self.lookup_object(handle)? {
ExecutiveObject::Event(ev) => Ok(ev.try_acquire()),
ExecutiveObject::Mutant(m) => Ok(m.try_acquire(caller_tid)),
ExecutiveObject::Semaphore(sem) => Ok(sem.try_acquire()),
}
}
pub fn zw_allocate_virtual_memory(
&self,
requested_base: u64,
size: u64,
protect: u32,
) -> Result<VmRegion, NtStatus> {
if size == 0 {
return Err(NtStatus::STATUS_INVALID_PARAMETER);
}
// Page-align up to 4 KiB
let aligned_size = (size + 0xFFF) & !0xFFF;
let base_va = if requested_base != 0 {
requested_base & !0xFFF
} else {
self.next_user_va.fetch_add(aligned_size, Ordering::AcqRel)
};
let mut region = VmRegion {
base_va,
size: aligned_size,
protect,
};
for slot in &self.vm_regions {
match slot.try_insert(region) {
Ok(()) => return Ok(region),
Err(returned) => region = returned,
}
}
Err(NtStatus::STATUS_NO_MEMORY)
}
}
