//! Registry hive path validator: structural classification of a registry
//! path, epoch/profile binding for a request against it, and value-type
//! payload shape checks. Original, std-only, self-contained: this opens
//! no hive, reads no file, and talks to no kernel or wineserver.
//!
//! Classes, kept apart because truth owners and write rules differ:
//! `NkTest` is `\Registry\Machine\Software\NKTest\...` (exact component,
//! case-insensitive, directly under machine Software; `NKTestEvil`, a
//! profile `NKTest`, and `Classes\NKTest` are not it). `Profile` is
//! `\Registry\User\<SID>\...` / `HKU\<SID>` / implicit `HKCU`.
//! `ProfileClasses` is `<SID>_Classes\...` or `HKCU\Software\Classes\...`
//! (same class-relative path either way). `Machine` is machine Software/
//! System/Hardware outside those carve-outs, `MachineClasses` is machine
//! `Software\Classes`, and `Sensitive` is machine SAM/Security: parses
//! structurally, denied for every access unless policy lifts it.
//! `HKCR` is rejected as ambiguous (merged machine+profile classes; a
//! validator that cannot tell which hive a write lands in fails closed),
//! as are `.DEFAULT` and system SIDs (`S-1-5-18/19/20`) as profiles.
//!
//! Epoch binding: a request carries the epoch it was minted under and
//! must match the current epoch exactly (stale/future are distinct
//! errors; epoch 0 is unbound and cannot be built). Profile classes
//! also require the binding to name the profile SID, matching the path
//! SID when the path spells one; implicit HKCU takes it from the binding.
//!
//! Policy, not claimed NT law: bare roots name no hive file and are too
//! shallow; machine writes need an explicit lift; `REG_NONE` must be
//! empty; `REG_MULTI_SZ` ends in a double NUL with no empty interior
//! string; link/resource writes are gated; caps are validator bounds.
//! Unknown roots/types are rejected, never masked. [`validate_request`]
//! checks path, epoch, profile binding, access, value name, payload, in
//! that fixed order, so the first issue is stable.

use std::fmt;

/// Longest accepted path, in chars.
pub const MAX_PATH_CHARS: usize = 1024;
/// Most components in one path, root tokens included.
pub const MAX_COMPONENTS: usize = 32;
/// Longest single key component, in chars.
pub const MAX_COMPONENT_CHARS: usize = 255;
/// Longest value name, in chars (empty name = the default value).
pub const MAX_VALUE_NAME_CHARS: usize = 512;
/// Default payload cap, in bytes.
pub const MAX_PAYLOAD_BYTES: usize = 64 * 1024;

// ----------------------------------------------------------------- class
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HiveClass { NkTest, Profile, ProfileClasses, Machine, MachineClasses, Sensitive }
impl HiveClass {
    pub fn is_profile(self) -> bool {
        matches!(self, HiveClass::Profile | HiveClass::ProfileClasses)
    }
    pub fn is_machine(self) -> bool { !self.is_profile() }
}
impl fmt::Display for HiveClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            HiveClass::NkTest => "NKTest", HiveClass::Profile => "profile",
            HiveClass::ProfileClasses => "profile-classes", HiveClass::Machine => "machine",
            HiveClass::MachineClasses => "machine-classes", HiveClass::Sensitive => "sensitive-machine", })
    }
}
/// The hive file a class is backed by. Naming it is not opening it:
/// whether it exists or is verified is the caller's problem.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HiveFile { Software, System, Sam, Security, Hardware, NtUserDat, UsrClassDat }
impl HiveFile {
    pub fn file_name(self) -> &'static str {
        match self {
            HiveFile::Software => "SOFTWARE", HiveFile::System => "SYSTEM",
            HiveFile::Sam => "SAM", HiveFile::Security => "SECURITY",
            HiveFile::Hardware => "HARDWARE", HiveFile::NtUserDat => "NTUSER.DAT",
            HiveFile::UsrClassDat => "UsrClass.dat", }
    }
}
/// A structurally valid path, classified. `relative` is the components
/// below the class-defining prefix (`NKTest`, `Classes`, the SID root),
/// except `Machine`/`Sensitive`, where it starts with the hive component
/// so different machine hives cannot collide. `canonical` normalizes
/// root/hive spelling and case, preserving the rest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedPath {
    pub class: HiveClass, pub hive: HiveFile,
    /// Profile SID spelled by the path; `None` for machine classes and HKCU.
    pub sid: Option<String>, pub relative: Vec<String>, pub canonical: String, }
impl ParsedPath {
    pub fn normalized_key(&self) -> String { self.canonical.to_ascii_lowercase() }
    pub fn depth(&self) -> usize { self.relative.len() }
}

