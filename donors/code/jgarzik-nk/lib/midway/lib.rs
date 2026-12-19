//! NK-side arm kind 5 midway handler (booter midway slice, NK side).
//!
//! Wire format is owned by the Linux booter codec
//! (`boundary-arms/booter-v0/midway_codec.py` in the RustyTree
//! tree): an `RTM5` frame, header `<4sHHBBBQQ32sI` (magic,
//! version, flags, arm kind 5, door, origin, epoch, seq,
//! dependency SHA-256, payload length), a SHA-256 integrity
//! digest over header+payload, then the door payload. Requests
//! originate membrane-side (origin 1); responses originate here
//! (origin 2, hard-coded -- kernel code has no synthetic or
//! membrane response path).
//!
//! Doors:
//! 1. `nt.query_system_information.policy` -- disposition policy
//!    for `NtQuerySystemInformation` classes, mirroring the
//!    booter slice table. Class 134 (`SystemPolicyInformation`)
//!    is refused here and routed back to arm kind 1 (SPCall ->
//!    genuine ClipSp, boot-proven); kind 5 never becomes a second
//!    SPCall path. Unknown classes fail closed.
//! 2. `nt.access_check` -- the membrane sends object security
//!    descriptor bytes, desired access, generic mapping, and an
//!    epoch-bound principal reference hash. The handler resolves
//!    the reference to the real NK token (kernel glue owns that
//!    binding) and runs `nk_security::access::access_check`
//!    against it -- the same engine `SeAccessCheck` uses. No
//!    token, handle, or pointer crosses in either direction;
//!    the reply is status + granted mask + privilege LUIDs used.
//! 3. `nt.token_identity` -- identity facts read from the
//!    resolved NK token only. The request carries no facts, so
//!    there is nothing membrane-asserted to echo back.
//!
//! Anti-fabrication contract:
//!
//! - Malformed, tampered, synthetic-origin, response-shaped, or
//!   epoch/dependency-mismatched frames get **no reply at all**:
//!   their seq cannot be trusted, so answering would let a forged
//!   frame manufacture a matched response at the booter gate.
//! - A well-formed request NK cannot truthfully serve (unknown
//!   principal, unparseable descriptor, generic desired-access
//!   bits in this slice, session-0 identity, over-cap group or
//!   privilege lists) gets an honest error response echoing the
//!   request binding, with zero granted access and no identity
//!   facts. Never a zero-filled success.
//! - Identity/permission answers are authority, never cached
//!   here; every request re-resolves and re-evaluates.
//!
//! Status 2026-12-16: handler + inbound transport + kernel glue
//! built offline (`kernel/midway.rs`: `midway_epoch`/`midway_dep`
//! host binding, shell-token principal resolution; nkvc ack
//! server dispatches RTM5 frames). No NK boot has answered a
//! kind 5 request over COM2 yet; `heart_backed` stays false
//! until a real assist boot does. Nothing here can assert it --
//! the booter gate derives it from origin plus live arm-channel
//! provenance.

#![no_std]

extern crate alloc;

use alloc::vec::Vec;

use nk_security::access::{GenericMapping, Request, Status, access_check};
use nk_security::token::{SE_GROUP_INTEGRITY, Token, TokenType};

pub const MAGIC: &[u8; 4] = b"RTM5";
pub const VERSION: u16 = 1;
pub const ARM_KIND: u8 = 5;
pub const MAX_PAYLOAD: usize = 8192;
pub const MAX_SD: usize = 4096;
pub const MAX_GROUPS: usize = 64;
pub const MAX_PRIVILEGES: usize = 64;
/// Header bytes before the integrity digest:
/// magic(4) version(2) flags(2) kind(1) door(1) origin(1)
/// epoch(8) seq(8) dependency(32) payload_len(4).
pub const HEADER_LEN: usize = 63;
pub const INTEGRITY_LEN: usize = 32;

/// Payload origin byte for a response emitted by NK itself. The
/// booter codec also defines 0 = synthetic test and 1 = membrane
/// requests; kernel code accepts only 1 inbound and emits only 2.
pub const ORIGIN_MEMBRANE: u8 = 1;
pub const ORIGIN_NK: u8 = 2;

pub const STATUS_SUCCESS: i32 = 0;
pub const STATUS_INVALID_INFO_CLASS: i32 = -1_073_741_821; // 0xC0000003
pub const STATUS_ACCESS_DENIED: i32 = -1_073_741_790; // 0xC0000022
pub const STATUS_BUFFER_TOO_SMALL: i32 = -1_073_741_789; // 0xC0000023
pub const STATUS_NOT_SUPPORTED: i32 = -1_073_741_637; // 0xC00000BB
pub const STATUS_PRIVILEGE_NOT_HELD: i32 = -1_073_741_734; // 0xC0000061
pub const STATUS_BAD_IMPERSONATION_LEVEL: i32 = -1_073_741_717; // 0xC00000A5

const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
const GENERIC_BITS: u32 = 0xF000_0000;
/// Slice cap on enumeration-class answers NK will serve through
/// this door. Policy only in this slice -- no enumeration payload
/// crosses kind 5 yet -- so the cap is a declared bound, not a
/// measured buffer size.
pub const MAX_ENUM_CAPACITY: u32 = 1 << 20;

const INTEGRITY_RIDS: [u32; 5] = [0, 4096, 8192, 12288, 16384];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Door {
    QuerySystemInformationPolicy = 1,
    AccessCheck = 2,
    TokenIdentity = 3,
}

