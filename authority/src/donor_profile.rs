//! Profile/save path resolver: classifies a requested save location
//! (HKCU, AppData roaming/local/local-low, profile root, ProgramData),
//! binds it to one profile SID, and names the truth owner behind it.
//! Original, std-only, self-contained: this reads no file, opens no
//! hive, and talks to no kernel, wineserver, or profile service.
//!
//! Truth rule, the point of the module: HKCU truth is the profile's
//! `NTUSER.DAT` owned by the bound SID, and HKCU classes truth is
//! `UsrClass.dat` owned by the bound SID. A Wine prefix's `user.reg`
//! (or `userclass.reg`) is a local test artifact, never a truth owner
//! and never a fallback: if it is the only hive evidence offered, the
//! request is refused as [`Issue::ArtifactRefused`]; if real hive
//! evidence is present beside it, the artifact is ignored and flagged
//! on the result. There is deliberately no `UserReg` truth variant to
//! construct. Filesystem classes are backed by the profile/ProgramData
//! tree itself and need no hive evidence.
//!
//! Binding: a [`ProfileBinding`] pairs a validated domain SID
//! (`S-1-5-21-...-<RID>`, RID >= 500; system SIDs are not profiles)
//! with the profile directory leaf (`C:\Users\<leaf>`). Implicit HKCU
//! and `%APPDATA%`-style requests take the SID from the binding;
//! requests that spell a SID (`HKU\<SID>`) or another user's profile
//! directory must match it exactly or fail closed. `Public`,
//! `Default`, and service profiles are not the bound user.
//!
//! Accepted spellings: `HKCU\...`, `HKU\<SID>[\...]`,
//! `\Registry\User\<SID>\...`, `%APPDATA%`, `%LOCALAPPDATA%`,
//! `%USERPROFILE%`, `%ProgramData%`, `%ALLUSERSPROFILE%`, and absolute
//! `C:\Users\<leaf>\...` / `C:\ProgramData\...` (forward slashes
//! normalize). Bare `AppData\...` with no roaming/local/local-low
//! component is ambiguous and refused, as are relative paths (no
//! implicit working directory), unknown `%VAR%`s, UNC/extended paths,
//! other drives, `HKLM` (machine hive, not a profile save), and
//! `HKCR` (merged classes; which hive a write lands in is unknowable
//! here). Bare class roots are too shallow to name a save location.
//!
//! Safety, checked in a fixed order (parse, class, SID/profile match,
//! component safety, truth evidence, policy) so the first issue is
//! stable: no `..`/`.` components, no ADS colons or wildcard/reserved
//! filesystem names in file classes, no trailing dot/space, bounded
//! depth/length. ProgramData is machine-shared (no SID on the result)
//! and writing there needs an explicit policy lift; reads do not.
//! Caps and the write lift are resolver policy, not claimed NT law.

use std::fmt;

/// Longest accepted request, in chars.
pub const MAX_INPUT_CHARS: usize = 1024;
/// Most relative components below a class root.
pub const MAX_REL_DEPTH: usize = 16;
/// Longest single component, in chars.
pub const MAX_COMPONENT_CHARS: usize = 255;

// ----------------------------------------------------------------- class
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SaveClass {
    Hkcu,
    HkcuClasses,
    Roaming,
    Local,
    LocalLow,
    ProfileRoot,
    ProgramData,
}
impl SaveClass {
    /// Profile-bound classes carry the bound SID; ProgramData does not.
    pub fn is_profile(self) -> bool { self != SaveClass::ProgramData }
    pub fn is_registry(self) -> bool {
        matches!(self, SaveClass::Hkcu | SaveClass::HkcuClasses)
    }
    pub fn truth(self) -> TruthSource {
        match self {
            SaveClass::Hkcu => TruthSource::NtUserDat,
            SaveClass::HkcuClasses => TruthSource::UsrClassDat,
            SaveClass::ProgramData => TruthSource::ProgramDataTree,
            _ => TruthSource::ProfileTree,
        }
    }
}
impl fmt::Display for SaveClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SaveClass::Hkcu => "HKCU",
            SaveClass::HkcuClasses => "HKCU-classes",
            SaveClass::Roaming => "AppData-Roaming",
            SaveClass::Local => "AppData-Local",
            SaveClass::LocalLow => "AppData-LocalLow",
            SaveClass::ProfileRoot => "profile-root",
            SaveClass::ProgramData => "ProgramData",
        })
    }
}