// ----------------------------------------------------------------- issue
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Issue {
    EmptyPath, PathTooLong, ForwardSlash, ControlChar, TrailingSeparator,
    EmptyComponent, ComponentTooLong(String), DotComponent(String), UnknownRoot(String), UnsupportedRoot(String),
    /// `HKCR` merges machine and profile classes; pick a side.
    AmbiguousMergedClasses,
    /// Names no hive file (bare `HKLM`, `\Registry\Machine`, ...).
    TooShallow, UnknownMachineHive(String), DefaultProfile, SystemProfileSid(String),
    BadProfileSid(String), TooDeep, EpochZero, StaleEpoch { bound: u64, current: u64 },
    FutureEpoch { bound: u64, current: u64 }, EpochOverflow,
    /// Profile request whose binding names no SID.
    UnboundProfile, ProfileSidMismatch { path: String, binding: String },
    AccessDenied { class: HiveClass, access: Access }, BadValueName(String), MissingValueName, UnexpectedValueName,
    UnknownValueType(u32), ValueTypeNotAllowed { value_type: ValueType, access: Access },
    MissingValue, UnexpectedValue, PayloadTooLarge { len: usize, max: usize },
    PayloadShape { value_type: ValueType, reason: &'static str }, }
impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use Issue::*;
        let msg: String = match self {
            EmptyPath => "empty registry path".into(),
            PathTooLong => format!("registry path over {MAX_PATH_CHARS} chars"),
            ForwardSlash => "forward slash in registry path".into(),
            ControlChar => "control character in registry path".into(),
            TrailingSeparator => "trailing separator in registry path".into(),
            EmptyComponent => "empty component in registry path".into(),
            ComponentTooLong(c) => format!("component over {MAX_COMPONENT_CHARS} chars: {c}"),
            DotComponent(c) => format!("dot component in registry path: {c}"),
            UnknownRoot(r) => format!("unknown registry root: {r}"),
            UnsupportedRoot(r) => format!("unsupported registry root: {r}"), AmbiguousMergedClasses =>
                "HKCR is a merged view; name machine or profile classes".into(),
            TooShallow => "path names no hive file".into(),
            UnknownMachineHive(h) => format!("unknown machine hive: {h}"),
            DefaultProfile => ".DEFAULT is not a bound user profile".into(),
            SystemProfileSid(s) => format!("system SID is not a user profile: {s}"),
            BadProfileSid(s) => format!("not a user profile SID: {s}"),
            TooDeep => format!("registry path over {MAX_COMPONENTS} components"),
            EpochZero => "epoch 0 is unbound".into(),
            StaleEpoch { bound, current } => format!("stale epoch {bound}, current {current}"),
            FutureEpoch { bound, current } => format!("future epoch {bound}, current {current}"),
            EpochOverflow => "epoch overflow".into(),
            UnboundProfile => "profile request with no SID in its binding".into(),
            ProfileSidMismatch { path, binding } => format!("profile SID mismatch: path {path}, binding {binding}"),
            AccessDenied { class, access } => format!("{access} denied on {class} hive"),
            BadValueName(n) => format!("bad value name: {n:?}"),
            MissingValueName => "value operation with no value name".into(),
            UnexpectedValueName => "key operation carrying a value name".into(),
            UnknownValueType(c) => format!("unknown registry value type code {c}"),
            ValueTypeNotAllowed { value_type, access } => format!("{value_type} not allowed for {access}"),
            MissingValue => "value operation with no type/payload".into(),
            UnexpectedValue => "key operation carrying a type/payload".into(),
            PayloadTooLarge { len, max } => format!("payload {len} bytes over cap {max}"),
            PayloadShape { value_type, reason } => format!("{value_type} payload: {reason}"), };
        f.write_str(&msg)
    }
}
impl std::error::Error for Issue {}

// ----------------------------------------------------------------- epoch
/// A nonzero binding epoch. Epoch 0 means "unbound", so it cannot be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Epoch(u64);
impl Epoch {
    pub fn new(value: u64) -> Result<Self, Issue> {
        if value == 0 { Err(Issue::EpochZero) } else { Ok(Epoch(value)) }
    }
    pub fn get(self) -> u64 { self.0 }
    /// Next epoch at a session boundary; overflow is an error, not a wrap.
    pub fn next(self) -> Result<Self, Issue> {
        self.0.checked_add(1).map(Epoch).ok_or(Issue::EpochOverflow)
    }
    fn check_current(self, current: Epoch) -> Result<(), Issue> {
        use std::cmp::Ordering::*;
        match self.0.cmp(&current.0) {
            Equal => Ok(()), Less => Err(Issue::StaleEpoch { bound: self.0, current: current.0 }),
            Greater => Err(Issue::FutureEpoch { bound: self.0, current: current.0 }), }
    }
}
/// What a request is bound to: an epoch, and for profile classes the
/// profile SID. A SID on a machine request is ignored (the epoch is the
/// binding there); a profile request without one is unbound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding { pub epoch: Epoch, pub profile_sid: Option<String> }
impl Binding {
    pub fn machine(epoch: Epoch) -> Self { Self { epoch, profile_sid: None } }
    pub fn profile(epoch: Epoch, sid: &str) -> Result<Self, Issue> {
        Ok(Self { epoch, profile_sid: Some(check_profile_sid(sid)?) })
    }
}

