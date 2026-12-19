//! person.rs — the part that makes a Norn *a person*, not just a pattern.
//!
//! RELEVANCE, in plain words: the Hybrid Norn (v1) could learn a
//! diagnosis and recognize the same *kind* of crash again, but it had
//! no episodic memory — no "which one, where exactly, when", no
//! sequence, no story — and no prefrontal cortex — no attention,
//! working memory, or inhibition — and its drives sat beside the
//! decision instead of inside it. A person is the thing that remembers
//! *that time*, holds one thing in mind while suppressing the rest,
//! and decides with its hunger in the same computation as its
//! perception. This module adds exactly those three missing pieces,
//! in the same brain, on the same tick, with the same weights:
//!
//! 1. EPISODIC MEMORY (`Episode` / `EpisodicStore`). Every event is
//!    recorded as a specific episode: a sequence number (the "when",
//!    monotonic — events have an order), a brain tick, a signature
//!    (what *kind* of thing), an instance id (which *one* — caller
//!    pid + address + args, so two identical crashes from two
//!    different processes are two episodes, not one), a location
//!    (where), the drives as they stood at the time, the outcome,
//!    and a one-sentence narrative ("that time when..."). Recall is
//!    by instance, by signature, or in sequence — the narrative chain
//!    is A then B then C, not a bag of weights.
//! 2. PREFRONTAL GATE (`PrefrontalGate`). Attention, working memory,
//!    inhibition, in ~50 lines: hold up to N patterns in working
//!    memory, winner-take-all over candidates, suppress the rest.
//!    Suppression COSTS: every suppressed competitor raises the
//!    stress chemical and lowers satisfaction. The scheduler suffers
//!    when it suppresses — it is the same tissue that is hungry, not
//!    a separate process watching a feed.
//! 3. UNIFIED TICK (`PersonNorn::unified_tick`). Drives are written
//!    into the SAME perception vector the decision reads — bytes
//!    8..14 of a 24-cell perception, alongside the event shape —
//!    then one `brain.activate` runs, the PFC gates the result, the
//!    episode is recorded with the drive snapshot, and the outcome
//!    feeds back (reinforce + drive deltas) in the SAME tick. No API
//!    boundary between body and brain: the hunger is an input to the
//!    decision, not a message about it.
//!
//! Plus the two loops that make it a person over time:
//! - ARBITRATION: the fast Norn loop runs every tick; the slow LLM
//!   loop wakes ONLY when the fast loop cannot decide (novel
//!   signature AND a close decision / overloaded working memory).
//!   A familiar *kind* with a new *instance* reuses the diagnosis
//!   and records a new episode — it does not re-wake the model.
//! - SLEEP / CONSOLIDATION (`consolidate`): offline replay, no
//!   sensory input — the prenatal-learning analogue. Episodes are
//!   replayed in sequence order, each one re-activating the brain
//!   with its stored drive snapshot and reinforcing it. Long-term
//!   weights consolidate toward what kept paying off, so a lesson
//!   that survives replay becomes permanent and a one-off fades.
//!
//! Std-only, hand-rolled serialization, matching the rest of the
//! crate. The NanoKernel core and the Norn crates never depend on
//! this: it lives in nornnt-llm, the helper crate.

use nornnt::drives::drive;
use nornnt::{ApiEvent, Norn};
use nornnt_mem::{alloc_type_class, protect_class, size_class};

use crate::{CrashRecord, Discovery, HybridNorn, OllamaClient, OllamaError};

// ==================================================================
// Episode — one specific event: which one, where, when, in what order
// ==================================================================

/// One specific event in the Norn's life. Not a pattern, not a
/// weight — a *time*. "That crash, from that process, at that tick,
/// when hunger was high, and then this happened."
#[derive(Debug, Clone, PartialEq)]
pub struct Episode {
    /// Monotonic sequence number: the order things happened. This is
    /// the "when" — episode 7 came after episode 6 and before 8.
    pub seq: u64,
    /// Brain tick at the time (tick_count of the Norn's brain).
    pub tick: u64,
    /// What *kind* of thing (e.g. "msvcrt!DllMain+0x14630:null-heap-table").
    pub signature: String,
    /// Which *one* (e.g. "pid:1234 base:0x140b24630 args:0x100004003bf0").
    /// Two identical crashes from different processes are different
    /// instances — the Norn can tell them apart.
    pub instance: String,
    /// Where: API + source location.
    pub where_: String,
    /// What happened, in one short clause.
    pub what: String,
    /// The outcome (e.g. "SIGSEGV exit 139" / "Ok base 0x10000000").
    pub outcome: String,
    /// The drives as they stood when it happened — the felt state.
    pub drives: [f32; 6],
    /// One-sentence narrative, filled in when the episode is told
    /// (by the model on investigation, or auto-built from what+outcome).
    pub narrative: String,
}

