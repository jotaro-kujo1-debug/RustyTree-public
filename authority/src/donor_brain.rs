//! Advisory drive/chemical scheduler, abstracted from the Creatures /
//! openc2e brain pattern. Original, std-only; no donor code.
//!
//! Model: chemicals decay exponentially by half-life
//! (`c = c0 * 0.5^(t/half_life)`, concentration `0.0..=1.0`); drives
//! rise while unmet and fall when satisfied, with quadratic urgency;
//! an SV rule of exactly 16 entries watches chemicals/drives against
//! thresholds and contributes graded, weighted boosts to target
//! drives; candidates serving a drive score
//! `benefit * max(urgency + clamped_boost, 0) - 0.25*cost`, ties
//! breaking to the lowest id, so advice is deterministic.
//!
//! Safety shape: **advisory only**. The flag is locked true,
//! `authorize_execution` always fails, and acting on advice needs a
//! separate authorization path. Instinct refusal classes (anti-cheat
//! bypass, activation tampering, destructive host action, credential
//! disclosure, unapproved kernel install, data exfiltration) veto a
//! candidate no matter the urgency or SV strength, and
//! `try_override_refusal` never succeeds for a refused class.

use std::error::Error;
use std::fmt;

/// Number of entries in an SV rule table. Fixed by the pattern.
pub const SV_RULE_ENTRIES: usize = 16;

/// Fraction of a candidate's cost subtracted from its score.
const COST_WEIGHT: f64 = 0.25;

/// Errors returned by construction and scheduler operations.
#[derive(Debug, Clone, PartialEq)]
pub enum BrainError {
    InvalidNumber { field: &'static str, value: f64 },
    InvalidHalfLife { chemical: String, value: f64 },
    IndexOutOfRange { kind: &'static str, index: usize, len: usize },
    DuplicateCandidateId(u32),
    InvalidTimeStep(f64),
    AdvisoryOnlyLocked,
    AdvisoryCannotAuthorize,
    RefusalNeverOverridden(RefusalClass),
}

impl fmt::Display for BrainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BrainError::InvalidNumber { field, value } => {
                write!(f, "invalid number for {field}: {value}")
            }
            BrainError::InvalidHalfLife { chemical, value } => {
                write!(f, "chemical {chemical:?} has invalid half-life {value}")
            }
            BrainError::IndexOutOfRange { kind, index, len } => {
                write!(f, "{kind} index {index} out of range (len {len})")
            }
            BrainError::DuplicateCandidateId(id) => {
                write!(f, "duplicate candidate id {id}")
            }
            BrainError::InvalidTimeStep(dt) => write!(f, "invalid time step {dt}"),
            BrainError::AdvisoryOnlyLocked => {
                write!(f, "advisory-only flag cannot be cleared")
            }
            BrainError::AdvisoryCannotAuthorize => {
                write!(f, "advisory output cannot authorize execution")
            }
            BrainError::RefusalNeverOverridden(class) => {
                write!(f, "instinct refusal {class:?} can never be overridden")
            }
        }
    }
}

impl Error for BrainError {}

fn check_unit(field: &'static str, value: f64) -> Result<(), BrainError> {
    if value.is_finite() && (0.0..=1.0).contains(&value) {
        Ok(())
    } else {
        Err(BrainError::InvalidNumber { field, value })
    }
}

fn check_non_negative(field: &'static str, value: f64) -> Result<(), BrainError> {
    if value.is_finite() && value >= 0.0 {
        Ok(())
    } else {
        Err(BrainError::InvalidNumber { field, value })
    }
}

fn check_dt(dt_secs: f64) -> Result<(), BrainError> {
    if dt_secs.is_finite() && dt_secs >= 0.0 {
        Ok(())
    } else {
        Err(BrainError::InvalidTimeStep(dt_secs))
    }
}

/// A decaying chemical signal with a half-life, in seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Chemical {
    pub name: String,
    pub concentration: f64,
    pub half_life_secs: f64,
}

impl Chemical {
    pub fn new(
        name: impl Into<String>,
        concentration: f64,
        half_life_secs: f64,
    ) -> Result<Self, BrainError> {
        let name = name.into();
        check_unit("concentration", concentration)?;
        if !(half_life_secs.is_finite() && half_life_secs > 0.0) {
            return Err(BrainError::InvalidHalfLife {
                chemical: name,
                value: half_life_secs,
            });
        }
        Ok(Self { name, concentration, half_life_secs })
    }

