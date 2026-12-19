//! Access-check policy helper: simplified deny-wins ACE evaluation,
//! mandatory integrity (MIC) label comparison, and audit-flag decisions.
//!
//! Original, std-only, self-contained. This is a *policy helper*, not a
//! byte-compatible NT security descriptor implementation:
//!
//! * ACE order does not matter here. Real NT evaluates a DACL in stored
//!   order and can grant a right before a later deny ACE is seen when the
//!   DACL is non-canonical. This helper deliberately uses deny-wins:
//!   every matching deny ACE subtracts from every matching allow ACE.
//! * A `None` DACL (null DACL) grants the request; an empty DACL denies
//!   everything. Those two cases are kept distinct on purpose.
//! * The object owner implicitly receives `READ_CONTROL | WRITE_DAC`,
//!   still subject to an explicit matching deny ACE and to MIC.
//! * MIC is applied after the DACL: rights the label blocks are removed
//!   from the grant even if the DACL allowed them.
//! * Auditing is reported, never performed. The caller owns the log sink.
//!
//! Nothing here guesses: unknown rights bits pass through the masks
//! unchanged, and a request that cannot be fully granted reports the
//! exact denied bits instead of a fabricated success.
use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::fmt;

// --- Access mask
/// A 32-bit access mask. Bits are opaque except for the named constants;
/// object-specific rights (file, key, token, ...) live in the low 16 bits
/// and are defined by the caller for its object type.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct AccessMask(pub u32);
impl AccessMask {
    pub const NONE: Self = Self(0);
    // Standard rights (high half, shared by all object types).
    pub const DELETE: Self = Self(0x0001_0000);
    pub const READ_CONTROL: Self = Self(0x0002_0000);
    pub const WRITE_DAC: Self = Self(0x0004_0000);
    pub const WRITE_OWNER: Self = Self(0x0008_0000);
    pub const SYNCHRONIZE: Self = Self(0x0010_0000);
    pub const STANDARD_ALL: Self = Self(0x001F_0000);
    // Generic rights, expanded through a `GenericMapping` before checking.
    pub const GENERIC_ALL: Self = Self(0x1000_0000);
    pub const GENERIC_EXECUTE: Self = Self(0x2000_0000);
    pub const GENERIC_WRITE: Self = Self(0x4000_0000);
    pub const GENERIC_READ: Self = Self(0x8000_0000);
    pub const GENERIC_ANY: Self = Self(0xF000_0000);
    /// Request flag, not a grantable right: "grant as much as possible".
    pub const MAXIMUM_ALLOWED: Self = Self(0x0200_0000);
    /// Rights an owner implicitly holds on its own object.
    pub const OWNER_IMPLICIT: Self = Self(Self::READ_CONTROL.0 | Self::WRITE_DAC.0);
    pub const fn bits(self) -> u32 { self.0 }
    pub const fn is_empty(self) -> bool { self.0 == 0 }
    pub const fn contains(self, other: Self) -> bool { self.0 & other.0 == other.0 }
    pub const fn intersects(self, other: Self) -> bool { self.0 & other.0 != 0 }
    pub const fn union(self, other: Self) -> Self { Self(self.0 | other.0) }
    pub const fn intersection(self, other: Self) -> Self { Self(self.0 & other.0) }
    pub const fn difference(self, other: Self) -> Self { Self(self.0 & !other.0) }
    /// Number of individual rights bits set.
    pub const fn count(self) -> u32 { self.0.count_ones() }
}
impl fmt::Debug for AccessMask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AccessMask(0x{:08x})", self.0)
    }
}
impl std::ops::BitOr for AccessMask {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        self.union(rhs)
    }
}
impl std::ops::BitAnd for AccessMask {
    type Output = Self;
    fn bitand(self, rhs: Self) -> Self {
        self.intersection(rhs)
    }
}
impl std::ops::Not for AccessMask {
    type Output = Self;
    fn not(self) -> Self {
        Self(!self.0)
    }
}
/// Maps generic rights onto one object type's specific + standard rights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GenericMapping {
    pub read: AccessMask, pub write: AccessMask, pub execute: AccessMask, pub all: AccessMask,
}
impl GenericMapping {
    /// Expand generic bits in `mask`; non-generic bits pass through.
    /// `MAXIMUM_ALLOWED` is a request flag and is preserved for the caller.
    pub fn expand(&self, mask: AccessMask) -> AccessMask {
        let mut out = mask.difference(AccessMask::GENERIC_ANY);
        if mask.contains(AccessMask::GENERIC_READ) { out = out.union(self.read); }
        if mask.contains(AccessMask::GENERIC_WRITE) { out = out.union(self.write); }
        if mask.contains(AccessMask::GENERIC_EXECUTE) { out = out.union(self.execute); }
        if mask.contains(AccessMask::GENERIC_ALL) { out = out.union(self.all); }
        out
    }
}

