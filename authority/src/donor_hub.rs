//! Donor conformance hub: probe ingest, pass-rate and regression tracking
//! against a fixed baseline, an immutable base-hash pin, and a sealed
//! bundle manifest check.
//!
//! Original, std-only, self-contained (no crate-internal imports), so it
//! can be exercised directly with `rustc --test`.
//!
//! Honesty notes:
//! - The hash is FNV-1a/64. It is a deterministic integrity pin for
//!   detecting accidental drift / tampering in a local bundle, *not* a
//!   cryptographic signature. Do not present it as authentication.
//! - A regression is defined only relative to the established baseline:
//!   a probe that passed in the baseline and now fails, or is missing.
//!   Probes absent from the baseline are reported as new, never silently
//!   folded into the baseline. The baseline, the base pin, and the sealed
//!   bundle are each set-once; changing any of them requires a new hub,
//!   which makes the change visible instead of rewriting history.
//! - Pass rates are integer basis points (10_000 = 100.00%) so results
//!   are exact and comparable across cycles without float rounding.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

// ---------------------------------------------------------------- hashing

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
/// Incremental FNV-1a/64 hasher with length-prefixed field updates, so
/// `("ab", "c")` and `("a", "bc")` cannot collide by concatenation.
#[derive(Debug, Clone)]
pub struct Hasher {
    state: u64,
}
impl Default for Hasher {
    fn default() -> Self { Self::new() }
}
impl Hasher {
    pub fn new() -> Self {
        Hasher { state: FNV_OFFSET }
    }
    pub fn update(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.state ^= b as u64;
            self.state = self.state.wrapping_mul(FNV_PRIME);
        }
    }
    /// Length-prefixed field: unambiguous canonical encoding.
    pub fn field(&mut self, bytes: &[u8]) {
        self.update(&(bytes.len() as u64).to_le_bytes());
        self.update(bytes);
    }
    pub fn u64_field(&mut self, v: u64) { self.field(&v.to_le_bytes()); }
    pub fn bool_field(&mut self, v: bool) { self.field(&[v as u8]); }
    pub fn finish(&self) -> u64 { self.state }
}
/// One-shot hash of a byte slice.
pub fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut h = Hasher::new();
    h.update(bytes);
    h.finish()
}
/// Lowercase, zero-padded 16-digit hex rendering of a hash.
pub fn hash_hex(hash: u64) -> String {
    format!("{hash:016x}")
}
/// Parse a hash produced by [`hash_hex`]. Rejects anything else.
pub fn parse_hash_hex(s: &str) -> Option<u64> {
    if s.len() != 16 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(s, 16).ok()
}

// ------------------------------------------------------------------ errors

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HubError {
    EmptyProbeId,
    InvalidProbeId(String),
    DuplicateProbe(String),
    EmptyCycle,
    NonMonotonicCycle { last: u64, got: u64 },
    BaselineAlreadySet,
    NoBaseline,
    EmptyBaseline,
    BasePinAlreadySet,
    EmptyPinLabel,
    BundleAlreadySealed,
    EmptyManifest,
    InvalidManifestPath(String),
    DuplicateManifestPath(String),
}
impl fmt::Display for HubError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HubError::EmptyProbeId => write!(f, "probe id is empty"),
            HubError::InvalidProbeId(id) => write!(f, "invalid probe id: {id:?}"),
            HubError::DuplicateProbe(id) => write!(f, "duplicate probe in cycle: {id}"),
            HubError::EmptyCycle => write!(f, "cycle has no probe results"),
            HubError::NonMonotonicCycle { last, got } => {
                write!(f, "cycle id {got} is not after last cycle {last}")
            }
            HubError::BaselineAlreadySet => write!(f, "baseline already established"),
            HubError::NoBaseline => write!(f, "no baseline established"),
            HubError::EmptyBaseline => write!(f, "baseline has no probes"),
            HubError::BasePinAlreadySet => {
                write!(f, "base hash pin already set to a different value")
            }
            HubError::EmptyPinLabel => write!(f, "base pin label is empty"),
            HubError::BundleAlreadySealed => {
                write!(f, "bundle already sealed with a different manifest")
            }
            HubError::EmptyManifest => write!(f, "manifest has no entries"),
            HubError::InvalidManifestPath(p) => write!(f, "invalid manifest path: {p:?}"),
            HubError::DuplicateManifestPath(p) => {
                write!(f, "duplicate manifest path: {p}")
            }
        }
    }
}
impl std::error::Error for HubError {}