impl Door {
    fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            1 => Some(Self::QuerySystemInformationPolicy),
            2 => Some(Self::AccessCheck),
            3 => Some(Self::TokenIdentity),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disposition {
    LocalAllowed = 1,
    NkTruthRequired = 2,
    Refuse = 3,
    RouteKind1Spcall = 4,
}

/// Slice policy table, mirrored from the booter codec: which
/// classes this door will even discuss. `None` = unknown class,
/// fail closed. 0 Basic / 1 Processor / 3 TimeOfDay are host
/// facts Wine knows; 5 Process / 16 Handle enumerate NK-owned
/// objects; 134 Policy is kind 1 SPCall, never kind 5.
fn class_policy(info_class: u32) -> Option<Disposition> {
    match info_class {
        0 | 1 | 3 => Some(Disposition::LocalAllowed),
        5 | 16 => Some(Disposition::NkTruthRequired),
        134 => Some(Disposition::RouteKind1Spcall),
        _ => None,
    }
}

/// Identity field mask bits (`IdentityField` in the booter codec).
pub mod identity_field {
    pub const USER_SID: u32 = 1;
    pub const GROUPS: u32 = 2;
    pub const PRIVILEGES: u32 = 4;
    pub const INTEGRITY: u32 = 8;
    pub const SESSION: u32 = 16;
    pub const TOKEN_TYPE: u32 = 32;
    pub const ALL: u32 = USER_SID | GROUPS | PRIVILEGES | INTEGRITY | SESSION | TOKEN_TYPE;
}

/// Host-supplied binding: values NK does not own. The host
/// launcher chooses the epoch (monotonic across boots) and the
/// membrane dependency hash and passes them on the kernel
/// command line, as with the snapshot emission binding. A
/// request that does not match the binding gets no reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostBinding {
    pub epoch: u64,
    pub dependency_sha256: [u8; 32],
}

/// Principal reference derivation, shared byte-for-byte with the
/// booter codec (`midway_codec.principal_ref`): SHA-256 over the
/// domain string, epoch, session id, and the user SID bytes NK
/// itself holds. The membrane computes it from snapshot facts
/// (epoch/session/SID the snapshot carried); NK recomputes it
/// from the shell process's real primary token and resolves only
/// on an exact match. It names the principal without carrying a
/// token, handle, or pointer, and it dies with the epoch.
pub fn principal_ref(epoch: u64, session_id: u32, user_sid: &[u8]) -> [u8; 32] {
    let mut hasher = nk_snapshot::Sha256::new();
    hasher.update(b"rustytree-midway-principal-v1");
    hasher.update(&[0]);
    hasher.update(&epoch.to_le_bytes());
    hasher.update(&session_id.to_le_bytes());
    hasher.update(user_sid);
    hasher.finalize()
}

/// Resolves an epoch-bound principal reference hash to the real
/// NK token it names. Kernel glue owns this binding (session
/// principal -> shell/user token snapshot); the handler never
/// sees a membrane-supplied token and never returns one.
/// `None` = unknown principal, answered `STATUS_ACCESS_DENIED`
/// with no facts (existence is not leaked either way).
pub trait PrincipalResolver {
    fn resolve(&self, principal_ref: &[u8; 32], epoch: u64) -> Option<Token>;
}

/// Per-door counters, same shape the visible-hooks registry
/// declares: hits / answered / refused / failures / last status.
/// `dropped` counts frames refused with no reply (untrusted seq).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DoorCounters {
    pub hits: u64,
    pub answered: u64,
    pub refused: u64,
    pub failures: u64,
    pub last_status: Option<i32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    pub query_policy: DoorCounters,
    pub access_check: DoorCounters,
    pub token_identity: DoorCounters,
    pub dropped: u64,
}

impl Counters {
    fn door_mut(&mut self, door: Door) -> &mut DoorCounters {
        match door {
            Door::QuerySystemInformationPolicy => &mut self.query_policy,
            Door::AccessCheck => &mut self.access_check,
            Door::TokenIdentity => &mut self.token_identity,
        }
    }
}

/// The kind 5 handler. One outstanding request at a time is the
/// arm channel's rule; the handler itself is stateless apart
/// from counters -- no cache, no pending table (seq matching is
/// the booter gate's job, epoch/dependency binding is checked
/// here against the host binding).
pub struct Handler {
    binding: HostBinding,
    pub counters: Counters,
}

struct RequestFrame {
    door: Door,
    epoch: u64,
    seq: u64,
    dependency_sha256: [u8; 32],
    payload: Vec<u8>,
}

fn is_zero_hash(hash: &[u8; 32]) -> bool {
    hash.iter().all(|&b| b == 0)
}

fn u16_at(data: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(off..off + 2)?.try_into().ok()?))
}

fn u32_at(data: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(off..off + 4)?.try_into().ok()?))
}

fn u64_at(data: &[u8], off: usize) -> Option<u64> {
    Some(u64::from_le_bytes(data.get(off..off + 8)?.try_into().ok()?))
}