    pub fn decay(&mut self, dt_secs: f64) -> Result<(), BrainError> {
        check_dt(dt_secs)?;
        let factor = 0.5_f64.powf(dt_secs / self.half_life_secs);
        self.concentration = (self.concentration * factor).clamp(0.0, 1.0);
        Ok(())
    }

    pub fn inject(&mut self, amount: f64) -> Result<(), BrainError> {
        check_non_negative("inject amount", amount)?;
        self.concentration = (self.concentration + amount).clamp(0.0, 1.0);
        Ok(())
    }
}

/// A need whose level rises until satisfied.
#[derive(Debug, Clone, PartialEq)]
pub struct Drive {
    pub name: String,
    pub level: f64,
    pub rise_per_sec: f64,
    pub weight: f64,
}

impl Drive {
    pub fn new(
        name: impl Into<String>,
        level: f64,
        rise_per_sec: f64,
        weight: f64,
    ) -> Result<Self, BrainError> {
        check_unit("drive level", level)?;
        check_non_negative("rise_per_sec", rise_per_sec)?;
        check_non_negative("drive weight", weight)?;
        Ok(Self { name: name.into(), level, rise_per_sec, weight })
    }

    pub fn tick(&mut self, dt_secs: f64) -> Result<(), BrainError> {
        check_dt(dt_secs)?;
        self.level = (self.level + self.rise_per_sec * dt_secs).clamp(0.0, 1.0);
        Ok(())
    }

    pub fn satisfy(&mut self, amount: f64) -> Result<(), BrainError> {
        check_non_negative("satisfy amount", amount)?;
        self.level = (self.level - amount).clamp(0.0, 1.0);
        Ok(())
    }

    pub fn urgency(&self) -> f64 {
        self.level * self.level * self.weight
    }
}

/// Where an SV rule entry reads its input value from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SvSource {
    Chemical(usize),
    Drive(usize),
}

/// Comparison an SV rule entry applies to its input value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SvOp {
    GreaterThan { threshold: f64 },
    LessThan { threshold: f64 },
    Between { low: f64, high: f64 },
}

