use core::mem::size_of;
use core::ptr;
use nk_memory::{HostVmOp, PAGE_SIZE};
use nk_ntabi::{KUserSharedData, NtStatus, KUSER_SHARED_DATA_USER_VA};

/// Maps `KUSER_SHARED_DATA` at `0x7FFE0000` in the current Linux process address space
/// and returns a mutable reference to the mapped page.
///
/// # Safety
/// Must be called once during container/process bootstrap before any Windows PE code runs.
pub unsafe fn map_kuser_shared_data(
    initial: &KUserSharedData,
) -> Result<&'static mut KUserSharedData, NtStatus> {
    let target_addr = KUSER_SHARED_DATA_USER_VA as *mut libc::c_void;
    let map_len = PAGE_SIZE as libc::size_t;

    let ptr = libc::mmap(
        target_addr,
        map_len,
        libc::PROT_READ | libc::PROT_WRITE,
        libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_FIXED_NOREPLACE,
        -1,
        0,
    );

    if ptr == libc::MAP_FAILED || (ptr as u64) != KUSER_SHARED_DATA_USER_VA {
        return Err(NtStatus::STATUS_OBJECT_NAME_COLLISION);
    }

    // Copy initial Windows 10 22H2 `KUserSharedData` structure into `0x7FFE0000`
    let dst = ptr as *mut KUserSharedData;
    ptr::write(dst, *initial);

    // Ensure struct fits cleanly inside the 4 KiB page
    debug_assert!(size_of::<KUserSharedData>() <= PAGE_SIZE as usize);

    Ok(&mut *dst)
}

/// Applies a `HostVmOp` emitted by `nk-memory` (`allocate_virtual_memory` or `protect_virtual_memory`)
/// onto the Linux process page tables via `libc::mmap` / `libc::mprotect`.
///
/// # Safety
/// `op.base_va` and `op.size` must be page-aligned user-mode addresses validated by `nk-oracle`.
pub unsafe fn apply_host_vm_map(op: HostVmOp) -> Result<(), NtStatus> {
    let addr = op.base_va as *mut libc::c_void;
    let len = op.size as libc::size_t;
    let prot = op.posix_prot as libc::c_int;

    let res = libc::mmap(
        addr,
        len,
        prot,
        libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_FIXED,
        -1,
        0,
    );
    if res == libc::MAP_FAILED {
        return Err(NtStatus::STATUS_NO_MEMORY);
    }
    Ok(())
}

/// Updates page protections on an already-mapped region via `libc::mprotect`
/// (used for `NtProtectVirtualMemory` and clearing `PAGE_GUARD` after `SIGSEGV`).
///
/// # Safety
/// `[base_va, base_va + size)` must already be mapped in the calling process.
pub unsafe fn apply_host_vm_protect(base_va: u64, size: u64, posix_prot: i32) -> Result<(), NtStatus> {
    let rc = libc::mprotect(
        base_va as *mut libc::c_void,
        size as libc::size_t,
        posix_prot as libc::c_int,
    );
    if rc != 0 {
        return Err(NtStatus::STATUS_ACCESS_VIOLATION);
    }
    Ok(())
}

/// Releases virtual memory back to Linux (`NtFreeVirtualMemory` with `MEM_RELEASE`).
///
/// # Safety
/// `[base_va, base_va + size)` must be a valid mapped VAD range.
pub unsafe fn apply_host_vm_unmap(base_va: u64, size: u64) -> Result<(), NtStatus> {
    let rc = libc::munmap(base_va as *mut libc::c_void, size as libc::size_t);
    if rc != 0 {
        return Err(NtStatus::STATUS_INVALID_PARAMETER);
    }
    Ok(())
}
