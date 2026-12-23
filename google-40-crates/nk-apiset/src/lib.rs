#![no_std]

use core::mem::size_of;
use nk_pod::{read_pod, Pod, PodError};

pub const API_SET_SCHEMA_VERSION_V6: u32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiSetError {
    Pod(PodError),
    UnsupportedVersion(u32),
    NotFound,
}

impl From<PodError> for ApiSetError {
    fn from(e: PodError) -> Self {
        Self::Pod(e)
    }
}

/// Windows 10 `API_SET_NAMESPACE` (Schema V6 header, 28 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ApiSetNamespaceV6 {
    pub version: u32,
    pub size: u32,
    pub flags: u32,
    pub count: u32,
    pub entry_offset: u32,
    pub hash_offset: u32,
    pub hash_factor: u32,
}
unsafe impl Pod for ApiSetNamespaceV6 {}

/// Windows 10 `API_SET_NAMESPACE_ENTRY` (V6, 24 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ApiSetNamespaceEntryV6 {
    pub flags: u32,
    pub name_offset: u32,
    pub name_length: u32,
    pub hashed_length: u32,
    pub value_offset: u32,
    pub value_count: u32,
}
unsafe impl Pod for ApiSetNamespaceEntryV6 {}

/// Windows 10 `API_SET_VALUE_ENTRY` (V6, 20 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ApiSetValueEntryV6 {
    pub flags: u32,
    pub name_offset: u32,
    pub name_length: u32,
    pub value_offset: u32,
    pub value_length: u32,
}
unsafe impl Pod for ApiSetValueEntryV6 {}

const _: () = assert!(size_of::<ApiSetNamespaceV6>() == 28);
const _: () = assert!(size_of::<ApiSetNamespaceEntryV6>() == 24);
const _: () = assert!(size_of::<ApiSetValueEntryV6>() == 20);

/// Checks whether a DLL import name is an `api-ms-win-*` or `ext-ms-win-*` virtual contract.
#[inline]
pub fn is_api_set_name(dll_name: &[u8]) -> bool {
    (dll_name.len() >= 11 && dll_name[..11].eq_ignore_ascii_case(b"api-ms-win-"))
        || (dll_name.len() >= 11 && dll_name[..11].eq_ignore_ascii_case(b"ext-ms-win-"))
}

/// Strips `.dll` and the `-lX-Y-Z` version suffix from an API set name for prefix matching.
/// Example: `b"api-ms-win-core-heap-l2-1-0.dll"` -> `b"api-ms-win-core-heap"`
pub fn strip_api_set_version(name: &[u8]) -> &[u8] {
    let no_ext = if name.len() > 4 && name[name.len() - 4..].eq_ignore_ascii_case(b".dll") {
        &name[..name.len() - 4]
    } else {
        name
    };
    // Find `-l` followed by ASCII digit near the end
    let mut i = no_ext.len();
    while i >= 3 {
        i -= 1;
        if no_ext[i] == b'-'
            && i + 2 < no_ext.len()
            && (no_ext[i + 1] == b'l' || no_ext[i + 1] == b'L')
            && no_ext[i + 2].is_ascii_digit()
        {
            return &no_ext[..i];
        }
    }
    no_ext
}

/// Compares an ASCII byte slice against a UTF-16LE byte slice (case-insensitive).
fn ascii_eq_utf16le(ascii: &[u8], utf16_bytes: &[u8]) -> bool {
    if utf16_bytes.len() != ascii.len() * 2 {
        return false;
    }
    for (idx, &b) in ascii.iter().enumerate() {
        let lo = utf16_bytes[idx * 2];
        let hi = utf16_bytes[idx * 2 + 1];
        if hi != 0 || !lo.eq_ignore_ascii_case(&b) {
            return false;
        }
    }
    true
}

/// Parser over the `.apiset` section extracted from Windows 10 `apisetschema.dll`.
pub struct ApiSetSchema<'a> {
    section: &'a [u8],
    header: ApiSetNamespaceV6,
}

impl<'a> ApiSetSchema<'a> {
    pub fn parse(section: &'a [u8]) -> Result<Self, ApiSetError> {
        let header: ApiSetNamespaceV6 = read_pod(section, 0)?;
        if header.version != API_SET_SCHEMA_VERSION_V6 {
            return Err(ApiSetError::UnsupportedVersion(header.version));
        }
        Ok(Self { section, header })
    }

    /// Resolves `api_set_dll` (ASCII) into a UTF-16LE byte slice naming the host DLL (e.g. `kernelbase.dll`).
    pub fn resolve_utf16le(&self, api_set_dll: &[u8]) -> Result<&'a [u8], ApiSetError> {
        let query_base = strip_api_set_version(api_set_dll);

