//! Norn cache for the lx-direct seat (host-as-LXCore ring).
//!
//! Shape, from the Norns learning rules: a frequency table per
//! service, promotion after repeats, cached answers are PROVISIONAL
//! and only ever served for pure queries, and any state change
//! bumps a generation counter that invalidates every entry.
//! Mutating, volatile, and unknown services are never cached and
//! never served from cache; a mutation (or an unknown service,
//! fail closed) invalidates the whole cache because the seat state
//! the pure answers were read from may have changed.
//!
//! This crate does not edit lx-direct. Integration is one wrap
//! around the seat dispatch:
//!
//! ```ignore
//! let (status, payload, source) =
//!     cache.serve(service, &data, |s, d| state.dispatch(s, d));
//! // source == Source::CachedProvisional means: provisional answer,
//! // generation-checked, dual-run verifiable via cache.verify(..).
//! ```
//!
//! Service numbers mirror lx-direct/src/lib.rs:
//! 1 reg-query (pure), 2 reg-set (mutating), 3 event-signal
//! (mutating), 4 event-wait-check (volatile: answer depends on
//! timing/state, never cached), 5 create-process (mutating),
//! 101 reverse NT-version (pure constant).

use std::collections::HashMap;

pub const SVC_REG_QUERY: u32 = 1;
pub const SVC_REG_SET: u32 = 2;
pub const SVC_EVENT_SIGNAL: u32 = 3;
pub const SVC_EVENT_WAIT_CHECK: u32 = 4;
pub const SVC_CREATE_PROCESS: u32 = 5;
pub const REV_NT_QUERY_VERSION: u32 = 101;

pub const STATUS_OK: i32 = 0;

/// What a service does to seat state. Only `PureQuery` may be
/// cached or served from cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Reads state, changes nothing. Cacheable, provisional.
    PureQuery,
    /// Changes seat state. Never cached; invalidates everything.
    Mutating,
    /// Reads state but the answer is timing/state volatile
    /// (event wait-check). Never cached, does not invalidate.
    VolatileQuery,
    /// Not in the table. Fail closed: never cached, invalidates.
    Unknown,
}

pub fn classify(service: u32) -> Class {
    match service {
        SVC_REG_QUERY | REV_NT_QUERY_VERSION => Class::PureQuery,
        SVC_REG_SET | SVC_EVENT_SIGNAL | SVC_CREATE_PROCESS => Class::Mutating,
        SVC_EVENT_WAIT_CHECK => Class::VolatileQuery,
        _ => Class::Unknown,
    }
}

/// Where an answer came from. Cached answers are always labelled
/// provisional; there is no path that presents one as seat truth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Seat,
    CachedProvisional,
}

#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// Repeats of one service before it is promoted to
    /// cache-eligible (Norns rule: promotion after 10).
    pub promote_after: u64,
    /// Hard bound on cached entries; oldest evicted first.
    pub max_entries: usize,
    /// Idle sequence distance after which a promoted service is
    /// demoted and its entries dropped (0 = never demote).
    pub demote_idle_after: u64,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            promote_after: 10,
            max_entries: 1024,
            demote_idle_after: 0,
        }
    }
}

/// Per-service frequency row.
#[derive(Clone, Copy, Debug, Default)]
pub struct ServiceStats {
    pub seen: u64,
    pub promoted: bool,
    pub promotions: u64,
    pub demotions: u64,
    pub hits: u64,
    pub last_seen_seq: u64,
}

/// Whole-cache counters. Every serve() call lands in exactly one
/// of hits / seat_calls; bypasses are the seat_calls broken out by
/// why the cache could not answer.
#[derive(Clone, Copy, Debug, Default)]
pub struct Counters {
    pub seen: u64,
    pub seat_calls: u64,
    pub cache_hits: u64,
    pub cache_misses: u64,
    pub stores: u64,
    pub promotions: u64,
    pub demotions: u64,
    pub invalidations: u64,
    pub entries_dropped: u64,
    pub evictions: u64,
    pub bypass_mutating: u64,
    pub bypass_volatile: u64,
    pub bypass_unknown: u64,
    pub bypass_unpromoted: u64,
    /// Dual-run checks where the provisional answer disagreed
    /// with a fresh seat answer. Any divergence invalidates all.
    pub divergences: u64,
    pub verifications: u64,
}

#[derive(Clone, Debug)]
struct Entry {
    status: i32,
    payload: Vec<u8>,
    generation: u64,
    stored_seq: u64,
    hits: u64,
    /// Always true; kept explicit so no future edit can quietly
    /// promote a cached answer to seat truth.
    provisional: bool,
}

