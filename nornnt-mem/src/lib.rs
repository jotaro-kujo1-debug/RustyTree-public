//! The Memory Norn — a NornNT subsystem component.
//!
//! NornNT is an NT subsystem, LSW-like in purpose and substantially more
//! capable through adaptive, learning components. It is NOT a game with an
//! operating system attached: the operating system compatibility layer is
//! the actual product. The stack is Windows applications (real PE
//! executables, genuine Microsoft DLLs) -> NornNT subsystem (NT APIs,
//! syscall handling, object management, memory, synchronization, I/O,
//! Win32) -> RustyTree + CachyOS (Linux-backed execution, memory,
//! scheduling, synchronization, graphics).
//!
//! A Norn is one adaptive subsystem component inside that stack. It
//! understands its assigned API contracts, observes actual execution,
//! learns recurring behavior, remembers successful adaptations, recognizes
//! when previous adaptations stop being valid, shares useful discoveries,
//! and improves compatibility without abandoning Windows semantics. The
//! creature/game vocabulary (genome, drives, biochemistry) is
//! implementation detail of the adaptive substrate, not the product
//! framing. The subsystem component is the product.
//!
//! The Memory Norn owns `NtAllocateVirtualMemory`,
//! `NtFreeVirtualMemory`, `NtProtectVirtualMemory`,
//! `NtQueryVirtualMemory`, `NtReadVirtualMemory`, and
//! `NtWriteVirtualMemory` — the memory calls every Windows application
//! makes. It observes every invocation, learns which (api, size class,
//! protection, allocation type, caller) patterns succeed, and — once a
//! pattern has succeeded often enough and the Verifier approves — starts
//! reusing a previously freed region for repeated allocations of the
//! same shape, instead of calling the real handler. That is a region
//! cache: the same adaptation a real allocator makes with a free list.
//! It never reuses a region it has not seen freed, and never a region
//! that is live.
//!
//! Fitness objective (the one overarching objective for every Norn):
//! increase correctly functioning Windows compatibility. Reward: correct
//! API behavior, successful application execution, validated
//! compatibility improvements, recovery from previously failing
//! conditions, useful discoveries shared between components, reduced
//! overhead without semantic regressions. Negative feedback: incorrect
//! return values, broken object lifetimes, invalid adaptations,
//! regressions caused by its decisions. Nothing is rewarded for passing
//! a test by cheating or bypassing required functionality: synthesis is
//! only ever a reuse of a genuinely freed region for a pattern this Norn
//! has personally seen succeed, checked against a live-region model.
//!
//! Reward (the pain/satisfaction mechanism):
//! - Ok => reinforce +1.0, satisfaction +0.1, stress -0.1
//! - Err(STATUS_INVALID_PARAMETER) => reinforce -0.3, competence -0.1,
//!   stress +0.2 (mild pain: the caller asked for something invalid)
//! - Err(STATUS_NO_MEMORY) => reinforce -0.3, curiosity +0.2,
//!   stress +0.2 (mild pain: resource exhaustion is a puzzle, not a
//!   semantic failure)
//! - Err(STATUS_ACCESS_VIOLATION) => reinforce -1.0, competence -0.3,
//!   stress +0.3 (severe pain: a protection/address error means the
//!   memory model is wrong somewhere)
//! - Err(other) => reinforce -1.0, competence -0.3, stress +0.3
//! - An adaptation that causes a later failure (a synthesized region
//!   that fails a later read, a protection change that breaks a later
//!   read) => reinforce -2.0, competence -0.5, stress +0.5, and the
//!   responsible pattern is marked so it must re-prove itself.
//!
//! Argument convention (documented, because the Norn reads raw
//! registers). In the isolated prototype the test harness passes sizes
//! as values; in live dispatch the hook dereferences the pointer args
//! and passes the values:
//! - NtAllocateVirtualMemory: args = [ProcessHandle, *BaseAddress,
//!   ZeroBits, *RegionSize, AllocationType, Protect]. The Norn reads
//!   size from args[3], allocation type from args[4], protection from
//!   args[5]. The allocated base comes back in the result.
//! - NtFreeVirtualMemory: args = [ProcessHandle, BaseAddress, RegionSize,
//!   FreeType]. Base is args[1], size is args[2].
//! - NtProtectVirtualMemory: args = [ProcessHandle, BaseAddress,
//!   RegionSize, NewProtect, *OldProtect]. Base is args[1], size is
//!   args[2], new protection is args[3].
//! - NtQueryVirtualMemory: args = [ProcessHandle, BaseAddress,
//!   MemoryInformationClass, MemoryInformation, MemoryInformationLength,
//!   ReturnLength]. Length is args[4].
//! - NtReadVirtualMemory / NtWriteVirtualMemory: args = [ProcessHandle,
//!   BaseAddress, Buffer, NumberOfBytesToRead/Write, NumberOfBytesRead/
//!   Written]. Base is args[1], byte count is args[3].
//!
//! The Verifier (correctness never depends on a Norn guessing
//! correctly) enforces, before any decision takes effect:
//! - no zero handle: a synthesized base address of 0 is never valid.
//! - no cross-subsystem reroute: a Memory Norn stays in memory.
//! - only allocate may be synthesized: free, protect, query, read and
//!   write must actually happen — faking a free or a protection change
//!   would be cheating, not compatibility.
//! - no overlapping address synthesis: a synthesized base must be
//!   page-aligned and must not overlap any live region. The Verifier
//!   holds the same live-region model the Norn does, so this is checked
//!   against the actual address space, not against a guess.
//! - no protection downgrade: a ModifyArgs on a protect call must not
//!   lower the protection, move the call to another address, or change
//!   the process handle.

