//! sud-test — proves the SUD arming module works with a real run.
//!
//! Arms SUD, then issues NT syscalls from the blocked stub page and checks
//! the handler answers them. No mocks: real prctl, real SIGSYS, real handler.
//!
//! Exit 0 = all tests PASS. Exit 1 = any FAIL.

use orakernel::sud::*;
use std::os::unix::io::FromRawFd;
use std::time::Instant;

/// NT stub: (syscall_number, arg1, arg2, arg3, arg4) -> NTSTATUS.
type NtStub = unsafe extern "C" fn(u64, u64, u64, u64, u64) -> u64;

fn kernel_release() -> String {
    std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "unknown".to_string())
}

fn main() {
    let mut failures = 0;
    println!("[sud-test] kernel: {}", kernel_release());
    println!("[sud-test] arch: x86_64");

    // Arm SUD.
    let trusted = match arm_sud() {
        Ok(t) => {
            println!(
                "[sud-test] SUD armed, trusted range {:#x}..{:#x} ({} bytes)",
                t.0,
                t.1,
                t.1 - t.0
            );
            t
        }
        Err(e) => {
            println!("[sud-test] can't: prctl failed, errno={}", e);
            std::process::exit(1);
        }
    };

    // Blocked stub page (outside the trusted range).
    let stub_addr = match alloc_blocked_stub(trusted) {
        Ok(a) => {
            println!("[sud-test] blocked stub at {:#x}", a as u64);
            a
        }
        Err(e) => {
            println!("[sud-test] can't: stub alloc failed {}", e);
            let _ = disarm_sud();
            std::process::exit(1);
        }
    };
    let stub: NtStub = unsafe { std::mem::transmute(stub_addr) };

    // Sanity: native syscalls still work while SUD is armed.
    let now = std::time::SystemTime::now();
    println!("[sud-test] native clock works while armed: {:?}", now);

    // Test 1 — NtQuerySystemTime (0x5A), twice, increasing FILETIME.
    let mut ft1: u64 = 0;
    let mut ft2: u64 = 0;
    let calls_before = handler_calls();
    let r1 = unsafe { stub(NT_QUERY_SYSTEM_TIME, &mut ft1 as *mut u64 as u64, 0, 0, 0) };
    let r2 = unsafe { stub(NT_QUERY_SYSTEM_TIME, &mut ft2 as *mut u64 as u64, 0, 0, 0) };
    let t1ok = r1 == STATUS_SUCCESS
        && r2 == STATUS_SUCCESS
        && ft1 > 133_000_000_000_000_000
        && ft1 < 136_000_000_000_000_000
        && ft2 > ft1
        && handler_calls() == calls_before + 2;
    println!(
        "[sud-test] test1 NtQuerySystemTime: ret={:#x}/{:#x} ft1={} ft2={} handler_calls={} -> {}",
        r1,
        r2,
        ft1,
        ft2,
        handler_calls(),
        if t1ok { "PASS" } else { "FAIL" }
    );
    if !t1ok {
        failures += 1;
    }

    // Test 2 — NtDelayExecution (0x34), 10 ms relative.
    let interval: i64 = -100_000; // -10 ms in 100ns units
    let start = Instant::now();
    let r = unsafe { stub(NT_DELAY_EXECUTION, 0, &interval as *const i64 as u64, 0, 0) };
    let elapsed = start.elapsed();
    let t2ok = r == STATUS_SUCCESS && elapsed.as_millis() >= 9;
    println!(
        "[sud-test] test2 NtDelayExecution: ret={:#x} elapsed={:?} -> {}",
        r,
        elapsed,
        if t2ok { "PASS" } else { "FAIL" }
    );
    if !t2ok {
        failures += 1;
    }

    // Test 3 — unknown syscall number must NOT fake success.
    let r = unsafe { stub(0x200, 0, 0, 0, 0) };
    let t3ok = r == STATUS_NOT_IMPLEMENTED;
    println!(
        "[sud-test] test3 unknown 0x200: ret={:#x} -> {}",
        r,
        if t3ok { "PASS" } else { "FAIL" }
    );
    if !t3ok {
        failures += 1;
    }

    // Test 4 — NtCreateFile (0x55) -> host openat2, file must exist on disk.
    let test_path = "/tmp/orakernel-sud-test.txt";
    let _ = std::fs::remove_file(test_path);
    let path_u16: Vec<u16> = test_path.encode_utf16().collect();
    let us = UnicodeString {
        length: (path_u16.len() * 2) as u16,
        maximum_length: (path_u16.len() * 2) as u16,
        buffer: path_u16.as_ptr() as *mut u16,
    };
    let obj = ObjectAttributes {
        length: 48,
        root_directory: 0,
        object_name: &us as *const UnicodeString as *mut UnicodeString,
        attributes: 0,
        security_descriptor: std::ptr::null_mut(),
        security_qos: std::ptr::null_mut(),
    };
    let mut handle: u64 = 0;
    let mut io_status: [u64; 2] = [0; 2];
    let r = unsafe {
        stub(
            NT_CREATE_FILE,
            &mut handle as *mut u64 as u64,
            0xC000_0000, // GENERIC_READ | GENERIC_WRITE
            &obj as *const ObjectAttributes as u64,
            &mut io_status as *mut [u64; 2] as *mut u64 as u64,
        )
    };
    let exists = std::fs::metadata(test_path).is_ok();
    let t4ok = r == STATUS_SUCCESS && handle != 0 && exists;
    println!(
        "[sud-test] test4 NtCreateFile: ret={:#x} handle={} exists={} -> {}",
        r,
        handle,
        exists,
        if t4ok { "PASS" } else { "FAIL" }
    );
    if !t4ok {
        failures += 1;
    }
    if handle != 0 && handle < 0x10000 {
        let f = unsafe { std::fs::File::from_raw_fd(handle as i32) };
        drop(f);
    }
    let _ = std::fs::remove_file(test_path);

    // Test 5 — NtAllocateVirtualMemory (0x18), real NT ABI.
    // arg1 = ProcessHandle (-1), arg2 = *BaseAddress, arg3 = ZeroBits,
    // arg4 = *RegionSize. arg5/arg6 (AllocationType/Protect) are on the
    // stack and ignored by the handler. Must return STATUS_SUCCESS and
    // a writable base.
    let mut base: u64 = 0;
    let mut size: u64 = 0x10000;
    let r = unsafe {
        stub(
            NT_ALLOCATE_VIRTUAL_MEMORY,
            u64::MAX, // ProcessHandle = -1 (current)
            &mut base as *mut u64 as u64,
            0,
            &mut size as *mut u64 as u64,
        )
    };
    let t5ok = r == STATUS_SUCCESS && base != 0 && size == 0x10000;
    println!(
        "[sud-test] test5 NtAllocateVirtualMemory: ret={:#x} base={:#x} size={:#x} -> {}",
        r,
        base,
        size,
        if t5ok { "PASS" } else { "FAIL" }
    );
    if t5ok {
        unsafe { std::ptr::write_volatile(base as *mut u64, 0xdeadbeef) };
        let v = unsafe { std::ptr::read_volatile(base as *const u64) };
        println!("[sud-test] test5 write/read back: {:#x}", v);
        if v != 0xdeadbeef {
            failures += 1;
        }
    }
    if !t5ok {
        failures += 1;
    }

    // Disarm.
    let _ = disarm_sud();
    println!("[sud-test] SUD disarmed, handler_calls total: {}", handler_calls());
    if failures == 0 {
        println!("[sud-test] RESULT: PASS");
    } else {
        println!("[sud-test] RESULT: FAIL ({} failures)", failures);
        std::process::exit(1);
    }
}
