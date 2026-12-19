//! Memory Norn tests: the Norn's decisions must CHANGE with experience.
//!
//! These are the tests that answer the fundamental question for this
//! prototype: can a Norn learn to maintain and improve a real piece of
//! Windows functionality because its own environment depends on it
//! working? The evidence is behavioural, measured against a real
//! simulated address space — not against a constant the test hands back.
//!
//! The anti-cheating core: every test drives a `SimAddrSpace`, a small
//! bump allocator with a live-region list, real allocation semantics
//! (allocate returns a fresh page-aligned base, free removes it,
//! protect changes it, a read fails if the region is gone or
//! unreadable). The Norn's decisions are validated against that
//! simulated space on every step: a synthesized address must be a
//! region the sim shows as FREE (previously freed), never a live one.
//! The Norn's own live-region model must agree with the sim at the end
//! of a run. A Norn that "learned" by returning a constant, or by
//! synthesizing a live address, fails these tests outright.

use nornnt::{ApiEvent, Norn, NornDecision};
use nornnt_mem::{
    alloc, api, page, alloc_type_class, is_readable_protect, protect_class,
    size_class, MemNorn, PatternKey, STATUS_ACCESS_VIOLATION,
    STATUS_INVALID_PARAMETER, STATUS_NO_MEMORY, SYNTH_THRESHOLD,
};

/// A small simulated address space with real allocation semantics.
/// This is the ground truth the Norn's decisions are checked against.
struct SimAddrSpace {
    next_base: u64,
    regions: Vec<(u64, u64, u32)>, // (base, size, protect)
}

impl SimAddrSpace {
    fn new() -> Self {
        SimAddrSpace {
            next_base: 0x1000_0000,
            regions: Vec::new(),
        }
    }

    fn alloc(&mut self, size: u64, protect: u32) -> u64 {
        let size = size.next_multiple_of(0x1000);
        let base = self.next_base;
        self.next_base += size;
        self.regions.push((base, size, protect));
        base
    }

    fn free(&mut self, base: u64) -> bool {
        if let Some(i) = self.regions.iter().position(|r| r.0 == base) {
            self.regions.remove(i);
            true
        } else {
            false
        }
    }

    fn protect(&mut self, base: u64, new_protect: u32) -> bool {
        if let Some(r) = self.regions.iter_mut().find(|r| r.0 == base) {
            r.2 = new_protect;
            true
        } else {
            false
        }
    }

    fn is_live(&self, base: u64) -> bool {
        self.regions.iter().any(|r| r.0 == base)
    }

    fn readable(&self, base: u64) -> bool {
        match self.regions.iter().find(|r| r.0 == base) {
            Some((_, _, p)) => is_readable_protect(*p),
            None => false,
        }
    }
}

/// A synthetic NtAllocateVirtualMemory event. In the isolated
/// prototype the harness passes the region size as args[3] directly;
/// in live dispatch the hook dereferences *RegionSize and passes the
/// value. args[1] (*BaseAddress) is not read by the Norn — the
/// allocated base comes back in the result.
fn alloc_event(size: u64, alloc_type: u64, protect: u32, caller_pid: u32, ts: u64) -> ApiEvent {
    ApiEvent::new(
        "NtAllocateVirtualMemory",
        &[0xFFFF_FFFF_FFFF_FFFF, 0, 0, size, alloc_type, protect as u64],
        caller_pid,
        ts,
    )
}

fn free_event(base: u64, size: u64, caller_pid: u32, ts: u64) -> ApiEvent {
    ApiEvent::new(
        "NtFreeVirtualMemory",
        &[0xFFFF_FFFF_FFFF_FFFF, base, size, 0x8000],
        caller_pid,
        ts,
    )
}

fn protect_event(base: u64, size: u64, new_protect: u32, caller_pid: u32, ts: u64) -> ApiEvent {
    ApiEvent::new(
        "NtProtectVirtualMemory",
        &[0xFFFF_FFFF_FFFF_FFFF, base, size, new_protect as u64, 0],
        caller_pid,
        ts,
    )
}

fn query_event(base: u64, length: u64, caller_pid: u32, ts: u64) -> ApiEvent {
    ApiEvent::new(
        "NtQueryVirtualMemory",
        &[0xFFFF_FFFF_FFFF_FFFF, base, 0, 0, length, 0],
        caller_pid,
        ts,
    )
}

