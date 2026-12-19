//! Donor-pattern IPC capability grants and bounded tracing.
//!
//! This is an original, self-contained implementation written for RustyTree.
//! It adapts only general patterns, and copies no donor code:
//!
//! * capability-table / delta-cursor ideas in the spirit of `tieline`
//!   (MIT/Apache-2.0 pattern reference);
//! * bounded, explicitly exported tracing in the spirit of `wstrace`
//!   (GPL project consulted as a pattern reference only — no code, text,
//!   or structure copied);
//! * Chrome Trace Event JSON that Perfetto can ingest, with
//!   OpenTelemetry-style dotted attribute names (Apache-2.0 pattern
//!   reference).
//!
//! Design rules:
//!
//! * std only; no I/O, no threads, no clock reads. Callers supply
//!   monotonic timestamps, which keeps every decision deterministic and
//!   unit-testable.
//! * Grants are bound to one pid, carry explicit scope bits, expire by
//!   TTL, and can be revoked by the authority or cancelled by the holder.
//! * Grant changes are exposed as a sequenced delta log. Readers hold a
//!   cursor and page through changes with a hard `max_bytes` budget; a
//!   cursor can be cancelled, and a cursor that falls behind the retained
//!   window gets an explicit gap error instead of silently losing deltas.
//! * The trace ring is bounded, overwrites the oldest event when full,
//!   counts every drop, and exports only when explicitly asked.
//! * Nothing here authorizes anything by itself: it is the bookkeeping a
//!   caller consults before acting, and it fails closed on every
//!   mismatch (wrong pid, missing scope, expiry, revocation, cancel).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

// ---------------------------------------------------------------------------
// Scope bits
// ---------------------------------------------------------------------------

/// A set of permission bits carried by a capability grant.
///
/// Bits outside [`Scope::KNOWN`] are rejected at grant time so a typo or a
/// future bit can never silently widen a grant.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Scope(u32);

impl Scope {
    pub const NONE: Scope = Scope(0);
    /// Read state / receive IPC payloads.
    pub const READ: Scope = Scope(1 << 0);
    /// Write state / send IPC payloads.
    pub const WRITE: Scope = Scope(1 << 1);
    /// Read trace events.
    pub const TRACE_READ: Scope = Scope(1 << 2);
    /// Append trace events.
    pub const TRACE_WRITE: Scope = Scope(1 << 3);
    /// Administer grants (issue/revoke) for a resource.
    pub const ADMIN: Scope = Scope(1 << 4);

    /// Every bit this build understands.
    pub const KNOWN: Scope = Scope(
        Scope::READ.0
            | Scope::WRITE.0
            | Scope::TRACE_READ.0
            | Scope::TRACE_WRITE.0
            | Scope::ADMIN.0,
    );

    pub const fn from_bits(bits: u32) -> Scope {
        Scope(bits)
    }