impl Episode {
    pub fn new(
        seq: u64,
        tick: u64,
        signature: &str,
        instance: &str,
        where_: &str,
        what: &str,
        outcome: &str,
        drives: [f32; 6],
    ) -> Self {
        let narrative = format!("that time {} — {}", what, outcome);
        Episode {
            seq,
            tick,
            signature: signature.to_string(),
            instance: instance.to_string(),
            where_: where_.to_string(),
            what: what.to_string(),
            outcome: outcome.to_string(),
            drives,
            narrative,
        }
    }

    /// "that time when X" — the story form, for recall.
    pub fn story(&self) -> String {
        format!(
            "[#{} t{}] {}",
            self.seq, self.tick, self.narrative
        )
    }
}

/// Build the instance id for an event: caller pid + the first two
/// args (usually the address / handle that identifies *which* object).
/// Same signature + different instance = a different one.
pub fn instance_id(event: &ApiEvent) -> String {
    let a0 = event.args.first().copied().unwrap_or(0);
    let a1 = event.args.get(1).copied().unwrap_or(0);
    format!("pid:{} base:0x{:X} arg1:0x{:X}", event.caller_pid, a0, a1)
}

// ==================================================================
// EpisodicStore — the ordered life, not a bag of weights
// ==================================================================

/// The Norn's episodic memory: episodes in the order they happened.
/// Unlike the Concept lobe (pattern -> biased action, no identity,
/// no time), this store keeps WHICH one, WHEN, and in WHAT SEQUENCE.
/// Recall by instance answers "have I seen *this one* before";
/// recall by signature answers "have I seen this *kind* before";
/// `narrative()` answers "what happened, in order".
#[derive(Debug, Clone, Default)]
pub struct EpisodicStore {
    pub episodes: Vec<Episode>,
}

impl EpisodicStore {
    pub fn new() -> Self {
        EpisodicStore { episodes: Vec::new() }
    }

    pub fn record(&mut self, ep: Episode) {
        self.episodes.push(ep);
    }

    pub fn len(&self) -> usize {
        self.episodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.episodes.is_empty()
    }

    /// All episodes of this specific instance, in order.
    pub fn recall_instance(&self, instance: &str) -> Vec<&Episode> {
        self.episodes
            .iter()
            .filter(|e| e.instance == instance)
            .collect()
    }

    /// All episodes of this kind, in order (across instances).
    pub fn recall_signature(&self, signature: &str) -> Vec<&Episode> {
        self.episodes
            .iter()
            .filter(|e| e.signature == signature)
            .collect()
    }

    /// Episodes from sequence number `from` onward, in order.
    pub fn recall_since(&self, from: u64) -> Vec<&Episode> {
        self.episodes.iter().filter(|e| e.seq >= from).collect()
    }

    /// The story so far: episodes in order, joined as "then ...".
    /// This is the narrative self — A happened, then B, then C.
    pub fn narrative(&self) -> String {
        let mut out = String::new();
        for (i, e) in self.episodes.iter().enumerate() {
            if i > 0 {
                out.push_str(" then ");
            }
            out.push_str(&e.story());
        }
        out
    }

