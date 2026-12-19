//! Donor-pattern checkpoint / gate / merge / WAL building blocks.
//!
//! Original Rust written for RustyTree. No donor code is copied; only
//! well-known *patterns* are adapted, each credited to its source:
//!
//! - CRIU (GPL) — pattern only: freeze every participant first, then dump,
//!   then restore; never dump a moving target.
//! - DMTCP (LGPL) — pattern only: cooperative clients acknowledge a
//!   checkpoint epoch, and a quorum of acks gates progress; abort rolls
//!   the whole group back instead of leaving a half-checkpoint.
//! - Microsoft Drawbridge (documentation only): a picoprocess runs a
//!   library OS and reaches the host only through a narrow, closed set of
//!   downcalls. Adapted here as a deny-by-default downcall gate.
//! - ReaFuse (MIT) — workflow pattern only: fuse small pieces behind a
//!   validator that refuses conflicting capability claims instead of
//!   silently picking a winner.
//! - SQLite WAL (public domain) — pattern only: append-only log records
//!   with sequence numbers and checksums; replay stops at a torn tail,
//!   and a transition is logged *before* its side effect happens.
//!
//! Relevance to RustyTree: the authority translator will eventually need
//! to checkpoint/restore session state, gate host downcalls from a
//! picoprocess-shaped guest, merge capability cards from donor modules,
//! and survive a crash mid-transition. These are the std-only cores of
//! those four jobs, deliberately not wired into `lib.rs` yet.
//!
//! Honesty rule carried through the module: state we cannot capture
//! (GPU device state) is refused loudly, never silently dropped or
//! zero-filled.

#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

// =====================================================================
// WAL-style transition log (SQLite WAL pattern)
// =====================================================================

/// Kinds of state transition that must hit the log before they happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TransitionKind {
    CheckpointRequested,
    ClientFreezeAcked,
    FreezeQuorumReached,
    DumpStarted,
    DumpCompleted,
    RestoreStarted,
    ClientRestoreAcked,
    RestoreQuorumReached,
    AbortRequested,
    RolledBack,
    CheckpointRefused,
    DumpDiscarded,
}

impl TransitionKind {
    pub fn code(self) -> u8 {
        match self {
            TransitionKind::CheckpointRequested => 1,
            TransitionKind::ClientFreezeAcked => 2,
            TransitionKind::FreezeQuorumReached => 3,
            TransitionKind::DumpStarted => 4,
            TransitionKind::DumpCompleted => 5,
            TransitionKind::RestoreStarted => 6,
            TransitionKind::ClientRestoreAcked => 7,
            TransitionKind::RestoreQuorumReached => 8,
            TransitionKind::AbortRequested => 9,
            TransitionKind::RolledBack => 10,
            TransitionKind::CheckpointRefused => 11,
            TransitionKind::DumpDiscarded => 12,
        }
    }

    pub fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            1 => TransitionKind::CheckpointRequested,
            2 => TransitionKind::ClientFreezeAcked,
            3 => TransitionKind::FreezeQuorumReached,
            4 => TransitionKind::DumpStarted,
            5 => TransitionKind::DumpCompleted,
            6 => TransitionKind::RestoreStarted,
            7 => TransitionKind::ClientRestoreAcked,
            8 => TransitionKind::RestoreQuorumReached,
            9 => TransitionKind::AbortRequested,
            10 => TransitionKind::RolledBack,
            11 => TransitionKind::CheckpointRefused,
            12 => TransitionKind::DumpDiscarded,
            _ => return None,
        })
    }
}

/// One durable transition record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRecord {
    pub seq: u64,
    pub kind: TransitionKind,
    pub subject: String,
    pub checksum: u64,
}

/// FNV-1a over the record's identity fields. Deterministic across runs
/// and platforms, which is all a torn-write detector needs here.
fn record_checksum(seq: u64, kind: TransitionKind, subject: &str) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = OFFSET;
    let mut mix = |byte: u8| {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(PRIME);
    };
    for byte in seq.to_le_bytes() {
        mix(byte);
    }
    mix(kind.code());
    mix(0xff); // domain separator between header and subject
    for byte in subject.as_bytes() {
        mix(*byte);
    }
    hash
}

impl LogRecord {
    fn new(seq: u64, kind: TransitionKind, subject: String) -> Self {
        let checksum = record_checksum(seq, kind, &subject);
        LogRecord {
            seq,
            kind,
            subject,
            checksum,
        }
    }

    pub fn checksum_valid(&self) -> bool {
        self.checksum == record_checksum(self.seq, self.kind, &self.subject)
    }

    /// Frame layout: `[len: u32 LE][seq: u64 LE][kind: u8]
    /// [subject_len: u16 LE][subject][checksum: u64 LE]`, where `len`
    /// counts everything after itself. A crash mid-append therefore
    /// leaves either a short frame or a bad checksum — both detectable.
    fn encode(&self, out: &mut Vec<u8>) {
        let subject = self.subject.as_bytes();
        let payload_len = 8 + 1 + 2 + subject.len() + 8;
        out.extend_from_slice(&(payload_len as u32).to_le_bytes());
        out.extend_from_slice(&self.seq.to_le_bytes());
        out.push(self.kind.code());
        out.extend_from_slice(&(subject.len() as u16).to_le_bytes());
        out.extend_from_slice(subject);
        out.extend_from_slice(&self.checksum.to_le_bytes());
    }
}

/// Proof that a transition was logged. Fields are private and the only
/// constructor is [`TransitionLog::append`], so code that demands a
/// `LoggedTransition` cannot perform the side effect first and log
/// later — the type makes transition-before-side-effect structural.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoggedTransition {
    seq: u64,
    kind: TransitionKind,
}

impl LoggedTransition {
    pub fn seq(&self) -> u64 {
        self.seq
    }
    pub fn kind(&self) -> TransitionKind {
        self.kind
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WalError {
    /// A side effect was attempted without its transition in the log.
    MissingTransition {
        kind: TransitionKind,
        subject: String,
    },
}

impl fmt::Display for WalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WalError::MissingTransition { kind, subject } => {
                write!(f, "transition {kind:?} for '{subject}' is not in the log")
            }
        }
    }
}
impl std::error::Error for WalError {}

