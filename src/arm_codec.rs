//! Arm codec + journal: the germline wire contract for program
//! strings/arms crossing between nuclei.
//!
//! Relevance: RustyTree program execution is strings/arms — Rust values
//! emitted by NK (micronucleus, germline truth) and consumed by the
//! membrane (macronucleus, working copy), supervised between them. This
//! module is the canonical, versioned binary shape of one arm and the
//! lifecycle journal that tracks it, generalizing the proven NKAR/NKAA
//! v2 miniature (door + payload + SHA-256, fail-closed) instead of
//! replacing it. Same protocol under both accelerators: batched under
//! TCG to amortize the crossing, streamed under KVM.
//!
//! Doctrine encoded here, not just documented:
//! - ACK (accepted) != COMPLETED (work done). No path from `Acked` to
//!   `heart_backed`; only a `Completed` arm carrying served evidence is.
//! - Knowledge is never authority. `EvidenceLevel::Knowledge` (and
//!   `Observed`) can never make an arm heart-backed, however complete.
//! - Served evidence requires all three: `door != 0`, nonempty payload,
//!   and a present `answer_hash` that recomputes as the NKAA v2 canonical
//!   door hash SHA-256(door||answer_type||len||payload).
//!   A bare served bit is refused at encode, decode, and journal submit.
//! - Fail-closed everywhere: unknown version, bad magic, out-of-bounds
//!   lengths, bad charset, non-hex hashes, checksum mismatch, trailing
//!   or truncated bytes are all errors. Nothing is truncated to fit.
//!
//! Hash: SHA-256 implemented in-module (FIPS 180-4) so the codec adds
//! no dependencies. It is used for the frame/batch trailer checksum,
//! `answer_hash` validation, and the journal hash chain. Verified
//! against the FIPS "abc" test vector in the unit tests.
//!
//! This is codec/journal unit proof only. It claims no live NK or KVM
//! behavior; wiring a producer/consumer to it is separate work.

use std::collections::HashMap;
use std::fmt;

/// Frame magic: RustyTree ARm.
pub const ARM_MAGIC: &[u8; 4] = b"RTAR";
/// Batch magic: RustyTree Arm Batch.
pub const BATCH_MAGIC: &[u8; 4] = b"RTAB";
/// Current (and only) wire version.
pub const ARM_CODEC_VERSION: u16 = 1;
/// Versions this build can decode. Negotiation picks the highest
/// version present on both sides; anything else is rejected, never
/// silently downgraded.
pub const SUPPORTED_VERSIONS: &[u16] = &[1];

pub const MAX_LAUNCH_ID_LEN: usize = 64;
pub const DEP_HASH_HEX_LEN: usize = 64;
pub const MAX_PAYLOAD_LEN: usize = 64 * 1024;
pub const MAX_BATCH_COUNT: usize = 256;
pub const MAX_BATCH_BYTES: usize = 4 * 1024 * 1024;

/// Fixed header size before the variable-length fields.
const HEADER_LEN: usize = 44;
/// SHA-256 trailer size on frames and batches.
const CHECKSUM_LEN: usize = 32;

/// Which nucleus emitted / acked / completed an arm. Attribution is
/// part of the wire contract so the ledger can always say who said
/// what: membrane = macronucleus (working copy), NK = micronucleus
/// (germline truth), supervisor = the broker between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Nucleus {
    MembraneMac,
    NkMic,
    Supervisor,
}

impl Nucleus {
    fn to_byte(self) -> u8 {
        match self {
            Nucleus::MembraneMac => 1,
            Nucleus::NkMic => 2,
            Nucleus::Supervisor => 3,
        }
    }
    fn from_byte(b: u8) -> Result<Self, CodecError> {
        match b {
            1 => Ok(Nucleus::MembraneMac),
            2 => Ok(Nucleus::NkMic),
            3 => Ok(Nucleus::Supervisor),
            other => Err(CodecError::UnknownNucleus(other)),
        }
    }
}

/// How much the arm's payload is worth as evidence. Knowledge is never
/// authority: only `Served` (door + payload + recomputing hash, from
/// the heart) can ever back a `heart_backed` claim, and only once the
/// arm is COMPLETED in the journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EvidenceLevel {
    /// Cached/learned knowledge. Provisional, never authority.
    Knowledge,
    /// Observed crossing the boundary, not served by a named door.
    Observed,
    /// Served by NK through a named door with a hashed payload.
    Served,
}

impl EvidenceLevel {
    fn to_byte(self) -> u8 {
        match self {
            EvidenceLevel::Knowledge => 0,
            EvidenceLevel::Observed => 1,
            EvidenceLevel::Served => 2,
        }
    }
    fn from_byte(b: u8) -> Result<Self, CodecError> {
        match b {
            0 => Ok(EvidenceLevel::Knowledge),
            1 => Ok(EvidenceLevel::Observed),
            2 => Ok(EvidenceLevel::Served),
            other => Err(CodecError::UnknownEvidence(other)),
        }
    }
}

/// One arm crossing the boundary. Identity is
/// `(launch_id, epoch, request_seq)`; `request_seq` is monotonic per
/// launch/epoch. `dep_hash` binds the arm to the dependency closure it
/// was produced under (64 lowercase hex chars = SHA-256 hex).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArmFrame {
    pub launch_id: String,
    pub epoch: u64,
    pub dep_hash: String,
    pub request_seq: u64,
    /// Named door that served the answer; 0 = no door.
    pub door: u64,
    /// Nucleus that emitted this arm.
    pub origin: Nucleus,
    pub evidence: EvidenceLevel,
    pub payload: Vec<u8>,
    /// Registry value type of a served door answer (NKAA v2
    /// answer_type; 0 = none / not a registry door answer).
    pub answer_type: u32,
    /// Answer hash when present. For a named door this is the
    /// NKAA v2 canonical hash SHA-256(door_id u8 || answer_type
    /// u32 LE || payload_len u32 LE || payload) -- the exact hash
    /// NK computed over its registry value (nk_ack.answer_hash).
    /// With no door it is SHA-256(payload). Either way a
    /// present-but-wrong hash is refused.
    pub answer_hash: Option<String>,
}

