//! RustyTree object-manager translator adapter (weekend punt, Friday proof).
//!
//! Vendored `nk-object` (`lib/object` from jgarzik/nk, MIT, sources
//! unmodified in `third_party/nk-object`) is the substrate: `tree.rs`
//! namespace + symlink walk, `handles.rs` handle slots, `query.rs`
//! `NtQueryObject` byte layouts. It deliberately has no lock, no
//! allocator, and no object bodies. This adapter supplies exactly that:
//! one `Mutex<State>`, the std allocator, `Arc<Object>` bodies, and a
//! Wine unixlib table (`NTSTATUS (*)(void *)` entries).
//!
//! Router rule (DeepSeek-graded): allowlist by (service, info class),
//! never route on STATUS_NOT_IMPLEMENTED/FIXME. Only
//! NtQueryObject(ObjectBasicInformation=0) and
//! NtQueryObject(ObjectNameInformation=1) are routed here; anything
//! else returns STATUS_NOT_SUPPORTED so Wine falls back to its server.
//! Wine keeps handle validation policy, security-descriptor ownership
//! and the access-check decision; this crate answers bytes for handles
//! it created. `descriptors.rs` is not used (skip per plan; descriptor
//! store is a later milestone).
//!
//! Labels: Neko local mode, not NK heart-backed, no guest/ISO. Linked
//! into Wine 12.0-rc2 ntdll (NtQueryObject basic/name, session-directory
//! allowlist validation); wineserver remains authoritative for handles,
//! access checks and object lifetime.

pub mod kernel_seam;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, OnceLock};

use nk_object::handles::{Attributes, HandleError, Handles};
#[cfg(test)]
use nk_object::handles::Mode;
use nk_object::query::{self, Basic};
use nk_object::tree::{Found, Options, Tree};

pub const STATUS_SUCCESS: i32 = 0;
pub const STATUS_INVALID_HANDLE: i32 = 0xC000_0008u32 as i32;
pub const STATUS_ACCESS_DENIED: i32 = 0xC000_0022u32 as i32;
pub const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;
pub const STATUS_NOT_SUPPORTED: i32 = 0xC000_00BBu32 as i32;
pub const STATUS_OBJECT_NAME_NOT_FOUND: i32 = 0xC000_0034u32 as i32;
pub const STATUS_OBJECT_NAME_INVALID: i32 = 0xC000_0033u32 as i32;
pub const STATUS_HANDLE_NOT_CLOSABLE: i32 = 0xC000_0235u32 as i32;
pub const STATUS_INSUFFICIENT_RESOURCES: i32 = 0xC000_009Au32 as i32;
pub const STATUS_ACCESS_VIOLATION: i32 = 0xC000_0005u32 as i32;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Object body the adapter owns. nk-object never looks inside it.
#[derive(Debug)]
pub struct Object {
    pub name: Vec<u16>,
    pub type_name: &'static str,
}

pub struct State {
    tree: Tree<Arc<Object>>,
    handles: Handles<Arc<Object>>,
}

impl State {
    fn new() -> Self {
        let mut tree = Tree::new();
        let opts = Options::new(true);
        // Namespace skeleton: session BaseNamedObjects per plan.
        let _ = tree.create_directory(None, &wide("\\BaseNamedObjects"), opts);
        let _ = tree.create_directory(None, &wide("\\Sessions"), opts);
        let _ = tree.create_directory(None, &wide("\\Sessions\\1"), opts);
        let _ = tree.create_directory(None, &wide("\\Sessions\\1\\BaseNamedObjects"), opts);
        let _ = tree.create_directory(None, &wide("\\GLOBAL??"), opts);
        State { tree, handles: Handles::new() }
    }

    /// Create a named test object in the tree and open a handle to it.
    fn insert_named(&mut self, path: &str, granted: u32, attrs: Attributes) -> Result<usize, i32> {
        let object = Arc::new(Object { name: wide(path), type_name: "Mutant" });
        self.tree
            .insert_object(None, &wide(path), Options::new(true), object.clone())
            .map_err(|_| STATUS_OBJECT_NAME_NOT_FOUND)?;
        self.handles.insert(object, granted, attrs).map_err(handle_status)
    }

    fn lookup_path(&self, path: &str) -> Result<String, i32> {
        match self.tree.lookup(None, &wide(path), Options::new(true)) {
            Ok(outcome) => match outcome.found {
                Found::Object(o) => Ok(String::from_utf16_lossy(&o.name)),
                Found::Directory(_) => Ok("<directory>".into()),
                Found::SymbolicLink(target, _) => {
                    Ok(format!("<link:{}>", String::from_utf16_lossy(target)))
                }
            },
            Err(_) => Err(STATUS_OBJECT_NAME_NOT_FOUND),
        }
    }
}

fn handle_status(e: HandleError) -> i32 {
    match e {
        HandleError::Invalid => STATUS_INVALID_HANDLE,
        HandleError::Denied => STATUS_ACCESS_DENIED,
        HandleError::Protected => STATUS_HANDLE_NOT_CLOSABLE,
        HandleError::NoMemory => STATUS_INSUFFICIENT_RESOURCES,
    }
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(State::new()))
}

// ---- unixlib parameter blocks (repr(C), mirrored in proof/caller.c) ----

#[repr(C)]
pub struct InsertParams {
    pub granted: u32,
    pub attributes: u32, // bit0 protect_from_close, bit1 inherit
    pub handle_out: *mut u64,
}

#[repr(C)]
pub struct QueryParams {
    pub handle: u64,
    pub info_class: u32, // 0 basic, 1 name; else STATUS_NOT_SUPPORTED
    pub buffer: *mut u8,
    pub length: u32,
    pub return_length: *mut u32,
}

#[repr(C)]
pub struct CloseParams {
    pub handle: u64,
}

pub type UnixlibEntry = Option<unsafe extern "C" fn(*mut c_void) -> i32>;

/// Entry indices. Wine side: __wine_unix_call(handle, NK_OM_*, params).
pub const NK_OM_INIT: usize = 0;
pub const NK_OM_INSERT_TEST: usize = 1;
pub const NK_OM_QUERY_OBJECT: usize = 2;
pub const NK_OM_CLOSE: usize = 3;

unsafe extern "C" fn nk_om_init(_params: *mut c_void) -> i32 {
    let st = state().lock().unwrap();
    // Namespace skeleton must answer before we claim success.
    match st.lookup_path("\\BaseNamedObjects") {
        Ok(_) => STATUS_SUCCESS,
        Err(s) => s,
    }
}

unsafe extern "C" fn nk_om_insert_test(params: *mut c_void) -> i32 {
    if params.is_null() {
        return STATUS_ACCESS_VIOLATION;
    }
    let p = &*(params as *const InsertParams);
    let attrs = Attributes {
        inherit: p.attributes & 0x02 != 0,
        protect_from_close: p.attributes & 0x01 != 0,
    };
    let mut st = state().lock().unwrap();
    // Unique-ish name per insert so repeated calls do not collide.
    let n = st.handles.count();
    let path = format!("\\BaseNamedObjects\\RustyTreeTest{n}");
    match st.insert_named(&path, p.granted, attrs) {
        Ok(index) => {
            if !p.handle_out.is_null() {
                *p.handle_out = index as u64;
            }
            STATUS_SUCCESS
        }
        Err(s) => s,
    }
}

unsafe extern "C" fn nk_om_query_object(params: *mut c_void) -> i32 {
    if params.is_null() {
        return STATUS_ACCESS_VIOLATION;
    }
    let p = &*(params as *const QueryParams);
    let st = state().lock().unwrap();
    let handle = match st.handles.get(p.handle as usize) {
        Some(h) => h,
        None => return STATUS_INVALID_HANDLE,
    };
    let set_ret = |v: u32| {
        if !p.return_length.is_null() {
            *p.return_length = v;
        }
    };
    match p.info_class {
        0 => {
            // ObjectBasicInformation: exact 56-byte buffer only.
            set_ret(Basic::SIZE);
            if p.length != Basic::SIZE || p.buffer.is_null() {
                return STATUS_INFO_LENGTH_MISMATCH;
            }
            let mut attributes = 0u32;
            if handle.attributes.protect_from_close {
                attributes |= query::ATTRIBUTE_PROTECT_CLOSE;
            }
            if handle.attributes.inherit {
                attributes |= query::ATTRIBUTE_INHERIT;
            }
            let basic = Basic {
                attributes,
                granted_access: handle.granted,
                handle_count: 1,
                pointer_count: Arc::strong_count(handle.object) as u32,
                name_info_size: query::name_size(Some(handle.object.name.len() * 2)) as u32,
                ..Basic::default()
            };
            std::ptr::copy_nonoverlapping(basic.bytes().as_ptr(), p.buffer, Basic::SIZE as usize);
            STATUS_SUCCESS
        }
        1 => {
            // ObjectNameInformation: header + name + terminator.
            let need = query::name_size(Some(handle.object.name.len() * 2));
            set_ret(need as u32);
            if (p.length as usize) < need || p.buffer.is_null() {
                return STATUS_INFO_LENGTH_MISMATCH;
            }
            let out = std::slice::from_raw_parts_mut(p.buffer, need);
            match query::write_name(out, Some(&handle.object.name), p.buffer as u64) {
                Ok(()) => STATUS_SUCCESS,
                Err(_) => STATUS_ACCESS_VIOLATION,
            }
        }
        _ => STATUS_NOT_SUPPORTED,
    }
}

unsafe extern "C" fn nk_om_close(params: *mut c_void) -> i32 {
    if params.is_null() {
        return STATUS_ACCESS_VIOLATION;
    }
    let p = &*(params as *const CloseParams);
    let mut st = state().lock().unwrap();
    match st.handles.close(p.handle as usize) {
        Ok(_) => STATUS_SUCCESS,
        Err(e) => handle_status(e),
    }
}

/// Wine unixlib dispatch table. Only in the cdylib build: in the
/// staticlib linked into ntdll.so this symbol would collide with
/// ntdll's own __wine_unix_call_funcs and hijack unix dispatch.
#[cfg(feature = "unixlib-table")]
#[no_mangle]
#[allow(non_upper_case_globals)]
pub static __wine_unix_call_funcs: [UnixlibEntry; 4] = [
    Some(nk_om_init),
    Some(nk_om_insert_test),
    Some(nk_om_query_object),
    Some(nk_om_close),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handle_insert_lookup_close() {
        let mut st = State::new();
        let idx = st
            .insert_named("\\BaseNamedObjects\\Probe", 0x1F0001, Attributes::default())
            .unwrap();
        let h = st.handles.get(idx).unwrap();
        assert_eq!(h.granted, 0x1F0001);
        assert_eq!(String::from_utf16_lossy(&h.object.name), "\\BaseNamedObjects\\Probe");
        // User-mode reference beyond granted access is denied.
        assert_eq!(
            st.handles.reference(idx, 0x2, Mode::User).unwrap_err(),
            HandleError::Denied
        );
        assert!(st.handles.reference(idx, 0x1, Mode::User).is_ok());
        // Tree lookup finds it, case-insensitively.
        assert_eq!(
            st.lookup_path("\\basenamedobjects\\probe").unwrap(),
            "\\BaseNamedObjects\\Probe"
        );
        assert_eq!(st.handles.count(), 1);
        let closed = st.handles.close(idx).unwrap();
        assert_eq!(closed.type_name, "Mutant");
        assert_eq!(st.handles.count(), 0);
        assert!(st.handles.get(idx).is_none());
        assert_eq!(st.handles.close(idx).unwrap_err(), HandleError::Invalid);
    }

    #[test]
    fn session_namespace_and_missing() {
        let st = State::new();
        assert_eq!(st.lookup_path("\\Sessions\\1\\BaseNamedObjects").unwrap(), "<directory>");
        assert_eq!(
            st.lookup_path("\\BaseNamedObjects\\Nope").unwrap_err(),
            STATUS_OBJECT_NAME_NOT_FOUND
        );
    }

    #[test]
    fn query_basic_and_name_allowlist() {
        unsafe {
            assert_eq!(nk_om_init(std::ptr::null_mut()), STATUS_SUCCESS);
            let mut handle: u64 = u64::MAX;
            let mut ip = InsertParams { granted: 0x1F0001, attributes: 0x02, handle_out: &mut handle };
            assert_eq!(
                nk_om_insert_test(&mut ip as *mut _ as *mut c_void),
                STATUS_SUCCESS
            );
            assert_ne!(handle, u64::MAX);

            // Basic: wrong length -> mismatch + required 56.
            let mut buf = [0u8; 64];
            let mut ret: u32 = 0;
            let mut qp = QueryParams {
                handle,
                info_class: 0,
                buffer: buf.as_mut_ptr(),
                length: 10,
                return_length: &mut ret,
            };
            assert_eq!(
                nk_om_query_object(&mut qp as *mut _ as *mut c_void),
                STATUS_INFO_LENGTH_MISMATCH
            );
            assert_eq!(ret, 56);

            qp.length = 56;
            assert_eq!(nk_om_query_object(&mut qp as *mut _ as *mut c_void), STATUS_SUCCESS);
            let granted = u32::from_le_bytes(buf[4..8].try_into().unwrap());
            let attrs = u32::from_le_bytes(buf[0..4].try_into().unwrap());
            assert_eq!(granted, 0x1F0001);
            assert_eq!(attrs & query::ATTRIBUTE_INHERIT, query::ATTRIBUTE_INHERIT);

            // Name: two-call pattern.
            qp.info_class = 1;
            qp.length = 0;
            assert_eq!(
                nk_om_query_object(&mut qp as *mut _ as *mut c_void),
                STATUS_INFO_LENGTH_MISMATCH
            );
            assert!(ret > 16);
            let mut name_buf = vec![0u8; ret as usize];
            qp.buffer = name_buf.as_mut_ptr();
            qp.length = ret;
            assert_eq!(nk_om_query_object(&mut qp as *mut _ as *mut c_void), STATUS_SUCCESS);

            // Not allowlisted -> STATUS_NOT_SUPPORTED (Wine fallback).
            qp.info_class = 2;
            assert_eq!(
                nk_om_query_object(&mut qp as *mut _ as *mut c_void),
                STATUS_NOT_SUPPORTED
            );

            let mut cp = CloseParams { handle };
            assert_eq!(nk_om_close(&mut cp as *mut _ as *mut c_void), STATUS_SUCCESS);
            assert_eq!(
                nk_om_close(&mut cp as *mut _ as *mut c_void),
                STATUS_INVALID_HANDLE
            );
        }
    }
}

// ---- direct C ABI for Wine 12 ntdll link (staticlib) ----
// Wine server stays authoritative for handle values; nk-object query.rs
// serializes the bytes. Allowlist: basic (0) and name (1) only.

/// Format OBJECT_BASIC_INFORMATION (56 bytes, ntapi layout:
/// Attributes@0 GrantedAccess@4 HandleCount@8 PointerCount@12).
#[no_mangle]
pub unsafe extern "C" fn rustytree_nkom_format_basic(
    granted_access: u32,
    handle_count: u32,
    pointer_count: u32,
    attributes: u32,
    name_info_size: u32,
    buffer: *mut u8,
    length: u32,
    return_length: *mut u32,
) -> i32 {
    if !return_length.is_null() {
        *return_length = Basic::SIZE;
    }
    if buffer.is_null() || length < Basic::SIZE {
        return STATUS_INFO_LENGTH_MISMATCH;
    }
    let basic = Basic {
        attributes,
        granted_access,
        handle_count,
        pointer_count,
        name_info_size,
        ..Basic::default()
    };
    std::ptr::copy_nonoverlapping(basic.bytes().as_ptr(), buffer, Basic::SIZE as usize);
    STATUS_SUCCESS
}

/// Format OBJECT_NAME_INFORMATION: UNICODE_STRING header (16) + name + NUL.
/// name may be null with name_bytes=0 for unnamed objects.
#[no_mangle]
pub unsafe extern "C" fn rustytree_nkom_format_name(
    name: *const u16,
    name_bytes: u32,
    buffer: *mut u8,
    length: u32,
    return_length: *mut u32,
) -> i32 {
    let name_opt = if name.is_null() || name_bytes == 0 {
        None
    } else {
        Some(std::slice::from_raw_parts(name, (name_bytes / 2) as usize))
    };
    let need = query::name_size(name_opt.map(|n| n.len() * 2));
    if !return_length.is_null() {
        *return_length = need as u32;
    }
    if buffer.is_null() || (length as usize) < need {
        return STATUS_INFO_LENGTH_MISMATCH;
    }
    let out = std::slice::from_raw_parts_mut(buffer, need);
    match query::write_name(out, name_opt, buffer as u64) {
        Ok(()) => STATUS_SUCCESS,
        Err(_) => STATUS_ACCESS_VIOLATION,
    }
}


/// Validate an NtOpenDirectoryObject name against the session-namespace
/// allowlist, using nk-object tree.rs as the namespace substrate.
/// Returns STATUS_NOT_SUPPORTED for names outside the allowlist prefix
/// (Wine proceeds untouched), STATUS_OBJECT_NAME_NOT_FOUND for malformed
/// \Sessions\<id>\BaseNamedObjects names, STATUS_SUCCESS for a
/// well-formed session directory (Wine server then opens it and remains
/// authoritative for existence, access and the handle).
#[no_mangle]
pub unsafe extern "C" fn rustytree_nkom_validate_session_dir(
    name: *const u16,
    name_bytes: u32,
) -> i32 {
    if name.is_null() || name_bytes == 0 || name_bytes % 2 != 0 {
        return STATUS_NOT_SUPPORTED;
    }
    let units = std::slice::from_raw_parts(name, (name_bytes / 2) as usize);
    let text = String::from_utf16_lossy(units);
    let lower = text.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("\\sessions\\") else {
        return STATUS_NOT_SUPPORTED;
    };
    let Some((id, tail)) = rest.split_once('\\') else {
        return STATUS_NOT_SUPPORTED;
    };
    if tail != "basenamedobjects" {
        // Not our allowlist shape (e.g. \Sessions\1\Windows\WindowStations,
        // which win32u opens for every desktop): Wine proceeds untouched.
        // Returning an error here breaks winstation/desktop creation and
        // every window with it.
        return STATUS_NOT_SUPPORTED;
    }
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return STATUS_OBJECT_NAME_NOT_FOUND;
    }
    // Ensure the namespace entry exists in tree.rs, then look it up.
    let mut st = state().lock().unwrap();
    let opts = Options::new(true);
    let _ = st.tree.create_directory(None, &wide("\\Sessions"), opts);
    let _ = st.tree.create_directory(None, &wide(&format!("\\Sessions\\{id}")), opts);
    let _ = st.tree.create_directory(
        None,
        &wide(&format!("\\Sessions\\{id}\\BaseNamedObjects")),
        opts,
    );
    match st.lookup_path(&format!("\\Sessions\\{id}\\BaseNamedObjects")) {
        Ok(_) => STATUS_SUCCESS,
        Err(s) => s,
    }
}

