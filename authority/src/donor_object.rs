//! Object directory enumeration model: entries, resume context,
//! single-entry mode, and buffer-too-small semantics.
//!
//! Original, std-only model of the *shape* of NT object directory
//! enumeration (`NtQueryDirectoryObject`-style); not byte-compatible NT
//! and owner of no kernel objects. A [`Directory`] is an ordered record
//! set (name, type name, identity); the byte encoding is this module's own.
//!
//! Contract: insertion order; names unique ASCII case-insensitively
//! (first spelling kept, non-ASCII exact), non-empty, no `\`/NUL,
//! <= [`MAX_NAME_CHARS`] chars. Every batch ends with a zeroed
//! [`TERMINATOR_SIZE`]-byte terminator, always reserved when deciding
//! what fits -- an entry fitting only by evicting it does not fit.
//! `Success` = all remaining returned; `MoreEntries` = some returned,
//! resume with the outcome context; `NoMoreEntries` = nothing remained
//! (incl. empty directory); `BufferTooSmall` = next entry+terminator
//! does not fit, zero entries, context **unchanged** for retry, and
//! `return_length` = exact size that would return that entry.
//! `return_single_entry` caps at one entry regardless of buffer size
//! (status still `MoreEntries`/`Success` by whether more remain).
//! `restart_scan` ignores any context, even stale/foreign. A context is
//! bound to one directory + generation: any mutation bumps generation
//! and stales outstanding contexts ([`Error::StaleContext`], never a
//! silent skip/repeat); queries never mutate. Exact-fit succeeds.
//!
//! [`Directory::query_into`] layout (LE, 8-aligned, padding + whole
//! buffer zeroed first): `u32 next_offset, u16 name_len_bytes,
//! u16 type_len_bytes, u64 identity`, then name UTF-16LE, type
//! UTF-16LE, zero pad; terminator is 16 zero bytes. [`parse_buffer`]
//! is the strict inverse (bad offset/length/UTF-16/missing terminator
//! are errors, never partial entries).

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

pub const ENTRY_HEADER_SIZE: usize = 16;
pub const TERMINATOR_SIZE: usize = 16;
pub const MAX_NAME_CHARS: usize = 255;
pub const ENTRY_ALIGNMENT: usize = 8;

static NEXT_DIRECTORY_ID: AtomicU64 = AtomicU64::new(1);

const fn align_up(n: usize) -> usize { (n + ENTRY_ALIGNMENT - 1) & !(ENTRY_ALIGNMENT - 1) }
fn utf16_bytes(s: &str) -> usize { s.encode_utf16().count() * 2 }
/// ASCII-only case fold: `A-Z` fold, everything else compares exactly.
fn fold_key(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c }).collect()
}

fn validate_label(field: &'static str, s: &str) -> Result<(), Error> {
    let reason = if s.is_empty() { "empty" }
        else if s.chars().count() > MAX_NAME_CHARS { "too long" }
        else if s.contains('\\') { "contains separator" }
        else if s.contains('\0') { "contains NUL" } else { return Ok(()) };
    Err(Error::InvalidName { field, reason })
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DirectoryEntry {
    name: String,
    type_name: String,
    identity: u64,
}

impl DirectoryEntry {
    pub fn new(name: &str, type_name: &str, identity: u64) -> Result<Self, Error> {
        validate_label("name", name)?;
        validate_label("type_name", type_name)?;
        Ok(Self { name: name.to_owned(), type_name: type_name.to_owned(), identity })
    }
    pub fn name(&self) -> &str { &self.name }
    pub fn type_name(&self) -> &str { &self.type_name }
    pub fn identity(&self) -> u64 { self.identity }
    /// Buffer bytes for this entry excl. terminator: header+UTF-16LE name+type, aligned.
    pub fn encoded_len(&self) -> usize {
        align_up(ENTRY_HEADER_SIZE + utf16_bytes(&self.name) + utf16_bytes(&self.type_name))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum QueryStatus {
    Success,
    MoreEntries,
    NoMoreEntries,
    BufferTooSmall,
}

impl QueryStatus {
    /// Conventional NTSTATUS value, for mapping onto an NT-shaped boundary.
    pub const fn nt_status_code(self) -> u32 {
        match self {
            Self::Success => 0x0000_0000,
            Self::MoreEntries => 0x0000_0105,
            Self::NoMoreEntries => 0x8000_001A,
            Self::BufferTooSmall => 0xC000_0023,
        }
    }
    /// No further query needed. `BufferTooSmall` is not terminal: retry bigger.
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Success | Self::NoMoreEntries)
    }
}

impl fmt::Display for QueryStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self { Self::Success => "success", Self::MoreEntries => "more entries",
            Self::NoMoreEntries => "no more entries", Self::BufferTooSmall => "buffer too small" })
    }
}