/// NKAA v2 canonical answer hash: SHA-256(door_id u8 ||
/// answer_type u32 LE || payload_len u32 LE || payload).
/// None when door does not fit the NK door-id byte.
pub fn canonical_answer_hash(door: u64, answer_type: u32, payload: &[u8]) -> Option<String> {
    if door == 0 || door > u8::MAX as u64 {
        return None;
    }
    let mut pre = Vec::with_capacity(9 + payload.len());
    pre.push(door as u8);
    pre.extend_from_slice(&answer_type.to_le_bytes());
    pre.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    pre.extend_from_slice(payload);
    Some(sha256_hex(&pre))
}

impl ArmFrame {
    /// Identity key used by the journal and batch dedup.
    pub fn key(&self) -> ArmKey {
        ArmKey {
            launch_id: self.launch_id.clone(),
            epoch: self.epoch,
            request_seq: self.request_seq,
        }
    }

    /// Served evidence = named door + nonempty payload + present
    /// answer hash. (Hash correctness is enforced by `validate`.)
    pub fn is_served_evidence(&self) -> bool {
        self.evidence == EvidenceLevel::Served
            && self.door != 0
            && !self.payload.is_empty()
            && self.answer_hash.is_some()
    }

    /// Fail-closed structural validation, applied identically on
    /// encode, decode, and journal submit.
    pub fn validate(&self) -> Result<(), CodecError> {
        validate_launch_id(&self.launch_id)?;
        validate_hex64("dep_hash", &self.dep_hash)?;
        if self.payload.len() > MAX_PAYLOAD_LEN {
            return Err(CodecError::PayloadTooLarge(self.payload.len()));
        }
        if self.evidence == EvidenceLevel::Served && !self.is_served_evidence() {
            return Err(CodecError::ServedWithoutDoorPayloadHash);
        }
        if let Some(h) = &self.answer_hash {
            validate_hex64("answer_hash", h)?;
            let expect = if self.door != 0 {
                canonical_answer_hash(self.door, self.answer_type, &self.payload)
                    .ok_or(CodecError::AnswerHashMismatch)?
            } else {
                sha256_hex(&self.payload)
            };
            if *h != expect {
                return Err(CodecError::AnswerHashMismatch);
            }
        }
        Ok(())
    }
}

/// Arm identity: `(launch_id, epoch, request_seq)`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ArmKey {
    pub launch_id: String,
    pub epoch: u64,
    pub request_seq: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodecError {
    BadMagic,
    UnsupportedVersion(u16),
    Truncated,
    TrailingBytes(usize),
    BadLaunchId,
    BadHex64(&'static str),
    PayloadTooLarge(usize),
    AnswerHashMismatch,
    ServedWithoutDoorPayloadHash,
    UnknownNucleus(u8),
    UnknownEvidence(u8),
    ReservedNonZero(u8),
    ChecksumMismatch,
    BatchEmpty,
    BatchTooMany(usize),
    BatchTooLarge(usize),
    DuplicateRequestSeq(ArmKey),
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CodecError::BadMagic => write!(f, "bad arm codec magic"),
            CodecError::UnsupportedVersion(v) => write!(f, "unsupported arm codec version {v}"),
            CodecError::Truncated => write!(f, "truncated arm frame"),
            CodecError::TrailingBytes(n) => write!(f, "{n} trailing bytes after arm frame"),
            CodecError::BadLaunchId => write!(f, "launch_id empty, too long, or bad charset"),
            CodecError::BadHex64(field) => write!(f, "{field} is not 64 lowercase hex chars"),
            CodecError::PayloadTooLarge(n) => write!(f, "payload {n} bytes exceeds bound"),
            CodecError::AnswerHashMismatch => {
                write!(f, "answer_hash does not recompute (canonical NK door hash or sha256(payload))")
            }
            CodecError::ServedWithoutDoorPayloadHash => {
                write!(f, "served evidence without door+payload+answer_hash")
            }
            CodecError::UnknownNucleus(b) => write!(f, "unknown nucleus byte {b}"),
            CodecError::UnknownEvidence(b) => write!(f, "unknown evidence byte {b}"),
            CodecError::ReservedNonZero(b) => write!(f, "reserved header byte nonzero: {b}"),
            CodecError::ChecksumMismatch => write!(f, "frame checksum mismatch"),
            CodecError::BatchEmpty => write!(f, "empty arm batch"),
            CodecError::BatchTooMany(n) => write!(f, "batch count {n} exceeds bound"),
            CodecError::BatchTooLarge(n) => write!(f, "batch size {n} exceeds bound"),
            CodecError::DuplicateRequestSeq(k) => {
                write!(
                    f,
                    "duplicate request_seq {} in batch for launch {}",
                    k.request_seq, k.launch_id
                )
            }
        }
    }
}

impl std::error::Error for CodecError {}

fn validate_launch_id(id: &str) -> Result<(), CodecError> {
    if id.is_empty() || id.len() > MAX_LAUNCH_ID_LEN {
        return Err(CodecError::BadLaunchId);
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(CodecError::BadLaunchId);
    }
    Ok(())
}

fn validate_hex64(field: &'static str, s: &str) -> Result<(), CodecError> {
    if s.len() != DEP_HASH_HEX_LEN
        || !s
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(CodecError::BadHex64(field));
    }
    Ok(())
}

/// Pick the highest wire version both sides speak. `None` means no
/// common version: the peer is refused, never silently downgraded.
pub fn negotiate_version(peer_versions: &[u16]) -> Option<u16> {
    SUPPORTED_VERSIONS
        .iter()
        .copied()
        .filter(|v| peer_versions.contains(v))
        .max()
}

/// Canonical encoding of one arm. Layout (all integers little-endian):
/// magic[4] | version u16 | origin u8 | evidence u8 | epoch u64 |
/// request_seq u64 | door u64 | launch_len u8 | dep_len u8 (=64) |
/// answer_hash_flag u8 | reserved u8 (=0) | payload_len u32 |
/// answer_type u32 |
/// launch_id | dep_hash | answer_hash? | payload | sha256(all prior).
pub fn encode(frame: &ArmFrame) -> Result<Vec<u8>, CodecError> {
    encode_as(frame, ARM_CODEC_VERSION)
}