/// Who owns the truth behind a class. Note the absence of any
/// `user.reg` variant: an artifact cannot be named as a truth owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TruthSource { NtUserDat, UsrClassDat, ProfileTree, ProgramDataTree }
impl TruthSource {
    pub fn name(self) -> &'static str {
        match self {
            TruthSource::NtUserDat => "NTUSER.DAT",
            TruthSource::UsrClassDat => "UsrClass.dat",
            TruthSource::ProfileTree => "profile-tree",
            TruthSource::ProgramDataTree => "ProgramData-tree",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Intent { Read, Write }

// ------------------------------------------------------------------- SID
/// A validated domain-account SID, canonical uppercase `S-1-5-21-...`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sid(String);
impl Sid {
    pub fn parse(text: &str) -> Result<Sid, Issue> {
        let bad = || Issue::BadSid(text.to_string());
        let parts: Vec<&str> = text.split('-').collect();
        // S, revision, authority, then >= 5 sub-authorities (21,a,b,c,RID).
        if parts.len() < 8 || !parts[0].eq_ignore_ascii_case("S") {
            // Name system SIDs distinctly even though they are short.
            if is_system_sid_text(text) { return Err(Issue::SystemSid(text.to_string())); }
            return Err(bad());
        }
        let mut nums: Vec<u64> = Vec::new();
        for p in &parts[1..] {
            if p.is_empty() || (p.len() > 1 && p.starts_with('0')) {
                return Err(bad());
            }
            nums.push(p.parse::<u64>().map_err(|_| bad())?);
        }
        if nums[0] != 1 || nums[1] != 5 || nums[2] != 21 {
            if is_system_sid_text(text) { return Err(Issue::SystemSid(text.to_string())); }
            return Err(bad());
        }
        if nums[2..].iter().any(|n| *n > u32::MAX as u64) { return Err(bad()); }
        let rid = *nums.last().unwrap();
        if rid < 500 { return Err(bad()); } // well-known/system RIDs
        let canon = format!("S-{}", nums.iter().map(u64::to_string)
            .collect::<Vec<_>>().join("-"));
        Ok(Sid(canon))
    }
    pub fn as_str(&self) -> &str { &self.0 }
    pub fn rid(&self) -> u32 {
        self.0.rsplit('-').next().unwrap().parse().unwrap()
    }
}
impl fmt::Display for Sid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(&self.0) }
}
fn is_system_sid_text(text: &str) -> bool {
    let t = text.to_ascii_uppercase();
    matches!(t.as_str(),
        "S-1-5-18" | "S-1-5-19" | "S-1-5-20" | "S-1-5-32-544" | "S-1-1-0")
        || t.starts_with("S-1-5-32-")
}

// --------------------------------------------------------------- binding
/// One profile: its SID plus its `C:\Users\<leaf>` directory name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileBinding { sid: Sid, leaf: String }
impl ProfileBinding {
    pub fn new(sid: &str, leaf: &str) -> Result<ProfileBinding, Issue> {
        let sid = Sid::parse(sid)?;
        check_leaf(leaf)?;
        Ok(ProfileBinding { sid, leaf: leaf.to_string() })
    }
    pub fn sid(&self) -> &Sid { &self.sid }
    pub fn leaf(&self) -> &str { &self.leaf }
    pub fn profile_dir(&self) -> String { format!(r"C:\Users\{}", self.leaf) }
}
fn check_leaf(leaf: &str) -> Result<(), Issue> {
    const NOT_A_USER: [&str; 8] = ["public", "default", "default user",
        "all users", "systemprofile", "localservice", "networkservice",
        "defaultuser0"];
    if leaf.is_empty() || leaf.contains(['\\', '/', '%', ':'])
        || NOT_A_USER.iter().any(|n| leaf.eq_ignore_ascii_case(n)) {
        return Err(Issue::BadLeaf(leaf.to_string()));
    }
    check_component(leaf, false).map_err(|_| Issue::BadLeaf(leaf.to_string()))
}

// -------------------------------------------------------------- evidence
/// Hive evidence the caller actually verified. `*_owner` is `Some`
/// only when that real hive file exists and belongs to that SID.
/// The `*_reg_present` flags record prefix artifacts seen alongside;
/// they can never satisfy a truth requirement on their own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Evidence {
    pub ntuser_owner: Option<Sid>,
    pub usrclass_owner: Option<Sid>,
    pub user_reg_present: bool,
    pub userclass_reg_present: bool,
}
impl Evidence {
    pub fn none() -> Evidence { Evidence::default() }
    pub fn ntuser(owner: Sid) -> Evidence {
        Evidence { ntuser_owner: Some(owner), ..Evidence::default() }
    }
    /// Only a prefix artifact, no real hive: the refusal case.
    pub fn user_reg_only() -> Evidence {
        Evidence { user_reg_present: true, ..Evidence::default() }
    }
    pub fn with_user_reg_artifact(mut self) -> Evidence {
        self.user_reg_present = true; self
    }
}

/// What a hive-ish file name is. Artifacts classify as artifacts, so
/// code that asks "may this be truth?" gets a refusal, not a fallback.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HiveKind { NtUserDat, UsrClassDat, UserRegArtifact, UserClassRegArtifact, Other }
pub fn classify_hive_file(name: &str) -> HiveKind {
    let base = name.rsplit(['\\', '/']).next().unwrap_or(name);
    if base.eq_ignore_ascii_case("NTUSER.DAT") { HiveKind::NtUserDat }
    else if base.eq_ignore_ascii_case("UsrClass.dat") { HiveKind::UsrClassDat }
    else if base.eq_ignore_ascii_case("user.reg") { HiveKind::UserRegArtifact }
    else if base.eq_ignore_ascii_case("userclass.reg") { HiveKind::UserClassRegArtifact }
    else { HiveKind::Other }
}
impl HiveKind {
    pub fn truth_source(self) -> Result<TruthSource, Issue> {
        match self {
            HiveKind::NtUserDat => Ok(TruthSource::NtUserDat),
            HiveKind::UsrClassDat => Ok(TruthSource::UsrClassDat),
            HiveKind::UserRegArtifact =>
                Err(Issue::ArtifactRefused("user.reg".to_string())),
            HiveKind::UserClassRegArtifact =>
                Err(Issue::ArtifactRefused("userclass.reg".to_string())),
            HiveKind::Other => Err(Issue::NotAHive),
        }
    }
}