    pub const fn bits(self) -> u32 {
        self.0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// True when every bit in `required` is present in `self`.
    pub const fn contains(self, required: Scope) -> bool {
        self.0 & required.0 == required.0
    }

    pub const fn union(self, other: Scope) -> Scope {
        Scope(self.0 | other.0)
    }

    pub const fn intersection(self, other: Scope) -> Scope {
        Scope(self.0 & other.0)
    }

    /// Bits set in `self` that this build does not know about.
    pub const fn unknown_bits(self) -> u32 {
        self.0 & !Scope::KNOWN.0
    }

    /// Stable, comma-separated names for tracing/logging, e.g. `"read,write"`.
    /// Unknown bits render as `bit<n>` so they are visible, never hidden.
    pub fn names(self) -> String {
        const TABLE: [(Scope, &str); 5] = [
            (Scope::READ, "read"),
            (Scope::WRITE, "write"),
            (Scope::TRACE_READ, "trace_read"),
            (Scope::TRACE_WRITE, "trace_write"),
            (Scope::ADMIN, "admin"),
        ];
        let mut parts: Vec<String> = Vec::new();
        for (bit, name) in TABLE {
            if self.contains(bit) {
                parts.push(name.to_string());
            }
        }
        let mut unknown = self.unknown_bits();
        while unknown != 0 {
            let n = unknown.trailing_zeros();
            parts.push(format!("bit{n}"));
            unknown &= unknown - 1;
        }
        if parts.is_empty() {
            "none".to_string()
        } else {
            parts.join(",")
        }
    }
}

impl fmt::Debug for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Scope({:#06x} {})", self.0, self.names())
    }
}

impl std::ops::BitOr for Scope {
    type Output = Scope;
    fn bitor(self, rhs: Scope) -> Scope {
        self.union(rhs)
    }
}

impl std::ops::BitAnd for Scope {
    type Output = Scope;
    fn bitand(self, rhs: Scope) -> Scope {
        self.intersection(rhs)
    }
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Error {
    /// Table/ring was constructed with a zero bound.
    ZeroCapacity,
    /// Grant table already holds the maximum number of live grants.
    TableFull {
        capacity: usize,
    },
    InvalidPid,
    EmptyResource,
    ResourceTooLong {
        len: usize,
        max: usize,
    },
    ResourceHasControlChars,
    EmptyScope,
    UnknownScopeBits {
        bits: u32,
    },
    ZeroTtl,
    /// `now_ms + ttl_ms` overflowed.
    ExpiryOverflow,
    UnknownGrant {
        id: u64,
    },
    /// Grant exists but belongs to a different pid.
    PidMismatch {
        id: u64,
    },
    InsufficientScope {
        granted: Scope,
        required: Scope,
    },
    Expired {
        id: u64,
        expires_at_ms: u64,
    },
    Revoked {
        id: u64,
    },
    Cancelled {
        id: u64,
    },
    /// Grant is already in a terminal state (revoked/cancelled/expired).
    AlreadyTerminal {
        id: u64,
    },
    ZeroMaxBytes,
    /// The next single delta does not fit in `max_bytes`; the cursor was
    /// not advanced, so the caller can retry with a larger budget.
    EntryTooLarge {
        needed: usize,
        max_bytes: usize,
    },
    /// The cursor fell behind the retained delta window. `earliest_seq`
    /// is the oldest delta still available; resync from there.
    CursorTooOld {
        position: u64,
        earliest_seq: u64,
    },
    CursorCancelled {
        cursor_id: u64,
    },
    InvalidEventName,
    InvalidCategory,
    InvalidAttributeName {
        name: String,
    },
    TooManyAttributes {
        count: usize,
        max: usize,
    },
    DuplicateAttribute {
        name: String,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::ZeroCapacity => write!(f, "capacity must be non-zero"),
            Error::TableFull { capacity } => write!(f, "grant table full (capacity {capacity})"),
            Error::InvalidPid => write!(f, "pid must be non-zero"),
            Error::EmptyResource => write!(f, "resource name must be non-empty"),
            Error::ResourceTooLong { len, max } => {
                write!(f, "resource name {len} bytes exceeds max {max}")
            }
            Error::ResourceHasControlChars => write!(f, "resource name contains control chars"),
            Error::EmptyScope => write!(f, "scope must be non-empty"),
            Error::UnknownScopeBits { bits } => write!(f, "unknown scope bits {bits:#x}"),
            Error::ZeroTtl => write!(f, "ttl must be non-zero"),
            Error::ExpiryOverflow => write!(f, "expiry timestamp overflow"),
            Error::UnknownGrant { id } => write!(f, "unknown grant {id}"),
            Error::PidMismatch { id } => write!(f, "grant {id} is bound to a different pid"),
            Error::InsufficientScope { granted, required } => write!(
                f,
                "scope {} does not cover required {}",
                granted.names(),
                required.names()
            ),
            Error::Expired { id, expires_at_ms } => {
                write!(f, "grant {id} expired at {expires_at_ms} ms")
            }
            Error::Revoked { id } => write!(f, "grant {id} was revoked"),
            Error::Cancelled { id } => write!(f, "grant {id} was cancelled"),
            Error::AlreadyTerminal { id } => write!(f, "grant {id} is already terminal"),
            Error::ZeroMaxBytes => write!(f, "max_bytes must be non-zero"),
            Error::EntryTooLarge { needed, max_bytes } => {
                write!(f, "next delta needs {needed} bytes, budget is {max_bytes}")
            }
            Error::CursorTooOld {
                position,
                earliest_seq,
            } => write!(
                f,
                "cursor at {position} fell behind retained deltas (earliest {earliest_seq})"
            ),
            Error::CursorCancelled { cursor_id } => write!(f, "cursor {cursor_id} was cancelled"),
            Error::InvalidEventName => write!(f, "invalid trace event name"),
            Error::InvalidCategory => write!(f, "invalid trace category"),
            Error::InvalidAttributeName { name } => {
                write!(f, "invalid attribute name {name:?}")
            }
            Error::TooManyAttributes { count, max } => {
                write!(f, "{count} attributes exceeds max {max}")
            }
            Error::DuplicateAttribute { name } => write!(f, "duplicate attribute {name:?}"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

// ---------------------------------------------------------------------------
// Capability grant table
// ---------------------------------------------------------------------------

/// Opaque grant identifier. Ids are issued monotonically and never reused
/// within a table, so a stale id can never alias a later grant.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct GrantId(pub u64);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GrantState {
    Live,
    Revoked,
    Cancelled,
    Expired,
}

impl GrantState {
    pub fn is_terminal(self) -> bool {
        !matches!(self, GrantState::Live)
    }
}

/// Read-only view of a grant, returned by grant/authorize calls.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GrantView {
    pub id: GrantId,
    pub pid: u32,
    pub resource: String,
    pub scope: Scope,
    pub issued_at_ms: u64,
    pub expires_at_ms: u64,
    pub state: GrantState,
}

#[derive(Clone, Debug)]
struct Grant {
    pid: u32,
    resource: String,
    scope: Scope,
    issued_at_ms: u64,
    expires_at_ms: u64,
    state: GrantState,
}

impl Grant {
    fn view(&self, id: GrantId) -> GrantView {
        GrantView {
            id,
            pid: self.pid,
            resource: self.resource.clone(),
            scope: self.scope,
            issued_at_ms: self.issued_at_ms,
            expires_at_ms: self.expires_at_ms,
            state: self.state,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DeltaKind {
    Granted,
    Revoked,
    Cancelled,
    Expired,
}

/// One sequenced change to the grant table.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Delta {
    /// Monotonic sequence number, starting at 1.
    pub seq: u64,
    pub kind: DeltaKind,
    pub grant_id: GrantId,
    pub pid: u32,
    pub resource: String,
    pub scope: Scope,
    pub expires_at_ms: u64,
    /// Caller-supplied time at which the change was recorded.
    pub at_ms: u64,
}

impl Delta {
    /// Deterministic byte cost used for `max_bytes` paging. This is a
    /// budgeting estimate for a compact binary encoding (fixed header
    /// plus the resource string), not a claim about any wire format.
    pub fn encoded_len(&self) -> usize {
        // seq, kind, grant_id, pid, scope, expires_at, at_ms, len prefix.
        const FIXED: usize = 8 + 1 + 8 + 4 + 4 + 8 + 8 + 2;
        FIXED + self.resource.len()
    }
}

/// Where a new delta cursor starts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CursorStart {
    /// Replay every retained delta.
    Beginning,
    /// Only deltas recorded after the cursor is opened.
    Latest,
    /// Resume after `seq` (the last sequence the reader already saw).
    After(u64),
}

/// A reader's position in the delta log.
///
/// Cloning a cursor clones its identity: cancelling any clone cancels
/// them all, which is the safe direction for a revoked reader.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Cursor {
    id: u64,
    position: u64,
}

impl Cursor {
    pub fn id(&self) -> u64 {
        self.id
    }
    /// Last delta sequence this cursor has consumed (0 = none).
    pub fn position(&self) -> u64 {
        self.position
    }
}

/// One page of deltas returned by [`CapabilityTable::read_delta`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DeltaPage {
    pub entries: Vec<Delta>,
    /// Sum of `encoded_len` over `entries`; always `<= max_bytes`.
    pub bytes_used: usize,
    /// True when more deltas remain after this page.
    pub has_more: bool,
    /// Cursor position after this page (last consumed seq, or unchanged).
    pub next_position: u64,
}

pub const MAX_RESOURCE_BYTES: usize = 256;

/// Pid-bound capability grants with TTL expiry and a delta log.
///
/// `capacity` bounds live+terminal grants retained for lookup;
/// `delta_capacity` bounds retained deltas. Terminal grants stay
/// queryable (so authorize can say *why* it denied) until
/// [`CapabilityTable::forget_terminal`] drops them.
pub struct CapabilityTable {
    capacity: usize,
    delta_capacity: usize,
    grants: BTreeMap<u64, Grant>,
    deltas: VecDeque<Delta>,
    next_grant_id: u64,
    next_seq: u64,
    next_cursor_id: u64,
    cancelled_cursors: BTreeSet<u64>,
}

impl CapabilityTable {
    pub fn new(capacity: usize, delta_capacity: usize) -> Result<CapabilityTable> {
        if capacity == 0 || delta_capacity == 0 {
            return Err(Error::ZeroCapacity);
        }
        Ok(CapabilityTable {
            capacity,
            delta_capacity,
            grants: BTreeMap::new(),
            deltas: VecDeque::new(),
            next_grant_id: 1,
            next_seq: 1,
            next_cursor_id: 1,
            cancelled_cursors: BTreeSet::new(),
        })
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Grants currently retained (live and terminal).
    pub fn len(&self) -> usize {
        self.grants.len()
    }

    pub fn is_empty(&self) -> bool {
        self.grants.is_empty()
    }

    /// Sequence number the next delta will carry minus one, i.e. the
    /// newest delta's seq, or 0 when nothing has happened yet.
    pub fn latest_seq(&self) -> u64 {
        self.next_seq - 1
    }

    /// Oldest retained delta seq, if any.
    pub fn earliest_seq(&self) -> Option<u64> {
        self.deltas.front().map(|d| d.seq)
    }

    fn record(&mut self, kind: DeltaKind, id: GrantId, grant: &Grant, at_ms: u64) {
        let delta = Delta {
            seq: self.next_seq,
            kind,
            grant_id: id,
            pid: grant.pid,
            resource: grant.resource.clone(),
            scope: grant.scope,
            expires_at_ms: grant.expires_at_ms,
            at_ms,
        };
        self.next_seq += 1;
        self.deltas.push_back(delta);
        while self.deltas.len() > self.delta_capacity {
            self.deltas.pop_front();
        }
    }

    /// Issue a grant bound to `pid` for `resource`, valid for `ttl_ms`
    /// starting at `now_ms`. The grant is live on
    /// `[now_ms, now_ms + ttl_ms)`; at the expiry instant it is dead.
    pub fn grant(
        &mut self,
        pid: u32,
        resource: &str,
        scope: Scope,
        ttl_ms: u64,
        now_ms: u64,
    ) -> Result<GrantView> {
        if pid == 0 {
            return Err(Error::InvalidPid);
        }
        if resource.is_empty() {
            return Err(Error::EmptyResource);
        }
        if resource.len() > MAX_RESOURCE_BYTES {
            return Err(Error::ResourceTooLong {
                len: resource.len(),
                max: MAX_RESOURCE_BYTES,
            });
        }
        if resource.chars().any(|c| c.is_control()) {
            return Err(Error::ResourceHasControlChars);
        }
        if scope.is_empty() {
            return Err(Error::EmptyScope);
        }
        if scope.unknown_bits() != 0 {
            return Err(Error::UnknownScopeBits {
                bits: scope.unknown_bits(),
            });
        }
        if ttl_ms == 0 {
            return Err(Error::ZeroTtl);
        }
        let expires_at_ms = now_ms.checked_add(ttl_ms).ok_or(Error::ExpiryOverflow)?;
        if self.grants.len() >= self.capacity {
            return Err(Error::TableFull {
                capacity: self.capacity,
            });
        }
        let id = GrantId(self.next_grant_id);
        self.next_grant_id += 1;
        let grant = Grant {
            pid,
            resource: resource.to_string(),
            scope,
            issued_at_ms: now_ms,
            expires_at_ms,
            state: GrantState::Live,
        };
        let view = grant.view(id);
        self.record(DeltaKind::Granted, id, &grant, now_ms);
        self.grants.insert(id.0, grant);
        Ok(view)
    }

    /// Transition a live grant to a terminal state and log the delta.
    /// Returns the post-transition view.
    fn terminate(
        &mut self,
        id: GrantId,
        state: GrantState,
        kind: DeltaKind,
        now_ms: u64,
    ) -> Result<GrantView> {
        let grant = self
            .grants
            .get_mut(&id.0)
            .ok_or(Error::UnknownGrant { id: id.0 })?;
        if grant.state.is_terminal() {
            return Err(Error::AlreadyTerminal { id: id.0 });
        }
        grant.state = state;
        let snapshot = grant.clone();
        let view = snapshot.view(id);
        self.record(kind, id, &snapshot, now_ms);
        Ok(view)
    }

    /// Revoke a grant (authority action; no pid check — the caller is
    /// the authority that owns this table).
    pub fn revoke(&mut self, id: GrantId, now_ms: u64) -> Result<GrantView> {
        // A grant past its TTL reports Expired, not Revoked, so the
        // delta log tells the true story about why it died.
        self.expire_if_due(id, now_ms);
        match self.grants.get(&id.0).map(|g| g.state) {
            None => Err(Error::UnknownGrant { id: id.0 }),
            Some(GrantState::Expired) => Err(Error::Expired {
                id: id.0,
                expires_at_ms: self.grants[&id.0].expires_at_ms,
            }),
            Some(_) => self.terminate(id, GrantState::Revoked, DeltaKind::Revoked, now_ms),
        }
    }

    /// Cancel a grant (holder action; pid must match the binding).
    pub fn cancel(&mut self, id: GrantId, pid: u32, now_ms: u64) -> Result<GrantView> {
        match self.grants.get(&id.0) {
            None => return Err(Error::UnknownGrant { id: id.0 }),
            Some(g) if g.pid != pid => return Err(Error::PidMismatch { id: id.0 }),
            Some(_) => {}
        }
        self.expire_if_due(id, now_ms);
        match self.grants.get(&id.0).map(|g| g.state) {
            Some(GrantState::Expired) => Err(Error::Expired {
                id: id.0,
                expires_at_ms: self.grants[&id.0].expires_at_ms,
            }),
            _ => self.terminate(id, GrantState::Cancelled, DeltaKind::Cancelled, now_ms),
        }
    }

    /// If `id` is live but past its TTL at `now_ms`, expire it (logging
    /// exactly one Expired delta). Returns true when it transitioned.
    fn expire_if_due(&mut self, id: GrantId, now_ms: u64) -> bool {
        let due = matches!(
            self.grants.get(&id.0),
            Some(g) if g.state == GrantState::Live && now_ms >= g.expires_at_ms
        );
        if due {
            // terminate() cannot fail here: grant exists and is live.
            let _ = self.terminate(id, GrantState::Expired, DeltaKind::Expired, now_ms);
        }
        due
    }

    /// Expire every live grant whose TTL has passed at `now_ms`.
    /// Returns how many grants transitioned.
    pub fn prune_expired(&mut self, now_ms: u64) -> usize {
        let ids: Vec<u64> = self.grants.keys().copied().collect();
        let mut count = 0;
        for id in ids {
            if self.expire_if_due(GrantId(id), now_ms) {
                count += 1;
            }
        }
        count
    }

    /// Drop terminal grants from lookup storage, freeing capacity.
    /// Their deltas remain in the log. Returns how many were dropped;
    /// afterwards those ids report `UnknownGrant`.
    pub fn forget_terminal(&mut self) -> usize {
        let before = self.grants.len();
        self.grants.retain(|_, g| g.state == GrantState::Live);
        before - self.grants.len()
    }

    /// Look up a grant without authorizing anything. Does not apply
    /// lazy expiry; use [`CapabilityTable::authorize`] for a decision.
    pub fn get(&self, id: GrantId) -> Option<GrantView> {
        self.grants.get(&id.0).map(|g| g.view(id))
    }

    /// The authorization decision: grant must exist, be bound to `pid`,
    /// be live at `now_ms` (lazy expiry applied), and cover `required`.
    /// Fails closed with the specific reason on any mismatch.
    pub fn authorize(
        &mut self,
        id: GrantId,
        pid: u32,
        required: Scope,
        now_ms: u64,
    ) -> Result<GrantView> {
        if required.unknown_bits() != 0 {
            return Err(Error::UnknownScopeBits {
                bits: required.unknown_bits(),
            });
        }
        let grant = self
            .grants
            .get(&id.0)
            .ok_or(Error::UnknownGrant { id: id.0 })?;
        if grant.pid != pid {
            return Err(Error::PidMismatch { id: id.0 });
        }
        self.expire_if_due(id, now_ms);
        let grant = &self.grants[&id.0];
        match grant.state {
            GrantState::Revoked => Err(Error::Revoked { id: id.0 }),
            GrantState::Cancelled => Err(Error::Cancelled { id: id.0 }),
            GrantState::Expired => Err(Error::Expired {
                id: id.0,
                expires_at_ms: grant.expires_at_ms,
            }),
            GrantState::Live => {
                if grant.scope.contains(required) {
                    Ok(grant.view(id))
                } else {
                    Err(Error::InsufficientScope {
                        granted: grant.scope,
                        required,
                    })
                }
            }
        }
    }

    // -- Delta cursors ------------------------------------------------------

    pub fn open_cursor(&mut self, start: CursorStart) -> Cursor {
        let position = match start {
            CursorStart::Beginning => 0,
            CursorStart::Latest => self.latest_seq(),
            CursorStart::After(seq) => seq,
        };
        let cursor = Cursor {
            id: self.next_cursor_id,
            position,
        };
        self.next_cursor_id += 1;
        cursor
    }

    /// Cancel a cursor: every clone of it fails future reads with
    /// [`Error::CursorCancelled`]. Cancelling twice is a no-op.
    pub fn cancel_cursor(&mut self, cursor: &Cursor) {
        self.cancelled_cursors.insert(cursor.id);
    }

    pub fn cursor_is_cancelled(&self, cursor: &Cursor) -> bool {
        self.cancelled_cursors.contains(&cursor.id)
    }

    /// Read the next page of deltas after `cursor`, spending at most
    /// `max_bytes` of encoded budget. Applies lazy expiry first (at
    /// `now_ms`) so expirations are visible in the same read.
    ///
    /// * Entries are returned in seq order; the cursor advances past
    ///   exactly the entries returned.
    /// * If the very next delta alone exceeds `max_bytes`, returns
    ///   [`Error::EntryTooLarge`] without advancing — never a silent
    ///   truncation or an empty-page spin.
    /// * If the cursor's next delta has already been trimmed from the
    ///   retained window, returns [`Error::CursorTooOld`]; the reader
    ///   must resync (e.g. reopen at `Beginning`) rather than guess.
    pub fn read_delta(
        &mut self,
        cursor: &mut Cursor,
        max_bytes: usize,
        now_ms: u64,
    ) -> Result<DeltaPage> {
        if self.cursor_is_cancelled(cursor) {
            return Err(Error::CursorCancelled {
                cursor_id: cursor.id,
            });
        }
        if max_bytes == 0 {
            return Err(Error::ZeroMaxBytes);
        }
        self.prune_expired(now_ms);

        if let Some(earliest) = self.earliest_seq() {
            // The next delta the cursor needs is position+1. If that is
            // older than the oldest retained delta, history was lost.
            if cursor.position + 1 < earliest {
                return Err(Error::CursorTooOld {
                    position: cursor.position,
                    earliest_seq: earliest,
                });
            }
        }

        let mut entries: Vec<Delta> = Vec::new();
        let mut bytes_used = 0usize;
        let mut has_more = false;
        for delta in self.deltas.iter().filter(|d| d.seq > cursor.position) {
            let cost = delta.encoded_len();
            if bytes_used + cost > max_bytes {
                if entries.is_empty() {
                    return Err(Error::EntryTooLarge {
                        needed: cost,
                        max_bytes,
                    });
                }
                has_more = true;
                break;
            }
            bytes_used += cost;
            entries.push(delta.clone());
        }
        if let Some(last) = entries.last() {
            cursor.position = last.seq;
        }
        Ok(DeltaPage {
            entries,
            bytes_used,
            has_more,
            next_position: cursor.position,
        })
    }
}

// ---------------------------------------------------------------------------
// Bounded trace ring
// ---------------------------------------------------------------------------

/// OpenTelemetry-style attribute names used by this module. Dotted,
/// lowercase, stable — the same conventions OTel semantic conventions
/// use, so exported traces line up with other tooling.
pub mod attr {
    pub const PROCESS_PID: &str = "process.pid";
    pub const THREAD_ID: &str = "thread.id";
    pub const RPC_SYSTEM: &str = "rpc.system";
    pub const RPC_METHOD: &str = "rpc.method";
    pub const IPC_GRANT_ID: &str = "rustytree.ipc.grant_id";
    pub const IPC_RESOURCE: &str = "rustytree.ipc.resource";
    pub const IPC_SCOPE: &str = "rustytree.ipc.scope";
    pub const IPC_DECISION: &str = "rustytree.ipc.decision";
    pub const IPC_REASON: &str = "rustytree.ipc.reason";
}

#[derive(Clone, PartialEq, Debug)]
pub enum AttrValue {
    Str(String),
    Int(i64),
    Bool(bool),
}

impl From<&str> for AttrValue {
    fn from(v: &str) -> AttrValue {
        AttrValue::Str(v.to_string())
    }
}
impl From<String> for AttrValue {
    fn from(v: String) -> AttrValue {
        AttrValue::Str(v)
    }
}
impl From<i64> for AttrValue {
    fn from(v: i64) -> AttrValue {
        AttrValue::Int(v)
    }
}
impl From<bool> for AttrValue {
    fn from(v: bool) -> AttrValue {
        AttrValue::Bool(v)
    }
}

pub const MAX_EVENT_NAME_BYTES: usize = 256;
pub const MAX_CATEGORY_BYTES: usize = 128;
pub const MAX_ATTRIBUTE_NAME_BYTES: usize = 128;
pub const MAX_ATTRIBUTES: usize = 32;

/// OTel-style attribute name: lowercase dotted segments of
/// `[a-z0-9_]`, starting with a letter, no empty segments.
pub fn is_valid_attribute_name(name: &str) -> bool {
    if name.is_empty() || name.len() > MAX_ATTRIBUTE_NAME_BYTES {
        return false;
    }
    if !name.chars().next().is_some_and(|c| c.is_ascii_lowercase()) {
        return false;
    }
    let mut prev_dot = false;
    for c in name.chars() {
        match c {
            'a'..='z' | '0'..='9' | '_' => prev_dot = false,
            '.' => {
                if prev_dot {
                    return false;
                }
                prev_dot = true;
            }
            _ => return false,
        }
    }
    !prev_dot
}

fn valid_label(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && !s.chars().any(|c| c.is_control())
}

/// One trace event. Timestamps are microseconds (the Chrome Trace Event
/// unit) supplied by the caller.
#[derive(Clone, PartialEq, Debug)]
pub struct TraceEvent {
    /// Monotonic per-ring sequence, starting at 1; survives `clear`.
    pub seq: u64,
    pub ts_us: u64,
    pub duration_us: u64,
    pub pid: u32,
    pub tid: u32,
    pub name: String,
    pub category: String,
    /// Sorted by name (enforced at push time) for stable export.
    pub attributes: Vec<(String, AttrValue)>,
}

/// Outcome of a push into the ring.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PushOutcome {
    pub seq: u64,
    /// True when the oldest event was overwritten to make room.
    pub overwrote_oldest: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct TraceStats {
    pub capacity: usize,
    pub len: usize,
    /// Events ever pushed (including overwritten ones).
    pub total_pushed: u64,
    /// Events lost to overwrite. Never resets except via `reset_counters`.
    pub dropped: u64,
}

/// Bounded trace ring: fixed capacity, overwrite-oldest, drop counting,
/// explicit Chrome-JSON export. No background flushing, ever.
pub struct TraceRing {
    capacity: usize,
    events: VecDeque<TraceEvent>,
    next_seq: u64,
    total_pushed: u64,
    dropped: u64,
}

impl TraceRing {
    pub fn new(capacity: usize) -> Result<TraceRing> {
        if capacity == 0 {
            return Err(Error::ZeroCapacity);
        }
        Ok(TraceRing {
            capacity,
            events: VecDeque::with_capacity(capacity),
            next_seq: 1,
            total_pushed: 0,
            dropped: 0,
        })
    }

