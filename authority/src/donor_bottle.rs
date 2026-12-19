//! Capability "bottle" profiles, original and std-only, not yet wired
//! into `lib.rs`: [`CapabilitySet`] grant/deny (deny wins, default-deny,
//! forks only attenuate), [`OverlayMap`] copy-on-write tenant map (shared
//! `Arc` base, private write overlay), [`Jail`] launcher path allowlist
//! (lexical Unix/`C:\` normalization; no symlink resolution — canonicalize
//! first if that matters), and [`Lockfile`] pin compare (digest change
//! under an unchanged version is reported as tampering).
//! [`BottleProfile`] bundles the four as the fork/check-launch surface.

#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BottleError {
    EmptyName,
    CapabilityDenied(Capability),
    PathInvalid(String),
    PathOutsideJail(String),
    PathDenied(String),
    LockParse { line: usize, message: String },
    PinMismatch(String),
}

impl fmt::Display for BottleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BottleError::EmptyName => write!(f, "empty name"),
            BottleError::CapabilityDenied(c) => write!(f, "capability denied: {c:?}"),
            BottleError::PathInvalid(p) => write!(f, "invalid path: {p}"),
            BottleError::PathOutsideJail(p) => write!(f, "path outside jail: {p}"),
            BottleError::PathDenied(p) => write!(f, "path denied by jail rule: {p}"),
            BottleError::LockParse { line, message } => {
                write!(f, "lockfile line {line}: {message}")
            }
            BottleError::PinMismatch(m) => write!(f, "pin mismatch: {m}"),
        }
    }
}
impl std::error::Error for BottleError {}

type Result<T> = std::result::Result<T, BottleError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Capability {
    FilesystemRead,
    FilesystemWrite,
    RegistryRead,
    RegistryWrite,
    NetworkOutbound,
    NetworkListen,
    ProcessSpawn,
    DriverLoad,
    DeviceAccess,
    Clipboard,
    Audio,
    Gpu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Granted,
    /// Explicitly denied; beats any grant.
    Denied,
    /// Neither granted nor denied. Treated as denied by `allows`.
    DefaultDeny,
}

/// Grant/deny sets. Invariant: a capability is never in both sets; the
/// last of `grant`/`deny` wins at edit time, and `deny` wins whenever two
/// sets are combined (attenuation, merge).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CapabilitySet {
    granted: BTreeSet<Capability>,
    denied: BTreeSet<Capability>,
}

impl CapabilitySet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn grant(&mut self, cap: Capability) -> &mut Self {
        self.denied.remove(&cap);
        self.granted.insert(cap);
        self
    }

    pub fn deny(&mut self, cap: Capability) -> &mut Self {
        self.granted.remove(&cap);
        self.denied.insert(cap);
        self
    }

    /// Back to default-deny (neither granted nor explicitly denied).
    pub fn revoke(&mut self, cap: Capability) -> &mut Self {
        self.granted.remove(&cap);
        self.denied.remove(&cap);
        self
    }

    pub fn decision(&self, cap: Capability) -> Decision {
        if self.denied.contains(&cap) {
            Decision::Denied
        } else if self.granted.contains(&cap) {
            Decision::Granted
        } else {
            Decision::DefaultDeny
        }
    }

    pub fn allows(&self, cap: Capability) -> bool {
        self.decision(cap) == Decision::Granted
    }

    pub fn require(&self, cap: Capability) -> Result<()> {
        if self.allows(cap) {
            Ok(())
        } else {
            Err(BottleError::CapabilityDenied(cap))
        }
    }

    pub fn granted(&self) -> impl Iterator<Item = Capability> + '_ { self.granted.iter().copied() }
    pub fn denied(&self) -> impl Iterator<Item = Capability> + '_ { self.denied.iter().copied() }

    /// Narrow `requested` to what `self` permits. This is the fork rule:
    /// a tenant asking for more than its parent holds silently gets only
    /// the intersection, and every deny from either side survives.
    pub fn attenuated(&self, requested: &CapabilitySet) -> CapabilitySet {
        let denied: BTreeSet<_> = self.denied.union(&requested.denied).copied().collect();
        let granted = requested
            .granted
            .intersection(&self.granted)
            .copied()
            .filter(|c| !denied.contains(c))
            .collect();
        CapabilitySet { granted, denied }
    }

    /// True when every grant here is also granted by `other` (no widening).
    pub fn is_attenuation_of(&self, other: &CapabilitySet) -> bool {
        self.granted.iter().all(|c| other.allows(*c))
    }
}

