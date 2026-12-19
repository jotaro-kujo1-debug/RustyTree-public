//! Topology / automation envelope validator.
//!
//! Original, std-only Rust written for RustyTree. No donor code is copied.
//! The patterns combined here are generic operational ones: a loopback-only
//! control portal, a single-writer guard token, exact manifest pins, a
//! dependency-ordered teardown, and an artifact-counter gate that requires
//! `fails == 0` before a run may be called good.
//!
//! Relevance to RustyTree: automation that boots a guest, drives Wine/NK
//! probes, or collects proof artifacts needs one fail-closed envelope check
//! *before* it acts and one verdict check *after* it finishes. A portal bound
//! to a LAN address, two writers racing one prefix, a drifted pinned binary,
//! a teardown that kills a dependency before its dependent, or a counter set
//! with a nonzero failure count must each stop the run loudly instead of
//! producing a green-looking result. This module is that check, deliberately
//! not wired into `lib.rs` yet and deliberately free of I/O: callers supply
//! the observed values, this code only judges them.
//!
//! Honesty: all violations are collected, missing evidence fails, and
//! nothing is zero-filled or guessed.

#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::net::IpAddr;

/// Hard ceilings so a malformed envelope cannot make validation unbounded.
pub const MAX_NODES: usize = 256;
pub const MAX_PINS: usize = 128;
pub const MAX_NAME_LEN: usize = 128;
/// A pinned digest is a SHA-256 hex string: 64 lowercase hex characters.
pub const DIGEST_HEX_LEN: usize = 64;

// =====================================================================
// Violations and report
// =====================================================================

/// One concrete reason an envelope is not acceptable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Violation {
    PortalNotLoopback { bind: String },
    PortalPortZero,
    PortalNameInvalid { name: String },
    WriterHolderInvalid { holder: String },
    WriterTokenStale { holder: String, epoch: u64 },
    WriterAlreadyHeld { holder: String },
    PinNameInvalid { name: String },
    PinVersionFloating { name: String, version: String },
    PinDigestInvalid { name: String },
    PinDuplicate { name: String },
    PinMissing { name: String },
    PinDrift { name: String },
    PinUnexpected { name: String },
    NodeDuplicate { id: String },
    NodeIdInvalid { id: String },
    NodeSelfDependency { id: String },
    NodeDependencyUnknown { id: String, dependency: String },
    TopologyCycle { remaining: Vec<String> },
    TeardownSetMismatch,
    TeardownOrderWrong { before: String, after: String },
    CountersNoChecks,
    CountersFailsNonZero { fails: u64 },
    CountersUnaccounted { checks: u64, passes: u64, fails: u64 },
    CountersNoArtifacts,
    LimitExceeded { what: &'static str, limit: usize, got: usize },
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use Violation::*;
        match self {
            PortalNotLoopback { bind } => write!(f, "portal bind {bind} is not loopback"),
            PortalPortZero => write!(f, "portal port is 0 (unpinned)"),
            PortalNameInvalid { name } => write!(f, "portal name {name:?} is invalid"),
            WriterHolderInvalid { holder } => write!(f, "writer holder {holder:?} is invalid"),
            WriterTokenStale { holder, epoch } => {
                write!(f, "writer token for {holder:?} at epoch {epoch} is stale")
            }
            WriterAlreadyHeld { holder } => write!(f, "writer guard already held by {holder:?}"),
            PinNameInvalid { name } => write!(f, "pin name {name:?} is invalid"),
            PinVersionFloating { name, version } => {
                write!(f, "pin {name:?} version {version:?} is floating, not exact")
            }
            PinDigestInvalid { name } => {
                write!(f, "pin {name:?} digest is not {DIGEST_HEX_LEN} lowercase hex chars")
            }
            PinDuplicate { name } => write!(f, "pin {name:?} appears twice"),
            PinMissing { name } => write!(f, "pinned entry {name:?} was not observed"),
            PinDrift { name } => write!(f, "observed entry {name:?} differs from its pin"),
            PinUnexpected { name } => write!(f, "observed entry {name:?} has no pin"),
            NodeDuplicate { id } => write!(f, "node {id:?} appears twice"),
            NodeIdInvalid { id } => write!(f, "node id {id:?} is invalid"),
            NodeSelfDependency { id } => write!(f, "node {id:?} depends on itself"),
            NodeDependencyUnknown { id, dependency } => {
                write!(f, "node {id:?} depends on unknown node {dependency:?}")
            }
            TopologyCycle { remaining } => {
                write!(f, "topology has a dependency cycle among {remaining:?}")
            }
            TeardownSetMismatch => write!(f, "teardown list is not exactly the node set"),
            TeardownOrderWrong { before, after } => {
                write!(f, "teardown removes {before:?} before dependent {after:?} is gone")
            }
            CountersNoChecks => write!(f, "no checks were run"),
            CountersFailsNonZero { fails } => {
                write!(f, "artifact counters report fails={fails}, gate requires 0")
            }
            CountersUnaccounted { checks, passes, fails } => {
                write!(f, "counters unaccounted: checks={checks} passes={passes} fails={fails}")
            }
            CountersNoArtifacts => write!(f, "no artifacts were produced"),
            LimitExceeded { what, limit, got } => {
                write!(f, "{what} count {got} exceeds limit {limit}")
            }
        }
    }
}