/// Why replay stopped before consuming the whole byte stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayStop {
    /// Final frame is incomplete (crash mid-append). Everything before
    /// it is trustworthy; the partial frame is discarded.
    TornTail { offset: usize, remaining: usize },
    /// A complete-looking frame failed its checksum: stop, do not skip.
    BadChecksum { seq: u64, offset: usize },
    /// Sequence jumped: records are missing, later ones cannot be
    /// trusted to describe a continuous history.
    SeqGap { expected: u64, found: u64 },
    /// Frame bytes do not parse (bad kind code, bad UTF-8, bad lengths).
    Malformed { offset: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayOutcome {
    pub records: Vec<LogRecord>,
    pub bytes_consumed: usize,
    /// `None` means the whole stream replayed cleanly.
    pub stopped: Option<ReplayStop>,
}

impl ReplayOutcome {
    pub fn is_clean(&self) -> bool {
        self.stopped.is_none()
    }
}

/// Append-only transition log with monotonic sequence numbers.
#[derive(Debug, Clone, Default)]
pub struct TransitionLog {
    records: Vec<LogRecord>,
    next_seq: u64,
}

impl TransitionLog {
    pub fn new() -> Self {
        TransitionLog {
            records: Vec::new(),
            next_seq: 1,
        }
    }

    /// Rebuild a log from replayed records (crash recovery). Sequence
    /// numbers continue after the last recovered record, never reuse.
    pub fn from_replay(outcome: ReplayOutcome) -> Self {
        let next_seq = outcome.records.last().map(|r| r.seq + 1).unwrap_or(1);
        TransitionLog {
            records: outcome.records,
            next_seq,
        }
    }

    /// Append a transition *before* performing its side effect and
    /// return the token proving it is durable in the log.
    pub fn append(
        &mut self,
        kind: TransitionKind,
        subject: impl Into<String>,
    ) -> LoggedTransition {
        let seq = self.next_seq;
        self.next_seq += 1;
        self.records.push(LogRecord::new(seq, kind, subject.into()));
        LoggedTransition { seq, kind }
    }

    pub fn records(&self) -> &[LogRecord] {
        &self.records
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn contains(&self, kind: TransitionKind, subject: &str) -> bool {
        self.records
            .iter()
            .any(|r| r.kind == kind && r.subject == subject)
    }

    /// Transition-before-side-effect check: the named transition must
    /// already be in the log, otherwise the side effect must not run.
    pub fn require(&self, kind: TransitionKind, subject: &str) -> Result<u64, WalError> {
        self.records
            .iter()
            .find(|r| r.kind == kind && r.subject == subject)
            .map(|r| r.seq)
            .ok_or_else(|| WalError::MissingTransition {
                kind,
                subject: subject.to_string(),
            })
    }

    /// Verify a token really came from this log (right seq, right kind,
    /// checksum intact).
    pub fn verify_token(&self, token: &LoggedTransition) -> bool {
        self.records.iter().any(|r| {
            r.seq == token.seq && r.kind == token.kind && r.checksum_valid()
        })
    }

    pub fn encode_all(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for record in &self.records {
            record.encode(&mut out);
        }
        out
    }

    /// Replay framed bytes. Stops at the first torn/corrupt/gapped
    /// frame and returns everything trustworthy before it.
    pub fn replay(bytes: &[u8]) -> ReplayOutcome {
        let mut records: Vec<LogRecord> = Vec::new();
        let mut offset = 0usize;
        let mut expected_seq: Option<u64> = None;

        while offset < bytes.len() {
            let remaining = bytes.len() - offset;
            if remaining < 4 {
                return ReplayOutcome {
                    records,
                    bytes_consumed: offset,
                    stopped: Some(ReplayStop::TornTail { offset, remaining }),
                };
            }
            let payload_len =
                u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
            if payload_len < 8 + 1 + 2 + 8 || payload_len > (1 << 20) {
                return ReplayOutcome {
                    records,
                    bytes_consumed: offset,
                    stopped: Some(ReplayStop::Malformed { offset }),
                };
            }
            if remaining - 4 < payload_len {
                return ReplayOutcome {
                    records,
                    bytes_consumed: offset,
                    stopped: Some(ReplayStop::TornTail { offset, remaining }),
                };
            }
            let payload = &bytes[offset + 4..offset + 4 + payload_len];
            let seq = u64::from_le_bytes(payload[0..8].try_into().unwrap());
            let kind = match TransitionKind::from_code(payload[8]) {
                Some(kind) => kind,
                None => {
                    return ReplayOutcome {
                        records,
                        bytes_consumed: offset,
                        stopped: Some(ReplayStop::Malformed { offset }),
                    }
                }
            };
            let subject_len =
                u16::from_le_bytes(payload[9..11].try_into().unwrap()) as usize;
            if payload_len != 8 + 1 + 2 + subject_len + 8 {
                return ReplayOutcome {
                    records,
                    bytes_consumed: offset,
                    stopped: Some(ReplayStop::Malformed { offset }),
                };
            }
            let subject = match std::str::from_utf8(&payload[11..11 + subject_len]) {
                Ok(s) => s.to_string(),
                Err(_) => {
                    return ReplayOutcome {
                        records,
                        bytes_consumed: offset,
                        stopped: Some(ReplayStop::Malformed { offset }),
                    }
                }
            };
            let checksum = u64::from_le_bytes(
                payload[11 + subject_len..11 + subject_len + 8]
                    .try_into()
                    .unwrap(),
            );
            let record = LogRecord {
                seq,
                kind,
                subject,
                checksum,
            };
            if !record.checksum_valid() {
                return ReplayOutcome {
                    records,
                    bytes_consumed: offset,
                    stopped: Some(ReplayStop::BadChecksum { seq, offset }),
                };
            }
            if let Some(expected) = expected_seq {
                if seq != expected {
                    return ReplayOutcome {
                        records,
                        bytes_consumed: offset,
                        stopped: Some(ReplayStop::SeqGap {
                            expected,
                            found: seq,
                        }),
                    };
                }
            }
            expected_seq = Some(seq + 1);
            records.push(record);
            offset += 4 + payload_len;
        }

        ReplayOutcome {
            records,
            bytes_consumed: offset,
            stopped: None,
        }
    }
}

// =====================================================================
// Checkpoint coordinator (CRIU freeze/dump/restore + DMTCP ack quorum)
// =====================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckpointState {
    Idle,
    Freezing,
    Frozen,
    Dumping,
    Dumped,
    Restoring,
    Restored,
}

impl CheckpointState {
    pub fn name(self) -> &'static str {
        match self {
            CheckpointState::Idle => "idle",
            CheckpointState::Freezing => "freezing",
            CheckpointState::Frozen => "frozen",
            CheckpointState::Dumping => "dumping",
            CheckpointState::Dumped => "dumped",
            CheckpointState::Restoring => "restoring",
            CheckpointState::Restored => "restored",
        }
    }
}

/// How many cooperative clients must ack before a phase completes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quorum {
    All,
    Majority,
    AtLeast(usize),
}

impl Quorum {
    pub fn required(self, total: usize) -> Result<usize, CoordError> {
        if total == 0 {
            return Err(CoordError::NoClients);
        }
        match self {
            Quorum::All => Ok(total),
            Quorum::Majority => Ok(total / 2 + 1),
            Quorum::AtLeast(n) => {
                if n == 0 || n > total {
                    Err(CoordError::InvalidQuorum {
                        required: n,
                        total,
                    })
                } else {
                    Ok(n)
                }
            }
        }
    }
}

/// Classes of state a checkpoint may claim to capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StateClass {
    CpuRegisters,
    MemoryPages,
    FileDescriptors,
    GpuDeviceState,
    NetworkSockets,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointRequest {
    pub checkpoint_id: String,
    pub state_classes: Vec<StateClass>,
    /// Whether the dump path can *actually* capture GPU device state.
    /// False is the honest default on this stack today.
    pub gpu_state_capturable: bool,
}

impl CheckpointRequest {
    pub fn cpu_only(checkpoint_id: impl Into<String>) -> Self {
        CheckpointRequest {
            checkpoint_id: checkpoint_id.into(),
            state_classes: vec![
                StateClass::CpuRegisters,
                StateClass::MemoryPages,
                StateClass::FileDescriptors,
            ],
            gpu_state_capturable: false,
        }
    }

    pub fn with_gpu(checkpoint_id: impl Into<String>, gpu_state_capturable: bool) -> Self {
        let mut req = Self::cpu_only(checkpoint_id);
        req.state_classes.push(StateClass::GpuDeviceState);
        req.gpu_state_capturable = gpu_state_capturable;
        req
    }

