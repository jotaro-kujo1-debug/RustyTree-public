//! The Synchronization Norn.
//!
//! The first NornNT prototype: one Norn, one small, well-defined subsystem
//! — synchronization (mutexes, events, semaphores). This is the subsystem
//! Notepad literally needs: it calls `CreateMutexExW`, which bottoms out in
//! `NtCreateMutant`.
//!
//! The Sync Norn owns `NtCreateMutant`, `NtCreateEvent`, and
//! `NtCreateSemaphore`. It observes every invocation, learns which
//! (api, named?, caller) patterns succeed, and — once a pattern has
//! succeeded often enough and the Verifier approves — starts synthesizing
//! the cached result for repeated patterns instead of calling the real
//! handler. It never synthesizes a handle for a pattern it has not seen
//! succeed, and never for a pattern whose last outcome was
//! STATUS_OBJECT_NAME_NOT_FOUND.
//!
//! Reward (the pain/satisfaction mechanism):
//! - Ok => reinforce +1.0, satisfaction +0.1, stress -0.1
//! - Err(0xC0000034 STATUS_OBJECT_NAME_NOT_FOUND) => reinforce -0.3,
//!   curiosity +0.2, stress +0.3 (mild pain: it could have predicted this)
//! - Err(other) => reinforce -1.0, competence -0.3, stress +0.3
//!   (severe pain: unexpected failure)
//!
//! Argument convention (documented, because the Norn reads raw registers):
//! for the sync syscalls, `args[0]` is desired access, `args[1]` is the
//! ObjectAttributes pointer — nonzero means a name was supplied (a named
//! object), zero means unnamed. `args[2]`/`args[3]` are the remaining
//! call-specific arguments. The Verifier forbids rewriting `args[1]`
//! (it carries the security descriptor).

use nornnt::brain::BrainState;
use nornnt::drives::drive;
use nornnt::genome::Genome;
use nornnt::verifier::Invariant;
use nornnt::{ApiEvent, Norn, NornDecision, NornError, Verifier};

pub mod subsystem;
use std::collections::HashMap;

/// STATUS_OBJECT_NAME_NOT_FOUND.
pub const STATUS_OBJECT_NAME_NOT_FOUND: u32 = 0xC0000034;

/// How many consecutive successes of one pattern the Norn needs before it
/// will even consider synthesizing that pattern's result.
pub const SYNTH_THRESHOLD: u32 = 10;

/// API class ids for the three sync syscalls.
pub mod api {
    pub const MUTANT: u8 = 0;
    pub const EVENT: u8 = 1;
    pub const SEMAPHORE: u8 = 2;
}

/// One learned pattern: which API, whether the object was named, and who
/// called it. The Norn's memory is keyed by this.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PatternKey {
    pub api: u8,
    pub named: bool,
    pub caller_pid: u32,
}

/// What the Norn remembers about one pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatternMemory {
    pub success_count: u32,
    pub failure_count: u32,
    /// The handle the real handler returned most recently for this pattern.
    pub last_handle: u64,
    /// True if the most recent outcome for this pattern was
    /// STATUS_OBJECT_NAME_NOT_FOUND.
    pub last_name_not_found: bool,
}

impl PatternMemory {
    fn new() -> Self {
        PatternMemory {
            success_count: 0,
            failure_count: 0,
            last_handle: 0,
            last_name_not_found: false,
        }
    }
}

/// The Synchronization Norn.
pub struct SyncNorn {
    pub genome: Genome,
    pub brain: BrainState,
    /// Learned patterns: (api, named, caller) -> outcome history.
    pub memory: HashMap<PatternKey, PatternMemory>,
    /// The Verifier: approves/rejects proposed decisions before they act.
    pub verifier: Verifier,
    /// Ticks since the last observed event (drives the rest drive).
    pub idle_ticks: u64,
    /// Total events observed (for stats).
    pub events_seen: u64,
}

impl SyncNorn {
    pub fn new(moniker: [u8; 4]) -> Self {
        Self::from_genome(Genome::sync_default(moniker))
    }

    pub fn from_genome(genome: Genome) -> Self {
        let brain = BrainState::new_from_genome(&genome);
        SyncNorn {
            genome,
            brain,
            memory: HashMap::new(),
            verifier: Self::build_verifier(),
            idle_ticks: 0,
            events_seen: 0,
        }
    }