/// Encode at an explicit version; unknown versions are refused.
pub fn encode_as(frame: &ArmFrame, version: u16) -> Result<Vec<u8>, CodecError> {
    if !SUPPORTED_VERSIONS.contains(&version) {
        return Err(CodecError::UnsupportedVersion(version));
    }
    frame.validate()?;
    let mut out = Vec::with_capacity(
        HEADER_LEN
            + frame.launch_id.len()
            + DEP_HASH_HEX_LEN
            + frame.answer_hash.as_ref().map_or(0, |_| DEP_HASH_HEX_LEN)
            + frame.payload.len()
            + CHECKSUM_LEN,
    );
    out.extend_from_slice(ARM_MAGIC);
    out.extend_from_slice(&version.to_le_bytes());
    out.push(frame.origin.to_byte());
    out.push(frame.evidence.to_byte());
    out.extend_from_slice(&frame.epoch.to_le_bytes());
    out.extend_from_slice(&frame.request_seq.to_le_bytes());
    out.extend_from_slice(&frame.door.to_le_bytes());
    out.push(frame.launch_id.len() as u8);
    out.push(DEP_HASH_HEX_LEN as u8);
    out.push(frame.answer_hash.is_some() as u8);
    out.push(0); // reserved, must be zero
    out.extend_from_slice(&(frame.payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&frame.answer_type.to_le_bytes());
    debug_assert_eq!(out.len(), HEADER_LEN);
    out.extend_from_slice(frame.launch_id.as_bytes());
    out.extend_from_slice(frame.dep_hash.as_bytes());
    if let Some(h) = &frame.answer_hash {
        out.extend_from_slice(h.as_bytes());
    }
    out.extend_from_slice(&frame.payload);
    let sum = sha256(&out);
    out.extend_from_slice(&sum);
    Ok(out)
}

/// Decode exactly one frame. The input must be consumed exactly:
/// truncation and trailing bytes are both errors.
pub fn decode(bytes: &[u8]) -> Result<ArmFrame, CodecError> {
    let (frame, used) = decode_prefix(bytes)?;
    if used != bytes.len() {
        return Err(CodecError::TrailingBytes(bytes.len() - used));
    }
    Ok(frame)
}

fn decode_prefix(bytes: &[u8]) -> Result<(ArmFrame, usize), CodecError> {
    if bytes.len() < HEADER_LEN + CHECKSUM_LEN {
        return Err(CodecError::Truncated);
    }
    if &bytes[0..4] != ARM_MAGIC {
        return Err(CodecError::BadMagic);
    }
    let version = u16::from_le_bytes([bytes[4], bytes[5]]);
    if !SUPPORTED_VERSIONS.contains(&version) {
        return Err(CodecError::UnsupportedVersion(version));
    }
    let origin = Nucleus::from_byte(bytes[6])?;
    let evidence = EvidenceLevel::from_byte(bytes[7])?;
    let epoch = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
    let request_seq = u64::from_le_bytes(bytes[16..24].try_into().unwrap());
    let door = u64::from_le_bytes(bytes[24..32].try_into().unwrap());
    let launch_len = bytes[32] as usize;
    let dep_len = bytes[33] as usize;
    let answer_flag = bytes[34];
    if bytes[35] != 0 {
        return Err(CodecError::ReservedNonZero(bytes[35]));
    }
    let payload_len = u32::from_le_bytes(bytes[36..40].try_into().unwrap()) as usize;
    let answer_type = u32::from_le_bytes(bytes[40..44].try_into().unwrap());
    if launch_len == 0 || launch_len > MAX_LAUNCH_ID_LEN {
        return Err(CodecError::BadLaunchId);
    }
    if dep_len != DEP_HASH_HEX_LEN {
        return Err(CodecError::BadHex64("dep_hash"));
    }
    if payload_len > MAX_PAYLOAD_LEN {
        return Err(CodecError::PayloadTooLarge(payload_len));
    }
    let answer_len = match answer_flag {
        0 => 0,
        1 => DEP_HASH_HEX_LEN,
        _ => return Err(CodecError::BadHex64("answer_hash")),
    };
    let body_len = HEADER_LEN + launch_len + dep_len + answer_len + payload_len;
    let total = body_len + CHECKSUM_LEN;
    if bytes.len() < total {
        return Err(CodecError::Truncated);
    }
    if sha256(&bytes[..body_len]) != bytes[body_len..total] {
        return Err(CodecError::ChecksumMismatch);
    }
    let mut off = HEADER_LEN;
    let launch_id = std::str::from_utf8(&bytes[off..off + launch_len])
        .map_err(|_| CodecError::BadLaunchId)?
        .to_string();
    off += launch_len;
    let dep_hash = std::str::from_utf8(&bytes[off..off + dep_len])
        .map_err(|_| CodecError::BadHex64("dep_hash"))?
        .to_string();
    off += dep_len;
    let answer_hash = if answer_len > 0 {
        let h = std::str::from_utf8(&bytes[off..off + answer_len])
            .map_err(|_| CodecError::BadHex64("answer_hash"))?
            .to_string();
        off += answer_len;
        Some(h)
    } else {
        None
    };
    let payload = bytes[off..off + payload_len].to_vec();
    let frame = ArmFrame {
        launch_id,
        epoch,
        dep_hash,
        request_seq,
        door,
        origin,
        evidence,
        payload,
        answer_type,
        answer_hash,
    };
    frame.validate()?;
    Ok((frame, total))
}

/// Batch encoding for TCG amortization: many arms, one crossing.
/// Layout: magic[4] | version u16 | reserved u16 (=0) | count u32 |
/// total_len u32 | per frame: frame_len u32 + frame bytes |
/// sha256(all prior). Count and total size are bounded, and a
/// duplicate `(launch_id, epoch, request_seq)` inside one batch is
/// refused (request_seq identity is per launch/epoch).
pub fn encode_batch(frames: &[ArmFrame]) -> Result<Vec<u8>, CodecError> {
    if frames.is_empty() {
        return Err(CodecError::BatchEmpty);
    }
    if frames.len() > MAX_BATCH_COUNT {
        return Err(CodecError::BatchTooMany(frames.len()));
    }
    let mut seen = std::collections::HashSet::new();
    let mut encoded = Vec::with_capacity(frames.len());
    let mut total = 0usize;
    for f in frames {
        if !seen.insert(f.key()) {
            return Err(CodecError::DuplicateRequestSeq(f.key()));
        }
        let e = encode(f)?;
        total += 4 + e.len();
        if total > MAX_BATCH_BYTES {
            return Err(CodecError::BatchTooLarge(total));
        }
        encoded.push(e);
    }
    let mut out = Vec::with_capacity(16 + total + CHECKSUM_LEN);
    out.extend_from_slice(BATCH_MAGIC);
    out.extend_from_slice(&ARM_CODEC_VERSION.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(frames.len() as u32).to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    for e in &encoded {
        out.extend_from_slice(&(e.len() as u32).to_le_bytes());
        out.extend_from_slice(e);
    }
    let sum = sha256(&out);
    out.extend_from_slice(&sum);
    Ok(out)
}

/// Decode a batch exactly; same fail-closed rules as `decode`, plus
/// batch count/total bounds and duplicate request_seq refusal.
pub fn decode_batch(bytes: &[u8]) -> Result<Vec<ArmFrame>, CodecError> {
    if bytes.len() > MAX_BATCH_BYTES + 16 + CHECKSUM_LEN {
        return Err(CodecError::BatchTooLarge(bytes.len()));
    }
    if bytes.len() < 16 + CHECKSUM_LEN {
        return Err(CodecError::Truncated);
    }
    if &bytes[0..4] != BATCH_MAGIC {
        return Err(CodecError::BadMagic);
    }
    let version = u16::from_le_bytes([bytes[4], bytes[5]]);
    if !SUPPORTED_VERSIONS.contains(&version) {
        return Err(CodecError::UnsupportedVersion(version));
    }
    if bytes[6] != 0 || bytes[7] != 0 {
        return Err(CodecError::ReservedNonZero(bytes[6] | bytes[7]));
    }
    let count = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let total = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    if count == 0 {
        return Err(CodecError::BatchEmpty);
    }
    if count > MAX_BATCH_COUNT {
        return Err(CodecError::BatchTooMany(count));
    }
    if total > MAX_BATCH_BYTES {
        return Err(CodecError::BatchTooLarge(total));
    }
    if bytes.len() != 16 + total + CHECKSUM_LEN {
        return Err(if bytes.len() < 16 + total + CHECKSUM_LEN {
            CodecError::Truncated
        } else {
            CodecError::TrailingBytes(bytes.len() - (16 + total + CHECKSUM_LEN))
        });
    }
    let body = &bytes[..16 + total];
    if sha256(body) != bytes[16 + total..] {
        return Err(CodecError::ChecksumMismatch);
    }
    let mut frames = Vec::with_capacity(count);
    let mut seen = std::collections::HashSet::new();
    let mut off = 16usize;
    for _ in 0..count {
        if off + 4 > 16 + total {
            return Err(CodecError::Truncated);
        }
        let flen = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()) as usize;
        off += 4;
        if off + flen > 16 + total {
            return Err(CodecError::Truncated);
        }
        let frame = decode(&bytes[off..off + flen])?;
        if !seen.insert(frame.key()) {
            return Err(CodecError::DuplicateRequestSeq(frame.key()));
        }
        frames.push(frame);
        off += flen;
    }
    if off != 16 + total {
        return Err(CodecError::TrailingBytes(16 + total - off));
    }
    Ok(frames)
}

/// Lifecycle of one arm in the journal.
///
/// Legal transitions:
/// `Pending -> Acked -> Processing -> Completed`, and
/// `Pending|Acked -> Nacked|Expired`. Everything else is refused.
/// `Acked` means accepted, never done, never heart-backed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArmStatus {
    Pending,
    Acked,
    Processing,
    Completed,
    Nacked,
    Expired,
}