/// Opaque resume position (one directory, one generation); private fields, cannot be forged/rewound.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ResumeContext {
    directory_id: u64,
    generation: u64,
    next_index: usize,
}

impl ResumeContext {
    pub fn next_index(&self) -> usize { self.next_index }
    pub fn generation(&self) -> u64 { self.generation }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct QueryRequest {
    pub buffer_len: usize, // caller buffer size; decides what fits
    pub restart_scan: bool, // ignore `context`, start at first entry
    pub return_single_entry: bool, // at most one entry per call
    pub context: Option<ResumeContext>, // resume position; None = start
}

impl QueryRequest {
    pub fn new(buffer_len: usize) -> Self { Self { buffer_len, ..Self::default() } }
    pub fn restart(mut self) -> Self { self.restart_scan = true; self }
    pub fn single_entry(mut self) -> Self { self.return_single_entry = true; self }
    pub fn resume(mut self, context: ResumeContext) -> Self { self.context = Some(context); self }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct QueryOutcome {
    pub status: QueryStatus,
    pub entries: Vec<DirectoryEntry>,
    /// Next resume position; unchanged on `BufferTooSmall`, at end on terminal status.
    pub context: ResumeContext,
    /// Batch bytes incl. terminator; on `BufferTooSmall`, exact required size.
    pub return_length: usize,
}

impl QueryOutcome {
    pub fn bytes_used(&self) -> usize {
        if self.status == QueryStatus::BufferTooSmall { 0 } else { self.return_length }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct QueryIntoOutcome {
    pub status: QueryStatus,
    pub entry_count: usize,
    pub context: ResumeContext,
    pub return_length: usize,
}

impl QueryIntoOutcome {
    pub fn bytes_used(&self) -> usize {
        if self.status == QueryStatus::BufferTooSmall { 0 } else { self.return_length }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Error {
    InvalidName { field: &'static str, reason: &'static str },
    AlreadyExists { name: String },
    NotFound { name: String },
    ForeignContext, // context of another directory instance
    StaleContext { context_generation: u64, directory_generation: u64 },
    InvalidContextIndex { index: usize, len: usize },
    BufferTooSmall { required: usize, provided: usize },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName { field, reason } => write!(f, "invalid {field}: {reason}"),
            Self::AlreadyExists { name } => write!(f, "entry already exists: {name}"),
            Self::NotFound { name } => write!(f, "entry not found: {name}"),
            Self::ForeignContext => write!(f, "resume context belongs to another directory"),
            Self::StaleContext { context_generation, directory_generation } => write!(f,
                "stale resume context (generation {context_generation}, directory at {directory_generation}); restart scan"),
            Self::InvalidContextIndex { index, len } =>
                write!(f, "resume index {index} past directory length {len}"),
            Self::BufferTooSmall { required, provided } =>
                write!(f, "buffer too small: required {required}, provided {provided}"),
        }
    }
}
impl std::error::Error for Error {}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DecodeError {
    Truncated { offset: usize },
    BadNextOffset { offset: usize, next: usize },
    BadLength { offset: usize },
    MissingTerminator,
    InvalidUtf16 { offset: usize },
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated { offset } => write!(f, "truncated record at {offset}"),
            Self::BadNextOffset { offset, next } => write!(f, "bad next offset {next} at {offset}"),
            Self::BadLength { offset } => write!(f, "bad name/type length at {offset}"),
            Self::MissingTerminator => write!(f, "missing terminator record"),
            Self::InvalidUtf16 { offset } => write!(f, "invalid UTF-16 at {offset}"),
        }
    }
}
impl std::error::Error for DecodeError {}

struct Plan {
    status: QueryStatus,
    count: usize,
    return_length: usize,
    next_index: usize,
}

#[derive(Debug)]
pub struct Directory {
    id: u64,
    generation: u64,
    entries: Vec<DirectoryEntry>,
}

impl Default for Directory {
    fn default() -> Self { Self::new() }
}

impl Directory {
    pub fn new() -> Self {
        Self { id: NEXT_DIRECTORY_ID.fetch_add(1, Ordering::Relaxed),
               generation: 0, entries: Vec::new() }
    }

    pub fn id(&self) -> u64 { self.id }
    pub fn generation(&self) -> u64 { self.generation }
    pub fn len(&self) -> usize { self.entries.len() }
    pub fn is_empty(&self) -> bool { self.entries.is_empty() }
    pub fn entries(&self) -> &[DirectoryEntry] { &self.entries }

    fn find_index(&self, name: &str) -> Option<usize> {
        let key = fold_key(name);
        self.entries.iter().position(|e| fold_key(&e.name) == key)
    }

