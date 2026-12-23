//! Microsoft application-compatibility shim database (`.sdb`) parser,
//! per-executable fix matcher, and `AppCompatFlags\Layers` parser.
//!
//! Why this exists: Mikal's stated real goal for RustyTree (2026-11-18) is
//! Microsoft's own shims running on Linux, not just the genuine DLLs. The
//! first half of that is reading the same database Windows reads —
//! `C:\Windows\AppPatch\sysmain.sdb` and custom `.sdb` files installed by
//! `sdbinst` — and answering "which fixes/layers apply to this executable"
//! the way apphelp.dll's matching does, so the loader/runtime can apply
//! the same per-executable lies Windows applies.
//!
//! Format (documented tag database; see README for sources):
//! - 12-byte header: major u32 LE, minor u32 LE, signature `sdbf`.
//! - Then a sequence of tags. A tag is a u16 LE; the high nibble is the
//!   type: 0x1 null (0 bytes), 0x2 byte (1 + pad in v2+), 0x3 word,
//!   0x4 dword, 0x5 qword, 0x6 stringref (u32 offset into the string
//!   table), 0x7 list (u32 size + child tags), 0x8 string (u32 size +
//!   UTF-16LE), 0x9 binary (u32 size + bytes, padded to even in v2+).
//! - The string table is top-level tag 0x7801 (TAG_STRINGTABLE); its
//!   children are 0x8801 (TAG_STRINGTABLE_ITEM). A stringref value is the
//!   byte offset from the start of the 0x7801 tag to the 0x8801 item.
//!
//! The parser is fail-closed: bad signature, truncation, size overruns,
//! unknown tag types, excessive nesting, and dangling stringrefs are all
//! errors, never partial databases. Unknown *tag values* of known types
//! are preserved, because newer Windows defines tags we have not named.
//!
//! Membrane/container proof only. No real `sysmain.sdb` has been parsed
//! yet — that needs the file from Mikal's PC. Mikal is the bare-metal
//! tester; this piece stays wired side-by-side, unproven on his PC.

pub mod fixes;
pub mod matcher;

use std::collections::HashMap;
use std::fmt;

// Tag values used by the matcher (documented TAG_* constants).
pub const TAG_DATABASE: u16 = 0x7001;
pub const TAG_LIBRARY: u16 = 0x7002;
pub const TAG_SHIM: u16 = 0x7004;
pub const TAG_PATCH: u16 = 0x7005;
pub const TAG_APP: u16 = 0x7006;
pub const TAG_EXE: u16 = 0x7007;
pub const TAG_MATCHING_FILE: u16 = 0x7008;
pub const TAG_SHIM_REF: u16 = 0x7009;
pub const TAG_PATCH_REF: u16 = 0x700A;
pub const TAG_LAYER: u16 = 0x700B;
pub const TAG_FLAG: u16 = 0x7013;
pub const TAG_FLAG_REF: u16 = 0x7015;
pub const TAG_STRINGTABLE: u16 = 0x7801;
pub const TAG_STRINGTABLE_ITEM: u16 = 0x8801;

pub const TAG_SIZE: u16 = 0x4001;
pub const TAG_CHECKSUM: u16 = 0x4003;
pub const TAG_SHIM_TAGID: u16 = 0x4004;
pub const TAG_PE_CHECKSUM: u16 = 0x400B;
pub const TAG_LAYER_TAGID: u16 = 0x401A;
pub const TAG_FLAG_TAGID: u16 = 0x4020;
pub const TAG_CRC_CHECKSUM: u16 = 0x404A;

pub const TAG_BIN_FILE_VERSION: u16 = 0x5002;
pub const TAG_BIN_PRODUCT_VERSION: u16 = 0x5003;
pub const TAG_UPTO_BIN_PRODUCT_VERSION: u16 = 0x5006;
pub const TAG_UPTO_BIN_FILE_VERSION: u16 = 0x500D;
pub const TAG_FROM_BIN_PRODUCT_VERSION: u16 = 0x5012;
pub const TAG_FROM_BIN_FILE_VERSION: u16 = 0x5013;

pub const TAG_NAME: u16 = 0x6001;
pub const TAG_VENDOR: u16 = 0x6005;
pub const TAG_APP_NAME: u16 = 0x6006;
pub const TAG_COMMAND_LINE: u16 = 0x6008;
pub const TAG_COMPANY_NAME: u16 = 0x6009;
pub const TAG_DLLFILE: u16 = 0x600A;
pub const TAG_WILDCARD_NAME: u16 = 0x600B;
pub const TAG_PRODUCT_NAME: u16 = 0x6010;
pub const TAG_ORIGINAL_FILENAME: u16 = 0x6014;
pub const TAG_INTERNAL_NAME: u16 = 0x6015;

