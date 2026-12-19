//! ksecdd-test — gate test for the ksecdd.sys stub.
//!
//! Gate 1: \Device\KsecDD registers on the IRP/device-object core, the
//! \Driver\ksecdd driver object exists, open-by-name resolves to the
//! same object, and IRP_MJ_CREATE / IRP_MJ_DEVICE_CONTROL run the
//! ksecdd dispatch and complete with SUCCESS.
//! Gate 2: the KsecDD* export surface — valid buffers succeed, invalid
//! buffers (null, zero length, over the 64 KiB cap, declared ALPC length
//! past the buffer) are rejected without touching the memory; the fixed
//! token validates and a wrong token is denied.
//! Gate 3: the lsass tripwire through the dispatcher —
//! sud::open_device_file (the NtCreateFile \Device\ path) opens
//! \Device\KsecDD and returns an ob handle, a missing device returns
//! STATUS_OBJECT_NAME_NOT_FOUND, the path resolves case-insensitively,
//! and the permanent device still resolves after the last handle closes.
//!
//! Exit 0 = all tests PASS. Exit 1 = any FAIL.

use std::sync::Arc;

use orakernel::io::*;
use orakernel::ksecdd::*;
use orakernel::ob::*;
use orakernel::sud::*;

fn check(ok: bool, label: &str, failures: &mut i32) {
    println!("[ksecdd-test] {} -> {}", label, if ok { "PASS" } else { "FAIL" });
    if !ok {
        *failures += 1;
    }
}