    pub fn includes_gpu_state(&self) -> bool {
        self.state_classes.contains(&StateClass::GpuDeviceState)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoordError {
    InvalidTransition {
        from: CheckpointState,
        attempted: &'static str,
    },
    UnknownClient(String),
    DuplicateClient(String),
    InvalidClientId,
    NoClients,
    InvalidQuorum {
        required: usize,
        total: usize,
    },
    EmptyCheckpointId,
    EmptyStateClasses,
    EmptyDump,
    /// Honest refusal: GPU state would be lost or faked. The
    /// coordinator stays exactly where it was; nothing half-starts.
    GpuStateNotCapturable {
        detail: String,
    },
}

impl fmt::Display for CoordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CoordError::InvalidTransition { from, attempted } => {
                write!(f, "cannot {attempted} from state {}", from.name())
            }
            CoordError::UnknownClient(id) => write!(f, "unknown client '{id}'"),
            CoordError::DuplicateClient(id) => write!(f, "duplicate client '{id}'"),
            CoordError::InvalidClientId => write!(f, "client id must not be empty"),
            CoordError::NoClients => write!(f, "no cooperative clients registered"),
            CoordError::InvalidQuorum { required, total } => {
                write!(f, "quorum {required} invalid for {total} clients")
            }
            CoordError::EmptyCheckpointId => write!(f, "checkpoint id must not be empty"),
            CoordError::EmptyStateClasses => {
                write!(f, "checkpoint claims no state classes")
            }
            CoordError::EmptyDump => write!(f, "dump produced zero bytes"),
            CoordError::GpuStateNotCapturable { detail } => {
                write!(f, "refusing checkpoint: {detail}")
            }
        }
    }
}
impl std::error::Error for CoordError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AckOutcome {
    pub acked: usize,
    pub required: usize,
    pub quorum_reached: bool,
    /// True when this client had already acked; duplicates never
    /// double-count toward quorum.
    pub duplicate: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RollbackOutcome {
    pub from: CheckpointState,
    pub to: CheckpointState,
    pub discarded_partial_dump: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DumpManifest {
    pub checkpoint_id: String,
    pub payload_len: u64,
    pub client_count: usize,
    pub state_classes: Vec<StateClass>,
}

#[derive(Debug, Clone)]
struct Client {
    has_gpu_state: bool,
}

/// Freeze -> dump -> restore coordinator over cooperative clients.
///
/// Every state change is appended to the internal [`TransitionLog`]
/// before the state field moves (transition-before-side-effect).
#[derive(Debug)]
pub struct CheckpointCoordinator {
    state: CheckpointState,
    quorum: Quorum,
    clients: BTreeMap<String, Client>,
    freeze_acks: BTreeSet<String>,
    restore_acks: BTreeSet<String>,
    current_id: Option<String>,
    manifest: Option<DumpManifest>,
    log: TransitionLog,
    cycles_completed: u64,
    refusals: u64,
    aborts: u64,
}

impl CheckpointCoordinator {
    pub fn new(quorum: Quorum) -> Self {
        CheckpointCoordinator {
            state: CheckpointState::Idle,
            quorum,
            clients: BTreeMap::new(),
            freeze_acks: BTreeSet::new(),
            restore_acks: BTreeSet::new(),
            current_id: None,
            manifest: None,
            log: TransitionLog::new(),
            cycles_completed: 0,
            refusals: 0,
            aborts: 0,
        }
    }

    pub fn state(&self) -> CheckpointState {
        self.state
    }

    pub fn log(&self) -> &TransitionLog {
        &self.log
    }

    pub fn manifest(&self) -> Option<&DumpManifest> {
        self.manifest.as_ref()
    }

    pub fn cycles_completed(&self) -> u64 {
        self.cycles_completed
    }

    pub fn refusals(&self) -> u64 {
        self.refusals
    }

    pub fn aborts(&self) -> u64 {
        self.aborts
    }

    pub fn client_count(&self) -> usize {
        self.clients.len()
    }

    pub fn register_client(&mut self, id: &str) -> Result<(), CoordError> {
        self.register_client_inner(id, false)
    }

    /// Register a client that holds live GPU device state. Such a
    /// client makes any checkpoint that cannot capture GPU state an
    /// honest refusal, even if the request forgot to mention GPU.
    pub fn register_gpu_client(&mut self, id: &str) -> Result<(), CoordError> {
        self.register_client_inner(id, true)
    }

    fn register_client_inner(
        &mut self,
        id: &str,
        has_gpu_state: bool,
    ) -> Result<(), CoordError> {
        if id.trim().is_empty() {
            return Err(CoordError::InvalidClientId);
        }
        if self.clients.contains_key(id) {
            return Err(CoordError::DuplicateClient(id.to_string()));
        }
        self.clients.insert(id.to_string(), Client { has_gpu_state });
        Ok(())
    }

    fn required_acks(&self) -> Result<usize, CoordError> {
        self.quorum.required(self.clients.len())
    }

    /// Idle/Restored -> Freezing. Refuses, without moving, when GPU
    /// state is in scope but not capturable.
    pub fn begin_checkpoint(
        &mut self,
        request: CheckpointRequest,
    ) -> Result<(), CoordError> {
        if !matches!(
            self.state,
            CheckpointState::Idle | CheckpointState::Restored
        ) {
            return Err(CoordError::InvalidTransition {
                from: self.state,
                attempted: "begin checkpoint",
            });
        }
        if request.checkpoint_id.trim().is_empty() {
            return Err(CoordError::EmptyCheckpointId);
        }
        if request.state_classes.is_empty() {
            return Err(CoordError::EmptyStateClasses);
        }
        // Validate quorum shape before anything starts.
        self.required_acks()?;

        let gpu_client = self
            .clients
            .iter()
            .find(|(_, c)| c.has_gpu_state)
            .map(|(id, _)| id.clone());
        let refusal = if request.includes_gpu_state() && !request.gpu_state_capturable {
            Some(
                "request includes GPU device state but the dump path cannot capture it"
                    .to_string(),
            )
        } else if let Some(id) = gpu_client {
            if !request.includes_gpu_state() {
                Some(format!(
                    "client '{id}' holds GPU device state the request does not capture"
                ))
            } else if !request.gpu_state_capturable {
                Some(format!(
                    "client '{id}' holds GPU device state that is not capturable"
                ))
            } else {
                None
            }
        } else {
            None
        };
        if let Some(detail) = refusal {
            // The refusal itself is a logged transition; state does not move.
            self.log.append(
                TransitionKind::CheckpointRefused,
                request.checkpoint_id.clone(),
            );
            self.refusals += 1;
            return Err(CoordError::GpuStateNotCapturable { detail });
        }

        self.log.append(
            TransitionKind::CheckpointRequested,
            request.checkpoint_id.clone(),
        );
        self.freeze_acks.clear();
        self.restore_acks.clear();
        self.manifest = None;
        self.current_id = Some(request.checkpoint_id);
        self.state = CheckpointState::Freezing;
        Ok(())
    }

    /// Record one cooperative freeze ack; quorum flips Freezing->Frozen.
    pub fn ack_freeze(&mut self, client_id: &str) -> Result<AckOutcome, CoordError> {
        if self.state != CheckpointState::Freezing {
            return Err(CoordError::InvalidTransition {
                from: self.state,
                attempted: "ack freeze",
            });
        }
        if !self.clients.contains_key(client_id) {
            return Err(CoordError::UnknownClient(client_id.to_string()));
        }
        let required = self.required_acks()?;
        if self.freeze_acks.contains(client_id) {
            return Ok(AckOutcome {
                acked: self.freeze_acks.len(),
                required,
                quorum_reached: false,
                duplicate: true,
            });
        }
        self.log
            .append(TransitionKind::ClientFreezeAcked, client_id.to_string());
        self.freeze_acks.insert(client_id.to_string());
        let acked = self.freeze_acks.len();
        let quorum_reached = acked >= required;
        if quorum_reached {
            let id = self.current_id.clone().unwrap_or_default();
            self.log.append(TransitionKind::FreezeQuorumReached, id);
            self.state = CheckpointState::Frozen;
        }
        Ok(AckOutcome {
            acked,
            required,
            quorum_reached,
            duplicate: false,
        })
    }

    pub fn missing_freeze_acks(&self) -> Vec<String> {
        self.clients
            .keys()
            .filter(|id| !self.freeze_acks.contains(*id))
            .cloned()
            .collect()
    }

    pub fn missing_restore_acks(&self) -> Vec<String> {
        self.clients
            .keys()
            .filter(|id| !self.restore_acks.contains(*id))
            .cloned()
            .collect()
    }

    /// Frozen -> Dumping. Dumping a not-yet-frozen group is the CRIU
    /// failure mode this gate exists to prevent.
    pub fn begin_dump(&mut self) -> Result<(), CoordError> {
        if self.state != CheckpointState::Frozen {
            return Err(CoordError::InvalidTransition {
                from: self.state,
                attempted: "begin dump",
            });
        }
        let id = self.current_id.clone().unwrap_or_default();
        // Transition-before-side-effect: log must already hold the
        // freeze quorum before any dump side effect may run.
        self.log
            .require(TransitionKind::FreezeQuorumReached, &id)
            .expect("frozen state implies logged freeze quorum");
        self.log.append(TransitionKind::DumpStarted, id);
        self.state = CheckpointState::Dumping;
        Ok(())
    }

    /// Dumping -> Dumped, recording the manifest. A zero-byte dump is
    /// not a checkpoint; refuse it instead of blessing an empty image.
    pub fn complete_dump(
        &mut self,
        payload_len: u64,
        state_classes: Vec<StateClass>,
    ) -> Result<DumpManifest, CoordError> {
        if self.state != CheckpointState::Dumping {
            return Err(CoordError::InvalidTransition {
                from: self.state,
                attempted: "complete dump",
            });
        }
        if payload_len == 0 {
            return Err(CoordError::EmptyDump);
        }
        let id = self.current_id.clone().unwrap_or_default();
        self.log.append(TransitionKind::DumpCompleted, id.clone());
        let manifest = DumpManifest {
            checkpoint_id: id,
            payload_len,
            client_count: self.clients.len(),
            state_classes,
        };
        self.manifest = Some(manifest.clone());
        self.state = CheckpointState::Dumped;
        Ok(manifest)
    }

    /// Dumped -> Restoring.
    pub fn begin_restore(&mut self) -> Result<(), CoordError> {
        if self.state != CheckpointState::Dumped {
            return Err(CoordError::InvalidTransition {
                from: self.state,
                attempted: "begin restore",
            });
        }
        let id = self.current_id.clone().unwrap_or_default();
        self.log
            .require(TransitionKind::DumpCompleted, &id)
            .expect("dumped state implies logged dump completion");
        self.log.append(TransitionKind::RestoreStarted, id);
        self.restore_acks.clear();
        self.state = CheckpointState::Restoring;
        Ok(())
    }

    /// Record one cooperative restore ack; quorum flips to Restored
    /// and completes one full freeze->dump->restore cycle.
    pub fn ack_restore(&mut self, client_id: &str) -> Result<AckOutcome, CoordError> {
        if self.state != CheckpointState::Restoring {
            return Err(CoordError::InvalidTransition {
                from: self.state,
                attempted: "ack restore",
            });
        }
        if !self.clients.contains_key(client_id) {
            return Err(CoordError::UnknownClient(client_id.to_string()));
        }
        let required = self.required_acks()?;
        if self.restore_acks.contains(client_id) {
            return Ok(AckOutcome {
                acked: self.restore_acks.len(),
                required,
                quorum_reached: false,
                duplicate: true,
            });
        }
        self.log
            .append(TransitionKind::ClientRestoreAcked, client_id.to_string());
        self.restore_acks.insert(client_id.to_string());
        let acked = self.restore_acks.len();
        let quorum_reached = acked >= required;
        if quorum_reached {
            let id = self.current_id.clone().unwrap_or_default();
            self.log.append(TransitionKind::RestoreQuorumReached, id);
            self.state = CheckpointState::Restored;
            self.cycles_completed += 1;
        }
        Ok(AckOutcome {
            acked,
            required,
            quorum_reached,
            duplicate: false,
        })
    }

    /// Abort an in-flight phase and roll back:
    /// - Freezing/Frozen/Dumping -> Idle (originals keep running,
    ///   any partial dump is discarded).
    /// - Restoring -> Dumped (image is intact; restore may retry).
    pub fn abort(&mut self, reason: &str) -> Result<RollbackOutcome, CoordError> {
        let from = self.state;
        let (to, discarded_partial_dump) = match from {
            CheckpointState::Freezing | CheckpointState::Frozen => {
                (CheckpointState::Idle, false)
            }
            CheckpointState::Dumping => (CheckpointState::Idle, true),
            CheckpointState::Restoring => (CheckpointState::Dumped, false),
            CheckpointState::Idle
            | CheckpointState::Dumped
            | CheckpointState::Restored => {
                return Err(CoordError::InvalidTransition {
                    from,
                    attempted: "abort",
                })
            }
        };
        self.log
            .append(TransitionKind::AbortRequested, reason.to_string());
        self.log
            .append(TransitionKind::RolledBack, to.name().to_string());
        if discarded_partial_dump {
            self.manifest = None;
        }
        if to == CheckpointState::Idle {
            self.current_id = None;
            self.freeze_acks.clear();
        }
        self.restore_acks.clear();
        self.state = to;
        self.aborts += 1;
        Ok(RollbackOutcome {
            from,
            to,
            discarded_partial_dump,
        })
    }

    /// Freeze deadline expired without quorum: same rollback as abort,
    /// named for the timeout path so callers do not fake an ack.
    pub fn expire_freeze(&mut self) -> Result<RollbackOutcome, CoordError> {
        if self.state != CheckpointState::Freezing {
            return Err(CoordError::InvalidTransition {
                from: self.state,
                attempted: "expire freeze",
            });
        }
        self.abort("freeze quorum deadline expired")
    }

    /// Dumped/Restored -> Idle, dropping the retained image.
    pub fn discard_dump(&mut self) -> Result<(), CoordError> {
        if !matches!(
            self.state,
            CheckpointState::Dumped | CheckpointState::Restored
        ) {
            return Err(CoordError::InvalidTransition {
                from: self.state,
                attempted: "discard dump",
            });
        }
        let id = self.current_id.clone().unwrap_or_default();
        self.log.append(TransitionKind::DumpDiscarded, id);
        self.manifest = None;
        self.current_id = None;
        self.freeze_acks.clear();
        self.restore_acks.clear();
        self.state = CheckpointState::Idle;
        Ok(())
    }
}

// =====================================================================
// Picoprocess downcall gate (Drawbridge pattern, documentation only)
// =====================================================================

/// The closed set of host downcalls a picoprocess library OS may make.
/// Anything outside this enum does not exist as far as the gate is
/// concerned — unknown raw codes are denied, never dispatched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Downcall {
    AllocateMemory,
    FreeMemory,
    MapSection,
    UnmapSection,
    ReadHostFile,
    WriteHostFile,
    QueryTime,
    WaitOnEvent,
    SignalEvent,
    ExitProcess,
}

impl Downcall {
    pub const ALL: [Downcall; 10] = [
        Downcall::AllocateMemory,
        Downcall::FreeMemory,
        Downcall::MapSection,
        Downcall::UnmapSection,
        Downcall::ReadHostFile,
        Downcall::WriteHostFile,
        Downcall::QueryTime,
        Downcall::WaitOnEvent,
        Downcall::SignalEvent,
        Downcall::ExitProcess,
    ];