/// Validate an NtCreateKey/NtOpenKey name against the registry allowlist,
/// using nk-object tree.rs for the object-directory entries only.
/// \\Registry\\Machine\\Software\\NKTest and any subkey path below it
/// (case-insensitive, each component non-empty, no "." or "..") returns
/// STATUS_SUCCESS after ensuring the tree.rs directory entries exist;
/// Wine's registry backend then creates/opens the key and remains
/// authoritative for the key handle, value storage, access checks and
/// security-descriptor ownership (set_sd copy-in/copy-out only; the
/// adapter never stores descriptor bytes). Malformed paths under the
/// NKTest prefix return STATUS_OBJECT_NAME_INVALID; every other name
/// returns STATUS_NOT_SUPPORTED (Wine proceeds untouched).
#[no_mangle]
pub unsafe extern "C" fn rustytree_nkom_validate_registry_key(
    name: *const u16,
    name_bytes: u32,
) -> i32 {
    if name.is_null() || name_bytes == 0 || name_bytes % 2 != 0 {
        return STATUS_NOT_SUPPORTED;
    }
    let units = std::slice::from_raw_parts(name, (name_bytes / 2) as usize);
    let text = String::from_utf16_lossy(units);
    let lower = text.to_ascii_lowercase();
    const PREFIX: &str = "\\registry\\machine\\software\\nktest";
    let rest = match lower.strip_prefix(PREFIX) {
        Some(r) if r.is_empty() => "",
        Some(r) if r.starts_with('\\') && r.len() > 1 => &r[1..],
        Some(r) if r == "\\" => return STATUS_OBJECT_NAME_INVALID,
        _ => return STATUS_NOT_SUPPORTED,
    };
    let mut dirs = vec![
        "\\Registry".to_string(),
        "\\Registry\\Machine".to_string(),
        "\\Registry\\Machine\\Software".to_string(),
        "\\Registry\\Machine\\Software\\NKTest".to_string(),
    ];
    if !rest.is_empty() {
        let mut cumulative = dirs.last().unwrap().clone();
        for comp in rest.split('\\') {
            if comp.is_empty() || comp == "." || comp == ".."
                || !comp.bytes().all(|b| b.is_ascii_alphanumeric() || b"_- .".contains(&b))
            {
                return STATUS_OBJECT_NAME_INVALID;
            }
            cumulative = format!("{cumulative}\\{comp}");
            dirs.push(cumulative.clone());
        }
    }
    let mut st = state().lock().unwrap();
    let opts = Options::new(true);
    for dir in &dirs {
        let _ = st.tree.create_directory(None, &wide(dir), opts);
    }
    match st.lookup_path(dirs.last().unwrap()) {
        Ok(_) => STATUS_SUCCESS,
        Err(s) => s,
    }
}

#[cfg(test)]
mod c_abi_tests {
    use super::*;

    #[test]
    fn format_basic_ntapi_layout() {
        let mut buf = [0xFFu8; 56];
        let mut ret = 0u32;
        let st = unsafe {
            rustytree_nkom_format_basic(0x1F0001, 1, 2, 0x02, 82, buf.as_mut_ptr(), 56, &mut ret)
        };
        assert_eq!(st, STATUS_SUCCESS);
        assert_eq!(ret, 56);
        let rd = |o: usize| u32::from_le_bytes(buf[o..o + 4].try_into().unwrap());
        assert_eq!(rd(0), 0x02); // Attributes
        assert_eq!(rd(4), 0x1F0001); // GrantedAccess
        assert_eq!(rd(8), 1); // HandleCount
        assert_eq!(rd(12), 2); // PointerCount
        assert_eq!(rd(36), 82); // NameInfoSize
        // Short buffer: mismatch + required size (om.c pattern).
        let st = unsafe {
            rustytree_nkom_format_basic(0, 0, 0, 0, 0, buf.as_mut_ptr(), 0, &mut ret)
        };
        assert_eq!(st, STATUS_INFO_LENGTH_MISMATCH);
        assert_eq!(ret, 56);
    }

    #[test]
    fn format_name_two_call() {
        let name = wide("\\BaseNamedObjects\\test_event");
        let mut ret = 0u32;
        let st = unsafe {
            rustytree_nkom_format_name(
                name.as_ptr(), (name.len() * 2) as u32, std::ptr::null_mut(), 0, &mut ret)
        };
        assert_eq!(st, STATUS_INFO_LENGTH_MISMATCH);
        assert_eq!(ret as usize, 16 + name.len() * 2 + 2);
        let mut buf = vec![0u8; ret as usize];
        let st = unsafe {
            rustytree_nkom_format_name(
                name.as_ptr(), (name.len() * 2) as u32, buf.as_mut_ptr(), ret, &mut ret)
        };
        assert_eq!(st, STATUS_SUCCESS);
        let len = u16::from_le_bytes(buf[0..2].try_into().unwrap());
        let max = u16::from_le_bytes(buf[2..4].try_into().unwrap());
        assert_eq!(len as usize, name.len() * 2);
        assert_eq!(max as usize, name.len() * 2 + 2);
        // Unnamed object: header only.
        let st = unsafe {
            rustytree_nkom_format_name(std::ptr::null(), 0, buf.as_mut_ptr(), 16, &mut ret)
        };
        assert_eq!(st, STATUS_SUCCESS);
        assert_eq!(ret, 16);
    }
    #[test]
    fn validate_session_dir_allowlist() {
        let check = |path: &str| {
            let w = wide(path);
            unsafe { rustytree_nkom_validate_session_dir(w.as_ptr(), (w.len() * 2) as u32) }
        };
        assert_eq!(check("\\Sessions\\1\\BaseNamedObjects"), STATUS_SUCCESS);
        assert_eq!(check("\\sessions\\42\\basenamedobjects"), STATUS_SUCCESS);
        assert_eq!(check("\\Sessions\\abc\\BaseNamedObjects"), STATUS_OBJECT_NAME_NOT_FOUND);
        // Non-allowlist session paths pass through to Wine untouched;
        // WindowStations is opened by win32u for every desktop.
        assert_eq!(check("\\Sessions\\1\\Other"), STATUS_NOT_SUPPORTED);
        assert_eq!(check("\\Sessions\\1\\Windows\\WindowStations"), STATUS_NOT_SUPPORTED);
        assert_eq!(check("\\Sessions\\1\\BaseNamedObjects\\Extra"), STATUS_NOT_SUPPORTED);
        // Outside allowlist prefix: Wine fallback untouched.
        assert_eq!(check("\\BaseNamedObjects"), STATUS_NOT_SUPPORTED);
        assert_eq!(check("\\GLOBAL??"), STATUS_NOT_SUPPORTED);
    }

    #[test]
    fn validate_registry_key_allowlist() {
        let ok: Vec<u16> = "\\Registry\\Machine\\Software\\NKTest".encode_utf16().collect();
        assert_eq!(unsafe { rustytree_nkom_validate_registry_key(ok.as_ptr(), (ok.len()*2) as u32) }, STATUS_SUCCESS);
        let ok2: Vec<u16> = "\\registry\\machine\\software\\nktest".encode_utf16().collect();
        assert_eq!(unsafe { rustytree_nkom_validate_registry_key(ok2.as_ptr(), (ok2.len()*2) as u32) }, STATUS_SUCCESS);
        for sub in ["\\Registry\\Machine\\Software\\NKTest\\Sub", "\\Registry\\Machine\\Software\\NKTest\\Sub\\Deep_1"] {
            let w: Vec<u16> = sub.encode_utf16().collect();
            assert_eq!(unsafe { rustytree_nkom_validate_registry_key(w.as_ptr(), (w.len()*2) as u32) }, STATUS_SUCCESS, "{sub}");
        }
        for bad in ["\\Registry\\Machine\\Software\\NKTest\\", "\\Registry\\Machine\\Software\\NKTest\\\\Sub", "\\Registry\\Machine\\Software\\NKTest\\..\\Evil"] {
            let w: Vec<u16> = bad.encode_utf16().collect();
            assert_eq!(unsafe { rustytree_nkom_validate_registry_key(w.as_ptr(), (w.len()*2) as u32) }, STATUS_OBJECT_NAME_INVALID, "{bad}");
        }
        for other in ["\\Registry\\Machine\\Software", "\\Registry\\Machine\\Software\\NKTestEvil", "\\Registry\\User\\NKTest"] {
            let w: Vec<u16> = other.encode_utf16().collect();
            assert_eq!(unsafe { rustytree_nkom_validate_registry_key(w.as_ptr(), (w.len()*2) as u32) }, STATUS_NOT_SUPPORTED, "{other}");
        }
    }
}

// ---- TokenIntegrityLevel mandatory-label policy (MIC/AppContainer) ----
// Narrow allowlist: TokenIntegrityLevel only. Rust supplies the
// mandatory-label SID + attributes formatting and set-side validation;
// wineserver keeps the handle contract, TOKEN_ADJUST_DEFAULT access
// check, raise-privilege decision and label-SD storage. The adapter
// holds no token state and never returns STATUS_ACCESS_DENIED itself.

pub const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
pub const STATUS_INVALID_SID: i32 = 0xC000_0078u32 as i32;
/// SE_GROUP_INTEGRITY | SE_GROUP_INTEGRITY_ENABLED
pub const INTEGRITY_ATTRIBUTES: u32 = 0x20 | 0x40;
/// Known mandatory RIDs: untrusted, low, medium, medium+, high,
/// system, protected process.
pub const INTEGRITY_RIDS: [u32; 7] = [0, 4096, 8192, 8448, 12288, 16384, 20480];
/// TOKEN_MANDATORY_LABEL (16) + SID rev1/count1 (12).
pub const INTEGRITY_LABEL_SIZE: u32 = 28;

fn integrity_rid_known(rid: u32) -> bool {
    INTEGRITY_RIDS.contains(&rid)
}

/// Format TOKEN_MANDATORY_LABEL for `rid`: Label.Sid points into the
/// caller buffer at +16, Label.Attributes = integrity|enabled, SID is
/// S-1-16-<rid>. Short buffer -> STATUS_INFO_LENGTH_MISMATCH + required.
#[no_mangle]
pub unsafe extern "C" fn rustytree_nkom_format_integrity_label(
    rid: u32,
    buffer: *mut u8,
    length: u32,
    return_length: *mut u32,
) -> i32 {
    if !return_length.is_null() {
        *return_length = INTEGRITY_LABEL_SIZE;
    }
    if !integrity_rid_known(rid) {
        return STATUS_INVALID_PARAMETER;
    }
    if buffer.is_null() || length < INTEGRITY_LABEL_SIZE {
        return STATUS_INFO_LENGTH_MISMATCH;
    }
    let out = std::slice::from_raw_parts_mut(buffer, INTEGRITY_LABEL_SIZE as usize);
    out.fill(0);
    // Label.Sid pointer (offset 0), Label.Attributes (offset 8).
    out[0..8].copy_from_slice(&((buffer as u64) + 16).to_le_bytes());
    out[8..12].copy_from_slice(&INTEGRITY_ATTRIBUTES.to_le_bytes());
    // SID at +16: revision 1, subauth count 1, authority 16 (BE), rid.
    out[16] = 1;
    out[17] = 1;
    out[23] = 16;
    out[24..28].copy_from_slice(&rid.to_le_bytes());
    STATUS_SUCCESS
}

/// Validate a caller-supplied mandatory-label SID for
/// NtSetInformationToken(TokenIntegrityLevel) and extract its RID.
/// Malformed SID -> STATUS_INVALID_SID; wrong authority, unknown RID or
/// missing SE_GROUP_INTEGRITY attribute -> STATUS_INVALID_PARAMETER.
/// Access/privilege decisions stay in wineserver.
#[no_mangle]
pub unsafe extern "C" fn rustytree_nkom_parse_integrity_label(
    sid: *const u8,
    sid_length: u32,
    attributes: u32,
    rid_out: *mut u32,
) -> i32 {
    if sid.is_null() || rid_out.is_null() || sid_length < 12 {
        return STATUS_INVALID_SID;
    }
    let b = std::slice::from_raw_parts(sid, sid_length as usize);
    if b[0] != 1 || b[1] != 1 {
        return STATUS_INVALID_SID;
    }
    // Identifier authority must be SECURITY_MANDATORY_LABEL_AUTHORITY (16).
    if b[2..7] != [0, 0, 0, 0, 0] || b[7] != 16 {
        return STATUS_INVALID_PARAMETER;
    }
    let rid = u32::from_le_bytes(b[8..12].try_into().unwrap());
    if !integrity_rid_known(rid) {
        return STATUS_INVALID_PARAMETER;
    }
    if attributes & 0x20 == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    *rid_out = rid;
    STATUS_SUCCESS
}

#[cfg(test)]
mod integrity_tests {
    use super::*;

    #[test]
    fn format_and_parse_roundtrip_all_levels() {
        for rid in INTEGRITY_RIDS {
            let mut buf = [0xFFu8; 28];
            let mut ret = 0u32;
            let st = unsafe {
                rustytree_nkom_format_integrity_label(rid, buf.as_mut_ptr(), 28, &mut ret)
            };
            assert_eq!(st, STATUS_SUCCESS, "rid {rid}");
            assert_eq!(ret, 28);
            let attrs = u32::from_le_bytes(buf[8..12].try_into().unwrap());
            assert_eq!(attrs, INTEGRITY_ATTRIBUTES);
            assert_eq!(&buf[16..18], &[1, 1]);
            assert_eq!(buf[23], 16);
            let mut parsed = u32::MAX;
            let st = unsafe {
                rustytree_nkom_parse_integrity_label(buf[16..].as_ptr(), 12, attrs, &mut parsed)
            };
            assert_eq!(st, STATUS_SUCCESS);
            assert_eq!(parsed, rid);
        }
        // Short buffer: mismatch + required 28.
        let mut buf = [0u8; 28];
        let mut ret = 0u32;
        let st = unsafe {
            rustytree_nkom_format_integrity_label(12288, buf.as_mut_ptr(), 10, &mut ret)
        };
        assert_eq!(st, STATUS_INFO_LENGTH_MISMATCH);
        assert_eq!(ret, 28);
        // Unknown RID rejected both ways; bad authority/attrs rejected.
        let st = unsafe {
            rustytree_nkom_format_integrity_label(9999, buf.as_mut_ptr(), 28, &mut ret)
        };
        assert_eq!(st, STATUS_INVALID_PARAMETER);
        let mut sid = [0u8; 12];
        sid[0] = 1; sid[1] = 1; sid[7] = 5; // NT authority, not mandatory
        sid[8..12].copy_from_slice(&12288u32.to_le_bytes());
        let mut parsed = 0u32;
        assert_eq!(
            unsafe { rustytree_nkom_parse_integrity_label(sid.as_ptr(), 12, 0x60, &mut parsed) },
            STATUS_INVALID_PARAMETER
        );
        sid[7] = 16;
        assert_eq!(
            unsafe { rustytree_nkom_parse_integrity_label(sid.as_ptr(), 12, 0, &mut parsed) },
            STATUS_INVALID_PARAMETER
        );
        sid[1] = 2;
        assert_eq!(
            unsafe { rustytree_nkom_parse_integrity_label(sid.as_ptr(), 12, 0x60, &mut parsed) },
            STATUS_INVALID_SID
        );
    }
}

// ---- File/NTFS security-descriptor copy boundary + access-check policy ----
// Copy-in/copy-out only: wineserver owns the stored descriptor, handle
// and final access decision. Rust validates the self-relative byte
// layout, caches one counted copy per distinct descriptor through
// nk-object descriptors.rs (16-byte aligned blocks, copy only, never
// takes ownership of a wineserver descriptor), and answers the
// file-open policy decision for the allowlist router. The adapter
// never returns STATUS_ACCESS_DENIED as a final status: policy is
// reported as granted-mask + decision, wineserver/unix denies.

pub const STATUS_INVALID_SECURITY_DESCR: i32 = 0xC000_0079u32 as i32;
pub const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;

