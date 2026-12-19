//! PEB_LDR_DATA builder for the orakernel nt-seam.
//!
//! Builds the loader list genuine Windows code expects: PEB.Ldr ->
//! PEB_LDR_DATA with InLoadOrderModuleList, InMemoryOrderModuleList and
//! InInitializationOrderModuleList, one LDR_DATA_TABLE_ENTRY per loaded
//! module (main image first, then DLLs in load order), with
//! UNICODE_STRING FullDllName / BaseDllName.
//!
//! Layouts (x86-64, Win10):
//! - PEB_LDR_DATA: Length 0x00 (ULONG), Initialized 0x04 (ULONG),
//!   SsHandle 0x08, InLoadOrderModuleList 0x10, InMemoryOrderModuleList
//!   0x20, InInitializationOrderModuleList 0x30, EntryInProgress 0x40,
//!   ShutdownInProgress 0x48, ShutdownThreadId 0x50. Size 0x58.
//! - LDR_DATA_TABLE_ENTRY: InLoadOrderLinks 0x00, InMemoryOrderLinks 0x10,
//!   InInitializationOrderLinks 0x20, DllBase 0x30, EntryPoint 0x38,
//!   SizeOfImage 0x40 (ULONG), FullDllName 0x48 (UNICODE_STRING),
//!   BaseDllName 0x58 (UNICODE_STRING), Flags 0x68 (ULONG),
//!   LoadCount 0x6C (USHORT), TlsIndex 0x6E (USHORT), HashLinks 0x70,
//!   BaseNameHashValue 0x108 (ULONG). Size 0x120.
//! - UNICODE_STRING: Length 0x00 (u16, bytes), MaximumLength 0x02 (u16,
//!   bytes), Buffer 0x08 (ptr).

use crate::pe::{LoadedImage, LoadedModule};
use std::os::raw::{c_int, c_void};

const MAP_PRIVATE: c_int = 2;
const MAP_ANONYMOUS: c_int = 0x20;
const MAP_FAILED: *mut c_void = -1isize as *mut c_void;
const PROT_READ: c_int = 1;
const PROT_WRITE: c_int = 2;

extern "C" {
    fn mmap(
        addr: *mut c_void,
        length: usize,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        offset: i64,
    ) -> *mut c_void;
}

fn wr_u16(p: *mut u8, off: usize, v: u16) {
    unsafe { std::ptr::write_unaligned(p.add(off) as *mut u16, v) }
}
fn wr_u32(p: *mut u8, off: usize, v: u32) {
    unsafe { std::ptr::write_unaligned(p.add(off) as *mut u32, v) }
}
fn wr_u64(p: *mut u8, off: usize, v: u64) {
    unsafe { std::ptr::write_unaligned(p.add(off) as *mut u64, v) }
}

const LDR_SIZE: usize = 0x58;
const ENTRY_SIZE: usize = 0x120;
const DDAG_NODE_SIZE: usize = 0x50;
const DDAG_STATE_READY_TO_RUN: u32 = 9;

struct LdrEntry {
    base: u64,
    entry: u64,
    size: u64,
    full_path: String,
    base_name: String,
}

/// Build PEB_LDR_DATA + entries + UNICODE_STRING buffers in a fresh
/// mmap region. Returns the PEB_LDR_DATA address.
/// Load/memory order: main image first, then DLLs in load order.
/// Init order: DLLs in reverse load order (dependencies first), main last.
/// Map a Linux load path to the Windows path genuine code expects.
/// The winroot image lives under <mount>/Windows/...; map the portion
/// from "/Windows/" onward to "C:\\Windows\\...". Fall back to
/// System32\\<basename> (notepad.exe lives in System32).
/// The main image's FullDllName MUST be a Windows path: GetModuleFileNameW
/// returns it, and genuine Windows code (notepad's COM/Shell path
/// resolution) cannot resolve a Linux path — it returns NULL, which
/// crashes the caller. DLLs already get C:\\Windows\\System32\\<name>;
/// only the main image was leaking the Linux path.
fn windows_path_for_image(linux_path: &str, base_name: &str) -> String {
    let lower = linux_path.to_ascii_lowercase();
    if let Some(pos) = lower.rfind("/windows/") {
        let rest = &linux_path[pos + 1..]; // "Windows/..."
        let win: String = rest
            .chars()
            .map(|c| if c == '/' { '\\' } else { c })
            .collect();
        return format!("C:\\{}", win);
    }
    format!("C:\\Windows\\System32\\{}", base_name)
}