    pub fn stats(&self) -> TraceStats {
        TraceStats {
            capacity: self.capacity,
            len: self.events.len(),
            total_pushed: self.total_pushed,
            dropped: self.dropped,
        }
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Events currently retained, oldest first.
    pub fn events(&self) -> impl Iterator<Item = &TraceEvent> {
        self.events.iter()
    }

    /// Append an event. When the ring is full the oldest event is
    /// overwritten and the drop counter increments — loss is always
    /// counted, never silent.
    #[allow(clippy::too_many_arguments)]
    pub fn push(
        &mut self,
        ts_us: u64,
        duration_us: u64,
        pid: u32,
        tid: u32,
        name: &str,
        category: &str,
        attributes: Vec<(String, AttrValue)>,
    ) -> Result<PushOutcome> {
        if !valid_label(name, MAX_EVENT_NAME_BYTES) {
            return Err(Error::InvalidEventName);
        }
        if !valid_label(category, MAX_CATEGORY_BYTES) {
            return Err(Error::InvalidCategory);
        }
        if attributes.len() > MAX_ATTRIBUTES {
            return Err(Error::TooManyAttributes {
                count: attributes.len(),
                max: MAX_ATTRIBUTES,
            });
        }
        let mut attributes = attributes;
        attributes.sort_by(|a, b| a.0.cmp(&b.0));
        for pair in attributes.windows(2) {
            if pair[0].0 == pair[1].0 {
                return Err(Error::DuplicateAttribute {
                    name: pair[0].0.clone(),
                });
            }
        }
        for (attr_name, _) in &attributes {
            if !is_valid_attribute_name(attr_name) {
                return Err(Error::InvalidAttributeName {
                    name: attr_name.clone(),
                });
            }
        }

        let seq = self.next_seq;
        self.next_seq += 1;
        self.total_pushed += 1;
        let mut overwrote_oldest = false;
        if self.events.len() >= self.capacity {
            self.events.pop_front();
            self.dropped += 1;
            overwrote_oldest = true;
        }
        self.events.push_back(TraceEvent {
            seq,
            ts_us,
            duration_us,
            pid,
            tid,
            name: name.to_string(),
            category: category.to_string(),
            attributes,
        });
        Ok(PushOutcome {
            seq,
            overwrote_oldest,
        })
    }

    /// Drop retained events. Counters and sequence numbers are kept, so
    /// a later export cannot be mistaken for a complete history.
    pub fn clear(&mut self) {
        self.events.clear();
    }

    /// Zero the pushed/dropped counters (sequence numbers still advance).
    pub fn reset_counters(&mut self) {
        self.total_pushed = 0;
        self.dropped = 0;
    }

    /// Explicit export: Chrome Trace Event JSON, ingestible by Perfetto
    /// (and chrome://tracing). Complete events (`"ph":"X"`) with
    /// microsecond timestamps; attributes land in `args` under their
    /// OTel-style names. This is the only way data leaves the ring.
    pub fn export_chrome_json(&self) -> String {
        let mut out = String::with_capacity(64 + self.events.len() * 160);
        out.push_str("{\"traceEvents\":[");
        for (i, ev) in self.events.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"name\":");
            push_json_string(&mut out, &ev.name);
            out.push_str(",\"cat\":");
            push_json_string(&mut out, &ev.category);
            out.push_str(",\"ph\":\"X\",\"ts\":");
            out.push_str(&ev.ts_us.to_string());
            out.push_str(",\"dur\":");
            out.push_str(&ev.duration_us.to_string());
            out.push_str(",\"pid\":");
            out.push_str(&ev.pid.to_string());
            out.push_str(",\"tid\":");
            out.push_str(&ev.tid.to_string());
            out.push_str(",\"args\":{");
            for (j, (k, v)) in ev.attributes.iter().enumerate() {
                if j > 0 {
                    out.push(',');
                }
                push_json_string(&mut out, k);
                out.push(':');
                match v {
                    AttrValue::Str(s) => push_json_string(&mut out, s),
                    AttrValue::Int(n) => out.push_str(&n.to_string()),
                    AttrValue::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
                }
            }
            out.push_str("}}");
        }
        out.push_str("],\"displayTimeUnit\":\"us\"}");
        out
    }
}

/// Append `s` as a JSON string literal (with quotes), escaping the
/// mandatory characters and all control characters as `\u00XX`.
fn push_json_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

// ---------------------------------------------------------------------------
// Bridge: record a capability decision into the trace ring
// ---------------------------------------------------------------------------

/// Record one authorization decision as a trace event with OTel-style
/// attributes. `decision` is `"allow"` or `"deny"`; `reason` is a short
/// stable tag (e.g. `"ok"`, `"pid_mismatch"`, `"expired"`).
#[allow(clippy::too_many_arguments)]
pub fn record_capability_decision(
    ring: &mut TraceRing,
    ts_us: u64,
    duration_us: u64,
    pid: u32,
    tid: u32,
    operation: &str,
    grant_id: GrantId,
    resource: &str,
    scope: Scope,
    allowed: bool,
    reason: &str,
) -> Result<PushOutcome> {
    ring.push(
        ts_us,
        duration_us,
        pid,
        tid,
        operation,
        "rustytree.ipc",
        vec![
            (attr::PROCESS_PID.to_string(), AttrValue::Int(pid as i64)),
            (attr::THREAD_ID.to_string(), AttrValue::Int(tid as i64)),
            (attr::RPC_SYSTEM.to_string(), AttrValue::from("rustytree")),
            (attr::RPC_METHOD.to_string(), AttrValue::from(operation)),
            (
                attr::IPC_GRANT_ID.to_string(),
                AttrValue::Int(grant_id.0 as i64),
            ),
            (attr::IPC_RESOURCE.to_string(), AttrValue::from(resource)),
            (attr::IPC_SCOPE.to_string(), AttrValue::from(scope.names())),
            (
                attr::IPC_DECISION.to_string(),
                AttrValue::from(if allowed { "allow" } else { "deny" }),
            ),
            (attr::IPC_REASON.to_string(), AttrValue::from(reason)),
        ],
    )
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> CapabilityTable {
        CapabilityTable::new(8, 64).unwrap()
    }

    fn grant_rw(t: &mut CapabilityTable, pid: u32, now: u64) -> GrantView {
        t.grant(pid, "chan/echo", Scope::READ | Scope::WRITE, 1_000, now)
            .unwrap()
    }

    // -- Scope ------------------------------------------------------------

    #[test]
    fn scope_contains_union_intersection() {
        let s = Scope::READ | Scope::WRITE;
        assert!(s.contains(Scope::READ));
        assert!(s.contains(Scope::READ | Scope::WRITE));
        assert!(s.contains(Scope::NONE));
        assert!(!s.contains(Scope::ADMIN));
        assert_eq!(s & Scope::WRITE, Scope::WRITE);
        assert_eq!(s.union(Scope::ADMIN).bits(), 0b1_0011);
        assert_eq!(Scope::KNOWN.unknown_bits(), 0);
        assert_eq!(Scope::from_bits(1 << 9).unknown_bits(), 1 << 9);
    }

    #[test]
    fn scope_names_are_stable() {
        assert_eq!(Scope::NONE.names(), "none");
        assert_eq!(
            (Scope::READ | Scope::TRACE_WRITE).names(),
            "read,trace_write"
        );
        assert_eq!(Scope::from_bits(1 << 7).names(), "bit7");
    }

    // -- Grant validation ---------------------------------------------------

    #[test]
    fn grant_rejects_invalid_inputs() {
        let mut t = table();
        assert_eq!(t.grant(0, "r", Scope::READ, 10, 0), Err(Error::InvalidPid));
        assert_eq!(
            t.grant(1, "", Scope::READ, 10, 0),
            Err(Error::EmptyResource)
        );
        let long = "x".repeat(MAX_RESOURCE_BYTES + 1);
        assert!(matches!(
            t.grant(1, &long, Scope::READ, 10, 0),
            Err(Error::ResourceTooLong { .. })
        ));
        assert_eq!(
            t.grant(1, "a\nb", Scope::READ, 10, 0),
            Err(Error::ResourceHasControlChars)
        );
        assert_eq!(t.grant(1, "r", Scope::NONE, 10, 0), Err(Error::EmptyScope));
        assert_eq!(
            t.grant(1, "r", Scope::from_bits(1 << 12), 10, 0),
            Err(Error::UnknownScopeBits { bits: 1 << 12 })
        );
        assert_eq!(t.grant(1, "r", Scope::READ, 0, 0), Err(Error::ZeroTtl));
        assert_eq!(
            t.grant(1, "r", Scope::READ, 10, u64::MAX - 5),
            Err(Error::ExpiryOverflow)
        );
        assert!(t.is_empty(), "rejected grants must not be recorded");
        assert_eq!(t.latest_seq(), 0);
    }

    #[test]
    fn zero_capacities_rejected() {
        assert_eq!(CapabilityTable::new(0, 4).err(), Some(Error::ZeroCapacity));
        assert_eq!(CapabilityTable::new(4, 0).err(), Some(Error::ZeroCapacity));
        assert_eq!(TraceRing::new(0).err(), Some(Error::ZeroCapacity));
    }

    #[test]
    fn grant_ids_are_monotonic_and_never_reused() {
        let mut t = table();
        let a = grant_rw(&mut t, 10, 0);
        let b = grant_rw(&mut t, 10, 0);
        t.revoke(a.id, 1).unwrap();
        t.forget_terminal();
        let c = grant_rw(&mut t, 10, 2);
        assert!(a.id.0 < b.id.0 && b.id.0 < c.id.0);
        assert_eq!(t.get(a.id), None, "forgotten terminal grant is gone");
    }

    #[test]
    fn table_full_until_terminal_forgotten() {
        let mut t = CapabilityTable::new(2, 16).unwrap();
        let a = grant_rw(&mut t, 1, 0);
        let _b = grant_rw(&mut t, 1, 0);
        assert_eq!(
            t.grant(1, "r", Scope::READ, 10, 0),
            Err(Error::TableFull { capacity: 2 })
        );
        t.revoke(a.id, 1).unwrap();
        // Terminal grants still occupy lookup storage until forgotten.
        assert!(matches!(
            t.grant(1, "r", Scope::READ, 10, 1),
            Err(Error::TableFull { .. })
        ));
        assert_eq!(t.forget_terminal(), 1);
        assert!(t.grant(1, "r", Scope::READ, 10, 1).is_ok());
    }

    // -- Authorize ----------------------------------------------------------

    #[test]
    fn authorize_happy_path() {
        let mut t = table();
        let g = grant_rw(&mut t, 42, 100);
        let view = t.authorize(g.id, 42, Scope::READ, 200).unwrap();
        assert_eq!(view.pid, 42);
        assert_eq!(view.resource, "chan/echo");
        assert_eq!(view.issued_at_ms, 100);
        assert_eq!(view.expires_at_ms, 1_100);
        assert_eq!(view.state, GrantState::Live);
    }

    #[test]
    fn authorize_pid_mismatch_fails_closed() {
        let mut t = table();
        let g = grant_rw(&mut t, 42, 0);
        assert_eq!(
            t.authorize(g.id, 43, Scope::READ, 0),
            Err(Error::PidMismatch { id: g.id.0 })
        );
    }

    #[test]
    fn authorize_insufficient_scope() {
        let mut t = table();
        let g = grant_rw(&mut t, 42, 0);
        assert_eq!(
            t.authorize(g.id, 42, Scope::ADMIN, 0),
            Err(Error::InsufficientScope {
                granted: Scope::READ | Scope::WRITE,
                required: Scope::ADMIN,
            })
        );
        assert_eq!(
            t.authorize(g.id, 42, Scope::from_bits(1 << 20), 0),
            Err(Error::UnknownScopeBits { bits: 1 << 20 })
        );
    }

    #[test]
    fn authorize_unknown_grant() {
        let mut t = table();
        assert_eq!(
            t.authorize(GrantId(999), 1, Scope::READ, 0),
            Err(Error::UnknownGrant { id: 999 })
        );
    }

    #[test]
    fn ttl_expiry_boundary_is_exclusive() {
        let mut t = table();
        // Issued at 100, ttl 1000 -> live on [100, 1100), dead at 1100.
        let g = grant_rw(&mut t, 7, 100);
        assert!(t.authorize(g.id, 7, Scope::READ, 1_099).is_ok());
        assert_eq!(
            t.authorize(g.id, 7, Scope::READ, 1_100),
            Err(Error::Expired {
                id: g.id.0,
                expires_at_ms: 1_100
            })
        );
        // Still expired later, and the Expired delta was logged once.
        assert!(matches!(
            t.authorize(g.id, 7, Scope::READ, 5_000),
            Err(Error::Expired { .. })
        ));
        let mut cursor = t.open_cursor(CursorStart::Beginning);
        let page = t.read_delta(&mut cursor, 1 << 20, 5_000).unwrap();
        let kinds: Vec<DeltaKind> = page.entries.iter().map(|d| d.kind).collect();
        assert_eq!(kinds, vec![DeltaKind::Granted, DeltaKind::Expired]);
    }

    #[test]
    fn prune_expired_counts_and_is_idempotent() {
        let mut t = table();
        let _a = t.grant(1, "a", Scope::READ, 100, 0).unwrap();
        let _b = t.grant(1, "b", Scope::READ, 200, 0).unwrap();
        let c = t.grant(1, "c", Scope::READ, 300, 0).unwrap();
        assert_eq!(t.prune_expired(150), 1);
        assert_eq!(t.prune_expired(150), 0, "second prune is a no-op");
        assert_eq!(t.prune_expired(250), 1);
        assert_eq!(t.get(c.id).unwrap().state, GrantState::Live);
        assert_eq!(t.prune_expired(300), 1);
    }

    // -- Revoke / cancel ------------------------------------------------------

    #[test]
    fn revoke_blocks_authorize_and_logs_delta() {
        let mut t = table();
        let g = grant_rw(&mut t, 9, 0);
        let view = t.revoke(g.id, 10).unwrap();
        assert_eq!(view.state, GrantState::Revoked);
        assert_eq!(
            t.authorize(g.id, 9, Scope::READ, 11),
            Err(Error::Revoked { id: g.id.0 })
        );
        assert_eq!(
            t.revoke(g.id, 12),
            Err(Error::AlreadyTerminal { id: g.id.0 })
        );
    }

    #[test]
    fn cancel_requires_holder_pid() {
        let mut t = table();
        let g = grant_rw(&mut t, 9, 0);
        assert_eq!(
            t.cancel(g.id, 10, 1),
            Err(Error::PidMismatch { id: g.id.0 })
        );
        assert!(t.authorize(g.id, 9, Scope::READ, 2).is_ok());
        let view = t.cancel(g.id, 9, 3).unwrap();
        assert_eq!(view.state, GrantState::Cancelled);
        assert_eq!(
            t.authorize(g.id, 9, Scope::READ, 4),
            Err(Error::Cancelled { id: g.id.0 })
        );
        assert_eq!(
            t.cancel(g.id, 9, 5),
            Err(Error::AlreadyTerminal { id: g.id.0 })
        );
    }

    #[test]
    fn revoke_or_cancel_after_expiry_reports_expired() {
        let mut t = table();
        let a = t.grant(1, "a", Scope::READ, 100, 0).unwrap();
        let b = t.grant(1, "b", Scope::READ, 100, 0).unwrap();
        assert!(matches!(t.revoke(a.id, 100), Err(Error::Expired { .. })));
        assert!(matches!(t.cancel(b.id, 1, 100), Err(Error::Expired { .. })));
        assert_eq!(t.get(a.id).unwrap().state, GrantState::Expired);
        assert_eq!(t.get(b.id).unwrap().state, GrantState::Expired);
    }

    #[test]
    fn revoke_unknown_grant() {
        let mut t = table();
        assert_eq!(t.revoke(GrantId(5), 0), Err(Error::UnknownGrant { id: 5 }));
        assert_eq!(
            t.cancel(GrantId(5), 1, 0),
            Err(Error::UnknownGrant { id: 5 })
        );
    }

    // -- Delta cursors --------------------------------------------------------

    #[test]
    fn delta_cursor_beginning_latest_and_after() {
        let mut t = table();
        let a = grant_rw(&mut t, 1, 0);
        let _b = grant_rw(&mut t, 2, 0);
        t.revoke(a.id, 1).unwrap();

        let mut from_start = t.open_cursor(CursorStart::Beginning);
        let page = t.read_delta(&mut from_start, 1 << 20, 2).unwrap();
        assert_eq!(page.entries.len(), 3);
        assert_eq!(page.entries[0].kind, DeltaKind::Granted);
        assert_eq!(page.entries[2].kind, DeltaKind::Revoked);
        assert!(!page.has_more);
        assert_eq!(page.next_position, 3);
        assert!(page.bytes_used <= 1 << 20);

        // Caught-up cursor reads an empty page, not an error.
        let page = t.read_delta(&mut from_start, 1 << 20, 2).unwrap();
        assert!(page.entries.is_empty());
        assert_eq!(page.bytes_used, 0);
        assert!(!page.has_more);

        let mut latest = t.open_cursor(CursorStart::Latest);
        assert!(t
            .read_delta(&mut latest, 1 << 20, 2)
            .unwrap()
            .entries
            .is_empty());
        let _c = grant_rw(&mut t, 3, 3);
        let page = t.read_delta(&mut latest, 1 << 20, 3).unwrap();
        assert_eq!(page.entries.len(), 1);
        assert_eq!(page.entries[0].pid, 3);

        let mut after_one = t.open_cursor(CursorStart::After(1));
        let page = t.read_delta(&mut after_one, 1 << 20, 3).unwrap();
        assert_eq!(page.entries.len(), 3);
        assert_eq!(page.entries[0].seq, 2);
    }

    #[test]
    fn delta_read_pages_by_max_bytes() {
        let mut t = table();
        for pid in 1..=4 {
            grant_rw(&mut t, pid, 0);
        }
        // One delta's cost, measured from the log itself.
        let mut probe = t.open_cursor(CursorStart::Beginning);
        let all = t.read_delta(&mut probe, 1 << 20, 0).unwrap();
        let one = all.entries[0].encoded_len();
        assert_eq!(all.bytes_used, one * 4);

        let mut cursor = t.open_cursor(CursorStart::Beginning);
        let mut seen = Vec::new();
        loop {
            let page = t.read_delta(&mut cursor, one * 2, 0).unwrap();
            assert!(page.bytes_used <= one * 2);
            assert!(page.entries.len() <= 2);
            seen.extend(page.entries.iter().map(|d| d.seq));
            if !page.has_more {
                break;
            }
        }
        assert_eq!(seen, vec![1, 2, 3, 4]);
        assert_eq!(cursor.position(), 4);
    }

    #[test]
    fn delta_entry_too_large_does_not_advance() {
        let mut t = table();
        grant_rw(&mut t, 1, 0);
        let mut cursor = t.open_cursor(CursorStart::Beginning);
        let err = t.read_delta(&mut cursor, 8, 0).unwrap_err();
        assert!(matches!(err, Error::EntryTooLarge { max_bytes: 8, .. }));
        assert_eq!(cursor.position(), 0, "cursor must not skip the entry");
        // Retrying with a sufficient budget delivers the same entry.
        let page = t.read_delta(&mut cursor, 1 << 20, 0).unwrap();
        assert_eq!(page.entries.len(), 1);
        assert_eq!(t.read_delta(&mut cursor, 0, 0), Err(Error::ZeroMaxBytes));
    }

    #[test]
    fn delta_cursor_too_old_is_explicit_gap() {
        let mut t = CapabilityTable::new(64, 3).unwrap();
        let mut stale = t.open_cursor(CursorStart::Beginning);
        for pid in 1..=6 {
            grant_rw(&mut t, pid, 0);
        }
        // Only seq 4..=6 retained; cursor needs seq 1.
        assert_eq!(t.earliest_seq(), Some(4));
        assert_eq!(
            t.read_delta(&mut stale, 1 << 20, 0),
            Err(Error::CursorTooOld {
                position: 0,
                earliest_seq: 4
            })
        );
        // A cursor at the retention edge still works.
        let mut edge = t.open_cursor(CursorStart::After(3));
        let page = t.read_delta(&mut edge, 1 << 20, 0).unwrap();
        assert_eq!(page.entries.len(), 3);
        assert_eq!(page.entries[0].seq, 4);
    }

    #[test]
    fn delta_read_surfaces_lazy_expiry() {
        let mut t = table();
        let _g = t.grant(1, "short", Scope::READ, 50, 0).unwrap();
        let mut cursor = t.open_cursor(CursorStart::Latest);
        let page = t.read_delta(&mut cursor, 1 << 20, 60).unwrap();
        assert_eq!(page.entries.len(), 1);
        assert_eq!(page.entries[0].kind, DeltaKind::Expired);
        assert_eq!(page.entries[0].at_ms, 60);
    }

    #[test]
    fn cancel_cursor_blocks_reads_including_clones() {
        let mut t = table();
        grant_rw(&mut t, 1, 0);
        let mut cursor = t.open_cursor(CursorStart::Beginning);
        let mut clone = cursor.clone();
        assert!(!t.cursor_is_cancelled(&cursor));
        t.cancel_cursor(&cursor);
        t.cancel_cursor(&cursor); // idempotent
        assert!(t.cursor_is_cancelled(&clone));
        assert_eq!(
            t.read_delta(&mut cursor, 1 << 20, 0),
            Err(Error::CursorCancelled {
                cursor_id: cursor.id()
            })
        );
        assert!(matches!(
            t.read_delta(&mut clone, 1 << 20, 0),
            Err(Error::CursorCancelled { .. })
        ));
        // Other cursors are unaffected.
        let mut other = t.open_cursor(CursorStart::Beginning);
        assert_eq!(
            t.read_delta(&mut other, 1 << 20, 0).unwrap().entries.len(),
            1
        );
    }

    // -- Trace ring -----------------------------------------------------------

    fn push_simple(ring: &mut TraceRing, ts: u64, name: &str) -> PushOutcome {
        ring.push(ts, 5, 100, 101, name, "cat", Vec::new()).unwrap()
    }

    #[test]
    fn trace_ring_overwrites_oldest_and_counts_drops() {
        let mut ring = TraceRing::new(3).unwrap();
        for i in 0..5 {
            let out = push_simple(&mut ring, i * 10, &format!("ev{i}"));
            assert_eq!(out.seq, i + 1);
            assert_eq!(out.overwrote_oldest, i >= 3);
        }
        let stats = ring.stats();
        assert_eq!(stats.capacity, 3);
        assert_eq!(stats.len, 3);
        assert_eq!(stats.total_pushed, 5);
        assert_eq!(stats.dropped, 2);
        let names: Vec<&str> = ring.events().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["ev2", "ev3", "ev4"]);
    }