// ---------------------------------------------------------------- policy
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Policy {
    /// Lift required to write machine-shared ProgramData saves.
    pub allow_programdata_write: bool,
}

// ----------------------------------------------------------------- issue
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Issue {
    Empty,
    TooLong { len: usize, max: usize },
    BadSid(String),
    SystemSid(String),
    BadLeaf(String),
    UnknownRoot(String),
    UnknownEnvVar(String),
    AmbiguousAppData,
    AmbiguousClasses,          // HKCR merged view
    MachineHiveNotProfile,     // HKLM is not a profile save
    CrossProfile(String),      // another user's / shared profile dir
    SidMismatch { expected: String, found: String },
    TooShallow(SaveClass),     // bare class root names no save
    TooDeep { depth: usize, max: usize },
    Traversal(String),
    BadComponent(String),
    ReservedName(String),
    NtUserDatMissing,
    UsrClassDatMissing,
    /// Only a prefix artifact (`user.reg`/`userclass.reg`) was offered
    /// where real hive truth is required. Never a fallback.
    ArtifactRefused(String),
    NotAHive,
    NotFilesystemClass(SaveClass),
    ProgramDataWriteNotLifted,
}
impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Issue::Empty => write!(f, "empty path"),
            Issue::TooLong { len, max } => write!(f, "path {len} chars > {max}"),
            Issue::BadSid(s) => write!(f, "bad SID {s:?}"),
            Issue::SystemSid(s) => write!(f, "system SID {s:?} is not a profile"),
            Issue::BadLeaf(s) => write!(f, "bad profile leaf {s:?}"),
            Issue::UnknownRoot(s) => write!(f, "unknown root {s:?}"),
            Issue::UnknownEnvVar(s) => write!(f, "unknown env var %{s}%"),
            Issue::AmbiguousAppData =>
                write!(f, "AppData without Roaming/Local/LocalLow is ambiguous"),
            Issue::AmbiguousClasses => write!(f, "HKCR merged classes are ambiguous"),
            Issue::MachineHiveNotProfile => write!(f, "HKLM is not a profile save"),
            Issue::CrossProfile(s) => write!(f, "path is in another profile: {s:?}"),
            Issue::SidMismatch { expected, found } =>
                write!(f, "SID mismatch: bound {expected}, path {found}"),
            Issue::TooShallow(c) => write!(f, "bare {c} root names no save location"),
            Issue::TooDeep { depth, max } => write!(f, "depth {depth} > {max}"),
            Issue::Traversal(s) => write!(f, "traversal component {s:?}"),
            Issue::BadComponent(s) => write!(f, "bad component {s:?}"),
            Issue::ReservedName(s) => write!(f, "reserved name {s:?}"),
            Issue::NtUserDatMissing => write!(f, "NTUSER.DAT truth not present"),
            Issue::UsrClassDatMissing => write!(f, "UsrClass.dat truth not present"),
            Issue::ArtifactRefused(s) =>
                write!(f, "{s} is a prefix artifact, not hive truth; refused"),
            Issue::NotAHive => write!(f, "not a profile hive file"),
            Issue::NotFilesystemClass(c) => write!(f, "{c} is not a filesystem class"),
            Issue::ProgramDataWriteNotLifted =>
                write!(f, "ProgramData write needs an explicit policy lift"),
        }
    }
}
impl std::error::Error for Issue {}

// -------------------------------------------------------------- resolved
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub class: SaveClass,
    /// Canonical spelling: known prefixes normalized, relative case kept.
    pub canonical: String,
    pub relative: Vec<String>,
    /// Bound SID for profile classes; `None` for machine-shared.
    pub sid: Option<Sid>,
    pub truth: TruthSource,
    /// A `user.reg` artifact was present and ignored (never consulted).
    pub user_reg_artifact_ignored: bool,
}

// ------------------------------------------------------------- internals
fn ci(a: &str, b: &str) -> bool { a.eq_ignore_ascii_case(b) }
fn starts_ci(comps: &[&str], prefix: &[&str]) -> bool {
    comps.len() >= prefix.len()
        && comps.iter().zip(prefix).all(|(a, b)| ci(a, b))
}

