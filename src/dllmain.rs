//! Call DLL entry points (DllMain) with the Windows x64 ABI.
//!
//! DllMains run after SUD is armed, so their NT syscalls trap to the
//! dispatcher. Each is called as DllMain(hinstDLL, DLL_PROCESS_ATTACH=1,
//! NULL). The call uses a small assembly stub (global_asm!) that sets
//! RCX/RDX/R8 per the Windows x64 convention, with a 176-byte stack
//! frame (128 red-zone clearance + 32 shadow space + 16 alignment) so
//! the callee never touches the caller stack below the frame.
//!
//! Return values: ntdll entry returns NTSTATUS (0 = success); every
//! other DLL returns BOOL (nonzero = success). ntdll entry is the
//! loader init itself, not a DllMain, so it is skipped in v1.

use crate::pe::LoadedModule;
use crate::teb::init_user32_client_state;
use std::arch::global_asm;

global_asm!(
    ".text",
    ".globl call_dllmain_asm",
    ".type call_dllmain_asm, @function",
    "call_dllmain_asm:",
    "push rbp",
    "mov rbp, rsp",
    "sub rsp, 176",
    "mov rcx, rsi",
    "mov edx, 1",
    "xor r8d, r8d",
    "call rdi",
    "add rsp, 176",
    "pop rbp",
    "ret",
);

global_asm!(
    ".text",
    ".globl call_win64_6_asm",
    ".type call_win64_6_asm, @function",
    "call_win64_6_asm:",
    "push rbp",
    "mov rbp, rsp",
    "sub rsp, 176",
    "mov rax, rdi",
    "mov r10, r9",
    "mov r11, [rbp+16]",
    "mov r9, r8",
    "mov r8, rcx",
    "mov rcx, rsi",
    "mov [rsp+32], r10",
    "mov [rsp+40], r11",
    "call rax",
    "add rsp, 176",
    "pop rbp",
    "ret",
);

extern "C" {
    fn call_dllmain_asm(dllmain: u64, hinst: u64) -> u32;
    fn call_win64_6_asm(func: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: u64) -> u64;
}

/// Call a Windows x64 function with 6 arguments (RCX/RDX/R8/R9 +
/// stack args at [RSP+32]/[RSP+40]). Returns the raw RAX result.
/// System V entry: RDI=func, RSI=a1, RDX=a2, RCX=a3, R8=a4, R9=a5,
/// stack=a6. The stub remaps them to the Windows convention.
pub unsafe fn call_win64_6(func: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: u64) -> u64 {
    unsafe { call_win64_6_asm(func, a1, a2, a3, a4, a5, a6) }
}

/// Call one DllMain. Returns the raw EAX result.
pub unsafe fn call_dllmain(dllmain: u64, hinst: u64) -> u32 {
    unsafe { call_dllmain_asm(dllmain, hinst) }
}

/// Call the DllMains of `modules` (already in dependency-first order).
/// Skips modules with no entry point, and skips ntdll (its entry is the
/// loader init, not a DllMain). A FALSE return aborts the load.
pub fn call_dllmains(modules: &[LoadedModule]) -> Result<(), String> {
    for m in modules {
        if m.entry == 0 || m.entry == m.base {
            eprintln!("nanokrnl: DllMain {}: no entry point, skipped", m.name);
            continue;
        }
        if m.name == "ntdll.dll" {
            eprintln!("nanokrnl: DllMain ntdll.dll: entry is loader init, skipped in v1");
            continue;
        }
        eprintln!("nanokrnl: calling DllMain {} at {:#x}", m.name, m.entry);
        crate::learning::begin_dllmain(m.base);
        let ret = unsafe { call_dllmain(m.entry, m.base) };
        eprintln!("nanokrnl: DllMain {} returned {:#x}", m.name, ret);
        crate::learning::record_dllmain(&m.name, m.base, m.entry, ret);
        if ret == 0 {
            return Err(format!("DllMain {} returned FALSE", m.name));
        }
        // user32's own DllMain clears its win32k client-state pointer
        // (RVA 0xb4088; its init expects NtUserInitialize to set it,
        // which our dispatcher does not implement), so re-prime it
        // here before the later DLLs (comctl32) call user32 helpers
        // that dereference it. See teb.rs.
        if m.name.eq_ignore_ascii_case("user32.dll") {
            init_user32_client_state(m.base)?;
            eprintln!("nanokrnl: user32 client state re-primed after DllMain");
        }
    }
    Ok(())
}