use nornnt::brain::BrainState;
use nornnt::drives::drive;
use nornnt::genome::Genome;
use nornnt::verifier::Invariant;
use nornnt::{ApiEvent, Norn, NornDecision, NornError, Verifier};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub mod subsystem;

/// STATUS_SUCCESS.
pub const STATUS_SUCCESS: u32 = 0x00000000;
/// STATUS_INVALID_PARAMETER.
pub const STATUS_INVALID_PARAMETER: u32 = 0xC000000D;
/// STATUS_ACCESS_VIOLATION.
pub const STATUS_ACCESS_VIOLATION: u32 = 0xC0000005;
/// STATUS_NO_MEMORY.
pub const STATUS_NO_MEMORY: u32 = 0xC0000017;

/// How many successes of one pattern the Norn needs before it will even
/// consider synthesizing that pattern's result.
pub const SYNTH_THRESHOLD: u32 = 10;

/// API class ids for the six memory syscalls.
pub mod api {
    pub const ALLOCATE: u8 = 0;
    pub const FREE: u8 = 1;
    pub const PROTECT: u8 = 2;
    pub const QUERY: u8 = 3;
    pub const READ: u8 = 4;
    pub const WRITE: u8 = 5;
}

/// PAGE_* protection constants (low byte is the base protection; the
/// high bits are modifiers such as PAGE_GUARD).
pub mod page {
    pub const NOACCESS: u32 = 0x01;
    pub const READONLY: u32 = 0x02;
    pub const READWRITE: u32 = 0x04;
    pub const WRITECOPY: u32 = 0x08;
    pub const EXECUTE: u32 = 0x10;
    pub const EXECUTE_READ: u32 = 0x20;
    pub const EXECUTE_READWRITE: u32 = 0x40;
    pub const EXECUTE_WRITECOPY: u32 = 0x80;
}

/// MEM_* allocation-type bits.
pub mod alloc {
    pub const COMMIT: u64 = 0x1000;
    pub const RESERVE: u64 = 0x2000;
}

/// Bucket a region size into a size class (log2-ish). 0 is "no size".
pub fn size_class(size: u64) -> u8 {
    match size {
        0 => 0,
        1..=0x1000 => 1,
        0x1001..=0x4000 => 2,
        0x4001..=0x10000 => 3,
        0x10001..=0x40000 => 4,
        0x40001..=0x100000 => 5,
        0x100001..=0x400000 => 6,
        0x400001..=0x1000000 => 7,
        _ => 8,
    }
}

/// Bucket a PAGE_* protection into a class. 0 is "none / not applicable".
pub fn protect_class(p: u32) -> u8 {
    match p & 0xFF {
        0 => 0,
        0x01 => 1,
        0x02 => 2,
        0x04 | 0x08 => 3,
        0x10 | 0x20 | 0x40 | 0x80 => 4,
        _ => 5,
    }
}

