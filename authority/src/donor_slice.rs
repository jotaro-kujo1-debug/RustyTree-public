//! Driver-slice IOCTL contract model (original, std-only).
//!
//! One narrow, stateful driver slice: a monotonically increasing counter
//! behind a small IOCTL surface. A contract model, not a driver — no kernel,
//! device, or foreign code is touched. It pins down three rules:
//!
//! 1. **Allowlist only.** Exactly six IOCTL codes exist. A code differing in
//!    device type, function, transfer method, or access bits is a different
//!    code and is rejected; no "close enough" matching, no fallback handler.
//! 2. **No partial writeback.** All validation runs before any state change,
//!    and the response is fully built in staging before one byte is copied
//!    to the caller's output. On error the output is byte-for-byte
//!    untouched; on success only the `bytes_returned` prefix is written and
//!    extra capacity keeps its previous contents.
//! 3. **Stateful counter, commit/rollback.** The counter moves only by a
//!    committed increment: immediate, or prepare → commit. Prepare records a
//!    proposal under a single-use token without touching the counter; commit
//!    applies it exactly once; rollback discards it. A failed increment
//!    never moves the counter, so a corrected retry counts exactly once.
//!
//! Fixed validation order: closed handle → allowlist → input length →
//! output length → parameters/state → staging → state commit → writeback.
//! Output length is checked before the counter moves, which is what makes
//! "short buffer, then retry" safe against double-counting.
//! All fields little-endian; input lengths exact; output may be oversized.

#![allow(dead_code)]

// --- IOCTL code layout (CTL_CODE): device type, access, function, method. --

/// Buffered transfer: the only method accepted, because working on a copy
/// and publishing a finished response is what makes rule 2 possible.
pub const METHOD_BUFFERED: u32 = 0;
pub const METHOD_IN_DIRECT: u32 = 1;
pub const METHOD_OUT_DIRECT: u32 = 2;
pub const METHOD_NEITHER: u32 = 3;
pub const FILE_ANY_ACCESS: u32 = 0;
pub const FILE_READ_ACCESS: u32 = 1;
pub const FILE_WRITE_ACCESS: u32 = 2;
/// Custom device type for this slice (vendor range starts at 0x8000).
pub const DEVICE_TYPE_SLICE: u32 = 0x8337;
/// First custom function number (vendor range starts at 0x800).
const FUNCTION_BASE: u32 = 0x800;
const RW: u32 = FILE_READ_ACCESS | FILE_WRITE_ACCESS;

pub const fn ctl_code(device_type: u32, function: u32, method: u32, access: u32) -> u32 {
    (device_type << 16) | (access << 14) | (function << 2) | method
}
pub const fn code_device_type(code: u32) -> u32 {
    code >> 16
}
pub const fn code_access(code: u32) -> u32 {
    (code >> 14) & 0x3
}
pub const fn code_function(code: u32) -> u32 {
    (code >> 2) & 0xFFF
}
pub const fn code_method(code: u32) -> u32 {
    code & 0x3
}
const fn slice_code(function_offset: u32, access: u32) -> u32 {
    ctl_code(DEVICE_TYPE_SLICE, FUNCTION_BASE + function_offset, METHOD_BUFFERED, access)
}

// --- The allowlist. These six codes, and no others, exist. -----------------

/// In: 0 bytes. Out: version u32, flags u32, limit u64.
pub const IOCTL_SLICE_QUERY_INFO: u32 = slice_code(1, FILE_READ_ACCESS);
/// In: 0 bytes. Out: committed value u64, generation u64.
pub const IOCTL_SLICE_READ_COUNTER: u32 = slice_code(2, FILE_READ_ACCESS);
/// Increment and commit immediately. In: delta u64. Out: value, generation.
pub const IOCTL_SLICE_INCREMENT: u32 = slice_code(3, RW);
/// Prepare without committing. In: delta u64. Out: token, proposed value.
pub const IOCTL_SLICE_PREPARE_INCREMENT: u32 = slice_code(4, RW);
/// Commit a prepared increment once. In: token, expected generation.
/// Out: new value, new generation.
pub const IOCTL_SLICE_COMMIT_INCREMENT: u32 = slice_code(5, RW);
/// Discard a prepared increment. In: token. Out: unchanged value, generation.
pub const IOCTL_SLICE_ROLLBACK_INCREMENT: u32 = slice_code(6, RW);

