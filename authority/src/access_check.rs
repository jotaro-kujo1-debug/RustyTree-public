//! NT access-check evaluator: translator contract layer.
//!
//! Translator-first ownership: wineserver validates handles, owns token
//! and security-descriptor storage, and applies the final status. This
//! module receives copies (token snapshot + parsed SD view) and returns
//! an evaluation. It never resolves a handle and never emits
//! STATUS_INVALID_HANDLE. The oracle is never consulted on the hot path;
//! guest truth may only seed wineserver/translator caches cold-path.
//!
//! Wine 12.0-rc2 shape (dlls/ntdll/unix/security.c): NtAccessCheck
//! forwards to wineserver `access_check`; NtAccessCheckAndAuditAlarm is
//! a FIXME stub returning STATUS_NOT_IMPLEMENTED. Wiring this evaluator
//! live therefore needs a wineserver token-snapshot export first; until
//! then this is the tested contract, not a live Wine proof.

pub const SE_GROUP_MANDATORY: u32 = 0x0000_0001;
pub const SE_GROUP_ENABLED_BY_DEFAULT: u32 = 0x0000_0002;
pub const SE_GROUP_ENABLED: u32 = 0x0000_0004;
pub const SE_GROUP_OWNER: u32 = 0x0000_0008;
pub const SE_GROUP_USE_FOR_DENY_ONLY: u32 = 0x0000_0010;
pub const SE_GROUP_LOGON_ID: u32 = 0xC000_0000;

pub const DELETE: u32 = 0x0001_0000;
pub const READ_CONTROL: u32 = 0x0002_0000;
pub const WRITE_DAC: u32 = 0x0004_0000;
pub const WRITE_OWNER: u32 = 0x0008_0000;
pub const SYNCHRONIZE: u32 = 0x0010_0000;
pub const ACCESS_SYSTEM_SECURITY: u32 = 0x0100_0000;
pub const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
pub const GENERIC_ALL: u32 = 0x1000_0000;
pub const GENERIC_EXECUTE: u32 = 0x2000_0000;
pub const GENERIC_WRITE: u32 = 0x4000_0000;
pub const GENERIC_READ: u32 = 0x8000_0000;

pub const SE_DACL_PRESENT: u16 = 0x0004;
pub const SE_SACL_PRESENT: u16 = 0x0010;
pub const SE_DACL_AUTO_INHERITED: u16 = 0x0400;
pub const SE_DACL_PROTECTED: u16 = 0x1000;
pub const SE_SELF_RELATIVE: u16 = 0x8000;

pub const SUCCESS_ACCESS_ACE_FLAG: u8 = 0x40;
pub const FAILED_ACCESS_ACE_FLAG: u8 = 0x80;

pub const SYSTEM_MANDATORY_LABEL_NO_WRITE_UP: u32 = 0x1;
pub const SYSTEM_MANDATORY_LABEL_NO_READ_UP: u32 = 0x2;
pub const SYSTEM_MANDATORY_LABEL_NO_EXECUTE_UP: u32 = 0x4;

// File/key specific-bit unions used for MIC stripping.
const MIC_WRITE_BITS: u32 = 0x000D_0116; // DELETE|WRITE_DAC|WRITE_OWNER|write/append/EA/attrs
const MIC_READ_BITS: u32 = 0x0002_0089; // READ_CONTROL|read data/EA/attrs
const MIC_EXECUTE_BITS: u32 = 0x0000_0020; // FILE_EXECUTE / KEY_EXECUTE-ish

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Sid {
    pub revision: u8,
    pub authority: [u8; 6],
    pub sub_authorities: Vec<u32>,
}

