//! dpc-test — proves the DPC model and IRQL rules with a real run.
//!
//! Gates:
//! 1. DPC create/insert/run in FIFO order, routine receives its context,
//!    and runs at DISPATCH_LEVEL.
//! 2. IRQL raise/lower/get round-trips; invalid raise/lower are errors;
//!    waiting at DISPATCH_LEVEL is refused.
//! 3. Timer → DPC fires on expiry (within a sane deadline).
//! 4. Fence publish + waiter wake: waiter blocks, DPC publishes, waiter
//!    wakes with the right value.
//! 5. Fence timeout: waiter with a short deadline on a fence nobody
//!    publishes reports timeout, not success.
//! 6. DPC queued from DISPATCH_LEVEL still runs; a DPC queued twice does
//!    not run twice.
//!
//! Exit 0 = all gates PASS. Exit 1 = any FAIL.

use orakernel::dpc::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn wait_until<F: Fn() -> bool>(f: F, timeout: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    f()
}

fn main() {
    let mut failures = 0;
    let queue = DpcQueue::new();

    // Gate 1 — FIFO order, context, runs at DISPATCH_LEVEL.
    let order = Arc::new(Mutex::new(Vec::<u64>::new()));
    let irqls = Arc::new(Mutex::new(Vec::<u8>::new()));
    let ran = Arc::new(AtomicU64::new(0));
    let mut inserted = true;
    for ctx in [1u64, 2, 3] {
        let order = Arc::clone(&order);
        let irqls = Arc::clone(&irqls);
        let ran = Arc::clone(&ran);
        let dpc = Dpc::new(
            ctx,
            ctx,
            Box::new(move |c| {
                order.lock().unwrap().push(c);
                irqls.lock().unwrap().push(get_irql().as_u8());
                ran.fetch_add(1, Ordering::AcqRel);
            }),
        );
        inserted &= queue.insert(&dpc);
    }
    let g1ok = inserted
        && wait_until(|| ran.load(Ordering::Acquire) == 3, Duration::from_secs(5))
        && *order.lock().unwrap() == vec![1, 2, 3]
        && irqls
            .lock()
            .unwrap()
            .iter()
            .all(|&i| i == DISPATCH_LEVEL.as_u8());
    println!(
        "[dpc-test] gate1 DPC FIFO order + context + DISPATCH_LEVEL: order={:?} irqls={:?} -> {}",
        *order.lock().unwrap(),
        *irqls.lock().unwrap(),
        if g1ok { "PASS" } else { "FAIL" }
    );
    if !g1ok {
        failures += 1;
    }

    // Gate 2 — IRQL round-trips, invalid transitions, no wait at DISPATCH.
    let g2a = get_irql() == PASSIVE_LEVEL;
    let old1 = raise_irql(APC_LEVEL);
    let g2b = old1 == Ok(PASSIVE_LEVEL) && get_irql() == APC_LEVEL;
    let old2 = raise_irql(DISPATCH_LEVEL);
    let g2c = old2 == Ok(APC_LEVEL) && get_irql() == DISPATCH_LEVEL;
    let fence2 = Fence::new();
    let g2d = fence2.wait_for(1, Some(Duration::from_millis(100)))
        == Err(FenceError::WaitAtDispatch);
    let g2e = lower_irql(DIRQL).is_err() && get_irql() == DISPATCH_LEVEL;
    let g2f = raise_irql(APC_LEVEL).is_err() && get_irql() == DISPATCH_LEVEL;
    let g2g = lower_irql(APC_LEVEL).is_ok() && get_irql() == APC_LEVEL;
    let g2h = lower_irql(PASSIVE_LEVEL).is_ok() && get_irql() == PASSIVE_LEVEL;
    let g2ok = g2a && g2b && g2c && g2d && g2e && g2f && g2g && g2h;
    println!(
        "[dpc-test] gate2 IRQL raise/lower/get + no-wait-at-DISPATCH: {}",
        if g2ok { "PASS" } else { "FAIL" }
    );
    if !g2ok {
        failures += 1;
    }

    // Gate 3 — timer fires the DPC on expiry.
    let fired = Arc::new(AtomicBool::new(false));
    let fired2 = Arc::clone(&fired);
    let dpc = Dpc::new(
        10,
        0,
        Box::new(move |_| {
            fired2.store(true, Ordering::Release);
        }),
    );
    let start = Instant::now();
    set_timer(&queue, dpc, Duration::from_millis(50));
    let g3ok = wait_until(|| fired.load(Ordering::Acquire), Duration::from_secs(5))
        && start.elapsed() >= Duration::from_millis(40);
    println!(
        "[dpc-test] gate3 timer -> DPC fires (elapsed {:?}): {}",
        start.elapsed(),
        if g3ok { "PASS" } else { "FAIL" }
    );
    if !g3ok {
        failures += 1;
    }

    // Gate 4 — fence publish + waiter wake.
    let fence = Arc::new(Fence::new());
    let fence_w = Arc::clone(&fence);
    let (tx, rx) = std::sync::mpsc::channel::<Result<u64, FenceError>>();
    let waiter = std::thread::spawn(move || {
        let r = fence_w.wait_for(1, Some(Duration::from_secs(5)));
        let _ = tx.send(r);
    });
    let fence_p = Arc::clone(&fence);
    let dpc = Dpc::new(
        20,
        0,
        Box::new(move |_| {
            fence_p.publish(1);
        }),
    );
    let g4insert = queue.insert(&dpc);
    let g4ok = g4insert && rx.recv_timeout(Duration::from_secs(6)) == Ok(Ok(1));
    let _ = waiter.join();
    println!(
        "[dpc-test] gate4 fence publish + waiter wake: fence={} -> {}",
        fence.current(),
        if g4ok { "PASS" } else { "FAIL" }
    );
    if !g4ok {
        failures += 1;
    }

    // Gate 5 — fence timeout is timeout, not success.
    let fence5 = Fence::new();
    let start = Instant::now();
    let r5 = fence5.wait_for(99, Some(Duration::from_millis(200)));
    let elapsed5 = start.elapsed();
    let g5ok = r5 == Err(FenceError::Timeout) && elapsed5 >= Duration::from_millis(150);
    println!(
        "[dpc-test] gate5 fence timeout (no publisher): {:?} after {:?} -> {}",
        r5,
        elapsed5,
        if g5ok { "PASS" } else { "FAIL" }
    );
    if !g5ok {
        failures += 1;
    }

    // Gate 6a — DPC queued from DISPATCH_LEVEL still runs.
    let ran6 = Arc::new(AtomicU64::new(0));
    let ran6b = Arc::clone(&ran6);
    let dpc = Dpc::new(
        30,
        0,
        Box::new(move |_| {
            ran6b.fetch_add(1, Ordering::AcqRel);
        }),
    );
    let raised = raise_irql(DISPATCH_LEVEL);
    let inserted_at_dispatch = queue.insert(&dpc);
    let lowered = lower_irql(PASSIVE_LEVEL);
    let g6a = raised == Ok(PASSIVE_LEVEL)
        && lowered.is_ok()
        && get_irql() == PASSIVE_LEVEL
        && inserted_at_dispatch
        && wait_until(|| ran6.load(Ordering::Acquire) == 1, Duration::from_secs(5));
    println!(
        "[dpc-test] gate6a DPC queued from DISPATCH_LEVEL runs: {}",
        if g6a { "PASS" } else { "FAIL" }
    );
    if !g6a {
        failures += 1;
    }

    // Gate 6b — a DPC queued twice runs once. The blocker DPC keeps the
    // worker busy for 300 ms so the second insert lands while the target
    // is still queued (deterministic, no timing guess).
    let blocker_done = Arc::new(AtomicBool::new(false));
    let blocker_done2 = Arc::clone(&blocker_done);
    let blocker = Dpc::new(
        31,
        0,
        Box::new(move |_| {
            std::thread::sleep(Duration::from_millis(300));
            blocker_done2.store(true, Ordering::Release);
        }),
    );
    let blocker_in = queue.insert(&blocker);
    let count = Arc::new(AtomicU64::new(0));
    let count2 = Arc::clone(&count);
    let target = Dpc::new(
        32,
        0,
        Box::new(move |_| {
            count2.fetch_add(1, Ordering::AcqRel);
        }),
    );
    let first = queue.insert(&target);
    let second = queue.insert(&target);
    let ran_once = wait_until(
        || count.load(Ordering::Acquire) == 1,
        Duration::from_secs(5),
    );
    std::thread::sleep(Duration::from_millis(100));
    let still_once = count.load(Ordering::Acquire) == 1;
    let g6b = blocker_in && first && !second && ran_once && still_once;
    println!(
        "[dpc-test] gate6b double-queue runs once: first={} second={} count={} -> {}",
        first,
        second,
        count.load(Ordering::Acquire),
        if g6b { "PASS" } else { "FAIL" }
    );
    if !g6b {
        failures += 1;
    }

    queue.shutdown();
    if failures == 0 {
        println!("[dpc-test] RESULT: PASS");
    } else {
        println!("[dpc-test] RESULT: FAIL ({} failures)", failures);
        std::process::exit(1);
    }
}