fn rd16(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
fn rd32(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

fn valid_sid(b: &[u8], off: usize) -> bool {
    if off == 0 || off + 8 > b.len() || b[off] != 1 {
        return false;
    }
    let count = b[off + 1] as usize;
    off + 8 + 4 * count <= b.len()
}

fn valid_acl(b: &[u8], off: usize) -> bool {
    if off == 0 {
        return true; // absent ACL
    }
    if off + 8 > b.len() {
        return false;
    }
    let size = match rd16(b, off + 2) {
        Some(s) => s as usize,
        None => return false,
    };
    let count = match rd16(b, off + 4) {
        Some(c) => c as usize,
        None => return false,
    };
    if size < 8 || off + size > b.len() {
        return false;
    }
    let mut p = off + 8;
    for _ in 0..count {
        if p + 8 > off + size {
            return false;
        }
        let ace_size = match rd16(b, p + 2) {
            Some(s) => s as usize,
            None => return false,
        };
        if ace_size < 8 || p + ace_size > off + size {
            return false;
        }
        // ACCESS_ALLOWED/DENIED/SYSTEM_AUDIT/MANDATORY_LABEL ACEs carry
        // mask + SID; other types are layout-checked only.
        if matches!(b[p], 0x00 | 0x01 | 0x02 | 0x11) && !valid_sid(b, p + 8) {
            return false;
        }
        p += ace_size;
    }
    true
}

/// Validate a self-relative security descriptor byte layout.
pub fn validate_security_descriptor(b: &[u8]) -> bool {
    if b.len() < 20 || b[0] != 1 {
        return false;
    }
    let control = match rd16(b, 2) {
        Some(c) => c,
        None => return false,
    };
    if control & 0x8000 == 0 {
        return false; // SE_SELF_RELATIVE required on this boundary
    }
    let owner = rd32(b, 4).unwrap_or(0) as usize;
    let group = rd32(b, 8).unwrap_or(0) as usize;
    let sacl = rd32(b, 12).unwrap_or(0) as usize;
    let dacl = rd32(b, 16).unwrap_or(0) as usize;
    (owner == 0 || valid_sid(b, owner))
        && (group == 0 || valid_sid(b, group))
        && valid_acl(b, sacl)
        && valid_acl(b, dacl)
}

/// Copy a validated self-relative SD across the boundary. Destination
/// must be 16-byte aligned (descriptor-store discipline). Short
/// destination -> STATUS_BUFFER_TOO_SMALL + required length.
#[no_mangle]
pub unsafe extern "C" fn rustytree_nkom_copy_security_descriptor(
    src: *const u8,
    src_length: u32,
    dst: *mut u8,
    dst_length: u32,
    return_length: *mut u32,
) -> i32 {
    if src.is_null() || src_length == 0 {
        return STATUS_INVALID_SECURITY_DESCR;
    }
    let bytes = std::slice::from_raw_parts(src, src_length as usize);
    if !validate_security_descriptor(bytes) {
        return STATUS_INVALID_SECURITY_DESCR;
    }
    if !return_length.is_null() {
        *return_length = src_length;
    }
    if dst.is_null() || dst_length < src_length {
        return STATUS_BUFFER_TOO_SMALL;
    }
    if (dst as usize) % 16 != 0 {
        return STATUS_INVALID_PARAMETER;
    }
    std::ptr::copy_nonoverlapping(src, dst, src_length as usize);
    STATUS_SUCCESS
}

// Descriptor cache lift: nk-object descriptors.rs Store, adapter-owned
// 16-byte aligned blocks (Entry 32B + bytes), copy-in/copy-out only.
// Bounded: at most SD_CACHE_MAX distinct descriptors keep a cache
// reference; beyond that the copy is transient. Wineserver descriptor
// ownership is never taken.
const SD_CACHE_MAX: usize = 64;

fn sd_store() -> &'static Mutex<nk_object::descriptors::Store> {
    static STORE: OnceLock<Mutex<nk_object::descriptors::Store>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(nk_object::descriptors::Store::new()))
}

#[no_mangle]
pub extern "C" fn rustytree_nkom_sd_cache_count() -> u32 {
    sd_store().lock().unwrap().len() as u32
}

/// Validate + counted-copy cache + copy out. Same status contract as
/// rustytree_nkom_copy_security_descriptor.
#[no_mangle]
pub unsafe extern "C" fn rustytree_nkom_sd_cache_copy(
    src: *const u8,
    src_length: u32,
    dst: *mut u8,
    dst_length: u32,
    return_length: *mut u32,
) -> i32 {
    if src.is_null() || src_length == 0 {
        return STATUS_INVALID_SECURITY_DESCR;
    }
    let bytes = std::slice::from_raw_parts(src, src_length as usize);
    if !validate_security_descriptor(bytes) {
        return STATUS_INVALID_SECURITY_DESCR;
    }
    if !return_length.is_null() {
        *return_length = src_length;
    }
    if dst.is_null() || dst_length < src_length {
        return STATUS_BUFFER_TOO_SMALL;
    }
    if (dst as usize) % 16 != 0 {
        return STATUS_INVALID_PARAMETER;
    }
    use nk_object::descriptors::{Entry, Released};
    let mut store = sd_store().lock().unwrap();
    let persist = store.len() < SD_CACHE_MAX;
    // Candidate block: Entry (32B, align 16) + descriptor bytes.
    let total = std::mem::size_of::<Entry>() + bytes.len();
    let layout = std::alloc::Layout::from_size_align(total, 16).unwrap();
    let block = std::alloc::alloc(layout);
    if block.is_null() {
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    let candidate = block as *mut Entry;
    // refs: caller ref + cache ref when persisting.
    std::ptr::write(
        candidate,
        Entry::new(
            nk_object::descriptors::hash(bytes),
            bytes.len(),
            if persist { 2 } else { 1 },
        ),
    );
    let desc = Entry::descriptor(candidate);
    debug_assert_eq!(desc as usize % 16, 0);
    std::ptr::copy_nonoverlapping(src, desc, bytes.len());
    let stored = store.log(candidate, 1);
    let stored_desc = Entry::descriptor(stored);
    std::ptr::copy_nonoverlapping(stored_desc, dst, bytes.len());
    if stored != candidate {
        // Dedup hit: candidate was not stored, free it; drop caller ref
        // on the stored entry (cache ref keeps it).
        std::ptr::drop_in_place(candidate);
        std::alloc::dealloc(block, layout);
        let _ = store.release(stored, 1);
    } else {
        // Drop caller ref; cache ref keeps it when persisting.
        if store.release(stored, 1) == Released::Last {
            std::ptr::drop_in_place(stored);
            std::alloc::dealloc(block, layout);
        }
    }
    STATUS_SUCCESS
}

fn sid_bytes_at(b: &[u8], off: usize) -> Option<&[u8]> {
    // Offset 0 is valid here (token SID list); valid_sid's 0=absent
    // rule is for SD component offsets only.
    if off + 8 > b.len() || b[off] != 1 {
        return None;
    }
    let count = b[off + 1] as usize;
    Some(&b[off..off + 8 + 4 * count])
}

fn expand_generic(desired: u32) -> u32 {
    let mut d = desired & !0xF000_0000;
    if desired & 0x8000_0000 != 0 {
        d |= 0x0012_0089; // FILE_GENERIC_READ
    }
    if desired & 0x4000_0000 != 0 {
        d |= 0x0012_0116; // FILE_GENERIC_WRITE
    }
    if desired & 0x2000_0000 != 0 {
        d |= 0x0012_00A0; // FILE_GENERIC_EXECUTE
    }
    if desired & 0x1000_0000 != 0 {
        d |= 0x001F_01FF; // FILE_ALL_ACCESS
    }
    d
}

/// File-open access-check policy (router backend answer, not a final
/// status): evaluate the SD DACL against the token SID list
/// (concatenated self-describing SIDs) plus MIC no-write-up against a
/// SACL mandatory-label ACE when present. Writes granted mask and
/// decision (1 = policy allows all desired, 0 = policy denies some).
/// Returns STATUS_SUCCESS when policy was evaluated; the final
/// allow/deny status remains wineserver/unix authority.
#[no_mangle]
pub unsafe extern "C" fn rustytree_nkom_access_check_policy(
    sd: *const u8,
    sd_length: u32,
    desired_access: u32,
    token_sids: *const u8,
    token_sids_length: u32,
    integrity_rid: u32,
    granted_out: *mut u32,
    decision_out: *mut u32,
) -> i32 {
    if sd.is_null() || granted_out.is_null() || decision_out.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    let b = std::slice::from_raw_parts(sd, sd_length as usize);
    if !validate_security_descriptor(b) {
        return STATUS_INVALID_SECURITY_DESCR;
    }
    let mut token: Vec<&[u8]> = Vec::new();
    if !token_sids.is_null() && token_sids_length > 0 {
        let t = std::slice::from_raw_parts(token_sids, token_sids_length as usize);
        let mut p = 0usize;
        while p + 8 <= t.len() {
            match sid_bytes_at(t, p) {
                Some(s) => {
                    token.push(s);
                    p += s.len();
                }
                None => break,
            }
        }
    }
    let desired = expand_generic(desired_access);
    let mut remaining = desired;
    let mut granted = 0u32;
    let control = rd16(b, 2).unwrap_or(0);
    let dacl = rd32(b, 16).unwrap_or(0) as usize;
   
    if control & 0x0004 == 0 || dacl == 0 {
        // No DACL present: policy grants all (NT semantics).
        granted = desired;
        remaining = 0;
    } else if let (Some(size), Some(count)) = (rd16(b, dacl + 2), rd16(b, dacl + 4)) {
        let end = dacl + size as usize;
        let mut p = dacl + 8;
        for _ in 0..count {
            if p + 8 > end || remaining == 0 {
                break;
            }
            let ace_size = rd16(b, p + 2).unwrap_or(0) as usize;
            if ace_size < 8 || p + ace_size > end {
                break;
            }
            let mask = expand_generic(rd32(b, p + 4).unwrap_or(0));
            if let Some(ace_sid) = sid_bytes_at(b, p + 8) {
                if token.iter().any(|t| *t == ace_sid) {
                    match b[p] {
                        0x01 => remaining &= !mask, // ACCESS_DENIED: bits removed, never granted later in order
                        0x00 => {
                            let give = mask & remaining;
                            granted |= give;
                            remaining &= !give;
                        }
                        _ => {}
                    }
                }
            }
            p += ace_size;
        }
    }
    // MIC no-write-up: SACL mandatory label above token integrity
    // strips write bits from granted.
    let sacl = rd32(b, 12).unwrap_or(0) as usize;
    if sacl != 0 {
        if let (Some(size), Some(count)) = (rd16(b, sacl + 2), rd16(b, sacl + 4)) {
            let end = sacl + size as usize;
            let mut p = sacl + 8;
            for _ in 0..count {
                if p + 8 > end {
                    break;
                }
                let ace_size = rd16(b, p + 2).unwrap_or(0) as usize;
                if ace_size < 8 || p + ace_size > end {
                    break;
                }
                if b[p] == 0x11 {
                    if let Some(sid) = sid_bytes_at(b, p + 8) {
                        if sid.len() >= 12 && sid[7] == 16 {
                            let label_rid =
                                u32::from_le_bytes(sid[8..12].try_into().unwrap());
                            if integrity_rid < label_rid {
                                granted &= !0x0000_0116; // write bits
                            }
                        }
                    }
                }
                p += ace_size;
            }
        }
    }
    *granted_out = granted;
    *decision_out = if granted & desired == desired { 1 } else { 0 };
    STATUS_SUCCESS
}

// ---- Live access-check evaluator (wineserver-linked) ----
// Wineserver validates the token handle, builds the token snapshot
// blob + NT self-relative SD, calls this evaluator, and applies the
// returned granted/status as final. Snapshot blob v1 (little-endian):
// u32 version=1, u32 user_len, user SID, u32 group_count,
// [u32 attrs, u32 sid_len, SID]*, u32 priv_count,
// [u32 luid_low, u32 luid_high, u32 attrs]* (attrs bit0 enabled,
// bit1 enabled-by-default), u32 restricted_count,
// [u32 sid_len, SID]*, u32 session_id, u32 primary.
// Wine tokens carry no restricted-SID list; count is honestly 0.
// audit_out: 0 = no audit ACE matched / not requested,
// 1 = audit ACE matched but no audit sink (AuditSinkUnavailable).
use std::sync::atomic::{AtomicU32, Ordering};
static ACCESS_CHECK_CALLS: AtomicU32 = AtomicU32::new(0);
pub const STATUS_PRIVILEGE_NOT_HELD: i32 = 0xC000_0061u32 as i32;
pub const STATUS_GENERIC_NOT_MAPPED: i32 = 0xC000_00F0u32 as i32;

struct Snapshot<'a> {
    user: &'a [u8],
    groups: Vec<(u32, &'a [u8])>,
    privs: Vec<(u32, u32, u32)>,
    restricted: Vec<&'a [u8]>,
}

fn parse_snapshot(b: &[u8]) -> Option<Snapshot<'_>> {
    let mut p = 0usize;
    let mut take_u32 = |p: &mut usize| -> Option<u32> {
        let v = rd32(b, *p)?;
        *p += 4;
        Some(v)
    };
    if take_u32(&mut p)? != 1 {
        return None;
    }
    let user_len = take_u32(&mut p)? as usize;
    let user = sid_bytes_at(b, p).filter(|s| s.len() == user_len)?;
    p += user_len;
    let group_count = take_u32(&mut p)? as usize;
    let mut groups = Vec::new();
    for _ in 0..group_count {
        let attrs = take_u32(&mut p)?;
        let len = take_u32(&mut p)? as usize;
        let sid = sid_bytes_at(b, p).filter(|s| s.len() == len)?;
        p += len;
        groups.push((attrs, sid));
    }
    let priv_count = take_u32(&mut p)? as usize;
    let mut privs = Vec::new();
    for _ in 0..priv_count {
        privs.push((take_u32(&mut p)?, take_u32(&mut p)?, take_u32(&mut p)?));
    }
    let restricted_count = take_u32(&mut p)? as usize;
    let mut restricted = Vec::new();
    for _ in 0..restricted_count {
        let len = take_u32(&mut p)? as usize;
        let sid = sid_bytes_at(b, p).filter(|s| s.len() == len)?;
        p += len;
        restricted.push(sid);
    }
    let _session = take_u32(&mut p)?;
    let _primary = take_u32(&mut p)?;
    Some(Snapshot { user, groups, privs, restricted })
}

fn sid_matches(snap: &Snapshot, ace_sid: &[u8], deny: bool, owner: &[u8]) -> bool {
    // Everyone and Owner Rights (S-1-3-4) are implicit subjects.
    if ace_sid == [1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0] {
        return true;
    }
    if ace_sid == [1, 1, 0, 0, 0, 0, 0, 3, 4, 0, 0, 0] {
        return sid_matches(snap, owner, false, owner);
    }
    if snap.user == ace_sid {
        return true;
    }
    snap.groups.iter().any(|(attrs, sid)| {
        *sid == ace_sid
            && attrs & 0x4 != 0 // SE_GROUP_ENABLED
            && (deny || attrs & 0x10 == 0) // SE_GROUP_USE_FOR_DENY_ONLY
    })
}

fn map_mask(mask: u32, mapping: &[u32; 4]) -> u32 {
    let mut m = mask & !0xF000_0000;
    if mask & 0x8000_0000 != 0 { m |= mapping[0]; }
    if mask & 0x4000_0000 != 0 { m |= mapping[1]; }
    if mask & 0x2000_0000 != 0 { m |= mapping[2]; }
    if mask & 0x1000_0000 != 0 { m |= mapping[3]; }
    m
}

/// Evaluate NtAccessCheck/NtAccessCheckAndAuditAlarm semantics.
/// Returns STATUS_SUCCESS when evaluation ran (access_status_out
/// carries granted/denied/privilege), else an honest error status.
#[no_mangle]
pub unsafe extern "C" fn rustytree_nkom_access_check_token(
    sd: *const u8, sd_length: u32, desired_access: u32,
    mapping: *const u32, audit_requested: u32,
    snapshot: *const u8, snapshot_length: u32, integrity_rid: u32,
    granted_out: *mut u32, access_status_out: *mut i32,
    audit_out: *mut u32, calls_out: *mut u32, priv_used_out: *mut u32,
) -> i32 {
    if sd.is_null() || mapping.is_null() || snapshot.is_null()
        || granted_out.is_null() || access_status_out.is_null()
    {
        return STATUS_INVALID_PARAMETER;
    }
    let calls = ACCESS_CHECK_CALLS.fetch_add(1, Ordering::SeqCst) + 1;
    if !calls_out.is_null() { *calls_out = calls; }
    if !audit_out.is_null() { *audit_out = 0; }
    if !priv_used_out.is_null() { *priv_used_out = 0; }
    *granted_out = 0;
    let b = std::slice::from_raw_parts(sd, sd_length as usize);
    if !validate_security_descriptor(b) {
        return STATUS_INVALID_SECURITY_DESCR;
    }
    let snap_bytes = std::slice::from_raw_parts(snapshot, snapshot_length as usize);
    let snap = match parse_snapshot(snap_bytes) {
        Some(s) => s,
        None => return STATUS_INVALID_PARAMETER,
    };
    if !snap.restricted.is_empty() {
        // Restricted-token dual check not implemented; honest error.
        return STATUS_NOT_SUPPORTED;
    }
    let mapping = [
        *mapping, *mapping.add(1), *mapping.add(2), *mapping.add(3),
    ];
    if desired_access & 0xF000_0000 != 0 {
        return STATUS_GENERIC_NOT_MAPPED;
    }
    let control = rd16(b, 2).unwrap_or(0);
    let owner_off = rd32(b, 4).unwrap_or(0) as usize;
    let group_off = rd32(b, 8).unwrap_or(0) as usize;
    let sacl_off = rd32(b, 12).unwrap_or(0) as usize;
    let dacl_off = rd32(b, 16).unwrap_or(0) as usize;
    let owner = if owner_off != 0 { sid_bytes_at(b, owner_off) } else { None };
    let (owner, _) = match (owner, group_off != 0) {
        (Some(o), true) => (o, ()),
        _ => return STATUS_INVALID_SECURITY_DESCR,
    };
    // Audit walk (SACL): matching SYSTEM_AUDIT ACE -> sink unavailable.
    if audit_requested != 0 && sacl_off != 0 {
        if let (Some(size), Some(count)) = (rd16(b, sacl_off + 2), rd16(b, sacl_off + 4)) {
            let end = sacl_off + size as usize;
            let mut p = sacl_off + 8;
            for _ in 0..count {
                if p + 8 > end { break; }
                let ace_size = rd16(b, p + 2).unwrap_or(0) as usize;
                if ace_size < 8 || p + ace_size > end { break; }
                if b[p] == 0x02 {
                    if let Some(sid) = sid_bytes_at(b, p + 8) {
                        let mask = map_mask(rd32(b, p + 4).unwrap_or(0), &mapping);
                        if mask & desired_access != 0
                            && sid_matches(&snap, sid, true, owner)
                            && !audit_out.is_null()
                        {
                            *audit_out = 1;
                        }
                    }
                }
                p += ace_size;
            }
        }
    }
    // MIC: mandatory label above token integrity strips write bits
    // (no-write-up; label policy bits in ACE mask: 1=no-write-up,
    // 2=no-read-up, 4=no-execute-up; absent policy = no-write-up).
    let mut mic_strip = 0u32;
    if sacl_off != 0 {
        if let (Some(size), Some(count)) = (rd16(b, sacl_off + 2), rd16(b, sacl_off + 4)) {
            let end = sacl_off + size as usize;
            let mut p = sacl_off + 8;
            for _ in 0..count {
                if p + 8 > end { break; }
                let ace_size = rd16(b, p + 2).unwrap_or(0) as usize;
                if ace_size < 8 || p + ace_size > end { break; }
                if b[p] == 0x11 {
                    if let Some(sid) = sid_bytes_at(b, p + 8) {
                        if sid.len() >= 12 && sid[7] == 16 {
                            let label_rid =
                                u32::from_le_bytes(sid[8..12].try_into().unwrap());
                            if integrity_rid < label_rid {
                                let policy = rd32(b, p + 4).unwrap_or(0);
                                if policy == 0 || policy & 1 != 0 {
                                    mic_strip |= mapping[1] | 0x0001_0000; // write + DELETE
                                }
                                if policy & 2 != 0 { mic_strip |= mapping[0]; }
                                if policy & 4 != 0 { mic_strip |= mapping[2]; }
                            }
                        }
                    }
                }
                p += ace_size;
            }
        }
    }
    let mut current = 0u32;
    // ACCESS_SYSTEM_SECURITY requires enabled SeSecurityPrivilege (8).
    if desired_access & 0x0100_0000 != 0 {
        if snap.privs.iter().any(|(lo, hi, attrs)| *lo == 8 && *hi == 0 && attrs & 1 != 0) {
            current |= 0x0100_0000;
            if !priv_used_out.is_null() { *priv_used_out = 8; }
        } else {
            *access_status_out = STATUS_PRIVILEGE_NOT_HELD;
            return STATUS_SUCCESS;
        }
    }
    // Null DACL: unprotected, grant desired (or mapping.all).
    if control & 0x0004 == 0 || dacl_off == 0 {
        let granted = if desired_access & 0x0200_0000 != 0 {
            mapping[3] | current
        } else {
            desired_access
        } & !mic_strip;
        if desired_access & 0x0200_0000 == 0 && granted & desired_access != desired_access {
            *access_status_out = STATUS_ACCESS_DENIED;
        } else {
            *granted_out = granted;
            *access_status_out =
                if granted != 0 { STATUS_SUCCESS } else { STATUS_ACCESS_DENIED };
        }
        return STATUS_SUCCESS;
    }
    // Owner implicit rights unless explicitly denied (checked below).
    let mut allowed = 0u32;
    let mut denied = 0u32;
    if sid_matches(&snap, owner, false, owner) {
        allowed |= 0x001F_0000; // STANDARD_RIGHTS_REQUIRED | SYNCHRONIZE
    }
    if let (Some(size), Some(count)) = (rd16(b, dacl_off + 2), rd16(b, dacl_off + 4)) {
        let end = dacl_off + size as usize;
        let mut p = dacl_off + 8;
        for _ in 0..count {
            if p + 8 > end { break; }
            let ace_size = rd16(b, p + 2).unwrap_or(0) as usize;
            if ace_size < 8 || p + ace_size > end { break; }
            if b[p + 1] & 0x08 == 0 {
                // not INHERIT_ONLY_ACE
                if let Some(sid) = sid_bytes_at(b, p + 8) {
                    let mask = map_mask(rd32(b, p + 4).unwrap_or(0), &mapping);
                    match b[p] {
                        0x01 if sid_matches(&snap, sid, true, owner) => denied |= mask,
                        0x00 if sid_matches(&snap, sid, false, owner) => allowed |= mask,
                        _ => {}
                    }
                }
            }
            p += ace_size;
        }
    }
    current |= allowed & !denied;
    current &= !mic_strip;
    if desired_access & 0x0200_0000 != 0 {
        *granted_out = current & !0x0200_0000;
        *access_status_out =
            if *granted_out != 0 { STATUS_SUCCESS } else { STATUS_ACCESS_DENIED };
    } else if current & desired_access == desired_access {
        *granted_out = desired_access;
        *access_status_out = STATUS_SUCCESS;
    } else {
        *granted_out = 0;
        *access_status_out = STATUS_ACCESS_DENIED;
    }
    STATUS_SUCCESS
}