impl ArmStatus {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            ArmStatus::Completed | ArmStatus::Nacked | ArmStatus::Expired
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JournalEvent {
    Submitted,
    Acked,
    Processing,
    Completed,
    Nacked,
    Expired,
}

impl JournalEvent {
    fn tag(self) -> u8 {
        match self {
            JournalEvent::Submitted => 0,
            JournalEvent::Acked => 1,
            JournalEvent::Processing => 2,
            JournalEvent::Completed => 3,
            JournalEvent::Nacked => 4,
            JournalEvent::Expired => 5,
        }
    }
    fn status(self) -> ArmStatus {
        match self {
            JournalEvent::Submitted => ArmStatus::Pending,
            JournalEvent::Acked => ArmStatus::Acked,
            JournalEvent::Processing => ArmStatus::Processing,
            JournalEvent::Completed => ArmStatus::Completed,
            JournalEvent::Nacked => ArmStatus::Nacked,
            JournalEvent::Expired => ArmStatus::Expired,
        }
    }
}

/// One hash-chained journal entry. `entry_hash` covers `prev_hash`,
/// index, event, actor nucleus, arm key, and the submitted frame's
/// hash, so tampering with any earlier entry (or its attribution)
/// breaks `verify_chain`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalEntry {
    pub index: u64,
    pub prev_hash: [u8; 32],
    pub entry_hash: [u8; 32],
    pub event: JournalEvent,
    /// Nucleus that performed this transition.
    pub actor: Nucleus,
    pub key: ArmKey,
    /// SHA-256 of the canonical frame encoding this arm was submitted
    /// with; binds every later transition to the exact submitted bytes.
    pub frame_hash: [u8; 32],
}