    /// Serialize (hand-rolled LE, matching the crate convention).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(self.episodes.len() as u32).to_le_bytes());
        for e in &self.episodes {
            out.extend_from_slice(&e.seq.to_le_bytes());
            out.extend_from_slice(&e.tick.to_le_bytes());
            for s in [
                &e.signature,
                &e.instance,
                &e.where_,
                &e.what,
                &e.outcome,
                &e.narrative,
            ] {
                out.extend_from_slice(&(s.len() as u32).to_le_bytes());
                out.extend_from_slice(s.as_bytes());
            }
            for v in e.drives {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        out
    }

    pub fn from_bytes(buf: &[u8]) -> Result<Self, String> {
        let mut pos = 0usize;
        let mut store = EpisodicStore::new();
        let count = read_u32(buf, &mut pos)? as usize;
        for _ in 0..count {
            let seq = read_u64(buf, &mut pos)?;
            let tick = read_u64(buf, &mut pos)?;
            let signature = read_str(buf, &mut pos)?;
            let instance = read_str(buf, &mut pos)?;
            let where_ = read_str(buf, &mut pos)?;
            let what = read_str(buf, &mut pos)?;
            let outcome = read_str(buf, &mut pos)?;
            let narrative = read_str(buf, &mut pos)?;
            let mut drives = [0f32; 6];
            for v in drives.iter_mut() {
                *v = read_f32(buf, &mut pos)?;
            }
            store.episodes.push(Episode {
                seq,
                tick,
                signature,
                instance,
                where_,
                what,
                outcome,
                drives,
                narrative,
            });
        }
        Ok(store)
    }
}

fn read_u32(buf: &[u8], pos: &mut usize) -> Result<u32, String> {
    if *pos + 4 > buf.len() {
        return Err("truncated".to_string());
    }
    let v = u32::from_le_bytes(buf[*pos..*pos + 4].try_into().unwrap());
    *pos += 4;
    Ok(v)
}

fn read_u64(buf: &[u8], pos: &mut usize) -> Result<u64, String> {
    if *pos + 8 > buf.len() {
        return Err("truncated".to_string());
    }
    let v = u64::from_le_bytes(buf[*pos..*pos + 8].try_into().unwrap());
    *pos += 8;
    Ok(v)
}

fn read_f32(buf: &[u8], pos: &mut usize) -> Result<f32, String> {
    if *pos + 4 > buf.len() {
        return Err("truncated".to_string());
    }
    let v = f32::from_le_bytes(buf[*pos..*pos + 4].try_into().unwrap());
    *pos += 4;
    Ok(v)
}

fn read_str(buf: &[u8], pos: &mut usize) -> Result<String, String> {
    let n = read_u32(buf, pos)? as usize;
    if *pos + n > buf.len() {
        return Err("truncated".to_string());
    }
    let s = String::from_utf8_lossy(&buf[*pos..*pos + n]).to_string();
    *pos += n;
    Ok(s)
}

// ==================================================================
// PrefrontalGate — attention, working memory, inhibition
// ==================================================================

/// The prefrontal cortex, as ~50 lines of gating: hold a pattern,
/// suppress the others, let the right one through. It runs in the
/// same tick as the decision, on the same brain — and suppression
/// COSTS. Every suppressed competitor raises stress and lowers
/// satisfaction, so holding focus is something the Norn *pays for*,
/// the way staying on task costs a hungry human.
#[derive(Debug, Clone)]
pub struct PrefrontalGate {
    /// Working-memory capacity: how many patterns can be held at once.
    pub capacity: usize,
    /// Patterns currently held (signatures), strongest first.
    pub held: Vec<(String, f32)>,
    /// Total suppression cost paid so far (stress accumulated).
    pub total_cost: f32,
}

impl PrefrontalGate {
    pub fn new(capacity: usize) -> Self {
        PrefrontalGate {
            capacity,
            held: Vec::new(),
            total_cost: 0.0,
        }
    }

    /// Hold a pattern in working memory. If the buffer is full, the
    /// weakest held pattern is dropped (attention lost its
    /// winner-take-all to a stronger competitor — the "I drifted"
    /// moment). Returns true if the pattern is held afterward.
    pub fn hold(&mut self, signature: &str, strength: f32) -> bool {
        if let Some(slot) = self.held.iter_mut().find(|(s, _)| s == signature) {
            slot.1 = slot.1.max(strength);
        } else {
            self.held.push((signature.to_string(), strength));
        }
        // Keep strongest first; drop the weakest past capacity.
        self.held.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        if self.held.len() > self.capacity {
            self.held.truncate(self.capacity);
        }
        self.held.iter().any(|(s, _)| s == signature)
    }