const MAX_DEPTH: usize = 64;
const MAX_NODES: usize = 8_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SdbError {
    TooShort { len: usize },
    BadSignature,
    UnsupportedMajor(u32),
    Truncated { offset: usize, needed: usize, len: usize },
    SizeOverrun { offset: usize, size: usize, limit: usize },
    UnknownTagType { offset: usize, tag: u16 },
    OddStringSize { offset: usize, size: usize },
    BadUtf16 { offset: usize },
    TooDeep { offset: usize },
    TooManyNodes,
    DanglingStringRef { offset: usize, string_ref: u32 },
    MissingStringTable { offset: usize, string_ref: u32 },
    NoDatabase,
}

impl fmt::Display for SdbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SdbError::TooShort { len } => write!(f, "file too short for SDB header: {len} bytes"),
            SdbError::BadSignature => write!(f, "missing 'sdbf' signature"),
            SdbError::UnsupportedMajor(m) => write!(f, "unsupported SDB major version {m}"),
            SdbError::Truncated { offset, needed, len } => {
                write!(f, "truncated at offset {offset}: need {needed} bytes, file is {len}")
            }
            SdbError::SizeOverrun { offset, size, limit } => {
                write!(f, "tag at offset {offset} declares size {size} past limit {limit}")
            }
            SdbError::UnknownTagType { offset, tag } => {
                write!(f, "unknown tag type 0x{:X} (tag 0x{tag:04X}) at offset {offset}", tag >> 12)
            }
            SdbError::OddStringSize { offset, size } => {
                write!(f, "odd UTF-16 string size {size} at offset {offset}")
            }
            SdbError::BadUtf16 { offset } => write!(f, "invalid UTF-16 string at offset {offset}"),
            SdbError::TooDeep { offset } => write!(f, "tag nesting too deep at offset {offset}"),
            SdbError::TooManyNodes => write!(f, "too many tags"),
            SdbError::DanglingStringRef { offset, string_ref } => {
                write!(f, "stringref {string_ref} at offset {offset} has no string-table item")
            }
            SdbError::MissingStringTable { offset, string_ref } => {
                write!(f, "stringref {string_ref} at offset {offset} but no string table present")
            }
            SdbError::NoDatabase => write!(f, "no TAG_DATABASE root present"),
        }
    }
}

impl std::error::Error for SdbError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Null,
    Byte(u8),
    Word(u16),
    Dword(u32),
    Qword(u64),
    StringRef(u32),
    List(Vec<Node>),
    Str(String),
    Binary(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub tag: u16,
    /// Byte offset of this tag in the file (its TAGID).
    pub offset: usize,
    pub value: Value,
}

