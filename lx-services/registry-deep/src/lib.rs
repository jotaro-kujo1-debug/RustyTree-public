//! Deep registry service over the lx-direct ring (reverse LXCore):
//! the guest forwards registry questions the shallow seat services
//! (1 query "Value", 2 set "Value") cannot express — enumerate
//! subkeys/values, query/set named values of any size by chunking
//! over the 240-byte ring slot, delete value/key, and
//! notify-change watches. Answers come from the same vendored
//! nk-registry Hive the seat brain uses (jgarzik/nk, MIT):
//! `Hive::subkey` / `value_at` / `delete_value` / `delete` /
//! `notify::Watches` / `save::save` (real REGF bytes). Nothing is
//! reimplemented; this crate is the ring-shaped door.
//!
//! Paths are relative under `\LXDirect\` exactly like the seat's
//! shallow services, so both doors see one hive shape. Service
//! numbers 20-28 are proposed: 1-5 taken by lx-direct, 6-11
//! claimed by window/files/gpu lanes (collisions named in the
//! wave commit), reverse channel at 101+. Integration renumbers
//! in one table; constants live here only.
//!
//! Membrane: dispatch + client proven in-container against a real
//! Hive and real REGF save bytes. Not wired into lx-direct
//! SeatState (seat owner's arm), no guest stub commands yet, no
//! PC proof.

use rt_nk_registry::notify::{self, Watch, Watches};
use rt_nk_registry::{Error, Hive, KeyId};
use std::collections::{HashMap, HashSet};

pub const DATA_MAX: usize = 240;

pub const SVC_ENUM_KEYS: u32 = 20;
pub const SVC_ENUM_VALUES: u32 = 21;
pub const SVC_QUERY_VALUE: u32 = 22;
pub const SVC_SET_VALUE: u32 = 23;
pub const SVC_DELETE_VALUE: u32 = 24;
pub const SVC_DELETE_KEY: u32 = 25;
pub const SVC_NOTIFY_REGISTER: u32 = 26;
pub const SVC_NOTIFY_POLL: u32 = 27;
pub const SVC_CREATE_KEY: u32 = 28;

pub const STATUS_OK: i32 = 0;
pub const STATUS_NOT_IMPLEMENTED: i32 = 0xC000_0002u32 as i32;
pub const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
pub const STATUS_ACCESS_DENIED: i32 = 0xC000_0022u32 as i32;
pub const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;
pub const STATUS_NOT_FOUND: i32 = 0xC000_0034u32 as i32;
pub const STATUS_CANNOT_DELETE: i32 = 0xC000_0121u32 as i32;
pub const STATUS_KEY_DELETED: i32 = 0xC000_017Cu32 as i32;
pub const STATUS_NO_MORE_ENTRIES: i32 = 0x8000_001Au32 as i32;
pub const WAIT_TIMEOUT: i32 = 258;

/// Prototype caps, fail-closed, never truncated. Hive itself
/// allows 16 MiB values; ring chunking makes size a patience
/// question, so the door caps staged sets at 1 MiB for now.
pub const MAX_PATH: usize = 200;
pub const MAX_NAME: usize = 128;
pub const MAX_VALUE: usize = 1024 * 1024;
pub const MAX_WATCHES: usize = 64;

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}
fn from_utf16(u: &[u16]) -> String {
    String::from_utf16_lossy(u)
}
fn err_status(e: Error) -> i32 {
    match e {
        Error::NotFound => STATUS_NOT_FOUND,
        Error::Deleted => STATUS_KEY_DELETED,
        Error::HasSubkeys => STATUS_CANNOT_DELETE,
        Error::QuotaExceeded => STATUS_BUFFER_TOO_SMALL,
        Error::NoMemory | Error::ChildMustBeVolatile => STATUS_ACCESS_DENIED,
    }
}

