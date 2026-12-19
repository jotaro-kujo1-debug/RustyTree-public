//! Token snapshot validator: structural checks on a captured token's
//! session, integrity level, group list, privilege list, and logon SID.
//!
//! Original, std-only, self-contained. This validates a *snapshot* (plain
//! data copied out of a token query), it does not open a token, talk to a
//! kernel, or decide access. Callers feed it what they read; it answers
//! whether that data is internally consistent and inside sane bounds.
//!
//! Policy choices, stated plainly so nobody mistakes them for NT law:
//!
//! * Session 0 is rejected by default. Real Windows runs services in
//!   session 0 legitimately; this validator is for a user-session token
//!   and fails closed instead of silently accepting a session-0 fallback.
//!   [`Policy::allow_session_zero`] lifts that one check explicitly.
//! * Integrity RIDs must name a known level exactly (Untrusted, Low,
//!   Medium, MediumPlus, High, System, ProtectedProcess). A RID between
//!   levels is rejected unless [`Policy::allow_custom_integrity`] is set,
//!   and anything above ProtectedProcess is always rejected.
//! * Group/privilege count caps are validator bounds against corrupt or
//!   runaway snapshots, not claimed kernel limits.
//! * Unknown attribute bits are rejected, never masked off: a bit this
//!   code does not understand is a reason to stop, not to guess.
//!
//! [`TokenSnapshot::validate`] returns the first issue;
//! [`TokenSnapshot::validate_all`] collects every issue it can find, in a
//! deterministic order (session, user, integrity, logon, groups,
//! privileges, token type), so a caller can log the whole picture at once.

use std::collections::BTreeSet;
use std::fmt;

/// Most subauthorities a SID may carry.
pub const MAX_SUBAUTHORITIES: usize = 15;
/// Largest identifier authority (48-bit field).
pub const MAX_AUTHORITY: u64 = (1 << 48) - 1;
/// Default cap on groups in one snapshot.
pub const MAX_GROUPS: usize = 512;
/// Default cap on privileges in one snapshot.
pub const MAX_PRIVILEGES: usize = 64;

// ---------------------------------------------------------------- SID

/// A security identifier: revision, 48-bit authority, subauthorities.
/// Rendered in the usual `S-<rev>-<authority>-<sub>-...` text form.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sid {
    pub revision: u8,
    pub authority: u64,
    pub subauthorities: Vec<u32>,
}

impl Sid {
    pub fn new(revision: u8, authority: u64, subauthorities: Vec<u32>) -> Result<Self, Issue> {
        let sid = Self { revision, authority, subauthorities };
        sid.check_shape()?;
        Ok(sid)
    }
    /// NT authority (`S-1-5-...`) SID from its subauthorities.
    pub fn nt(subauthorities: Vec<u32>) -> Result<Self, Issue> {
        Self::new(1, 5, subauthorities)
    }
    /// Integrity-label SID `S-1-16-<rid>`.
    pub fn integrity(rid: u32) -> Self {
        Self { revision: 1, authority: 16, subauthorities: vec![rid] }
    }
    /// Logon SID `S-1-5-5-<luid high>-<luid low>` for a logon session LUID.
    pub fn logon(luid: u64) -> Self {
        Self { revision: 1, authority: 5, subauthorities: vec![5, (luid >> 32) as u32, luid as u32] }
    }
    /// Parse `S-1-5-21-...` text. Every field must be plain decimal;
    /// signs, hex, empty fields, and trailing junk are rejected.
    pub fn parse(text: &str) -> Result<Self, Issue> {
        let bad = || Issue::BadSid(text.to_string());
        let mut parts = text.split('-');
        if parts.next() != Some("S") { return Err(bad()); }
        let fields: Vec<&str> = parts.collect();
        if fields.len() < 3 { return Err(bad()); }
        let num = |s: &str| -> Result<u64, Issue> {
            if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) { return Err(bad()); }
            // Reject leading zeros ("01") so one SID has one spelling.
            if s.len() > 1 && s.starts_with('0') { return Err(bad()); }
            s.parse::<u64>().map_err(|_| bad())
        };
        let revision = u8::try_from(num(fields[0])?).map_err(|_| bad())?;
        let authority = num(fields[1])?;
        let mut subauthorities = Vec::new();
        for f in &fields[2..] {
            subauthorities.push(u32::try_from(num(f)?).map_err(|_| bad())?);
        }
        Self::new(revision, authority, subauthorities).map_err(|_| bad())
    }
    /// Structural shape only: revision, authority width, subauthority count.
    pub fn check_shape(&self) -> Result<(), Issue> {
        if self.revision != 1 {
            return Err(Issue::BadSid(format!("{self} (revision {})", self.revision)));
        }
        if self.authority > MAX_AUTHORITY || self.subauthorities.is_empty()
            || self.subauthorities.len() > MAX_SUBAUTHORITIES {
            return Err(Issue::BadSid(self.to_string()));
        }
        Ok(())
    }
    /// Last subauthority (the RID for account/group SIDs).
    pub fn rid(&self) -> Option<u32> { self.subauthorities.last().copied() }
    /// True for the logon SID shape `S-1-5-5-<hi>-<lo>` exactly.
    pub fn is_logon(&self) -> bool {
        self.revision == 1 && self.authority == 5
            && self.subauthorities.len() == 3 && self.subauthorities[0] == 5
    }
    /// The logon LUID packed in a logon SID, if this is one.
    pub fn logon_luid(&self) -> Option<u64> {
        if self.is_logon() {
            Some(((self.subauthorities[1] as u64) << 32) | self.subauthorities[2] as u64)
        } else { None }
    }
    /// True for the integrity SID shape `S-1-16-<rid>` exactly.
    pub fn is_integrity(&self) -> bool {
        self.revision == 1 && self.authority == 16 && self.subauthorities.len() == 1
    }
    pub fn integrity_rid(&self) -> Option<u32> {
        if self.is_integrity() { Some(self.subauthorities[0]) } else { None }
    }
}