pub fn build_ldr_data(main: &LoadedImage, modules: &[LoadedModule]) -> Result<u64, String> {
    let mut entries: Vec<LdrEntry> = Vec::new();
    let main_name = main
        .path
        .rsplit("/")
        .next()
        .unwrap_or(&main.path)
        .to_string();
    let main_full_path = windows_path_for_image(&main.path, &main_name);
    entries.push(LdrEntry {
        base: main.base,
        entry: main.entry,
        size: main.size,
        full_path: main_full_path,
        base_name: main_name,
    });
    for m in modules {
        entries.push(LdrEntry {
            base: m.base,
            entry: m.entry,
            size: m.size,
            full_path: format!("C:\\Windows\\System32\\{}", m.name),
            base_name: m.name.clone(),
        });
    }
    let n = entries.len();
    let region_size = 0x100000usize;
    if LDR_SIZE + n * ENTRY_SIZE > region_size {
        return Err("ldr: module entries exceed loader-data region".to_string());
    }
    let mem = unsafe {
        mmap(
            std::ptr::null_mut(),
            region_size,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if mem == MAP_FAILED {
        return Err("ldr: mmap failed".to_string());
    }
    let base = mem as *mut u8;
    unsafe { std::ptr::write_bytes(base, 0, region_size) };
    let entry_ptr = |i: usize| -> *mut u8 { unsafe { base.add(LDR_SIZE + i * ENTRY_SIZE) } };
    let mut str_off = LDR_SIZE + n * ENTRY_SIZE;
    let put_str = |s: &str, str_off: &mut usize| -> (u64, u16, u16) {
        let units: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
        let addr = base as u64 + *str_off as u64;
        for (i, u) in units.iter().enumerate() {
            wr_u16(base, *str_off + i * 2, *u);
        }
        let len = ((units.len() - 1) * 2) as u16;
        let max = (units.len() * 2) as u16;
        *str_off += units.len() * 2;
        (addr, len, max)
    };
    for (i, e) in entries.iter().enumerate() {
        let p = entry_ptr(i);
        wr_u64(p, 0x30, e.base);
        wr_u64(p, 0x38, e.entry);
        wr_u32(p, 0x40, e.size as u32);
        wr_u32(p, 0x68, 0);
        wr_u16(p, 0x6C, 1);
        wr_u16(p, 0x6E, 0);
        let (full_addr, full_len, full_max) = put_str(&e.full_path, &mut str_off);
        wr_u16(p, 0x48, full_len);
        wr_u16(p, 0x4A, full_max);
        wr_u64(p, 0x50, full_addr);
        let (base_addr, base_len, base_max) = put_str(&e.base_name, &mut str_off);
        wr_u16(p, 0x58, base_len);
        wr_u16(p, 0x5A, base_max);
        wr_u64(p, 0x60, base_addr);
    }
    let ddag_start = (str_off + 7) & !7;
    if ddag_start + n * DDAG_NODE_SIZE > region_size {
        return Err("ldr: module names and DDAG nodes exceed loader-data region".to_string());
    }
    for i in 0..n {
        let node_off = ddag_start + i * DDAG_NODE_SIZE;
        let node = base as u64 + node_off as u64;
        let module_link = entry_ptr(i) as u64 + 0xA0;
        wr_u64(entry_ptr(i), 0x98, node);
        wr_u64(base, node_off, module_link);
        wr_u64(base, node_off + 8, module_link);
        wr_u64(entry_ptr(i), 0xA0, node);
        wr_u64(entry_ptr(i), 0xA8, node);
        // Modules mapped before DllMain are pinned; ntdll expects this
        // sentinel and skips its reference-count path for them.
        wr_u32(base, node_off + 0x18, u32::MAX);
        wr_u32(base, node_off + 0x38, DDAG_STATE_READY_TO_RUN);
    }
    let link_list = |head_off: usize, link_off: usize, order: &[usize]| {
        let head = base as u64 + head_off as u64;
        let link =
            |i: usize| -> u64 { base as u64 + (LDR_SIZE + i * ENTRY_SIZE + link_off) as u64 };
        let first = link(order[0]);
        let last = link(order[order.len() - 1]);
        wr_u64(base, head_off, first);
        wr_u64(base, head_off + 8, last);
        for (pos, &i) in order.iter().enumerate() {
            let next = if pos + 1 < order.len() {
                link(order[pos + 1])
            } else {
                head
            };
            let prev = if pos > 0 { link(order[pos - 1]) } else { head };
            let l = link(i);
            unsafe {
                std::ptr::write_unaligned(l as *mut u64, next);
                std::ptr::write_unaligned((l + 8) as *mut u64, prev);
            }
        }
    };
    let load_order: Vec<usize> = (0..n).collect();
    let mut init_order: Vec<usize> = (1..n).rev().collect();
    init_order.push(0);
    link_list(0x10, 0x00, &load_order);
    link_list(0x20, 0x10, &load_order);
    link_list(0x30, 0x20, &init_order);
    wr_u32(base, 0x00, LDR_SIZE as u32);
    wr_u32(base, 0x04, 1);
    wr_u64(base, 0x08, 0);
    wr_u64(base, 0x40, 0);
    wr_u64(base, 0x50, 0);
    Ok(base as u64)
}

#[cfg(test)]
mod tests {
    use super::{build_ldr_data, DDAG_STATE_READY_TO_RUN, ENTRY_SIZE, LDR_SIZE};
    use crate::pe::LoadedImage;

    #[test]
    fn loader_entries_have_pinned_ready_ddag_nodes() {
        let main = LoadedImage {
            base: 0x140000000,
            size: 0x1000,
            entry: 0x140000100,
            path: "/tmp/example.exe".to_string(),
        };
        let ldr = build_ldr_data(&main, &[]).expect("build loader data");
        let entry = ldr + LDR_SIZE as u64;
        let node = unsafe { std::ptr::read_unaligned((entry + 0x98) as *const u64) };
        assert!(node >= ldr + (LDR_SIZE + ENTRY_SIZE) as u64);
        let module_link = entry + 0xA0;
        assert_eq!(
            unsafe { std::ptr::read_unaligned(node as *const u64) },
            module_link
        );
        assert_eq!(
            unsafe { std::ptr::read_unaligned((node + 8) as *const u64) },
            module_link
        );
        assert_eq!(
            unsafe { std::ptr::read_unaligned(module_link as *const u64) },
            node
        );
        assert_eq!(
            unsafe { std::ptr::read_unaligned((module_link + 8) as *const u64) },
            node
        );
        assert_eq!(
            unsafe { std::ptr::read_unaligned((node + 0x18) as *const u32) },
            u32::MAX
        );
        assert_eq!(
            unsafe { std::ptr::read_unaligned((node + 0x38) as *const u32) },
            DDAG_STATE_READY_TO_RUN
        );
    }
}
