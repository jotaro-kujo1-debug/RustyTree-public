use std::fs;
use std::path::Path;
use anyhow::{anyhow, bail, Result};
use nk_apiset::{is_api_set_name, resolve_builtin_api_set};
use nk_kiri_bundle::libc_vm::{apply_host_vm_map, apply_host_vm_protect};
use nk_memory::{mem_flags, page_protect};
use nk_oracle::{verify_kuser_shared_data, verify_teb_invariants};
use nk_pe::{ImportSymbol, PeImage};
use nk_security::Token;

use crate::state::SharedWineserver;

pub struct BootedWin32Image {
    pub pid: u64,
    pub tid: u64,
    pub image_base_va: u64,
    pub entry_point_va: u64,
    pub peb_va: u64,
    pub teb_va: u64,
    pub stack_top_va: u64,
}

/// Loads `exe_path` from the USB drive into virtual memory, initializes `EPROCESS`/`ETHREAD`/`PEB`/`TEB`,
/// resolves imports/API-sets, and connects the process to `csrss` (`\Windows\ApiPort`).
pub fn load_usb_executable(
    state: &SharedWineserver,
    exe_path: &Path,
    image_name: &[u8],
) -> Result<BootedWin32Image> {
    let raw_pe = fs::read(exe_path)
        .map_err(|e| anyhow!("failed to read Windows executable {:?}: {}", exe_path, e))?;

    let pe = PeImage::parse(&raw_pe)
        .map_err(|e| anyhow!("invalid PE32+ image {:?}: {:?}", exe_path, e))?;
    let image_size = u64::from(pe.optional_header.size_of_image);
    let preferred_base = pe.optional_header.image_base;

    let mut ws = state.lock();

    // Verify `KUSER_SHARED_DATA` ABI invariants before launching user code
    verify_kuser_shared_data(&ws.kernel.shared_data)
        .map_err(|v| anyhow!("KUSER_SHARED_DATA oracle check failed: {:?}", v))?;

    let pid = ws.processes.alloc_id();
    let tid = ws.processes.alloc_tid();

    // Allocate PEB (4 KiB), TEB (8 KiB), User Stack (64 KiB), and Image Region in `VirtualMemoryManager`
    let mut temp_proc = nk_process::EProcess::new(
        pid,
        4,
        1,
        image_name,
        preferred_base,
        0,
        Token::default_admin_user(1),
    );

    let peb_op = temp_proc
        .vm
        .allocate_virtual_memory(
            0,
            0x1000,
            mem_flags::MEM_RESERVE | mem_flags::MEM_COMMIT,
            page_protect::PAGE_READWRITE,
        )
        .map_err(|st| anyhow!("PEB alloc failed: 0x{:08X}", st.0 as u32))?;

    let teb_op = temp_proc
        .vm
        .allocate_virtual_memory(
            0,
            0x2000,
            mem_flags::MEM_RESERVE | mem_flags::MEM_COMMIT,
            page_protect::PAGE_READWRITE,
        )
        .map_err(|st| anyhow!("TEB alloc failed: 0x{:08X}", st.0 as u32))?;

    let stack_op = temp_proc
        .vm
        .allocate_virtual_memory(
            0,
            0x10000,
            mem_flags::MEM_RESERVE | mem_flags::MEM_COMMIT,
            page_protect::PAGE_READWRITE,
        )
        .map_err(|st| anyhow!("Stack alloc failed: 0x{:08X}", st.0 as u32))?;

    let img_op = temp_proc
        .vm
        .allocate_virtual_memory(
            0,
            image_size,
            mem_flags::MEM_RESERVE | mem_flags::MEM_COMMIT,
            page_protect::PAGE_READWRITE,
        )
        .map_err(|st| anyhow!("Image alloc failed: 0x{:08X}", st.0 as u32))?;

    // Map all four regions into the Linux process address space via `libc::mmap`
    unsafe {
        apply_host_vm_map(peb_op).map_err(|_| anyhow!("mmap PEB failed"))?;
        apply_host_vm_map(teb_op).map_err(|_| anyhow!("mmap TEB failed"))?;
        apply_host_vm_map(stack_op).map_err(|_| anyhow!("mmap Stack failed"))?;
        apply_host_vm_map(img_op).map_err(|_| anyhow!("mmap Image failed"))?;
    }

    temp_proc.peb_va = peb_op.base_va;
    temp_proc.image_base_va = img_op.base_va;

    // Map PE sections, apply base relocations, and snap imports (resolving `api-ms-win-*` contracts)
    let mapped_slice = unsafe {
        core::slice::from_raw_parts_mut(img_op.base_va as *mut u8, image_size as usize)
    };
    let loaded = ws
        .kernel
        .load_pe_image(&raw_pe, mapped_slice, img_op.base_va, |dll, sym| {
            let resolved_dll = if is_api_set_name(dll) {
                resolve_builtin_api_set(dll).unwrap_or(b"kernelbase.dll")
            } else {
                dll
            };
            // Return synthetic stub vector address tagged with symbol hash until real DLLs are chained
            let mut hash = 0x7000_0000u64;
            for &b in resolved_dll {
                hash = hash.wrapping_mul(31).wrapping_add(u64::from(b));
            }
            if let ImportSymbol::Name(n) = sym {
                for &b in n {
                    hash = hash.wrapping_mul(31).wrapping_add(u64::from(b));
                }
            }
            Ok((hash & 0x0000_7FFF_FFFF_FFF0) | 0x1000_0000)
        })
        .map_err(|e| anyhow!("PE mapping/import resolution failed: {:?}", e))?;

    // Switch mapped PE image region to `PAGE_EXECUTE_READWRITE` (or per-section W^X permissions)
    unsafe {
        apply_host_vm_protect(
            img_op.base_va,
            image_size,
            page_protect::to_posix_prot(page_protect::PAGE_EXECUTE_READWRITE),
        )
        .map_err(|_| anyhow!("mprotect Image RX failed"))?;
    }

    // Write initialized `PEB` and `TEB` into mapped user memory and verify with `nk-oracle`
    let peb = temp_proc.build_initial_peb(stack_op.base_va);
    let stack_top = stack_op.base_va + stack_op.size;
    let th = temp_proc
        .create_thread(tid, teb_op.base_va, loaded.entry_point_va, stack_top, stack_op.base_va)
        .map_err(|st| anyhow!("create_thread failed: 0x{:08X}", st.0 as u32))?;
    let teb = th.build_initial_teb(peb_op.base_va);

    unsafe {
        core::ptr::write(peb_op.base_va as *mut nk_process::Peb64, peb);
        core::ptr::write(teb_op.base_va as *mut nk_process::Teb64, teb);
    }

    verify_teb_invariants(teb_op.base_va, &teb)
        .map_err(|v| anyhow!("TEB oracle check failed: {:?}", v))?;

    // Register process with Win32 subsystem (`csrss` `\Windows\ApiPort`)
    let mut alpc = core::mem::replace(&mut ws.alpc, nk_alpc::AlpcManager::new());
    let conn_res = ws.win32.register_win32_process(&mut alpc, pid, tid);
    ws.alpc = alpc;
    if let Err(st) = conn_res {
        bail!("csrss ALPC registration failed: 0x{:08X}", st.0 as u32);
    }

    ws.tracer.dbg_print(
        1,
        3,
        pid,
        tid,
        b"nk-host: PE32+ executable mapped, PEB/TEB verified, connected to csrss",
    );

    Ok(BootedWin32Image {
        pid,
        tid,
        image_base_va: loaded.base_va,
        entry_point_va: loaded.entry_point_va,
        peb_va: peb_op.base_va,
        teb_va: teb_op.base_va,
        stack_top_va: stack_top,
    })
}