impl fmt::Display for Sid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "S-{}-{}", self.revision, self.authority)?;
        for sub in &self.subauthorities { write!(f, "-{sub}")?; }
        Ok(())
    }
}
impl fmt::Debug for Sid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{self}") }
}

// ------------------------------------------------------- integrity level

/// A known mandatory-integrity level, by its RID.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum IntegrityLevel {
    Untrusted, Low, Medium, MediumPlus, High, System, ProtectedProcess,
}

impl IntegrityLevel {
    pub const ALL: [Self; 7] = [
        Self::Untrusted, Self::Low, Self::Medium, Self::MediumPlus,
        Self::High, Self::System, Self::ProtectedProcess,
    ];
    pub const fn rid(self) -> u32 {
        match self {
            Self::Untrusted => 0x0000, Self::Low => 0x1000, Self::Medium => 0x2000,
            Self::MediumPlus => 0x2100, Self::High => 0x3000, Self::System => 0x4000,
            Self::ProtectedProcess => 0x5000,
        }
    }
    /// Exact-level lookup; a RID between levels is `None`, not rounded.
    pub fn from_rid(rid: u32) -> Option<Self> {
        Self::ALL.iter().copied().find(|level| level.rid() == rid)
    }
    /// Highest known level at or below `rid` (for labelling custom RIDs).
    pub fn floor_of(rid: u32) -> Option<Self> {
        Self::ALL.iter().copied().filter(|level| level.rid() <= rid).last()
    }
    pub fn sid(self) -> Sid { Sid::integrity(self.rid()) }
    pub const fn name(self) -> &'static str {
        match self {
            Self::Untrusted => "Untrusted", Self::Low => "Low", Self::Medium => "Medium",
            Self::MediumPlus => "MediumPlus", Self::High => "High", Self::System => "System",
            Self::ProtectedProcess => "ProtectedProcess",
        }
    }
}

// ------------------------------------------------------------- privilege

pub const PRIV_ENABLED_BY_DEFAULT: u32 = 0x0000_0001;
pub const PRIV_ENABLED: u32 = 0x0000_0002;
pub const PRIV_REMOVED: u32 = 0x0000_0004;
pub const PRIV_USED_FOR_ACCESS: u32 = 0x8000_0000;
const PRIV_KNOWN_ATTRS: u32 =
    PRIV_ENABLED_BY_DEFAULT | PRIV_ENABLED | PRIV_REMOVED | PRIV_USED_FOR_ACCESS;

/// Known privilege LUID low parts and their names. High part must be 0.
const PRIVILEGE_NAMES: &[(u32, &str)] = &[
    (2, "SeCreateTokenPrivilege"), (3, "SeAssignPrimaryTokenPrivilege"),
    (4, "SeLockMemoryPrivilege"), (5, "SeIncreaseQuotaPrivilege"),
    (6, "SeMachineAccountPrivilege"), (7, "SeTcbPrivilege"),
    (8, "SeSecurityPrivilege"), (9, "SeTakeOwnershipPrivilege"),
    (10, "SeLoadDriverPrivilege"), (11, "SeSystemProfilePrivilege"),
    (12, "SeSystemtimePrivilege"), (13, "SeProfileSingleProcessPrivilege"),
    (14, "SeIncreaseBasePriorityPrivilege"), (15, "SeCreatePagefilePrivilege"),
    (16, "SeCreatePermanentPrivilege"), (17, "SeBackupPrivilege"),
    (18, "SeRestorePrivilege"), (19, "SeShutdownPrivilege"),
    (20, "SeDebugPrivilege"), (21, "SeAuditPrivilege"),
    (22, "SeSystemEnvironmentPrivilege"), (23, "SeChangeNotifyPrivilege"),
    (24, "SeRemoteShutdownPrivilege"), (25, "SeUndockPrivilege"),
    (26, "SeSyncAgentPrivilege"), (27, "SeEnableDelegationPrivilege"),
    (28, "SeManageVolumePrivilege"), (29, "SeImpersonatePrivilege"),
    (30, "SeCreateGlobalPrivilege"), (31, "SeTrustedCredManAccessPrivilege"),
    (32, "SeRelabelPrivilege"), (33, "SeIncreaseWorkingSetPrivilege"),
    (34, "SeTimeZonePrivilege"), (35, "SeCreateSymbolicLinkPrivilege"),
    (36, "SeDelegateSessionUserImpersonatePrivilege"),
];

/// One privilege entry: LUID (low/high) plus attribute bits.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Privilege {
    pub luid_low: u32,
    pub luid_high: i32,
    pub attributes: u32,
}