    #[test]
    fn trace_ring_capacity_one() {
        let mut ring = TraceRing::new(1).unwrap();
        push_simple(&mut ring, 0, "first");
        let out = push_simple(&mut ring, 1, "second");
        assert!(out.overwrote_oldest);
        assert_eq!(ring.len(), 1);
        assert_eq!(ring.events().next().unwrap().name, "second");
        assert_eq!(ring.stats().dropped, 1);
    }

    #[test]
    fn trace_push_validation() {
        let mut ring = TraceRing::new(4).unwrap();
        assert_eq!(
            ring.push(0, 0, 1, 1, "", "cat", Vec::new()),
            Err(Error::InvalidEventName)
        );
        assert_eq!(
            ring.push(0, 0, 1, 1, "a\nb", "cat", Vec::new()),
            Err(Error::InvalidEventName)
        );
        assert_eq!(
            ring.push(0, 0, 1, 1, "ok", "", Vec::new()),
            Err(Error::InvalidCategory)
        );
        let many: Vec<(String, AttrValue)> = (0..=MAX_ATTRIBUTES)
            .map(|i| (format!("a{i}"), AttrValue::Int(i as i64)))
            .collect();
        assert!(matches!(
            ring.push(0, 0, 1, 1, "ok", "cat", many),
            Err(Error::TooManyAttributes { .. })
        ));
        assert_eq!(
            ring.push(
                0,
                0,
                1,
                1,
                "ok",
                "cat",
                vec![
                    ("a.b".to_string(), AttrValue::Int(1)),
                    ("a.b".to_string(), AttrValue::Int(2)),
                ],
            ),
            Err(Error::DuplicateAttribute {
                name: "a.b".to_string()
            })
        );
        assert!(ring.is_empty(), "rejected pushes record nothing");
        assert_eq!(ring.stats().total_pushed, 0);
    }