    /// ASCII case-insensitive lookup; stored first spelling is kept.
    pub fn get(&self, name: &str) -> Option<&DirectoryEntry> {
        self.find_index(name).map(|i| &self.entries[i])
    }
    pub fn contains(&self, name: &str) -> bool { self.find_index(name).is_some() }

    /// Append; duplicate (ASCII case-insensitive) rejected, nothing changes.
    pub fn insert(&mut self, name: &str, type_name: &str, identity: u64) -> Result<(), Error> {
        let entry = DirectoryEntry::new(name, type_name, identity)?;
        if self.contains(name) {
            return Err(Error::AlreadyExists { name: name.to_owned() });
        }
        self.entries.push(entry);
        self.generation += 1;
        Ok(())
    }

    /// Remove by name, preserving order of the rest; returns the entry.
    pub fn remove(&mut self, name: &str) -> Result<DirectoryEntry, Error> {
        let i = self.find_index(name)
            .ok_or_else(|| Error::NotFound { name: name.to_owned() })?;
        let entry = self.entries.remove(i);
        self.generation += 1;
        Ok(entry)
    }

    /// Rename in place (position/type/identity kept); case-only rename allowed.
    pub fn rename(&mut self, old: &str, new: &str) -> Result<(), Error> {
        validate_label("name", new)?;
        let i = self.find_index(old)
            .ok_or_else(|| Error::NotFound { name: old.to_owned() })?;
        if let Some(j) = self.find_index(new) {
            if j != i {
                return Err(Error::AlreadyExists { name: new.to_owned() });
            }
        }
        self.entries[i].name = new.to_owned();
        self.generation += 1;
        Ok(())
    }

    /// Remove all; clearing empty is a no-op, contexts stay valid.
    pub fn clear(&mut self) {
        if !self.entries.is_empty() {
            self.entries.clear();
            self.generation += 1;
        }
    }

    pub fn initial_context(&self) -> ResumeContext {
        ResumeContext { directory_id: self.id, generation: self.generation, next_index: 0 }
    }

    /// Exact buffer size returning every entry in one query.
    pub fn required_len_for_all(&self) -> usize {
        self.entries.iter().map(DirectoryEntry::encoded_len).sum::<usize>() + TERMINATOR_SIZE
    }

    fn resolve_start(&self, request: &QueryRequest) -> Result<usize, Error> {
        if request.restart_scan {
            return Ok(0);
        }
        match request.context {
            None => Ok(0),
            Some(ctx) => {
                if ctx.directory_id != self.id {
                    return Err(Error::ForeignContext);
                }
                if ctx.generation != self.generation {
                    return Err(Error::StaleContext {
                        context_generation: ctx.generation,
                        directory_generation: self.generation,});
                }
                if ctx.next_index > self.entries.len() {
                    return Err(Error::InvalidContextIndex {
                        index: ctx.next_index,
                        len: self.entries.len(),});
                }
                Ok(ctx.next_index)
            }
        }
    }

    /// Decide one query's batch. Pure, so too-small retries are deterministic.
    fn plan(&self, start: usize, buffer_len: usize, single: bool) -> Plan {
        if start >= self.entries.len() && buffer_len < TERMINATOR_SIZE {
            return Plan { status: QueryStatus::BufferTooSmall, count: 0,
                return_length: TERMINATOR_SIZE, next_index: start };
        }
        if start >= self.entries.len() {
            return Plan { status: QueryStatus::NoMoreEntries, count: 0,
                return_length: TERMINATOR_SIZE, next_index: start };
        }
        let first = self.entries[start].encoded_len();
        if first + TERMINATOR_SIZE > buffer_len {
            return Plan { status: QueryStatus::BufferTooSmall, count: 0,
                return_length: first + TERMINATOR_SIZE, next_index: start };
        }
        let mut used = 0usize;
        let mut count = 0usize;
        while start + count < self.entries.len() {
            if single && count == 1 {
                break;
            }
            let size = self.entries[start + count].encoded_len();
            if used + size + TERMINATOR_SIZE > buffer_len {
                break;
            }
            used += size;
            count += 1;
        }
        debug_assert!(count >= 1);
        let next_index = start + count;
        Plan {
            status: if next_index < self.entries.len() {
                QueryStatus::MoreEntries
            } else {
                QueryStatus::Success
            },
            count,
            return_length: used + TERMINATOR_SIZE,
            next_index,
        }
    }

    fn context_at(&self, next_index: usize) -> ResumeContext {
        ResumeContext { directory_id: self.id, generation: self.generation, next_index }
    }

    pub fn query(&self, request: QueryRequest) -> Result<QueryOutcome, Error> {
        let start = self.resolve_start(&request)?;
        let plan = self.plan(start, request.buffer_len, request.return_single_entry);
        Ok(QueryOutcome {
            status: plan.status,
            entries: self.entries[start..start + plan.count].to_vec(),
            context: self.context_at(plan.next_index),
            return_length: plan.return_length,
        })
    }