/// Strict request decode, mirroring the booter validator rule
/// for rule. `None` = no reply (see module contract).
fn decode_request(data: &[u8]) -> Option<RequestFrame> {
    if data.len() < HEADER_LEN + INTEGRITY_LEN {
        return None;
    }
    if &data[0..4] != MAGIC {
        return None;
    }
    if u16_at(data, 4)? != VERSION {
        return None;
    }
    if u16_at(data, 6)? != 0 {
        return None; // flags: requests only; reserved bits refused
    }
    if data[8] != ARM_KIND {
        return None;
    }
    let door = Door::from_raw(data[9])?;
    if data[10] != ORIGIN_MEMBRANE {
        return None; // synthetic/NK-origin requests never answered
    }
    let epoch = u64_at(data, 11)?;
    let seq = u64_at(data, 19)?;
    if epoch == 0 || seq == 0 {
        return None; // no zero placeholders
    }
    let dependency_sha256: [u8; 32] = data[27..59].try_into().ok()?;
    if is_zero_hash(&dependency_sha256) {
        return None;
    }
    let payload_len = u32_at(data, 59)? as usize;
    if payload_len > MAX_PAYLOAD || data.len() != HEADER_LEN + INTEGRITY_LEN + payload_len {
        return None;
    }
    let payload = &data[HEADER_LEN + INTEGRITY_LEN..];
    let mut hasher = nk_snapshot::Sha256::new();
    hasher.update(&data[..HEADER_LEN]);
    hasher.update(payload);
    if hasher.finalize() != data[HEADER_LEN..HEADER_LEN + INTEGRITY_LEN] {
        return None; // tampered/stale
    }
    Some(RequestFrame {
        door,
        epoch,
        seq,
        dependency_sha256,
        payload: payload.to_vec(),
    })
}

fn encode_response(request: &RequestFrame, payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::new();
    frame.extend_from_slice(MAGIC);
    frame.extend_from_slice(&VERSION.to_le_bytes());
    frame.extend_from_slice(&1u16.to_le_bytes()); // flags: response
    frame.push(ARM_KIND);
    frame.push(request.door as u8);
    frame.push(ORIGIN_NK);
    frame.extend_from_slice(&request.epoch.to_le_bytes());
    frame.extend_from_slice(&request.seq.to_le_bytes());
    frame.extend_from_slice(&request.dependency_sha256);
    frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    let mut hasher = nk_snapshot::Sha256::new();
    hasher.update(&frame);
    hasher.update(payload);
    frame.extend_from_slice(&hasher.finalize());
    frame.extend_from_slice(payload);
    frame
}

fn valid_sid(sid: &[u8]) -> bool {
    sid.len() >= 8 && sid[0] == 1 && sid.len() == 8 + 4 * sid[1] as usize
}

/// Mirror of the booter SD shape check; the real parse is
/// `nk_security::parse_relative` at evaluation time.
fn valid_sd_shape(sd: &[u8]) -> bool {
    if !(20..=MAX_SD).contains(&sd.len()) || sd[0] != 1 {
        return false;
    }
    let offsets = [4, 8, 12, 16].map(|off| u32_at(sd, off).unwrap_or(0));
    if offsets[0] == 0 {
        return false; // owner must be present
    }
    offsets
        .iter()
        .all(|&off| off == 0 || (20..sd.len() as u32).contains(&off))
}

impl Handler {
    pub fn new(binding: HostBinding) -> Self {
        Self {
            binding,
            counters: Counters::default(),
        }
    }

    /// Handle one inbound RTM5 request frame. Returns the
    /// response frame bytes, or `None` when the frame must be
    /// dropped with no reply (module contract).
    pub fn handle<R: PrincipalResolver>(&mut self, data: &[u8], resolver: &R) -> Option<Vec<u8>> {
        let Some(request) = decode_request(data) else {
            self.counters.dropped += 1;
            return None;
        };
        if self.binding.epoch == 0
            || is_zero_hash(&self.binding.dependency_sha256)
            || request.epoch != self.binding.epoch
            || request.dependency_sha256 != self.binding.dependency_sha256
        {
            // No binding, or a stale/foreign binding: the seq
            // belongs to another epoch's pending table. No reply.
            self.counters.dropped += 1;
            return None;
        }
        self.counters.door_mut(request.door).hits += 1;
        let (status, payload) = match request.door {
            Door::QuerySystemInformationPolicy => self.query_policy(&request),
            Door::AccessCheck => self.access_check(&request, resolver),
            Door::TokenIdentity => self.token_identity(&request, resolver),
        };
        let Some(payload) = payload else {
            // Body did not decode under the strict shape rules:
            // untrusted, drop with no reply.
            self.counters.dropped += 1;
            return None;
        };
        let counters = self.counters.door_mut(request.door);
        counters.answered += 1;
        counters.last_status = Some(status);
        if status != STATUS_SUCCESS {
            counters.failures += 1;
            if status == STATUS_NOT_SUPPORTED || status == STATUS_INVALID_INFO_CLASS {
                counters.refused += 1;
            }
        }
        Some(encode_response(&request, &payload))
    }

    /// Door 1. Body: info_class u32, requested_capacity u32,
    /// program_sha256 32B. Reply: nt_status i32, info_class u32,
    /// max_capacity u32, disposition u8.
    fn query_policy(&self, request: &RequestFrame) -> (i32, Option<Vec<u8>>) {
        let payload = &request.payload;
        if payload.len() != 40 {
            return (STATUS_NOT_SUPPORTED, None);
        }
        let info_class = u32_at(payload, 0).unwrap_or(0);
        let requested_capacity = u32_at(payload, 4).unwrap_or(0);
        let program: [u8; 32] = payload[8..40].try_into().unwrap_or([0; 32]);
        if info_class > 0xFFFF || requested_capacity == 0 || is_zero_hash(&program) {
            return (STATUS_NOT_SUPPORTED, None);
        }
        let (status, disposition, max_capacity) = match class_policy(info_class) {
            None => (STATUS_INVALID_INFO_CLASS, Disposition::Refuse, 0),
            Some(Disposition::RouteKind1Spcall) => {
                (STATUS_NOT_SUPPORTED, Disposition::RouteKind1Spcall, 0)
            }
            Some(Disposition::LocalAllowed) => (
                STATUS_SUCCESS,
                Disposition::LocalAllowed,
                requested_capacity,
            ),
            Some(Disposition::NkTruthRequired) => (
                STATUS_SUCCESS,
                Disposition::NkTruthRequired,
                MAX_ENUM_CAPACITY,
            ),
            Some(Disposition::Refuse) => (STATUS_NOT_SUPPORTED, Disposition::Refuse, 0),
        };
        let mut body = Vec::new();
        body.extend_from_slice(&status.to_le_bytes());
        body.extend_from_slice(&info_class.to_le_bytes());
        body.extend_from_slice(&max_capacity.to_le_bytes());
        body.push(disposition as u8);
        (status, Some(body))
    }