    pub fn code(self) -> u32 {
        match self {
            Downcall::AllocateMemory => 1,
            Downcall::FreeMemory => 2,
            Downcall::MapSection => 3,
            Downcall::UnmapSection => 4,
            Downcall::ReadHostFile => 5,
            Downcall::WriteHostFile => 6,
            Downcall::QueryTime => 7,
            Downcall::WaitOnEvent => 8,
            Downcall::SignalEvent => 9,
            Downcall::ExitProcess => 10,
        }
    }

    pub fn from_code(code: u32) -> Option<Self> {
        Downcall::ALL.iter().copied().find(|d| d.code() == code)
    }

    pub fn name(self) -> &'static str {
        match self {
            Downcall::AllocateMemory => "AllocateMemory",
            Downcall::FreeMemory => "FreeMemory",
            Downcall::MapSection => "MapSection",
            Downcall::UnmapSection => "UnmapSection",
            Downcall::ReadHostFile => "ReadHostFile",
            Downcall::WriteHostFile => "WriteHostFile",
            Downcall::QueryTime => "QueryTime",
            Downcall::WaitOnEvent => "WaitOnEvent",
            Downcall::SignalEvent => "SignalEvent",
            Downcall::ExitProcess => "ExitProcess",
        }
    }

    /// Downcalls whose `size` argument must be non-zero and bounded.
    fn is_sized(self) -> bool {
        matches!(
            self,
            Downcall::AllocateMemory
                | Downcall::MapSection
                | Downcall::ReadHostFile
                | Downcall::WriteHostFile
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DowncallRequest {
    pub kind: Downcall,
    pub size: u64,
}

impl DowncallRequest {
    pub fn simple(kind: Downcall) -> Self {
        DowncallRequest { kind, size: 0 }
    }
    pub fn sized(kind: Downcall, size: u64) -> Self {
        DowncallRequest { kind, size }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DenyReason {
    NotAllowlisted,
    UnknownCode(u32),
    ZeroSize,
    ExceedsLimit { size: u64, limit: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Deny(DenyReason),
}

impl Decision {
    pub fn is_allow(self) -> bool {
        matches!(self, Decision::Allow)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    pub seq: u64,
    /// `None` when the raw code was outside the closed downcall set.
    pub kind: Option<Downcall>,
    pub raw_code: u32,
    pub decision: Decision,
}

/// Deny-by-default gate over the closed downcall set, with an audit
/// trail: every check, allowed or denied, is counted and recorded.
#[derive(Debug)]
pub struct DowncallGate {
    allowlist: BTreeSet<Downcall>,
    max_alloc_bytes: u64,
    allowed_count: u64,
    denied_count: u64,
    unknown_denied_count: u64,
    per_kind: BTreeMap<Downcall, (u64, u64)>, // (allowed, denied)
    audit: Vec<AuditEntry>,
    next_seq: u64,
}

impl Default for DowncallGate {
    fn default() -> Self {
        Self::new()
    }
}

impl DowncallGate {
    pub const DEFAULT_MAX_ALLOC_BYTES: u64 = 256 * 1024 * 1024;

    /// Empty allowlist: everything is denied until explicitly allowed.
    pub fn new() -> Self {
        DowncallGate {
            allowlist: BTreeSet::new(),
            max_alloc_bytes: Self::DEFAULT_MAX_ALLOC_BYTES,
            allowed_count: 0,
            denied_count: 0,
            unknown_denied_count: 0,
            per_kind: BTreeMap::new(),
            audit: Vec::new(),
            next_seq: 1,
        }
    }

    pub fn with_allowlist(kinds: impl IntoIterator<Item = Downcall>) -> Self {
        let mut gate = Self::new();
        gate.allowlist.extend(kinds);
        gate
    }

    pub fn set_max_alloc_bytes(&mut self, limit: u64) {
        self.max_alloc_bytes = limit;
    }

    /// Returns true if the allowlist changed.
    pub fn allow(&mut self, kind: Downcall) -> bool {
        self.allowlist.insert(kind)
    }

    /// Returns true if the allowlist changed.
    pub fn revoke(&mut self, kind: Downcall) -> bool {
        self.allowlist.remove(&kind)
    }

    /// Pure allowlist membership; does not touch the audit trail.
    pub fn is_allowlisted(&self, kind: Downcall) -> bool {
        self.allowlist.contains(&kind)
    }

    pub fn check(&mut self, request: DowncallRequest) -> Decision {
        let decision = if !self.allowlist.contains(&request.kind) {
            Decision::Deny(DenyReason::NotAllowlisted)
        } else if request.kind.is_sized() && request.size == 0 {
            Decision::Deny(DenyReason::ZeroSize)
        } else if request.kind == Downcall::AllocateMemory
            && request.size > self.max_alloc_bytes
        {
            Decision::Deny(DenyReason::ExceedsLimit {
                size: request.size,
                limit: self.max_alloc_bytes,
            })
        } else {
            Decision::Allow
        };
        self.record(Some(request.kind), request.kind.code(), decision);
        decision
    }

    /// Entry point for raw codes crossing the picoprocess boundary.
    /// Codes outside the closed set are denied and audited as unknown.
    pub fn check_raw(&mut self, raw_code: u32, size: u64) -> Decision {
        match Downcall::from_code(raw_code) {
            Some(kind) => self.check(DowncallRequest::sized(kind, size)),
            None => {
                let decision = Decision::Deny(DenyReason::UnknownCode(raw_code));
                self.unknown_denied_count += 1;
                self.record(None, raw_code, decision);
                decision
            }
        }
    }

    fn record(&mut self, kind: Option<Downcall>, raw_code: u32, decision: Decision) {
        match decision {
            Decision::Allow => self.allowed_count += 1,
            Decision::Deny(_) => self.denied_count += 1,
        }
        if let Some(kind) = kind {
            let entry = self.per_kind.entry(kind).or_insert((0, 0));
            match decision {
                Decision::Allow => entry.0 += 1,
                Decision::Deny(_) => entry.1 += 1,
            }
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        self.audit.push(AuditEntry {
            seq,
            kind,
            raw_code,
            decision,
        });
    }

    /// (allowed, denied) totals across every audited check.
    pub fn audit_counts(&self) -> (u64, u64) {
        (self.allowed_count, self.denied_count)
    }

    pub fn unknown_denied_count(&self) -> u64 {
        self.unknown_denied_count
    }

    /// (allowed, denied) for one downcall kind.
    pub fn counts_for(&self, kind: Downcall) -> (u64, u64) {
        self.per_kind.get(&kind).copied().unwrap_or((0, 0))
    }

    pub fn audit_log(&self) -> &[AuditEntry] {
        &self.audit
    }
}

// =====================================================================
// Capability-card merge validator (ReaFuse workflow pattern)
// =====================================================================

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum CapabilityValue {
    Bool(bool),
    Limit(u64),
    Mode(String),
}

impl CapabilityValue {
    pub fn describe(&self) -> String {
        match self {
            CapabilityValue::Bool(b) => b.to_string(),
            CapabilityValue::Limit(n) => n.to_string(),
            CapabilityValue::Mode(m) => m.clone(),
        }
    }
}

/// One donor module's declared capabilities. `exclusive` keys may be
/// claimed by only one owner in a merge; `conflicts_with` keys must
/// not be present in any other card being merged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityCard {
    pub owner: String,
    pub values: BTreeMap<String, CapabilityValue>,
    pub exclusive: BTreeSet<String>,
    pub conflicts_with: BTreeSet<String>,
}

impl CapabilityCard {
    pub fn new(owner: impl Into<String>) -> Self {
        CapabilityCard {
            owner: owner.into(),
            values: BTreeMap::new(),
            exclusive: BTreeSet::new(),
            conflicts_with: BTreeSet::new(),
        }
    }

    pub fn with(mut self, key: &str, value: CapabilityValue) -> Self {
        self.values.insert(key.to_string(), value);
        self
    }

    pub fn with_exclusive(mut self, key: &str, value: CapabilityValue) -> Self {
        self.values.insert(key.to_string(), value);
        self.exclusive.insert(key.to_string());
        self
    }

    pub fn conflicts_with(mut self, key: &str) -> Self {
        self.conflicts_with.insert(key.to_string());
        self
    }

    fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.owner.trim().is_empty() {
            problems.push("capability card owner must not be empty".to_string());
        }
        for key in self.values.keys() {
            if key.trim().is_empty() {
                problems.push(format!("card '{}' has an empty capability key", self.owner));
            }
        }
        for key in &self.exclusive {
            if !self.values.contains_key(key) {
                problems.push(format!(
                    "card '{}' marks '{key}' exclusive but does not provide it",
                    self.owner
                ));
            }
        }
        for key in &self.conflicts_with {
            if self.values.contains_key(key) {
                problems.push(format!(
                    "card '{}' both provides and conflicts with '{key}'",
                    self.owner
                ));
            }
        }
        problems
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum MergeConflict {
    ValueMismatch {
        key: String,
        left_owner: String,
        left_value: CapabilityValue,
        right_owner: String,
        right_value: CapabilityValue,
    },
    ExclusiveClaim {
        key: String,
        owners: Vec<String>,
    },
    DeclaredIncompatibility {
        key: String,
        declared_by: String,
        present_in: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeError {
    Validation(Vec<String>),
    /// Every conflict found, not just the first: a fusion that is
    /// wrong in three places should say so in one pass.
    Conflicts(Vec<MergeConflict>),
}

impl fmt::Display for MergeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MergeError::Validation(problems) => {
                write!(f, "invalid capability card(s): {}", problems.join("; "))
            }
            MergeError::Conflicts(conflicts) => {
                write!(f, "{} capability conflict(s)", conflicts.len())
            }
        }
    }
}
impl std::error::Error for MergeError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedCard {
    pub values: BTreeMap<String, CapabilityValue>,
    /// Which owner each surviving capability came from.
    pub provenance: BTreeMap<String, String>,
    pub owners: Vec<String>,
    pub exclusive: BTreeSet<String>,
}

/// Merge any number of capability cards, refusing on any conflict.
/// Same key + same value merges cleanly (deduplicated); same key +
/// different value, a double exclusive claim, or a declared
/// incompatibility each produce a named conflict.
pub fn merge_cards(cards: &[CapabilityCard]) -> Result<MergedCard, MergeError> {
    if cards.is_empty() {
        return Err(MergeError::Validation(vec![
            "no capability cards to merge".to_string(),
        ]));
    }
    let problems: Vec<String> = cards.iter().flat_map(|c| c.validate()).collect();
    if !problems.is_empty() {
        return Err(MergeError::Validation(problems));
    }

    let mut conflicts: Vec<MergeConflict> = Vec::new();

    // Value mismatches and exclusive double-claims, accumulated in
    // deterministic (BTree) key order.
    let mut seen: BTreeMap<String, (String, CapabilityValue)> = BTreeMap::new();
    let mut exclusive_owners: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut any_exclusive: BTreeSet<String> = BTreeSet::new();
    for card in cards {
        for key in &card.exclusive {
            any_exclusive.insert(key.clone());
        }
    }
    for card in cards {
        for (key, value) in &card.values {
            match seen.get(key) {
                None => {
                    seen.insert(key.clone(), (card.owner.clone(), value.clone()));
                }
                Some((owner, existing)) => {
                    if existing != value {
                        conflicts.push(MergeConflict::ValueMismatch {
                            key: key.clone(),
                            left_owner: owner.clone(),
                            left_value: existing.clone(),
                            right_owner: card.owner.clone(),
                            right_value: value.clone(),
                        });
                    }
                }
            }
            if any_exclusive.contains(key) {
                let owners = exclusive_owners.entry(key.clone()).or_default();
                if !owners.contains(&card.owner) {
                    owners.push(card.owner.clone());
                }
            }
        }
    }
    for (key, owners) in &exclusive_owners {
        if owners.len() > 1 {
            let mut owners = owners.clone();
            owners.sort();
            conflicts.push(MergeConflict::ExclusiveClaim {
                key: key.clone(),
                owners,
            });
        }
    }

    // Declared incompatibilities, checked pairwise.
    for card in cards {
        for key in &card.conflicts_with {
            for other in cards {
                if other.owner != card.owner && other.values.contains_key(key) {
                    conflicts.push(MergeConflict::DeclaredIncompatibility {
                        key: key.clone(),
                        declared_by: card.owner.clone(),
                        present_in: other.owner.clone(),
                    });
                }
            }
        }
    }

    if !conflicts.is_empty() {
        conflicts.sort();
        conflicts.dedup();
        return Err(MergeError::Conflicts(conflicts));
    }

    let mut values = BTreeMap::new();
    let mut provenance = BTreeMap::new();
    for (key, (owner, value)) in seen {
        values.insert(key.clone(), value);
        provenance.insert(key, owner);
    }
    let mut owners: Vec<String> = cards.iter().map(|c| c.owner.clone()).collect();
    owners.sort();
    owners.dedup();
    Ok(MergedCard {
        values,
        provenance,
        owners,
        exclusive: any_exclusive,
    })
}

/// Convenience two-card merge.
pub fn merge_two(
    a: &CapabilityCard,
    b: &CapabilityCard,
) -> Result<MergedCard, MergeError> {
    merge_cards(&[a.clone(), b.clone()])
}

// =====================================================================
// Tests
// =====================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn coordinator_with(quorum: Quorum, clients: &[&str]) -> CheckpointCoordinator {
        let mut coord = CheckpointCoordinator::new(quorum);
        for client in clients {
            coord.register_client(client).unwrap();
        }
        coord
    }

    fn run_full_cycle(coord: &mut CheckpointCoordinator, id: &str, clients: &[&str]) {
        coord
            .begin_checkpoint(CheckpointRequest::cpu_only(id))
            .unwrap();
        for client in clients {
            coord.ack_freeze(client).unwrap();
        }
        assert_eq!(coord.state(), CheckpointState::Frozen);
        coord.begin_dump().unwrap();
        coord
            .complete_dump(4096, vec![StateClass::MemoryPages])
            .unwrap();
        coord.begin_restore().unwrap();
        for client in clients {
            coord.ack_restore(client).unwrap();
        }
        assert_eq!(coord.state(), CheckpointState::Restored);
    }

    // ---- WAL transition log ----

    #[test]
    fn wal_append_assigns_monotonic_seq_from_one() {
        let mut log = TransitionLog::new();
        let a = log.append(TransitionKind::CheckpointRequested, "ck1");
        let b = log.append(TransitionKind::DumpStarted, "ck1");
        assert_eq!(a.seq(), 1);
        assert_eq!(b.seq(), 2);
        assert_eq!(log.len(), 2);
        assert!(log.records().iter().all(|r| r.checksum_valid()));
    }

    #[test]
    fn wal_encode_replay_roundtrip() {
        let mut log = TransitionLog::new();
        log.append(TransitionKind::CheckpointRequested, "ck1");
        log.append(TransitionKind::ClientFreezeAcked, "alpha");
        log.append(TransitionKind::FreezeQuorumReached, "ck1");
        let bytes = log.encode_all();
        let outcome = TransitionLog::replay(&bytes);
        assert!(outcome.is_clean());
        assert_eq!(outcome.bytes_consumed, bytes.len());
        assert_eq!(outcome.records, log.records());
    }

    #[test]
    fn wal_replay_empty_stream_is_clean() {
        let outcome = TransitionLog::replay(&[]);
        assert!(outcome.is_clean());
        assert!(outcome.records.is_empty());
    }

    #[test]
    fn wal_replay_stops_at_torn_tail() {
        let mut log = TransitionLog::new();
        log.append(TransitionKind::CheckpointRequested, "ck1");
        log.append(TransitionKind::DumpStarted, "ck1");
        log.append(TransitionKind::DumpCompleted, "ck1");
        let mut bytes = log.encode_all();
        bytes.truncate(bytes.len() - 3); // crash mid-append of last frame
        let outcome = TransitionLog::replay(&bytes);
        assert_eq!(outcome.records.len(), 2);
        assert!(matches!(
            outcome.stopped,
            Some(ReplayStop::TornTail { .. })
        ));
    }

    #[test]
    fn wal_replay_stops_at_partial_length_prefix() {
        let mut log = TransitionLog::new();
        log.append(TransitionKind::CheckpointRequested, "ck1");
        let mut bytes = log.encode_all();
        bytes.extend_from_slice(&[0x10, 0x00]); // half a length prefix
        let outcome = TransitionLog::replay(&bytes);
        assert_eq!(outcome.records.len(), 1);
        assert!(matches!(
            outcome.stopped,
            Some(ReplayStop::TornTail { remaining: 2, .. })
        ));
    }

    #[test]
    fn wal_replay_stops_at_bad_checksum_and_keeps_prior() {
        let mut log = TransitionLog::new();
        log.append(TransitionKind::CheckpointRequested, "ck1");
        log.append(TransitionKind::DumpStarted, "ck1");
        log.append(TransitionKind::DumpCompleted, "ck1");
        let mut bytes = log.encode_all();
        // Corrupt a subject byte inside the second frame: first frame is
        // 4 + 19 + 3 = 26 bytes; subject of frame 2 starts at 26+4+11.
        bytes[26 + 4 + 11] ^= 0x01; // stays ASCII, breaks the checksum
        let outcome = TransitionLog::replay(&bytes);
        assert_eq!(outcome.records.len(), 1);
        assert!(matches!(
            outcome.stopped,
            Some(ReplayStop::BadChecksum { seq: 2, .. })
        ));
    }

    #[test]
    fn wal_replay_stops_at_seq_gap() {
        let mut log = TransitionLog::new();
        log.append(TransitionKind::CheckpointRequested, "ck1");
        log.append(TransitionKind::DumpStarted, "ck1");
        log.append(TransitionKind::DumpCompleted, "ck1");
        let records = log.records().to_vec();
        // Re-frame records 1 and 3 only: seq jumps 1 -> 3.
        let mut bytes = Vec::new();
        records[0].encode(&mut bytes);
        records[2].encode(&mut bytes);
        let outcome = TransitionLog::replay(&bytes);
        assert_eq!(outcome.records.len(), 1);
        assert_eq!(
            outcome.stopped,
            Some(ReplayStop::SeqGap {
                expected: 2,
                found: 3
            })
        );
    }

    #[test]
    fn wal_replay_garbage_tail_is_not_trusted() {
        let mut log = TransitionLog::new();
        log.append(TransitionKind::CheckpointRequested, "ck1");
        let mut bytes = log.encode_all();
        bytes.extend_from_slice(&[0xff; 32]);
        let outcome = TransitionLog::replay(&bytes);
        assert_eq!(outcome.records.len(), 1);
        assert!(!outcome.is_clean());
    }

    #[test]
    fn wal_require_enforces_transition_before_side_effect() {
        let mut log = TransitionLog::new();
        assert_eq!(
            log.require(TransitionKind::DumpStarted, "ck1"),
            Err(WalError::MissingTransition {
                kind: TransitionKind::DumpStarted,
                subject: "ck1".to_string()
            })
        );
        let token = log.append(TransitionKind::DumpStarted, "ck1");
        assert_eq!(
            log.require(TransitionKind::DumpStarted, "ck1").unwrap(),
            token.seq()
        );
        assert!(log.verify_token(&token));
        // Wrong subject still missing.
        assert!(log.require(TransitionKind::DumpStarted, "other").is_err());
    }

    #[test]
    fn wal_from_replay_continues_sequence_without_reuse() {
        let mut log = TransitionLog::new();
        log.append(TransitionKind::CheckpointRequested, "ck1");
        log.append(TransitionKind::DumpStarted, "ck1");
        let outcome = TransitionLog::replay(&log.encode_all());
        let mut recovered = TransitionLog::from_replay(outcome);
        let token = recovered.append(TransitionKind::DumpCompleted, "ck1");
        assert_eq!(token.seq(), 3);
        assert!(TransitionLog::replay(&recovered.encode_all()).is_clean());
    }

    // ---- Checkpoint coordinator ----

    #[test]
    fn coord_happy_path_freeze_dump_restore() {
        let mut coord = coordinator_with(Quorum::All, &["a", "b"]);
        run_full_cycle(&mut coord, "ck1", &["a", "b"]);
        assert_eq!(coord.cycles_completed(), 1);
        let manifest = coord.manifest().unwrap();
        assert_eq!(manifest.checkpoint_id, "ck1");
        assert_eq!(manifest.payload_len, 4096);
        assert_eq!(manifest.client_count, 2);
    }

    #[test]
    fn coord_log_records_transitions_in_order() {
        let mut coord = coordinator_with(Quorum::All, &["a"]);
        run_full_cycle(&mut coord, "ck1", &["a"]);
        let kinds: Vec<TransitionKind> =
            coord.log().records().iter().map(|r| r.kind).collect();
        assert_eq!(
            kinds,
            vec![
                TransitionKind::CheckpointRequested,
                TransitionKind::ClientFreezeAcked,
                TransitionKind::FreezeQuorumReached,
                TransitionKind::DumpStarted,
                TransitionKind::DumpCompleted,
                TransitionKind::RestoreStarted,
                TransitionKind::ClientRestoreAcked,
                TransitionKind::RestoreQuorumReached,
            ]
        );
        // And the whole history replays cleanly from bytes.
        let outcome = TransitionLog::replay(&coord.log().encode_all());
        assert!(outcome.is_clean());
        assert_eq!(outcome.records.len(), kinds.len());
    }

    #[test]
    fn coord_dump_before_freeze_quorum_is_refused() {
        let mut coord = coordinator_with(Quorum::All, &["a", "b"]);
        coord
            .begin_checkpoint(CheckpointRequest::cpu_only("ck1"))
            .unwrap();
        coord.ack_freeze("a").unwrap();
        assert_eq!(coord.state(), CheckpointState::Freezing);
        assert!(matches!(
            coord.begin_dump(),
            Err(CoordError::InvalidTransition {
                from: CheckpointState::Freezing,
                ..
            })
        ));
    }

    #[test]
    fn coord_majority_quorum_needs_two_of_three() {
        let mut coord = coordinator_with(Quorum::Majority, &["a", "b", "c"]);
        coord
            .begin_checkpoint(CheckpointRequest::cpu_only("ck1"))
            .unwrap();
        let first = coord.ack_freeze("a").unwrap();
        assert_eq!(first.required, 2);
        assert!(!first.quorum_reached);
        let second = coord.ack_freeze("b").unwrap();
        assert!(second.quorum_reached);
        assert_eq!(coord.state(), CheckpointState::Frozen);
        assert_eq!(coord.missing_freeze_acks(), vec!["c".to_string()]);
    }

    #[test]
    fn coord_at_least_quorum() {
        let mut coord = coordinator_with(Quorum::AtLeast(1), &["a", "b", "c"]);
        coord
            .begin_checkpoint(CheckpointRequest::cpu_only("ck1"))
            .unwrap();
        assert!(coord.ack_freeze("c").unwrap().quorum_reached);
    }

    #[test]
    fn coord_invalid_quorum_rejected_at_begin() {
        let mut coord = coordinator_with(Quorum::AtLeast(5), &["a", "b"]);
        assert_eq!(
            coord.begin_checkpoint(CheckpointRequest::cpu_only("ck1")),
            Err(CoordError::InvalidQuorum {
                required: 5,
                total: 2
            })
        );
        assert_eq!(coord.state(), CheckpointState::Idle);

        let mut coord = coordinator_with(Quorum::AtLeast(0), &["a"]);
        assert!(matches!(
            coord.begin_checkpoint(CheckpointRequest::cpu_only("ck1")),
            Err(CoordError::InvalidQuorum { .. })
        ));
    }

    #[test]
    fn coord_no_clients_rejected() {
        let mut coord = CheckpointCoordinator::new(Quorum::All);
        assert_eq!(
            coord.begin_checkpoint(CheckpointRequest::cpu_only("ck1")),
            Err(CoordError::NoClients)
        );
    }

    #[test]
    fn coord_duplicate_ack_does_not_double_count() {
        let mut coord = coordinator_with(Quorum::All, &["a", "b"]);
        coord
            .begin_checkpoint(CheckpointRequest::cpu_only("ck1"))
            .unwrap();
        coord.ack_freeze("a").unwrap();
        let dup = coord.ack_freeze("a").unwrap();
        assert!(dup.duplicate);
        assert_eq!(dup.acked, 1);
        assert_eq!(coord.state(), CheckpointState::Freezing);
    }

    #[test]
    fn coord_unknown_client_ack_rejected() {
        let mut coord = coordinator_with(Quorum::All, &["a"]);
        coord
            .begin_checkpoint(CheckpointRequest::cpu_only("ck1"))
            .unwrap();
        assert_eq!(
            coord.ack_freeze("ghost"),
            Err(CoordError::UnknownClient("ghost".to_string()))
        );
    }

    #[test]
    fn coord_duplicate_registration_rejected() {
        let mut coord = coordinator_with(Quorum::All, &["a"]);
        assert_eq!(
            coord.register_client("a"),
            Err(CoordError::DuplicateClient("a".to_string()))
        );
        assert_eq!(coord.register_client("  "), Err(CoordError::InvalidClientId));
    }

    #[test]
    fn coord_gpu_request_not_capturable_is_honest_refusal() {
        let mut coord = coordinator_with(Quorum::All, &["a"]);
        let err = coord
            .begin_checkpoint(CheckpointRequest::with_gpu("ck1", false))
            .unwrap_err();
        assert!(matches!(err, CoordError::GpuStateNotCapturable { .. }));
        // Nothing half-started, refusal is on the record.
        assert_eq!(coord.state(), CheckpointState::Idle);
        assert_eq!(coord.refusals(), 1);
        assert!(coord
            .log()
            .contains(TransitionKind::CheckpointRefused, "ck1"));
        assert!(coord.manifest().is_none());
    }

    #[test]
    fn coord_gpu_client_blocks_cpu_only_request() {
        let mut coord = CheckpointCoordinator::new(Quorum::All);
        coord.register_gpu_client("gpu-app").unwrap();
        // Request forgot GPU entirely: still refused, not silently lossy.
        let err = coord
            .begin_checkpoint(CheckpointRequest::cpu_only("ck1"))
            .unwrap_err();
        assert!(matches!(err, CoordError::GpuStateNotCapturable { .. }));
        assert_eq!(coord.state(), CheckpointState::Idle);
    }

    #[test]
    fn coord_gpu_capturable_path_proceeds() {
        let mut coord = CheckpointCoordinator::new(Quorum::All);
        coord.register_gpu_client("gpu-app").unwrap();
        coord
            .begin_checkpoint(CheckpointRequest::with_gpu("ck1", true))
            .unwrap();
        assert_eq!(coord.state(), CheckpointState::Freezing);
    }

    #[test]
    fn coord_abort_during_freezing_rolls_back_to_idle() {
        let mut coord = coordinator_with(Quorum::All, &["a", "b"]);
        coord
            .begin_checkpoint(CheckpointRequest::cpu_only("ck1"))
            .unwrap();
        coord.ack_freeze("a").unwrap();
        let outcome = coord.abort("client b wedged").unwrap();
        assert_eq!(outcome.from, CheckpointState::Freezing);
        assert_eq!(outcome.to, CheckpointState::Idle);
        assert!(!outcome.discarded_partial_dump);
        assert_eq!(coord.aborts(), 1);
        // A fresh checkpoint can start after rollback.
        coord
            .begin_checkpoint(CheckpointRequest::cpu_only("ck2"))
            .unwrap();
    }

    #[test]
    fn coord_abort_during_dumping_discards_partial() {
        let mut coord = coordinator_with(Quorum::All, &["a"]);
        coord
            .begin_checkpoint(CheckpointRequest::cpu_only("ck1"))
            .unwrap();
        coord.ack_freeze("a").unwrap();
        coord.begin_dump().unwrap();
        let outcome = coord.abort("disk full").unwrap();
        assert_eq!(outcome.to, CheckpointState::Idle);
        assert!(outcome.discarded_partial_dump);
        assert!(coord.manifest().is_none());
    }

    #[test]
    fn coord_abort_during_restore_returns_to_dumped_and_retries() {
        let mut coord = coordinator_with(Quorum::All, &["a", "b"]);
        coord
            .begin_checkpoint(CheckpointRequest::cpu_only("ck1"))
            .unwrap();
        coord.ack_freeze("a").unwrap();
        coord.ack_freeze("b").unwrap();
        coord.begin_dump().unwrap();
        coord
            .complete_dump(1024, vec![StateClass::MemoryPages])
            .unwrap();
        coord.begin_restore().unwrap();
        coord.ack_restore("a").unwrap();
        let outcome = coord.abort("restore client died").unwrap();
        assert_eq!(outcome.to, CheckpointState::Dumped);
        assert!(coord.manifest().is_some());
        // Retry restore from the intact image.
        coord.begin_restore().unwrap();
        coord.ack_restore("a").unwrap();
        coord.ack_restore("b").unwrap();
        assert_eq!(coord.state(), CheckpointState::Restored);
        assert_eq!(coord.cycles_completed(), 1);
    }

    #[test]
    fn coord_abort_from_idle_is_invalid() {
        let mut coord = coordinator_with(Quorum::All, &["a"]);
        assert!(matches!(
            coord.abort("nothing running"),
            Err(CoordError::InvalidTransition { .. })
        ));
    }

    #[test]
    fn coord_expire_freeze_rolls_back() {
        let mut coord = coordinator_with(Quorum::All, &["a", "b"]);
        coord
            .begin_checkpoint(CheckpointRequest::cpu_only("ck1"))
            .unwrap();
        coord.ack_freeze("a").unwrap();
        let outcome = coord.expire_freeze().unwrap();
        assert_eq!(outcome.to, CheckpointState::Idle);
        assert_eq!(coord.missing_freeze_acks().len(), 2);
    }

    #[test]
    fn coord_empty_dump_refused() {
        let mut coord = coordinator_with(Quorum::All, &["a"]);
        coord
            .begin_checkpoint(CheckpointRequest::cpu_only("ck1"))
            .unwrap();
        coord.ack_freeze("a").unwrap();
        coord.begin_dump().unwrap();
        assert_eq!(
            coord.complete_dump(0, vec![StateClass::MemoryPages]),
            Err(CoordError::EmptyDump)
        );
        assert_eq!(coord.state(), CheckpointState::Dumping);
    }

    #[test]
    fn coord_invalid_transitions_across_states() {
        let mut coord = coordinator_with(Quorum::All, &["a"]);
        assert!(coord.ack_freeze("a").is_err());
        assert!(coord.begin_dump().is_err());
        assert!(coord.begin_restore().is_err());
        assert!(coord.ack_restore("a").is_err());
        coord
            .begin_checkpoint(CheckpointRequest::cpu_only("ck1"))
            .unwrap();
        // Second begin while freezing.
        assert!(coord
            .begin_checkpoint(CheckpointRequest::cpu_only("ck2"))
            .is_err());
        assert!(coord.begin_restore().is_err());
    }

    #[test]
    fn coord_empty_id_and_empty_classes_rejected() {
        let mut coord = coordinator_with(Quorum::All, &["a"]);
        assert_eq!(
            coord.begin_checkpoint(CheckpointRequest::cpu_only("")),
            Err(CoordError::EmptyCheckpointId)
        );
        let mut req = CheckpointRequest::cpu_only("ck1");
        req.state_classes.clear();
        assert_eq!(
            coord.begin_checkpoint(req),
            Err(CoordError::EmptyStateClasses)
        );
    }

    #[test]
    fn coord_discard_dump_returns_to_idle() {
        let mut coord = coordinator_with(Quorum::All, &["a"]);
        run_full_cycle(&mut coord, "ck1", &["a"]);
        coord.discard_dump().unwrap();
        assert_eq!(coord.state(), CheckpointState::Idle);
        assert!(coord.manifest().is_none());
    }

    #[test]
    fn coord_five_consecutive_cycles() {
        let clients = ["a", "b", "c"];
        let mut coord = coordinator_with(Quorum::Majority, &clients);
        for cycle in 1..=5 {
            // Majority quorum: first two acks complete each phase.
            coord
                .begin_checkpoint(CheckpointRequest::cpu_only(format!("ck{cycle}")))
                .unwrap();
            coord.ack_freeze("a").unwrap();
            coord.ack_freeze("b").unwrap();
            coord.begin_dump().unwrap();
            coord
                .complete_dump(2048 * cycle, vec![StateClass::MemoryPages])
                .unwrap();
            coord.begin_restore().unwrap();
            coord.ack_restore("a").unwrap();
            coord.ack_restore("c").unwrap();
            assert_eq!(coord.state(), CheckpointState::Restored);
            assert_eq!(coord.cycles_completed(), cycle);
        }
        // Log sequence stayed continuous across all five cycles.
        let seqs: Vec<u64> = coord.log().records().iter().map(|r| r.seq).collect();
        let expected: Vec<u64> = (1..=seqs.len() as u64).collect();
        assert_eq!(seqs, expected);
        assert!(TransitionLog::replay(&coord.log().encode_all()).is_clean());
    }

    // ---- Downcall gate ----

    #[test]
    fn gate_denies_everything_by_default() {
        let mut gate = DowncallGate::new();
        for kind in Downcall::ALL {
            let req = if kind.is_sized() {
                DowncallRequest::sized(kind, 4096)
            } else {
                DowncallRequest::simple(kind)
            };
            assert_eq!(
                gate.check(req),
                Decision::Deny(DenyReason::NotAllowlisted),
                "{kind:?} must be denied by default"
            );
        }
        assert_eq!(gate.audit_counts(), (0, 10));
    }

    #[test]
    fn gate_allows_only_allowlisted() {
        let mut gate = DowncallGate::with_allowlist([
            Downcall::AllocateMemory,
            Downcall::QueryTime,
        ]);
        assert!(gate
            .check(DowncallRequest::sized(Downcall::AllocateMemory, 4096))
            .is_allow());
        assert!(gate
            .check(DowncallRequest::simple(Downcall::QueryTime))
            .is_allow());
        assert_eq!(
            gate.check(DowncallRequest::simple(Downcall::ExitProcess)),
            Decision::Deny(DenyReason::NotAllowlisted)
        );
        assert_eq!(gate.audit_counts(), (2, 1));
    }

    #[test]
    fn gate_unknown_raw_code_denied_and_audited() {
        let mut gate = DowncallGate::with_allowlist(Downcall::ALL);
        assert_eq!(
            gate.check_raw(9999, 0),
            Decision::Deny(DenyReason::UnknownCode(9999))
        );
        assert_eq!(
            gate.check_raw(0, 0),
            Decision::Deny(DenyReason::UnknownCode(0))
        );
        assert_eq!(gate.unknown_denied_count(), 2);
        assert_eq!(gate.audit_counts(), (0, 2));
        assert!(gate.audit_log().iter().all(|e| e.kind.is_none()));
    }

    #[test]
    fn gate_raw_code_roundtrip_for_known_downcalls() {
        let mut gate = DowncallGate::with_allowlist(Downcall::ALL);
        for kind in Downcall::ALL {
            assert_eq!(Downcall::from_code(kind.code()), Some(kind));
            let size = if kind.is_sized() { 4096 } else { 0 };
            assert!(gate.check_raw(kind.code(), size).is_allow());
        }
        assert_eq!(gate.audit_counts(), (10, 0));
    }

    #[test]
    fn gate_zero_size_and_over_limit_allocations_denied() {
        let mut gate = DowncallGate::with_allowlist([Downcall::AllocateMemory]);
        gate.set_max_alloc_bytes(1024);
        assert_eq!(
            gate.check(DowncallRequest::sized(Downcall::AllocateMemory, 0)),
            Decision::Deny(DenyReason::ZeroSize)
        );
        assert_eq!(
            gate.check(DowncallRequest::sized(Downcall::AllocateMemory, 2048)),
            Decision::Deny(DenyReason::ExceedsLimit {
                size: 2048,
                limit: 1024
            })
        );
        assert!(gate
            .check(DowncallRequest::sized(Downcall::AllocateMemory, 1024))
            .is_allow());
    }

    #[test]
    fn gate_revoke_takes_effect_immediately() {
        let mut gate = DowncallGate::with_allowlist([Downcall::QueryTime]);
        assert!(gate.allow(Downcall::SignalEvent));
        assert!(!gate.allow(Downcall::SignalEvent)); // already allowed
        assert!(gate
            .check(DowncallRequest::simple(Downcall::QueryTime))
            .is_allow());
        assert!(gate.revoke(Downcall::QueryTime));
        assert!(!gate.revoke(Downcall::QueryTime)); // already revoked
        assert_eq!(
            gate.check(DowncallRequest::simple(Downcall::QueryTime)),
            Decision::Deny(DenyReason::NotAllowlisted)
        );
    }

    #[test]
    fn gate_audit_counts_per_kind_and_order() {
        let mut gate = DowncallGate::with_allowlist([Downcall::ReadHostFile]);
        gate.check(DowncallRequest::sized(Downcall::ReadHostFile, 10));
        gate.check(DowncallRequest::sized(Downcall::ReadHostFile, 0));
        gate.check(DowncallRequest::simple(Downcall::WriteHostFile));
        assert_eq!(gate.counts_for(Downcall::ReadHostFile), (1, 1));
        assert_eq!(gate.counts_for(Downcall::WriteHostFile), (0, 1));
        assert_eq!(gate.counts_for(Downcall::QueryTime), (0, 0));
        let seqs: Vec<u64> = gate.audit_log().iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![1, 2, 3]);
    }

    #[test]
    fn gate_is_allowlisted_does_not_audit() {
        let gate = DowncallGate::with_allowlist([Downcall::QueryTime]);
        assert!(gate.is_allowlisted(Downcall::QueryTime));
        assert!(!gate.is_allowlisted(Downcall::ExitProcess));
        assert_eq!(gate.audit_counts(), (0, 0));
        assert!(gate.audit_log().is_empty());
    }

    // ---- Capability-card merge ----

    #[test]
    fn merge_disjoint_cards_with_provenance() {
        let a = CapabilityCard::new("nk-token")
            .with("session", CapabilityValue::Bool(true));
        let b = CapabilityCard::new("nk-registry")
            .with("hive-depth", CapabilityValue::Limit(32));
        let merged = merge_two(&a, &b).unwrap();
        assert_eq!(merged.values.len(), 2);
        assert_eq!(merged.provenance["session"], "nk-token");
        assert_eq!(merged.provenance["hive-depth"], "nk-registry");
        assert_eq!(merged.owners, vec!["nk-registry", "nk-token"]);
    }

    #[test]
    fn merge_same_key_same_value_dedupes() {
        let a = CapabilityCard::new("a").with("mode", CapabilityValue::Mode("rw".into()));
        let b = CapabilityCard::new("b").with("mode", CapabilityValue::Mode("rw".into()));
        let merged = merge_two(&a, &b).unwrap();
        assert_eq!(merged.values.len(), 1);
    }

    #[test]
    fn merge_value_mismatch_is_named_conflict() {
        let a = CapabilityCard::new("a").with("limit", CapabilityValue::Limit(10));
        let b = CapabilityCard::new("b").with("limit", CapabilityValue::Limit(20));
        match merge_two(&a, &b) {
            Err(MergeError::Conflicts(conflicts)) => {
                assert_eq!(conflicts.len(), 1);
                assert!(matches!(
                    &conflicts[0],
                    MergeConflict::ValueMismatch { key, .. } if key == "limit"
                ));
            }
            other => panic!("expected conflict, got {other:?}"),
        }
    }

    #[test]
    fn merge_exclusive_double_claim_conflicts_even_with_same_value() {
        let a = CapabilityCard::new("a")
            .with_exclusive("object-manager", CapabilityValue::Bool(true));
        let b = CapabilityCard::new("b")
            .with("object-manager", CapabilityValue::Bool(true));
        match merge_two(&a, &b) {
            Err(MergeError::Conflicts(conflicts)) => {
                assert!(conflicts.iter().any(|c| matches!(
                    c,
                    MergeConflict::ExclusiveClaim { key, owners }
                        if key == "object-manager" && owners.len() == 2
                )));
            }
            other => panic!("expected conflict, got {other:?}"),
        }
    }

    #[test]
    fn merge_single_exclusive_claim_is_fine() {
        let a = CapabilityCard::new("a")
            .with_exclusive("object-manager", CapabilityValue::Bool(true));
        let b = CapabilityCard::new("b").with("session", CapabilityValue::Bool(true));
        let merged = merge_two(&a, &b).unwrap();
        assert!(merged.exclusive.contains("object-manager"));
    }

    #[test]
    fn merge_declared_incompatibility_conflicts() {
        let a = CapabilityCard::new("a")
            .with("fast-path", CapabilityValue::Bool(true))
            .conflicts_with("legacy-path");
        let b = CapabilityCard::new("b")
            .with("legacy-path", CapabilityValue::Bool(true));
        match merge_two(&a, &b) {
            Err(MergeError::Conflicts(conflicts)) => {
                assert!(conflicts.iter().any(|c| matches!(
                    c,
                    MergeConflict::DeclaredIncompatibility {
                        key,
                        declared_by,
                        present_in
                    } if key == "legacy-path" && declared_by == "a" && present_in == "b"
                )));
            }
            other => panic!("expected conflict, got {other:?}"),
        }
    }

    #[test]
    fn merge_collects_all_conflicts_in_one_pass() {
        let a = CapabilityCard::new("a")
            .with("x", CapabilityValue::Limit(1))
            .with("y", CapabilityValue::Limit(1))
            .with_exclusive("z", CapabilityValue::Bool(true));
        let b = CapabilityCard::new("b")
            .with("x", CapabilityValue::Limit(2))
            .with("y", CapabilityValue::Limit(2))
            .with("z", CapabilityValue::Bool(true));
        match merge_two(&a, &b) {
            Err(MergeError::Conflicts(conflicts)) => {
                // x mismatch, y mismatch, z exclusive claim.
                assert_eq!(conflicts.len(), 3);
            }
            other => panic!("expected conflicts, got {other:?}"),
        }
    }

    #[test]
    fn merge_many_cards() {
        let cards = vec![
            CapabilityCard::new("a").with("one", CapabilityValue::Bool(true)),
            CapabilityCard::new("b").with("two", CapabilityValue::Bool(true)),
            CapabilityCard::new("c").with("three", CapabilityValue::Bool(true)),
        ];
        let merged = merge_cards(&cards).unwrap();
        assert_eq!(merged.values.len(), 3);
        assert_eq!(merged.owners, vec!["a", "b", "c"]);
    }

    #[test]
    fn merge_empty_input_is_validation_error() {
        assert!(matches!(
            merge_cards(&[]),
            Err(MergeError::Validation(_))
        ));
    }

    #[test]
    fn merge_invalid_cards_are_validation_errors() {
        let no_owner = CapabilityCard::new("").with("x", CapabilityValue::Bool(true));
        assert!(matches!(
            merge_cards(&[no_owner]),
            Err(MergeError::Validation(_))
        ));

        let mut phantom_exclusive = CapabilityCard::new("a");
        phantom_exclusive.exclusive.insert("ghost".to_string());
        assert!(matches!(
            merge_cards(&[phantom_exclusive]),
            Err(MergeError::Validation(_))
        ));

        let self_conflict = CapabilityCard::new("a")
            .with("x", CapabilityValue::Bool(true))
            .conflicts_with("x");
        assert!(matches!(
            merge_cards(&[self_conflict]),
            Err(MergeError::Validation(_))
        ));
    }

    #[test]
    fn merge_single_valid_card_passes_through() {
        let a = CapabilityCard::new("solo")
            .with_exclusive("only", CapabilityValue::Mode("on".into()));
        let merged = merge_cards(&[a]).unwrap();
        assert_eq!(merged.owners, vec!["solo"]);
        assert_eq!(
            merged.values["only"],
            CapabilityValue::Mode("on".to_string())
        );
    }
}