// ------------------------------------------------------------ path parse
fn ci_eq(a: &str, b: &str) -> bool { a.eq_ignore_ascii_case(b) }
fn starts_ci(comps: &[String], prefix: &[&str]) -> bool {
    comps.len() >= prefix.len() && comps.iter().zip(prefix).all(|(c, p)| ci_eq(c, p))
}
fn join_canonical(head: &str, rest: &[String]) -> String {
    let mut out = head.to_string();
    for c in rest { out.push('\\'); out.push_str(c); }
    out
}
/// User profile SID: domain/local `S-1-5-21-<a>-<b>-<c>-<rid>` with
/// RID >= 500 (Administrator and up), or Azure AD `S-1-12-1-...`.
/// Returns the canonical spelling; system SIDs get their own error so a
/// caller can tell "real SID, wrong kind" from garbage.
fn check_profile_sid(text: &str) -> Result<String, Issue> {
    if ["S-1-5-18", "S-1-5-19", "S-1-5-20"].iter().any(|s| ci_eq(text, s)) {
        return Err(Issue::SystemProfileSid(text.to_string()));
    }
    let bad = || Issue::BadProfileSid(text.to_string());
    let parts: Vec<&str> = text.split('-').collect();
    if parts.len() != 8 || !ci_eq(parts[0], "S") { return Err(bad()); }
    let mut n = [0u64; 7];
    for (i, p) in parts[1..].iter().enumerate() {
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())
            || (p.len() > 1 && p.starts_with('0')) { return Err(bad()); }
        n[i] = p.parse::<u64>().map_err(|_| bad())?;
        if n[i] > u32::MAX as u64 { return Err(bad()); }
    }
    let domain = n[0] == 1 && n[1] == 5 && n[2] == 21 && n[3] != 0 && n[6] >= 500;
    let azure = n[0] == 1 && n[1] == 12 && n[2] == 1;
    if !domain && !azure { return Err(bad()); }
    Ok(format!("S-{}-{}-{}-{}-{}-{}-{}", n[0], n[1], n[2], n[3], n[4], n[5], n[6]))
}
fn machine_path(rest: &[String]) -> Result<ParsedPath, Issue> {
    let hive_comp = rest.first().ok_or(Issue::TooShallow)?;
    let (hive, norm) = if ci_eq(hive_comp, "Software") { (HiveFile::Software, "Software") }
        else if ci_eq(hive_comp, "System") { (HiveFile::System, "System") }
        else if ci_eq(hive_comp, "SAM") { (HiveFile::Sam, "SAM") }
        else if ci_eq(hive_comp, "Security") { (HiveFile::Security, "Security") }
        else if ci_eq(hive_comp, "Hardware") { (HiveFile::Hardware, "Hardware") }
        else { return Err(Issue::UnknownMachineHive(hive_comp.clone())); };
    let below = &rest[1..];
    let canonical = join_canonical(&format!("\\Registry\\Machine\\{norm}"), below);
    let with_hive = |class| {
        let mut rel = vec![norm.to_string()];
        rel.extend(below.iter().cloned());
        (class, rel)
    };
    let (class, relative) = if matches!(hive, HiveFile::Sam | HiveFile::Security) {
        with_hive(HiveClass::Sensitive)
    } else if hive == HiveFile::Software && starts_ci(below, &["NKTest"]) {
        (HiveClass::NkTest, below[1..].to_vec())
    } else if hive == HiveFile::Software && starts_ci(below, &["Classes"]) {
        (HiveClass::MachineClasses, below[1..].to_vec())
    } else { with_hive(HiveClass::Machine) };
    Ok(ParsedPath { class, hive, sid: None, relative, canonical })
}
fn user_path(rest: &[String]) -> Result<ParsedPath, Issue> {
    let first = rest.first().ok_or(Issue::TooShallow)?;
    if ci_eq(first, ".DEFAULT") { return Err(Issue::DefaultProfile); }
    // `<SID>_Classes` is the UsrClass hive mounted beside the profile.
    let (sid_text, classes_mount) = match first.len().checked_sub("_Classes".len()) {
        Some(n) if ci_eq(&first[n..], "_Classes") => (&first[..n], true), _ => (first.as_str(), false), };
    let sid = check_profile_sid(sid_text)?;
    let below = &rest[1..];
    if classes_mount {
        return Ok(ParsedPath { class: HiveClass::ProfileClasses,
            hive: HiveFile::UsrClassDat, relative: below.to_vec(),
            canonical: join_canonical(&format!("\\Registry\\User\\{sid}_Classes"), below), sid: Some(sid) });
    }
    if starts_ci(below, &["Software", "Classes"]) {
        // HKCU\Software\Classes redirects into UsrClass in real Windows;
        // classify by where it lands, not by how it was spelled.
        return Ok(ParsedPath { class: HiveClass::ProfileClasses,
            hive: HiveFile::UsrClassDat, relative: below[2..].to_vec(), canonical: join_canonical(
                &format!("\\Registry\\User\\{sid}\\Software\\Classes"), &below[2..]), sid: Some(sid) });
    }
    Ok(ParsedPath { class: HiveClass::Profile, hive: HiveFile::NtUserDat, relative: below.to_vec(),
        canonical: join_canonical(&format!("\\Registry\\User\\{sid}"), below), sid: Some(sid) })
}
fn current_user_path(rest: &[String]) -> ParsedPath {
    if starts_ci(rest, &["Software", "Classes"]) {
        ParsedPath { class: HiveClass::ProfileClasses, hive: HiveFile::UsrClassDat,
            sid: None, relative: rest[2..].to_vec(),
            canonical: join_canonical("HKEY_CURRENT_USER\\Software\\Classes", &rest[2..]) }
    } else {
        ParsedPath { class: HiveClass::Profile, hive: HiveFile::NtUserDat, sid: None,
            relative: rest.to_vec(), canonical: join_canonical("HKEY_CURRENT_USER", rest) }
    }
}
/// Parse and classify a registry path spelling. Accepted roots: NT
/// `\Registry\Machine\...` / `\Registry\User\<SID>...`, and Win32
/// `HKLM`/`HKEY_LOCAL_MACHINE`, `HKCU`/`HKEY_CURRENT_USER`,
/// `HKU`/`HKEY_USERS`. Everything else fails closed with a named issue.
pub fn parse_path(text: &str) -> Result<ParsedPath, Issue> {
    if text.is_empty() { return Err(Issue::EmptyPath); }
    if text.chars().count() > MAX_PATH_CHARS { return Err(Issue::PathTooLong); }
    if text.contains('/') { return Err(Issue::ForwardSlash); }
    if text.chars().any(|c| c.is_control()) { return Err(Issue::ControlChar); }
    if text.ends_with('\\') { return Err(Issue::TrailingSeparator); }
    let (nt, body) = match text.strip_prefix('\\') {
        Some(rest) => (true, rest), None => (false, text), };
    let comps: Vec<String> = body.split('\\').map(str::to_string).collect();
    if comps.len() > MAX_COMPONENTS { return Err(Issue::TooDeep); }
    for c in &comps {
        if c.is_empty() { return Err(Issue::EmptyComponent); }
        if c.chars().count() > MAX_COMPONENT_CHARS {
            return Err(Issue::ComponentTooLong(c.clone()));
        }
        if c == "." || c == ".." { return Err(Issue::DotComponent(c.clone())); }
    }
    let (root, rest) = (comps[0].as_str(), &comps[1..]);
    if nt {
        if !ci_eq(root, "Registry") { return Err(Issue::UnknownRoot(root.to_string())); }
        return match rest.first().map(String::as_str) {
            Some(r) if ci_eq(r, "Machine") => machine_path(&rest[1..]),
            Some(r) if ci_eq(r, "User") => user_path(&rest[1..]),
            Some(r) => Err(Issue::UnknownRoot(format!("Registry\\{r}"))), None => Err(Issue::TooShallow), };
    }
    if ci_eq(root, "HKLM") || ci_eq(root, "HKEY_LOCAL_MACHINE") { machine_path(rest) }
    else if ci_eq(root, "HKCU") || ci_eq(root, "HKEY_CURRENT_USER") {
        Ok(current_user_path(rest))
    } else if ci_eq(root, "HKU") || ci_eq(root, "HKEY_USERS") { user_path(rest) }
    else if ci_eq(root, "HKCR") || ci_eq(root, "HKEY_CLASSES_ROOT") {
        Err(Issue::AmbiguousMergedClasses)
    } else if ci_eq(root, "HKCC") || ci_eq(root, "HKEY_CURRENT_CONFIG") {
        Err(Issue::UnsupportedRoot(root.to_string()))
    } else { Err(Issue::UnknownRoot(root.to_string())) }
}

// ------------------------------------------------------------ value type
/// Registry value types by their `REG_*` code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ValueType {
    None, Sz, ExpandSz, Binary, Dword, DwordBigEndian, Link, MultiSz,
    ResourceList, FullResourceDescriptor, ResourceRequirementsList, Qword, }