impl Sid {
    pub fn new(authority: u64, sub_authorities: Vec<u32>) -> Self {
        let mut a = [0u8; 6];
        for i in 0..6 {
            a[5 - i] = ((authority >> (8 * i)) & 0xff) as u8;
        }
        Self { revision: 1, authority: a, sub_authorities }
    }
    pub fn everyone() -> Self { Self::new(1, vec![0]) } // S-1-1-0
    pub fn owner_rights() -> Self { Self::new(3, vec![4]) } // S-1-3-4
    pub fn integrity(rid: u32) -> Self { Self::new(16, vec![rid]) } // S-1-16-<rid>
    pub fn is_owner_rights(&self) -> bool { *self == Self::owner_rights() }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupSid {
    pub sid: Sid,
    pub attributes: u32,
}
impl GroupSid {
    pub fn is_deny_only(&self) -> bool { self.attributes & SE_GROUP_USE_FOR_DENY_ONLY != 0 }
    pub fn is_enabled(&self) -> bool { self.attributes & SE_GROUP_ENABLED != 0 }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenType { Primary, Impersonation }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImpersonationLevel { Anonymous, Identification, Impersonation, Delegation }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrityLevel {
    pub sid: Sid,
    pub raw_level: u32,
    pub policy: u32,
    pub present: bool,
}
impl IntegrityLevel {
    pub fn from_rid(rid: u32, policy: u32) -> Self {
        Self { sid: Sid::integrity(rid), raw_level: rid, policy, present: true }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrivilegeName {
    SeTakeOwnership,
    SeBackup,
    SeRestore,
    SeSecurity,
    SeChangeNotify,
    SeCreateToken,
    Other(String),
}
impl PrivilegeName {
    pub fn luid(&self) -> u64 {
        match self {
            Self::SeCreateToken => 2,
            Self::SeSecurity => 8,
            Self::SeTakeOwnership => 9,
            Self::SeBackup => 17,
            Self::SeRestore => 18,
            Self::SeChangeNotify => 23,
            Self::Other(_) => 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrivilegeEntry {
    pub name: PrivilegeName,
    pub present: bool,
    pub enabled: bool,
    pub enabled_by_default: bool,
    pub used_for_access: bool,
}
impl PrivilegeEntry {
    pub fn enabled(name: PrivilegeName) -> Self {
        Self { name, present: true, enabled: true, enabled_by_default: true, used_for_access: false }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrivilegeSet {
    pub entries: Vec<PrivilegeEntry>,
}
impl PrivilegeSet {
    pub fn has_enabled(&self, name: &PrivilegeName) -> bool {
        self.entries.iter().any(|e| &e.name == name && e.present && e.enabled)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenSnapshot {
    pub token_ref: u64, // wineserver id; translator never looks it up
    pub user_sid: Sid,
    pub group_sids: Vec<GroupSid>,
    pub restricted_sids: Vec<Sid>,
    pub privileges: PrivilegeSet,
    pub integrity: IntegrityLevel,
    pub session_id: u32,
    pub token_type: TokenType,
    pub impersonation_level: Option<ImpersonationLevel>,
    pub owner_sid: Option<Sid>,
    pub logon_sid: Option<Sid>,
    pub app_container_sid: Option<Sid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AceType {
    AccessAllowed,
    AccessDenied,
    SystemAudit,
    SystemAlarm,
    AccessAllowedObject,
    AccessDeniedObject,
    SystemAuditObject,
    SystemAlarmObject,
    AccessAllowedCallback,
    AccessDeniedCallback,
    SystemMandatoryLabel,
    Other(u8),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ace {
    pub ace_type: AceType,
    pub ace_flags: u8,
    pub access_mask: u32,
    pub sid: Sid,
}
impl Ace {
    pub fn allow(mask: u32, sid: Sid) -> Self {
        Self { ace_type: AceType::AccessAllowed, ace_flags: 0, access_mask: mask, sid }
    }
    pub fn deny(mask: u32, sid: Sid) -> Self {
        Self { ace_type: AceType::AccessDenied, ace_flags: 0, access_mask: mask, sid }
    }
    pub fn audit(mask: u32, sid: Sid, flags: u8) -> Self {
        Self { ace_type: AceType::SystemAudit, ace_flags: flags, access_mask: mask, sid }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dacl {
    Null,  // SE_DACL_PRESENT with NULL pointer: everyone full access
    Empty, // present, zero ACEs: deny all (owner implicit aside)
    Aces(Vec<Ace>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sacl {
    pub aces: Vec<Ace>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SdControl(pub u16);
impl SdControl {
    pub fn dacl_present(&self) -> bool { self.0 & SE_DACL_PRESENT != 0 }
    pub fn sacl_present(&self) -> bool { self.0 & SE_SACL_PRESENT != 0 }
    pub fn self_relative(&self) -> bool { self.0 & SE_SELF_RELATIVE != 0 }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecurityDescriptorView {
    pub owner: Option<Sid>,
    pub group: Option<Sid>,
    pub dacl: Dacl,
    pub sacl: Option<Sacl>,
    pub control: SdControl,
    pub integrity_label: Option<IntegrityLevel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DesiredAccess(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GenericMapping {
    pub generic_read: u32,
    pub generic_write: u32,
    pub generic_execute: u32,
    pub generic_all: u32,
}
impl GenericMapping {
    pub fn file() -> Self {
        Self {
            generic_read: 0x0012_0089,
            generic_write: 0x0012_0116,
            generic_execute: 0x0012_00A0,
            generic_all: 0x001F_01FF,
        }
    }
    pub fn expand(&self, mask: u32) -> u32 {
        let mut out = mask & !(GENERIC_READ | GENERIC_WRITE | GENERIC_EXECUTE | GENERIC_ALL);
        if mask & GENERIC_READ != 0 { out |= self.generic_read; }
        if mask & GENERIC_WRITE != 0 { out |= self.generic_write; }
        if mask & GENERIC_EXECUTE != 0 { out |= self.generic_execute; }
        if mask & GENERIC_ALL != 0 { out |= self.generic_all; }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRequest {
    pub subsystem_name: String,
    pub object_type_name: String,
    pub object_name: String,
    pub handle_id: u64,
    pub object_creation: bool,
    pub generate_on_close: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessCheckService { NtAccessCheck, NtAccessCheckAndAuditAlarm }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ObjectType {
    File, Key, Mutant, Event, Semaphore, Section, Process, Thread,
    Token, DirectoryObject, SymbolicLink, Generic,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubjectContext {
    pub token: TokenSnapshot,
    pub is_impersonating: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessCheckRequest {
    pub service: AccessCheckService,
    pub object_type: ObjectType,
    pub subject: SubjectContext,
    pub security_descriptor: SecurityDescriptorView,
    pub desired_access: DesiredAccess,
    pub generic_mapping: GenericMapping,
    pub audit: Option<AuditRequest>,
    pub pre_validated_handle: bool, // wineserver checked handle first
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessDecision { Allow, Partial, Deny }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessStatus {
    Success,
    AccessDenied,
    InvalidParameter,
    NotSupported,
    PrivilegeNotHeld,
    AuditFailure,
    // Deliberately no InvalidHandle: handle authority is wineserver's.
}
impl AccessStatus {
    pub fn ntstatus(&self) -> u32 {
        match self {
            Self::Success => 0x0000_0000,
            Self::AccessDenied => 0xC000_0022,
            Self::InvalidParameter => 0xC000_000D,
            Self::NotSupported => 0xC000_00BB,
            Self::PrivilegeNotHeld => 0xC000_0061,
            Self::AuditFailure => 0xC000_00AE,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicResult {
    NotApplicable,
    Allowed,
    NoWriteUpBlocked,
    NoReadUpBlocked,
    ExecuteUpBlocked,
    BothBlocked,
    UnknownIntegrityLevel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DenySource {
    WineserverAuthority,
    TranslatorDaclDeny,
    TranslatorMicDeny,
    TranslatorEmptyDacl,
    TranslatorMissingPrivilege,
    TranslatorMalformedInput,
    TranslatorNoAllowAce,
    TranslatorRestrictedTokenUnsupported,
    Unspecified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchBasis {
    UserSid, GroupSid, DenyOnlyGroupSid, OwnerRightsSid, LogonSid, NoMatch,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Contribution { Granted, Denied, OverlapNone, NoMatch, Skipped }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AceDecision {
    pub ace_index: u32,
    pub ace_type: AceType,
    pub sid_matched: bool,
    pub matched_via: MatchBasis,
    pub mask_overlap: u32,
    pub contributed: Contribution,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DaclWalkTrace {
    pub requested: u32,
    pub granted: u32,
    pub denied_bits: u32,
    pub ace_decisions: Vec<AceDecision>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivilegeOverrideSource { Ownership, Backup, Restore, Security }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrivilegeUse {
    pub privilege: PrivilegeName,
    pub rights_granted: u32,
    pub source: PrivilegeOverrideSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEvent {
    pub ace_index: u32,
    pub subject_sid: Sid,
    pub matched_via: MatchBasis,
    pub access_mask: u32,
    pub success: bool,
    pub audit_flags: u8,
    pub object_name: String,
    pub object_type_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditNotPerformed {
    NoSacl,
    NoMatchingAce,
    NotRequested,
    AuditSinkUnavailable, // Wine has no Windows Event Log / ETW sink
    NotImplementedForObjectType,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditResult {
    pub required: bool,
    pub performed: bool,
    pub events: Vec<AuditEvent>,
    pub not_performed: Option<AuditNotPerformed>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessCheckResult {
    pub decision: AccessDecision,
    pub granted_access: u32,
    pub remaining_access: u32,
    pub access_status: AccessStatus,
    pub mic: MicResult,
    pub privileges_used: Vec<PrivilegeUse>,
    pub audit: AuditResult,
    pub deny_source: DenySource,
    pub dacl_walk_trace: DaclWalkTrace,
}

// ---- Allowlist route ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallOrigin { HotPath, ColdPath }

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AccessCheckRouteKey {
    pub service: AccessCheckService,
    pub object_type: ObjectType,
    pub audit_requested: bool,
}
impl std::hash::Hash for AccessCheckService {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (*self as u8).hash(state);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessCheckBackend { RustTranslator, WineserverLegacy, UnicornSlice }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessCheckFallback { Wineserver, FailClosed, Deny }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessCheckRoute {
    pub key: AccessCheckRouteKey,
    pub backend: AccessCheckBackend,
    pub fallback: AccessCheckFallback,
    pub hot_path_calls_oracle: bool, // must be false
}
impl AccessCheckRoute {
    pub fn validate(&self) -> Result<(), DenySource> {
        if self.hot_path_calls_oracle {
            return Err(DenySource::WineserverAuthority);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccessCheckAllowlist {
    pub routes: Vec<AccessCheckRoute>,
}
impl AccessCheckAllowlist {
    pub fn lookup(&self, key: &AccessCheckRouteKey) -> Option<&AccessCheckRoute> {
        self.routes.iter().find(|r| &r.key == key)
    }
    /// Unlisted triples have no translator route: wineserver legacy,
    /// never generic STATUS_NOT_IMPLEMENTED sniffing.
    pub fn backend_for(&self, key: &AccessCheckRouteKey) -> AccessCheckBackend {
        self.lookup(key).map(|r| r.backend).unwrap_or(AccessCheckBackend::WineserverLegacy)
    }
}

// ---- Evaluator ----

fn match_basis(token: &TokenSnapshot, owner: &Option<Sid>, ace_sid: &Sid, for_deny: bool) -> MatchBasis {
    if ace_sid.is_owner_rights() {
        if owner.as_ref() == Some(&token.user_sid) {
            return MatchBasis::OwnerRightsSid;
        }
        return MatchBasis::NoMatch;
    }
    if *ace_sid == Sid::everyone() {
        return MatchBasis::GroupSid;
    }
    if *ace_sid == token.user_sid {
        return MatchBasis::UserSid;
    }
    if token.logon_sid.as_ref() == Some(ace_sid) {
        return MatchBasis::LogonSid;
    }
    for g in &token.group_sids {
        if g.sid == *ace_sid {
            if g.is_deny_only() {
                // Deny-only groups match deny ACEs only, never allow.
                return if for_deny { MatchBasis::DenyOnlyGroupSid } else { MatchBasis::NoMatch };
            }
            if g.is_enabled() {
                return MatchBasis::GroupSid;
            }
            return MatchBasis::NoMatch;
        }
    }
    MatchBasis::NoMatch
}

fn audit_result(req: &AccessCheckRequest, desired: u32, granted: u32) -> AuditResult {
    let Some(audit_req) = &req.audit else {
        return AuditResult { required: false, performed: false, events: vec![],
            not_performed: Some(AuditNotPerformed::NotRequested) };
    };
    let Some(sacl) = &req.security_descriptor.sacl else {
        return AuditResult { required: false, performed: false, events: vec![],
            not_performed: Some(AuditNotPerformed::NoSacl) };
    };
    let success = granted & desired == desired;
    let mut events = Vec::new();
    for (i, ace) in sacl.aces.iter().enumerate() {
        if ace.ace_type != AceType::SystemAudit && ace.ace_type != AceType::SystemAuditObject {
            continue;
        }
        let basis = match_basis(&req.subject.token, &req.security_descriptor.owner, &ace.sid, false);
        if basis == MatchBasis::NoMatch { continue; }
        let overlap = req.generic_mapping.expand(ace.access_mask) & desired;
        if overlap == 0 { continue; }
        let flag_ok = ace.ace_flags == 0
            || (success && ace.ace_flags & SUCCESS_ACCESS_ACE_FLAG != 0)
            || (!success && ace.ace_flags & FAILED_ACCESS_ACE_FLAG != 0);
        if !flag_ok { continue; }
        events.push(AuditEvent {
            ace_index: i as u32,
            subject_sid: req.subject.token.user_sid.clone(),
            matched_via: basis,
            access_mask: overlap,
            success,
            audit_flags: ace.ace_flags,
            object_name: audit_req.object_name.clone(),
            object_type_name: audit_req.object_type_name.clone(),
        });
    }
    if events.is_empty() {
        AuditResult { required: false, performed: false, events,
            not_performed: Some(AuditNotPerformed::NoMatchingAce) }
    } else {
        // Structured events for the probe manifest; no Windows audit
        // sink exists in Wine, so performed stays honestly false.
        AuditResult { required: true, performed: false, events,
            not_performed: Some(AuditNotPerformed::AuditSinkUnavailable) }
    }
}

fn finish(req: &AccessCheckRequest, desired: u32, granted: u32, mic: MicResult,
          privileges_used: Vec<PrivilegeUse>, deny_source: DenySource,
          mut trace: DaclWalkTrace, max_allowed: bool) -> AccessCheckResult {
    let granted = granted & desired;
    let remaining = desired & !granted;
    trace.requested = desired;
    trace.granted = granted;
    let (decision, status) = if remaining == 0 {
        (AccessDecision::Allow, AccessStatus::Success)
    } else if granted != 0 {
        (AccessDecision::Partial,
         if max_allowed { AccessStatus::Success } else { AccessStatus::AccessDenied })
    } else {
        (AccessDecision::Deny, AccessStatus::AccessDenied)
    };
    let deny_source = if remaining == 0 { DenySource::Unspecified } else { deny_source };
    AccessCheckResult {
        decision,
        granted_access: granted,
        remaining_access: remaining,
        access_status: status,
        mic,
        privileges_used,
        audit: audit_result(req, desired, granted),
        deny_source,
        dacl_walk_trace: trace,
    }
}

pub fn evaluate_access_check(req: &AccessCheckRequest) -> AccessCheckResult {
    let token = &req.subject.token;
    let sd = &req.security_descriptor;
    let mapping = req.generic_mapping;
    let max_allowed = req.desired_access.0 & MAXIMUM_ALLOWED != 0;
    let mut desired = mapping.expand(req.desired_access.0 & !MAXIMUM_ALLOWED);
    if max_allowed && desired == 0 {
        desired = mapping.expand(GENERIC_ALL) | ACCESS_SYSTEM_SECURITY & req.desired_access.0;
    }

    if !req.pre_validated_handle {
        // Handle authority is wineserver's; translator refuses to guess
        // and never emits InvalidHandle itself.
        return finish(req, desired, 0, MicResult::NotApplicable, vec![],
            DenySource::WineserverAuthority, DaclWalkTrace::default(), max_allowed);
    }
    if !token.restricted_sids.is_empty() {
        // Restricted-token dual check not implemented; honest status,
        // no fabricated intersection.
        let mut r = finish(req, desired, 0, MicResult::NotApplicable, vec![],
            DenySource::TranslatorRestrictedTokenUnsupported, DaclWalkTrace::default(), max_allowed);
        r.access_status = AccessStatus::NotSupported;
        r.decision = AccessDecision::Deny;
        return r;
    }
    if desired & ACCESS_SYSTEM_SECURITY != 0
        && !token.privileges.has_enabled(&PrivilegeName::SeSecurity)
    {
        let mut r = finish(req, desired, 0, MicResult::NotApplicable, vec![],
            DenySource::TranslatorMissingPrivilege, DaclWalkTrace::default(), max_allowed);
        r.access_status = AccessStatus::PrivilegeNotHeld;
        return r;
    }

    let mut trace = DaclWalkTrace::default();
    let mut granted = 0u32;
    let mut denied_bits = 0u32;
    let mut empty_dacl = false;

    match &sd.dacl {
        Dacl::Null => { granted = desired; }
        Dacl::Empty => { empty_dacl = true; }
        Dacl::Aces(aces) => {
            // Deny pass first: a matching deny bit can never be
            // re-granted by a later allow ACE.
            for (i, ace) in aces.iter().enumerate() {
                if ace.ace_type != AceType::AccessDenied && ace.ace_type != AceType::AccessDeniedObject {
                    continue;
                }
                let basis = match_basis(token, &sd.owner, &ace.sid, true);
                let overlap = mapping.expand(ace.access_mask) & desired;
                let matched = basis != MatchBasis::NoMatch;
                if matched { denied_bits |= overlap; }
                trace.ace_decisions.push(AceDecision {
                    ace_index: i as u32, ace_type: ace.ace_type, sid_matched: matched,
                    matched_via: basis, mask_overlap: overlap,
                    contributed: if !matched { Contribution::NoMatch }
                        else if overlap == 0 { Contribution::OverlapNone }
                        else { Contribution::Denied },
                });
            }
            for (i, ace) in aces.iter().enumerate() {
                if ace.ace_type != AceType::AccessAllowed && ace.ace_type != AceType::AccessAllowedObject {
                    continue;
                }
                let basis = match_basis(token, &sd.owner, &ace.sid, false);
                let overlap = mapping.expand(ace.access_mask) & desired & !denied_bits;
                let matched = basis != MatchBasis::NoMatch;
                if matched { granted |= overlap; }
                trace.ace_decisions.push(AceDecision {
                    ace_index: i as u32, ace_type: ace.ace_type, sid_matched: matched,
                    matched_via: basis, mask_overlap: overlap,
                    contributed: if !matched { Contribution::NoMatch }
                        else if overlap == 0 { Contribution::OverlapNone }
                        else { Contribution::Granted },
                });
            }
        }
    }
    trace.denied_bits = denied_bits;

    // Owner implicit READ_CONTROL/WRITE_DAC, unless explicitly denied.
    if sd.owner.as_ref() == Some(&token.user_sid) {
        granted |= desired & (READ_CONTROL | WRITE_DAC) & !denied_bits;
    }

    // Privilege overrides (narrow): bypass DACL for their bit sets.
    let mut privileges_used = Vec::new();
    let mut apply_privilege = |name: PrivilegeName, bits: u32, source: PrivilegeOverrideSource,
                               granted: &mut u32| {
        if token.privileges.has_enabled(&name) {
            let give = desired & bits & !*granted;
            if give != 0 {
                *granted |= give;
                privileges_used.push(PrivilegeUse { privilege: name, rights_granted: give, source });
            }
        }
    };
    apply_privilege(PrivilegeName::SeTakeOwnership, WRITE_OWNER,
        PrivilegeOverrideSource::Ownership, &mut granted);
    apply_privilege(PrivilegeName::SeBackup,
        mapping.generic_read | READ_CONTROL, PrivilegeOverrideSource::Backup, &mut granted);
    apply_privilege(PrivilegeName::SeRestore,
        mapping.generic_write | WRITE_DAC | WRITE_OWNER, PrivilegeOverrideSource::Restore, &mut granted);
    apply_privilege(PrivilegeName::SeSecurity, ACCESS_SYSTEM_SECURITY,
        PrivilegeOverrideSource::Security, &mut granted);

    // MIC: separate gate even when DACL/privilege would allow.
    let mut mic = MicResult::NotApplicable;
    let mut mic_blocked = 0u32;
    if let Some(label) = &sd.integrity_label {
        if !label.present || !token.integrity.present {
            mic = MicResult::UnknownIntegrityLevel;
        } else if token.integrity.raw_level >= label.raw_level {
            mic = MicResult::Allowed;
        } else {
            let mut kinds = 0;
            if label.policy & SYSTEM_MANDATORY_LABEL_NO_WRITE_UP != 0 {
                mic_blocked |= granted & MIC_WRITE_BITS; kinds |= 1;
            }
            if label.policy & SYSTEM_MANDATORY_LABEL_NO_READ_UP != 0 {
                mic_blocked |= granted & MIC_READ_BITS; kinds |= 2;
            }
            if label.policy & SYSTEM_MANDATORY_LABEL_NO_EXECUTE_UP != 0 {
                mic_blocked |= granted & MIC_EXECUTE_BITS; kinds |= 4;
            }
            granted &= !mic_blocked;
            mic = match kinds {
                0 => MicResult::Allowed,
                1 => MicResult::NoWriteUpBlocked,
                2 => MicResult::NoReadUpBlocked,
                4 => MicResult::ExecuteUpBlocked,
                _ => MicResult::BothBlocked,
            };
        }
    }

    let remaining = desired & !granted;
    let deny_source = if remaining == 0 {
        DenySource::Unspecified
    } else if mic_blocked & remaining != 0 {
        DenySource::TranslatorMicDeny
    } else if empty_dacl {
        DenySource::TranslatorEmptyDacl
    } else if denied_bits & remaining != 0 {
        DenySource::TranslatorDaclDeny
    } else {
        DenySource::TranslatorNoAllowAce
    };

    finish(req, desired, granted, mic, privileges_used, deny_source, trace, max_allowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user() -> Sid { Sid::new(5, vec![21, 0, 0, 0, 1000]) }
    fn group() -> Sid { Sid::new(5, vec![32, 545]) }
    fn token() -> TokenSnapshot {
        TokenSnapshot {
            token_ref: 1,
            user_sid: user(),
            group_sids: vec![GroupSid { sid: group(), attributes: SE_GROUP_ENABLED | SE_GROUP_MANDATORY }],
            restricted_sids: vec![],
            privileges: PrivilegeSet::default(),
            integrity: IntegrityLevel::from_rid(8192, SYSTEM_MANDATORY_LABEL_NO_WRITE_UP),
            session_id: 1,
            token_type: TokenType::Primary,
            impersonation_level: None,
            owner_sid: Some(user()),
            logon_sid: None,
            app_container_sid: None,
        }
    }
    fn sd(dacl: Dacl) -> SecurityDescriptorView {
        SecurityDescriptorView {
            owner: Some(Sid::new(5, vec![32, 544])),
            group: None,
            dacl,
            sacl: None,
            control: SdControl(SE_DACL_PRESENT | SE_SELF_RELATIVE),
            integrity_label: None,
        }
    }
    fn req(dacl: Dacl, desired: u32) -> AccessCheckRequest {
        AccessCheckRequest {
            service: AccessCheckService::NtAccessCheck,
            object_type: ObjectType::File,
            subject: SubjectContext { token: token(), is_impersonating: false },
            security_descriptor: sd(dacl),
            desired_access: DesiredAccess(desired),
            generic_mapping: GenericMapping::file(),
            audit: None,
            pre_validated_handle: true,
        }
    }
    const READ_DATA: u32 = 0x0000_0001;
    const WRITE_DATA: u32 = 0x0000_0002;

    #[test]
    fn allow_ace_permits() {
        let r = evaluate_access_check(&req(Dacl::Aces(vec![Ace::allow(READ_DATA, user())]), READ_DATA));
        assert_eq!(r.decision, AccessDecision::Allow);
        assert_eq!(r.access_status, AccessStatus::Success);
        assert_eq!(r.granted_access, READ_DATA);
    }

    #[test]
    fn deny_ace_wins_over_allow() {
        // Allow listed first on purpose: deny still wins.
        let r = evaluate_access_check(&req(Dacl::Aces(vec![
            Ace::allow(READ_DATA | WRITE_DATA, user()),
            Ace::deny(WRITE_DATA, Sid::everyone()),
        ]), READ_DATA | WRITE_DATA));
        assert_eq!(r.granted_access, READ_DATA);
        assert_eq!(r.deny_source, DenySource::TranslatorDaclDeny);
        let r = evaluate_access_check(&req(Dacl::Aces(vec![
            Ace::allow(READ_DATA | WRITE_DATA, user()),
            Ace::deny(WRITE_DATA, group()),
        ]), READ_DATA | WRITE_DATA));
        assert_eq!(r.granted_access, READ_DATA);
        assert_eq!(r.access_status, AccessStatus::AccessDenied);
        assert_eq!(r.deny_source, DenySource::TranslatorDaclDeny);
    }

    #[test]
    fn null_dacl_allows_empty_dacl_denies() {
        let r = evaluate_access_check(&req(Dacl::Null, READ_DATA | WRITE_DATA));
        assert_eq!(r.decision, AccessDecision::Allow);
        let r = evaluate_access_check(&req(Dacl::Empty, READ_DATA));
        assert_eq!(r.decision, AccessDecision::Deny);
        assert_eq!(r.deny_source, DenySource::TranslatorEmptyDacl);
    }

    #[test]
    fn deny_only_group_matches_deny_not_allow() {
        let mut q = req(Dacl::Aces(vec![Ace::allow(READ_DATA, group())]), READ_DATA);
        q.subject.token.group_sids[0].attributes = SE_GROUP_USE_FOR_DENY_ONLY;
        let r = evaluate_access_check(&q);
        assert_eq!(r.decision, AccessDecision::Deny);
        q.security_descriptor.dacl = Dacl::Aces(vec![
            Ace::allow(READ_DATA, user()),
            Ace::deny(READ_DATA, group()),
        ]);
        let r = evaluate_access_check(&q);
        assert_eq!(r.decision, AccessDecision::Deny);
        assert_eq!(r.deny_source, DenySource::TranslatorDaclDeny);
    }

    #[test]
    fn mic_no_write_up_blocks_write_not_read() {
        let mut q = req(Dacl::Aces(vec![Ace::allow(READ_DATA | WRITE_DATA, user())]),
            READ_DATA | WRITE_DATA);
        q.security_descriptor.integrity_label =
            Some(IntegrityLevel::from_rid(12288, SYSTEM_MANDATORY_LABEL_NO_WRITE_UP));
        let r = evaluate_access_check(&q);
        assert_eq!(r.granted_access, READ_DATA);
        assert_eq!(r.mic, MicResult::NoWriteUpBlocked);
        assert_eq!(r.deny_source, DenySource::TranslatorMicDeny);
    }

    #[test]
    fn mic_no_read_up_blocks_read() {
        let mut q = req(Dacl::Aces(vec![Ace::allow(READ_DATA, user())]), READ_DATA);
        q.security_descriptor.integrity_label = Some(IntegrityLevel::from_rid(12288,
            SYSTEM_MANDATORY_LABEL_NO_WRITE_UP | SYSTEM_MANDATORY_LABEL_NO_READ_UP));
        let r = evaluate_access_check(&q);
        assert_eq!(r.decision, AccessDecision::Deny);
        assert_eq!(r.mic, MicResult::BothBlocked);
    }

    #[test]
    fn access_system_security_requires_privilege() {
        let r = evaluate_access_check(&req(Dacl::Null, ACCESS_SYSTEM_SECURITY));
        assert_eq!(r.access_status, AccessStatus::PrivilegeNotHeld);
        assert_eq!(r.access_status.ntstatus(), 0xC000_0061);
        let mut q = req(Dacl::Null, ACCESS_SYSTEM_SECURITY);
        q.subject.token.privileges.entries.push(PrivilegeEntry::enabled(PrivilegeName::SeSecurity));
        let r = evaluate_access_check(&q);
        assert_eq!(r.decision, AccessDecision::Allow);
    }

    #[test]
    fn backup_privilege_overrides_read() {
        let mut q = req(Dacl::Empty, READ_DATA);
        q.subject.token.privileges.entries.push(PrivilegeEntry::enabled(PrivilegeName::SeBackup));
        let r = evaluate_access_check(&q);
        assert_eq!(r.decision, AccessDecision::Allow);
        assert_eq!(r.privileges_used.len(), 1);
    }

    #[test]
    fn owner_implicit_rights_unless_denied() {
        let mut q = req(Dacl::Empty, READ_CONTROL | WRITE_DAC);
        q.security_descriptor.owner = Some(user());
        let r = evaluate_access_check(&q);
        assert_eq!(r.decision, AccessDecision::Allow);
        q.security_descriptor.dacl = Dacl::Aces(vec![Ace::deny(WRITE_DAC, user())]);
        let r = evaluate_access_check(&q);
        assert_eq!(r.granted_access, READ_CONTROL);
    }

    #[test]
    fn owner_rights_sid_matches_owner() {
        let mut q = req(Dacl::Aces(vec![Ace::allow(READ_DATA, Sid::owner_rights())]), READ_DATA);
        q.security_descriptor.owner = Some(user());
        assert_eq!(evaluate_access_check(&q).decision, AccessDecision::Allow);
        q.security_descriptor.owner = Some(Sid::new(5, vec![32, 544]));
        assert_eq!(evaluate_access_check(&q).decision, AccessDecision::Deny);
    }

    #[test]
    fn generic_expansion() {
        let r = evaluate_access_check(&req(
            Dacl::Aces(vec![Ace::allow(GenericMapping::file().generic_read, user())]),
            GENERIC_READ));
        assert_eq!(r.decision, AccessDecision::Allow);
        assert_eq!(r.granted_access, GenericMapping::file().generic_read);
    }

    #[test]
    fn audit_requested_with_sacl_honest_sink_unavailable() {
        let mut q = req(Dacl::Aces(vec![Ace::allow(READ_DATA, user())]), READ_DATA);
        q.service = AccessCheckService::NtAccessCheckAndAuditAlarm;
        q.audit = Some(AuditRequest {
            subsystem_name: "RustyTree".into(),
            object_type_name: "File".into(),
            object_name: "NKTestFile.txt".into(),
            handle_id: 0x40,
            object_creation: false,
            generate_on_close: false,
        });
        q.security_descriptor.sacl = Some(Sacl { aces: vec![
            Ace::audit(READ_DATA, user(), SUCCESS_ACCESS_ACE_FLAG),
            Ace::audit(WRITE_DATA, group(), SUCCESS_ACCESS_ACE_FLAG),
        ]});
        let r = evaluate_access_check(&q);
        assert!(r.audit.required);
        assert!(!r.audit.performed);
        assert_eq!(r.audit.not_performed, Some(AuditNotPerformed::AuditSinkUnavailable));
        assert_eq!(r.audit.events.len(), 1); // structured event only on match
    }

    #[test]
    fn restricted_token_not_supported() {
        let mut q = req(Dacl::Null, READ_DATA);
        q.subject.token.restricted_sids = vec![Sid::everyone()];
        let r = evaluate_access_check(&q);
        assert_eq!(r.access_status, AccessStatus::NotSupported);
        assert_eq!(r.deny_source, DenySource::TranslatorRestrictedTokenUnsupported);
    }

    #[test]
    fn route_allowlist_and_hot_path_oracle_rejection() {
        let key = AccessCheckRouteKey {
            service: AccessCheckService::NtAccessCheckAndAuditAlarm,
            object_type: ObjectType::File,
            audit_requested: true,
        };
        let list = AccessCheckAllowlist { routes: vec![AccessCheckRoute {
            key: key.clone(),
            backend: AccessCheckBackend::RustTranslator,
            fallback: AccessCheckFallback::FailClosed,
            hot_path_calls_oracle: false,
        }]};
        assert_eq!(list.backend_for(&key), AccessCheckBackend::RustTranslator);
        let unlisted = AccessCheckRouteKey { object_type: ObjectType::Key, ..key.clone() };
        assert_eq!(list.backend_for(&unlisted), AccessCheckBackend::WineserverLegacy);
        let bad = AccessCheckRoute { hot_path_calls_oracle: true, ..list.routes[0].clone() };
        assert!(bad.validate().is_err());
    }

    #[test]
    fn unvalidated_handle_never_invalid_handle() {
        let mut q = req(Dacl::Null, READ_DATA);
        q.pre_validated_handle = false;
        let r = evaluate_access_check(&q);
        assert_eq!(r.deny_source, DenySource::WineserverAuthority);
        assert_ne!(r.access_status.ntstatus(), 0xC000_0008);
    }
}