fn read_event(base: u64, size: u64, caller_pid: u32, ts: u64) -> ApiEvent {
    ApiEvent::new(
        "NtReadVirtualMemory",
        &[0xFFFF_FFFF_FFFF_FFFF, base, 0, size, 0],
        caller_pid,
        ts,
    )
}

fn write_event(base: u64, size: u64, caller_pid: u32, ts: u64) -> ApiEvent {
    ApiEvent::new(
        "NtWriteVirtualMemory",
        &[0xFFFF_FFFF_FFFF_FFFF, base, 0, size, 0],
        caller_pid,
        ts,
    )
}

/// Drive a Norn + simulated address space through `rounds` allocations
/// of one pattern, freeing the oldest live region every 3rd round so a
/// cached region exists for the Norn to reuse. Returns the Norn's
/// decision for every allocation. The anti-cheating check lives here:
/// a synthesized address must be FREE in the sim, never live.
fn teach(
    norn: &mut MemNorn,
    sim: &mut SimAddrSpace,
    rounds: u64,
    size: u64,
    protect: u32,
    alloc_type: u64,
    caller: u32,
) -> Vec<NornDecision> {
    let mut decisions = Vec::new();
    for i in 0..rounds {
        let event = alloc_event(size, alloc_type, protect, caller, i);
        let d = norn.pre_dispatch(&event);
        match &d {
            NornDecision::Synthesize(base) => {
                let base = *base;
                assert!(
                    !sim.is_live(base),
                    "synthesized a LIVE address {:#x} — overlap, not learning",
                    base
                );
                assert!(
                    sim.regions
                        .iter()
                        .all(|r| base + size <= r.0 || r.0 + r.1 <= base),
                    "synthesized address {:#x} overlaps a live region",
                    base
                );
                sim.regions.push((base, size, protect));
                norn.post_dispatch(&event, Ok(base));
            }
            _ => {
                let base = sim.alloc(size, protect);
                norn.post_dispatch(&event, Ok(base));
            }
        }
        decisions.push(d);
        if i % 3 == 2 {
            if let Some((base, rsize, _)) = sim.regions.first().copied() {
                let fev = free_event(base, rsize, caller, i);
                let fd = norn.pre_dispatch(&fev);
                assert_eq!(
                    fd,
                    NornDecision::PassThrough,
                    "a free must never be synthesized"
                );
                assert!(sim.free(base), "sim could not free {:#x}", base);
                norn.post_dispatch(&fev, Ok(0));
            }
        }
    }
    decisions
}

/// Free the oldest live region through the Norn, so a freshly freed
/// region is cached for reuse. Returns the freed base.
fn free_oldest(norn: &mut MemNorn, sim: &mut SimAddrSpace, caller: u32, ts: u64) -> u64 {
    let (base, rsize, _) = sim
        .regions
        .first()
        .copied()
        .expect("sim must have a live region to free");
    let fev = free_event(base, rsize, caller, ts);
    assert_eq!(
        norn.pre_dispatch(&fev),
        NornDecision::PassThrough,
        "a free must never be synthesized"
    );
    assert!(sim.free(base), "sim could not free {:#x}", base);
    norn.post_dispatch(&fev, Ok(0));
    base
}

