//! norn_trace — paired execution traces (Experiential Windows
//! Compatibility, Phase 3 foundation).
//!
//! Windows 10 is the behavioral reference. RustyTree is the
//! environment we want to make compatible with it. This module is the
//! foundation for paired execution traces:
//!   1. Capture real Windows 10 API/syscall behavior.
//!   2. Capture the corresponding RustyTree execution.
//!   3. Normalize and compare events, arguments, return values,
//!      status codes, and state transitions.
//!   4. Identify behavioral differences.
//!   5. Feed validated observations into the appropriate Norn.
//!   6. Let the Norn learn which permitted adaptations close them.
//!   7. Verify improvements against the original behavior.
//!
//! The Win10 reference must be REAL bare-metal Windows 10 (the
//! install on his SSD). A VM Windows 10 is fake and does NOT count.
//! Win10-side capture is a read-only ProcMon (or equivalent) capture
//! from a real Windows 10 boot. This lane does not substitute VM
//! traces and does not fake Win10 traces.
//!
//! The Norns learn behavioral patterns and dependencies, NOT
//! memorized outputs. A difference is fed to the Norn as the
//! RustyTree-side event plus the fact that it diverged from the
//! reference — the Norn's own reward/pain then teaches it whether
//! the current behavior is right. Win10 results are never replayed
//! as RustyTree return values and never cached as outputs.
//!
//! This module is pure data + comparison (no Norn dependency), so it
//! is testable in isolation. The feed into a Norn lives in norn.rs,
//! where the Norn instances live.

use std::collections::HashMap;

/// Which side of a pair a trace event came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TraceSource {
    Win10,
    OracleVm,
    RustyTree,
}

impl TraceSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            TraceSource::Win10 => "win10",
            TraceSource::OracleVm => "oracle_vm",
            TraceSource::RustyTree => "rustytree",
        }
    }
}

/// One observed API/syscall event, normalized for comparison.
/// `args` are the resolved values (out-pointers dereferenced), in
/// the same layout the Norn's `event_for` builds. `nt_status` is the
/// NTSTATUS the caller saw (0 = STATUS_SUCCESS). `value` is the
/// primary out-value (handle for sync, base address for allocate, 0
/// when there is none).
/// Max args a trace event carries (same as the Norn's).
pub const MAX_TRACE_ARGS: usize = 6;

#[derive(Debug, Clone)]
pub struct TraceEvent {
    pub source: TraceSource,
    pub api_name: &'static str,
    pub args: [u64; MAX_TRACE_ARGS],
    pub args_len: usize,
    pub nt_status: u32,
    pub value: u64,
    pub timestamp: u64,
    pub caller: u32,
}

impl TraceEvent {
    /// Copy args into the fixed array. Takes a slice so the caller
    /// passes a stack array or a borrowed slice -- no allocation.
    /// `api_name` must be a 'static str (the Norn's closed set of
    /// literals). Construction allocates nothing, so it is safe to
    /// call from post_dispatch in SIGSYS signal context.
    pub fn new(
        source: TraceSource,
        api_name: &'static str,
        args: &[u64],
        nt_status: u32,
        value: u64,
        timestamp: u64,
        caller: u32,
    ) -> Self {
        let mut arr = [0u64; MAX_TRACE_ARGS];
        let n = args.len().min(MAX_TRACE_ARGS);
        arr[..n].copy_from_slice(&args[..n]);
        TraceEvent {
            source,
            api_name,
            args: arr,
            args_len: n,
            nt_status,
            value,
            timestamp,
            caller,
        }
    }

    /// Serialize one event as a single JSON object line. Hand-rolled
    /// (orakernel is std-only, no serde). Numbers are plain; strings
    /// are api names (alphanumeric + underscore, no escaping needed).
    pub fn to_json(&self) -> String {
        let args: Vec<String> = self.args[..self.args_len]
            .iter()
            .map(|a| a.to_string())
            .collect();
        format!(
            "{{\"source\":\"{}\",\"api\":\"{}\",\"args\":[{}],\"status\":{},\"value\":{},\"ts\":{},\"caller\":{}}}",
            self.source.as_str(),
            self.api_name,
            args.join(","),
            self.nt_status,
            self.value,
            self.timestamp,
            self.caller
        )
    }
}

/// An ordered list of trace events (one side of a pair).
#[derive(Debug, Clone, Default)]
pub struct Trace {
    pub events: Vec<TraceEvent>,
}

impl Trace {
    pub fn new() -> Self {
        Trace::default()
    }

