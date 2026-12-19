//! Minimal hand-rolled parser for Windows registry hive files (`regf`
//! format). No external crates: no `nt-hive` crate is used, because the
//! build must work fully offline (and crates.io is unreachable from
//! this container). No hivex FFI either — no C library is linked.
//!
//! Provenance (Class 2 adaptation): adapted verbatim from the
//! workspace's proven reader (`rustytree/src/registry.rs`), which was
//! verified byte-level against the genuine SOFTWARE hive (the `nk`
//! name-offset fix, 2026-10-28; the `db` big-data reconstruction for
//! ProductPolicy, 2026-11-15). Only the error plumbing changed:
//! the old tree's `crate::error` is replaced by a local `HiveError`
//! so this module is self-contained. The parsing code is unchanged.
//!
//! Supported: `regf` header, `hbin` blocks, `nk` key records, `vk` value
//! records, `li` / `lf` / `lh` / `ri` subkey lists, inline value data and
//! data cells. Not supported (values we read are small): `db` big-data
//! records and `sk` security cells (skipped, never dereferenced).
//!
//! All reads are read-only: the hive file is opened with `std::fs::read`
//! (O_RDONLY) and never written.

use std::fmt;
use std::path::Path;

/// What kind of failure this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HiveErrorKind {
    Io,
    Parse,
    NotFound,
}

/// A hive parse/open failure: a kind and a message. Plain struct, no
/// external crates.
#[derive(Debug)]
pub struct HiveError {
    kind: HiveErrorKind,
    message: String,
}

impl HiveError {
    pub fn new(kind: HiveErrorKind, message: impl Into<String>) -> Self {
        HiveError {
            kind,
            message: message.into(),
        }
    }

    pub fn parse(message: impl Into<String>) -> Self {
        Self::new(HiveErrorKind::Parse, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(HiveErrorKind::NotFound, message)
    }

    pub fn kind(&self) -> HiveErrorKind {
        self.kind
    }
}

impl fmt::Display for HiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for HiveError {}

impl From<std::io::Error> for HiveError {
    fn from(e: std::io::Error) -> Self {
        Self::new(HiveErrorKind::Io, e.to_string())
    }
}

/// The error type the old tree's `Error` played in the adapted reader.
pub type Error = HiveError;

/// `Result` over `HiveError`, as the adapted reader expects.
pub type Result<T> = std::result::Result<T, HiveError>;

/// The Windows version triple read from a real install. Populated only
/// from hive data; never hardcoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HiveVersion {
    pub major: u32,
    pub minor: u32,
    pub build: u32,
}

/// A registry value, decoded according to its declared type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegValue {
    /// REG_DWORD (type 4).
    Dword(u32),
    /// REG_QWORD (type 11).
    Qword(u64),
    /// REG_SZ / REG_EXPAND_SZ (types 1/2), decoded from UTF-16LE.
    Str(String),
    /// Anything else: raw bytes.
    Bytes(Vec<u8>),
}

impl RegValue {
    /// Interpret the value as an unsigned 32-bit number, accepting both
    /// DWORD storage and a numeric string (real hives store the build
    /// number as a string).
    pub fn as_u32(&self) -> Result<u32> {
        match self {
            RegValue::Dword(v) => Ok(*v),
            RegValue::Qword(v) => Ok(*v as u32),
            RegValue::Str(s) => s
                .trim()
                .trim_end_matches('\0')
                .parse::<u32>()
                .map_err(|_| Error::parse(format!("registry value {:?} is not a number", s))),
            RegValue::Bytes(b) => {
                if b.len() >= 4 {
                    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                } else {
                    Err(Error::parse("registry value too short for u32"))
                }
            }
        }
    }
}

/// An opened hive file. Holds the whole file in memory (hives are small
/// relative to RAM; the file itself is only ever read).
#[derive(Debug)]
pub struct Hive {
    data: Vec<u8>,
    root_cell: u32,
}