impl Privilege {
    pub fn new(luid_low: u32, attributes: u32) -> Self {
        Self { luid_low, luid_high: 0, attributes }
    }
    pub fn name(&self) -> Option<&'static str> {
        if self.luid_high != 0 { return None; }
        PRIVILEGE_NAMES.iter().find(|(low, _)| *low == self.luid_low).map(|(_, n)| *n)
    }
    pub fn is_enabled(&self) -> bool { self.attributes & PRIV_ENABLED != 0 }
}

// ----------------------------------------------------------------- group

pub const GROUP_MANDATORY: u32 = 0x0000_0001;
pub const GROUP_ENABLED_BY_DEFAULT: u32 = 0x0000_0002;
pub const GROUP_ENABLED: u32 = 0x0000_0004;
pub const GROUP_OWNER: u32 = 0x0000_0008;
pub const GROUP_USE_FOR_DENY_ONLY: u32 = 0x0000_0010;
pub const GROUP_INTEGRITY: u32 = 0x0000_0020;
pub const GROUP_INTEGRITY_ENABLED: u32 = 0x0000_0040;
pub const GROUP_RESOURCE: u32 = 0x2000_0000;
/// Both top bits together mark the logon-session group; one alone is corrupt.
pub const GROUP_LOGON_ID: u32 = 0xC000_0000;
const GROUP_KNOWN_ATTRS: u32 = GROUP_MANDATORY | GROUP_ENABLED_BY_DEFAULT | GROUP_ENABLED
    | GROUP_OWNER | GROUP_USE_FOR_DENY_ONLY | GROUP_INTEGRITY | GROUP_INTEGRITY_ENABLED
    | GROUP_RESOURCE | GROUP_LOGON_ID;

/// One group entry: SID plus attribute bits.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Group {
    pub sid: Sid,
    pub attributes: u32,
}

impl Group {
    pub fn new(sid: Sid, attributes: u32) -> Self { Self { sid, attributes } }
    pub fn is_enabled(&self) -> bool { self.attributes & GROUP_ENABLED != 0 }
    pub fn is_deny_only(&self) -> bool { self.attributes & GROUP_USE_FOR_DENY_ONLY != 0 }
    pub fn is_integrity(&self) -> bool { self.attributes & GROUP_INTEGRITY != 0 }
    pub fn is_logon(&self) -> bool { self.attributes & GROUP_LOGON_ID == GROUP_LOGON_ID }
}

// -------------------------------------------------------------- snapshot

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TokenType { Primary, Impersonation }

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum ImpersonationLevel { Anonymous, Identification, Impersonation, Delegation }

/// Plain-data copy of the token fields this validator understands.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TokenSnapshot {
    pub session_id: u32,
    pub user: Sid,
    /// Integrity RID as reported separately from the group list; the
    /// integrity group in `groups` must agree with it.
    pub integrity_rid: u32,
    /// Logon SID as reported separately; the logon group must agree.
    pub logon_sid: Option<Sid>,
    pub groups: Vec<Group>,
    pub privileges: Vec<Privilege>,
    pub token_type: TokenType,
    pub impersonation_level: Option<ImpersonationLevel>,
}

/// Validator policy. `Default` is the strict user-session shape.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Policy {
    pub allow_session_zero: bool,
    pub require_logon_sid: bool,
    pub require_integrity_group: bool,
    pub allow_custom_integrity: bool,
    pub max_groups: usize,
    pub max_privileges: usize,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            allow_session_zero: false,
            require_logon_sid: true,
            require_integrity_group: true,
            allow_custom_integrity: false,
            max_groups: MAX_GROUPS,
            max_privileges: MAX_PRIVILEGES,
        }
    }
}

/// What a valid snapshot contains, for logging without re-walking it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Summary {
    pub session_id: u32,
    pub integrity: Option<IntegrityLevel>,
    pub integrity_rid: u32,
    pub logon_luid: Option<u64>,
    pub group_count: usize,
    pub enabled_group_count: usize,
    pub deny_only_group_count: usize,
    pub privilege_count: usize,
    pub enabled_privilege_count: usize,
}