    /// Door 2. Body: principal_ref 32B, desired_access u32,
    /// generic_mapping 4*u32, sd_len u16, SD bytes. Reply:
    /// nt_status i32, granted_access u32, privileges_used count
    /// u16, then that many privilege LUIDs (u64 constants).
    fn access_check<R: PrincipalResolver>(
        &self,
        request: &RequestFrame,
        resolver: &R,
    ) -> (i32, Option<Vec<u8>>) {
        let payload = &request.payload;
        let reply = |status: i32, granted: u32, privileges: &[u64]| {
            let mut body = Vec::new();
            body.extend_from_slice(&status.to_le_bytes());
            body.extend_from_slice(&granted.to_le_bytes());
            body.extend_from_slice(&(privileges.len() as u16).to_le_bytes());
            for luid in privileges {
                body.extend_from_slice(&luid.to_le_bytes());
            }
            (status, Some(body))
        };
        if payload.len() < 32 + 4 + 16 + 2 {
            return (STATUS_NOT_SUPPORTED, None);
        }
        let principal_ref: [u8; 32] = payload[0..32].try_into().unwrap_or([0; 32]);
        let desired = u32_at(payload, 32).unwrap_or(0);
        let mapping = GenericMapping {
            read: u32_at(payload, 36).unwrap_or(0),
            write: u32_at(payload, 40).unwrap_or(0),
            execute: u32_at(payload, 44).unwrap_or(0),
            all: u32_at(payload, 48).unwrap_or(0),
        };
        let sd_len = u16_at(payload, 52).unwrap_or(0) as usize;
        if is_zero_hash(&principal_ref)
            || desired == 0
            || desired & MAXIMUM_ALLOWED != 0
            || payload.len() != 54 + sd_len
        {
            return (STATUS_NOT_SUPPORTED, None);
        }
        let sd = &payload[54..];
        if !valid_sd_shape(sd) {
            return (STATUS_NOT_SUPPORTED, None);
        }
        if desired & GENERIC_BITS != 0 {
            // Slice contract: desired must be specific rights.
            // A generic-mapped grant could exceed the desired mask
            // the booter gate coherence-checks, so this is honest
            // unsupported, not a masked-down fake grant.
            return reply(STATUS_NOT_SUPPORTED, 0, &[]);
        }
        let Some(token) = resolver.resolve(&principal_ref, request.epoch) else {
            return reply(STATUS_ACCESS_DENIED, 0, &[]);
        };
        let Some(descriptor) = nk_security::parse_relative(sd) else {
            // Shape-valid but unparseable descriptor: fail closed,
            // same as the kernel subject check.
            return reply(STATUS_ACCESS_DENIED, 0, &[]);
        };
        let impersonation_level = match token.token_type {
            TokenType::Impersonation => Some(token.impersonation_level),
            TokenType::Primary => None,
        };
        let outcome = access_check(&Request {
            token: &token,
            impersonation_level,
            descriptor: &descriptor,
            desired,
            previously_granted: 0,
            mapping,
            kernel_mode: false,
        });
        let status = match outcome.status {
            Status::Success => STATUS_SUCCESS,
            Status::AccessDenied => STATUS_ACCESS_DENIED,
            Status::PrivilegeNotHeld => STATUS_PRIVILEGE_NOT_HELD,
            Status::BadImpersonationLevel => STATUS_BAD_IMPERSONATION_LEVEL,
        };
        if status != STATUS_SUCCESS {
            return reply(status, 0, &[]);
        }
        if outcome.granted == 0 || outcome.granted & !desired != 0 {
            // The engine granting nothing, or rights outside the
            // specific desired mask, is not a success this slice
            // may report. Deny honestly rather than trim.
            return reply(STATUS_ACCESS_DENIED, 0, &[]);
        }
        if outcome.privileges.len() > MAX_PRIVILEGES {
            return reply(STATUS_BUFFER_TOO_SMALL, 0, &[]);
        }
        reply(STATUS_SUCCESS, outcome.granted, &outcome.privileges)
    }