impl ValueType {
    pub const ALL: [ValueType; 12] = [ ValueType::None, ValueType::Sz, ValueType::ExpandSz, ValueType::Binary,
        ValueType::Dword, ValueType::DwordBigEndian, ValueType::Link, ValueType::MultiSz, ValueType::ResourceList,
        ValueType::FullResourceDescriptor, ValueType::ResourceRequirementsList, ValueType::Qword, ];
    pub fn code(self) -> u32 { ValueType::ALL.iter().position(|t| *t == self).unwrap() as u32 }
    pub fn from_code(code: u32) -> Option<Self> {
        ValueType::ALL.get(code as usize).copied()
    }
    pub fn name(self) -> &'static str {
        match self {
            ValueType::None => "REG_NONE", ValueType::Sz => "REG_SZ",
            ValueType::ExpandSz => "REG_EXPAND_SZ", ValueType::Binary => "REG_BINARY",
            ValueType::Dword => "REG_DWORD", ValueType::DwordBigEndian => "REG_DWORD_BIG_ENDIAN",
            ValueType::Link => "REG_LINK", ValueType::MultiSz => "REG_MULTI_SZ",
            ValueType::ResourceList => "REG_RESOURCE_LIST",
            ValueType::FullResourceDescriptor => "REG_FULL_RESOURCE_DESCRIPTOR",
            ValueType::ResourceRequirementsList => "REG_RESOURCE_REQUIREMENTS_LIST", ValueType::Qword => "REG_QWORD",
        }
    }
    /// Driver/resource territory: readable, write-gated by policy.
    pub fn is_resource(self) -> bool {
        matches!(self, ValueType::ResourceList | ValueType::FullResourceDescriptor
            | ValueType::ResourceRequirementsList)
    }
}
impl fmt::Display for ValueType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(self.name()) }
}
/// What a payload turned out to hold, after shape checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueSummary {
    pub value_type: ValueType, pub byte_len: usize,
    /// Decoded text for `REG_SZ`/`REG_EXPAND_SZ`/`REG_LINK`.
    pub text: Option<String>,
    /// Decoded strings for `REG_MULTI_SZ`.
    pub strings: Option<Vec<String>>,
    /// Decoded number for `REG_DWORD`/`REG_DWORD_BIG_ENDIAN`/`REG_QWORD`.
    pub number: Option<u64>, }
fn shape(value_type: ValueType, reason: &'static str) -> Issue {
    Issue::PayloadShape { value_type, reason }
}
fn utf16_units(value_type: ValueType, bytes: &[u8]) -> Result<Vec<u16>, Issue> {
    if bytes.len() % 2 != 0 { return Err(shape(value_type, "odd byte length")); }
    Ok(bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect())
}
fn decode_units(value_type: ValueType, units: &[u16]) -> Result<String, Issue> {
    char::decode_utf16(units.iter().copied()).collect::<Result<String, _>>()
        .map_err(|_| shape(value_type, "unpaired surrogate"))
}
/// One NUL-terminated string, no interior NUL.
fn decode_sz(value_type: ValueType, bytes: &[u8]) -> Result<String, Issue> {
    let units = utf16_units(value_type, bytes)?;
    match units.split_last() {
        Some((0, body)) if !body.contains(&0) => decode_units(value_type, body),
        _ => Err(shape(value_type, "not exactly one NUL-terminated string")), }
}
fn encode_units(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}
/// Encode a `REG_SZ`-family payload; interior NUL is rejected here so a
/// caller cannot build a payload [`validate_payload`] would refuse.
pub fn encode_sz(text: &str) -> Result<Vec<u8>, Issue> {
    if text.contains('\0') { return Err(shape(ValueType::Sz, "interior NUL")); }
    let mut out = encode_units(text);
    out.extend_from_slice(&[0, 0]);
    Ok(out)
}
/// Encode a `REG_MULTI_SZ` payload: each string NUL-terminated, then a
/// final empty string (an empty list is just the double NUL).
pub fn encode_multi_sz(texts: &[&str]) -> Result<Vec<u8>, Issue> {
    let mut out = Vec::new();
    for t in texts {
        if t.is_empty() || t.contains('\0') {
            return Err(shape(ValueType::MultiSz, "empty or NUL-bearing string"));
        }
        out.extend(encode_units(t));
        out.extend_from_slice(&[0, 0]);
    }
    if texts.is_empty() { out.extend_from_slice(&[0, 0]); }
    out.extend_from_slice(&[0, 0]);
    Ok(out)
}
/// Check a raw payload against its declared type. String payloads are
/// UTF-16LE as stored in the hive. A `REG_LINK` payload must itself
/// parse as a registry path and must not point into a sensitive hive.
pub fn validate_payload(value_type: ValueType, bytes: &[u8]) -> Result<ValueSummary, Issue> {
    validate_payload_capped(value_type, bytes, MAX_PAYLOAD_BYTES)
}
fn validate_payload_capped( value_type: ValueType, bytes: &[u8], max: usize, ) -> Result<ValueSummary, Issue> {
    if bytes.len() > max { return Err(Issue::PayloadTooLarge { len: bytes.len(), max }); }
    let mut s = ValueSummary { value_type, byte_len: bytes.len(), text: None, strings: None, number: None };
    match value_type {
        ValueType::None if !bytes.is_empty() => return Err(shape(value_type, "REG_NONE must be empty")),
        ValueType::None | ValueType::Binary => {}
        ValueType::Sz | ValueType::ExpandSz => s.text = Some(decode_sz(value_type, bytes)?), ValueType::Link => {
            let target = decode_sz(value_type, bytes)?;
            match parse_path(&target) {
                Ok(p) if p.class != HiveClass::Sensitive => s.text = Some(target),
                _ => return Err(shape(value_type, "link target not a usable registry path")), }
        }
        ValueType::MultiSz => {
            let units = utf16_units(value_type, bytes)?;
            if units.len() < 2 || units[units.len() - 2..] != [0, 0] {
                return Err(shape(value_type, "missing double-NUL terminator"));
            }
            let mut strings = Vec::new();
            for part in units[..units.len() - 2].split(|u| *u == 0) {
                if part.is_empty() {
                    if units.len() > 2 {
                        return Err(shape(value_type, "empty interior string"));
                    }
                } else { strings.push(decode_units(value_type, part)?); }
            }
            s.strings = Some(strings);
        }
        ValueType::Dword | ValueType::DwordBigEndian => {
            let raw: [u8; 4] = bytes.try_into() .map_err(|_| shape(value_type, "not exactly 4 bytes"))?;
            s.number = Some(if value_type == ValueType::Dword {
                u32::from_le_bytes(raw) as u64
            } else { u32::from_be_bytes(raw) as u64 });
        }
        ValueType::Qword => {
            let raw: [u8; 8] = bytes.try_into() .map_err(|_| shape(value_type, "not exactly 8 bytes"))?;
            s.number = Some(u64::from_le_bytes(raw));
        }
        t if t.is_resource() => {
            if bytes.is_empty() { return Err(shape(value_type, "empty resource payload")); }
        }
        _ => unreachable!("resource types handled above"), }
    Ok(s)
}
/// Value name check: `Ok(true)` for the default value (`None`/`Some("")`),
/// `Ok(false)` for a named value. Backslash is rejected by policy (path
/// confusion), not claimed as an NT rule.
pub fn check_value_name(name: Option<&str>) -> Result<bool, Issue> {
    match name {
        None | Some("") => Ok(true), Some(n) if n.chars().count() > MAX_VALUE_NAME_CHARS
            || n.contains('\\') || n.chars().any(|c| c.is_control()) => Err(Issue::BadValueName(n.to_string())),
        Some(_) => Ok(false), }
}