    #[test]
    fn attribute_name_validation() {
        for good in [
            "process.pid",
            "rpc.method",
            "a",
            "a1.b_2.c",
            attr::IPC_GRANT_ID,
        ] {
            assert!(is_valid_attribute_name(good), "{good} should be valid");
        }
        for bad in [
            "",
            ".a",
            "a.",
            "a..b",
            "Process.pid",
            "a-b",
            "a b",
            "1abc",
            "a/b",
        ] {
            assert!(!is_valid_attribute_name(bad), "{bad:?} should be invalid");
        }
        let mut ring = TraceRing::new(2).unwrap();
        assert!(matches!(
            ring.push(
                0,
                0,
                1,
                1,
                "ok",
                "cat",
                vec![("Bad Name".to_string(), AttrValue::Int(1))],
            ),
            Err(Error::InvalidAttributeName { .. })
        ));
    }

    #[test]
    fn attributes_sorted_on_push() {
        let mut ring = TraceRing::new(2).unwrap();
        ring.push(
            0,
            0,
            1,
            1,
            "ev",
            "cat",
            vec![
                ("z.last".to_string(), AttrValue::Int(1)),
                ("a.first".to_string(), AttrValue::Int(2)),
            ],
        )
        .unwrap();
        let keys: Vec<&str> = ring
            .events()
            .next()
            .unwrap()
            .attributes
            .iter()
            .map(|(k, _)| k.as_str())
            .collect();
        assert_eq!(keys, vec!["a.first", "z.last"]);
    }

