//! nk-uev — registry-gate glue for SDD-NK-UEV-WINE-001 (Lane 1).
//!
//! Relevance, plain words: this carries NT profile/registry semantics
//! between the Linux host and the NK guest so .NET apps run with their
//! settings intact.
//!
//! What this is (membrane/container only, NOT PC-proven, NOT wired into
//! NK): an in-memory merged-read overlay over a base hive plus a virtual
//! (per-user) hive, and a `CmRegisterCallbackEx`-shaped callback registry
//! (altitude-ordered register/unregister, pre/post notify on set/delete,
//! fail-closed on duplicate altitude). It exists because the gate
//! research (see README.md / GATE.md) found:
//!
//! * Real UE-V is settings sync: XML settings-location templates name
//!   HKCU keys/files, `.pkgx` settings packages carry the values, and the
//!   agent service applies them into the *real* registry at app start /
//!   logon and captures them back at app close / logoff. It is not an
//!   App-V-style virtual store. UE-V does ship a kernel driver
//!   (`uevagentdriver.sys`, a file-system filter), but no evidence was
//!   found that it registers a registry filter callback
//!   (`CmRegisterCallback`/`CmRegisterCallbackEx`) or redirects registry
//!   reads to a virtual store.
//! * NK (donors/code/jgarzik-nk) has no `CmRegisterCallback` /
//!   `CmRegisterCallbackEx` implementation at all (0 hits in *.rs; the
//!   names exist only in `ledger/ntoskrnl.x86_64.txt` as known ntoskrnl
//!   exports). Its only `Cm*` registry DDI exports are
//!   `CmRegisterMachineHiveLoadedNotification` /
//!   `CmUnregisterMachineHiveLoadedNotification`
//!   (`kernel/registry/exports.rs:26,82`). NK's `\NK\OVERLAY` is a
//!   boot-time *text* overlay destructively layered onto the SYSTEM hive
//!   at boot (`kernel/registry/mod.rs` `apply_overlay`, ~line 746), not a
//!   live merged-read virtual store.
//!
//! So: UE-V proper does not need this overlay to run — it needs an agent
//! that can read/write real HKCU plus template/package handling. This
//! crate is the fallback/weave piece for the SDD's virtual-store shape
//! (per-user hive merged over base, R-03) and for any driver that does
//! register a registry callback against NK later. Unproven stays wired
//! labeled unproven: nothing here has run in NK, in a guest, or on
//! Mikal's PC.
//!
//! Semantics chosen (membrane choices, not Windows-proven):
//! * Key paths and value names are case-insensitive (NT-like): stored
//!   lowercased; enumeration returns the lowercased names.
//! * Virtual writes never touch the base hive (T-03). Merged read:
//!   virtual wins, base is fallback (T-04). Enumeration is the union of
//!   both, no duplicates (T-05).
//! * Deleting a value/key that exists only in base records a tombstone
//!   in the virtual layer so the merged view hides it instead of
//!   resurrecting the base entry. Re-setting clears the tombstone.
//! * Callbacks fire pre/post around virtual-layer set/delete. A pre
//!   callback may veto (the operation is not applied, `Error::Blocked`).
//!   Ordering: pre-notifications ascending altitude, post-notifications
//!   descending altitude (stack unwind). Duplicate altitude is refused
//!   (`Error::AltitudeCollision`, the
//!   `STATUS_FLT_INSTANCE_ALTITUDE_COLLISION` shape). Whether real
//!   Windows orders registry callbacks exactly this way is unproven here.

use std::collections::{BTreeMap, BTreeSet};

/// One registry value: NT type tag (REG_SZ=1, REG_DWORD=4, ...) + bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegValue {
    pub ty: u32,
    pub data: Vec<u8>,
}