/// Snapshot map with a shared immutable base and a private write overlay.
///
/// `fork` is O(overlay), not O(base): the base `Arc` is shared and only
/// the overlay (this tenant's own writes, plus tombstones) is copied.
/// After forking, parent and child writes are fully isolated; neither
/// sees the other's later edits. `commit` folds the overlay into a fresh
/// base for this map only.
#[derive(Debug, Clone)]
pub struct OverlayMap<K, V> {
    base: Arc<BTreeMap<K, V>>,
    overlay: BTreeMap<K, Option<V>>, // None = tombstone (deleted)
}

impl<K: Ord + Clone, V: Clone> OverlayMap<K, V> {
    pub fn new() -> Self {
        OverlayMap {
            base: Arc::new(BTreeMap::new()),
            overlay: BTreeMap::new(),
        }
    }

    pub fn from_base(base: BTreeMap<K, V>) -> Self {
        OverlayMap {
            base: Arc::new(base),
            overlay: BTreeMap::new(),
        }
    }

    /// Tenant fork: shared base, copied overlay, isolated future writes.
    pub fn fork(&self) -> Self {
        OverlayMap {
            base: Arc::clone(&self.base),
            overlay: self.overlay.clone(),
        }
    }

    /// Proof of sharing (tests/diagnostics): same base allocation.
    pub fn shares_base_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.base, &other.base)
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        match self.overlay.get(key) {
            Some(entry) => entry.as_ref(),
            None => self.base.get(key),
        }
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.get(key).is_some()
    }

    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        let old = self.get(&key).cloned();
        self.overlay.insert(key, Some(value));
        old
    }

    pub fn remove(&mut self, key: &K) -> Option<V> {
        let old = self.get(key).cloned()?;
        if self.base.contains_key(key) {
            self.overlay.insert(key.clone(), None); // tombstone hides base
        } else {
            self.overlay.remove(key); // was overlay-only; just forget it
        }
        Some(old)
    }

    pub fn is_dirty(&self) -> bool {
        !self.overlay.is_empty()
    }

    /// Keys this tenant has written or deleted relative to the base.
    pub fn dirty_keys(&self) -> impl Iterator<Item = &K> {
        self.overlay.keys()
    }

    /// Effective length (base minus tombstones plus overlay-only keys).
    pub fn len(&self) -> usize {
        let mut n = self.base.len();
        for (k, v) in &self.overlay {
            match (self.base.contains_key(k), v) {
                (true, None) => n -= 1,
                (false, Some(_)) => n += 1,
                _ => {}
            }
        }
        n
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Materialize the effective view.
    pub fn flatten(&self) -> BTreeMap<K, V> {
        let mut out = (*self.base).clone();
        for (k, v) in &self.overlay {
            match v {
                Some(value) => {
                    out.insert(k.clone(), value.clone());
                }
                None => {
                    out.remove(k);
                }
            }
        }
        out
    }

    /// Fold the overlay into a new base owned by this map alone.
    /// Forks made earlier keep the old shared base and are unaffected.
    pub fn commit(&mut self) {
        self.base = Arc::new(self.flatten());
        self.overlay.clear();
    }

    /// Drop all uncommitted writes, back to the base snapshot.
    pub fn revert(&mut self) {
        self.overlay.clear();
    }
}

impl<K: Ord + Clone, V: Clone> Default for OverlayMap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct NormalizedPath {
    /// "/" for Unix, "c:/" style for a Windows drive. Never relative.
    prefix: String,
    components: Vec<String>,
    windows: bool,
}

impl NormalizedPath {
    fn render(&self) -> String { format!("{}{}", self.prefix, self.components.join("/")) }

    fn is_under(&self, root: &NormalizedPath) -> bool {
        self.windows == root.windows
            && self.prefix == root.prefix
            && self.components.len() >= root.components.len()
            && self.components[..root.components.len()] == root.components[..]
    }
}

