# norn-cache — Norn frequency/promotion cache for the seat

Relevance: the lx-direct seat (host-as-LXCore) answers NT questions
over the ring at ~1.4 µs round trip. Hot pure queries (same registry
key read in a loop) still pay the full NK-crate answer every time.
This is the Norns learning layer for that seat: watch frequency,
promote repeated pure services, serve provisional cached answers,
invalidate everything the moment state changes. It plugs into the
LXCore-shaped personality like every other crate; it does not fake
answers — cached answers are labelled provisional and dual-run
verifiable.

## Shape

- **Frequency table per service** (`ServiceStats`): seen count,
  promoted flag, promotions/demotions, hits, last-seen sequence.
  `top_services()` returns it hottest-first.
- **Promotion after repeats**: a pure service becomes
  cache-eligible after `promote_after` repeats (default 10, the
  Norns promotion rule). Before promotion every call goes to the
  seat; nothing is stored.
- **Provisional answers only for pure queries**: reg-query (1) and
  reverse NT-version (101) are pure. Event-wait-check (4) is
  volatile — never cached, never invalidates. Reg-set (2),
  event-signal (3), create-process (5) are mutating — never
  cached, and each one invalidates the whole cache. Unknown
  services fail closed the same way. Error answers are not stored
  (no negative caching). Every hit returns
  `Source::CachedProvisional`; there is no path that presents a
  cached answer as seat truth.
- **Invalidation on state change**: generation counter. Any
  mutation bumps it and drops all entries, so no answer read from
  pre-mutation state can be served after. `invalidate()` is public
  for out-of-band changes (seat restart, hive reload, session
  switch). `verify()` is the dual-run check: fresh seat answer vs
  provisional; divergence invalidates everything and counts.
- **Counters**: seen, seat_calls, hits, misses, stores, promotions,
  demotions, invalidations, entries_dropped, evictions, bypasses
  by reason (mutating/volatile/unknown/unpromoted), verifications,
  divergences. Capacity-bounded (`max_entries`, oldest evicted);
  optional idle demotion (`demote_idle_after` + `sweep_idle()`).
- Key = (service, FNV-1a hash of args). No dependencies, std only,
  detached workspace like lx-direct.

## Integration (not wired by this lane)

lx-direct is untouched. One wrap at the dispatch site:

```rust
let (status, payload, source) =
    cache.serve(service, &data, |s, d| state.dispatch(s, d));
```

That is the whole seam. Wiring it into `serve_one` in lx-direct is
the next lane's one-line change plus a counters log line.

## Numbers (this container, stub seat, membrane)

- `cargo test --release`: **14 PASS, 0 FAIL** (classify table,
  unpromoted bypass, promotion + provisional hits, args in key,
  mutation/signal/create-process invalidation, volatile bypass,
  unknown fail-closed, error not stored, verify agree/diverge,
  eviction, idle demotion, frequency order, manual invalidate).
- Demo (`cargo run --release`): 100,000 hot reg-queries →
  **99,990 provisional hits, seat called 12 times total** (10
  pre-promotion + 1 store miss + 1 post-mutation), 153 ns/op cache
  overhead against a stub seat. After one reg-set the next query
  correctly goes back to the seat. Counters: promotions=1,
  invalidations=1, dropped=1, divergences=0.

## Honest blockers / membrane label

- Not wired into lx-direct; no ring traffic has passed through it.
  Stub-seat numbers are cache overhead only, not seat savings.
- Pure/mutating classification is a hand table for the six known
  services. New seat services must be classified before they can
  be cached; unclassified = unknown = invalidate + seat, fail
  closed by construction.
- Provisional means provisional: a pure answer can still go stale
  if seat state changes without a mutating service passing through
  the cache (out-of-band hive edit). `verify()` dual-run and
  manual `invalidate()` are the covers; neither is automatic yet.
- No persistence across seat restarts (frequency profile to disk is
  the Norns cold-start piece, not built here).
