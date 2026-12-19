//! Memory Norn demo: a stream of allocation/free/protect/read events
//! through the Norn, against a small simulated address space. Shows the
//! Norn's decisions changing with experience, and a protection change
//! that breaks a later read earning severe negative feedback.
//!
//! Run: `cargo run --example mem_demo`

use nornnt::{ApiEvent, Norn, NornDecision};
use nornnt_mem::{alloc, api, page, MemNorn, STATUS_ACCESS_VIOLATION};

/// Minimal simulated address space (same shape as the test harness).
struct Sim {
    next_base: u64,
    regions: Vec<(u64, u64, u32)>,
}

impl Sim {
    fn new() -> Self {
        Sim {
            next_base: 0x1000_0000,
            regions: Vec::new(),
        }
    }
    fn alloc(&mut self, size: u64, protect: u32) -> u64 {
        let base = self.next_base;
        self.next_base += size;
        self.regions.push((base, size, protect));
        base
    }
    fn free(&mut self, base: u64) {
        self.regions.retain(|r| r.0 != base);
    }
    fn is_live(&self, base: u64) -> bool {
        self.regions.iter().any(|r| r.0 == base)
    }
}

fn alloc_event(size: u64, caller: u32, ts: u64) -> ApiEvent {
    ApiEvent::new(
        "NtAllocateVirtualMemory",
        &[
            0xFFFF_FFFF_FFFF_FFFF,
            0,
            0,
            size,
            alloc::RESERVE | alloc::COMMIT,
            page::READWRITE as u64,
        ],
        caller,
        ts,
    )
}

fn main() {
    let mut norn = MemNorn::new(*b"MEM ");
    let mut sim = Sim::new();
    let mut synthesized = 0u32;
    let mut first_synth: Option<u64> = None;

    // 120 allocations of the same shape, freeing the oldest region
    // every 3rd round so a cached region exists to reuse.
    for i in 0..120u64 {
        let event = alloc_event(0x10000, 1234, i);
        let d = norn.pre_dispatch(&event);
        match d {
            NornDecision::Synthesize(base) => {
                assert!(!sim.is_live(base), "demo: synthesized a live address");
                if first_synth.is_none() {
                    first_synth = Some(i);
                    println!("round {}: first Synthesize({:#x})", i, base);
                }
                synthesized += 1;
                sim.regions.push((base, 0x10000, page::READWRITE));
                norn.post_dispatch(&event, Ok(base));
            }
            _ => {
                let base = sim.alloc(0x10000, page::READWRITE);
                norn.post_dispatch(&event, Ok(base));
            }
        }
        if i % 3 == 2 {
            if let Some((base, size, _)) = sim.regions.first().copied() {
                let fev = ApiEvent::new(
                    "NtFreeVirtualMemory",
                    &[0xFFFF_FFFF_FFFF_FFFF, base, size, 0x8000],
                    1234,
                    i,
                );
                let _ = norn.pre_dispatch(&fev);
                sim.free(base);
                norn.post_dispatch(&fev, Ok(0));
            }
        }
    }
    println!("synthesized {} of 120 allocations", synthesized);
    let (patterns, succ, fail, live) = norn.stats();
    println!(
        "patterns={} successes={} failures={} live_regions={}",
        patterns, succ, fail, live
    );

    // A protection change that breaks a later read: severe feedback.
    let base = sim.alloc(0x10000, page::READWRITE);
    let aev = alloc_event(0x10000, 1234, 120);
    let _ = norn.pre_dispatch(&aev);
    norn.post_dispatch(&aev, Ok(base));
    let pev = ApiEvent::new(
        "NtProtectVirtualMemory",
        &[0xFFFF_FFFF_FFFF_FFFF, base, 0x10000, page::NOACCESS as u64, 0],
        1234,
        121,
    );
    let _ = norn.pre_dispatch(&pev);
    norn.post_dispatch(&pev, Ok(0));
    let comp0 = norn.brain.drives[nornnt::drives::drive::COMPETENCE];
    let rev = ApiEvent::new(
        "NtReadVirtualMemory",
        &[0xFFFF_FFFF_FFFF_FFFF, base, 0, 0x1000, 0],
        1234,
        122,
    );
    let _ = norn.pre_dispatch(&rev);
    norn.post_dispatch(&rev, Err(STATUS_ACCESS_VIOLATION));
    let comp1 = norn.brain.drives[nornnt::drives::drive::COMPETENCE];
    println!(
        "protect-to-NOACCESS broke a read: competence {:.2} -> {:.2}",
        comp0, comp1
    );
    let pkey = nornnt_mem::PatternKey {
        api: api::PROTECT,
        size_class: nornnt_mem::size_class(0x10000),
        protect_class: nornnt_mem::protect_class(page::NOACCESS),
        alloc_type: 0,
        caller_pid: 1234,
    };
    println!(
        "protect pattern marked harmful: {}",
        norn.memory.get(&pkey).map(|m| m.harmful).unwrap_or(false)
    );

    let genome_bytes = norn.genome.to_bytes().len();
    let saved_bytes = norn.save().len();
    println!(
        "genome={} bytes, saved norn={} bytes (both under 10 KB)",
        genome_bytes, saved_bytes
    );
}
