//! norn-integration-test — Phase 2: the Norns operating inside live
//! NT dispatch.
//!
//! Exercises real sync + memory calls through the wired dispatcher
//! (`orakernel::sud::dispatch`, the same function the SIGSYS handler
//! calls) and asserts the Norns observed them, decided from actual
//! execution patterns, retained successful adaptations, rejected
//! invalid ones, identified regressions, and fell back to ordinary
//! dispatch whenever an adaptation was untrusted.
//!
//! This is an INTEGRATION test, not a unit test: it runs real
//! dispatch calls with real handlers and real Norns. Isolated unit
//! tests alone do not count as completion.
//!
//! Exit 0 = all checks pass. Exit 1 = any FAIL. No window, no
//! screenshot, no SUD arming (the SUD trap itself is proven by
//! sud-test; this test proves the Norn wiring at the dispatch level
//! the trap calls into).

use orakernel::norn;
use orakernel::norn_trace::{
    compare, grendel_from_difference, update_grendel_status, GrendelStatus, Trace, TraceEvent,
    TraceSource,
};
use orakernel::sud::{
    dispatch, reserve_guest_window, NtArgs, NT_ALLOCATE_VIRTUAL_MEMORY, NT_CREATE_MUTANT,
    NT_FREE_VIRTUAL_MEMORY, NT_QUERY_SYSTEM_TIME, STATUS_SUCCESS,
};
use std::process::exit;

fn checked(fails: &mut Vec<String>, checks: &mut Vec<String>, id: &str, label: &str, ok: bool) {
    if ok {
        checks.push(format!("{}: {}", id, label));
    } else {
        fails.push(format!("{}: {}", id, label));
    }
}

/// Call NtCreateMutant through the wired dispatcher.
/// `named` nonzero => ObjectAttributes pointer nonzero (the Norn's
/// named heuristic). Returns (status, handle).
fn create_mutant(named: bool) -> (u64, u64) {
    let mut handle: u64 = 0;
    let objattrs: u64 = if named { 0x1000 } else { 0 };
    let args = NtArgs {
        arg1: &mut handle as *mut u64 as u64,
        arg2: 0x1F0001, // DesiredAccess (MUTANT_ALL_ACCESS)
        arg3: objattrs,
        arg4: 0, // InitialOwner = FALSE
        rsp: 0,
    };
    let st = dispatch(NT_CREATE_MUTANT, args);
    (st, handle)
}

/// Call NtAllocateVirtualMemory through the wired dispatcher.
/// Returns (status, base, size).
fn alloc(size_in: u64) -> (u64, u64, u64) {
    let mut base: u64 = 0;
    let mut size: u64 = size_in;
    let mut stack = [0u64; 16];
    stack[5] = 0x1000; // AllocationType = MEM_COMMIT
    stack[6] = 0x04; // Protect = PAGE_READWRITE
    let args = NtArgs {
        arg1: u64::MAX, // ProcessHandle = -1 (current)
        arg2: &mut base as *mut u64 as u64,
        arg3: 0, // ZeroBits
        arg4: &mut size as *mut u64 as u64,
        rsp: stack.as_ptr() as u64,
    };
    let st = dispatch(NT_ALLOCATE_VIRTUAL_MEMORY, args);
    (st, base, size)
}

/// Call NtFreeVirtualMemory (MEM_RELEASE) through the wired dispatcher.
fn free_mem(base: u64, size: u64) -> u64 {
    let mut b = base;
    let mut s = size;
    let args = NtArgs {
        arg1: u64::MAX,
        arg2: &mut b as *mut u64 as u64,
        arg3: &mut s as *mut u64 as u64,
        arg4: 0x8000, // MEM_RELEASE
        rsp: 0,
    };
    dispatch(NT_FREE_VIRTUAL_MEMORY, args)
}