/// The verdict of one envelope validation: every violation found, in a
/// deterministic order (portal, writer, pins, topology, teardown, counters).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub violations: Vec<Violation>,
}

impl Report {
    /// True only when nothing at all was wrong.
    pub fn ok(&self) -> bool {
        self.violations.is_empty()
    }

    pub fn violation_count(&self) -> usize {
        self.violations.len()
    }

    /// One line per violation, for a run log. Empty when `ok()`.
    pub fn render(&self) -> String {
        self.violations
            .iter()
            .map(|v| format!("FAIL {v}"))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME_LEN
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
        && !name.starts_with('/')
        && !name.contains("..")
}

// =====================================================================
// Loopback portal
// =====================================================================

/// A control/automation portal endpoint. Only loopback binds are allowed:
/// the portal must never be reachable from the LAN, and the port must be
/// pinned (nonzero) so a run log names the exact endpoint it used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Portal {
    pub name: String,
    pub bind: IpAddr,
    pub port: u16,
}

impl Portal {
    pub fn validate(&self, out: &mut Vec<Violation>) {
        if !valid_name(&self.name) {
            out.push(Violation::PortalNameInvalid {
                name: self.name.clone(),
            });
        }
        // is_loopback covers 127.0.0.0/8 and ::1. Wildcards (0.0.0.0, ::)
        // and LAN addresses are not loopback and are refused here.
        if !self.bind.is_loopback() {
            out.push(Violation::PortalNotLoopback {
                bind: self.bind.to_string(),
            });
        }
        if self.port == 0 {
            out.push(Violation::PortalPortZero);
        }
    }
}

// =====================================================================
// Single-writer guard token
// =====================================================================

/// Proof that one holder currently owns the write side. The epoch increases
/// on every acquisition, so a token from a previous holder (or a previous
/// tenure of the same holder) can never write again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardToken {
    pub holder: String,
    pub epoch: u64,
    nonce: u64,
}

/// The guard itself. Exactly one token is live at a time; acquiring while
/// held is refused rather than queued, because a second writer appearing at
/// all means the automation topology is already wrong.
#[derive(Debug, Clone, Default)]
pub struct SingleWriterGuard {
    live: Option<GuardToken>,
    next_epoch: u64,
    next_nonce: u64,
}

