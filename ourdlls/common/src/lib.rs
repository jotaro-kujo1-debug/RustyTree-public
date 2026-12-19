//! Shared types + helpers for our DLLs (ntdll, kernelbase, kernel32).
//! no_std, core only. Windows ABI (extern "C" == win64 on this target).

#![no_std]
#![allow(non_snake_case)]
#![allow(dead_code)]

pub type HANDLE = *mut core::ffi::c_void;
pub type PVOID = *mut core::ffi::c_void;
pub type NTSTATUS = u32;
pub type BOOLEAN = u8;
pub type ULONG = u32;
pub type USHORT = u16;
pub type ULONGLONG = u64;
pub type SIZE_T = usize;
pub type DWORD = u32;
pub type WORD = u16;
pub type BOOL = i32;
pub type LONG = i32;
pub type ULONG_PTR = usize;
pub type WCHAR = u16;
pub type CHAR = i8;
pub type PCWSTR = *const WCHAR;
pub type PWSTR = *mut WCHAR;
pub type PCSTR = *const CHAR;
pub type PSTR = *mut CHAR;
pub type LPVOID = PVOID;
pub type LPCVOID = *const core::ffi::c_void;

pub const STATUS_SUCCESS: NTSTATUS = 0;
pub const STATUS_INVALID_PARAMETER: NTSTATUS = 0xC000000D;
pub const STATUS_NO_MEMORY: NTSTATUS = 0xC0000017;
pub const STATUS_NOT_IMPLEMENTED: NTSTATUS = 0xC0000002;
pub const STATUS_DLL_NOT_FOUND: NTSTATUS = 0xC0000135;
pub const STATUS_PROCEDURE_NOT_FOUND: NTSTATUS = 0xC000007A;
pub const STATUS_BUFFER_TOO_SMALL: NTSTATUS = 0xC0000023;
pub const STATUS_INVALID_HANDLE: NTSTATUS = 0xC0000008;
pub const STATUS_OBJECT_NAME_NOT_FOUND: NTSTATUS = 0xC0000034;
pub const STATUS_ACCESS_DENIED: NTSTATUS = 0xC0000022;
pub const STATUS_UNSUCCESSFUL: NTSTATUS = 0xC0000001;
pub const TRUE: BOOL = 1;
pub const FALSE: BOOL = 0;
pub const INVALID_HANDLE_VALUE: HANDLE = -1isize as HANDLE;
pub const STD_INPUT_HANDLE: DWORD = 0xFFFFFFF6;
pub const STD_OUTPUT_HANDLE: DWORD = 0xFFFFFFF5;
pub const STD_ERROR_HANDLE: DWORD = 0xFFFFFFF4;

#[repr(C)]
pub struct UNICODE_STRING {
    pub Length: USHORT,
    pub MaximumLength: USHORT,
    pub Buffer: PWSTR,
}

#[repr(C)]
pub struct ANSI_STRING {
    pub Length: USHORT,
    pub MaximumLength: USHORT,
    pub Buffer: PSTR,
}

#[repr(C)]
pub struct LIST_ENTRY {
    pub Flink: *mut LIST_ENTRY,
    pub Blink: *mut LIST_ENTRY,
}

/// PEB (only the fields we touch). Offsets per Win10/11 x64 PEB.
#[repr(C)]
pub struct PEB {
    pub InheritedAddressSpace: BOOLEAN,
    pub ReadImageFileExecOptions: BOOLEAN,
    pub BeingDebugged: BOOLEAN,
    pub BitField: BOOLEAN,
    pub Mutant: HANDLE,
    pub ImageBaseAddress: PVOID,
    pub Ldr: *mut PEB_LDR_DATA,
    pub ProcessParameters: PVOID,
    pub SubSystemData: PVOID,
    pub ProcessHeap: PVOID,
    pub FastPebLock: PVOID,
    pub AtlThunkSListPtr: PVOID,
    pub IFEOKey: PVOID,
    pub CrossProcessFlags: ULONG,
    pub UserSharedInfoPtr: PVOID,
    pub SystemReserved: ULONG,
    pub AtlThunkSListPtr32: ULONG,
    pub ApiSetMap: PVOID,
    pub TlsExpansionCounter: ULONG,
    pub TlsBitmap: PVOID,
    pub TlsExpansionBitmapBits: [ULONG; 2],
    pub ReadOnlySharedMemoryBase: PVOID,
    pub SharedData: PVOID,
    pub ReadOnlyStaticServerData: *mut PVOID,
    pub AnsiCodePageData: PVOID,
    pub OemCodePageData: PVOID,
    pub UnicodeCaseTableData: PVOID,
    pub NumberOfProcessors: ULONG,
    pub NtGlobalFlag: ULONG,
    pub CriticalSectionTimeout: i64,
    pub HeapSegmentReserve: SIZE_T,
    pub HeapSegmentCommit: SIZE_T,
    pub HeapDeCommitTotalFreeThreshold: SIZE_T,
    pub HeapDeCommitFreeBlockThreshold: SIZE_T,
    pub NumberOfHeaps: ULONG,
    pub MaximumNumberOfHeaps: ULONG,
    pub ProcessHeaps: *mut PVOID,
}