    #[test]
    fn export_empty_ring() {
        let ring = TraceRing::new(4).unwrap();
        assert_eq!(
            ring.export_chrome_json(),
            "{\"traceEvents\":[],\"displayTimeUnit\":\"us\"}"
        );
    }

    #[test]
    fn export_chrome_json_shape_and_types() {
        let mut ring = TraceRing::new(4).unwrap();
        ring.push(
            1_500,
            250,
            42,
            43,
            "ipc.call",
            "rustytree.ipc",
            vec![
                (attr::PROCESS_PID.to_string(), AttrValue::Int(42)),
                (attr::IPC_DECISION.to_string(), AttrValue::from("allow")),
                ("cache.hit".to_string(), AttrValue::Bool(true)),
            ],
        )
        .unwrap();
        let json = ring.export_chrome_json();
        assert!(json.starts_with("{\"traceEvents\":[{"));
        assert!(json.contains("\"name\":\"ipc.call\""));
        assert!(json.contains("\"cat\":\"rustytree.ipc\""));
        assert!(json.contains("\"ph\":\"X\""));
        assert!(json.contains("\"ts\":1500"));
        assert!(json.contains("\"dur\":250"));
        assert!(json.contains("\"pid\":42"));
        assert!(json.contains("\"tid\":43"));
        assert!(json.contains("\"process.pid\":42"));
        assert!(json.contains("\"rustytree.ipc.decision\":\"allow\""));
        assert!(json.contains("\"cache.hit\":true"));
        assert!(json.ends_with("\"displayTimeUnit\":\"us\"}"));
    }