impl Node {
    pub fn children(&self) -> &[Node] {
        match &self.value {
            Value::List(c) => c,
            _ => &[],
        }
    }
    pub fn find<'a>(&'a self, tag: u16) -> Option<&'a Node> {
        self.children().iter().find(|n| n.tag == tag)
    }
    pub fn find_all<'a>(&'a self, tag: u16) -> impl Iterator<Item = &'a Node> + 'a {
        self.children().iter().filter(move |n| n.tag == tag)
    }
    pub fn as_dword(&self) -> Option<u32> {
        match self.value {
            Value::Dword(v) => Some(v),
            _ => None,
        }
    }
    pub fn as_qword(&self) -> Option<u64> {
        match self.value {
            Value::Qword(v) => Some(v),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Sdb {
    pub major: u32,
    pub minor: u32,
    pub roots: Vec<Node>,
    /// String-table items keyed by stringref value (offset from the
    /// TAG_STRINGTABLE tag to the item tag).
    strings: HashMap<u32, String>,
}

struct Parser<'a> {
    data: &'a [u8],
    major: u32,
    nodes: usize,
}

impl<'a> Parser<'a> {
    fn need(&self, offset: usize, n: usize) -> Result<(), SdbError> {
        if offset.checked_add(n).map_or(true, |end| end > self.data.len()) {
            return Err(SdbError::Truncated {
                offset,
                needed: n,
                len: self.data.len(),
            });
        }
        Ok(())
    }
    fn u16_at(&self, offset: usize) -> Result<u16, SdbError> {
        self.need(offset, 2)?;
        Ok(u16::from_le_bytes([self.data[offset], self.data[offset + 1]]))
    }
    fn u32_at(&self, offset: usize) -> Result<u32, SdbError> {
        self.need(offset, 4)?;
        Ok(u32::from_le_bytes(
            self.data[offset..offset + 4].try_into().unwrap(),
        ))
    }
    fn u64_at(&self, offset: usize) -> Result<u64, SdbError> {
        self.need(offset, 8)?;
        Ok(u64::from_le_bytes(
            self.data[offset..offset + 8].try_into().unwrap(),
        ))
    }

    /// Parse tags in `data[start..end]`; the range must be consumed exactly.
    fn parse_range(&mut self, start: usize, end: usize, depth: usize) -> Result<Vec<Node>, SdbError> {
        if depth > MAX_DEPTH {
            return Err(SdbError::TooDeep { offset: start });
        }
        let mut out = Vec::new();
        let mut pos = start;
        while pos < end {
            let (node, next) = self.parse_one(pos, end, depth)?;
            out.push(node);
            pos = next;
        }
        if pos != end {
            return Err(SdbError::SizeOverrun {
                offset: start,
                size: pos - start,
                limit: end,
            });
        }
        Ok(out)
    }

    fn parse_one(&mut self, pos: usize, limit: usize, depth: usize) -> Result<(Node, usize), SdbError> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(SdbError::TooManyNodes);
        }
        if pos + 2 > limit {
            return Err(SdbError::Truncated {
                offset: pos,
                needed: 2,
                len: limit,
            });
        }
        let tag = self.u16_at(pos)?;
        let ty = tag >> 12;
        let body = pos + 2;
        let check = |next: usize| -> Result<usize, SdbError> {
            if next > limit {
                Err(SdbError::SizeOverrun {
                    offset: pos,
                    size: next - pos,
                    limit,
                })
            } else {
                Ok(next)
            }
        };
        let (value, next) = match ty {
            0x1 => (Value::Null, body),
            0x2 => {
                self.need(body, 1)?;
                // v2+ pads byte data to word alignment.
                let next = if self.major >= 2 { body + 2 } else { body + 1 };
                (Value::Byte(self.data[body]), check(next)?)
            }
            0x3 => (Value::Word(self.u16_at(body)?), check(body + 2)?),
            0x4 => (Value::Dword(self.u32_at(body)?), check(body + 4)?),
            0x5 => (Value::Qword(self.u64_at(body)?), check(body + 8)?),
            0x6 => (Value::StringRef(self.u32_at(body)?), check(body + 4)?),
            0x7 | 0x8 | 0x9 => {
                let size = self.u32_at(body)? as usize;
                let data_start = body + 4;
                let data_end = data_start.checked_add(size).ok_or(SdbError::SizeOverrun {
                    offset: pos,
                    size,
                    limit,
                })?;
                if data_end > limit {
                    return Err(SdbError::SizeOverrun {
                        offset: pos,
                        size,
                        limit,
                    });
                }
                match ty {
                    0x7 => {
                        let children = self.parse_range(data_start, data_end, depth + 1)?;
                        (Value::List(children), data_end)
                    }
                    0x8 => {
                        if size % 2 != 0 {
                            return Err(SdbError::OddStringSize { offset: pos, size });
                        }
                        let units: Vec<u16> = self.data[data_start..data_end]
                            .chunks_exact(2)
                            .map(|c| u16::from_le_bytes([c[0], c[1]]))
                            .collect();
                        let mut s = String::from_utf16(&units)
                            .map_err(|_| SdbError::BadUtf16 { offset: pos })?;
                        while s.ends_with('\0') {
                            s.pop();
                        }
                        (Value::Str(s), data_end)
                    }
                    _ => {
                        let bytes = self.data[data_start..data_end].to_vec();
                        // v2+ pads binary data to word alignment.
                        let next = if self.major >= 2 && size % 2 == 1 {
                            data_end + 1
                        } else {
                            data_end
                        };
                        (Value::Binary(bytes), check(next)?)
                    }
                }
            }
            _ => return Err(SdbError::UnknownTagType { offset: pos, tag }),
        };
        Ok((
            Node {
                tag,
                offset: pos,
                value,
            },
            next,
        ))
    }
}

