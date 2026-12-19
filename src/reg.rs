//! Registry — the hosted core's Configuration Manager (in-memory).
//!
//! Semantics read from the XP SP1 Configuration Manager reference
//! (`NT/base/ntos/config`: cmapi.c, cmvalue.c, cmquery.c, cmparse.c —
//! key hierarchy, name parsing, value types, error returns) and written
//! fresh in Rust. Reference only: no XP code is copied or transplanted.
//!
//! Keys are named objects in the object manager (`crate::ob`): a Key
//! object carries its values (insertion order) and its subkeys (children).
//! Handles are ob handles, so NtClose routes through the object manager
//! unchanged. The predefined hive roots (`\Registry\Machine`,
//! `\Registry\User`) are permanent objects; keys a guest creates are
//! temporary named objects — when the last handle closes, the key leaves
//! the namespace, exactly like the object manager's other temporary
//! objects.
//!
//! This piece is in-memory only: no hive file format yet. Value names are
//! case-insensitive and keep their original case for enumeration; values
//! enumerate in insertion order, subkeys in sorted order (deterministic).

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use crate::ob::{manager, Handle, Object, ObjectData, ObjectType};
use crate::sud::{
    read_unicode_string, NtArgs, ObjectAttributes, UnicodeString, STATUS_BUFFER_OVERFLOW,
    STATUS_INVALID_HANDLE, STATUS_INVALID_PARAMETER, STATUS_NO_MORE_ENTRIES, STATUS_UNSUCCESSFUL,
    STATUS_OBJECT_NAME_COLLISION, STATUS_OBJECT_NAME_NOT_FOUND, STATUS_OBJECT_TYPE_MISMATCH,
    STATUS_SUCCESS,
};

// ------------------------------------------------------------ value types

pub const REG_NONE: u32 = 0;
pub const REG_SZ: u32 = 1;
pub const REG_EXPAND_SZ: u32 = 2;
pub const REG_BINARY: u32 = 3;
pub const REG_DWORD: u32 = 4;
pub const REG_DWORD_BIG_ENDIAN: u32 = 5;
pub const REG_LINK: u32 = 6;
pub const REG_MULTI_SZ: u32 = 7;
pub const REG_QWORD: u32 = 11;

// Dispositions returned by NtCreateKey.
pub const REG_CREATED_NEW_KEY: u32 = 1;
pub const REG_OPENED_EXISTING_KEY: u32 = 2;

// Information classes (ntregapi.w): KeyBasicInformation=0,
// KeyNodeInformation=1, KeyFullInformation=2;
// KeyValueBasicInformation=0, KeyValueFullInformation=1,
// KeyValuePartialInformation=2.
pub const KEY_BASIC_INFORMATION: u32 = 0;
pub const KEY_NODE_INFORMATION: u32 = 1;
pub const KEY_FULL_INFORMATION: u32 = 2;
pub const KEY_VALUE_BASIC_INFORMATION: u32 = 0;
pub const KEY_VALUE_FULL_INFORMATION: u32 = 1;
pub const KEY_VALUE_PARTIAL_INFORMATION: u32 = 2;

// ------------------------------------------------------------ namespace

/// Create the registry namespace: the `\Registry` directory and the
/// predefined hive roots `\Registry\Machine` and `\Registry\User`.
/// The roots are permanent: they survive the last handle closing, like
/// the real Configuration Manager's roots. Idempotent — a second call
/// collides on the existing names and leaves them alone. Call once at
/// boot, before any guest code runs.
pub fn init_registry() {
    let mut mgr = manager().lock().unwrap();
    // \Registry directory (ignore collision: already initialized).
    let _ = mgr.create_object(
        ObjectType::Directory,
        Some("\\Registry"),
        ObjectData::Directory {
            children: HashMap::new(),
        },
    );
    for hive in ["\\Registry\\Machine", "\\Registry\\User"] {
        if let Ok((_, obj)) = mgr.create_object(
            ObjectType::Key,
            Some(hive),
            ObjectData::Key {
                values: Vec::new(),
                children: HashMap::new(),
            },
        ) {
            obj.permanent.store(true, Ordering::Relaxed);
        }
    }
}

// ------------------------------------------------------------ hive read-through
//
// A mounted hive is the read-only base; this in-memory registry is the
// copy-on-write overlay over it. A key is materialized from its hive
// on first open (ancestors created, values loaded), its subkeys on
// first enumerate. Writes land only in the in-memory objects — the
// hive files are opened read-only and never written. A materialized
// key, and any key an app creates under a hive prefix, is permanent,
// so overlay writes survive handle close; the append-only journal
// (crate::reg_hive) makes them survive a process restart.
//
// These helpers are called from the public API below (open/create/
// query/enumerate/set/delete). They are no-ops when no hive is
// mounted, so the in-memory-only behavior is unchanged.

/// Create a Key object at `path` (parent must exist), mark it
/// permanent, and return it. On collision, return the existing
/// object. Used by materialization (no journaling — this is base
/// data, not an overlay write).
fn create_key_object(path: &str) -> Option<Arc<Object>> {
    let mut mgr = manager().lock().unwrap();
    match mgr.create_object(
        ObjectType::Key,
        Some(path),
        ObjectData::Key {
            values: Vec::new(),
            children: HashMap::new(),
        },
    ) {
        Ok((_, obj)) => {
            obj.permanent.store(true, Ordering::Relaxed);
            Some(obj)
        }
        Err(_) => mgr.resolve(path),
    }
}

/// Set a value directly on a Key object (no handle, no journal, no
/// hive-load hook). Used by materialization to copy base values in.
fn set_value_direct(obj: &Arc<Object>, name: &str, ty: u32, data: &[u8]) {
    let mut d = obj.data.lock().unwrap();
    if let ObjectData::Key { values, .. } = &mut *d {
        let key = name.to_lowercase();
        if let Some(v) = values.iter_mut().find(|(n, _, _)| n.to_lowercase() == key) {
            v.1 = ty;
            v.2 = data.to_vec();
        } else {
            values.push((name.to_string(), ty, data.to_vec()));
        }
    }
}