#[no_mangle]
pub extern "C" fn rustytree_nkom_access_check_calls() -> u32 {
    ACCESS_CHECK_CALLS.load(Ordering::SeqCst)
}

// ---- Allowlist router backend enum ----
// Keyed by (service, object_type, info_class/ioctl). No generic
// STATUS_NOT_IMPLEMENTED/FIXME routing; unlisted tuples have no route
// and Wine falls back untouched. UnicornSlice is only for foreign
// ring-0 instruction slices (see nk-slice crate contract); it never
// bypasses wineserver handle/descriptor authority and is never an
// anti-cheat/VM-stealth path.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouterBackend {
    RustTranslator,
    UnicornSlice,
}

pub const SVC_QUERY_OBJECT: u32 = 1;
pub const SVC_TOKEN_INTEGRITY: u32 = 2;
pub const SVC_SESSION_DIR: u32 = 3;
pub const SVC_REGISTRY_KEY: u32 = 4;
pub const SVC_FILE_OPEN: u32 = 5;
pub const SVC_SECURITY_OBJECT: u32 = 6;
pub const SVC_DRIVER_SLICE: u32 = 0x1000;
pub const OBJ_FILE: u32 = 1;
pub const OBJ_TOKEN: u32 = 2;
pub const OBJ_DIRECTORY: u32 = 3;
pub const OBJ_KEY: u32 = 4;
pub const OBJ_DRIVER: u32 = 5;

pub fn route(service: u32, object_type: u32, info_class: u32) -> Option<RouterBackend> {
    match (service, object_type, info_class) {
        (SVC_QUERY_OBJECT, _, 0 | 1) => Some(RouterBackend::RustTranslator),
        (SVC_TOKEN_INTEGRITY, OBJ_TOKEN, _) => Some(RouterBackend::RustTranslator),
        (SVC_SESSION_DIR, OBJ_DIRECTORY, _) => Some(RouterBackend::RustTranslator),
        (SVC_REGISTRY_KEY, OBJ_KEY, _) => Some(RouterBackend::RustTranslator),
        (SVC_FILE_OPEN, OBJ_FILE, _) => Some(RouterBackend::RustTranslator),
        (SVC_SECURITY_OBJECT, OBJ_FILE | OBJ_KEY, _) => Some(RouterBackend::RustTranslator),
        (SVC_DRIVER_SLICE, OBJ_DRIVER, _) => Some(RouterBackend::UnicornSlice),
        _ => None,
    }
}

#[cfg(test)]
mod sd_policy_tests {
    use super::*;

    fn sid(auth: u8, subs: &[u32]) -> Vec<u8> {
        let mut s = vec![1u8, subs.len() as u8, 0, 0, 0, 0, 0, auth];
        for v in subs {
            s.extend_from_slice(&v.to_le_bytes());
        }
        s
    }

    fn ace(ace_type: u8, mask: u32, sid: &[u8]) -> Vec<u8> {
        let mut a = vec![ace_type, 0];
        a.extend_from_slice(&((8 + sid.len()) as u16).to_le_bytes());
        a.extend_from_slice(&mask.to_le_bytes());
        a.extend_from_slice(sid);
        a
    }

    fn sd_with_dacl(aces: &[Vec<u8>]) -> Vec<u8> {
        let acl_size: usize = 8 + aces.iter().map(|a| a.len()).sum::<usize>();
        let mut sd = vec![0u8; 20];
        sd[0] = 1;
        sd[2..4].copy_from_slice(&0x8004u16.to_le_bytes()); // self-rel + dacl present
        sd[16..20].copy_from_slice(&20u32.to_le_bytes());
        sd.extend_from_slice(&[2, 0]);
        sd.extend_from_slice(&(acl_size as u16).to_le_bytes());
        sd.extend_from_slice(&(aces.len() as u16).to_le_bytes());
        sd.extend_from_slice(&[0, 0]);
        for a in aces {
            sd.extend_from_slice(a);
        }
        sd
    }

    #[test]
    fn sd_copy_boundary_and_cache() {
        let everyone = sid(1, &[0]);
        let sd = sd_with_dacl(&[ace(0, 0x1F01FF, &everyone)]);
        assert!(validate_security_descriptor(&sd));
        assert!(!validate_security_descriptor(&[0xFF; 32]));
        assert!(!validate_security_descriptor(&sd[..10]));
        // 16-byte aligned destination via cache copy, twice (dedup).
        #[repr(align(16))]
        struct Aligned([u8; 256]);
        let mut out = Aligned([0u8; 256]);
        let mut ret = 0u32;
        for _ in 0..2 {
            let st = unsafe {
                rustytree_nkom_sd_cache_copy(
                    sd.as_ptr(), sd.len() as u32, out.0.as_mut_ptr(), 256, &mut ret)
            };
            assert_eq!(st, STATUS_SUCCESS);
            assert_eq!(ret as usize, sd.len());
            assert_eq!(&out.0[..sd.len()], &sd[..]);
        }
        assert!(rustytree_nkom_sd_cache_count() >= 1);
        // Short dst + unaligned dst + invalid SD statuses.
        let st = unsafe {
            rustytree_nkom_copy_security_descriptor(
                sd.as_ptr(), sd.len() as u32, out.0.as_mut_ptr(), 4, &mut ret)
        };
        assert_eq!(st, STATUS_BUFFER_TOO_SMALL);
        assert_eq!(ret as usize, sd.len());
        let st = unsafe {
            rustytree_nkom_copy_security_descriptor(
                sd.as_ptr(), sd.len() as u32, out.0.as_mut_ptr().add(1), 255, &mut ret)
        };
        assert_eq!(st, STATUS_INVALID_PARAMETER);
        let bad = [0xFFu8; 32];
        let st = unsafe {
            rustytree_nkom_copy_security_descriptor(
                bad.as_ptr(), 32, out.0.as_mut_ptr(), 256, &mut ret)
        };
        assert_eq!(st, STATUS_INVALID_SECURITY_DESCR);
    }

    #[test]
    fn access_check_policy_allow_deny_mic() {
        let everyone = sid(1, &[0]);
        let user = sid(5, &[21, 1, 2, 3, 1001]);
        let mut token = everyone.clone();
        token.extend_from_slice(&user);
        let eval = |sd: &[u8], desired: u32, rid: u32| {
            let (mut granted, mut decision) = (0u32, 9u32);
            let st = unsafe {
                rustytree_nkom_access_check_policy(
                    sd.as_ptr(), sd.len() as u32, desired,
                    token.as_ptr(), token.len() as u32, rid,
                    &mut granted, &mut decision)
            };
            assert_eq!(st, STATUS_SUCCESS);
            (granted, decision)
        };
        // Allow everyone full: read+write granted, generic expanded.
        let sd = sd_with_dacl(&[ace(0, 0x1F01FF, &everyone)]);
        assert_eq!(eval(&sd, 0xC000_0000, 12288).1, 1);
        // Deny write first, then allow full: write denied, read allowed.
        let sd = sd_with_dacl(&[ace(1, 0x0002, &everyone), ace(0, 0x1F01FF, &everyone)]);
        let (granted, decision) = eval(&sd, 0x0002, 12288);
        assert_eq!(decision, 0);
        assert_eq!(granted & 0x0002, 0);
        assert_eq!(eval(&sd, 0x0001, 12288).1, 1);
        // ACE for a SID not in token grants nothing.
        let other = sid(5, &[21, 9, 9, 9, 1002]);
        let sd = sd_with_dacl(&[ace(0, 0x1F01FF, &other)]);
        assert_eq!(eval(&sd, 0x0001, 12288).1, 0);
        // Router enum: file-open/security rust, driver slice unicorn,
        // unlisted tuple no route.
        assert_eq!(route(SVC_FILE_OPEN, OBJ_FILE, 0), Some(RouterBackend::RustTranslator));
        assert_eq!(route(SVC_DRIVER_SLICE, OBJ_DRIVER, 0x222000), Some(RouterBackend::UnicornSlice));
        assert_eq!(route(999, OBJ_FILE, 0), None);
        assert_eq!(route(SVC_QUERY_OBJECT, OBJ_FILE, 7), None);
    }

    #[test]
    fn access_check_token_live_evaluator() {
        let everyone = sid(1, &[0]);
        let user = sid(5, &[21, 0, 0, 0, 1000]);
        let admins = sid(5, &[32, 544]);
        // Snapshot: user, Everyone enabled, Admins deny-only, SeSecurity disabled.
        let mut snap = Vec::new();
        let mut push32 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
        push32(&mut snap, 1);
        push32(&mut snap, user.len() as u32);
        snap.extend_from_slice(&user);
        push32(&mut snap, 2);
        push32(&mut snap, 0x7);
        push32(&mut snap, everyone.len() as u32);
        snap.extend_from_slice(&everyone);
        push32(&mut snap, 0x14); // enabled + deny-only
        push32(&mut snap, admins.len() as u32);
        snap.extend_from_slice(&admins);
        push32(&mut snap, 1);
        push32(&mut snap, 8); push32(&mut snap, 0); push32(&mut snap, 0);
        push32(&mut snap, 0);
        push32(&mut snap, 1);
        push32(&mut snap, 0);
        let acl = |aces: &[Vec<u8>]| {
            let size: usize = 8 + aces.iter().map(|a| a.len()).sum::<usize>();
            let mut v = vec![2u8, 0];
            v.extend_from_slice(&(size as u16).to_le_bytes());
            v.extend_from_slice(&(aces.len() as u16).to_le_bytes());
            v.extend_from_slice(&[0, 0]);
            for a in aces { v.extend_from_slice(a); }
            v
        };
        let make_sd = |dacl: Option<Vec<u8>>, sacl: Option<Vec<u8>>| {
            let mut sd = vec![0u8; 20];
            sd[0] = 1;
            let mut control = 0x8000u16;
            if dacl.is_some() { control |= 0x0004; }
            if sacl.is_some() { control |= 0x0010; }
            sd[2..4].copy_from_slice(&control.to_le_bytes());
            let owner_off = 20u32;
            sd[4..8].copy_from_slice(&owner_off.to_le_bytes());
            sd.extend_from_slice(&user);
            let group_off = sd.len() as u32;
            sd[8..12].copy_from_slice(&group_off.to_le_bytes());
            sd.extend_from_slice(&admins);
            if let Some(s) = sacl {
                let off = sd.len() as u32;
                sd[12..16].copy_from_slice(&off.to_le_bytes());
                sd.extend_from_slice(&s);
            }
            if let Some(d) = dacl {
                let off = sd.len() as u32;
                sd[16..20].copy_from_slice(&off.to_le_bytes());
                sd.extend_from_slice(&d);
            }
            sd
        };
        let mapping = [0x0012_0089u32, 0x0012_0116, 0x0012_00A0, 0x001F_01FF];
        let eval = |sd: &[u8], desired: u32, audit: u32, rid: u32| {
            let (mut granted, mut status, mut audit_out, mut calls, mut priv_used) =
                (0u32, 9i32, 9u32, 0u32, 9u32);
            let st = unsafe {
                rustytree_nkom_access_check_token(
                    sd.as_ptr(), sd.len() as u32, desired, mapping.as_ptr(), audit,
                    snap.as_ptr(), snap.len() as u32, rid,
                    &mut granted, &mut status, &mut audit_out, &mut calls, &mut priv_used)
            };
            assert_eq!(st, STATUS_SUCCESS);
            assert!(calls >= 1);
            (granted, status, audit_out)
        };
        // Allow everyone read.
        let sd = make_sd(Some(acl(&[ace(0, 1, &everyone)])), None);
        assert_eq!(eval(&sd, 1, 0, 8192), (1, STATUS_SUCCESS, 0));
        // Deny wins over allow regardless of order.
        let sd = make_sd(Some(acl(&[ace(0, 3, &everyone), ace(1, 2, &everyone)])), None);
        assert_eq!(eval(&sd, 3, 0, 8192).1, STATUS_ACCESS_DENIED);
        assert_eq!(eval(&sd, 1, 0, 8192).1, STATUS_SUCCESS);
        // Null DACL grants, empty DACL denies (owner implicit aside).
        let sd = make_sd(None, None);
        assert_eq!(eval(&sd, 3, 0, 8192), (3, STATUS_SUCCESS, 0));
        let sd = make_sd(Some(acl(&[])), None);
        assert_eq!(eval(&sd, 1, 0, 8192).1, STATUS_ACCESS_DENIED);
        // Deny-only group: allow ACE for Admins does not grant.
        let sd = make_sd(Some(acl(&[ace(0, 1, &admins)])), None);
        assert_eq!(eval(&sd, 1, 0, 8192).1, STATUS_ACCESS_DENIED);
        // MIC label high (12288) vs token medium (8192): write denied, read ok.
        let label = sid(16, &[12288]);
        let sd = make_sd(
            Some(acl(&[ace(0, 3, &everyone)])),
            Some(acl(&[ace(0x11, 1, &label)])),
        );
        assert_eq!(eval(&sd, 1, 0, 8192).1, STATUS_SUCCESS);
        assert_eq!(eval(&sd, 3, 0, 8192).1, STATUS_ACCESS_DENIED);
        // Audit ACE match -> AuditSinkUnavailable flag, access still evaluated.
        let mut audit_ace = ace(0x02, 1, &everyone);
        audit_ace[1] = 0x40;
        let sd = make_sd(Some(acl(&[ace(0, 1, &everyone)])), Some(acl(&[audit_ace])));
        assert_eq!(eval(&sd, 1, 1, 8192), (1, STATUS_SUCCESS, 1));
        // ACCESS_SYSTEM_SECURITY without enabled SeSecurity.
        let sd = make_sd(Some(acl(&[ace(0, 0x1F01FF, &everyone)])), None);
        assert_eq!(eval(&sd, 0x0100_0000, 0, 8192).1, STATUS_PRIVILEGE_NOT_HELD);
    }
}