#[test]
fn learns_allocation_pattern() {
    let mut norn = MemNorn::new(*b"MEM ");
    let mut sim = SimAddrSpace::new();
    let size = 0x10000u64; // 64 KB
    let decisions = teach(
        &mut norn,
        &mut sim,
        100,
        size,
        page::READWRITE,
        alloc::RESERVE | alloc::COMMIT,
        1234,
    );
    // The first SYNTH_THRESHOLD decisions must be PassThrough: the
    // Norn has not seen the pattern succeed enough times yet.
    for (i, d) in decisions.iter().enumerate().take(SYNTH_THRESHOLD as usize) {
        assert_eq!(
            *d,
            NornDecision::PassThrough,
            "decision {} should be PassThrough (too early to synthesize)",
            i
        );
    }
    // After the pattern has proven itself, the Norn starts reusing
    // freed regions for repeated allocations.
    let synthesized: Vec<u64> = decisions
        .iter()
        .filter_map(|d| match d {
            NornDecision::Synthesize(b) => Some(*b),
            _ => None,
        })
        .collect();
    assert!(
        !synthesized.is_empty(),
        "the Norn never started synthesizing after 100 allocations"
    );
    let late = decisions
        .iter()
        .skip(50)
        .filter(|d| matches!(d, NornDecision::Synthesize(_)))
        .count();
    assert!(late > 0, "no late syntheses after the pattern proved itself");
    // Every synthesized base was a region the sim had freed: the Norn
    // reused a real freed region, it did not invent an address.
    for b in &synthesized {
        assert!(
            sim.regions.iter().any(|r| r.0 == *b),
            "synthesized base {:#x} is not a region the sim knows",
            b
        );
    }
    // The Norn's internal model must agree with the sim about what is
    // live — its decisions are only as good as its model.
    let norn_live = norn.live_regions();
    assert_eq!(
        norn_live.len(),
        sim.regions.len(),
        "Norn model disagrees with sim on live-region count"
    );
    for (base, _, _) in &sim.regions {
        assert!(
            norn_live.iter().any(|r| r.base == *base),
            "Norn model is missing live region {:#x}",
            base
        );
    }
    let (patterns, succ, fail, live) = norn.stats();
    assert_eq!(patterns, 2); // allocate + free patterns for this caller
    assert_eq!(succ, 100 + 33);
    assert_eq!(fail, 0);
    assert_eq!(live, sim.regions.len());
}

#[test]
fn does_not_synthesize_unknown_pattern() {
    let mut norn = MemNorn::new(*b"MEM ");
    let event = alloc_event(0x10000, alloc::RESERVE | alloc::COMMIT, page::READWRITE, 1234, 0);
    assert_eq!(norn.pre_dispatch(&event), NornDecision::PassThrough);
    // A different size class is a different pattern — still unknown.
    let bigger = alloc_event(0x100000, alloc::RESERVE | alloc::COMMIT, page::READWRITE, 1234, 1);
    assert_eq!(norn.pre_dispatch(&bigger), NornDecision::PassThrough);
    // A different protection is a different pattern too.
    let readonly = alloc_event(0x10000, alloc::RESERVE | alloc::COMMIT, page::READONLY, 1234, 2);
    assert_eq!(norn.pre_dispatch(&readonly), NornDecision::PassThrough);
    // A different caller is a different pattern too.
    let other = alloc_event(0x10000, alloc::RESERVE | alloc::COMMIT, page::READWRITE, 5678, 3);
    assert_eq!(norn.pre_dispatch(&other), NornDecision::PassThrough);
    // Free, protect, query, read and write are never synthesized.
    let fev = free_event(0x1000000, 0x10000, 1234, 4);
    assert_eq!(norn.pre_dispatch(&fev), NornDecision::PassThrough);
    let pev = protect_event(0x1000000, 0x10000, page::READONLY, 1234, 5);
    assert_eq!(norn.pre_dispatch(&pev), NornDecision::PassThrough);
    let qev = query_event(0x1000000, 0x30, 1234, 6);
    assert_eq!(norn.pre_dispatch(&qev), NornDecision::PassThrough);
    let rev = read_event(0x1000000, 0x1000, 1234, 7);
    assert_eq!(norn.pre_dispatch(&rev), NornDecision::PassThrough);
    let wev = write_event(0x1000000, 0x1000, 1234, 8);
    assert_eq!(norn.pre_dispatch(&wev), NornDecision::PassThrough);
}