/// Copy a hive key's values into its in-memory object (once per key).
/// No-op when the key is not hive-backed or its values are already
/// loaded. `path` is the full NT path.
fn load_hive_values_for_path(path: &str) {
    if crate::reg_hive::values_loaded(path) {
        return;
    }
    let loaded =
        crate::reg_hive::with_hive(path, |hive, rel| hive.list_values(rel).unwrap_or_default());
    if let Some(values) = loaded {
        if let Some(obj) = {
            let mgr = manager().lock().unwrap();
            mgr.resolve(path)
        } {
            for (name, ty, data) in &values {
                set_value_direct(&obj, name, *ty, data);
            }
        }
    }
    crate::reg_hive::mark_values_loaded(path);
}

/// Load a handle's key values from its hive (once per key). No-op for
/// a bad handle or a non-hive-backed key.
fn load_hive_values_for_handle(h: Handle) {
    if let Ok(obj) = key_object(h) {
        if let Some(path) = obj.name.clone() {
            load_hive_values_for_path(&path);
        }
    }
}

/// Create the in-memory Key objects for a hive key's direct subkeys
/// (values stay unloaded until queried). No-op when the key is not
/// hive-backed. `path` is the full NT path.
fn materialize_hive_children_for_path(path: &str) {
    let subkeys = match crate::reg_hive::with_hive(path, |hive, rel| {
        hive.list_subkeys(rel).unwrap_or_default()
    }) {
        Some(s) => s,
        None => return,
    };
    for name in &subkeys {
        let child = format!("{}\\{}", path, name);
        // Already there (app-created or materialized) is fine.
        if manager().lock().unwrap().resolve(&child).is_none() {
            create_key_object(&child);
        }
    }
}

/// Create the in-memory Key objects for a handle's key's direct
/// subkeys. No-op for a bad handle or a non-hive-backed key.
fn materialize_hive_children_for_handle(h: Handle) {
    if let Ok(obj) = key_object(h) {
        if let Some(path) = obj.name.clone() {
            materialize_hive_children_for_path(&path);
        }
    }
}

/// Materialize a hive key into the in-memory registry: create every
/// missing ancestor from the mount root down, then load this key's
/// values. Returns true when the key now exists in-memory (it already
/// did, or it was materialized from a hive). False when the key is in
/// neither.
fn ensure_hive_key(path: &str) -> bool {
    {
        let mgr = manager().lock().unwrap();
        if mgr.resolve(path).is_some() {
            return true;
        }
    }
    // The hive must actually contain the key; otherwise there is
    // nothing to materialize (an app-created key under a hive prefix
    // is created by create_key, not here).
    let in_hive =
        crate::reg_hive::with_hive(path, |hive, rel| hive.open_key(rel).is_ok()).unwrap_or(false);
    if !in_hive {
        return false;
    }
    // Create the chain top-down (parent before child — create_object
    // requires the parent to exist). Levels above the mount root
    // already exist (\Registry, \Registry\Machine, \Registry\User).
    let comps: Vec<&str> = path.split('\\').filter(|s| !s.is_empty()).collect();
    let mut cur = String::new();
    for comp in &comps {
        cur.push('\\');
        cur.push_str(comp);
        if manager().lock().unwrap().resolve(&cur).is_none() {
            create_key_object(&cur);
        }
    }
    load_hive_values_for_path(path);
    true
}

/// Materialize the parent chain of `path` from its hive (the parent
/// itself, not `path`). True when the parent now exists in-memory.
fn ensure_hive_parent(path: &str) -> bool {
    match path.rfind('\\') {
        Some(i) if i > 0 => ensure_hive_key(&path[..i]),
        _ => false,
    }
}

// ------------------------------------------------------------ core API

/// Resolve a key name to its full NT path. Absolute names (leading `\`)
/// are used as-is; relative names resolve under the RootDirectory handle,
/// which must reference a Key object.
fn resolve_key_path(name: &str, root: Handle) -> Result<String, u64> {
    if name.starts_with('\\') {
        return Ok(name.to_string());
    }
    if root == 0 {
        return Err(STATUS_INVALID_PARAMETER);
    }
    let mgr = manager().lock().unwrap();
    let obj = mgr.reference_by_handle(root).ok_or(STATUS_INVALID_HANDLE)?;
    if obj.ty != ObjectType::Key {
        return Err(STATUS_OBJECT_TYPE_MISMATCH);
    }
    let base = obj.name.clone().unwrap_or_default();
    Ok(format!("{}\\{}", base, name))
}

/// Reference the Key object a handle points at. A handle the table does
/// not hold is STATUS_INVALID_HANDLE; a handle to a non-Key object is
/// STATUS_OBJECT_TYPE_MISMATCH.
fn key_object(h: Handle) -> Result<Arc<Object>, u64> {
    let mgr = manager().lock().unwrap();
    match mgr.reference_by_handle(h) {
        None => Err(STATUS_INVALID_HANDLE),
        Some(o) if o.ty == ObjectType::Key => Ok(o),
        Some(_) => Err(STATUS_OBJECT_TYPE_MISMATCH),
    }
}