pub const RESPONSE_LEN: usize = 16;
pub const MAX_DELTA: u64 = 1_000_000;
pub const SLICE_VERSION: u32 = 1;
pub const FLAG_PENDING: u32 = 1 << 0;
pub const FLAG_AT_LIMIT: u32 = 1 << 1;

/// Static shape of one allowlisted code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IoctlSpec {
    pub code: u32,
    pub name: &'static str,
    pub input_len: usize,  // exact
    pub output_len: usize, // minimum; extra capacity untouched
    pub access: u32,
}
const fn spec(code: u32, name: &'static str, input_len: usize, access: u32) -> IoctlSpec {
    IoctlSpec { code, name, input_len, output_len: RESPONSE_LEN, access }
}
const SPECS: [IoctlSpec; 6] = [
    spec(IOCTL_SLICE_QUERY_INFO, "QUERY_INFO", 0, FILE_READ_ACCESS),
    spec(IOCTL_SLICE_READ_COUNTER, "READ_COUNTER", 0, FILE_READ_ACCESS),
    spec(IOCTL_SLICE_INCREMENT, "INCREMENT", 8, RW),
    spec(IOCTL_SLICE_PREPARE_INCREMENT, "PREPARE_INCREMENT", 8, RW),
    spec(IOCTL_SLICE_COMMIT_INCREMENT, "COMMIT_INCREMENT", 16, RW),
    spec(IOCTL_SLICE_ROLLBACK_INCREMENT, "ROLLBACK_INCREMENT", 8, RW),
];

pub fn allowlist() -> &'static [IoctlSpec] {
    &SPECS
}
/// Exact-match lookup: the whole u32 must match, so any deviation in device
/// type, function, method, or access bits misses by construction.
pub fn spec_for(code: u32) -> Option<&'static IoctlSpec> {
    SPECS.iter().find(|s| s.code == code)
}
pub fn is_allowlisted(code: u32) -> bool {
    spec_for(code).is_some()
}

// --- Errors, each with the NTSTATUS-style value a real slice returns. ------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliceError {
    InvalidDeviceRequest { code: u32 }, // not on the allowlist
    InvalidInputLength { expected: usize, provided: usize },
    /// Output cannot hold the full response; nothing written, no state
    /// changed, caller may retry with a bigger buffer.
    BufferTooSmall { required: usize, provided: usize },
    InvalidDelta { delta: u64 }, // zero or above MAX_DELTA
    LimitExceeded { value: u64, delta: u64, limit: u64 },
    IntegerOverflow,
    /// A prepared increment is pending; resolve it before incrementing.
    PendingExists,
    /// Token is not the pending one (or none pending). Pending is retained.
    StaleToken { token: u64 },
    /// Right token, wrong expected generation. Pending is retained.
    GenerationMismatch { expected: u64, actual: u64 },
    Closed,
    InvalidConfiguration,
}
impl SliceError {
    pub fn status(self) -> u32 {
        match self {
            SliceError::InvalidDeviceRequest { .. } => 0xC000_0010,
            SliceError::BufferTooSmall { .. } => 0xC000_0023,
            SliceError::IntegerOverflow => 0xC000_0095,
            SliceError::PendingExists
            | SliceError::StaleToken { .. }
            | SliceError::GenerationMismatch { .. } => 0xC000_0184,
            SliceError::Closed => 0xC000_0008,
            _ => 0xC000_000D, // STATUS_INVALID_PARAMETER
        }
    }
}
impl core::fmt::Display for SliceError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{self:?} (status {:#010x})", self.status())
    }
}
impl std::error::Error for SliceError {}

/// `bytes_returned` is the exact output prefix written; past it, untouched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    pub code: u32,
    pub bytes_returned: usize,
}

// --- The slice. -------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pending {
    token: u64,
    delta: u64,
    proposed_value: u64,
    base_generation: u64,
}
/// State change decided during validation; applying it cannot fail.
#[derive(Debug, Clone, Copy)]
enum Action {
    None,
    CommitValue { value: u64, generation: u64 },
    SetPending { pending: Pending, next_token: u64 },
    CommitPending { value: u64, generation: u64 },
    ClearPending,
}

#[derive(Debug)]
pub struct DriverSlice {
    open: bool,
    value: u64,
    limit: u64,
    /// Bumps on every committed increment and on reopen, so a caller can
    /// detect the counter moving between prepare and commit.
    generation: u64,
    pending: Option<Pending>,
    /// Tokens start at 1, increase monotonically, never reused: a stale
    /// token can never alias a later prepare.
    next_token: u64,
}