/// Who did what to one arm, per the journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attribution {
    pub emitted_by: Nucleus,
    pub acked_by: Option<Nucleus>,
    pub completed_by: Option<Nucleus>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JournalError {
    Codec(CodecError),
    UnknownArm(ArmKey),
    /// Same identity, different frame bytes: refused, never merged.
    ConflictingReplay(ArmKey),
    /// Same transition already recorded by a different nucleus.
    ConflictingActor {
        key: ArmKey,
        event: JournalEvent,
    },
    IllegalTransition {
        key: ArmKey,
        from: ArmStatus,
        to: ArmStatus,
    },
}

impl fmt::Display for JournalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JournalError::Codec(e) => write!(f, "{e}"),
            JournalError::UnknownArm(k) => {
                write!(
                    f,
                    "unknown arm seq {} for launch {}",
                    k.request_seq, k.launch_id
                )
            }
            JournalError::ConflictingReplay(k) => {
                write!(
                    f,
                    "conflicting replay for arm seq {} launch {}",
                    k.request_seq, k.launch_id
                )
            }
            JournalError::ConflictingActor { key, event } => write!(
                f,
                "{event:?} for arm seq {} launch {} already recorded by another nucleus",
                key.request_seq, key.launch_id
            ),
            JournalError::IllegalTransition { key, from, to } => write!(
                f,
                "illegal transition {from:?} -> {to:?} for arm seq {} launch {}",
                key.request_seq, key.launch_id
            ),
        }
    }
}

impl std::error::Error for JournalError {}

impl From<CodecError> for JournalError {
    fn from(e: CodecError) -> Self {
        JournalError::Codec(e)
    }
}

/// Result of a journal operation: a fresh entry was appended, or the
/// exact same thing was already recorded and nothing changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JournalOutcome {
    Recorded,
    IdempotentReplay,
}

struct Record {
    frame: ArmFrame,
    frame_hash: [u8; 32],
    status: ArmStatus,
    acked_by: Option<Nucleus>,
    completed_by: Option<Nucleus>,
    /// Actor recorded for the current status, for replay dedup.
    status_actor: Nucleus,
}

/// Append-only, hash-chained lifecycle journal for arms. Knowledge in
/// here is a ledger, not authority: `heart_backed` is true only for a
/// COMPLETED arm whose frame carries served evidence.
#[derive(Default)]
pub struct ArmJournal {
    entries: Vec<JournalEntry>,
    records: HashMap<ArmKey, Record>,
}

impl ArmJournal {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn entries(&self) -> &[JournalEntry] {
        &self.entries
    }

    pub fn status(&self, key: &ArmKey) -> Option<ArmStatus> {
        self.records.get(key).map(|r| r.status)
    }

    pub fn attribution(&self, key: &ArmKey) -> Option<Attribution> {
        self.records.get(key).map(|r| Attribution {
            emitted_by: r.frame.origin,
            acked_by: r.acked_by,
            completed_by: r.completed_by,
        })
    }

    /// True only when the arm is COMPLETED *and* its frame is served
    /// evidence (door + payload + answer hash). ACK alone, completion
    /// of a knowledge/observed arm, and served-but-uncompleted arms
    /// are all false.
    pub fn heart_backed(&self, key: &ArmKey) -> bool {
        self.records
            .get(key)
            .map(|r| r.status == ArmStatus::Completed && r.frame.is_served_evidence())
            .unwrap_or(false)
    }

    /// Submit a new arm as PENDING. Re-submitting the identical frame
    /// is an idempotent no-op; the same identity with different bytes
    /// is a conflicting replay and is refused.
    pub fn submit(&mut self, frame: ArmFrame) -> Result<JournalOutcome, JournalError> {
        frame.validate()?;
        let key = frame.key();
        let frame_hash = sha256(&encode(&frame)?);
        if let Some(rec) = self.records.get(&key) {
            if rec.frame_hash == frame_hash && rec.frame == frame {
                return Ok(JournalOutcome::IdempotentReplay);
            }
            return Err(JournalError::ConflictingReplay(key));
        }
        let actor = frame.origin;
        self.append(JournalEvent::Submitted, actor, key.clone(), frame_hash);
        self.records.insert(
            key,
            Record {
                frame,
                frame_hash,
                status: ArmStatus::Pending,
                acked_by: None,
                completed_by: None,
                status_actor: actor,
            },
        );
        Ok(JournalOutcome::Recorded)
    }

    /// PENDING -> ACK. Accepted, not done, not heart-backed.
    pub fn ack(&mut self, key: &ArmKey, actor: Nucleus) -> Result<JournalOutcome, JournalError> {
        self.transition(key, JournalEvent::Acked, actor, &[ArmStatus::Pending])
    }

    /// ACK -> PROCESSING.
    pub fn begin_processing(
        &mut self,
        key: &ArmKey,
        actor: Nucleus,
    ) -> Result<JournalOutcome, JournalError> {
        self.transition(key, JournalEvent::Processing, actor, &[ArmStatus::Acked])
    }

    /// PROCESSING -> COMPLETED. The only road to done.
    pub fn complete(
        &mut self,
        key: &ArmKey,
        actor: Nucleus,
    ) -> Result<JournalOutcome, JournalError> {
        self.transition(
            key,
            JournalEvent::Completed,
            actor,
            &[ArmStatus::Processing],
        )
    }

    /// PENDING|ACK -> NACK (terminal).
    pub fn nack(&mut self, key: &ArmKey, actor: Nucleus) -> Result<JournalOutcome, JournalError> {
        self.transition(
            key,
            JournalEvent::Nacked,
            actor,
            &[ArmStatus::Pending, ArmStatus::Acked],
        )
    }

    /// PENDING|ACK -> EXPIRED (terminal).
    pub fn expire(&mut self, key: &ArmKey, actor: Nucleus) -> Result<JournalOutcome, JournalError> {
        self.transition(
            key,
            JournalEvent::Expired,
            actor,
            &[ArmStatus::Pending, ArmStatus::Acked],
        )
    }

