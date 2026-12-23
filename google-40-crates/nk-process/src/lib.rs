#![no_std]

use core::mem::offset_of;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use nk_kcore::{KThread, KThreadState};
use nk_memory::VirtualMemoryManager;
use nk_ntabi::{ClientId64, Handle, ListEntry64, NtStatus};
use nk_object::HandleTable;
use nk_pod::Pod;
use nk_security::Token;

pub const MAX_PROCESSES: usize = 64;
pub const MAX_THREADS_PER_PROCESS: usize = 64;
pub const MAX_JOBS: usize = 32;
pub const MAX_APCS_PER_THREAD: usize = 16;
pub const TLS_MINIMUM_AVAILABLE: usize = 64;

/// 64-bit `NT_TIB` at offset `0x00` of `TEB` (accessed via `GS` segment on x86_64 Windows).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NtTib64 {
    pub exception_list: u64,       // 0x00
    pub stack_base: u64,           // 0x08
    pub stack_limit: u64,          // 0x10
    pub sub_system_tib: u64,       // 0x18
    pub fiber_data: u64,           // 0x20
    pub arbitrary_user_pointer: u64, // 0x28
    pub self_ptr: u64,             // 0x30 (`NtCurrentTeb()` reads `gs:[0x30]`)
}
unsafe impl Pod for NtTib64 {}

/// Partial Windows 10 x86_64 Thread Environment Block (`TEB`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Teb64 {
    pub nt_tib: NtTib64,                     // 0x00..0x38
    pub environment_pointer: u64,            // 0x38
    pub client_id: ClientId64,               // 0x40..0x50
    pub active_rpc_handle: u64,              // 0x50
    pub thread_local_storage_pointer: u64,   // 0x58
    pub process_environment_block: u64,      // 0x60 (`NtCurrentPeb()` reads `gs:[0x60]`)
    pub last_error_value: u32,               // 0x68 (`GetLastError()` / `SetLastError()`)
    pub count_of_owned_critical_sections: u32, // 0x6C
    pub csr_client_thread: u64,              // 0x70
    pub win32_thread_info: u64,              // 0x78
    pub _reserved_until_tls: [u8; 0x1480 - 0x80],
    pub tls_slots: [u64; TLS_MINIMUM_AVAILABLE], // 0x1480 (`TlsGetValue` / `TlsSetValue`)
}
unsafe impl Pod for Teb64 {}

/// Partial Windows 10 x86_64 Process Environment Block (`PEB`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Peb64 {
    pub inherited_address_space: u8,         // 0x00
    pub read_image_file_exec_options: u8,    // 0x01
    pub being_debugged: u8,                  // 0x02 (`IsDebuggerPresent()`)
    pub bit_field: u8,                       // 0x03
    pub _pad0: u32,                          // 0x04
    pub mutant: Handle,                      // 0x08
    pub image_base_address: u64,             // 0x10
    pub ldr: u64,                            // 0x18 (`PEB_LDR_DATA*`)
    pub process_parameters: u64,             // 0x20 (`RTL_USER_PROCESS_PARAMETERS*`)
    pub sub_system_data: u64,                // 0x28
    pub process_heap: u64,                   // 0x30 (`GetProcessHeap()`)
    pub fast_peb_lock: u64,                  // 0x38
    pub _reserved: [u8; 0x118 - 0x40],
    pub os_major_version: u32,               // 0x118
    pub os_minor_version: u32,               // 0x11C
    pub os_build_number: u16,                // 0x120
    pub os_csd_version: u16,                 // 0x122
    pub os_platform_id: u32,                 // 0x124
    pub image_subsystem: u32,                // 0x128
    pub image_subsystem_major_version: u32,  // 0x12C
    pub image_subsystem_minor_version: u32,  // 0x130
    pub _pad1: u32,                          // 0x134
    pub active_process_affinity_mask: u64,   // 0x138
    pub _gdi_handles: [u32; 60],             // 0x140..0x230
    pub post_process_init_routine: u64,      // 0x230
    pub tls_expansion_bitmap: u64,           // 0x238
    pub tls_expansion_bitmap_bits: [u32; 32],// 0x240..0x2C0
    pub session_id: u32,                     // 0x2C0
}
unsafe impl Pod for Peb64 {}