// --- SIDs and tokens
/// A security identifier reduced to its numeric parts: an identifier
/// authority plus sub-authorities. Text form is `S-<rev>-<auth>-<sub>...`
/// with revision fixed at 1, matching the usual rendering.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sid {
    pub authority: u64, pub sub_authorities: Vec<u32>,
}
impl Sid {
    pub fn new(authority: u64, sub_authorities: Vec<u32>) -> Self {
        Self {
            authority, sub_authorities,
        }
    }
    /// `S-1-5-18` Local System, `S-1-5-32-544` Administrators, etc.
    pub fn nt(sub_authorities: Vec<u32>) -> Self { Self::new(5, sub_authorities) }
    pub fn everyone() -> Self { Self::new(1, vec![0]) }
    pub fn local_system() -> Self { Self::nt(vec![18]) }
    pub fn administrators() -> Self { Self::nt(vec![32, 544]) }
    /// True when `self` is a domain-style prefix of `other`
    /// (same authority, sub-authorities a strict prefix). Useful for
    /// "same domain, different RID" questions; never used for matching.
    pub fn is_prefix_of(&self, other: &Sid) -> bool {
        self.authority == other.authority
            && self.sub_authorities.len() < other.sub_authorities.len()
            && other.sub_authorities.starts_with(&self.sub_authorities)
    }
}
impl fmt::Display for Sid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "S-1-{}", self.authority)?;
        for sub in &self.sub_authorities {
            write!(f, "-{sub}")?;
        }
        Ok(())
    }
}
/// One group membership in a token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupMembership {
    pub sid: Sid,
    /// Disabled groups match nothing.
    pub enabled: bool,
    /// Deny-only groups (restricted tokens) match deny and audit ACEs
    /// but never allow ACEs.
    pub deny_only: bool,
}
impl GroupMembership {
    pub fn enabled(sid: Sid) -> Self {
        Self {
            sid, enabled: true, deny_only: false,
        }
    }
    pub fn deny_only(sid: Sid) -> Self {
        Self {
            sid, enabled: true, deny_only: true,
        }
    }
    pub fn disabled(sid: Sid) -> Self {
        Self {
            sid, enabled: false, deny_only: false,
        }
    }
}
/// The subject of an access check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub user: Sid, pub groups: Vec<GroupMembership>, pub integrity: IntegrityLevel,
}
impl Token {
    pub fn new(user: Sid, integrity: IntegrityLevel) -> Self {
        Self {
            user, groups: Vec::new(), integrity,
        }
    }
    pub fn with_group(mut self, group: GroupMembership) -> Self {
        self.groups.push(group);
        self
    }
    /// Does this token match `sid` for an ACE of `kind`?
    /// The user SID always matches; groups obey enabled/deny-only rules.
    pub fn matches(&self, sid: &Sid, kind: AceKind) -> bool {
        if &self.user == sid { return true; }
        self.groups.iter().any(|g| {
            &g.sid == sid
                && g.enabled
                && !(g.deny_only && kind == AceKind::Allow)
        })
    }
    /// Every SID that can match any ACE (user + enabled groups), deduped.
    pub fn principal_sids(&self) -> BTreeSet<Sid> {
        let mut set = BTreeSet::new();
        set.insert(self.user.clone());
        for g in &self.groups {
            if g.enabled { set.insert(g.sid.clone()); }
        }
        set
    }
}