fn main() {
    let mut fails: Vec<String> = Vec::new();
    let mut checks: Vec<String> = Vec::new();

    // Reserve the guest window or no allocation can succeed.
    match reserve_guest_window() {
        Ok((base, size)) => {
            println!(
                "[norn-integration-test] guest window {:#x}..{:#x}",
                base,
                base + size
            );
        }
        Err(e) => {
            println!("[norn-integration-test] can't: reserve_guest_window: {}", e);
            exit(1);
        }
    }
    norn::clear_trace();

    // ---- Phase 2, test 1: Sync Norn learns a named-mutex pattern ----
    // 10 identical named creates. All must succeed with distinct
    // handles (the Norn passes through until the pattern is proven).
    let mut handles: Vec<u64> = Vec::new();
    let mut all_ok = true;
    for _ in 0..10 {
        let (st, h) = create_mutant(true);
        if st != STATUS_SUCCESS || h == 0 {
            all_ok = false;
        }
        handles.push(h);
    }
    let distinct = {
        let mut v = handles.clone();
        v.sort_unstable();
        v.dedup();
        v.len()
    };
    checked(
        &mut fails,
        &mut checks,
        "sync-1",
        "10 named creates succeed with distinct handles (pass-through)",
        all_ok && distinct == 10,
    );
    let st = norn::stats();
    checked(
        &mut fails,
        &mut checks,
        "sync-1b",
        "Sync Norn saw 10 sync events",
        st.sync_events >= 10,
    );

    // 11th identical named create: the Norn has seen 10 successes,
    // so it proposes the cached handle and the glue applies it
    // (named + handle live). The returned handle must equal the 10th
    // handle, proving the real handler was skipped.
    let (st11, h11) = create_mutant(true);
    let last = *handles.last().unwrap();
    checked(
        &mut fails,
        &mut checks,
        "sync-2",
        "11th named create synthesizes the cached handle (no new object)",
        st11 == STATUS_SUCCESS && h11 == last,
    );
    let st = norn::stats();
    checked(
        &mut fails,
        &mut checks,
        "sync-2b",
        "synthesis was applied at least once",
        st.synth_applied >= 1,
    );

    // ---- Phase 2, test 2: invalid adaptation rejected (stale handle) ----
    // Close the cached handle, then create again with the same
    // pattern. The Norn proposes the stale handle, the glue's
    // liveness check rejects it, and the real handler runs, returning
    // a NEW handle. This is the regression identification + recovery.
    let close_args = NtArgs {
        arg1: last,
        arg2: 0,
        arg3: 0,
        arg4: 0,
        rsp: 0,
    };
    // NtClose = 0x0F.
    let close_st = dispatch(0x0F, close_args);
    println!(
        "[norn-integration-test] closed cached handle {:#x}, status {:#x}",
        last, close_st
    );
    let (st12, h12) = create_mutant(true);
    checked(
        &mut fails,
        &mut checks,
        "sync-3",
        "after closing the cached handle, the next create returns a NEW handle (stale synthesis rejected)",
        st12 == STATUS_SUCCESS && h12 != 0 && h12 != last,
    );

    // ---- Phase 2, test 3: unnamed mutex never synthesizes ----
    // 11 unnamed creates must all return distinct handles: the glue
    // refuses to alias an unnamed object to an existing one.
    let mut unnamed: Vec<u64> = Vec::new();
    let mut unnamed_ok = true;
    for _ in 0..11 {
        let (st, h) = create_mutant(false);
        if st != STATUS_SUCCESS || h == 0 {
            unnamed_ok = false;
        }
        unnamed.push(h);
    }
    let unnamed_distinct = {
        let mut v = unnamed.clone();
        v.sort_unstable();
        v.dedup();
        v.len()
    };
    checked(
        &mut fails,
        &mut checks,
        "sync-4",
        "11 unnamed creates all return distinct handles (no aliasing)",
        unnamed_ok && unnamed_distinct == 11,
    );

    // ---- Phase 2, test 4: Memory Norn learns an allocation pattern ----
    // 10 identical allocations (0x1000, MEM_COMMIT, PAGE_READWRITE).
    let mut bases: Vec<(u64, u64)> = Vec::new();
    let mut alloc_ok = true;
    for _ in 0..10 {
        let (st, b, s) = alloc(0x1000);
        if st != STATUS_SUCCESS || b == 0 || s != 0x1000 {
            alloc_ok = false;
        }
        bases.push((b, s));
    }
    let bases_distinct = {
        let mut v: Vec<u64> = bases.iter().map(|(b, _)| *b).collect();
        v.sort_unstable();
        v.dedup();
        v.len()
    };
    checked(
        &mut fails,
        &mut checks,
        "mem-1",
        "10 allocations succeed with distinct bases (pass-through)",
        alloc_ok && bases_distinct == 10,
    );
    // Free the first base: the Norn caches it as a freed region of
    // this shape. Then allocate again with the same size: the Norn
    // synthesizes the freed base.
    let (freed_base, freed_size) = bases[0];
    let free_st = free_mem(freed_base, freed_size);
    checked(
        &mut fails,
        &mut checks,
        "mem-2",
        "free of the first region succeeds",
        free_st == STATUS_SUCCESS,
    );
    let (st11, b11, _s11) = alloc(0x1000);
    checked(
        &mut fails,
        &mut checks,
        "mem-3",
        "allocation after a free synthesizes the freed base",
        st11 == STATUS_SUCCESS && b11 == freed_base,
    );
    // The synthesized region is real memory: write and read back.
    let mut wr_ok = false;
    if b11 == freed_base && b11 != 0 {
        unsafe {
            std::ptr::write_volatile(b11 as *mut u64, 0xdeadbeef);
            let v = std::ptr::read_volatile(b11 as *const u64);
            wr_ok = v == 0xdeadbeef;
        }
    }
    checked(
        &mut fails,
        &mut checks,
        "mem-3b",
        "synthesized region is writable memory (write/read back)",
        wr_ok,
    );

    // ---- Phase 2, test 5: a new size class does not synthesize ----
    // 3 allocations of a different size must all return distinct
    // bases (the pattern has not been proven).
    let mut other: Vec<u64> = Vec::new();
    let mut other_ok = true;
    for _ in 0..3 {
        let (st, b, _s) = alloc(0x2000);
        if st != STATUS_SUCCESS || b == 0 {
            other_ok = false;
        }
        other.push(b);
    }
    let other_distinct = {
        let mut v = other.clone();
        v.sort_unstable();
        v.dedup();
        v.len()
    };
    checked(
        &mut fails,
        &mut checks,
        "mem-4",
        "3 allocations of a new size class return distinct bases (no premature synthesis)",
        other_ok && other_distinct == 3,
    );

    // ---- Phase 2, test 6: normal dispatch for a non-Norn syscall ----
    // NtQuerySystemTime has no Norn. It must work normally and must
    // not be routed to a Norn.
    let mut ft: u64 = 0;
    let qt_args = NtArgs {
        arg1: &mut ft as *mut u64 as u64,
        arg2: 0,
        arg3: 0,
        arg4: 0,
        rsp: 0,
    };
    let qt_st = dispatch(NT_QUERY_SYSTEM_TIME, qt_args);
    let st = norn::stats();
    checked(
        &mut fails,
        &mut checks,
        "dispatch-1",
        "NtQuerySystemTime (no Norn) works normally",
        qt_st == STATUS_SUCCESS && ft > 0,
    );
    println!(
        "[norn-integration-test] stats: events={} sync={} mem={} proposed={} applied={} rejected_validation={} fallbacks={} social={}",
        st.events_seen,
        st.sync_events,
        st.mem_events,
        st.synth_proposed,
        st.synth_applied,
        st.synth_rejected_validation,
        st.fallbacks,
        st.social_signals
    );

    // ---- Phase 3: the recorded trace + the comparator ----
    // The glue recorded every routed event. A trace compared against
    // itself must show no differences (the comparator works on real
    // RustyTree events). A trace with one event's status flipped must
    // show exactly one difference. This proves the compare/feed path;
    // a real Win10 reference trace is still the blocker (it needs a
    // real Windows 10 boot + read-only ProcMon capture, not a VM).
    let rt = norn::recorded_trace();
    println!(
        "[norn-integration-test] recorded RustyTree trace: {} events",
        rt.len()
    );
    checked(
        &mut fails,
        &mut checks,
        "trace-1",
        "the glue recorded the routed events",
        rt.len() >= 30,
    );
    let diffs_self = compare(&rt, &rt);
    checked(
        &mut fails,
        &mut checks,
        "trace-2",
        "a trace compared against itself shows no differences",
        diffs_self.is_empty(),
    );
    // Build a reference trace that is the recorded trace with one
    // event's status changed (a synthetic reference, used ONLY to
    // prove the comparator detects a gap — it is not a Win10 trace).
    let mut ref_trace = Trace::new();
    for (i, ev) in rt.events.iter().enumerate() {
        let mut e = ev.clone();
        e.source = TraceSource::Win10;
        if i == 0 {
            e.nt_status = 0xC000_0001; // pretend the reference failed here
        }
        ref_trace.push(e);
    }
    let diffs = compare(&ref_trace, &rt);
    checked(
        &mut fails,
        &mut checks,
        "trace-3",
        "the comparator detects a status gap (1 difference)",
        diffs.len() == 1 && diffs[0].is_status_gap(),
    );
    // Feed that difference to the owning Norn: it must accept it
    // without crashing, and the Norn must still be functional after.
    if let Some(d) = diffs.first() {
        norn::feed_difference(d);
    }
    let (st_after, _h) = create_mutant(true);
    checked(
        &mut fails,
        &mut checks,
        "trace-4",
        "the Norn still dispatches normally after a fed difference",
        st_after == STATUS_SUCCESS,
    );

    // ---- Phase 3b: the Grendel — the diff record's shape ----
    // A verified mismatch becomes a Grendel (the diff record the
    // Norn encounters, with the full footprint: api, expected vs
    // actual, args, values, history, the Linux op underneath,
    // source locations, repro test). A legitimate difference (a
    // different but valid handle) does NOT become a Grendel.
    // NOTE: these use synthetic two-sided traces to prove the
    // Grendel shape + the verified-only rule. A real Win10
    // reference trace is still the blocker (real bare-metal boot +
    // read-only ProcMon capture, not a VM).
    {
        // grendel-1: a status gap (Win10 succeeds, RustyTree fails)
        // is a verified mismatch -> a Grendel with a full footprint.
        let mut w = Trace::new();
        let mut r = Trace::new();
        w.push(TraceEvent::new(
            TraceSource::Win10,
            "NtCreateMutant",
            &[0x1F0001, 1, 0, 0],
            0,
            0x100,
            0,
            1,
        ));
        r.push(TraceEvent::new(
            TraceSource::RustyTree,
            "NtCreateMutant",
            &[0x1F0001, 1, 0, 0],
            0xC000_0034,
            0,
            0,
            1,
        ));
        let diffs = compare(&w, &r);
        let history: Vec<TraceEvent> = w.events.clone();
        let g = diffs
            .first()
            .and_then(|d| grendel_from_difference(d, &history, "norn-integration-test grendel-1"));
        let footprint_ok = match &g {
            Some(g) => {
                g.api_name == "NtCreateMutant"
                    && g.expected_status == 0
                    && g.actual_status == 0xC000_0034
                    && !g.linux_op.is_empty()
                    && g.source_locations.iter().any(|s| s.contains("nt_create_mutant"))
                    && !g.history.is_empty()
                    && !g.repro_test.is_empty()
                    && g.status == GrendelStatus::Active
            }
            None => false,
        };
        checked(
            &mut fails,
            &mut checks,
            "grendel-1",
            "a verified status gap becomes a Grendel with a full footprint",
            diffs.len() == 1 && footprint_ok,
        );
        if let Some(g) = &g {
            println!(
                "  [grendel-1] {} expected 0x{:x} got 0x{:x} | linux_op '{}' | src '{}' | history {} events",
                g.api_name,
                g.expected_status,
                g.actual_status,
                g.linux_op,
                g.source_locations[0],
                g.history.len()
            );
        }

        // grendel-2: a different but valid handle is a legitimate
        // difference, NOT a Grendel.
        let mut w2 = Trace::new();
        let mut r2 = Trace::new();
        w2.push(TraceEvent::new(
            TraceSource::Win10,
            "NtCreateMutant",
            &[0x1F0001, 1, 0, 0],
            0,
            0x100,
            0,
            1,
        ));
        r2.push(TraceEvent::new(
            TraceSource::RustyTree,
            "NtCreateMutant",
            &[0x1F0001, 1, 0, 0],
            0,
            0x200,
            0,
            1,
        ));
        let diffs2 = compare(&w2, &r2);
        let history2: Vec<TraceEvent> = w2.events.clone();
        let g2 = diffs2
            .first()
            .and_then(|d| grendel_from_difference(d, &history2, "norn-integration-test grendel-2"));
        checked(
            &mut fails,
            &mut checks,
            "grendel-2",
            "a different-but-valid handle is NOT a Grendel (legitimate difference)",
            diffs2.len() == 1 && g2.is_none(),
        );

        // grendel-3: a Grendel resolves when a re-comparison shows
        // the difference is gone (the fix survived verification).
        let mut g3 = g.expect("grendel-1 must have produced a Grendel");
        update_grendel_status(&mut g3, false, false);
        checked(
            &mut fails,
            &mut checks,
            "grendel-3",
            "a Grendel resolves when the difference is gone",
            g3.status == GrendelStatus::Resolved,
        );
    }

    // ---- report ----
    println!("[norn-integration-test] checks passed: {}", checks.len());
    for c in &checks {
        println!("  PASS {}", c);
    }
    if fails.is_empty() {
        println!("[norn-integration-test] RESULT: PASS");
    } else {
        println!("[norn-integration-test] checks failed: {}", fails.len());
        for f in &fails {
            println!("  FAIL {}", f);
        }
        println!("[norn-integration-test] RESULT: FAIL");
        exit(1);
    }
}