impl SingleWriterGuard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn current_holder(&self) -> Option<&str> {
        self.live.as_ref().map(|t| t.holder.as_str())
    }

    pub fn acquire(&mut self, holder: &str) -> Result<GuardToken, Violation> {
        if !valid_name(holder) {
            return Err(Violation::WriterHolderInvalid {
                holder: holder.to_string(),
            });
        }
        if let Some(live) = &self.live {
            return Err(Violation::WriterAlreadyHeld {
                holder: live.holder.clone(),
            });
        }
        self.next_epoch += 1;
        self.next_nonce = self
            .next_nonce
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let token = GuardToken {
            holder: holder.to_string(),
            epoch: self.next_epoch,
            nonce: self.next_nonce,
        };
        self.live = Some(token.clone());
        Ok(token)
    }

    /// May this token write right now? Only the exact live token may.
    pub fn check_write(&self, token: &GuardToken) -> Result<(), Violation> {
        match &self.live {
            Some(live) if live == token => Ok(()),
            _ => Err(Violation::WriterTokenStale {
                holder: token.holder.clone(),
                epoch: token.epoch,
            }),
        }
    }

    /// Release only by the live token; a stale token cannot free a
    /// successor's tenure.
    pub fn release(&mut self, token: &GuardToken) -> Result<(), Violation> {
        self.check_write(token)?;
        self.live = None;
        Ok(())
    }
}

// =====================================================================
// Manifest pins
// =====================================================================

/// One exact pin: a named entry at an exact version with an exact digest.
/// Floating selectors (`latest`, `*`, ranges) are refused — a pin that can
/// move is not a pin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestPin {
    pub name: String,
    pub version: String,
    pub digest_hex: String,
}

/// What was actually observed for one manifest entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedEntry {
    pub name: String,
    pub version: String,
    pub digest_hex: String,
}

fn version_is_exact(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= MAX_NAME_LEN
        && !matches!(version, "latest" | "*" | "any" | "stable" | "head")
        && !version.contains(['*', '~', '^', '>', '<', '=', ' ', ','])
        && version.chars().next().is_some_and(|c| c.is_ascii_digit())
}

fn digest_is_valid(digest: &str) -> bool {
    digest.len() == DIGEST_HEX_LEN
        && digest
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// Check pins against observations. Both directions are checked: a pinned
/// entry that is missing or drifted fails, and an observed entry with no
/// pin fails too — unpinned material must not slip into a run unnoticed.
pub fn validate_pins(
    pins: &[ManifestPin],
    observed: &[ObservedEntry],
    out: &mut Vec<Violation>,
) {
    if pins.len() > MAX_PINS {
        out.push(Violation::LimitExceeded {
            what: "pin",
            limit: MAX_PINS,
            got: pins.len(),
        });
    }
    let mut pin_by_name: BTreeMap<&str, &ManifestPin> = BTreeMap::new();
    for pin in pins {
        if !valid_name(&pin.name) {
            out.push(Violation::PinNameInvalid {
                name: pin.name.clone(),
            });
        }
        if !version_is_exact(&pin.version) {
            out.push(Violation::PinVersionFloating {
                name: pin.name.clone(),
                version: pin.version.clone(),
            });
        }
        if !digest_is_valid(&pin.digest_hex) {
            out.push(Violation::PinDigestInvalid {
                name: pin.name.clone(),
            });
        }
        if pin_by_name.insert(pin.name.as_str(), pin).is_some() {
            out.push(Violation::PinDuplicate {
                name: pin.name.clone(),
            });
        }
    }
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for entry in observed {
        seen.insert(entry.name.as_str());
        match pin_by_name.get(entry.name.as_str()) {
            None => out.push(Violation::PinUnexpected {
                name: entry.name.clone(),
            }),
            Some(pin) => {
                if pin.version != entry.version || pin.digest_hex != entry.digest_hex {
                    out.push(Violation::PinDrift {
                        name: entry.name.clone(),
                    });
                }
            }
        }
    }
    for name in pin_by_name.keys() {
        if !seen.contains(name) {
            out.push(Violation::PinMissing {
                name: (*name).to_string(),
            });
        }
    }
}

// =====================================================================
// Topology and teardown order
// =====================================================================

/// One topology node and the nodes it depends on (must outlive it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub id: String,
    pub depends_on: Vec<String>,
}

impl Node {
    pub fn new(id: &str, depends_on: &[&str]) -> Self {
        Node {
            id: id.to_string(),
            depends_on: depends_on.iter().map(|s| (*s).to_string()).collect(),
        }
    }
}