impl Sdb {
    pub fn parse(data: &[u8]) -> Result<Sdb, SdbError> {
        if data.len() < 12 {
            return Err(SdbError::TooShort { len: data.len() });
        }
        let major = u32::from_le_bytes(data[0..4].try_into().unwrap());
        let minor = u32::from_le_bytes(data[4..8].try_into().unwrap());
        if &data[8..12] != b"sdbf" {
            return Err(SdbError::BadSignature);
        }
        if !(1..=3).contains(&major) {
            return Err(SdbError::UnsupportedMajor(major));
        }
        let mut parser = Parser {
            data,
            major,
            nodes: 0,
        };
        let roots = parser.parse_range(12, data.len(), 0)?;

        // Build the string table: keys are offsets from the TAG_STRINGTABLE
        // tag itself to each item tag, matching stringref semantics.
        let mut strings = HashMap::new();
        let mut has_table = false;
        for root in &roots {
            if root.tag == TAG_STRINGTABLE {
                has_table = true;
                for item in root.children() {
                    if item.tag == TAG_STRINGTABLE_ITEM {
                        if let Value::Str(s) = &item.value {
                            let key = (item.offset - root.offset) as u32;
                            strings.insert(key, s.clone());
                        }
                    }
                }
            }
        }

        // Fail closed on dangling stringrefs anywhere in the tree.
        fn validate(
            node: &Node,
            strings: &HashMap<u32, String>,
            has_table: bool,
        ) -> Result<(), SdbError> {
            match &node.value {
                Value::StringRef(r) => {
                    if !has_table {
                        return Err(SdbError::MissingStringTable {
                            offset: node.offset,
                            string_ref: *r,
                        });
                    }
                    if !strings.contains_key(r) {
                        return Err(SdbError::DanglingStringRef {
                            offset: node.offset,
                            string_ref: *r,
                        });
                    }
                    Ok(())
                }
                Value::List(children) => {
                    for c in children {
                        validate(c, strings, has_table)?;
                    }
                    Ok(())
                }
                _ => Ok(()),
            }
        }
        for root in &roots {
            validate(root, &strings, has_table)?;
        }
        if !roots.iter().any(|n| n.tag == TAG_DATABASE) {
            return Err(SdbError::NoDatabase);
        }

        Ok(Sdb {
            major,
            minor,
            roots,
            strings,
        })
    }

    /// Resolve a stringref value to its string.
    pub fn resolve(&self, string_ref: u32) -> Option<&str> {
        self.strings.get(&string_ref).map(|s| s.as_str())
    }

    /// String value of a node: inline string, or resolved stringref.
    pub fn node_string<'a>(&'a self, node: &'a Node) -> Option<&'a str> {
        match &node.value {
            Value::Str(s) => Some(s.as_str()),
            Value::StringRef(r) => self.resolve(*r),
            _ => None,
        }
    }

    /// Child string of `parent` under `tag`, if present.
    pub fn child_string<'a>(&'a self, parent: &'a Node, tag: u16) -> Option<&'a str> {
        parent.find(tag).and_then(|n| self.node_string(n))
    }

    /// The TAG_DATABASE root, if present.
    pub fn database(&self) -> Option<&Node> {
        self.roots.iter().find(|n| n.tag == TAG_DATABASE)
    }

    /// Find any node by file offset (TAGID), searching the whole tree.
    pub fn node_at_offset(&self, offset: usize) -> Option<&Node> {
        fn search<'a>(node: &'a Node, offset: usize) -> Option<&'a Node> {
            if node.offset == offset {
                return Some(node);
            }
            for c in node.children() {
                if c.offset > offset {
                    break;
                }
                if let Some(found) = search(c, offset) {
                    return Some(found);
                }
            }
            None
        }
        for root in &self.roots {
            if let Some(found) = search(root, offset) {
                return Some(found);
            }
        }
        None
    }

    /// Human-readable dump of the whole tag tree, stringrefs resolved.
    pub fn dump(&self) -> String {
        let mut out = format!("SDB major={} minor={}\n", self.major, self.minor);
        for root in &self.roots {
            self.dump_node(root, 0, &mut out);
        }
        out
    }

    fn dump_node(&self, node: &Node, depth: usize, out: &mut String) {
        let indent = "  ".repeat(depth);
        let name = tag_name(node.tag);
        match &node.value {
            Value::Null => out.push_str(&format!("{indent}{name} @0x{:X}\n", node.offset)),
            Value::Byte(v) => {
                out.push_str(&format!("{indent}{name} @0x{:X} = {v}\n", node.offset))
            }
            Value::Word(v) => {
                out.push_str(&format!("{indent}{name} @0x{:X} = {v}\n", node.offset))
            }
            Value::Dword(v) => {
                out.push_str(&format!("{indent}{name} @0x{:X} = {v} (0x{v:X})\n", node.offset))
            }
            Value::Qword(v) => {
                out.push_str(&format!("{indent}{name} @0x{:X} = {v} (0x{v:X})\n", node.offset))
            }
            Value::StringRef(r) => {
                let s = self.resolve(*r).unwrap_or("<unresolved>");
                out.push_str(&format!("{indent}{name} @0x{:X} = {s:?}\n", node.offset));
            }
            Value::Str(s) => {
                out.push_str(&format!("{indent}{name} @0x{:X} = {s:?}\n", node.offset))
            }
            Value::Binary(b) => {
                out.push_str(&format!(
                    "{indent}{name} @0x{:X} = <{} bytes>\n",
                    node.offset,
                    b.len()
                ))
            }
            Value::List(children) => {
                out.push_str(&format!("{indent}{name} @0x{:X}\n", node.offset));
                for c in children {
                    self.dump_node(c, depth + 1, out);
                }
            }
        }
    }
}