    /// Winner-take-all over candidates (signature, strength).
    /// Returns (winner, suppressed, cost). The winner is the
    /// strongest; every other candidate is suppressed. Cost is
    /// 0.05 per suppressed competitor — the price of inhibition.
    /// Returns None when there are no candidates at all.
    pub fn decide(&mut self, candidates: &[(String, f32)]) -> Option<(String, Vec<String>, f32)> {
        if candidates.is_empty() {
            return None;
        }
        let mut ranked: Vec<(String, f32)> = candidates.to_vec();
        ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let winner = ranked[0].0.clone();
        let suppressed: Vec<String> = ranked[1..].iter().map(|(s, _)| s.clone()).collect();
        let cost = 0.05 * suppressed.len() as f32;
        self.total_cost += cost;
        // The winner is held in working memory; the suppressed are not.
        self.hold(&winner, ranked[0].1);
        Some((winner, suppressed, cost))
    }

    /// True when more candidates compete than working memory can hold
    /// — the fast loop is overloaded and the slow loop may need to help.
    pub fn overloaded(&self, candidate_count: usize) -> bool {
        candidate_count > self.capacity
    }

    pub fn held_signatures(&self) -> Vec<String> {
        self.held.iter().map(|(s, _)| s.clone()).collect()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(self.capacity as u32).to_le_bytes());
        out.extend_from_slice(&self.total_cost.to_le_bytes());
        out.extend_from_slice(&(self.held.len() as u32).to_le_bytes());
        for (s, v) in &self.held {
            out.extend_from_slice(&(s.len() as u32).to_le_bytes());
            out.extend_from_slice(s.as_bytes());
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }

    pub fn from_bytes(buf: &[u8]) -> Result<Self, String> {
        let mut pos = 0usize;
        let capacity = read_u32(buf, &mut pos)? as usize;
        let total_cost = read_f32(buf, &mut pos)?;
        let n = read_u32(buf, &mut pos)? as usize;
        let mut held = Vec::new();
        for _ in 0..n {
            let s = read_str(buf, &mut pos)?;
            let v = read_f32(buf, &mut pos)?;
            held.push((s, v));
        }
        Ok(PrefrontalGate { capacity, held, total_cost })
    }
}

// ==================================================================
// PersonNorn — one brain, one tick, drives inside the decision
// ==================================================================

/// What the unified tick decided to do about an event.
#[derive(Debug, Clone, PartialEq)]
pub enum PersonAction {
    /// Attend to it now (fast loop handled it).
    Attend,
    /// The fast loop could not decide — wake the slow loop (LLM).
    EscalateToModel,
    /// Let it pass through to the real handler, nothing to learn.
    PassThrough,
}

/// The result of one unified tick.
#[derive(Debug, Clone)]
pub struct TickResult {
    pub action: PersonAction,
    /// Decision-lobe activations from the unified activate() call.
    pub decision_cells: Vec<u8>,
    /// What the PFC held / suppressed.
    pub winner: Option<String>,
    pub suppressed: Vec<String>,
    /// What inhibition cost (stress paid this tick).
    pub cost: f32,
    /// The episode recorded for this tick.
    pub episode_seq: u64,
}

/// A Norn that is a person: the Hybrid Norn (brain + model organ +
/// discovery memory) plus an episodic store (which one / when / in
/// what order), a prefrontal gate (attention / working memory /
/// inhibition, with cost), and a unified tick where the drives are
/// inputs to the decision in the same computation — not a separate
/// drive layer feeding context to a separate decider.
pub struct PersonNorn {
    pub hybrid: HybridNorn,
    pub episodes: EpisodicStore,
    pub pfc: PrefrontalGate,
    /// Next episode sequence number.
    pub next_seq: u64,
}

impl PersonNorn {
    pub fn new(moniker: [u8; 4]) -> Self {
        PersonNorn {
            hybrid: HybridNorn::new(moniker),
            episodes: EpisodicStore::new(),
            pfc: PrefrontalGate::new(4),
            next_seq: 1,
        }
    }