/// Create a key, or open it if it already exists. Returns
/// (status, handle, disposition). A missing parent is
/// STATUS_OBJECT_NAME_NOT_FOUND; a leaf that exists as a non-Key object
/// is STATUS_OBJECT_NAME_COLLISION.
///
/// A key that lives in a mounted hive is materialized first, so it
/// reports REG_OPENED_EXISTING_KEY (not REG_CREATED_NEW_KEY) and its
/// base values are present. A key an app creates under a hive prefix
/// is a persistent overlay entry (permanent, journaled); elsewhere it
/// keeps the existing temporary semantics.
pub fn create_key(path: &str) -> (u64, Option<Handle>, u32) {
    ensure_hive_key(path);
    for attempt in 0..2 {
        let mut mgr = manager().lock().unwrap();
        match mgr.create_object(
            ObjectType::Key,
            Some(path),
            ObjectData::Key {
                values: Vec::new(),
                children: HashMap::new(),
            },
        ) {
            Ok((h, obj)) => {
                let backed = crate::reg_hive::is_hive_backed(path);
                if backed {
                    obj.permanent.store(true, Ordering::Relaxed);
                }
                drop(mgr);
                if backed {
                    crate::reg_hive::journal_create(path);
                }
                return (STATUS_SUCCESS, Some(h), REG_CREATED_NEW_KEY);
            }
            Err(STATUS_OBJECT_NAME_COLLISION) => {
                // Leaf exists: open it if it is a key, else the collision stands.
                let is_key = mgr
                    .resolve(path)
                    .map(|o| o.ty == ObjectType::Key)
                    .unwrap_or(false);
                drop(mgr);
                if is_key {
                    match open_key(path) {
                        Ok(h) => return (STATUS_SUCCESS, Some(h), REG_OPENED_EXISTING_KEY),
                        Err(s) => return (s, None, 0),
                    }
                } else {
                    return (STATUS_OBJECT_NAME_COLLISION, None, 0);
                }
            }
            Err(s) => {
                drop(mgr);
                // Missing parent: the parent may live in a hive.
                // Materialize it once, then retry.
                if s == STATUS_OBJECT_NAME_NOT_FOUND && attempt == 0 && ensure_hive_parent(path) {
                    continue;
                }
                return (s, None, 0);
            }
        }
    }
    (STATUS_OBJECT_NAME_NOT_FOUND, None, 0)
}

/// Open an existing key by path. Missing name is
/// STATUS_OBJECT_NAME_NOT_FOUND; a non-Key object at the path is
/// STATUS_OBJECT_TYPE_MISMATCH. A key that lives in a mounted hive is
/// materialized on first open.
pub fn open_key(path: &str) -> Result<Handle, u64> {
    match open_key_inner(path) {
        Err(STATUS_OBJECT_NAME_NOT_FOUND) if ensure_hive_key(path) => open_key_inner(path),
        other => other,
    }
}

/// Open a key that already exists in-memory (no hive fallback).
fn open_key_inner(path: &str) -> Result<Handle, u64> {
    let mut mgr = manager().lock().unwrap();
    let (h, obj) = mgr.open_by_name(path)?;
    if obj.ty != ObjectType::Key {
        // Wrong type: undo the open so the handle does not leak.
        mgr.close_handle(h);
        return Err(STATUS_OBJECT_TYPE_MISMATCH);
    }
    Ok(h)
}

/// Set a value on a key (create or replace; value names are
/// case-insensitive). The empty name is the key's default value.
/// On a hive-backed key the base values are loaded first, so the
/// write overlays them instead of shadowing them; the write is
/// journaled (overlay only — the hive file is never touched).
pub fn set_value(h: Handle, name: &str, ty: u32, data: &[u8]) -> u64 {
    load_hive_values_for_handle(h);
    let obj = match key_object(h) {
        Ok(o) => o,
        Err(s) => return s,
    };
    set_value_direct(&obj, name, ty, data);
    if let Some(path) = obj.name.clone() {
        if crate::reg_hive::is_hive_backed(&path) {
            crate::reg_hive::journal_set(&path, name, ty, data);
        }
    }
    STATUS_SUCCESS
}

/// Query one value: (type, data bytes). A missing value is
/// STATUS_OBJECT_NAME_NOT_FOUND. On a hive-backed key the base values
/// are loaded on first miss, so a value that lives in the hive is
/// found without the caller knowing it was not in-memory yet.
pub fn query_value(h: Handle, name: &str) -> Result<(u32, Vec<u8>), u64> {
    match query_value_inner(h, name) {
        Err(STATUS_OBJECT_NAME_NOT_FOUND) => {
            load_hive_values_for_handle(h);
            match query_value_inner(h, name) {
                Err(STATUS_OBJECT_NAME_NOT_FOUND) => query_oracle_value(h, name),
                other => other,
            }
        }
        other => other,
    }
}

/// Read a missing registry value from an opt-in Windows oracle VM.
fn query_oracle_value(h: Handle, name: &str) -> Result<(u32, Vec<u8>), u64> {
    let obj = key_object(h)?;
    let nt_path = obj.name.clone().unwrap_or_default();
    let guest_path = if let Some(rest) = nt_path.strip_prefix(r"\Registry\Machine\") {
        format!(r"HKLM\{}", rest)
    } else if let Some(rest) = nt_path.strip_prefix(r"\Registry\User\") {
        format!(r"HKCU\{}", rest)
    } else {
        return Err(STATUS_OBJECT_NAME_NOT_FOUND);
    };
    let text = if let Some(value) = crate::norn::learned_oracle_value(&guest_path, name) {
        value
    } else {
        let transport = match crate::oracle::OracleTransport::from_environment() {
            Some(t) => t,
            None => return Err(STATUS_OBJECT_NAME_NOT_FOUND),
        };
        let response = crate::oracle::query_registry_value(&transport, &guest_path, name)
            .map_err(|error| {
                eprintln!("nanokrnl: oracle registry query failed: {}", error);
                STATUS_UNSUCCESSFUL
            })?;
        let value = crate::oracle::parse_registry_string_response(&response).ok_or_else(|| {
            eprintln!("nanokrnl: oracle returned an invalid registry response");
            STATUS_UNSUCCESSFUL
        })?;
        crate::norn::oracle_observation(&guest_path, name, &value);
        value
    };
    let mut data = Vec::new();
    for unit in text.encode_utf16() {
        data.extend_from_slice(&unit.to_le_bytes());
    }
    data.extend_from_slice(&0u16.to_le_bytes());
    set_value_direct(&obj, name, REG_SZ, &data);
    Ok((REG_SZ, data))
}