/// Structural checks: unique valid ids, dependencies known, no self-loop.
fn validate_nodes(nodes: &[Node], out: &mut Vec<Violation>) -> BTreeSet<String> {
    if nodes.len() > MAX_NODES {
        out.push(Violation::LimitExceeded {
            what: "node",
            limit: MAX_NODES,
            got: nodes.len(),
        });
    }
    let mut ids: BTreeSet<String> = BTreeSet::new();
    for node in nodes {
        if !valid_name(&node.id) {
            out.push(Violation::NodeIdInvalid { id: node.id.clone() });
        }
        if !ids.insert(node.id.clone()) {
            out.push(Violation::NodeDuplicate { id: node.id.clone() });
        }
    }
    for node in nodes {
        for dep in &node.depends_on {
            if dep == &node.id {
                out.push(Violation::NodeSelfDependency { id: node.id.clone() });
            } else if !ids.contains(dep) {
                out.push(Violation::NodeDependencyUnknown {
                    id: node.id.clone(),
                    dependency: dep.clone(),
                });
            }
        }
    }
    ids
}

/// Deterministic teardown order: dependents before their dependencies,
/// ties broken by id so every run of the same topology tears down the same
/// way. Returns the cycle members instead if the graph cannot be ordered.
pub fn teardown_order(nodes: &[Node]) -> Result<Vec<String>, Violation> {
    let mut scratch = Vec::new();
    let ids = validate_nodes(nodes, &mut scratch);
    if let Some(first) = scratch.into_iter().next() {
        return Err(first);
    }
    // dependents[dep] = nodes that must be removed before `dep`.
    let mut dependents: BTreeMap<String, BTreeSet<String>> =
        ids.iter().map(|id| (id.clone(), BTreeSet::new())).collect();
    for node in nodes {
        for dep in &node.depends_on {
            dependents
                .get_mut(dep)
                .expect("dependency checked known")
                .insert(node.id.clone());
        }
    }
    let mut remaining: BTreeSet<String> = ids;
    let mut order: Vec<String> = Vec::new();
    while !remaining.is_empty() {
        // A node may go once nothing still present depends on it.
        let ready: Vec<String> = remaining
            .iter()
            .filter(|id| dependents[*id].iter().all(|d| !remaining.contains(d)))
            .cloned()
            .collect();
        if ready.is_empty() {
            return Err(Violation::TopologyCycle {
                remaining: remaining.into_iter().collect(),
            });
        }
        for id in ready {
            remaining.remove(&id);
            order.push(id);
        }
    }
    Ok(order)
}

/// Check a proposed teardown list against the topology: it must name every
/// node exactly once, and no node may appear before a node that depends
/// on it.
pub fn validate_teardown(
    nodes: &[Node],
    proposed: &[String],
    out: &mut Vec<Violation>,
) {
    let ids: BTreeSet<String> = nodes.iter().map(|n| n.id.clone()).collect();
    let proposed_set: BTreeSet<String> = proposed.iter().cloned().collect();
    if proposed.len() != ids.len() || proposed_set != ids {
        out.push(Violation::TeardownSetMismatch);
        return; // order checks on a wrong set would only add noise
    }
    let position: BTreeMap<&str, usize> = proposed
        .iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), i))
        .collect();
    for node in nodes {
        for dep in &node.depends_on {
            if let (Some(&node_pos), Some(&dep_pos)) =
                (position.get(node.id.as_str()), position.get(dep.as_str()))
            {
                if dep_pos < node_pos {
                    out.push(Violation::TeardownOrderWrong {
                        before: dep.clone(),
                        after: node.id.clone(),
                    });
                }
            }
        }
    }
}

// =====================================================================
// Artifact counters: the fails=0 gate
// =====================================================================

/// Counters a run reports alongside its artifacts. The gate is exact:
/// at least one check ran, every check is accounted for as pass or fail,
/// `fails` is exactly 0, and at least one artifact exists to inspect.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ArtifactCounters {
    pub checks: u64,
    pub passes: u64,
    pub fails: u64,
    pub artifacts: u64,
}