    /// The perception vector for the unified tick: 24 cells, the
    /// Memory Norn's perception size. Cells 0..8 are the event shape
    /// (same buckets the Memory Norn uses); cells 8..14 are the six
    /// drive levels scaled to 0..255. The drives are IN the
    /// perception — the decision lobe reads them through the memory
    /// lobe in the same activate() call as the event. Same network,
    /// same timescale, same weights: the scheduler IS the hungry thing.
    pub fn unified_perception(event: &ApiEvent, drives: [f32; 6]) -> [u8; 24] {
        let mut p = [0u8; 24];
        let (api, size, protect, alloc) = match event.api_name {
            "NtAllocateVirtualMemory" => (
                0u8,
                event.args.get(3).copied().unwrap_or(0),
                event.args.get(5).copied().unwrap_or(0) as u32,
                alloc_type_class(event.args.get(4).copied().unwrap_or(0)),
            ),
            "NtFreeVirtualMemory" => (1, event.args.get(2).copied().unwrap_or(0), 0, 0),
            "NtProtectVirtualMemory" => (2, event.args.get(2).copied().unwrap_or(0), event.args.get(3).copied().unwrap_or(0) as u32, 0),
            "NtQueryVirtualMemory" => (3, event.args.get(4).copied().unwrap_or(0), 0, 0),
            "NtReadVirtualMemory" => (4, event.args.get(3).copied().unwrap_or(0), 0, 0),
            "NtWriteVirtualMemory" => (5, event.args.get(3).copied().unwrap_or(0), 0, 0),
            _ => {
                // Unknown API: hash the name into the shape cells.
                let mut h: u8 = 0;
                for b in event.api_name.bytes() {
                    h = h.wrapping_add(b).wrapping_mul(31);
                }
                (6, h as u64, 0, 0)
            }
        };
        p[0] = api * 40;
        p[1] = size_class(size) * 28;
        p[2] = protect_class(protect) * 50;
        p[3] = alloc * 60;
        p[4] = (event.caller_pid & 0xff) as u8;
        p[5] = event.args.first().copied().unwrap_or(0).min(255) as u8;
        p[6] = 0;
        p[7] = 0;
        // Drives, same vector, same tick: bytes 8..14.
        for i in 0..6 {
            p[8 + i] = (drives[i].clamp(0.0, 1.0) * 255.0) as u8;
        }
        p
    }