    /// Enumerate one batch into a caller buffer (module byte layout).
    /// Whole buffer zeroed first after context validation (invalid
    /// context leaves it untouched), incl. on `BufferTooSmall`.
    pub fn query_into(
        &self,
        buffer: &mut [u8],
        restart_scan: bool,
        return_single_entry: bool,
        context: Option<ResumeContext>,
    ) -> Result<QueryIntoOutcome, Error> {
        let request = QueryRequest { buffer_len: buffer.len(), restart_scan,
                                     return_single_entry, context };
        let start = self.resolve_start(&request)?;
        let plan = self.plan(start, buffer.len(), return_single_entry);
        buffer.fill(0);
        let mut offset = 0usize;
        for entry in &self.entries[start..start + plan.count] {
            write_entry(&mut buffer[offset..], entry);
            offset += entry.encoded_len();
        }
        // Terminator is already zero from the fill; bytes_used covers it.
        Ok(QueryIntoOutcome {
            status: plan.status,
            entry_count: plan.count,
            context: self.context_at(plan.next_index),
            return_length: plan.return_length,
        })
    }

    /// Drain by paging at a fixed buffer size; too-small is an error, never a skip.
    pub fn query_all(&self, buffer_len: usize) -> Result<Vec<DirectoryEntry>, Error> {
        let mut all = Vec::with_capacity(self.entries.len());
        let mut request = QueryRequest::new(buffer_len).restart();
        loop {
            let outcome = self.query(request)?;
            match outcome.status {
                QueryStatus::BufferTooSmall => {
                    return Err(Error::BufferTooSmall {
                        required: outcome.return_length, provided: buffer_len });
                }
                QueryStatus::MoreEntries => {
                    debug_assert!(!outcome.entries.is_empty());
                    all.extend(outcome.entries);
                    request = QueryRequest::new(buffer_len).resume(outcome.context);
                }
                QueryStatus::Success | QueryStatus::NoMoreEntries => {
                    all.extend(outcome.entries);
                    return Ok(all);
                }
            }
        }
    }
}

fn write_entry(dst: &mut [u8], entry: &DirectoryEntry) {
    let size = entry.encoded_len();
    let name: Vec<u16> = entry.name.encode_utf16().collect();
    let ty: Vec<u16> = entry.type_name.encode_utf16().collect();
    dst[0..4].copy_from_slice(&(size as u32).to_le_bytes());
    dst[4..6].copy_from_slice(&((name.len() * 2) as u16).to_le_bytes());
    dst[6..8].copy_from_slice(&((ty.len() * 2) as u16).to_le_bytes());
    dst[8..16].copy_from_slice(&entry.identity.to_le_bytes());
    let mut at = ENTRY_HEADER_SIZE;
    for unit in name.iter().chain(ty.iter()) {
        dst[at..at + 2].copy_from_slice(&unit.to_le_bytes());
        at += 2;
    }
    // Padding to `size` is already zero (buffer pre-zeroed).
}

fn read_utf16(bytes: &[u8], offset: usize) -> Result<String, DecodeError> {
    let units: Vec<u16> = bytes.chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16(&units).map_err(|_| DecodeError::InvalidUtf16 { offset })
}

/// Strictly decode a batch written by [`Directory::query_into`].
/// `buffer` should be the `bytes_used` slice of the query buffer.
pub fn parse_buffer(buffer: &[u8]) -> Result<Vec<DirectoryEntry>, DecodeError> {
    let mut entries = Vec::new();
    let mut offset = 0usize;
    loop {
        if buffer.len() - offset < ENTRY_HEADER_SIZE {
            // Distinguish "ran out exactly after a record" (missing
            // terminator) from a partial header.
            return Err(if offset == buffer.len() && !entries.is_empty() {
                DecodeError::MissingTerminator
            } else {
                DecodeError::Truncated { offset }});
        }
        let rec = &buffer[offset..];
        let next = u32::from_le_bytes([rec[0], rec[1], rec[2], rec[3]]) as usize;
        let name_len = u16::from_le_bytes([rec[4], rec[5]]) as usize;
        let type_len = u16::from_le_bytes([rec[6], rec[7]]) as usize;
        let identity = u64::from_le_bytes(rec[8..16].try_into().unwrap());
        if next == 0 && name_len == 0 && type_len == 0 && identity == 0 {
            return Ok(entries); // zeroed terminator
        }
        if name_len % 2 != 0 || type_len % 2 != 0 || name_len == 0 || type_len == 0 {
            return Err(DecodeError::BadLength { offset });
        }
        let min_size = align_up(ENTRY_HEADER_SIZE + name_len + type_len);
        if next < min_size || next % ENTRY_ALIGNMENT != 0 || offset + next > buffer.len() {
            return Err(DecodeError::BadNextOffset { offset, next });
        }
        let name_at = offset + ENTRY_HEADER_SIZE;
        let type_at = name_at + name_len;
        let name = read_utf16(&buffer[name_at..type_at], offset)?;
        let type_name = read_utf16(&buffer[type_at..type_at + type_len], offset)?;
        entries.push(DirectoryEntry { name, type_name, identity });
        offset += next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Directory {
        let mut d = Directory::new();
        for (n, t, i) in [("Alpha","Event",1),("Beta","Mutex",2),("Gamma","Section",3),
                          ("Delta","Timer",4),("Epsilon","Port",5)] {
            d.insert(n, t, i).unwrap();
        }
        d
    }
    fn names(entries: &[DirectoryEntry]) -> Vec<&str> {
        entries.iter().map(DirectoryEntry::name).collect()
    }

    #[test]
    fn insert_lookup_case_insensitive_first_spelling_kept() {
        for _ in 0..5 {
            let mut d = Directory::new();
            d.insert("BaseNamedObjects", "Directory", 7).unwrap();
            assert_eq!(d.get("basenamedobjects").unwrap().name(), "BaseNamedObjects");
            assert_eq!(d.get("BASENAMEDOBJECTS").unwrap().identity(), 7);
            assert!(d.contains("BaseNamedOBJECTS"));
            let gen = d.generation();
            assert_eq!(d.insert("BASENAMEDOBJECTS", "Event", 8),
                Err(Error::AlreadyExists { name: "BASENAMEDOBJECTS".into() }));
            assert_eq!(d.len(), 1);
            assert_eq!(d.generation(), gen, "failed insert must not mutate");
            assert!(d.get("missing").is_none());
        }
    }

    #[test]
    fn invalid_names_and_types_rejected() {
        for _ in 0..5 {
            let mut d = Directory::new();
            for bad in ["", "a\\b", "\\lead", "trail\\", "nul\0x"] {
                assert!(matches!(d.insert(bad, "Event", 1), Err(Error::InvalidName { field: "name", .. })), "{bad:?}");
                assert!(matches!(d.insert("ok", bad, 1), Err(Error::InvalidName { field: "type_name", .. })), "{bad:?}");
            }
            let long = "x".repeat(MAX_NAME_CHARS + 1);
            assert!(d.insert(&long, "Event", 1).is_err());
            d.insert(&"x".repeat(MAX_NAME_CHARS), "Event", 1).unwrap();
            assert_eq!(d.len(), 1);
        }
    }

    #[test]
    fn encoded_len_exact_values() {
        for _ in 0..5 {
            // 16 header + 2 ("A") + 10 ("Event") = 28 -> aligned 32.
            assert_eq!(DirectoryEntry::new("A", "Event", 0).unwrap().encoded_len(), 32);
            // 16 + 4 + 12 = 32 exactly, no padding.
            assert_eq!(DirectoryEntry::new("AB", "Mutexx", 0).unwrap().encoded_len(), 32);
            // Surrogate pair counts as 2 UTF-16 units = 4 bytes.
            assert_eq!(DirectoryEntry::new("\u{1F600}", "Port", 0).unwrap().encoded_len(), 32);
            let d = sample();
            let sum: usize = d.entries().iter().map(DirectoryEntry::encoded_len).sum();
            assert_eq!(d.required_len_for_all(), sum + TERMINATOR_SIZE);
        }
    }

    #[test]
    fn empty_directory_no_more_entries_and_tiny_buffer() {
        for _ in 0..5 {
            let d = Directory::new();
            let out = d.query(QueryRequest::new(4096)).unwrap();
            assert_eq!(out.status, QueryStatus::NoMoreEntries);
            assert!(out.entries.is_empty());
            assert_eq!(out.bytes_used(), TERMINATOR_SIZE);
            assert!(out.status.is_terminal());
            // Even the terminator must fit.
            let out = d.query(QueryRequest::new(TERMINATOR_SIZE - 1)).unwrap();
            assert_eq!(out.status, QueryStatus::BufferTooSmall);
            assert_eq!(out.return_length, TERMINATOR_SIZE);
            assert_eq!(out.bytes_used(), 0);
            assert_eq!(out.context.next_index(), 0);
        }
    }

    #[test]
    fn all_fit_success_then_no_more() {
        for _ in 0..5 {
            let d = sample();
            let out = d.query(QueryRequest::new(d.required_len_for_all())).unwrap();
            assert_eq!(out.status, QueryStatus::Success);
            assert_eq!(names(&out.entries), ["Alpha", "Beta", "Gamma", "Delta", "Epsilon"]);
            assert_eq!(out.return_length, d.required_len_for_all());
            assert_eq!(out.context.next_index(), 5);
            let out2 = d.query(QueryRequest::new(4096).resume(out.context)).unwrap();
            assert_eq!(out2.status, QueryStatus::NoMoreEntries);
            assert!(out2.entries.is_empty());
            assert_eq!(out2.context.next_index(), 5);
        }
    }

    #[test]
    fn paging_resume_no_skip_no_repeat() {
        for _ in 0..5 {
            let d = sample();
            // Buffer fits exactly the first two entries + terminator;
            // later batches may fit a different count, order is what matters.
            let buf = d.entries()[0].encoded_len() + d.entries()[1].encoded_len() + TERMINATOR_SIZE;
            let mut seen: Vec<String> = Vec::new();
            let mut req = QueryRequest::new(buf).restart();
            let mut batches = 0;
            loop {
                let out = d.query(req).unwrap();
                batches += 1;
                assert!(batches <= 5, "paging must make progress");
                seen.extend(out.entries.iter().map(|e| e.name().to_owned()));
                match out.status {
                    QueryStatus::MoreEntries => {
                        assert!(!out.entries.is_empty());
                        req = QueryRequest::new(buf).resume(out.context);
                    }
                    QueryStatus::Success => break,
                    s => panic!("unexpected status {s}"),
                }
            }
            assert_eq!(seen, ["Alpha", "Beta", "Gamma", "Delta", "Epsilon"]);
            assert!(batches >= 2);
        }
    }

    #[test]
    fn single_entry_mode() {
        for _ in 0..5 {
            let d = sample();
            let mut req = QueryRequest::new(1 << 20).restart().single_entry();
            let mut seen = Vec::new();
            loop {
                let out = d.query(req).unwrap();
                assert_eq!(out.entries.len(), 1, "single-entry returns exactly one");
                seen.push(out.entries[0].name().to_owned());
                if out.status == QueryStatus::Success {
                    break;
                }
                assert_eq!(out.status, QueryStatus::MoreEntries);
                req = QueryRequest::new(1 << 20).single_entry().resume(out.context);
            }
            assert_eq!(seen, ["Alpha", "Beta", "Gamma", "Delta", "Epsilon"]);
            // Single-entry on empty / exhausted is NoMoreEntries.
            let empty = Directory::new();
            let out = empty.query(QueryRequest::new(4096).single_entry()).unwrap();
            assert_eq!(out.status, QueryStatus::NoMoreEntries);
        }
    }

    #[test]
    fn buffer_too_small_context_unchanged_retry_succeeds() {
        for _ in 0..5 {
            let d = sample();
            let first_len = d.entries()[0].encoded_len();
            // Entry fits, terminator does not: still too small.
            for buf in [0, TERMINATOR_SIZE, first_len, first_len + TERMINATOR_SIZE - 1] {
                let out = d.query(QueryRequest::new(buf)).unwrap();
                assert_eq!(out.status, QueryStatus::BufferTooSmall, "buf={buf}");
                assert!(out.entries.is_empty());
                assert_eq!(out.return_length, first_len + TERMINATOR_SIZE);
                assert_eq!(out.context.next_index(), 0, "context must not advance");
                assert!(!out.status.is_terminal());
            }
            // Retry with exactly the reported size returns that entry.
            let need = first_len + TERMINATOR_SIZE;
            let out = d.query(QueryRequest::new(need)).unwrap();
            assert_eq!(out.status, QueryStatus::MoreEntries);
            assert_eq!(names(&out.entries), ["Alpha"]);
            assert_eq!(out.return_length, need);
            // Mid-scan too-small also preserves position.
            let out2 = d.query(QueryRequest::new(TERMINATOR_SIZE).resume(out.context)).unwrap();
            assert_eq!(out2.status, QueryStatus::BufferTooSmall);
            assert_eq!(out2.context, out.context);
            assert_eq!(out2.return_length, d.entries()[1].encoded_len() + TERMINATOR_SIZE);
        }
    }

    #[test]
    fn restart_scan_ignores_context() {
        for _ in 0..5 {
            let mut d = sample();
            let page = d.query(QueryRequest::new(4096).single_entry()).unwrap();
            assert_eq!(names(&page.entries), ["Alpha"]);
            let out = d.query(QueryRequest::new(4096).resume(page.context).restart()).unwrap();
            assert_eq!(out.entries.len(), 5);
            assert_eq!(out.entries[0].name(), "Alpha");
            // Even a stale context is ignored under restart.
            d.insert("Zeta", "Job", 6).unwrap();
            let out = d.query(QueryRequest::new(4096).resume(page.context).restart()).unwrap();
            assert_eq!(out.status, QueryStatus::Success);
            assert_eq!(out.entries.len(), 6);
            assert_eq!(out.entries[5].name(), "Zeta");
        }
    }

    #[test]
    fn stale_and_foreign_contexts_rejected() {
        for _ in 0..5 {
            let mut d = sample();
            let ctx = d.query(QueryRequest::new(4096).single_entry()).unwrap().context;
            // Queries alone never stale a context.
            for _ in 0..5 {
                assert!(d.query(QueryRequest::new(4096).resume(ctx)).is_ok());
            }
            d.insert("Zeta", "Job", 6).unwrap();
            assert!(matches!(d.query(QueryRequest::new(4096).resume(ctx)),
                Err(Error::StaleContext { .. })
            ));
            // Foreign directory, even with identical contents.
            let other = sample();
            assert_eq!(other.query(QueryRequest::new(4096).resume(d.initial_context())),
                Err(Error::ForeignContext));
            // Remove / rename / clear each stale outstanding contexts.
            for mutate in 0..3 {
                let mut d = sample();
                let ctx = d.initial_context();
                match mutate {
                    0 => { d.remove("Beta").unwrap(); }
                    1 => { d.rename("Beta", "Beta2").unwrap(); }
                    _ => d.clear(),
                }
                assert!(matches!(d.query(QueryRequest::new(4096).resume(ctx)),
                    Err(Error::StaleContext { .. })
                ), "mutate={mutate}");
            }
            // Clearing an empty directory does not stale contexts.
            let mut empty = Directory::new();
            let ctx = empty.initial_context();
            empty.clear();
            assert!(empty.query(QueryRequest::new(4096).resume(ctx)).is_ok());
        }
    }

    #[test]
    fn remove_and_rename_preserve_order_and_identity() {
        for _ in 0..5 {
            let mut d = sample();
            let removed = d.remove("beta").unwrap();
            assert_eq!((removed.name(), removed.identity()), ("Beta", 2));
            assert_eq!(d.remove("Beta"), Err(Error::NotFound { name: "Beta".into() }));
            d.rename("GAMMA", "gamma").unwrap(); // case-only, same entry
            d.rename("Delta", "DeltaPrime").unwrap();
            assert_eq!(d.rename("Alpha", "epsilon"),
                Err(Error::AlreadyExists { name: "epsilon".into() }));
            assert!(matches!(d.rename("nope", "x"), Err(Error::NotFound { .. })));
            let all = d.query_all(4096).unwrap();
            assert_eq!(names(&all), ["Alpha", "gamma", "DeltaPrime", "Epsilon"]);
            assert_eq!(all[2].identity(), 4);
            assert_eq!(all[2].type_name(), "Timer");
        }
    }

    #[test]
    fn query_into_encode_parse_roundtrip() {
        for _ in 0..5 {
            let mut d = sample();
            d.insert("caf\u{e9}-\u{1F600}", "Section", u64::MAX).unwrap();
            let mut buf = vec![0xAAu8; d.required_len_for_all() + 64];
            let out = d.query_into(&mut buf, true, false, None).unwrap();
            assert_eq!(out.status, QueryStatus::Success);
            assert_eq!(out.entry_count, 6);
            assert_eq!(out.bytes_used(), d.required_len_for_all());
            // Terminator zeroed; slack past bytes_used zeroed too.
            assert!(buf[out.bytes_used() - TERMINATOR_SIZE..].iter().all(|&b| b == 0));
            let parsed = parse_buffer(&buf[..out.bytes_used()]).unwrap();
            assert_eq!(parsed, d.entries());
            assert_eq!(parsed[5].identity(), u64::MAX);
            // Paged encode: two batches concatenate to the same set.
            let page_buf = d.entries().iter().map(DirectoryEntry::encoded_len).max().unwrap() + TERMINATOR_SIZE;
            let mut buf = vec![0u8; page_buf];
            let mut ctx = None;
            let mut seen = Vec::new();
            loop {
                let out = d.query_into(&mut buf, ctx.is_none(), true, ctx).unwrap();
                seen.extend(parse_buffer(&buf[..out.bytes_used()]).unwrap());
                if out.status == QueryStatus::Success { break; }
                assert_eq!(out.status, QueryStatus::MoreEntries);
                ctx = Some(out.context);
            }
            assert_eq!(seen, d.entries());
        }
    }

    #[test]
    fn query_into_too_small_zeroes_and_writes_nothing() {
        for _ in 0..5 {
            let d = sample();
            let need = d.entries()[0].encoded_len() + TERMINATOR_SIZE;
            let mut buf = vec![0xAAu8; need - 1];
            let out = d.query_into(&mut buf, true, false, None).unwrap();
            assert_eq!(out.status, QueryStatus::BufferTooSmall);
            assert_eq!(out.entry_count, 0);
            assert_eq!(out.return_length, need);
            assert_eq!(out.bytes_used(), 0);
            assert_eq!(out.context.next_index(), 0);
            assert!(buf.iter().all(|&b| b == 0), "no partial entry may leak");
            // Invalid context: error, buffer untouched.
            let other = sample();
            let mut buf = vec![0xAAu8; 4096];
            assert_eq!(d.query_into(&mut buf, false, false, Some(other.initial_context())),
                Err(Error::ForeignContext));
            assert!(buf.iter().all(|&b| b == 0xAA));
        }
    }

    #[test]
    fn parse_buffer_rejects_corruption() {
        for _ in 0..5 {
            let d = sample();
            let mut buf = vec![0u8; d.required_len_for_all()];
            let out = d.query_into(&mut buf, true, false, None).unwrap();
            let good = buf[..out.bytes_used()].to_vec();
            assert_eq!(parse_buffer(&good).unwrap().len(), 5);
            // Empty / partial header.
            assert!(matches!(parse_buffer(&[]), Err(DecodeError::Truncated { .. })));
            assert!(matches!(parse_buffer(&good[..8]), Err(DecodeError::Truncated { .. })));
            // Terminator cut off exactly at a record boundary.
            let no_term = &good[..good.len() - TERMINATOR_SIZE];
            assert_eq!(parse_buffer(no_term), Err(DecodeError::MissingTerminator));
            // Zeroed buffer alone is a valid empty batch.
            assert_eq!(parse_buffer(&[0u8; TERMINATOR_SIZE]).unwrap().len(), 0);
            // Bad next offset (unaligned / out of range).
            let mut bad = good.clone();
            bad[0..4].copy_from_slice(&7u32.to_le_bytes());
            assert!(matches!(parse_buffer(&bad), Err(DecodeError::BadNextOffset { .. })));
            let mut bad = good.clone();
            bad[0..4].copy_from_slice(&u32::MAX.to_le_bytes());
            assert!(matches!(parse_buffer(&bad), Err(DecodeError::BadNextOffset { .. })));
            // Odd name length.
            let mut bad = good.clone();
            bad[4..6].copy_from_slice(&3u16.to_le_bytes());
            assert!(matches!(parse_buffer(&bad), Err(DecodeError::BadLength { .. })));
            // Lone surrogate in name.
            let mut bad = good.clone();
            bad[16..18].copy_from_slice(&0xD800u16.to_le_bytes());
            assert!(matches!(parse_buffer(&bad), Err(DecodeError::InvalidUtf16 { .. })));
        }
    }

    #[test]
    fn query_all_pages_and_reports_too_small() {
        for _ in 0..5 {
            let d = sample();
            let biggest = d.entries().iter().map(DirectoryEntry::encoded_len).max().unwrap();
            let all = d.query_all(biggest + TERMINATOR_SIZE).unwrap();
            assert_eq!(names(&all), ["Alpha", "Beta", "Gamma", "Delta", "Epsilon"]);
            assert_eq!(d.query_all(1 << 20).unwrap().len(), 5);
            assert_eq!(Directory::new().query_all(TERMINATOR_SIZE).unwrap().len(), 0);
            // One byte short for the largest entry: honest error naming
            // the first entry that does not fit, nothing silently skipped.
            let err = d.query_all(biggest + TERMINATOR_SIZE - 1).unwrap_err();
            assert!(matches!(err, Error::BufferTooSmall { provided, .. }
                if provided == biggest + TERMINATOR_SIZE - 1));
        }
    }

    #[test]
    fn status_codes_and_generation_accounting() {
        for _ in 0..5 {
            assert_eq!(QueryStatus::Success.nt_status_code(), 0x0000_0000);
            assert_eq!(QueryStatus::MoreEntries.nt_status_code(), 0x0000_0105);
            assert_eq!(QueryStatus::NoMoreEntries.nt_status_code(), 0x8000_001A);
            assert_eq!(QueryStatus::BufferTooSmall.nt_status_code(), 0xC000_0023);
            assert!(QueryStatus::Success.is_terminal());
            assert!(!QueryStatus::MoreEntries.is_terminal());
            let mut d = Directory::new();
            assert_eq!(d.generation(), 0);
            d.insert("A", "Event", 1).unwrap();
            d.insert("B", "Event", 2).unwrap();
            assert_eq!(d.generation(), 2);
            let _ = d.query(QueryRequest::new(4096)).unwrap();
            assert_eq!(d.generation(), 2, "query must not mutate");
            d.remove("A").unwrap();
            assert_eq!(d.generation(), 3);
            // Distinct instances never share an id.
            assert_ne!(Directory::new().id(), Directory::new().id());
        }
    }
}