    #[test]
    fn export_escapes_json_strings() {
        let mut ring = TraceRing::new(4).unwrap();
        ring.push(
            0,
            0,
            1,
            1,
            "quote\"back\\slash",
            "cat",
            vec![(
                "note.text".to_string(),
                AttrValue::from("line1\nline2\ttab\u{01}ctl"),
            )],
        )
        .unwrap();
        let json = ring.export_chrome_json();
        assert!(json.contains("quote\\\"back\\\\slash"), "{json}");
        assert!(json.contains("line1\\nline2\\ttab\\u0001ctl"), "{json}");
        assert!(!json.contains('\u{01}'), "raw control char leaked: {json}");
    }

    #[test]
    fn clear_keeps_counters_and_sequence() {
        let mut ring = TraceRing::new(2).unwrap();
        push_simple(&mut ring, 0, "a");
        push_simple(&mut ring, 1, "b");
        push_simple(&mut ring, 2, "c"); // overwrites a
        ring.clear();
        assert!(ring.is_empty());
        let stats = ring.stats();
        assert_eq!(stats.total_pushed, 3);
        assert_eq!(stats.dropped, 1);
        let out = push_simple(&mut ring, 3, "d");
        assert_eq!(out.seq, 4, "sequence does not restart after clear");
        ring.reset_counters();
        assert_eq!(ring.stats().total_pushed, 0);
        assert_eq!(ring.stats().dropped, 0);
        assert_eq!(ring.len(), 1, "reset_counters does not drop events");
    }