impl DriverSlice {
    /// Open slice. `initial <= limit` and `limit > 0` (a slice that can
    /// never count is a config error, not a runtime surprise).
    pub fn new(initial: u64, limit: u64) -> Result<Self, SliceError> {
        if limit == 0 || initial > limit {
            return Err(SliceError::InvalidConfiguration);
        }
        Ok(DriverSlice { open: true, value: initial, limit, generation: 0, pending: None, next_token: 1 })
    }
    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn value(&self) -> u64 {
        self.value
    }
    pub fn limit(&self) -> u64 {
        self.limit
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }
    /// Close: pending increment is rolled back; committed value persists.
    pub fn close(&mut self) {
        self.open = false;
        self.pending = None;
    }
    /// Reopen: generation bumps so pre-close tokens/expectations are dead.
    pub fn reopen(&mut self) -> Result<(), SliceError> {
        if self.open {
            return Err(SliceError::InvalidConfiguration);
        }
        self.generation = self.generation.checked_add(1).ok_or(SliceError::IntegerOverflow)?;
        self.pending = None;
        self.open = true;
        Ok(())
    }

    /// Dispatch one IOCTL. On `Err`, `output` is byte-for-byte untouched
    /// and no state changed. On `Ok`, exactly `bytes_returned` bytes were
    /// written; capacity past that is untouched.
    pub fn dispatch(&mut self, code: u32, input: &[u8], output: &mut [u8]) -> Result<Outcome, SliceError> {
        if !self.open {
            return Err(SliceError::Closed);
        }
        let spec = spec_for(code).ok_or(SliceError::InvalidDeviceRequest { code })?;
        if input.len() != spec.input_len {
            return Err(SliceError::InvalidInputLength { expected: spec.input_len, provided: input.len() });
        }
        // Checked before state moves: short-buffer retry cannot double-count.
        if output.len() < spec.output_len {
            return Err(SliceError::BufferTooSmall { required: spec.output_len, provided: output.len() });
        }
        let (response, action) = self.plan(code, input)?;
        self.apply(action); // infallible by construction
        output[..RESPONSE_LEN].copy_from_slice(&response);
        Ok(Outcome { code, bytes_returned: RESPONSE_LEN })
    }

    /// In-place buffered dispatch: first `input_len` bytes are input, the
    /// response overwrites from offset 0. Input is copied out first so
    /// writeback cannot clobber unread input; on `Err` the whole buffer is
    /// byte-for-byte untouched. Error precedence matches `dispatch`.
    pub fn dispatch_in_place(&mut self, code: u32, buffer: &mut [u8], input_len: usize) -> Result<Outcome, SliceError> {
        if input_len > buffer.len() {
            return Err(SliceError::InvalidInputLength { expected: buffer.len(), provided: input_len });
        }
        let input: Vec<u8> = buffer[..input_len].to_vec();
        // Run against a sink sized like the real buffer so BufferTooSmall
        // and validation order are identical; publish only on success.
        let sink_len = buffer.len();
        let mut sink = vec![0u8; sink_len.max(RESPONSE_LEN)];
        let outcome = self.dispatch(code, &input, &mut sink[..sink_len])?;
        buffer[..outcome.bytes_returned].copy_from_slice(&sink[..outcome.bytes_returned]);
        Ok(outcome)
    }