// ------------------------------------------------------------- probe input

fn valid_probe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.starts_with('/')
        && !id.ends_with('/')
        && !id.contains("..")
        && !id.contains("//")
        && id.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'/' | b':')
        })
}
/// One probe outcome in one cycle. `donor` names where the probe came
/// from (free-form tag, may be empty); identity is `id` alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeResult {
    pub id: String,
    pub donor: String,
    pub passed: bool,
    pub duration_us: u64,
}
impl ProbeResult {
    pub fn new(id: impl Into<String>, passed: bool) -> Result<Self, HubError> {
        let id = id.into();
        if id.is_empty() {
            return Err(HubError::EmptyProbeId);
        }
        if !valid_probe_id(&id) {
            return Err(HubError::InvalidProbeId(id));
        }
        Ok(ProbeResult {
            id,
            donor: String::new(),
            passed,
            duration_us: 0,
        })
    }
    pub fn with_donor(mut self, donor: impl Into<String>) -> Self {
        self.donor = donor.into();
        self
    }
    pub fn with_duration_us(mut self, duration_us: u64) -> Self {
        self.duration_us = duration_us;
        self
    }
}
/// Pass rate in basis points, or `None` when there is nothing to rate.
pub fn pass_rate_bps(passed: usize, total: usize) -> Option<u32> {
    if total == 0 {
        return None;
    }
    Some(((passed as u64 * 10_000) / total as u64) as u32)
}
/// Render basis points as e.g. `97.50%`. `None` renders as `n/a`.
pub fn format_bps(bps: Option<u32>) -> String {
    match bps {
        Some(v) => format!("{}.{:02}%", v / 100, v % 100),
        None => "n/a".to_string(),
    }
}

// ---------------------------------------------------------------- baseline
/// Fixed reference set of probe outcomes. Immutable once built: there is
/// deliberately no mutator, so regression history cannot be re-based
/// silently underneath earlier cycle reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Baseline {
    outcomes: BTreeMap<String, bool>,
}
impl Baseline {
    pub fn from_results(results: &[ProbeResult]) -> Result<Self, HubError> {
        if results.is_empty() {
            return Err(HubError::EmptyBaseline);
        }
        let mut outcomes = BTreeMap::new();
        for r in results {
            if !valid_probe_id(&r.id) {
                return Err(HubError::InvalidProbeId(r.id.clone()));
            }
            if outcomes.insert(r.id.clone(), r.passed).is_some() {
                return Err(HubError::DuplicateProbe(r.id.clone()));
            }
        }
        Ok(Baseline { outcomes })
    }
    pub fn len(&self) -> usize { self.outcomes.len() }
    pub fn is_empty(&self) -> bool { self.outcomes.is_empty() }
    pub fn outcome(&self, id: &str) -> Option<bool> { self.outcomes.get(id).copied() }
    pub fn passed_count(&self) -> usize { self.outcomes.values().filter(|&&p| p).count() }
    pub fn pass_rate_bps(&self) -> Option<u32> {
        pass_rate_bps(self.passed_count(), self.outcomes.len())
    }
    /// Canonical hash of the baseline (sorted by id via `BTreeMap`), so
    /// two baselines can be compared / pinned by a single value.
    pub fn hash(&self) -> u64 {
        let mut h = Hasher::new();
        h.field(b"donor-hub/baseline/v1");
        h.u64_field(self.outcomes.len() as u64);
        for (id, passed) in &self.outcomes {
            h.field(id.as_bytes());
            h.bool_field(*passed);
        }
        h.finish()
    }
}

// ------------------------------------------------------------ base pinning
/// Immutable pin of the base artifact's hash (e.g. the donor base image
/// or bundle root the conformance loop is measured against). Fields are
/// private and there is no setter: a pin can be verified, never moved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BasePin {
    label: String,
    hash: u64,
}
impl BasePin {
    pub fn from_bytes(label: impl Into<String>, bytes: &[u8]) -> Result<Self, HubError> {
        Self::from_hash(label, hash_bytes(bytes))
    }
    pub fn from_hash(label: impl Into<String>, hash: u64) -> Result<Self, HubError> {
        let label = label.into();
        if label.trim().is_empty() {
            return Err(HubError::EmptyPinLabel);
        }
        Ok(BasePin { label, hash })
    }
    pub fn label(&self) -> &str { &self.label }
    pub fn hash(&self) -> u64 { self.hash }
    pub fn hash_hex(&self) -> String { hash_hex(self.hash) }
    /// True only if `bytes` hash to exactly the pinned value.
    pub fn verify(&self, bytes: &[u8]) -> bool { hash_bytes(bytes) == self.hash }
    pub fn verify_hash(&self, hash: u64) -> bool { hash == self.hash }
    pub fn verify_hex(&self, hex: &str) -> bool { parse_hash_hex(hex) == Some(self.hash) }
}