    #[test]
    fn record_capability_decision_attributes() {
        let mut ring = TraceRing::new(4).unwrap();
        record_capability_decision(
            &mut ring,
            10_000,
            30,
            777,
            778,
            "authorize",
            GrantId(12),
            "chan/echo",
            Scope::READ | Scope::WRITE,
            false,
            "pid_mismatch",
        )
        .unwrap();
        let json = ring.export_chrome_json();
        assert!(json.contains("\"name\":\"authorize\""));
        assert!(json.contains("\"rpc.system\":\"rustytree\""));
        assert!(json.contains("\"rpc.method\":\"authorize\""));
        assert!(json.contains("\"rustytree.ipc.grant_id\":12"));
        assert!(json.contains("\"rustytree.ipc.resource\":\"chan/echo\""));
        assert!(json.contains("\"rustytree.ipc.scope\":\"read,write\""));
        assert!(json.contains("\"rustytree.ipc.decision\":\"deny\""));
        assert!(json.contains("\"rustytree.ipc.reason\":\"pid_mismatch\""));
        assert!(json.contains("\"process.pid\":777"));
        assert!(json.contains("\"thread.id\":778"));
    }

    // -- End-to-end -----------------------------------------------------------

    #[test]
    fn five_cycle_grant_authorize_trace_delta_revoke() {
        let mut t = CapabilityTable::new(16, 128).unwrap();
        let mut ring = TraceRing::new(64).unwrap();
        let mut cursor = t.open_cursor(CursorStart::Beginning);

        for cycle in 0..5u64 {
            let pid = 1_000 + cycle as u32;
            let now_ms = cycle * 10_000;
            let g = t
                .grant(pid, "chan/echo", Scope::READ | Scope::WRITE, 5_000, now_ms)
                .unwrap();

            // Allow path, traced.
            let ok = t.authorize(g.id, pid, Scope::READ, now_ms + 1);
            assert!(ok.is_ok(), "cycle {cycle} authorize should pass");
            record_capability_decision(
                &mut ring,
                now_ms * 1_000,
                12,
                pid,
                pid + 1,
                "authorize",
                g.id,
                "chan/echo",
                Scope::READ,
                true,
                "ok",
            )
            .unwrap();

            // Deny path (wrong pid), traced.
            let denied = t.authorize(g.id, pid + 9_999, Scope::READ, now_ms + 2);
            assert_eq!(denied, Err(Error::PidMismatch { id: g.id.0 }));
            record_capability_decision(
                &mut ring,
                now_ms * 1_000 + 500,
                9,
                pid + 9_999,
                pid + 1,
                "authorize",
                g.id,
                "chan/echo",
                Scope::READ,
                false,
                "pid_mismatch",
            )
            .unwrap();

            // Delta read sees this cycle's grant, paged by a tight budget.
            let page = t.read_delta(&mut cursor, 1 << 20, now_ms + 3).unwrap();
            assert_eq!(page.entries.len(), 1, "cycle {cycle} grant delta");
            assert_eq!(page.entries[0].kind, DeltaKind::Granted);
            assert_eq!(page.entries[0].grant_id, g.id);

            // Revoke, then the revoke delta arrives on the same cursor.
            t.revoke(g.id, now_ms + 4).unwrap();
            assert_eq!(
                t.authorize(g.id, pid, Scope::READ, now_ms + 5),
                Err(Error::Revoked { id: g.id.0 })
            );
            let page = t.read_delta(&mut cursor, 1 << 20, now_ms + 5).unwrap();
            assert_eq!(page.entries.len(), 1, "cycle {cycle} revoke delta");
            assert_eq!(page.entries[0].kind, DeltaKind::Revoked);
        }

        // 5 cycles x (grant + revoke) deltas, all consumed.
        assert_eq!(cursor.position(), 10);
        assert_eq!(t.latest_seq(), 10);
        // 5 cycles x (allow + deny) trace events, none dropped.
        let stats = ring.stats();
        assert_eq!(stats.total_pushed, 10);
        assert_eq!(stats.dropped, 0);
        assert_eq!(stats.len, 10);
        let json = ring.export_chrome_json();
        assert_eq!(json.matches("\"ph\":\"X\"").count(), 10);
        assert_eq!(
            json.matches("\"rustytree.ipc.decision\":\"allow\"").count(),
            5
        );
        assert_eq!(
            json.matches("\"rustytree.ipc.decision\":\"deny\"").count(),
            5
        );
    }

    #[test]
    fn five_cycle_expiry_and_ring_wrap() {
        // Small ring (4) across 5 cycles forces exactly one overwrite;
        // each cycle's grant dies by TTL, not revoke.
        let mut t = CapabilityTable::new(16, 128).unwrap();
        let mut ring = TraceRing::new(4).unwrap();
        for cycle in 0..5u64 {
            let now_ms = cycle * 1_000;
            let g = t
                .grant(55, "chan/ttl", Scope::TRACE_READ, 100, now_ms)
                .unwrap();
            assert!(t
                .authorize(g.id, 55, Scope::TRACE_READ, now_ms + 99)
                .is_ok());
            assert!(matches!(
                t.authorize(g.id, 55, Scope::TRACE_READ, now_ms + 100),
                Err(Error::Expired { .. })
            ));
            push_simple(&mut ring, now_ms * 1_000, &format!("cycle{cycle}"));
        }
        assert_eq!(ring.stats().dropped, 1);
        assert_eq!(ring.stats().len, 4);
        let names: Vec<&str> = ring.events().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["cycle1", "cycle2", "cycle3", "cycle4"]);
        // 5 grants + 5 expiries in the delta log.
        let mut cursor = t.open_cursor(CursorStart::Beginning);
        let page = t.read_delta(&mut cursor, 1 << 20, 10_000).unwrap();
        assert_eq!(page.entries.len(), 10);
        assert_eq!(
            page.entries
                .iter()
                .filter(|d| d.kind == DeltaKind::Expired)
                .count(),
            5
        );
    }
}
