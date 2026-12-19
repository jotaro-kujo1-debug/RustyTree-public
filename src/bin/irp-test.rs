//! irp-test — gate test for the device-object + IRP + PnP core.
//!
//! Creates a device object, attaches a second device object on top of
//! it, sends an IRP down the stack and verifies the dispatch ran in
//! order and the completion ran back up, and runs a PnP START_DEVICE
//! IRP and verifies the devices reach the started state. Also checks
//! the PnP state machine (query-remove / cancel-remove / remove),
//! detach, and delete.
//!
//! Exit 0 = all tests PASS. Exit 1 = any FAIL.

use orakernel::io::*;
use orakernel::ob::*;
use orakernel::sud::*;
use std::sync::Arc;

fn check(ok: bool, label: &str, failures: &mut i32) {
    println!("[irp-test] {} -> {}", label, if ok { "PASS" } else { "FAIL" });
    if !ok {
        *failures += 1;
    }
}

fn main() {
    let mut failures = 0;
    let mut mgr = ObjectManager::new();
    let mut io = IoManager::new();

    // Gate 1 — create a device and a filter device on the same driver.
    io.init_io_namespace(&mut mgr);
    let (h_dev, dev) = match io.create_device(
        &mut mgr,
        Some("IrpTestDevice"),
        "IrpTestDriver",
        FILE_DEVICE_UNKNOWN,
        0,
    ) {
        Ok(v) => v,
        Err(s) => {
            println!("[irp-test] gate1 create device: FAIL status={:#x}", s);
            std::process::exit(1);
        }
    };
    check(dev.ty == ObjectType::Device, "gate1 device type", &mut failures);
    // ends_with: the stored name's separator escaping is an
    // implementation detail of the object manager; the leaf is the fact.
    check(
        dev.name
            .as_deref()
            .map(|n| n.ends_with("IrpTestDevice"))
            .unwrap_or(false),
        "gate1 device name",
        &mut failures,
    );
    let weak_dev = Arc::downgrade(&dev);
    let (h_flt, flt) = match io.create_device(
        &mut mgr,
        Some("IrpTestFilter"),
        "IrpTestDriver",
        FILE_DEVICE_UNKNOWN,
        0,
    ) {
        Ok(v) => v,
        Err(s) => {
            println!("[irp-test] gate1 create filter: FAIL status={:#x}", s);
            std::process::exit(1);
        }
    };
    check(
        flt.name
            .as_deref()
            .map(|n| n.ends_with("IrpTestFilter"))
            .unwrap_or(false),
        "gate1 filter name",
        &mut failures,
    );
    let weak_flt = Arc::downgrade(&flt);
    // The driver object was created once for both devices.
    let drv = mgr.open_by_name("\\\\Driver\\\\IrpTestDriver");
    check(
        matches!(&drv, Ok((_, o)) if o.ty == ObjectType::Driver),
        "gate1 driver object exists",
        &mut failures,
    );
    if let Ok((h, obj)) = drv {
        let _ = mgr.close_handle(h);
        drop(obj);
    }
    // The device resolves by name to the same object.
    let open = mgr.open_by_name("\\\\Device\\\\IrpTestDevice");
    check(
        matches!(&open, Ok((_, o)) if Arc::ptr_eq(o, &dev)),
        "gate1 open by name is the same object",
        &mut failures,
    );
    if let Ok((h, obj)) = open {
        let _ = mgr.close_handle(h);
        drop(obj);
    }

    // Gate 2 — attach the filter on top, then run an IRP down the stack.
    let attached = io.attach_device(&flt, &dev);
    check(
        matches!(&attached, Ok(o) if Arc::ptr_eq(o, &dev)),
        "gate2 attach returns the target",
        &mut failures,
    );
    check(
        io.attached_to(&flt)
            .map(|o| Arc::ptr_eq(&o, &dev))
            .unwrap_or(false),
        "gate2 filter attached to device",
        &mut failures,
    );
    // Drop the attach result's Arc: it would otherwise keep the device
    // alive past the gate-4 free check.
    drop(attached);
    check(
        io.stack_depth(&flt) == 2,
        "gate2 stack depth is 2",
        &mut failures,
    );
    io.install_default_dispatch(&flt);
    io.install_default_dispatch(&dev);
    let mut irp = Irp::allocate(io.stack_depth(&flt), IRP_MJ_READ, 0);
    let s = io.call_driver(&mut mgr, &flt, &mut irp);
    check(s == STATUS_SUCCESS, "gate2 IRP returns SUCCESS", &mut failures);
    check(irp.completed, "gate2 IRP completed", &mut failures);
    // Trace order is checked on the suffixes (no separators in the
    // expected fragments): dispatch down the stack, completion back up.
    let expected_suffixes = [
        "IrpTestFilter dispatch major=0x03 minor=0x00",
        "IrpTestDevice dispatch major=0x03 minor=0x00",
        "IrpTestDevice complete",
        "IrpTestFilter complete",
    ];
    if irp.trace.len() != expected_suffixes.len()
        || !irp
            .trace
            .iter()
            .zip(expected_suffixes.iter())
            .all(|(t, e)| t.ends_with(e))
    {
        println!("[irp-test] gate2 trace was: {:?}", irp.trace);
    }
    check(
        irp.trace.len() == expected_suffixes.len()
            && irp
                .trace
                .iter()
                .zip(expected_suffixes.iter())
                .all(|(t, e)| t.ends_with(e)),
        "gate2 dispatch down and completion up in order",
        &mut failures,
    );
    drop(irp);

    // Gate 3 — PnP: trace order on a manual IRP, then the state machine
    // through the PnP manager.
    let res = stub_resources();
    let mut pirp = Irp::allocate(io.stack_depth(&flt), IRP_MJ_PNP, IRP_MN_START_DEVICE);
    pirp.parameters = IrpParameters::Pnp {
        resources: Some(res.clone()),
    };
    let s = io.call_driver(&mut mgr, &flt, &mut pirp);
    check(
        s == STATUS_SUCCESS,
        "gate3 PnP IRP returns SUCCESS",
        &mut failures,
    );
    let pnp_expected_suffixes = [
        "IrpTestFilter dispatch major=0x1b minor=0x00",
        "IrpTestDevice dispatch major=0x1b minor=0x00",
        "IrpTestDevice complete",
        "IrpTestFilter complete",
    ];
    if pirp.trace.len() != pnp_expected_suffixes.len()
        || !pirp
            .trace
            .iter()
            .zip(pnp_expected_suffixes.iter())
            .all(|(t, e)| t.ends_with(e))
    {
        println!("[irp-test] gate3 trace was: {:?}", pirp.trace);
    }
    check(
        pirp.trace.len() == pnp_expected_suffixes.len()
            && pirp
                .trace
                .iter()
                .zip(pnp_expected_suffixes.iter())
                .all(|(t, e)| t.ends_with(e)),
        "gate3 PnP dispatch down and completion up in order",
        &mut failures,
    );
    drop(pirp);

    let s = io.send_pnp_irp(&mut mgr, &flt, IRP_MN_START_DEVICE, Some(res.clone()));
    check(
        s == STATUS_SUCCESS,
        "gate3 START_DEVICE returns SUCCESS",
        &mut failures,
    );
    check(
        io.pnp_state(&flt) == Some(PnpState::Started),
        "gate3 filter started",
        &mut failures,
    );
    check(
        io.pnp_state(&dev) == Some(PnpState::Started),
        "gate3 device started",
        &mut failures,
    );
    check(
        io.resources(&flt) == Some(res.clone()),
        "gate3 filter holds stub resources",
        &mut failures,
    );
    check(
        io.resources(&dev) == Some(res.clone()),
        "gate3 device holds stub resources",
        &mut failures,
    );

    let s = io.send_pnp_irp(&mut mgr, &flt, IRP_MN_QUERY_REMOVE_DEVICE, None);
    check(
        s == STATUS_SUCCESS,
        "gate3 QUERY_REMOVE_DEVICE returns SUCCESS",
        &mut failures,
    );
    check(
        io.pnp_state(&flt) == Some(PnpState::RemovePending),
        "gate3 filter remove-pending",
        &mut failures,
    );
    let s = io.send_pnp_irp(&mut mgr, &flt, IRP_MN_CANCEL_REMOVE_DEVICE, None);
    check(
        s == STATUS_SUCCESS,
        "gate3 CANCEL_REMOVE_DEVICE returns SUCCESS",
        &mut failures,
    );
    check(
        io.pnp_state(&flt) == Some(PnpState::Started),
        "gate3 filter started again after cancel",
        &mut failures,
    );
    let s = io.send_pnp_irp(&mut mgr, &flt, IRP_MN_REMOVE_DEVICE, None);
    check(
        s == STATUS_SUCCESS,
        "gate3 REMOVE_DEVICE returns SUCCESS",
        &mut failures,
    );
    check(
        io.pnp_state(&flt) == Some(PnpState::Removed),
        "gate3 filter removed",
        &mut failures,
    );
    check(
        io.pnp_state(&dev) == Some(PnpState::Removed),
        "gate3 device removed",
        &mut failures,
    );
    check(
        io.resources(&flt).is_none(),
        "gate3 resources cleared on remove",
        &mut failures,
    );
    let s = io.send_pnp_irp(&mut mgr, &flt, IRP_MN_START_DEVICE, Some(res.clone()));
    check(
        s == STATUS_NO_SUCH_DEVICE,
        "gate3 START_DEVICE on removed device fails",
        &mut failures,
    );
    check(
        io.pnp_state(&flt) == Some(PnpState::Removed),
        "gate3 filter stays removed",
        &mut failures,
    );

    // Gate 4 — detach and delete, top-down; the objects must be freed.
    let s = io.detach_device(&flt);
    check(s == STATUS_SUCCESS, "gate4 detach returns SUCCESS", &mut failures);
    check(
        io.attached_to(&flt).is_none(),
        "gate4 filter detached",
        &mut failures,
    );
    let s = io.delete_device(&mut mgr, &flt);
    check(
        s == STATUS_SUCCESS,
        "gate4 delete filter returns SUCCESS",
        &mut failures,
    );
    check(
        matches!(mgr.open_by_name("\\\\Device\\\\IrpTestFilter"), Err(st) if st == STATUS_OBJECT_NAME_NOT_FOUND),
        "gate4 filter name no longer resolves",
        &mut failures,
    );
    let s = io.delete_device(&mut mgr, &dev);
    check(
        s == STATUS_SUCCESS,
        "gate4 delete device returns SUCCESS",
        &mut failures,
    );
    check(
        matches!(mgr.open_by_name("\\\\Device\\\\IrpTestDevice"), Err(st) if st == STATUS_OBJECT_NAME_NOT_FOUND),
        "gate4 device name no longer resolves",
        &mut failures,
    );
    check(
        mgr.close_handle(h_flt) == STATUS_SUCCESS,
        "gate4 close filter handle",
        &mut failures,
    );
    check(
        mgr.close_handle(h_dev) == STATUS_SUCCESS,
        "gate4 close device handle",
        &mut failures,
    );
    check(mgr.handle_count() == 0, "gate4 handle table empty", &mut failures);
    println!(
        "[irp-test] before drops: dev strong={} flt strong={} handles={}",
        Arc::strong_count(&dev),
        Arc::strong_count(&flt),
        mgr.handle_count()
    );
    drop(flt);
    drop(dev);
    check(
        weak_flt.upgrade().is_none(),
        "gate4 filter object freed",
        &mut failures,
    );
    check(
        weak_dev.upgrade().is_none(),
        "gate4 device object freed",
        &mut failures,
    );

    if failures == 0 {
        println!("[irp-test] RESULT: PASS");
    } else {
        println!("[irp-test] RESULT: FAIL ({} failures)", failures);
        std::process::exit(1);
    }
}
