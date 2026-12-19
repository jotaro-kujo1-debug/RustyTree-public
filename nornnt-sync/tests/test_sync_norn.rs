//! Sync Norn tests: the Norn's decisions must CHANGE with experience.
//!
//! These are the tests that answer the fundamental question for this
//! prototype: can a Norn learn to maintain and improve a real piece of
//! Windows functionality because its own environment depends on it working?
//! The evidence is behavioural: feed the Norn a stream of synthetic
//! NtCreateMutant events and show its pre_dispatch decisions change from
//! PassThrough to Synthesize once a pattern has proven itself — and that
//! it never synthesizes a pattern it has not seen succeed.

use nornnt::{ApiEvent, Norn, NornDecision};
use nornnt_sync::{SyncNorn, STATUS_OBJECT_NAME_NOT_FOUND, SYNTH_THRESHOLD};

/// A synthetic NtCreateMutant event: args[1] nonzero means a named object
/// (the ObjectAttributes pointer), caller 1234 is "Notepad".
fn mutant_event(named: bool, caller_pid: u32, ts: u64) -> ApiEvent {
    ApiEvent::new(
        "NtCreateMutant",
        &[0x1F0001, if named { 0x1000 } else { 0 }, 0, 0],
        caller_pid,
        ts,
    )
}

#[test]
fn learns_named_mutex_pattern() {
    let mut norn = SyncNorn::new(*b"SYNC");
    let mut decisions: Vec<NornDecision> = Vec::new();
    // Feed 100 identical successful CreateMutexExW calls.
    for i in 0..100u64 {
        let event = mutant_event(true, 1234, i);
        let d = norn.pre_dispatch(&event);
        decisions.push(d);
        norn.post_dispatch(&event, Ok(0x100 + i));
    }
    // The first SYNTH_THRESHOLD decisions must be PassThrough: the Norn
    // has not seen the pattern succeed enough times yet.
    for (i, d) in decisions.iter().enumerate().take(SYNTH_THRESHOLD as usize) {
        assert_eq!(
            *d,
            NornDecision::PassThrough,
            "decision {} should be PassThrough (too early to synthesize)",
            i
        );
    }
    // After the pattern has proven itself, the Norn starts synthesizing
    // the cached handle instead of calling the real handler.
    let late_synthesizes = decisions
        .iter()
        .skip(50)
        .filter(|d| matches!(d, NornDecision::Synthesize(_)))
        .count();
    assert!(
        late_synthesizes > 0,
        "the Norn never started synthesizing after 100 successes"
    );
    // And the synthesized value is the last real handle it saw.
    let event = mutant_event(true, 1234, 100);
    assert_eq!(
        norn.pre_dispatch(&event),
        NornDecision::Synthesize(0x100 + 99),
        "synthesized handle must be the last real handle"
    );
    let (patterns, succ, fail) = norn.stats();
    assert_eq!(patterns, 1);
    assert_eq!(succ, 100);
    assert_eq!(fail, 0);
}

#[test]
fn does_not_synthesize_unknown_pattern() {
    let mut norn = SyncNorn::new(*b"SYNC");
    let event = mutant_event(true, 1234, 0);
    assert_eq!(norn.pre_dispatch(&event), NornDecision::PassThrough);
    // A different caller is a different pattern — still unknown.
    let other = mutant_event(true, 5678, 1);
    assert_eq!(norn.pre_dispatch(&other), NornDecision::PassThrough);
    // An unnamed mutex is a different pattern too.
    let unnamed = mutant_event(false, 1234, 2);
    assert_eq!(norn.pre_dispatch(&unnamed), NornDecision::PassThrough);
}

