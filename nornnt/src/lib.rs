//! nornnt — core library for NornNT.
//!
//! A Norn is an artificial-life creature (after the Creatures game: a small
//! neural brain, biochemistry, and a ~10 KB digital genome) wrapped around a
//! real Windows subsystem component. The Norn does NOT replace the Windows
//! code. It observes execution, manages its wrapper, learns from outcomes,
//! and adapts how that subsystem integrates into the Linux-backed
//! environment. RustyTree provides the execution architecture, genuine
//! Windows code provides the functionality, the Norn provides the adaptive
//! intelligence around making that code work.
//!
//! This crate is a PURE library with zero dependency on orakernel's runtime:
//! ApiEvents in, NornDecisions out. The integration glue (the pre/post
//! dispatch hooks in the NanoKernel) live in the root runtime's
//! `src/norn.rs`. Every Norn is
//! testable in isolation with synthetic events — no Windows, no SUD, no
//! Wayland. Brains are lightweight local neural networks, not LLM calls.

pub mod biochem;
pub mod kernel;
pub mod brain;
pub mod drives;
pub mod genome;
pub mod registry;
pub mod svrule;
pub mod verifier;

pub use genome::Genome;
pub use verifier::Verifier;

/// Lobe ids in the reduced NornNT lobe set (5 lobes, not the full 9 of
/// Creatures — a subsystem Norn needs perception, drives, memory, decision,
/// and a social channel, nothing more).
pub mod lobe {
    pub const PERCEPTION: u8 = 0;
    pub const DRIVE: u8 = 1;
    pub const MEMORY: u8 = 2;
    pub const DECISION: u8 = 3;
    pub const SOCIAL: u8 = 4;
}

/// Subsystem ids (the `subsystem` byte in the genome header).
pub mod subsystem {
    pub const NTDLL: u8 = 0;
    pub const KERNELBASE: u8 = 1;
    pub const SYNC: u8 = 2;
    pub const MEM: u8 = 3;
    pub const USER32: u8 = 4;
    pub const GDI: u8 = 5;
}

/// A single syscall/API event the Norn observes and may influence.
///
/// `result` is `None` at pre-dispatch time (the handler has not run yet) and
/// `Some` at post-dispatch time. `nt_status` is the NTSTATUS of the call
/// once known, 0 while pending.
/// Max args any Norn-owned call carries (NtAllocateVirtualMemory /
/// NtQueryVirtualMemory). Fixed-size so building an event never
/// allocates -- `event_for` runs in SIGSYS signal context.
pub const MAX_NORN_ARGS: usize = 6;

#[derive(Debug, Clone)]
pub struct ApiEvent {
    pub nt_status: u32,
    pub api_name: &'static str,
    pub args: [u64; MAX_NORN_ARGS],
    pub args_len: usize,
    pub result: Option<Result<u64, u32>>,
    pub timestamp: u64,
    pub caller_pid: u32,
}

impl ApiEvent {
    /// Copy the caller's args into the fixed array. Takes a slice so
    /// callers pass a stack array or a borrowed Vec -- no allocation.
    pub fn new(api_name: &'static str, args: &[u64], caller_pid: u32, timestamp: u64) -> Self {
        let mut arr = [0u64; MAX_NORN_ARGS];
        let n = args.len().min(MAX_NORN_ARGS);
        arr[..n].copy_from_slice(&args[..n]);
        ApiEvent {
            nt_status: 0,
            api_name,
            args: arr,
            args_len: n,
            result: None,
            timestamp,
            caller_pid,
        }
    }

    /// The populated args as a slice (the first `args_len` entries).
    pub fn args_slice(&self) -> &[u64] {
        &self.args[..self.args_len]
    }

    /// Attach the outcome once the real handler (or a synthesized result)
    /// has returned. Returns a copy with the result filled in.
    pub fn with_result(mut self, result: Result<u64, u32>) -> Self {
        self.nt_status = match &result {
            Ok(_) => 0,
            Err(code) => *code,
        };
        self.result = Some(result);
        self
    }
}

/// The Norn's decision about how to handle an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NornDecision {
    /// Let the real Windows code handle it normally.
    PassThrough,
    /// Return a cached/synthesized result without calling the real code.
    Synthesize(u64),
    /// Modify args before passing to real code (e.g. fix a flag).
    ModifyArgs(Vec<u64>),
    /// Route to a different handler (e.g. fallback path).
    Reroute(&'static str),
    /// The Norn only observes; it does not intervene.
    Observe,
}

/// Errors from genome/brain-state loading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NornError {
    /// Magic bytes are not `NORN`.
    BadMagic,
    /// Serialized data is truncated or malformed.
    CorruptGenome,
    /// Format version is not one this build understands.
    VersionMismatch { expected: u32, found: u32 },
    /// The genome's subsystem byte is not a known subsystem.
    InvalidSubsystem(u8),
}

impl std::fmt::Display for NornError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NornError::BadMagic => write!(f, "bad genome magic (expected NORN)"),
            NornError::CorruptGenome => write!(f, "corrupt genome"),
            NornError::VersionMismatch { expected, found } => {
                write!(f, "version mismatch: expected {}, got {}", expected, found)
            }
            NornError::InvalidSubsystem(id) => write!(f, "invalid subsystem id {}", id),
        }
    }
}

impl std::error::Error for NornError {}

/// The Norn trait. Each subsystem Norn implements this.
///
/// The trait is deliberately small: the runtime calls `pre_dispatch` before
/// the real handler, `post_dispatch` after it, and `tick` on a timer
/// (e.g. every 100 ms) for drive decay, consolidation, and rest cycles.
/// `save`/`load` serialize the genome + brain state so a Norn's learned
/// experience survives a restart.
pub trait Norn: Send {
    /// Unique identifier (e.g. "sync", "mem", "user32").
    fn id(&self) -> &'static str;

    /// Called BEFORE the real syscall handler runs. The Norn inspects the
    /// event and decides how to route it.
    fn pre_dispatch(&mut self, event: &ApiEvent) -> NornDecision;

    /// Called AFTER the real handler returns (or after a synthesized
    /// result). Feeds the brain: satisfaction on success, pain on failure.
    fn post_dispatch(&mut self, event: &ApiEvent, result: Result<u64, u32>);

    /// Periodic brain tick — drives decay, consolidation, rest cycles.
    fn tick(&mut self);

    /// Serialize the genome + brain state to a byte buffer.
    fn save(&self) -> Vec<u8>;

    /// Restore from a previously saved buffer.
    fn load(buf: &[u8]) -> Result<Self, NornError>
    where
        Self: Sized;
}