impl RegValue {
    pub fn dword(v: u32) -> Self {
        RegValue { ty: 4, data: v.to_le_bytes().to_vec() }
    }
    pub fn sz(s: &str) -> Self {
        let mut data: Vec<u8> = s.encode_utf16().flat_map(u16::to_le_bytes).collect();
        data.extend_from_slice(&[0, 0]);
        RegValue { ty: 1, data }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Altitude already registered (STATUS_FLT_INSTANCE_ALTITUDE_COLLISION shape).
    AltitudeCollision,
    /// Altitude string empty or not a non-negative integer.
    InvalidAltitude,
    /// Unregister with an unknown cookie.
    UnknownCookie,
    /// A pre-notification callback vetoed the operation; nothing applied.
    Blocked,
}

fn norm_path(path: &str) -> String {
    path.trim_matches('\\')
        .split('\\')
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase())
        .collect::<Vec<_>>()
        .join("\\")
}

fn norm_name(name: &str) -> String {
    name.to_lowercase()
}

/// A single in-memory hive: normalized key path -> (value name -> value).
/// The root key is path "". Parent keys are created implicitly by writes.
#[derive(Clone, Debug, Default)]
pub struct Hive {
    keys: BTreeMap<String, BTreeMap<String, RegValue>>,
}

impl Hive {
    pub fn new() -> Self {
        let mut h = Hive::default();
        h.keys.insert(String::new(), BTreeMap::new());
        h
    }

    pub fn create_key(&mut self, path: &str) {
        let p = norm_path(path);
        let mut cur = String::new();
        self.keys.entry(cur.clone()).or_default();
        for seg in p.split('\\').filter(|s| !s.is_empty()) {
            if !cur.is_empty() {
                cur.push('\\');
            }
            cur.push_str(seg);
            self.keys.entry(cur.clone()).or_default();
        }
    }

    pub fn key_exists(&self, path: &str) -> bool {
        self.keys.contains_key(&norm_path(path))
    }

    pub fn set_value(&mut self, path: &str, name: &str, value: RegValue) {
        self.create_key(path);
        self.keys
            .get_mut(&norm_path(path))
            .expect("create_key made it")
            .insert(norm_name(name), value);
    }

    pub fn get_value(&self, path: &str, name: &str) -> Option<&RegValue> {
        self.keys.get(&norm_path(path))?.get(&norm_name(name))
    }

    /// Returns true if a value was removed.
    pub fn delete_value(&mut self, path: &str, name: &str) -> bool {
        match self.keys.get_mut(&norm_path(path)) {
            Some(vals) => vals.remove(&norm_name(name)).is_some(),
            None => false,
        }
    }

    /// Delete a key and its whole subtree. Root deletion clears all.
    /// Returns true if the key existed.
    pub fn delete_key(&mut self, path: &str) -> bool {
        let p = norm_path(path);
        if p.is_empty() {
            let had = self.keys.len() > 1
                || self.keys.get("").map(|v| !v.is_empty()).unwrap_or(false);
            self.keys.clear();
            self.keys.insert(String::new(), BTreeMap::new());
            return had;
        }
        let prefix = format!("{p}\\");
        let doomed: Vec<String> = self
            .keys
            .keys()
            .filter(|k| *k == &p || k.starts_with(&prefix))
            .cloned()
            .collect();
        let had = !doomed.is_empty();
        for k in doomed {
            self.keys.remove(&k);
        }
        had
    }

    /// Immediate subkey names under `path`, sorted.
    pub fn enumerate_subkeys(&self, path: &str) -> Vec<String> {
        let p = norm_path(path);
        let mut out = BTreeSet::new();
        for k in self.keys.keys() {
            let rest = if p.is_empty() {
                Some(k.as_str())
            } else {
                k.strip_prefix(&p).and_then(|r| r.strip_prefix('\\'))
            };
            if let Some(rest) = rest {
                if !rest.is_empty() {
                    out.insert(rest.split('\\').next().unwrap_or(rest).to_string());
                }
            }
        }
        out.into_iter().collect()
    }