/// Bucket an allocation type: 0 none, 1 reserve, 2 commit, 3 both.
pub fn alloc_type_class(t: u64) -> u8 {
    match t & 0x3000 {
        0x2000 => 1,
        0x1000 => 2,
        0x3000 => 3,
        _ => 0,
    }
}

/// Rank a protection by how permissive it is, for the downgrade
/// invariant. Higher is more permissive.
pub fn protect_rank(p: u32) -> u8 {
    match p & 0xFF {
        0x01 => 0,
        0x02 | 0x10 => 1,
        0x04 | 0x08 | 0x20 => 2,
        0x40 | 0x80 => 3,
        _ => 1,
    }
}

/// True if the protection allows reads.
pub fn is_readable_protect(p: u32) -> bool {
    matches!(p & 0xFF, 0x02 | 0x04 | 0x08 | 0x20 | 0x40 | 0x80)
}

/// One learned pattern: which API, what size class, what protection,
/// what allocation type, and who called it. The Norn's memory is keyed
/// by this.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PatternKey {
    pub api: u8,
    pub size_class: u8,
    pub protect_class: u8,
    pub alloc_type: u8,
    pub caller_pid: u32,
}

/// What the Norn remembers about one pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatternMemory {
    pub success_count: u32,
    pub failure_count: u32,
    /// The base address the real handler returned most recently for
    /// this pattern (allocate only).
    pub last_base: u64,
    /// The region size most recently seen for this pattern.
    pub last_size: u64,
    /// The protection most recently seen for this pattern.
    pub last_protect: u32,
    /// NTSTATUS of the most recent outcome for this pattern
    /// (0 = success).
    pub last_status: u32,
    /// A freed region of this pattern's shape, available for reuse.
    /// 0 means no cached region.
    pub cached_base: u64,
    /// Size of the cached region.
    pub cached_size: u64,
    /// True if a synthesized result for this pattern later proved bad.
    /// The pattern must re-prove itself (fresh successes up to the
    /// threshold) before the Norn will synthesize it again.
    pub synth_failed: bool,
    /// True if an adaptation of this pattern caused a later failure
    /// (e.g. a protection change that broke a subsequent read). The
    /// pattern is recorded as harmful; it is never proposed for
    /// argument modification.
    pub harmful: bool,
}

impl PatternMemory {
    fn new() -> Self {
        PatternMemory {
            success_count: 0,
            failure_count: 0,
            last_base: 0,
            last_size: 0,
            last_protect: 0,
            last_status: 0,
            cached_base: 0,
            cached_size: 0,
            synth_failed: false,
            harmful: false,
        }
    }
}

/// One live region in the Norn's address-space model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveRegion {
    pub base: u64,
    pub size: u64,
    pub protect: u32,
    pub alloc_type: u8,
}

/// The Memory Norn.
pub struct MemNorn {
    pub genome: Genome,
    pub brain: BrainState,
    /// Learned patterns: (api, size class, protection, alloc type,
    /// caller) -> outcome history.
    pub memory: HashMap<PatternKey, PatternMemory>,
    /// The Verifier: approves/rejects proposed decisions before they
    /// act. It shares the live-region model, so the overlap invariant
    /// is checked against the actual address space.
    pub verifier: Verifier,
    /// The Norn's model of the live address space.
    pub live: Arc<Mutex<Vec<LiveRegion>>>,
    /// base -> (protection, pattern) of the most recent protect
    /// applied to that region, for failure attribution.
    pub last_protect_by_base: HashMap<u64, (u32, PatternKey)>,
    /// base -> allocate pattern that synthesized it and is still live,
    /// for failure attribution.
    pub synthesized_bases: HashMap<u64, PatternKey>,
    /// Ticks since the last observed event (drives the rest drive).
    pub idle_ticks: u64,
    /// Total events observed (for stats).
    pub events_seen: u64,
}