/// Query one value from the in-memory object only (no hive fallback).
fn query_value_inner(h: Handle, name: &str) -> Result<(u32, Vec<u8>), u64> {
    let obj = key_object(h)?;
    let d = obj.data.lock().unwrap();
    match &*d {
        ObjectData::Key { values, .. } => {
            let key = name.to_lowercase();
            values
                .iter()
                .find(|(n, _, _)| n.to_lowercase() == key)
                .map(|(_, ty, data)| (*ty, data.clone()))
                .ok_or(STATUS_OBJECT_NAME_NOT_FOUND)
        }
        _ => Err(STATUS_OBJECT_TYPE_MISMATCH),
    }
}

/// Delete one value. A missing value is STATUS_OBJECT_NAME_NOT_FOUND.
/// On a hive-backed key the base values are loaded first, so deleting
/// a base value actually removes it (overlay tombstone); the deletion
/// is journaled.
pub fn delete_value(h: Handle, name: &str) -> u64 {
    load_hive_values_for_handle(h);
    let obj = match key_object(h) {
        Ok(o) => o,
        Err(s) => return s,
    };
    let mut d = obj.data.lock().unwrap();
    match &mut *d {
        ObjectData::Key { values, .. } => {
            let key = name.to_lowercase();
            match values.iter().position(|(n, _, _)| n.to_lowercase() == key) {
                Some(i) => {
                    values.remove(i);
                    drop(d);
                    if let Some(path) = obj.name.clone() {
                        if crate::reg_hive::is_hive_backed(&path) {
                            crate::reg_hive::journal_delete_value(&path, name);
                        }
                    }
                    STATUS_SUCCESS
                }
                None => STATUS_OBJECT_NAME_NOT_FOUND,
            }
        }
        _ => STATUS_OBJECT_TYPE_MISMATCH,
    }
}

/// All values of a key, in insertion order: (name, type, data).
/// On a hive-backed key the base values are loaded first.
pub fn enumerate_values(h: Handle) -> Result<Vec<(String, u32, Vec<u8>)>, u64> {
    load_hive_values_for_handle(h);
    let obj = key_object(h)?;
    let d = obj.data.lock().unwrap();
    match &*d {
        ObjectData::Key { values, .. } => Ok(values.clone()),
        _ => Err(STATUS_OBJECT_TYPE_MISMATCH),
    }
}

/// Subkey leaf names, sorted (deterministic enumeration order).
/// On a hive-backed key the hive's subkeys are materialized first,
/// so enumeration sees the hive's children, not just the ones an
/// app has opened before.
pub fn enumerate_subkeys(h: Handle) -> Result<Vec<String>, u64> {
    materialize_hive_children_for_handle(h);
    let obj = key_object(h)?;
    let d = obj.data.lock().unwrap();
    match &*d {
        ObjectData::Key { children, .. } => {
            let mut names: Vec<String> = children
                .values()
                .filter(|o| o.ty == ObjectType::Key)
                .filter_map(|o| {
                    o.name
                        .as_ref()
                        .and_then(|p| p.rsplit('\\').next().map(|s| s.to_string()))
                })
                .collect();
            names.sort();
            Ok(names)
        }
        _ => Err(STATUS_OBJECT_TYPE_MISMATCH),
    }
}

/// Key information: leaf name, subkey/value counts, and the maxima the
/// KEY_FULL_INFORMATION struct reports.
pub struct KeyInfo {
    pub name: String,
    pub subkeys: u32,
    pub values: u32,
    pub max_name_len: u32,
    pub max_value_name_len: u32,
    pub max_value_len: u32,
}

fn key_info_of(obj: &Arc<Object>) -> Option<KeyInfo> {
    let leaf = obj
        .name
        .as_ref()?
        .rsplit('\\')
        .next()
        .unwrap_or("")
        .to_string();
    let d = obj.data.lock().unwrap();
    match &*d {
        ObjectData::Key { values, children } => {
            let subkey_names: Vec<&str> = children
                .values()
                .filter(|o| o.ty == ObjectType::Key)
                .filter_map(|o| o.name.as_ref().and_then(|p| p.rsplit('\\').next()))
                .collect();
            Some(KeyInfo {
                name: leaf,
                subkeys: subkey_names.len() as u32,
                values: values.len() as u32,
                max_name_len: subkey_names
                    .iter()
                    .map(|s| s.chars().count() as u32)
                    .max()
                    .unwrap_or(0),
                max_value_name_len: values
                    .iter()
                    .map(|(n, _, _)| n.chars().count() as u32)
                    .max()
                    .unwrap_or(0),
                max_value_len: values
                    .iter()
                    .map(|(_, _, d)| d.len() as u32)
                    .max()
                    .unwrap_or(0),
            })
        }
        _ => None,
    }
}

/// Query a key's information. On a hive-backed key the base values
/// and subkeys are materialized first, so the counts are complete.
pub fn query_key(h: Handle) -> Result<KeyInfo, u64> {
    load_hive_values_for_handle(h);
    materialize_hive_children_for_handle(h);
    let obj = key_object(h)?;
    key_info_of(&obj).ok_or(STATUS_OBJECT_TYPE_MISMATCH)
}

// ------------------------------------------------------------ guest-memory helpers

/// Write a u32 into guest memory at `base + off` (unaligned-safe).
unsafe fn write_u32(base: *mut u8, off: usize, v: u32) {
    std::ptr::write_unaligned(base.add(off) as *mut u32, v);
}

/// Write a u64 into guest memory at `base + off` (unaligned-safe).
unsafe fn write_u64(base: *mut u8, off: usize, v: u64) {
    std::ptr::write_unaligned(base.add(off) as *mut u64, v);
}

/// Copy UTF-16 units into guest memory at `dst`.
unsafe fn copy_utf16(dst: *mut u8, units: &[u16]) {
    std::ptr::copy_nonoverlapping(units.as_ptr(), dst as *mut u16, units.len());
}

/// Write *ResultLength if the pointer is non-null, then return `status`.
fn write_result_len(ptr: u64, len: u32, status: u64) -> u64 {
    if ptr != 0 {
        unsafe {
            *(ptr as *mut u32) = len;
        }
    }
    status
}