/// One concrete reason a snapshot is not acceptable. No vague failures.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Issue {
    SessionZero,
    BadSid(String),
    BadUserSid(Sid),
    UnknownIntegrityRid(u32),
    IntegrityRidTooHigh(u32),
    MissingLogonSid,
    BadLogonSid(Sid),
    ZeroLogonLuid,
    NoGroups,
    TooManyGroups(usize),
    DuplicateGroup(Sid),
    UnknownGroupAttributes { sid: Sid, attributes: u32 },
    PartialLogonGroupAttributes(Sid),
    DenyOnlyGroupEnabled(Sid),
    OwnerGroupDenyOnly(Sid),
    IntegrityGroupNotIntegritySid(Sid),
    IntegrityEnabledWithoutIntegrity(Sid),
    IntegrityGroupNotEnabled(Sid),
    MissingIntegrityGroup,
    MultipleIntegrityGroups(usize),
    IntegrityGroupMismatch { group_rid: u32, snapshot_rid: u32 },
    LogonGroupNotLogonSid(Sid),
    MissingLogonGroup,
    MultipleLogonGroups(usize),
    LogonGroupMismatch { group: Sid, snapshot: Sid },
    TooManyPrivileges(usize),
    DuplicatePrivilege(u32),
    UnknownPrivilege { low: u32, high: i32 },
    UnknownPrivilegeAttributes { low: u32, attributes: u32 },
    RemovedPrivilegeEnabled(u32),
    UsedForAccessNotEnabled(u32),
    PrimaryWithImpersonationLevel,
    ImpersonationWithoutLevel,
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SessionZero => write!(f, "session id is 0 (user-session token required)"),
            Self::BadSid(s) => write!(f, "malformed SID: {s}"),
            Self::BadUserSid(s) => write!(f, "user SID has wrong shape: {s}"),
            Self::UnknownIntegrityRid(r) => write!(f, "integrity RID {r:#x} is not a known level"),
            Self::IntegrityRidTooHigh(r) => write!(f, "integrity RID {r:#x} above ProtectedProcess"),
            Self::MissingLogonSid => write!(f, "logon SID missing"),
            Self::BadLogonSid(s) => write!(f, "logon SID not S-1-5-5-<hi>-<lo>: {s}"),
            Self::ZeroLogonLuid => write!(f, "logon LUID is zero"),
            Self::NoGroups => write!(f, "token has no groups"),
            Self::TooManyGroups(n) => write!(f, "too many groups: {n}"),
            Self::DuplicateGroup(s) => write!(f, "duplicate group SID: {s}"),
            Self::UnknownGroupAttributes { sid, attributes } =>
                write!(f, "group {sid} has unknown attributes {attributes:#010x}"),
            Self::PartialLogonGroupAttributes(s) =>
                write!(f, "group {s} has only one logon-id attribute bit"),
            Self::DenyOnlyGroupEnabled(s) => write!(f, "deny-only group is enabled: {s}"),
            Self::OwnerGroupDenyOnly(s) => write!(f, "owner group is deny-only: {s}"),
            Self::IntegrityGroupNotIntegritySid(s) =>
                write!(f, "integrity-flagged group is not an integrity SID: {s}"),
            Self::IntegrityEnabledWithoutIntegrity(s) =>
                write!(f, "group {s} integrity-enabled without integrity flag"),
            Self::IntegrityGroupNotEnabled(s) =>
                write!(f, "integrity group lacks mandatory/enabled bits: {s}"),
            Self::MissingIntegrityGroup => write!(f, "no integrity group in group list"),
            Self::MultipleIntegrityGroups(n) => write!(f, "{n} integrity groups, want 1"),
            Self::IntegrityGroupMismatch { group_rid, snapshot_rid } =>
                write!(f, "integrity group RID {group_rid:#x} != snapshot RID {snapshot_rid:#x}"),
            Self::LogonGroupNotLogonSid(s) =>
                write!(f, "logon-flagged group is not a logon SID: {s}"),
            Self::MissingLogonGroup => write!(f, "no logon group in group list"),
            Self::MultipleLogonGroups(n) => write!(f, "{n} logon groups, want 1"),
            Self::LogonGroupMismatch { group, snapshot } =>
                write!(f, "logon group {group} != snapshot logon SID {snapshot}"),
            Self::TooManyPrivileges(n) => write!(f, "too many privileges: {n}"),
            Self::DuplicatePrivilege(low) => write!(f, "duplicate privilege LUID low {low}"),
            Self::UnknownPrivilege { low, high } =>
                write!(f, "unknown privilege LUID low {low} high {high}"),
            Self::UnknownPrivilegeAttributes { low, attributes } =>
                write!(f, "privilege {low} has unknown attributes {attributes:#010x}"),
            Self::RemovedPrivilegeEnabled(low) =>
                write!(f, "removed privilege {low} still enabled/by-default"),
            Self::UsedForAccessNotEnabled(low) =>
                write!(f, "privilege {low} used-for-access but not enabled"),
            Self::PrimaryWithImpersonationLevel =>
                write!(f, "primary token carries an impersonation level"),
            Self::ImpersonationWithoutLevel =>
                write!(f, "impersonation token has no impersonation level"),
        }
    }
}
impl std::error::Error for Issue {}

impl TokenSnapshot {
    /// Strict validation (default policy). First issue wins.
    pub fn validate(&self) -> Result<Summary, Issue> {
        self.validate_with(&Policy::default())
    }
    pub fn validate_with(&self, policy: &Policy) -> Result<Summary, Issue> {
        match self.validate_all(policy).into_iter().next() {
            Some(issue) => Err(issue),
            None => Ok(self.summary()),
        }
    }
    /// Every issue found, in deterministic check order. Empty means valid.
    pub fn validate_all(&self, policy: &Policy) -> Vec<Issue> {
        let mut issues = Vec::new();
        // Session: nonzero unless the caller explicitly allows session 0.
        if self.session_id == 0 && !policy.allow_session_zero {
            issues.push(Issue::SessionZero);
        }
        // User SID: a real account shape, never Everyone/integrity/logon,
        // and its RID (last subauthority) must be nonzero.
        if let Err(e) = self.user.check_shape() { issues.push(e); }
        let everyone = Sid { revision: 1, authority: 1, subauthorities: vec![0] };
        if self.user == everyone || self.user.is_integrity() || self.user.is_logon()
            || self.user.rid() == Some(0) {
            issues.push(Issue::BadUserSid(self.user.clone()));
        }
        // Integrity RID: known level exactly, never above the top level.
        if self.integrity_rid > IntegrityLevel::ProtectedProcess.rid() {
            issues.push(Issue::IntegrityRidTooHigh(self.integrity_rid));
        } else if IntegrityLevel::from_rid(self.integrity_rid).is_none()
            && !policy.allow_custom_integrity {
            issues.push(Issue::UnknownIntegrityRid(self.integrity_rid));
        }
        // Logon SID shape: S-1-5-5-<hi>-<lo> with a nonzero LUID.
        match &self.logon_sid {
            None if policy.require_logon_sid => issues.push(Issue::MissingLogonSid),
            None => {}
            Some(sid) if !sid.is_logon() => issues.push(Issue::BadLogonSid(sid.clone())),
            Some(sid) if sid.logon_luid() == Some(0) => issues.push(Issue::ZeroLogonLuid),
            Some(_) => {}
        }
        self.check_groups(policy, &mut issues);
        self.check_privileges(policy, &mut issues);
        // Token type and impersonation level must agree.
        match (self.token_type, self.impersonation_level) {
            (TokenType::Primary, Some(_)) => issues.push(Issue::PrimaryWithImpersonationLevel),
            (TokenType::Impersonation, None) => issues.push(Issue::ImpersonationWithoutLevel),
            _ => {}
        }
        issues
    }