#[test]
fn does_not_synthesize_after_name_not_found() {
    let mut norn = SyncNorn::new(*b"SYNC");
    // Teach it the pattern with 20 successes first.
    for i in 0..20u64 {
        let event = mutant_event(true, 1234, i);
        let _ = norn.pre_dispatch(&event);
        norn.post_dispatch(&event, Ok(0x200 + i));
    }
    let event = mutant_event(true, 1234, 20);
    assert_eq!(
        norn.pre_dispatch(&event),
        NornDecision::Synthesize(0x200 + 19),
        "should synthesize after 20 successes"
    );
    // Now the named object stops existing: NAME_NOT_FOUND.
    for i in 21..25u64 {
        let event = mutant_event(true, 1234, i);
        let _ = norn.pre_dispatch(&event);
        norn.post_dispatch(&event, Err(STATUS_OBJECT_NAME_NOT_FOUND));
    }
    // The Norn must stop synthesizing this pattern: the world changed.
    let event = mutant_event(true, 1234, 25);
    assert_eq!(
        norn.pre_dispatch(&event),
        NornDecision::PassThrough,
        "must not synthesize a pattern whose last outcome was NAME_NOT_FOUND"
    );
}

#[test]
fn reward_moves_drives_and_brain() {
    let mut norn = SyncNorn::new(*b"SYNC");
    let sat0 = norn.brain.drives[nornnt::drives::drive::SATISFACTION];
    let stw0 = norn.brain.mean_stw();
    for i in 0..20u64 {
        let event = mutant_event(true, 1234, i);
        let _ = norn.pre_dispatch(&event);
        norn.post_dispatch(&event, Ok(0x300 + i));
    }
    // Success is satisfying and reinforces the brain.
    assert!(norn.brain.drives[nornnt::drives::drive::SATISFACTION] > sat0);
    assert!(norn.brain.mean_stw() > stw0);
    // Failure is painful: competence drops and the brain weakens.
    let comp0 = norn.brain.drives[nornnt::drives::drive::COMPETENCE];
    let stw_mid = norn.brain.mean_stw();
    for i in 20..25u64 {
        let event = mutant_event(true, 1234, i);
        let _ = norn.pre_dispatch(&event);
        norn.post_dispatch(&event, Err(0xC0000001));
    }
    assert!(norn.brain.drives[nornnt::drives::drive::COMPETENCE] < comp0);
    assert!(norn.brain.mean_stw() < stw_mid);
    // A NAME_NOT_FOUND failure is different: it is a puzzle, not a
    // catastrophe — curiosity rises ("why did this fail?").
    let cur0 = norn.brain.drives[nornnt::drives::drive::CURIOSITY];
    for i in 25..28u64 {
        let event = mutant_event(true, 1234, i);
        let _ = norn.pre_dispatch(&event);
        norn.post_dispatch(&event, Err(STATUS_OBJECT_NAME_NOT_FOUND));
    }
    assert!(norn.brain.drives[nornnt::drives::drive::CURIOSITY] > cur0);
}

#[test]
fn save_load_preserves_learning() {
    let mut norn = SyncNorn::new(*b"SYNC");
    for i in 0..20u64 {
        let event = mutant_event(true, 1234, i);
        let _ = norn.pre_dispatch(&event);
        norn.post_dispatch(&event, Ok(0x400 + i));
    }
    let bytes = norn.save();
    println!("saved sync norn: {} bytes", bytes.len());
    let mut back = SyncNorn::load(&bytes).expect("load must parse");
    // The restarted Norn still knows the pattern: learning survives.
    let event = mutant_event(true, 1234, 20);
    assert_eq!(
        back.pre_dispatch(&event),
        NornDecision::Synthesize(0x400 + 19),
        "learning must survive save/load"
    );
    let (patterns, succ, _) = back.stats();
    assert_eq!(patterns, 1);
    assert_eq!(succ, 20);
}

#[test]
fn verifier_rejects_zero_handle_and_cross_subsystem() {
    let norn = SyncNorn::new(*b"SYNC");
    let event = mutant_event(true, 1234, 0);
    assert!(!norn.verifier.check(&event, &NornDecision::Synthesize(0)));
    assert!(!norn.verifier.check(&event, &NornDecision::Reroute("mem")));
    assert!(norn.verifier.check(&event, &NornDecision::PassThrough));
    assert!(norn.verifier.check(&event, &NornDecision::Synthesize(0x1234)));
}