/// Fill a KEY_VALUE_*_INFORMATION struct for one value into the guest
/// buffer. Buffer too small for the fixed part is
/// STATUS_INFO_LENGTH_MISMATCH; too small for the whole struct is
/// STATUS_BUFFER_OVERFLOW (with *ResultLength = required bytes).
fn fill_value_info(
    class: u32,
    name: &str,
    ty: u32,
    data: &[u8],
    out: *mut u8,
    len: usize,
    result_len: u64,
) -> u64 {
    let name_utf16: Vec<u16> = name.encode_utf16().collect();
    let name_bytes = (name_utf16.len() * 2) as u32;
    match class {
        KEY_VALUE_BASIC_INFORMATION => {
            let required = 12 + name_bytes;
            if len < required as usize {
                return write_result_len(result_len, required, STATUS_BUFFER_OVERFLOW);
            }
            unsafe {
                write_u32(out, 0, 0); // TitleIndex
                write_u32(out, 4, ty);
                write_u32(out, 8, name_bytes);
                copy_utf16(out.add(12), &name_utf16);
            }
            write_result_len(result_len, required, STATUS_SUCCESS)
        }
        KEY_VALUE_FULL_INFORMATION => {
            let data_offset = 20 + name_bytes;
            let required = data_offset + data.len() as u32;
            if len < required as usize {
                return write_result_len(result_len, required, STATUS_BUFFER_OVERFLOW);
            }
            unsafe {
                write_u32(out, 0, 0); // TitleIndex
                write_u32(out, 4, ty);
                write_u32(out, 8, data_offset);
                write_u32(out, 12, data.len() as u32);
                write_u32(out, 16, name_bytes);
                copy_utf16(out.add(20), &name_utf16);
                std::ptr::copy_nonoverlapping(
                    data.as_ptr(),
                    out.add(data_offset as usize),
                    data.len(),
                );
            }
            write_result_len(result_len, required, STATUS_SUCCESS)
        }
        KEY_VALUE_PARTIAL_INFORMATION => {
            let required = 12 + data.len() as u32;
            if len < required as usize {
                return write_result_len(result_len, required, STATUS_BUFFER_OVERFLOW);
            }
            unsafe {
                write_u32(out, 0, 0); // TitleIndex
                write_u32(out, 4, ty);
                write_u32(out, 8, data.len() as u32);
                std::ptr::copy_nonoverlapping(data.as_ptr(), out.add(12), data.len());
            }
            write_result_len(result_len, required, STATUS_SUCCESS)
        }
        _ => STATUS_INVALID_PARAMETER,
    }
}

/// Fill a KEY_*_INFORMATION struct for one key into the guest buffer.
/// LastWriteTime is 0 (not tracked yet); KEY_FULL_INFORMATION is 44 bytes.
fn fill_key_info(class: u32, info: &KeyInfo, out: *mut u8, len: usize, result_len: u64) -> u64 {
    let name_utf16: Vec<u16> = info.name.encode_utf16().collect();
    let name_bytes = (name_utf16.len() * 2) as u32;
    match class {
        KEY_BASIC_INFORMATION => {
            let required = 16 + name_bytes;
            if len < required as usize {
                return write_result_len(result_len, required, STATUS_BUFFER_OVERFLOW);
            }
            unsafe {
                write_u64(out, 0, 0); // LastWriteTime
                write_u32(out, 8, 0); // TitleIndex
                write_u32(out, 12, name_bytes);
                copy_utf16(out.add(16), &name_utf16);
            }
            write_result_len(result_len, required, STATUS_SUCCESS)
        }
        KEY_NODE_INFORMATION => {
            let required = 24 + name_bytes;
            if len < required as usize {
                return write_result_len(result_len, required, STATUS_BUFFER_OVERFLOW);
            }
            unsafe {
                write_u64(out, 0, 0); // LastWriteTime
                write_u32(out, 8, 0); // TitleIndex
                write_u32(out, 12, 0); // ClassOffset
                write_u32(out, 16, 0); // ClassLength
                write_u32(out, 20, name_bytes);
                copy_utf16(out.add(24), &name_utf16);
            }
            write_result_len(result_len, required, STATUS_SUCCESS)
        }
        KEY_FULL_INFORMATION => {
            let required = 44;
            if len < required as usize {
                return write_result_len(result_len, required, STATUS_BUFFER_OVERFLOW);
            }
            unsafe {
                write_u64(out, 0, 0); // LastWriteTime
                write_u32(out, 8, 0); // TitleIndex
                write_u32(out, 12, 0); // ClassOffset
                write_u32(out, 16, 0); // ClassLength
                write_u32(out, 20, info.subkeys);
                write_u32(out, 24, info.max_name_len);
                write_u32(out, 28, 0); // MaxClassLen
                write_u32(out, 32, info.values);
                write_u32(out, 36, info.max_value_name_len);
                write_u32(out, 40, info.max_value_len);
            }
            write_result_len(result_len, required, STATUS_SUCCESS)
        }
        _ => STATUS_INVALID_PARAMETER,
    }
}

// ------------------------------------------------------------ syscall handlers