    fn check_groups(&self, policy: &Policy, issues: &mut Vec<Issue>) {
        if self.groups.is_empty() { issues.push(Issue::NoGroups); }
        if self.groups.len() > policy.max_groups {
            issues.push(Issue::TooManyGroups(self.groups.len()));
        }
        let mut seen: BTreeSet<&Sid> = BTreeSet::new();
        let mut integrity_groups: Vec<&Group> = Vec::new();
        let mut logon_groups: Vec<&Group> = Vec::new();
        for group in &self.groups {
            if let Err(e) = group.sid.check_shape() { issues.push(e); }
            if !seen.insert(&group.sid) {
                issues.push(Issue::DuplicateGroup(group.sid.clone()));
            }
            if group.attributes & !GROUP_KNOWN_ATTRS != 0 {
                issues.push(Issue::UnknownGroupAttributes {
                    sid: group.sid.clone(), attributes: group.attributes });
            }
            let logon_bits = group.attributes & GROUP_LOGON_ID;
            if logon_bits != 0 && logon_bits != GROUP_LOGON_ID {
                issues.push(Issue::PartialLogonGroupAttributes(group.sid.clone()));
            }
            if group.is_deny_only() && group.is_enabled() {
                issues.push(Issue::DenyOnlyGroupEnabled(group.sid.clone()));
            }
            if group.is_deny_only() && group.attributes & GROUP_OWNER != 0 {
                issues.push(Issue::OwnerGroupDenyOnly(group.sid.clone()));
            }
            if group.attributes & GROUP_INTEGRITY_ENABLED != 0 && !group.is_integrity() {
                issues.push(Issue::IntegrityEnabledWithoutIntegrity(group.sid.clone()));
            }
            if group.is_integrity() {
                integrity_groups.push(group);
                if !group.sid.is_integrity() {
                    issues.push(Issue::IntegrityGroupNotIntegritySid(group.sid.clone()));
                }
                let needed = GROUP_MANDATORY | GROUP_ENABLED | GROUP_INTEGRITY_ENABLED;
                if group.attributes & needed != needed {
                    issues.push(Issue::IntegrityGroupNotEnabled(group.sid.clone()));
                }
            }
            if group.is_logon() {
                logon_groups.push(group);
                if !group.sid.is_logon() {
                    issues.push(Issue::LogonGroupNotLogonSid(group.sid.clone()));
                }
            }
        }
        // Exactly one integrity group, agreeing with the snapshot RID.
        match integrity_groups.len() {
            0 if policy.require_integrity_group => issues.push(Issue::MissingIntegrityGroup),
            0 | 1 => {}
            n => issues.push(Issue::MultipleIntegrityGroups(n)),
        }
        if let Some(group) = integrity_groups.first() {
            if let Some(rid) = group.sid.integrity_rid() {
                if rid != self.integrity_rid {
                    issues.push(Issue::IntegrityGroupMismatch {
                        group_rid: rid, snapshot_rid: self.integrity_rid });
                }
            }
        }
        // Exactly one logon group when a logon SID is present, agreeing
        // with it; a logon group with no snapshot logon SID is a mismatch.
        match (&self.logon_sid, logon_groups.len()) {
            (Some(_), 0) => issues.push(Issue::MissingLogonGroup),
            (_, n) if n > 1 => issues.push(Issue::MultipleLogonGroups(n)),
            _ => {}
        }
        if let Some(group) = logon_groups.first() {
            match &self.logon_sid {
                Some(sid) if *sid != group.sid => issues.push(Issue::LogonGroupMismatch {
                    group: group.sid.clone(), snapshot: sid.clone() }),
                None => issues.push(Issue::MissingLogonSid),
                _ => {}
            }
        }
    }

    fn check_privileges(&self, policy: &Policy, issues: &mut Vec<Issue>) {
        if self.privileges.len() > policy.max_privileges {
            issues.push(Issue::TooManyPrivileges(self.privileges.len()));
        }
        let mut seen: BTreeSet<(u32, i32)> = BTreeSet::new();
        for priv_ in &self.privileges {
            if !seen.insert((priv_.luid_low, priv_.luid_high)) {
                issues.push(Issue::DuplicatePrivilege(priv_.luid_low));
            }
            if priv_.name().is_none() {
                issues.push(Issue::UnknownPrivilege {
                    low: priv_.luid_low, high: priv_.luid_high });
            }
            if priv_.attributes & !PRIV_KNOWN_ATTRS != 0 {
                issues.push(Issue::UnknownPrivilegeAttributes {
                    low: priv_.luid_low, attributes: priv_.attributes });
            }
            if priv_.attributes & PRIV_REMOVED != 0
                && priv_.attributes & (PRIV_ENABLED | PRIV_ENABLED_BY_DEFAULT) != 0 {
                issues.push(Issue::RemovedPrivilegeEnabled(priv_.luid_low));
            }
            if priv_.attributes & PRIV_USED_FOR_ACCESS != 0 && !priv_.is_enabled() {
                issues.push(Issue::UsedForAccessNotEnabled(priv_.luid_low));
            }
        }
    }

