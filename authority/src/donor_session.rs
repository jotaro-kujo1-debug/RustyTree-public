//! Session namespace manager: dynamic session ids, a private
//! `BaseNamedObjects` directory per session, and fail-closed session 0.
//!
//! Original, std-only, self-contained namespace model; not a byte-compatible
//! NT object manager and owner of no kernel objects -- entries are records
//! (name, kind, identity) a caller maps onto real objects.
//!
//! * Ids are allocated dynamically and monotonically from a configured
//!   non-zero base, never reused for the manager's lifetime (no ABA on stale
//!   handles); exhaustion is an error, never a wrap to 0.
//! * Each session has its own `BaseNamedObjects`; the same leaf name in two
//!   sessions is two objects, with no shared fallback directory.
//! * Session 0 is fail-closed: a fresh manager has none, and every route to
//!   it (bare `0`, `Global\...`, `\BaseNamedObjects\...`,
//!   `\Sessions\0\...`) is denied with [`Error::SessionZeroDenied`], never
//!   redirected. It exists only via explicit creation, cannot be closed or
//!   destroyed ordinarily, and non-system sessions reach it via `Global\`
//!   only if created with `allow_global`.
//! * Explicit paths into another session are denied unless caller is
//!   session 0. Leaf names are ASCII case-insensitive (first spelling kept);
//!   non-ASCII compares exactly. Limits/invalid input are honest errors:
//!   nothing is evicted or fabricated to make room.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// A session identifier. `0` is the system session and is never allocated
/// dynamically.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct SessionId(pub u32);

impl SessionId {
    pub const ZERO: Self = Self(0);
    pub const fn is_zero(self) -> bool { self.0 == 0 }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{}", self.0) }
}

/// Kind tag for a named-object record. The manager stores the tag and
/// enforces kind agreement on typed open; it does not interpret it further.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum ObjectKind {
    Event,
    Mutex,
    Semaphore,
    Section,
    Timer,
    Directory,
    Port,
    Job,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SessionState {
    Active,
    /// No new objects or opens; existing records remain listable until
    /// the session is destroyed once its reference count reaches zero.
    Closing,
}