impl MemNorn {
    pub fn new(moniker: [u8; 4]) -> Self {
        // Memory has a wider API surface than sync (six calls, size
        // classes, protections), so the perception and memory lobes are
        // larger. Layout is [perception, drive, memory, decision,
        // social], same as every Norn.
        Self::from_genome(Genome::new(
            nornnt::subsystem::MEM,
            moniker,
            [24, 6, 48, 8, 8],
        ))
    }

    pub fn from_genome(genome: Genome) -> Self {
        let brain = BrainState::new_from_genome(&genome);
        let live = Arc::new(Mutex::new(Vec::new()));
        let verifier = Self::build_verifier(&live);
        MemNorn {
            genome,
            brain,
            memory: HashMap::new(),
            verifier,
            live,
            last_protect_by_base: HashMap::new(),
            synthesized_bases: HashMap::new(),
            idle_ticks: 0,
            events_seen: 0,
        }
    }

    /// The Memory Norn's invariants. The overlap invariant closes over
    /// the shared live-region model, so a proposed synthesis is checked
    /// against the address space as the Norn understands it. The
    /// history rules ("only synthesize patterns seen succeeding",
    /// "only reuse a region seen freed") are enforced by the Norn's
    /// own memory gate in `pre_dispatch`.
    fn build_verifier(live: &Arc<Mutex<Vec<LiveRegion>>>) -> Verifier {
        let mut v = Verifier::new();
        v.add(Verifier::no_zero_handle());
        v.add(Verifier::no_cross_subsystem_reroute("mem"));
        // Only an allocation may be synthesized. A free, a protection
        // change, a query, a read or a write must actually happen —
        // faking one would be cheating, not compatibility.
        v.add(Invariant::new(
            "only-allocate-may-synthesize",
            |event, decision| {
                !matches!(decision, NornDecision::Synthesize(_))
                    || event.api_name == "NtAllocateVirtualMemory"
            },
        ));
        // Never synthesize an address that overlaps a live allocation,
        // and never a non-page-aligned address.
        let live_overlap = Arc::clone(live);
        v.add(Invariant::new(
            "no-overlapping-address-synthesis",
            move |event, decision| {
                let base = match decision {
                    NornDecision::Synthesize(b) => *b,
                    _ => return true,
                };
                if event.api_name != "NtAllocateVirtualMemory" {
                    return true;
                }
                if base == 0 || base % 0x1000 != 0 {
                    return false;
                }
                let size = event.args.get(3).copied().unwrap_or(0);
                let regions = live_overlap.lock().unwrap();
                !regions
                    .iter()
                    .any(|r| base < r.base + r.size && r.base < base + size)
            },
        ));
        // Never downgrade a protection, and never move a protect call
        // to another address or another process.
        v.add(Invariant::new(
            "no-protection-downgrade",
            |event, decision| {
                if event.api_name != "NtProtectVirtualMemory" {
                    return true;
                }
                match decision {
                    NornDecision::ModifyArgs(new_args) => {
                        let same_target = new_args.get(0) == event.args.get(0)
                            && new_args.get(1) == event.args.get(1);
                        let no_downgrade = protect_rank(
                            new_args.get(3).copied().unwrap_or(0) as u32,
                        ) >= protect_rank(event.args.get(3).copied().unwrap_or(0) as u32);
                        same_target && no_downgrade
                    }
                    _ => true,
                }
            },
        ));
        v
    }

    /// Encode an event into (pattern key, perception vector). Returns
    /// None for APIs this Norn does not own.
    fn encode(event: &ApiEvent) -> Option<(PatternKey, [u8; 8])> {
        let (api_id, size, protect, alloc_type) = match event.api_name {
            "NtAllocateVirtualMemory" => (
                api::ALLOCATE,
                event.args.get(3).copied().unwrap_or(0),
                event.args.get(5).copied().unwrap_or(0) as u32,
                alloc_type_class(event.args.get(4).copied().unwrap_or(0)),
            ),
            "NtFreeVirtualMemory" => (
                api::FREE,
                event.args.get(2).copied().unwrap_or(0),
                0,
                0,
            ),
            "NtProtectVirtualMemory" => (
                api::PROTECT,
                event.args.get(2).copied().unwrap_or(0),
                event.args.get(3).copied().unwrap_or(0) as u32,
                0,
            ),
            "NtQueryVirtualMemory" => (
                api::QUERY,
                event.args.get(4).copied().unwrap_or(0),
                0,
                0,
            ),
            "NtReadVirtualMemory" => (
                api::READ,
                event.args.get(3).copied().unwrap_or(0),
                0,
                0,
            ),
            "NtWriteVirtualMemory" => (
                api::WRITE,
                event.args.get(3).copied().unwrap_or(0),
                0,
                0,
            ),
            _ => return None,
        };
        let key = PatternKey {
            api: api_id,
            size_class: size_class(size),
            protect_class: protect_class(protect),
            alloc_type,
            caller_pid: event.caller_pid,
        };
        // The perception vector is filled in by the caller
        // (pre_dispatch), which knows this pattern's history.
        Some((key, [0; 8]))
    }