/// FNV-1a 64 over service + args. Args are part of the key: same
/// service, different key name = different entry.
fn args_hash(service: u32, args: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |b: u8| {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    for b in service.to_le_bytes() {
        mix(b);
    }
    for b in (args.len() as u64).to_le_bytes() {
        mix(b);
    }
    for &b in args {
        mix(b);
    }
    h
}

pub struct NornCache {
    cfg: Config,
    freq: HashMap<u32, ServiceStats>,
    entries: HashMap<(u32, u64), Entry>,
    /// Bumped on every state change. Entries from an older
    /// generation are dead even if still in the map.
    generation: u64,
    seq: u64,
    counters: Counters,
}

impl Default for NornCache {
    fn default() -> Self {
        Self::new(Config::default())
    }
}

impl NornCache {
    pub fn new(cfg: Config) -> Self {
        NornCache {
            cfg,
            freq: HashMap::new(),
            entries: HashMap::new(),
            generation: 0,
            seq: 0,
            counters: Counters::default(),
        }
    }

    pub fn counters(&self) -> Counters {
        self.counters
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub fn service_stats(&self, service: u32) -> Option<ServiceStats> {
        self.freq.get(&service).copied()
    }

    /// Frequency table, hottest service first.
    pub fn top_services(&self) -> Vec<(u32, ServiceStats)> {
        let mut rows: Vec<(u32, ServiceStats)> =
            self.freq.iter().map(|(s, st)| (*s, *st)).collect();
        rows.sort_by(|a, b| b.1.seen.cmp(&a.1.seen).then(a.0.cmp(&b.0)));
        rows
    }

    /// State changed (or may have): every provisional answer is
    /// dead. Called automatically by serve() on mutating and
    /// unknown services; call directly for out-of-band changes
    /// (seat restart, hive reload, session switch).
    pub fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.counters.invalidations += 1;
        self.counters.entries_dropped += self.entries.len() as u64;
        self.entries.clear();
    }

    fn note_seen(&mut self, service: u32) {
        self.seq += 1;
        self.counters.seen += 1;
        let st = self.freq.entry(service).or_default();
        st.seen += 1;
        st.last_seen_seq = self.seq;
        if !st.promoted
            && classify(service) == Class::PureQuery
            && st.seen >= self.cfg.promote_after
        {
            st.promoted = true;
            st.promotions += 1;
            self.counters.promotions += 1;
        }
    }

    fn store(&mut self, service: u32, hash: u64, status: i32, payload: &[u8]) {
        // Only successful pure answers are stored. Errors are
        // state-shaped (not-found today may exist tomorrow) and
        // negative caching would need its own invalidation story.
        if status != STATUS_OK {
            return;
        }
        if self.entries.len() >= self.cfg.max_entries
            && !self.entries.contains_key(&(service, hash))
        {
            if let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, e)| e.stored_seq)
                .map(|(k, _)| *k)
            {
                self.entries.remove(&oldest);
                self.counters.evictions += 1;
            }
        }
        self.entries.insert(
            (service, hash),
            Entry {
                status,
                payload: payload.to_vec(),
                generation: self.generation,
                stored_seq: self.seq,
                hits: 0,
                provisional: true,
            },
        );
        self.counters.stores += 1;
    }

    /// Serve one request. `seat` is the real dispatch
    /// (SeatState::dispatch in lx-direct). Pure + promoted +
    /// generation-current answers come from cache, labelled
    /// provisional. Everything else goes to the seat; mutating
    /// and unknown services invalidate the cache first, so no
    /// answer read from pre-mutation state can be served after.
    pub fn serve<F>(&mut self, service: u32, args: &[u8], mut seat: F) -> (i32, Vec<u8>, Source)
    where
        F: FnMut(u32, &[u8]) -> (i32, Vec<u8>),
    {
        self.note_seen(service);
        match classify(service) {
            Class::PureQuery => {
                let promoted = self
                    .freq
                    .get(&service)
                    .map(|st| st.promoted)
                    .unwrap_or(false);
                if !promoted {
                    self.counters.bypass_unpromoted += 1;
                    self.counters.seat_calls += 1;
                    let (status, payload) = seat(service, args);
                    return (status, payload, Source::Seat);
                }
                let hash = args_hash(service, args);
                if let Some(e) = self.entries.get_mut(&(service, hash)) {
                    if e.generation == self.generation && e.provisional {
                        e.hits += 1;
                        let out = (e.status, e.payload.clone());
                        self.counters.cache_hits += 1;
                        if let Some(st) = self.freq.get_mut(&service) {
                            st.hits += 1;
                        }
                        return (out.0, out.1, Source::CachedProvisional);
                    }
                }
                self.counters.cache_misses += 1;
                self.counters.seat_calls += 1;
                let (status, payload) = seat(service, args);
                self.store(service, hash, status, &payload);
                (status, payload, Source::Seat)
            }
            Class::VolatileQuery => {
                self.counters.bypass_volatile += 1;
                self.counters.seat_calls += 1;
                let (status, payload) = seat(service, args);
                (status, payload, Source::Seat)
            }
            Class::Mutating => {
                self.invalidate();
                self.counters.bypass_mutating += 1;
                self.counters.seat_calls += 1;
                let (status, payload) = seat(service, args);
                (status, payload, Source::Seat)
            }
            Class::Unknown => {
                // Fail closed: an unclassified service may have
                // changed anything, so provisional answers die.
                self.invalidate();
                self.counters.bypass_unknown += 1;
                self.counters.seat_calls += 1;
                let (status, payload) = seat(service, args);
                (status, payload, Source::Seat)
            }
        }
    }

    /// Dual-run check (Norns dirty/dual-run/clean): compare a
    /// fresh seat answer against the provisional one without
    /// serving either. Returns true if they agree (or nothing is
    /// cached). Divergence invalidates the whole cache: the
    /// provisional model of seat state is wrong, not just stale.
    pub fn verify(&mut self, service: u32, args: &[u8], status: i32, payload: &[u8]) -> bool {
        self.counters.verifications += 1;
        let hash = args_hash(service, args);
        let agree = match self.entries.get(&(service, hash)) {
            Some(e) if e.generation == self.generation => {
                e.status == status && e.payload == payload
            }
            _ => true,
        };
        if !agree {
            self.counters.divergences += 1;
            self.invalidate();
        }
        agree
    }

    /// Demote promoted services idle longer than the configured
    /// window; their entries are dropped. Returns demotion count.
    /// No-op when demote_idle_after == 0.
    pub fn sweep_idle(&mut self) -> u64 {
        if self.cfg.demote_idle_after == 0 {
            return 0;
        }
        let mut demoted = Vec::new();
        for (service, st) in self.freq.iter_mut() {
            if st.promoted
                && self.seq.saturating_sub(st.last_seen_seq) > self.cfg.demote_idle_after
            {
                st.promoted = false;
                st.demotions += 1;
                demoted.push(*service);
            }
        }
        for service in &demoted {
            self.entries.retain(|(s, _), _| s != service);
        }
        self.counters.demotions += demoted.len() as u64;
        demoted.len() as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn cfg(promote_after: u64) -> Config {
        Config {
            promote_after,
            max_entries: 1024,
            demote_idle_after: 0,
        }
    }

    /// Fake seat: reg-query answers the key name back, reg-set ok.
    fn seat(calls: &Cell<u64>) -> impl FnMut(u32, &[u8]) -> (i32, Vec<u8>) + '_ {
        move |service, args| {
            calls.set(calls.get() + 1);
            match service {
                SVC_REG_QUERY => (STATUS_OK, args.to_vec()),
                SVC_REG_SET | SVC_EVENT_SIGNAL => (STATUS_OK, Vec::new()),
                SVC_EVENT_WAIT_CHECK => (258, Vec::new()),
                _ => (0xC000_0002u32 as i32, Vec::new()),
            }
        }
    }

    #[test]
    fn classify_table() {
        assert_eq!(classify(SVC_REG_QUERY), Class::PureQuery);
        assert_eq!(classify(REV_NT_QUERY_VERSION), Class::PureQuery);
        assert_eq!(classify(SVC_REG_SET), Class::Mutating);
        assert_eq!(classify(SVC_EVENT_SIGNAL), Class::Mutating);
        assert_eq!(classify(SVC_CREATE_PROCESS), Class::Mutating);
        assert_eq!(classify(SVC_EVENT_WAIT_CHECK), Class::VolatileQuery);
        assert_eq!(classify(999), Class::Unknown);
    }

    #[test]
    fn unpromoted_pure_goes_to_seat_every_time() {
        let mut c = NornCache::new(cfg(10));
        let calls = Cell::new(0);
        for _ in 0..9 {
            let (_, _, src) = c.serve(SVC_REG_QUERY, b"Key", seat(&calls));
            assert_eq!(src, Source::Seat);
        }
        assert_eq!(calls.get(), 9);
        assert_eq!(c.entry_count(), 0);
        assert_eq!(c.counters().bypass_unpromoted, 9);
        assert!(!c.service_stats(SVC_REG_QUERY).unwrap().promoted);
    }

    #[test]
    fn promotion_then_provisional_hits() {
        let mut c = NornCache::new(cfg(3));
        let calls = Cell::new(0);
        // 3rd repeat promotes; that call still misses and stores.
        for _ in 0..3 {
            let (_, p, src) = c.serve(SVC_REG_QUERY, b"Key", seat(&calls));
            assert_eq!(src, Source::Seat);
            assert_eq!(p, b"Key");
        }
        assert!(c.service_stats(SVC_REG_QUERY).unwrap().promoted);
        assert_eq!(c.counters().promotions, 1);
        for _ in 0..5 {
            let (status, p, src) = c.serve(SVC_REG_QUERY, b"Key", seat(&calls));
            assert_eq!(src, Source::CachedProvisional);
            assert_eq!(status, STATUS_OK);
            assert_eq!(p, b"Key");
        }
        assert_eq!(calls.get(), 3, "seat not called on hits");
        let k = c.counters();
        assert_eq!(k.cache_hits, 5);
        assert_eq!(k.cache_misses, 1);
        assert_eq!(k.seen, 8);
        assert_eq!(k.seat_calls, 3);
    }

    #[test]
    fn args_are_part_of_the_key() {
        let mut c = NornCache::new(cfg(1));
        let calls = Cell::new(0);
        c.serve(SVC_REG_QUERY, b"A", seat(&calls));
        let (_, p, src) = c.serve(SVC_REG_QUERY, b"B", seat(&calls));
        assert_eq!(src, Source::Seat);
        assert_eq!(p, b"B");
        let (_, p, src) = c.serve(SVC_REG_QUERY, b"A", seat(&calls));
        assert_eq!(src, Source::CachedProvisional);
        assert_eq!(p, b"A");
        assert_eq!(c.entry_count(), 2);
    }

    #[test]
    fn mutation_invalidates_everything() {
        let mut c = NornCache::new(cfg(1));
        let calls = Cell::new(0);
        c.serve(SVC_REG_QUERY, b"Key", seat(&calls));
        let (_, _, src) = c.serve(SVC_REG_QUERY, b"Key", seat(&calls));
        assert_eq!(src, Source::CachedProvisional);
        let gen_before = c.generation();
        c.serve(SVC_REG_SET, b"Key\0new", seat(&calls));
        assert_eq!(c.generation(), gen_before + 1);
        assert_eq!(c.entry_count(), 0);
        let (_, _, src) = c.serve(SVC_REG_QUERY, b"Key", seat(&calls));
        assert_eq!(src, Source::Seat, "no pre-mutation answer served");
        let k = c.counters();
        assert_eq!(k.invalidations, 1);
        assert_eq!(k.entries_dropped, 1);
        assert_eq!(k.bypass_mutating, 1);
    }

    #[test]
    fn event_signal_and_create_process_invalidate() {
        let mut c = NornCache::new(cfg(1));
        let calls = Cell::new(0);
        c.serve(SVC_REG_QUERY, b"K", seat(&calls));
        c.serve(SVC_EVENT_SIGNAL, b"ev", seat(&calls));
        assert_eq!(c.entry_count(), 0);
        c.serve(SVC_REG_QUERY, b"K", seat(&calls));
        assert_eq!(c.entry_count(), 1);
        c.serve(SVC_CREATE_PROCESS, b"notepad.exe", seat(&calls));
        assert_eq!(c.entry_count(), 0);
        assert_eq!(c.counters().invalidations, 2);
    }

    #[test]
    fn volatile_never_cached_never_invalidates() {
        let mut c = NornCache::new(cfg(1));
        let calls = Cell::new(0);
        c.serve(SVC_REG_QUERY, b"K", seat(&calls));
        for _ in 0..4 {
            let (status, _, src) = c.serve(SVC_EVENT_WAIT_CHECK, b"ev", seat(&calls));
            assert_eq!(src, Source::Seat);
            assert_eq!(status, 258);
        }
        assert_eq!(c.entry_count(), 1, "pure entry survives volatile");
        assert_eq!(c.counters().bypass_volatile, 4);
        assert_eq!(c.counters().invalidations, 0);
        let (_, _, src) = c.serve(SVC_REG_QUERY, b"K", seat(&calls));
        assert_eq!(src, Source::CachedProvisional);
    }

    #[test]
    fn unknown_fails_closed_and_invalidates() {
        let mut c = NornCache::new(cfg(1));
        let calls = Cell::new(0);
        c.serve(SVC_REG_QUERY, b"K", seat(&calls));
        let (status, _, src) = c.serve(999, b"?", seat(&calls));
        assert_eq!(src, Source::Seat);
        assert_eq!(status, 0xC000_0002u32 as i32);
        assert_eq!(c.entry_count(), 0);
        assert_eq!(c.counters().bypass_unknown, 1);
    }

    #[test]
    fn error_answers_not_stored() {
        let mut c = NornCache::new(cfg(1));
        let calls = Cell::new(0);
        let not_found = |_: u32, _: &[u8]| (0xC000_0034u32 as i32, Vec::new());
        c.serve(SVC_REG_QUERY, b"missing", not_found);
        assert_eq!(c.entry_count(), 0);
        assert_eq!(c.counters().stores, 0);
        let _ = calls;
    }

    #[test]
    fn verify_agree_and_divergence_invalidates() {
        let mut c = NornCache::new(cfg(1));
        let calls = Cell::new(0);
        c.serve(SVC_REG_QUERY, b"K", seat(&calls));
        assert!(c.verify(SVC_REG_QUERY, b"K", STATUS_OK, b"K"));
        assert_eq!(c.entry_count(), 1);
        assert!(!c.verify(SVC_REG_QUERY, b"K", STATUS_OK, b"changed"));
        assert_eq!(c.entry_count(), 0, "divergence kills provisional model");
        assert_eq!(c.counters().divergences, 1);
        assert_eq!(c.counters().verifications, 2);
    }

    #[test]
    fn capacity_evicts_oldest() {
        let mut c = NornCache::new(Config {
            promote_after: 1,
            max_entries: 2,
            demote_idle_after: 0,
        });
        let calls = Cell::new(0);
        c.serve(SVC_REG_QUERY, b"A", seat(&calls));
        c.serve(SVC_REG_QUERY, b"B", seat(&calls));
        c.serve(SVC_REG_QUERY, b"C", seat(&calls));
        assert_eq!(c.entry_count(), 2);
        assert_eq!(c.counters().evictions, 1);
        let (_, _, src) = c.serve(SVC_REG_QUERY, b"A", seat(&calls));
        assert_eq!(src, Source::Seat, "A was evicted");
    }

    #[test]
    fn idle_demotion_drops_entries() {
        let mut c = NornCache::new(Config {
            promote_after: 1,
            max_entries: 16,
            demote_idle_after: 5,
        });
        let calls = Cell::new(0);
        c.serve(SVC_REG_QUERY, b"K", seat(&calls));
        assert!(c.service_stats(SVC_REG_QUERY).unwrap().promoted);
        for _ in 0..6 {
            c.serve(SVC_EVENT_WAIT_CHECK, b"ev", seat(&calls));
        }
        assert_eq!(c.sweep_idle(), 1);
        assert!(!c.service_stats(SVC_REG_QUERY).unwrap().promoted);
        assert_eq!(c.entry_count(), 0);
        assert_eq!(c.counters().demotions, 1);
    }

    #[test]
    fn frequency_table_counts_and_order() {
        let mut c = NornCache::new(cfg(100));
        let calls = Cell::new(0);
        for _ in 0..7 {
            c.serve(SVC_REG_QUERY, b"K", seat(&calls));
        }
        for _ in 0..3 {
            c.serve(SVC_EVENT_WAIT_CHECK, b"ev", seat(&calls));
        }
        c.serve(SVC_REG_SET, b"K\0v", seat(&calls));
        let top = c.top_services();
        assert_eq!(top[0].0, SVC_REG_QUERY);
        assert_eq!(top[0].1.seen, 7);
        assert_eq!(top[1].0, SVC_EVENT_WAIT_CHECK);
        assert_eq!(top[1].1.seen, 3);
        assert_eq!(c.counters().seen, 11);
        assert_eq!(c.counters().seat_calls, 11);
    }

    #[test]
    fn manual_invalidate_for_out_of_band_change() {
        let mut c = NornCache::new(cfg(1));
        let calls = Cell::new(0);
        c.serve(SVC_REG_QUERY, b"K", seat(&calls));
        c.invalidate();
        let (_, _, src) = c.serve(SVC_REG_QUERY, b"K", seat(&calls));
        assert_eq!(src, Source::Seat);
    }
}
