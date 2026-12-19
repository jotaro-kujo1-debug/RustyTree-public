//! SAM/LSA identity model: machine SID, per-logon SIDs, credential
//! vault *descriptors*. Original, std-only, self-contained.
//!
//! Plain-data model of the identity shapes a SAM account database and
//! an LSA policy expose. It does not read a hive, talk to LSASS,
//! authenticate anyone, or decide access; callers feed it names, RIDs,
//! and caller-supplied ticks, and it checks internal consistency.
//!
//! No secrets, by construction: no password, hash, key, token, or
//! credential-blob field exists anywhere in this file. A password
//! change is a timestamp only ([`SamDatabase::mark_password_changed`]
//! takes no password); a vault entry carries the blob *length* and
//! metadata, never the blob. Real secrets belong in a real vault.
//!
//! Policy, stated plainly (not claimed NT law): machine/domain SID
//! components must be non-zero (a zeroed component is a placeholder
//! and fails closed); RIDs and logon LUIDs are never reused, so a
//! stale SID never comes to name a different principal or session;
//! interactive logons reject session 0 (services may use it); length
//! caps are model bounds against corrupt input. [`IdentityStore`]
//! ties it together: logons only for existing enabled accounts via a
//! registered auth package, vault entries only for existing owners,
//! logoff purges exactly that logon's session credentials, and an
//! account with live logons or vault entries cannot be deleted.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
pub const MAX_SUBAUTHORITIES: usize = 15;
pub const MAX_AUTHORITY: u64 = (1 << 48) - 1;
pub const RID_ADMINISTRATOR: u32 = 500;
pub const RID_GUEST: u32 = 501;
pub const FIRST_ACCOUNT_RID: u32 = 1000;
pub const MAX_RID: u32 = 0x7fff_ffff;
pub const MAX_ACCOUNT_NAME: usize = 20;
pub const MAX_VAULT_TARGET: usize = 128;
pub const MAX_VAULT_COMMENT: usize = 256;
pub const MAX_BLOB_LEN: usize = 2560;
pub const FIRST_LOGON_LUID: u64 = 1000;
pub type Result<T> = std::result::Result<T, IdentityError>;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdentityError {
    BadSid(String), BadMachineSid, BadRid(u32), BadAccountName(String), DuplicateName(String), NoSuchAccount, ProtectedAccount, RidRetired(u32),
    DuplicateRid(u32), AccountDisabled, AccountLocked, BadLogon(String), NoSuchLogon(u64), BadTransition, SessionZero, BadPolicy(String),
    DuplicateAuthPackage(String), UnknownAuthPackage(String), BadVault(String), BlobTooLarge(usize), TickRegression, InUse(String),
}
impl fmt::Display for IdentityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use IdentityError::*;
        match self {
            BadSid(s) => write!(f, "bad SID: {s}"), BadMachineSid => write!(f, "not a machine/domain SID (S-1-5-21-a-b-c)"),
            BadRid(r) => write!(f, "bad RID: {r}"), BadAccountName(n) => write!(f, "bad account name: {n:?}"),
            DuplicateName(n) => write!(f, "duplicate account name: {n:?}"), NoSuchAccount => write!(f, "no such account"),
            ProtectedAccount => write!(f, "protected built-in account"), RidRetired(r) => write!(f, "RID {r} is retired and never reused"),
            DuplicateRid(r) => write!(f, "RID {r} already in use"), AccountDisabled => write!(f, "account is disabled"),
            AccountLocked => write!(f, "account is locked out"), BadLogon(m) => write!(f, "bad logon: {m}"),
            NoSuchLogon(l) => write!(f, "no such logon LUID: {l}"), BadTransition => write!(f, "invalid logon state transition"),
            SessionZero => write!(f, "interactive logon in session 0"), BadPolicy(m) => write!(f, "bad LSA policy: {m}"),
            DuplicateAuthPackage(n) => write!(f, "duplicate auth package: {n:?}"),
            UnknownAuthPackage(n) => write!(f, "unknown auth package: {n:?}"), BadVault(m) => write!(f, "bad vault descriptor: {m}"),
            BlobTooLarge(n) => write!(f, "credential blob too large: {n} bytes"), TickRegression => write!(f, "tick moved backwards"),
            InUse(m) => write!(f, "still in use: {m}"),
        }
    }
}
impl std::error::Error for IdentityError {}
// ------------------------------------------------------------------ SID
/// Security identifier: revision, 48-bit authority, subauthorities,
/// rendered `S-<rev>-<authority>-<sub>-...`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sid { pub revision: u8, pub authority: u64, pub subauthorities: Vec<u32> }
impl Sid {
    pub fn new(revision: u8, authority: u64, subauthorities: Vec<u32>) -> Result<Self> {
        let sid = Self { revision, authority, subauthorities };
        if sid.revision != 1 || sid.authority > MAX_AUTHORITY
            || sid.subauthorities.is_empty() || sid.subauthorities.len() > MAX_SUBAUTHORITIES {
            return Err(IdentityError::BadSid(sid.to_string()));
        }
        Ok(sid)
    }
    pub fn nt(subauthorities: Vec<u32>) -> Result<Self> { Self::new(1, 5, subauthorities) }
    /// Logon SID `S-1-5-5-<luid high>-<luid low>`: one per logon
    /// session, never per account (same user twice = two logon SIDs).
    pub fn logon(luid: u64) -> Self {
        Self { revision: 1, authority: 5, subauthorities: vec![5, (luid >> 32) as u32, luid as u32] }
    }
    pub fn logon_luid(&self) -> Option<u64> {
        match (self.authority, self.subauthorities.as_slice()) {
            (5, [5, hi, lo]) => Some(((*hi as u64) << 32) | (*lo as u64)), _ => None,
        }
    }
    /// Parse `S-1-5-21-...`: plain decimal only; signs, hex, empty
    /// fields, and leading zeros rejected (one SID, one spelling).
    pub fn parse(text: &str) -> Result<Self> {
        let bad = || IdentityError::BadSid(text.to_string());
        let mut parts = text.split('-');
        if parts.next() != Some("S") { return Err(bad()); }
        let fields: Vec<&str> = parts.collect();
        if fields.len() < 3 { return Err(bad()); }
        let num = |s: &str| -> Result<u64> {
            if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit())
                || (s.len() > 1 && s.starts_with('0')) { return Err(bad()); }
            s.parse::<u64>().map_err(|_| bad())
        };
        let revision = u8::try_from(num(fields[0])?).map_err(|_| bad())?;
        let authority = num(fields[1])?;
        let mut subs = Vec::new();
        for f in &fields[2..] { subs.push(u32::try_from(num(f)?).map_err(|_| bad())?); }
        Self::new(revision, authority, subs).map_err(|_| bad())
    }
    /// Binary form: revision, count, 48-bit authority big-endian,
    /// then each subauthority little-endian.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![self.revision, self.subauthorities.len() as u8];
        for shift in (0..48).step_by(8).rev() { out.push((self.authority >> shift) as u8); }
        for sub in &self.subauthorities { out.extend_from_slice(&sub.to_le_bytes()); }
        out
    }
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let bad = || IdentityError::BadSid(format!("{} binary bytes", bytes.len()));
        if bytes.len() < 8 { return Err(bad()); }
        let count = bytes[1] as usize;
        if count == 0 || count > MAX_SUBAUTHORITIES || bytes.len() != 8 + 4 * count {
            return Err(bad());
        }
        let mut authority: u64 = 0;
        for b in &bytes[2..8] { authority = (authority << 8) | (*b as u64); }
        let mut subs = Vec::with_capacity(count);
        for i in 0..count {
            let at = 8 + 4 * i;
            subs.push(u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]));
        }
        Self::new(bytes[0], authority, subs).map_err(|_| bad())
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WellKnown {
    Everyone, Local, Anonymous, AuthenticatedUsers, LocalSystem, LocalService,
    NetworkService, BuiltinAdministrators, BuiltinUsers, BuiltinGuests, Logon, IntegrityLabel, Domain, DomainAccount, Other,
}
pub fn classify(sid: &Sid) -> WellKnown {
    use WellKnown::*;
    match (sid.authority, sid.subauthorities.as_slice()) {
        (1, [0]) => Everyone, (2, [0]) => Local, (5, [7]) => Anonymous, (5, [11]) => AuthenticatedUsers, (5, [18]) => LocalSystem,
        (5, [19]) => LocalService, (5, [20]) => NetworkService, (5, [32, 544]) => BuiltinAdministrators, (5, [32, 545]) => BuiltinUsers,
        (5, [32, 546]) => BuiltinGuests, (5, [5, _, _]) => Logon, (16, [_]) => IntegrityLabel, (5, [21, _, _, _]) => Domain,
        (5, [21, _, _, _, _]) => DomainAccount, _ => Other,
    }
}
// ------------------------------------------------------------ machine SID
/// Machine (or domain) SID `S-1-5-21-a-b-c`, components non-zero.
/// Account SIDs are this plus one RID subauthority.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MachineSid(Sid);
impl MachineSid {
    pub fn from_components(a: u32, b: u32, c: u32) -> Result<Self> {
        if a == 0 || b == 0 || c == 0 { return Err(IdentityError::BadMachineSid); }
        Ok(Self(Sid::nt(vec![21, a, b, c])?))
    }
    pub fn from_sid(sid: Sid) -> Result<Self> {
        match (sid.authority, sid.subauthorities.as_slice()) {
            (5, [21, a, b, c]) if *a != 0 && *b != 0 && *c != 0 => Ok(Self(sid)), _ => Err(IdentityError::BadMachineSid),
        }
    }
    pub fn parse(text: &str) -> Result<Self> { Self::from_sid(Sid::parse(text)?) }
    pub fn sid(&self) -> &Sid { &self.0 }
    pub fn components(&self) -> [u32; 3] {
        let s = &self.0.subauthorities; [s[1], s[2], s[3]]
    }
    pub fn account_sid(&self, rid: u32) -> Result<Sid> {
        if rid == 0 || rid > MAX_RID { return Err(IdentityError::BadRid(rid)); }
        let mut subs = self.0.subauthorities.clone();
        subs.push(rid);
        Sid::nt(subs)
    }
    /// The RID if `sid` is an account SID under this machine/domain.
    pub fn rid_of(&self, sid: &Sid) -> Option<u32> {
        let mine = &self.0.subauthorities;
        (sid.authority == 5 && sid.subauthorities.len() == mine.len() + 1
            && sid.subauthorities[..mine.len()] == mine[..])
            .then(|| sid.subauthorities[mine.len()])
    }
    pub fn owns(&self, sid: &Sid) -> bool { self.rid_of(sid).is_some() }
}
impl fmt::Display for MachineSid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{}", self.0) }
}
impl fmt::Debug for MachineSid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{self}") }
}
// ------------------------------------------------------------------- SAM
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AccountKind { User, Group, Computer, Alias }
/// Account state flags. No password/hash material: only whether a
/// password exists and (on the account) when it last changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AccountFlags {
    pub disabled: bool, pub locked_out: bool, pub password_never_expires: bool, pub must_change_password: bool, pub smartcard_required: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SamAccount {
    pub rid: u32, pub name: String, pub kind: AccountKind, pub flags: AccountFlags, pub created_tick: u64,
    pub password_last_set_tick: Option<u64>, // timestamp only, never a secret
}
impl SamAccount {
    pub fn sid(&self, machine: &MachineSid) -> Sid {
        machine.account_sid(self.rid).expect("stored RID was validated")
    }
    pub fn can_logon(&self) -> Result<()> {
        if self.flags.disabled { return Err(IdentityError::AccountDisabled); }
        if self.flags.locked_out { return Err(IdentityError::AccountLocked); }
        Ok(())
    }
}
/// SAM account-name rules (model version): 1..=20 chars, none of the
/// separator/illegal set, no leading/trailing space or trailing dot,
/// not a reserved device name.
pub fn validate_account_name(name: &str) -> Result<()> {
    let bad = || IdentityError::BadAccountName(name.to_string());
    let chars: Vec<char> = name.chars().collect();
    if chars.is_empty() || chars.len() > MAX_ACCOUNT_NAME { return Err(bad()); }
    if name.starts_with(' ') || name.ends_with(' ') || name.ends_with('.') { return Err(bad()); }
    const ILLEGAL: &str = "\\/[]:;|=,+*?<>@\"";
    if chars.iter().any(|c| c.is_control() || ILLEGAL.contains(*c)) { return Err(bad()); }
    let upper = name.to_uppercase();
    let base = upper.split('.').next().unwrap_or("");
    let reserved = matches!(base, "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$")
        || (base.len() == 4 && (base.starts_with("COM") || base.starts_with("LPT"))
            && base[3..].chars().all(|c| ('1'..='9').contains(&c)));
    if reserved || name == "." || name == ".." { return Err(bad()); }
    Ok(())
}
fn name_key(name: &str) -> String { name.to_uppercase() }
/// The SAM account database for one machine SID.
#[derive(Clone, Debug)]
pub struct SamDatabase {
    machine: MachineSid, accounts: BTreeMap<u32, SamAccount>, retired_rids: BTreeSet<u32>, next_rid: u32,
}
impl SamDatabase {
    pub fn new(machine: MachineSid) -> Self {
        Self { machine, accounts: BTreeMap::new(), retired_rids: BTreeSet::new(), next_rid: FIRST_ACCOUNT_RID }
    }
    /// Fresh database plus built-ins: Administrator (500, enabled),
    /// Guest (501, disabled as shipped).
    pub fn with_builtins(machine: MachineSid, tick: u64) -> Self {
        let mut db = Self::new(machine);
        db.insert_with_rid(RID_ADMINISTRATOR, "Administrator", AccountKind::User, tick)
            .expect("builtin RID free in a fresh database");
        db.insert_with_rid(RID_GUEST, "Guest", AccountKind::User, tick)
            .expect("builtin RID free in a fresh database");
        db.accounts.get_mut(&RID_GUEST).expect("just inserted").flags.disabled = true;
        db
    }
    pub fn machine(&self) -> &MachineSid { &self.machine }
    pub fn len(&self) -> usize { self.accounts.len() }
    pub fn is_empty(&self) -> bool { self.accounts.is_empty() }
    pub fn next_rid(&self) -> u32 { self.next_rid }
    pub fn is_retired(&self, rid: u32) -> bool { self.retired_rids.contains(&rid) }
    pub fn by_rid(&self, rid: u32) -> Option<&SamAccount> { self.accounts.get(&rid) }
    pub fn by_name(&self, name: &str) -> Option<&SamAccount> {
        let key = name_key(name);
        self.accounts.values().find(|a| name_key(&a.name) == key)
    }
    pub fn by_sid(&self, sid: &Sid) -> Option<&SamAccount> {
        self.machine.rid_of(sid).and_then(|rid| self.by_rid(rid))
    }
    pub fn accounts(&self) -> Vec<&SamAccount> { self.accounts.values().collect() }
    fn check_name_free(&self, name: &str, except_rid: Option<u32>) -> Result<()> {
        let key = name_key(name);
        if self.accounts.values().any(|a| Some(a.rid) != except_rid && name_key(&a.name) == key) {
            return Err(IdentityError::DuplicateName(name.to_string()));
        }
        Ok(())
    }
    fn fresh_account(rid: u32, name: &str, kind: AccountKind, tick: u64) -> SamAccount {
        SamAccount { rid, name: name.to_string(), kind, flags: AccountFlags::default(), created_tick: tick, password_last_set_tick: None }
    }
    /// Create an account, allocating the next never-used RID.
    pub fn create(&mut self, name: &str, kind: AccountKind, tick: u64) -> Result<u32> {
        validate_account_name(name)?;
        self.check_name_free(name, None)?;
        let mut rid = self.next_rid;
        while self.accounts.contains_key(&rid) || self.retired_rids.contains(&rid) {
            rid = rid.checked_add(1).ok_or(IdentityError::BadRid(rid))?;
        }
        if rid > MAX_RID { return Err(IdentityError::BadRid(rid)); }
        self.next_rid = rid + 1;
        self.accounts.insert(rid, Self::fresh_account(rid, name, kind, tick));
        Ok(rid)
    }
    /// Import an account at a specific RID (built-ins, migration).
    /// Retired RIDs stay retired even for import.
    pub fn insert_with_rid(&mut self, rid: u32, name: &str, kind: AccountKind, tick: u64) -> Result<()> {
        if rid == 0 || rid > MAX_RID { return Err(IdentityError::BadRid(rid)); }
        validate_account_name(name)?;
        self.check_name_free(name, None)?;
        if self.retired_rids.contains(&rid) { return Err(IdentityError::RidRetired(rid)); }
        if self.accounts.contains_key(&rid) { return Err(IdentityError::DuplicateRid(rid)); }
        if rid >= self.next_rid { self.next_rid = rid.saturating_add(1); }
        self.accounts.insert(rid, Self::fresh_account(rid, name, kind, tick));
        Ok(())
    }
    /// Rename keeps the RID, so the account SID does not change.
    pub fn rename(&mut self, rid: u32, new_name: &str) -> Result<()> {
        validate_account_name(new_name)?;
        if !self.accounts.contains_key(&rid) { return Err(IdentityError::NoSuchAccount); }
        self.check_name_free(new_name, Some(rid))?;
        self.accounts.get_mut(&rid).expect("checked above").name = new_name.to_string();
        Ok(())
    }
    pub fn set_disabled(&mut self, rid: u32, disabled: bool) -> Result<()> {
        if rid == RID_ADMINISTRATOR && disabled { return Err(IdentityError::ProtectedAccount); }
        self.accounts.get_mut(&rid).ok_or(IdentityError::NoSuchAccount)?.flags.disabled = disabled;
        Ok(())
    }
    pub fn set_locked_out(&mut self, rid: u32, locked: bool) -> Result<()> {
        self.accounts.get_mut(&rid).ok_or(IdentityError::NoSuchAccount)?.flags.locked_out = locked;
        Ok(())
    }
    /// Record a password was set at `tick`. Takes no password: the
    /// model stores the timestamp and must-change flag only.
    pub fn mark_password_changed(&mut self, rid: u32, tick: u64, must_change: bool) -> Result<()> {
        let acct = self.accounts.get_mut(&rid).ok_or(IdentityError::NoSuchAccount)?;
        if tick < acct.created_tick
            || acct.password_last_set_tick.map_or(false, |prev| tick < prev) {
            return Err(IdentityError::TickRegression);
        }
        acct.password_last_set_tick = Some(tick);
        acct.flags.must_change_password = must_change;
        Ok(())
    }
    /// Delete an account, retiring its RID forever. The built-in
    /// Administrator cannot be deleted.
    pub fn delete(&mut self, rid: u32) -> Result<SamAccount> {
        if rid == RID_ADMINISTRATOR { return Err(IdentityError::ProtectedAccount); }
        let acct = self.accounts.remove(&rid).ok_or(IdentityError::NoSuchAccount)?;
        self.retired_rids.insert(rid);
        Ok(acct)
    }
}
// ----------------------------------------------------------------- logon
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogonType { Interactive, Network, Batch, Service, RemoteInteractive, CachedInteractive }
impl LogonType {
    pub fn needs_user_session(&self) -> bool {
        matches!(self, Self::Interactive | Self::RemoteInteractive | Self::CachedInteractive)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogonState { Active, Locked, Disconnected, Terminated }
/// One logon session. Identity is (account SID, logon SID): the
/// account says who, the per-logon SID says which logon of theirs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogonSession {
    pub luid: u64, pub account_sid: Sid, pub logon_type: LogonType, pub session_id: u32, pub auth_package: String, pub state: LogonState,
    pub started_tick: u64, pub last_transition_tick: u64,
}
impl LogonSession {
    pub fn logon_sid(&self) -> Sid { Sid::logon(self.luid) }
    pub fn is_live(&self) -> bool { self.state != LogonState::Terminated }
}
fn validate_auth_package_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 64
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return Err(IdentityError::BadLogon(format!("auth package name {name:?}")));
    }
    Ok(())
}
/// All logon sessions, live and terminated. Terminated ones are kept
/// so their LUIDs (and logon SIDs) stay retired, never recycled.
#[derive(Clone, Debug, Default)]
pub struct LogonRegistry { sessions: BTreeMap<u64, LogonSession>, next_luid: u64 }
impl LogonRegistry {
    pub fn new() -> Self { Self { sessions: BTreeMap::new(), next_luid: FIRST_LOGON_LUID } }
    pub fn get(&self, luid: u64) -> Option<&LogonSession> { self.sessions.get(&luid) }
    pub fn by_logon_sid(&self, sid: &Sid) -> Option<&LogonSession> {
        sid.logon_luid().and_then(|luid| self.sessions.get(&luid))
    }
    pub fn live_for_account(&self, account_sid: &Sid) -> Vec<&LogonSession> {
        self.sessions.values().filter(|s| s.is_live() && &s.account_sid == account_sid).collect()
    }
    pub fn live_count(&self) -> usize { self.sessions.values().filter(|s| s.is_live()).count() }
    /// Start a logon: account SID must be a machine/domain account
    /// SID, or LocalSystem for a service logon. Returns the LUID.
    pub fn logon(&mut self, account_sid: Sid, logon_type: LogonType, session_id: u32, auth_package: &str, tick: u64) -> Result<u64> {
        validate_auth_package_name(auth_package)?;
        let shape_ok = classify(&account_sid) == WellKnown::DomainAccount
            || (classify(&account_sid) == WellKnown::LocalSystem && logon_type == LogonType::Service);
        if !shape_ok {
            return Err(IdentityError::BadLogon(format!("account SID {account_sid}")));
        }
        if logon_type.needs_user_session() && session_id == 0 {
            return Err(IdentityError::SessionZero);
        }
        let luid = self.next_luid;
        self.next_luid = luid.checked_add(1)
            .ok_or_else(|| IdentityError::BadLogon("LUID exhausted".into()))?;
        self.sessions.insert(luid, LogonSession {
            luid, account_sid, logon_type, session_id, auth_package: auth_package.to_string(), state: LogonState::Active,
            started_tick: tick, last_transition_tick: tick,
        });
        Ok(luid)
    }
    fn transition(&mut self, luid: u64, tick: u64, from: &[LogonState], to: LogonState) -> Result<()> {
        let s = self.sessions.get_mut(&luid).ok_or(IdentityError::NoSuchLogon(luid))?;
        if tick < s.last_transition_tick { return Err(IdentityError::TickRegression); }
        if !from.contains(&s.state) { return Err(IdentityError::BadTransition); }
        s.state = to;
        s.last_transition_tick = tick;
        Ok(())
    }
    pub fn lock(&mut self, luid: u64, tick: u64) -> Result<()> {
        self.transition(luid, tick, &[LogonState::Active], LogonState::Locked)
    }
    pub fn unlock(&mut self, luid: u64, tick: u64) -> Result<()> {
        self.transition(luid, tick, &[LogonState::Locked], LogonState::Active)
    }
    pub fn disconnect(&mut self, luid: u64, tick: u64) -> Result<()> {
        self.transition(luid, tick, &[LogonState::Active, LogonState::Locked], LogonState::Disconnected)
    }
    /// Reconnect, possibly into a new session id. LUID/logon SID stay.
    pub fn reconnect(&mut self, luid: u64, session_id: u32, tick: u64) -> Result<()> {
        let needs = self.get(luid).ok_or(IdentityError::NoSuchLogon(luid))?
            .logon_type.needs_user_session();
        if needs && session_id == 0 { return Err(IdentityError::SessionZero); }
        self.transition(luid, tick, &[LogonState::Disconnected], LogonState::Active)?;
        self.sessions.get_mut(&luid).expect("transition succeeded").session_id = session_id;
        Ok(())
    }
    pub fn terminate(&mut self, luid: u64, tick: u64) -> Result<()> {
        self.transition(luid, tick, &[LogonState::Active, LogonState::Locked, LogonState::Disconnected], LogonState::Terminated)
    }
}
// -------------------------------------------------------------- LSA policy
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Membership { Standalone, DomainJoined }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthPackageKind { Negotiate, Kerberos, Ntlm, Custom }
/// Auth package descriptor: name/kind/version only, no keys/secrets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthPackageDescriptor {
    pub name: String, pub kind: AuthPackageKind, pub version: u32,
}
/// LSA policy identity: which machine this is, standalone or in a
/// primary domain, and which auth packages exist.
#[derive(Clone, Debug)]
pub struct LsaPolicy {
    machine_sid: MachineSid, machine_name: String, membership: Membership, primary_domain_sid: Option<MachineSid>, dns_domain: Option<String>,
    auth_packages: Vec<AuthPackageDescriptor>,
}
fn validate_machine_name(name: &str) -> Result<()> {
    let bad = || IdentityError::BadPolicy(format!("machine name {name:?}"));
    if name.is_empty() || name.len() > 15 || name.starts_with('-') || name.ends_with('-')
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        || name.bytes().all(|b| b.is_ascii_digit()) { return Err(bad()); }
    Ok(())
}
fn validate_dns_domain(domain: &str) -> Result<()> {
    let bad = || IdentityError::BadPolicy(format!("DNS domain {domain:?}"));
    if domain.is_empty() || domain.len() > 253
        || domain.starts_with('.') || domain.ends_with('.') { return Err(bad()); }
    for label in domain.split('.') {
        if label.is_empty() || label.len() > 63 || label.starts_with('-')
            || label.ends_with('-')
            || !label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err(bad());
        }
    }
    Ok(())
}
impl LsaPolicy {
    pub fn new(machine_sid: MachineSid, machine_name: &str, membership: Membership,
               primary_domain_sid: Option<MachineSid>, dns_domain: Option<&str>) -> Result<Self> {
        validate_machine_name(machine_name)?;
        if let Some(d) = dns_domain { validate_dns_domain(d)?; }
        match (membership, &primary_domain_sid) {
            (Membership::Standalone, Some(p)) if *p != machine_sid => return Err(
                IdentityError::BadPolicy("standalone with a foreign primary domain".into())), (Membership::DomainJoined, None) => return Err(
                IdentityError::BadPolicy("domain-joined without a primary domain".into())),
            (Membership::DomainJoined, Some(p)) if *p == machine_sid => return Err(
                IdentityError::BadPolicy("primary domain SID equals machine SID".into())), _ => {}
        }
        Ok(Self { machine_sid, machine_name: machine_name.to_string(), membership,
                  primary_domain_sid, dns_domain: dns_domain.map(str::to_string), auth_packages: Vec::new() })
    }
    pub fn machine_sid(&self) -> &MachineSid { &self.machine_sid }
    pub fn machine_name(&self) -> &str { &self.machine_name }
    pub fn membership(&self) -> Membership { self.membership }
    pub fn primary_domain_sid(&self) -> Option<&MachineSid> { self.primary_domain_sid.as_ref() }
    pub fn dns_domain(&self) -> Option<&str> { self.dns_domain.as_deref() }
    pub fn auth_packages(&self) -> &[AuthPackageDescriptor] { &self.auth_packages }
    pub fn register_auth_package(&mut self, pkg: AuthPackageDescriptor) -> Result<()> {
        validate_auth_package_name(&pkg.name)
            .map_err(|_| IdentityError::BadPolicy(format!("auth package {:?}", pkg.name)))?;
        if self.auth_packages.iter().any(|p| p.name.eq_ignore_ascii_case(&pkg.name)) {
            return Err(IdentityError::DuplicateAuthPackage(pkg.name));
        }
        self.auth_packages.push(pkg);
        Ok(())
    }
    pub fn auth_package(&self, name: &str) -> Option<&AuthPackageDescriptor> {
        self.auth_packages.iter().find(|p| p.name.eq_ignore_ascii_case(name))
    }
}
// ------------------------------------------------------ credential vault
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CredentialKind { Generic, DomainPassword, DomainCertificate, VisiblePassword }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Persistence {
    Session,      // one logon session only; purged at logoff
    LocalMachine, // this user on this machine
    Enterprise,   // roams with the user
}
/// Credential vault *descriptor*: owner, target, persistence, blob
/// length. The blob itself is never accepted, stored, or rendered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultDescriptor {
    pub owner_sid: Sid, pub target: String, pub kind: CredentialKind, pub persistence: Persistence,
    pub session_luid: Option<u64>, // set exactly when Session
    pub blob_len: usize,           // length of blob held elsewhere
    pub comment: String, pub created_tick: u64, pub modified_tick: u64, pub generation: u64,           // bumped on every replacement
}
impl VaultDescriptor {
    #[allow(clippy::too_many_arguments)]
    pub fn new(owner_sid: Sid, target: &str, kind: CredentialKind, persistence: Persistence,
               session_luid: Option<u64>, blob_len: usize, comment: &str, tick: u64) -> Result<Self> {
        let desc = Self { owner_sid, target: target.to_string(), kind, persistence, session_luid, blob_len, comment: comment.to_string(),
                          created_tick: tick, modified_tick: tick, generation: 1 };
        desc.validate()?;
        Ok(desc)
    }
    pub fn validate(&self) -> Result<()> {
        let bad = |m: &str| IdentityError::BadVault(m.to_string());
        if classify(&self.owner_sid) != WellKnown::DomainAccount {
            return Err(bad("owner is not a machine/domain account SID"));
        }
        if self.target.is_empty() || self.target.chars().count() > MAX_VAULT_TARGET
            || self.target.chars().any(char::is_control)
            || self.target.trim() != self.target { return Err(bad("target name")); }
        if self.comment.chars().count() > MAX_VAULT_COMMENT
            || self.comment.chars().any(char::is_control) { return Err(bad("comment")); }
        if self.blob_len > MAX_BLOB_LEN { return Err(IdentityError::BlobTooLarge(self.blob_len)); }
        match (self.persistence, self.session_luid) {
            (Persistence::Session, Some(0)) | (Persistence::Session, None) =>
                return Err(bad("session persistence needs a non-zero logon LUID")), (Persistence::Session, Some(_)) | (_, None) => {}
            (_, Some(_)) => return Err(bad("non-session persistence with a logon LUID")),
        }
        if self.modified_tick < self.created_tick || self.generation == 0 {
            return Err(bad("ticks/generation"));
        }
        Ok(())
    }
    /// Metadata-only summary; holds no secret, so renders none.
    pub fn summary(&self) -> String {
        format!("owner={} target={:?} kind={:?} persistence={:?} blob_len={} generation={}",
                self.owner_sid, self.target, self.kind, self.persistence, self.blob_len, self.generation)
    }
    fn key(&self) -> (Sid, String, CredentialKind) {
        (self.owner_sid.clone(), self.target.to_uppercase(), self.kind)
    }
}
/// Descriptor store keyed by (owner, target, kind); targets compare
/// case-insensitively, owners never see each other's entries.
#[derive(Clone, Debug, Default)]
pub struct Vault { entries: BTreeMap<(Sid, String, CredentialKind), VaultDescriptor> }
impl Vault {
    pub fn new() -> Self { Self::default() }
    pub fn len(&self) -> usize { self.entries.len() }
    pub fn is_empty(&self) -> bool { self.entries.is_empty() }
    /// Insert/replace. Replacement keeps creation tick, bumps the
    /// generation, and returns it.
    pub fn put(&mut self, mut desc: VaultDescriptor) -> Result<u64> {
        desc.validate()?;
        if let Some(old) = self.entries.get(&desc.key()) {
            if desc.modified_tick < old.modified_tick { return Err(IdentityError::TickRegression); }
            desc.created_tick = old.created_tick;
            desc.generation = old.generation + 1;
        }
        let generation = desc.generation;
        self.entries.insert(desc.key(), desc);
        Ok(generation)
    }
    pub fn get(&self, owner: &Sid, target: &str, kind: CredentialKind) -> Option<&VaultDescriptor> {
        self.entries.get(&(owner.clone(), target.to_uppercase(), kind))
    }
    pub fn remove(&mut self, owner: &Sid, target: &str, kind: CredentialKind) -> Option<VaultDescriptor> {
        self.entries.remove(&(owner.clone(), target.to_uppercase(), kind))
    }
    pub fn list_for_owner(&self, owner: &Sid) -> Vec<&VaultDescriptor> {
        self.entries.values().filter(|d| &d.owner_sid == owner).collect()
    }
    /// Drop this logon's session-persistence entries; local and
    /// enterprise entries survive logoff. Returns how many went.
    pub fn purge_session(&mut self, luid: u64) -> usize {
        let before = self.entries.len();
        self.entries.retain(|_, d| !(d.persistence == Persistence::Session
                                       && d.session_luid == Some(luid)));
        before - self.entries.len()
    }
}
// --------------------------------------------------------- aggregate store
/// SAM + LSA policy + logons + vault, checked against each other.
#[derive(Clone, Debug)]
pub struct IdentityStore {
    pub policy: LsaPolicy, pub sam: SamDatabase, pub logons: LogonRegistry, pub vault: Vault,
}
impl IdentityStore {
    pub fn new(policy: LsaPolicy, tick: u64) -> Self {
        let sam = SamDatabase::with_builtins(policy.machine_sid().clone(), tick);
        Self { policy, sam, logons: LogonRegistry::new(), vault: Vault::new() }
    }
    /// Log an existing enabled account on via a registered package.
    pub fn logon(&mut self, account_name: &str, logon_type: LogonType, session_id: u32, auth_package: &str, tick: u64) -> Result<u64> {
        let acct = self.sam.by_name(account_name).ok_or(IdentityError::NoSuchAccount)?;
        acct.can_logon()?;
        if acct.kind != AccountKind::User && acct.kind != AccountKind::Computer {
            return Err(IdentityError::BadLogon(format!("{account_name:?} is not a logon account")));
        }
        if self.policy.auth_package(auth_package).is_none() {
            return Err(IdentityError::UnknownAuthPackage(auth_package.to_string()));
        }
        let sid = acct.sid(self.sam.machine());
        self.logons.logon(sid, logon_type, session_id, auth_package, tick)
    }
    /// Terminate the logon and purge its session credentials. If
    /// termination fails, nothing is purged. Returns purge count.
    pub fn logoff(&mut self, luid: u64, tick: u64) -> Result<usize> {
        self.logons.terminate(luid, tick)?;
        Ok(self.vault.purge_session(luid))
    }
    /// Store a descriptor for an account that actually exists; a
    /// session descriptor needs its matching live logon.
    pub fn put_credential(&mut self, desc: VaultDescriptor) -> Result<u64> {
        if self.sam.by_sid(&desc.owner_sid).is_none() { return Err(IdentityError::NoSuchAccount); }
        if let Some(luid) = desc.session_luid {
            match self.logons.get(luid) {
                Some(s) if s.is_live() && s.account_sid == desc.owner_sid => {}
                _ => return Err(IdentityError::BadVault( "session credential without a matching live logon".into())),
            }
        }
        self.vault.put(desc)
    }
    /// Delete an account only when nothing live depends on it.
    pub fn delete_account(&mut self, rid: u32) -> Result<SamAccount> {
        let acct = self.sam.by_rid(rid).ok_or(IdentityError::NoSuchAccount)?;
        let sid = acct.sid(self.sam.machine());
        if !self.logons.live_for_account(&sid).is_empty() {
            return Err(IdentityError::InUse(format!("live logons for {}", acct.name)));
        }
        if !self.vault.list_for_owner(&sid).is_empty() {
            return Err(IdentityError::InUse(format!("vault entries for {}", acct.name)));
        }
        self.sam.delete(rid)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn machine(c: u32) -> MachineSid { MachineSid::from_components(100 + c, 200 + c, 300 + c).unwrap() }
    fn store(c: u32) -> IdentityStore {
        let mut p = LsaPolicy::new(machine(c), "RUSTYTREE-PC", Membership::Standalone, None, None).unwrap();
        p.register_auth_package(AuthPackageDescriptor {
            name: "Negotiate".into(), kind: AuthPackageKind::Negotiate, version: 1 }).unwrap();
        let mut s = IdentityStore::new(p, 10);
        s.sam.create("alice", AccountKind::User, 11).unwrap();
        s
    }
    fn alice_sid(s: &IdentityStore) -> Sid { s.sam.by_name("alice").unwrap().sid(s.sam.machine()) }
    fn desc(owner: Sid, target: &str, p: Persistence, luid: Option<u64>, tick: u64) -> VaultDescriptor {
        VaultDescriptor::new(owner, target, CredentialKind::Generic, p, luid, 32, "", tick).unwrap()
    }
    #[test] fn sid_parse_format_binary_roundtrip() { for c in 0..5u32 {
        let sid = machine(c).account_sid(1000 + c).unwrap();
        assert_eq!(sid.to_string(), format!("S-1-5-21-{}-{}-{}-{}", 100 + c, 200 + c, 300 + c, 1000 + c));
        assert_eq!(Sid::parse(&sid.to_string()).unwrap(), sid);
        assert_eq!(Sid::from_bytes(&sid.to_bytes()).unwrap(), sid);
        assert_eq!(sid.to_bytes().len(), 8 + 4 * 5);
        for junk in ["S-1-5-", "s-1-5-18", "S-01-5-18", "S-1-5-0x12", "S-1-5-18-", "S-2-5-18", ""] {
            assert!(Sid::parse(junk).is_err(), "{junk:?}");
        }
        let mut bytes = sid.to_bytes(); bytes.pop();
        assert!(Sid::from_bytes(&bytes).is_err());
        bytes = sid.to_bytes(); bytes[1] = 16;
        assert!(Sid::from_bytes(&bytes).is_err());
    } }
    #[test] fn machine_sid_shape_and_ownership() { for c in 0..5u32 {
        let m = machine(c);
        assert_eq!(m.components(), [100 + c, 200 + c, 300 + c]);
        assert_eq!(MachineSid::parse(&m.to_string()).unwrap(), m);
        let acct = m.account_sid(500).unwrap();
        assert_eq!(m.rid_of(&acct), Some(500)); assert!(m.owns(&acct));
        assert_eq!(machine(c + 50).rid_of(&acct), None);
        assert_eq!(m.rid_of(m.sid()), None);
        for bad in ["S-1-5-21-0-2-3", "S-1-5-21-1-2", "S-1-5-32-544", "S-1-5-18"] {
            assert!(MachineSid::parse(bad).is_err(), "{bad}");
        }
        assert!(m.account_sid(0).is_err()); assert!(m.account_sid(MAX_RID + 1).is_err());
    } }
    #[test] fn well_known_classification() { for c in 0..5u32 {
        let cases = [("S-1-1-0", WellKnown::Everyone), ("S-1-2-0", WellKnown::Local),
            ("S-1-5-7", WellKnown::Anonymous), ("S-1-5-11", WellKnown::AuthenticatedUsers),
            ("S-1-5-18", WellKnown::LocalSystem), ("S-1-5-19", WellKnown::LocalService),
            ("S-1-5-20", WellKnown::NetworkService), ("S-1-5-32-544", WellKnown::BuiltinAdministrators),
            ("S-1-5-32-545", WellKnown::BuiltinUsers), ("S-1-16-8192", WellKnown::IntegrityLabel)];
        for (text, want) in cases { assert_eq!(classify(&Sid::parse(text).unwrap()), want, "{text}"); }
        assert_eq!(classify(machine(c).sid()), WellKnown::Domain);
        assert_eq!(classify(&machine(c).account_sid(1000).unwrap()), WellKnown::DomainAccount);
        assert_eq!(classify(&Sid::logon(1000 + c as u64)), WellKnown::Logon);
    } }
    #[test] fn sam_create_rename_duplicate_names() { for c in 0..5u32 {
        let mut db = SamDatabase::with_builtins(machine(c), 10);
        assert_eq!(db.len(), 2);
        assert!(db.by_name("administrator").is_some());
        assert!(db.by_name("GUEST").unwrap().flags.disabled);
        let rid = db.create(&format!("user{c}"), AccountKind::User, 11).unwrap();
        assert_eq!(rid, FIRST_ACCOUNT_RID);
        assert_eq!(db.create("other", AccountKind::Group, 11).unwrap(), FIRST_ACCOUNT_RID + 1);
        assert!(matches!(db.create(&format!("USER{c}"), AccountKind::User, 11), Err(IdentityError::DuplicateName(_))));
        let sid_before = db.by_rid(rid).unwrap().sid(db.machine());
        db.rename(rid, "renamed").unwrap();
        assert_eq!(db.by_name("RENAMED").unwrap().sid(db.machine()), sid_before);
        assert!(db.rename(rid, "Guest").is_err());
        assert_eq!(db.by_sid(&sid_before).unwrap().rid, rid);
        assert!(db.by_sid(&machine(c + 9).account_sid(rid).unwrap()).is_none());
    } }
    #[test] fn sam_delete_retires_rid_and_protects_admin() { for c in 0..5u32 {
        let mut db = SamDatabase::with_builtins(machine(c), 10);
        assert!(matches!(db.delete(RID_ADMINISTRATOR), Err(IdentityError::ProtectedAccount)));
        assert!(matches!(db.set_disabled(RID_ADMINISTRATOR, true), Err(IdentityError::ProtectedAccount)));
        let rid = db.create("temp", AccountKind::User, 11).unwrap();
        db.delete(rid).unwrap();
        assert!(db.is_retired(rid)); assert!(db.by_rid(rid).is_none());
        assert!(matches!(db.insert_with_rid(rid, "temp2", AccountKind::User, 12), Err(IdentityError::RidRetired(_))));
        assert_eq!(db.create("temp", AccountKind::User, 12).unwrap(), rid + 1); // name reusable, RID not
        assert!(matches!(db.delete(9999), Err(IdentityError::NoSuchAccount)));
        db.mark_password_changed(FIRST_ACCOUNT_RID + 1, 20, true).unwrap();
        let a = db.by_rid(FIRST_ACCOUNT_RID + 1).unwrap();
        assert_eq!(a.password_last_set_tick, Some(20)); assert!(a.flags.must_change_password);
        assert!(matches!(db.mark_password_changed(FIRST_ACCOUNT_RID + 1, 19, false), Err(IdentityError::TickRegression)));
    } }
    #[test] fn account_name_rules() { for _c in 0..5u32 {
        for ok in ["alice", "a.b-c_d", "PC01$", "x"] { assert!(validate_account_name(ok).is_ok(), "{ok}"); }
        for bad in ["", "a/b", "a\\b", "a:b", "a@b", " lead", "trail ", "dot.", "CON", "com1.txt", "abcdefghijklmnopqrstu", ".", "..", "a\tb"] {
            assert!(validate_account_name(bad).is_err(), "{bad:?}");
        }
    } }
    #[test] fn per_logon_sid_unique_and_never_reused() { for c in 0..5u32 {
        let mut s = store(c);
        let l1 = s.logon("alice", LogonType::Interactive, 1, "Negotiate", 20).unwrap();
        let l2 = s.logon("alice", LogonType::RemoteInteractive, 2, "negotiate", 21).unwrap();
        assert_ne!(l1, l2);
        let (s1, s2) = (Sid::logon(l1), Sid::logon(l2));
        assert_ne!(s1, s2); assert_eq!(s1.logon_luid(), Some(l1));
        assert_eq!(s.logons.by_logon_sid(&s1).unwrap().account_sid, alice_sid(&s));
        assert_eq!(s.logons.live_for_account(&alice_sid(&s)).len(), 2);
        s.logoff(l1, 22).unwrap();
        let l3 = s.logon("alice", LogonType::Interactive, 1, "Negotiate", 23).unwrap();
        assert!(l3 > l2, "terminated LUID must not be recycled");
        assert_eq!(s.logons.get(l1).unwrap().state, LogonState::Terminated);
        assert!(matches!(s.logoff(l1, 24), Err(IdentityError::BadTransition)));
    } }
    #[test] fn logon_state_machine_and_session_zero() { for c in 0..5u32 {
        let mut s = store(c);
        assert!(matches!(s.logon("alice", LogonType::Interactive, 0, "Negotiate", 20), Err(IdentityError::SessionZero)));
        let svc = s.logons.logon(Sid::parse("S-1-5-18").unwrap(), LogonType::Service, 0, "Negotiate", 20).unwrap();
        assert_eq!(s.logons.get(svc).unwrap().session_id, 0);
        let l = s.logon("alice", LogonType::Interactive, 1, "Negotiate", 20).unwrap();
        assert!(s.logons.unlock(l, 21).is_err());
        s.logons.lock(l, 21).unwrap(); s.logons.disconnect(l, 22).unwrap();
        assert!(matches!(s.logons.reconnect(l, 0, 23), Err(IdentityError::SessionZero)));
        s.logons.reconnect(l, 3, 23).unwrap();
        assert_eq!(s.logons.get(l).unwrap().session_id, 3);
        assert_eq!(s.logons.get(l).unwrap().logon_sid(), Sid::logon(l));
        assert!(matches!(s.logons.lock(l, 22), Err(IdentityError::TickRegression)));
        assert!(matches!(s.logons.lock(424242, 24), Err(IdentityError::NoSuchLogon(_))));
    } }
    #[test] fn lsa_policy_membership_and_packages() { for c in 0..5u32 {
        assert!(LsaPolicy::new(machine(c), "PC-1", Membership::DomainJoined, None, None).is_err());
        assert!(LsaPolicy::new(machine(c), "PC-1", Membership::DomainJoined, Some(machine(c)), None).is_err());
        assert!(LsaPolicy::new(machine(c), "PC-1", Membership::Standalone, Some(machine(c + 7)), None).is_err());
        let mut p = LsaPolicy::new(machine(c), "PC-1", Membership::DomainJoined, Some(machine(c + 7)), Some("corp.example")).unwrap();
        assert_eq!(p.primary_domain_sid(), Some(&machine(c + 7)));
        assert_eq!(p.dns_domain(), Some("corp.example"));
        for bad in ["", "-PC", "PC-", "12345", "THIS-NAME-IS-TOO-LONG", "PC_1"] {
            assert!(LsaPolicy::new(machine(c), bad, Membership::Standalone, None, None).is_err(), "{bad}");
        }
        assert!(LsaPolicy::new(machine(c), "PC-1", Membership::Standalone, None, Some("-bad..domain")).is_err());
        let pkg = |n: &str| AuthPackageDescriptor { name: n.into(), kind: AuthPackageKind::Kerberos, version: 1 };
        p.register_auth_package(pkg("Kerberos")).unwrap();
        assert!(matches!(p.register_auth_package(pkg("KERBEROS")), Err(IdentityError::DuplicateAuthPackage(_))));
        assert!(p.auth_package("kerberos").is_some()); assert!(p.auth_package("NTLM").is_none());
    } }
    #[test] fn vault_descriptor_holds_no_secret() { for c in 0..5u32 {
        let owner = machine(c).account_sid(1000).unwrap();
        let d = desc(owner.clone(), "fileserver", Persistence::LocalMachine, None, 10);
        assert_eq!(d.blob_len, 32);
        assert!(d.summary().contains("blob_len=32") && d.summary().contains("fileserver"));
        assert!(matches!(VaultDescriptor::new(owner.clone(), "t", CredentialKind::Generic,
            Persistence::LocalMachine, None, MAX_BLOB_LEN + 1, "", 10), Err(IdentityError::BlobTooLarge(_))));
        assert!(VaultDescriptor::new(owner.clone(), "t", CredentialKind::Generic, Persistence::Session, None, 1, "", 10).is_err());
        assert!(VaultDescriptor::new(owner.clone(), "t", CredentialKind::Generic, Persistence::Session, Some(0), 1, "", 10).is_err());
        assert!(VaultDescriptor::new(owner.clone(), "t", CredentialKind::Generic, Persistence::Enterprise, Some(1000), 1, "", 10).is_err());
        assert!(VaultDescriptor::new(Sid::parse("S-1-5-18").unwrap(), "t",
            CredentialKind::Generic, Persistence::LocalMachine, None, 1, "", 10).is_err());
        for bad in ["", " lead", "trail ", "a\tb"] {
            assert!(VaultDescriptor::new(owner.clone(), bad, CredentialKind::Generic,
                Persistence::LocalMachine, None, 1, "", 10).is_err(), "{bad:?}");
        }
    } }
    #[test] fn vault_upsert_owner_isolation_and_purge() { for c in 0..5u32 {
        let (a, b) = (machine(c).account_sid(1000).unwrap(), machine(c).account_sid(1001).unwrap());
        let mut v = Vault::new();
        assert_eq!(v.put(desc(a.clone(), "Share", Persistence::LocalMachine, None, 10)).unwrap(), 1);
        assert_eq!(v.put(desc(a.clone(), "SHARE", Persistence::LocalMachine, None, 12)).unwrap(), 2);
        let got = v.get(&a, "share", CredentialKind::Generic).unwrap();
        assert_eq!((got.created_tick, got.modified_tick, got.generation), (10, 12, 2));
        v.put(desc(b.clone(), "Share", Persistence::LocalMachine, None, 10)).unwrap();
        v.put(VaultDescriptor::new(a.clone(), "Share", CredentialKind::DomainPassword,
            Persistence::LocalMachine, None, 8, "", 10).unwrap()).unwrap();
        assert_eq!(v.list_for_owner(&a).len(), 2); assert_eq!(v.list_for_owner(&b).len(), 1);
        v.put(desc(a.clone(), "temp", Persistence::Session, Some(1000), 10)).unwrap();
        v.put(desc(a.clone(), "roam", Persistence::Enterprise, None, 10)).unwrap();
        assert_eq!(v.purge_session(1000), 1);
        assert!(v.get(&a, "temp", CredentialKind::Generic).is_none());
        assert!(v.get(&a, "roam", CredentialKind::Generic).is_some());
        assert!(v.remove(&b, "share", CredentialKind::Generic).is_some());
        assert_eq!(v.list_for_owner(&b).len(), 0);
    } }
    #[test] fn store_end_to_end_logoff_purges_only_that_logon() { for c in 0..5u32 {
        let mut s = store(c);
        let owner = alice_sid(&s);
        let l1 = s.logon("alice", LogonType::Interactive, 1, "Negotiate", 20).unwrap();
        let l2 = s.logon("alice", LogonType::Interactive, 2, "Negotiate", 21).unwrap();
        s.put_credential(desc(owner.clone(), "s1", Persistence::Session, Some(l1), 22)).unwrap();
        s.put_credential(desc(owner.clone(), "s2", Persistence::Session, Some(l2), 22)).unwrap();
        s.put_credential(desc(owner.clone(), "keep", Persistence::LocalMachine, None, 22)).unwrap();
        assert_eq!(s.logoff(l1, 23).unwrap(), 1);
        assert!(s.vault.get(&owner, "s1", CredentialKind::Generic).is_none());
        assert!(s.vault.get(&owner, "s2", CredentialKind::Generic).is_some());
        assert!(s.vault.get(&owner, "keep", CredentialKind::Generic).is_some());
        let rid = s.sam.by_name("alice").unwrap().rid;
        assert!(matches!(s.delete_account(rid), Err(IdentityError::InUse(_)))); // l2 live
        s.logoff(l2, 24).unwrap();
        assert!(matches!(s.delete_account(rid), Err(IdentityError::InUse(_)))); // vault remains
        s.vault.remove(&owner, "s2", CredentialKind::Generic);
        s.vault.remove(&owner, "keep", CredentialKind::Generic);
        s.delete_account(rid).unwrap();
        assert!(s.sam.by_name("alice").is_none()); assert!(s.sam.is_retired(rid));
    } }
    #[test] fn store_rejects_bad_logons_and_owners() { for c in 0..5u32 {
        let mut s = store(c);
        assert!(matches!(s.logon("nobody", LogonType::Interactive, 1, "Negotiate", 20), Err(IdentityError::NoSuchAccount)));
        assert!(matches!(s.logon("alice", LogonType::Interactive, 1, "Kerberos", 20), Err(IdentityError::UnknownAuthPackage(_))));
        assert!(matches!(s.logon("Guest", LogonType::Interactive, 1, "Negotiate", 20), Err(IdentityError::AccountDisabled)));
        let rid = s.sam.by_name("alice").unwrap().rid;
        s.sam.set_locked_out(rid, true).unwrap();
        assert!(matches!(s.logon("alice", LogonType::Interactive, 1, "Negotiate", 20), Err(IdentityError::AccountLocked)));
        s.sam.set_locked_out(rid, false).unwrap();
        let foreign = machine(c + 9).account_sid(rid).unwrap();
        assert!(matches!(s.put_credential(desc(foreign, "x", Persistence::LocalMachine, None, 20)), Err(IdentityError::NoSuchAccount)));
        let owner = alice_sid(&s);
        assert!(s.put_credential(desc(owner, "x", Persistence::Session, Some(9999), 20)).is_err());
        s.sam.create("crew", AccountKind::Group, 20).unwrap();
        assert!(s.logon("crew", LogonType::Interactive, 1, "Negotiate", 21).is_err());
    } }
}