// --- ACEs
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AceKind {
    Allow, Deny,
    /// System-audit ACE: grants nothing, only drives the audit decision.
    Audit,
}
/// Per-ACE flags. Inheritance flags describe propagation to children;
/// `inherit_only` additionally removes the ACE from this object's check.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct AceFlags {
    pub object_inherit: bool, pub container_inherit: bool, pub inherit_only: bool, pub inherited: bool,
    /// Audit ACEs: record successful accesses.
    pub audit_success: bool,
    /// Audit ACEs: record failed accesses.
    pub audit_failure: bool,
}
impl AceFlags {
    pub fn audit(success: bool, failure: bool) -> Self {
        Self {
            audit_success: success, audit_failure: failure, ..Self::default()
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ace {
    pub kind: AceKind, pub sid: Sid, pub mask: AccessMask, pub flags: AceFlags,
}
impl Ace {
    pub fn allow(sid: Sid, mask: AccessMask) -> Self {
        Self {
            kind: AceKind::Allow, sid, mask, flags: AceFlags::default(),
        }
    }
    pub fn deny(sid: Sid, mask: AccessMask) -> Self {
        Self {
            kind: AceKind::Deny, sid, mask, flags: AceFlags::default(),
        }
    }
    pub fn audit(sid: Sid, mask: AccessMask, success: bool, failure: bool) -> Self {
        Self {
            kind: AceKind::Audit, sid, mask, flags: AceFlags::audit(success, failure),
        }
    }
    pub fn with_flags(mut self, flags: AceFlags) -> Self {
        self.flags = flags;
        self
    }
    /// Applies to the object itself (not only to its children).
    pub fn applies_to_self(&self) -> bool { !self.flags.inherit_only }
    /// Would propagate to a child container / leaf object.
    pub fn propagates_to(&self, child_is_container: bool) -> bool {
        if child_is_container {
            self.flags.container_inherit
        } else {
            self.flags.object_inherit
        }
    }
}

// --- Mandatory integrity control
/// Integrity level as its numeric RID-style value; ordering is the point.
/// Values follow the conventional ladder so labels compare the way an
/// administrator reading them would expect.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IntegrityLevel(pub u32);
impl IntegrityLevel {
    pub const UNTRUSTED: Self = Self(0);
    pub const LOW: Self = Self(4096);
    pub const MEDIUM: Self = Self(8192);
    pub const MEDIUM_PLUS: Self = Self(8448);
    pub const HIGH: Self = Self(12288);
    pub const SYSTEM: Self = Self(16384);
    pub const PROTECTED: Self = Self(20480);
    pub const fn value(self) -> u32 { self.0 }
    /// Conventional name, or `None` for a custom level between rungs.
    pub fn name(self) -> Option<&'static str> {
        Some(match self {
            Self::UNTRUSTED => "Untrusted", Self::LOW => "Low", Self::MEDIUM => "Medium", Self::MEDIUM_PLUS => "MediumPlus",
            Self::HIGH => "High", Self::SYSTEM => "System", Self::PROTECTED => "Protected", _ => return None, })
    }
    /// True when `self` is at or above `other` (no MIC block applies).
    pub fn dominates(self, other: IntegrityLevel) -> bool { self >= other }
}
impl fmt::Debug for IntegrityLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.name() {
            Some(name) => write!(f, "{name}({})", self.0), None => write!(f, "IntegrityLevel({})", self.0),
        }
    }
}
/// Compare two levels: `Greater` means `a` sits above `b`.
pub fn mic_compare(a: IntegrityLevel, b: IntegrityLevel) -> Ordering {
    a.cmp(&b)
}
/// Which directions a label blocks for a lower-integrity subject.
/// The default policy is no-write-up only, as on a stock object.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MicPolicy {
    pub no_write_up: bool, pub no_read_up: bool, pub no_execute_up: bool,
}
impl Default for MicPolicy {
    fn default() -> Self {
        Self {
            no_write_up: true, no_read_up: false, no_execute_up: false,
        }
    }
}
/// An object's mandatory label: level plus policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MicLabel {
    pub level: IntegrityLevel, pub policy: MicPolicy,
}
impl MicLabel {
    pub fn new(level: IntegrityLevel) -> Self {
        Self {
            level, policy: MicPolicy::default(),
        }
    }
    pub fn with_policy(level: IntegrityLevel, policy: MicPolicy) -> Self { Self { level, policy } }
}
/// Rights classification MIC needs from the caller, because which low
/// bits mean read/write/execute depends on the object type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MicRights {
    pub read: AccessMask, pub write: AccessMask, pub execute: AccessMask,
}
impl MicRights {
    pub const fn new(read: AccessMask, write: AccessMask, execute: AccessMask) -> Self {
        Self {
            read, write, execute,
        }
    }
}
/// Outcome of the MIC stage alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MicVerdict {
    /// Subject level vs label level.
    pub comparison: Ordering,
    /// Rights from the input mask MIC lets through.
    pub allowed: AccessMask,
    /// Rights from the input mask MIC removed.
    pub blocked: AccessMask,
}
impl MicVerdict {
    pub fn fully_allowed(&self) -> bool { self.blocked.is_empty() }
}
/// Apply a label to `mask` for a subject at `subject` level.
/// At or above the label, everything passes. Below it, each enabled
/// policy direction removes its rights class. Rights in none of the
/// three classes (e.g. `SYNCHRONIZE`, `READ_CONTROL`) always pass MIC;
/// the DACL still governs them.
pub fn mic_check( subject: IntegrityLevel, label: MicLabel, rights: MicRights, mask: AccessMask, ) -> MicVerdict {
    let comparison = mic_compare(subject, label.level);
    if comparison != Ordering::Less {
        return MicVerdict {
            comparison, allowed: mask, blocked: AccessMask::NONE,
        };
    }
    let mut blocked = AccessMask::NONE;
    if label.policy.no_write_up { blocked = blocked.union(rights.write); }
    if label.policy.no_read_up { blocked = blocked.union(rights.read); }
    if label.policy.no_execute_up { blocked = blocked.union(rights.execute); }
    let blocked = mask.intersection(blocked);
    MicVerdict {
        comparison, allowed: mask.difference(blocked), blocked,
    }
}