fn check_component(c: &str, registry: bool) -> Result<(), Issue> {
    if c == "." || c == ".." { return Err(Issue::Traversal(c.to_string())); }
    if c.is_empty() || c.chars().count() > MAX_COMPONENT_CHARS
        || c.ends_with('.') || c.ends_with(' ')
        || c.chars().any(|ch| (ch as u32) < 0x20 || ch == '\u{7f}')
    {
        return Err(Issue::BadComponent(c.to_string()));
    }
    if !registry {
        // Filesystem names: no ADS colon, wildcards, or shell metachars.
        if c.chars().any(|ch| matches!(ch, ':' | '*' | '?' | '"' | '<' | '>' | '|')) {
            return Err(Issue::BadComponent(c.to_string()));
        }
        let stem = c.split('.').next().unwrap_or(c).to_ascii_uppercase();
        let reserved = matches!(stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL")
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem[3..].chars().all(|d| ('1'..='9').contains(&d)));
        if reserved { return Err(Issue::ReservedName(c.to_string())); }
    }
    Ok(())
}
fn check_relative(rel: &[String], registry: bool) -> Result<(), Issue> {
    if rel.len() > MAX_REL_DEPTH {
        return Err(Issue::TooDeep { depth: rel.len(), max: MAX_REL_DEPTH });
    }
    for c in rel { check_component(c, registry)?; }
    Ok(())
}

/// Split a profile-root-relative path into its real class: an
/// `AppData\<kind>\...` prefix reclassifies, bare `AppData` refuses.
fn classify_profile_rel(rel: Vec<String>) -> Result<(SaveClass, Vec<String>), Issue> {
    if !rel.is_empty() && ci(&rel[0], "AppData") {
        if rel.len() < 2 { return Err(Issue::AmbiguousAppData); }
        let class = if ci(&rel[1], "Roaming") { SaveClass::Roaming }
            else if ci(&rel[1], "Local") { SaveClass::Local }
            else if ci(&rel[1], "LocalLow") { SaveClass::LocalLow }
            else { return Err(Issue::AmbiguousAppData) };
        return Ok((class, rel[2..].to_vec()));
    }
    Ok((SaveClass::ProfileRoot, rel))
}

/// HKCU-relative: `Software\Classes\...` is the classes hive.
fn classify_hkcu_rel(rel: Vec<String>) -> (SaveClass, Vec<String>) {
    if starts_ci(&rel.iter().map(String::as_str).collect::<Vec<_>>(),
                 &["Software", "Classes"]) {
        (SaveClass::HkcuClasses, rel[2..].to_vec())
    } else {
        (SaveClass::Hkcu, rel)
    }
}

fn canonical(binding: &ProfileBinding, class: SaveClass, rel: &[String]) -> String {
    let tail = rel.join("\\");
    match class {
        SaveClass::Hkcu => format!(r"HKCU\{tail}"),
        SaveClass::HkcuClasses => format!(r"HKCU\Software\Classes\{tail}"),
        SaveClass::Roaming =>
            format!(r"C:\Users\{}\AppData\Roaming\{tail}", binding.leaf),
        SaveClass::Local =>
            format!(r"C:\Users\{}\AppData\Local\{tail}", binding.leaf),
        SaveClass::LocalLow =>
            format!(r"C:\Users\{}\AppData\LocalLow\{tail}", binding.leaf),
        SaveClass::ProfileRoot => format!(r"C:\Users\{}\{tail}", binding.leaf),
        SaveClass::ProgramData => format!(r"C:\ProgramData\{tail}"),
    }
}