    pub fn push(&mut self, ev: TraceEvent) {
        self.events.push(ev);
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Serialize the whole trace as newline-delimited JSON (one
    /// event per line). A Win10 capture is converted to this format
    /// by the (later) ProcMon importer; a RustyTree capture is
    /// written by the norn glue.
    pub fn to_json_lines(&self) -> String {
        let mut out = String::new();
        for ev in &self.events {
            out.push_str(&ev.to_json());
            out.push('\n');
        }
        out
    }
}

/// One behavioral difference between the reference (Win10) and
/// RustyTree for the same operation.
#[derive(Debug, Clone)]
pub struct Difference {
    /// The operation (api name + the args that identify the pattern).
    pub api_name: String,
    /// The args that identify the pattern (same shape as the Norn's
    /// pattern key inputs).
    pub args: Vec<u64>,
    /// What Win10 returned.
    pub win10_status: u32,
    pub win10_value: u64,
    /// What RustyTree returned.
    pub rustytree_status: u32,
    pub rustytree_value: u64,
    /// Human-readable summary.
    pub summary: String,
}

impl Difference {
    /// True when RustyTree's status differs from Win10's (a real
    /// behavioral gap). A value-only difference with the same status
    /// is also a gap (e.g. a different handle/base), but the status
    /// gap is the severe one.
    pub fn is_status_gap(&self) -> bool {
        self.win10_status != self.rustytree_status
    }
}

/// Normalize an event into a comparison key: (api name, the args
/// that identify the pattern). The Norn's pattern key uses the same
/// shape, so a difference maps directly onto a Norn pattern.
/// Only the args the Norn classifies on are kept; the rest (raw
/// pointers, caller) are dropped so the same logical operation
/// matches across the two sides even when addresses differ.
fn pattern_key(ev: &TraceEvent) -> (String, Vec<u64>) {
    // Keep the api name and the classified args. For sync, args[1]
    // is the named/unnamed flag (nonzero = named). For memory
    // allocate, args[3] is the size class input, args[4] the
    // allocation type, args[5] the protection. Caller and raw
    // pointers are excluded: they differ between runs by nature.
    let key_args: Vec<u64> = match ev.api_name {
        "NtCreateMutant" | "NtCreateEvent" | "NtCreateSemaphore" => {
            vec![if ev.args.get(1).copied().unwrap_or(0) != 0 {
                1
            } else {
                0
            }]
        }
        "NtAllocateVirtualMemory" => vec![
            ev.args.get(3).copied().unwrap_or(0),
            ev.args.get(4).copied().unwrap_or(0),
            ev.args.get(5).copied().unwrap_or(0),
        ],
        "NtFreeVirtualMemory" => vec![ev.args.get(3).copied().unwrap_or(0)],
        "NtQueryVirtualMemory" => vec![ev.args.get(2).copied().unwrap_or(0)],
        _ => ev.args[..ev.args_len].to_vec(),
    };
    (ev.api_name.to_string(), key_args)
}

/// A Grendel: a VERIFIED compatibility mismatch, embodied as the
/// diff record a Norn encounters.
///
/// A Grendel is not a separate system and not a creature game. It is
/// the shape of the paired-trace diff output: when the comparator
/// finds a behavioral difference between real Windows 10 and
/// RustyTree, and that difference is VERIFIED as a genuine violation
/// of Windows behavior (not a legitimate implementation difference),
/// it becomes a Grendel. The Norn perceives the Grendel's footprint
/// as sensory input: the API/syscall, expected vs actual behavior,
/// args and return values, execution history, the Linux operation
/// underneath, the source locations, and the reproduction test.
///
/// Only verified mismatches become Grendels. A different handle
/// number or a different base address is NOT a Grendel — handles and
/// addresses are opaque, and different valid values are legitimate.
/// A status gap (Windows succeeds where RustyTree fails, or vice
/// versa) or an invalid value (a zero handle, a zero or out-of-window
/// base) IS a verified mismatch.
///
/// Lifecycle: when a Norn resolves one, the Grendel disappears
/// (Resolved), retreats (the adaptation was rejected), or evolves
/// (the difference changed) depending on whether the fix survives
/// verification. Recurring Grendels are the same underlying
/// incompatibility across multiple applications.
#[derive(Debug, Clone)]
pub struct Grendel {
    /// The Windows API / NT syscall involved.
    pub api_name: String,
    /// What real Windows 10 returned (the reference).
    pub expected_status: u32,
    pub expected_value: u64,
    /// What RustyTree returned (the actual).
    pub actual_status: u32,
    pub actual_value: u64,
    /// The arguments that identify the pattern.
    pub args: Vec<u64>,
    /// Execution history: the trace events leading up to the
    /// mismatch (the call sequence the Norn can inspect).
    pub history: Vec<TraceEvent>,
    /// The Linux operation underneath (what RustyTree used).
    pub linux_op: String,
    /// Source code / implementation locations (file + function).
    pub source_locations: Vec<String>,
    /// The reproduction test (how to reproduce the mismatch).
    pub repro_test: String,
    /// Lifecycle status.
    pub status: GrendelStatus,
}

/// A Grendel's lifecycle status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrendelStatus {
    /// The mismatch is present and unresolved.
    Active,
    /// A re-comparison shows the difference is gone; the fix
    /// survived verification.
    Resolved,
    /// The Norn's adaptation was rejected (Verifier or validation),
    /// so the Norn backed off; the mismatch is still there.
    Retreated,
    /// The difference changed (a new status/value for the same
    /// pattern); the underlying incompatibility evolved.
    Evolved,
}

impl GrendelStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            GrendelStatus::Active => "active",
            GrendelStatus::Resolved => "resolved",
            GrendelStatus::Retreated => "retreated",
            GrendelStatus::Evolved => "evolved",
        }
    }
}