/// Read the OBJECT_ATTRIBUTES at `ptr` (guest memory) and return the full
/// key path: absolute names as-is, relative names resolved under the
/// RootDirectory key handle.
fn key_path_from_attrs(ptr: u64) -> Result<String, u64> {
    if ptr == 0 {
        return Err(STATUS_INVALID_PARAMETER);
    }
    unsafe {
        let attrs = &*(ptr as *const ObjectAttributes);
        if attrs.object_name.is_null() {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let name = read_unicode_string(attrs.object_name).ok_or(STATUS_INVALID_PARAMETER)?;
        resolve_key_path(&name, attrs.root_directory)
    }
}

/// NtCreateKey: arg1 = *KeyHandle (out), arg2 = DesiredAccess (ignored),
/// arg3 = *ObjectAttributes, arg4 = TitleIndex (ignored),
/// arg5 = *Class (ignored), arg6 = CreateOptions (ignored),
/// arg7 = *Disposition (out, optional).
pub fn nt_create_key(args: NtArgs) -> u64 {
    if args.arg1 == 0 || args.arg3 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let path = match key_path_from_attrs(args.arg3) {
        Ok(p) => p,
        Err(s) => return s,
    };
    let (status, handle, disposition) = create_key(&path);
    if status != STATUS_SUCCESS {
        return status;
    }
    unsafe {
        *(args.arg1 as *mut u64) = handle.unwrap_or(0);
        let disp_ptr = args.stack_arg(2);
        if disp_ptr != 0 {
            *(disp_ptr as *mut u32) = disposition;
        }
    }
    STATUS_SUCCESS
}

/// NtOpenKey: arg1 = *KeyHandle (out), arg2 = DesiredAccess (ignored),
/// arg3 = *ObjectAttributes.
pub fn nt_open_key(args: NtArgs) -> u64 {
    if args.arg1 == 0 || args.arg3 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let path = match key_path_from_attrs(args.arg3) {
        Ok(p) => p,
        Err(s) => return s,
    };
    match open_key(&path) {
        Ok(h) => {
            unsafe {
                *(args.arg1 as *mut u64) = h;
            }
            STATUS_SUCCESS
        }
        Err(s) => s,
    }
}

/// NtSetValueKey: arg1 = KeyHandle, arg2 = *ValueName, arg3 = TitleIndex
/// (ignored), arg4 = Type, arg5 = *Data, arg6 = DataSize.
pub fn nt_set_value_key(args: NtArgs) -> u64 {
    let name = match read_unicode_string(args.arg2 as *mut UnicodeString) {
        Some(n) => n,
        None => return STATUS_INVALID_PARAMETER,
    };
    let ty = args.arg4 as u32;
    let data_ptr = args.stack_arg(0) as *const u8;
    let data_len = args.stack_arg(1) as usize;
    if data_len > 0 && data_ptr.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    let data: &[u8] = if data_len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data_ptr, data_len) }
    };
    set_value(args.arg1, &name, ty, data)
}

/// NtQueryValueKey: arg1 = KeyHandle, arg2 = *ValueName,
/// arg3 = KeyValueInformationClass, arg4 = *KeyValueInformation (out),
/// arg5 = Length, arg6 = *ResultLength (out).
pub fn nt_query_value_key(args: NtArgs) -> u64 {
    let name = match read_unicode_string(args.arg2 as *mut UnicodeString) {
        Some(n) => n,
        None => return STATUS_INVALID_PARAMETER,
    };
    let (ty, data) = match query_value(args.arg1, &name) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let out = args.arg4 as *mut u8;
    if out.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    let len = args.stack_arg(0) as usize;
    let result_len = args.stack_arg(1);
    fill_value_info(args.arg3 as u32, &name, ty, &data, out, len, result_len)
}

/// NtEnumerateValueKey: arg1 = KeyHandle, arg2 = Index,
/// arg3 = KeyValueInformationClass, arg4 = *KeyValueInformation (out),
/// arg5 = Length, arg6 = *ResultLength (out). Index past the last value
/// is STATUS_NO_MORE_ENTRIES.
pub fn nt_enumerate_value_key(args: NtArgs) -> u64 {
    let values = match enumerate_values(args.arg1) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let idx = args.arg2 as usize;
    if idx >= values.len() {
        return STATUS_NO_MORE_ENTRIES;
    }
    let (name, ty, data) = &values[idx];
    let out = args.arg4 as *mut u8;
    if out.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    let len = args.stack_arg(0) as usize;
    let result_len = args.stack_arg(1);
    fill_value_info(args.arg3 as u32, name, *ty, data, out, len, result_len)
}

/// NtEnumerateKey: arg1 = KeyHandle, arg2 = Index,
/// arg3 = KeyInformationClass, arg4 = *KeyInformation (out),
/// arg5 = Length, arg6 = *ResultLength (out). Index past the last subkey
/// is STATUS_NO_MORE_ENTRIES.
pub fn nt_enumerate_key(args: NtArgs) -> u64 {
    let parent = match key_object(args.arg1) {
        Ok(o) => o,
        Err(s) => return s,
    };
    let names = match enumerate_subkeys(args.arg1) {
        Ok(n) => n,
        Err(s) => return s,
    };
    let idx = args.arg2 as usize;
    if idx >= names.len() {
        return STATUS_NO_MORE_ENTRIES;
    }
    let leaf = &names[idx];
    let out = args.arg4 as *mut u8;
    if out.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    let len = args.stack_arg(0) as usize;
    let result_len = args.stack_arg(1);
    let class = args.arg3 as u32;
    let info = if class == KEY_FULL_INFORMATION {
        // Full needs the child key's counts: resolve the child object.
        // On a hive-backed child, load its base values and subkeys
        // first, or the counts would read 0.
        let parent_path = parent.name.clone().unwrap_or_default();
        let child_path = format!("{}\\{}", parent_path, leaf);
        load_hive_values_for_path(&child_path);
        materialize_hive_children_for_path(&child_path);
        let info = {
            let mgr = manager().lock().unwrap();
            mgr.resolve(&child_path).and_then(|o| key_info_of(&o))
        };
        match info {
            Some(i) => i,
            None => return STATUS_OBJECT_NAME_NOT_FOUND,
        }
    } else {
        KeyInfo {
            name: leaf.clone(),
            subkeys: 0,
            values: 0,
            max_name_len: 0,
            max_value_name_len: 0,
            max_value_len: 0,
        }
    };
    fill_key_info(class, &info, out, len, result_len)
}