// --- Audit decision
/// Whether an access should be audited, and which audit ACEs said so.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuditDecision {
    pub should_audit: bool, pub success_audited: bool, pub failure_audited: bool,
    /// Indices into the SACL slice that matched this access.
    pub matched_aces: Vec<usize>,
}
/// Evaluate audit ACEs against one completed access attempt.
///
/// An audit ACE matches when it applies to the object, its SID matches
/// the token, and its mask intersects the *attempted* rights. A matching
/// ACE contributes only if its success/failure flag covers the outcome.
/// `attempted` is the desired mask (for `MAXIMUM_ALLOWED`, the granted
/// mask is the attempt that counts; callers pass it in).
pub fn evaluate_audit( token: &Token, sacl: &[Ace], attempted: AccessMask, access_granted: bool, ) -> AuditDecision {
    let mut decision = AuditDecision::default();
    for (index, ace) in sacl.iter().enumerate() {
        if ace.kind != AceKind::Audit || !ace.applies_to_self() { continue; }
        if !ace.mask.intersects(attempted) || !token.matches(&ace.sid, AceKind::Audit) { continue; }
        let covers = if access_granted {
            ace.flags.audit_success
        } else {
            ace.flags.audit_failure
        };
        if !covers { continue; }
        decision.matched_aces.push(index);
        if access_granted {
            decision.success_audited = true;
        } else {
            decision.failure_audited = true;
        }
    }
    decision.should_audit = decision.success_audited || decision.failure_audited;
    decision
}