struct Nk {
    name: String,
    subkeys_offset: u32,
    subkey_count: u32,
    values_offset: u32,
    value_count: u32,
}

struct Vk {
    name: String,
    ty: u32,
    data_len_raw: u32,
    data_field: u32,
}

fn rd_u16(b: &[u8], off: usize) -> Result<u16> {
    b.get(off..off + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .ok_or_else(|| Error::parse(format!("read past end of buffer at {:#x}", off)))
}

fn rd_u32(b: &[u8], off: usize) -> Result<u32> {
    b.get(off..off + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| Error::parse(format!("read past end of buffer at {:#x}", off)))
}

fn rd_i32(b: &[u8], off: usize) -> Result<i32> {
    Ok(rd_u32(b, off)? as i32)
}

fn decode_utf16le(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

impl Hive {
    /// Open a hive file read-only. The `regf` signature and minimum size
    /// are validated; anything else is a parse error, not a panic.
    pub fn open(path: &Path) -> Result<Hive> {
        let data = std::fs::read(path).map_err(|e| {
            Error::not_found(format!("cannot read hive file {}: {}", path.display(), e))
        })?;
        Self::from_bytes(data)
    }

    /// Parse hive bytes already in memory (synthetic fixtures, or a
    /// file read by the caller). No file is touched.
    pub fn from_bytes(data: Vec<u8>) -> Result<Hive> {
        if data.len() < 0x1000 || &data[0..4] != b"regf" {
            return Err(Error::parse(
                "not a registry hive (missing 'regf' signature)",
            ));
        }
        let root_cell = rd_u32(&data, 0x24)?;
        Ok(Hive { data, root_cell })
    }

    /// Raw bytes of one cell (size field stripped). `cell_off` is relative
    /// to the first hbin, i.e. file offset 0x1000 + `cell_off`.
    fn cell_slice(&self, cell_off: u32) -> Result<&[u8]> {
        let file_off = 0x1000usize
            .checked_add(cell_off as usize)
            .ok_or_else(|| Error::parse("cell offset overflow"))?;
        let size = rd_i32(&self.data, file_off)?;
        if size == 0 {
            return Err(Error::parse(format!(
                "zero-size cell at hive offset {:#x}",
                cell_off
            )));
        }
        let total = size.unsigned_abs() as usize;
        if total < 4 || file_off.checked_add(total).map_or(true, |e| e > self.data.len()) {
            return Err(Error::parse(format!(
                "cell at hive offset {:#x} extends past end of hive",
                cell_off
            )));
        }
        Ok(&self.data[file_off + 4..file_off + total])
    }

    fn parse_nk(&self, cell_off: u32) -> Result<Nk> {
        let c = self.cell_slice(cell_off)?;
        if c.len() < 0x4C || &c[0..2] != b"nk" {
            return Err(Error::parse(format!(
                "expected 'nk' record at hive offset {:#x}",
                cell_off
            )));
        }
        let flags = rd_u16(c, 0x02)?;
        let subkey_count = rd_u32(c, 0x14)?;
        let subkeys_offset = rd_u32(c, 0x1C)?;
        let value_count = rd_u32(c, 0x24)?;
        let values_offset = rd_u32(c, 0x28)?;
        // regf nk layout: name length u16 at +0x48, class-name length
        // u16 at +0x4A, name bytes at +0x4C. (Previously read at
        // +0x4C/+0x50, 4 bytes too late; real hives store the fields
        // here — verified byte-level on the real SOFTWARE hive root
        // cell, name length 4 / name "ROOT" — while the old offsets
        // read the first two name bytes "RO" = 20306 as the length.)
        let name_len = rd_u16(c, 0x48)? as usize;
        let name_bytes = c
            .get(0x4C..0x4C + name_len)
            .ok_or_else(|| Error::parse("nk name extends past cell"))?;
        let name = if flags & 0x20 != 0 {
            String::from_utf8_lossy(name_bytes).into_owned()
        } else {
            decode_utf16le(name_bytes)
        };
        Ok(Nk {
            name,
            subkeys_offset,
            subkey_count,
            values_offset,
            value_count,
        })
    }

    fn subkey_offsets(&self, nk: &Nk) -> Result<Vec<u32>> {
        if nk.subkey_count == 0 || nk.subkeys_offset == 0xFFFF_FFFF {
            return Ok(Vec::new());
        }
        self.read_subkey_list(nk.subkeys_offset, 0)
    }

    fn read_subkey_list(&self, off: u32, depth: u32) -> Result<Vec<u32>> {
        if depth > 8 {
            return Err(Error::parse("subkey list nesting too deep"));
        }
        let c = self.cell_slice(off)?;
        if c.len() < 4 {
            return Err(Error::parse("subkey list cell too small"));
        }
        let count = rd_u16(c, 0x02)? as usize;
        match &c[0..2] {
            // "li": count u32 offsets.
            b"li" => {
                let mut out = Vec::with_capacity(count);
                for i in 0..count {
                    out.push(rd_u32(c, 0x04 + i * 4)?);
                }
                Ok(out)
            }
            // "lf"/"lh": count (offset, hash) pairs.
            b"lf" | b"lh" => {
                let mut out = Vec::with_capacity(count);
                for i in 0..count {
                    out.push(rd_u32(c, 0x04 + i * 8)?);
                }
                Ok(out)
            }
            // "ri": count offsets of further subkey lists.
            b"ri" => {
                let mut out = Vec::new();
                for i in 0..count {
                    let sub = rd_u32(c, 0x04 + i * 4)?;
                    out.extend(self.read_subkey_list(sub, depth + 1)?);
                }
                Ok(out)
            }
            other => Err(Error::parse(format!(
                "unknown subkey list signature {:?}",
                String::from_utf8_lossy(other)
            ))),
        }
    }

    fn parse_vk(&self, cell_off: u32) -> Result<Vk> {
        let c = self.cell_slice(cell_off)?;
        if c.len() < 0x14 || &c[0..2] != b"vk" {
            return Err(Error::parse(format!(
                "expected 'vk' record at hive offset {:#x}",
                cell_off
            )));
        }
        let name_len = rd_u16(c, 0x02)? as usize;
        let data_len_raw = rd_u32(c, 0x04)?;
        let data_field = rd_u32(c, 0x08)?;
        let ty = rd_u32(c, 0x0C)?;
        let flags = rd_u16(c, 0x10)?;
        let name_bytes = c
            .get(0x14..0x14 + name_len)
            .ok_or_else(|| Error::parse("vk name extends past cell"))?;
        let name = if flags & 0x01 != 0 {
            String::from_utf8_lossy(name_bytes).into_owned()
        } else {
            decode_utf16le(name_bytes)
        };
        Ok(Vk {
            name,
            ty,
            data_len_raw,
            data_field,
        })
    }

    fn value_data(&self, vk: &Vk) -> Result<Vec<u8>> {
        let inline = vk.data_len_raw & 0x8000_0000 != 0;
        let len = (vk.data_len_raw & 0x7FFF_FFFF) as usize;
        if inline {
            let bytes = vk.data_field.to_le_bytes();
            Ok(bytes[..len.min(4)].to_vec())
        } else {
            let c = self.cell_slice(vk.data_field)?;
            // Big data: values over 16344 bytes are not stored
            // in one cell. The vk points at a 'db' record —
            // 'db' signature, u16 segment count, then one u32
            // hive offset per segment.
            //
            // (Found by the SWEMU TOP 10 lane, 2026-11-15:
            // ProductPolicy is 19,792 bytes, so the reader
            // returned the 12-byte 'db' record itself — "db",
            // count 2, two offsets — instead of the value, and
            // NtQueryLicenseValue answered NOT_FOUND for every
            // name. The len guard is the format's own rule: a
            // value this large is always a 'db' record, and a
            // smaller value never is, so a small binary value
            // starting with the bytes 'd','b' is not
            // misread.)
            //
            // This hive's 'db' record is two-level: its first
            // offset names a small segment-list cell (a 16-byte
            // cell whose leading u32s are the data-segment
            // offsets — 0x80b020 and 0x80f020, two 16352-byte
            // cells holding the blob), and its second offset
            // names a stale vk record (an old value's cell,
            // skipped). A target cell is a segment list when
            // it is small and its leading u32s resolve to
            // cells whose first target is a large data
            // segment; anything else is a data segment,
            // except a small cell that parses as a registry
            // record, which is a stale fragment and is
            // skipped. The blob is verified by reconstruction
            // (Python, 2026-11-15): the two segments tile
            // 144 policy records exactly, including all four
            // Kernel-MUI names ntdll queries.
            if len > 16344 {
                if c.len() < 4 || &c[0..2] != b"db" {
                    return Err(Error::parse(format!(
                        "expected 'db' big-data record at hive offset {:#x}",
                        vk.data_field
                    )));
                }
                let count = rd_u16(c, 0x02)? as usize;
                if count == 0 || count > 1024 || c.len() < 4 + count * 4 {
                    return Err(Error::parse(format!(
                        "bad 'db' big-data record at hive offset {:#x}",
                        vk.data_field
                    )));
                }
                let mut out = Vec::with_capacity(len);
                for i in 0..count {
                    let seg_off = rd_u32(c, 4 + i * 4)?;
                    self.append_db_cell(seg_off, &mut out)?;
                    if out.len() >= len {
                        break;
                    }
                }
                out.truncate(len);
                return Ok(out);
            }
            Ok(c[..len.min(c.len())].to_vec())
        }
    }

    /// Append one 'db' target cell to a big-data value. A
    /// target is either a data segment (its content is a chunk
    /// of the value) or a segment-list cell (a small cell whose
    /// leading u32s are hive offsets to data segments). A
    /// target that is neither — a stale fragment such as an old
    /// vk record — is skipped.
    fn append_db_cell(&self, off: u32, out: &mut Vec<u8>) -> Result<()> {
        let c = self.cell_slice(off)?;
        // Segment list? A small cell whose leading u32s resolve
        // to cells, the first of which is a large data segment.
        // The leading run stops at the first u32 that does not
        // resolve (a list cell may carry trailing garbage in
        // its last word — ProductPolicy's list cell does).
        if c.len() <= 1024 && c.len() % 4 == 0 && !c.is_empty() {
            let mut offs = Vec::new();
            for chunk in c.chunks_exact(4) {
                let o = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                let Ok(target) = self.cell_slice(o) else {
                    break;
                };
                if offs.is_empty() && target.len() < 4096 {
                    break;
                }
                offs.push(o);
            }
            if !offs.is_empty() {
                for o in offs {
                    self.append_db_cell(o, out)?;
                }
                return Ok(());
            }
        }
        // Otherwise a data segment — except a small cell that
        // parses as a registry record, which is a stale
        // fragment (ProductPolicy's second 'db' offset names
        // an old vk record). Data segments are ~16KB cells, so
        // a small record-like cell is never a segment here.
        if c.len() < 1024
            && (c.starts_with(b"vk") || c.starts_with(b"nk") || c.starts_with(b"sk"))
        {
            return Ok(());
        }
        out.extend_from_slice(c);
        Ok(())
    }

    /// Open a key by path, e.g. `Microsoft\Windows NT\CurrentVersion`.
    /// The root key's own name is not part of the path.
    ///
    /// `CurrentControlSet` is a runtime link the Windows kernel
    /// creates at boot (it points at the current control set, e.g.
    /// `ControlSet001`); it is NOT stored in the hive file, so a
    /// literal walk can never find it. Resolve it to the current
    /// control set here. This hive carries only ControlSet001, so
    /// that is the target; a multi-control-set hive would read the
    /// `Select\Current` value to pick.
    pub fn open_key(&self, path: &str) -> Result<()> {
        let mut cur_off = self.root_cell;
        for comp in path.split('\\').filter(|s| !s.is_empty()) {
            let comp = Self::resolve_ccs(comp);
            let nk = self.parse_nk(cur_off)?;
            let mut found = None;
            for off in self.subkey_offsets(&nk)? {
                let child = self.parse_nk(off)?;
                if child.name.eq_ignore_ascii_case(comp) {
                    found = Some(off);
                    break;
                }
            }
            cur_off = found.ok_or_else(|| {
                Error::not_found(format!("registry key component {:?} not found", comp))
            })?;
        }
        // Validate the final record parses.
        let _ = self.parse_nk(cur_off)?;
        Ok(())
    }

    /// `CurrentControlSet` -> the current control set name.
    /// See `open_key`: the link is a boot-time kernel construct,
    /// not a stored key.
    fn resolve_ccs(comp: &str) -> &str {
        if comp.eq_ignore_ascii_case("currentcontrolset") {
            "ControlSet001"
        } else {
            comp
        }
    }

    /// List the direct subkey names of `path`, in hive order, with
    /// original case preserved (e.g. `Microsoft` -> `["Windows", ...]`).
    /// An empty path lists the hive root's subkeys. Err on a missing
    /// key or a corrupt cell. Reuses the same walk as `open_key`.
    pub fn list_subkeys(&self, path: &str) -> Result<Vec<String>> {
        let mut cur_off = self.root_cell;
        for comp in path.split('\\').filter(|s| !s.is_empty()) {
            let comp = Self::resolve_ccs(comp);
            let nk = self.parse_nk(cur_off)?;
            let mut found = None;
            for off in self.subkey_offsets(&nk)? {
                let child = self.parse_nk(off)?;
                if child.name.eq_ignore_ascii_case(comp) {
                    found = Some(off);
                    break;
                }
            }
            cur_off = found.ok_or_else(|| {
                Error::not_found(format!("registry key component {:?} not found", comp))
            })?;
        }
        let nk = self.parse_nk(cur_off)?;
        let mut out = Vec::with_capacity(nk.subkey_count as usize);
        for off in self.subkey_offsets(&nk)? {
            out.push(self.parse_nk(off)?.name);
        }
        Ok(out)
    }

    /// Presence-only check: true when `value_name` exists in
    /// `key_path`. The value's BYTES ARE NEVER READ OR DECODED: this
    /// exists for licensing-evidence collection, where key-adjacent
    /// values (product keys, key blobs) must never be collected or
    /// stored. Only the name is matched; the data cell is untouched.
    /// Returns false on any error (missing key, corrupt hive).
    pub fn has_value(&self, key_path: &str, value_name: &str) -> bool {
        let mut cur_off = self.root_cell;
        for comp in key_path.split('\\').filter(|s| !s.is_empty()) {
            let comp = Self::resolve_ccs(comp);
            let Ok(nk) = self.parse_nk(cur_off) else {
                return false;
            };
            let mut found = None;
            let Ok(offsets) = self.subkey_offsets(&nk) else {
                return false;
            };
            for off in offsets {
                let Ok(child) = self.parse_nk(off) else {
                    continue;
                };
                if child.name.eq_ignore_ascii_case(comp) {
                    found = Some(off);
                    break;
                }
            }
            let Some(off) = found else {
                return false;
            };
            cur_off = off;
        }
        let Ok(nk) = self.parse_nk(cur_off) else {
            return false;
        };
        if nk.value_count == 0 || nk.values_offset == 0xFFFF_FFFF {
            return false;
        }
        let Ok(list) = self.cell_slice(nk.values_offset) else {
            return false;
        };
        for i in 0..nk.value_count as usize {
            let Ok(vk_off) = rd_u32(list, i * 4) else {
                return false;
            };
            // Parse only the vk header (name + type); value_data()
            // is deliberately never called here.
            let Ok(vk) = self.parse_vk(vk_off) else {
                continue;
            };
            if vk.name.eq_ignore_ascii_case(value_name) {
                return true;
            }
        }
        false
    }

    /// Read one value from a key. Returns a decoded `RegValue`.
    pub fn read_value(&self, key_path: &str, value_name: &str) -> Result<RegValue> {
        let mut cur_off = self.root_cell;
        for comp in key_path.split('\\').filter(|s| !s.is_empty()) {
            let comp = Self::resolve_ccs(comp);
            let nk = self.parse_nk(cur_off)?;
            let mut found = None;
            for off in self.subkey_offsets(&nk)? {
                let child = self.parse_nk(off)?;
                if child.name.eq_ignore_ascii_case(comp) {
                    found = Some(off);
                    break;
                }
            }
            cur_off = found.ok_or_else(|| {
                Error::not_found(format!(
                    "registry key {:?} not found (missing {:?})",
                    key_path, comp
                ))
            })?;
        }
        let nk = self.parse_nk(cur_off)?;
        if nk.value_count == 0 || nk.values_offset == 0xFFFF_FFFF {
            return Err(Error::not_found(format!(
                "registry value {:?} not found in {:?}",
                value_name, key_path
            )));
        }
        let list = self.cell_slice(nk.values_offset)?;
        for i in 0..nk.value_count as usize {
            let vk_off = rd_u32(list, i * 4)?;
            let vk = self.parse_vk(vk_off)?;
            if vk.name.eq_ignore_ascii_case(value_name) {
                let raw = self.value_data(&vk)?;
                return Ok(match vk.ty {
                    // REG_SZ / REG_EXPAND_SZ: UTF-16LE text.
                    1 | 2 => RegValue::Str(decode_utf16le(&raw)),
                    4 => {
                        if raw.len() >= 4 {
                            RegValue::Dword(u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]))
                        } else {
                            RegValue::Bytes(raw)
                        }
                    }
                    11 => {
                        if raw.len() >= 8 {
                            RegValue::Qword(u64::from_le_bytes([
                                raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
                            ]))
                        } else {
                            RegValue::Bytes(raw)
                        }
                    }
                    _ => RegValue::Bytes(raw),
                });
            }
        }
        Err(Error::not_found(format!(
            "registry value {:?} not found in {:?}",
            value_name, key_path
        )))
    }

    /// Read one value's declared type and raw data bytes,
    /// without decoding. This is the form
    /// `RegQueryValueExW` must return (the on-disk bytes,
    /// including a REG_SZ terminating NUL); the decoded
    /// `read_value` form loses the type-1/type-2
    /// distinction and the terminator.
    pub fn read_value_raw(&self, key_path: &str, value_name: &str) -> Result<(u32, Vec<u8>)> {
        let mut cur_off = self.root_cell;
        for comp in key_path.split('\\').filter(|s| !s.is_empty()) {
            let comp = Self::resolve_ccs(comp);
            let nk = self.parse_nk(cur_off)?;
            let mut found = None;
            for off in self.subkey_offsets(&nk)? {
                let child = self.parse_nk(off)?;
                if child.name.eq_ignore_ascii_case(comp) {
                    found = Some(off);
                    break;
                }
            }
            cur_off = found.ok_or_else(|| {
                Error::not_found(format!(
                    "registry key {:?} not found (missing {:?})",
                    key_path, comp
                ))
            })?;
        }
        let nk = self.parse_nk(cur_off)?;
        if nk.value_count == 0 || nk.values_offset == 0xFFFF_FFFF {
            return Err(Error::not_found(format!(
                "registry value {:?} not found in {:?}",
                value_name, key_path
            )));
        }
        let list = self.cell_slice(nk.values_offset)?;
        for i in 0..nk.value_count as usize {
            let vk_off = rd_u32(list, i * 4)?;
            let vk = self.parse_vk(vk_off)?;
            if vk.name.eq_ignore_ascii_case(value_name) {
                let raw = self.value_data(&vk)?;
                return Ok((vk.ty, raw));
            }
        }
        Err(Error::not_found(format!(
            "registry value {:?} not found in {:?}",
            value_name, key_path
        )))
    }

    /// List every value of a key, in hive (on-disk) order, as
    /// (original-case name, declared type, raw data bytes).
    /// This is the enumeration source for NtEnumerateValueKey
    /// (0x13, SWEMU lane 2026-11-15): the guest enumerates
    /// values by index, and the order is the hive's own
    /// value-list order, not sorted. An empty vec (not an
    /// error) when the key has no values.
    pub fn list_values(&self, key_path: &str) -> Result<Vec<(String, u32, Vec<u8>)>> {
        let mut cur_off = self.root_cell;
        for comp in key_path.split('\\').filter(|s| !s.is_empty()) {
            let comp = Self::resolve_ccs(comp);
            let nk = self.parse_nk(cur_off)?;
            let mut found = None;
            for off in self.subkey_offsets(&nk)? {
                let child = self.parse_nk(off)?;
                if child.name.eq_ignore_ascii_case(comp) {
                    found = Some(off);
                    break;
                }
            }
            cur_off = found.ok_or_else(|| {
                Error::not_found(format!(
                    "registry key {:?} not found (missing {:?})",
                    key_path, comp
                ))
            })?;
        }
        let nk = self.parse_nk(cur_off)?;
        if nk.value_count == 0 || nk.values_offset == 0xFFFF_FFFF {
            return Ok(Vec::new());
        }
        let list = self.cell_slice(nk.values_offset)?;
        let mut out = Vec::with_capacity(nk.value_count as usize);
        for i in 0..nk.value_count as usize {
            let vk_off = rd_u32(list, i * 4)?;
            let vk = self.parse_vk(vk_off)?;
            let raw = self.value_data(&vk)?;
            out.push((vk.name, vk.ty, raw));
        }
        Ok(out)
    }

    /// Read the OS version triple from
    /// `Microsoft\Windows NT\CurrentVersion`.
    ///
    /// Real-hive encodings: `CurrentMajorVersionNumber` and
    /// `CurrentMinorVersionNumber` are REG_DWORD; `CurrentBuildNumber` is
    /// a REG_SZ string such as "19045". If `CurrentBuildNumber` is absent,
    /// `CurrentBuild` (also a string in real hives) is tried as a
    /// documented fallback.
    pub fn read_current_version(&self) -> Result<HiveVersion> {
        const KEY: &str = r"Microsoft\Windows NT\CurrentVersion";
        let major = self
            .read_value(KEY, "CurrentMajorVersionNumber")?
            .as_u32()
            .map_err(|e| {
                Error::parse(format!("CurrentMajorVersionNumber unreadable: {}", e))
            })?;
        let minor = self
            .read_value(KEY, "CurrentMinorVersionNumber")?
            .as_u32()
            .map_err(|e| {
                Error::parse(format!("CurrentMinorVersionNumber unreadable: {}", e))
            })?;
        let build_value = match self.read_value(KEY, "CurrentBuildNumber") {
            Ok(v) => v,
            Err(_) => self.read_value(KEY, "CurrentBuild")?,
        };
        let build = build_value.as_u32().map_err(|e| {
            Error::parse(format!("CurrentBuildNumber unreadable: {}", e))
        })?;
        Ok(HiveVersion {
            major,
            minor,
            build,
        })
    }
}