    fn transition(
        &mut self,
        key: &ArmKey,
        event: JournalEvent,
        actor: Nucleus,
        legal_from: &[ArmStatus],
    ) -> Result<JournalOutcome, JournalError> {
        let rec = self
            .records
            .get(key)
            .ok_or_else(|| JournalError::UnknownArm(key.clone()))?;
        let to = event.status();
        // Exact replay of the current state by the same nucleus is a
        // no-op; by a different nucleus it is a conflict, not a merge.
        if rec.status == to {
            if rec.status_actor == actor {
                return Ok(JournalOutcome::IdempotentReplay);
            }
            return Err(JournalError::ConflictingActor {
                key: key.clone(),
                event,
            });
        }
        if !legal_from.contains(&rec.status) {
            return Err(JournalError::IllegalTransition {
                key: key.clone(),
                from: rec.status,
                to,
            });
        }
        let frame_hash = rec.frame_hash;
        self.append(event, actor, key.clone(), frame_hash);
        let rec = self.records.get_mut(key).unwrap();
        rec.status = to;
        rec.status_actor = actor;
        match event {
            JournalEvent::Acked => rec.acked_by = Some(actor),
            JournalEvent::Completed => rec.completed_by = Some(actor),
            _ => {}
        }
        Ok(JournalOutcome::Recorded)
    }

    fn append(&mut self, event: JournalEvent, actor: Nucleus, key: ArmKey, frame_hash: [u8; 32]) {
        let index = self.entries.len() as u64;
        let prev_hash = self
            .entries
            .last()
            .map(|e| e.entry_hash)
            .unwrap_or([0u8; 32]);
        let entry_hash = entry_hash(index, &prev_hash, event, actor, &key, &frame_hash);
        self.entries.push(JournalEntry {
            index,
            prev_hash,
            entry_hash,
            event,
            actor,
            key,
            frame_hash,
        });
    }

    /// Recompute the whole chain: indices sequential from 0, each
    /// `prev_hash` links to the previous `entry_hash`, and every
    /// `entry_hash` recomputes from its fields. Any tampering with an
    /// entry, its actor, or its order fails verification.
    pub fn verify_chain(&self) -> bool {
        let mut prev = [0u8; 32];
        for (i, e) in self.entries.iter().enumerate() {
            if e.index != i as u64 || e.prev_hash != prev {
                return false;
            }
            if e.entry_hash
                != entry_hash(
                    e.index,
                    &e.prev_hash,
                    e.event,
                    e.actor,
                    &e.key,
                    &e.frame_hash,
                )
            {
                return false;
            }
            prev = e.entry_hash;
        }
        true
    }
}

fn entry_hash(
    index: u64,
    prev_hash: &[u8; 32],
    event: JournalEvent,
    actor: Nucleus,
    key: &ArmKey,
    frame_hash: &[u8; 32],
) -> [u8; 32] {
    let mut buf = Vec::with_capacity(32 + 8 + 1 + 1 + key.launch_id.len() + 8 + 8 + 32);
    buf.extend_from_slice(prev_hash);
    buf.extend_from_slice(&index.to_le_bytes());
    buf.push(event.tag());
    buf.push(actor.to_byte());
    buf.extend_from_slice(key.launch_id.as_bytes());
    buf.push(0); // launch_id charset excludes NUL: unambiguous separator
    buf.extend_from_slice(&key.epoch.to_le_bytes());
    buf.extend_from_slice(&key.request_seq.to_le_bytes());
    buf.extend_from_slice(frame_hash);
    sha256(&buf)
}