    /// Counts and headline fields. Computed whether or not valid, so a
    /// rejected snapshot can still be logged accurately.
    pub fn summary(&self) -> Summary {
        Summary {
            session_id: self.session_id,
            integrity: IntegrityLevel::from_rid(self.integrity_rid),
            integrity_rid: self.integrity_rid,
            logon_luid: self.logon_sid.as_ref().and_then(|s| s.logon_luid()),
            group_count: self.groups.len(),
            enabled_group_count: self.groups.iter().filter(|g| g.is_enabled()).count(),
            deny_only_group_count: self.groups.iter().filter(|g| g.is_deny_only()).count(),
            privilege_count: self.privileges.len(),
            enabled_privilege_count: self.privileges.iter().filter(|p| p.is_enabled()).count(),
        }
    }
    pub fn integrity_level(&self) -> Option<IntegrityLevel> {
        IntegrityLevel::from_rid(self.integrity_rid)
    }
    /// Enabled, non-deny-only group SIDs plus the user SID: the set an
    /// access check would normally match allow ACEs against.
    pub fn enabled_principal_sids(&self) -> Vec<&Sid> {
        let mut sids = vec![&self.user];
        for group in &self.groups {
            if group.is_enabled() && !group.is_deny_only() && !group.is_integrity() {
                sids.push(&group.sid);
            }
        }
        sids
    }
    pub fn has_privilege_enabled(&self, luid_low: u32) -> bool {
        self.privileges.iter().any(|p| p.luid_low == luid_low && p.is_enabled())
    }
}