// -------------------------------------------------------- sealed manifest

fn valid_manifest_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 512
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains(':')
        && path
            .split('/')
            .all(|c| !c.is_empty() && c != "." && c != "..")
        && path.bytes().all(|b| !b.is_ascii_control())
}
/// One file in a bundle manifest: relative path, byte size, content hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestEntry {
    pub path: String,
    pub size: u64,
    pub hash: u64,
}
impl ManifestEntry {
    pub fn from_bytes(path: impl Into<String>, bytes: &[u8]) -> Result<Self, HubError> {
        Self::from_parts(path, bytes.len() as u64, hash_bytes(bytes))
    }
    pub fn from_parts(
        path: impl Into<String>,
        size: u64,
        hash: u64,
    ) -> Result<Self, HubError> {
        let path = path.into();
        if !valid_manifest_path(&path) {
            return Err(HubError::InvalidManifestPath(path));
        }
        Ok(ManifestEntry { path, size, hash })
    }
}
/// Outcome of checking actual bundle contents against a sealed manifest.
/// All lists are sorted; `is_ok` requires every list to be empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ManifestCheck {
    pub missing: Vec<String>,
    pub extra: Vec<String>,
    pub mismatched: Vec<String>,
}
impl ManifestCheck {
    pub fn is_ok(&self) -> bool {
        self.missing.is_empty() && self.extra.is_empty() && self.mismatched.is_empty()
    }
}
/// A manifest sealed by a hash over its canonical (path-sorted,
/// length-prefixed) encoding. Entries cannot be added or altered after
/// sealing; any change produces a different seal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedBundle {
    entries: Vec<ManifestEntry>, // sorted by path, unique
    seal: u64,
}
impl SealedBundle {
    pub fn seal(mut entries: Vec<ManifestEntry>) -> Result<Self, HubError> {
        if entries.is_empty() {
            return Err(HubError::EmptyManifest);
        }
        for e in &entries {
            if !valid_manifest_path(&e.path) {
                return Err(HubError::InvalidManifestPath(e.path.clone()));
            }
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        for w in entries.windows(2) {
            if w[0].path == w[1].path {
                return Err(HubError::DuplicateManifestPath(w[0].path.clone()));
            }
        }
        let seal = Self::compute_seal(&entries);
        Ok(SealedBundle { entries, seal })
    }

    fn compute_seal(entries: &[ManifestEntry]) -> u64 {
        let mut h = Hasher::new();
        h.field(b"donor-hub/sealed-bundle/v1");
        h.u64_field(entries.len() as u64);
        for e in entries {
            h.field(e.path.as_bytes());
            h.u64_field(e.size);
            h.u64_field(e.hash);
        }
        h.finish()
    }
    pub fn entries(&self) -> &[ManifestEntry] { &self.entries }
    pub fn seal_hash(&self) -> u64 { self.seal }
    pub fn seal_hex(&self) -> String { hash_hex(self.seal) }
    /// Recompute the seal from the stored entries. Guards against a
    /// manifest whose stored seal was edited to match tampered entries
    /// only if the expected seal is also held elsewhere (e.g. pinned);
    /// see [`ConformanceHub::verify_bundle_against_pin`].
    pub fn verify_seal(&self) -> bool { Self::compute_seal(&self.entries) == self.seal }
    pub fn verify_seal_hex(&self, hex: &str) -> bool { parse_hash_hex(hex) == Some(self.seal) }
    /// Compare actual contents (as manifest entries) with the seal.
    /// Size or hash drift on a present path is `mismatched`; paths only
    /// in the manifest are `missing`; paths only in `actual` are `extra`.
    pub fn check(&self, actual: &[ManifestEntry]) -> ManifestCheck {
        let sealed: BTreeMap<&str, &ManifestEntry> =
            self.entries.iter().map(|e| (e.path.as_str(), e)).collect();
        let present: BTreeMap<&str, &ManifestEntry> =
            actual.iter().map(|e| (e.path.as_str(), e)).collect();
        let mut check = ManifestCheck::default();
        for (path, want) in &sealed {
            match present.get(path) {
                None => check.missing.push((*path).to_string()),
                Some(got) if got.size != want.size || got.hash != want.hash => {
                    check.mismatched.push((*path).to_string())
                }
                Some(_) => {}
            }
        }
        for path in present.keys() {
            if !sealed.contains_key(path) {
                check.extra.push((*path).to_string());
            }
        }
        check.missing.sort();
        check.extra.sort();
        check.mismatched.sort();
        check
    }
}

// ---------------------------------------------------------- cycle reports
/// Report for one ingested conformance cycle, diffed against baseline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CycleReport {
    pub cycle: u64,
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub pass_rate_bps: Option<u32>,
    /// Baseline-passed probes that now fail. Sorted.
    pub regressions: Vec<String>,
    /// Baseline-failed probes that now pass. Sorted.
    pub improvements: Vec<String>,
    /// Baseline probes absent from this cycle. Sorted. A missing
    /// baseline-passed probe also appears in `regressions`: disappearing
    /// is not allowed to masquerade as "not failing".
    pub missing: Vec<String>,
    /// Probes not present in the baseline. Sorted.
    pub new_probes: Vec<String>,
    /// Pass-rate change vs baseline in basis points (signed), if both
    /// rates exist.
    pub pass_rate_delta_bps: Option<i64>,
}
impl CycleReport {
    pub fn has_regressions(&self) -> bool { !self.regressions.is_empty() }
    /// Clean = no regressions and nothing missing. New probes and
    /// improvements do not dirty a cycle, but they are still reported.
    pub fn is_clean(&self) -> bool { self.regressions.is_empty() && self.missing.is_empty() }
}