// --- The combined access check
/// Why a right ended up granted or denied; kept for caller-side logging.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reason {
    NullDacl, EmptyDacl, OwnerImplicit, DenyAce(usize), AllowAce(usize), NoAllowAce, MicBlocked, MaximumAllowed,
}
/// Inputs to one access check. `dacl: None` is a null DACL (grant all);
/// `dacl: Some(&[])` is an empty DACL (grant nothing).
#[derive(Clone, Copy)]
pub struct AccessRequest<'a> {
    pub token: &'a Token, pub owner: Option<&'a Sid>, pub dacl: Option<&'a [Ace]>, pub sacl: &'a [Ace],
    /// Desired rights; may carry generic bits and/or `MAXIMUM_ALLOWED`.
    pub desired: AccessMask,
    /// Required when `desired` carries generic bits; ignored otherwise.
    pub generic: Option<GenericMapping>,
    /// Object label; `None` means no MIC stage.
    pub label: Option<MicLabel>,
    /// Rights classes for MIC; required when `label` is set.
    pub mic_rights: Option<MicRights>,
}
impl<'a> AccessRequest<'a> {
    pub fn new(token: &'a Token, dacl: Option<&'a [Ace]>, desired: AccessMask) -> Self {
        Self {
            token, owner: None, dacl, sacl: &[], desired, generic: None, label: None, mic_rights: None,
        }
    }
}
/// Result of an access check. `granted` is always the exact mask the
/// caller may use; on denial it still shows the subset that would have
/// been granted, so partial information is never thrown away.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccessDecision {
    pub granted: AccessMask,
    /// Desired rights that were not granted (empty on full success,
    /// and empty by definition under `MAXIMUM_ALLOWED`).
    pub denied: AccessMask, pub mic_blocked: AccessMask, pub audit: AuditDecision, pub reasons: Vec<Reason>,
}
impl AccessDecision {
    /// Full success: every desired right granted (or, under
    /// `MAXIMUM_ALLOWED`, at least one right granted).
    pub fn is_granted(&self) -> bool { self.denied.is_empty() && !self.granted.is_empty() }
}
/// Run the full check: generic expansion, deny-wins DACL, owner rights,
/// MIC, then audit. Pure function of its inputs; no I/O, no globals.
pub fn check_access(request: &AccessRequest<'_>) -> AccessDecision {
    let maximum_allowed = request.desired.contains(AccessMask::MAXIMUM_ALLOWED);
    let mut desired = request.desired.difference(AccessMask::MAXIMUM_ALLOWED);
    if let Some(mapping) = request.generic { desired = mapping.expand(desired); }
    let mut reasons = Vec::new();
    let is_owner = request.owner == Some(&request.token.user);
    // Stage 1: DACL, deny-wins.
    let allowed = match request.dacl {
        None => {
            reasons.push(Reason::NullDacl);
            // A null DACL grants the request; under MAXIMUM_ALLOWED it
            // grants every specific + standard right there is.
            let all = if maximum_allowed {
                AccessMask(0x001F_FFFF)
            } else {
                desired
            };
            all
        }
        Some(aces) => {
            if aces.is_empty() { reasons.push(Reason::EmptyDacl); }
            let mut allow = AccessMask::NONE;
            let mut deny = AccessMask::NONE;
            for (index, ace) in aces.iter().enumerate() {
                if !ace.applies_to_self() || ace.kind == AceKind::Audit { continue; }
                if !request.token.matches(&ace.sid, ace.kind) { continue; }
                match ace.kind {
                    AceKind::Allow => {
                        allow = allow.union(ace.mask);
                        reasons.push(Reason::AllowAce(index));
                    }
                    AceKind::Deny => {
                        deny = deny.union(ace.mask);
                        reasons.push(Reason::DenyAce(index));
                    }
                    AceKind::Audit => unreachable!("filtered above"),
                }
            }
            if is_owner {
                allow = allow.union(AccessMask::OWNER_IMPLICIT);
                reasons.push(Reason::OwnerImplicit);
            }
            if allow.is_empty() && !maximum_allowed { reasons.push(Reason::NoAllowAce); }
            allow.difference(deny) // deny-wins: order never matters
        }
    };
    // Stage 2: narrow to the request (unless MAXIMUM_ALLOWED).
    let mut granted = if maximum_allowed {
        reasons.push(Reason::MaximumAllowed);
        allowed.difference(AccessMask::GENERIC_ANY)
    } else {
        desired.intersection(allowed)
    };
    // Stage 3: MIC removes blocked rights from the grant.
    let mut mic_blocked = AccessMask::NONE;
    if let (Some(label), Some(rights)) = (request.label, request.mic_rights) {
        let verdict = mic_check(request.token.integrity, label, rights, granted);
        mic_blocked = verdict.blocked;
        granted = verdict.allowed;
        if !mic_blocked.is_empty() { reasons.push(Reason::MicBlocked); }
    }
    // Stage 4: verdict bits. Under MAXIMUM_ALLOWED there is no fixed
    // desired set to fall short of; success is "granted something".
    let denied = if maximum_allowed {
        AccessMask::NONE
    } else {
        desired.difference(granted)
    };
    let success = if maximum_allowed {
        !granted.is_empty()
    } else {
        denied.is_empty() && !desired.is_empty()
    };
    // Stage 5: audit against the attempted rights.
    let attempted = if maximum_allowed { granted } else { desired };
    let audit = evaluate_audit(request.token, request.sacl, attempted, success);
    AccessDecision {
        granted, denied, mic_blocked, audit, reasons,
    }
}