// Compile-time verification of critical Windows 10 x86_64 GS/PEB offsets
const _: () = assert!(offset_of!(Teb64, nt_tib) + offset_of!(NtTib64, self_ptr) == 0x30);
const _: () = assert!(offset_of!(Teb64, client_id) == 0x40);
const _: () = assert!(offset_of!(Teb64, process_environment_block) == 0x60);
const _: () = assert!(offset_of!(Teb64, last_error_value) == 0x68);
const _: () = assert!(offset_of!(Teb64, tls_slots) == 0x1480);
const _: () = assert!(offset_of!(Peb64, image_base_address) == 0x10);
const _: () = assert!(offset_of!(Peb64, process_heap) == 0x30);
const _: () = assert!(offset_of!(Peb64, os_major_version) == 0x118);
const _: () = assert!(offset_of!(Peb64, session_id) == 0x2C0);

/// Asynchronous Procedure Call (`KAPC`) queued to an `ETHREAD`.
#[derive(Debug, Clone, Copy)]
pub struct ApcEntry {
    pub is_kernel_mode: bool,
    pub normal_routine_va: u64,
    pub normal_context: u64,
    pub system_arg1: u64,
    pub system_arg2: u64,
}

/// Executive Thread (`ETHREAD`).
pub struct EThread {
    pub kthread: KThread,
    pub host_linux_tid: AtomicU32,
    pub stack_base: u64,
    pub stack_limit: u64,
    pub impersonation_token: Option<Token>,
    apc_queue: [Option<ApcEntry>; MAX_APCS_PER_THREAD],
    apc_count: usize,
    pub alertable: AtomicBool,
}

impl EThread {
    pub const fn new(
        tid: u64,
        pid: u64,
        teb_va: u64,
        entry_point: u64,
        stack_base: u64,
        stack_limit: u64,
    ) -> Self {
        Self {
            kthread: KThread::new(tid, pid, teb_va, entry_point),
            host_linux_tid: AtomicU32::new(0),
            stack_base,
            stack_limit,
            impersonation_token: None,
            apc_queue: [None; MAX_APCS_PER_THREAD],
            apc_count: 0,
            alertable: AtomicBool::new(false),
        }
    }

    pub fn build_initial_teb(&self, peb_va: u64) -> Teb64 {
        // SAFETY: Zero-initialized plain struct.
        let mut teb: Teb64 = unsafe { core::mem::zeroed() };
        teb.nt_tib.stack_base = self.stack_base;
        teb.nt_tib.stack_limit = self.stack_limit;
        teb.nt_tib.self_ptr = self.kthread.teb_va;
        teb.client_id = ClientId64 {
            unique_process: Handle(self.kthread.pid),
            unique_thread: Handle(self.kthread.tid),
        };
        teb.process_environment_block = peb_va;
        teb
    }

    pub fn queue_apc(&mut self, apc: ApcEntry) -> Result<(), NtStatus> {
        if self.apc_count >= MAX_APCS_PER_THREAD {
            return Err(NtStatus::STATUS_NO_MEMORY);
        }
        self.apc_queue[self.apc_count] = Some(apc);
        self.apc_count += 1;
        Ok(())
    }

    pub fn pop_next_apc(&mut self) -> Option<ApcEntry> {
        if self.apc_count == 0 {
            return None;
        }
        let first = self.apc_queue[0].take();
        for i in 0..self.apc_count - 1 {
            self.apc_queue[i] = self.apc_queue[i + 1];
        }
        self.apc_queue[self.apc_count - 1] = None;
        self.apc_count -= 1;
        first
    }
}

/// Executive Job Object (`EJOB`) grouping processes for resource limits and collective termination.
#[derive(Debug, Clone, Copy)]
pub struct EJob {
    pub id: u32,
    pub active_processes: u32,
    pub kill_on_close: bool,
    pub memory_limit_bytes: u64,
}