    /// The allocate pattern key for a live region: the shape a future
    /// allocation must have for this region to be a valid reuse.
    fn allocate_key_for_region(
        region: &LiveRegion,
        caller_pid: u32,
    ) -> PatternKey {
        PatternKey {
            api: api::ALLOCATE,
            size_class: size_class(region.size),
            protect_class: protect_class(region.protect),
            alloc_type: region.alloc_type,
            caller_pid,
        }
    }

    /// Snapshot of the Norn's live-region model (for tests and for the
    /// inspection window: what the Norn believes is live).
    pub fn live_regions(&self) -> Vec<LiveRegion> {
        self.live.lock().unwrap().clone()
    }

    /// (patterns learned, total successes, total failures, live regions).
    pub fn stats(&self) -> (usize, u32, u32, usize) {
        let succ: u32 = self.memory.values().map(|m| m.success_count).sum();
        let fail: u32 = self.memory.values().map(|m| m.failure_count).sum();
        (self.memory.len(), succ, fail, self.live_regions().len())
    }

    /// Record a successful outcome: update the pattern memory and
    /// reward the brain. The per-API model updates happen in the
    /// caller after this returns.
    fn record_success(&mut self, key: PatternKey) {
        let mem = self.memory.entry(key).or_insert_with(PatternMemory::new);
        mem.success_count += 1;
        mem.last_status = STATUS_SUCCESS;
        // A pattern that has re-proved itself after a bad synthesis is
        // trusted again.
        if mem.success_count >= SYNTH_THRESHOLD {
            mem.synth_failed = false;
        }
        self.brain.reinforce(1.0);
        self.brain.drives[drive::SATISFACTION] =
            (self.brain.drives[drive::SATISFACTION] + 0.1).min(1.0);
        // Chemical 1 is "stress": success calms the Norn.
        if let Some(stress) = self.brain.chemicals.get_mut(1) {
            *stress = (*stress - 0.1).max(0.0);
        }
    }

    /// Record a failed outcome for a pattern and apply the reward
    /// table for the NTSTATUS. A failure always resets the pattern's
    /// success run: it must re-prove itself before synthesis resumes.
    /// Returns true if the failure was attributed to a past adaptation
    /// (severe feedback was applied instead of the ordinary pain).
    fn record_failure(&mut self, event: &ApiEvent, key: PatternKey, code: u32) -> bool {
        {
            let mem = self.memory.entry(key).or_insert_with(PatternMemory::new);
            mem.failure_count += 1;
            mem.last_status = code;
            mem.success_count = 0;
        }
        // Attribution: did a past adaptation cause this failure?
        if code == STATUS_ACCESS_VIOLATION
            && (key.api == api::READ || key.api == api::WRITE)
        {
            let base = event.args.get(1).copied().unwrap_or(0);
            // Case 1: the region was synthesized by this Norn.
            if let Some(alloc_key) = self.synthesized_bases.get(&base).copied() {
                self.apply_severe_feedback(alloc_key, true);
                self.synthesized_bases.remove(&base);
                return true;
            }
            // Case 2: the region's protection was changed to
            // non-readable by a protect this Norn observed.
            if let Some((protect, protect_key)) =
                self.last_protect_by_base.get(&base).copied()
            {
                if !is_readable_protect(protect) {
                    self.apply_severe_feedback(protect_key, false);
                    return true;
                }
            }
        }
        // Ordinary pain, by NTSTATUS.
        match code {
            STATUS_INVALID_PARAMETER => {
                self.brain.reinforce(-0.3);
                self.brain.drives[drive::COMPETENCE] =
                    (self.brain.drives[drive::COMPETENCE] - 0.1).max(0.0);
                if let Some(stress) = self.brain.chemicals.get_mut(1) {
                    *stress = (*stress + 0.2).min(1.0);
                }
            }
            STATUS_NO_MEMORY => {
                self.brain.reinforce(-0.3);
                self.brain.drives[drive::CURIOSITY] =
                    (self.brain.drives[drive::CURIOSITY] + 0.2).min(1.0);
                if let Some(stress) = self.brain.chemicals.get_mut(1) {
                    *stress = (*stress + 0.2).min(1.0);
                }
            }
            _ => {
                self.brain.reinforce(-1.0);
                self.brain.drives[drive::COMPETENCE] =
                    (self.brain.drives[drive::COMPETENCE] - 0.3).max(0.0);
                if let Some(stress) = self.brain.chemicals.get_mut(1) {
                    *stress = (*stress + 0.3).min(1.0);
                }
            }
        }
        false
    }