#[repr(C)]
pub struct PEB_LDR_DATA {
    pub Length: ULONG,
    pub Initialized: BOOLEAN,
    pub SsHandle: HANDLE,
    pub InLoadOrderModuleList: LIST_ENTRY,
    pub InMemoryOrderModuleList: LIST_ENTRY,
    pub InInitializationOrderModuleList: LIST_ENTRY,
    pub EntryInProgress: PVOID,
    pub ShutdownInProgress: BOOLEAN,
    pub ShutdownThreadId: HANDLE,
}

/// LDR_DATA_TABLE_ENTRY (first fields; enough to walk InLoadOrderModuleList
/// and get DllBase + BaseDllName).
#[repr(C)]
pub struct LDR_DATA_TABLE_ENTRY {
    pub InLoadOrderLinks: LIST_ENTRY,
    pub InMemoryOrderLinks: LIST_ENTRY,
    pub InInitializationOrderLinks: LIST_ENTRY,
    pub DllBase: PVOID,
    pub EntryPoint: PVOID,
    pub SizeOfImage: ULONG,
    pub FullDllName: UNICODE_STRING,
    pub BaseDllName: UNICODE_STRING,
}

#[repr(C)]
pub struct RTL_CRITICAL_SECTION {
    pub DebugInfo: PVOID,
    pub LockCount: LONG,
    pub RecursionCount: LONG,
    pub OwningThread: HANDLE,
    pub LockSemaphore: HANDLE,
    pub SpinCount: ULONG_PTR,
}

/// TEB (first fields). NtCurrentTeb() = gs:[0x18] (x64).
#[repr(C)]
pub struct TEB {
    pub NtTib: [u8; 0x38],
    pub EnvironmentPointer: PVOID,
    pub ClientId: [u64; 2],
    pub ActiveRpcHandle: PVOID,
    pub ThreadLocalStoragePointer: PVOID,
    pub ProcessEnvironmentBlock: *mut PEB,
    pub LastErrorValue: ULONG,
}

#[inline(always)]
pub fn NtCurrentTeb() -> *mut TEB {
    // x64 TEB Self is at GS:[0x30] (0x18 is SubSystemTib, always 0 --
    // 0x18 is the 32-bit FS offset). setup_teb_peb writes Self at +0x30.
    let teb: *mut TEB;
    unsafe {
        core::arch::asm!("mov {}, gs:[0x30]", out(reg) teb, options(nostack, readonly));
    }
    teb
}

#[inline(always)]
pub fn NtCurrentPeb() -> *mut PEB {
    // x64 PEB pointer is at GS:[0x60] directly (setup_teb_peb writes it
    // at TEB+0x60). Read it from GS so a bad TEB pointer can't fault us.
    let peb: *mut PEB;
    unsafe {
        core::arch::asm!("mov {}, gs:[0x60]", out(reg) peb, options(nostack, readonly));
    }
    peb
}

#[inline(always)]
pub fn get_last_error() -> ULONG {
    let teb = NtCurrentTeb();
    if teb.is_null() {
        return 0;
    }
    unsafe { (*teb).LastErrorValue }
}

#[inline(always)]
pub fn set_last_error(v: ULONG) {
    let teb = NtCurrentTeb();
    if teb.is_null() {
        return;
    }
    unsafe { (*teb).LastErrorValue = v; }
}

/// Case-insensitive ASCII compare (for DLL / export names).
pub fn ascii_ieq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    for i in 0..a.len() {
        let x = a[i];
        let y = b[i];
        let xl = if (b'A'..=b'Z').contains(&x) { x + 32 } else { x };
        let yl = if (b'A'..=b'Z').contains(&y) { y + 32 } else { y };
        if xl != yl {
            return false;
        }
    }
    true
}