/// Parse + classify only; truth/policy gates live in [`resolve`].
fn classify(binding: &ProfileBinding, input: &str)
    -> Result<(SaveClass, Vec<String>), Issue>
{
    let text = input.trim();
    if text.is_empty() { return Err(Issue::Empty); }
    if text.chars().count() > MAX_INPUT_CHARS {
        return Err(Issue::TooLong { len: text.chars().count(), max: MAX_INPUT_CHARS });
    }
    let norm = text.replace('/', "\\");
    if norm.starts_with("\\\\") || norm.starts_with("\\??\\") {
        return Err(Issue::UnknownRoot(text.to_string())); // UNC / NT path
    }
    let comps: Vec<&str> = norm.split('\\').collect();
    if comps.iter().any(|c| c.is_empty()) && !norm.starts_with('\\') {
        return Err(Issue::BadComponent(text.to_string()));
    }
    let owned = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let root = comps[0];

    // Registry spellings.
    if ci(root, "HKCU") || ci(root, "HKEY_CURRENT_USER") {
        return Ok(classify_hkcu_rel(owned(&comps[1..])));
    }
    if ci(root, "HKCR") || ci(root, "HKEY_CLASSES_ROOT") {
        return Err(Issue::AmbiguousClasses);
    }
    if ci(root, "HKLM") || ci(root, "HKEY_LOCAL_MACHINE") {
        return Err(Issue::MachineHiveNotProfile);
    }
    let user_root: Option<usize> = // index of the SID component
        if ci(root, "HKU") || ci(root, "HKEY_USERS") { Some(1) }
        else if norm.starts_with('\\')
            && starts_ci(&comps[1..], &["Registry", "User"]) { Some(3) }
        else { None };
    if let Some(at) = user_root {
        let spelled = comps.get(at).copied().unwrap_or("");
        if ci(spelled, ".DEFAULT") {
            return Err(Issue::SystemSid(spelled.to_string()));
        }
        let (sid_text, classes) = match spelled.rsplit_once('_') {
            Some((s, suffix)) if ci(suffix, "Classes") => (s, true),
            _ => (spelled, false),
        };
        let sid = Sid::parse(sid_text)?;
        if sid != binding.sid {
            return Err(Issue::SidMismatch {
                expected: binding.sid.to_string(), found: sid.to_string() });
        }
        let rel = owned(&comps[at + 1..]);
        return Ok(if classes { (SaveClass::HkcuClasses, rel) }
                  else { classify_hkcu_rel(rel) });
    }
    if norm.starts_with('\\') {
        return Err(Issue::UnknownRoot(text.to_string()));
    }

    // Environment-variable spellings; only known vars, no nesting.
    if root.starts_with('%') {
        if !root.ends_with('%') || root.len() < 3 {
            return Err(Issue::UnknownEnvVar(root.trim_matches('%').to_string()));
        }
        let var = &root[1..root.len() - 1];
        if var.contains('%') {
            return Err(Issue::UnknownEnvVar(var.to_string()));
        }
        let rel = owned(&comps[1..]);
        return match var.to_ascii_uppercase().as_str() {
            "APPDATA" => Ok((SaveClass::Roaming, rel)),
            "LOCALAPPDATA" => Ok((SaveClass::Local, rel)),
            "USERPROFILE" => classify_profile_rel(rel),
            "PROGRAMDATA" | "ALLUSERSPROFILE" => Ok((SaveClass::ProgramData, rel)),
            _ => Err(Issue::UnknownEnvVar(var.to_string())),
        };
    }

    // Absolute filesystem spellings, system drive only.
    if root.len() == 2 && root.ends_with(':') {
        if !ci(root, "C:") {
            return Err(Issue::UnknownRoot(root.to_string()));
        }
        if starts_ci(&comps[1..], &["ProgramData"]) {
            return Ok((SaveClass::ProgramData, owned(&comps[2..])));
        }
        if starts_ci(&comps[1..], &["Users"]) {
            let leaf = comps.get(2).copied().unwrap_or("");
            if !ci(leaf, &binding.leaf) {
                return Err(Issue::CrossProfile(leaf.to_string()));
            }
            return classify_profile_rel(owned(&comps[3..]));
        }
        return Err(Issue::UnknownRoot(text.to_string()));
    }

    // Bare AppData is recognized but ambiguous; anything else relative
    // has no implicit base and is refused rather than guessed.
    if ci(root, "AppData") { return Err(Issue::AmbiguousAppData); }
    Err(Issue::UnknownRoot(root.to_string()))
}

/// Resolve one requested save location against a bound profile.
/// Fixed check order: parse/classify, SID/profile match (inside
/// classification), component safety, truth evidence, policy.
pub fn resolve(
    binding: &ProfileBinding,
    input: &str,
    intent: Intent,
    evidence: &Evidence,
    policy: &Policy,
) -> Result<Resolved, Issue> {
    let (class, relative) = classify(binding, input)?;
    if relative.is_empty() { return Err(Issue::TooShallow(class)); }
    check_relative(&relative, class.is_registry())?;

    // Truth gate: registry classes need their real hive, owned by the
    // bound SID. An artifact alone is refused by name, never used.
    match class {
        SaveClass::Hkcu => match &evidence.ntuser_owner {
            Some(owner) if *owner == binding.sid => {}
            Some(owner) => return Err(Issue::SidMismatch {
                expected: binding.sid.to_string(), found: owner.to_string() }),
            None if evidence.user_reg_present =>
                return Err(Issue::ArtifactRefused("user.reg".to_string())),
            None => return Err(Issue::NtUserDatMissing),
        },
        SaveClass::HkcuClasses => match &evidence.usrclass_owner {
            Some(owner) if *owner == binding.sid => {}
            Some(owner) => return Err(Issue::SidMismatch {
                expected: binding.sid.to_string(), found: owner.to_string() }),
            None if evidence.userclass_reg_present =>
                return Err(Issue::ArtifactRefused("userclass.reg".to_string())),
            None => return Err(Issue::UsrClassDatMissing),
        },
        _ => {}
    }
    if class == SaveClass::ProgramData
        && intent == Intent::Write
        && !policy.allow_programdata_write
    {
        return Err(Issue::ProgramDataWriteNotLifted);
    }
    Ok(Resolved {
        class,
        canonical: canonical(binding, class, &relative),
        relative,
        sid: if class.is_profile() { Some(binding.sid.clone()) } else { None },
        truth: class.truth(),
        user_reg_artifact_ignored: evidence.user_reg_present,
    })
}

/// Build a filesystem save path from parts (`<class>\<app>\<file>`,
/// app may itself be nested) through the same gates as [`resolve`].
pub fn resolve_save(
    binding: &ProfileBinding,
    class: SaveClass,
    app: &str,
    file: &str,
    intent: Intent,
    evidence: &Evidence,
    policy: &Policy,
) -> Result<Resolved, Issue> {
    let prefix = match class {
        SaveClass::Roaming => "%APPDATA%",
        SaveClass::Local => "%LOCALAPPDATA%",
        SaveClass::LocalLow => r"%USERPROFILE%\AppData\LocalLow",
        SaveClass::ProfileRoot => "%USERPROFILE%",
        SaveClass::ProgramData => "%ProgramData%",
        registry => return Err(Issue::NotFilesystemClass(registry)),
    };
    if app.trim().is_empty() || file.trim().is_empty() {
        return Err(Issue::Empty);
    }
    resolve(binding, &format!(r"{prefix}\{app}\{file}"), intent, evidence, policy)
}