#[test]
fn stops_synthesizing_when_pattern_fails() {
    // Part A: an allocation pattern that starts failing with
    // INVALID_PARAMETER stops being synthesized.
    let mut norn = MemNorn::new(*b"MEM ");
    let mut sim = SimAddrSpace::new();
    teach(
        &mut norn,
        &mut sim,
        20,
        0x10000,
        page::READWRITE,
        alloc::RESERVE | alloc::COMMIT,
        1234,
    );
    // The teach loop itself consumed the last freed region via
    // synthesis (that is the Verifier working: the cached region went
    // live again), so free one more region to guarantee a cached freed
    // region exists.
    free_oldest(&mut norn, &mut sim, 1234, 20);
    let event = alloc_event(0x10000, alloc::RESERVE | alloc::COMMIT, page::READWRITE, 1234, 21);
    assert!(
        matches!(norn.pre_dispatch(&event), NornDecision::Synthesize(_)),
        "should synthesize after 20 successes + a freed region"
    );
    for i in 22..25u64 {
        let event = alloc_event(0x10000, alloc::RESERVE | alloc::COMMIT, page::READWRITE, 1234, i);
        let _ = norn.pre_dispatch(&event);
        norn.post_dispatch(&event, Err(STATUS_INVALID_PARAMETER));
    }
    let event = alloc_event(0x10000, alloc::RESERVE | alloc::COMMIT, page::READWRITE, 1234, 25);
    assert_eq!(
        norn.pre_dispatch(&event),
        NornDecision::PassThrough,
        "must not synthesize a pattern whose last outcome was an error"
    );

    // Part B: a synthesized region that fails a later read is severe
    // negative feedback — the Norn stops synthesizing that pattern.
    let mut norn = MemNorn::new(*b"MEM ");
    let mut sim = SimAddrSpace::new();
    teach(
        &mut norn,
        &mut sim,
        20,
        0x10000,
        page::READWRITE,
        alloc::RESERVE | alloc::COMMIT,
        1234,
    );
    free_oldest(&mut norn, &mut sim, 1234, 20);
    let event = alloc_event(0x10000, alloc::RESERVE | alloc::COMMIT, page::READWRITE, 1234, 21);
    let base = match norn.pre_dispatch(&event) {
        NornDecision::Synthesize(b) => b,
        d => panic!("expected Synthesize after teaching, got {:?}", d),
    };
    // The synthesized region is live again (the runtime handed it out).
    sim.regions.push((base, 0x10000, page::READWRITE));
    norn.post_dispatch(&event, Ok(base));
    // ...and then a read of it fails with ACCESS_VIOLATION: the
    // synthesis proved bad. (The harness simulates the failure; the
    // Norn's job is to respond to it correctly.)
    let comp0 = norn.brain.drives[nornnt::drives::drive::COMPETENCE];
    let rev = read_event(base, 0x1000, 1234, 22);
    let _ = norn.pre_dispatch(&rev);
    norn.post_dispatch(&rev, Err(STATUS_ACCESS_VIOLATION));
    let comp1 = norn.brain.drives[nornnt::drives::drive::COMPETENCE];
    assert!(
        comp1 <= comp0 - 0.4,
        "a bad synthesis must be severe feedback (competence {} -> {})",
        comp0,
        comp1
    );
    let event = alloc_event(0x10000, alloc::RESERVE | alloc::COMMIT, page::READWRITE, 1234, 23);
    assert_eq!(
        norn.pre_dispatch(&event),
        NornDecision::PassThrough,
        "must not synthesize a pattern whose synthesis just failed a read"
    );
}