    /// Door 3. Body: principal_ref 32B, requested_fields u32.
    /// Reply: nt_status i32, fields_present u32, user_sid
    /// (u16 len + bytes), groups (u16 count; per group u16 len +
    /// SID + attributes u32), privileges (u16 count; per entry
    /// LUID u64 + attributes u32), integrity_rid u32, session_id
    /// u32, token_type u32, impersonation_level u8, reserved u8.
    /// Every fact is read from the resolved NK token; a fact NK
    /// cannot truthfully state fails the whole request with no
    /// facts attached (fields_present must equal requested).
    fn token_identity<R: PrincipalResolver>(
        &self,
        request: &RequestFrame,
        resolver: &R,
    ) -> (i32, Option<Vec<u8>>) {
        let payload = &request.payload;
        let fail = |status: i32| {
            let mut body = Vec::new();
            body.extend_from_slice(&status.to_le_bytes());
            body.extend_from_slice(&0u32.to_le_bytes()); // fields_present
            body.extend_from_slice(&0u16.to_le_bytes()); // user_sid len
            body.extend_from_slice(&0u16.to_le_bytes()); // groups count
            body.extend_from_slice(&0u16.to_le_bytes()); // privileges count
            body.extend_from_slice(&0u32.to_le_bytes()); // integrity_rid
            body.extend_from_slice(&0u32.to_le_bytes()); // session_id
            body.extend_from_slice(&0u32.to_le_bytes()); // token_type
            body.push(0); // impersonation_level
            body.push(0); // reserved
            (status, Some(body))
        };
        if payload.len() != 36 {
            return (STATUS_NOT_SUPPORTED, None);
        }
        let principal_ref: [u8; 32] = payload[0..32].try_into().unwrap_or([0; 32]);
        let requested = u32_at(payload, 32).unwrap_or(0);
        if is_zero_hash(&principal_ref) || requested == 0 || requested & !identity_field::ALL != 0 {
            return (STATUS_NOT_SUPPORTED, None);
        }
        let Some(token) = resolver.resolve(&principal_ref, request.epoch) else {
            return fail(STATUS_ACCESS_DENIED);
        };

        let want = |field: u32| requested & field != 0;
        let user_sid: &[u8] = if want(identity_field::USER_SID) {
            let sid = token.user.sid.as_bytes();
            if !valid_sid(sid) {
                return fail(STATUS_NOT_SUPPORTED);
            }
            sid
        } else {
            &[]
        };
        if want(identity_field::GROUPS) && token.groups.len() > MAX_GROUPS {
            return fail(STATUS_BUFFER_TOO_SMALL);
        }
        if want(identity_field::PRIVILEGES) && token.privileges.len() > MAX_PRIVILEGES {
            return fail(STATUS_BUFFER_TOO_SMALL);
        }
        let integrity_rid = if want(identity_field::INTEGRITY) {
            // The integrity label is the group carrying
            // SE_GROUP_INTEGRITY; its last subauthority is the RID.
            let label = token
                .groups
                .iter()
                .find(|g| g.attributes & SE_GROUP_INTEGRITY != 0);
            let Some(label) = label else {
                return fail(STATUS_NOT_SUPPORTED);
            };
            let sid = label.sid.as_bytes();
            if !valid_sid(sid) || sid[1] == 0 {
                return fail(STATUS_NOT_SUPPORTED);
            }
            let rid = u32_at(sid, sid.len() - 4).unwrap_or(0);
            if !INTEGRITY_RIDS.contains(&rid) {
                return fail(STATUS_NOT_SUPPORTED);
            }
            rid
        } else {
            0
        };
        let session_id = if want(identity_field::SESSION) {
            if token.session_id == 0 {
                // Session 0 is real (SYSTEM/services) but the
                // slice codec refuses session_id 0 on success:
                // the midway principal is the session user.
                // Refuse honestly instead of inventing a session.
                return fail(STATUS_NOT_SUPPORTED);
            }
            token.session_id
        } else {
            0
        };
        let (token_type, impersonation_level) = if want(identity_field::TOKEN_TYPE) {
            match token.token_type {
                TokenType::Primary => (1u32, 0u8),
                TokenType::Impersonation => {
                    if token.impersonation_level > 3 {
                        return fail(STATUS_NOT_SUPPORTED);
                    }
                    (2u32, token.impersonation_level as u8)
                }
            }
        } else {
            (0, 0)
        };

        let mut body = Vec::new();
        body.extend_from_slice(&STATUS_SUCCESS.to_le_bytes());
        body.extend_from_slice(&requested.to_le_bytes());
        body.extend_from_slice(&(user_sid.len() as u16).to_le_bytes());
        body.extend_from_slice(user_sid);
        if want(identity_field::GROUPS) {
            body.extend_from_slice(&(token.groups.len() as u16).to_le_bytes());
            for group in &token.groups {
                let sid = group.sid.as_bytes();
                if !valid_sid(sid) {
                    return fail(STATUS_NOT_SUPPORTED);
                }
                body.extend_from_slice(&(sid.len() as u16).to_le_bytes());
                body.extend_from_slice(sid);
                body.extend_from_slice(&group.attributes.to_le_bytes());
            }
        } else {
            body.extend_from_slice(&0u16.to_le_bytes());
        }
        if want(identity_field::PRIVILEGES) {
            body.extend_from_slice(&(token.privileges.len() as u16).to_le_bytes());
            for privilege in &token.privileges {
                body.extend_from_slice(&privilege.luid.to_le_bytes());
                body.extend_from_slice(&privilege.attributes.to_le_bytes());
            }
        } else {
            body.extend_from_slice(&0u16.to_le_bytes());
        }
        body.extend_from_slice(&integrity_rid.to_le_bytes());
        body.extend_from_slice(&session_id.to_le_bytes());
        body.extend_from_slice(&token_type.to_le_bytes());
        body.push(impersonation_level);
        body.push(0); // reserved
        if body.len() > MAX_PAYLOAD {
            return fail(STATUS_BUFFER_TOO_SMALL);
        }
        (STATUS_SUCCESS, Some(body))
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use alloc::vec;

    // Cross-language vectors generated by the booter codec
    // (midway_fixture.py, membrane origin, epoch 7). If these
    // stop decoding, the two codecs have drifted.
    const DEP_HEX: &str = "d4e78b36e23763d06e4a2ed8881d704c8bbc9ddff06f5af335292bbb327b5aab";
    const PRINCIPAL_HEX: &str = "dee4f5c2554a2849e4bb7f1907aeab8dc72609c72cb7819b5e006053e32237eb";
    const QUERY5_HEX: &str = "52544d350100000005010107000000000000000b00000000000000d4e78b36e23763d06e4a2ed8881d704c8bbc9ddff06f5af335292bbb327b5aab28000000873d299239117d057e18f591a50325fd353f6dbe04ab9e684aee29368ee2c79c0500000000100000d1830bdb588095ea8683da3e95ab1817ad212e84d58ad5d50dd2aa070f4d1f9b";
    const QUERY134_HEX: &str = "52544d350100000005010107000000000000000c00000000000000d4e78b36e23763d06e4a2ed8881d704c8bbc9ddff06f5af335292bbb327b5aab28000000a6799917b5d421a603d2e21cdd603cb5ce7b7d96711c47f1e4771cd63d3472018600000000100000d1830bdb588095ea8683da3e95ab1817ad212e84d58ad5d50dd2aa070f4d1f9b";
    const ACCESS_HEX: &str = "52544d350100000005020107000000000000000d00000000000000d4e78b36e23763d06e4a2ed8881d704c8bbc9ddff06f5af335292bbb327b5aab560000005451b34b9c6e23e4decef8a2b6bff06d4b7bb12891f26e5c7529652d3d87dd0bdee4f5c2554a2849e4bb7f1907aeab8dc72609c72cb7819b5e006053e32237eb19000200010000000200000004000000ff010f0020000100008014000000000000000000000000000000010100000000000512000000";
    const IDENTITY_HEX: &str = "52544d350100000005030107000000000000000e00000000000000d4e78b36e23763d06e4a2ed8881d704c8bbc9ddff06f5af335292bbb327b5aab2400000041abc957604be86566b0f806c4b94bf87ccda96fe260ed2e954b29fa6e8181dddee4f5c2554a2849e4bb7f1907aeab8dc72609c72cb7819b5e006053e32237eb39000000";

    fn unhex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect()
    }