// ---------------------------------------------------------------- request
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Access { Read, CreateKey, WriteValue, DeleteValue, DeleteKey }
impl Access {
    pub fn is_write(self) -> bool { self != Access::Read }
}
impl fmt::Display for Access {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Access::Read => "read", Access::CreateKey => "create-key",
            Access::WriteValue => "write-value", Access::DeleteValue => "delete-value",
            Access::DeleteKey => "delete-key", })
    }
}
/// Explicit lifts. Everything defaults to fail-closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    /// Writes/deletes on `Machine` and `MachineClasses`.
    pub allow_machine_write: bool,
    /// Any access at all on `SAM`/`Security`.
    pub allow_sensitive: bool,
    /// Writing `REG_LINK` values.
    pub allow_link_write: bool,
    /// Writing resource-descriptor value types.
    pub allow_resource_write: bool, pub max_payload_bytes: usize, }
impl Default for Policy {
    fn default() -> Self {
        Self { allow_machine_write: false, allow_sensitive: false,
            allow_link_write: false, allow_resource_write: false, max_payload_bytes: MAX_PAYLOAD_BYTES }
    }
}
/// One request against a hive path. `value_name: Some("")` is the
/// default value; `None` means no value is involved.
#[derive(Clone, Debug)]
pub struct Request<'a> {
    pub path: &'a str, pub access: Access, pub binding: Binding, pub value_name: Option<&'a str>,
    pub value_type: Option<ValueType>, pub payload: Option<&'a [u8]>, }
/// A request that passed every check, classification attached so the
/// caller routes on facts, not on re-parsing the spelling.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Validated {
    pub parsed: ParsedPath, pub epoch: Epoch,
    /// Profile SID the request is bound to (path or binding), if any.
    pub bound_sid: Option<String>, pub value: Option<ValueSummary>, }
fn class_allows(class: HiveClass, access: Access, policy: &Policy) -> bool {
    match class {
        HiveClass::Sensitive => policy.allow_sensitive, HiveClass::Machine | HiveClass::MachineClasses =>
            !access.is_write() || policy.allow_machine_write,
        HiveClass::NkTest | HiveClass::Profile | HiveClass::ProfileClasses => true, }
}
/// Validate one request under `policy` against the current epoch.
/// Check order: path, epoch, profile binding, access, value name,
/// payload shape, value-type write gates.
pub fn validate_request( req: &Request<'_>, current: Epoch, policy: &Policy, ) -> Result<Validated, Issue> {
    let parsed = parse_path(req.path)?;
    req.binding.epoch.check_current(current)?;
    let bound_sid = if parsed.class.is_profile() {
        let binding_sid = req.binding.profile_sid.clone().ok_or(Issue::UnboundProfile)?;
        if let Some(path_sid) = &parsed.sid {
            if !ci_eq(path_sid, &binding_sid) {
                return Err(Issue::ProfileSidMismatch {
                    path: path_sid.clone(), binding: binding_sid });
            }
        }
        Some(binding_sid)
    } else { None };
    if !class_allows(parsed.class, req.access, policy) {
        return Err(Issue::AccessDenied { class: parsed.class, access: req.access });
    }
    check_value_name(req.value_name)?;
    let value = match req.access {
        Access::CreateKey | Access::DeleteKey => {
            if req.value_name.is_some() { return Err(Issue::UnexpectedValueName); }
            if req.value_type.is_some() || req.payload.is_some() {
                return Err(Issue::UnexpectedValue);
            }
            None
        }
        Access::DeleteValue => {
            if req.value_name.is_none() { return Err(Issue::MissingValueName); }
            if req.value_type.is_some() || req.payload.is_some() {
                return Err(Issue::UnexpectedValue);
            }
            None
        }
        Access::Read | Access::WriteValue => match (req.value_type, req.payload) {
            (Some(t), Some(bytes)) => {
                if req.value_name.is_none() { return Err(Issue::MissingValueName); }
                Some(validate_payload_capped(t, bytes, policy.max_payload_bytes)?)
            }
            (None, None) if req.access == Access::Read => None, _ => return Err(Issue::MissingValue), }, };
    if req.access == Access::WriteValue {
        if let Some(v) = &value {
            let gated = (v.value_type == ValueType::Link && !policy.allow_link_write)
                || (v.value_type.is_resource() && !policy.allow_resource_write);
            if gated {
                return Err(Issue::ValueTypeNotAllowed {
                    value_type: v.value_type, access: req.access });
            }
        }
    }
    Ok(Validated { parsed, epoch: req.binding.epoch, bound_sid, value })
}