fn main() {
    let mut failures = 0;

    // Gate 1 — register the device in the dispatcher's (global) object
    // manager, like the real boot does.
    let dev = match init_ksecdd_global() {
        Ok(d) => d,
        Err(s) => {
            println!("[ksecdd-test] gate1 init_ksecdd_global: FAIL status={:#x}", s);
            std::process::exit(1);
        }
    };
    check(dev.ty == ObjectType::Device, "gate1 device type", &mut failures);
    check(
        dev.name
            .as_deref()
            .map(|n| n.ends_with("KsecDD"))
            .unwrap_or(false),
        "gate1 device name",
        &mut failures,
    );
    // The driver object was created once for the device.
    let drv = manager().lock().unwrap().open_by_name("\\\\Driver\\\\ksecdd");
    check(
        matches!(&drv, Ok((_, o)) if o.ty == ObjectType::Driver),
        "gate1 driver object exists",
        &mut failures,
    );
    if let Ok((h, obj)) = drv {
        let _ = manager().lock().unwrap().close_handle(h);
        drop(obj);
    }
    // The device resolves by name to the same object.
    let open = manager()
        .lock()
        .unwrap()
        .open_by_name(KSEC_DD_DEVICE_PATH);
    check(
        matches!(&open, Ok((_, o)) if Arc::ptr_eq(o, &dev)),
        "gate1 open by name is the same object",
        &mut failures,
    );
    let h_dev = match open {
        Ok((h, obj)) => {
            drop(obj);
            h
        }
        Err(_) => 0,
    };
    // IRP_MJ_CREATE runs the ksecdd dispatch and completes SUCCESS.
    let mut io = IoManager::new();
    let mut irp = Irp::allocate(1, IRP_MJ_CREATE, 0);
    let s = {
        let mut mgr = manager().lock().unwrap();
        io.call_driver(&mut mgr, &dev, &mut irp)
    };
    check(s == STATUS_SUCCESS, "gate1 CREATE IRP returns SUCCESS", &mut failures);
    check(irp.completed, "gate1 CREATE IRP completed", &mut failures);
    check(
        irp.trace
            .iter()
            .any(|t| t.ends_with("KsecDD dispatch major=0x00 minor=0x00")),
        "gate1 CREATE ran the ksecdd dispatch",
        &mut failures,
    );
    drop(irp);
    // IRP_MJ_DEVICE_CONTROL accepts a control code.
    let mut cirp = Irp::allocate(1, IRP_MJ_DEVICE_CONTROL, 0);
    cirp.parameters = IrpParameters::DeviceControl { code: 0x222000 };
    let s = {
        let mut mgr = manager().lock().unwrap();
        io.call_driver(&mut mgr, &dev, &mut cirp)
    };
    check(
        s == STATUS_SUCCESS,
        "gate1 DEVICE_CONTROL returns SUCCESS",
        &mut failures,
    );
    check(cirp.completed, "gate1 DEVICE_CONTROL completed", &mut failures);
    drop(cirp);
    if h_dev != 0 {
        let _ = manager().lock().unwrap().close_handle(h_dev);
    }

    // Gate 2 — the KsecDD* export surface.
    let hello = b"hello";
    check(
        ksecdd_validate_buffer(hello.as_ptr(), 5) == STATUS_SUCCESS,
        "gate2 validate valid buffer",
        &mut failures,
    );
    check(
        ksecdd_validate_buffer(std::ptr::null(), 5) == STATUS_INVALID_PARAMETER,
        "gate2 validate null buffer rejected",
        &mut failures,
    );
    check(
        ksecdd_validate_buffer(hello.as_ptr(), 0) == STATUS_INVALID_PARAMETER,
        "gate2 validate zero length rejected",
        &mut failures,
    );
    check(
        ksecdd_validate_buffer(hello.as_ptr(), KSEC_DD_MAX_BUFFER + 1) == STATUS_INVALID_PARAMETER,
        "gate2 validate over cap rejected",
        &mut failures,
    );
    let src = [1u8, 2, 3, 4, 5, 6, 7, 8];
    let mut dst = [0u8; 8];
    check(
        ksecdd_copy_buffer(dst.as_mut_ptr(), src.as_ptr(), 8) == STATUS_SUCCESS && dst == src,
        "gate2 copy round-trips bytes",
        &mut failures,
    );
    check(
        ksecdd_copy_buffer(std::ptr::null_mut(), src.as_ptr(), 8) == STATUS_INVALID_PARAMETER,
        "gate2 copy null dst rejected",
        &mut failures,
    );
    check(
        ksecdd_copy_buffer(dst.as_mut_ptr(), std::ptr::null(), 8) == STATUS_INVALID_PARAMETER,
        "gate2 copy null src rejected",
        &mut failures,
    );
    check(
        ksecdd_copy_buffer(dst.as_mut_ptr(), src.as_ptr(), KSEC_DD_MAX_BUFFER + 1)
            == STATUS_INVALID_PARAMETER,
        "gate2 copy over cap rejected",
        &mut failures,
    );
    check(
        ksecdd_copy_buffer(dst.as_mut_ptr(), src.as_ptr(), 0) == STATUS_SUCCESS,
        "gate2 copy zero length is a no-op success",
        &mut failures,
    );
    let tok = ksecdd_token();
    check(
        tok == KSEC_DD_FIXED_TOKEN,
        "gate2 token is the fixed token",
        &mut failures,
    );
    check(
        ksecdd_validate_token(tok.as_ptr(), KSEC_DD_TOKEN_LEN) == STATUS_SUCCESS,
        "gate2 fixed token validates",
        &mut failures,
    );
    let mut bad = tok;
    bad[KSEC_DD_TOKEN_LEN - 1] ^= 0xFF;
    check(
        ksecdd_validate_token(bad.as_ptr(), KSEC_DD_TOKEN_LEN) == STATUS_ACCESS_DENIED,
        "gate2 wrong token denied",
        &mut failures,
    );
    check(
        ksecdd_validate_token(std::ptr::null(), KSEC_DD_TOKEN_LEN) == STATUS_INVALID_PARAMETER,
        "gate2 validate null token rejected",
        &mut failures,
    );
    check(
        ksecdd_validate_token(tok.as_ptr(), KSEC_DD_TOKEN_LEN - 1) == STATUS_INVALID_PARAMETER,
        "gate2 validate short token rejected",
        &mut failures,
    );
    let mut msg = [0u8; 12];
    msg[0..4].copy_from_slice(&12u32.to_le_bytes());
    check(
        ksecdd_validate_alpc_message(msg.as_ptr(), 12) == STATUS_SUCCESS,
        "gate2 alpc valid message",
        &mut failures,
    );
    let mut msg2 = [0u8; 12];
    msg2[0..4].copy_from_slice(&64u32.to_le_bytes());
    check(
        ksecdd_validate_alpc_message(msg2.as_ptr(), 12) == STATUS_INVALID_PARAMETER,
        "gate2 alpc declared length beyond buffer rejected",
        &mut failures,
    );
    check(
        ksecdd_validate_alpc_message(msg.as_ptr(), 2) == STATUS_INVALID_PARAMETER,
        "gate2 alpc truncated header rejected",
        &mut failures,
    );
    check(
        ksecdd_validate_alpc_message(std::ptr::null(), 12) == STATUS_INVALID_PARAMETER,
        "gate2 alpc null buffer rejected",
        &mut failures,
    );

    // Gate 3 — the lsass tripwire through the dispatcher: the
    // NtCreateFile \Device\ path (sud::open_device_file).
    let h_trip = match open_device_file(KSEC_DD_DEVICE_PATH) {
        Ok(h) => h,
        Err(s) => {
            println!(
                "[ksecdd-test] gate3 tripwire open: FAIL status={:#x}",
                s
            );
            std::process::exit(1);
        }
    };
    check(
        is_ob_handle(h_trip),
        "gate3 tripwire open returns an ob handle",
        &mut failures,
    );
    check(
        matches!(open_device_file("\\\\Device\\\\NoSuch"), Err(s) if s == STATUS_OBJECT_NAME_NOT_FOUND),
        "gate3 missing device returns NOT_FOUND",
        &mut failures,
    );
    // NT names are case-insensitive: the lowercase path must resolve.
    let h_lower = match open_device_file("\\\\device\\\\ksecdd") {
        Ok(h) => h,
        Err(s) => {
            println!(
                "[ksecdd-test] gate3 lowercase open: FAIL status={:#x}",
                s
            );
            0
        }
    };
    check(h_lower != 0, "gate3 lowercase path resolves", &mut failures);
    if h_lower != 0 {
        let _ = close_handle_global(h_lower);
    }
    // Close the tripwire handle: the permanent device must still
    // resolve afterwards, or the next lsass open would fail.
    check(
        close_handle_global(h_trip) == STATUS_SUCCESS,
        "gate3 close tripwire handle",
        &mut failures,
    );
    let reopen = manager()
        .lock()
        .unwrap()
        .open_by_name(KSEC_DD_DEVICE_PATH);
    check(
        matches!(&reopen, Ok((_, o)) if Arc::ptr_eq(o, &dev)),
        "gate3 device survives last handle close (permanent)",
        &mut failures,
    );
    if let Ok((h, obj)) = reopen {
        let _ = manager().lock().unwrap().close_handle(h);
        drop(obj);
    }
    // The tripwire still opens after the close.
    match open_device_file(KSEC_DD_DEVICE_PATH) {
        Ok(h) => {
            check(true, "gate3 tripwire re-opens after close", &mut failures);
            let _ = close_handle_global(h);
        }
        Err(s) => {
            println!(
                "[ksecdd-test] gate3 tripwire re-open: FAIL status={:#x}",
                s
            );
            check(false, "gate3 tripwire re-opens after close", &mut failures);
        }
    }

    if failures == 0 {
        println!("[ksecdd-test] RESULT: PASS");
    } else {
        println!("[ksecdd-test] RESULT: FAIL ({} failures)", failures);
        std::process::exit(1);
    }
}