    fn hash32(text: &str) -> [u8; 32] {
        unhex(text).try_into().unwrap()
    }

    fn handler() -> Handler {
        Handler::new(HostBinding {
            epoch: 7,
            dependency_sha256: hash32(DEP_HEX),
        })
    }

    /// Test resolver: the fixture principal resolves to a
    /// session-user-shaped token derived from the SYSTEM token
    /// template with session/integrity adjusted. Test fixture
    /// only -- production resolution is kernel glue binding the
    /// reference to the real session token.
    struct FixtureResolver;
    impl PrincipalResolver for FixtureResolver {
        fn resolve(&self, principal_ref: &[u8; 32], epoch: u64) -> Option<Token> {
            if epoch != 7 || *principal_ref != hash32(PRINCIPAL_HEX) {
                return None;
            }
            let mut token = Token::system();
            token.session_id = 1;
            Some(token)
        }
    }

    struct NoResolver;
    impl PrincipalResolver for NoResolver {
        fn resolve(&self, _principal_ref: &[u8; 32], _epoch: u64) -> Option<Token> {
            None
        }
    }

    fn response_payload(frame: &[u8]) -> &[u8] {
        assert_eq!(&frame[0..4], MAGIC);
        assert_eq!(u16_at(frame, 6), Some(1), "response flag");
        assert_eq!(frame[8], ARM_KIND);
        assert_eq!(frame[10], ORIGIN_NK);
        let payload = &frame[HEADER_LEN + INTEGRITY_LEN..];
        let mut hasher = nk_snapshot::Sha256::new();
        hasher.update(&frame[..HEADER_LEN]);
        hasher.update(payload);
        assert_eq!(
            hasher.finalize(),
            frame[HEADER_LEN..HEADER_LEN + INTEGRITY_LEN]
        );
        payload
    }

    #[test]
    fn query_policy_class5_nk_truth_required() {
        let mut h = handler();
        let frame = h.handle(&unhex(QUERY5_HEX), &FixtureResolver).unwrap();
        assert_eq!(u64_at(&frame, 19), Some(11), "seq echoed");
        let payload = response_payload(&frame);
        assert_eq!(payload.len(), 13);
        assert_eq!(i32::from_le_bytes(payload[0..4].try_into().unwrap()), 0);
        assert_eq!(u32_at(payload, 4), Some(5));
        assert_eq!(u32_at(payload, 8), Some(MAX_ENUM_CAPACITY));
        assert_eq!(payload[12], Disposition::NkTruthRequired as u8);
        assert_eq!(h.counters.query_policy.answered, 1);
    }

    #[test]
    fn query_policy_class134_routes_kind1() {
        let mut h = handler();
        let frame = h.handle(&unhex(QUERY134_HEX), &FixtureResolver).unwrap();
        let payload = response_payload(&frame);
        assert_eq!(
            i32::from_le_bytes(payload[0..4].try_into().unwrap()),
            STATUS_NOT_SUPPORTED
        );
        assert_eq!(u32_at(payload, 8), Some(0));
        assert_eq!(payload[12], Disposition::RouteKind1Spcall as u8);
        assert_eq!(h.counters.query_policy.refused, 1);
    }

