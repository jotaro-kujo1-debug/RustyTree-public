//! Demo/bench: hot reg-query loop against a stub seat, then a
//! mutation, showing promotion, provisional hits, invalidation,
//! and counters. Stub seat is not the NK seat; numbers are
//! cache-overhead only, membrane.

use norn_cache::{Config, NornCache, Source, SVC_REG_QUERY, SVC_REG_SET, STATUS_OK};
use std::time::Instant;

fn main() {
    let mut cache = NornCache::new(Config::default()); // promote after 10
    let mut seat_calls = 0u64;
    let mut seat = |service: u32, args: &[u8]| -> (i32, Vec<u8>) {
        seat_calls += 1;
        match service {
            SVC_REG_QUERY => (STATUS_OK, b"RustyTree".to_vec()),
            _ => {
                let _ = args;
                (STATUS_OK, Vec::new())
            }
        }
    };

    let n = 100_000u64;
    let t0 = Instant::now();
    let mut hits = 0u64;
    for _ in 0..n {
        let (_, _, src) = cache.serve(SVC_REG_QUERY, b"Software\\RustyTree", &mut seat);
        if src == Source::CachedProvisional {
            hits += 1;
        }
    }
    let hot = t0.elapsed();

    // Mutation kills every provisional answer.
    cache.serve(SVC_REG_SET, b"Software\\RustyTree\0changed", &mut seat);
    let (_, _, src) = cache.serve(SVC_REG_QUERY, b"Software\\RustyTree", &mut seat);

    let k = cache.counters();
    println!("hot loop: {n} reg-queries, {hits} provisional hits, seat_calls={seat_calls}");
    println!(
        "hot loop time: {:?} ({:.0} ns/op, stub seat, cache overhead only)",
        hot,
        hot.as_nanos() as f64 / n as f64
    );
    println!("after reg-set: next query source = {src:?} (must be Seat)");
    println!(
        "counters: seen={} seat_calls={} hits={} misses={} stores={} promotions={} invalidations={} dropped={} divergences={}",
        k.seen, k.seat_calls, k.cache_hits, k.cache_misses, k.stores, k.promotions,
        k.invalidations, k.entries_dropped, k.divergences
    );
    for (service, st) in cache.top_services() {
        println!(
            "service {service}: seen={} promoted={} hits={}",
            st.seen, st.promoted, st.hits
        );
    }
    assert_eq!(src, Source::Seat);
    assert!(hits > n - 20, "promotion at 10, then hits");
    println!("norn-cache demo PASS");
}