    /// Severe negative feedback: an adaptation this Norn made (or
    /// observed) caused a later failure. The responsible pattern must
    /// re-prove itself, and the Norn's competence takes a real hit.
    /// `is_alloc` marks a synthesized allocation (reset its synthesis
    /// trust); a protect adaptation is marked harmful instead.
    fn apply_severe_feedback(&mut self, key: PatternKey, is_alloc: bool) {
        {
            let mem = self.memory.entry(key).or_insert_with(PatternMemory::new);
            mem.success_count = 0;
            if is_alloc {
                mem.synth_failed = true;
            } else {
                mem.harmful = true;
            }
        }
        self.brain.reinforce(-2.0);
        self.brain.drives[drive::COMPETENCE] =
            (self.brain.drives[drive::COMPETENCE] - 0.5).max(0.0);
        if let Some(stress) = self.brain.chemicals.get_mut(1) {
            *stress = (*stress + 0.5).min(1.0);
        }
    }
}

impl Norn for MemNorn {
    fn id(&self) -> &'static str {
        "mem"
    }

    fn pre_dispatch(&mut self, event: &ApiEvent) -> NornDecision {
        let Some((key, mut perception)) = Self::encode(event) else {
            return NornDecision::PassThrough;
        };
        // Only an allocation is ever synthesized. Free, protect,
        // query, read and write always go to the real handler: the
        // Norn observes them and learns, but does not fake them.
        if key.api != api::ALLOCATE {
            return NornDecision::PassThrough;
        }
        // Fill the perception vector from the pattern + its history.
        let mem = self.memory.get(&key);
        perception[0] = key.api * 40;
        perception[1] = key.size_class * 28;
        perception[2] = key.protect_class * 50;
        perception[3] = key.alloc_type * 60;
        perception[4] = (key.caller_pid & 0xff) as u8;
        perception[5] = mem.map(|m| m.success_count.min(255) as u8).unwrap_or(0);
        perception[6] = mem.map(|m| m.failure_count.min(255) as u8).unwrap_or(0);
        perception[7] = mem.map(|m| if m.last_status == 0 { 0 } else { 255 }).unwrap_or(0);
        // Run the brain: perception in, decision cells out.
        let _decision_cells = self.brain.activate(&self.genome, &perception);

        // The memory gate: only propose reusing a region for a pattern
        // this Norn has personally seen succeed often enough, whose
        // last outcome was success, that has not had a synthesis go
        // bad, and for which a genuinely freed region of the same
        // shape is cached. The Verifier then checks the cached address
        // against the live-region model before anything happens.
        if let Some(m) = self.memory.get(&key) {
            if m.success_count >= SYNTH_THRESHOLD
                && m.last_status == STATUS_SUCCESS
                && !m.synth_failed
                && m.cached_base != 0
                && m.cached_size != 0
            {
                let candidate = NornDecision::Synthesize(m.cached_base);
                if self.verifier.check(event, &candidate) {
                    // Record the synthesis so a later failure on this
                    // region can be attributed to it.
                    self.synthesized_bases.insert(m.cached_base, key);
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
        match result {
            Ok(value) => {
                self.record_success(key);
                match key.api {
                    api::ALLOCATE => {
                        let base = value;
                        let size = event.args.get(3).copied().unwrap_or(0);
                        let protect = event.args.get(5).copied().unwrap_or(0) as u32;
                        let alloc_type =
                            alloc_type_class(event.args.get(4).copied().unwrap_or(0));
                        {
                            let mem =
                                self.memory.entry(key).or_insert_with(PatternMemory::new);
                            mem.last_base = base;
                            mem.last_size = size;
                            mem.last_protect = protect;
                        }
                        // The region is live now. Drop any stale entry
                        // for the same base first (defensive: a correct
                        // handler never double-allocates one base).
                        let mut live = self.live.lock().unwrap();
                        live.retain(|r| r.base != base);
                        live.push(LiveRegion {
                            base,
                            size,
                            protect,
                            alloc_type,
                        });
                    }
                    api::FREE => {
                        let base = event.args.get(1).copied().unwrap_or(0);
                        // Find the region before removing it: its shape
                        // tells the Norn which allocation pattern can
                        // reuse it.
                        let freed = {
                            let mut live = self.live.lock().unwrap();
                            let found =
                                live.iter().copied().find(|r| r.base == base);
                            live.retain(|r| r.base != base);
                            found
                        };
                        if let Some(region) = freed {
                            let alloc_key =
                                Self::allocate_key_for_region(&region, event.caller_pid);
                            let mem = self
                                .memory
                                .entry(alloc_key)
                                .or_insert_with(PatternMemory::new);
                            mem.cached_base = region.base;
                            mem.cached_size = region.size;
                        }
                        self.synthesized_bases.remove(&base);
                        self.last_protect_by_base.remove(&base);
                    }
                    api::PROTECT => {
                        let base = event.args.get(1).copied().unwrap_or(0);
                        let new_protect =
                            event.args.get(3).copied().unwrap_or(0) as u32;
                        {
                            let mem =
                                self.memory.entry(key).or_insert_with(PatternMemory::new);
                            mem.last_protect = new_protect;
                        }
                        {
                            let mut live = self.live.lock().unwrap();
                            if let Some(r) =
                                live.iter_mut().find(|r| r.base == base)
                            {
                                r.protect = new_protect;
                            }
                        }
                        self.last_protect_by_base.insert(base, (new_protect, key));
                    }
                    _ => {}
                }
            }
            Err(code) => {
                self.record_failure(event, key, code);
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
        // Pattern memory.
        out.extend_from_slice(&(self.memory.len() as u32).to_le_bytes());
        for (key, mem) in &self.memory {
            out.push(key.api);
            out.push(key.size_class);
            out.push(key.protect_class);
            out.push(key.alloc_type);
            out.extend_from_slice(&key.caller_pid.to_le_bytes());
            out.extend_from_slice(&mem.success_count.to_le_bytes());
            out.extend_from_slice(&mem.failure_count.to_le_bytes());
            out.extend_from_slice(&mem.last_base.to_le_bytes());
            out.extend_from_slice(&mem.last_size.to_le_bytes());
            out.extend_from_slice(&mem.last_protect.to_le_bytes());
            out.extend_from_slice(&mem.last_status.to_le_bytes());
            out.extend_from_slice(&mem.cached_base.to_le_bytes());
            out.extend_from_slice(&mem.cached_size.to_le_bytes());
            out.push(if mem.synth_failed { 1 } else { 0 });
            out.push(if mem.harmful { 1 } else { 0 });
        }
        // Live-region model: the loaded Norn must know what is live,
        // or the Verifier could approve reusing an address that is
        // actually in use.
        let live = self.live.lock().unwrap();
        out.extend_from_slice(&(live.len() as u32).to_le_bytes());
        for r in live.iter() {
            out.extend_from_slice(&r.base.to_le_bytes());
            out.extend_from_slice(&r.size.to_le_bytes());
            out.extend_from_slice(&r.protect.to_le_bytes());
            out.push(r.alloc_type);
        }
        drop(live);
        // Synthesis attribution.
        out.extend_from_slice(&(self.synthesized_bases.len() as u32).to_le_bytes());
        for (base, key) in &self.synthesized_bases {
            out.extend_from_slice(&base.to_le_bytes());
            write_key(&mut out, key);
        }
        // Protect attribution.
        out.extend_from_slice(&(self.last_protect_by_base.len() as u32).to_le_bytes());
        for (base, (protect, key)) in &self.last_protect_by_base {
            out.extend_from_slice(&base.to_le_bytes());
            out.extend_from_slice(&protect.to_le_bytes());
            write_key(&mut out, key);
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
            let key = read_key(buf, &mut pos)?;
            let success_count = read_u32(buf, &mut pos)?;
            let failure_count = read_u32(buf, &mut pos)?;
            let last_base = read_u64(buf, &mut pos)?;
            let last_size = read_u64(buf, &mut pos)?;
            let last_protect = read_u32(buf, &mut pos)?;
            let last_status = read_u32(buf, &mut pos)?;
            let cached_base = read_u64(buf, &mut pos)?;
            let cached_size = read_u64(buf, &mut pos)?;
            let synth_failed = read_bytes(buf, &mut pos, 1)?[0] != 0;
            let harmful = read_bytes(buf, &mut pos, 1)?[0] != 0;
            memory.insert(
                key,
                PatternMemory {
                    success_count,
                    failure_count,
                    last_base,
                    last_size,
                    last_protect,
                    last_status,
                    cached_base,
                    cached_size,
                    synth_failed,
                    harmful,
                },
            );
        }
        let live_count = read_u32(buf, &mut pos)? as usize;
        let mut live_regions = Vec::with_capacity(live_count);
        for _ in 0..live_count {
            let base = read_u64(buf, &mut pos)?;
            let size = read_u64(buf, &mut pos)?;
            let protect = read_u32(buf, &mut pos)?;
            let alloc_type = read_bytes(buf, &mut pos, 1)?[0];
            live_regions.push(LiveRegion {
                base,
                size,
                protect,
                alloc_type,
            });
        }
        let synth_count = read_u32(buf, &mut pos)? as usize;
        let mut synthesized_bases = HashMap::with_capacity(synth_count);
        for _ in 0..synth_count {
            let base = read_u64(buf, &mut pos)?;
            let key = read_key(buf, &mut pos)?;
            synthesized_bases.insert(base, key);
        }
        let prot_count = read_u32(buf, &mut pos)? as usize;
        let mut last_protect_by_base = HashMap::with_capacity(prot_count);
        for _ in 0..prot_count {
            let base = read_u64(buf, &mut pos)?;
            let protect = read_u32(buf, &mut pos)?;
            let key = read_key(buf, &mut pos)?;
            last_protect_by_base.insert(base, (protect, key));
        }
        let idle_ticks = read_u64(buf, &mut pos)?;
        let events_seen = read_u64(buf, &mut pos)?;
        // The Verifier is rebuilt over the restored live-region model,
        // so the overlap invariant is enforced from the first decision
        // after a restart.
        let live = Arc::new(Mutex::new(live_regions));
        let verifier = Self::build_verifier(&live);
        Ok(MemNorn {
            genome,
            brain,
            memory,
            verifier,
            live,
            last_protect_by_base,
            synthesized_bases,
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

fn read_u64(buf: &[u8], pos: &mut usize) -> Result<u64, NornError> {
    Ok(u64::from_le_bytes(
        read_bytes(buf, pos, 8)?.try_into().unwrap(),
    ))
}

fn write_key(out: &mut Vec<u8>, key: &PatternKey) {
    out.push(key.api);
    out.push(key.size_class);
    out.push(key.protect_class);
    out.push(key.alloc_type);
    out.extend_from_slice(&key.caller_pid.to_le_bytes());
}

fn read_key(buf: &[u8], pos: &mut usize) -> Result<PatternKey, NornError> {
    let api = read_bytes(buf, pos, 1)?[0];
    let size_class = read_bytes(buf, pos, 1)?[0];
    let protect_class = read_bytes(buf, pos, 1)?[0];
    let alloc_type = read_bytes(buf, pos, 1)?[0];
    let caller_pid = u32::from_le_bytes(read_bytes(buf, pos, 4)?.try_into().unwrap());
    Ok(PatternKey {
        api,
        size_class,
        protect_class,
        alloc_type,
        caller_pid,
    })
}