    #[test]
    fn access_check_against_real_token_engine() {
        // Fixture SD: self-relative, owner S-1-5-18, no DACL.
        // Desired 0x20019 specific rights. The nk_security engine
        // decides; handler must report its grant verbatim.
        let mut h = handler();
        let frame = h.handle(&unhex(ACCESS_HEX), &FixtureResolver).unwrap();
        let payload = response_payload(&frame);
        let status = i32::from_le_bytes(payload[0..4].try_into().unwrap());
        let granted = u32_at(payload, 4).unwrap();
        if status == STATUS_SUCCESS {
            assert_ne!(granted, 0);
            assert_eq!(granted & !0x0002_0019, 0, "grant subset of desired");
        } else {
            assert_eq!(granted, 0);
        }
        assert_eq!(h.counters.access_check.answered, 1);
    }

    /// Build a membrane access-check request frame whose SD has
    /// a real DACL: one ACCESS_ALLOWED ACE granting `ace_mask`
    /// to Everyone (S-1-1-0), owner S-1-5-18.
    fn access_request_with_dacl(desired: u32, ace_mask: u32, seq: u64) -> Vec<u8> {
        let owner: [u8; 12] = [1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0];
        let everyone: [u8; 12] = [1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        let mut ace = vec![0u8, 0]; // ACCESS_ALLOWED, no flags
        ace.extend_from_slice(&((8 + everyone.len()) as u16).to_le_bytes());
        ace.extend_from_slice(&ace_mask.to_le_bytes());
        ace.extend_from_slice(&everyone);
        let mut dacl = vec![2u8, 0];
        dacl.extend_from_slice(&((8 + ace.len()) as u16).to_le_bytes());
        dacl.extend_from_slice(&1u16.to_le_bytes()); // ace count
        dacl.extend_from_slice(&0u16.to_le_bytes());
        dacl.extend_from_slice(&ace);
        let mut sd = Vec::new();
        sd.extend_from_slice(&[1u8, 0]);
        sd.extend_from_slice(&0x8004u16.to_le_bytes()); // self-relative + DACL present
        sd.extend_from_slice(&20u32.to_le_bytes()); // owner offset
        sd.extend_from_slice(&0u32.to_le_bytes()); // group
        sd.extend_from_slice(&0u32.to_le_bytes()); // sacl
        sd.extend_from_slice(&((20 + owner.len()) as u32).to_le_bytes()); // dacl
        sd.extend_from_slice(&owner);
        sd.extend_from_slice(&dacl);

        let mut payload = Vec::new();
        payload.extend_from_slice(&hash32(PRINCIPAL_HEX));
        payload.extend_from_slice(&desired.to_le_bytes());
        for v in [0x1u32, 0x2, 0x4, 0xF01FF] {
            payload.extend_from_slice(&v.to_le_bytes());
        }
        payload.extend_from_slice(&(sd.len() as u16).to_le_bytes());
        payload.extend_from_slice(&sd);

        let mut frame = Vec::new();
        frame.extend_from_slice(MAGIC);
        frame.extend_from_slice(&VERSION.to_le_bytes());
        frame.extend_from_slice(&0u16.to_le_bytes());
        frame.push(ARM_KIND);
        frame.push(Door::AccessCheck as u8);
        frame.push(ORIGIN_MEMBRANE);
        frame.extend_from_slice(&7u64.to_le_bytes());
        frame.extend_from_slice(&seq.to_le_bytes());
        frame.extend_from_slice(&hash32(DEP_HEX));
        frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        let mut hasher = nk_snapshot::Sha256::new();
        hasher.update(&frame);
        hasher.update(&payload);
        frame.extend_from_slice(&hasher.finalize());
        frame.extend_from_slice(&payload);
        frame
    }

    #[test]
    fn access_check_real_dacl_grants_and_denies() {
        let mut h = handler();
        // DACL grants mask 0x1 to Everyone; ask 0x1 -> granted.
        let frame = h
            .handle(&access_request_with_dacl(0x1, 0x1, 21), &FixtureResolver)
            .unwrap();
        let payload = response_payload(&frame);
        assert_eq!(i32::from_le_bytes(payload[0..4].try_into().unwrap()), 0);
        assert_eq!(u32_at(payload, 4), Some(0x1));
        // Same DACL; ask 0x2 -> denied, zero granted.
        let frame = h
            .handle(&access_request_with_dacl(0x2, 0x1, 22), &FixtureResolver)
            .unwrap();
        let payload = response_payload(&frame);
        assert_eq!(
            i32::from_le_bytes(payload[0..4].try_into().unwrap()),
            STATUS_ACCESS_DENIED
        );
        assert_eq!(u32_at(payload, 4), Some(0));
        // Generic desired bits: honest unsupported in this slice.
        let frame = h
            .handle(
                &access_request_with_dacl(0x8000_0000, 0x1, 23),
                &FixtureResolver,
            )
            .unwrap();
        let payload = response_payload(&frame);
        assert_eq!(
            i32::from_le_bytes(payload[0..4].try_into().unwrap()),
            STATUS_NOT_SUPPORTED
        );
        assert_eq!(u32_at(payload, 4), Some(0));
    }

    #[test]
    fn access_check_unknown_principal_denied_no_facts() {
        let mut h = handler();
        let frame = h.handle(&unhex(ACCESS_HEX), &NoResolver).unwrap();
        let payload = response_payload(&frame);
        assert_eq!(
            i32::from_le_bytes(payload[0..4].try_into().unwrap()),
            STATUS_ACCESS_DENIED
        );
        assert_eq!(u32_at(payload, 4), Some(0));
        assert_eq!(u16_at(payload, 8), Some(0));
    }

    #[test]
    fn token_identity_facts_from_token_only() {
        let mut h = handler();
        let frame = h.handle(&unhex(IDENTITY_HEX), &FixtureResolver).unwrap();
        let payload = response_payload(&frame);
        assert_eq!(i32::from_le_bytes(payload[0..4].try_into().unwrap()), 0);
        // fields_present == requested 0x39
        assert_eq!(u32_at(payload, 4), Some(0x39));
        // user SID = S-1-5-18 (SYSTEM template user), 12 bytes
        assert_eq!(u16_at(payload, 8), Some(12));
        assert_eq!(payload[10], 1);
        assert_eq!(payload[11], 1);
        let tail = &payload[payload.len() - 14..];
        assert_eq!(u32_at(tail, 0), Some(16384), "system integrity RID");
        assert_eq!(u32_at(tail, 4), Some(1), "session");
        assert_eq!(u32_at(tail, 8), Some(1), "primary token");
    }

    #[test]
    fn token_identity_unknown_principal_no_facts() {
        let mut h = handler();
        let frame = h.handle(&unhex(IDENTITY_HEX), &NoResolver).unwrap();
        let payload = response_payload(&frame);
        assert_eq!(
            i32::from_le_bytes(payload[0..4].try_into().unwrap()),
            STATUS_ACCESS_DENIED
        );
        assert_eq!(u32_at(payload, 4), Some(0), "no fields present");
    }

    #[test]
    fn tampered_frame_dropped_no_reply() {
        let mut h = handler();
        let mut frame = unhex(QUERY5_HEX);
        let last = frame.len() - 1;
        frame[last] ^= 0xFF;
        assert!(h.handle(&frame, &FixtureResolver).is_none());
        assert_eq!(h.counters.dropped, 1);
    }

    #[test]
    fn synthetic_origin_dropped_no_reply() {
        let mut h = handler();
        let mut frame = unhex(QUERY5_HEX);
        frame[10] = 0; // synthetic origin; also breaks integrity
        assert!(h.handle(&frame, &FixtureResolver).is_none());
        assert_eq!(h.counters.dropped, 1);
    }

    #[test]
    fn epoch_mismatch_dropped_no_reply() {
        let mut h = Handler::new(HostBinding {
            epoch: 8,
            dependency_sha256: hash32(DEP_HEX),
        });
        assert!(h.handle(&unhex(QUERY5_HEX), &FixtureResolver).is_none());
        assert_eq!(h.counters.dropped, 1);
    }

    #[test]
    fn zero_binding_dropped_no_reply() {
        let mut h = Handler::new(HostBinding {
            epoch: 0,
            dependency_sha256: [0; 32],
        });
        assert!(h.handle(&unhex(QUERY5_HEX), &FixtureResolver).is_none());
        assert_eq!(h.counters.dropped, 1);
    }

    #[test]
    fn response_shaped_frame_dropped() {
        let mut h = handler();
        let reply = h.handle(&unhex(QUERY5_HEX), &FixtureResolver).unwrap();
        // Feeding NK's own response back in: flags=1, origin=NK.
        assert!(h.handle(&reply, &FixtureResolver).is_none());
    }

    #[test]
    fn session0_identity_refused_honestly() {
        struct SystemResolver;
        impl PrincipalResolver for SystemResolver {
            fn resolve(&self, principal_ref: &[u8; 32], _epoch: u64) -> Option<Token> {
                (*principal_ref == hash32(PRINCIPAL_HEX)).then(Token::system)
            }
        }
        let mut h = handler();
        let frame = h.handle(&unhex(IDENTITY_HEX), &SystemResolver).unwrap();
        let payload = response_payload(&frame);
        assert_eq!(
            i32::from_le_bytes(payload[0..4].try_into().unwrap()),
            STATUS_NOT_SUPPORTED
        );
        assert_eq!(u32_at(payload, 4), Some(0), "no facts on failure");
    }

    #[test]
    fn print_response_vectors() {
        // Cross-language proof harness: run with --nocapture and
        // feed the hex to the booter midway_codec gate. The
        // resolver token is the test fixture above, so these
        // frames must never be presented as NK assist evidence.
        let mut h = handler();
        for (name, hex) in [
            ("query5", QUERY5_HEX),
            ("query134", QUERY134_HEX),
            ("access", ACCESS_HEX),
            ("identity", IDENTITY_HEX),
        ] {
            let frame = h.handle(&unhex(hex), &FixtureResolver).unwrap();
            let hex: alloc::string::String =
                frame.iter().map(|b| alloc::format!("{b:02x}")).collect();
            std::println!("RTM5RESP {name} {hex}");
        }
    }

    #[test]
    fn principal_ref_matches_booter_derivation() {
        // Vector computed by midway_codec.principal_ref (Python):
        // epoch 7, session 1, user SID S-1-5-21-1-2-3-1000.
        let sid: [u8; 28] = [
            1, 5, 0, 0, 0, 0, 0, 5, 21, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 232, 3, 0,
            0,
        ];
        assert_eq!(
            principal_ref(7, 1, &sid),
            hash32("984201ad7d62e7e089e77335bf1b1471fa93221b95b011b0a2fc3d35e530eb0f")
        );
        // Epoch-bound: another epoch is another principal.
        assert_ne!(principal_ref(8, 1, &sid), principal_ref(7, 1, &sid));
    }

    #[test]
    fn counters_shape() {
        let mut h = handler();
        let _ = h.handle(&unhex(QUERY5_HEX), &FixtureResolver);
        let _ = h.handle(&unhex(ACCESS_HEX), &NoResolver);
        let _ = h.handle(&[0u8; 10], &FixtureResolver);
        assert_eq!(h.counters.query_policy.hits, 1);
        assert_eq!(h.counters.access_check.failures, 1);
        assert_eq!(h.counters.dropped, 1);
    }
}