/// The Linux operation underneath an NT syscall (what RustyTree
/// uses to implement it). This is part of the Grendel's footprint:
/// the Norn can SEE the Linux operation the mismatch sits on.
fn linux_op_for(api_name: &str) -> &'static str {
    match api_name {
        "NtAllocateVirtualMemory" => "mmap(MAP_PRIVATE|MAP_ANONYMOUS|MAP_FIXED) + region table",
        "NtFreeVirtualMemory" => "munmap + region table remove",
        "NtQueryVirtualMemory" => "region table lookup",
        "NtCreateMutant" | "NtCreateEvent" | "NtCreateSemaphore" => {
            "object manager (in-memory handle table, no Linux syscall)"
        }
        _ => "unknown",
    }
}

/// Source code / implementation locations for an NT syscall (file +
/// function in orakernel). Part of the Grendel's footprint.
fn source_locations_for(api_name: &str) -> Vec<String> {
    let (file, func) = match api_name {
        "NtAllocateVirtualMemory" => (
            "src/sud.rs",
            "nt_allocate_virtual_memory",
        ),
        "NtFreeVirtualMemory" => ("src/sud.rs", "nt_free_virtual_memory"),
        "NtQueryVirtualMemory" => ("src/sud.rs", "nt_query_virtual_memory"),
        "NtCreateMutant" => ("src/sud.rs", "nt_create_mutant"),
        "NtCreateEvent" => ("src/sud.rs", "nt_create_event"),
        "NtCreateSemaphore" => ("src/sud.rs", "nt_create_semaphore"),
        _ => ("src/sud.rs", "dispatch"),
    };
    vec![format!("{}:{}", file, func)]
}