// --------------------------------------------------------------------- hub
/// The conformance loop state: set-once baseline / base pin / sealed
/// bundle, plus the ordered history of cycle reports.
#[derive(Debug, Default)]
pub struct ConformanceHub {
    baseline: Option<Baseline>,
    base_pin: Option<BasePin>,
    bundle: Option<SealedBundle>,
    reports: Vec<CycleReport>,
    last_cycle: Option<u64>,
}
impl ConformanceHub {
    pub fn new() -> Self { ConformanceHub::default() }
    pub fn with_baseline(baseline: Baseline) -> Self {
        ConformanceHub {
            baseline: Some(baseline),
            ..ConformanceHub::default()
        }
    }
    /// Establish the baseline exactly once.
    pub fn establish_baseline(&mut self, baseline: Baseline) -> Result<(), HubError> {
        if self.baseline.is_some() {
            return Err(HubError::BaselineAlreadySet);
        }
        if baseline.is_empty() {
            return Err(HubError::EmptyBaseline);
        }
        self.baseline = Some(baseline);
        Ok(())
    }
    pub fn baseline(&self) -> Option<&Baseline> { self.baseline.as_ref() }
    /// Pin the base hash exactly once. Re-pinning the identical pin is
    /// idempotent (safe to replay during setup); a different label or
    /// hash is an error, never a silent move.
    pub fn pin_base(&mut self, pin: BasePin) -> Result<(), HubError> {
        match &self.base_pin {
            None => {
                self.base_pin = Some(pin);
                Ok(())
            }
            Some(existing) if *existing == pin => Ok(()),
            Some(_) => Err(HubError::BasePinAlreadySet),
        }
    }
    pub fn base_pin(&self) -> Option<&BasePin> { self.base_pin.as_ref() }
    /// Verify base bytes against the pin. `None` = no pin established,
    /// which callers must not read as success.
    pub fn verify_base(&self, bytes: &[u8]) -> Option<bool> {
        self.base_pin.as_ref().map(|p| p.verify(bytes))
    }
    /// Seal the bundle manifest exactly once (identical re-seal is
    /// idempotent, as with the pin).
    pub fn seal_bundle(&mut self, bundle: SealedBundle) -> Result<(), HubError> {
        match &self.bundle {
            None => {
                self.bundle = Some(bundle);
                Ok(())
            }
            Some(existing) if *existing == bundle => Ok(()),
            Some(_) => Err(HubError::BundleAlreadySealed),
        }
    }
    pub fn bundle(&self) -> Option<&SealedBundle> { self.bundle.as_ref() }
    /// Check actual bundle contents against the sealed manifest.
    /// `None` = nothing sealed yet.
    pub fn check_bundle(&self, actual: &[ManifestEntry]) -> Option<ManifestCheck> {
        self.bundle.as_ref().map(|b| b.check(actual))
    }
    /// Strongest local check: the sealed bundle's seal must equal the
    /// immutable base pin. This binds manifest to pin so editing both
    /// entries and seal still fails. `None` unless both are set.
    pub fn verify_bundle_against_pin(&self) -> Option<bool> {
        match (&self.bundle, &self.base_pin) {
            (Some(b), Some(p)) => Some(b.verify_seal() && p.verify_hash(b.seal_hash())),
            _ => None,
        }
    }
    /// Ingest one cycle of probe results and diff it against baseline.
    /// Cycle ids must strictly increase; duplicate or invalid probe ids
    /// and empty cycles are rejected without recording a report, so a
    /// bad ingest cannot poison the history or the pass-rate aggregate.
    pub fn ingest_cycle(
        &mut self,
        cycle: u64,
        results: &[ProbeResult],
    ) -> Result<CycleReport, HubError> {
        let baseline = self.baseline.as_ref().ok_or(HubError::NoBaseline)?;
        if results.is_empty() {
            return Err(HubError::EmptyCycle);
        }
        if let Some(last) = self.last_cycle {
            if cycle <= last {
                return Err(HubError::NonMonotonicCycle { last, got: cycle });
            }
        }
        let mut seen = BTreeSet::new();
        for r in results {
            if r.id.is_empty() {
                return Err(HubError::EmptyProbeId);
            }
            if !valid_probe_id(&r.id) {
                return Err(HubError::InvalidProbeId(r.id.clone()));
            }
            if !seen.insert(r.id.clone()) {
                return Err(HubError::DuplicateProbe(r.id.clone()));
            }
        }

        let passed = results.iter().filter(|r| r.passed).count();
        let rate = pass_rate_bps(passed, results.len());
        let mut regressions = Vec::new();
        let mut improvements = Vec::new();
        let mut new_probes = Vec::new();
        for r in results {
            match baseline.outcome(&r.id) {
                Some(true) if !r.passed => regressions.push(r.id.clone()),
                Some(false) if r.passed => improvements.push(r.id.clone()),
                Some(_) => {}
                None => new_probes.push(r.id.clone()),
            }
        }
        let mut missing = Vec::new();
        for id in baseline.outcomes.keys() {
            if !seen.contains(id) {
                missing.push(id.clone());
                if baseline.outcome(id) == Some(true) {
                    regressions.push(id.clone());
                }
            }
        }
        regressions.sort();
        regressions.dedup();
        improvements.sort();
        missing.sort();
        new_probes.sort();

        let delta = match (rate, baseline.pass_rate_bps()) {
            (Some(now), Some(base)) => Some(now as i64 - base as i64),
            _ => None,
        };
        let report = CycleReport {
            cycle,
            total: results.len(),
            passed,
            failed: results.len() - passed,
            pass_rate_bps: rate,
            regressions,
            improvements,
            missing,
            new_probes,
            pass_rate_delta_bps: delta,
        };
        self.last_cycle = Some(cycle);
        self.reports.push(report.clone());
        Ok(report)
    }
    pub fn reports(&self) -> &[CycleReport] { &self.reports }
    pub fn latest(&self) -> Option<&CycleReport> { self.reports.last() }
    pub fn cycle_count(&self) -> usize { self.reports.len() }
    /// Aggregate pass rate across every ingested cycle.
    pub fn overall_pass_rate_bps(&self) -> Option<u32> {
        let total: usize = self.reports.iter().map(|r| r.total).sum();
        let passed: usize = self.reports.iter().map(|r| r.passed).sum();
        pass_rate_bps(passed, total)
    }
    /// Distinct probes that regressed in at least one cycle. Sorted.
    pub fn ever_regressed(&self) -> Vec<String> {
        let set: BTreeSet<&str> = self
            .reports
            .iter()
            .flat_map(|r| r.regressions.iter().map(String::as_str))
            .collect();
        set.into_iter().map(str::to_string).collect()
    }