// ---- Unicorn hybrid hand-off (Option C) + hardened contract ----
// Allowlisted traps in NtDeviceIoControlFile on a wineserver-
// validated file handle:
//   IOCTL 0x222000 stateless slice (input + stub 1000 -> output)
//   IOCTL 0x222008 stateful slice (same + persistent counter in a
//     SliceState snapshot held here; committed only on success)
// ntdll traps, copies native in-buffer in, the foreign routine runs
// in a Unicorn micro-slice (context save/restore round-trip, stub
// import back to NK router), output buffer + NTSTATUS written back,
// native execution resumes. Wineserver owns handle/access/lifetime;
// slice takes no ownership. Any other code: STATUS_NOT_SUPPORTED,
// Wine untouched.
// Hardened failure contract: explicit statuses only
// (NOT_SUPPORTED non-allowlist/unsupported slice dependency,
// INVALID_PARAMETER short input, BUFFER_TOO_SMALL short output with
// required length, ACCESS_VIOLATION slice data fault,
// UNSUCCESSFUL instruction limit) and NO partial write-back: on any
// failure return_length=0, out_buffer untouched, and the stateful
// snapshot is not committed. Fault-injection input 0xDEADF00D on
// the stateful code runs a routine that writes output + bumps the
// counter then jumps unmapped, proving both properties live.
pub const IOCTL_NK_DRIVER_SLICE: u32 = 0x0022_2000;
pub const IOCTL_NK_DRIVER_SLICE_STATEFUL: u32 = 0x0022_2008;
/// Donor batch live plug (original code, pattern adaptation only):
/// tieline (MIT/Apache) capability grants + wstrace (GPL, pattern
/// only, no code copied) bounded trace bus + Perfetto/OTel naming.
/// 0x222010 trace push: in u32 event_id, out u64 seq|(dropped<<32).
/// 0x222018 grant: in [op,pid,scope,now,ttl] u32s (op0 issue,1 check),
/// out u64 grant_id (issue) or 1/0 allowed (check, ACCESS_DENIED if 0).
pub const IOCTL_RT_DONOR_TRACE_PUSH: u32 = 0x0022_2010;
pub const IOCTL_RT_DONOR_GRANT: u32 = 0x0022_2018;
/// donor_kernel SUD dispatch (NekoNT GPL pattern-only): 0x222020
/// in [op,nr,class] op0 register (duplicate refused), op1 dispatch
/// (unknown nr -> NOT_SUPPORTED deny-default), out u64 class.
pub const IOCTL_RT_SUD_DISPATCH: u32 = 0x0022_2020;
/// donor_shell provisioning gate (dockur/WinBoat MIT patterns):
/// 0x222028 in [loopback,default_cred,cpu,ram_mb,gpu] -> out 1 ok;
/// LAN bind / default creds / out-of-bounds / venus-on-1060 refused.
pub const IOCTL_RT_SHELL_GATE: u32 = 0x0022_2028;
/// donor_compat config gate (Proton/DXVK/vkd3d patterns): 0x222030
/// in [sync,dxvk,vkd3d,arch64] -> out packed config; ntsync requires
/// arch64, dxvk+vkd3d both on allowed (D3D11+D3D12), bad sync refused.
pub const IOCTL_RT_COMPAT_GATE: u32 = 0x0022_2030;
/// donor_checkpoint coordinator (CRIU/DMTCP patterns): 0x222038
/// in [op,gpu] op0 freeze 1 dump 2 restore 3 abort; gpu=1 freeze
/// refused NOT_SUPPORTED (GPU state not checkpointable plain).
pub const IOCTL_RT_CHECKPOINT: u32 = 0x0022_2038;
/// linux_boss ownership gate: 0x222040 in [linux_sched,linux_mem,
/// nk_semantics,vm_shell] -> ok only Linux owns machine, NK owns
/// semantics, VM shell oracle-only (vm_shell must be 0 at runtime).
pub const IOCTL_RT_LINUX_BOSS: u32 = 0x0022_2040;
/// registry authority gate: 0x222048 in [bound,epoch,path_class]
/// path 0 NKTest 1 profile 2 machine; unbound profile/machine
/// refused (user.reg never truth), NKTest always routed.
pub const IOCTL_RT_REG_GATE: u32 = 0x0022_2048;
/// arm router gate: 0x222050 in [service,obj,info] -> out backend
/// 1 translator 2 slice; non-allowlist NOT_SUPPORTED.
pub const IOCTL_RT_ARM_GATE: u32 = 0x0022_2050;
/// token gate: 0x222058 in [session,integrity_rid,groups,privs]
/// session0 refused fail-closed, rid must be known level.
pub const IOCTL_RT_TOKEN_GATE: u32 = 0x0022_2058;
/// sync gate: 0x222060 in [wait_all,mask,signaled] -> out index or
/// 0xFFFFFFFF timeout; wait-all needs full mask.
pub const IOCTL_RT_SYNC_GATE: u32 = 0x0022_2060;
/// profile gate: 0x222068 in [sid_bound,ntuser_present,path_class]
/// 0 hkcu 1 appdata 2 programdata; unbound hkcu/appdata refused.
pub const IOCTL_RT_PROFILE_GATE: u32 = 0x0022_2068;
/// NekoNT QPC gate (GPL-3.0 qpc_math.h port in authority
/// donor_neko_qpc, credited donors/CREDITS.md): 0x222070
/// in 4xu64 [op,tsc,mono,rate] op0 publish/next, op1 value
/// (fresh value, else least), op2 off_floor -> out u64 ticks.
/// Load-bearing: this block is the counter source; it never
/// goes backwards across republish/stale/sleep.
pub const IOCTL_RT_NEKO_QPC: u32 = 0x0022_2070;
/// Finished donor wiring (module-only -> live): input DPI, graphics
/// classify, file share-access, access MIC, session name, PE parse.
/// Each calls the authority donor module directly, no inline copy.
/// 0x222078 input [awareness,sys_dpi,mon_dpi] -> virt|notify<<8
/// 0x222080 graphics [api] -> vulkan floor packed major|minor<<8
/// 0x222088 file [exist_grant,exist_share,desired,share] -> 1 ok
/// 0x222090 access [a_rid,b_rid] -> 0 eq 1 greater 2 less
/// 0x222098 session [len] + name bytes -> 1 ok
/// 0x2220A0 pe: raw PE bytes -> sections|machine_is64<<16
pub const IOCTL_RT_INPUT_GATE: u32 = 0x0022_2078;
pub const IOCTL_RT_GRAPHICS_GATE: u32 = 0x0022_2080;
pub const IOCTL_RT_FILE_GATE: u32 = 0x0022_2088;
pub const IOCTL_RT_ACCESS_GATE: u32 = 0x0022_2090;
pub const IOCTL_RT_SESSION_GATE: u32 = 0x0022_2098;
pub const IOCTL_RT_PE_GATE: u32 = 0x0022_20A0;
/// Oracle gate (single path authority::oracle/donor_oracle):
/// 0x2220A8 in [from,to] lifecycle -> 1 legal transition.
pub const IOCTL_RT_ORACLE_GATE: u32 = 0x0022_20A8;
/// Kernel seam gate (OraKernel+nanokrnl+NK object/rtl/ntabi +
/// ntlinux/nt61/NekoNT, one entity kernel_seam.rs; next piece sync
/// merged in): 0x2220B0 in [op,nr] op0 boot -> piece mask 255,
/// op1 dispatch nr -> class code, unknown deny-default.
pub const IOCTL_RT_KERNEL_SEAM: u32 = 0x0022_20B0;
const DONOR_TRACE_CAP: usize = 64;
/// One translator entity: every donor group meets here, not
/// separate gates with separate statics. compat (Proton/DXVK/
/// vkd3d), shell (dockur/WinBoat/WSLg), checkpoint (CRIU/DMTCP),
/// kernel (OraKernel+nanokrnl+NK+ntlinux/nt61/NekoNT seam),
/// trace (wstrace/tieline grants) share this state and one
/// dispatcher; each call is traced and counted per group.
/// Sources per part: donors/CREDITS.md; Wine parts LGPL-2.1-or-
/// later (patches/NOTICE-WINE.md), none copied here.
pub struct Translator {
    seam: Option<kernel_seam::KernelSeam>,
    qpc: Option<rustytree_authority::donor_neko_qpc::NkQpc>,
    ckpt: u32, // 0 idle 1 frozen 2 dumped
    sud_table: Vec<(u32, u32)>,
    trace: (u64, u64, [u32; DONOR_TRACE_CAP]), // seq, dropped, ring
    grants: Vec<(u64, u32, u32, u64)>,
    grant_seq: u64,
    /// compat, shell, checkpoint, kernel, trace, other
    group_calls: [u64; 6],
}
impl Translator {
    const fn new() -> Self {
        Self { seam: None, qpc: None, ckpt: 0, sud_table: Vec::new(),
               trace: (0, 0, [0; DONOR_TRACE_CAP]), grants: Vec::new(),
               grant_seq: 0, group_calls: [0; 6] }
    }
    fn group_of(code: u32) -> usize {
        match code {
            IOCTL_RT_COMPAT_GATE | IOCTL_RT_GRAPHICS_GATE | IOCTL_RT_PE_GATE => 0,
            IOCTL_RT_SHELL_GATE | IOCTL_RT_SESSION_GATE | IOCTL_RT_PROFILE_GATE => 1,
            IOCTL_RT_CHECKPOINT => 2,
            IOCTL_RT_KERNEL_SEAM | IOCTL_RT_SUD_DISPATCH | IOCTL_RT_NEKO_QPC
            | IOCTL_RT_TOKEN_GATE | IOCTL_RT_SYNC_GATE | IOCTL_RT_ACCESS_GATE
            | IOCTL_RT_ARM_GATE | IOCTL_RT_LINUX_BOSS | IOCTL_RT_REG_GATE => 3,
            IOCTL_RT_DONOR_TRACE_PUSH | IOCTL_RT_DONOR_GRANT => 4,
            _ => 5,
        }
    }
    fn note(&mut self, code: u32) {
        self.group_calls[Self::group_of(code)] += 1;
        self.trace.0 += 1;
        if self.trace.0 > DONOR_TRACE_CAP as u64 { self.trace.1 += 1; }
        let idx = ((self.trace.0 - 1) % DONOR_TRACE_CAP as u64) as usize;
        self.trace.2[idx] = code;
    }
    /// Bitmask of donor groups that have met at this dispatcher.
    fn groups_seen_mask(&self) -> u64 {
        self.group_calls.iter().enumerate()
            .filter(|(_, &n)| n > 0).map(|(i, _)| 1u64 << i).sum()
    }
}
static TRANSLATOR: Mutex<Translator> = Mutex::new(Translator::new());

fn donor_ioctl(code: u32, inp: &[u8], out: &mut [u8]) -> Result<u64, i32> {
    let mut t = TRANSLATOR.lock().unwrap();
    t.note(code);
    donor_dispatch(&mut t, code, inp, out)
}

fn donor_dispatch(t: &mut Translator, code: u32, inp: &[u8], out: &mut [u8]) -> Result<u64, i32> {
    let rd = |i: usize| -> Option<u32> {
        inp.get(i*4..i*4+4).map(|b| u32::from_le_bytes(b.try_into().unwrap()))
    };
    match code {
        IOCTL_RT_DONOR_TRACE_PUSH => {
            let ev = rd(0).ok_or(STATUS_INVALID_PARAMETER)?;
            if ev == 0 { return Err(STATUS_INVALID_PARAMETER); }
            let idx = ((t.trace.0 - 1) % DONOR_TRACE_CAP as u64) as usize;
            t.trace.2[idx] = ev;
            Ok(t.trace.0 | (t.trace.1 << 32))
        }
        IOCTL_RT_DONOR_GRANT => {
            let (op, pid, scope, now, ttl) = (rd(0), rd(1), rd(2), rd(3), rd(4));
            let (op, pid, scope, now, ttl) = match (op, pid, scope, now, ttl) {
                (Some(a), Some(b), Some(c), Some(d), Some(e)) => (a, b, c, d as u64, e as u64),
                _ => return Err(STATUS_INVALID_PARAMETER),
            };
            if pid == 0 || scope == 0 { return Err(STATUS_INVALID_PARAMETER); }
            t.grants.retain(|&(_, _, _, exp)| exp > now);
            match op {
                0 => {
                    if ttl == 0 { return Err(STATUS_INVALID_PARAMETER); }
                    t.grant_seq += 1;
                    let seq = t.grant_seq;
                    t.grants.push((seq, pid, scope, now + ttl));
                    Ok(seq)
                }
                1 => {
                    let want = rd(5).ok_or(STATUS_INVALID_PARAMETER)? as u64;
                    let ok = t.grants.iter().any(|&(id, p, sc, exp)|
                        id == want && p == pid && (sc & scope) == scope && exp > now);
                    if ok { Ok(1) } else { Err(STATUS_ACCESS_DENIED) }
                }
                _ => Err(STATUS_INVALID_PARAMETER),
            }
        }
        IOCTL_RT_SUD_DISPATCH => {
            let (op, nr, class) = match (rd(0), rd(1), rd(2)) {
                (Some(a), Some(b), Some(c)) => (a, b, c),
                _ => return Err(STATUS_INVALID_PARAMETER),
            };
            if class == 0 || class > 4 { return Err(STATUS_INVALID_PARAMETER); }
            match op {
                0 => {
                    if t.sud_table.iter().any(|&(n, _)| n == nr) {
                        Err(STATUS_ACCESS_DENIED) // duplicate refused
                    } else { t.sud_table.push((nr, class)); Ok(class as u64) }
                }
                1 => t.sud_table.iter().find(|&&(n, _)| n == nr)
                    .map(|&(_, c)| c as u64).ok_or(STATUS_NOT_SUPPORTED),
                _ => Err(STATUS_INVALID_PARAMETER),
            }
        }
        IOCTL_RT_SHELL_GATE => {
            let v: Option<Vec<u32>> = (0..5).map(|i| rd(i)).collect();
            let v = v.ok_or(STATUS_INVALID_PARAMETER)?;
            let (loopback, default_cred, cpu, ram_mb, gpu) =
                (v[0], v[1], v[2], v[3], v[4]);
            if loopback != 1 || default_cred != 0 { Err(STATUS_ACCESS_DENIED) }
            else if !(1..=4).contains(&cpu) || !(1024..=6144).contains(&ram_mb) {
                Err(STATUS_INVALID_PARAMETER)
            } else if gpu > 2 { Err(STATUS_NOT_SUPPORTED) }
            else { Ok(1) }
        }
        IOCTL_RT_COMPAT_GATE => {
            let v: Option<Vec<u32>> = (0..4).map(|i| rd(i)).collect();
            let v = v.ok_or(STATUS_INVALID_PARAMETER)?;
            if v[0] > 3 || v[1] > 1 || v[2] > 1 || v[3] > 1 {
                Err(STATUS_INVALID_PARAMETER)
            } else if v[0] == 3 && v[3] != 1 {
                Err(STATUS_NOT_SUPPORTED) // ntsync x86_64 only here
            } else { Ok((v[0] | v[1] << 8 | v[2] << 16 | v[3] << 24) as u64) }
        }
        IOCTL_RT_CHECKPOINT => {
            let (op, gpu) = match (rd(0), rd(1)) {
                (Some(a), Some(b)) => (a, b),
                _ => return Err(STATUS_INVALID_PARAMETER),
            };
            match (op, t.ckpt) {
                (0, 0) if gpu == 1 => Err(STATUS_NOT_SUPPORTED),
                (0, 0) => { t.ckpt = 1; Ok(1) }
                (1, 1) => { t.ckpt = 2; Ok(2) }
                (2, 2) => { t.ckpt = 0; Ok(0) }
                (3, 1) | (3, 2) => { t.ckpt = 0; Ok(0) }
                _ => Err(STATUS_ACCESS_DENIED), // illegal transition
            }
        }
        IOCTL_RT_LINUX_BOSS => {
            let v: Option<Vec<u32>> = (0..4).map(|i| rd(i)).collect();
            let v = v.ok_or(STATUS_INVALID_PARAMETER)?;
            if v == [1, 1, 1, 0] { Ok(1) } else { Err(STATUS_ACCESS_DENIED) }
        }
        IOCTL_RT_REG_GATE => {
            let v: Option<Vec<u32>> = (0..3).map(|i| rd(i)).collect();
            let v = v.ok_or(STATUS_INVALID_PARAMETER)?;
            match v[2] {
                0 => Ok(1),
                1 | 2 if v[0] == 1 && v[1] > 0 => Ok(1),
                1 | 2 => Err(STATUS_ACCESS_DENIED),
                _ => Err(STATUS_INVALID_PARAMETER),
            }
        }
        IOCTL_RT_ARM_GATE => {
            let v: Option<Vec<u32>> = (0..3).map(|i| rd(i)).collect();
            let v = v.ok_or(STATUS_INVALID_PARAMETER)?;
            match route(v[0], v[1], v[2]) {
                Some(RouterBackend::RustTranslator) => Ok(1),
                Some(RouterBackend::UnicornSlice) => Ok(2),
                None => Err(STATUS_NOT_SUPPORTED),
            }
        }
        IOCTL_RT_TOKEN_GATE => {
            let v: Option<Vec<u32>> = (0..4).map(|i| rd(i)).collect();
            let v = v.ok_or(STATUS_INVALID_PARAMETER)?;
            if v[0] == 0 { Err(STATUS_ACCESS_DENIED) }
            else if !matches!(v[1], 0 | 4096 | 8192 | 12288 | 16384) {
                Err(STATUS_INVALID_PARAMETER)
            } else if v[2] > 64 || v[3] > 64 { Err(STATUS_INVALID_PARAMETER) }
            else { Ok(v[1] as u64) }
        }
        IOCTL_RT_SYNC_GATE => {
            let v: Option<Vec<u32>> = (0..3).map(|i| rd(i)).collect();
            let v = v.ok_or(STATUS_INVALID_PARAMETER)?;
            if v[1] == 0 { Err(STATUS_INVALID_PARAMETER) }
            else if v[0] == 1 {
                if v[2] & v[1] == v[1] { Ok(0) } else { Ok(0xFFFF_FFFF) }
            } else {
                let hit = v[2] & v[1];
                if hit == 0 { Ok(0xFFFF_FFFF) } else { Ok(hit.trailing_zeros() as u64) }
            }
        }
        IOCTL_RT_PROFILE_GATE => {
            let v: Option<Vec<u32>> = (0..3).map(|i| rd(i)).collect();
            let v = v.ok_or(STATUS_INVALID_PARAMETER)?;
            match v[2] {
                2 => Ok(1),
                0 | 1 if v[0] == 1 && v[1] == 1 => Ok(1),
                0 | 1 => Err(STATUS_ACCESS_DENIED),
                _ => Err(STATUS_INVALID_PARAMETER),
            }
        }
        IOCTL_RT_NEKO_QPC => {
            let rd64 = |i: usize| inp.get(i*8..i*8+8)
                .map(|b| u64::from_le_bytes(b.try_into().unwrap()));
            let (op, tsc, mono, rate) = match (rd64(0), rd64(1), rd64(2), rd64(3)) {
                (Some(a), Some(b), Some(c), Some(d)) => (a, b, c, d),
                _ => return Err(STATUS_INVALID_PARAMETER),
            };
            let g = &mut t.qpc;
            match op {
                0 => {
                    if rate == 0 { return Err(STATUS_INVALID_PARAMETER); }
                    let old = g.unwrap_or_default();
                    let was_on = g.is_some();
                    let n = old.next(was_on, tsc, mono, 0, rate);
                    *g = Some(n);
                    Ok(n.base_qpc)
                }
                1 => match *g {
                    Some(b) => Ok(if b.fresh(tsc) { b.value(tsc).0 } else { b.least(mono) }),
                    None => Err(STATUS_NOT_SUPPORTED),
                },
                2 => match *g {
                    Some(b) => Ok(b.off_floor(tsc, mono)),
                    None => Err(STATUS_NOT_SUPPORTED),
                },
                _ => Err(STATUS_INVALID_PARAMETER),
            }
        }
        IOCTL_RT_INPUT_GATE => {
            use rustytree_authority::donor_input::{dpi_decision, DpiAwareness};
            let v: Option<Vec<u32>> = (0..3).map(|i| rd(i)).collect();
            let v = v.ok_or(STATUS_INVALID_PARAMETER)?;
            let aw = match v[0] { 0=>DpiAwareness::Unaware, 1=>DpiAwareness::System,
                2=>DpiAwareness::PerMonitorV1, 3=>DpiAwareness::PerMonitorV2,
                _=>return Err(STATUS_INVALID_PARAMETER) };
            if v[1]==0 || v[2]==0 { return Err(STATUS_INVALID_PARAMETER); }
            let d = dpi_decision(aw, v[1], v[2]);
            Ok((d.virtualized as u64) | ((d.notify as u64) << 8))
        }
        IOCTL_RT_GRAPHICS_GATE => {
            use rustytree_authority::donor_graphics::{vulkan_floor_for, GraphicsApi, TranslationLayer};
            let api = match rd(0).ok_or(STATUS_INVALID_PARAMETER)? {
                0=>GraphicsApi::D3d8,1=>GraphicsApi::D3d9,2=>GraphicsApi::D3d10,
                3=>GraphicsApi::D3d11,4=>GraphicsApi::D3d12,5=>GraphicsApi::Vulkan,
                6=>GraphicsApi::OpenGl,_=>return Err(STATUS_INVALID_PARAMETER) };
            let layer = match rd(1).unwrap_or(0) {
                0=>TranslationLayer::DxvkModern,1=>TranslationLayer::Vkd3dProton,
                _=>return Err(STATUS_INVALID_PARAMETER) };
            match vulkan_floor_for(layer, api) {
                Some(v)=>Ok((v.major as u64)|((v.minor as u64)<<8)),
                None=>Err(STATUS_NOT_SUPPORTED) }
        }
        IOCTL_RT_FILE_GATE => {
            use rustytree_authority::donor_file::{check_share_access, FileAccess, OpenHandle, ShareMode};
            let v: Option<Vec<u32>> = (0..4).map(|i| rd(i)).collect();
            let v = v.ok_or(STATUS_INVALID_PARAMETER)?;
            let existing=[OpenHandle{granted:FileAccess(v[0]),share:ShareMode(v[1])}];
            match check_share_access(&existing, FileAccess(v[2]), ShareMode(v[3])) {
                Ok(())=>Ok(1), Err(_)=>Err(STATUS_ACCESS_DENIED) }
        }
        IOCTL_RT_ACCESS_GATE => {
            use rustytree_authority::donor_access::{mic_compare, IntegrityLevel};
            let (a,b)=match (rd(0),rd(1)){(Some(a),Some(b))=>(a,b),_=>return Err(STATUS_INVALID_PARAMETER)};
            Ok(match mic_compare(IntegrityLevel(a),IntegrityLevel(b)) {
                std::cmp::Ordering::Equal=>0, std::cmp::Ordering::Greater=>1,
                std::cmp::Ordering::Less=>2 })
        }
        IOCTL_RT_SESSION_GATE => {
            let len = rd(0).ok_or(STATUS_INVALID_PARAMETER)? as usize;
            let name = inp.get(4..4+len).ok_or(STATUS_INVALID_PARAMETER)?;
            let name = std::str::from_utf8(name).map_err(|_| STATUS_INVALID_PARAMETER)?;
            match rustytree_authority::donor_session::validate_object_name(name, 260) {
                Ok(())=>Ok(1), Err(_)=>Err(STATUS_INVALID_PARAMETER) }
        }
        IOCTL_RT_PE_GATE => {
            match rustytree_authority::donor_pe::PeImage::parse_headers(inp) {
                Ok(img)=>Ok((img.coff.number_of_sections as u64)
                    | ((img.is_64bit() as u64)<<16)),
                Err(_)=>Err(STATUS_INVALID_PARAMETER) }
        }
        IOCTL_RT_ORACLE_GATE => {
            use rustytree_authority::oracle::Lifecycle;
            let lc=|v:u32| match v {0=>Some(Lifecycle::Created),1=>Some(Lifecycle::Starting),
                2=>Some(Lifecycle::Booting),3=>Some(Lifecycle::Ready),4=>Some(Lifecycle::Snapshotting),
                5=>Some(Lifecycle::RollingBack),6=>Some(Lifecycle::Stopping),7=>Some(Lifecycle::Stopped),
                8=>Some(Lifecycle::Failed),_=>None};
            match (rd(0).and_then(lc), rd(1).and_then(lc)) {
                (Some(a),Some(b)) if a.can_go_to(b)=>Ok(1),
                (Some(_),Some(_))=>Err(STATUS_ACCESS_DENIED),
                _=>Err(STATUS_INVALID_PARAMETER) }
        }
        IOCTL_RT_KERNEL_SEAM => {
            let (op, nr) = match (rd(0), rd(1)) {
                (Some(a), Some(b)) => (a, b),
                _ => return Err(STATUS_INVALID_PARAMETER),
            };
            match op {
                0 => {
                    let (seam, mask) = kernel_seam::KernelSeam::boot(1_000_000, 500_000, 1 << 62);
                    t.seam = Some(seam);
                    Ok(mask as u64)
                }
                2 => Ok(t.groups_seen_mask()),
                1 => match t.seam.as_mut() {
                    Some(seam) => Ok(seam.dispatch(nr, 1_000_100, 500_100).0 as u64),
                    None => Err(STATUS_NOT_SUPPORTED),
                },
                _ => Err(STATUS_INVALID_PARAMETER),
            }
        }
        _ => Err(STATUS_NOT_SUPPORTED),
    }.map(|v| { out[..8].copy_from_slice(&v.to_le_bytes()); v })
}

