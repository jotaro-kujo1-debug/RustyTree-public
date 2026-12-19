//! The Verifier — the safety net between a Norn's proposal and the runtime.
//!
//! A Norn proposes a decision; the Verifier approves or rejects it against
//! invariants before it takes effect. Invariants are plain predicates over
//! (event, decision) — they must be checkable from the event and the
//! proposed decision alone, with no hidden state. Anything that needs the
//! Norn's learned memory (e.g. "only synthesize a pattern this Norn has
//! seen succeed") is enforced by the Norn itself in `pre_dispatch`; the
//! Verifier enforces the structural rules that are true for every Norn.

use crate::{ApiEvent, NornDecision};

/// One invariant: a name (for diagnostics) and a predicate.
pub struct Invariant {
    pub name: String,
    pub check: Box<dyn Fn(&ApiEvent, &NornDecision) -> bool + Send + Sync>,
}

impl Invariant {
    pub fn new(
        name: &str,
        check: impl Fn(&ApiEvent, &NornDecision) -> bool + Send + Sync + 'static,
    ) -> Self {
        Invariant {
            name: name.to_string(),
            check: Box::new(check),
        }
    }
}

/// A set of invariants. `check` returns true only if every invariant holds.
#[derive(Default)]
pub struct Verifier {
    pub invariants: Vec<Invariant>,
}

impl Verifier {
    pub fn new() -> Self {
        Verifier {
            invariants: Vec::new(),
        }
    }

    pub fn add(&mut self, inv: Invariant) {
        self.invariants.push(inv);
    }

    /// True if every invariant holds for this (event, decision).
    pub fn check(&self, event: &ApiEvent, decision: &NornDecision) -> bool {
        self.invariants.iter().all(|i| (i.check)(event, decision))
    }

    /// The names of the invariants that FAILED (empty = approved).
    pub fn failed(&self, event: &ApiEvent, decision: &NornDecision) -> Vec<String> {
        self.invariants
            .iter()
            .filter(|i| !(i.check)(event, decision))
            .map(|i| i.name.clone())
            .collect()
    }

    /// Reject a synthesized zero handle: a handle of 0 is never a valid
    /// Windows object handle.
    pub fn no_zero_handle() -> Invariant {
        Invariant::new("no-zero-handle", |_, decision| {
            !matches!(decision, NornDecision::Synthesize(0))
        })
    }

    /// Reject any decision that would reroute to a different subsystem
    /// than `subsystem_id`. Norns stay in their own territory.
    pub fn no_cross_subsystem_reroute(subsystem_id: &'static str) -> Invariant {
        Invariant::new("no-cross-subsystem-reroute", move |_, decision| {
            !matches!(decision, NornDecision::Reroute(t) if *t != subsystem_id)
        })
    }
}