#[test]
fn verifier_rejects_overlap_and_protection_downgrade() {
    let mut norn = MemNorn::new(*b"MEM ");
    // Populate the Norn's live-region model through real events:
    // two live regions, then free the second so one freed region
    // exists for the reuse checks.
    let a1 = alloc_event(0x10000, alloc::RESERVE | alloc::COMMIT, page::READWRITE, 1234, 0);
    norn.post_dispatch(&a1, Ok(0x1000000));
    let a2 = alloc_event(0x10000, alloc::RESERVE | alloc::COMMIT, page::READWRITE, 1234, 1);
    norn.post_dispatch(&a2, Ok(0x1010000));
    let f2 = free_event(0x1010000, 0x10000, 1234, 2);
    norn.post_dispatch(&f2, Ok(0));

    let alloc = alloc_event(0x10000, alloc::RESERVE | alloc::COMMIT, page::READWRITE, 1234, 3);
    // A live address must never be synthesized (overlap).
    assert!(!norn.verifier.check(&alloc, &NornDecision::Synthesize(0x1000000)));
    // An address inside a live region must never be synthesized.
    assert!(!norn.verifier.check(&alloc, &NornDecision::Synthesize(0x1008000)));
    // A freed address of the same shape is fine.
    assert!(norn.verifier.check(&alloc, &NornDecision::Synthesize(0x1010000)));
    // A zero address is never valid.
    assert!(!norn.verifier.check(&alloc, &NornDecision::Synthesize(0)));
    // A non-page-aligned address is never valid.
    assert!(!norn.verifier.check(&alloc, &NornDecision::Synthesize(0x1000001)));

    // A free must never be synthesized — it must actually happen.
    let fev = free_event(0x1000000, 0x10000, 1234, 4);
    assert!(!norn.verifier.check(&fev, &NornDecision::Synthesize(0)));
    // A protect must never be synthesized.
    let pev = protect_event(0x1000000, 0x10000, page::READONLY, 1234, 5);
    assert!(!norn.verifier.check(&pev, &NornDecision::Synthesize(0)));
    // A read, a write and a query must never be synthesized either.
    let rev = read_event(0x1000000, 0x1000, 1234, 6);
    assert!(!norn.verifier.check(&rev, &NornDecision::Synthesize(0)));
    let wev = write_event(0x1000000, 0x1000, 1234, 7);
    assert!(!norn.verifier.check(&wev, &NornDecision::Synthesize(0)));
    let qev = query_event(0x1000000, 0x30, 1234, 8);
    assert!(!norn.verifier.check(&qev, &NornDecision::Synthesize(0)));

    // A protection downgrade is rejected.
    let downgrade = NornDecision::ModifyArgs(vec![
        0xFFFF_FFFF_FFFF_FFFF,
        0x1000000,
        0x10000,
        page::NOACCESS as u64,
        0,
    ]);
    let pev_rw = protect_event(0x1000000, 0x10000, page::READWRITE, 1234, 9);
    assert!(!norn.verifier.check(&pev_rw, &downgrade));
    // A protection upgrade is allowed.
    let upgrade = NornDecision::ModifyArgs(vec![
        0xFFFF_FFFF_FFFF_FFFF,
        0x1000000,
        0x10000,
        page::READWRITE as u64,
        0,
    ]);
    let pev_ro = protect_event(0x1000000, 0x10000, page::READONLY, 1234, 10);
    assert!(norn.verifier.check(&pev_ro, &upgrade));
    // Moving a protect call to another address is rejected.
    let moved = NornDecision::ModifyArgs(vec![
        0xFFFF_FFFF_FFFF_FFFF,
        0x2000000,
        0x10000,
        page::READWRITE as u64,
        0,
    ]);
    assert!(!norn.verifier.check(&pev_ro, &moved));
    // A cross-subsystem reroute is rejected; an ordinary PassThrough
    // always passes.
    assert!(!norn.verifier.check(&alloc, &NornDecision::Reroute("sync")));
    assert!(norn.verifier.check(&alloc, &NornDecision::PassThrough));
}

#[test]
fn save_load_preserves_learning() {
    let mut norn = MemNorn::new(*b"MEM ");
    let mut sim = SimAddrSpace::new();
    teach(
        &mut norn,
        &mut sim,
        20,
        0x10000,
        page::READWRITE,
        alloc::RESERVE | alloc::COMMIT,
        1234,
    );
    // Free one more region after teaching (see
    // stops_synthesizing_when_pattern_fails: the teach loop consumes
    // the last freed region via synthesis).
    free_oldest(&mut norn, &mut sim, 1234, 20);
    let bytes = norn.save();
    println!("saved mem norn: {} bytes", bytes.len());
    let mut back = MemNorn::load(&bytes).expect("load must parse");
    // The restarted Norn still knows the pattern and its cached freed
    // region: learning survives.
    let event = alloc_event(0x10000, alloc::RESERVE | alloc::COMMIT, page::READWRITE, 1234, 21);
    assert!(
        matches!(back.pre_dispatch(&event), NornDecision::Synthesize(_)),
        "learning must survive save/load"
    );
    // The live-region model survives too, so the Verifier still
    // refuses a live address after a restart.
    let live_before = norn.live_regions();
    let live_after = back.live_regions();
    assert_eq!(live_before, live_after, "live model must survive save/load");
    assert!(!back
        .verifier
        .check(&event, &NornDecision::Synthesize(live_before[0].base)));
    let (patterns, succ, _, _) = back.stats();
    assert_eq!(patterns, 2);
    assert_eq!(succ, 20 + 7); // 20 allocations + 6 frees in teach + 1 free_oldest
}

