//! SIGSEGV handler emulating `mov %cr8,%reg` (inlined KeGetCurrentIrql).
//!
//! dxgkrnl reads CR8 (current IRQL) with `mov %cr8,%reg` — a privileged
//! instruction in userspace, delivered as SIGSEGV. The harness runs
//! everything at PASSIVE_LEVEL, so the correct answer is always IRQL 0.
//! This handler decodes the faulting instruction at RIP and, ONLY for the
//! exact `44/45 0F 20 C0–C7` pattern inside the loaded dxgkrnl image,
//! writes 0 into the destination register and advances RIP by 4.
//!
//! Any other SIGSEGV is NOT swallowed: the handler writes a one-line
//! diagnostic to stderr, restores the default disposition, unblocks
//! SIGSEGV, and re-raises it so the process dies with the real fault.
//! The handler is deliberately narrow — masking a genuine fault would
//! hide the next bug.
//!
//! Signal-safety: the handler uses only raw reads, lock-free atomics, and
//! raw syscalls (write/sigaction/sigprocmask/raise). No allocation, no
//! locking, no Rust formatting.

use std::os::raw::{c_int, c_ulong, c_void};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::sud::{
    SigAction, SigInfo, UContext, SA_SIGINFO, REG_R8, REG_R9, REG_R10, REG_R11, REG_RAX,
    REG_RCX, REG_RDX, REG_RIP, REG_RSP,
};

// gregs indices not exported by sud.rs (x86-64 glibc, sys/ucontext.h —
// verified against /usr/include/sys/ucontext.h on the host).
const REG_R12: usize = 4;
const REG_R13: usize = 5;
const REG_R14: usize = 6;
const REG_R15: usize = 7;
const REG_RDI: usize = 8;
const REG_RSI: usize = 9;
const REG_RBP: usize = 10;
const REG_RBX: usize = 11;

const SIGSEGV: c_int = 11;
const SIG_UNBLOCK: c_int = 1;

extern "C" {
    fn sigaction(signum: c_int, act: *const SigAction, oldact: *mut SigAction) -> c_int;
    fn sigprocmask(how: c_int, set: *const c_ulong, oldset: *mut c_ulong) -> c_int;
    fn raise(sig: c_int) -> c_int;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    fn __errno_location() -> *mut c_int;
}

fn errno() -> i32 {
    unsafe { *__errno_location() }
}

/// dxgkrnl image span the handler is allowed to emulate inside
/// ([base, base+size)). Set by install_cr8_handler; 0/0 = not set.
static IMAGE_BASE: AtomicU64 = AtomicU64::new(0);
static IMAGE_SIZE: AtomicU64 = AtomicU64::new(0);

/// Number of CR8 reads emulated so far (signal-safe counter).
static CR8_EMULATED: AtomicU64 = AtomicU64::new(0);

/// First distinct faulting RIPs emulated (best-effort diagnostics).
static CR8_SITES: [AtomicU64; 16] = [
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];

pub fn cr8_emulated_count() -> u64 {
    CR8_EMULATED.load(Ordering::Relaxed)
}

pub fn cr8_first_sites() -> Vec<u64> {
    CR8_SITES
        .iter()
        .map(|s| s.load(Ordering::Relaxed))
        .filter(|&v| v != 0)
        .collect()
}