pub fn wide_len(s: PCWSTR) -> usize {
    if s.is_null() {
        return 0;
    }
    let mut n = 0usize;
    unsafe {
        while *s.add(n) != 0 {
            n += 1;
        }
    }
    n
}

/// Compare a wide string (len in chars) against an ASCII name, case-insensitive.
pub fn wide_ieq_ascii(w: PCWSTR, len_chars: usize, ascii: &[u8]) -> bool {
    if len_chars != ascii.len() {
        return false;
    }
    unsafe {
        for i in 0..len_chars {
            let wc = *w.add(i);
            let ac = ascii[i];
            let wl = if (0x41..=0x5A).contains(&wc) { wc + 32 } else { wc };
            let al = if (b'A'..=b'Z').contains(&ac) { ac as u16 + 32 } else { ac as u16 };
            if wl != al {
                return false;
            }
        }
    }
    true
}

/// Dummy personality routine. panic=abort never unwinds, but libcore's
/// .xdata references rust_eh_personality, so the linker needs the symbol.
/// Kept alive by -Wl,-u,rust_eh_personality (see .cargo/config.toml).
#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn rust_eh_personality() {}

/// Find a loaded module's base by its file name (case-insensitive ASCII,
/// e.g. b"kernelbase.dll"). Walks the PEB LDR InLoadOrderModuleList.
pub fn find_module_base(name_ascii: &[u8]) -> PVOID {
    let peb = NtCurrentPeb();
    if peb.is_null() {
        return core::ptr::null_mut();
    }
    unsafe {
        let ldr = (*peb).Ldr;
        if ldr.is_null() {
            return core::ptr::null_mut();
        }
        let head = &mut (*ldr).InLoadOrderModuleList as *mut LIST_ENTRY;
        let mut cur = (*head).Flink;
        while cur != head && !cur.is_null() {
            let entry = cur as *mut LDR_DATA_TABLE_ENTRY;
            let nl = (*entry).BaseDllName.Length as usize / 2;
            if nl == name_ascii.len() {
                let mut eq = true;
                for i in 0..nl {
                    let mut a = *(*entry).BaseDllName.Buffer.add(i);
                    let b = name_ascii[i] as u16;
                    if (0x41..=0x5A).contains(&a) {
                        a += 32;
                    }
                    let bl = if (b'A'..=b'Z').contains(&(b as u8)) {
                        b + 32
                    } else {
                        b
                    };
                    if a != bl {
                        eq = false;
                        break;
                    }
                }
                if eq {
                    return (*entry).DllBase;
                }
            }
            cur = (*cur).Flink;
        }
        core::ptr::null_mut()
    }
}

/// Find an export in a loaded module by name. Returns null if not found
/// or if the export is a forwarder string.
pub fn find_export(module_base: PVOID, name_ascii: &[u8]) -> PVOID {
    unsafe {
        let base = module_base as *mut u8;
        if base.is_null() || *(base as *const u16) != 0x5A4D {
            return core::ptr::null_mut();
        }
        let pe = *(base.add(0x3C) as *const u32) as usize;
        if *(base.add(pe) as *const u32) != 0x00004550 {
            return core::ptr::null_mut();
        }
        let opt = base.add(pe + 24);
        if *(opt as *const u16) != 0x20B {
            return core::ptr::null_mut();
        }
        let exp_rva = *(opt.add(112) as *const u32) as usize;
        let exp_size = *(opt.add(116) as *const u32) as usize;
        if exp_rva == 0 {
            return core::ptr::null_mut();
        }
        let exp = base.add(exp_rva);
        let num_names = *(exp.add(24) as *const u32) as usize;
        let addr_names = *(exp.add(32) as *const u32) as usize;
        let addr_ord = *(exp.add(36) as *const u32) as usize;
        let addr_funcs = *(exp.add(28) as *const u32) as usize;
        for i in 0..num_names {
            let name_rva = *(base.add(addr_names + i * 4) as *const u32) as usize;
            let ename = base.add(name_rva);
            let mut j = 0usize;
            while j < name_ascii.len() && *ename.add(j) == name_ascii[j] {
                j += 1;
            }
            if j == name_ascii.len() && *ename.add(j) == 0 {
                let ord = *(base.add(addr_ord + i * 2) as *const u16) as usize;
                let func_rva = *(base.add(addr_funcs + ord * 4) as *const u32) as usize;
                if func_rva >= exp_rva && func_rva < exp_rva + exp_size {
                    return core::ptr::null_mut(); // forwarder
                }
                return (base as u64 + func_rva as u64) as PVOID;
            }
        }
        core::ptr::null_mut()
    }
}