// ---------------------------------------------------------------------------
// Tests — every case runs 5 cycles to pin determinism (pure function,
// same input must give byte-identical decisions each cycle).
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests {
    use super::*;
    const CYCLES: usize = 5;
    const READ: AccessMask = AccessMask(0x0001);
    const WRITE: AccessMask = AccessMask(0x0002);
    const EXEC: AccessMask = AccessMask(0x0004);
    const ALL: AccessMask = AccessMask(0x0007);
    fn alice() -> Sid {
        Sid::nt(vec![21, 1000])
    }
    fn bob() -> Sid {
        Sid::nt(vec![21, 1001])
    }
    fn devs() -> Sid {
        Sid::nt(vec![21, 2000])
    }
    fn token() -> Token {
        Token::new(alice(), IntegrityLevel::MEDIUM)
            .with_group(GroupMembership::enabled(devs()))
            .with_group(GroupMembership::enabled(Sid::everyone()))
    }
    fn mic_rights() -> MicRights {
        MicRights::new(READ, WRITE, EXEC)
    }
    #[test]
    fn allow_grants_exactly_desired() {
        for _ in 0..CYCLES {
            let dacl = [Ace::allow(alice(), ALL)];
            let d = check_access(&AccessRequest::new(&token(), Some(&dacl), READ | EXEC));
            assert!(d.is_granted());
            assert_eq!(d.granted, READ | EXEC);
            assert!(d.denied.is_empty());
        }
    }
    #[test]
    fn deny_wins_regardless_of_order() {
        for _ in 0..CYCLES {
            let allow_first = [Ace::allow(alice(), ALL), Ace::deny(alice(), WRITE)];
            let deny_first = [Ace::deny(alice(), WRITE), Ace::allow(alice(), ALL)];
            for dacl in [&allow_first, &deny_first] {
                let d = check_access(&AccessRequest::new(&token(), Some(dacl), ALL));
                assert!(!d.is_granted());
                assert_eq!(d.granted, READ | EXEC);
                assert_eq!(d.denied, WRITE);
            }
        }
    }
    #[test]
    fn group_allow_and_other_user_ignored() {
        for _ in 0..CYCLES {
            let dacl = [Ace::allow(bob(), ALL), Ace::allow(devs(), READ)];
            let d = check_access(&AccessRequest::new(&token(), Some(&dacl), READ));
            assert!(d.is_granted());
            let d = check_access(&AccessRequest::new(&token(), Some(&dacl), WRITE));
            assert!(!d.is_granted());
            assert_eq!(d.denied, WRITE);
        }
    }
    #[test]
    fn null_dacl_grants_empty_dacl_denies() {
        for _ in 0..CYCLES {
            let d = check_access(&AccessRequest::new(&token(), None, ALL));
            assert!(d.is_granted() && d.granted == ALL);
            assert!(d.reasons.contains(&Reason::NullDacl));
            let empty: [Ace; 0] = [];
            let d = check_access(&AccessRequest::new(&token(), Some(&empty), ALL));
            assert!(!d.is_granted() && d.granted.is_empty() && d.denied == ALL);
            assert!(d.reasons.contains(&Reason::EmptyDacl));
        }
    }
    #[test]
    fn deny_only_group_blocks_but_never_allows() {
        for _ in 0..CYCLES {
            let tok = Token::new(alice(), IntegrityLevel::MEDIUM)
                .with_group(GroupMembership::deny_only(devs()));
            let dacl = [Ace::allow(devs(), ALL)];
            let d = check_access(&AccessRequest::new(&tok, Some(&dacl), READ));
            assert!(!d.is_granted());
            let dacl = [Ace::allow(alice(), ALL), Ace::deny(devs(), WRITE)];
            let d = check_access(&AccessRequest::new(&tok, Some(&dacl), ALL));
            assert_eq!(d.granted, READ | EXEC);
        }
    }
    #[test]
    fn disabled_group_and_inherit_only_ace_match_nothing() {
        for _ in 0..CYCLES {
            let tok = Token::new(alice(), IntegrityLevel::MEDIUM)
                .with_group(GroupMembership::disabled(devs()));
            let inherit_only = Ace::allow(alice(), ALL).with_flags(AceFlags {
                object_inherit: true, inherit_only: true, ..AceFlags::default()
            });
            let dacl = [Ace::allow(devs(), ALL), inherit_only];
            let d = check_access(&AccessRequest::new(&tok, Some(&dacl), READ));
            assert!(!d.is_granted() && d.granted.is_empty());
            assert!(dacl[1].propagates_to(false) && !dacl[1].propagates_to(true));
        }
    }
    #[test]
    fn owner_implicit_rights_subject_to_deny() {
        for _ in 0..CYCLES {
            let owner = alice();
            let empty: [Ace; 0] = [];
            let tok = token();
            let mut req = AccessRequest::new(&tok, Some(&empty), AccessMask::READ_CONTROL);
            req.owner = Some(&owner);
            let d = check_access(&req);
            assert!(d.is_granted());
            assert!(d.reasons.contains(&Reason::OwnerImplicit));
            let dacl = [Ace::deny(alice(), AccessMask::WRITE_DAC)];
            let tok = token();
            let mut req = AccessRequest::new(&tok, Some(&dacl), AccessMask::WRITE_DAC);
            req.owner = Some(&owner);
            assert!(!check_access(&req).is_granted());
        }
    }
    #[test]
    fn maximum_allowed_grants_all_but_denied() {
        for _ in 0..CYCLES {
            let dacl = [Ace::allow(devs(), ALL), Ace::deny(alice(), EXEC)];
            let d = check_access(&AccessRequest::new( &token(), Some(&dacl), AccessMask::MAXIMUM_ALLOWED, ));
            assert!(d.is_granted());
            assert_eq!(d.granted, READ | WRITE);
            assert!(d.denied.is_empty());
            let empty: [Ace; 0] = [];
            let d = check_access(&AccessRequest::new( &token(), Some(&empty), AccessMask::MAXIMUM_ALLOWED, ));
            assert!(!d.is_granted() && d.granted.is_empty());
        }
    }
    #[test]
    fn generic_rights_expand_through_mapping() {
        for _ in 0..CYCLES {
            let mapping = GenericMapping {
                read: READ | AccessMask::READ_CONTROL, write: WRITE, execute: EXEC, all: ALL | AccessMask::STANDARD_ALL,
            };
            assert_eq!( mapping.expand(AccessMask::GENERIC_READ | AccessMask::SYNCHRONIZE),
                READ | AccessMask::READ_CONTROL | AccessMask::SYNCHRONIZE
            );
            let dacl = [Ace::allow(alice(), READ | AccessMask::READ_CONTROL)];
            let tok = token();
            let mut req = AccessRequest::new(&tok, Some(&dacl), AccessMask::GENERIC_READ);
            req.generic = Some(mapping);
            let d = check_access(&req);
            assert!(d.is_granted());
            assert_eq!(d.granted, READ | AccessMask::READ_CONTROL);
        }
    }
    #[test]
    fn mic_ladder_orders_and_names() {
        for _ in 0..CYCLES {
            assert_eq!( mic_compare(IntegrityLevel::LOW, IntegrityLevel::MEDIUM), Ordering::Less
            );
            assert_eq!( mic_compare(IntegrityLevel::SYSTEM, IntegrityLevel::HIGH), Ordering::Greater
            );
            assert_eq!( mic_compare(IntegrityLevel::MEDIUM, IntegrityLevel::MEDIUM), Ordering::Equal
            );
            assert!(IntegrityLevel::HIGH.dominates(IntegrityLevel::MEDIUM_PLUS));
            assert_eq!(IntegrityLevel::MEDIUM_PLUS.name(), Some("MediumPlus"));
            assert_eq!(IntegrityLevel(9000).name(), None);
            assert_eq!(IntegrityLevel::PROTECTED.value(), 20480);
        }
    }
    #[test]
    fn mic_no_write_up_blocks_only_write() {
        for _ in 0..CYCLES {
            let label = MicLabel::new(IntegrityLevel::HIGH);
            let v = mic_check(IntegrityLevel::MEDIUM, label, mic_rights(), ALL);
            assert_eq!(v.comparison, Ordering::Less);
            assert_eq!(v.blocked, WRITE);
            assert_eq!(v.allowed, READ | EXEC);
            // At/above the label nothing is blocked.
            let v = mic_check(IntegrityLevel::HIGH, label, mic_rights(), ALL);
            assert!(v.fully_allowed() && v.allowed == ALL);
            let v = mic_check(IntegrityLevel::SYSTEM, label, mic_rights(), ALL);
            assert!(v.fully_allowed());
        }
    }
    #[test]
    fn mic_full_policy_blocks_read_and_execute_too() {
        for _ in 0..CYCLES {
            let policy = MicPolicy {
                no_write_up: true, no_read_up: true, no_execute_up: true,
            };
            let label = MicLabel::with_policy(IntegrityLevel::MEDIUM, policy);
            let mask = ALL | AccessMask::SYNCHRONIZE;
            let v = mic_check(IntegrityLevel::LOW, label, mic_rights(), mask);
            assert_eq!(v.blocked, ALL);
            // Unclassified rights pass MIC; the DACL still governs them.
            assert_eq!(v.allowed, AccessMask::SYNCHRONIZE);
        }
    }
    #[test]
    fn mic_applies_after_dacl_in_full_check() {
        for _ in 0..CYCLES {
            let dacl = [Ace::allow(alice(), ALL)];
            let tok = token();
            let mut req = AccessRequest::new(&tok, Some(&dacl), ALL);
            req.label = Some(MicLabel::new(IntegrityLevel::HIGH));
            req.mic_rights = Some(mic_rights());
            let d = check_access(&req);
            assert!(!d.is_granted());
            assert_eq!(d.granted, READ | EXEC);
            assert_eq!(d.mic_blocked, WRITE);
            assert_eq!(d.denied, WRITE);
            assert!(d.reasons.contains(&Reason::MicBlocked));
        }
    }
    #[test]
    fn audit_success_and_failure_flags() {
        for _ in 0..CYCLES {
            let sacl = [
                Ace::audit(alice(), WRITE, true, false), Ace::audit(alice(), WRITE, false, true),
                Ace::audit(bob(), WRITE, true, true), ];
            let ok = evaluate_audit(&token(), &sacl, WRITE, true);
            assert!(ok.should_audit && ok.success_audited && !ok.failure_audited);
            assert_eq!(ok.matched_aces, vec![0]);
            let bad = evaluate_audit(&token(), &sacl, WRITE, false);
            assert!(bad.should_audit && bad.failure_audited);
            assert_eq!(bad.matched_aces, vec![1]);
            // No mask intersection, no audit.
            let none = evaluate_audit(&token(), &sacl, READ, true);
            assert!(!none.should_audit && none.matched_aces.is_empty());
        }
    }
    #[test]
    fn audit_flag_flows_through_full_check() {
        for _ in 0..CYCLES {
            let dacl = [Ace::allow(alice(), READ)];
            let sacl = [Ace::audit(Sid::everyone(), ALL, true, true)];
            let tok = token();
            let mut req = AccessRequest::new(&tok, Some(&dacl), READ);
            req.sacl = &sacl;
            let d = check_access(&req);
            assert!(d.is_granted() && d.audit.should_audit && d.audit.success_audited);
            let tok = token();
            let mut req = AccessRequest::new(&tok, Some(&dacl), WRITE);
            req.sacl = &sacl;
            let d = check_access(&req);
            assert!(!d.is_granted() && d.audit.failure_audited);
        }
    }
    #[test]
    fn audit_aces_in_dacl_grant_nothing() {
        for _ in 0..CYCLES {
            let dacl = [Ace::audit(alice(), ALL, true, true)];
            let d = check_access(&AccessRequest::new(&token(), Some(&dacl), READ));
            assert!(!d.is_granted() && d.granted.is_empty());
        }
    }
    #[test]
    fn sid_rendering_and_prefix() {
        for _ in 0..CYCLES {
            assert_eq!(Sid::local_system().to_string(), "S-1-5-18");
            assert_eq!(Sid::administrators().to_string(), "S-1-5-32-544");
            assert_eq!(Sid::everyone().to_string(), "S-1-1-0");
            let domain = Sid::nt(vec![21]);
            assert!(domain.is_prefix_of(&alice()));
            assert!(!alice().is_prefix_of(&domain));
            assert!(!alice().is_prefix_of(&alice()));
            assert_eq!(token().principal_sids().len(), 3);
        }
    }
    #[test]
    fn mask_algebra() {
        for _ in 0..CYCLES {
            let m = READ | WRITE;
            assert!(m.contains(READ) && !m.contains(ALL));
            assert!(m.intersects(WRITE | EXEC));
            assert_eq!(m.intersection(WRITE | EXEC), WRITE);
            assert_eq!(m.difference(WRITE), READ);
            assert_eq!(m.count(), 2);
            assert_eq!((!AccessMask::NONE).count(), 32);
            assert_eq!(format!("{:?}", READ), "AccessMask(0x00000001)");
        }
    }
    #[test]
    fn zero_desired_is_not_a_grant() {
        for _ in 0..CYCLES {
            let dacl = [Ace::allow(alice(), ALL)];
            let d = check_access(&AccessRequest::new(&token(), Some(&dacl), AccessMask::NONE));
            assert!(!d.is_granted() && d.granted.is_empty() && d.denied.is_empty());
        }
    }
    #[test]
    fn decisions_are_deterministic_across_cycles() {
        let dacl = [
            Ace::allow(devs(), ALL), Ace::deny(alice(), EXEC), Ace::allow(bob(), ALL), ];
        let sacl = [Ace::audit(alice(), ALL, true, true)];
        let mut first = None;
        for _ in 0..CYCLES {
            let tok = token();
            let mut req = AccessRequest::new(&tok, Some(&dacl), ALL);
            req.sacl = &sacl;
            req.label = Some(MicLabel::new(IntegrityLevel::HIGH));
            req.mic_rights = Some(mic_rights());
            let d = check_access(&req);
            // DACL grants READ|WRITE (EXEC denied), MIC then removes WRITE.
            assert_eq!(d.granted, READ);
            assert_eq!(d.denied, WRITE | EXEC);
            match &first {
                None => first = Some(d), Some(prev) => assert_eq!(*prev, d),
            }
        }
    }
}