/// Executive Process (`EPROCESS`).
pub struct EProcess {
    pub pid: u64,
    pub parent_pid: u64,
    pub session_id: u32,
    pub job_id: Option<u32>,
    pub peb_va: u64,
    pub image_base_va: u64,
    pub image_name: [u8; 32],
    pub token: Token,
    pub vm: VirtualMemoryManager,
    pub handle_table: HandleTable,
    pub threads: [Option<EThread>; MAX_THREADS_PER_PROCESS],
    pub active_thread_count: usize,
    pub tls_bitmap: u64, // 64 primary TLS slots per process
    pub exit_status: AtomicU32,
    pub terminated: AtomicBool,
    pub process_links: ListEntry64,
}

impl EProcess {
    pub fn new(
        pid: u64,
        parent_pid: u64,
        session_id: u32,
        image_name_bytes: &[u8],
        image_base_va: u64,
        peb_va: u64,
        token: Token,
    ) -> Self {
        let mut image_name = [0u8; 32];
        let copy_len = image_name_bytes.len().min(31);
        image_name[..copy_len].copy_from_slice(&image_name_bytes[..copy_len]);

        Self {
            pid,
            parent_pid,
            session_id,
            job_id: None,
            peb_va,
            image_base_va,
            image_name,
            token,
            vm: VirtualMemoryManager::new(),
            handle_table: HandleTable::new(),
            threads: [const { None }; MAX_THREADS_PER_PROCESS],
            active_thread_count: 0,
            tls_bitmap: 0,
            exit_status: AtomicU32::new(NtStatus::STATUS_PENDING.0 as u32),
            terminated: AtomicBool::new(false),
            process_links: ListEntry64 { flink: 0, blink: 0 },
        }
    }

    pub fn build_initial_peb(&self, process_heap_va: u64) -> Peb64 {
        let mut peb: Peb64 = unsafe { core::mem::zeroed() };
        peb.image_base_address = self.image_base_va;
        peb.process_heap = process_heap_va;
        peb.os_major_version = 10;
        peb.os_minor_version = 0;
        peb.os_build_number = 19045;
        peb.os_platform_id = 2; // VER_PLATFORM_WIN32_NT
        peb.active_process_affinity_mask = 1;
        peb.session_id = self.session_id;
        peb
    }