/// SHA-256 hex of `data` (lowercase, 64 chars).
pub fn sha256_hex(data: &[u8]) -> String {
    sha256(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// SHA-256 (FIPS 180-4), implemented in-module: the codec takes no
/// new dependencies for its checksum, answer-hash, and chain hashes.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (hi, v) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *hi = hi.wrapping_add(v);
        }
    }
    let mut out = [0u8; 32];
    for (i, v) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dep() -> String {
        sha256_hex(b"dep-closure")
    }

    fn knowledge_arm(seq: u64) -> ArmFrame {
        ArmFrame {
            launch_id: "launch-1".into(),
            epoch: 7,
            dep_hash: dep(),
            request_seq: seq,
            door: 0,
            origin: Nucleus::MembraneMac,
            evidence: EvidenceLevel::Knowledge,
            payload: b"open wordpad".to_vec(),
            answer_type: 0,
            answer_hash: None,
        }
    }

    fn served_arm(seq: u64) -> ArmFrame {
        let payload = b"explorer.exe".to_vec();
        ArmFrame {
            launch_id: "launch-1".into(),
            epoch: 7,
            dep_hash: dep(),
            request_seq: seq,
            door: 1, // winlogon_shell, as in NKAA v2
            origin: Nucleus::NkMic,
            evidence: EvidenceLevel::Served,
            answer_type: 1,
            answer_hash: canonical_answer_hash(1, 1, &payload),
            payload,
        }
    }

    #[test]
    fn sha256_fips_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn canonical_hash_matches_real_nk_served_door() {
        // Live concurrent-served evidence: door 1 winlogon_shell,
        // type 1 (REG_SZ), payload UTF-16LE "explorer.exe" + NUL.
        let mut payload = Vec::new();
        for u in "explorer.exe".encode_utf16() {
            payload.extend_from_slice(&u.to_le_bytes());
        }
        payload.extend_from_slice(&[0, 0]);
        assert_eq!(payload.len(), 26);
        assert_eq!(
            canonical_answer_hash(1, 1, &payload).unwrap(),
            "f4b23fa844e38bbfbe0eb37e37db79b9688c384aa3c665b4f7266e4c9e886e97"
        );
        // Plain sha256(payload) is NOT the NK hash: refused for doors.
        assert_ne!(sha256_hex(&payload),
                   canonical_answer_hash(1, 1, &payload).unwrap());
    }

    #[test]
    fn roundtrip_knowledge_and_served() {
        for f in [knowledge_arm(1), served_arm(2)] {
            let bytes = encode(&f).unwrap();
            assert_eq!(&bytes[0..4], ARM_MAGIC);
            assert_eq!(decode(&bytes).unwrap(), f);
            // Canonical: re-encoding the decoded frame is byte-identical.
            assert_eq!(encode(&decode(&bytes).unwrap()).unwrap(), bytes);
        }
    }

    #[test]
    fn version_negotiation_and_unknown_rejected() {
        assert_eq!(negotiate_version(&[0, 1, 99]), Some(1));
        assert_eq!(negotiate_version(&[2, 3]), None);
        assert_eq!(negotiate_version(&[]), None);
        assert_eq!(
            encode_as(&knowledge_arm(1), 2),
            Err(CodecError::UnsupportedVersion(2))
        );
        let mut bytes = encode(&knowledge_arm(1)).unwrap();
        bytes[4] = 99;
        bytes[5] = 0;
        // Fix checksum so version is the only fault.
        let n = bytes.len();
        let sum = sha256(&bytes[..n - 32]);
        bytes[n - 32..].copy_from_slice(&sum);
        assert_eq!(decode(&bytes), Err(CodecError::UnsupportedVersion(99)));
    }

    #[test]
    fn corruption_truncation_trailing_fail_closed() {
        let bytes = encode(&served_arm(1)).unwrap();
        let mut flipped = bytes.clone();
        let last_payload = flipped.len() - 33;
        flipped[last_payload] ^= 0x01;
        assert_eq!(decode(&flipped), Err(CodecError::ChecksumMismatch));
        assert_eq!(
            decode(&bytes[..bytes.len() - 1]),
            Err(CodecError::Truncated)
        );
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert_eq!(decode(&trailing), Err(CodecError::TrailingBytes(1)));
        let mut bad_magic = bytes;
        bad_magic[0] = b'X';
        assert_eq!(decode(&bad_magic), Err(CodecError::BadMagic));
    }

    #[test]
    fn field_validation_fail_closed() {
        let mut f = knowledge_arm(1);
        f.launch_id = "bad id!".into();
        assert_eq!(encode(&f), Err(CodecError::BadLaunchId));
        f = knowledge_arm(1);
        f.launch_id = String::new();
        assert_eq!(encode(&f), Err(CodecError::BadLaunchId));
        f = knowledge_arm(1);
        f.dep_hash = "XYZ".into();
        assert_eq!(encode(&f), Err(CodecError::BadHex64("dep_hash")));
        f = knowledge_arm(1);
        f.dep_hash = dep().to_uppercase();
        assert_eq!(encode(&f), Err(CodecError::BadHex64("dep_hash")));
        f = knowledge_arm(1);
        f.payload = vec![0u8; MAX_PAYLOAD_LEN + 1];
        assert_eq!(
            encode(&f),
            Err(CodecError::PayloadTooLarge(MAX_PAYLOAD_LEN + 1))
        );
        // Present-but-wrong answer hash refused even for knowledge arms.
        f = knowledge_arm(1);
        f.answer_hash = Some(sha256_hex(b"other"));
        assert_eq!(encode(&f), Err(CodecError::AnswerHashMismatch));
    }

    #[test]
    fn served_requires_door_payload_hash() {
        let mut f = served_arm(1);
        f.door = 0;
        assert_eq!(encode(&f), Err(CodecError::ServedWithoutDoorPayloadHash));
        f = served_arm(1);
        f.answer_hash = None;
        assert_eq!(encode(&f), Err(CodecError::ServedWithoutDoorPayloadHash));
        f = served_arm(1);
        f.payload = Vec::new();
        f.answer_hash = Some(sha256_hex(b""));
        assert_eq!(encode(&f), Err(CodecError::ServedWithoutDoorPayloadHash));
        assert!(served_arm(1).is_served_evidence());
        assert!(!knowledge_arm(1).is_served_evidence());
    }

    #[test]
    fn batch_roundtrip_and_bounds() {
        let frames = vec![knowledge_arm(1), served_arm(2), knowledge_arm(3)];
        let bytes = encode_batch(&frames).unwrap();
        assert_eq!(&bytes[0..4], BATCH_MAGIC);
        assert_eq!(decode_batch(&bytes).unwrap(), frames);
        assert_eq!(encode_batch(&[]), Err(CodecError::BatchEmpty));
        let many: Vec<_> = (0..=MAX_BATCH_COUNT as u64).map(knowledge_arm).collect();
        assert_eq!(
            encode_batch(&many),
            Err(CodecError::BatchTooMany(MAX_BATCH_COUNT + 1))
        );
        let mut corrupted = bytes.clone();
        corrupted[20] ^= 0x01;
        assert_eq!(decode_batch(&corrupted), Err(CodecError::ChecksumMismatch));
        assert_eq!(
            decode_batch(&bytes[..bytes.len() - 1]),
            Err(CodecError::Truncated)
        );
    }

    #[test]
    fn batch_duplicate_request_seq_rejected() {
        let frames = vec![knowledge_arm(5), served_arm(5)];
        assert!(matches!(
            encode_batch(&frames),
            Err(CodecError::DuplicateRequestSeq(_))
        ));
        // Same seq under a different epoch is a different arm.
        let mut other_epoch = knowledge_arm(5);
        other_epoch.epoch = 8;
        assert!(encode_batch(&[knowledge_arm(5), other_epoch]).is_ok());
    }

    #[test]
    fn lifecycle_happy_path_and_attribution() {
        let mut j = ArmJournal::new();
        let f = served_arm(1);
        let key = f.key();
        assert_eq!(j.submit(f).unwrap(), JournalOutcome::Recorded);
        assert_eq!(j.status(&key), Some(ArmStatus::Pending));
        j.ack(&key, Nucleus::Supervisor).unwrap();
        j.begin_processing(&key, Nucleus::MembraneMac).unwrap();
        j.complete(&key, Nucleus::MembraneMac).unwrap();
        assert_eq!(j.status(&key), Some(ArmStatus::Completed));
        assert!(j.heart_backed(&key));
        assert_eq!(
            j.attribution(&key),
            Some(Attribution {
                emitted_by: Nucleus::NkMic,
                acked_by: Some(Nucleus::Supervisor),
                completed_by: Some(Nucleus::MembraneMac),
            })
        );
        assert_eq!(j.entries().len(), 4);
        assert!(j.verify_chain());
    }

    #[test]
    fn ack_never_implies_completed_or_heart_backed() {
        let mut j = ArmJournal::new();
        let f = served_arm(1);
        let key = f.key();
        j.submit(f).unwrap();
        assert!(!j.heart_backed(&key));
        j.ack(&key, Nucleus::Supervisor).unwrap();
        assert_eq!(j.status(&key), Some(ArmStatus::Acked));
        assert!(!j.heart_backed(&key));
        j.begin_processing(&key, Nucleus::MembraneMac).unwrap();
        assert!(!j.heart_backed(&key));
        // Even completed, knowledge is never authority.
        let k = knowledge_arm(2);
        let kkey = k.key();
        j.submit(k).unwrap();
        j.ack(&kkey, Nucleus::Supervisor).unwrap();
        j.begin_processing(&kkey, Nucleus::MembraneMac).unwrap();
        j.complete(&kkey, Nucleus::MembraneMac).unwrap();
        assert_eq!(j.status(&kkey), Some(ArmStatus::Completed));
        assert!(!j.heart_backed(&kkey));
    }

    #[test]
    fn illegal_transitions_refused_without_entry() {
        let mut j = ArmJournal::new();
        let f = knowledge_arm(1);
        let key = f.key();
        assert!(matches!(
            j.ack(&key, Nucleus::Supervisor),
            Err(JournalError::UnknownArm(_))
        ));
        j.submit(f).unwrap();
        // PENDING cannot skip to PROCESSING or COMPLETED.
        assert!(matches!(
            j.begin_processing(&key, Nucleus::MembraneMac),
            Err(JournalError::IllegalTransition {
                from: ArmStatus::Pending,
                to: ArmStatus::Processing,
                ..
            })
        ));
        assert!(matches!(
            j.complete(&key, Nucleus::MembraneMac),
            Err(JournalError::IllegalTransition { .. })
        ));
        j.ack(&key, Nucleus::Supervisor).unwrap();
        j.begin_processing(&key, Nucleus::MembraneMac).unwrap();
        // PROCESSING cannot be nacked/expired: only PENDING|ACK can.
        assert!(matches!(
            j.nack(&key, Nucleus::Supervisor),
            Err(JournalError::IllegalTransition { .. })
        ));
        assert!(matches!(
            j.expire(&key, Nucleus::Supervisor),
            Err(JournalError::IllegalTransition { .. })
        ));
        j.complete(&key, Nucleus::MembraneMac).unwrap();
        // Terminal: nothing leaves COMPLETED.
        assert!(matches!(
            j.nack(&key, Nucleus::Supervisor),
            Err(JournalError::IllegalTransition { .. })
        ));
        // Only legal transitions were journaled.
        assert_eq!(j.entries().len(), 4);
        assert!(j.verify_chain());
    }

    #[test]
    fn nack_and_expire_from_pending_and_ack() {
        let mut j = ArmJournal::new();
        for (seq, ack_first, expire) in [
            (1, false, false),
            (2, true, false),
            (3, false, true),
            (4, true, true),
        ] {
            let f = knowledge_arm(seq);
            let key = f.key();
            j.submit(f).unwrap();
            if ack_first {
                j.ack(&key, Nucleus::Supervisor).unwrap();
            }
            if expire {
                j.expire(&key, Nucleus::Supervisor).unwrap();
                assert_eq!(j.status(&key), Some(ArmStatus::Expired));
            } else {
                j.nack(&key, Nucleus::Supervisor).unwrap();
                assert_eq!(j.status(&key), Some(ArmStatus::Nacked));
            }
            assert!(!j.heart_backed(&key));
        }
        assert!(j.verify_chain());
    }

    #[test]
    fn dedup_identical_replay_conflicting_refused() {
        let mut j = ArmJournal::new();
        let f = served_arm(1);
        let key = f.key();
        j.submit(f.clone()).unwrap();
        assert_eq!(
            j.submit(f.clone()).unwrap(),
            JournalOutcome::IdempotentReplay
        );
        assert_eq!(j.entries().len(), 1);
        let mut conflicting = f.clone();
        conflicting.payload = b"other.exe".to_vec();
        conflicting.answer_hash = canonical_answer_hash(1, 1, b"other.exe");
        assert!(matches!(
            j.submit(conflicting),
            Err(JournalError::ConflictingReplay(_))
        ));
        // Transition replay: same actor idempotent, other actor conflict.
        j.ack(&key, Nucleus::Supervisor).unwrap();
        assert_eq!(
            j.ack(&key, Nucleus::Supervisor).unwrap(),
            JournalOutcome::IdempotentReplay
        );
        assert!(matches!(
            j.ack(&key, Nucleus::MembraneMac),
            Err(JournalError::ConflictingActor { .. })
        ));
        assert_eq!(j.entries().len(), 2);
        assert!(j.verify_chain());
    }

    #[test]
    fn chain_tamper_detected() {
        let mut j = ArmJournal::new();
        let f = served_arm(1);
        let key = f.key();
        j.submit(f).unwrap();
        j.ack(&key, Nucleus::Supervisor).unwrap();
        j.begin_processing(&key, Nucleus::MembraneMac).unwrap();
        j.complete(&key, Nucleus::MembraneMac).unwrap();
        assert!(j.verify_chain());
        // Rewriting attribution breaks the chain.
        j.entries[1].actor = Nucleus::NkMic;
        assert!(!j.verify_chain());
        j.entries[1].actor = Nucleus::Supervisor;
        assert!(j.verify_chain());
        // Rewriting an event breaks the chain.
        j.entries[0].event = JournalEvent::Completed;
        assert!(!j.verify_chain());
        j.entries[0].event = JournalEvent::Submitted;
        // Breaking a link breaks the chain.
        j.entries[2].prev_hash = [9u8; 32];
        assert!(!j.verify_chain());
    }

    #[test]
    fn journal_rejects_invalid_frame() {
        let mut j = ArmJournal::new();
        let mut f = served_arm(1);
        f.door = 0;
        assert!(matches!(
            j.submit(f),
            Err(JournalError::Codec(
                CodecError::ServedWithoutDoorPayloadHash
            ))
        ));
        assert!(j.entries().is_empty());
    }
}