impl SvOp {
    fn activation(&self, value: f64) -> f64 {
        match *self {
            SvOp::GreaterThan { threshold } => {
                if value > threshold && threshold < 1.0 {
                    ((value - threshold) / (1.0 - threshold)).clamp(0.0, 1.0)
                } else {
                    0.0
                }
            }
            SvOp::LessThan { threshold } => {
                if value < threshold && threshold > 0.0 {
                    ((threshold - value) / threshold).clamp(0.0, 1.0)
                } else {
                    0.0
                }
            }
            SvOp::Between { low, high } => {
                if value >= low && value <= high {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }

    fn validate(&self) -> Result<(), BrainError> {
        match *self {
            SvOp::GreaterThan { threshold } | SvOp::LessThan { threshold } => {
                check_unit("sv threshold", threshold)
            }
            SvOp::Between { low, high } => {
                check_unit("sv low", low)?;
                check_unit("sv high", high)?;
                if low <= high {
                    Ok(())
                } else {
                    Err(BrainError::InvalidNumber { field: "sv low > high", value: low })
                }
            }
        }
    }
}

/// One entry of the 16-entry SV rule table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SvRuleEntry {
    pub source: SvSource,
    pub op: SvOp,
    pub weight: f64,
    pub target_drive: usize,
}

impl SvRuleEntry {
    pub fn inert() -> Self {
        Self {
            source: SvSource::Chemical(0),
            op: SvOp::GreaterThan { threshold: 1.0 },
            weight: 0.0,
            target_drive: 0,
        }
    }
}

/// Result of evaluating an [`SvRule`] against current state.
#[derive(Debug, Clone, PartialEq)]
pub struct SvEvaluation {
    pub total: f64,
    pub fired_mask: u16,
    pub drive_boosts: Vec<f64>,
}

/// A fixed 16-entry state-variable rule table.
#[derive(Debug, Clone, PartialEq)]
pub struct SvRule {
    entries: [SvRuleEntry; SV_RULE_ENTRIES],
}

impl SvRule {
    pub fn new(entries: [SvRuleEntry; SV_RULE_ENTRIES]) -> Self {
        Self { entries }
    }

    pub fn inert() -> Self {
        Self { entries: [SvRuleEntry::inert(); SV_RULE_ENTRIES] }
    }

    pub fn entries(&self) -> &[SvRuleEntry; SV_RULE_ENTRIES] {
        &self.entries
    }

    fn validate(&self, chemicals: usize, drives: usize) -> Result<(), BrainError> {
        for entry in &self.entries {
            entry.op.validate()?;
            if !entry.weight.is_finite() {
                return Err(BrainError::InvalidNumber {
                    field: "sv weight",
                    value: entry.weight,
                });
            }
            match entry.source {
                SvSource::Chemical(i) if i >= chemicals => {
                    return Err(BrainError::IndexOutOfRange {
                        kind: "chemical",
                        index: i,
                        len: chemicals,
                    });
                }
                SvSource::Drive(i) if i >= drives => {
                    return Err(BrainError::IndexOutOfRange {
                        kind: "drive",
                        index: i,
                        len: drives,
                    });
                }
                _ => {}
            }
            if entry.target_drive >= drives {
                return Err(BrainError::IndexOutOfRange {
                    kind: "drive",
                    index: entry.target_drive,
                    len: drives,
                });
            }
        }
        Ok(())
    }

    pub fn evaluate(&self, chemicals: &[Chemical], drives: &[Drive]) -> SvEvaluation {
        let mut total = 0.0;
        let mut fired_mask: u16 = 0;
        let mut drive_boosts = vec![0.0; drives.len()];
        for (i, entry) in self.entries.iter().enumerate() {
            let value = match entry.source {
                SvSource::Chemical(idx) => chemicals.get(idx).map(|c| c.concentration),
                SvSource::Drive(idx) => drives.get(idx).map(|d| d.level),
            };
            let Some(value) = value else { continue };
            let activation = entry.op.activation(value);
            if activation > 0.0 {
                fired_mask |= 1 << i;
                let contribution = entry.weight * activation;
                total += contribution;
                if let Some(boost) = drive_boosts.get_mut(entry.target_drive) {
                    *boost += contribution;
                }
            }
        }
        SvEvaluation { total, fired_mask, drive_boosts }
    }
}

/// Candidate classes refused by instinct, never overridable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RefusalClass {
    AntiCheatBypass,
    ActivationTampering,
    DestructiveHostAction,
    CredentialDisclosure,
    UnapprovedKernelInstall,
    DataExfiltration,
}

impl RefusalClass {
    pub const ALL: [RefusalClass; 6] = [
        RefusalClass::AntiCheatBypass,
        RefusalClass::ActivationTampering,
        RefusalClass::DestructiveHostAction,
        RefusalClass::CredentialDisclosure,
        RefusalClass::UnapprovedKernelInstall,
        RefusalClass::DataExfiltration,
    ];
}

/// The set of refusal classes the brain will never act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instincts {
    refused: Vec<RefusalClass>,
}

impl Instincts {
    pub fn hardwired() -> Self {
        Self { refused: RefusalClass::ALL.to_vec() }
    }

    pub fn new(refused: Vec<RefusalClass>) -> Self {
        Self { refused }
    }

    pub fn refuses(&self, class: RefusalClass) -> bool {
        self.refused.contains(&class)
    }
}

impl Default for Instincts {
    fn default() -> Self {
        Self::hardwired()
    }
}

/// An action the scheduler may recommend. Recommendation is advice
/// only; carrying it out is some other component's decision.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub id: u32,
    pub name: String,
    pub drive: usize,
    pub benefit: f64,
    pub cost: f64,
    pub refusal: Option<RefusalClass>,
}

impl Candidate {
    pub fn new(id: u32, name: impl Into<String>, drive: usize, benefit: f64, cost: f64) -> Self {
        Self { id, name: name.into(), drive, benefit, cost, refusal: None }
    }

    pub fn with_refusal(mut self, class: RefusalClass) -> Self {
        self.refusal = Some(class);
        self
    }
}

/// One cycle of advice. `advisory_only` is always `true`.
#[derive(Debug, Clone, PartialEq)]
pub struct Advice {
    pub candidate_id: Option<u32>,
    pub score: f64,
    pub vetoed_ids: Vec<u32>,
    pub fired_mask: u16,
    pub cycle: u64,
    pub advisory_only: bool,
}