    /// Validate parameters/state; compute (response, action), mutate nothing.
    fn plan(&self, code: u32, input: &[u8]) -> Result<([u8; RESPONSE_LEN], Action), SliceError> {
        match code {
            IOCTL_SLICE_QUERY_INFO => {
                let mut flags = 0u32;
                if self.pending.is_some() {
                    flags |= FLAG_PENDING;
                }
                if self.value >= self.limit {
                    flags |= FLAG_AT_LIMIT;
                }
                let mut r = [0u8; RESPONSE_LEN];
                r[0..4].copy_from_slice(&SLICE_VERSION.to_le_bytes());
                r[4..8].copy_from_slice(&flags.to_le_bytes());
                r[8..16].copy_from_slice(&self.limit.to_le_bytes());
                Ok((r, Action::None))
            }
            // Reads always show the committed value, never a proposal.
            IOCTL_SLICE_READ_COUNTER => Ok((pair(self.value, self.generation), Action::None)),
            IOCTL_SLICE_INCREMENT => {
                if self.pending.is_some() {
                    return Err(SliceError::PendingExists);
                }
                let (value, generation) = self.checked_increment(get_u64(input, 0))?;
                Ok((pair(value, generation), Action::CommitValue { value, generation }))
            }
            IOCTL_SLICE_PREPARE_INCREMENT => {
                if self.pending.is_some() {
                    return Err(SliceError::PendingExists);
                }
                let delta = get_u64(input, 0);
                let (proposed_value, _) = self.checked_increment(delta)?;
                let token = self.next_token;
                let next_token = token.checked_add(1).ok_or(SliceError::IntegerOverflow)?;
                let pending = Pending { token, delta, proposed_value, base_generation: self.generation };
                Ok((pair(token, proposed_value), Action::SetPending { pending, next_token }))
            }
            IOCTL_SLICE_COMMIT_INCREMENT => {
                let (token, expected) = (get_u64(input, 0), get_u64(input, 8));
                let pending = self.pending_token(token)?;
                if expected != pending.base_generation || expected != self.generation {
                    return Err(SliceError::GenerationMismatch { expected, actual: self.generation });
                }
                // Re-validate rather than trusting nothing moved.
                let (value, generation) = self.checked_increment(pending.delta)?;
                if value != pending.proposed_value {
                    return Err(SliceError::GenerationMismatch { expected: pending.base_generation, actual: self.generation });
                }
                Ok((pair(value, generation), Action::CommitPending { value, generation }))
            }
            IOCTL_SLICE_ROLLBACK_INCREMENT => {
                self.pending_token(get_u64(input, 0))?;
                Ok((pair(self.value, self.generation), Action::ClearPending))
            }
            // Unreachable after allowlist check; hard error, not a panic.
            _ => Err(SliceError::InvalidDeviceRequest { code }),
        }
    }

    fn pending_token(&self, token: u64) -> Result<Pending, SliceError> {
        match self.pending {
            Some(p) if p.token == token => Ok(p),
            _ => Err(SliceError::StaleToken { token }),
        }
    }
    /// Post-increment (value, generation) for `delta`, without applying it.
    fn checked_increment(&self, delta: u64) -> Result<(u64, u64), SliceError> {
        if delta == 0 || delta > MAX_DELTA {
            return Err(SliceError::InvalidDelta { delta });
        }
        let value = self.value.checked_add(delta).ok_or(SliceError::IntegerOverflow)?;
        if value > self.limit {
            return Err(SliceError::LimitExceeded { value: self.value, delta, limit: self.limit });
        }
        let generation = self.generation.checked_add(1).ok_or(SliceError::IntegerOverflow)?;
        Ok((value, generation))
    }
    fn apply(&mut self, action: Action) {
        match action {
            Action::None => {}
            Action::CommitValue { value, generation } => {
                self.value = value;
                self.generation = generation;
            }
            Action::SetPending { pending, next_token } => {
                self.pending = Some(pending);
                self.next_token = next_token;
            }
            Action::CommitPending { value, generation } => {
                self.value = value;
                self.generation = generation;
                self.pending = None;
            }
            Action::ClearPending => self.pending = None,
        }
    }
}

fn get_u64(buf: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(buf[offset..offset + 8].try_into().unwrap())
}
fn pair(first: u64, second: u64) -> [u8; RESPONSE_LEN] {
    let mut r = [0u8; RESPONSE_LEN];
    r[0..8].copy_from_slice(&first.to_le_bytes());
    r[8..16].copy_from_slice(&second.to_le_bytes());
    r
}