impl ArtifactCounters {
    pub fn validate(&self, out: &mut Vec<Violation>) {
        if self.checks == 0 {
            out.push(Violation::CountersNoChecks);
        }
        if self.passes.saturating_add(self.fails) != self.checks {
            out.push(Violation::CountersUnaccounted {
                checks: self.checks,
                passes: self.passes,
                fails: self.fails,
            });
        }
        if self.fails != 0 {
            out.push(Violation::CountersFailsNonZero { fails: self.fails });
        }
        if self.artifacts == 0 {
            out.push(Violation::CountersNoArtifacts);
        }
    }

    /// The gate on its own, for callers that only have counters.
    pub fn gate_passes(&self) -> bool {
        let mut out = Vec::new();
        self.validate(&mut out);
        out.is_empty()
    }
}

// =====================================================================
// The envelope
// =====================================================================

/// Everything one automation run claims about itself, judged as a whole.
#[derive(Debug, Clone)]
pub struct Envelope {
    pub portal: Portal,
    /// The writer token the run claims to hold, checked against the guard.
    pub writer: GuardToken,
    pub pins: Vec<ManifestPin>,
    pub observed: Vec<ObservedEntry>,
    pub nodes: Vec<Node>,
    /// Proposed teardown order; `None` means "derive and check the graph
    /// is orderable", `Some` additionally checks the exact proposal.
    pub teardown: Option<Vec<String>>,
    pub counters: ArtifactCounters,
}

impl Envelope {
    /// Judge the envelope against the live guard. Collects all violations.
    pub fn validate(&self, guard: &SingleWriterGuard) -> Report {
        let mut out: Vec<Violation> = Vec::new();
        self.portal.validate(&mut out);
        if let Err(v) = guard.check_write(&self.writer) {
            out.push(v);
        }
        validate_pins(&self.pins, &self.observed, &mut out);
        validate_nodes(&self.nodes, &mut out);
        match &self.teardown {
            Some(proposed) => validate_teardown(&self.nodes, proposed, &mut out),
            None => {
                if let Err(Violation::TopologyCycle { remaining }) =
                    teardown_order(&self.nodes)
                {
                    out.push(Violation::TopologyCycle { remaining });
                }
                // Structural problems were already reported above; only a
                // cycle is new information from the ordering attempt.
            }
        }
        self.counters.validate(&mut out);
        Report { violations: out }
    }
}

