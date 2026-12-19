//! Creatures-1996-derived cold-path oracle brain contract.
//! NT here = neurotransmitter, not Windows NT.
//! Advisory only: never NT authority, never hot path, never allow/deny.
//! Deterministic-seeded; invariants and gate always win.

use crate::bottle::{AuthorityOwner, BlockedReason};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrainError {
    EmptyBrainId,
    AuthorityInvalid,
    DeterminismInvalid,
    LimitsInvalid,
    LobesInvalid,
    NeuronInvalid,
    ChemicalInvalid,
    DriveInvalid,
    RuleInvalid,
    SignalInvalid,
    OutputInvalid,
    GateInvalid,
}

fn unit(v: f32) -> bool { v.is_finite() && (0.0..=1.0).contains(&v) }

#[derive(Debug, Clone, PartialEq)]
pub struct CreaturesOracleBrain {
    pub brain_id: String,
    pub lobes: Vec<Lobe>,
    pub chemicals: ChemicalSystem,
    pub drives: DriveSystem,
    pub sv_rules: Vec<SVRule>,
    pub inputs: BrainInputSchema,
    pub authority: BrainAuthority,
    pub determinism: BrainDeterminism,
    pub limits: BrainLimits,
    pub gate: BrainDecisionGate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrainAuthority {
    pub owner: AuthorityOwner,
    pub cold_path_only: bool,
    pub can_emit_allow_deny: bool,
    pub can_override_invariants: bool,
    pub advisory_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrainDeterminism {
    pub seed: u64,
    pub tick_rate_hz: u32,
    pub snapshot_epoch: Option<u64>,
    pub reproducible: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrainLimits {
    pub max_ticks_per_decision: u32,
    pub max_suggestion_rate: u32,
    pub fail_closed_on_uncertain: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Lobe {
    pub id: String,
    pub kind: LobeKind,
    pub neurons: Vec<Neuron>,
    pub update_rule: LobeUpdateRule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LobeKind { Perception, Attention, Concept, Decision, Drive, Custom }

#[derive(Debug, Clone, PartialEq)]
pub struct Neuron {
    pub id: u32,
    pub state: f32,
    pub threshold: f32,
    pub decay: f32,
    pub dendrites: Vec<Dendrite>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dendrite {
    pub from_neuron: u32,
    pub weight: f32,
    pub neurotransmitter: NeurotransmitterId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LobeUpdateRule { SumThenSigmoid, LeakyIntegrate, ThresholdFire }

#[derive(Debug, Clone, PartialEq)]
pub struct ChemicalSystem {
    pub neurotransmitters: Vec<Neurotransmitter>,
    pub emitters: Vec<Emitter>,
    pub receptors: Vec<Receptor>,
    pub global_decay_per_tick: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Neurotransmitter {
    pub id: NeurotransmitterId,
    pub name: String,
    pub concentration: f32,
    pub min: f32,
    pub max: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NeurotransmitterId(pub u16);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Emitter {
    pub neuron_id: u32,
    pub neurotransmitter: NeurotransmitterId,
    pub amount_per_fire: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Receptor {
    pub neuron_id: u32,
    pub neurotransmitter: NeurotransmitterId,
    pub sensitivity: f32,
    pub threshold: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DriveSystem {
    pub drives: Vec<Drive>,
    pub reward_signal: NeurotransmitterId,
    pub punishment_signal: NeurotransmitterId,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drive {
    pub kind: DriveKind,
    pub level: f32,
    pub target: f32,
    pub urgency: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveKind {
    ProbeProgress, Stability, CacheFreshness, ResourcePressure,
    SnapshotAge, DivergenceAttention, Custom,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SVRule {
    pub id: String,
    pub condition: SVCondition,
    pub action: BrainSuggestion,
    pub priority: u16,
    pub cooldown: Duration,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SVCondition {
    DriveAbove { drive: DriveKind, threshold: f32 },
    ChemicalAbove { nt: NeurotransmitterId, threshold: f32 },
    NeuronAbove { lobe: String, neuron: u32, threshold: f32 },
    And(Vec<SVCondition>),
    Or(Vec<SVCondition>),
    Not(Box<SVCondition>),
}

impl SVCondition {
    fn validate(&self) -> Result<(), BrainError> {
        match self {
            Self::DriveAbove { threshold, .. }
            | Self::ChemicalAbove { threshold, .. } => {
                if unit(*threshold) { Ok(()) } else { Err(BrainError::RuleInvalid) }
            }
            Self::NeuronAbove { lobe, threshold, .. } => {
                if !lobe.trim().is_empty() && unit(*threshold) { Ok(()) } else { Err(BrainError::RuleInvalid) }
            }
            Self::And(v) | Self::Or(v) => {
                if v.is_empty() { return Err(BrainError::RuleInvalid); }
                v.iter().try_for_each(|c| c.validate())
            }
            Self::Not(c) => c.validate(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeLegKind { Ntfs, NtSync, Combined, IscsiA, SmbB, HardKillC, Conformance }

/// What the brain may suggest. No allow/deny/status variant exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrainSuggestion {
    RunProbeLeg { leg: ProbeLegKind },
    RetryProbeLeg { leg: ProbeLegKind, backoff: Duration },
    DelayProbe { duration: Duration },
    TakeSnapshot,
    RequestLookin,
    RebootGuest,
    DiscardFork { tenant_id: String },
    BlockBottle { reason: BlockedReason },
    DoNothing,
}

impl BrainSuggestion {
    pub fn is_nt_authority(&self) -> bool { false }
    fn validate(&self) -> Result<(), BrainError> {
        match self {
            Self::DiscardFork { tenant_id } if tenant_id.trim().is_empty() => Err(BrainError::RuleInvalid),
            Self::RetryProbeLeg { backoff, .. } if backoff.is_zero() => Err(BrainError::RuleInvalid),
            Self::DelayProbe { duration } if duration.is_zero() => Err(BrainError::RuleInvalid),
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BrainInputSchema { pub signals: Vec<BrainSignal> }

#[derive(Debug, Clone, PartialEq)]
pub struct BrainSignal {
    pub name: String,
    pub value: f32,
    pub source: BrainSignalSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrainSignalSource {
    OracleLifecycle, ProbeSuite, HealthMarker, DirtyGuard, ConformanceLoop, BottleMetric,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BrainOutputSchema {
    pub suggestion: BrainSuggestion,
    pub confidence: f32,
    pub ticks_used: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BrainDecisionGate {
    pub require_confidence: f32,
    pub default_on_low_confidence: BrainSuggestion,
    pub invariant_override_forbidden: bool,
    pub max_actions_per_epoch: u32,
}

impl BrainDecisionGate {
    pub fn validate(&self) -> Result<(), BrainError> {
        if !unit(self.require_confidence)
            || !self.invariant_override_forbidden
            || self.max_actions_per_epoch == 0
        {
            return Err(BrainError::GateInvalid);
        }
        self.default_on_low_confidence.validate().map_err(|_| BrainError::GateInvalid)
    }

    pub fn apply(&self, output: BrainOutputSchema, invariants_ok: bool) -> BrainSuggestion {
        if !invariants_ok || !unit(output.confidence) {
            return BrainSuggestion::DoNothing;
        }
        if output.confidence < self.require_confidence {
            return self.default_on_low_confidence.clone();
        }
        output.suggestion
    }
}

impl CreaturesOracleBrain {
    pub fn validate(&self) -> Result<(), BrainError> {
        if self.brain_id.trim().is_empty() { return Err(BrainError::EmptyBrainId); }
        let a = &self.authority;
        if a.owner != AuthorityOwner::Oracle
            || !a.cold_path_only
            || a.can_emit_allow_deny
            || a.can_override_invariants
            || !a.advisory_only
        {
            return Err(BrainError::AuthorityInvalid);
        }
        if !self.determinism.reproducible
            || self.determinism.tick_rate_hz == 0
            || self.determinism.tick_rate_hz > 10
            || self.determinism.snapshot_epoch == Some(0)
        {
            return Err(BrainError::DeterminismInvalid);
        }
        if self.limits.max_ticks_per_decision == 0
            || self.limits.max_suggestion_rate == 0
            || !self.limits.fail_closed_on_uncertain
        {
            return Err(BrainError::LimitsInvalid);
        }
        if self.lobes.is_empty() { return Err(BrainError::LobesInvalid); }
        let mut lobe_ids = Vec::new();
        let mut neuron_ids = Vec::new();
        for lobe in &self.lobes {
            if lobe.id.trim().is_empty() || lobe_ids.contains(&lobe.id) || lobe.neurons.is_empty() {
                return Err(BrainError::LobesInvalid);
            }
            lobe_ids.push(lobe.id.clone());
            for n in &lobe.neurons {
                if neuron_ids.contains(&n.id)
                    || !unit(n.state) || !unit(n.threshold) || !unit(n.decay)
                    || n.dendrites.iter().any(|d| !d.weight.is_finite() || d.weight.abs() > 1.0)
                {
                    return Err(BrainError::NeuronInvalid);
                }
                neuron_ids.push(n.id);
            }
        }
        let c = &self.chemicals;
        if c.neurotransmitters.is_empty() || !unit(c.global_decay_per_tick) {
            return Err(BrainError::ChemicalInvalid);
        }
        let mut nt_ids = Vec::new();
        for nt in &c.neurotransmitters {
            if nt_ids.contains(&nt.id)
                || nt.name.trim().is_empty()
                || !nt.min.is_finite() || !nt.max.is_finite() || !nt.concentration.is_finite()
                || nt.min > nt.concentration || nt.concentration > nt.max || nt.min >= nt.max
            {
                return Err(BrainError::ChemicalInvalid);
            }
            nt_ids.push(nt.id);
        }
        for e in &c.emitters {
            if !neuron_ids.contains(&e.neuron_id)
                || !nt_ids.contains(&e.neurotransmitter)
                || !e.amount_per_fire.is_finite() || e.amount_per_fire < 0.0
            {
                return Err(BrainError::ChemicalInvalid);
            }
        }
        for r in &c.receptors {
            if !neuron_ids.contains(&r.neuron_id)
                || !nt_ids.contains(&r.neurotransmitter)
                || !r.sensitivity.is_finite() || !unit(r.threshold)
            {
                return Err(BrainError::ChemicalInvalid);
            }
        }
        let d = &self.drives;
        if d.drives.is_empty()
            || d.reward_signal == d.punishment_signal
            || !nt_ids.contains(&d.reward_signal)
            || !nt_ids.contains(&d.punishment_signal)
            || d.drives.iter().any(|x| !unit(x.level) || !unit(x.target) || !unit(x.urgency))
        {
            return Err(BrainError::DriveInvalid);
        }
        let mut rule_ids = Vec::new();
        for r in &self.sv_rules {
            if r.id.trim().is_empty() || rule_ids.contains(&r.id) || r.cooldown.is_zero() {
                return Err(BrainError::RuleInvalid);
            }
            rule_ids.push(r.id.clone());
            r.condition.validate()?;
            r.action.validate()?;
        }
        for s in &self.inputs.signals {
            if s.name.trim().is_empty() || !s.value.is_finite() {
                return Err(BrainError::SignalInvalid);
            }
        }
        self.gate.validate()?;
        Ok(())
    }

    pub fn decide(&self, output: BrainOutputSchema, invariants_ok: bool) -> Result<BrainSuggestion, BrainError> {
        self.validate()?;
        if !unit(output.confidence) || output.ticks_used > self.limits.max_ticks_per_decision {
            return Ok(BrainSuggestion::DoNothing);
        }
        Ok(self.gate.apply(output, invariants_ok))
    }

    pub fn locked_current() -> Self {
        let reward = NeurotransmitterId(1);
        let pain = NeurotransmitterId(2);
        let attention = NeurotransmitterId(3);
        let neuron = |id, state| Neuron {
            id, state, threshold: 0.5, decay: 0.1,
            dendrites: vec![Dendrite { from_neuron: 1, weight: 0.5, neurotransmitter: attention }],
        };
        Self {
            brain_id: "creatures-oracle-locked".into(),
            lobes: vec![
                Lobe { id: "perception".into(), kind: LobeKind::Perception, neurons: vec![neuron(1, 0.2)], update_rule: LobeUpdateRule::LeakyIntegrate },
                Lobe { id: "attention".into(), kind: LobeKind::Attention, neurons: vec![neuron(2, 0.3)], update_rule: LobeUpdateRule::SumThenSigmoid },
                Lobe { id: "decision".into(), kind: LobeKind::Decision, neurons: vec![neuron(3, 0.1)], update_rule: LobeUpdateRule::ThresholdFire },
                Lobe { id: "drive".into(), kind: LobeKind::Drive, neurons: vec![neuron(4, 0.4)], update_rule: LobeUpdateRule::LeakyIntegrate },
            ],
            chemicals: ChemicalSystem {
                neurotransmitters: vec![
                    Neurotransmitter { id: reward, name: "reward".into(), concentration: 0.2, min: 0.0, max: 1.0 },
                    Neurotransmitter { id: pain, name: "pain".into(), concentration: 0.1, min: 0.0, max: 1.0 },
                    Neurotransmitter { id: attention, name: "attention".into(), concentration: 0.3, min: 0.0, max: 1.0 },
                ],
                emitters: vec![Emitter { neuron_id: 2, neurotransmitter: attention, amount_per_fire: 0.1 }],
                receptors: vec![Receptor { neuron_id: 3, neurotransmitter: attention, sensitivity: 1.0, threshold: 0.5 }],
                global_decay_per_tick: 0.05,
            },
            drives: DriveSystem {
                drives: vec![
                    Drive { kind: DriveKind::ProbeProgress, level: 0.4, target: 0.8, urgency: 0.5 },
                    Drive { kind: DriveKind::Stability, level: 0.7, target: 0.9, urgency: 0.6 },
                    Drive { kind: DriveKind::DivergenceAttention, level: 0.2, target: 0.0, urgency: 0.8 },
                ],
                reward_signal: reward,
                punishment_signal: pain,
            },
            sv_rules: vec![SVRule {
                id: "divergence-probe".into(),
                condition: SVCondition::DriveAbove { drive: DriveKind::DivergenceAttention, threshold: 0.5 },
                action: BrainSuggestion::RunProbeLeg { leg: ProbeLegKind::Conformance },
                priority: 10,
                cooldown: Duration::from_secs(60),
            }],
            inputs: BrainInputSchema { signals: vec![
                BrainSignal { name: "divergence_count".into(), value: 0.0, source: BrainSignalSource::ConformanceLoop },
                BrainSignal { name: "guest_liveness".into(), value: 0.0, source: BrainSignalSource::HealthMarker },
            ]},
            authority: BrainAuthority {
                owner: AuthorityOwner::Oracle,
                cold_path_only: true,
                can_emit_allow_deny: false,
                can_override_invariants: false,
                advisory_only: true,
            },
            determinism: BrainDeterminism {
                seed: 0x5255_5354_5954_5245,
                tick_rate_hz: 1,
                snapshot_epoch: None,
                reproducible: true,
            },
            limits: BrainLimits {
                max_ticks_per_decision: 10,
                max_suggestion_rate: 1,
                fail_closed_on_uncertain: true,
            },
            gate: BrainDecisionGate {
                require_confidence: 0.8,
                default_on_low_confidence: BrainSuggestion::DoNothing,
                invariant_override_forbidden: true,
                max_actions_per_epoch: 4,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locked() -> CreaturesOracleBrain { CreaturesOracleBrain::locked_current() }
    fn out(confidence: f32) -> BrainOutputSchema {
        BrainOutputSchema {
            suggestion: BrainSuggestion::RunProbeLeg { leg: ProbeLegKind::Combined },
            confidence, ticks_used: 1,
        }
    }

    #[test] fn locked_validates() { assert_eq!(locked().validate(), Ok(())); }
    #[test] fn gate_low_confidence_default() {
        assert_eq!(locked().gate.apply(out(0.5), true), BrainSuggestion::DoNothing);
    }
    #[test] fn gate_invariants_not_ok_do_nothing() {
        assert_eq!(locked().gate.apply(out(1.0), false), BrainSuggestion::DoNothing);
    }
    #[test] fn gate_high_confidence_passes() {
        assert_eq!(locked().decide(out(0.9), true).unwrap(),
            BrainSuggestion::RunProbeLeg { leg: ProbeLegKind::Combined });
    }
    #[test] fn allow_deny_authority_rejected() {
        let mut b = locked(); b.authority.can_emit_allow_deny = true;
        assert_eq!(b.validate(), Err(BrainError::AuthorityInvalid));
        let mut b = locked(); b.authority.can_override_invariants = true;
        assert_eq!(b.validate(), Err(BrainError::AuthorityInvalid));
        assert!(!BrainSuggestion::DoNothing.is_nt_authority());
    }
    #[test] fn hot_path_owner_rejected() {
        let mut b = locked(); b.authority.cold_path_only = false;
        assert_eq!(b.validate(), Err(BrainError::AuthorityInvalid));
        let mut b = locked(); b.authority.owner = AuthorityOwner::Wineserver;
        assert_eq!(b.validate(), Err(BrainError::AuthorityInvalid));
    }
    #[test] fn nondeterministic_rejected() {
        let mut b = locked(); b.determinism.reproducible = false;
        assert_eq!(b.validate(), Err(BrainError::DeterminismInvalid));
    }
    #[test] fn neuron_out_of_range_rejected() {
        let mut b = locked(); b.lobes[0].neurons[0].state = 1.5;
        assert_eq!(b.validate(), Err(BrainError::NeuronInvalid));
        let mut b = locked(); b.lobes[0].neurons[0].state = f32::NAN;
        assert_eq!(b.validate(), Err(BrainError::NeuronInvalid));
    }
    #[test] fn duplicate_lobe_rejected() {
        let mut b = locked(); b.lobes[1].id = "perception".into();
        assert_eq!(b.validate(), Err(BrainError::LobesInvalid));
    }
    #[test] fn chemical_bounds_rejected() {
        let mut b = locked(); b.chemicals.neurotransmitters[0].concentration = 2.0;
        assert_eq!(b.validate(), Err(BrainError::ChemicalInvalid));
    }
    #[test] fn reward_equals_punishment_rejected() {
        let mut b = locked(); b.drives.punishment_signal = b.drives.reward_signal;
        assert_eq!(b.validate(), Err(BrainError::DriveInvalid));
    }
    #[test] fn drive_out_of_range_rejected() {
        let mut b = locked(); b.drives.drives[0].urgency = -0.1;
        assert_eq!(b.validate(), Err(BrainError::DriveInvalid));
    }
    #[test] fn rule_zero_cooldown_rejected() {
        let mut b = locked(); b.sv_rules[0].cooldown = Duration::ZERO;
        assert_eq!(b.validate(), Err(BrainError::RuleInvalid));
    }
    #[test] fn gate_override_allowed_rejected() {
        let mut b = locked(); b.gate.invariant_override_forbidden = false;
        assert_eq!(b.validate(), Err(BrainError::GateInvalid));
    }
    #[test] fn ticks_over_limit_do_nothing() {
        let mut o = out(1.0); o.ticks_used = 999;
        assert_eq!(locked().decide(o, true).unwrap(), BrainSuggestion::DoNothing);
    }
}