/// Guest path validation: relative, backslash separated, no empty
/// or dot segments, no NUL/control. Empty path = the LXDirect
/// root itself (enum there is legitimate).
fn valid_path(p: &str) -> bool {
    if p.len() > MAX_PATH {
        return false;
    }
    if p.is_empty() {
        return true;
    }
    !p.starts_with('\\')
        && !p.ends_with('\\')
        && p.split('\\').all(|seg| {
            !seg.is_empty()
                && seg != "."
                && seg != ".."
                && seg.chars().all(|c| !c.is_control())
        })
}
fn valid_name(n: &str) -> bool {
    // Empty name is the (Default) value, legitimate in NT.
    n.len() <= MAX_NAME && !n.contains('\\') && n.chars().all(|c| !c.is_control())
}

struct Staged {
    kind: u32,
    total: usize,
    data: Vec<u8>,
}

pub struct RegistryDeep {
    hive: Hive,
    watches: Watches<u32>,
    next_watch: u32,
    fired: HashMap<u32, u32>,
    pending: HashSet<u32>,
    staged: HashMap<(String, String), Staged>,
}

impl Default for RegistryDeep {
    fn default() -> Self {
        Self::new()
    }
}

impl RegistryDeep {
    pub fn new() -> Self {
        let mut s = Self {
            hive: Hive::new(),
            watches: Watches::new(),
            next_watch: 1,
            fired: HashMap::new(),
            pending: HashSet::new(),
            staged: HashMap::new(),
        };
        s.ensure_root();
        s
    }

    /// Wrap an existing hive (seat integration: same Hive the
    /// shallow services answer from, one brain two doors).
    pub fn with_hive(hive: Hive) -> Self {
        let mut s = Self {
            hive,
            watches: Watches::new(),
            next_watch: 1,
            fired: HashMap::new(),
            pending: HashSet::new(),
            staged: HashMap::new(),
        };
        s.ensure_root();
        s
    }

    pub fn hive(&mut self) -> &mut Hive {
        &mut self.hive
    }

    fn ensure_root(&mut self) -> Option<KeyId> {
        let root = self.hive.root().ok()?;
        self.hive.create(root, &utf16("LXDirect")).ok().map(|(id, _)| id)
    }