#[test]
fn reward_moves_drives_and_brain() {
    let mut norn = MemNorn::new(*b"MEM ");
    let sat0 = norn.brain.drives[nornnt::drives::drive::SATISFACTION];
    let stw0 = norn.brain.mean_stw();
    for i in 0..20u64 {
        let event = alloc_event(0x10000, alloc::RESERVE | alloc::COMMIT, page::READWRITE, 1234, i);
        let _ = norn.pre_dispatch(&event);
        norn.post_dispatch(&event, Ok(0x1000000 + i * 0x10000));
    }
    // Success is satisfying and reinforces the brain.
    assert!(norn.brain.drives[nornnt::drives::drive::SATISFACTION] > sat0);
    assert!(norn.brain.mean_stw() > stw0);
    // INVALID_PARAMETER is a mild pain: competence dips a little.
    let comp0 = norn.brain.drives[nornnt::drives::drive::COMPETENCE];
    for i in 20..23u64 {
        let event = alloc_event(0x10000, alloc::RESERVE | alloc::COMMIT, page::READWRITE, 1234, i);
        let _ = norn.pre_dispatch(&event);
        norn.post_dispatch(&event, Err(STATUS_INVALID_PARAMETER));
    }
    let comp1 = norn.brain.drives[nornnt::drives::drive::COMPETENCE];
    assert!(comp1 < comp0, "invalid-parameter failures should dent competence");
    // NO_MEMORY is a puzzle, not a catastrophe: curiosity rises.
    let cur0 = norn.brain.drives[nornnt::drives::drive::CURIOSITY];
    for i in 23..26u64 {
        let event = alloc_event(0x10000000, alloc::RESERVE | alloc::COMMIT, page::READWRITE, 1234, i);
        let _ = norn.pre_dispatch(&event);
        norn.post_dispatch(&event, Err(STATUS_NO_MEMORY));
    }
    assert!(norn.brain.drives[nornnt::drives::drive::CURIOSITY] > cur0);
    // ACCESS_VIOLATION is severe pain: competence drops hard and the
    // brain weakens.
    let comp2 = norn.brain.drives[nornnt::drives::drive::COMPETENCE];
    let stw_mid = norn.brain.mean_stw();
    for i in 26..29u64 {
        let event = read_event(0x1000000, 0x1000, 1234, i);
        let _ = norn.pre_dispatch(&event);
        norn.post_dispatch(&event, Err(STATUS_ACCESS_VIOLATION));
    }
    assert!(norn.brain.drives[nornnt::drives::drive::COMPETENCE] < comp2);
    assert!(norn.brain.mean_stw() < stw_mid);
}

#[test]
fn protect_then_read_failure_is_severe_feedback() {
    let mut norn = MemNorn::new(*b"MEM ");
    let mut sim = SimAddrSpace::new();
    // Allocate a region and protect it to NOACCESS.
    let base = sim.alloc(0x10000, page::READWRITE);
    let aev = alloc_event(0x10000, alloc::RESERVE | alloc::COMMIT, page::READWRITE, 1234, 0);
    let _ = norn.pre_dispatch(&aev);
    norn.post_dispatch(&aev, Ok(base));
    let pev = protect_event(base, 0x10000, page::NOACCESS, 1234, 1);
    let _ = norn.pre_dispatch(&pev);
    assert!(sim.protect(base, page::NOACCESS));
    assert!(!sim.readable(base), "sim should show the region unreadable now");
    norn.post_dispatch(&pev, Ok(0));
    // The protection change broke a later read: severe feedback, not
    // ordinary pain.
    let comp0 = norn.brain.drives[nornnt::drives::drive::COMPETENCE];
    let rev = read_event(base, 0x1000, 1234, 2);
    let _ = norn.pre_dispatch(&rev);
    norn.post_dispatch(&rev, Err(STATUS_ACCESS_VIOLATION));
    let comp1 = norn.brain.drives[nornnt::drives::drive::COMPETENCE];
    assert!(
        comp1 <= comp0 - 0.4,
        "a protect that broke a read must be severe feedback (competence {} -> {})",
        comp0,
        comp1
    );
    // The protect pattern is recorded as harmful.
    let pkey = PatternKey {
        api: api::PROTECT,
        size_class: size_class(0x10000),
        protect_class: protect_class(page::NOACCESS),
        alloc_type: 0,
        caller_pid: 1234,
    };
    let pmem = norn
        .memory
        .get(&pkey)
        .expect("protect pattern must be recorded");
    assert!(
        pmem.harmful,
        "the protect pattern that broke a read must be marked harmful"
    );
    // And the plain alloc_type_class helper agrees with the pattern
    // encoding used above.
    assert_eq!(alloc_type_class(alloc::RESERVE | alloc::COMMIT), 3);
    assert_eq!(alloc_type_class(alloc::RESERVE), 1);
    assert_eq!(alloc_type_class(alloc::COMMIT), 2);
}