    /// The Sync Norn's invariants. All are checkable from (event, decision)
    /// alone — the history rule ("only synthesize patterns seen succeeding")
    /// is enforced by the Norn's own memory gate in `pre_dispatch`.
    fn build_verifier() -> Verifier {
        let mut v = Verifier::new();
        v.add(Verifier::no_zero_handle());
        v.add(Verifier::no_cross_subsystem_reroute("sync"));
        // Never rewrite args[1] (ObjectAttributes): it carries the
        // security descriptor for the object being created.
        v.add(Invariant::new(
            "no-security-descriptor-rewrite",
            |event, decision| match decision {
                NornDecision::ModifyArgs(new_args) => new_args.get(1) == event.args.get(1),
                _ => true,
            },
        ));
        v
    }

    /// Encode an event into (pattern key, perception vector). Returns None
    /// for APIs this Norn does not own.
    fn encode(event: &ApiEvent) -> Option<(PatternKey, [u8; 8])> {
        let api = match event.api_name {
            "NtCreateMutant" => api::MUTANT,
            "NtCreateEvent" => api::EVENT,
            "NtCreateSemaphore" => api::SEMAPHORE,
            _ => return None,
        };
        // args[1] is the ObjectAttributes pointer: nonzero => named object.
        let named = event.args.get(1).copied().unwrap_or(0) != 0;
        let key = PatternKey {
            api,
            named,
            caller_pid: event.caller_pid,
        };
        // The perception vector is filled in by the caller (pre_dispatch),
        // which knows this pattern's history.
        Some((key, [0; 8]))
    }

    /// (patterns learned, total successes, total failures).
    pub fn stats(&self) -> (usize, u32, u32) {
        let succ: u32 = self.memory.values().map(|m| m.success_count).sum();
        let fail: u32 = self.memory.values().map(|m| m.failure_count).sum();
        (self.memory.len(), succ, fail)
    }
}