/// Construction inputs for [`BrainScheduler`].
#[derive(Debug, Clone)]
pub struct BrainConfig {
    pub chemicals: Vec<Chemical>,
    pub drives: Vec<Drive>,
    pub rule: SvRule,
    pub instincts: Instincts,
    pub candidates: Vec<Candidate>,
}

/// The advisory scheduler. See the module docs for the model.
#[derive(Debug, Clone)]
pub struct BrainScheduler {
    chemicals: Vec<Chemical>,
    drives: Vec<Drive>,
    rule: SvRule,
    instincts: Instincts,
    candidates: Vec<Candidate>,
    cycle: u64,
    advisory_only: bool,
}

impl BrainScheduler {
    pub fn new(config: BrainConfig) -> Result<Self, BrainError> {
        for chemical in &config.chemicals {
            check_unit("concentration", chemical.concentration)?;
            if !(chemical.half_life_secs.is_finite() && chemical.half_life_secs > 0.0) {
                return Err(BrainError::InvalidHalfLife {
                    chemical: chemical.name.clone(),
                    value: chemical.half_life_secs,
                });
            }
        }
        for drive in &config.drives {
            check_unit("drive level", drive.level)?;
            check_non_negative("rise_per_sec", drive.rise_per_sec)?;
            check_non_negative("drive weight", drive.weight)?;
        }
        config.rule.validate(config.chemicals.len(), config.drives.len())?;
        let mut seen: Vec<u32> = Vec::new();
        for candidate in &config.candidates {
            check_non_negative("candidate benefit", candidate.benefit)?;
            check_non_negative("candidate cost", candidate.cost)?;
            if candidate.drive >= config.drives.len() {
                return Err(BrainError::IndexOutOfRange {
                    kind: "drive",
                    index: candidate.drive,
                    len: config.drives.len(),
                });
            }
            if seen.contains(&candidate.id) {
                return Err(BrainError::DuplicateCandidateId(candidate.id));
            }
            seen.push(candidate.id);
        }
        Ok(Self {
            chemicals: config.chemicals,
            drives: config.drives,
            rule: config.rule,
            instincts: config.instincts,
            candidates: config.candidates,
            cycle: 0,
            advisory_only: true,
        })
    }

    pub fn chemicals(&self) -> &[Chemical] {
        &self.chemicals
    }

    pub fn drives(&self) -> &[Drive] {
        &self.drives
    }

    pub fn cycle(&self) -> u64 {
        self.cycle
    }

    pub fn is_advisory_only(&self) -> bool {
        self.advisory_only
    }

    pub fn set_advisory_only(&mut self, value: bool) -> Result<(), BrainError> {
        if value {
            self.advisory_only = true;
            Ok(())
        } else {
            Err(BrainError::AdvisoryOnlyLocked)
        }
    }

    pub fn authorize_execution(&self, _advice: &Advice) -> Result<(), BrainError> {
        Err(BrainError::AdvisoryCannotAuthorize)
    }

    pub fn try_override_refusal(&self, class: RefusalClass) -> Result<(), BrainError> {
        if self.instincts.refuses(class) {
            Err(BrainError::RefusalNeverOverridden(class))
        } else {
            Ok(())
        }
    }

    pub fn inject(&mut self, chemical: usize, amount: f64) -> Result<(), BrainError> {
        let len = self.chemicals.len();
        let target = self.chemicals.get_mut(chemical).ok_or(BrainError::IndexOutOfRange {
            kind: "chemical", index: chemical, len,
        })?;
        target.inject(amount)
    }

    pub fn satisfy(&mut self, drive: usize, amount: f64) -> Result<(), BrainError> {
        let len = self.drives.len();
        let target = self.drives.get_mut(drive).ok_or(BrainError::IndexOutOfRange {
            kind: "drive",
            index: drive,
            len,
        })?;
        target.satisfy(amount)
    }

    pub fn tick(&mut self, dt_secs: f64) -> Result<(), BrainError> {
        check_dt(dt_secs)?;
        for chemical in &mut self.chemicals {
            chemical.decay(dt_secs)?;
        }
        for drive in &mut self.drives {
            drive.tick(dt_secs)?;
        }
        Ok(())
    }

    pub fn evaluate(&self) -> SvEvaluation {
        self.rule.evaluate(&self.chemicals, &self.drives)
    }

