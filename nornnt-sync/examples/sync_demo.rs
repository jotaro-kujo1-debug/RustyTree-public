//! Demo: watch the Sync Norn learn in real time.
//!
//! Run with: cargo run --example sync_demo
//! Feeds the Norn 120 synthetic NtCreateMutant events (a named mutex from
//! one caller, always succeeding) and prints when its decisions change.

use nornnt::{ApiEvent, Norn, NornDecision};
use nornnt_sync::SyncNorn;

fn main() {
    let mut norn = SyncNorn::new(*b"SYNC");
    println!("Sync Norn learning to maintain NtCreateMutant");
    println!("{:>5} {:>14} {:>10} {:>8}", "event", "decision", "mean_stw", "satisfaction");
    let mut last_decision = NornDecision::PassThrough;
    for i in 0..120u64 {
        let event = ApiEvent::new(
            "NtCreateMutant",
            &[0x1F0001, 0x1000, 0, 0],
            1234,
            i,
        );
        let d = norn.pre_dispatch(&event);
        if d != last_decision || i < 3 || i == 119 {
            println!(
                "{:>5} {:>14?} {:>10.1} {:>8.2}",
                i,
                d,
                norn.brain.mean_stw(),
                norn.brain.drives[nornnt::drives::drive::SATISFACTION]
            );
        }
        last_decision = d.clone();
        norn.post_dispatch(&event, Ok(0x100 + i));
        if i % 10 == 9 {
            norn.tick();
        }
    }
    let (patterns, succ, fail) = norn.stats();
    println!(
        "learned patterns: {}, successes: {}, failures: {}, mean_stw: {:.1}, mean_ltw: {:.1}",
        patterns,
        succ,
        fail,
        norn.brain.mean_stw(),
        norn.brain.mean_ltw()
    );
    println!("genome size: {} bytes", norn.genome.to_bytes().len());
    println!("saved size: {} bytes", norn.save().len());
}