#[cfg(test)]
mod tests {
    use super::*;
    const CYCLES: usize = 5;
    const SID: &str = "S-1-5-21-100-200-300-1000";
    const OTHER: &str = "S-1-5-21-100-200-300-1001";
    fn bound() -> ProfileBinding { ProfileBinding::new(SID, "mikal").unwrap() }
    fn ev() -> Evidence {
        Evidence { ntuser_owner: Some(Sid::parse(SID).unwrap()),
                   usrclass_owner: Some(Sid::parse(SID).unwrap()),
                   ..Evidence::default() }
    }
    fn ok(input: &str) -> Resolved {
        resolve(&bound(), input, Intent::Read, &ev(), &Policy::default()).unwrap()
    }
    fn err(input: &str) -> Issue {
        resolve(&bound(), input, Intent::Read, &ev(), &Policy::default()).unwrap_err()
    }

    #[test] fn sid_validation() {
        for _ in 0..CYCLES {
            let sid = Sid::parse("s-1-5-21-0-0-0-1000").unwrap();
            assert_eq!(sid.as_str(), "S-1-5-21-0-0-0-1000");
            assert_eq!(sid.rid(), 1000);
            assert_eq!(Sid::parse(SID).unwrap().rid(), 1000);
            for bad in ["S-1-5-21-1-2-3-499", "S-1-5-21-01-2-3-1000",
                        "S-1-5-21-1-2-1000", "S-2-5-21-1-2-3-1000",
                        "S-1-5-22-1-2-3-1000", "mikal", ""] {
                assert!(matches!(Sid::parse(bad), Err(Issue::BadSid(_))), "{bad}");
            }
            for sys in ["S-1-5-18", "S-1-5-19", "S-1-5-20", "S-1-5-32-544"] {
                assert!(matches!(Sid::parse(sys), Err(Issue::SystemSid(_))), "{sys}");
            }
        }
    }
    #[test] fn binding_leaf_rules() {
        for _ in 0..CYCLES {
            assert_eq!(bound().profile_dir(), r"C:\Users\mikal");
            for leaf in ["Public", "Default", "All Users", "systemprofile",
                         "..", r"a\b", "CON", "name.", ""] {
                assert!(matches!(ProfileBinding::new(SID, leaf),
                                 Err(Issue::BadLeaf(_))), "{leaf}");
            }
            assert!(ProfileBinding::new("S-1-5-18", "mikal").is_err());
        }
    }
    #[test] fn hkcu_and_classes_resolve() {
        for _ in 0..CYCLES {
            let r = ok(r"HKCU\Software\Game\Settings");
            assert_eq!(r.class, SaveClass::Hkcu);
            assert_eq!(r.canonical, r"HKCU\Software\Game\Settings");
            assert_eq!(r.truth, TruthSource::NtUserDat);
            assert_eq!(r.sid.unwrap().as_str(), SID);
            let c = ok(r"hkey_current_user\software\classes\.sav");
            assert_eq!(c.class, SaveClass::HkcuClasses);
            assert_eq!(c.relative, [".sav"]);
            assert_eq!(c.truth, TruthSource::UsrClassDat);
            assert_eq!(err(r"HKCU"), Issue::TooShallow(SaveClass::Hkcu));
            assert_eq!(err(r"HKCU\Software\Classes"),
                       Issue::TooShallow(SaveClass::HkcuClasses));
        }
    }
    #[test] fn spelled_sid_must_match_binding() {
        for _ in 0..CYCLES {
            assert_eq!(ok(&format!(r"HKU\{SID}\Software\Game")).class, SaveClass::Hkcu);
            assert_eq!(ok(&format!(r"\Registry\User\{SID}\Software\Game")).class,
                       SaveClass::Hkcu);
            let cls = ok(&format!(r"HKU\{SID}_Classes\.sav"));
            assert_eq!(cls.class, SaveClass::HkcuClasses);
            assert!(matches!(err(&format!(r"HKU\{OTHER}\Software\Game")),
                             Issue::SidMismatch { .. }));
            assert!(matches!(err(r"HKU\.DEFAULT\Software\Game"),
                             Issue::SystemSid(_)));
            assert!(matches!(err(r"HKU\S-1-5-18\Software\Game"),
                             Issue::SystemSid(_)));
        }
    }
    #[test] fn ntuser_dat_is_truth_user_reg_is_refused() {
        for _ in 0..CYCLES {
            let b = bound();
            // Artifact only: refused by name, never a fallback.
            assert_eq!(
                resolve(&b, r"HKCU\Software\Game", Intent::Read,
                        &Evidence::user_reg_only(), &Policy::default()),
                Err(Issue::ArtifactRefused("user.reg".to_string())));
            // No evidence at all: missing truth, a distinct refusal.
            assert_eq!(
                resolve(&b, r"HKCU\Software\Game", Intent::Read,
                        &Evidence::none(), &Policy::default()),
                Err(Issue::NtUserDatMissing));
            // Real hive beside the artifact: hive wins, artifact flagged.
            let both = ev().with_user_reg_artifact();
            let r = resolve(&b, r"HKCU\Software\Game", Intent::Write,
                            &both, &Policy::default()).unwrap();
            assert_eq!(r.truth, TruthSource::NtUserDat);
            assert!(r.user_reg_artifact_ignored);
            // Hive owned by someone else does not bind to this profile.
            let alien = Evidence::ntuser(Sid::parse(OTHER).unwrap());
            assert!(matches!(
                resolve(&b, r"HKCU\Software\Game", Intent::Read,
                        &alien, &Policy::default()),
                Err(Issue::SidMismatch { .. })));
            // Classes: userclass.reg alone is likewise refused.
            let art = Evidence { userclass_reg_present: true, ..Evidence::default() };
            assert_eq!(
                resolve(&b, r"HKCU\Software\Classes\.sav", Intent::Read,
                        &art, &Policy::default()),
                Err(Issue::ArtifactRefused("userclass.reg".to_string())));
            assert_eq!(
                resolve(&b, r"HKCU\Software\Classes\.sav", Intent::Read,
                        &Evidence::none(), &Policy::default()),
                Err(Issue::UsrClassDatMissing));
        }
    }
    #[test] fn hive_file_classification() {
        for _ in 0..CYCLES {
            assert_eq!(classify_hive_file(r"C:\Users\mikal\NTUSER.DAT"),
                       HiveKind::NtUserDat);
            assert_eq!(classify_hive_file("usrclass.DAT"), HiveKind::UsrClassDat);
            assert_eq!(classify_hive_file("user.reg"), HiveKind::UserRegArtifact);
            assert_eq!(classify_hive_file("USERCLASS.REG"),
                       HiveKind::UserClassRegArtifact);
            assert_eq!(classify_hive_file("ntuser.dat.LOG1"), HiveKind::Other);
            assert_eq!(HiveKind::NtUserDat.truth_source(),
                       Ok(TruthSource::NtUserDat));
            assert!(HiveKind::UserRegArtifact.truth_source().is_err());
            assert_eq!(HiveKind::Other.truth_source(), Err(Issue::NotAHive));
        }
    }
    #[test] fn appdata_classes_all_spellings() {
        for _ in 0..CYCLES {
            let r = ok(r"%APPDATA%\Game\save.dat");
            assert_eq!(r.class, SaveClass::Roaming);
            assert_eq!(r.canonical, r"C:\Users\mikal\AppData\Roaming\Game\save.dat");
            assert_eq!(r.truth, TruthSource::ProfileTree);
            assert_eq!(ok(r"%LOCALAPPDATA%/Game/save.dat").class, SaveClass::Local);
            assert_eq!(ok(r"C:\Users\mikal\AppData\LocalLow\Game\s.dat").class,
                       SaveClass::LocalLow);
            assert_eq!(ok(r"%USERPROFILE%\AppData\Roaming\Game\s.dat").class,
                       SaveClass::Roaming);
            assert_eq!(ok(r"c:\users\MIKAL\Documents\s.dat").canonical,
                       r"C:\Users\mikal\Documents\s.dat");
            assert_eq!(ok(r"%USERPROFILE%\Saved Games\s.dat").class,
                       SaveClass::ProfileRoot);
            // Filesystem classes need no hive evidence at all.
            assert!(resolve(&bound(), r"%APPDATA%\Game\s.dat", Intent::Write,
                            &Evidence::user_reg_only(), &Policy::default()).is_ok());
        }
    }
    #[test] fn ambiguous_and_relative_refused() {
        for _ in 0..CYCLES {
            assert_eq!(err(r"AppData\Roaming\Game\s.dat"), Issue::AmbiguousAppData);
            assert_eq!(err(r"%USERPROFILE%\AppData\Game\s.dat"),
                       Issue::AmbiguousAppData);
            assert_eq!(err(r"%USERPROFILE%\AppData"), Issue::AmbiguousAppData);
            assert!(matches!(err(r"Game\save.dat"), Issue::UnknownRoot(_)));
            assert!(matches!(err(r"%SAVEDGAMES%\s.dat"), Issue::UnknownEnvVar(_)));
            assert!(matches!(err(r"%APPDATA"), Issue::UnknownEnvVar(_)));
            assert_eq!(err(r"%APPDATA%"), Issue::TooShallow(SaveClass::Roaming));
            assert_eq!(err(""), Issue::Empty);
        }
    }
    #[test] fn programdata_is_machine_shared_and_gated() {
        for _ in 0..CYCLES {
            let r = ok(r"%ProgramData%\Game\shared.dat");
            assert_eq!(r.class, SaveClass::ProgramData);
            assert_eq!(r.canonical, r"C:\ProgramData\Game\shared.dat");
            assert_eq!(r.sid, None);
            assert_eq!(r.truth, TruthSource::ProgramDataTree);
            assert_eq!(ok(r"%ALLUSERSPROFILE%\Game\s.dat").class,
                       SaveClass::ProgramData);
            assert_eq!(ok(r"C:\ProgramData\Game\s.dat").class, SaveClass::ProgramData);
            let b = bound();
            assert_eq!(
                resolve(&b, r"%ProgramData%\Game\s.dat", Intent::Write,
                        &ev(), &Policy::default()),
                Err(Issue::ProgramDataWriteNotLifted));
            let lifted = Policy { allow_programdata_write: true };
            assert!(resolve(&b, r"%ProgramData%\Game\s.dat", Intent::Write,
                            &ev(), &lifted).is_ok());
        }
    }
    #[test] fn cross_profile_and_machine_roots_refused() {
        for _ in 0..CYCLES {
            for input in [r"C:\Users\other\AppData\Roaming\Game\s.dat",
                          r"C:\Users\Public\Game\s.dat",
                          r"C:\Users\Default\Game\s.dat",
                          r"C:\Windows\System32\config\systemprofile\s.dat"] {
                assert!(matches!(err(input),
                    Issue::CrossProfile(_) | Issue::UnknownRoot(_)), "{input}");
            }
            assert_eq!(err(r"HKLM\Software\Game"), Issue::MachineHiveNotProfile);
            assert_eq!(err(r"HKCR\.sav"), Issue::AmbiguousClasses);
            assert!(matches!(err(r"\\server\share\s.dat"), Issue::UnknownRoot(_)));
            assert!(matches!(err(r"D:\Users\mikal\s.dat"), Issue::UnknownRoot(_)));
            assert!(matches!(err(r"C:Users\mikal\s.dat"), Issue::UnknownRoot(_)));
        }
    }
    #[test] fn component_safety() {
        for _ in 0..CYCLES {
            assert!(matches!(err(r"%APPDATA%\Game\..\secret.dat"),
                             Issue::Traversal(_)));
            assert!(matches!(err(r"%APPDATA%\.\s.dat"), Issue::Traversal(_)));
            assert!(matches!(err(r"%APPDATA%\Game\s.dat:ads"),
                             Issue::BadComponent(_)));
            assert!(matches!(err(r"%APPDATA%\Game\*.dat"),
                             Issue::BadComponent(_)));
            assert!(matches!(err(r"%APPDATA%\Game\s.dat \more"),
                             Issue::BadComponent(_)));
            assert!(matches!(err(r"%APPDATA%\CON\s.dat"), Issue::ReservedName(_)));
            assert!(matches!(err(r"%APPDATA%\Game\aux.txt"), Issue::ReservedName(_)));
            assert!(matches!(err(r"%APPDATA%\Game\com1"), Issue::ReservedName(_)));
            assert!(ok(r"%APPDATA%\Game\console.dat").relative.len() == 2);
            assert!(matches!(err(r"%APPDATA%\\Game\\s.dat"), Issue::BadComponent(_)));
            let deep = format!(r"%APPDATA%\{}", vec!["d"; MAX_REL_DEPTH + 1].join("\\"));
            assert!(matches!(err(&deep), Issue::TooDeep { .. }));
            let long = format!(r"%APPDATA%\{}", "x".repeat(MAX_INPUT_CHARS));
            assert!(matches!(err(&long), Issue::TooLong { .. }));
            // Registry components may carry dots/colons file names may not.
            assert!(ok(r"HKCU\Software\Game\v1.2:beta").relative.len() == 3);
        }
    }
    #[test] fn resolve_save_builder() {
        for _ in 0..CYCLES {
            let b = bound();
            let r = resolve_save(&b, SaveClass::Roaming, r"Studio\Game",
                                 "slot1.sav", Intent::Write, &ev(),
                                 &Policy::default()).unwrap();
            assert_eq!(r.canonical,
                       r"C:\Users\mikal\AppData\Roaming\Studio\Game\slot1.sav");
            let low = resolve_save(&b, SaveClass::LocalLow, "Game", "s.dat",
                                   Intent::Read, &ev(), &Policy::default()).unwrap();
            assert_eq!(low.class, SaveClass::LocalLow);
            assert_eq!(
                resolve_save(&b, SaveClass::Hkcu, "Game", "s.dat",
                             Intent::Read, &ev(), &Policy::default()),
                Err(Issue::NotFilesystemClass(SaveClass::Hkcu)));
            assert!(matches!(
                resolve_save(&b, SaveClass::Local, "..", "s.dat",
                             Intent::Write, &ev(), &Policy::default()),
                Err(Issue::Traversal(_))));
            assert_eq!(
                resolve_save(&b, SaveClass::ProgramData, "Game", "s.dat",
                             Intent::Write, &ev(), &Policy::default()),
                Err(Issue::ProgramDataWriteNotLifted));
            assert!(matches!(
                resolve_save(&b, SaveClass::Roaming, "", "s.dat",
                             Intent::Read, &ev(), &Policy::default()),
                Err(Issue::Empty)));
        }
    }
    #[test] fn deterministic_across_cycles() {
        let inputs = [r"HKCU\Software\Game", r"%APPDATA%\Game\s.dat",
                      r"%ProgramData%\Game\s.dat", r"HKU\S-1-5-21-100-200-300-1000\Software\Game"];
        let first: Vec<Resolved> = inputs.iter().map(|i| ok(i)).collect();
        for _ in 0..CYCLES {
            let again: Vec<Resolved> = inputs.iter().map(|i| ok(i)).collect();
            assert_eq!(again, first);
        }
    }
}
