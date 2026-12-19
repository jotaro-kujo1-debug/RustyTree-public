//! KUSER_SHARED_DATA page (0x7FFE0000) for the orakernel nt-seam.
//!
//! Genuine ntdll syscall stubs read the SystemCall byte at 0x308 before
//! the  instruction (). Without this page
//! mapped, every ntdll call faults before SUD can trap it. Mirrors the
//! C loader  (same field layout and values).

use std::os::raw::{c_int, c_void};

pub const KUSER_ADDR: u64 = 0x7FFE0000;
pub const KUSER_SIZE: usize = 4096;

const MAP_PRIVATE: c_int = 2;
const MAP_ANONYMOUS: c_int = 0x20;
const MAP_FIXED_NOREPLACE: c_int = 0x100000;
const MAP_FAILED: *mut c_void = -1isize as *mut c_void;
const PROT_READ: c_int = 1;
const PROT_WRITE: c_int = 2;
const CLOCK_MONOTONIC: c_int = 1;
const CLOCK_REALTIME: c_int = 0;

#[repr(C)]
struct Timespec {
    tv_sec: i64,
    tv_nsec: i64,
}

extern "C" {
    fn mmap(addr: *mut c_void, length: usize, prot: c_int, flags: c_int, fd: c_int, offset: i64) -> *mut c_void;
    fn clock_gettime(clk_id: c_int, tp: *mut Timespec) -> c_int;
    fn getpid() -> c_int;
}

fn wr_u16(k: *mut u8, off: usize, v: u16) {
    unsafe { std::ptr::write_unaligned(k.add(off) as *mut u16, v) }
}
fn wr_u32(k: *mut u8, off: usize, v: u32) {
    unsafe { std::ptr::write_unaligned(k.add(off) as *mut u32, v) }
}
fn wr_u64(k: *mut u8, off: usize, v: u64) {
    unsafe { std::ptr::write_unaligned(k.add(off) as *mut u64, v) }
}
/// SYSTEM_TIME: LowPart (u32), High1Time (i32), High2Time (i32).
fn wr_systime(k: *mut u8, off: usize, v: u64) {
    wr_u32(k, off, v as u32);
    wr_u32(k, off + 4, (v >> 32) as u32);
    wr_u32(k, off + 8, (v >> 32) as u32);
}

/// Map one page at 0x7FFE0000 and fill the fields genuine ntdll reads.
/// Idempotent: returns Ok if already mapped. SystemCall (0x308) = 0 so
/// stubs take the  path and SUD can trap them.
pub fn map_kuser_shared_data() -> Result<(), String> {
    static mut MAPPED: bool = false;
    unsafe {
        if MAPPED {
            return Ok(());
        }
    }
    let page = unsafe {
        mmap(
            KUSER_ADDR as *mut c_void,
            KUSER_SIZE,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE,
            -1,
            0,
        )
    };
    if page == MAP_FAILED {
        return Err("KUSER: mmap 0x7FFE0000 failed (address already in use?)".to_string());
    }
    let k = page as *mut u8;
    unsafe { std::ptr::write_bytes(k, 0, KUSER_SIZE) };
    let mut mono = Timespec { tv_sec: 0, tv_nsec: 0 };
    let mut real = Timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe {
        clock_gettime(CLOCK_MONOTONIC, &mut mono);
        clock_gettime(CLOCK_REALTIME, &mut real);
    }
    let mono_100ns: u64 = (mono.tv_sec as u64) * 10_000_000 + (mono.tv_nsec as u64) / 100;
    let mono_ms: u64 = (mono.tv_sec as u64) * 1000 + (mono.tv_nsec as u64) / 1_000_000;
    let filetime: u64 =
        ((real.tv_sec as u64) + 11644473600) * 10_000_000 + (real.tv_nsec as u64) / 100;
    // 0x000 TickCountLowDeprecated, 0x004 TickCountMultiplier (1678).
    wr_u32(k, 0x000, (mono_ms & 0xFFFF_FFFF) as u32);
    wr_u32(k, 0x004, 1678);
    // 0x008 InterruptTime, 0x014 SystemTime.
    wr_systime(k, 0x008, mono_100ns);
    wr_systime(k, 0x014, filetime);
    // 0x030 NtSystemRoot = L"C:\Windows".
    let root: [u16; 11] = [0x43, 0x3A, 0x5C, 0x57, 0x69, 0x6E, 0x64, 0x6F, 0x77, 0x73, 0];
    for (i, u) in root.iter().enumerate() {
        wr_u16(k, 0x030 + i * 2, *u);
    }
    // 0x308 SystemCall = 0 — the critical byte.
    wr_u32(k, 0x308, 0);
    // 0x320 TickCount (ms since boot), 0x328 Cookie.
    wr_u64(k, 0x320, mono_ms);
    let pid = unsafe { getpid() } as u32;
    wr_u32(k, 0x328, 0xA5A5_5A5A ^ pid ^ (mono.tv_nsec as u32));
    unsafe {
        MAPPED = true;
    }
    Ok(())
}