pub const SLICE_FAULT_INJECT_INPUT: u32 = 0xDEAD_F00D;

/// Persistent snapshot for the stateful slice. Committed only when a
/// slice returns STATUS_SUCCESS; fault leaves it byte-identical.
static SLICE_STATE: Mutex<Option<rustytree_nk_slice::SliceState>> = Mutex::new(None);

#[no_mangle]
pub unsafe extern "C" fn rustytree_nkom_driver_slice_ioctl(
    code: u32,
    in_buffer: *const u8,
    in_length: u32,
    out_buffer: *mut u8,
    out_length: u32,
    return_length: *mut u32,
) -> i32 {
    use rustytree_nk_slice::{
        run_slice, SliceInput, SliceState, Stub, DATA_BASE, IMAGE_BASE, STATE_BASE, STUB_BASE,
    };
    if route(SVC_DRIVER_SLICE, OBJ_DRIVER, code) != Some(RouterBackend::UnicornSlice)
        || !matches!(code, IOCTL_NK_DRIVER_SLICE | IOCTL_NK_DRIVER_SLICE_STATEFUL
            | IOCTL_RT_DONOR_TRACE_PUSH | IOCTL_RT_DONOR_GRANT | IOCTL_RT_SUD_DISPATCH | IOCTL_RT_SHELL_GATE | IOCTL_RT_COMPAT_GATE | IOCTL_RT_CHECKPOINT | IOCTL_RT_LINUX_BOSS | IOCTL_RT_REG_GATE | IOCTL_RT_ARM_GATE | IOCTL_RT_TOKEN_GATE | IOCTL_RT_SYNC_GATE | IOCTL_RT_PROFILE_GATE | IOCTL_RT_NEKO_QPC | IOCTL_RT_INPUT_GATE | IOCTL_RT_GRAPHICS_GATE | IOCTL_RT_FILE_GATE | IOCTL_RT_ACCESS_GATE | IOCTL_RT_SESSION_GATE | IOCTL_RT_PE_GATE | IOCTL_RT_ORACLE_GATE | IOCTL_RT_INPUT_GATE | IOCTL_RT_GRAPHICS_GATE | IOCTL_RT_FILE_GATE | IOCTL_RT_ACCESS_GATE | IOCTL_RT_SESSION_GATE | IOCTL_RT_PE_GATE | IOCTL_RT_ORACLE_GATE | IOCTL_RT_KERNEL_SEAM)
    {
        return STATUS_NOT_SUPPORTED;
    }
    if matches!(code, IOCTL_RT_DONOR_TRACE_PUSH | IOCTL_RT_DONOR_GRANT | IOCTL_RT_SUD_DISPATCH | IOCTL_RT_SHELL_GATE | IOCTL_RT_COMPAT_GATE | IOCTL_RT_CHECKPOINT | IOCTL_RT_LINUX_BOSS | IOCTL_RT_REG_GATE | IOCTL_RT_ARM_GATE | IOCTL_RT_TOKEN_GATE | IOCTL_RT_SYNC_GATE | IOCTL_RT_PROFILE_GATE | IOCTL_RT_NEKO_QPC | IOCTL_RT_INPUT_GATE | IOCTL_RT_GRAPHICS_GATE | IOCTL_RT_FILE_GATE | IOCTL_RT_ACCESS_GATE | IOCTL_RT_SESSION_GATE | IOCTL_RT_PE_GATE | IOCTL_RT_ORACLE_GATE | IOCTL_RT_INPUT_GATE | IOCTL_RT_GRAPHICS_GATE | IOCTL_RT_FILE_GATE | IOCTL_RT_ACCESS_GATE | IOCTL_RT_SESSION_GATE | IOCTL_RT_PE_GATE | IOCTL_RT_ORACLE_GATE | IOCTL_RT_KERNEL_SEAM) {
        if return_length.is_null() { return STATUS_INVALID_PARAMETER; }
        *return_length = 0;
        if in_buffer.is_null() || out_buffer.is_null() { return STATUS_INVALID_PARAMETER; }
        if out_length < 8 { *return_length = 8; return STATUS_BUFFER_TOO_SMALL; }
        let inp = std::slice::from_raw_parts(in_buffer, in_length as usize);
        let mut tmp = [0u8; 8];
        return match donor_ioctl(code, inp, &mut tmp) {
            Ok(_) => {
                std::ptr::copy_nonoverlapping(tmp.as_ptr(), out_buffer, 8);
                *return_length = 8;
                STATUS_SUCCESS
            }
            Err(st) => st, // no partial write-back
        };
    }
    if return_length.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    *return_length = 0; // failure default: nothing written back
    if in_buffer.is_null() || out_buffer.is_null() || in_length < 4 {
        return STATUS_INVALID_PARAMETER;
    }
    if out_length < 8 {
        *return_length = 8; // required length, buffer untouched
        return STATUS_BUFFER_TOO_SMALL;
    }
    let input = u32::from_le_bytes(
        std::slice::from_raw_parts(in_buffer, 4).try_into().unwrap(),
    );
    let stateful = code == IOCTL_NK_DRIVER_SLICE_STATEFUL;
    let fault_inject = stateful && input == SLICE_FAULT_INJECT_INPUT;
    // Foreign routines. Normal: eax=[rcx] input; ebx=eax; call
    // ntoskrnl!KeQuerySystemTime stub; rax+=rbx; [stateful:
    // rax+=[rsi] counter; inc qword [rsi]]; [rdx]=rax;
    // xor eax,eax (STATUS_SUCCESS); ret.
    // Fault-inject: [rdx]=0xBAD; inc qword [rsi]; jmp unmapped.
    let code_bytes = if fault_inject {
        let mut c = vec![0x48, 0xC7, 0x02];
        c.extend_from_slice(&0xBADu32.to_le_bytes());
        c.extend_from_slice(&[0x48, 0xFF, 0x06, 0x48, 0xB8]);
        c.extend_from_slice(&0x50_0000_0000u64.to_le_bytes());
        c.extend_from_slice(&[0xFF, 0xE0]);
        c
    } else {
        let rel = (STUB_BASE as i64 - (IMAGE_BASE as i64 + 9)) as i32;
        let mut c = vec![0x8B, 0x01, 0x89, 0xC3, 0xE8];
        c.extend_from_slice(&rel.to_le_bytes());
        c.extend_from_slice(&[0x48, 0x01, 0xD8]); // add rax,rbx
        if stateful {
            c.extend_from_slice(&[0x48, 0x03, 0x06]); // add rax,[rsi]
            c.extend_from_slice(&[0x48, 0xFF, 0x06]); // inc qword [rsi]
        }
        c.extend_from_slice(&[0x48, 0x89, 0x02, 0x31, 0xC0, 0xC3]);
        c
    };
    let mut data = vec![0u8; 0x1008];
    data[..4].copy_from_slice(&input.to_le_bytes());
    // Snapshot seed for stateful code (counter page + rsi=STATE_BASE).
    let mut guard = if stateful {
        Some(SLICE_STATE.lock().unwrap())
    } else {
        None
    };
    let seed_state = guard.as_ref().map(|g| {
        let mut st = (**g).clone().unwrap_or_default();
        st.rsi = STATE_BASE;
        st
    });
    let out = run_slice(&SliceInput {
        image: code_bytes,
        seed_rcx: DATA_BASE,
        seed_rdx: DATA_BASE + 0x1000,
        stubs: vec![Stub { name: "ntoskrnl!KeQuerySystemTime".into(), return_value: 1000 }],
        data,
        readback_data: Some((0x1000, 8)),
        state: seed_state,
        ..Default::default()
    });
    // Atomic commit + write-back: success only. On fault the caller
    // buffer stays untouched, return_length stays 0, and the stored
    // snapshot is not replaced (counter not bumped).
    if out.status != STATUS_SUCCESS || !out.context_roundtrip || out.readback.len() != 8 {
        return if out.status != STATUS_SUCCESS { out.status } else { STATUS_NOT_SUPPORTED };
    }
    if let (Some(g), Some(new_state)) = (guard.as_mut(), out.state) {
        **g = Some(new_state);
    }
    std::ptr::copy_nonoverlapping(out.readback.as_ptr(), out_buffer, 8);
    *return_length = 8;
    out.rax as i32 // slice NTSTATUS return, written back to native caller
}

#[cfg(test)]
mod driver_slice_tests {
    use super::*;
    #[test]
    fn driver_slice_ioctl_allowlist_only() {
        let input = 42u32.to_le_bytes();
        let mut out = [0u8; 8];
        let mut ret = 0u32;
        let st = unsafe { rustytree_nkom_driver_slice_ioctl(
            IOCTL_NK_DRIVER_SLICE, input.as_ptr(), 4, out.as_mut_ptr(), 8, &mut ret) };
        assert_eq!(st, STATUS_SUCCESS);
        assert_eq!(ret, 8);
        assert_eq!(u64::from_le_bytes(out), 1042);
        // Non-allowlisted code: explicit NOT_SUPPORTED, no slice run.
        let st = unsafe { rustytree_nkom_driver_slice_ioctl(
            0x0022_2004, input.as_ptr(), 4, out.as_mut_ptr(), 8, &mut ret) };
        assert_eq!(st, STATUS_NOT_SUPPORTED);
        // Short input: invalid parameter, nothing written back.
        let st = unsafe { rustytree_nkom_driver_slice_ioctl(
            IOCTL_NK_DRIVER_SLICE, input.as_ptr(), 2, out.as_mut_ptr(), 8, &mut ret) };
        assert_eq!(st, STATUS_INVALID_PARAMETER);
        // Short output: explicit BUFFER_TOO_SMALL + required length,
        // buffer untouched.
        let mut small = [0xA5u8; 4];
        let st = unsafe { rustytree_nkom_driver_slice_ioctl(
            IOCTL_NK_DRIVER_SLICE, input.as_ptr(), 4, small.as_mut_ptr(), 4, &mut ret) };
        assert_eq!(st, STATUS_BUFFER_TOO_SMALL);
        assert_eq!(ret, 8);
        assert_eq!(small, [0xA5u8; 4]);
    }

    #[test]
    fn driver_slice_stateful_counter_and_fault_no_commit() {
        // Stateful: input 42 + stub 1000 + counter(0,1,2...) each call.
        // (Counter is process-global; assert deltas, not absolutes,
        // so test order cannot flake it.)
        let call = |input: u32, out: &mut [u8; 8]| {
            let mut ret = 0u32;
            let st = unsafe { rustytree_nkom_driver_slice_ioctl(
                IOCTL_NK_DRIVER_SLICE_STATEFUL,
                input.to_le_bytes().as_ptr(), 4, out.as_mut_ptr(), 8, &mut ret) };
            (st, ret)
        };
        let mut out = [0u8; 8];
        let (st, ret) = call(42, &mut out);
        assert_eq!((st, ret), (STATUS_SUCCESS, 8));
        let first = u64::from_le_bytes(out);
        assert!(first >= 1042);
        // Fault injection: routine writes 0xBAD + bumps counter then
        // jumps unmapped. Explicit status, buffer untouched,
        // return_length 0, counter NOT committed.
        let mut sentinel = [0xA5u8; 8];
        let (st, ret) = call(SLICE_FAULT_INJECT_INPUT, &mut sentinel);
        assert_eq!(st, STATUS_NOT_SUPPORTED);
        assert_eq!(ret, 0);
        assert_eq!(sentinel, [0xA5u8; 8], "no partial write-back");
        // Next good call: counter advanced by exactly 1 from `first`
        // (the fault bump was rolled back / never committed).
        let (st, _) = call(42, &mut out);
        assert_eq!(st, STATUS_SUCCESS);
        assert_eq!(u64::from_le_bytes(out), first + 1);
    }