// ------------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    use super::*;
    const CYCLES: usize = 5;

    fn sid(text: &str) -> Sid { Sid::parse(text).unwrap() }
    /// A plain medium-integrity user token in session 1.
    fn valid() -> TokenSnapshot {
        let logon = Sid::logon(987_654);
        TokenSnapshot {
            session_id: 1,
            user: sid("S-1-5-21-111-222-333-1000"),
            integrity_rid: IntegrityLevel::Medium.rid(),
            logon_sid: Some(logon.clone()),
            groups: vec![
                Group::new(sid("S-1-1-0"), GROUP_MANDATORY | GROUP_ENABLED_BY_DEFAULT | GROUP_ENABLED),
                Group::new(sid("S-1-5-32-545"), GROUP_MANDATORY | GROUP_ENABLED_BY_DEFAULT | GROUP_ENABLED),
                Group::new(IntegrityLevel::Medium.sid(),
                    GROUP_MANDATORY | GROUP_ENABLED | GROUP_INTEGRITY | GROUP_INTEGRITY_ENABLED),
                Group::new(logon, GROUP_MANDATORY | GROUP_ENABLED_BY_DEFAULT | GROUP_ENABLED | GROUP_LOGON_ID),
            ],
            privileges: vec![
                Privilege::new(23, PRIV_ENABLED_BY_DEFAULT | PRIV_ENABLED),
                Privilege::new(19, PRIV_ENABLED_BY_DEFAULT),
                Privilege::new(34, 0),
            ],
            token_type: TokenType::Primary,
            impersonation_level: None,
        }
    }

    #[test]
    fn valid_snapshot_passes_five_cycles() {
        let mut first = None;
        for _ in 0..CYCLES {
            let summary = valid().validate().unwrap();
            assert_eq!(summary.session_id, 1);
            assert_eq!(summary.integrity, Some(IntegrityLevel::Medium));
            assert_eq!(summary.logon_luid, Some(987_654));
            assert_eq!((summary.group_count, summary.enabled_group_count), (4, 4));
            assert_eq!((summary.privilege_count, summary.enabled_privilege_count), (3, 1));
            match first { None => first = Some(summary), Some(prev) => assert_eq!(prev, summary) }
        }
    }

    #[test]
    fn session_zero_rejected_unless_policy_lifts_it() {
        for _ in 0..CYCLES {
            let mut snap = valid();
            snap.session_id = 0;
            assert_eq!(snap.validate(), Err(Issue::SessionZero));
            let policy = Policy { allow_session_zero: true, ..Policy::default() };
            assert!(snap.validate_with(&policy).is_ok());
            snap.session_id = u32::MAX;
            assert!(snap.validate().is_ok());
        }
    }

    #[test]
    fn integrity_levels_exact_and_ordered() {
        for _ in 0..CYCLES {
            let rids: Vec<u32> = IntegrityLevel::ALL.iter().map(|l| l.rid()).collect();
            assert_eq!(rids, vec![0, 4096, 8192, 8448, 12288, 16384, 20480]);
            for level in IntegrityLevel::ALL {
                assert_eq!(IntegrityLevel::from_rid(level.rid()), Some(level));
                assert_eq!(level.sid().integrity_rid(), Some(level.rid()));
            }
            assert!(IntegrityLevel::Low < IntegrityLevel::Medium);
            assert!(IntegrityLevel::Medium < IntegrityLevel::MediumPlus);
            assert!(IntegrityLevel::High < IntegrityLevel::System);
            // Between levels: no exact level, floor is the one below.
            assert_eq!(IntegrityLevel::from_rid(8193), None);
            assert_eq!(IntegrityLevel::floor_of(8193), Some(IntegrityLevel::Medium));
            assert_eq!(IntegrityLevel::floor_of(0), Some(IntegrityLevel::Untrusted));
        }
    }

    #[test]
    fn unknown_and_too_high_integrity_rids_rejected() {
        for _ in 0..CYCLES {
            let mut snap = valid();
            snap.integrity_rid = 8193;
            snap.groups[2].sid = Sid::integrity(8193);
            assert_eq!(snap.validate(), Err(Issue::UnknownIntegrityRid(8193)));
            let policy = Policy { allow_custom_integrity: true, ..Policy::default() };
            assert!(snap.validate_with(&policy).is_ok());
            snap.integrity_rid = 0x6000;
            snap.groups[2].sid = Sid::integrity(0x6000);
            // Too high is rejected even under the custom-RID policy.
            assert_eq!(snap.validate_with(&policy), Err(Issue::IntegrityRidTooHigh(0x6000)));
        }
    }

    #[test]
    fn integrity_group_must_exist_once_and_agree() {
        for _ in 0..CYCLES {
            let mut snap = valid();
            snap.groups.remove(2);
            assert_eq!(snap.validate(), Err(Issue::MissingIntegrityGroup));
            let mut snap = valid();
            snap.groups[2].sid = IntegrityLevel::High.sid();
            assert_eq!(snap.validate(), Err(Issue::IntegrityGroupMismatch {
                group_rid: 12288, snapshot_rid: 8192 }));
            let mut snap = valid();
            let extra = snap.groups[2].clone();
            snap.groups.push(extra);
            assert!(snap.validate_all(&Policy::default())
                .contains(&Issue::MultipleIntegrityGroups(2)));
            let mut snap = valid();
            snap.groups[2].attributes &= !GROUP_ENABLED;
            assert!(matches!(snap.validate(), Err(Issue::IntegrityGroupNotEnabled(_))));
        }
    }

    #[test]
    fn logon_sid_shape_and_luid() {
        for _ in 0..CYCLES {
            let logon = Sid::logon(0x0000_0002_0000_0003);
            assert_eq!(logon.to_string(), "S-1-5-5-2-3");
            assert!(logon.is_logon());
            assert_eq!(logon.logon_luid(), Some(0x2_0000_0003));
            assert_eq!(Sid::parse("S-1-5-5-2-3").unwrap(), logon);
            for wrong in ["S-1-5-5-3", "S-1-5-5-2-3-4", "S-1-5-21-5-2-3", "S-1-16-5-2-3"] {
                assert!(!sid(wrong).is_logon(), "{wrong}");
            }
            let mut snap = valid();
            snap.logon_sid = None;
            assert_eq!(snap.validate(), Err(Issue::MissingLogonSid));
            snap.logon_sid = Some(sid("S-1-5-21-111-222-333-1000"));
            assert!(matches!(snap.validate(), Err(Issue::BadLogonSid(_))));
            snap.logon_sid = Some(Sid::logon(0));
            assert_eq!(snap.validate(), Err(Issue::ZeroLogonLuid));
        }
    }

    #[test]
    fn logon_group_must_exist_once_and_agree() {
        for _ in 0..CYCLES {
            let mut snap = valid();
            snap.groups.remove(3);
            assert_eq!(snap.validate(), Err(Issue::MissingLogonGroup));
            let mut snap = valid();
            snap.groups[3].sid = Sid::logon(111);
            assert!(matches!(snap.validate(), Err(Issue::LogonGroupMismatch { .. })));
            let mut snap = valid();
            snap.groups[3].attributes = GROUP_MANDATORY | GROUP_ENABLED | 0x8000_0000;
            assert!(matches!(snap.validate(),
                Err(Issue::PartialLogonGroupAttributes(_))));
            let mut snap = valid();
            snap.groups[1].attributes |= GROUP_LOGON_ID;
            assert!(snap.validate_all(&Policy::default())
                .contains(&Issue::MultipleLogonGroups(2)));
        }
    }

    #[test]
    fn group_bounds_duplicates_and_attributes() {
        for _ in 0..CYCLES {
            let mut snap = valid();
            snap.groups.clear();
            assert_eq!(snap.validate(), Err(Issue::NoGroups));
            let mut snap = valid();
            let dup = snap.groups[1].clone();
            snap.groups.push(dup);
            assert!(matches!(snap.validate(), Err(Issue::DuplicateGroup(_))));
            let policy = Policy { max_groups: 3, ..Policy::default() };
            assert_eq!(valid().validate_with(&policy), Err(Issue::TooManyGroups(4)));
            let mut snap = valid();
            snap.groups[0].attributes |= 0x0000_0100;
            assert!(matches!(snap.validate(),
                Err(Issue::UnknownGroupAttributes { .. })));
            let mut snap = valid();
            snap.groups[1].attributes |= GROUP_USE_FOR_DENY_ONLY;
            assert!(matches!(snap.validate(), Err(Issue::DenyOnlyGroupEnabled(_))));
            // Deny-only and disabled is the legitimate filtered-token shape.
            snap.groups[1].attributes &= !GROUP_ENABLED;
            assert!(snap.validate().is_ok());
            assert_eq!(snap.summary().deny_only_group_count, 1);
        }
    }

    #[test]
    fn privilege_bounds_duplicates_and_attributes() {
        for _ in 0..CYCLES {
            let policy = Policy { max_privileges: 2, ..Policy::default() };
            assert_eq!(valid().validate_with(&policy), Err(Issue::TooManyPrivileges(3)));
            let mut snap = valid();
            snap.privileges.push(Privilege::new(23, PRIV_ENABLED));
            assert_eq!(snap.validate(), Err(Issue::DuplicatePrivilege(23)));
            let mut snap = valid();
            snap.privileges[0] = Privilege::new(99, PRIV_ENABLED);
            assert_eq!(snap.validate(), Err(Issue::UnknownPrivilege { low: 99, high: 0 }));
            snap.privileges[0] = Privilege { luid_low: 23, luid_high: 1, attributes: PRIV_ENABLED };
            assert_eq!(snap.validate(), Err(Issue::UnknownPrivilege { low: 23, high: 1 }));
            let mut snap = valid();
            snap.privileges[0].attributes |= 0x40;
            assert!(matches!(snap.validate(),
                Err(Issue::UnknownPrivilegeAttributes { .. })));
            let mut snap = valid();
            snap.privileges[0].attributes = PRIV_REMOVED | PRIV_ENABLED;
            assert_eq!(snap.validate(), Err(Issue::RemovedPrivilegeEnabled(23)));
            snap.privileges[0].attributes = PRIV_REMOVED;
            assert!(snap.validate().is_ok());
            snap.privileges[0].attributes = PRIV_USED_FOR_ACCESS;
            assert_eq!(snap.validate(), Err(Issue::UsedForAccessNotEnabled(23)));
            // No privileges at all is inside bounds.
            snap.privileges.clear();
            assert!(snap.validate().is_ok());
        }
    }

    #[test]
    fn privilege_names_known_range() {
        for _ in 0..CYCLES {
            assert_eq!(Privilege::new(23, 0).name(), Some("SeChangeNotifyPrivilege"));
            assert_eq!(Privilege::new(20, 0).name(), Some("SeDebugPrivilege"));
            assert_eq!(Privilege::new(1, 0).name(), None);
            assert_eq!(Privilege::new(37, 0).name(), None);
            assert!(valid().has_privilege_enabled(23));
            assert!(!valid().has_privilege_enabled(19));
        }
    }

    #[test]
    fn user_sid_shape() {
        for _ in 0..CYCLES {
            for wrong in ["S-1-1-0", "S-1-16-8192", "S-1-5-5-0-42", "S-1-5-21-1-2-3-0"] {
                let mut snap = valid();
                snap.user = sid(wrong);
                assert!(matches!(snap.validate(), Err(Issue::BadUserSid(_))), "{wrong}");
            }
            let mut snap = valid();
            snap.user = sid("S-1-5-18");
            assert!(snap.validate().is_ok());
        }
    }

    #[test]
    fn sid_parse_round_trip_and_rejects_junk() {
        for _ in 0..CYCLES {
            for text in ["S-1-5-18", "S-1-5-32-544", "S-1-16-16384",
                         "S-1-5-21-111-222-333-1000"] {
                assert_eq!(sid(text).to_string(), text);
            }
            for junk in ["", "S-1-5", "s-1-5-18", "S-2-5-18", "S-1-5-018",
                         "S-1-5--18", "S-1-5-18x", "S-1-5-+18", "S-1-281474976710656-18"] {
                assert!(Sid::parse(junk).is_err(), "{junk}");
            }
            let many: Vec<u32> = (0..16).collect();
            assert!(Sid::nt(many).is_err());
            assert!(Sid::nt((0..15).collect()).is_ok());
        }
    }

    #[test]
    fn token_type_and_impersonation_level_agree() {
        for _ in 0..CYCLES {
            let mut snap = valid();
            snap.impersonation_level = Some(ImpersonationLevel::Impersonation);
            assert_eq!(snap.validate(), Err(Issue::PrimaryWithImpersonationLevel));
            snap.token_type = TokenType::Impersonation;
            assert!(snap.validate().is_ok());
            snap.impersonation_level = None;
            assert_eq!(snap.validate(), Err(Issue::ImpersonationWithoutLevel));
            assert!(ImpersonationLevel::Anonymous < ImpersonationLevel::Delegation);
        }
    }

    #[test]
    fn validate_all_collects_in_order() {
        for _ in 0..CYCLES {
            let mut snap = valid();
            snap.session_id = 0;
            snap.logon_sid = None;
            snap.privileges.push(Privilege::new(23, PRIV_ENABLED));
            let issues = snap.validate_all(&Policy::default());
            assert_eq!(issues[0], Issue::SessionZero);
            assert!(issues.contains(&Issue::MissingLogonSid));
            assert!(issues.contains(&Issue::DuplicatePrivilege(23)));
            assert_eq!(snap.validate(), Err(Issue::SessionZero));
            assert!(valid().validate_all(&Policy::default()).is_empty());
            // Enabled principals: user + Everyone + Users + logon group,
            // integrity group excluded.
            assert_eq!(valid().enabled_principal_sids().len(), 4);
            assert!(Issue::SessionZero.to_string().contains("session"));
        }
    }
}