        // Binary search over sorted `ApiSetNamespaceEntryV6` records
        let mut low = 0u32;
        let mut high = self.header.count;
        while low < high {
            let mid = low + (high - low) / 2;
            let entry_off =
                (self.header.entry_offset as usize) + (mid as usize) * size_of::<ApiSetNamespaceEntryV6>();
            let entry: ApiSetNamespaceEntryV6 = read_pod(self.section, entry_off)?;

            let name_start = entry.name_offset as usize;
            let name_end = name_start
                .checked_add(entry.hashed_length as usize)
                .ok_or(ApiSetError::Pod(PodError::ArithmeticOverflow))?;
            if name_end > self.section.len() {
                return Err(ApiSetError::Pod(PodError::OutOfBounds));
            }
            let entry_utf16 = &self.section[name_start..name_end];

            if ascii_eq_utf16le(query_base, entry_utf16) {
                if entry.value_count == 0 {
                    return Err(ApiSetError::NotFound);
                }
                // Default host mapping is always value entry 0
                let val: ApiSetValueEntryV6 = read_pod(self.section, entry.value_offset as usize)?;
                let val_start = val.value_offset as usize;
                let val_end = val_start
                    .checked_add(val.value_length as usize)
                    .ok_or(ApiSetError::Pod(PodError::ArithmeticOverflow))?;
                if val_end > self.section.len() {
                    return Err(ApiSetError::Pod(PodError::OutOfBounds));
                }
                return Ok(&self.section[val_start..val_end]);
            }

            // Lexicographical UTF-16LE vs ASCII order check
            let cmp = compare_ascii_to_utf16le(query_base, entry_utf16);
            match cmp {
                core::cmp::Ordering::Less => high = mid,
                core::cmp::Ordering::Greater => low = mid + 1,
                core::cmp::Ordering::Equal => unreachable!(),
            }
        }
        Err(ApiSetError::NotFound)
    }
}

fn compare_ascii_to_utf16le(ascii: &[u8], utf16_bytes: &[u8]) -> core::cmp::Ordering {
    let utf16_chars = utf16_bytes.len() / 2;
    let min_len = ascii.len().min(utf16_chars);
    for i in 0..min_len {
        let a = ascii[i].to_ascii_lowercase() as u16;
        let b_raw = u16::from_le_bytes([utf16_bytes[i * 2], utf16_bytes[i * 2 + 1]]);
        let b = if b_raw <= 0x7F {
            (b_raw as u8).to_ascii_lowercase() as u16
        } else {
            b_raw
        };
        match a.cmp(&b) {
            core::cmp::Ordering::Equal => {}
            ord => return ord,
        }
    }
    ascii.len().cmp(&utf16_chars)
}

/// Built-in Windows 10 fallback resolver when `apisetschema.dll` is not yet mounted.
pub fn resolve_builtin_api_set(dll_name: &[u8]) -> Option<&'static [u8]> {
    let base = strip_api_set_version(dll_name);
    if base.eq_ignore_ascii_case(b"api-ms-win-crt-runtime")
        || base.eq_ignore_ascii_case(b"api-ms-win-crt-stdio")
        || base.eq_ignore_ascii_case(b"api-ms-win-crt-heap")
        || base.eq_ignore_ascii_case(b"api-ms-win-crt-string")
        || base.eq_ignore_ascii_case(b"api-ms-win-crt-math")
        || base.eq_ignore_ascii_case(b"api-ms-win-crt-locale")
    {
        return Some(b"ucrtbase.dll");
    }
    if base.eq_ignore_ascii_case(b"api-ms-win-core-synch")
        || base.eq_ignore_ascii_case(b"api-ms-win-core-file")
        || base.eq_ignore_ascii_case(b"api-ms-win-core-heap")
        || base.eq_ignore_ascii_case(b"api-ms-win-core-memory")
        || base.eq_ignore_ascii_case(b"api-ms-win-core-processthreads")
        || base.eq_ignore_ascii_case(b"api-ms-win-core-libraryloader")
        || base.eq_ignore_ascii_case(b"api-ms-win-core-handle")
        || base.eq_ignore_ascii_case(b"api-ms-win-core-errorhandling")
        || base.eq_ignore_ascii_case(b"api-ms-win-core-sysinfo")
        || base.eq_ignore_ascii_case(b"api-ms-win-core-profile")
        || base.eq_ignore_ascii_case(b"api-ms-win-core-localization")
        || base.eq_ignore_ascii_case(b"api-ms-win-core-debug")
        || base.eq_ignore_ascii_case(b"api-ms-win-core-io")
        || base.eq_ignore_ascii_case(b"api-ms-win-core-console")
    {
        return Some(b"kernelbase.dll");
    }
    if base.eq_ignore_ascii_case(b"api-ms-win-security-base")
        || base.eq_ignore_ascii_case(b"api-ms-win-service-core")
    {
        return Some(b"advapi32.dll");
    }
    if base.eq_ignore_ascii_case(b"api-ms-win-ntuser-window")
        || base.eq_ignore_ascii_case(b"api-ms-win-ntuser-message")
    {
        return Some(b"user32.dll");
    }
    if is_api_set_name(dll_name) {
        Some(b"kernelbase.dll")
    } else {
        None
    }
}