    /// Value names directly under `path`, sorted.
    pub fn enumerate_values(&self, path: &str) -> Vec<String> {
        match self.keys.get(&norm_path(path)) {
            Some(vals) => vals.keys().cloned().collect(),
            None => Vec::new(),
        }
    }
}

/// REG_NOTIFY_CLASS-shaped notification kinds this membrane emits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotifyClass {
    PreSetValue,
    PostSetValue,
    PreDeleteValue,
    PostDeleteValue,
    PreDeleteKey,
    PostDeleteKey,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotifyEvent {
    pub class: NotifyClass,
    /// Normalized key path the operation targets.
    pub path: String,
    /// Normalized value name, for value operations.
    pub value_name: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    /// Pre-notification only: refuse the operation (fail closed).
    Block,
}

pub type RegistryCallback = Box<dyn FnMut(&NotifyEvent) -> Verdict>;

struct Registration {
    cookie: u64,
    altitude: u64,
    callback: RegistryCallback,
}

/// Merged-read overlay: base hive (read-only through this API) plus a
/// virtual per-user hive that receives all writes, with tombstones for
/// deletions of base entries, and the callback registry.
pub struct MergedHive {
    base: Hive,
    virt: Hive,
    /// (key path, value name) pairs deleted from the merged view.
    tomb_values: BTreeSet<(String, String)>,
    /// Key paths (subtrees) deleted from the merged view.
    tomb_keys: BTreeSet<String>,
    callbacks: Vec<Registration>,
    next_cookie: u64,
}

impl MergedHive {
    pub fn new(base: Hive) -> Self {
        MergedHive {
            base,
            virt: Hive::new(),
            tomb_values: BTreeSet::new(),
            tomb_keys: BTreeSet::new(),
            callbacks: Vec::new(),
            next_cookie: 1,
        }
    }

    /// Read-only access to the base, for proving T-03 (base untouched).
    pub fn base(&self) -> &Hive {
        &self.base
    }
    /// Read-only access to the virtual layer.
    pub fn virt(&self) -> &Hive {
        &self.virt
    }

    fn key_tombstoned(&self, norm: &str) -> bool {
        self.tomb_keys
            .iter()
            .any(|t| norm == t || norm.starts_with(&format!("{t}\\")))
    }

    /// CmRegisterCallbackEx shape: register `callback` at string
    /// `altitude`, get a cookie for unregister. Duplicate altitude is
    /// refused fail-closed; the existing registration is untouched.
    pub fn cm_register_callback_ex(
        &mut self,
        altitude: &str,
        callback: RegistryCallback,
    ) -> Result<u64, Error> {
        let alt: u64 = altitude
            .trim()
            .parse()
            .map_err(|_| Error::InvalidAltitude)?;
        if self.callbacks.iter().any(|r| r.altitude == alt) {
            return Err(Error::AltitudeCollision);
        }
        let cookie = self.next_cookie;
        self.next_cookie += 1;
        self.callbacks.push(Registration { cookie, altitude: alt, callback });
        Ok(cookie)
    }

    /// CmUnRegisterCallback shape.
    pub fn cm_unregister_callback(&mut self, cookie: u64) -> Result<(), Error> {
        let before = self.callbacks.len();
        self.callbacks.retain(|r| r.cookie != cookie);
        if self.callbacks.len() == before {
            Err(Error::UnknownCookie)
        } else {
            Ok(())
        }
    }

    /// Fire notifications; returns Err(Blocked) if any pre callback vetoes.
    fn notify(&mut self, class: NotifyClass, path: &str, value_name: Option<&str>) -> Result<(), Error> {
        let event = NotifyEvent {
            class,
            path: norm_path(path),
            value_name: value_name.map(norm_name),
        };
        let is_pre = matches!(
            class,
            NotifyClass::PreSetValue | NotifyClass::PreDeleteValue | NotifyClass::PreDeleteKey
        );
        // Pre: ascending altitude. Post: descending (unwind).
        self.callbacks.sort_by_key(|r| r.altitude);
        if is_pre {
            for reg in self.callbacks.iter_mut() {
                if (reg.callback)(&event) == Verdict::Block {
                    return Err(Error::Blocked);
                }
            }
        } else {
            for reg in self.callbacks.iter_mut().rev() {
                let _ = (reg.callback)(&event);
            }
        }
        Ok(())
    }