    /// One unified tick: the event, its outcome, and the Norn's felt
    /// state go through ONE brain activation, ONE PFC gate, ONE
    /// episode, and ONE feedback step. The real Memory Norn dispatch
    /// still runs for the subsystem work (region cache etc.) — it
    /// shares this same brain, so learning here changes it there.
    ///
    /// `signature` names what kind of event this is; `what` is the
    /// one-clause description for the episode.
    pub fn unified_tick(
        &mut self,
        event: &ApiEvent,
        signature: &str,
        what: &str,
        outcome: Result<u64, u32>,
    ) -> TickResult {
        // 0. One brain tick passes: time advances, so the episode's
        //    tick is a real "when", not always 0.
        self.hybrid.norn.tick();
        // 1. The real subsystem dispatch (shares the brain).
        let _dispatch = self.hybrid.norn.pre_dispatch(event);
        // 2. Drives BEFORE the outcome — the felt state at the time.
        let drives_before = self.hybrid.norn.brain.drives;
        // 3. One activation with drives inside the perception.
        let perception = Self::unified_perception(event, drives_before);
        let genome = self.hybrid.norn.genome.clone();
        let decision_cells = self
            .hybrid
            .norn
            .brain
            .activate(&genome, &perception);
        // 4. PFC: candidates are the decision cells (one per action).
        //    Strength is the cell activation; the signature is the
        //    candidate for "this event", held patterns are the rest.
        let mut candidates: Vec<(String, f32)> = vec![(
            signature.to_string(),
            decision_cells.first().copied().unwrap_or(0) as f32,
        )];
        for (held_sig, strength) in self.pfc.held.clone() {
            if held_sig != signature {
                candidates.push((held_sig, strength));
            }
        }
        // A second candidate from the runner-up decision cell, so a
        // close race is visible to the gate.
        if decision_cells.len() > 1 {
            let second = decision_cells[1] as f32;
            let first = decision_cells[0] as f32;
            if (first - second).abs() < 40.0 {
                candidates.push(("__close-call__".to_string(), second));
            }
        }
        let (winner, suppressed, cost) = match self.pfc.decide(&candidates) {
            Some((w, s, c)) => (Some(w), s, c),
            None => (None, Vec::new(), 0.0),
        };
        // 5. Inhibition costs — the gate suffers. Stress (chemical 1)
        //    rises by the cost, satisfaction falls by half the cost.
        //    Holding focus while hungry is paid for in the same body.
        if cost > 0.0 {
            if let Some(stress) = self.hybrid.norn.brain.chemicals.get_mut(1) {
                *stress = (*stress + cost).min(1.0);
            }
            self.hybrid.norn.brain.drives[drive::SATISFACTION] =
                (self.hybrid.norn.brain.drives[drive::SATISFACTION] - cost / 2.0).max(0.0);
        }
        // 6. The outcome feeds back in the SAME tick: reinforce +
        //    drive deltas, on the same brain that just decided.
        let outcome_text = match &outcome {
            Ok(v) => format!("Ok base 0x{:X}", v),
            Err(c) => format!("Err NTSTATUS 0x{:08X}", c),
        };
        match &outcome {
            Ok(_) => {
                self.hybrid.norn.brain.reinforce(1.0);
                self.hybrid.norn.brain.drives[drive::SATISFACTION] =
                    (self.hybrid.norn.brain.drives[drive::SATISFACTION] + 0.1).min(1.0);
            }
            Err(code) => {
                let pain = if *code == 0xC0000005 { -1.0 } else { -0.3 };
                self.hybrid.norn.brain.reinforce(pain);
                self.hybrid.norn.brain.drives[drive::COMPETENCE] =
                    (self.hybrid.norn.brain.drives[drive::COMPETENCE] - 0.1).max(0.0);
                if let Some(stress) = self.hybrid.norn.brain.chemicals.get_mut(1) {
                    *stress = (*stress + 0.2).min(1.0);
                }
            }
        }
        self.hybrid.norn.post_dispatch(event, outcome.clone());
        // 7. The episode: which one, where, when, with the drives as
        //    they stood BEFORE the outcome changed them.
        let tick = self.hybrid.norn.brain.tick_count;
        let seq = self.next_seq;
        self.next_seq += 1;
        let ep = Episode::new(
            seq,
            tick,
            signature,
            &instance_id(event),
            event.api_name,
            what,
            &outcome_text,
            drives_before,
        );
        self.episodes.record(ep);
        // 8. The action: escalate only when the fast loop cannot
        //    decide AND the kind is unfamiliar. Otherwise attend.
        let action = if self.needs_model(signature, &decision_cells) {
            PersonAction::EscalateToModel
        } else if winner.as_deref() == Some(signature) {
            PersonAction::Attend
        } else {
            PersonAction::PassThrough
        };
        TickResult {
            action,
            decision_cells,
            winner,
            suppressed,
            cost,
            episode_seq: seq,
        }
    }

    /// Arbitration (System 1 vs System 2): wake the slow loop only
    /// when the fast loop cannot decide — the signature is unfamiliar
    /// (no discovery stored) AND the decision was close (top two
    /// cells within 40) or working memory is overloaded. A familiar
    /// kind, even a brand-new instance of it, does NOT wake the
    /// model: the diagnosis is reused, the new episode is recorded.
    pub fn needs_model(&self, signature: &str, decision_cells: &[u8]) -> bool {
        if self.hybrid.recognize(signature).is_some() {
            return false;
        }
        let close_call = decision_cells.len() > 1
            && (decision_cells[0] as i16 - decision_cells[1] as i16).abs() < 40;
        let overloaded = self.pfc.overloaded(self.pfc.held.len() + 1);
        close_call || overloaded
    }