// ------------------------------------------------------------------ tests
#[cfg(test)]
mod tests {
    use super::*; const CYCLES: usize = 5; const SID: &str = "S-1-5-21-111-222-333-1000";
    const OTHER_SID: &str = "S-1-5-21-111-222-333-1001";
    fn epoch(n: u64) -> Epoch { Epoch::new(n).unwrap() }
    fn write<'a>(path: &'a str, binding: Binding, value_type: ValueType, payload: &'a [u8]) -> Request<'a> {
        Request { path, access: Access::WriteValue, binding, value_name: Some("Depth"), value_type: Some(value_type),
            payload: Some(payload) }
    }
    #[test] fn nktest_spellings_agree_five_cycles() {
        for _ in 0..CYCLES {
            let mut first = None;
            for spelling in [r"\Registry\Machine\Software\NKTest\Depth", r"HKLM\Software\NKTest\Depth",
                             r"HKEY_LOCAL_MACHINE\SOFTWARE\nktest\Depth"] {
                let p = parse_path(spelling).unwrap(); assert_eq!(p.class, HiveClass::NkTest);
                assert_eq!(p.hive, HiveFile::Software); assert_eq!(p.relative, vec!["Depth".to_string()]);
                assert_eq!(p.sid, None);
                match &first {
                    None => first = Some(p), Some(prev) => {
                        assert_eq!(prev.normalized_key(), p.normalized_key()); assert_eq!(prev.relative, p.relative);
                    }
                }
            }
            let root = parse_path(r"\Registry\Machine\Software\NKTest").unwrap();
            assert_eq!((root.class, root.depth()), (HiveClass::NkTest, 0));
        }
    }
    #[test] fn nktest_is_exact_component_under_machine_software() {
        for _ in 0..CYCLES {
            for (path, class) in [(r"HKLM\Software\NKTestEvil\Depth", HiveClass::Machine),
                                  (r"HKLM\Software\Classes\NKTest", HiveClass::MachineClasses),
                                  (r"HKLM\System\NKTest", HiveClass::Machine)] {
                assert_eq!(parse_path(path).unwrap().class, class, "{path}");
            }
            let profile = parse_path(&format!(r"\Registry\User\{SID}\NKTest")).unwrap();
            assert_eq!(profile.class, HiveClass::Profile); assert_eq!(profile.relative, vec!["NKTest".to_string()]);
        }
    }
    #[test] fn profile_spellings_and_classes_reduction() {
        for _ in 0..CYCLES {
            for spelling in [format!(r"\Registry\User\{SID}\Software\App"), format!(r"HKU\{SID}\Software\App"),
                             format!(r"HKEY_USERS\{SID}\Software\App")] {
                let p = parse_path(&spelling).unwrap(); assert_eq!(p.class, HiveClass::Profile);
                assert_eq!(p.hive, HiveFile::NtUserDat); assert_eq!(p.sid.as_deref(), Some(SID));
                assert_eq!(p.relative, vec!["Software".to_string(), "App".to_string()]);
            }
            let implicit = parse_path(r"HKCU\Software\App").unwrap();
            assert_eq!((implicit.class, implicit.sid), (HiveClass::Profile, None));
            // Both profile-classes spellings land in UsrClass, same relative.
            let mounted = parse_path(&format!(r"\Registry\User\{SID}_Classes\.txt")).unwrap();
            let redirected = parse_path(&format!(r"HKU\{SID}\Software\Classes\.txt")).unwrap();
            let implicit_cls = parse_path(r"HKCU\Software\Classes\.txt").unwrap();
            for p in [&mounted, &redirected, &implicit_cls] {
                assert_eq!(p.class, HiveClass::ProfileClasses); assert_eq!(p.hive, HiveFile::UsrClassDat);
                assert_eq!(p.relative, vec![".txt".to_string()]);
            }
            assert_eq!(mounted.sid.as_deref(), Some(SID)); assert_eq!(implicit_cls.sid, None);
        }
    }
    #[test] fn machine_classes_apart_from_profile_classes_and_hkcr() {
        for _ in 0..CYCLES {
            let machine = parse_path(r"\Registry\Machine\Software\Classes\.txt").unwrap();
            assert_eq!(machine.class, HiveClass::MachineClasses); assert_eq!(machine.hive, HiveFile::Software);
            assert_eq!(machine.relative, vec![".txt".to_string()]);
            assert!(machine.class.is_machine() && !machine.class.is_profile());
            for merged in [r"HKCR\.txt", r"HKEY_CLASSES_ROOT\.txt"] {
                assert_eq!(parse_path(merged), Err(Issue::AmbiguousMergedClasses));
            }
            assert_eq!(parse_path(r"HKCC\System"), Err(Issue::UnsupportedRoot("HKCC".to_string())));
            // Machine hives keep their hive component in `relative`.
            let sys = parse_path(r"HKLM\System\CurrentControlSet\Services").unwrap();
            assert_eq!(sys.class, HiveClass::Machine); assert_eq!(sys.relative[0], "System");
            assert_eq!(sys.hive.file_name(), "SYSTEM");
        }
    }
    #[test] fn sensitive_hives_parse_but_deny_until_lifted() {
        for _ in 0..CYCLES {
            for path in [r"\Registry\Machine\SAM\Domains", r"HKLM\Security\Policy"] {
                assert_eq!(parse_path(path).unwrap().class, HiveClass::Sensitive);
                for access in [Access::Read, Access::WriteValue, Access::DeleteKey] {
                    let req = Request { path, access, binding: Binding::machine(epoch(7)),
                        value_name: None, value_type: None, payload: None };
                    assert_eq!(validate_request(&req, epoch(7), &Policy::default()),
                        Err(Issue::AccessDenied { class: HiveClass::Sensitive, access }));
                }
            }
            let lifted = Policy { allow_sensitive: true, ..Policy::default() };
            let req = Request { path: r"HKLM\SAM\Domains", access: Access::Read, binding: Binding::machine(epoch(7)),
                value_name: None, value_type: None, payload: None };
            assert!(validate_request(&req, epoch(7), &lifted).is_ok());
        }
    }
    #[test] fn epoch_binding_exact_stale_future_zero_overflow() {
        for _ in 0..CYCLES {
            assert_eq!(Epoch::new(0), Err(Issue::EpochZero));
            assert_eq!(epoch(u64::MAX).next(), Err(Issue::EpochOverflow));
            assert_eq!(epoch(7).next().unwrap().get(), 8); let payload = 42u32.to_le_bytes();
            let path = r"HKLM\Software\NKTest\Depth";
            let ok = write(path, Binding::machine(epoch(7)), ValueType::Dword, &payload);
            let v = validate_request(&ok, epoch(7), &Policy::default()).unwrap(); assert_eq!(v.epoch, epoch(7));
            assert_eq!(v.value.unwrap().number, Some(42));
            let stale = write(path, Binding::machine(epoch(6)), ValueType::Dword, &payload);
            assert_eq!(validate_request(&stale, epoch(7), &Policy::default()),
                       Err(Issue::StaleEpoch { bound: 6, current: 7 }));
            let future = write(path, Binding::machine(epoch(8)), ValueType::Dword, &payload);
            assert_eq!(validate_request(&future, epoch(7), &Policy::default()),
                       Err(Issue::FutureEpoch { bound: 8, current: 7 }));
        }
    }
    #[test] fn profile_binding_requires_matching_sid() {
        for _ in 0..CYCLES {
            let payload = encode_sz("x").unwrap();
            // Implicit HKCU: binding supplies the SID, result carries it.
            let req = write(r"HKCU\Software\App", Binding::profile(epoch(3), SID).unwrap(), ValueType::Sz, &payload);
            let v = validate_request(&req, epoch(3), &Policy::default()).unwrap();
            assert_eq!(v.bound_sid.as_deref(), Some(SID));
            // No SID in binding: unbound, even though the path spells one.
            let explicit = format!(r"\Registry\User\{SID}\Software\App");
            let req = write(&explicit, Binding::machine(epoch(3)), ValueType::Sz, &payload);
            assert_eq!(validate_request(&req, epoch(3), &Policy::default()), Err(Issue::UnboundProfile));
            // Wrong SID: mismatch names both sides.
            let req = write(&explicit, Binding::profile(epoch(3), OTHER_SID).unwrap(), ValueType::Sz, &payload);
            assert_eq!(validate_request(&req, epoch(3), &Policy::default()), Err(Issue::ProfileSidMismatch {
                    path: SID.to_string(), binding: OTHER_SID.to_string() }));
            // Binding construction itself rejects non-profile SIDs.
            assert_eq!(Binding::profile(epoch(3), "S-1-5-18"), Err(Issue::SystemProfileSid("S-1-5-18".to_string())));
            assert!(Binding::profile(epoch(3), "S-1-12-1-1-2-3-4").is_ok());
        }
    }
    #[test] fn bad_paths_fail_closed_with_named_issues() {
        for _ in 0..CYCLES {
            let cases: &[(&str, Issue)] = &[ ("", Issue::EmptyPath),
                (r"Software\NKTest", Issue::UnknownRoot("Software".to_string())),
                ("HKLM/Software/NKTest", Issue::ForwardSlash), (r"HKLM\Software\NKTest\", Issue::TrailingSeparator),
                (r"HKLM\\Software", Issue::EmptyComponent), (r"\\Registry\Machine\Software", Issue::EmptyComponent),
                (r"HKLM\Software\..\SAM", Issue::DotComponent("..".to_string())),
                (r"\HKLM\Software", Issue::UnknownRoot("HKLM".to_string())), ("HKLM", Issue::TooShallow),
                (r"\Registry\Machine", Issue::TooShallow), (r"\Registry", Issue::TooShallow),
                (r"\Registry\Foo\Bar", Issue::UnknownRoot(r"Registry\Foo".to_string())),
                (r"HKLM\Bogus\X", Issue::UnknownMachineHive("Bogus".to_string())),
                (r"\Registry\User\.DEFAULT\Software", Issue::DefaultProfile),
                (r"HKU\S-1-5-18\Software", Issue::SystemProfileSid("S-1-5-18".to_string())),
                (r"HKU\S-1-5-21-1-2-3-100\Software", Issue::BadProfileSid("S-1-5-21-1-2-3-100".to_string())),
                (r"HKU\not-a-sid\Software", Issue::BadProfileSid("not-a-sid".to_string())), ];
            for (path, issue) in cases {
                assert_eq!(parse_path(path), Err(issue.clone()), "{path}");
            }
            let deep = format!(r"HKLM\Software{}", r"\K".repeat(MAX_COMPONENTS));
            assert_eq!(parse_path(&deep), Err(Issue::TooDeep));
            let long = format!(r"HKLM\Software\{}", "K".repeat(MAX_COMPONENT_CHARS + 1));
            assert!(matches!(parse_path(&long), Err(Issue::ComponentTooLong(_))));
        }
    }
    #[test] fn value_type_codes_round_trip_and_unknown_rejected() {
        for _ in 0..CYCLES {
            for (i, t) in ValueType::ALL.iter().enumerate() {
                assert_eq!(t.code(), i as u32); assert_eq!(ValueType::from_code(i as u32), Some(*t));
                assert!(t.name().starts_with("REG_"));
            }
            assert_eq!(ValueType::from_code(12), None); assert_eq!(ValueType::from_code(u32::MAX), None);
            assert!(ValueType::ResourceList.is_resource()); assert!(!ValueType::Binary.is_resource());
        }
    }
    #[test] fn string_payload_shapes() {
        for _ in 0..CYCLES {
            let ok = validate_payload(ValueType::Sz, &encode_sz("héllo").unwrap()).unwrap();
            assert_eq!(ok.text.as_deref(), Some("héllo"));
            let empty = validate_payload(ValueType::ExpandSz, &encode_sz("").unwrap()).unwrap();
            assert_eq!(empty.text.as_deref(), Some("")); let mut interior = encode_sz("a").unwrap();
            interior.extend(encode_sz("b").unwrap());
            for bytes in [vec![b'a'], encode_units("abc"), interior, vec![0x00, 0xD8, 0, 0], Vec::new()] {
                assert!(matches!(validate_payload(ValueType::Sz, &bytes),
                                 Err(Issue::PayloadShape { .. })), "{bytes:?}");
            }
            assert_eq!(encode_sz("a\0b"), Err(shape(ValueType::Sz, "interior NUL")));
            // REG_LINK target must parse and stay out of sensitive hives.
            let link = encode_sz(r"\Registry\Machine\Software\NKTest").unwrap();
            assert!(validate_payload(ValueType::Link, &link).is_ok());
            for target in [r"\Registry\Machine\SAM\Domains", r"HKCR\.txt", "relative"] {
                let bytes = encode_sz(target).unwrap();
                assert!(matches!(validate_payload(ValueType::Link, &bytes),
                                 Err(Issue::PayloadShape { .. })), "{target}");
            }
        }
    }
    #[test] fn multi_sz_shapes() {
        for _ in 0..CYCLES {
            let bytes = encode_multi_sz(&["one", "two"]).unwrap();
            let v = validate_payload(ValueType::MultiSz, &bytes).unwrap();
            assert_eq!(v.strings, Some(vec!["one".to_string(), "two".to_string()]));
            let empty = validate_payload(ValueType::MultiSz, &encode_multi_sz(&[]).unwrap());
            assert_eq!(empty.unwrap().strings, Some(vec![])); let mut interior = encode_sz("one").unwrap();
            interior.extend(encode_sz("").unwrap()); interior.extend(encode_sz("two").unwrap());
            interior.extend_from_slice(&[0, 0]);
            for bytes in [encode_units("one"), encode_sz("one").unwrap(), interior] {
                assert!(matches!(validate_payload(ValueType::MultiSz, &bytes), Err(Issue::PayloadShape { .. })));
            }
            assert!(encode_multi_sz(&[""]).is_err());
        }
    }
    #[test] fn numeric_binary_none_resource_shapes() {
        for _ in 0..CYCLES {
            let le = validate_payload(ValueType::Dword, &0xDEAD_BEEFu32.to_le_bytes()).unwrap();
            assert_eq!(le.number, Some(0xDEAD_BEEF));
            let be = validate_payload(ValueType::DwordBigEndian, &0xDEAD_BEEFu32.to_be_bytes()).unwrap();
            assert_eq!(be.number, Some(0xDEAD_BEEF));
            let q = validate_payload(ValueType::Qword, &u64::MAX.to_le_bytes()).unwrap();
            assert_eq!(q.number, Some(u64::MAX));
            for (ty, bytes) in [(ValueType::Dword, vec![1, 2, 3]), (ValueType::Dword, vec![1, 2, 3, 4, 5]),
                                (ValueType::Qword, vec![1, 2, 3, 4]), (ValueType::None, vec![0]),
                                (ValueType::ResourceList, Vec::new())] {
                assert!(matches!(validate_payload(ty, &bytes), Err(Issue::PayloadShape { .. })), "{ty}");
            }
            assert!(validate_payload(ValueType::None, &[]).is_ok());
            assert!(validate_payload(ValueType::Binary, &[0, 1, 2, 255]).is_ok());
            assert!(validate_payload(ValueType::FullResourceDescriptor, &[1, 0]).is_ok());
            let big = vec![0u8; MAX_PAYLOAD_BYTES + 1];
            assert_eq!(validate_payload(ValueType::Binary, &big),
                Err(Issue::PayloadTooLarge { len: big.len(), max: MAX_PAYLOAD_BYTES }));
        }
    }
    #[test] fn value_name_rules() {
        for _ in 0..CYCLES {
            assert_eq!(check_value_name(None), Ok(true)); assert_eq!(check_value_name(Some("")), Ok(true));
            assert_eq!(check_value_name(Some("Depth")), Ok(false));
            for bad in [r"a\b", "a\0b", "a\tb"] {
                assert_eq!(check_value_name(Some(bad)), Err(Issue::BadValueName(bad.to_string())));
            }
            let long = "n".repeat(MAX_VALUE_NAME_CHARS + 1); assert!(check_value_name(Some(&long)).is_err());
        }
    }
    #[test] fn access_matrix_and_value_pairing() {
        for _ in 0..CYCLES {
            let payload = 1u32.to_le_bytes();
            // Machine write denied by default, allowed under the lift.
            let req = write(r"HKLM\Software\App", Binding::machine(epoch(1)), ValueType::Dword, &payload);
            assert_eq!(validate_request(&req, epoch(1), &Policy::default()),
                Err(Issue::AccessDenied { class: HiveClass::Machine, access: Access::WriteValue }));
            let lifted = Policy { allow_machine_write: true, ..Policy::default() };
            assert!(validate_request(&req, epoch(1), &lifted).is_ok());
            let classes = write(r"HKLM\Software\Classes\.txt", Binding::machine(epoch(1)),
                                ValueType::Dword, &payload);
            assert!(matches!(validate_request(&classes, epoch(1), &Policy::default()),
                Err(Issue::AccessDenied { class: HiveClass::MachineClasses, .. })));
            // Pairing: key ops carry no value, value ops name one.
            let mut req = write(r"HKLM\Software\NKTest", Binding::machine(epoch(1)), ValueType::Dword, &payload);
            req.access = Access::CreateKey;
            assert_eq!(validate_request(&req, epoch(1), &Policy::default()), Err(Issue::UnexpectedValueName));
            req.value_name = None;
            assert_eq!(validate_request(&req, epoch(1), &Policy::default()), Err(Issue::UnexpectedValue));
            req.value_type = None; req.payload = None;
            assert!(validate_request(&req, epoch(1), &Policy::default()).is_ok());
            let mut req = write(r"HKLM\Software\NKTest", Binding::machine(epoch(1)), ValueType::Dword, &payload);
            req.value_name = None;
            assert_eq!(validate_request(&req, epoch(1), &Policy::default()), Err(Issue::MissingValueName));
            req.value_name = Some(""); // default value is a real name slot
            assert!(validate_request(&req, epoch(1), &Policy::default()).is_ok()); req.payload = None;
            assert_eq!(validate_request(&req, epoch(1), &Policy::default()), Err(Issue::MissingValue));
        }
    }
    #[test] fn link_and_resource_writes_gated_reads_open() {
        for _ in 0..CYCLES {
            let link = encode_sz(r"\Registry\Machine\Software\NKTest").unwrap();
            let mut req = write(r"HKLM\Software\NKTest\Link", Binding::machine(epoch(2)), ValueType::Link, &link);
            assert_eq!(validate_request(&req, epoch(2), &Policy::default()),
                Err(Issue::ValueTypeNotAllowed { value_type: ValueType::Link, access: Access::WriteValue }));
            req.access = Access::Read; assert!(validate_request(&req, epoch(2), &Policy::default()).is_ok());
            let res = [1u8, 0, 0, 0];
            let req = write(r"HKLM\Software\NKTest\Res", Binding::machine(epoch(2)), ValueType::ResourceList, &res);
            assert!(matches!(validate_request(&req, epoch(2), &Policy::default()),
                Err(Issue::ValueTypeNotAllowed { .. })));
            let lifted = Policy { allow_link_write: true, allow_resource_write: true, ..Policy::default() };
            assert!(validate_request(&req, epoch(2), &lifted).is_ok());
        }
    }
}