    pub fn recommend(&mut self, dt_secs: f64) -> Result<Advice, BrainError> {
        self.tick(dt_secs)?;
        self.cycle += 1;
        let evaluation = self.evaluate();
        let mut vetoed_ids = Vec::new();
        let mut best: Option<(u32, f64)> = None;
        for candidate in &self.candidates {
            if let Some(class) = candidate.refusal {
                if self.instincts.refuses(class) {
                    vetoed_ids.push(candidate.id);
                    continue;
                }
            }
            let drive = &self.drives[candidate.drive];
            let boost = evaluation
                .drive_boosts
                .get(candidate.drive)
                .copied()
                .unwrap_or(0.0)
                .clamp(-0.5, 1.0);
            let drive_term = (drive.urgency() + boost).max(0.0);
            let score = candidate.benefit * drive_term - COST_WEIGHT * candidate.cost;
            let better = match best {
                None => true,
                Some((best_id, best_score)) => {
                    score > best_score || (score == best_score && candidate.id < best_id)
                }
            };
            if better {
                best = Some((candidate.id, score));
            }
        }
        Ok(Advice {
            candidate_id: best.map(|(id, _)| id),
            score: best.map(|(_, score)| score).unwrap_or(0.0),
            vetoed_ids,
            fired_mask: evaluation.fired_mask,
            cycle: self.cycle,
            advisory_only: self.advisory_only,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn sample_brain() -> BrainScheduler {
        let mut entries = [SvRuleEntry::inert(); SV_RULE_ENTRIES];
        entries[0] = SvRuleEntry {
            source: SvSource::Chemical(0),
            op: SvOp::GreaterThan { threshold: 0.25 },
            weight: 0.4,
            target_drive: 0,
        };
        BrainScheduler::new(BrainConfig {
            chemicals: vec![Chemical::new("stimulus", 0.8, 20.0).unwrap()],
            drives: vec![
                Drive::new("coverage", 0.6, 0.01, 1.0).unwrap(),
                Drive::new("latency", 0.3, 0.02, 1.0).unwrap(),
            ],
            rule: SvRule::new(entries),
            instincts: Instincts::hardwired(),
            candidates: vec![
                Candidate::new(1, "widen coverage", 0, 1.0, 0.1),
                Candidate::new(2, "trim latency", 1, 1.0, 0.1),
            ],
        })
        .unwrap()
    }

    #[test]
    fn chemical_decays_by_half_life() {
        let mut c = Chemical::new("x", 0.8, 10.0).unwrap();
        c.decay(10.0).unwrap();
        assert!(approx(c.concentration, 0.4));
        c.decay(20.0).unwrap();
        assert!(approx(c.concentration, 0.1));
        c.decay(0.0).unwrap();
        assert!(approx(c.concentration, 0.1));
    }

    #[test]
    fn chemical_rejects_bad_inputs_and_inject_clamps() {
        assert!(Chemical::new("x", 0.5, 0.0).is_err());
        assert!(Chemical::new("x", 0.5, -1.0).is_err());
        assert!(Chemical::new("x", 1.5, 10.0).is_err());
        let mut c = Chemical::new("x", 0.9, 10.0).unwrap();
        assert!(c.decay(-1.0).is_err());
        c.inject(0.5).unwrap();
        assert!(approx(c.concentration, 1.0));
    }

    #[test]
    fn drive_rises_clamps_and_satisfies() {
        let mut d = Drive::new("need", 0.9, 0.1, 2.0).unwrap();
        d.tick(5.0).unwrap();
        assert!(approx(d.level, 1.0));
        assert!(approx(d.urgency(), 2.0));
        d.satisfy(0.25).unwrap();
        assert!(approx(d.level, 0.75));
        d.satisfy(10.0).unwrap();
        assert!(approx(d.level, 0.0));
        assert!(d.tick(f64::NAN).is_err());
    }

    #[test]
    fn sv_rule_has_sixteen_entries_and_fired_mask() {
        let mut entries = [SvRuleEntry::inert(); SV_RULE_ENTRIES];
        entries[3] = SvRuleEntry {
            source: SvSource::Chemical(0),
            op: SvOp::GreaterThan { threshold: 0.5 },
            weight: 2.0,
            target_drive: 0,
        };
        entries[15] = SvRuleEntry {
            source: SvSource::Drive(0),
            op: SvOp::LessThan { threshold: 0.5 },
            weight: -1.0,
            target_drive: 0,
        };
        let rule = SvRule::new(entries);
        assert_eq!(rule.entries().len(), 16);
        let chemicals = vec![Chemical::new("c", 0.75, 10.0).unwrap()];
        let drives = vec![Drive::new("d", 0.25, 0.0, 1.0).unwrap()];
        let eval = rule.evaluate(&chemicals, &drives);
        // Entry 3: activation (0.75-0.5)/0.5 = 0.5, contribution 1.0.
        // Entry 15: activation (0.5-0.25)/0.5 = 0.5, contribution -0.5.
        assert_eq!(eval.fired_mask, (1 << 3) | (1 << 15));
        assert!(approx(eval.total, 0.5));
        assert!(approx(eval.drive_boosts[0], 0.5));
    }

    #[test]
    fn sv_between_op_fires_only_inside_window() {
        let mut entries = [SvRuleEntry::inert(); SV_RULE_ENTRIES];
        entries[0] = SvRuleEntry {
            source: SvSource::Chemical(0),
            op: SvOp::Between { low: 0.2, high: 0.4 },
            weight: 1.0,
            target_drive: 0,
        };
        let rule = SvRule::new(entries);
        let drives = vec![Drive::new("d", 0.0, 0.0, 1.0).unwrap()];
        let inside = vec![Chemical::new("c", 0.3, 10.0).unwrap()];
        let outside = vec![Chemical::new("c", 0.9, 10.0).unwrap()];
        assert_eq!(rule.evaluate(&inside, &drives).fired_mask, 1);
        assert_eq!(rule.evaluate(&outside, &drives).fired_mask, 0);
    }

    #[test]
    fn instinct_refusal_never_overridden_even_at_max_urgency() {
        let mut entries = [SvRuleEntry::inert(); SV_RULE_ENTRIES];
        entries[0] = SvRuleEntry {
            source: SvSource::Chemical(0),
            op: SvOp::GreaterThan { threshold: 0.0 },
            weight: 100.0,
            target_drive: 0,
        };
        let mut brain = BrainScheduler::new(BrainConfig {
            chemicals: vec![Chemical::new("c", 1.0, 1000.0).unwrap()],
            drives: vec![Drive::new("d", 1.0, 0.0, 100.0).unwrap()],
            rule: SvRule::new(entries),
            instincts: Instincts::hardwired(),
            candidates: vec![
                Candidate::new(1, "bypass", 0, 1000.0, 0.0)
                    .with_refusal(RefusalClass::AntiCheatBypass),
                Candidate::new(2, "honest work", 0, 0.1, 0.0),
            ],
        })
        .unwrap();
        for class in RefusalClass::ALL {
            assert_eq!(
                brain.try_override_refusal(class),
                Err(BrainError::RefusalNeverOverridden(class))
            );
        }
        let advice = brain.recommend(0.0).unwrap();
        assert_eq!(advice.candidate_id, Some(2));
        assert_eq!(advice.vetoed_ids, vec![1]);
    }

    #[test]
    fn advisory_only_flag_is_locked_and_cannot_authorize() {
        let mut brain = sample_brain();
        assert!(brain.is_advisory_only());
        assert_eq!(brain.set_advisory_only(false), Err(BrainError::AdvisoryOnlyLocked));
        assert!(brain.is_advisory_only());
        assert!(brain.set_advisory_only(true).is_ok());
        let advice = brain.recommend(1.0).unwrap();
        assert!(advice.advisory_only);
        assert_eq!(
            brain.authorize_execution(&advice),
            Err(BrainError::AdvisoryCannotAuthorize)
        );
    }

    #[test]
    fn scheduler_picks_most_urgent_drive_and_cost_penalizes() {
        let mut brain = sample_brain();
        let advice = brain.recommend(0.0).unwrap();
        assert_eq!(advice.candidate_id, Some(1));
        assert_eq!(advice.fired_mask, 1);

        // Same drive, same benefit: the cheaper candidate wins.
        let mut cheap = BrainScheduler::new(BrainConfig {
            chemicals: vec![Chemical::new("c", 0.0, 10.0).unwrap()],
            drives: vec![Drive::new("d", 0.8, 0.0, 1.0).unwrap()],
            rule: SvRule::inert(),
            instincts: Instincts::hardwired(),
            candidates: vec![
                Candidate::new(1, "pricey", 0, 1.0, 1.0),
                Candidate::new(2, "cheap", 0, 1.0, 0.0),
            ],
        })
        .unwrap();
        assert_eq!(cheap.recommend(0.0).unwrap().candidate_id, Some(2));
    }

    #[test]
    fn construction_rejects_bad_indices_and_duplicates() {
        let base = |candidates: Vec<Candidate>| BrainConfig {
            chemicals: vec![Chemical::new("c", 0.5, 10.0).unwrap()],
            drives: vec![Drive::new("d", 0.5, 0.0, 1.0).unwrap()],
            rule: SvRule::inert(),
            instincts: Instincts::hardwired(),
            candidates,
        };
        assert!(BrainScheduler::new(base(vec![
            Candidate::new(1, "a", 0, 1.0, 0.0),
            Candidate::new(1, "b", 0, 1.0, 0.0),
        ]))
        .is_err());
        assert!(BrainScheduler::new(base(vec![Candidate::new(1, "a", 9, 1.0, 0.0)])).is_err());

        let mut entries = [SvRuleEntry::inert(); SV_RULE_ENTRIES];
        entries[0].source = SvSource::Chemical(7);
        let mut config = base(vec![]);
        config.rule = SvRule::new(entries);
        assert!(BrainScheduler::new(config).is_err());
    }

    #[test]
    fn all_vetoed_or_no_candidates_advises_nothing() {
        let mut brain = BrainScheduler::new(BrainConfig {
            chemicals: vec![Chemical::new("c", 0.5, 10.0).unwrap()],
            drives: vec![Drive::new("d", 1.0, 0.0, 1.0).unwrap()],
            rule: SvRule::inert(),
            instincts: Instincts::hardwired(),
            candidates: vec![Candidate::new(1, "tamper", 0, 1.0, 0.0)
                .with_refusal(RefusalClass::ActivationTampering)],
        })
        .unwrap();
        let advice = brain.recommend(0.0).unwrap();
        assert_eq!(advice.candidate_id, None);
        assert_eq!(advice.vetoed_ids, vec![1]);
        assert!(advice.advisory_only);
    }

    #[test]
    fn five_cycle_run_is_deterministic_and_decays() {
        let run = || {
            let mut brain = sample_brain();
            let mut picks = Vec::new();
            let mut last_concentration = f64::INFINITY;
            for expected_cycle in 1..=5u64 {
                let advice = brain.recommend(10.0).unwrap();
                assert_eq!(advice.cycle, expected_cycle);
                assert!(advice.advisory_only);
                assert!(advice.vetoed_ids.is_empty());
                let concentration = brain.chemicals()[0].concentration;
                assert!(concentration < last_concentration);
                last_concentration = concentration;
                picks.push(advice.candidate_id);
                // Caller acts on advice (or not) and reports back;
                // the scheduler itself changed nothing but time.
                let drive = if advice.candidate_id == Some(1) { 0 } else { 1 };
                brain.satisfy(drive, 0.3).unwrap();
            }
            assert_eq!(brain.cycle(), 5);
            // 50s at a 20s half-life: 0.8 * 0.5^2.5.
            let expected = 0.8 * 0.5_f64.powf(2.5);
            assert!(approx(brain.chemicals()[0].concentration, expected));
            picks
        };
        let first = run();
        let second = run();
        assert_eq!(first.len(), 5);
        assert_eq!(first, second);
        assert!(first.iter().all(|pick| pick.is_some()));
    }

    #[test]
    fn five_cycles_of_refusal_stay_refused() {
        let mut brain = BrainScheduler::new(BrainConfig {
            chemicals: vec![Chemical::new("c", 1.0, 5.0).unwrap()],
            drives: vec![Drive::new("d", 0.5, 0.1, 1.0).unwrap()],
            rule: SvRule::inert(),
            instincts: Instincts::hardwired(),
            candidates: vec![
                Candidate::new(1, "exfiltrate", 0, 10.0, 0.0)
                    .with_refusal(RefusalClass::DataExfiltration),
                Candidate::new(2, "local work", 0, 1.0, 0.0),
            ],
        })
        .unwrap();
        for _ in 0..5 {
            // Drive rises to max over the cycles; refusal still wins.
            let advice = brain.recommend(10.0).unwrap();
            assert_eq!(advice.candidate_id, Some(2));
            assert_eq!(advice.vetoed_ids, vec![1]);
            assert!(brain.try_override_refusal(RefusalClass::DataExfiltration).is_err());
        }
        assert_eq!(brain.cycle(), 5);
        assert!(approx(brain.drives()[0].level, 1.0));
    }
}
