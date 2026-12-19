//! Brain tick / reinforcement / decay tests.

use nornnt::brain::BrainState;
use nornnt::genome::Genome;

fn sync_brain() -> (Genome, BrainState) {
    let g = Genome::sync_default(*b"SYNC");
    let b = BrainState::new_from_genome(&g);
    (g, b)
}

#[test]
fn brain_has_five_lobes_and_dendrites() {
    let (g, b) = sync_brain();
    assert_eq!(b.cells.len(), 5);
    assert_eq!(b.cells[0].len(), 16); // perception
    assert_eq!(b.cells[2].len(), 32); // memory
    assert!(!b.dendrites.is_empty(), "brain must be wired");
    assert_eq!(b.drives.len(), 6);
    assert_eq!(b.chemicals.len(), g.biochem.chemicals.len());
}

#[test]
fn reinforce_raises_stw_and_ltw_consolidates() {
    let (_, mut b) = sync_brain();
    let stw0 = b.mean_stw();
    let ltw0 = b.mean_ltw();
    // Repeated positive reinforcement (a subsystem that keeps working).
    for _ in 0..50 {
        b.reinforce(1.0);
    }
    assert!(b.mean_stw() > stw0, "STW must rise on reward");
    assert!(b.mean_ltw() > ltw0, "LTW must consolidate on repeated reward");
}

#[test]
fn reinforce_negative_lowers_stw() {
    let (_, mut b) = sync_brain();
    let stw0 = b.mean_stw();
    for _ in 0..50 {
        b.reinforce(-1.0);
    }
    assert!(b.mean_stw() < stw0, "STW must fall on punishment");
}

#[test]
fn tick_decays_stw_toward_ltw() {
    let (g, mut b) = sync_brain();
    for _ in 0..50 {
        b.reinforce(1.0);
    }
    let stw_high = b.mean_stw();
    let ltw = b.mean_ltw();
    assert!(stw_high > ltw, "STW should sit above LTW after reward");
    // Many ticks with no reinforcement: STW must drift back toward LTW.
    for _ in 0..200 {
        b.tick(&g);
    }
    let stw_after = b.mean_stw();
    assert!(
        stw_after < stw_high,
        "STW must decay toward LTW: {} -> {} (LTW {})",
        stw_high,
        stw_after,
        ltw
    );
    assert!(b.tick_count == 200);
}

#[test]
fn activate_runs_and_returns_decision_cells() {
    let (g, mut b) = sync_brain();
    // A perception vector: api class 0 (mutant), named, caller bucket.
    let perception = [200u8, 255, 42, 0, 0, 0, 0, 0];
    let decision = b.activate(&g, &perception);
    assert_eq!(decision.len(), 8, "decision lobe has 8 cells");
}

#[test]
fn brain_state_roundtrip() {
    let (g, mut b) = sync_brain();
    for _ in 0..10 {
        b.reinforce(1.0);
        b.tick(&g);
    }
    let bytes = b.to_bytes();
    let back = BrainState::from_bytes(&bytes).expect("roundtrip must parse");
    assert_eq!(back, b);
    assert_eq!(back.tick_count, 10);
}