    fn open(&mut self, path: &str) -> Result<KeyId, i32> {
        if !valid_path(path) {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let root = self.hive.root().map_err(err_status)?;
        let full = if path.is_empty() {
            "LXDirect".to_string()
        } else {
            format!("LXDirect\\{path}")
        };
        self.hive.open(root, &utf16(&full)).map_err(err_status)
    }

    fn ensure(&mut self, path: &str) -> Result<KeyId, i32> {
        if !valid_path(path) || path.is_empty() {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let root = self.hive.root().map_err(err_status)?;
        let mut prefix = String::from("LXDirect");
        let mut id = self
            .hive
            .create(root, &utf16(&prefix))
            .map_err(err_status)?
            .0;
        for part in path.split('\\') {
            prefix.push('\\');
            prefix.push_str(part);
            id = self.hive.create(root, &utf16(&prefix)).map_err(err_status)?.0;
        }
        Ok(id)
    }

    /// Tell watches a key changed: chain = key, parent, ... root,
    /// exactly the shape nk-registry notify::Watches::changed
    /// takes. Fired watches are one-shot (NT semantics); their
    /// ids land in `fired` for NOTIFY_POLL to collect.
    fn changed(&mut self, key: KeyId, change: u32) {
        let mut chain = vec![key.index()];
        let mut cur = key;
        while let Ok(parent) = self.hive.parent(cur) {
            if parent.index() == cur.index() {
                break;
            }
            chain.push(parent.index());
            cur = parent;
        }
        if let Some(met) = self.watches.changed(&chain, change) {
            for w in met {
                self.pending.remove(&w.what);
                self.fired.insert(w.what, change);
            }
        }
    }

    /// Real REGF hive bytes for the LXDirect subtree (nk-registry
    /// save::save). Proof the state is a real hive, and the
    /// persistence shape when the seat saves to disk.
    pub fn save_regf(&mut self) -> Result<Vec<u8>, i32> {
        let id = self.open("")?;
        rt_nk_registry::save::save(&self.hive, id, 1).map_err(|_| STATUS_ACCESS_DENIED)
    }

    pub fn dispatch(&mut self, service: u32, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() > DATA_MAX {
            return (STATUS_BUFFER_TOO_SMALL, Vec::new());
        }
        match service {
            SVC_ENUM_KEYS => self.enum_keys(data),
            SVC_ENUM_VALUES => self.enum_values(data),
            SVC_QUERY_VALUE => self.query_value(data),
            SVC_SET_VALUE => self.set_value(data),
            SVC_DELETE_VALUE => self.delete_value(data),
            SVC_DELETE_KEY => self.delete_key(data),
            SVC_NOTIFY_REGISTER => self.notify_register(data),
            SVC_NOTIFY_POLL => self.notify_poll(data),
            SVC_CREATE_KEY => self.create_key(data),
            _ => (STATUS_NOT_IMPLEMENTED, Vec::new()),
        }
    }

    fn text(data: &[u8]) -> Result<String, i32> {
        String::from_utf8(data.to_vec()).map_err(|_| STATUS_INVALID_PARAMETER)
    }

    /// Req: index u32 LE + path. Reply: total u32 + subkey name.
    /// Past the end: STATUS_NO_MORE_ENTRIES, total still returned.
    fn enum_keys(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() < 4 {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let index = u32::from_le_bytes(data[0..4].try_into().unwrap()) as usize;
        let path = match Self::text(&data[4..]) {
            Ok(p) => p,
            Err(s) => return (s, Vec::new()),
        };
        let id = match self.open(&path) {
            Ok(id) => id,
            Err(s) => return (s, Vec::new()),
        };
        let total = match self.hive.info(id) {
            Ok(info) => info.subkeys,
            Err(e) => return (err_status(e), Vec::new()),
        };
        match self.hive.subkey(id, index) {
            Ok(Some(child)) => {
                let name = self
                    .hive
                    .info(child)
                    .map(|i| from_utf16(i.name))
                    .unwrap_or_default();
                let mut out = total.to_le_bytes().to_vec();
                out.extend_from_slice(name.as_bytes());
                if out.len() > DATA_MAX {
                    return (STATUS_BUFFER_TOO_SMALL, Vec::new());
                }
                (STATUS_OK, out)
            }
            Ok(None) => (STATUS_NO_MORE_ENTRIES, total.to_le_bytes().to_vec()),
            Err(e) => (err_status(e), Vec::new()),
        }
    }

    /// Req: index u32 + offset u32 + path.
    /// Reply: total u32, kind u32, name_len u16, data_len u32,
    /// offset u32, name bytes, data chunk (fits DATA_MAX).
    /// Chunking: repeat with offset += chunk len until offset
    /// reaches data_len. Name is repeated every chunk so a lost
    /// slot never desyncs the client.
    fn enum_values(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() < 8 {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let index = u32::from_le_bytes(data[0..4].try_into().unwrap()) as usize;
        let offset = u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize;
        let path = match Self::text(&data[8..]) {
            Ok(p) => p,
            Err(s) => return (s, Vec::new()),
        };
        let id = match self.open(&path) {
            Ok(id) => id,
            Err(s) => return (s, Vec::new()),
        };
        let total = match self.hive.info(id) {
            Ok(info) => info.values,
            Err(e) => return (err_status(e), Vec::new()),
        };
        // Copy out before replying: value_at borrows the hive.
        let entry = match self.hive.value_at(id, index) {
            Ok(Some((name, kind, bytes))) => (from_utf16(name), kind, bytes.to_vec()),
            Ok(None) => return (STATUS_NO_MORE_ENTRIES, total.to_le_bytes().to_vec()),
            Err(e) => return (err_status(e), Vec::new()),
        };
        let (name, kind, bytes) = entry;
        if offset > bytes.len() {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let header = 4 + 4 + 2 + 4 + 4 + name.len();
        if header > DATA_MAX {
            return (STATUS_BUFFER_TOO_SMALL, Vec::new());
        }
        let chunk = (DATA_MAX - header).min(bytes.len() - offset);
        let mut out = Vec::with_capacity(header + chunk);
        out.extend_from_slice(&total.to_le_bytes());
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&bytes[offset..offset + chunk]);
        (STATUS_OK, out)
    }

    /// Req: offset u32 + path NUL name.
    /// Reply: kind u32, data_len u32, offset u32, data chunk.
    fn query_value(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() < 4 {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let offset = u32::from_le_bytes(data[0..4].try_into().unwrap()) as usize;
        let text = match Self::text(&data[4..]) {
            Ok(t) => t,
            Err(s) => return (s, Vec::new()),
        };
        let Some((path, name)) = text.split_once('\0') else {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        };
        if !valid_name(name) {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let id = match self.open(path) {
            Ok(id) => id,
            Err(s) => return (s, Vec::new()),
        };
        let (kind, bytes) = match self.hive.value(id, &utf16(name)) {
            Ok((_n, kind, bytes)) => (kind, bytes.to_vec()),
            Err(e) => return (err_status(e), Vec::new()),
        };
        if offset > bytes.len() {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let chunk = (DATA_MAX - 12).min(bytes.len() - offset);
        let mut out = Vec::with_capacity(12 + chunk);
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        out.extend_from_slice(&bytes[offset..offset + chunk]);
        (STATUS_OK, out)
    }

    /// Req: kind u32, total u32, offset u32, path NUL name NUL
    /// chunk. Chunks stage in order (offset must equal staged
    /// length; offset 0 restarts). Final chunk commits to the
    /// real hive and fires CHANGE_LAST_SET. Reply: staged u32.
    /// A half-staged set never touches the hive.
    fn set_value(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() < 12 {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let kind = u32::from_le_bytes(data[0..4].try_into().unwrap());
        let total = u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize;
        let offset = u32::from_le_bytes(data[8..12].try_into().unwrap()) as usize;
        if total > MAX_VALUE {
            return (STATUS_BUFFER_TOO_SMALL, Vec::new());
        }
        let rest = &data[12..];
        let Some(nul1) = rest.iter().position(|&b| b == 0) else {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        };
        let Some(nul2) = rest[nul1 + 1..].iter().position(|&b| b == 0) else {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        };
        let (Ok(path), Ok(name)) = (
            std::str::from_utf8(&rest[..nul1]),
            std::str::from_utf8(&rest[nul1 + 1..nul1 + 1 + nul2]),
        ) else {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        };
        if !valid_path(path) || path.is_empty() || !valid_name(name) {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let chunk = &rest[nul1 + 1 + nul2 + 1..];
        if offset + chunk.len() > total {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let key = (path.to_string(), name.to_string());
        if offset == 0 {
            self.staged.insert(
                key.clone(),
                Staged { kind, total, data: Vec::new() },
            );
        }
        let Some(staged) = self.staged.get_mut(&key) else {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        };
        if staged.kind != kind || staged.total != total || staged.data.len() != offset {
            self.staged.remove(&key);
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        staged.data.extend_from_slice(chunk);
        let staged_len = staged.data.len();
        if staged_len < total {
            return (STATUS_OK, (staged_len as u32).to_le_bytes().to_vec());
        }
        let done = self.staged.remove(&key).unwrap();
        let id = match self.ensure(path) {
            Ok(id) => id,
            Err(s) => return (s, Vec::new()),
        };
        match self.hive.set_value(id, &utf16(name), done.kind, &done.data) {
            Ok(()) => {
                self.changed(id, notify::CHANGE_LAST_SET);
                (STATUS_OK, (staged_len as u32).to_le_bytes().to_vec())
            }
            Err(e) => (err_status(e), Vec::new()),
        }
    }

    /// Req: path NUL name. Fires CHANGE_LAST_SET.
    fn delete_value(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        let text = match Self::text(data) {
            Ok(t) => t,
            Err(s) => return (s, Vec::new()),
        };
        let Some((path, name)) = text.split_once('\0') else {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        };
        if !valid_name(name) {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let id = match self.open(path) {
            Ok(id) => id,
            Err(s) => return (s, Vec::new()),
        };
        match self.hive.delete_value(id, &utf16(name)) {
            Ok(()) => {
                self.changed(id, notify::CHANGE_LAST_SET);
                (STATUS_OK, Vec::new())
            }
            Err(e) => (err_status(e), Vec::new()),
        }
    }

    /// Req: path. Leaf only: subkeys refuse with
    /// STATUS_CANNOT_DELETE, root refuses, exactly Hive::delete.
    /// Fires CHANGE_NAME on the parent chain.
    fn delete_key(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        let path = match Self::text(data) {
            Ok(t) => t,
            Err(s) => return (s, Vec::new()),
        };
        if path.is_empty() {
            return (STATUS_CANNOT_DELETE, Vec::new());
        }
        let id = match self.open(&path) {
            Ok(id) => id,
            Err(s) => return (s, Vec::new()),
        };
        let parent = self.hive.parent(id).ok();
        match self.hive.delete(id) {
            Ok(()) => {
                if let Some(p) = parent {
                    self.changed(p, notify::CHANGE_NAME);
                }
                (STATUS_OK, Vec::new())
            }
            Err(e) => (err_status(e), Vec::new()),
        }
    }

    /// Req: path. Creates intermediates, fires CHANGE_NAME.
    /// Reply: created u8 (1 new leaf, 0 already there).
    fn create_key(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        let path = match Self::text(data) {
            Ok(t) => t,
            Err(s) => return (s, Vec::new()),
        };
        if !valid_path(&path) || path.is_empty() {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let existed = self.open(&path).is_ok();
        match self.ensure(&path) {
            Ok(id) => {
                if !existed {
                    self.changed(id, notify::CHANGE_NAME);
                }
                (STATUS_OK, vec![u8::from(!existed)])
            }
            Err(s) => (s, Vec::new()),
        }
    }

    /// Req: filter u32, subtree u8, path. Reply: watch id u32.
    /// Filter legality is nk-registry's own filter_is_legal.
    /// One-shot NT semantics: fired watch leaves the table.
    fn notify_register(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() < 5 {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let filter = u32::from_le_bytes(data[0..4].try_into().unwrap());
        let subtree = data[4] != 0;
        if !notify::filter_is_legal(filter) {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        if self.watches.count() >= MAX_WATCHES {
            return (STATUS_BUFFER_TOO_SMALL, Vec::new());
        }
        let path = match Self::text(&data[5..]) {
            Ok(t) => t,
            Err(s) => return (s, Vec::new()),
        };
        let id = match self.open(&path) {
            Ok(id) => id,
            Err(s) => return (s, Vec::new()),
        };
        let watch_id = self.next_watch;
        self.next_watch += 1;
        let watch = Watch {
            key: id.index(),
            owner: watch_id as usize,
            filter,
            subtree,
            what: watch_id,
        };
        match self.watches.add(watch) {
            Ok(()) => {
                self.pending.insert(watch_id);
                (STATUS_OK, watch_id.to_le_bytes().to_vec())
            }
            Err(_) => (STATUS_ACCESS_DENIED, Vec::new()),
        }
    }

    /// Req: watch id u32. Reply: change kind u32 when fired,
    /// WAIT_TIMEOUT while pending, NOT_FOUND for unknown/collected.
    /// Poll shape for the ring; reverse-channel push (rev 103)
    /// is the integration form, named in README.
    fn notify_poll(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() != 4 {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let watch_id = u32::from_le_bytes(data[0..4].try_into().unwrap());
        if let Some(change) = self.fired.remove(&watch_id) {
            return (STATUS_OK, change.to_le_bytes().to_vec());
        }
        if self.pending.contains(&watch_id) {
            (WAIT_TIMEOUT, Vec::new())
        } else {
            (STATUS_NOT_FOUND, Vec::new())
        }
    }
}

/// Client chunking helper over a transport closure: production
/// passes lx_direct::call bound to the ring, tests pass dispatch.
pub struct RegistryClient<F: FnMut(u32, &[u8]) -> (i32, Vec<u8>)> {
    pub transport: F,
}

impl<F: FnMut(u32, &[u8]) -> (i32, Vec<u8>)> RegistryClient<F> {
    pub fn enum_keys(&mut self, path: &str) -> Result<Vec<String>, i32> {
        let mut names = Vec::new();
        let mut index = 0u32;
        loop {
            let mut req = index.to_le_bytes().to_vec();
            req.extend_from_slice(path.as_bytes());
            let (status, out) = (self.transport)(SVC_ENUM_KEYS, &req);
            if status == STATUS_NO_MORE_ENTRIES {
                return Ok(names);
            }
            if status != STATUS_OK || out.len() < 4 {
                return Err(status);
            }
            names.push(String::from_utf8_lossy(&out[4..]).into_owned());
            index += 1;
            if index > 100_000 {
                return Err(STATUS_BUFFER_TOO_SMALL);
            }
        }
    }

    pub fn query_value(&mut self, path: &str, name: &str) -> Result<(u32, Vec<u8>), i32> {
        let mut data = Vec::new();
        let mut offset = 0usize;
        loop {
            let mut req = (offset as u32).to_le_bytes().to_vec();
            req.extend_from_slice(path.as_bytes());
            req.push(0);
            req.extend_from_slice(name.as_bytes());
            if req.len() > DATA_MAX {
                return Err(STATUS_BUFFER_TOO_SMALL);
            }
            let (status, out) = (self.transport)(SVC_QUERY_VALUE, &req);
            if status != STATUS_OK || out.len() < 12 {
                return Err(status);
            }
            let kind = u32::from_le_bytes(out[0..4].try_into().unwrap());
            let total = u32::from_le_bytes(out[4..8].try_into().unwrap()) as usize;
            data.extend_from_slice(&out[12..]);
            offset = data.len();
            if offset >= total {
                return Ok((kind, data));
            }
            if out.len() == 12 {
                return Err(STATUS_BUFFER_TOO_SMALL);
            }
        }
    }

    pub fn set_value(
        &mut self,
        path: &str,
        name: &str,
        kind: u32,
        value: &[u8],
    ) -> Result<(), i32> {
        let prefix_len = 12 + path.len() + 1 + name.len() + 1;
        if prefix_len > DATA_MAX {
            return Err(STATUS_BUFFER_TOO_SMALL);
        }
        let room = DATA_MAX - prefix_len;
        let mut offset = 0usize;
        loop {
            let chunk = room.min(value.len() - offset);
            let mut req = Vec::with_capacity(prefix_len + chunk);
            req.extend_from_slice(&kind.to_le_bytes());
            req.extend_from_slice(&(value.len() as u32).to_le_bytes());
            req.extend_from_slice(&(offset as u32).to_le_bytes());
            req.extend_from_slice(path.as_bytes());
            req.push(0);
            req.extend_from_slice(name.as_bytes());
            req.push(0);
            req.extend_from_slice(&value[offset..offset + chunk]);
            let (status, _out) = (self.transport)(SVC_SET_VALUE, &req);
            if status != STATUS_OK {
                return Err(status);
            }
            offset += chunk;
            if offset >= value.len() {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(svc: &mut RegistryDeep) -> RegistryClient<impl FnMut(u32, &[u8]) -> (i32, Vec<u8>) + '_> {
        RegistryClient {
            transport: |service, data| svc.dispatch(service, data),
        }
    }

    #[test]
    fn enum_keys_sorted_and_no_more() {
        let mut svc = RegistryDeep::new();
        for p in ["Software\\Zeta", "Software\\alpha", "Software\\Mid"] {
            assert_eq!(svc.dispatch(SVC_CREATE_KEY, p.as_bytes()).0, STATUS_OK);
        }
        let mut c = client(&mut svc);
        // nk-registry enumerates by upper-cased name order.
        assert_eq!(c.enum_keys("Software").unwrap(), ["alpha", "Mid", "Zeta"]);
        assert_eq!(c.enum_keys("").unwrap(), ["Software"]);
        assert_eq!(c.enum_keys("Nope"), Err(STATUS_NOT_FOUND));
    }

    #[test]
    fn chunked_set_query_real_bytes() {
        let mut svc = RegistryDeep::new();
        let value: Vec<u8> = (0..5000u32).map(|i| (i * 31 % 251) as u8).collect();
        {
            let mut c = client(&mut svc);
            c.set_value("Software\\App", "Blob", 3, &value).unwrap();
            let (kind, back) = c.query_value("Software\\App", "Blob").unwrap();
            assert_eq!(kind, 3);
            assert_eq!(back, value);
        }
        // Real hive bytes: REGF image of the subtree.
        let regf = svc.save_regf().unwrap();
        assert_eq!(&regf[0..4], b"regf");
        assert!(regf.len() > 4096);
        assert!(regf.windows(4).any(|w| w == b"Blob" || w == b"B\x00l\x00"));
    }

    #[test]
    fn enum_values_chunked() {
        let mut svc = RegistryDeep::new();
        let value = vec![0xABu8; 1000];
        {
            let mut c = client(&mut svc);
            c.set_value("K", "Big", 3, &value).unwrap();
            c.set_value("K", "Small", 4, &7u32.to_le_bytes()).unwrap();
        }
        // Walk enum_values chunks for index 0.
        let mut got = Vec::new();
        let mut offset = 0u32;
        loop {
            let mut req = 0u32.to_le_bytes().to_vec();
            req.extend_from_slice(&offset.to_le_bytes());
            req.extend_from_slice(b"K");
            let (status, out) = svc.dispatch(SVC_ENUM_VALUES, &req);
            assert_eq!(status, STATUS_OK);
            let total = u32::from_le_bytes(out[0..4].try_into().unwrap());
            assert_eq!(total, 2);
            let name_len = u16::from_le_bytes(out[8..10].try_into().unwrap()) as usize;
            let data_len = u32::from_le_bytes(out[10..14].try_into().unwrap()) as usize;
            assert_eq!(&out[18..18 + name_len], b"Big");
            got.extend_from_slice(&out[18 + name_len..]);
            offset = got.len() as u32;
            if got.len() >= data_len {
                break;
            }
        }
        assert_eq!(got, value);
        // Past end.
        let mut req = 2u32.to_le_bytes().to_vec();
        req.extend_from_slice(&0u32.to_le_bytes());
        req.extend_from_slice(b"K");
        assert_eq!(svc.dispatch(SVC_ENUM_VALUES, &req).0, STATUS_NO_MORE_ENTRIES);
    }

    #[test]
    fn delete_value_and_key_rules() {
        let mut svc = RegistryDeep::new();
        {
            let mut c = client(&mut svc);
            c.set_value("A\\B", "V", 1, b"hello").unwrap();
        }
        // Key with subkeys refuses.
        assert_eq!(svc.dispatch(SVC_DELETE_KEY, b"A").0, STATUS_CANNOT_DELETE);
        // Delete value, then query misses, delete again misses.
        assert_eq!(svc.dispatch(SVC_DELETE_VALUE, b"A\\B\0V").0, STATUS_OK);
        let mut c = client(&mut svc);
        assert_eq!(c.query_value("A\\B", "V"), Err(STATUS_NOT_FOUND));
        drop(c);
        assert_eq!(svc.dispatch(SVC_DELETE_VALUE, b"A\\B\0V").0, STATUS_NOT_FOUND);
        // Leaf delete works, root refuses, gone key misses.
        assert_eq!(svc.dispatch(SVC_DELETE_KEY, b"A\\B").0, STATUS_OK);
        assert_eq!(svc.dispatch(SVC_DELETE_KEY, b"").0, STATUS_CANNOT_DELETE);
        assert_eq!(svc.dispatch(SVC_DELETE_KEY, b"A\\B").0, STATUS_NOT_FOUND);
    }

    #[test]
    fn notify_change_one_shot_subtree() {
        let mut svc = RegistryDeep::new();
        assert_eq!(svc.dispatch(SVC_CREATE_KEY, b"Watch\\Sub").0, STATUS_OK);
        // Watch subtree for last-set.
        let mut req = notify::CHANGE_LAST_SET.to_le_bytes().to_vec();
        req.push(1);
        req.extend_from_slice(b"Watch");
        let (status, out) = svc.dispatch(SVC_NOTIFY_REGISTER, &req);
        assert_eq!(status, STATUS_OK);
        let watch = u32::from_le_bytes(out[0..4].try_into().unwrap());
        // Pending poll times out.
        assert_eq!(svc.dispatch(SVC_NOTIFY_POLL, &watch.to_le_bytes()).0, WAIT_TIMEOUT);
        // Change below the watched key fires it (subtree).
        {
            let mut c = client(&mut svc);
            c.set_value("Watch\\Sub", "V", 4, &1u32.to_le_bytes()).unwrap();
        }
        let (status, out) = svc.dispatch(SVC_NOTIFY_POLL, &watch.to_le_bytes());
        assert_eq!(status, STATUS_OK);
        assert_eq!(
            u32::from_le_bytes(out[0..4].try_into().unwrap()),
            notify::CHANGE_LAST_SET
        );
        // One-shot: collected id is gone.
        assert_eq!(svc.dispatch(SVC_NOTIFY_POLL, &watch.to_le_bytes()).0, STATUS_NOT_FOUND);
        // Illegal filter refused.
        let mut bad = 0x8000_0000u32.to_le_bytes().to_vec();
        bad.push(0);
        bad.extend_from_slice(b"Watch");
        assert_eq!(svc.dispatch(SVC_NOTIFY_REGISTER, &bad).0, STATUS_INVALID_PARAMETER);
    }

    #[test]
    fn fail_closed_matrix() {
        let mut svc = RegistryDeep::new();
        // Unknown service.
        assert_eq!(svc.dispatch(999, b"x").0, STATUS_NOT_IMPLEMENTED);
        // Oversize slot.
        assert_eq!(
            svc.dispatch(SVC_ENUM_KEYS, &vec![0u8; DATA_MAX + 1]).0,
            STATUS_BUFFER_TOO_SMALL
        );
        // Traversal / absolute / dot segments.
        for p in ["..\\Escape", "\\Absolute", "A\\..\\B", "A\\\\B"] {
            let mut req = 0u32.to_le_bytes().to_vec();
            req.extend_from_slice(p.as_bytes());
            assert_eq!(svc.dispatch(SVC_ENUM_KEYS, &req).0, STATUS_INVALID_PARAMETER, "{p}");
        }
        // Half-staged set never lands: stage partial, query misses.
        let mut req = Vec::new();
        req.extend_from_slice(&3u32.to_le_bytes());
        req.extend_from_slice(&100u32.to_le_bytes());
        req.extend_from_slice(&0u32.to_le_bytes());
        req.extend_from_slice(b"Half\0V\0");
        req.extend_from_slice(&[1u8; 10]);
        assert_eq!(svc.dispatch(SVC_SET_VALUE, &req).0, STATUS_OK);
        let mut c = client(&mut svc);
        assert_eq!(c.query_value("Half", "V"), Err(STATUS_NOT_FOUND));
        drop(c);
        // Out-of-order chunk refused and staging dropped.
        let mut req2 = Vec::new();
        req2.extend_from_slice(&3u32.to_le_bytes());
        req2.extend_from_slice(&100u32.to_le_bytes());
        req2.extend_from_slice(&50u32.to_le_bytes());
        req2.extend_from_slice(b"Half\0V\0");
        req2.extend_from_slice(&[2u8; 10]);
        assert_eq!(svc.dispatch(SVC_SET_VALUE, &req2).0, STATUS_INVALID_PARAMETER);
        // Default value (empty name) round-trips.
        let mut c = client(&mut svc);
        c.set_value("Def", "", 1, b"default!").unwrap();
        assert_eq!(c.query_value("Def", "").unwrap().1, b"default!");
    }
}