    /// Write into the virtual layer only; base is never touched (T-03).
    pub fn set_value(&mut self, path: &str, name: &str, value: RegValue) -> Result<(), Error> {
        self.notify(NotifyClass::PreSetValue, path, Some(name))?;
        let p = norm_path(path);
        // Writing under a tombstoned key resurrects that key path (the
        // app explicitly recreated it); sibling tombstones stay.
        self.tomb_keys.retain(|t| !(p == *t || p.starts_with(&format!("{t}\\"))));
        self.tomb_values.remove(&(p, norm_name(name)));
        self.virt.set_value(path, name, value);
        self.notify(NotifyClass::PostSetValue, path, Some(name))
    }

    /// Merged read: virtual wins, base fallback, tombstone hides (T-04).
    pub fn get_value(&self, path: &str, name: &str) -> Option<&RegValue> {
        let p = norm_path(path);
        if let Some(v) = self.virt.get_value(&p, name) {
            return Some(v);
        }
        if self.key_tombstoned(&p)
            || self.tomb_values.contains(&(p.clone(), norm_name(name)))
        {
            return None;
        }
        self.base.get_value(&p, name)
    }

    pub fn key_exists(&self, path: &str) -> bool {
        let p = norm_path(path);
        if self.virt.key_exists(&p) {
            return true;
        }
        !self.key_tombstoned(&p) && self.base.key_exists(&p)
    }

    /// Delete from the merged view: removes the virtual entry if any and
    /// tombstones the base entry so it does not resurrect.
    pub fn delete_value(&mut self, path: &str, name: &str) -> Result<bool, Error> {
        self.notify(NotifyClass::PreDeleteValue, path, Some(name))?;
        let existed = self.get_value(path, name).is_some();
        self.virt.delete_value(path, name);
        if self.base.get_value(path, name).is_some() {
            self.tomb_values.insert((norm_path(path), norm_name(name)));
        }
        self.notify(NotifyClass::PostDeleteValue, path, Some(name))?;
        Ok(existed)
    }

    pub fn delete_key(&mut self, path: &str) -> Result<bool, Error> {
        self.notify(NotifyClass::PreDeleteKey, path, None)?;
        let existed = self.key_exists(path);
        self.virt.delete_key(path);
        let p = norm_path(path);
        if !p.is_empty() && self.base.key_exists(&p) {
            self.tomb_keys.insert(p);
        }
        self.notify(NotifyClass::PostDeleteKey, path, None)?;
        Ok(existed)
    }

    /// Union of subkeys from both layers, tombstoned base keys hidden,
    /// no duplicates (T-05).
    pub fn enumerate_subkeys(&self, path: &str) -> Vec<String> {
        let p = norm_path(path);
        let mut out: BTreeSet<String> = self.virt.enumerate_subkeys(&p).into_iter().collect();
        for name in self.base.enumerate_subkeys(&p) {
            let child = if p.is_empty() { name.clone() } else { format!("{p}\\{name}") };
            if !self.key_tombstoned(&child) {
                out.insert(name);
            }
        }
        out.into_iter().collect()
    }

