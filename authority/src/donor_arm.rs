//! Donor arm router: narrow exact-triple allowlist, deny by default.
//! Routing needs an exact (service, object, info) triple on the list,
//! a bound non-zero session, and a wake policy permitting Wine's status.
//! STATUS_NOT_IMPLEMENTED alone never routes; there are no wildcards.
//! Unlisted calls surface Wine's own status (no invented answer);
//! session-0/unbound fail closed. Info codes are router-local audit ids.
//! Std only, original code.
#![allow(dead_code)]
use std::collections::BTreeMap;
pub const STATUS_SUCCESS: u32 = 0x0000_0000;
pub const STATUS_NOT_IMPLEMENTED: u32 = 0xC000_0002;
pub const STATUS_INVALID_INFO_CLASS: u32 = 0xC000_0003;
pub const STATUS_ACCESS_DENIED: u32 = 0xC000_0022;
pub const STATUS_NOT_SUPPORTED: u32 = 0xC000_00BB;
pub const MAX_ENTRIES: usize = 256;
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Service {
    QueryToken, QueryObject, QuerySession, QueryKey, QueryValue, SetValue,
}
impl Service {
    pub const ALL: [Service; 6] = [
        Service::QueryToken, Service::QueryObject, Service::QuerySession, Service::QueryKey,
        Service::QueryValue, Service::SetValue,
    ];
    pub fn code(self) -> u16 {
        match self {
            Service::QueryToken => 1, Service::QueryObject => 2, Service::QuerySession => 3,
            Service::QueryKey => 4, Service::QueryValue => 5, Service::SetValue => 6,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Service::QueryToken => "QueryToken", Service::QueryObject => "QueryObject",
            Service::QuerySession => "QuerySession", Service::QueryKey => "QueryKey",
            Service::QueryValue => "QueryValue", Service::SetValue => "SetValue",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObjectKind {
    Token, Session, Directory, SymbolicLink, RegistryKey, RegistryValue,
}
impl ObjectKind {
    pub const ALL: [ObjectKind; 6] = [
        ObjectKind::Token, ObjectKind::Session, ObjectKind::Directory, ObjectKind::SymbolicLink,
        ObjectKind::RegistryKey, ObjectKind::RegistryValue,
    ];
    pub fn code(self) -> u16 {
        match self {
            ObjectKind::Token => 1, ObjectKind::Session => 2, ObjectKind::Directory => 3,
            ObjectKind::SymbolicLink => 4, ObjectKind::RegistryKey => 5, ObjectKind::RegistryValue => 6,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            ObjectKind::Token => "Token", ObjectKind::Session => "Session",
            ObjectKind::Directory => "Directory", ObjectKind::SymbolicLink => "SymbolicLink",
            ObjectKind::RegistryKey => "RegistryKey", ObjectKind::RegistryValue => "RegistryValue",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum InfoClass {
    TokenUser, TokenGroups, TokenPrivileges, TokenSessionId, TokenIntegrityLevel, ObjectBasic, ObjectName,
    ObjectType, SessionId, SessionNamespace, KeyBasic, KeyFull, ValuePartial, ValueFull, ValueData,
}
impl InfoClass {
    pub const ALL: [InfoClass; 15] = [
        InfoClass::TokenUser, InfoClass::TokenGroups, InfoClass::TokenPrivileges, InfoClass::TokenSessionId,
        InfoClass::TokenIntegrityLevel, InfoClass::ObjectBasic, InfoClass::ObjectName, InfoClass::ObjectType,
        InfoClass::SessionId, InfoClass::SessionNamespace, InfoClass::KeyBasic, InfoClass::KeyFull,
        InfoClass::ValuePartial, InfoClass::ValueFull, InfoClass::ValueData,
    ];
    pub fn code(self) -> u16 {
        match self {
            InfoClass::TokenUser => 101, InfoClass::TokenGroups => 102, InfoClass::TokenPrivileges => 103,
            InfoClass::TokenSessionId => 104, InfoClass::TokenIntegrityLevel => 105,
            InfoClass::ObjectBasic => 201, InfoClass::ObjectName => 202, InfoClass::ObjectType => 203,
            InfoClass::SessionId => 301, InfoClass::SessionNamespace => 302, InfoClass::KeyBasic => 401,
            InfoClass::KeyFull => 402, InfoClass::ValuePartial => 403, InfoClass::ValueFull => 404,
            InfoClass::ValueData => 405,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            InfoClass::TokenUser => "TokenUser", InfoClass::TokenGroups => "TokenGroups",
            InfoClass::TokenPrivileges => "TokenPrivileges", InfoClass::TokenSessionId => "TokenSessionId",
            InfoClass::TokenIntegrityLevel => "TokenIntegrityLevel", InfoClass::ObjectBasic => "ObjectBasic",
            InfoClass::ObjectName => "ObjectName", InfoClass::ObjectType => "ObjectType",
            InfoClass::SessionId => "SessionId", InfoClass::SessionNamespace => "SessionNamespace",
            InfoClass::KeyBasic => "KeyBasic", InfoClass::KeyFull => "KeyFull",
            InfoClass::ValuePartial => "ValuePartial", InfoClass::ValueFull => "ValueFull",
            InfoClass::ValueData => "ValueData",
        }
    }
    fn family(self) -> Option<ObjectKind> {
        match self {
            InfoClass::TokenUser
            | InfoClass::TokenGroups
            | InfoClass::TokenPrivileges
            | InfoClass::TokenSessionId
            | InfoClass::TokenIntegrityLevel => Some(ObjectKind::Token),
            InfoClass::ObjectBasic | InfoClass::ObjectName | InfoClass::ObjectType => None,
            InfoClass::SessionId | InfoClass::SessionNamespace => Some(ObjectKind::Session),
            InfoClass::KeyBasic | InfoClass::KeyFull => Some(ObjectKind::RegistryKey),
            InfoClass::ValuePartial | InfoClass::ValueFull | InfoClass::ValueData => {
                Some(ObjectKind::RegistryValue)
            }
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Triple {
    pub service: Service,
    pub object: ObjectKind,
    pub info: InfoClass,
}
impl Triple {
    pub const fn new(service: Service, object: ObjectKind, info: InfoClass) -> Self {
        Self { service, object, info }
    }
    pub fn is_coherent(self) -> bool {
        let service_ok = match self.service {
            Service::QueryToken => self.object == ObjectKind::Token,
            Service::QueryObject => true, // any named object kind
            Service::QuerySession => self.object == ObjectKind::Session,
            Service::QueryKey => self.object == ObjectKind::RegistryKey,
            Service::QueryValue | Service::SetValue => {
                self.object == ObjectKind::RegistryValue
            }
        };
        if !service_ok {
            return false;
        }
        match self.service {
            Service::QueryObject => self.info.family().is_none(),
            Service::QueryValue => matches!(self.info, InfoClass::ValuePartial | InfoClass::ValueFull),
            Service::SetValue => self.info == InfoClass::ValueData,
            _ => self.info.family() == Some(self.object),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Handler {
    TokenIdentity, TokenSession, TokenIntegrity, ObjectQuery, SessionQuery, RegistryQuery, RegistrySet,
}
impl Handler {
    pub const ALL: [Handler; 7] = [
        Handler::TokenIdentity, Handler::TokenSession, Handler::TokenIntegrity, Handler::ObjectQuery,
        Handler::SessionQuery, Handler::RegistryQuery, Handler::RegistrySet,
    ];
    pub fn code(self) -> u16 {
        match self {
            Handler::TokenIdentity => 1, Handler::TokenSession => 2, Handler::TokenIntegrity => 3,
            Handler::ObjectQuery => 4, Handler::SessionQuery => 5, Handler::RegistryQuery => 6,
            Handler::RegistrySet => 7,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Handler::TokenIdentity => "TokenIdentity", Handler::TokenSession => "TokenSession",
            Handler::TokenIntegrity => "TokenIntegrity", Handler::ObjectQuery => "ObjectQuery",
            Handler::SessionQuery => "SessionQuery", Handler::RegistryQuery => "RegistryQuery",
            Handler::RegistrySet => "RegistrySet",
        }
    }
    fn index(self) -> usize {
        (self.code() - 1) as usize
    }
    pub fn accepts(self, triple: Triple) -> bool {
        match self {
            Handler::TokenIdentity => {
                triple.service == Service::QueryToken
                    && matches!(
                        triple.info,
                        InfoClass::TokenUser
                            | InfoClass::TokenGroups
                            | InfoClass::TokenPrivileges
                    )
            }
            Handler::TokenSession => {
                triple.service == Service::QueryToken
                    && triple.info == InfoClass::TokenSessionId
            }
            Handler::TokenIntegrity => {
                triple.service == Service::QueryToken
                    && triple.info == InfoClass::TokenIntegrityLevel
            }
            Handler::ObjectQuery => triple.service == Service::QueryObject,
            Handler::SessionQuery => triple.service == Service::QuerySession,
            Handler::RegistryQuery => {
                matches!(triple.service, Service::QueryKey | Service::QueryValue)
            }
            Handler::RegistrySet => triple.service == Service::SetValue,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WakePolicy {
    OnlyOnNotImplemented, Always,
}
impl WakePolicy {
    fn code(self) -> u16 {
        match self {
            WakePolicy::OnlyOnNotImplemented => 1, WakePolicy::Always => 2,
        }
    }
    fn wakes(self, wine_status: u32) -> bool {
        match self {
            WakePolicy::OnlyOnNotImplemented => wine_status == STATUS_NOT_IMPLEMENTED,
            WakePolicy::Always => true,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub triple: Triple,
    pub handler: Handler,
    pub wake: WakePolicy,
}
impl Entry {
    pub const fn new(triple: Triple, handler: Handler, wake: WakePolicy) -> Self {
        Self { triple, handler, wake }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    pub triple: Triple,
    pub wine_status: u32,
    pub session_id: u32,
    pub principal_bound: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DenyReason {
    IncoherentTriple, SessionZero, UnboundPrincipal, NotAllowlisted,
}
impl DenyReason {
    pub fn explain(self) -> &'static str {
        match self {
            DenyReason::IncoherentTriple => "triple pairs a service with the wrong object/info family",
            DenyReason::SessionZero => "session 0 fails closed",
            DenyReason::UnboundPrincipal => "session is not bound to a principal",
            DenyReason::NotAllowlisted => "exact triple is not on the allowlist",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Route { handler: Handler },
    KeepInWine { status: u32 },
    Deny { reason: DenyReason, status: u32 },
}
impl Decision {
    pub fn routed_handler(self) -> Option<Handler> {
        match self {
            Decision::Route { handler } => Some(handler),
            _ => None,
        }
    }
    pub fn surfaced_status(self) -> Option<u32> {
        match self {
            Decision::Route { .. } => None,
            Decision::KeepInWine { status } => Some(status),
            Decision::Deny { status, .. } => Some(status),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Verdict {
    pub seq: u64,
    pub triple: Triple,
    pub decision: Decision,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Audit {
    pub total: u32,
    pub routed: u32,
    pub kept_in_wine: u32,
    pub denied_incoherent: u32,
    pub denied_session_zero: u32,
    pub denied_unbound: u32,
    pub denied_not_allowlisted: u32,
    pub routed_by_handler: [u32; 7],
    pub entries_inserted: u32,
    pub entries_revoked: u32,
    pub inserts_rejected: u32,
    pub audit_resets: u32,
}
impl Audit {
    pub fn denied_total(&self) -> u32 {
        self.denied_incoherent
            .saturating_add(self.denied_session_zero)
            .saturating_add(self.denied_unbound)
            .saturating_add(self.denied_not_allowlisted)
    }
    pub fn balances(&self) -> bool {
        self.total
            == self
                .routed
                .saturating_add(self.kept_in_wine)
                .saturating_add(self.denied_total())
            && self.routed == self.routed_by_handler.iter().fold(0u32, |a, b| a.saturating_add(*b))
    }
    pub fn routed_to(&self, handler: Handler) -> u32 {
        self.routed_by_handler[handler.index()]
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsertError {
    IncoherentTriple, HandlerMismatch, DuplicateTriple, TableFull,
}
impl InsertError {
    pub fn explain(self) -> &'static str {
        match self {
            InsertError::IncoherentTriple => "triple pairs a service with the wrong object/info family",
            InsertError::HandlerMismatch => "handler does not serve this triple's family",
            InsertError::DuplicateTriple => "exact triple is already allowlisted",
            InsertError::TableFull => "allowlist is at its entry bound",
        }
    }
}
#[derive(Debug, Clone)]
pub struct ArmRouter {
    entries: BTreeMap<Triple, Entry>,
    audit: Audit,
    next_seq: u64,
}
impl Default for ArmRouter {
    fn default() -> Self {
        Self::empty()
    }
}
impl ArmRouter {
    pub fn empty() -> Self {
        Self { entries: BTreeMap::new(), audit: Audit::default(), next_seq: 1 }
    }
    pub fn narrow_default() -> Self {
        use Handler as H;
        use InfoClass as I;
        use ObjectKind as O;
        use Service as S;
        use WakePolicy::{Always, OnlyOnNotImplemented as OnNi};
        let rows = [
            Entry::new(Triple::new(S::QueryToken, O::Token, I::TokenUser), H::TokenIdentity, OnNi),
            Entry::new(Triple::new(S::QueryToken, O::Token, I::TokenGroups), H::TokenIdentity, OnNi),
            Entry::new(Triple::new(S::QueryToken, O::Token, I::TokenPrivileges), H::TokenIdentity, OnNi),
            Entry::new(Triple::new(S::QueryToken, O::Token, I::TokenSessionId), H::TokenSession, Always),
            Entry::new(Triple::new(S::QueryToken, O::Token, I::TokenIntegrityLevel), H::TokenIntegrity, Always),
            Entry::new(Triple::new(S::QueryObject, O::Token, I::ObjectBasic), H::ObjectQuery, OnNi),
            Entry::new(Triple::new(S::QueryObject, O::Directory, I::ObjectName), H::ObjectQuery, OnNi),
            Entry::new(Triple::new(S::QueryObject, O::SymbolicLink, I::ObjectName), H::ObjectQuery, OnNi),
            Entry::new(Triple::new(S::QueryObject, O::RegistryKey, I::ObjectType), H::ObjectQuery, OnNi),
            Entry::new(Triple::new(S::QuerySession, O::Session, I::SessionId), H::SessionQuery, Always),
            Entry::new(Triple::new(S::QuerySession, O::Session, I::SessionNamespace), H::SessionQuery, Always),
            Entry::new(Triple::new(S::QueryKey, O::RegistryKey, I::KeyBasic), H::RegistryQuery, OnNi),
            Entry::new(Triple::new(S::QueryKey, O::RegistryKey, I::KeyFull), H::RegistryQuery, OnNi),
            Entry::new(Triple::new(S::QueryValue, O::RegistryValue, I::ValuePartial), H::RegistryQuery, OnNi),
            Entry::new(Triple::new(S::QueryValue, O::RegistryValue, I::ValueFull), H::RegistryQuery, OnNi),
            Entry::new(Triple::new(S::SetValue, O::RegistryValue, I::ValueData), H::RegistrySet, OnNi),
        ];
        let mut router = Self::empty();
        for row in rows {
            router.insert(row).expect("narrow_default rows are coherent and unique");
        }
        router
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn contains(&self, triple: Triple) -> bool {
        self.entries.contains_key(&triple)
    }
    pub fn entries(&self) -> impl Iterator<Item = Entry> + '_ {
        self.entries.values().copied()
    }
    pub fn audit(&self) -> Audit {
        self.audit
    }
    pub fn insert(&mut self, entry: Entry) -> Result<(), InsertError> {
        let reject = |router: &mut Self, err: InsertError| {
            router.audit.inserts_rejected = router.audit.inserts_rejected.saturating_add(1);
            Err(err)
        };
        if !entry.triple.is_coherent() {
            return reject(self, InsertError::IncoherentTriple);
        }
        if !entry.handler.accepts(entry.triple) {
            return reject(self, InsertError::HandlerMismatch);
        }
        if self.entries.contains_key(&entry.triple) {
            return reject(self, InsertError::DuplicateTriple);
        }
        if self.entries.len() >= MAX_ENTRIES {
            return reject(self, InsertError::TableFull);
        }
        self.entries.insert(entry.triple, entry);
        self.audit.entries_inserted = self.audit.entries_inserted.saturating_add(1);
        Ok(())
    }
    pub fn revoke(&mut self, triple: Triple) -> Option<Entry> {
        let removed = self.entries.remove(&triple)?;
        self.audit.entries_revoked = self.audit.entries_revoked.saturating_add(1);
        Some(removed)
    }
    pub fn reset_audit(&mut self) {
        let resets = self.audit.audit_resets.saturating_add(1);
        let inserted = self.audit.entries_inserted;
        let revoked = self.audit.entries_revoked;
        let rejected = self.audit.inserts_rejected;
        self.audit = Audit {
            audit_resets: resets,
            entries_inserted: inserted,
            entries_revoked: revoked,
            inserts_rejected: rejected,
            ..Audit::default()
        };
    }
    pub fn fingerprint(&self) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mix = |value: u16| {
            for byte in value.to_le_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        mix(self.entries.len() as u16);
        for entry in self.entries.values() {
            mix(entry.triple.service.code());
            mix(entry.triple.object.code());
            mix(entry.triple.info.code());
            mix(entry.handler.code());
            mix(entry.wake.code());
        }
        hash
    }
    pub fn route(&mut self, request: Request) -> Verdict {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        self.audit.total = self.audit.total.saturating_add(1);
        let decision = if !request.triple.is_coherent() {
            self.audit.denied_incoherent = self.audit.denied_incoherent.saturating_add(1);
            Decision::Deny {
                reason: DenyReason::IncoherentTriple,
                status: STATUS_INVALID_INFO_CLASS,
            }
        } else if request.session_id == 0 {
            self.audit.denied_session_zero = self.audit.denied_session_zero.saturating_add(1);
            Decision::Deny { reason: DenyReason::SessionZero, status: STATUS_ACCESS_DENIED }
        } else if !request.principal_bound {
            self.audit.denied_unbound = self.audit.denied_unbound.saturating_add(1);
            Decision::Deny {
                reason: DenyReason::UnboundPrincipal,
                status: STATUS_ACCESS_DENIED,
            }
        } else {
            match self.entries.get(&request.triple) {
                None => {
                    self.audit.denied_not_allowlisted =
                        self.audit.denied_not_allowlisted.saturating_add(1);
                    Decision::Deny {
                        reason: DenyReason::NotAllowlisted,
                        status: request.wine_status,
                    }
                }
                Some(entry) if entry.wake.wakes(request.wine_status) => {
                    let handler = entry.handler;
                    self.audit.routed = self.audit.routed.saturating_add(1);
                    let slot = &mut self.audit.routed_by_handler[handler.index()];
                    *slot = slot.saturating_add(1);
                    Decision::Route { handler }
                }
                Some(_) => {
                    self.audit.kept_in_wine = self.audit.kept_in_wine.saturating_add(1);
                    Decision::KeepInWine { status: request.wine_status }
                }
            }
        };
        Verdict { seq, triple: request.triple, decision }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const CYCLES: u32 = 5;
    fn req(triple: Triple, wine_status: u32) -> Request {
        Request { triple, wine_status, session_id: 1, principal_bound: true }
    }
    fn token_user() -> Triple {
        Triple::new(Service::QueryToken, ObjectKind::Token, InfoClass::TokenUser)
    }
    #[test]
    fn allowlisted_triple_routes_on_not_implemented_five_cycles() {
        let mut router = ArmRouter::narrow_default();
        for cycle in 1..=CYCLES {
            let verdict = router.route(req(token_user(), STATUS_NOT_IMPLEMENTED));
            assert_eq!(verdict.seq, u64::from(cycle));
            assert_eq!(verdict.decision, Decision::Route { handler: Handler::TokenIdentity });
            assert_eq!(verdict.decision.surfaced_status(), None);
        }
        let audit = router.audit();
        assert_eq!(audit.total, CYCLES);
        assert_eq!(audit.routed, CYCLES);
        assert_eq!(audit.routed_to(Handler::TokenIdentity), CYCLES);
        assert_eq!(audit.denied_total(), 0);
        assert!(audit.balances());
    }
    #[test]
    fn not_implemented_alone_never_routes() {
        let unlisted = [
            Triple::new(Service::QueryObject, ObjectKind::Session, InfoClass::ObjectName),
            Triple::new(Service::QueryObject, ObjectKind::Token, InfoClass::ObjectName),
            Triple::new(Service::QueryObject, ObjectKind::Directory, InfoClass::ObjectBasic),
            Triple::new(Service::QueryObject, ObjectKind::SymbolicLink, InfoClass::ObjectType),
        ];
        let mut router = ArmRouter::narrow_default();
        for _ in 0..CYCLES {
            for triple in unlisted {
                assert!(triple.is_coherent());
                assert!(!router.contains(triple));
                let verdict = router.route(req(triple, STATUS_NOT_IMPLEMENTED));
                assert_eq!(
                    verdict.decision,
                    Decision::Deny {
                        reason: DenyReason::NotAllowlisted,
                        status: STATUS_NOT_IMPLEMENTED,
                    }
                );
            }
        }
        let audit = router.audit();
        assert_eq!(audit.total, CYCLES * 4);
        assert_eq!(audit.routed, 0);
        assert_eq!(audit.denied_not_allowlisted, CYCLES * 4);
        assert!(audit.balances());
    }
    #[test]
    fn empty_router_denies_everything_by_default() {
        let mut router = ArmRouter::empty();
        assert!(router.is_empty());
        for _ in 0..CYCLES {
            for service in Service::ALL {
                for object in ObjectKind::ALL {
                    for info in InfoClass::ALL {
                        let triple = Triple::new(service, object, info);
                        let verdict = router.route(req(triple, STATUS_NOT_IMPLEMENTED));
                        assert_eq!(verdict.decision.routed_handler(), None, "{triple:?}");
                    }
                }
            }
        }
        let audit = router.audit();
        assert_eq!(audit.routed, 0);
        assert_eq!(audit.kept_in_wine, 0);
        assert_eq!(audit.total, CYCLES * 6 * 6 * 15);
        assert_eq!(audit.denied_total(), audit.total);
        assert!(audit.balances());
    }
    #[test]
    fn near_miss_in_any_field_is_denied() {
        let near_misses = [
            Triple::new(Service::QueryObject, ObjectKind::Token, InfoClass::ObjectType),
            Triple::new(Service::QueryObject, ObjectKind::Directory, InfoClass::ObjectType),
            Triple::new(Service::QueryKey, ObjectKind::RegistryKey, InfoClass::KeyBasic),
        ];
        let mut router = ArmRouter::empty();
        router
            .insert(Entry::new(token_user(), Handler::TokenIdentity, WakePolicy::OnlyOnNotImplemented))
            .unwrap();
        router
            .insert(Entry::new(
                Triple::new(Service::QueryObject, ObjectKind::Directory, InfoClass::ObjectName),
                Handler::ObjectQuery,
                WakePolicy::OnlyOnNotImplemented,
            ))
            .unwrap();
        for _ in 0..CYCLES {
            assert_eq!(
                router.route(req(token_user(), STATUS_NOT_IMPLEMENTED)).decision.routed_handler(),
                Some(Handler::TokenIdentity)
            );
            for triple in near_misses {
                let verdict = router.route(req(triple, STATUS_NOT_IMPLEMENTED));
                assert_eq!(
                    verdict.decision,
                    Decision::Deny {
                        reason: DenyReason::NotAllowlisted,
                        status: STATUS_NOT_IMPLEMENTED,
                    },
                    "{triple:?}"
                );
            }
        }
        let audit = router.audit();
        assert_eq!(audit.routed, CYCLES);
        assert_eq!(audit.denied_not_allowlisted, CYCLES * 3);
        assert!(audit.balances());
    }
    #[test]
    fn wine_answer_passes_through_for_on_ni_entries() {
        let mut router = ArmRouter::narrow_default();
        for _ in 0..CYCLES {
            for status in [STATUS_SUCCESS, STATUS_ACCESS_DENIED, STATUS_NOT_SUPPORTED] {
                let verdict = router.route(req(token_user(), status));
                assert_eq!(verdict.decision, Decision::KeepInWine { status });
            }
        }
        let audit = router.audit();
        assert_eq!(audit.kept_in_wine, CYCLES * 3);
        assert_eq!(audit.routed, 0);
        assert!(audit.balances());
    }
    #[test]
    fn always_entries_route_regardless_of_wine_status() {
        let session_triple =
            Triple::new(Service::QueryToken, ObjectKind::Token, InfoClass::TokenSessionId);
        let integrity_triple =
            Triple::new(Service::QueryToken, ObjectKind::Token, InfoClass::TokenIntegrityLevel);
        let mut router = ArmRouter::narrow_default();
        for _ in 0..CYCLES {
            for status in [STATUS_SUCCESS, STATUS_NOT_IMPLEMENTED, STATUS_NOT_SUPPORTED] {
                assert_eq!(
                    router.route(req(session_triple, status)).decision,
                    Decision::Route { handler: Handler::TokenSession }
                );
                assert_eq!(
                    router.route(req(integrity_triple, status)).decision,
                    Decision::Route { handler: Handler::TokenIntegrity }
                );
            }
        }
        let audit = router.audit();
        assert_eq!(audit.routed_to(Handler::TokenSession), CYCLES * 3);
        assert_eq!(audit.routed_to(Handler::TokenIntegrity), CYCLES * 3);
        assert_eq!(audit.kept_in_wine, 0);
        assert!(audit.balances());
    }
    #[test]
    fn session_zero_and_unbound_fail_closed_even_when_listed() {
        let mut router = ArmRouter::narrow_default();
        for _ in 0..CYCLES {
            let mut zero = req(token_user(), STATUS_NOT_IMPLEMENTED);
            zero.session_id = 0;
            assert_eq!(
                router.route(zero).decision,
                Decision::Deny { reason: DenyReason::SessionZero, status: STATUS_ACCESS_DENIED }
            );
            let mut unbound = req(token_user(), STATUS_NOT_IMPLEMENTED);
            unbound.principal_bound = false;
            unbound.session_id = 42;
            assert_eq!(
                router.route(unbound).decision,
                Decision::Deny {
                    reason: DenyReason::UnboundPrincipal,
                    status: STATUS_ACCESS_DENIED,
                }
            );
            let mut both = req(token_user(), STATUS_NOT_IMPLEMENTED);
            both.session_id = 0;
            both.principal_bound = false;
            assert_eq!(
                router.route(both).decision,
                Decision::Deny { reason: DenyReason::SessionZero, status: STATUS_ACCESS_DENIED }
            );
        }
        let audit = router.audit();
        assert_eq!(audit.routed, 0);
        assert_eq!(audit.denied_session_zero, CYCLES * 2);
        assert_eq!(audit.denied_unbound, CYCLES);
        assert!(audit.balances());
    }
    #[test]
    fn incoherent_triples_neither_register_nor_route() {
        let incoherent = [
            Triple::new(Service::QueryToken, ObjectKind::RegistryKey, InfoClass::TokenUser),
            Triple::new(Service::QueryToken, ObjectKind::Token, InfoClass::KeyBasic),
            Triple::new(Service::QueryObject, ObjectKind::Token, InfoClass::TokenUser),
            Triple::new(Service::SetValue, ObjectKind::RegistryValue, InfoClass::ValuePartial),
            Triple::new(Service::QuerySession, ObjectKind::Token, InfoClass::SessionId),
        ];
        let mut router = ArmRouter::narrow_default();
        for _ in 0..CYCLES {
            for triple in incoherent {
                assert!(!triple.is_coherent(), "{triple:?}");
                assert_eq!(
                    router.route(req(triple, STATUS_NOT_IMPLEMENTED)).decision,
                    Decision::Deny {
                        reason: DenyReason::IncoherentTriple,
                        status: STATUS_INVALID_INFO_CLASS,
                    }
                );
                assert_eq!(
                    router.insert(Entry::new(triple, Handler::ObjectQuery, WakePolicy::Always)),
                    Err(InsertError::IncoherentTriple)
                );
            }
        }
        let audit = router.audit();
        assert_eq!(audit.denied_incoherent, CYCLES * 5);
        assert_eq!(audit.inserts_rejected, CYCLES * 5);
        assert_eq!(router.len(), 16);
        assert!(audit.balances());
    }
    #[test]
    fn insert_rejects_duplicates_and_handler_mismatch() {
        let mut router = ArmRouter::empty();
        let entry =
            Entry::new(token_user(), Handler::TokenIdentity, WakePolicy::OnlyOnNotImplemented);
        router.insert(entry).unwrap();
        for _ in 0..CYCLES {
            assert_eq!(router.insert(entry), Err(InsertError::DuplicateTriple));
            assert_eq!(
                router.insert(Entry::new(token_user(), Handler::TokenIdentity, WakePolicy::Always)),
                Err(InsertError::DuplicateTriple)
            );
            assert_eq!(
                router.insert(Entry::new(
                    Triple::new(Service::SetValue, ObjectKind::RegistryValue, InfoClass::ValueData),
                    Handler::TokenIdentity,
                    WakePolicy::Always,
                )),
                Err(InsertError::HandlerMismatch)
            );
        }
        assert_eq!(router.len(), 1);
        assert_eq!(router.audit().entries_inserted, 1);
        assert_eq!(router.audit().inserts_rejected, CYCLES * 3);
        assert_eq!(
            router.route(req(token_user(), STATUS_SUCCESS)).decision,
            Decision::KeepInWine { status: STATUS_SUCCESS }
        );
    }
    #[test]
    fn revoke_stops_routing_and_reinsert_restores_it() {
        let mut router = ArmRouter::narrow_default();
        let before = router.fingerprint();
        for _ in 0..CYCLES {
            assert_eq!(
                router.route(req(token_user(), STATUS_NOT_IMPLEMENTED)).decision.routed_handler(),
                Some(Handler::TokenIdentity)
            );
            let removed = router.revoke(token_user()).expect("listed");
            assert_eq!(removed.handler, Handler::TokenIdentity);
            assert_ne!(router.fingerprint(), before);
            assert_eq!(
                router.route(req(token_user(), STATUS_NOT_IMPLEMENTED)).decision,
                Decision::Deny {
                    reason: DenyReason::NotAllowlisted,
                    status: STATUS_NOT_IMPLEMENTED,
                }
            );
            assert_eq!(router.revoke(token_user()), None);
            router.insert(removed).unwrap();
            assert_eq!(router.fingerprint(), before);
        }
        let audit = router.audit();
        assert_eq!(audit.routed, CYCLES);
        assert_eq!(audit.denied_not_allowlisted, CYCLES);
        assert_eq!(audit.entries_revoked, CYCLES);
        assert_eq!(audit.entries_inserted, 16 + CYCLES);
        assert!(audit.balances());
    }
    #[test]
    fn narrow_default_table_is_exactly_the_reviewed_set() {
        let router = ArmRouter::narrow_default();
        assert_eq!(router.len(), 16);
        let mut census = [0u32; 7];
        for entry in router.entries() {
            assert!(entry.triple.is_coherent());
            assert!(entry.handler.accepts(entry.triple));
            census[entry.handler.index()] += 1;
        }
        assert_eq!(census[Handler::TokenIdentity.index()], 3);
        assert_eq!(census[Handler::TokenSession.index()], 1);
        assert_eq!(census[Handler::TokenIntegrity.index()], 1);
        assert_eq!(census[Handler::ObjectQuery.index()], 4);
        assert_eq!(census[Handler::SessionQuery.index()], 2);
        assert_eq!(census[Handler::RegistryQuery.index()], 4);
        assert_eq!(census[Handler::RegistrySet.index()], 1);
        let triples: Vec<Triple> = router.entries().map(|e| e.triple).collect();
        assert!(triples.windows(2).all(|w| w[0] < w[1]));
        let mut reversed = ArmRouter::empty();
        for entry in router.entries().collect::<Vec<_>>().into_iter().rev() {
            reversed.insert(entry).unwrap();
        }
        assert_eq!(reversed.fingerprint(), router.fingerprint());
    }
    #[test]
    fn mixed_traffic_audit_balances_over_five_cycles() {
        let mut router = ArmRouter::narrow_default();
        let listed = token_user();
        let unlisted =
            Triple::new(Service::QueryObject, ObjectKind::Session, InfoClass::ObjectBasic);
        for cycle in 0..CYCLES {
            router.route(req(listed, STATUS_NOT_IMPLEMENTED));
            router.route(req(
                Triple::new(Service::QuerySession, ObjectKind::Session, InfoClass::SessionNamespace),
                STATUS_SUCCESS,
            ));
            router.route(req(listed, STATUS_SUCCESS));
            router.route(req(unlisted, STATUS_NOT_IMPLEMENTED));
            let mut zero = req(listed, STATUS_NOT_IMPLEMENTED);
            zero.session_id = 0;
            router.route(zero);
            let audit = router.audit();
            let n = cycle + 1;
            assert_eq!(audit.total, 5 * n);
            assert_eq!(audit.routed, 2 * n);
            assert_eq!(audit.kept_in_wine, n);
            assert_eq!(audit.denied_not_allowlisted, n);
            assert_eq!(audit.denied_session_zero, n);
            assert!(audit.balances());
        }
    }
    #[test]
    fn reset_audit_clears_requests_but_keeps_table_and_history() {
        let mut router = ArmRouter::narrow_default();
        let fingerprint = router.fingerprint();
        for _ in 0..CYCLES {
            router.route(req(token_user(), STATUS_NOT_IMPLEMENTED));
            router.route(req(token_user(), STATUS_SUCCESS));
        }
        router.reset_audit();
        let audit = router.audit();
        assert_eq!(audit.total, 0);
        assert_eq!(audit.routed, 0);
        assert_eq!(audit.audit_resets, 1);
        assert_eq!(audit.entries_inserted, 16);
        assert_eq!(router.len(), 16);
        assert_eq!(router.fingerprint(), fingerprint);
        let verdict = router.route(req(token_user(), STATUS_NOT_IMPLEMENTED));
        assert_eq!(verdict.seq, u64::from(CYCLES * 2 + 1));
        assert_eq!(router.audit().routed, 1);
        assert!(router.audit().balances());
    }
    #[test]
    fn counters_saturate_instead_of_wrapping() {
        let mut router = ArmRouter::narrow_default();
        router.audit.total = u32::MAX;
        router.audit.routed = u32::MAX;
        router.audit.routed_by_handler[Handler::TokenIdentity.index()] = u32::MAX;
        for _ in 0..CYCLES {
            let verdict = router.route(req(token_user(), STATUS_NOT_IMPLEMENTED));
            assert_eq!(verdict.decision.routed_handler(), Some(Handler::TokenIdentity));
        }
        let audit = router.audit();
        assert_eq!(audit.total, u32::MAX);
        assert_eq!(audit.routed, u32::MAX);
        assert_eq!(audit.routed_to(Handler::TokenIdentity), u32::MAX);
    }
    #[test]
    fn codes_and_names_are_unique_and_stable() {
        for _ in 0..CYCLES {
            let mut service_codes: Vec<u16> = Service::ALL.iter().map(|s| s.code()).collect();
            service_codes.sort_unstable();
            service_codes.dedup();
            assert_eq!(service_codes.len(), Service::ALL.len());
            let mut info_codes: Vec<u16> = InfoClass::ALL.iter().map(|i| i.code()).collect();
            info_codes.sort_unstable();
            info_codes.dedup();
            assert_eq!(info_codes.len(), InfoClass::ALL.len());
            for handler in Handler::ALL {
                assert!(!handler.name().is_empty());
                assert_eq!(Handler::ALL[handler.index()], handler);
            }
            for reason in [
                DenyReason::IncoherentTriple,
                DenyReason::SessionZero,
                DenyReason::UnboundPrincipal,
                DenyReason::NotAllowlisted,
            ] {
                assert!(!reason.explain().is_empty());
            }
        }
    }
}