/// Lexically normalize an absolute Unix or Windows-drive path.
/// Returns `None` for empty/relative/drive-relative input. `..` pops one
/// component (staying at the root, as in POSIX); the jail check on the
/// result is what rejects escapes, e.g. `/allowed/../etc` -> `/etc`.
fn normalize_path(input: &str) -> Option<NormalizedPath> {
    let text = input.trim().replace('\\', "/");
    if text.is_empty() {
        return None;
    }
    let bytes = text.as_bytes();
    let (prefix, rest, windows) =
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            // "c:foo" is drive-relative and ambiguous: reject it.
            if bytes.len() > 2 && bytes[2] != b'/' {
                return None;
            }
            (
                format!("{}:/", (bytes[0] as char).to_ascii_lowercase()),
                &text[2..],
                true,
            )
        } else if text.starts_with('/') {
            ("/".to_string(), text.as_str(), false)
        } else {
            return None; // relative paths never pass a launcher jail
        };

    let mut components: Vec<String> = Vec::new();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                components.pop();
            }
            _ => components.push(if windows {
                part.to_ascii_lowercase() // Windows paths are case-insensitive
            } else {
                part.to_string()
            }),
        }
    }
    Some(NormalizedPath {
        prefix,
        components,
        windows,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JailDecision {
    /// Under this allowlisted root (rendered, normalized).
    Allowed { root: String },
    /// Matched an explicit deny rule; deny beats allow.
    DeniedByRule { rule: String },
    OutsideAllowlist,
    Invalid,
}

/// Path allowlist for launching: allowed roots plus deny rules inside
/// them (e.g. allow `C:\Games`, deny `C:\Games\..\Windows` after
/// normalization, or deny a writable subdir of an allowed root).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Jail {
    allowed: Vec<NormalizedPath>,
    denied: Vec<NormalizedPath>,
}

impl Jail {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn allow_root(&mut self, path: &str) -> Result<&mut Self> {
        let norm = normalize_path(path)
            .ok_or_else(|| BottleError::PathInvalid(path.to_string()))?;
        if !self.allowed.contains(&norm) {
            self.allowed.push(norm);
        }
        Ok(self)
    }

    pub fn deny_path(&mut self, path: &str) -> Result<&mut Self> {
        let norm = normalize_path(path)
            .ok_or_else(|| BottleError::PathInvalid(path.to_string()))?;
        if !self.denied.contains(&norm) {
            self.denied.push(norm);
        }
        Ok(self)
    }

    pub fn check(&self, path: &str) -> JailDecision {
        let Some(candidate) = normalize_path(path) else {
            return JailDecision::Invalid;
        };
        if let Some(rule) = self.denied.iter().find(|r| candidate.is_under(r)) {
            return JailDecision::DeniedByRule {
                rule: rule.render(),
            };
        }
        match self.allowed.iter().find(|r| candidate.is_under(r)) {
            Some(root) => JailDecision::Allowed {
                root: root.render(),
            },
            None => JailDecision::OutsideAllowlist,
        }
    }

    pub fn is_allowed(&self, path: &str) -> bool { matches!(self.check(path), JailDecision::Allowed { .. }) }

    pub fn require(&self, path: &str) -> Result<()> {
        match self.check(path) {
            JailDecision::Allowed { .. } => Ok(()),
            JailDecision::DeniedByRule { .. } => {
                Err(BottleError::PathDenied(path.to_string()))
            }
            JailDecision::OutsideAllowlist => {
                Err(BottleError::PathOutsideJail(path.to_string()))
            }
            JailDecision::Invalid => Err(BottleError::PathInvalid(path.to_string())),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    pub name: String,
    pub version: String,
    /// Lowercase hex digest, 32..=128 chars.
    pub digest: String,
    pub source: Option<String>,
}

impl Pin {
    pub fn new(
        name: &str,
        version: &str,
        digest: &str,
        source: Option<&str>,
    ) -> Result<Self> {
        let bad = |m: &str| BottleError::LockParse {
            line: 0,
            message: m.to_string(),
        };
        if name.is_empty() || name.chars().any(|c| c.is_whitespace() || "@#".contains(c)) {
            return Err(bad("invalid pin name"));
        }
        if version.is_empty() || version.chars().any(char::is_whitespace) {
            return Err(bad("invalid pin version"));
        }
        let digest = digest.to_ascii_lowercase();
        if !(32..=128).contains(&digest.len())
            || !digest.chars().all(|c| c.is_ascii_hexdigit())
        {
            return Err(bad("digest must be 32..=128 hex chars"));
        }
        Ok(Pin {
            name: name.to_string(),
            version: version.to_string(),
            digest,
            source: source.map(str::to_string),
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lockfile {
    pins: BTreeMap<String, Pin>,
}

/// Structured difference between the locked set (`self`) and a candidate.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LockDiff {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    /// (name, locked version, candidate version)
    pub version_changed: Vec<(String, String, String)>,
    /// (name, locked digest, candidate digest)
    pub digest_changed: Vec<(String, String, String)>,
    /// Digest changed while the version stayed put: not an upgrade.
    pub tampered: Vec<String>,
    pub source_changed: Vec<String>,
}

impl LockDiff {
    pub fn is_clean(&self) -> bool {
        self.added.is_empty()
            && self.removed.is_empty()
            && self.version_changed.is_empty()
            && self.digest_changed.is_empty()
            && self.source_changed.is_empty()
    }

    pub fn change_count(&self) -> usize {
        self.added.len()
            + self.removed.len()
            + self.version_changed.len()
            + self.digest_changed.len()
            + self.source_changed.len()
    }
}

impl Lockfile {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, pin: Pin) -> Option<Pin> {
        self.pins.insert(pin.name.clone(), pin)
    }

    pub fn get(&self, name: &str) -> Option<&Pin> {
        self.pins.get(name)
    }

    pub fn len(&self) -> usize { self.pins.len() }
    pub fn is_empty(&self) -> bool { self.pins.is_empty() }

    /// Parse `name version digest [source]` lines; `#` comments and
    /// blank lines are ignored. Duplicate names are an error, never a
    /// silent overwrite — a lockfile that disagrees with itself is broken.
    pub fn parse(text: &str) -> Result<Self> {
        let mut lock = Lockfile::new();
        for (index, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let fields: Vec<&str> = line.split_whitespace().collect();
            if !(3..=4).contains(&fields.len()) {
                return Err(BottleError::LockParse {
                    line: index + 1,
                    message: format!("expected 3 or 4 fields, got {}", fields.len()),
                });
            }
            let pin = Pin::new(fields[0], fields[1], fields[2], fields.get(3).copied())
                .map_err(|e| match e {
                    BottleError::LockParse { message, .. } => BottleError::LockParse {
                        line: index + 1,
                        message,
                    },
                    other => other,
                })?;
            if lock.pins.contains_key(&pin.name) {
                return Err(BottleError::LockParse {
                    line: index + 1,
                    message: format!("duplicate pin: {}", pin.name),
                });
            }
            lock.insert(pin);
        }
        Ok(lock)
    }

    /// Canonical text form, sorted by name; `parse(to_text())` round-trips.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for pin in self.pins.values() {
            out.push_str(&format!("{} {} {}", pin.name, pin.version, pin.digest));
            if let Some(source) = &pin.source {
                out.push(' ');
                out.push_str(source);
            }
            out.push('\n');
        }
        out
    }

    /// Compare this lockfile against a candidate set of pins.
    pub fn compare(&self, candidate: &Lockfile) -> LockDiff {
        let mut diff = LockDiff::default();
        for (name, pin) in &candidate.pins {
            match self.pins.get(name) {
                None => diff.added.push(name.clone()),
                Some(locked) => {
                    if locked.version != pin.version {
                        diff.version_changed.push((
                            name.clone(),
                            locked.version.clone(),
                            pin.version.clone(),
                        ));
                    }
                    if locked.digest != pin.digest {
                        diff.digest_changed.push((
                            name.clone(),
                            locked.digest.clone(),
                            pin.digest.clone(),
                        ));
                        if locked.version == pin.version {
                            diff.tampered.push(name.clone());
                        }
                    }
                    if locked.source != pin.source {
                        diff.source_changed.push(name.clone());
                    }
                }
            }
        }
        for name in self.pins.keys() {
            if !candidate.pins.contains_key(name) {
                diff.removed.push(name.clone());
            }
        }
        diff
    }

    /// Exact-match check for one component about to be used.
    pub fn verify_pin(&self, candidate: &Pin) -> Result<()> {
        match self.pins.get(&candidate.name) {
            None => Err(BottleError::PinMismatch(format!(
                "{} is not pinned",
                candidate.name
            ))),
            Some(locked) if locked == candidate => Ok(()),
            Some(locked) => Err(BottleError::PinMismatch(format!(
                "{}: locked {} {} vs candidate {} {}",
                candidate.name, locked.version, locked.digest,
                candidate.version, candidate.digest
            ))),
        }
    }
}

/// One tenant's bottle: capabilities, launcher jail, pinned components,
/// and a copy-on-write settings/environment overlay.
#[derive(Debug, Clone)]
pub struct BottleProfile {
    pub name: String,
    pub caps: CapabilitySet,
    pub jail: Jail,
    pub lock: Lockfile,
    pub settings: OverlayMap<String, String>,
}

impl BottleProfile {
    pub fn new(name: &str) -> Result<Self> {
        if name.trim().is_empty() {
            return Err(BottleError::EmptyName);
        }
        Ok(BottleProfile {
            name: name.to_string(),
            caps: CapabilitySet::new(),
            jail: Jail::new(),
            lock: Lockfile::new(),
            settings: OverlayMap::new(),
        })
    }

    /// Fork a tenant: capabilities attenuated to the request ∩ parent,
    /// jail and lockfile inherited as copies (later parent edits do not
    /// widen a live tenant), settings forked copy-on-write.
    pub fn fork_tenant(&self, name: &str, requested: &CapabilitySet) -> Result<Self> {
        if name.trim().is_empty() {
            return Err(BottleError::EmptyName);
        }
        Ok(BottleProfile {
            name: name.to_string(),
            caps: self.caps.attenuated(requested),
            jail: self.jail.clone(),
            lock: self.lock.clone(),
            settings: self.settings.fork(),
        })
    }

    /// The launcher gate: spawn capability *and* a jailed path, both.
    pub fn check_launch(&self, path: &str) -> Result<()> {
        self.caps.require(Capability::ProcessSpawn)?;
        self.jail.require(path)
    }

    pub fn check_capability(&self, cap: Capability) -> Result<()> { self.caps.require(cap) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const D1: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const D2: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn caps(list: &[Capability]) -> CapabilitySet {
        let mut set = CapabilitySet::new();
        for cap in list {
            set.grant(*cap);
        }
        set
    }

    #[test]
    fn default_deny_and_grant_deny_precedence() {
        let mut set = CapabilitySet::new();
        assert_eq!(set.decision(Capability::Gpu), Decision::DefaultDeny);
        assert!(!set.allows(Capability::Gpu));
        set.grant(Capability::Gpu);
        assert!(set.allows(Capability::Gpu));
        set.deny(Capability::Gpu);
        assert_eq!(set.decision(Capability::Gpu), Decision::Denied);
        set.revoke(Capability::Gpu);
        assert_eq!(set.decision(Capability::Gpu), Decision::DefaultDeny);
        assert!(set.require(Capability::Gpu).is_err());
    }

    #[test]
    fn attenuation_never_widens() {
        let mut parent = caps(&[Capability::FilesystemRead, Capability::Gpu]);
        parent.deny(Capability::NetworkOutbound);
        let mut requested = caps(&[
            Capability::FilesystemRead,
            Capability::NetworkOutbound,
            Capability::DriverLoad,
        ]);
        requested.deny(Capability::Gpu);
        let child = parent.attenuated(&requested);
        assert!(child.allows(Capability::FilesystemRead));
        assert!(!child.allows(Capability::NetworkOutbound)); // parent deny
        assert!(!child.allows(Capability::DriverLoad)); // never granted
        assert!(!child.allows(Capability::Gpu)); // requested deny survives
        assert!(child.is_attenuation_of(&parent));
    }

    #[test]
    fn overlay_fork_is_isolated_and_shares_base() {
        let mut parent = OverlayMap::from_base(BTreeMap::from([
            ("a".to_string(), "1".to_string()),
            ("b".to_string(), "2".to_string()),
        ]));
        parent.insert("c".into(), "3".into());
        let mut child = parent.fork();
        assert!(parent.shares_base_with(&child));
        assert_eq!(child.get(&"c".into()).map(String::as_str), Some("3"));

        child.insert("a".into(), "child".into());
        child.remove(&"b".into());
        parent.insert("a".into(), "parent".into());
        parent.insert("d".into(), "4".into());

        assert_eq!(parent.get(&"a".into()).map(String::as_str), Some("parent"));
        assert_eq!(child.get(&"a".into()).map(String::as_str), Some("child"));
        assert_eq!(child.get(&"b".into()), None); // tombstone
        assert_eq!(parent.get(&"b".into()).map(String::as_str), Some("2"));
        assert_eq!(child.get(&"d".into()), None); // no leak from parent
        assert_eq!(child.len(), 2); // a, c
        assert_eq!(parent.len(), 4); // a, b, c, d
    }

    #[test]
    fn overlay_commit_and_revert() {
        let mut map = OverlayMap::from_base(BTreeMap::from([("x", 1)]));
        let fork_before = map.fork();
        map.insert("y", 2);
        map.commit();
        assert!(!map.is_dirty());
        assert_eq!(map.flatten(), BTreeMap::from([("x", 1), ("y", 2)]));
        assert_eq!(fork_before.get(&"y"), None); // old fork keeps old base
        map.insert("x", 99);
        map.revert();
        assert_eq!(map.get(&"x"), Some(&1));
        // Removing an overlay-only key leaves no tombstone behind.
        map.insert("z", 3);
        assert_eq!(map.remove(&"z"), Some(3));
        assert!(!map.is_dirty());
    }

    #[test]
    fn jail_allows_under_root_and_blocks_escape() {
        let mut jail = Jail::new();
        jail.allow_root("/srv/games").unwrap();
        assert!(jail.is_allowed("/srv/games/title/game.exe"));
        assert!(jail.is_allowed("/srv/games/./title/../title/game.exe"));
        assert!(!jail.is_allowed("/srv/games/../etc/passwd"));
        assert!(!jail.is_allowed("/srv/games2/game.exe")); // prefix != component
        assert!(!jail.is_allowed("srv/games/game.exe")); // relative
        assert!(!jail.is_allowed(""));
        assert_eq!(jail.check("/etc/passwd"), JailDecision::OutsideAllowlist);
    }

    #[test]
    fn jail_windows_paths_case_insensitive_and_deny_wins() {
        let mut jail = Jail::new();
        jail.allow_root(r"C:\Games").unwrap();
        jail.deny_path(r"C:\Games\Writable").unwrap();
        assert!(jail.is_allowed(r"c:\games\Title\GAME.EXE"));
        assert!(!jail.is_allowed(r"C:\Games\..\..\Windows\system32\cmd.exe"));
        assert!(!jail.is_allowed(r"D:\Games\game.exe"));
        assert!(!jail.is_allowed(r"C:Games\game.exe")); // drive-relative
        assert!(matches!(
            jail.check(r"C:\Games\writable\drop.exe"),
            JailDecision::DeniedByRule { .. }
        ));
    }

    #[test]
    fn lockfile_parse_round_trip_and_errors() {
        let text = format!("# pins\nengine 1.2.3 {D1} registry\ntools 0.9 {D2}\n");
        let lock = Lockfile::parse(&text).unwrap();
        assert_eq!(lock.len(), 2);
        assert_eq!(Lockfile::parse(&lock.to_text()).unwrap(), lock);
        assert!(Lockfile::parse(&format!("a 1 {D1}\na 2 {D2}\n")).is_err()); // dup
        assert!(Lockfile::parse("a 1 nothex\n").is_err());
        assert!(Lockfile::parse("a 1\n").is_err());
        // Uppercase digest normalizes instead of mismatching forever.
        let upper = Lockfile::parse(&format!("a 1 {}\n", D1.to_uppercase())).unwrap();
        assert_eq!(upper.get("a").unwrap().digest, D1);
    }

    #[test]
    fn lockfile_compare_classifies_changes() {
        let locked = Lockfile::parse(&format!(
            "engine 1.2.3 {D1} registry\ntools 0.9 {D2}\ngone 1.0 {D1}\n"
        ))
        .unwrap();
        let candidate = Lockfile::parse(&format!(
            "engine 1.2.3 {D2} registry\ntools 1.0 {D1}\nnew 3.0 {D1}\n"
        ))
        .unwrap();
        let diff = locked.compare(&candidate);
        assert_eq!(diff.added, ["new"]);
        assert_eq!(diff.removed, ["gone"]);
        assert_eq!(diff.version_changed.len(), 1); // tools
        assert_eq!(diff.digest_changed.len(), 2); // engine + tools
        assert_eq!(diff.tampered, ["engine"]); // same version, new digest
        assert!(!diff.is_clean());
        assert!(locked.compare(&locked.clone()).is_clean());
    }

    #[test]
    fn verify_pin_requires_exact_match() {
        let lock = Lockfile::parse(&format!("engine 1.2.3 {D1} registry\n")).unwrap();
        let good = Pin::new("engine", "1.2.3", D1, Some("registry")).unwrap();
        let bad = Pin::new("engine", "1.2.3", D2, Some("registry")).unwrap();
        let unknown = Pin::new("other", "1.0", D1, None).unwrap();
        assert!(lock.verify_pin(&good).is_ok());
        assert!(lock.verify_pin(&bad).is_err());
        assert!(lock.verify_pin(&unknown).is_err());
    }

    #[test]
    fn bottle_fork_and_launch_gate() {
        let mut parent = BottleProfile::new("parent").unwrap();
        parent.caps = caps(&[Capability::ProcessSpawn, Capability::Gpu]);
        parent.jail.allow_root("/srv/games").unwrap();
        parent.settings.insert("lang".into(), "en".into());
        parent
            .lock
            .insert(Pin::new("engine", "1.2.3", D1, None).unwrap());

        let requested = caps(&[Capability::ProcessSpawn, Capability::DriverLoad]);
        let mut tenant = parent.fork_tenant("tenant", &requested).unwrap();
        assert!(tenant.check_launch("/srv/games/g/game.exe").is_ok());
        assert!(tenant.check_launch("/etc/passwd").is_err());
        assert!(tenant.check_capability(Capability::DriverLoad).is_err());
        assert!(tenant.check_capability(Capability::Gpu).is_err()); // not requested
        assert_eq!(tenant.settings.get(&"lang".into()).map(String::as_str), Some("en"));
        assert_eq!(tenant.lock.len(), 1);

        // Tenant writes and later parent widening stay out of each other.
        tenant.settings.insert("lang".into(), "ja".into());
        parent.jail.allow_root("/etc").unwrap();
        assert_eq!(parent.settings.get(&"lang".into()).map(String::as_str), Some("en"));
        assert!(tenant.check_launch("/etc/passwd").is_err());
        assert!(BottleProfile::new("  ").is_err());
    }

    #[test]
    fn five_cycle_fork_write_check_discard() {
        let mut parent = BottleProfile::new("base").unwrap();
        parent.caps = caps(&[Capability::ProcessSpawn, Capability::FilesystemRead]);
        parent.jail.allow_root(r"C:\Games").unwrap();
        parent.settings.insert("profile".into(), "base".into());
        let locked = Lockfile::parse(&format!("engine 1.0 {D1}\n")).unwrap();
        parent.lock = locked.clone();

        for cycle in 0..5 {
            let requested = caps(&[Capability::ProcessSpawn, Capability::NetworkListen]);
            let mut tenant = parent.fork_tenant("tenant", &requested).unwrap();
            tenant
                .settings
                .insert("cycle".into(), cycle.to_string());
            tenant.settings.insert("profile".into(), format!("t{cycle}"));

            assert!(tenant.check_launch(r"C:\Games\g\game.exe").is_ok(), "cycle {cycle}");
            assert!(tenant.check_launch(r"C:\Windows\cmd.exe").is_err(), "cycle {cycle}");
            assert!(!tenant.caps.allows(Capability::NetworkListen), "cycle {cycle}");
            assert_eq!(
                tenant.settings.get(&"cycle".into()).map(String::as_str),
                Some(cycle.to_string().as_str())
            );
            assert!(tenant.lock.compare(&locked).is_clean(), "cycle {cycle}");

            // Parent is untouched by every cycle: same snapshot each time.
            assert_eq!(parent.settings.get(&"profile".into()).map(String::as_str), Some("base"));
            assert_eq!(parent.settings.get(&"cycle".into()), None);
            assert!(!parent.settings.is_dirty() || parent.settings.len() == 1);
        }
    }
}