/// Documented tag names for the tags this crate understands; anything else
/// keeps its numeric value so newer databases still dump readably.
pub fn tag_name(tag: u16) -> String {
    let name = match tag {
        0x1001 => "TAG_INCLUDE",
        0x1003 => "TAG_MATCH_LOGIC_NOT",
        0x1004 => "TAG_APPLY_ALL_SHIMS",
        0x100B => "TAG_SHIM_ENGINE_OFF",
        0x3001 => "TAG_MATCH_MODE",
        TAG_SIZE => "TAG_SIZE",
        TAG_CHECKSUM => "TAG_CHECKSUM",
        TAG_SHIM_TAGID => "TAG_SHIM_TAGID",
        TAG_PE_CHECKSUM => "TAG_PE_CHECKSUM",
        TAG_LAYER_TAGID => "TAG_LAYER_TAGID",
        TAG_FLAG_TAGID => "TAG_FLAG_TAGID",
        TAG_CRC_CHECKSUM => "TAG_CRC_CHECKSUM",
        0x5001 => "TAG_TIME",
        TAG_BIN_FILE_VERSION => "TAG_BIN_FILE_VERSION",
        TAG_BIN_PRODUCT_VERSION => "TAG_BIN_PRODUCT_VERSION",
        TAG_UPTO_BIN_PRODUCT_VERSION => "TAG_UPTO_BIN_PRODUCT_VERSION",
        TAG_UPTO_BIN_FILE_VERSION => "TAG_UPTO_BIN_FILE_VERSION",
        TAG_FROM_BIN_PRODUCT_VERSION => "TAG_FROM_BIN_PRODUCT_VERSION",
        TAG_FROM_BIN_FILE_VERSION => "TAG_FROM_BIN_FILE_VERSION",
        TAG_NAME => "TAG_NAME",
        0x6002 => "TAG_DESCRIPTION",
        0x6003 => "TAG_MODULE",
        TAG_VENDOR => "TAG_VENDOR",
        TAG_APP_NAME => "TAG_APP_NAME",
        TAG_COMMAND_LINE => "TAG_COMMAND_LINE",
        TAG_COMPANY_NAME => "TAG_COMPANY_NAME",
        TAG_DLLFILE => "TAG_DLLFILE",
        TAG_WILDCARD_NAME => "TAG_WILDCARD_NAME",
        TAG_PRODUCT_NAME => "TAG_PRODUCT_NAME",
        0x6011 => "TAG_PRODUCT_VERSION",
        0x6013 => "TAG_FILE_VERSION",
        TAG_ORIGINAL_FILENAME => "TAG_ORIGINAL_FILENAME",
        TAG_INTERNAL_NAME => "TAG_INTERNAL_NAME",
        TAG_DATABASE => "TAG_DATABASE",
        TAG_LIBRARY => "TAG_LIBRARY",
        0x7003 => "TAG_INEXCLUDE",
        TAG_SHIM => "TAG_SHIM",
        TAG_PATCH => "TAG_PATCH",
        TAG_APP => "TAG_APP",
        TAG_EXE => "TAG_EXE",
        TAG_MATCHING_FILE => "TAG_MATCHING_FILE",
        TAG_SHIM_REF => "TAG_SHIM_REF",
        TAG_PATCH_REF => "TAG_PATCH_REF",
        TAG_LAYER => "TAG_LAYER",
        0x700C => "TAG_FILE",
        0x700D => "TAG_APPHELP",
        TAG_FLAG => "TAG_FLAG",
        TAG_FLAG_REF => "TAG_FLAG_REF",
        TAG_STRINGTABLE => "TAG_STRINGTABLE",
        0x7802 => "TAG_INDEXES",
        0x7803 => "TAG_INDEX",
        TAG_STRINGTABLE_ITEM => "TAG_STRINGTABLE_ITEM",
        0x9004 => "TAG_EXE_ID",
        0x9007 => "TAG_DATABASE_ID",
        0x9010 => "TAG_FIX_ID",
        0x9011 => "TAG_APP_ID",
        _ => return format!("TAG_0x{tag:04X}"),
    };
    name.to_string()
}