/// Manager limits. All limits are hard: hitting one is an error, never an
/// eviction of someone else's session or object.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Config {
    pub max_sessions: usize,
    pub max_objects_per_session: usize,
    pub max_name_len: usize,
    /// First dynamically allocated id. Must be non-zero: 0 is reserved.
    pub first_session_id: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self { max_sessions: 1024, max_objects_per_session: 4096,
               max_name_len: 255, first_session_id: 1 }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Error {
    InvalidConfig(&'static str),
    /// A route to session 0 was taken but session 0 does not exist, or the
    /// caller is not permitted to reach it. Never redirected elsewhere.
    SessionZeroDenied,
    SessionAlreadyExists(SessionId),
    SessionNotFound(SessionId),
    /// The id existed and was destroyed; it will never be reused.
    SessionDestroyed(SessionId),
    SessionClosing(SessionId),
    /// Session 0 cannot be closed/destroyed via the ordinary lifecycle.
    SessionProtected(SessionId),
    SessionLimitReached,
    ObjectLimitReached(SessionId),
    SessionIdExhausted,
    ObjectIdExhausted,
    AlreadyExists { session: SessionId, name: String },
    ObjectNotFound { session: SessionId, name: String },
    KindMismatch { expected: ObjectKind, actual: ObjectKind },
    InvalidName(String),
    InvalidPath(String),
    CrossSessionDenied { caller: SessionId, target: SessionId },
    /// `Global\` used by a session not created with `allow_global`.
    GlobalNotAllowed(SessionId),
    StaleHandle,
    RefCountNotZero { session: SessionId, refs: u32 },
    RefCountUnderflow(SessionId),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(m) => write!(f, "invalid config: {m}"),
            Self::SessionZeroDenied => write!(f, "session 0 denied (fail-closed)"),
            Self::SessionAlreadyExists(id) => write!(f, "session {id} already exists"),
            Self::SessionNotFound(id) => write!(f, "session {id} not found"),
            Self::SessionDestroyed(id) => write!(f, "session {id} destroyed"),
            Self::SessionClosing(id) => write!(f, "session {id} is closing"),
            Self::SessionProtected(id) => write!(f, "session {id} is protected"),
            Self::SessionLimitReached => write!(f, "session limit reached"),
            Self::ObjectLimitReached(id) => write!(f, "object limit reached in session {id}"),
            Self::SessionIdExhausted => write!(f, "session id space exhausted"),
            Self::ObjectIdExhausted => write!(f, "object id space exhausted"),
            Self::AlreadyExists { session, name } =>
                write!(f, "{name:?} already exists in session {session}"),
            Self::ObjectNotFound { session, name } =>
                write!(f, "{name:?} not found in session {session}"),
            Self::KindMismatch { expected, actual } =>
                write!(f, "kind mismatch: expected {expected:?}, actual {actual:?}"),
            Self::InvalidName(n) => write!(f, "invalid object name {n:?}"),
            Self::InvalidPath(p) => write!(f, "invalid namespace path {p:?}"),
            Self::CrossSessionDenied { caller, target } =>
                write!(f, "session {caller} may not access session {target}"),
            Self::GlobalNotAllowed(id) => write!(f, "session {id} may not use Global\\"),
            Self::StaleHandle => write!(f, "stale object handle"),
            Self::RefCountNotZero { session, refs } =>
                write!(f, "session {session} still has {refs} reference(s)"),
            Self::RefCountUnderflow(id) => write!(f, "session {id} reference underflow"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// Identity of one object record. `object_id` is unique for the lifetime
/// of the manager and never reused, so a handle taken before a
/// delete/recreate of the same name is detectably stale.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ObjectHandle {
    session: SessionId,
    key: String,
    object_id: u64,
    kind: ObjectKind,
}

impl ObjectHandle {
    pub fn session(&self) -> SessionId { self.session }
    pub fn object_id(&self) -> u64 { self.object_id }
    pub fn kind(&self) -> ObjectKind { self.kind }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ObjectInfo {
    pub session: SessionId,
    /// Display spelling as first created.
    pub name: String,
    pub kind: ObjectKind,
    pub object_id: u64,
    /// Number of successful opens (creation counts as the first).
    pub open_count: u64,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SessionInfo {
    pub id: SessionId,
    pub state: SessionState,
    pub label: String,
    pub allow_global: bool,
    pub ref_count: u32,
    pub object_count: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Stats {
    pub live_sessions: usize,
    pub destroyed_sessions: usize,
    pub total_objects: usize,
    pub sessions_created: u64,
    pub sessions_destroyed: u64,
    pub has_session0: bool,
}

/// A resolved namespace target: which session's `BaseNamedObjects`, and
/// the leaf name inside it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ResolvedPath {
    pub session: SessionId,
    pub name: String,
}

impl ResolvedPath {
    /// Canonical absolute spelling, always in `\Sessions\<id>\...` form so
    /// a session-0 target is never disguised as a plain global path.
    pub fn canonical(&self) -> String {
        format!("\\Sessions\\{}\\BaseNamedObjects\\{}", self.session, self.name)
    }
}

struct ObjectEntry {
    display_name: String,
    kind: ObjectKind,
    object_id: u64,
    open_count: u64,
}

struct Session {
    state: SessionState,
    label: String,
    allow_global: bool,
    ref_count: u32,
    /// Keyed by ASCII-lowercased leaf name.
    objects: BTreeMap<String, ObjectEntry>,
}

pub struct SessionManager {
    config: Config,
    sessions: BTreeMap<u32, Session>,
    tombstones: BTreeSet<u32>,
    /// Kept in u64 so exhaustion is detected instead of wrapping to 0.
    next_session_id: u64,
    next_object_id: u64,
    sessions_created: u64,
    sessions_destroyed: u64,
}

/// Validate a leaf object name (no separators). Rejects empty/overlong
/// names, separators, control characters, `.`/`..`, and leading/trailing
/// space or dot, which would otherwise create aliasing spellings.
pub fn validate_object_name(name: &str, max_len: usize) -> Result<()> {
    let bad = name.is_empty()
        || name.chars().count() > max_len
        || name == "."
        || name == ".."
        || name.starts_with([' ', '.'])
        || name.ends_with([' ', '.'])
        || name
            .chars()
            .any(|c| c == '\\' || c == '/' || c == '\0' || c.is_control());
    if bad {
        Err(Error::InvalidName(name.to_string()))
    } else {
        Ok(())
    }
}

fn key_of(name: &str) -> String { name.to_ascii_lowercase() }

impl SessionManager {
    /// Fresh manager with **no** session 0 (fail-closed default).
    pub fn new() -> Self {
        Self::try_with_config(Config::default()).expect("default config is valid")
    }

    pub fn try_with_config(config: Config) -> Result<Self> {
        if config.first_session_id == 0 {
            return Err(Error::InvalidConfig("first_session_id must be non-zero"));
        }
        if config.max_sessions == 0
            || config.max_objects_per_session == 0
            || config.max_name_len == 0
        {
            return Err(Error::InvalidConfig("limits must be non-zero"));
        }
        Ok(Self {
            next_session_id: u64::from(config.first_session_id),
            config,
            sessions: BTreeMap::new(),
            tombstones: BTreeSet::new(),
            next_object_id: 1,
            sessions_created: 0,
            sessions_destroyed: 0,
        })
    }

    /// Manager with session 0 created explicitly up front.
    pub fn with_session0() -> Self {
        let mut m = Self::new();
        m.create_session0().expect("fresh manager has no session 0");
        m
    }

    pub fn config(&self) -> Config { self.config }
    pub fn has_session0(&self) -> bool { self.sessions.contains_key(&0) }

    pub fn session_ids(&self) -> Vec<SessionId> {
        self.sessions.keys().map(|&id| SessionId(id)).collect()
    }

    pub fn stats(&self) -> Stats {
        Stats {
            live_sessions: self.sessions.len(),
            destroyed_sessions: self.tombstones.len(),
            total_objects: self.sessions.values().map(|s| s.objects.len()).sum(),
            sessions_created: self.sessions_created,
            sessions_destroyed: self.sessions_destroyed,
            has_session0: self.has_session0(),
        }
    }

    fn validate_label(label: &str) -> Result<()> {
        if label.chars().count() > 128 || label.chars().any(|c| c.is_control()) {
            Err(Error::InvalidName(label.to_string()))
        } else {
            Ok(())
        }
    }

    fn insert_session(&mut self, id: SessionId, label: &str, allow_global: bool) {
        self.sessions.insert(id.0, Session {
            state: SessionState::Active, label: label.to_string(),
            allow_global, ref_count: 0, objects: BTreeMap::new(),
        });
        self.sessions_created += 1;
    }

    /// Explicitly create the system session. This is the *only* way
    /// session 0 comes into existence; it is never allocated dynamically
    /// and never materialised as a fallback for a failed lookup.
    pub fn create_session0(&mut self) -> Result<SessionId> {
        if self.has_session0() {
            return Err(Error::SessionAlreadyExists(SessionId::ZERO));
        }
        if self.sessions.len() >= self.config.max_sessions {
            return Err(Error::SessionLimitReached);
        }
        self.insert_session(SessionId::ZERO, "System", true);
        Ok(SessionId::ZERO)
    }

    /// Allocate a new session with the next dynamic id. Ids increase
    /// monotonically and are never reused, even after destruction.
    pub fn create_session(&mut self, label: &str, allow_global: bool) -> Result<SessionId> {
        Self::validate_label(label)?;
        if self.sessions.len() >= self.config.max_sessions {
            return Err(Error::SessionLimitReached);
        }
        if self.next_session_id > u64::from(u32::MAX) {
            return Err(Error::SessionIdExhausted);
        }
        let id = SessionId(self.next_session_id as u32);
        debug_assert!(!id.is_zero());
        self.next_session_id += 1;
        self.insert_session(id, label, allow_global);
        Ok(id)
    }

    /// Absent session 0 is the distinct fail-closed error, not not-found.
    fn require(&self, id: SessionId) -> Result<&Session> {
        match self.sessions.get(&id.0) {
            Some(s) => Ok(s),
            None if id.is_zero() => Err(Error::SessionZeroDenied),
            None if self.tombstones.contains(&id.0) => Err(Error::SessionDestroyed(id)),
            None => Err(Error::SessionNotFound(id)),
        }
    }

    fn require_mut(&mut self, id: SessionId) -> Result<&mut Session> {
        if !self.sessions.contains_key(&id.0) {
            // Reuse the read path purely to produce the right error.
            let _ = self.require(id)?;
            unreachable!("require succeeded but session is absent");
        }
        Ok(self.sessions.get_mut(&id.0).expect("checked present"))
    }

    fn require_active(&self, id: SessionId) -> Result<&Session> {
        let s = self.require(id)?;
        if s.state == SessionState::Closing {
            Err(Error::SessionClosing(id))
        } else {
            Ok(s)
        }
    }

    pub fn session_info(&self, id: SessionId) -> Result<SessionInfo> {
        let s = self.require(id)?;
        Ok(SessionInfo { id, state: s.state, label: s.label.clone(),
            allow_global: s.allow_global, ref_count: s.ref_count,
            object_count: s.objects.len() })
    }

    /// Take a reference; destruction is refused while refs are outstanding.
    pub fn attach(&mut self, id: SessionId) -> Result<()> {
        let s = self.require_mut(id)?;
        if s.state == SessionState::Closing {
            return Err(Error::SessionClosing(id));
        }
        s.ref_count = s.ref_count.checked_add(1).ok_or(Error::SessionLimitReached)?;
        Ok(())
    }

    pub fn detach(&mut self, id: SessionId) -> Result<()> {
        let s = self.require_mut(id)?;
        s.ref_count = s
            .ref_count
            .checked_sub(1)
            .ok_or(Error::RefCountUnderflow(id))?;
        Ok(())
    }

    /// Stop new objects/opens in a session. Session 0 is protected.
    pub fn begin_close(&mut self, id: SessionId) -> Result<()> {
        if id.is_zero() {
            // Absent 0 stays fail-closed; present 0 is protected.
            self.require(id)?;
            return Err(Error::SessionProtected(id));
        }
        self.require_mut(id)?.state = SessionState::Closing;
        Ok(())
    }

    /// Destroy a session and its whole `BaseNamedObjects`. The id is
    /// tombstoned and never reused. Session 0 is protected, and a
    /// session with outstanding references cannot be destroyed.
    pub fn destroy_session(&mut self, id: SessionId) -> Result<usize> {
        if id.is_zero() {
            self.require(id)?;
            return Err(Error::SessionProtected(id));
        }
        let refs = self.require(id)?.ref_count;
        if refs != 0 {
            return Err(Error::RefCountNotZero { session: id, refs });
        }
        let removed = self.sessions.remove(&id.0).expect("checked present");
        self.tombstones.insert(id.0);
        self.sessions_destroyed += 1;
        Ok(removed.objects.len())
    }

    fn alloc_object_id(&mut self) -> Result<u64> {
        let id = self.next_object_id;
        self.next_object_id = id.checked_add(1).ok_or(Error::ObjectIdExhausted)?;
        Ok(id)
    }

    fn handle_of(session: SessionId, key: &str, e: &ObjectEntry) -> ObjectHandle {
        ObjectHandle { session, key: key.to_string(),
                       object_id: e.object_id, kind: e.kind }
    }

    fn info_of(session: SessionId, e: &ObjectEntry) -> ObjectInfo {
        ObjectInfo { session, name: e.display_name.clone(), kind: e.kind,
                     object_id: e.object_id, open_count: e.open_count }
    }

    /// Create in `session`'s own `BaseNamedObjects`; duplicate name fails.
    pub fn create_object(&mut self, session: SessionId, name: &str,
                         kind: ObjectKind) -> Result<ObjectHandle> {
        validate_object_name(name, self.config.max_name_len)?;
        self.require_active(session)?;
        let key = key_of(name);
        let s = self.require_mut(session)?;
        if s.objects.contains_key(&key) {
            return Err(Error::AlreadyExists { session, name: name.to_string() });
        }
        if s.objects.len() >= self.config.max_objects_per_session {
            return Err(Error::ObjectLimitReached(session));
        }
        let object_id = self.alloc_object_id()?;
        let entry = ObjectEntry { display_name: name.to_string(), kind,
                                  object_id, open_count: 1 };
        let handle = Self::handle_of(session, &key, &entry);
        self.require_mut(session)?.objects.insert(key, entry);
        Ok(handle)
    }

    /// Create or open existing; returns `(handle, created)`. Kind must match.
    pub fn create_or_open_object(&mut self, session: SessionId, name: &str,
                                 kind: ObjectKind) -> Result<(ObjectHandle, bool)> {
        match self.create_object(session, name, kind) {
            Ok(h) => Ok((h, true)),
            Err(Error::AlreadyExists { .. }) => {
                Ok((self.open_typed(session, name, kind)?, false))
            }
            Err(e) => Err(e),
        }
    }

    pub fn open_object(&mut self, session: SessionId, name: &str) -> Result<ObjectHandle> {
        validate_object_name(name, self.config.max_name_len)?;
        self.require_active(session)?;
        let key = key_of(name);
        let s = self.require_mut(session)?;
        let e = s.objects.get_mut(&key).ok_or_else(|| Error::ObjectNotFound {
            session, name: name.to_string() })?;
        e.open_count += 1;
        Ok(Self::handle_of(session, &key, e))
    }

    pub fn open_typed(&mut self, session: SessionId, name: &str,
                      kind: ObjectKind) -> Result<ObjectHandle> {
        let actual = self.lookup_object(session, name)?.kind;
        if actual != kind {
            return Err(Error::KindMismatch { expected: kind, actual });
        }
        self.open_object(session, name)
    }

    /// Read-only lookup; allowed while a session is closing.
    pub fn lookup_object(&self, session: SessionId, name: &str) -> Result<ObjectInfo> {
        validate_object_name(name, self.config.max_name_len)?;
        let s = self.require(session)?;
        s.objects
            .get(&key_of(name))
            .map(|e| Self::info_of(session, e))
            .ok_or_else(|| Error::ObjectNotFound { session, name: name.to_string() })
    }

    pub fn remove_object(&mut self, session: SessionId, name: &str) -> Result<ObjectInfo> {
        validate_object_name(name, self.config.max_name_len)?;
        self.require_active(session)?;
        self.require_mut(session)?
            .objects
            .remove(&key_of(name))
            .map(|e| Self::info_of(session, &e))
            .ok_or_else(|| Error::ObjectNotFound { session, name: name.to_string() })
    }

    /// All objects in a session, sorted by case-insensitive name.
    pub fn list_objects(&self, session: SessionId) -> Result<Vec<ObjectInfo>> {
        let s = self.require(session)?;
        Ok(s.objects.values().map(|e| Self::info_of(session, e)).collect())
    }

    /// Confirm a handle still names the same live object, else stale.
    pub fn validate_handle(&self, handle: &ObjectHandle) -> Result<ObjectInfo> {
        let s = self.require(handle.session)?;
        match s.objects.get(&handle.key) {
            Some(e) if e.object_id == handle.object_id && e.kind == handle.kind => {
                Ok(Self::info_of(handle.session, e))
            }
            _ => Err(Error::StaleHandle),
        }
    }

    /// Canonical directory path for a session's `BaseNamedObjects`.
    pub fn base_named_objects_path(&self, session: SessionId) -> Result<String> {
        self.require(session)?;
        Ok(format!("\\Sessions\\{session}\\BaseNamedObjects"))
    }

    /// Resolve a caller-relative namespace path to a concrete target.
    ///
    /// Accepted forms: `Name`, `Local\Name`, `Global\Name`,
    /// `\BaseNamedObjects\Name` (global), and
    /// `\Sessions\<id>\BaseNamedObjects\Name`. Everything else -- `..`,
    /// extra separators, non-numeric or overflowing ids, unknown roots --
    /// is [`Error::InvalidPath`]. Global routes and explicit session-0
    /// routes are fail-closed as described in the module docs, and an
    /// explicit path into another session is denied unless the caller
    /// is session 0.
    pub fn resolve_path(&self, caller: SessionId, path: &str) -> Result<ResolvedPath> {
        let caller_session = self.require(caller)?;
        let invalid = || Error::InvalidPath(path.to_string());
        if path.is_empty() || path.chars().any(|c| c == '\0' || c.is_control()) {
            return Err(invalid());
        }
        let parts: Vec<&str> = path.split('\\').collect();
        let (target, name): (SessionId, &str) = match parts.as_slice() {
            [name] => (caller, name),
            [scope, name] if scope.eq_ignore_ascii_case("Local") => (caller, name),
            [scope, name] if scope.eq_ignore_ascii_case("Global") => {
                (self.global_target(caller, caller_session.allow_global)?, name)
            }
            ["", root, name] if root.eq_ignore_ascii_case("BaseNamedObjects") => {
                (self.global_target(caller, caller_session.allow_global)?, name)
            }
            ["", root, id, dir, name]
                if root.eq_ignore_ascii_case("Sessions")
                    && dir.eq_ignore_ascii_case("BaseNamedObjects") =>
            {
                let target = parse_session_id(id).ok_or_else(invalid)?;
                self.check_explicit_target(caller, caller_session.allow_global, target)?;
                (target, name)
            }
            _ => return Err(invalid()),
        };
        validate_object_name(name, self.config.max_name_len)
            .map_err(|_| Error::InvalidPath(path.to_string()))?;
        // Target must exist (session 0 absence is the fail-closed error).
        self.require(target)?;
        Ok(ResolvedPath { session: target, name: name.to_string() })
    }

    fn global_target(&self, caller: SessionId, allow_global: bool) -> Result<SessionId> {
        if caller.is_zero() {
            return Ok(SessionId::ZERO);
        }
        if !allow_global {
            return Err(Error::GlobalNotAllowed(caller));
        }
        if !self.has_session0() {
            return Err(Error::SessionZeroDenied);
        }
        Ok(SessionId::ZERO)
    }

    fn check_explicit_target(
        &self,
        caller: SessionId,
        allow_global: bool,
        target: SessionId,
    ) -> Result<()> {
        if target == caller || caller.is_zero() {
            // Session 0 naming itself still requires session 0 to exist;
            // that is checked by the caller's require() afterwards.
            return Ok(());
        }
        if target.is_zero() {
            // Explicit session 0 is the global namespace by another
            // spelling: same gate as Global\, no back door.
            if !allow_global {
                return Err(Error::SessionZeroDenied);
            }
            if !self.has_session0() {
                return Err(Error::SessionZeroDenied);
            }
            return Ok(());
        }
        Err(Error::CrossSessionDenied { caller, target })
    }

    /// Create through a caller-relative path (see [`Self::resolve_path`]).
    pub fn create_object_at(&mut self, caller: SessionId, path: &str,
                            kind: ObjectKind) -> Result<ObjectHandle> {
        let r = self.resolve_path(caller, path)?;
        self.create_object(r.session, &r.name, kind)
    }

    /// Open through a caller-relative path (see [`Self::resolve_path`]).
    pub fn open_object_at(&mut self, caller: SessionId, path: &str) -> Result<ObjectHandle> {
        let r = self.resolve_path(caller, path)?;
        self.open_object(r.session, &r.name)
    }
}

impl Default for SessionManager {
    fn default() -> Self { Self::new() }
}

/// Strict decimal id parse: digits only, no sign/overflow; leading zeros
/// rejected (except `0` itself) so `Sessions\00\...` cannot alias 0.
fn parse_session_id(s: &str) -> Option<SessionId> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if s.len() > 1 && s.starts_with('0') {
        return None;
    }
    s.parse::<u32>().ok().map(SessionId)
}

#[cfg(test)]
mod tests {
    use super::*;
    const EV: ObjectKind = ObjectKind::Event;

    #[test]
    fn dynamic_ids_monotonic_never_zero_never_reused_5_cycles() {
        let mut m = SessionManager::new();
        let mut last = 0;
        for cycle in 0..5 {
            let a = m.create_session("a", false).unwrap();
            let b = m.create_session("b", false).unwrap();
            assert!(a.0 > last && b.0 > a.0 && !a.is_zero(), "cycle {cycle}");
            last = b.0;
            m.destroy_session(a).unwrap();
            m.destroy_session(b).unwrap();
            assert_eq!(m.stats().live_sessions, 0);
            assert_eq!(m.session_info(a), Err(Error::SessionDestroyed(a)));
        }
        assert_eq!(m.stats().sessions_created, 10);
        assert_eq!(m.stats().destroyed_sessions, 10);
    }

    #[test]
    fn session0_fail_closed_until_explicitly_created() {
        for _ in 0..5 {
            let mut m = SessionManager::new();
            let s = m.create_session("user", true).unwrap();
            assert!(!m.has_session0());
            assert_eq!(m.session_info(SessionId::ZERO), Err(Error::SessionZeroDenied));
            assert_eq!(m.create_object(SessionId::ZERO, "x", EV), Err(Error::SessionZeroDenied));
            assert_eq!(m.resolve_path(s, r"Global\x"), Err(Error::SessionZeroDenied));
            assert_eq!(m.resolve_path(s, r"\BaseNamedObjects\x"), Err(Error::SessionZeroDenied));
            assert_eq!(m.resolve_path(s, r"\Sessions\0\BaseNamedObjects\x"),
                       Err(Error::SessionZeroDenied));
            assert_eq!(m.destroy_session(SessionId::ZERO), Err(Error::SessionZeroDenied));
            // Explicit creation is the only way in; then it is protected.
            assert_eq!(m.create_session0().unwrap(), SessionId::ZERO);
            assert_eq!(m.create_session0(), Err(Error::SessionAlreadyExists(SessionId::ZERO)));
            assert_eq!(m.destroy_session(SessionId::ZERO),
                       Err(Error::SessionProtected(SessionId::ZERO)));
            assert_eq!(m.begin_close(SessionId::ZERO),
                       Err(Error::SessionProtected(SessionId::ZERO)));
            let g = m.create_object_at(s, r"Global\shared", EV).unwrap();
            assert_eq!(g.session(), SessionId::ZERO);
            assert_eq!(m.open_object_at(s, r"\Sessions\0\BaseNamedObjects\shared").unwrap(), g);
        }
    }

    #[test]
    fn global_requires_allow_global_even_when_session0_exists() {
        let mut m = SessionManager::with_session0();
        let s = m.create_session("plain", false).unwrap();
        assert_eq!(m.resolve_path(s, r"Global\x"), Err(Error::GlobalNotAllowed(s)));
        assert_eq!(m.resolve_path(s, r"\Sessions\0\BaseNamedObjects\x"),
                   Err(Error::SessionZeroDenied));
        // Session 0 itself may use Global\ for its own namespace.
        assert_eq!(m.resolve_path(SessionId::ZERO, r"Global\x").unwrap().session,
                   SessionId::ZERO);
    }

    #[test]
    fn base_named_objects_isolated_per_session_5_cycles() {
        let mut m = SessionManager::new();
        for _ in 0..5 {
            let a = m.create_session("a", false).unwrap();
            let b = m.create_session("b", false).unwrap();
            let ha = m.create_object(a, "SameName", EV).unwrap();
            let hb = m.create_object(b, "samename", ObjectKind::Mutex).unwrap();
            assert_ne!(ha.object_id(), hb.object_id());
            assert_eq!(m.lookup_object(a, "SAMENAME").unwrap().kind, EV);
            assert_eq!(m.lookup_object(b, "SameName").unwrap().kind, ObjectKind::Mutex);
            // Explicit path into the other session is denied both ways.
            let p = format!(r"\Sessions\{b}\BaseNamedObjects\samename");
            assert_eq!(m.open_object_at(a, &p),
                       Err(Error::CrossSessionDenied { caller: a, target: b }));
            m.remove_object(a, "samename").unwrap();
            assert!(m.lookup_object(b, "samename").is_ok(), "removal leaked across sessions");
            m.destroy_session(a).unwrap();
            m.destroy_session(b).unwrap();
            assert_eq!(m.stats().total_objects, 0);
        }
    }

    #[test]
    fn case_insensitive_duplicate_and_kind_mismatch() {
        let mut m = SessionManager::new();
        let s = m.create_session("s", false).unwrap();
        let h = m.create_object(s, "MyEvent", EV).unwrap();
        assert!(matches!(m.create_object(s, "MYEVENT", EV), Err(Error::AlreadyExists { .. })));
        let (h2, created) = m.create_or_open_object(s, "myevent", EV).unwrap();
        assert_eq!((h2, created), (h.clone(), false));
        assert_eq!(m.create_or_open_object(s, "MyEvent", ObjectKind::Mutex),
                   Err(Error::KindMismatch { expected: ObjectKind::Mutex, actual: EV }));
        assert_eq!(m.lookup_object(s, "myevent").unwrap().name, "MyEvent");
        assert_eq!(m.lookup_object(s, "myevent").unwrap().open_count, 2);
    }

    #[test]
    fn invalid_names_and_paths_rejected() {
        let mut m = SessionManager::with_session0();
        let s = m.create_session("s", true).unwrap();
        for n in ["", ".", "..", "a\\b", "a/b", " lead", "trail ", "a\0b", "x\ty"] {
            assert!(matches!(m.create_object(s, n, EV), Err(Error::InvalidName(_))), "{n:?}");
        }
        for p in ["", r"Local\", r"Global\", r"Local\a\b", r"..\x", r"\Sessions\00\BaseNamedObjects\x",
                  r"\Sessions\-1\BaseNamedObjects\x", r"\Sessions\4294967296\BaseNamedObjects\x",
                  r"\Sessions\1\Other\x", r"\Foo\x", r"Sessions\1\BaseNamedObjects\x"] {
            assert!(matches!(m.resolve_path(s, p), Err(Error::InvalidPath(_))), "{p:?}");
        }
        // Bare and Local\ spellings land in the caller's own namespace.
        for p in ["thing", r"Local\thing", r"local\thing"] {
            let r = m.resolve_path(s, p).unwrap();
            assert_eq!(r.session, s);
            assert_eq!(r.canonical(), format!(r"\Sessions\{s}\BaseNamedObjects\thing"));
        }
        assert_eq!(m.base_named_objects_path(s).unwrap(),
                   format!(r"\Sessions\{s}\BaseNamedObjects"));
    }

    #[test]
    fn closing_refs_and_destroy_lifecycle_5_cycles() {
        let mut m = SessionManager::new();
        for _ in 0..5 {
            let s = m.create_session("s", false).unwrap();
            m.create_object(s, "obj", EV).unwrap();
            m.attach(s).unwrap();
            assert_eq!(m.destroy_session(s), Err(Error::RefCountNotZero { session: s, refs: 1 }));
            m.begin_close(s).unwrap();
            assert_eq!(m.create_object(s, "late", EV), Err(Error::SessionClosing(s)));
            assert_eq!(m.open_object(s, "obj"), Err(Error::SessionClosing(s)));
            assert!(m.lookup_object(s, "obj").is_ok(), "closing still listable/lookupable");
            assert_eq!(m.attach(s), Err(Error::SessionClosing(s)));
            m.detach(s).unwrap();
            assert_eq!(m.detach(s), Err(Error::RefCountUnderflow(s)));
            assert_eq!(m.destroy_session(s).unwrap(), 1);
            assert_eq!(m.attach(s), Err(Error::SessionDestroyed(s)));
        }
    }

    #[test]
    fn stale_handle_after_delete_recreate_and_destroy() {
        let mut m = SessionManager::new();
        let s = m.create_session("s", false).unwrap();
        let old = m.create_object(s, "obj", EV).unwrap();
        assert!(m.validate_handle(&old).is_ok());
        m.remove_object(s, "obj").unwrap();
        let new = m.create_object(s, "obj", EV).unwrap();
        assert_ne!(old.object_id(), new.object_id());
        assert_eq!(m.validate_handle(&old), Err(Error::StaleHandle));
        assert!(m.validate_handle(&new).is_ok());
        m.destroy_session(s).unwrap();
        assert_eq!(m.validate_handle(&new), Err(Error::SessionDestroyed(s)));
    }

    #[test]
    fn limits_and_config_validation() {
        assert!(matches!(SessionManager::try_with_config(Config {
            first_session_id: 0, ..Config::default() }), Err(Error::InvalidConfig(_))));
        assert!(matches!(SessionManager::try_with_config(Config {
            max_sessions: 0, ..Config::default() }), Err(Error::InvalidConfig(_))));
        let cfg = Config { max_sessions: 2, max_objects_per_session: 2,
                           max_name_len: 4, first_session_id: 42 };
        let mut m = SessionManager::try_with_config(cfg).unwrap();
        let a = m.create_session("a", false).unwrap();
        assert_eq!(a, SessionId(42), "dynamic ids start at configured base");
        m.create_session("b", false).unwrap();
        assert_eq!(m.create_session("c", false), Err(Error::SessionLimitReached));
        m.create_object(a, "one", EV).unwrap();
        m.create_object(a, "two", EV).unwrap();
        assert_eq!(m.create_object(a, "tre", EV), Err(Error::ObjectLimitReached(a)));
        assert!(matches!(m.create_object(a, "toolong", EV), Err(Error::InvalidName(_))));
    }

    #[test]
    fn list_sorted_and_not_found() {
        let mut m = SessionManager::new();
        let s = m.create_session("s", false).unwrap();
        for n in ["zeta", "Alpha", "mid"] { m.create_object(s, n, EV).unwrap(); }
        let names: Vec<_> = m.list_objects(s).unwrap().into_iter().map(|o| o.name).collect();
        assert_eq!(names, ["Alpha", "mid", "zeta"]);
        assert!(matches!(m.open_object(s, "nope"), Err(Error::ObjectNotFound { .. })));
        assert!(matches!(m.remove_object(s, "nope"), Err(Error::ObjectNotFound { .. })));
        assert_eq!(m.session_info(SessionId(999)), Err(Error::SessionNotFound(SessionId(999))));
    }

    #[test]
    fn full_churn_5_cycles_no_leak_no_alias() {
        let mut m = SessionManager::with_session0();
        let mut seen = BTreeSet::new();
        for cycle in 0..5 {
            let ids: Vec<_> = (0..3)
                .map(|i| m.create_session(&format!("c{cycle}-{i}"), i == 0).unwrap()).collect();
            for &id in &ids {
                assert!(seen.insert(id.0), "session id {id} reused");
                m.create_object(id, "LocalThing", EV).unwrap();
                m.attach(id).unwrap();
            }
            let g = m.create_object_at(ids[0], &format!(r"Global\g{cycle}"), EV).unwrap();
            assert_eq!(g.session(), SessionId::ZERO);
            for &id in &ids { m.detach(id).unwrap(); m.destroy_session(id).unwrap(); }
            let st = m.stats();
            assert_eq!((st.live_sessions, st.total_objects), (1, cycle + 1));
            assert!(st.has_session0);
        }
        assert_eq!(m.stats().sessions_destroyed, 15);
    }
}