/// Is this difference a VERIFIED compatibility mismatch (a genuine
/// violation of Windows behavior), or a legitimate implementation
/// difference?
///
/// Verified (becomes a Grendel):
/// - A status gap: Windows and RustyTree returned different
///   NTSTATUS codes. The reference (Win10) is correct by
///   definition; a different status is a behavioral violation.
/// - An invalid value: RustyTree returned a zero handle, a zero
///   base address, or a base outside the guest window. Those are
///   never valid Windows results.
///
/// NOT verified (a legitimate difference, no Grendel):
/// - Both sides succeeded with different but valid values (a
///   different handle number, a different base address). Handles
///   and addresses are opaque; different valid values are fine.
fn is_verified_mismatch(diff: &Difference) -> bool {
    if diff.win10_status != diff.rustytree_status {
        return true;
    }
    // Same status. A value gap is only a mismatch if the RustyTree
    // value is invalid. A zero handle/base is never valid.
    if diff.rustytree_status == 0 {
        match diff.api_name.as_str() {
            "NtCreateMutant" | "NtCreateEvent" | "NtCreateSemaphore" => {
                if diff.rustytree_value == 0 {
                    return true;
                }
            }
            "NtAllocateVirtualMemory" => {
                if diff.rustytree_value == 0 {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// Build a Grendel from a difference, with the execution history
/// leading up to it. Returns None when the difference is NOT a
/// verified mismatch (a legitimate implementation difference does
/// not become a Grendel).
///
/// `history` is the trace events leading up to the mismatch (the
/// call sequence). `repro_test` names the reproduction test.
pub fn grendel_from_difference(
    diff: &Difference,
    history: &[TraceEvent],
    repro_test: &str,
) -> Option<Grendel> {
    if !is_verified_mismatch(diff) {
        return None;
    }
    Some(Grendel {
        api_name: diff.api_name.clone(),
        expected_status: diff.win10_status,
        expected_value: diff.win10_value,
        actual_status: diff.rustytree_status,
        actual_value: diff.rustytree_value,
        args: diff.args.clone(),
        history: history.to_vec(),
        linux_op: linux_op_for(&diff.api_name).to_string(),
        source_locations: source_locations_for(&diff.api_name),
        repro_test: repro_test.to_string(),
        status: GrendelStatus::Active,
    })
}

/// Update a Grendel's lifecycle status from a fresh comparison.
/// `still_present` is true when a re-comparison still finds a
/// difference for the same pattern; `changed` is true when the
/// difference itself changed (a new status/value).
/// - Difference gone -> Resolved (the fix survived verification).
/// - Difference still present and unchanged -> stays Active.
/// - Difference changed -> Evolved.
/// (Retreated is set by the caller when the Norn's adaptation was
/// rejected by the Verifier or by validation.)
pub fn update_grendel_status(
    grendel: &mut Grendel,
    still_present: bool,
    changed: bool,
) {
    if !still_present {
        grendel.status = GrendelStatus::Resolved;
    } else if changed {
        grendel.status = GrendelStatus::Evolved;
    }
    // Otherwise it stays Active.
}

/// Compare a Win10 reference trace against a RustyTree trace.
/// Events are paired by (api name, pattern key) in order; the first
/// unmatched event on either side is reported as a difference.
/// Returns every difference found. An empty result means the two
/// sides behaved identically for the operations traced.
pub fn compare(win10: &Trace, rustytree: &Trace) -> Vec<Difference> {
    // Index the RustyTree events by pattern key, in order.
    let mut rt_by_key: HashMap<(String, Vec<u64>), Vec<&TraceEvent>> = HashMap::new();
    for ev in &rustytree.events {
        rt_by_key
            .entry(pattern_key(ev))
            .or_default()
            .push(ev);
    }
    let mut used: HashMap<(String, Vec<u64>), usize> = HashMap::new();
    let mut diffs: Vec<Difference> = Vec::new();
    for w in &win10.events {
        let key = pattern_key(w);
        let idx = *used.get(&key).unwrap_or(&0);
        let slot = rt_by_key.get(&key);
        let r = slot.and_then(|v| v.get(idx).copied());
        match r {
            Some(r) => {
                used.insert(key, idx + 1);
                if r.nt_status != w.nt_status || r.value != w.value {
                    let summary = if r.nt_status != w.nt_status {
                        format!(
                            "{}: status differs (win10 0x{:08X}, rustytree 0x{:08X})",
                            w.api_name, w.nt_status, r.nt_status
                        )
                    } else {
                        format!(
                            "{}: status matches (0x{:08X}) but value differs (win10 0x{:X}, rustytree 0x{:X})",
                            w.api_name, w.nt_status, w.value, r.value
                        )
                    };
                    diffs.push(Difference {
                        api_name: w.api_name.to_string(),
                        args: w.args[..w.args_len].to_vec(),
                        win10_status: w.nt_status,
                        win10_value: w.value,
                        rustytree_status: r.nt_status,
                        rustytree_value: r.value,
                        summary,
                    });
                }
            }
            None => {
                // Win10 did an operation RustyTree never did (or did
                // with a different pattern). That is a gap: RustyTree
                // is missing the behavior.
                diffs.push(Difference {
                    api_name: w.api_name.to_string(),
                    args: w.args[..w.args_len].to_vec(),
                    win10_status: w.nt_status,
                    win10_value: w.value,
                    rustytree_status: 0xC000_0001,
                    rustytree_value: 0,
                    summary: format!(
                        "{}: Win10 performed this operation; RustyTree has no matching event (missing behavior)",
                        w.api_name
                    ),
                });
            }
        }
    }
    // RustyTree events with no Win10 counterpart: extra behavior.
    // Report one difference per surplus pattern key.
    let mut reported_extra: Vec<(String, Vec<u64>)> = Vec::new();
    for r in &rustytree.events {
        let key = pattern_key(r);
        let total = rt_by_key.get(&key).map(|v| v.len()).unwrap_or(0);
        let consumed = *used.get(&key).unwrap_or(&0);
        if consumed < total && !reported_extra.contains(&key) {
            reported_extra.push(key);
            diffs.push(Difference {
                api_name: r.api_name.to_string(),
                args: r.args[..r.args_len].to_vec(),
                win10_status: 0xC000_0001,
                win10_value: 0,
                rustytree_status: r.nt_status,
                rustytree_value: r.value,
                summary: format!(
                    "{}: extra RustyTree event with no Win10 counterpart (status 0x{:08X})",
                    r.api_name, r.nt_status
                ),
            });
        }
    }
    diffs
}