// =====================================================================
// Tests — every scenario runs a 5-cycle baseline
// =====================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    const CYCLES: u64 = 5;

    fn digest(byte: u8) -> String {
        // 64 lowercase hex chars, distinct per byte value used below.
        format!("{byte:02x}").repeat(32)
    }

    fn good_nodes() -> Vec<Node> {
        vec![
            Node::new("portal", &[]),
            Node::new("guest", &["portal"]),
            Node::new("probe", &["guest", "portal"]),
            Node::new("collector", &["probe"]),
        ]
    }

    fn pin(name: &str, version: &str, byte: u8) -> ManifestPin {
        ManifestPin { name: name.into(), version: version.into(), digest_hex: digest(byte) }
    }
    fn obs(name: &str, version: &str, byte: u8) -> ObservedEntry {
        ObservedEntry { name: name.into(), version: version.into(), digest_hex: digest(byte) }
    }
    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_string()).collect()
    }

    fn good_envelope(writer: GuardToken) -> Envelope {
        Envelope {
            portal: Portal {
                name: "automation-portal".to_string(),
                bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
                port: 8765,
            },
            writer,
            pins: vec![pin("wine", "12.0-rc2", 0xaa), pin("nk-image", "1.4.0", 0xbb)],
            observed: vec![obs("wine", "12.0-rc2", 0xaa), obs("nk-image", "1.4.0", 0xbb)],
            nodes: good_nodes(),
            teardown: Some(strings(&["collector", "probe", "guest", "portal"])),
            counters: ArtifactCounters { checks: 42, passes: 42, fails: 0, artifacts: 3 },
        }
    }

    #[test]
    fn good_envelope_passes_five_cycles() {
        let mut guard = SingleWriterGuard::new();
        for cycle in 0..CYCLES {
            let token = guard.acquire("runner").expect("acquire");
            assert_eq!(token.epoch, cycle + 1, "epoch must climb each cycle");
            let report = good_envelope(token.clone()).validate(&guard);
            assert!(report.ok(), "cycle {cycle}: {}", report.render());
            guard.release(&token).expect("release");
            assert_eq!(guard.current_holder(), None);
        }
    }

    #[test]
    fn portal_must_be_loopback_with_pinned_port() {
        for _ in 0..CYCLES {
            for bind in [
                IpAddr::V4(Ipv4Addr::UNSPECIFIED),
                IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10)),
                IpAddr::V6(Ipv6Addr::UNSPECIFIED),
            ] {
                let mut out = Vec::new();
                Portal {
                    name: "p".to_string(),
                    bind,
                    port: 8765,
                }
                .validate(&mut out);
                assert_eq!(out.len(), 1);
                assert!(matches!(out[0], Violation::PortalNotLoopback { .. }));
            }
            for bind in [
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2)),
                IpAddr::V6(Ipv6Addr::LOCALHOST),
            ] {
                let mut out = Vec::new();
                Portal {
                    name: "p".to_string(),
                    bind,
                    port: 8765,
                }
                .validate(&mut out);
                assert!(out.is_empty(), "{bind} should pass: {out:?}");
            }
            let mut out = Vec::new();
            Portal {
                name: "p".to_string(),
                bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
                port: 0,
            }
            .validate(&mut out);
            assert_eq!(out, vec![Violation::PortalPortZero]);
        }
    }

    #[test]
    fn single_writer_guard_refuses_second_and_stale() {
        let mut guard = SingleWriterGuard::new();
        let mut previous: Option<GuardToken> = None;
        for _ in 0..CYCLES {
            let token = guard.acquire("runner").expect("acquire");
            // A second writer is refused while the first holds the guard.
            assert!(matches!(
                guard.acquire("intruder"),
                Err(Violation::WriterAlreadyHeld { .. })
            ));
            // Last cycle's token is stale and cannot write or release.
            if let Some(stale) = &previous {
                assert!(matches!(
                    guard.check_write(stale),
                    Err(Violation::WriterTokenStale { .. })
                ));
                assert!(guard.release(stale).is_err());
                assert_eq!(guard.current_holder(), Some("runner"));
            }
            assert!(guard.check_write(&token).is_ok());
            guard.release(&token).expect("release");
            previous = Some(token);
        }
        assert!(matches!(
            guard.acquire("bad holder!"),
            Err(Violation::WriterHolderInvalid { .. })
        ));
    }

    #[test]
    fn manifest_pins_must_match_exactly_both_ways() {
        for _ in 0..CYCLES {
            let mut guard = SingleWriterGuard::new();
            let token = guard.acquire("runner").unwrap();

            // Drifted digest.
            let mut env = good_envelope(token.clone());
            env.observed[0].digest_hex = digest(0xcc);
            let report = env.validate(&guard);
            assert_eq!(report.violation_count(), 1);
            assert!(matches!(report.violations[0], Violation::PinDrift { .. }));

            // Missing pinned entry.
            let mut env = good_envelope(token.clone());
            env.observed.pop();
            let report = env.validate(&guard);
            assert!(matches!(
                report.violations[0],
                Violation::PinMissing { .. }
            ));

            // Unpinned observed entry.
            let mut env = good_envelope(token.clone());
            env.observed.push(obs("surprise", "9.9.9", 0xdd));
            let report = env.validate(&guard);
            assert!(matches!(
                report.violations[0],
                Violation::PinUnexpected { .. }
            ));

            // Floating version and malformed digest on the pin itself.
            let mut env = good_envelope(token.clone());
            env.pins[0].version = "latest".to_string();
            env.observed[0].version = "latest".to_string();
            env.pins[1].digest_hex = "XYZ".to_string();
            env.observed[1].digest_hex = "XYZ".to_string();
            let report = env.validate(&guard);
            assert_eq!(report.violation_count(), 2, "{}", report.render());
            guard.release(&token).unwrap();
        }
    }

    #[test]
    fn teardown_order_is_dependents_first_and_checked() {
        for _ in 0..CYCLES {
            let order = teardown_order(&good_nodes()).expect("orderable");
            assert_eq!(order, vec!["collector", "probe", "guest", "portal"]);

            // Dependency removed before its dependent: refused.
            let mut out = Vec::new();
            validate_teardown(
                &good_nodes(),
                &strings(&["portal", "guest", "probe", "collector"]),
                &mut out,
            );
            assert!(!out.is_empty());
            assert!(out
                .iter()
                .all(|v| matches!(v, Violation::TeardownOrderWrong { .. })));

            // Wrong set (missing node, duplicated node): refused once.
            for bad in [
                strings(&["collector", "probe"]),
                strings(&["collector", "probe", "guest", "guest"]),
            ] {
                let mut out = Vec::new();
                validate_teardown(&good_nodes(), &bad, &mut out);
                assert_eq!(out, vec![Violation::TeardownSetMismatch]);
            }
        }
    }

    #[test]
    fn topology_cycle_and_bad_refs_are_refused() {
        for _ in 0..CYCLES {
            let cyclic = vec![Node::new("a", &["b"]), Node::new("b", &["a"])];
            assert!(matches!(
                teardown_order(&cyclic),
                Err(Violation::TopologyCycle { .. })
            ));

            let mut guard = SingleWriterGuard::new();
            let token = guard.acquire("runner").unwrap();
            let mut env = good_envelope(token.clone());
            env.nodes = cyclic;
            env.teardown = None; // derive: cycle must surface in the report
            let report = env.validate(&guard);
            assert!(report
                .violations
                .iter()
                .any(|v| matches!(v, Violation::TopologyCycle { .. })));

            let mut env = good_envelope(token.clone());
            env.nodes = vec![
                Node::new("a", &["ghost"]),
                Node::new("a", &[]),
                Node::new("b", &["b"]),
            ];
            env.teardown = None;
            let report = env.validate(&guard);
            assert!(report
                .violations
                .iter()
                .any(|v| matches!(v, Violation::NodeDependencyUnknown { .. })));
            assert!(report
                .violations
                .iter()
                .any(|v| matches!(v, Violation::NodeDuplicate { .. })));
            assert!(report
                .violations
                .iter()
                .any(|v| matches!(v, Violation::NodeSelfDependency { .. })));
            guard.release(&token).unwrap();
        }
    }

    #[test]
    fn counters_gate_requires_fails_zero_and_accounting() {
        for _ in 0..CYCLES {
            let c = |checks, passes, fails, artifacts| ArtifactCounters {
                checks, passes, fails, artifacts,
            };
            assert!(c(5, 5, 0, 1).gate_passes());
            // Any nonzero fails closes the gate.
            assert!(!c(5, 4, 1, 1).gate_passes());
            // No checks at all is not success.
            assert!(!ArtifactCounters::default().gate_passes());
            // Unaccounted checks (pass+fail != checks) close the gate.
            assert!(!c(5, 3, 0, 1).gate_passes());
            // Passing counters with no artifact to inspect close the gate.
            assert!(!c(5, 5, 0, 0).gate_passes());
        }
    }

    #[test]
    fn envelope_collects_all_violations_not_just_first() {
        for _ in 0..CYCLES {
            let mut guard = SingleWriterGuard::new();
            let token = guard.acquire("runner").unwrap();
            let mut env = good_envelope(token.clone());
            env.portal.bind = IpAddr::V4(Ipv4Addr::UNSPECIFIED); // LAN-reachable
            env.portal.port = 0; // unpinned
            env.observed[0].digest_hex = digest(0xee); // pin drift
            env.counters = ArtifactCounters { checks: 10, passes: 9, fails: 1, artifacts: 2 };
            let report = env.validate(&guard);
            assert!(!report.ok());
            assert_eq!(report.violation_count(), 4, "{}", report.render());
            assert_eq!(report.render().lines().count(), 4);
            guard.release(&token).unwrap();

            // After release the same envelope's writer token is stale too.
            let report = env.validate(&guard);
            assert_eq!(report.violation_count(), 5, "{}", report.render());
        }
    }
}