fn record_site(rip: u64) {
    for slot in CR8_SITES.iter() {
        if slot.load(Ordering::Relaxed) == rip {
            return;
        }
    }
    for slot in CR8_SITES.iter() {
        if slot
            .compare_exchange(0, rip, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        {
            return;
        }
    }
}

/// Decode `mov %cr8,%reg` (opcode 0F 20 /r, REX.R=1 for CR8).
/// Returns the gregs index of the destination register, or None.
/// Exact pattern only: REX 44/45, 0F 20, ModRM C0–C7 (mod=11, reg=000).
fn decode_cr8(bytes: &[u8; 4]) -> Option<usize> {
    if bytes[0] != 0x44 && bytes[0] != 0x45 {
        return None;
    }
    if bytes[1] != 0x0F || bytes[2] != 0x20 {
        return None;
    }
    if !(0xC0..=0xC7).contains(&bytes[3]) {
        return None;
    }
    let rm = (bytes[3] & 0x07) as usize;
    let bank = if bytes[0] == 0x45 { 8 } else { 0 };
    Some(match rm + bank {
        0 => REG_RAX,
        1 => REG_RCX,
        2 => REG_RDX,
        3 => REG_RBX,
        4 => REG_RSP,
        5 => REG_RBP,
        6 => REG_RSI,
        7 => REG_RDI,
        8 => REG_R8,
        9 => REG_R9,
        10 => REG_R10,
        11 => REG_R11,
        12 => REG_R12,
        13 => REG_R13,
        14 => REG_R14,
        15 => REG_R15,
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// KUSER_SHARED_DATA kernel-mode alias (0xFFFFF78000000000).
//
// Genuine kernel code (dxgkrnl AddDevice) reads KUSER_SHARED_DATA fields
// via the kernel address 0xFFFFF78000000000 — e.g. TickCount at +0x320.
// Linux user-space cannot mmap that address (kernel half), so the read
// faults with SIGSEGV. Emulate it here by aliasing the kernel address
// range to the values the user-mode page (0x7FFE0000, kuser.rs) holds:
// TickCount (+0x320) is ms since boot (CLOCK_MONOTONIC); SystemCall
// (+0x308) is 0; every other field reads as 0. Stores are ignored
// (KUSER_SHARED_DATA is read-only in Windows). Only the plain MOV
// load/store forms are emulated; anything else is a genuine fault.
// ---------------------------------------------------------------------------
const KUSER_KERNEL_BASE: u64 = 0xFFFFF78000000000;
const KUSER_KERNEL_SIZE: u64 = 0x1000;
const KUSER_TICKCOUNT_OFF: u64 = 0x320;
const CLOCK_MONOTONIC: c_int = 1;

/// Number of KUSER kernel-alias accesses emulated so far.
static KUSER_EMULATED: AtomicU64 = AtomicU64::new(0);

pub fn kuser_emulated_count() -> u64 {
    KUSER_EMULATED.load(Ordering::Relaxed)
}

#[repr(C)]
struct KuserTimespec {
    tv_sec: i64,
    tv_nsec: i64,
}

extern "C" {
    fn clock_gettime(clk_id: c_int, tp: *mut KuserTimespec) -> c_int;
}

/// Value of the KUSER_SHARED_DATA field at `off` (kernel alias).
/// TickCount (+0x320) is live ms since boot; everything else reads 0.
fn kuser_value(off: u64) -> u64 {
    if off == KUSER_TICKCOUNT_OFF {
        let mut ts = KuserTimespec { tv_sec: 0, tv_nsec: 0 };
        let rc = unsafe { clock_gettime(CLOCK_MONOTONIC, &mut ts as *mut KuserTimespec) };
        if rc == 0 {
            return (ts.tv_sec as u64) * 1000 + (ts.tv_nsec as u64) / 1_000_000;
        }
        return 0;
    }
    0
}

/// Map an x86 register number (0=RAX .. 15=R15) to a gregs index.
fn reg_to_gregs(reg: usize) -> Option<usize> {
    Some(match reg {
        0 => REG_RAX,
        1 => REG_RCX,
        2 => REG_RDX,
        3 => REG_RBX,
        4 => REG_RSP,
        5 => REG_RBP,
        6 => REG_RSI,
        7 => REG_RDI,
        8 => REG_R8,
        9 => REG_R9,
        10 => REG_R10,
        11 => REG_R11,
        12 => REG_R12,
        13 => REG_R13,
        14 => REG_R14,
        15 => REG_R15,
        _ => return None,
    })
}

/// Decode a MOV load/store to/from memory. Returns
/// (is_load, size_bytes, reg_gregs_index, instr_len), or None.
/// Handles REX.W? 8B/89/8A/88 with a ModRM memory operand (mod 00/01/10).
/// The effective address is NOT decoded here — the kernel already computed
/// it (si_addr); only the register, size, direction and length are needed.
fn decode_kuser_mov(bytes: &[u8]) -> Option<(bool, usize, usize, usize)> {
    let mut i = 0;
    let mut rex_w = false;
    let mut rex_r = false;
    if i < bytes.len() && (0x40..=0x4F).contains(&bytes[i]) {
        let rex = bytes[i];
        rex_w = rex & 0x08 != 0;
        rex_r = rex & 0x04 != 0;
        i += 1;
    }
    if i >= bytes.len() {
        return None;
    }
    let opcode = bytes[i];
    let (is_load, size) = match opcode {
        0x8B => (true, if rex_w { 8 } else { 4 }),
        0x89 => (false, if rex_w { 8 } else { 4 }),
        0x8A => (true, 1),
        0x88 => (false, 1),
        _ => return None,
    };
    i += 1;
    if i >= bytes.len() {
        return None;
    }
    let modrm = bytes[i];
    i += 1;
    let md = (modrm >> 6) & 3;
    let reg = ((modrm >> 3) & 7) as usize | if rex_r { 8 } else { 0 };
    let rm = modrm & 7;
    if md == 3 {
        return None; // register operand, not memory
    }
    // Instruction length: REX? + opcode + ModRM + SIB? + disp?
    let mut len = i;
    if rm == 4 {
        // SIB byte.
        if i >= bytes.len() {
            return None;
        }
        let sib = bytes[i];
        len += 1;
        i += 1;
        let _ = i;
        if md == 0 && (sib & 7) == 5 {
            len += 4; // disp32, no base register
        }
    }
    match md {
        0 => {
            if rm == 5 {
                len += 4; // RIP-relative disp32
            }
        }
        1 => len += 1, // disp8
        2 => len += 4, // disp32
        _ => {}
    }
    if len > bytes.len() {
        return None;
    }
    let reg_idx = reg_to_gregs(reg)?;
    Some((is_load, size, reg_idx, len))
}

fn write_stderr(bytes: &[u8]) {
    unsafe {
        let _ = write(2, bytes.as_ptr() as *const c_void, bytes.len());
    }
}

/// Write `v` as 16 lowercase hex digits into `out`.
fn hex16(v: u64, out: &mut [u8; 16]) {
    for i in 0..16 {
        let nib = ((v >> ((15 - i) * 4)) & 0xF) as u8;
        out[i] = if nib < 10 { b'0' + nib } else { b'a' + nib - 10 };
    }
}

/// Write `v` as decimal into `buf` at `n`; returns the new length.
fn dec_u64(v: u64, buf: &mut [u8], mut n: usize) -> usize {
    let mut tmp = [0u8; 20];
    let mut t = 0;
    let mut v = v;
    if v == 0 {
        tmp[t] = b'0';
        t += 1;
    }
    while v > 0 {
        tmp[t] = b'0' + (v % 10) as u8;
        t += 1;
        v /= 10;
    }
    while t > 0 {
        t -= 1;
        buf[n] = tmp[t];
        n += 1;
    }
    n
}

/// A SIGSEGV that is NOT an exact `mov %cr8,%reg` inside the image:
/// print a one-line diagnostic (fault RIP, si_code, fault address, and
/// how many CR8 reads were emulated before it), restore the default
/// disposition, unblock SIGSEGV, and re-raise so the process dies with
/// the real fault. Never returns.
fn genuine_fault(rip: u64, si_code: i32, si_addr: u64) -> ! {
    let mut buf = [0u8; 192];
    let mut n = 0;
    let pre = b"cr8: genuine SIGSEGV, not a CR8 read, rip=0x";
    buf[n..n + pre.len()].copy_from_slice(pre);
    n += pre.len();
    let mut hex = [0u8; 16];
    hex16(rip, &mut hex);
    buf[n..n + 16].copy_from_slice(&hex);
    n += 16;
    let mid = b" si_code=0x";
    buf[n..n + mid.len()].copy_from_slice(mid);
    n += mid.len();
    hex16(si_code as u32 as u64, &mut hex);
    buf[n..n + 8].copy_from_slice(&hex[8..16]);
    n += 8;
    let mid2 = b" si_addr=0x";
    buf[n..n + mid2.len()].copy_from_slice(mid2);
    n += mid2.len();
    hex16(si_addr, &mut hex);
    buf[n..n + 16].copy_from_slice(&hex);
    n += 16;
    let mid3 = b" emulated=";
    buf[n..n + mid3.len()].copy_from_slice(mid3);
    n += mid3.len();
    n = dec_u64(CR8_EMULATED.load(Ordering::Relaxed), &mut buf, n);
    buf[n] = b'\n';
    n += 1;
    write_stderr(&buf[..n]);
    // Restore the default disposition, then unblock SIGSEGV (it is
    // blocked while this handler runs) so the re-raise is delivered
    // immediately and the process dies by SIGSEGV, not by abort().
    let mut act: SigAction = unsafe { std::mem::zeroed() };
    act.sa_handler = 0; // SIG_DFL
    act.sa_flags = 0;
    unsafe {
        sigaction(SIGSEGV, &act, std::ptr::null_mut());
        let mut set: [c_ulong; 16] = [0; 16];
        set[0] = 1 << (SIGSEGV - 1);
        sigprocmask(SIG_UNBLOCK, set.as_ptr(), std::ptr::null_mut());
        raise(SIGSEGV);
    }
    // raise() with the default disposition terminates the process; this
    // is only reached if it somehow returns.
    std::process::abort();
}

/// SIGSEGV handler (SA_SIGINFO). Emulates `mov %cr8,%reg` with IRQL 0;
/// re-raises anything else. Must not panic and must not allocate.
extern "C" fn cr8_handler(_sig: c_int, info: *mut SigInfo, uctx: *mut c_void) {
    let si_code = unsafe { (*info).si_code };
    // siginfo_t: si_signo(0), si_errno(4), si_code(8), then _sifields —
    // for SIGSEGV the first field is si_addr (offset 16).
    let si_addr = unsafe { std::ptr::read_unaligned((info as *const u8).add(16) as *const u64) };
    let ctx = uctx as *mut UContext;
    unsafe {
        let gregs = &mut (*ctx).uc_mcontext.gregs;
        let rip = gregs[REG_RIP] as u64;
        let base = IMAGE_BASE.load(Ordering::Relaxed);
        let size = IMAGE_SIZE.load(Ordering::Relaxed);
        // KUSER_SHARED_DATA kernel alias: genuine kernel code reads
        // TickCount etc. via 0xFFFFF78000000000. Emulate the MOV by
        // aliasing it to the KUSER values (TickCount live, rest 0).
        if si_addr >= KUSER_KERNEL_BASE && si_addr < KUSER_KERNEL_BASE + KUSER_KERNEL_SIZE {
            if rip >= base && rip.checked_add(8).map_or(false, |end| end <= base + size) {
                let bytes = std::ptr::read_unaligned(rip as *const [u8; 8]);
                if let Some((is_load, sz, reg_idx, len)) = decode_kuser_mov(&bytes) {
                    let off = si_addr - KUSER_KERNEL_BASE;
                    if is_load {
                        let v = kuser_value(off);
                        let val = match sz {
                            8 => v,
                            4 => v & 0xFFFF_FFFF,
                            1 => v & 0xFF,
                            _ => 0,
                        };
                        gregs[reg_idx] = val as i64;
                    }
                    // Store to KUSER: ignored (read-only in Windows).
                    gregs[REG_RIP] = (rip + len as u64) as i64;
                    KUSER_EMULATED.fetch_add(1, Ordering::Relaxed);
                    return;
                }
            }
            genuine_fault(rip, si_code, si_addr);
        }
        // Only emulate inside the dxgkrnl image (and only if all 4 bytes
        // are within it — never read past the mapped span).
        if rip < base || rip.checked_add(4).map_or(true, |end| end > base + size) {
            genuine_fault(rip, si_code, si_addr);
        }
        let bytes = std::ptr::read_unaligned(rip as *const [u8; 4]);
        match decode_cr8(&bytes) {
            Some(idx) => {
                gregs[idx] = 0; // fake IRQL 0 (PASSIVE_LEVEL)
                gregs[REG_RIP] = (rip + 4) as i64;
                CR8_EMULATED.fetch_add(1, Ordering::Relaxed);
                record_site(rip);
            }
            None => genuine_fault(rip, si_code, si_addr),
        }
    }
}

/// Install the CR8-emulation SIGSEGV handler for the dxgkrnl image
/// span [image_base, image_base+image_size). Call before DriverEntry.
/// Independent of the SIGSYS handler SUD uses (different signal).
pub fn install_cr8_handler(image_base: u64, image_size: u64) -> Result<(), i32> {
    IMAGE_BASE.store(image_base, Ordering::Relaxed);
    IMAGE_SIZE.store(image_size, Ordering::Relaxed);
    let mut act: SigAction = unsafe { std::mem::zeroed() };
    act.sa_handler = cr8_handler as *const () as usize;
    act.sa_flags = SA_SIGINFO;
    let rc = unsafe { sigaction(SIGSEGV, &act, std::ptr::null_mut()) };
    if rc != 0 {
        return Err(errno());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_cr8_rex44() {
        assert_eq!(decode_cr8(&[0x44, 0x0F, 0x20, 0xC0]), Some(REG_RAX));
        assert_eq!(decode_cr8(&[0x44, 0x0F, 0x20, 0xC1]), Some(REG_RCX));
        assert_eq!(decode_cr8(&[0x44, 0x0F, 0x20, 0xC2]), Some(REG_RDX));
        assert_eq!(decode_cr8(&[0x44, 0x0F, 0x20, 0xC3]), Some(REG_RBX));
        assert_eq!(decode_cr8(&[0x44, 0x0F, 0x20, 0xC4]), Some(REG_RSP));
        assert_eq!(decode_cr8(&[0x44, 0x0F, 0x20, 0xC5]), Some(REG_RBP));
        assert_eq!(decode_cr8(&[0x44, 0x0F, 0x20, 0xC6]), Some(REG_RSI));
        assert_eq!(decode_cr8(&[0x44, 0x0F, 0x20, 0xC7]), Some(REG_RDI));
    }

    #[test]
    fn decode_cr8_rex45() {
        assert_eq!(decode_cr8(&[0x45, 0x0F, 0x20, 0xC0]), Some(REG_R8));
        assert_eq!(decode_cr8(&[0x45, 0x0F, 0x20, 0xC7]), Some(REG_R15));
        assert_eq!(decode_cr8(&[0x45, 0x0F, 0x20, 0xC3]), Some(REG_R11));
    }

    #[test]
    fn decode_cr8_rejects() {
        // Wrong direction (mov TO a control register).
        assert_eq!(decode_cr8(&[0x44, 0x0F, 0x22, 0xC0]), None);
        // reg != 000 (not CR8).
        assert_eq!(decode_cr8(&[0x44, 0x0F, 0x20, 0xC8]), None);
        assert_eq!(decode_cr8(&[0x44, 0x0F, 0x20, 0xF8]), None);
        // mod != 11 (memory operand, not a register move).
        assert_eq!(decode_cr8(&[0x44, 0x0F, 0x20, 0x00]), None);
        // No REX.R (CR0, not CR8).
        assert_eq!(decode_cr8(&[0x40, 0x0F, 0x20, 0xC0]), None);
        // Different opcode entirely.
        assert_eq!(decode_cr8(&[0x44, 0x0F, 0x21, 0xC0]), None);
        assert_eq!(decode_cr8(&[0x48, 0x89, 0xC0, 0x90]), None);
    }
}
