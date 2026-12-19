//! ob-test — gate test for the object manager core.
//!
//! Creates a named object, opens it by name through a second handle,
//! verifies both handles refer to the same object, closes both, and
//! verifies the object is freed. Also checks duplicate, name collision,
//! case-insensitive open, the Global\ prefix, \?? resolution, and
//! bad-handle errors.
//!
//! Exit 0 = all tests PASS. Exit 1 = any FAIL.

use orakernel::ob::*;
use orakernel::sud::*;
use std::sync::Arc;

fn check(ok: bool, label: &str, failures: &mut i32) {
    println!("[ob-test] {} -> {}", label, if ok { "PASS" } else { "FAIL" });
    if !ok {
        *failures += 1;
    }
}

fn main() {
    let mut failures = 0;
    let mut mgr = ObjectManager::new();

    // Gate 1 — create a named mutant.
    let (h1, obj1) = match mgr.create_object(
        ObjectType::Mutant,
        Some("\\BaseNamedObjects\\ObTestMutex"),
        ObjectData::Mutant {
            owner: None,
            count: 0,
        },
    ) {
        Ok(v) => v,
        Err(s) => {
            println!("[ob-test] gate1 create named mutant: FAIL status={:#x}", s);
            std::process::exit(1);
        }
    };
    println!(
        "[ob-test] gate1 create: handle={:#x} type={} id={:#x} strong={}",
        h1,
        obj1.ty.type_name(),
        obj1.id(),
        Arc::strong_count(&obj1)
    );
    let weak = Arc::downgrade(&obj1);

    // Gate 2 — open the same object by name through a second handle.
    let (h2, obj2) = match mgr.open_by_name("\\BaseNamedObjects\\ObTestMutex") {
        Ok(v) => v,
        Err(s) => {
            println!("[ob-test] gate2 open by name: FAIL status={:#x}", s);
            std::process::exit(1);
        }
    };
    check(h1 != h2, "gate2 handles differ", &mut failures);
    check(
        Arc::ptr_eq(&obj1, &obj2),
        "gate2 both handles refer to the same object",
        &mut failures,
    );
    check(obj1.id() == obj2.id(), "gate2 same object id", &mut failures);
    println!("[ob-test] after gate2: strong={}", Arc::strong_count(&obj1));

    // Gate 3 — case-insensitive open and the Global\ prefix resolve to
    // the same object.
    let open_ci = mgr.open_by_name("\\basenamedobjects\\obtestmutex");
    check(
        matches!(&open_ci, Ok((_, o)) if Arc::ptr_eq(o, &obj1)),
        "gate3 case-insensitive open is the same object",
        &mut failures,
    );
    let h3 = match open_ci {
        Ok((h, arc)) => {
            drop(arc);
            h
        }
        Err(_) => 0,
    };
    let open_g = mgr.open_by_name("Global\\ObTestMutex");
    check(
        matches!(&open_g, Ok((_, o)) if Arc::ptr_eq(o, &obj1)),
        "gate3 Global\\ prefix open is the same object",
        &mut failures,
    );
    let h4 = match open_g {
        Ok((h, arc)) => {
            drop(arc);
            h
        }
        Err(_) => 0,
    };
    println!("[ob-test] after gate3: strong={}", Arc::strong_count(&obj1));

    // Gate 4 — duplicate handle refers to the same object.
    let dup = mgr.duplicate_handle(h1);
    check(
        matches!(&dup, Ok(h) if *h != h1),
        "gate4 duplicate returns a new handle",
        &mut failures,
    );
    let h5 = dup.unwrap_or(0);
    check(
        mgr.reference_by_handle(h5)
            .map(|o| Arc::ptr_eq(&o, &obj1))
            .unwrap_or(false),
        "gate4 duplicate refers to the same object",
        &mut failures,
    );
    println!("[ob-test] after gate4: strong={}", Arc::strong_count(&obj1));

    // Gate 5 — create of the same name collides.
    let coll = mgr.create_object(
        ObjectType::Mutant,
        Some("\\BaseNamedObjects\\ObTestMutex"),
        ObjectData::Mutant {
            owner: None,
            count: 0,
        },
    );
    check(
        matches!(coll, Err(s) if s == STATUS_OBJECT_NAME_COLLISION),
        "gate5 create same name collides",
        &mut failures,
    );

    // Gate 6 — open of a missing name fails.
    let missing = mgr.open_by_name("\\BaseNamedObjects\\NoSuchObject");
    check(
        matches!(missing, Err(s) if s == STATUS_OBJECT_NAME_NOT_FOUND),
        "gate6 open missing name not found",
        &mut failures,
    );

    // Gate 7 — \?? namespace resolves.
    let (hq, objq) = match mgr.create_object(
        ObjectType::Event,
        Some("\\??\\ObTestEvent"),
        ObjectData::Event {
            signaled: false,
            manual_reset: false,
        },
    ) {
        Ok(v) => v,
        Err(s) => {
            println!("[ob-test] gate7 create in \\??: FAIL status={:#x}", s);
            std::process::exit(1);
        }
    };
    let open_q = mgr.open_by_name("\\??\\ObTestEvent");
    check(
        matches!(&open_q, Ok((_, o)) if Arc::ptr_eq(o, &objq)),
        "gate7 \\?? open is the same object",
        &mut failures,
    );
    let hq2 = match open_q {
        Ok((h, arc)) => {
            drop(arc);
            h
        }
        Err(_) => 0,
    };

    // Gate 8 — close/duplicate of a bad handle fails.
    check(
        mgr.close_handle(0x1234) == STATUS_INVALID_HANDLE,
        "gate8 close bad handle invalid",
        &mut failures,
    );
    check(
        mgr.duplicate_handle(0x1234) == Err(STATUS_INVALID_HANDLE),
        "gate8 duplicate bad handle invalid",
        &mut failures,
    );

    // Gate 9 (the gate) — close every handle; the object must be freed.
    for (label, h) in [("h1", h1), ("h2", h2), ("h3", h3), ("h4", h4), ("h5", h5)] {
        if h != 0 {
            let s = mgr.close_handle(h);
            check(s == STATUS_SUCCESS, &format!("gate9 close {}", label), &mut failures);
            println!(
                "[ob-test] after close {}: strong={} handles={}",
                label,
                Arc::strong_count(&obj1),
                mgr.handle_count()
            );
        }
    }
    check(
        mgr.close_handle(hq) == STATUS_SUCCESS,
        "gate9 close hq",
        &mut failures,
    );
    if hq2 != 0 {
        check(
            mgr.close_handle(hq2) == STATUS_SUCCESS,
            "gate9 close hq2",
            &mut failures,
        );
    }
    println!(
        "[ob-test] before drops: weak.strong={} weak.weak={} handles={}",
        weak.strong_count(),
        weak.weak_count(),
        mgr.handle_count()
    );
    drop(obj1);
    drop(obj2);
    drop(objq);
    println!(
        "[ob-test] after drops: weak.strong={} weak.weak={}",
        weak.strong_count(),
        weak.weak_count()
    );
    check(
        weak.upgrade().is_none(),
        "gate9 object freed after last handle closes",
        &mut failures,
    );
    check(
        matches!(mgr.open_by_name("\\BaseNamedObjects\\ObTestMutex"), Err(s) if s == STATUS_OBJECT_NAME_NOT_FOUND),
        "gate9 name no longer resolves",
        &mut failures,
    );
    check(mgr.handle_count() == 0, "gate9 handle table empty", &mut failures);

    if failures == 0 {
        println!("[ob-test] RESULT: PASS");
    } else {
        println!("[ob-test] RESULT: FAIL ({} failures)", failures);
        std::process::exit(1);
    }
}