    /// Allocates a TLS slot index (`0..64`) for `TlsAlloc()`.
    pub fn alloc_tls_slot(&mut self) -> Result<u32, NtStatus> {
        for bit in 0..TLS_MINIMUM_AVAILABLE as u32 {
            if (self.tls_bitmap & (1u64 << bit)) == 0 {
                self.tls_bitmap |= 1u64 << bit;
                return Ok(bit);
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    /// Frees a TLS slot index for `TlsFree()`.
    pub fn free_tls_slot(&mut self, index: u32) -> Result<(), NtStatus> {
        if index >= TLS_MINIMUM_AVAILABLE as u32 || (self.tls_bitmap & (1u64 << index)) == 0 {
            return Err(NtStatus::STATUS_INVALID_PARAMETER);
        }
        self.tls_bitmap &= !(1u64 << index);
        Ok(())
    }

    pub fn create_thread(
        &mut self,
        tid: u64,
        teb_va: u64,
        entry_point: u64,
stack_base: u64,
stack_limit: u64,
) -> Result<&mut EThread, NtStatus> {
if self.terminated.load(Ordering::Acquire) {
return Err(NtStatus::STATUS_ACCESS_DENIED);
}
for slot in &mut self.threads {
if slot.is_none() {
let mut th = EThread::new(tid, self.pid, teb_va, entry_point, stack_base, stack_limit);
th.kthread.set_state(KThreadState::Ready);
*slot = Some(th);
self.active_thread_count += 1;
return Ok(slot.as_mut().unwrap());
}
}
Err(NtStatus::STATUS_NO_MEMORY)
}
pub fn terminate_thread(&mut self, tid: u64, status: NtStatus) -> Result<bool, NtStatus> {
for slot in &mut self.threads {
if let Some(th) = slot {
if th.kthread.tid == tid {
th.kthread.terminate(status);
*slot = None;
self.active_thread_count = self.active_thread_count.saturating_sub(1);
let last_thread_exited = self.active_thread_count == 0;
if last_thread_exited {
self.exit_status.store(status.0 as u32, Ordering::Release);
self.terminated.store(true, Ordering::Release);
}
return Ok(last_thread_exited);
}
}
}
Err(NtStatus::STATUS_INVALID_HANDLE)
}
pub fn terminate_process(&mut self, status: NtStatus) {
for slot in &mut self.threads {
if let Some(th) = slot {
th.kthread.terminate(status);
}
*slot = None;
}
self.active_thread_count = 0;
self.exit_status.store(status.0 as u32, Ordering::Release);
self.terminated.store(true, Ordering::Release);
}
}
/// System-wide Process & Job Manager (Ps).
pub struct ProcessManager {
processes: [Option; MAX_PROCESSES],
jobs: [Option; MAX_JOBS],
next_pid: u64,
next_tid: u64,
next_job_id: u32,
}
impl ProcessManager {
pub const fn new() -> Self {
Self {
processes: [const { None }; MAX_PROCESSES],
jobs: [const { None }; MAX_JOBS],
next_pid: 4, // PID 4 is System in Windows NT
next_tid: 8,
next_job_id: 1,
}
}
pub fn alloc_id(&mut self) -> u64 {
let id = self.next_pid;
self.next_pid += 4;
id
}
pub fn alloc_tid(&mut self) -> u64 {
let tid = self.next_tid;
self.next_tid += 4;
tid
}
pub fn create_process(
&mut self,
parent_pid: u64,
session_id: u32,
image_name: &[u8],
image_base_va: u64,
peb_va: u64,
token: Token,
) -> Result<u64, NtStatus> {
let pid = self.alloc_id();
for slot in &mut self.processes {
if slot.is_none() {
*slot = Some(EProcess::new(
pid,
parent_pid,
session_id,
image_name,
image_base_va,
peb_va,
token,
));
return Ok(pid);
}
}
Err(NtStatus::STATUS_NO_MEMORY)
}
pub fn get_process(&self, pid: u64) -> Option<&EProcess> {
self.processes.iter().flatten().find(|p| p.pid == pid)
}
pub fn get_process_mut(&mut self, pid: u64) -> Option<&mut EProcess> {
self.processes.iter_mut().flatten().find(|p| p.pid == pid)
}
pub fn create_job(&mut self, kill_on_close: bool, memory_limit_bytes: u64) -> Result<u32, NtStatus> {
let id = self.next_job_id;
for slot in &mut self.jobs {
if slot.is_none() {
*slot = Some(EJob {
id,
active_processes: 0,
kill_on_close,
memory_limit_bytes,
});
self.next_job_id += 1;
return Ok(id);
}
}
Err(NtStatus::STATUS_NO_MEMORY)
}
pub fn assign_process_to_job(&mut self, pid: u64, job_id: u32) -> Result<(), NtStatus> {
let job = self
.jobs
.iter_mut()
.flatten()
.find(|j| j.id == job_id)
.ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
let proc = self
.processes
.iter_mut()
.flatten()
.find(|p| p.pid == pid)
.ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
if proc.job_id.is_some() {
return Err(NtStatus::STATUS_ACCESS_DENIED);
}
proc.job_id = Some(job_id);
job.active_processes += 1;
Ok(())
}
pub fn terminate_job(&mut self, job_id: u32, status: NtStatus) -> Result<u32, NtStatus> {
let job = self
.jobs
.iter_mut()
.flatten()
.find(|j| j.id == job_id)
.ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
job.active_processes = 0;
let mut killed = 0u32;
for proc in self.processes.iter_mut().flatten() {
if proc.job_id == Some(job_id) {
proc.terminate_process(status);
killed += 1;
}
}
Ok(killed)
}
}