    #[test]
    fn finished_donor_gates_5_cycles() {
        let call = |code: u32, bytes: &[u8]| {
            let mut out=[0u8;8]; let mut ret=0u32;
            let st=unsafe{rustytree_nkom_driver_slice_ioctl(code,bytes.as_ptr(),bytes.len() as u32,out.as_mut_ptr(),8,&mut ret)};
            (st,u64::from_le_bytes(out)) };
        let u32s=|v:&[u32]| v.iter().flat_map(|x|x.to_le_bytes()).collect::<Vec<u8>>();
        // minimal PE32+ header: MZ, e_lfanew=64, PE sig, amd64, 1 section
        let mut pe=vec![0u8;0x600];
        pe[0]=b'M'; pe[1]=b'Z'; pe[60..64].copy_from_slice(&64u32.to_le_bytes());
        pe[64..68].copy_from_slice(b"PE\0\0");
        pe[68..70].copy_from_slice(&0x8664u16.to_le_bytes());
        pe[70..72].copy_from_slice(&1u16.to_le_bytes());
        pe[84..86].copy_from_slice(&240u16.to_le_bytes());
        pe[88..90].copy_from_slice(&0x20bu16.to_le_bytes());
        pe[328..333].copy_from_slice(b".text");
        pe[336..340].copy_from_slice(&0x100u32.to_le_bytes());
        pe[340..344].copy_from_slice(&0x1000u32.to_le_bytes());
        pe[344..348].copy_from_slice(&0x200u32.to_le_bytes());
        pe[348..352].copy_from_slice(&0x200u32.to_le_bytes());
        for _ in 0..5 {
            assert_eq!(call(IOCTL_RT_INPUT_GATE,&u32s(&[3,96,192])),(STATUS_SUCCESS,0x100));
            let (st,v)=call(IOCTL_RT_GRAPHICS_GATE,&u32s(&[3,0])); assert_eq!(st,STATUS_SUCCESS); assert!(v>0);
            assert_eq!(call(IOCTL_RT_FILE_GATE,&u32s(&[1,1,1,1])),(STATUS_SUCCESS,1));
            assert_eq!(call(IOCTL_RT_FILE_GATE,&u32s(&[2,0,1,1])).0,STATUS_ACCESS_DENIED);
            assert_eq!(call(IOCTL_RT_ACCESS_GATE,&u32s(&[16384,8192])),(STATUS_SUCCESS,1));
            let mut nm=5u32.to_le_bytes().to_vec(); nm.extend_from_slice(b"NKObj");
            assert_eq!(call(IOCTL_RT_SESSION_GATE,&nm),(STATUS_SUCCESS,1));
            assert_eq!(call(IOCTL_RT_PE_GATE,&pe),(STATUS_SUCCESS,1|(1<<16)));
            assert_eq!(call(IOCTL_RT_ORACLE_GATE,&u32s(&[0,1])),(STATUS_SUCCESS,1));
            assert_eq!(call(IOCTL_RT_ORACLE_GATE,&u32s(&[0,3])).0,STATUS_ACCESS_DENIED);
        }
    }
    #[test]
    fn donor_trace_and_grant_5_cycles() {
        let call = |code: u32, inp: &[u32]| {
            let bytes: Vec<u8> = inp.iter().flat_map(|v| v.to_le_bytes()).collect();
            let mut out = [0u8; 8]; let mut ret = 0u32;
            let st = unsafe { rustytree_nkom_driver_slice_ioctl(
                code, bytes.as_ptr(), bytes.len() as u32,
                out.as_mut_ptr(), 8, &mut ret) };
            (st, ret, u64::from_le_bytes(out))
        };
        let mut last_seq = 0;
        for i in 0..5u32 {
            let (st, ret, v) = call(IOCTL_RT_DONOR_TRACE_PUSH, &[0xD000 + i]);
            assert_eq!((st, ret), (STATUS_SUCCESS, 8));
            assert!((v & 0xffff_ffff) > last_seq); last_seq = v & 0xffff_ffff;
            // issue grant pid 4242 scope 0b11 ttl 100 at now=1000+i
            let (st, _, id) = call(IOCTL_RT_DONOR_GRANT, &[0, 4242, 0b11, 1000 + i, 100]);
            assert_eq!(st, STATUS_SUCCESS); assert!(id > 0);
            let (st, _, ok) = call(IOCTL_RT_DONOR_GRANT,
                &[1, 4242, 0b01, 1000 + i, 0, id as u32]);
            assert_eq!((st, ok), (STATUS_SUCCESS, 1));
            // wrong pid denied, expired denied, scope superset denied
            assert_eq!(call(IOCTL_RT_DONOR_GRANT,
                &[1, 9999, 0b01, 1000 + i, 0, id as u32]).0, STATUS_ACCESS_DENIED);
            assert_eq!(call(IOCTL_RT_DONOR_GRANT,
                &[1, 4242, 0b01, 2000 + i, 0, id as u32]).0, STATUS_ACCESS_DENIED);
            assert_eq!(call(IOCTL_RT_DONOR_GRANT,
                &[1, 4242, 0b100, 1000 + i, 0, id as u32]).0, STATUS_ACCESS_DENIED);
        }
        assert_eq!(call(IOCTL_RT_DONOR_TRACE_PUSH, &[0]).0, STATUS_INVALID_PARAMETER);
    }

    #[test]
    fn sud_dispatch_5_cycles() {
        let call = |inp: &[u32]| {
            let bytes: Vec<u8> = inp.iter().flat_map(|v| v.to_le_bytes()).collect();
            let mut out = [0u8; 8]; let mut ret = 0u32;
            let st = unsafe { rustytree_nkom_driver_slice_ioctl(
                IOCTL_RT_SUD_DISPATCH, bytes.as_ptr(), bytes.len() as u32,
                out.as_mut_ptr(), 8, &mut ret) };
            (st, u64::from_le_bytes(out))
        };
        for i in 0..5u32 {
            let nr = 0x9000 + i; let class = 1 + (i % 4);
            assert_eq!(call(&[0, nr, class]), (STATUS_SUCCESS, class as u64));
            assert_eq!(call(&[1, nr, class]), (STATUS_SUCCESS, class as u64));
            assert_eq!(call(&[0, nr, class]).0, STATUS_ACCESS_DENIED);
            assert_eq!(call(&[1, 0xDEAD, 1]).0, STATUS_NOT_SUPPORTED);
        }
    }

    #[test]
    fn shell_gate_5_cycles() {
        let call = |inp: &[u32]| {
            let bytes: Vec<u8> = inp.iter().flat_map(|v| v.to_le_bytes()).collect();
            let mut out = [0u8; 8]; let mut ret = 0u32;
            unsafe { rustytree_nkom_driver_slice_ioctl(
                IOCTL_RT_SHELL_GATE, bytes.as_ptr(), bytes.len() as u32,
                out.as_mut_ptr(), 8, &mut ret) }
        };
        for i in 0..5u32 {
            assert_eq!(call(&[1, 0, 2, 4096, i % 3]), STATUS_SUCCESS);
            assert_eq!(call(&[0, 0, 2, 4096, 0]), STATUS_ACCESS_DENIED);
            assert_eq!(call(&[1, 1, 2, 4096, 0]), STATUS_ACCESS_DENIED);
            assert_eq!(call(&[1, 0, 99, 4096, 0]), STATUS_INVALID_PARAMETER);
        }
    }

    #[test]
    fn compat_gate_5_cycles() {
        let call = |inp: &[u32]| {
            let bytes: Vec<u8> = inp.iter().flat_map(|v| v.to_le_bytes()).collect();
            let mut out = [0u8; 8]; let mut ret = 0u32;
            let st = unsafe { rustytree_nkom_driver_slice_ioctl(
                IOCTL_RT_COMPAT_GATE, bytes.as_ptr(), bytes.len() as u32,
                out.as_mut_ptr(), 8, &mut ret) };
            (st, u64::from_le_bytes(out))
        };
        for sync in 0..4u32 {
            let (st, packed) = call(&[sync, 1, 1, 1]);
            assert_eq!(st, STATUS_SUCCESS);
            assert_eq!(packed & 0xff, sync as u64);
        }
        assert_eq!(call(&[3, 1, 0, 0]).0, STATUS_NOT_SUPPORTED);
        assert_eq!(call(&[9, 0, 0, 1]).0, STATUS_INVALID_PARAMETER);
        assert_eq!(call(&[3, 1, 1, 1]).0, STATUS_SUCCESS); // 5th cycle shape
    }

    #[test]
    fn checkpoint_5_cycles() {
        let call = |op: u32, gpu: u32| {
            let bytes: Vec<u8> = [op, gpu].iter().flat_map(|v| v.to_le_bytes()).collect();
            let mut out = [0u8; 8]; let mut ret = 0u32;
            unsafe { rustytree_nkom_driver_slice_ioctl(
                IOCTL_RT_CHECKPOINT, bytes.as_ptr(), bytes.len() as u32,
                out.as_mut_ptr(), 8, &mut ret) }
        };
        // state is process-global; abort first to reach idle from anywhere
        let _ = call(3, 0);
        for _ in 0..5 {
            assert_eq!(call(0, 1), STATUS_NOT_SUPPORTED); // gpu refused
            assert_eq!(call(1, 0), STATUS_ACCESS_DENIED); // dump before freeze
            assert_eq!(call(0, 0), STATUS_SUCCESS);
            assert_eq!(call(1, 0), STATUS_SUCCESS);
            assert_eq!(call(2, 0), STATUS_SUCCESS);
        }
    }

    #[test]
    fn linux_boss_5_cycles() {
        let call = |inp: &[u32]| {
            let bytes: Vec<u8> = inp.iter().flat_map(|v| v.to_le_bytes()).collect();
            let mut out = [0u8; 8]; let mut ret = 0u32;
            unsafe { rustytree_nkom_driver_slice_ioctl(
                IOCTL_RT_LINUX_BOSS, bytes.as_ptr(), bytes.len() as u32,
                out.as_mut_ptr(), 8, &mut ret) }
        };
        for _ in 0..5 {
            assert_eq!(call(&[1, 1, 1, 0]), STATUS_SUCCESS);
            assert_eq!(call(&[0, 1, 1, 0]), STATUS_ACCESS_DENIED);
            assert_eq!(call(&[1, 1, 1, 1]), STATUS_ACCESS_DENIED);
        }
    }

    #[test]
    fn reg_gate_5_cycles() {
        let call = |inp: &[u32]| {
            let bytes: Vec<u8> = inp.iter().flat_map(|v| v.to_le_bytes()).collect();
            let mut out = [0u8; 8]; let mut ret = 0u32;
            unsafe { rustytree_nkom_driver_slice_ioctl(
                IOCTL_RT_REG_GATE, bytes.as_ptr(), bytes.len() as u32,
                out.as_mut_ptr(), 8, &mut ret) }
        };
        for epoch in 1..=5u32 {
            assert_eq!(call(&[0, 0, 0]), STATUS_SUCCESS);
            assert_eq!(call(&[0, 0, 1]), STATUS_ACCESS_DENIED);
            assert_eq!(call(&[1, epoch, 2]), STATUS_SUCCESS);
        }
    }

    #[test]
    fn arm_gate_5_cycles() {
        let call = |inp: &[u32]| {
            let bytes: Vec<u8> = inp.iter().flat_map(|v| v.to_le_bytes()).collect();
            let mut out = [0u8; 8]; let mut ret = 0u32;
            let st = unsafe { rustytree_nkom_driver_slice_ioctl(
                IOCTL_RT_ARM_GATE, bytes.as_ptr(), bytes.len() as u32,
                out.as_mut_ptr(), 8, &mut ret) };
            (st, u64::from_le_bytes(out))
        };
        for _ in 0..5 {
            assert_eq!(call(&[SVC_QUERY_OBJECT, OBJ_FILE, 0]), (STATUS_SUCCESS, 1));
            assert_eq!(call(&[SVC_DRIVER_SLICE, OBJ_DRIVER, 0]), (STATUS_SUCCESS, 2));
            assert_eq!(call(&[999, OBJ_FILE, 0]).0, STATUS_NOT_SUPPORTED);
            assert_eq!(call(&[SVC_QUERY_OBJECT, OBJ_FILE, 99]).0, STATUS_NOT_SUPPORTED);
        }
    }

    #[test]
    fn token_gate_5_cycles() {
        let call = |inp: &[u32]| {
            let bytes: Vec<u8> = inp.iter().flat_map(|v| v.to_le_bytes()).collect();
            let mut out = [0u8; 8]; let mut ret = 0u32;
            unsafe { rustytree_nkom_driver_slice_ioctl(
                IOCTL_RT_TOKEN_GATE, bytes.as_ptr(), bytes.len() as u32,
                out.as_mut_ptr(), 8, &mut ret) }
        };
        for rid in [4096, 8192, 12288, 16384, 8192] {
            assert_eq!(call(&[1, rid, 8, 21]), STATUS_SUCCESS);
            assert_eq!(call(&[0, rid, 8, 21]), STATUS_ACCESS_DENIED);
        }
    }

    #[test]
    fn sync_gate_5_cycles() {
        let call = |inp: &[u32]| {
            let bytes: Vec<u8> = inp.iter().flat_map(|v| v.to_le_bytes()).collect();
            let mut out = [0u8; 8]; let mut ret = 0u32;
            let st = unsafe { rustytree_nkom_driver_slice_ioctl(
                IOCTL_RT_SYNC_GATE, bytes.as_ptr(), bytes.len() as u32,
                out.as_mut_ptr(), 8, &mut ret) };
            (st, u64::from_le_bytes(out))
        };
        for i in 0..5u32 {
            assert_eq!(call(&[0, 0b101, 0b100]), (STATUS_SUCCESS, 2));
            assert_eq!(call(&[1, 0b101, 0b100]), (STATUS_SUCCESS, 0xFFFF_FFFF));
            assert_eq!(call(&[1, 0b101, 0b101]), (STATUS_SUCCESS, 0));
            let _ = i;
        }
    }

    #[test]
    fn neko_qpc_gate_5_cycles() {
        let call = |inp: &[u64]| {
            let bytes: Vec<u8> = inp.iter().flat_map(|v| v.to_le_bytes()).collect();
            let mut out = [0u8; 8]; let mut ret = 0u32;
            let st = unsafe { rustytree_nkom_driver_slice_ioctl(
                IOCTL_RT_NEKO_QPC, bytes.as_ptr(), bytes.len() as u32,
                out.as_mut_ptr(), 8, &mut ret) };
            (st, u64::from_le_bytes(out))
        };
        const RATE: u64 = ((1u128 << 64) / 300) as u64;
        let mut last = 0u64;
        for i in 0..5u64 {
            let tsc = 10_000_000 + i * 3_000_000;
            let mono = 50_000_000 + i * 10_000;
            let (st, base) = call(&[0, tsc, mono, RATE]);
            assert_eq!(st, STATUS_SUCCESS);
            assert!(base >= last, "cycle {i} base {base} < {last}");
            let (st, v) = call(&[1, tsc + 300_000, mono + 1000, 0]);
            assert_eq!(st, STATUS_SUCCESS);
            assert!(v >= base && v - base <= 1001, "cycle {i} v {v} base {base}");
            last = v;
            assert_eq!(call(&[9, tsc, mono, RATE]).0, STATUS_INVALID_PARAMETER);
        }
    }

    #[test]
    fn profile_gate_5_cycles() {
        let call = |inp: &[u32]| {
            let bytes: Vec<u8> = inp.iter().flat_map(|v| v.to_le_bytes()).collect();
            let mut out = [0u8; 8]; let mut ret = 0u32;
            unsafe { rustytree_nkom_driver_slice_ioctl(
                IOCTL_RT_PROFILE_GATE, bytes.as_ptr(), bytes.len() as u32,
                out.as_mut_ptr(), 8, &mut ret) }
        };
        for _ in 0..5 {
            assert_eq!(call(&[1, 1, 0]), STATUS_SUCCESS);
            assert_eq!(call(&[0, 0, 0]), STATUS_ACCESS_DENIED);
            assert_eq!(call(&[0, 0, 2]), STATUS_SUCCESS);
        }
    }
}

/* ---- Token identity classes (profile/save probe) ----
   wineserver owns token values and the TOKEN_QUERY access check; it
   supplies raw SID/group/privilege/DACL bytes. Rust validates and
   serializes the user-visible TOKEN_* layouts (allowlist: TokenUser,
   TokenGroups, TokenLogonSid, TokenPrivileges, TokenOwner,
   TokenDefaultDacl; TokenIntegrityLevel above). Adapter holds no
   token state and never denies on its own. 64-bit layout. */

fn token_valid_sid(b: &[u8]) -> bool {
    b.len() >= 8 && b[0] == 1 && b.len() == 8 + 4 * b[1] as usize
}

fn token_out(buffer: *mut u8, length: u32, required: u32, return_length: *mut u32) -> Option<&'static mut [u8]> {
    if !return_length.is_null() { unsafe { *return_length = required; } }
    if buffer.is_null() || length < required { return None; }
    Some(unsafe { std::slice::from_raw_parts_mut(buffer, required as usize) })
}

/// TOKEN_USER (with_attributes=1, header 16) / TOKEN_OWNER (0, header 8):
/// pointer to SID placed right after the header.
#[no_mangle]
pub unsafe extern "C" fn rustytree_nkom_format_token_sid(
    sid: *const u8, sid_length: u32, attributes: u32, with_attributes: u32,
    buffer: *mut u8, length: u32, return_length: *mut u32) -> i32 {
    if sid.is_null() { return STATUS_INVALID_PARAMETER; }
    let sid = std::slice::from_raw_parts(sid, sid_length as usize);
    if !token_valid_sid(sid) { return STATUS_INVALID_SID; }
    let header: u32 = if with_attributes != 0 { 16 } else { 8 };
    let required = header + sid_length;
    let Some(out) = token_out(buffer, length, required, return_length) else {
        return STATUS_BUFFER_TOO_SMALL;
    };
    out.fill(0);
    out[0..8].copy_from_slice(&((buffer as u64) + header as u64).to_le_bytes());
    if with_attributes != 0 {
        out[8..12].copy_from_slice(&attributes.to_le_bytes());
    }
    out[header as usize..].copy_from_slice(sid);
    STATUS_SUCCESS
}