/// NtQueryKey: arg1 = KeyHandle, arg2 = KeyInformationClass,
/// arg3 = *KeyInformation (out), arg4 = Length,
/// arg5 = *ResultLength (out).
pub fn nt_query_key(args: NtArgs) -> u64 {
    let info = match query_key(args.arg1) {
        Ok(i) => i,
        Err(s) => return s,
    };
    let out = args.arg3 as *mut u8;
    if out.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    let len = args.arg4 as usize;
    let result_len = args.stack_arg(0);
    fill_key_info(args.arg2 as u32, &info, out, len, result_len)
}

/// NtDeleteValueKey: arg1 = KeyHandle, arg2 = *ValueName.
pub fn nt_delete_value_key(args: NtArgs) -> u64 {
    let name = match read_unicode_string(args.arg2 as *mut UnicodeString) {
        Some(n) => n,
        None => return STATUS_INVALID_PARAMETER,
    };
    delete_value(args.arg1, &name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reg_hive;

    /// The genuine SOFTWARE hive, mounted (idempotent). Returns false
    /// when no test hive dir exists, so the test can skip cleanly.
    fn mount_hives() -> bool {
        init_registry();
        reg_hive::mount_test_hives().is_some()
    }

    /// FNV-1a over a file's bytes + length: cheap proof the hive file
    /// was not modified (any write changes bytes or length).
    fn file_fingerprint(path: &std::path::Path) -> (u64, u64) {
        let data = std::fs::read(path).unwrap_or_default();
        let mut h: u64 = 0xcbf29ce484222325;
        for b in &data {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        (data.len() as u64, h)
    }

    /// The real CurrentVersion key in the genuine SOFTWARE hive.
    const CV: &str = r"\Registry\Machine\SOFTWARE\Microsoft\Windows NT\CurrentVersion";

    #[test]
    fn hive_read_through_real_key_and_value() {
        if !mount_hives() {
            eprintln!("SKIPPED: no test hive dir (set RUSTYTREE_TEST_HIVES)");
            return;
        }
        // Open the real key (materialized from the hive on first open).
        let h = open_key(CV).expect("open real CurrentVersion");
        // CurrentBuildNumber is a REG_SZ "19045" in the genuine hive.
        let (ty, data) = query_value(h, "CurrentBuildNumber").expect("CurrentBuildNumber");
        assert_eq!(ty, REG_SZ);
        let s = String::from_utf16_lossy(
            &data
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect::<Vec<u16>>(),
        );
        assert_eq!(s.trim_end_matches('\0'), "19045");
        // ProductName is a real REG_SZ.
        let (ty, data) = query_value(h, "ProductName").expect("ProductName");
        assert_eq!(ty, REG_SZ);
        let s = String::from_utf16_lossy(
            &data
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect::<Vec<u16>>(),
        );
        assert!(s.contains("Windows"), "ProductName {:?}", s);
        // CurrentMajorVersionNumber is a REG_DWORD 10.
        let (ty, data) = query_value(h, "CurrentMajorVersionNumber").expect("major");
        assert_eq!(ty, REG_DWORD);
        assert_eq!(u32::from_le_bytes([data[0], data[1], data[2], data[3]]), 10);
        // A value that does not exist is NOT_FOUND (not a phantom).
        assert!(matches!(
            query_value(h, "NoSuchValue12345"),
            Err(s) if s == STATUS_OBJECT_NAME_NOT_FOUND
        ));
        assert_eq!(crate::ob::close_handle_global(h), STATUS_SUCCESS);
    }

    #[test]
    fn hive_read_through_enumerate() {
        if !mount_hives() {
            eprintln!("SKIPPED: no test hive dir (set RUSTYTREE_TEST_HIVES)");
            return;
        }
        let h = open_key(CV).expect("open real CurrentVersion");
        let subs = enumerate_subkeys(h).expect("enumerate subkeys");
        assert!(subs.len() >= 50, "subkeys {}", subs.len());
        assert!(
            subs.iter().any(|s| s.eq_ignore_ascii_case("AeDebug")),
            "AeDebug among subkeys"
        );
        let vals = enumerate_values(h).expect("enumerate values");
        assert!(vals.len() >= 20, "values {}", vals.len());
        assert!(
            vals.iter()
                .any(|(n, _, _)| n.eq_ignore_ascii_case("ProductName")),
            "ProductName among values"
        );
        // KeyFullInformation counts are complete (values + subkeys).
        let info = query_key(h).expect("query key");
        assert_eq!(info.values as usize, vals.len());
        assert_eq!(info.subkeys as usize, subs.len());
        assert_eq!(crate::ob::close_handle_global(h), STATUS_SUCCESS);
    }

    #[test]
    fn hive_create_reports_opened_existing() {
        if !mount_hives() {
            eprintln!("SKIPPED: no test hive dir (set RUSTYTREE_TEST_HIVES)");
            return;
        }
        // A key that lives in the hive reports OPENED_EXISTING, not NEW.
        let (s, h, disp) = create_key(CV);
        assert_eq!(s, STATUS_SUCCESS);
        assert_eq!(disp, REG_OPENED_EXISTING_KEY);
        assert!(h.is_some());
        let h = h.unwrap();
        assert_eq!(crate::ob::close_handle_global(h), STATUS_SUCCESS);
    }

    #[test]
    fn hive_missing_key_not_found() {
        if !mount_hives() {
            eprintln!("SKIPPED: no test hive dir (set RUSTYTREE_TEST_HIVES)");
            return;
        }
        // A key in neither the overlay nor the hive is NOT_FOUND, and
        // opening it must not create phantom objects.
        assert!(matches!(
            open_key(r"\Registry\Machine\SOFTWARE\NoSuchKey12345"),
            Err(s) if s == STATUS_OBJECT_NAME_NOT_FOUND
        ));
        assert!(matches!(
            open_key(r"\Registry\Machine\SOFTWARE\Microsoft\NoSuchKey12345"),
            Err(s) if s == STATUS_OBJECT_NAME_NOT_FOUND
        ));
    }

    #[test]
    fn hive_overlay_write_and_hive_unchanged() {
        if !mount_hives() {
            eprintln!("SKIPPED: no test hive dir (set RUSTYTREE_TEST_HIVES)");
            return;
        }
        let Some(dir) = reg_hive::test_hive_dir() else {
            eprintln!("SKIPPED: no test hive dir");
            return;
        };
        let sw_path = dir.join("SOFTWARE");
        let before = file_fingerprint(&sw_path);
        // Overwrite a BASE value (overlay shadows it) and add a new one.
        let h = open_key(CV).expect("open real CurrentVersion");
        let new_build = "99999\0".encode_utf16().collect::<Vec<u16>>();
        let new_bytes: Vec<u8> = new_build.iter().flat_map(|u| u.to_le_bytes()).collect();
        assert_eq!(
            set_value(h, "CurrentBuildNumber", REG_SZ, &new_bytes),
            STATUS_SUCCESS
        );
        assert_eq!(
            set_value(h, "RegHiveOverlayTest", REG_DWORD, &1234u32.to_le_bytes()),
            STATUS_SUCCESS
        );
        // Reads see the overlay values.
        let (ty, data) = query_value(h, "CurrentBuildNumber").expect("overlay build");
        assert_eq!(ty, REG_SZ);
        let s = String::from_utf16_lossy(
            &data
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect::<Vec<u16>>(),
        );
        assert_eq!(s.trim_end_matches('\0'), "99999");
        let (ty, data) = query_value(h, "RegHiveOverlayTest").expect("overlay new");
        assert_eq!(ty, REG_DWORD);
        assert_eq!(
            u32::from_le_bytes([data[0], data[1], data[2], data[3]]),
            1234
        );
        // The overlay survives handle close (permanent key) and re-open.
        assert_eq!(crate::ob::close_handle_global(h), STATUS_SUCCESS);
        let h2 = open_key(CV).expect("reopen CurrentVersion");
        let (_, data) = query_value(h2, "RegHiveOverlayTest").expect("overlay after reopen");
        assert_eq!(
            u32::from_le_bytes([data[0], data[1], data[2], data[3]]),
            1234
        );
        assert_eq!(crate::ob::close_handle_global(h2), STATUS_SUCCESS);
        // The hive file on disk is byte-identical.
        let after = file_fingerprint(&sw_path);
        assert_eq!(before, after, "SOFTWARE hive file must be unchanged");
        // Clean up the overlay entries so other tests see the base.
        let h3 = open_key(CV).expect("open for cleanup");
        assert_eq!(delete_value(h3, "RegHiveOverlayTest"), STATUS_SUCCESS);
        // Restore the base value (delete the overlay shadow, then the
        // base value must NOT come back within this run — the object
        // holds the overlay state; delete the shadow and re-set base.
        assert_eq!(delete_value(h3, "CurrentBuildNumber"), STATUS_SUCCESS);
        let base_build = "19045\0".encode_utf16().collect::<Vec<u16>>();
        let base_bytes: Vec<u8> = base_build.iter().flat_map(|u| u.to_le_bytes()).collect();
        assert_eq!(
            set_value(h3, "CurrentBuildNumber", REG_SZ, &base_bytes),
            STATUS_SUCCESS
        );
        assert_eq!(crate::ob::close_handle_global(h3), STATUS_SUCCESS);
        let after_cleanup = file_fingerprint(&sw_path);
        assert_eq!(before, after_cleanup, "hive still unchanged after cleanup");
    }

    #[test]
    fn hive_overlay_journal_persist_and_replay() {
        if !mount_hives() {
            eprintln!("SKIPPED: no test hive dir (set RUSTYTREE_TEST_HIVES)");
            return;
        }
        // A dedicated temp overlay dir (not cleaned up: other tests in
        // this process may still journal to it; it is under /tmp).
        let odir =
            std::env::temp_dir().join(format!("orakernel-reg-journal-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&odir);
        reg_hive::set_overlay_dir(odir.clone());
        let key = r"\Registry\Machine\SOFTWARE\RegHiveJournalTest";
        // Write an overlay key + values (journaled).
        let (s, h, disp) = create_key(key);
        assert_eq!(s, STATUS_SUCCESS);
        assert_eq!(disp, REG_CREATED_NEW_KEY);
        let h = h.unwrap();
        assert_eq!(
            set_value(h, "JVal", REG_DWORD, &77u32.to_le_bytes()),
            STATUS_SUCCESS
        );
        assert_eq!(crate::ob::close_handle_global(h), STATUS_SUCCESS);
        // The journal file has the CREATE + SET lines.
        let log = std::fs::read_to_string(odir.join("overlay.log")).expect("overlay.log exists");
        assert!(
            log.lines()
                .any(|l| l.starts_with("CREATE\t") && l.contains("RegHiveJournalTest")),
            "journal has CREATE: {}",
            log
        );
        assert!(
            log.lines()
                .any(|l| l.starts_with("SET\t") && l.contains("JVal")),
            "journal has SET: {}",
            log
        );
        // Simulate a cold restart: delete the in-memory overlay key,
        // then replay the journal and verify it comes back.
        {
            let mgr = manager().lock().unwrap();
            if let Some(obj) = mgr.resolve(key) {
                drop(mgr);
                let mut mgr = manager().lock().unwrap();
                mgr.delete_object(&obj);
            }
        }
        assert!(matches!(
            open_key(key),
            Err(s) if s == STATUS_OBJECT_NAME_NOT_FOUND
        ));
        let n = reg_hive::replay_overlay().expect("replay");
        assert!(n >= 2, "replayed {} entries", n);
        let h2 = open_key(key).expect("key back after replay");
        let (ty, data) = query_value(h2, "JVal").expect("JVal after replay");
        assert_eq!(ty, REG_DWORD);
        assert_eq!(u32::from_le_bytes([data[0], data[1], data[2], data[3]]), 77);
        assert_eq!(crate::ob::close_handle_global(h2), STATUS_SUCCESS);
        // Leave the key in place (it is an overlay entry under the
        // test hive mount; other tests use different paths).
    }
}