    /// Probes regressed in *every* one of the last `n` cycles (a
    /// persistent regression, not a flake). Empty if fewer than `n`
    /// cycles exist or `n == 0`.
    pub fn persistent_regressions(&self, n: usize) -> Vec<String> {
        if n == 0 || self.reports.len() < n {
            return Vec::new();
        }
        let tail = &self.reports[self.reports.len() - n..];
        let mut acc: BTreeSet<&str> =
            tail[0].regressions.iter().map(String::as_str).collect();
        for r in &tail[1..] {
            let cur: BTreeSet<&str> =
                r.regressions.iter().map(String::as_str).collect();
            acc = acc.intersection(&cur).copied().collect();
        }
        acc.into_iter().map(str::to_string).collect()
    }

    /// Consecutive most-recent clean cycles (no regressions, none
    /// missing). Zero if the latest cycle is dirty or none exist.
    pub fn clean_streak(&self) -> usize {
        self.reports.iter().rev().take_while(|r| r.is_clean()).count()
    }
}

// ------------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn pr(id: &str, passed: bool) -> ProbeResult { ProbeResult::new(id, passed).unwrap() }

    fn baseline3() -> Baseline {
        Baseline::from_results(&[pr("token/session", true), pr("registry/read", true), pr("object/query", false)]).unwrap()
    }

    fn hub() -> ConformanceHub { ConformanceHub::with_baseline(baseline3()) }

    fn entry(path: &str, body: &[u8]) -> ManifestEntry {
        ManifestEntry::from_bytes(path, body).unwrap()
    }

    #[test]
    fn hash_is_deterministic_and_sensitive() {
        assert_eq!(hash_bytes(b"base"), hash_bytes(b"base"));
        assert_ne!(hash_bytes(b"base"), hash_bytes(b"basf"));
        assert_ne!(hash_bytes(b""), hash_bytes(b"\0"));
        // Length-prefixing: field boundaries cannot be smuggled.
        let (mut a, mut b) = (Hasher::new(), Hasher::new());
        a.field(b"ab");
        a.field(b"c");
        b.field(b"a");
        b.field(b"bc");
        assert_ne!(a.finish(), b.finish());
    }

    #[test]
    fn hash_hex_round_trip_and_rejects_junk() {
        let h = hash_bytes(b"pin-me");
        assert_eq!(hash_hex(h).len(), 16);
        assert_eq!(parse_hash_hex(&hash_hex(h)), Some(h));
        assert_eq!(parse_hash_hex("xyz"), None);
        assert_eq!(parse_hash_hex(&"g".repeat(16)), None);
        assert_eq!(parse_hash_hex(""), None);
    }

    #[test]
    fn pass_rate_math_is_exact_bps() {
        assert_eq!(pass_rate_bps(0, 0), None);
        assert_eq!(pass_rate_bps(4, 4), Some(10_000));
        assert_eq!(pass_rate_bps(3, 4), Some(7_500));
        assert_eq!(pass_rate_bps(1, 3), Some(3_333));
        assert_eq!(format_bps(Some(9_750)), "97.50%");
        assert_eq!(format_bps(None), "n/a");
    }

    #[test]
    fn probe_id_validation() {
        assert!(ProbeResult::new("token/session-1", true).is_ok());
        assert_eq!(ProbeResult::new("", true), Err(HubError::EmptyProbeId));
        assert!(matches!(
            ProbeResult::new("has space", true),
            Err(HubError::InvalidProbeId(_))
        ));
        assert!(ProbeResult::new("../escape", true).is_err());
        assert!(ProbeResult::new("/abs", true).is_err());
    }

    #[test]
    fn baseline_rejects_empty_and_duplicates_and_hashes_canonically() {
        assert_eq!(Baseline::from_results(&[]), Err(HubError::EmptyBaseline));
        assert!(matches!(
            Baseline::from_results(&[pr("a", true), pr("a", false)]),
            Err(HubError::DuplicateProbe(_))
        ));
        // Input order does not change the canonical baseline hash.
        let x = Baseline::from_results(&[pr("a", true), pr("b", false)]).unwrap();
        let y = Baseline::from_results(&[pr("b", false), pr("a", true)]).unwrap();
        assert_eq!(x.hash(), y.hash());
        assert_eq!(x.pass_rate_bps(), Some(5_000));
    }

    #[test]
    fn five_cycle_loop_stays_clean_and_stable() {
        let mut h = hub();
        let cycle = [pr("token/session", true), pr("registry/read", true), pr("object/query", false)];
        for i in 1..=5u64 {
            let r = h.ingest_cycle(i, &cycle).unwrap();
            assert_eq!(r.cycle, i);
            assert_eq!((r.total, r.passed, r.failed), (3, 2, 1));
            assert_eq!(r.pass_rate_bps, Some(6_666));
            assert_eq!(r.pass_rate_delta_bps, Some(0));
            assert!(r.is_clean(), "cycle {i} not clean: {r:?}");
            assert!(r.regressions.is_empty() && r.missing.is_empty());
        }
        assert_eq!(h.cycle_count(), 5);
        assert_eq!(h.overall_pass_rate_bps(), Some(6_666));
        assert_eq!(h.clean_streak(), 5);
        assert!(h.ever_regressed().is_empty());
        assert!(h.persistent_regressions(5).is_empty());
        assert_eq!(h.latest().unwrap().cycle, 5);
    }

    #[test]
    fn regression_improvement_new_and_missing_are_distinguished() {
        let mut h = hub();
        // token/session regresses, object/query improves, extra is new,
        // registry/read is missing (baseline-passed, so also a regression).
        let r = h
            .ingest_cycle(1, &[pr("token/session", false), pr("object/query", true), pr("extra/probe", true)])
            .unwrap();
        assert_eq!(r.regressions, vec!["registry/read", "token/session"]);
        assert_eq!(r.improvements, vec!["object/query"]);
        assert_eq!(r.missing, vec!["registry/read"]);
        assert_eq!(r.new_probes, vec!["extra/probe"]);
        assert!(r.has_regressions() && !r.is_clean());
        assert_eq!(h.ever_regressed(), vec!["registry/read", "token/session"]);
        assert_eq!(h.clean_streak(), 0);
    }

    #[test]
    fn missing_baseline_failure_is_missing_but_not_regression() {
        let mut h = hub();
        let r = h
            .ingest_cycle(1, &[pr("token/session", true), pr("registry/read", true)])
            .unwrap();
        assert_eq!(r.missing, vec!["object/query"]);
        assert!(r.regressions.is_empty());
        assert!(!r.is_clean()); // missing still dirties the cycle
    }

    #[test]
    fn bad_ingests_are_rejected_without_poisoning_history() {
        let mut h = ConformanceHub::new();
        assert_eq!(h.ingest_cycle(1, &[pr("a", true)]), Err(HubError::NoBaseline));
        h.establish_baseline(baseline3()).unwrap();
        assert_eq!(h.establish_baseline(baseline3()), Err(HubError::BaselineAlreadySet));
        assert_eq!(h.ingest_cycle(1, &[]), Err(HubError::EmptyCycle));
        assert!(matches!(
            h.ingest_cycle(1, &[pr("a", true), pr("a", true)]),
            Err(HubError::DuplicateProbe(_))
        ));
        assert_eq!(h.cycle_count(), 0);
        h.ingest_cycle(7, &[pr("token/session", true)]).unwrap();
        assert_eq!(
            h.ingest_cycle(7, &[pr("token/session", true)]),
            Err(HubError::NonMonotonicCycle { last: 7, got: 7 })
        );
        assert_eq!(h.cycle_count(), 1);
    }

    #[test]
    fn persistent_regressions_need_every_cycle_in_window() {
        let mut h = hub();
        let bad = [pr("token/session", false), pr("registry/read", true), pr("object/query", false)];
        let good = [pr("token/session", true), pr("registry/read", true), pr("object/query", false)];
        for i in 1..=4u64 {
            h.ingest_cycle(i, &bad).unwrap();
        }
        h.ingest_cycle(5, &good).unwrap();
        assert_eq!(h.persistent_regressions(4), Vec::<String>::new()); // window incl. good cycle
        assert_eq!(h.persistent_regressions(1), Vec::<String>::new());
        assert_eq!(h.persistent_regressions(6), Vec::<String>::new()); // not enough cycles
        assert_eq!(h.persistent_regressions(0), Vec::<String>::new());
        assert_eq!(h.ever_regressed(), vec!["token/session"]);
        assert_eq!(h.clean_streak(), 1);
    }

    #[test]
    fn base_pin_is_immutable_and_verifies() {
        let mut h = hub();
        assert_eq!(h.verify_base(b"base-image"), None); // no pin != success
        let pin = BasePin::from_bytes("donor-base", b"base-image").unwrap();
        assert!(pin.verify(b"base-image"));
        assert!(!pin.verify(b"base-imagf"));
        assert!(pin.verify_hex(&pin.hash_hex()));
        assert!(!pin.verify_hex("0000000000000000"));
        h.pin_base(pin.clone()).unwrap();
        h.pin_base(pin).unwrap(); // identical re-pin is idempotent
        assert_eq!(h.verify_base(b"base-image"), Some(true));
        assert_eq!(h.verify_base(b"other"), Some(false));
        let moved = BasePin::from_bytes("donor-base", b"other").unwrap();
        assert_eq!(h.pin_base(moved), Err(HubError::BasePinAlreadySet));
        assert_eq!(h.verify_base(b"base-image"), Some(true)); // unmoved
        assert_eq!(BasePin::from_bytes("  ", b"x"), Err(HubError::EmptyPinLabel));
    }

    #[test]
    fn sealed_bundle_checks_ok_tamper_missing_and_extra() {
        let bundle = SealedBundle::seal(vec![
            entry("lib/a.dll", b"aaaa"),
            entry("lib/b.dll", b"bbbb"),
            entry("readme.txt", b"hi"),
        ])
        .unwrap();
        assert!(bundle.verify_seal());
        assert!(bundle.verify_seal_hex(&bundle.seal_hex()));
        // Entries are stored path-sorted regardless of input order.
        let paths: Vec<&str> = bundle.entries().iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, vec!["lib/a.dll", "lib/b.dll", "readme.txt"]);
        let same = vec![entry("readme.txt", b"hi"), entry("lib/b.dll", b"bbbb"), entry("lib/a.dll", b"aaaa")];
        assert!(bundle.check(&same).is_ok());
        // Same seal from a differently ordered manifest.
        assert_eq!(SealedBundle::seal(same).unwrap().seal_hash(), bundle.seal_hash());

        let tampered = vec![entry("lib/a.dll", b"aaab"), entry("lib/b.dll", b"bbbb"), entry("readme.txt", b"hi")];
        let c = bundle.check(&tampered);
        assert_eq!(c.mismatched, vec!["lib/a.dll"]);
        assert!(!c.is_ok());

        let drifted = vec![entry("lib/a.dll", b"aaaa"), entry("lib/evil.dll", b"x")];
        let c = bundle.check(&drifted);
        assert_eq!(c.missing, vec!["lib/b.dll", "readme.txt"]);
        assert_eq!(c.extra, vec!["lib/evil.dll"]);
    }

    #[test]
    fn manifest_rejects_traversal_duplicates_and_empty() {
        assert_eq!(SealedBundle::seal(vec![]), Err(HubError::EmptyManifest));
        for bad in ["../escape", "/abs/path", "a//b", "a\\b", "a/./b", "C:/x", ""] {
            assert!(
                ManifestEntry::from_bytes(bad, b"x").is_err(),
                "path {bad:?} must be rejected"
            );
        }
        assert!(matches!(
            SealedBundle::seal(vec![entry("a.txt", b"1"), entry("a.txt", b"2")]),
            Err(HubError::DuplicateManifestPath(_))
        ));
    }

    #[test]
    fn bundle_seal_binds_to_base_pin() {
        let mut h = hub();
        assert_eq!(h.verify_bundle_against_pin(), None);
        let bundle = SealedBundle::seal(vec![entry("a.txt", b"alpha")]).unwrap();
        // Pin the seal itself: manifest and pin now vouch for each other.
        h.pin_base(BasePin::from_hash("bundle-seal", bundle.seal_hash()).unwrap()).unwrap();
        h.seal_bundle(bundle.clone()).unwrap();
        h.seal_bundle(bundle).unwrap(); // identical re-seal idempotent
        assert_eq!(h.verify_bundle_against_pin(), Some(true));
        assert!(h.check_bundle(&[entry("a.txt", b"alpha")]).unwrap().is_ok());
        let other = SealedBundle::seal(vec![entry("a.txt", b"beta!")]).unwrap();
        assert_eq!(h.seal_bundle(other), Err(HubError::BundleAlreadySealed));
        assert_eq!(h.verify_bundle_against_pin(), Some(true)); // unmoved
    }

    #[test]
    fn full_loop_five_cycles_with_pin_and_bundle() {
        let mut h = hub();
        h.pin_base(BasePin::from_bytes("donor-base", b"base-v1").unwrap()).unwrap();
        let bundle = SealedBundle::seal(vec![entry("probe.bin", b"base-v1")]).unwrap();
        h.seal_bundle(bundle).unwrap();
        assert_eq!(h.verify_base(b"base-v1"), Some(true));
        assert!(h.check_bundle(&[entry("probe.bin", b"base-v1")]).unwrap().is_ok());
        let cycle = [pr("token/session", true), pr("registry/read", true), pr("object/query", true)];
        for i in 1..=5u64 {
            let r = h.ingest_cycle(i, &cycle).unwrap();
            assert_eq!(r.pass_rate_bps, Some(10_000));
            assert_eq!(r.improvements, vec!["object/query"]);
            assert!(r.is_clean());
        }
        assert_eq!(h.overall_pass_rate_bps(), Some(10_000));
        assert_eq!(h.clean_streak(), 5);
        // Base drift is caught even while probes stay green.
        assert_eq!(h.verify_base(b"base-v2"), Some(false));
    }
}