    /// Union of value names from both layers, tombstones hidden, no dupes.
    pub fn enumerate_values(&self, path: &str) -> Vec<String> {
        let p = norm_path(path);
        let mut out: BTreeSet<String> = self.virt.enumerate_values(&p).into_iter().collect();
        if !self.key_tombstoned(&p) {
            for name in self.base.enumerate_values(&p) {
                if !self.tomb_values.contains(&(p.clone(), name.clone())) {
                    out.insert(name);
                }
            }
        }
        out.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn base_hive() -> Hive {
        let mut b = Hive::new();
        b.set_value(r"Software\App", "Theme", RegValue::sz("base-theme"));
        b.set_value(r"Software\App", "Volume", RegValue::dword(5));
        b.set_value(r"Software\BaseOnly", "X", RegValue::dword(1));
        b
    }

    /// T-03: a virtual write does not touch the base hive.
    #[test]
    fn t03_virtual_write_does_not_touch_base() {
        let mut m = MergedHive::new(base_hive());
        m.set_value(r"Software\App", "Theme", RegValue::sz("user-theme")).unwrap();
        m.set_value(r"Software\UserOnly", "Y", RegValue::dword(9)).unwrap();
        // Base still holds exactly its original values, no new keys.
        assert_eq!(
            m.base().get_value(r"Software\App", "Theme"),
            Some(&RegValue::sz("base-theme"))
        );
        assert!(!m.base().key_exists(r"Software\UserOnly"));
        assert_eq!(m.base().enumerate_subkeys("Software"), vec!["app", "baseonly"]);
        // And the merged view sees the virtual write.
        assert_eq!(
            m.get_value(r"Software\App", "Theme"),
            Some(&RegValue::sz("user-theme"))
        );
    }

    /// T-04: merged read — virtual wins, base is the fallback.
    #[test]
    fn t04_merged_read_virtual_wins_base_fallback() {
        let mut m = MergedHive::new(base_hive());
        // Fallback: only in base.
        assert_eq!(m.get_value(r"Software\App", "Volume"), Some(&RegValue::dword(5)));
        assert_eq!(m.get_value(r"Software\BaseOnly", "X"), Some(&RegValue::dword(1)));
        // Virtual wins where both exist.
        m.set_value(r"Software\App", "Volume", RegValue::dword(11)).unwrap();
        assert_eq!(m.get_value(r"Software\App", "Volume"), Some(&RegValue::dword(11)));
        // Case-insensitive path/name, NT-style.
        assert_eq!(m.get_value(r"SOFTWARE\APP", "volume"), Some(&RegValue::dword(11)));
        // Absent in both: None.
        assert_eq!(m.get_value(r"Software\App", "Nope"), None);
    }

    /// T-05: enumeration is the union of both layers, no duplicates.
    #[test]
    fn t05_enumeration_union_no_dupes() {
        let mut m = MergedHive::new(base_hive());
        m.set_value(r"Software\App", "Volume", RegValue::dword(11)).unwrap(); // dup name
        m.set_value(r"Software\App", "UserVal", RegValue::dword(2)).unwrap();
        m.set_value(r"Software\UserOnly", "Y", RegValue::dword(9)).unwrap();
        assert_eq!(
            m.enumerate_subkeys("Software"),
            vec!["app", "baseonly", "useronly"]
        );
        assert_eq!(
            m.enumerate_values(r"Software\App"),
            vec!["theme", "userval", "volume"]
        );
    }

    /// Callback notification: pre/post fire on set and delete, in
    /// altitude order (pre ascending, post descending).
    #[test]
    fn callback_notification_altitude_ordering() {
        let log = Rc::new(RefCell::new(Vec::<String>::new()));
        let mut m = MergedHive::new(base_hive());
        for (alt, tag) in [("360900", "hi"), ("320000", "lo")] {
            let log = Rc::clone(&log);
            m.cm_register_callback_ex(
                alt,
                Box::new(move |ev: &NotifyEvent| {
                    log.borrow_mut().push(format!("{tag}:{:?}:{}", ev.class, ev.path));
                    Verdict::Allow
                }),
            )
            .unwrap();
        }
        m.set_value(r"Software\App", "Volume", RegValue::dword(7)).unwrap();
        m.delete_value(r"Software\App", "Volume").unwrap();
        assert_eq!(
            *log.borrow(),
            vec![
                "lo:PreSetValue:software\\app",
                "hi:PreSetValue:software\\app",
                "hi:PostSetValue:software\\app",
                "lo:PostSetValue:software\\app",
                "lo:PreDeleteValue:software\\app",
                "hi:PreDeleteValue:software\\app",
                "hi:PostDeleteValue:software\\app",
                "lo:PostDeleteValue:software\\app",
            ]
        );
    }

    /// Duplicate altitude fails closed; invalid altitude refused;
    /// unregister stops notifications; unknown cookie errors.
    #[test]
    fn callback_duplicate_altitude_fail_closed_and_unregister() {
        let hits = Rc::new(RefCell::new(0u32));
        let mut m = MergedHive::new(base_hive());
        let h = Rc::clone(&hits);
        let cookie = m
            .cm_register_callback_ex(
                "360900",
                Box::new(move |_| {
                    *h.borrow_mut() += 1;
                    Verdict::Allow
                }),
            )
            .unwrap();
        // Same altitude again: collision, first registration untouched.
        assert_eq!(
            m.cm_register_callback_ex("360900", Box::new(|_| Verdict::Allow)),
            Err(Error::AltitudeCollision)
        );
        assert_eq!(
            m.cm_register_callback_ex("not-a-number", Box::new(|_| Verdict::Allow)),
            Err(Error::InvalidAltitude)
        );
        m.set_value(r"Software\App", "Volume", RegValue::dword(1)).unwrap();
        assert_eq!(*hits.borrow(), 2); // pre + post, only the first callback
        m.cm_unregister_callback(cookie).unwrap();
        assert_eq!(m.cm_unregister_callback(cookie), Err(Error::UnknownCookie));
        m.set_value(r"Software\App", "Volume", RegValue::dword(2)).unwrap();
        assert_eq!(*hits.borrow(), 2); // no more notifications after unregister
    }

    /// A pre callback veto blocks the write; nothing is applied.
    #[test]
    fn callback_veto_blocks_write() {
        let mut m = MergedHive::new(base_hive());
        m.cm_register_callback_ex(
            "360900",
            Box::new(|ev: &NotifyEvent| {
                if ev.class == NotifyClass::PreSetValue {
                    Verdict::Block
                } else {
                    Verdict::Allow
                }
            }),
        )
        .unwrap();
        assert_eq!(
            m.set_value(r"Software\App", "Volume", RegValue::dword(99)),
            Err(Error::Blocked)
        );
        // Merged view still shows the base value; virtual layer untouched.
        assert_eq!(m.get_value(r"Software\App", "Volume"), Some(&RegValue::dword(5)));
        assert_eq!(m.virt().get_value(r"Software\App", "Volume"), None);
    }

    /// Deleting a base-only value/key hides it (tombstone), enumeration
    /// agrees, and re-setting resurrects only that entry.
    #[test]
    fn delete_base_entry_tombstones_without_touching_base() {
        let mut m = MergedHive::new(base_hive());
        assert!(m.delete_value(r"Software\App", "Theme").unwrap());
        assert_eq!(m.get_value(r"Software\App", "Theme"), None);
        assert_eq!(m.enumerate_values(r"Software\App"), vec!["volume"]);
        // Base itself is untouched.
        assert_eq!(
            m.base().get_value(r"Software\App", "Theme"),
            Some(&RegValue::sz("base-theme"))
        );
        assert!(m.delete_key(r"Software\BaseOnly").unwrap());
        assert!(!m.key_exists(r"Software\BaseOnly"));
        assert_eq!(m.enumerate_subkeys("Software"), vec!["app"]);
        // Re-set resurrects the value in the virtual layer.
        m.set_value(r"Software\App", "Theme", RegValue::sz("back")).unwrap();
        assert_eq!(m.get_value(r"Software\App", "Theme"), Some(&RegValue::sz("back")));
    }
}
