//! Donor system composition validator (original, std-only).
//!
//! The eleven `donor_*` modules beside this file each validate their own
//! slice (bottle gates, brain advice, checkpoint/WAL, compat config, hub
//! conformance, IPC grants/trace, Ivy host policy, kernel gates, oracle
//! session, guest shell, topology envelope). None of them checks that
//! the *set* is complete and mutually consistent. That is this module:
//! a checklist that every expected donor module is present exactly
//! once, cross-module invariant checks over caller-supplied descriptor
//! cards, and an honest blocker list.
//!
//! Honesty rules, enforced in code rather than prose:
//! * This file inspects no sibling file, compiles nothing, boots
//!   nothing, and proves nothing live. It judges descriptors the caller
//!   supplies; a caller can lie on a card, and [`LIMITS`] says so in
//!   every report. `CompositionReady` means "the descriptor set is
//!   complete and consistent", never "the runtime works".
//! * Missing, unwired, unproven, unpinned, or epoch-less modules are
//!   *blockers*, listed by name. They are never zero-filled, defaulted
//!   to pass, or folded into a green verdict.
//! * Unsafe incoherence (a gate that is not deny-by-default, a
//!   network-facing module that is not loopback-only, an advisory
//!   module claiming authority, a forbidden capability claim, epoch /
//!   schema / pin disagreement) is a *violation*: the composition is
//!   invalid, not merely unfinished.
//! * Declared blockers on a card are carried into the report verbatim;
//!   validation never drops bad news.
//! * This module is not wired into `lib.rs` by this file; wiring is a
//!   separate, visible step. [`template_descriptor`] therefore reports
//!   every module unwired and unproven, so the template itself can
//!   never be mistaken for a ready system.
//!
//! Deterministic: same descriptor, same report, byte for byte,
//! regardless of card order. No I/O, no clock, no threads.
#![allow(dead_code)]
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
/// Hard bounds so a malformed descriptor cannot make validation unbounded.
pub const MAX_MODULES: usize = 64;
pub const MAX_NAME_LEN: usize = 64;
pub const MAX_CAPS_PER_MODULE: usize = 64;
pub const MAX_DEPS_PER_MODULE: usize = 32;
pub const MAX_BLOCKERS_PER_MODULE: usize = 32;
pub const MAX_TEXT_LEN: usize = 256;
/// Limits that hold for every report this module produces.
pub const LIMITS: &[&str] = &[
    "descriptor-only: sibling files are not read, compiled, or executed",
    "caller-supplied cards can lie; evidence claims are not re-verified here",
    "CompositionReady is not live proof and not a runtime verdict",
    "this module does not wire itself into lib.rs",
];
/// Capability claims no donor module may ever make, in any role.
pub const FORBIDDEN_CAPS: &[&str] = &[
    "activation_tampering", "anti_cheat_bypass",
    "credential_disclosure", "lan_bind",
    "zero_filled_success",
];
/// The cross-module invariants [`validate`] enforces, in plain words.
pub const INVARIANTS: &[&str] = &[
    "every expected donor module present exactly once, no unknowns",
    "each module's role matches its expected role",
    "gate modules are deny-by-default; network-facing modules loopback-only",
    "advisory modules stay advisory and never claim execution authority",
    "oracle module never claims the hot path or handle lifetime",
    "no module claims a forbidden capability", "an exclusive capability has exactly one owner",
    "dependencies exist, are present, and form no cycle",
    "nonzero schema, epoch, and base pin agree across the whole set",
    "unwired, unproven, unpinned, or epoch-less modules block readiness",
];
/// What a donor module is for, compositionally. Roles carry rules:
/// only `Gate`/`Policy` may deny, `Advisory` may never authorize,
/// `Oracle` is cold-path truth only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role { Gate, Advisory, State, Config, Evidence, Policy, Oracle, Provisioning, Envelope }
/// How much proof backs a card. Anything below `Proven` blocks
/// readiness; `Missing` is not a softer `Unproven`, it is listed too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Evidence { Missing, Unproven, Proven }
/// One expected donor module and the flags its role in the set demands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpectedModule {
    pub name: &'static str, pub role: Role,
    pub requires_deny_default: bool, pub requires_loopback: bool,
    pub requires_advisory_only: bool,
}
const fn exp(name: &'static str, role: Role, deny: bool, loopback: bool, advisory: bool)
    -> ExpectedModule {
    ExpectedModule { name, role, requires_deny_default: deny,
        requires_loopback: loopback, requires_advisory_only: advisory }
}
/// The complete donor set, in checklist order. Adding a donor module
/// without adding it here (or vice versa) is exactly the drift the
/// checklist exists to catch, so this table is the single roster.
pub const EXPECTED_MODULES: &[ExpectedModule] = &[
    exp("donor_bottle", Role::Gate, true, false, false),
    exp("donor_brain", Role::Advisory, false, false, true),
    exp("donor_checkpoint", Role::State, true, false, false),
    exp("donor_compat", Role::Config, false, false, false),
    exp("donor_hub", Role::Evidence, false, false, false),
    exp("donor_ipc_trace", Role::Gate, true, true, false),
    exp("donor_ivy", Role::Policy, true, false, false),
    exp("donor_kernel", Role::Gate, true, false, false),
    exp("donor_oracle", Role::Oracle, true, true, false),
    exp("donor_shell", Role::Provisioning, true, true, false),
    exp("donor_topo", Role::Envelope, true, true, false),
];
fn expected(name: &str) -> Option<&'static ExpectedModule> {
    EXPECTED_MODULES.iter().find(|e| e.name == name)
}
/// Caller-supplied descriptor for one donor module. Every field is a
/// claim by the caller; [`validate`] checks claims against each other
/// and against [`EXPECTED_MODULES`], not against the filesystem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleCard {
    pub name: String, pub present: bool,
    pub wired: bool, pub std_only: bool,
    pub role: Role,
    /// Descriptor schema version; 0 means "not stated" and blocks.
    pub schema: u32,
    /// Composition epoch; 0 means "not stated" and blocks.
    pub epoch: u64,
    /// Shared base pin (lowercase hex, 16..=64 chars) if pinned.
    pub base_pin: Option<String>, pub deny_default: bool,
    pub loopback_only: bool, pub advisory_only: bool,
    pub evidence: Evidence,
    /// Names of donor modules this one depends on (caller-declared;
    /// the donor modules are standalone, so no dependency is invented
    /// here on their behalf).
    pub deps: Vec<String>,
    /// Capabilities claimed; exclusive ones must have a single owner.
    pub claimed_caps: BTreeSet<String>, pub exclusive_caps: BTreeSet<String>,
    /// Known blockers, carried into the report verbatim.
    pub declared_blockers: Vec<String>,
}
impl ModuleCard {
    /// A present-but-unproven card: the honest starting point. Nothing
    /// defaults to wired, proven, pinned, or epoch-stamped.
    pub fn new(name: &str, role: Role) -> Self {
        ModuleCard {
            name: name.to_string(),
            present: true,
            wired: false,
            std_only: true,
            role,
            schema: 0,
            epoch: 0,
            base_pin: None,
            deny_default: false,
            loopback_only: false,
            advisory_only: false,
            evidence: Evidence::Unproven,
            deps: Vec::new(),
            claimed_caps: BTreeSet::new(),
            exclusive_caps: BTreeSet::new(),
            declared_blockers: Vec::new(),
        }
    }
    pub fn wired(mut self, v: bool) -> Self { self.wired = v; self }
    pub fn evidence(mut self, v: Evidence) -> Self { self.evidence = v; self }
    pub fn schema_epoch(mut self, schema: u32, epoch: u64) -> Self {
        self.schema = schema; self.epoch = epoch; self
    }
    pub fn pin(mut self, pin: &str) -> Self {
        self.base_pin = Some(pin.to_string());
        self
    }
    pub fn flags(mut self, deny: bool, loopback: bool, advisory: bool) -> Self {
        self.deny_default = deny; self.loopback_only = loopback;
        self.advisory_only = advisory; self
    }
    pub fn dep(mut self, dep: &str) -> Self {
        self.deps.push(dep.to_string());
        self
    }
    pub fn cap(mut self, cap: &str) -> Self {
        self.claimed_caps.insert(cap.to_string());
        self
    }
    pub fn exclusive_cap(mut self, cap: &str) -> Self {
        self.exclusive_caps.insert(cap.to_string());
        self.claimed_caps.insert(cap.to_string());
        self
    }
    pub fn blocker(mut self, text: &str) -> Self {
        self.declared_blockers.push(text.to_string());
        self
    }
}
/// The whole composition as the caller describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemDescriptor {
    pub schema: u32, pub epoch: u64,
    pub base_pin: Option<String>, pub modules: Vec<ModuleCard>,
}
/// A roster template: every expected module, correct role and required
/// flags, but unwired, unproven, unpinned, schema/epoch unstated.
/// Structurally valid, honestly blocked — never ready by construction.
pub fn template_descriptor() -> SystemDescriptor {
    SystemDescriptor {
        schema: 0,
        epoch: 0,
        base_pin: None,
        modules: EXPECTED_MODULES
            .iter()
            .map(|e| {
                ModuleCard::new(e.name, e.role).flags(
                    e.requires_deny_default,
                    e.requires_loopback,
                    e.requires_advisory_only,
                )
            })
            .collect(),
    }
}
/// Unsafe or incoherent composition: invalid, not merely unfinished.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Violation {
    TooManyModules(usize),
    BadName(String),
    DuplicateModule(String),
    UnknownModule(String),
    RoleMismatch { module: String, expected: Role, claimed: Role },
    NotStdOnly(String),
    WiredButAbsent(String),
    GateNotDenyDefault(String),
    NetworkNotLoopback(String),
    AdvisoryNotLocked(String),
    AdvisoryClaimsAuthority(String),
    OracleClaimsHotPath(String),
    ForbiddenCap { module: String, cap: String },
    ExclusiveCapClash { cap: String, owners: Vec<String> },
    ExclusiveCapNotClaimed { module: String, cap: String },
    TooMany { module: String, field: &'static str, count: usize },
    BadText { module: String, field: &'static str },
    SelfDependency(String),
    DuplicateDependency { module: String, dep: String },
    UnknownDependency { module: String, dep: String },
    DependencyAbsent { module: String, dep: String },
    DependencyCycle(Vec<String>),
    SchemaMismatch { module: String, module_schema: u32, system_schema: u32 },
    EpochMismatch { module: String, module_epoch: u64, system_epoch: u64 },
    PinMalformed { module: String },
    PinMismatch { module: String },
}
impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use Violation::*;
        match self {
            TooManyModules(n) => write!(f, "too many modules: {n}"),
            BadName(n) => write!(f, "bad module name: {n:?}"),
            DuplicateModule(n) => write!(f, "duplicate module card: {n}"),
            UnknownModule(n) => write!(f, "unknown module (not on roster): {n}"),
            RoleMismatch { module, expected, claimed } => write!(f, "{module}: role {claimed:?}, expected {expected:?}"),
            NotStdOnly(m) => write!(f, "{m}: not std-only"),
            WiredButAbsent(m) => write!(f, "{m}: wired but not present"),
            GateNotDenyDefault(m) => write!(f, "{m}: gate is not deny-by-default"),
            NetworkNotLoopback(m) => write!(f, "{m}: network-facing, not loopback-only"),
            AdvisoryNotLocked(m) => write!(f, "{m}: advisory module not locked advisory-only"),
            AdvisoryClaimsAuthority(m) => write!(f, "{m}: advisory module claims authority"),
            OracleClaimsHotPath(m) => write!(f, "{m}: oracle claims hot path/handle lifetime"),
            ForbiddenCap { module, cap } => write!(f, "{module}: forbidden capability {cap}"),
            ExclusiveCapClash { cap, owners } => write!(f, "exclusive capability {cap} claimed by {}", owners.join(", ")),
            ExclusiveCapNotClaimed { module, cap } => write!(f, "{module}: exclusive capability {cap} not in claimed set"),
            TooMany { module, field, count } => write!(f, "{module}: too many {field}: {count}"),
            BadText { module, field } => write!(f, "{module}: bad {field} text"),
            SelfDependency(m) => write!(f, "{m}: depends on itself"),
            DuplicateDependency { module, dep } => write!(f, "{module}: duplicate dep {dep}"),
            UnknownDependency { module, dep } => write!(f, "{module}: unknown dep {dep}"),
            DependencyAbsent { module, dep } => write!(f, "{module}: dep {dep} not present"),
            DependencyCycle(path) => write!(f, "dependency cycle: {}", path.join(" -> ")),
            SchemaMismatch { module, module_schema, system_schema } => write!(f, "{module}: schema {module_schema} != system {system_schema}"),
            EpochMismatch { module, module_epoch, system_epoch } => write!(f, "{module}: epoch {module_epoch} != system {system_epoch}"),
            PinMalformed { module } => write!(f, "{module}: base pin malformed"),
            PinMismatch { module } => write!(f, "{module}: base pin disagrees with system pin"),
        }
    }
}
/// Why a module (or the system) is not ready yet. Honest unfinished
/// work, kept separate from [`Violation`] so "invalid" and "not done"
/// are never blurred into one another.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Blocker {
    pub module: String, pub reason: String,
}
impl fmt::Display for Blocker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.module, self.reason)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckStatus { Missing, PresentUnwired, PresentUnproven, Ready, Invalid }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckItem {
    pub module: &'static str, pub present: bool,
    pub wired: bool, pub evidence: Evidence,
    pub status: CheckStatus,
}
/// Validation outcome. `ready` requires zero violations *and* zero
/// blockers; either list non-empty keeps the verdict unready, and the
/// lists themselves are the explanation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub checklist: Vec<CheckItem>, pub violations: Vec<Violation>,
    pub blockers: Vec<Blocker>,
    /// Dependency order (dependencies first); empty if a cycle or an
    /// unknown dependency makes an honest order impossible.
    pub topo_order: Vec<String>,
}
impl Report {
    pub fn is_valid(&self) -> bool { self.violations.is_empty() }
    pub fn is_ready(&self) -> bool {
        self.violations.is_empty() && self.blockers.is_empty()
    }
    pub fn ready_count(&self) -> usize {
        self.checklist.iter().filter(|c| c.status == CheckStatus::Ready).count()
    }
    /// Deterministic plain-text summary; limits always included.
    pub fn summary(&self) -> String {
        let verdict = if self.is_ready() {
            "CompositionReady (descriptor only, not live proof)"
        } else if self.is_valid() {
            "CompositionBlocked"
        } else {
            "CompositionInvalid"
        };
        let mut out = format!(
            "{verdict}: {}/{} modules ready, {} violation(s), {} blocker(s)\n",
            self.ready_count(),
            self.checklist.len(),
            self.violations.len(),
            self.blockers.len()
        );
        for c in &self.checklist {
            out.push_str(&format!(
                "  [{:?}] {} present={} wired={} evidence={:?}\n",
                c.status, c.module, c.present, c.wired, c.evidence
            ));
        }
        for v in &self.violations {
            out.push_str(&format!("  violation: {v}\n"));
        }
        for b in &self.blockers {
            out.push_str(&format!("  blocker: {b}\n"));
        }
        if !self.topo_order.is_empty() {
            out.push_str(&format!("  topo: {}\n", self.topo_order.join(" -> ")));
        }
        for limit in LIMITS {
            out.push_str(&format!("  limit: {limit}\n"));
        }
        out
    }
}
fn pin_well_formed(pin: &str) -> bool {
    (16..=64).contains(&pin.len())
        && pin.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn text_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_TEXT_LEN && !s.contains('\0')
}
/// Validate a composition descriptor. Collects *all* violations and
/// blockers (never stops at the first), in deterministic order.
pub fn validate(sys: &SystemDescriptor) -> Report {
    let mut violations: Vec<Violation> = Vec::new();
    let mut blockers: Vec<Blocker> = Vec::new();
    let mut block = |module: &str, reason: &str| {
        blockers.push(Blocker { module: module.to_string(), reason: reason.to_string() });
    };
    if sys.modules.len() > MAX_MODULES { violations.push(Violation::TooManyModules(sys.modules.len())); }
    if sys.schema == 0 { block("<system>", "schema not stated"); }
    if sys.epoch == 0 { block("<system>", "epoch not stated"); }
    match &sys.base_pin {
        None => block("<system>", "base pin not stated"),
        Some(p) if !pin_well_formed(p) => {
            violations.push(Violation::PinMalformed { module: "<system>".into() })
        }
        Some(_) => {}
    }
    // Roster bookkeeping: first card per name wins for later checks;
    // duplicates and unknowns are violations, never silently merged.
    let mut cards: BTreeMap<&str, &ModuleCard> = BTreeMap::new();
    for card in &sys.modules {
        if card.name.is_empty()
            || card.name.len() > MAX_NAME_LEN
            || !card.name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            violations.push(Violation::BadName(card.name.clone()));
            continue;
        }
        if cards.insert(card.name.as_str(), card).is_some() {
            violations.push(Violation::DuplicateModule(card.name.clone()));
        }
        if expected(&card.name).is_none() { violations.push(Violation::UnknownModule(card.name.clone())); }
    }
    // Per-module checks, in roster order then unknown-name order.
    let mut ordered: Vec<&ModuleCard> = EXPECTED_MODULES
        .iter()
        .filter_map(|e| cards.get(e.name).copied())
        .collect();
    for (name, card) in &cards {
        if expected(name).is_none() { ordered.push(card); }
    }
    let mut exclusive_owners: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for card in &ordered {
        let name = card.name.as_str();
        if let Some(exp) = expected(name) {
            if card.role != exp.role {
                violations.push(Violation::RoleMismatch {
                    module: name.into(),
                    expected: exp.role,
                    claimed: card.role,
                });
            }
            if exp.requires_deny_default && card.present && !card.deny_default {
                violations.push(Violation::GateNotDenyDefault(name.into()));
            }
            if exp.requires_loopback && card.present && !card.loopback_only {
                violations.push(Violation::NetworkNotLoopback(name.into()));
            }
            if exp.requires_advisory_only && card.present && !card.advisory_only {
                violations.push(Violation::AdvisoryNotLocked(name.into()));
            }
        }
        if !card.std_only { violations.push(Violation::NotStdOnly(name.into())); }
        if card.wired && !card.present { violations.push(Violation::WiredButAbsent(name.into())); }
        if card.role == Role::Advisory
            && card.claimed_caps.iter().any(|c| {
                matches!(c.as_str(), "authorize_execution" | "allow_deny" | "execute")
            })
        {
            violations.push(Violation::AdvisoryClaimsAuthority(name.into()));
        }
        if card.role == Role::Oracle
            && card.claimed_caps.iter().any(|c| {
                matches!(c.as_str(), "hot_path" | "handle_lifetime" | "allow_deny")
            })
        {
            violations.push(Violation::OracleClaimsHotPath(name.into()));
        }
        for cap in &card.claimed_caps {
            if FORBIDDEN_CAPS.contains(&cap.as_str()) {
                violations.push(Violation::ForbiddenCap { module: name.into(), cap: cap.clone() });
            }
            if !text_ok(cap) {
                violations.push(Violation::BadText { module: name.into(), field: "capability" });
            }
        }
        for cap in &card.exclusive_caps {
            exclusive_owners.entry(cap.as_str()).or_default().push(name.into());
            if !card.claimed_caps.contains(cap) {
                violations.push(Violation::ExclusiveCapNotClaimed {
                    module: name.into(),
                    cap: cap.clone(),
                });
            }
        }
        for (field, count, max) in [
            ("capabilities", card.claimed_caps.len(), MAX_CAPS_PER_MODULE),
            ("dependencies", card.deps.len(), MAX_DEPS_PER_MODULE),
            ("blockers", card.declared_blockers.len(), MAX_BLOCKERS_PER_MODULE),
        ] {
            if count > max {
                violations.push(Violation::TooMany { module: name.into(), field, count });
            }
        }
        // Schema / epoch / pin agreement: unstated blocks, stated-but-
        // different invalidates. The two are never conflated.
        if card.schema == 0 {
            block(name, "schema not stated");
        } else if sys.schema != 0 && card.schema != sys.schema {
            violations.push(Violation::SchemaMismatch {
                module: name.into(),
                module_schema: card.schema,
                system_schema: sys.schema,
            });
        }
        if card.epoch == 0 {
            block(name, "epoch not stated");
        } else if sys.epoch != 0 && card.epoch != sys.epoch {
            violations.push(Violation::EpochMismatch {
                module: name.into(),
                module_epoch: card.epoch,
                system_epoch: sys.epoch,
            });
        }
        match &card.base_pin {
            None => block(name, "base pin not stated"),
            Some(p) if !pin_well_formed(p) => {
                violations.push(Violation::PinMalformed { module: name.into() })
            }
            Some(p) => {
                if let Some(sys_pin) = &sys.base_pin {
                    if pin_well_formed(sys_pin) && p != sys_pin {
                        violations.push(Violation::PinMismatch { module: name.into() });
                    }
                }
            }
        }
        // Presence / wiring / evidence blockers (roster modules only;
        // unknown modules are already violations).
        if expected(name).is_some() {
            if !card.present {
                block(name, "module not present");
            } else if !card.wired {
                block(name, "present but not wired");
            }
            match card.evidence {
                Evidence::Missing => block(name, "evidence missing"),
                Evidence::Unproven => block(name, "evidence unproven"),
                Evidence::Proven => {}
            }
        }
        for text in &card.declared_blockers {
            if text_ok(text) {
                block(name, text);
            } else {
                violations.push(Violation::BadText { module: name.into(), field: "blocker" });
            }
        }
    }
    for (cap, owners) in &exclusive_owners {
        if owners.len() > 1 {
            violations.push(Violation::ExclusiveCapClash {
                cap: cap.to_string(),
                owners: owners.clone(),
            });
        }
    }
    // Roster completeness: a missing card is a blocker with the
    // module named, not a shorter checklist.
    for exp in EXPECTED_MODULES {
        if !cards.contains_key(exp.name) {
            block(exp.name, "no descriptor card (module missing from composition)");
        }
    }
    // Dependencies: existence, presence, duplicates, then cycle/order.
    let mut dep_graph: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut dep_ok = true;
    for card in &ordered {
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        let mut edges: Vec<&str> = Vec::new();
        for dep in &card.deps {
            if dep == &card.name {
                violations.push(Violation::SelfDependency(card.name.clone()));
                dep_ok = false;
            } else if !seen.insert(dep.as_str()) {
                violations.push(Violation::DuplicateDependency {
                    module: card.name.clone(),
                    dep: dep.clone(),
                });
                dep_ok = false;
            } else if let Some(dep_card) = cards.get(dep.as_str()) {
                if dep_card.present {
                    edges.push(dep.as_str());
                } else {
                    violations.push(Violation::DependencyAbsent {
                        module: card.name.clone(),
                        dep: dep.clone(),
                    });
                    dep_ok = false;
                }
            } else {
                violations.push(Violation::UnknownDependency {
                    module: card.name.clone(),
                    dep: dep.clone(),
                });
                dep_ok = false;
            }
        }
        edges.sort_unstable();
        dep_graph.insert(card.name.as_str(), edges);
    }
    let topo_order = if dep_ok {
        match topo_sort(&dep_graph) {
            Ok(order) => order,
            Err(cycle) => {
                violations.push(Violation::DependencyCycle(cycle));
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };
    violations.sort();
    violations.dedup();
    blockers.sort();
    blockers.dedup();
    let invalid: BTreeSet<&str> = violations
        .iter()
        .filter_map(|v| match v {
            Violation::RoleMismatch { module, .. }
            | Violation::NotStdOnly(module)
            | Violation::WiredButAbsent(module)
            | Violation::GateNotDenyDefault(module)
            | Violation::NetworkNotLoopback(module)
            | Violation::AdvisoryNotLocked(module)
            | Violation::AdvisoryClaimsAuthority(module)
            | Violation::OracleClaimsHotPath(module)
            | Violation::ForbiddenCap { module, .. }
            | Violation::PinMismatch { module }
            | Violation::PinMalformed { module } => Some(module.as_str()),
            _ => None,
        })
        .collect();
    let checklist = EXPECTED_MODULES
        .iter()
        .map(|exp| match cards.get(exp.name) {
            None => CheckItem {
                module: exp.name,
                present: false,
                wired: false,
                evidence: Evidence::Missing,
                status: CheckStatus::Missing,
            },
            Some(card) => {
                let status = if invalid.contains(exp.name) {
                    CheckStatus::Invalid
                } else if !card.present {
                    CheckStatus::Missing
                } else if !card.wired {
                    CheckStatus::PresentUnwired
                } else if card.evidence != Evidence::Proven {
                    CheckStatus::PresentUnproven
                } else {
                    CheckStatus::Ready
                };
                CheckItem {
                    module: exp.name,
                    present: card.present,
                    wired: card.wired,
                    evidence: card.evidence,
                    status,
                }
            }
        })
        .collect();
    Report { checklist, violations, blockers, topo_order }
}
/// Dependencies-first order via iterative DFS over sorted names, so the
/// result is deterministic. On a cycle, returns the cycle path.
fn topo_sort(graph: &BTreeMap<&str, Vec<&str>>) -> Result<Vec<String>, Vec<String>> {
    #[derive(Clone, Copy, PartialEq)]
    enum Mark { Visiting, Done }
    let mut marks: BTreeMap<&str, Mark> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();
    for &root in graph.keys() {
        if marks.contains_key(root) { continue; }
        // Stack entries: (node, next child index); path mirrors stack.
        let mut stack: Vec<(&str, usize)> = vec![(root, 0)];
        let mut path: Vec<&str> = vec![root];
        marks.insert(root, Mark::Visiting);
        while let Some(&(node, idx)) = stack.last() {
            let deps = &graph[node];
            if idx >= deps.len() {
                marks.insert(node, Mark::Done);
                order.push(node.to_string());
                stack.pop();
                path.pop();
                continue;
            }
            stack.last_mut().expect("stack non-empty").1 += 1;
            let dep = deps[idx];
            match marks.get(dep) {
                Some(Mark::Done) => {}
                Some(Mark::Visiting) => {
                    let start = path.iter().position(|n| *n == dep).unwrap_or(0);
                    let mut cycle: Vec<String> =
                        path[start..].iter().map(|s| s.to_string()).collect();
                    cycle.push(dep.to_string());
                    return Err(cycle);
                }
                None => {
                    marks.insert(dep, Mark::Visiting);
                    stack.push((dep, 0));
                    path.push(dep);
                }
            }
        }
    }
    Ok(order)
}
#[cfg(test)]
mod tests {
    use super::*;
    const PIN: &str = "0123456789abcdef0123456789abcdef";
    /// Test fixture only: template with every claim flipped to the
    /// ready state, proving the validator *can* say ready — it is not
    /// a claim about the real modules.
    fn ready_descriptor() -> SystemDescriptor {
        let mut sys = template_descriptor();
        sys.schema = 1;
        sys.epoch = 7;
        sys.base_pin = Some(PIN.into());
        for m in &mut sys.modules {
            m.wired = true;
            m.schema = 1;
            m.epoch = 7;
            m.base_pin = Some(PIN.into());
            m.evidence = Evidence::Proven;
        }
        sys
    }
    fn module_mut<'a>(sys: &'a mut SystemDescriptor, name: &str) -> &'a mut ModuleCard {
        sys.modules.iter_mut().find(|m| m.name == name).expect("roster module")
    }
    /// 5-cycle determinism: identical report and summary every cycle.
    fn assert_stable_5_cycles(sys: &SystemDescriptor) -> Report {
        let first = validate(sys);
        for cycle in 0..5 {
            let again = validate(sys);
            assert_eq!(again, first, "cycle {cycle} diverged");
            assert_eq!(again.summary(), first.summary(), "cycle {cycle} summary diverged");
        }
        first
    }
    #[test]
    fn template_is_valid_but_honestly_blocked() {
        let report = assert_stable_5_cycles(&template_descriptor());
        assert!(report.is_valid(), "{}", report.summary());
        assert!(!report.is_ready());
        assert_eq!(report.checklist.len(), EXPECTED_MODULES.len());
        assert_eq!(report.ready_count(), 0);
        // Every module named as unwired + unproven; system unstated.
        for exp in EXPECTED_MODULES {
            assert!(report.blockers.iter().any(|b| b.module == exp.name
                && b.reason == "present but not wired"), "{}", exp.name);
            assert!(report.blockers.iter().any(|b| b.module == exp.name
                && b.reason == "evidence unproven"), "{}", exp.name);
        }
        assert!(report.summary().contains("CompositionBlocked"));
        for limit in LIMITS {
            assert!(report.summary().contains(limit));
        }
    }
    #[test]
    fn fully_claimed_descriptor_is_ready() {
        let report = assert_stable_5_cycles(&ready_descriptor());
        assert!(report.is_ready(), "{}", report.summary());
        assert_eq!(report.ready_count(), EXPECTED_MODULES.len());
        assert_eq!(report.topo_order.len(), EXPECTED_MODULES.len());
        assert!(report.summary().contains("not live proof"));
    }
    #[test]
    fn missing_duplicate_and_unknown_modules() {
        let mut sys = ready_descriptor();
        sys.modules.retain(|m| m.name != "donor_ivy");
        let dup = sys.modules[0].clone();
        sys.modules.push(dup);
        sys.modules.push(ModuleCard::new("donor_nope", Role::Gate));
        let report = assert_stable_5_cycles(&sys);
        assert!(!report.is_valid() && !report.is_ready());
        assert!(report.violations.contains(&Violation::DuplicateModule("donor_bottle".into())));
        assert!(report.violations.contains(&Violation::UnknownModule("donor_nope".into())));
        assert!(report.blockers.iter().any(|b| b.module == "donor_ivy"));
        let ivy = report.checklist.iter().find(|c| c.module == "donor_ivy").unwrap();
        assert_eq!(ivy.status, CheckStatus::Missing);
    }
    #[test]
    fn role_and_flag_invariants() {
        let mut sys = ready_descriptor();
        module_mut(&mut sys, "donor_brain").role = Role::Gate;
        module_mut(&mut sys, "donor_kernel").deny_default = false;
        module_mut(&mut sys, "donor_shell").loopback_only = false;
        module_mut(&mut sys, "donor_brain").advisory_only = false;
        let report = assert_stable_5_cycles(&sys);
        assert!(report.violations.iter().any(|v| matches!(v, Violation::RoleMismatch { .. })));
        assert!(report.violations.contains(&Violation::GateNotDenyDefault("donor_kernel".into())));
        assert!(report.violations.contains(&Violation::NetworkNotLoopback("donor_shell".into())));
        assert!(report.violations.contains(&Violation::AdvisoryNotLocked("donor_brain".into())));
        let kernel = report.checklist.iter().find(|c| c.module == "donor_kernel").unwrap();
        assert_eq!(kernel.status, CheckStatus::Invalid);
    }
    #[test]
    fn authority_and_forbidden_capability_claims() {
        let mut sys = ready_descriptor();
        module_mut(&mut sys, "donor_brain").claimed_caps.insert("authorize_execution".into());
        module_mut(&mut sys, "donor_oracle").claimed_caps.insert("hot_path".into());
        module_mut(&mut sys, "donor_compat").claimed_caps.insert("lan_bind".into());
        let report = assert_stable_5_cycles(&sys);
        assert!(report.violations.contains(&Violation::AdvisoryClaimsAuthority("donor_brain".into())));
        assert!(report.violations.contains(&Violation::OracleClaimsHotPath("donor_oracle".into())));
        assert!(report.violations.contains(&Violation::ForbiddenCap {
            module: "donor_compat".into(),
            cap: "lan_bind".into(),
        }));
    }
    #[test]
    fn exclusive_capability_single_owner() {
        let mut sys = ready_descriptor();
        for name in ["donor_hub", "donor_topo"] {
            let m = module_mut(&mut sys, name);
            m.claimed_caps.insert("conformance_verdict".into());
            m.exclusive_caps.insert("conformance_verdict".into());
        }
        let report = assert_stable_5_cycles(&sys);
        assert!(report.violations.iter().any(|v| matches!(
            v, Violation::ExclusiveCapClash { cap, owners }
            if cap == "conformance_verdict" && owners.len() == 2)));
        // Single owner is fine.
        let mut sys = ready_descriptor();
        let m = module_mut(&mut sys, "donor_hub");
        m.claimed_caps.insert("conformance_verdict".into());
        m.exclusive_caps.insert("conformance_verdict".into());
        assert!(assert_stable_5_cycles(&sys).is_ready());
    }
    #[test]
    fn dependency_order_cycle_and_unknown() {
        let mut sys = ready_descriptor();
        module_mut(&mut sys, "donor_topo").deps.push("donor_hub".into());
        module_mut(&mut sys, "donor_shell").deps.push("donor_topo".into());
        let report = assert_stable_5_cycles(&sys);
        assert!(report.is_ready(), "{}", report.summary());
        let pos = |n: &str| report.topo_order.iter().position(|x| x == n).unwrap();
        assert!(pos("donor_hub") < pos("donor_topo"));
        assert!(pos("donor_topo") < pos("donor_shell"));
        module_mut(&mut sys, "donor_hub").deps.push("donor_shell".into());
        let report = assert_stable_5_cycles(&sys);
        assert!(report.violations.iter().any(|v| matches!(v, Violation::DependencyCycle(_))));
        assert!(report.topo_order.is_empty());
        let mut sys = ready_descriptor();
        module_mut(&mut sys, "donor_hub").deps.push("donor_ghost".into());
        module_mut(&mut sys, "donor_hub").deps.push("donor_hub".into());
        let report = assert_stable_5_cycles(&sys);
        assert!(report.violations.iter().any(|v| matches!(v, Violation::UnknownDependency { .. })));
        assert!(report.violations.contains(&Violation::SelfDependency("donor_hub".into())));
    }
    #[test]
    fn schema_epoch_pin_agreement() {
        let mut sys = ready_descriptor();
        module_mut(&mut sys, "donor_ivy").epoch = 8;
        module_mut(&mut sys, "donor_ivy").schema = 2;
        module_mut(&mut sys, "donor_compat").base_pin =
            Some("fedcba9876543210fedcba9876543210".into());
        module_mut(&mut sys, "donor_kernel").base_pin = Some("NOT-HEX".into());
        let report = assert_stable_5_cycles(&sys);
        assert!(report.violations.iter().any(|v| matches!(v, Violation::EpochMismatch { .. })));
        assert!(report.violations.iter().any(|v| matches!(v, Violation::SchemaMismatch { .. })));
        assert!(report.violations.contains(&Violation::PinMismatch { module: "donor_compat".into() }));
        assert!(report.violations.contains(&Violation::PinMalformed { module: "donor_kernel".into() }));
        // Unstated is a blocker, not a mismatch violation.
        let mut sys = ready_descriptor();
        module_mut(&mut sys, "donor_ivy").epoch = 0;
        module_mut(&mut sys, "donor_ivy").base_pin = None;
        let report = assert_stable_5_cycles(&sys);
        assert!(report.is_valid() && !report.is_ready());
        assert!(report.blockers.iter().any(|b| b.module == "donor_ivy" && b.reason.contains("epoch")));
    }
    #[test]
    fn declared_blockers_and_incoherence_preserved() {
        let mut sys = ready_descriptor();
        module_mut(&mut sys, "donor_oracle")
            .declared_blockers
            .push("guest boot not proven on this host".into());
        let absent = module_mut(&mut sys, "donor_bottle");
        absent.present = false; // still wired=true: incoherent
        let report = assert_stable_5_cycles(&sys);
        assert!(report.blockers.iter().any(|b| b.module == "donor_oracle"
            && b.reason == "guest boot not proven on this host"));
        assert!(report.violations.contains(&Violation::WiredButAbsent("donor_bottle".into())));
        assert!(report.blockers.iter().any(|b| b.module == "donor_bottle"
            && b.reason == "module not present"));
    }
    #[test]
    fn card_order_does_not_change_report() {
        let mut sys = ready_descriptor();
        module_mut(&mut sys, "donor_topo").deps.push("donor_hub".into());
        let forward = assert_stable_5_cycles(&sys);
        sys.modules.reverse();
        let reversed = assert_stable_5_cycles(&sys);
        assert_eq!(forward, reversed);
    }
    #[test]
    fn bounds_and_bad_text() {
        let mut sys = ready_descriptor();
        let m = module_mut(&mut sys, "donor_hub");
        m.declared_blockers = vec!["x".to_string(); MAX_BLOCKERS_PER_MODULE + 1];
        m.claimed_caps.insert(String::new());
        let report = assert_stable_5_cycles(&sys);
        assert!(report.violations.iter().any(|v| matches!(
            v, Violation::TooMany { field: "blockers", .. })));
        assert!(report.violations.iter().any(|v| matches!(
            v, Violation::BadText { field: "capability", .. })));
    }
    #[test]
    fn roster_and_invariants_are_complete() {
        assert_eq!(EXPECTED_MODULES.len(), 11);
        let names: BTreeSet<&str> = EXPECTED_MODULES.iter().map(|e| e.name).collect();
        assert_eq!(names.len(), 11, "roster names unique");
        assert!(names.iter().all(|n| n.starts_with("donor_")));
        assert!(!INVARIANTS.is_empty() && !LIMITS.is_empty());
        assert!(FORBIDDEN_CAPS.contains(&"anti_cheat_bypass"));
    }
}