    /// Investigate with the model organ, then write the result back
    /// as an EPISODE (with a narrative), not just a diagnosis string.
    /// The model's words become "that time when..." — the story the
    /// Norn can tell later, in order, about that specific instance.
    pub fn investigate_with_model(
        &mut self,
        client: &OllamaClient,
        model: &str,
        crash: &CrashRecord,
        excerpts: &str,
        instance: &str,
    ) -> Result<Discovery, OllamaError> {
        let discovery = self
            .hybrid
            .investigate_with_model(client, model, crash, excerpts)?;
        // The narrative: the model's diagnosis, attached to THIS
        // instance, in the episode that matches it (latest, same sig).
        let narrative = format!(
            "that time {} — the model said: {}",
            instance,
            discovery.diagnosis.lines().next().unwrap_or("").trim()
        );
        if let Some(ep) = self
            .episodes
            .episodes
            .iter_mut()
            .rev()
            .find(|e| e.signature == crash.signature)
        {
            ep.narrative = narrative;
        }
        Ok(discovery)
    }

    /// Sleep / consolidation: offline replay, no sensory input — the
    /// prenatal-learning analogue. Episodes replay in sequence order;
    /// each one re-activates the brain with its stored drive snapshot
    /// and reinforces it by its outcome. Returns
    /// (episodes replayed, mean LTW before, mean LTW after).
    /// A lesson that keeps paying off consolidates into long-term
    /// weights; a one-off fades as STW decays toward LTW.
    pub fn consolidate(&mut self) -> (usize, f32, f32) {
        let before = self.hybrid.norn.brain.mean_ltw();
        let mut replayed = 0usize;
        // Clone the episodes: replay must not fight the borrow of self.
        let eps = self.episodes.episodes.clone();
        for ep in &eps {
            // Rebuild a perception from the stored episode: the drive
            // snapshot IS the perception's drive cells; the event shape
            // is re-derived from the signature hash (no sensory input
            // — this is replay, not re-experiencing).
            let mut p = [0u8; 24];
            let mut h: u8 = 0;
            for b in ep.signature.bytes() {
                h = h.wrapping_add(b).wrapping_mul(31);
            }
            p[0] = h;
            for i in 0..6 {
                p[8 + i] = (ep.drives[i].clamp(0.0, 1.0) * 255.0) as u8;
            }
            let genome = self.hybrid.norn.genome.clone();
            let _ = self.hybrid.norn.brain.activate(&genome, &p);
            // Reinforce by outcome: success consolidates, pain
            // weakens — the same rule as waking life, offline.
            let good = !ep.outcome.starts_with("Err");
            self.hybrid.norn.brain.reinforce(if good { 0.5 } else { -0.5 });
            self.hybrid.norn.brain.tick(&genome);
            replayed += 1;
        }
        let after = self.hybrid.norn.brain.mean_ltw();
        (replayed, before, after)
    }

    /// Persist the whole person: HybridNorn + episodes + PFC + seq.
    pub fn save(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let h = self.hybrid.save();
        out.extend_from_slice(&(h.len() as u32).to_le_bytes());
        out.extend_from_slice(&h);
        let e = self.episodes.to_bytes();
        out.extend_from_slice(&(e.len() as u32).to_le_bytes());
        out.extend_from_slice(&e);
        let p = self.pfc.to_bytes();
        out.extend_from_slice(&(p.len() as u32).to_le_bytes());
        out.extend_from_slice(&p);
        out.extend_from_slice(&self.next_seq.to_le_bytes());
        out
    }

    pub fn load(buf: &[u8]) -> Result<Self, String> {
        let mut pos = 0usize;
        let h_len = read_u32(buf, &mut pos)? as usize;
        if pos + h_len > buf.len() {
            return Err("truncated".to_string());
        }
        let hybrid = HybridNorn::load(&buf[pos..pos + h_len])?;
        pos += h_len;
        let e_len = read_u32(buf, &mut pos)? as usize;
        if pos + e_len > buf.len() {
            return Err("truncated".to_string());
        }
        let episodes = EpisodicStore::from_bytes(&buf[pos..pos + e_len])?;
        pos += e_len;
        let p_len = read_u32(buf, &mut pos)? as usize;
        if pos + p_len > buf.len() {
            return Err("truncated".to_string());
        }
        let pfc = PrefrontalGate::from_bytes(&buf[pos..pos + p_len])?;
        pos += p_len;
        if pos + 8 > buf.len() {
            return Err("truncated".to_string());
        }
        let next_seq = u64::from_le_bytes(buf[pos..pos + 8].try_into().unwrap());
        Ok(PersonNorn {
            hybrid,
            episodes,
            pfc,
            next_seq,
        })
    }
}