// --- Tests: every scenario runs 5 cycles (fresh slice per cycle unless the
// scenario is explicitly about one long-lived slice), so a pass is a stable
// baseline, not a one-off. --------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    const CYCLES: usize = 5;
    const SENTINEL: u8 = 0xA5;
    fn slice() -> DriverSlice {
        DriverSlice::new(100, 10_000).unwrap()
    }
    fn out() -> [u8; RESPONSE_LEN] {
        [SENTINEL; RESPONSE_LEN]
    }
    fn inp(v: u64) -> [u8; 8] {
        v.to_le_bytes()
    }
    fn read_pair(buf: &[u8]) -> (u64, u64) {
        (get_u64(buf, 0), get_u64(buf, 8))
    }
    fn counter(s: &mut DriverSlice) -> (u64, u64) {
        let mut o = out();
        assert_eq!(s.dispatch(IOCTL_SLICE_READ_COUNTER, &[], &mut o).unwrap().bytes_returned, RESPONSE_LEN);
        read_pair(&o)
    }
    fn prepare(s: &mut DriverSlice, delta: u64) -> (u64, u64) {
        let mut o = out();
        s.dispatch(IOCTL_SLICE_PREPARE_INCREMENT, &inp(delta), &mut o).unwrap();
        read_pair(&o)
    }
    fn commit_input(token: u64, generation: u64) -> [u8; 16] {
        let mut i = [0u8; 16];
        i[0..8].copy_from_slice(&token.to_le_bytes());
        i[8..16].copy_from_slice(&generation.to_le_bytes());
        i
    }

    #[test]
    fn allowlist_is_exactly_six_buffered_codes() {
        for _ in 0..CYCLES {
            assert_eq!(allowlist().len(), 6);
            for spec in allowlist() {
                assert!(is_allowlisted(spec.code));
                assert_eq!(code_device_type(spec.code), DEVICE_TYPE_SLICE);
                assert_eq!(code_method(spec.code), METHOD_BUFFERED);
                assert_eq!(code_access(spec.code), spec.access);
                assert!(code_function(spec.code) >= FUNCTION_BASE);
            }
        }
    }

    #[test]
    fn non_allowlisted_variants_rejected_without_writeback() {
        for _ in 0..CYCLES {
            let mut s = slice();
            let variants = [
                ctl_code(DEVICE_TYPE_SLICE, FUNCTION_BASE + 3, METHOD_NEITHER, RW),
                ctl_code(DEVICE_TYPE_SLICE, FUNCTION_BASE + 3, METHOD_OUT_DIRECT, RW),
                ctl_code(DEVICE_TYPE_SLICE, FUNCTION_BASE + 3, METHOD_BUFFERED, FILE_ANY_ACCESS),
                ctl_code(DEVICE_TYPE_SLICE, FUNCTION_BASE + 2, METHOD_BUFFERED, RW),
                ctl_code(0x22, FUNCTION_BASE + 3, METHOD_BUFFERED, RW), // wrong device
                ctl_code(DEVICE_TYPE_SLICE, FUNCTION_BASE + 99, METHOD_BUFFERED, RW),
                ctl_code(DEVICE_TYPE_SLICE, 0x001, METHOD_BUFFERED, RW),
                0,
                u32::MAX,
            ];
            for code in variants {
                let mut o = out();
                let err = s.dispatch(code, &inp(5), &mut o).unwrap_err();
                assert_eq!(err, SliceError::InvalidDeviceRequest { code });
                assert_eq!(err.status(), 0xC000_0010);
                assert_eq!(o, [SENTINEL; RESPONSE_LEN], "no partial writeback");
            }
            assert_eq!(counter(&mut s), (100, 0), "state untouched");
        }
    }

    #[test]
    fn query_info_and_read_layouts() {
        for _ in 0..CYCLES {
            let mut s = slice();
            let mut o = out();
            s.dispatch(IOCTL_SLICE_QUERY_INFO, &[], &mut o).unwrap();
            assert_eq!(u32::from_le_bytes(o[0..4].try_into().unwrap()), SLICE_VERSION);
            assert_eq!(u32::from_le_bytes(o[4..8].try_into().unwrap()), 0);
            assert_eq!(get_u64(&o, 8), 10_000);
            assert_eq!(counter(&mut s), (100, 0));
        }
    }

    #[test]
    fn immediate_increment_commits_and_bumps_generation() {
        for _ in 0..CYCLES {
            let mut s = slice();
            let mut expected = 100u64;
            for step in 1..=5u64 {
                let mut o = out();
                s.dispatch(IOCTL_SLICE_INCREMENT, &inp(step * 10), &mut o).unwrap();
                expected += step * 10;
                assert_eq!(read_pair(&o), (expected, step));
            }
            assert_eq!(counter(&mut s), (expected, 5));
        }
    }

    #[test]
    fn short_output_no_writeback_no_commit_then_retry_counts_once() {
        for _ in 0..CYCLES {
            let mut s = slice();
            for short_len in [0usize, 1, 8, 15] {
                let mut o = vec![SENTINEL; short_len];
                let err = s.dispatch(IOCTL_SLICE_INCREMENT, &inp(7), &mut o).unwrap_err();
                assert_eq!(err, SliceError::BufferTooSmall { required: RESPONSE_LEN, provided: short_len });
                assert!(o.iter().all(|&b| b == SENTINEL), "no partial writeback");
            }
            assert_eq!(counter(&mut s), (100, 0), "nothing committed");
            let mut o = out();
            s.dispatch(IOCTL_SLICE_INCREMENT, &inp(7), &mut o).unwrap();
            assert_eq!(read_pair(&o), (107, 1), "retry counts exactly once");
        }
    }

    #[test]
    fn bad_input_lengths_and_deltas_leave_everything_untouched() {
        for _ in 0..CYCLES {
            let mut s = slice();
            for bad in [&[][..], &[1u8; 7][..], &[1u8; 9][..], &[1u8; 16][..]] {
                let mut o = out();
                assert!(matches!(s.dispatch(IOCTL_SLICE_INCREMENT, bad, &mut o).unwrap_err(), SliceError::InvalidInputLength { .. }));
                assert_eq!(o, [SENTINEL; RESPONSE_LEN]);
            }
            for delta in [0u64, MAX_DELTA + 1, u64::MAX] {
                let mut o = out();
                assert_eq!(s.dispatch(IOCTL_SLICE_INCREMENT, &inp(delta), &mut o).unwrap_err(), SliceError::InvalidDelta { delta });
                assert_eq!(o, [SENTINEL; RESPONSE_LEN]);
            }
            let mut o = out();
            assert!(s.dispatch(IOCTL_SLICE_READ_COUNTER, &[0u8; 8], &mut o).is_err());
            assert_eq!(o, [SENTINEL; RESPONSE_LEN]);
            assert_eq!(counter(&mut s), (100, 0));
        }
    }

    #[test]
    fn limit_and_overflow_rejected_without_commit() {
        for _ in 0..CYCLES {
            let mut s = DriverSlice::new(9_999, 10_000).unwrap();
            let mut o = out();
            assert_eq!(
                s.dispatch(IOCTL_SLICE_INCREMENT, &inp(2), &mut o).unwrap_err(),
                SliceError::LimitExceeded { value: 9_999, delta: 2, limit: 10_000 }
            );
            assert_eq!(o, [SENTINEL; RESPONSE_LEN]);
            s.dispatch(IOCTL_SLICE_INCREMENT, &inp(1), &mut o).unwrap(); // exactly to limit
            assert_eq!(read_pair(&o), (10_000, 1));
            let mut o = out();
            assert!(s.dispatch(IOCTL_SLICE_INCREMENT, &inp(1), &mut o).is_err());
            assert_eq!(o, [SENTINEL; RESPONSE_LEN]);
            assert_eq!(counter(&mut s), (10_000, 1));

            let mut big = DriverSlice::new(u64::MAX - 1, u64::MAX).unwrap();
            let mut o = out();
            assert_eq!(big.dispatch(IOCTL_SLICE_INCREMENT, &inp(2), &mut o).unwrap_err(), SliceError::IntegerOverflow);
            assert_eq!(o, [SENTINEL; RESPONSE_LEN]);
            assert_eq!(counter(&mut big), (u64::MAX - 1, 0));
        }
    }

    #[test]
    fn prepare_then_commit_applies_proposal_exactly_once() {
        for _ in 0..CYCLES {
            let mut s = slice();
            let (token, proposed) = prepare(&mut s, 40);
            assert_ne!(token, 0);
            assert_eq!(proposed, 140);
            assert_eq!(counter(&mut s), (100, 0), "not committed yet");
            let mut q = out();
            s.dispatch(IOCTL_SLICE_QUERY_INFO, &[], &mut q).unwrap();
            assert_eq!(u32::from_le_bytes(q[4..8].try_into().unwrap()) & FLAG_PENDING, FLAG_PENDING);

            let mut o = out();
            s.dispatch(IOCTL_SLICE_COMMIT_INCREMENT, &commit_input(token, 0), &mut o).unwrap();
            assert_eq!(read_pair(&o), (140, 1));
            assert!(!s.has_pending());

            let mut o = out(); // second commit of same token is stale
            assert_eq!(s.dispatch(IOCTL_SLICE_COMMIT_INCREMENT, &commit_input(token, 0), &mut o).unwrap_err(), SliceError::StaleToken { token });
            assert_eq!(o, [SENTINEL; RESPONSE_LEN]);
            assert_eq!(counter(&mut s), (140, 1));
        }
    }

    #[test]
    fn rollback_discards_proposal() {
        for _ in 0..CYCLES {
            let mut s = slice();
            let (token, _) = prepare(&mut s, 40);
            let mut o = out();
            s.dispatch(IOCTL_SLICE_ROLLBACK_INCREMENT, &inp(token), &mut o).unwrap();
            assert_eq!(read_pair(&o), (100, 0), "value and generation unchanged");
            assert!(!s.has_pending());
            let mut o = out(); // commit after rollback is stale
            assert_eq!(s.dispatch(IOCTL_SLICE_COMMIT_INCREMENT, &commit_input(token, 0), &mut o).unwrap_err(), SliceError::StaleToken { token });
            assert_eq!(o, [SENTINEL; RESPONSE_LEN]);
            assert_eq!(counter(&mut s), (100, 0));
        }
    }

    #[test]
    fn wrong_token_or_generation_retains_pending() {
        for _ in 0..CYCLES {
            let mut s = slice();
            let (token, _) = prepare(&mut s, 9);
            let mut o = out();
            assert_eq!(s.dispatch(IOCTL_SLICE_ROLLBACK_INCREMENT, &inp(token + 1), &mut o).unwrap_err(), SliceError::StaleToken { token: token + 1 });
            assert_eq!(o, [SENTINEL; RESPONSE_LEN]);
            assert!(s.has_pending());

            let mut o = out();
            assert_eq!(
                s.dispatch(IOCTL_SLICE_COMMIT_INCREMENT, &commit_input(token, 77), &mut o).unwrap_err(),
                SliceError::GenerationMismatch { expected: 77, actual: 0 }
            );
            assert_eq!(o, [SENTINEL; RESPONSE_LEN]);
            assert!(s.has_pending());
            assert_eq!(counter(&mut s), (100, 0));

            let mut o = out(); // retained pending still rolls back cleanly
            s.dispatch(IOCTL_SLICE_ROLLBACK_INCREMENT, &inp(token), &mut o).unwrap();
            assert!(!s.has_pending());
        }
    }

    #[test]
    fn pending_blocks_other_increments_but_not_reads() {
        for _ in 0..CYCLES {
            let mut s = slice();
            let (token, _) = prepare(&mut s, 1);
            for code in [IOCTL_SLICE_INCREMENT, IOCTL_SLICE_PREPARE_INCREMENT] {
                let mut o = out();
                assert_eq!(s.dispatch(code, &inp(1), &mut o).unwrap_err(), SliceError::PendingExists);
                assert_eq!(o, [SENTINEL; RESPONSE_LEN]);
            }
            assert_eq!(counter(&mut s), (100, 0));
            let mut o = out();
            s.dispatch(IOCTL_SLICE_ROLLBACK_INCREMENT, &inp(token), &mut o).unwrap();
            let mut o = out();
            s.dispatch(IOCTL_SLICE_INCREMENT, &inp(1), &mut o).unwrap();
            assert_eq!(read_pair(&o), (101, 1));
        }
    }

    #[test]
    fn tokens_are_monotonic_and_never_reused() {
        for _ in 0..CYCLES {
            let mut s = slice();
            let mut seen: Vec<u64> = Vec::new();
            for _ in 0..5 {
                let (token, _) = prepare(&mut s, 1);
                assert_ne!(token, 0);
                assert!(!seen.contains(&token), "token reused");
                if let Some(&prev) = seen.last() {
                    assert!(token > prev, "tokens must increase");
                }
                seen.push(token);
                let mut o = out();
                s.dispatch(IOCTL_SLICE_ROLLBACK_INCREMENT, &inp(token), &mut o).unwrap();
            }
        }
    }

    #[test]
    fn closed_slice_rejects_all_and_reopen_invalidates_pending() {
        for _ in 0..CYCLES {
            let mut s = slice();
            let (token, _) = prepare(&mut s, 5);
            let gen_before = s.generation();
            s.close();
            assert!(!s.is_open() && !s.has_pending(), "close rolls back pending");
            for spec in allowlist() {
                let mut o = out();
                assert_eq!(s.dispatch(spec.code, &vec![0u8; spec.input_len], &mut o).unwrap_err(), SliceError::Closed);
                assert_eq!(o, [SENTINEL; RESPONSE_LEN]);
            }
            s.reopen().unwrap();
            assert!(s.generation() > gen_before, "reopen bumps generation");
            assert_eq!(s.value(), 100, "committed value persists");
            let mut o = out();
            assert_eq!(s.dispatch(IOCTL_SLICE_COMMIT_INCREMENT, &commit_input(token, gen_before), &mut o).unwrap_err(), SliceError::StaleToken { token });
            assert_eq!(o, [SENTINEL; RESPONSE_LEN]);
        }
    }

    #[test]
    fn extra_output_capacity_tail_untouched() {
        for _ in 0..CYCLES {
            let mut s = slice();
            let mut o = [SENTINEL; 64];
            let outcome = s.dispatch(IOCTL_SLICE_INCREMENT, &inp(3), &mut o).unwrap();
            assert_eq!(outcome.bytes_returned, RESPONSE_LEN);
            assert_eq!(read_pair(&o), (103, 1));
            assert!(o[RESPONSE_LEN..].iter().all(|&b| b == SENTINEL));
            let mut o = [SENTINEL; 64]; // error leaves oversized buffer alone
            assert!(s.dispatch(IOCTL_SLICE_INCREMENT, &inp(0), &mut o).is_err());
            assert!(o.iter().all(|&b| b == SENTINEL));
        }
    }

    #[test]
    fn in_place_dispatch_success_and_error_atomicity() {
        for _ in 0..CYCLES {
            let mut s = slice();
            let mut buf = [SENTINEL; RESPONSE_LEN];
            buf[..8].copy_from_slice(&inp(25)); // input read before writeback
            let outcome = s.dispatch_in_place(IOCTL_SLICE_INCREMENT, &mut buf, 8).unwrap();
            assert_eq!(outcome.bytes_returned, RESPONSE_LEN);
            assert_eq!(read_pair(&buf), (125, 1));

            let mut buf = [SENTINEL; RESPONSE_LEN];
            buf[..8].copy_from_slice(&inp(0));
            let before = buf;
            assert_eq!(s.dispatch_in_place(IOCTL_SLICE_INCREMENT, &mut buf, 8).unwrap_err(), SliceError::InvalidDelta { delta: 0 });
            assert_eq!(buf, before, "whole buffer untouched on error");
            assert_eq!(counter(&mut s), (125, 1));

            let mut small = inp(1); // 8-byte buffer: no truncated write
            let before = small;
            assert_eq!(
                s.dispatch_in_place(IOCTL_SLICE_INCREMENT, &mut small, 8).unwrap_err(),
                SliceError::BufferTooSmall { required: RESPONSE_LEN, provided: 8 }
            );
            assert_eq!(small, before);
            assert_eq!(counter(&mut s), (125, 1));

            let mut buf = [SENTINEL; RESPONSE_LEN];
            assert!(s.dispatch_in_place(0xDEAD_BEEF, &mut buf, 8).is_err());
            assert_eq!(buf, [SENTINEL; RESPONSE_LEN]);
        }
    }

    #[test]
    fn constructor_validation() {
        for _ in 0..CYCLES {
            assert_eq!(DriverSlice::new(0, 0).unwrap_err(), SliceError::InvalidConfiguration);
            assert_eq!(DriverSlice::new(11, 10).unwrap_err(), SliceError::InvalidConfiguration);
            let mut s = DriverSlice::new(10, 10).unwrap();
            assert_eq!(counter(&mut s), (10, 0));
            let mut q = out();
            s.dispatch(IOCTL_SLICE_QUERY_INFO, &[], &mut q).unwrap();
            assert_eq!(u32::from_le_bytes(q[4..8].try_into().unwrap()) & FLAG_AT_LIMIT, FLAG_AT_LIMIT);
        }
    }

    #[test]
    fn five_cycle_prepare_commit_rollback_mix_is_deterministic() {
        // One long-lived slice; committed value must equal exactly the sum
        // of committed deltas across five mixed cycles.
        let mut s = slice();
        let (mut committed, mut generation) = (100u64, 0u64);
        for cycle in 0..CYCLES as u64 {
            let mut o = out(); // immediate commit
            s.dispatch(IOCTL_SLICE_INCREMENT, &inp(cycle + 1), &mut o).unwrap();
            committed += cycle + 1;
            generation += 1;
            assert_eq!(read_pair(&o), (committed, generation));

            let (token, proposed) = prepare(&mut s, 10); // prepare + commit
            assert_eq!(proposed, committed + 10);
            let mut o = out();
            s.dispatch(IOCTL_SLICE_COMMIT_INCREMENT, &commit_input(token, generation), &mut o).unwrap();
            committed += 10;
            generation += 1;
            assert_eq!(read_pair(&o), (committed, generation));

            let (token, _) = prepare(&mut s, 999); // prepare + rollback
            let mut o = out();
            s.dispatch(IOCTL_SLICE_ROLLBACK_INCREMENT, &inp(token), &mut o).unwrap();
            assert_eq!(read_pair(&o), (committed, generation));
            assert_eq!(counter(&mut s), (committed, generation));
        }
        assert_eq!((committed, generation), (165, 10)); // 100 + 15 + 5*10
    }
}