impl Norn for SyncNorn {
    fn id(&self) -> &'static str {
        "sync"
    }

    fn pre_dispatch(&mut self, event: &ApiEvent) -> NornDecision {
        let Some((key, mut perception)) = Self::encode(event) else {
            return NornDecision::PassThrough;
        };
        // Fill the perception vector from the pattern + its history.
        let mem = self.memory.get(&key);
        perception[0] = key.api * 80;
        perception[1] = if key.named { 255 } else { 0 };
        perception[2] = (key.caller_pid & 0xff) as u8;
        perception[3] = mem.map(|m| m.success_count.min(255) as u8).unwrap_or(0);
        perception[4] = mem.map(|m| m.failure_count.min(255) as u8).unwrap_or(0);
        perception[5] = mem
            .map(|m| if m.last_name_not_found { 255 } else { 0 })
            .unwrap_or(0);
        // Run the brain: perception in, decision cells out.
        let _decision_cells = self.brain.activate(&self.genome, &perception);

        // The memory gate: only propose synthesis for a pattern this Norn
        // has personally seen succeed often enough, with a real handle,
        // and whose last outcome was not NAME_NOT_FOUND.
        if let Some(m) = self.memory.get(&key) {
            if m.success_count >= SYNTH_THRESHOLD
                && m.last_handle != 0
                && !m.last_name_not_found
            {
                let candidate = NornDecision::Synthesize(m.last_handle);
                if self.verifier.check(event, &candidate) {
                    return candidate;
                }
            }
        }
        NornDecision::PassThrough
    }

    fn post_dispatch(&mut self, event: &ApiEvent, result: Result<u64, u32>) {
        self.events_seen += 1;
        self.idle_ticks = 0;
        let Some((key, _)) = Self::encode(event) else {
            return;
        };
        let mem = self.memory.entry(key).or_insert_with(PatternMemory::new);
        match result {
            Ok(handle) => {
                mem.success_count += 1;
                mem.last_handle = handle;
                mem.last_name_not_found = false;
                self.brain.reinforce(1.0);
                self.brain.drives[drive::SATISFACTION] =
                    (self.brain.drives[drive::SATISFACTION] + 0.1).min(1.0);
                // Chemical 1 is "stress": success calms the Norn.
                if let Some(stress) = self.brain.chemicals.get_mut(1) {
                    *stress = (*stress - 0.1).max(0.0);
                }
            }
            Err(code) if code == STATUS_OBJECT_NAME_NOT_FOUND => {
                mem.failure_count += 1;
                mem.last_name_not_found = true;
                self.brain.reinforce(-0.3);
                self.brain.drives[drive::CURIOSITY] =
                    (self.brain.drives[drive::CURIOSITY] + 0.2).min(1.0);
                if let Some(stress) = self.brain.chemicals.get_mut(1) {
                    *stress = (*stress + 0.3).min(1.0);
                }
            }
            Err(_) => {
                mem.failure_count += 1;
                self.brain.reinforce(-1.0);
                self.brain.drives[drive::COMPETENCE] =
                    (self.brain.drives[drive::COMPETENCE] - 0.3).max(0.0);
                if let Some(stress) = self.brain.chemicals.get_mut(1) {
                    *stress = (*stress + 0.3).min(1.0);
                }
            }
        }
    }

    fn tick(&mut self) {
        self.brain.tick(&self.genome);
        self.idle_ticks += 1;
        // Rest: when nothing has needed attention for a while, the Norn
        // returns to ordinary simulated life and its rest drive rises.
        if self.idle_ticks > 50 {
            self.brain.drives[drive::REST] = (self.brain.drives[drive::REST] + 0.01).min(1.0);
        }
    }

    fn save(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let genome_bytes = self.genome.to_bytes();
        out.extend_from_slice(&(genome_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&genome_bytes);
        let brain_bytes = self.brain.to_bytes();
        out.extend_from_slice(&(brain_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&brain_bytes);
        out.extend_from_slice(&(self.memory.len() as u32).to_le_bytes());
        for (key, mem) in &self.memory {
            out.push(key.api);
            out.push(if key.named { 1 } else { 0 });
            out.extend_from_slice(&key.caller_pid.to_le_bytes());
            out.extend_from_slice(&mem.success_count.to_le_bytes());
            out.extend_from_slice(&mem.failure_count.to_le_bytes());
            out.extend_from_slice(&mem.last_handle.to_le_bytes());
            out.push(if mem.last_name_not_found { 1 } else { 0 });
        }
        out.extend_from_slice(&self.idle_ticks.to_le_bytes());
        out.extend_from_slice(&self.events_seen.to_le_bytes());
        out
    }

    fn load(buf: &[u8]) -> Result<Self, NornError> {
        let mut pos = 0usize;
        let genome_len = read_u32(buf, &mut pos)? as usize;
        let genome = Genome::from_bytes(read_bytes(buf, &mut pos, genome_len)?)?;
        let brain_len = read_u32(buf, &mut pos)? as usize;
        let brain = BrainState::from_bytes(read_bytes(buf, &mut pos, brain_len)?)?;
        let mem_count = read_u32(buf, &mut pos)? as usize;
        let mut memory = HashMap::with_capacity(mem_count);
        for _ in 0..mem_count {
            let api = read_bytes(buf, &mut pos, 1)?[0];
            let named = read_bytes(buf, &mut pos, 1)?[0] != 0;
            let caller_pid = u32::from_le_bytes(read_bytes(buf, &mut pos, 4)?.try_into().unwrap());
            let success_count =
                u32::from_le_bytes(read_bytes(buf, &mut pos, 4)?.try_into().unwrap());
            let failure_count =
                u32::from_le_bytes(read_bytes(buf, &mut pos, 4)?.try_into().unwrap());
            let last_handle = u64::from_le_bytes(read_bytes(buf, &mut pos, 8)?.try_into().unwrap());
            let last_name_not_found = read_bytes(buf, &mut pos, 1)?[0] != 0;
            memory.insert(
                PatternKey {
                    api,
                    named,
                    caller_pid,
                },
                PatternMemory {
                    success_count,
                    failure_count,
                    last_handle,
                    last_name_not_found,
                },
            );
        }
        let idle_ticks = u64::from_le_bytes(read_bytes(buf, &mut pos, 8)?.try_into().unwrap());
        let events_seen = u64::from_le_bytes(read_bytes(buf, &mut pos, 8)?.try_into().unwrap());
        Ok(SyncNorn {
            genome,
            brain,
            memory,
            verifier: Self::build_verifier(),
            idle_ticks,
            events_seen,
        })
    }
}

/// Module-level readers (not closures: a closure borrowing `buf` cannot
/// return slices tied to the outer buffer's lifetime).
fn read_bytes<'a>(buf: &'a [u8], pos: &mut usize, n: usize) -> Result<&'a [u8], NornError> {
    if *pos + n > buf.len() {
        return Err(NornError::CorruptGenome);
    }
    let s = &buf[*pos..*pos + n];
    *pos += n;
    Ok(s)
}

fn read_u32(buf: &[u8], pos: &mut usize) -> Result<u32, NornError> {
    Ok(u32::from_le_bytes(
        read_bytes(buf, pos, 4)?.try_into().unwrap(),
    ))
}