/// TOKEN_GROUPS / TokenLogonSid: count, SID_AND_ATTRIBUTES entries,
/// then the SID blob. attrs[] and sids blob come from wineserver.
#[no_mangle]
pub unsafe extern "C" fn rustytree_nkom_format_token_groups(
    attrs: *const u32, count: u32, sids: *const u8, sids_length: u32,
    buffer: *mut u8, length: u32, return_length: *mut u32) -> i32 {
    if count > 1024 || (count > 0 && (attrs.is_null() || sids.is_null())) {
        return STATUS_INVALID_PARAMETER;
    }
    let attrs = if count == 0 { &[][..] } else { std::slice::from_raw_parts(attrs, count as usize) };
    let sids = if sids_length == 0 { &[][..] } else { std::slice::from_raw_parts(sids, sids_length as usize) };
    // Validate SID sequence consumes the blob exactly.
    let mut off = 0usize;
    for _ in 0..count {
        if off + 8 > sids.len() { return STATUS_INVALID_SID; }
        let slen = 8 + 4 * sids[off + 1] as usize;
        if off + slen > sids.len() || !token_valid_sid(&sids[off..off + slen]) {
            return STATUS_INVALID_SID;
        }
        off += slen;
    }
    if off != sids.len() { return STATUS_INVALID_SID; }
    let entries = 8 + 16 * count;
    let required = entries + sids_length;
    let Some(out) = token_out(buffer, length, required, return_length) else {
        return STATUS_BUFFER_TOO_SMALL;
    };
    out.fill(0);
    out[0..4].copy_from_slice(&count.to_le_bytes());
    let mut sid_off = entries as usize;
    let mut blob_off = 0usize;
    for i in 0..count as usize {
        let e = 8 + 16 * i;
        out[e..e + 8].copy_from_slice(&((buffer as u64) + sid_off as u64).to_le_bytes());
        out[e + 8..e + 12].copy_from_slice(&attrs[i].to_le_bytes());
        let slen = 8 + 4 * sids[blob_off + 1] as usize;
        sid_off += slen;
        blob_off += slen;
    }
    out[entries as usize..].copy_from_slice(sids);
    STATUS_SUCCESS
}

/// TOKEN_PRIVILEGES: count at 0, entries at +4, 12 bytes each
/// (LUID low/high + attributes) — the layout wineserver supplies.
#[no_mangle]
pub unsafe extern "C" fn rustytree_nkom_format_token_privileges(
    privs: *const u8, count: u32,
    buffer: *mut u8, length: u32, return_length: *mut u32) -> i32 {
    if count > 1024 || (count > 0 && privs.is_null()) {
        return STATUS_INVALID_PARAMETER;
    }
    let required = 4 + 12 * count;
    let Some(out) = token_out(buffer, length, required, return_length) else {
        return STATUS_BUFFER_TOO_SMALL;
    };
    out.fill(0);
    out[0..4].copy_from_slice(&count.to_le_bytes());
    if count > 0 {
        let src = std::slice::from_raw_parts(privs, 12 * count as usize);
        out[4..].copy_from_slice(src);
    }
    STATUS_SUCCESS
}

/// TOKEN_DEFAULT_DACL: pointer + ACL. Validates ACL header and ACE
/// walk; acl_length 0 -> NULL DefaultDacl (all-access semantics).
#[no_mangle]
pub unsafe extern "C" fn rustytree_nkom_format_token_default_dacl(
    acl: *const u8, acl_length: u32,
    buffer: *mut u8, length: u32, return_length: *mut u32) -> i32 {
    if acl_length > 0 {
        if acl.is_null() || acl_length < 8 { return STATUS_INVALID_PARAMETER; }
        let acl = std::slice::from_raw_parts(acl, acl_length as usize);
        let size = u16::from_le_bytes([acl[2], acl[3]]) as usize;
        let count = u16::from_le_bytes([acl[4], acl[5]]) as usize;
        if acl[0] != 2 || size != acl.len() { return STATUS_INVALID_PARAMETER; }
        let mut off = 8usize;
        for _ in 0..count {
            if off + 4 > acl.len() { return STATUS_INVALID_PARAMETER; }
            let ace_size = u16::from_le_bytes([acl[off + 2], acl[off + 3]]) as usize;
            if ace_size < 8 || off + ace_size > acl.len() {
                return STATUS_INVALID_PARAMETER;
            }
            // ACCESS_ALLOWED/DENIED ACE: mask + SID must validate.
            if acl[off] <= 1 && !token_valid_sid(&acl[off + 8..off + ace_size]) {
                return STATUS_INVALID_SID;
            }
            off += ace_size;
        }
        if off != acl.len() { return STATUS_INVALID_PARAMETER; }
    }
    let required = 8 + acl_length;
    let Some(out) = token_out(buffer, length, required, return_length) else {
        return STATUS_BUFFER_TOO_SMALL;
    };
    out.fill(0);
    if acl_length > 0 {
        out[0..8].copy_from_slice(&((buffer as u64) + 8).to_le_bytes());
        let src = std::slice::from_raw_parts(acl, acl_length as usize);
        out[8..].copy_from_slice(src);
    }
    STATUS_SUCCESS
}

#[cfg(test)]
mod token_class_tests {
    use super::*;
    fn sid(subs: &[u32]) -> Vec<u8> {
        let mut v = vec![1u8, subs.len() as u8, 0, 0, 0, 0, 0, 5];
        for s in subs { v.extend_from_slice(&s.to_le_bytes()); }
        v
    }
    #[test]
    fn token_sid_user_owner() {
        let user = sid(&[21, 1, 2, 3, 1000]);
        let mut buf = [0u8; 64]; let mut ret = 0;
        let st = unsafe { rustytree_nkom_format_token_sid(user.as_ptr(), user.len() as u32, 0, 1, buf.as_mut_ptr(), 64, &mut ret) };
        assert_eq!(st, STATUS_SUCCESS); assert_eq!(ret, 16 + 28);
        assert_eq!(&buf[16..16 + 28], &user[..]);
        let st = unsafe { rustytree_nkom_format_token_sid(user.as_ptr(), user.len() as u32, 0, 0, buf.as_mut_ptr(), 10, &mut ret) };
        assert_eq!(st, STATUS_BUFFER_TOO_SMALL); assert_eq!(ret, 8 + 28);
        let bad = [1u8, 5, 0, 0];
        assert_eq!(unsafe { rustytree_nkom_format_token_sid(bad.as_ptr(), 4, 0, 1, buf.as_mut_ptr(), 64, &mut ret) }, STATUS_INVALID_SID);
    }
    #[test]
    fn token_groups_and_logon() {
        let a = sid(&[32, 545]); let logon = sid(&[5, 0, 12345]);
        let mut blob = a.clone(); blob.extend_from_slice(&logon);
        let attrs = [0x7u32, 0xC000_0007];
        let mut buf = [0u8; 128]; let mut ret = 0;
        let st = unsafe { rustytree_nkom_format_token_groups(attrs.as_ptr(), 2, blob.as_ptr(), blob.len() as u32, buf.as_mut_ptr(), 128, &mut ret) };
        assert_eq!(st, STATUS_SUCCESS);
        assert_eq!(u32::from_le_bytes(buf[0..4].try_into().unwrap()), 2);
        assert_eq!(ret, 8 + 32 + blob.len() as u32);
        // Trailing garbage rejected.
        blob.push(0);
        assert_eq!(unsafe { rustytree_nkom_format_token_groups(attrs.as_ptr(), 2, blob.as_ptr(), blob.len() as u32, buf.as_mut_ptr(), 128, &mut ret) }, STATUS_INVALID_SID);
    }
    #[test]
    fn token_privileges_and_dacl() {
        let privs: Vec<u8> = (0..3u32).flat_map(|i| {
            let mut e = Vec::new();
            e.extend_from_slice(&(20 + i).to_le_bytes());
            e.extend_from_slice(&0u32.to_le_bytes());
            e.extend_from_slice(&2u32.to_le_bytes()); e
        }).collect();
        let mut buf = [0u8; 128]; let mut ret = 0;
        let st = unsafe { rustytree_nkom_format_token_privileges(privs.as_ptr(), 3, buf.as_mut_ptr(), 128, &mut ret) };
        assert_eq!(st, STATUS_SUCCESS); assert_eq!(ret, 4 + 36);
        assert_eq!(u32::from_le_bytes(buf[0..4].try_into().unwrap()), 3);
        // DACL: one ACCESS_ALLOWED ACE for SYSTEM.
        let sys = sid(&[18]);
        let ace_size = 8 + sys.len();
        let mut acl = vec![2u8, 0];
        acl.extend_from_slice(&((8 + ace_size) as u16).to_le_bytes());
        acl.extend_from_slice(&1u16.to_le_bytes());
        acl.extend_from_slice(&0u16.to_le_bytes());
        acl.push(0); acl.push(0);
        acl.extend_from_slice(&(ace_size as u16).to_le_bytes());
        acl.extend_from_slice(&0x1F01FFu32.to_le_bytes());
        acl.extend_from_slice(&sys);
        let st = unsafe { rustytree_nkom_format_token_default_dacl(acl.as_ptr(), acl.len() as u32, buf.as_mut_ptr(), 128, &mut ret) };
        assert_eq!(st, STATUS_SUCCESS); assert_eq!(ret, 8 + acl.len() as u32);
        acl[2] = 0xFF;
        assert_eq!(unsafe { rustytree_nkom_format_token_default_dacl(acl.as_ptr(), acl.len() as u32, buf.as_mut_ptr(), 128, &mut ret) }, STATUS_INVALID_PARAMETER);
        // NULL DACL.
        let st = unsafe { rustytree_nkom_format_token_default_dacl(std::ptr::null(), 0, buf.as_mut_ptr(), 128, &mut ret) };
        assert_eq!(st, STATUS_SUCCESS); assert_eq!(ret, 8);
        assert_eq!(&buf[0..8], &[0u8; 8]);
    }
}

pub const STATUS_MORE_ENTRIES: i32 = 0x8000_0005u32 as i32;
pub const STATUS_NO_MORE_ENTRIES: i32 = 0x8000_0006u32 as i32;

/// Format DIRECTORY_BASIC_INFORMATION array for NtQueryDirectoryObject.
/// Wineserver owns the directory, handle/access validation and the entry
/// list (get_directory_entries blob: {u32 name_len, u32 type_len, name,
/// type, pad-to-4} per entry); this Rust translator packs the NT layout:
/// 32-byte entries (two UNICODE_STRINGs) + null terminator entry, then
/// name/type strings with NULs in the tail pool. Semantics mirror the
/// prior C packing exactly: MORE_ENTRIES when the next entry does not
/// fit, NO_MORE_ENTRIES on empty, BUFFER_TOO_SMALL for single_entry
/// with no room. Linux-boss userspace: no VM, no fault silencing;
/// malformed blob -> STATUS_ACCESS_VIOLATION, nothing written as success.
#[no_mangle]
pub unsafe extern "C" fn rustytree_nkom_format_directory_entries(
    entries: *const u8,
    entries_len: u32,
    count: u32,
    status_in: i32,
    total_len: u32,
    single_entry: u32,
    buffer: *mut u8,
    size: u32,
    used_count_out: *mut u32,
    ret_size_out: *mut u32,
) -> i32 {
    const ENTRY: usize = 32; // sizeof(DIRECTORY_BASIC_INFORMATION)
    let set = |used: u32, ret: u32| {
        if !used_count_out.is_null() { *used_count_out = used; }
        if !ret_size_out.is_null() { *ret_size_out = ret; }
    };
    if count > 0 && entries.is_null() { set(0, 0); return STATUS_ACCESS_VIOLATION; }
    let blob: &[u8] = if entries.is_null() { &[] }
        else { std::slice::from_raw_parts(entries, entries_len as usize) };
    // Parse + validate the whole blob first; no partial success lies.
    let mut parsed: Vec<(usize, usize, usize)> = Vec::new(); // pos,name_len,type_len
    let mut pos = 0usize;
    for _ in 0..count {
        if pos + 8 > blob.len() { set(0, 0); return STATUS_ACCESS_VIOLATION; }
        let name_len = u32::from_le_bytes(blob[pos..pos+4].try_into().unwrap()) as usize;
        let type_len = u32::from_le_bytes(blob[pos+4..pos+8].try_into().unwrap()) as usize;
        if name_len % 2 != 0 || type_len % 2 != 0
            || pos + 8 + name_len + type_len > blob.len() {
            set(0, 0); return STATUS_ACCESS_VIOLATION;
        }
        parsed.push((pos, name_len, type_len));
        pos += 8 + ((name_len + type_len + 3) & !3);
    }
    if count == 0 && status_in == STATUS_SUCCESS {
        set(0, ENTRY as u32);
        return STATUS_NO_MORE_ENTRIES;
    }
    let mut status = status_in;
    let mut used = 0usize;
    let mut used_size = ENTRY; // null terminator entry
    for &(_, name_len, type_len) in &parsed {
        let entry_size = ENTRY + name_len + type_len + 4;
        if used_size + entry_size > size as usize {
            status = STATUS_MORE_ENTRIES;
            break;
        }
        used += 1;
        used_size += entry_size;
    }
    if single_entry != 0 && used == 0 {
        set(0, (2 * ENTRY + 4 + total_len as usize) as u32);
        return STATUS_BUFFER_TOO_SMALL;
    }
    if buffer.is_null() {
        // Size query shape: report what would be used, write nothing.
        set(used as u32, used_size as u32);
        return if used == 0 { STATUS_BUFFER_TOO_SMALL } else { status };
    }
    let out = std::slice::from_raw_parts_mut(buffer, size as usize);
    let mut pool = ENTRY * (used + 1);
    for (i, &(epos, name_len, type_len)) in parsed.iter().take(used).enumerate() {
        let base = i * ENTRY;
        let write_str = |out: &mut [u8], off: usize, len: usize, pool: usize, src: &[u8]| {
            out[off..off+2].copy_from_slice(&(len as u16).to_le_bytes());
            out[off+2..off+4].copy_from_slice(&((len + 2) as u16).to_le_bytes());
            out[off+4..off+8].copy_from_slice(&0u32.to_le_bytes());
            let ptr = (buffer as usize + pool) as u64;
            out[off+8..off+16].copy_from_slice(&ptr.to_le_bytes());
            out[pool..pool+len].copy_from_slice(src);
            out[pool+len..pool+len+2].copy_from_slice(&0u16.to_le_bytes());
        };
        write_str(out, base, name_len, pool, &blob[epos+8..epos+8+name_len]);
        pool += name_len + 2;
        write_str(out, base + 16, type_len, pool,
                  &blob[epos+8+name_len..epos+8+name_len+type_len]);
        pool += type_len + 2;
    }
    if (size as usize) >= ENTRY {
        out[used*ENTRY..used*ENTRY+ENTRY].fill(0);
    }
    set(used as u32, pool as u32);
    status
}

#[cfg(test)]
mod directory_tests {
    use super::*;
    fn blob(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut b = Vec::new();
        for (n, t) in entries {
            let nw: Vec<u16> = n.encode_utf16().collect();
            let tw: Vec<u16> = t.encode_utf16().collect();
            b.extend_from_slice(&((nw.len()*2) as u32).to_le_bytes());
            b.extend_from_slice(&((tw.len()*2) as u32).to_le_bytes());
            for w in nw.iter().chain(tw.iter()) { b.extend_from_slice(&w.to_le_bytes()); }
            while b.len() % 4 != 0 { b.push(0); }
        }
        b
    }
    #[test]
    fn directory_format_two_entries() {
        let b = blob(&[("RustyTreeTestEvent", "Event"), ("Other", "Mutant")]);
        let mut buf = vec![0xFFu8; 512];
        let (mut used, mut ret) = (0u32, 0u32);
        let st = unsafe { rustytree_nkom_format_directory_entries(
            b.as_ptr(), b.len() as u32, 2, 0, 0, 0,
            buf.as_mut_ptr(), 512, &mut used, &mut ret) };
        assert_eq!(st, STATUS_SUCCESS);
        assert_eq!(used, 2);
        // name len/max at entry0, type at +16, terminator entry zeroed
        assert_eq!(u16::from_le_bytes(buf[0..2].try_into().unwrap()), 36);
        assert_eq!(u16::from_le_bytes(buf[2..4].try_into().unwrap()), 38);
        assert_eq!(u16::from_le_bytes(buf[16..18].try_into().unwrap()), 10);
        assert!(buf[64..96].iter().all(|&x| x == 0));
        let ptr = u64::from_le_bytes(buf[8..16].try_into().unwrap()) as usize;
        let off = ptr - buf.as_ptr() as usize;
        assert_eq!(off, 96); // pool after 2 entries + terminator
        assert_eq!(&buf[off..off+2], &('R' as u16).to_le_bytes());
        assert_eq!(ret as usize, 96 + 36+2 + 10+2 + 10+2 + 12+2);
    }
    #[test]
    fn directory_more_no_more_and_single_too_small() {
        let b = blob(&[("A", "Event"), ("B", "Event")]);
        let mut buf = vec![0u8; 512];
        let (mut used, mut ret) = (0u32, 0u32);
        // room for terminator + one entry only
        let st = unsafe { rustytree_nkom_format_directory_entries(
            b.as_ptr(), b.len() as u32, 2, 0, 0, 0,
            buf.as_mut_ptr(), 32 + 32 + 2+2 + 10+2, &mut used, &mut ret) };
        assert_eq!(st, STATUS_MORE_ENTRIES);
        assert_eq!(used, 1);
        let st = unsafe { rustytree_nkom_format_directory_entries(
            std::ptr::null(), 0, 0, 0, 0, 0,
            buf.as_mut_ptr(), 512, &mut used, &mut ret) };
        assert_eq!(st, STATUS_NO_MORE_ENTRIES);
        assert_eq!(ret, 32);
        let st = unsafe { rustytree_nkom_format_directory_entries(
            b.as_ptr(), b.len() as u32, 1, 0, 12, 1,
            buf.as_mut_ptr(), 32, &mut used, &mut ret) };
        assert_eq!(st, STATUS_BUFFER_TOO_SMALL);
        assert_eq!(ret, 64 + 4 + 12);
    }
    #[test]
    fn directory_malformed_blob_refused() {
        let b = vec![0xFFu8; 8];
        let mut buf = vec![0u8; 512];
        let (mut used, mut ret) = (9u32, 9u32);
        let st = unsafe { rustytree_nkom_format_directory_entries(
            b.as_ptr(), 8, 1, 0, 0, 0, buf.as_mut_ptr(), 512, &mut used, &mut ret) };
        assert_eq!(st, STATUS_ACCESS_VIOLATION);
        assert_eq!((used, ret), (0, 0));
    }
}
