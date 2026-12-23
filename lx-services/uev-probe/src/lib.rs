//! uev-probe: genuine-binary import probe for UE-V against the NK ledger.
//!
//! Membrane/container only. This reads PE bytes and ledger text; it never
//! executes the probed binary, loads no driver, and proves nothing about
//! runtime behaviour. It turns "which NK exports does UE-V need?" into a
//! per-DLL resolved/unresolved checklist before Mikal supplies binaries.
//!
//! Sources of truth, parsed as-is (donor read-only):
//! - `ledger/<arch>.json` `fixtures[].imports[]` — the only place NK export
//!   *states* (implemented/partial/traps/missing/library) are recorded.
//!   A name absent from every fixture import is UNKNOWN, not proven missing:
//!   the ledger only records names some fixture actually imported.
//! - `ledger/ntoskrnl.<arch>.txt` — what Microsoft's ntoskrnl exports
//!   (ordinal -> name). Used only to name ordinal imports and to label
//!   unknowns; presence there is NOT NK implementation.
//! `corpus.<arch>.txt` is deliberately not an export surface (it lists what
//! corpus binaries import), so it is not used for resolution.
//!
//! Fail-closed: malformed PE, malformed ledger, unmapped RVA, unterminated
//! string, or absurd counts are errors, never partial "resolved" output.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------- errors

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeError(pub String);

impl fmt::Display for ProbeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl std::error::Error for ProbeError {}

pub type Result<T> = std::result::Result<T, ProbeError>;

fn err<T>(msg: impl Into<String>) -> Result<T> {
    Err(ProbeError(msg.into()))
}

// ---------------------------------------------------------------- PE parse

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportKind {
    Name { name: String, hint: u16 },
    Ordinal(u16),
}

impl ImportKind {
    pub fn label(&self) -> String {
        match self {
            ImportKind::Name { name, .. } => name.clone(),
            ImportKind::Ordinal(o) => format!("#{o}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DllImports {
    pub dll: String,
    pub delay_load: bool,
    pub imports: Vec<ImportKind>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeImports {
    pub machine: u16,
    pub pe32_plus: bool,
    pub dlls: Vec<DllImports>,
}

impl PeImports {
    pub fn total_imports(&self) -> usize {
        self.dlls.iter().map(|d| d.imports.len()).sum()
    }
}

struct Section {
    virtual_size: u32,
    virtual_address: u32,
    raw_size: u32,
    raw_ptr: u32,
}

struct Pe<'a> {
    data: &'a [u8],
    sections: Vec<Section>,
    size_of_headers: u32,
}

impl<'a> Pe<'a> {
    fn u16_at(&self, off: usize) -> Result<u16> {
        let b = self
            .data
            .get(off..off + 2)
            .ok_or_else(|| ProbeError(format!("truncated: u16 at {off:#x}")))?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32_at(&self, off: usize) -> Result<u32> {
        let b = self
            .data
            .get(off..off + 4)
            .ok_or_else(|| ProbeError(format!("truncated: u32 at {off:#x}")))?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64_at(&self, off: usize) -> Result<u64> {
        let b = self
            .data
            .get(off..off + 8)
            .ok_or_else(|| ProbeError(format!("truncated: u64 at {off:#x}")))?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(u64::from_le_bytes(a))
    }

    /// RVA -> file offset. Header RVAs map identity; section RVAs must land
    /// inside the section's raw data (virtual-only tail is not in the file).
    fn rva_to_off(&self, rva: u32) -> Result<usize> {
        if rva < self.size_of_headers {
            if (rva as usize) < self.data.len() {
                return Ok(rva as usize);
            }
            return err(format!("RVA {rva:#x} in headers past EOF"));
        }
        for s in &self.sections {
            let span = s.virtual_size.max(s.raw_size);
            if rva >= s.virtual_address && (rva as u64) < s.virtual_address as u64 + span as u64 {
                let delta = rva - s.virtual_address;
                if delta >= s.raw_size {
                    return err(format!(
                        "RVA {rva:#x} in virtual-only tail of section (no raw bytes)"
                    ));
                }
                let off = s.raw_ptr as usize + delta as usize;
                if off >= self.data.len() {
                    return err(format!("RVA {rva:#x} maps past EOF"));
                }
                return Ok(off);
            }
        }
        err(format!("RVA {rva:#x} not mapped by any section"))
    }

    fn cstring_at_rva(&self, rva: u32, cap: usize, what: &str) -> Result<String> {
        let off = self.rva_to_off(rva)?;
        let slice = &self.data[off..];
        let end = slice
            .iter()
            .take(cap + 1)
            .position(|&c| c == 0)
            .ok_or_else(|| ProbeError(format!("unterminated {what} at RVA {rva:#x}")))?;
        let bytes = &slice[..end];
        if bytes.is_empty() {
            return err(format!("empty {what} at RVA {rva:#x}"));
        }
        if !bytes.iter().all(|&c| (0x20..0x7f).contains(&c)) {
            return err(format!("non-printable {what} at RVA {rva:#x}"));
        }
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }
}

const MAX_SECTIONS: u16 = 96;
const MAX_DESCRIPTORS: usize = 1024;
const MAX_IMPORTS_PER_DLL: usize = 65_536;

/// Parse the import directory (and delay-load directory, labelled) of a
/// PE32 or PE32+ image. Fail-closed on any malformation.
pub fn parse_pe_imports(data: &[u8]) -> Result<PeImports> {
    if data.len() < 0x40 {
        return err("malformed PE: shorter than DOS header");
    }
    let mut pe = Pe {
        data,
        sections: Vec::new(),
        size_of_headers: 0,
    };
    if pe.u16_at(0)? != 0x5a4d {
        return err("malformed PE: missing MZ signature");
    }
    let e_lfanew = pe.u32_at(0x3c)? as usize;
    if e_lfanew
        .checked_add(24)
        .map_or(true, |end| end > data.len())
    {
        return err("malformed PE: e_lfanew past EOF");
    }
    if pe.u32_at(e_lfanew)? != 0x0000_4550 {
        return err("malformed PE: missing PE\\0\\0 signature");
    }
    let coff = e_lfanew + 4;
    let machine = pe.u16_at(coff)?;
    let num_sections = pe.u16_at(coff + 2)?;
    if num_sections > MAX_SECTIONS {
        return err(format!(
            "malformed PE: {num_sections} sections (cap {MAX_SECTIONS})"
        ));
    }
    let opt_size = pe.u16_at(coff + 16)? as usize;
    let opt = coff + 20;
    if opt
        .checked_add(opt_size)
        .map_or(true, |end| end > data.len())
    {
        return err("malformed PE: optional header past EOF");
    }
    if opt_size < 2 {
        return err("malformed PE: no optional header");
    }
    let magic = pe.u16_at(opt)?;
    let pe32_plus = match magic {
        0x20b => true,
        0x10b => false,
        m => return err(format!("malformed PE: bad optional-header magic {m:#x}")),
    };
    // SizeOfHeaders: PE32+ opt+60, PE32 opt+60 (same offset).
    pe.size_of_headers = if opt_size >= 64 {
        pe.u32_at(opt + 60)?
    } else {
        0
    };
    let (num_dirs_off, dirs_off) = if pe32_plus {
        (opt + 108, opt + 112)
    } else {
        (opt + 92, opt + 96)
    };
    if opt_size < (dirs_off - opt) {
        return err("malformed PE: optional header too small for data directories");
    }
    let num_dirs = pe.u32_at(num_dirs_off)?;
    let mut dirs = [(0u32, 0u32); 16];
    for (idx, slot) in dirs.iter_mut().enumerate() {
        if (idx as u32) < num_dirs {
            let at = dirs_off + idx * 8;
            if at + 8 > opt + opt_size {
                return err("malformed PE: data directory past optional header");
            }
            *slot = (pe.u32_at(at)?, pe.u32_at(at + 4)?);
        }
    }
    let dir = |idx: u32| -> (u32, u32) { dirs[idx as usize] };

    let sect_off = opt + opt_size;
    for i in 0..num_sections as usize {
        let at = sect_off + i * 40;
        if at + 40 > data.len() {
            return err("malformed PE: section table past EOF");
        }
        let section = Section {
            virtual_size: pe.u32_at(at + 8)?,
            virtual_address: pe.u32_at(at + 12)?,
            raw_size: pe.u32_at(at + 16)?,
            raw_ptr: pe.u32_at(at + 20)?,
        };
        // Fail closed: a section claiming raw bytes past EOF is truncated
        // (or packed in a way this probe will not guess at).
        if section.raw_size > 0
            && section.raw_ptr as u64 + section.raw_size as u64 > data.len() as u64
        {
            return err("malformed PE: section raw data past EOF (truncated?)");
        }
        pe.sections.push(section);
    }

    let mut dlls = Vec::new();
    // Directory 1 = imports, 13 = delay-load imports.
    for (idx, delay) in [(1u32, false), (13u32, true)] {
        let (rva, _size) = dir(idx);
        if rva == 0 {
            continue;
        }
        parse_descriptors(&pe, rva, delay, pe32_plus, &mut dlls)?;
    }
    Ok(PeImports {
        machine,
        pe32_plus,
        dlls,
    })
}

fn parse_descriptors(
    pe: &Pe,
    dir_rva: u32,
    delay_load: bool,
    pe32_plus: bool,
    out: &mut Vec<DllImports>,
) -> Result<()> {
    // Import descriptor 20 bytes; delay descriptor 32 bytes.
    // Import:  OFT+0, Name+12, FT+16. Delay: attrs+0, Name+4, ..., INT+16, IAT+24.
    let desc_size = if delay_load { 32 } else { 20 };
    let base = pe.rva_to_off(dir_rva)?;
    for i in 0..MAX_DESCRIPTORS {
        let at = base + i * desc_size;
        let fields: Vec<u32> = (0..desc_size / 4)
            .map(|j| pe.u32_at(at + j * 4))
            .collect::<Result<_>>()?;
        if fields.iter().all(|&f| f == 0) {
            return Ok(());
        }
        let (name_rva, thunk_rva) = if delay_load {
            // Delay INT (import name table) at +16; fall back to IAT +24.
            let int = fields[4];
            (fields[1], if int != 0 { int } else { fields[6] })
        } else {
            let oft = fields[0];
            (fields[3], if oft != 0 { oft } else { fields[4] })
        };
        if name_rva == 0 {
            return err(format!(
                "malformed PE: {} descriptor {i} has no DLL name",
                if delay_load { "delay-load" } else { "import" }
            ));
        }
        if thunk_rva == 0 {
            return err(format!("malformed PE: descriptor {i} has no thunk table"));
        }
        let dll = pe.cstring_at_rva(name_rva, 512, "DLL name")?;
        let imports = parse_thunks(pe, thunk_rva, pe32_plus, &dll)?;
        out.push(DllImports {
            dll,
            delay_load,
            imports,
        });
    }
    err(format!(
        "malformed PE: import descriptors exceed cap {MAX_DESCRIPTORS} (no terminator)"
    ))
}

fn parse_thunks(pe: &Pe, thunk_rva: u32, pe32_plus: bool, dll: &str) -> Result<Vec<ImportKind>> {
    let base = pe.rva_to_off(thunk_rva)?;
    let mut imports = Vec::new();
    for i in 0..MAX_IMPORTS_PER_DLL {
        let (value, ordinal_flag): (u64, u64) = if pe32_plus {
            (pe.u64_at(base + i * 8)?, 1u64 << 63)
        } else {
            (pe.u32_at(base + i * 4)? as u64, 1u64 << 31)
        };
        if value == 0 {
            return Ok(imports);
        }
        if value & ordinal_flag != 0 {
            imports.push(ImportKind::Ordinal((value & 0xffff) as u16));
        } else {
            let name_rva = (value & 0x7fff_ffff) as u32;
            let off = pe.rva_to_off(name_rva)?;
            let hint = pe.u16_at(off)?;
            let name = pe.cstring_at_rva(name_rva + 2, 1024, "import name")?;
            imports.push(ImportKind::Name { name, hint });
        }
    }
    err(format!(
        "malformed PE: thunks for {dll} exceed cap {MAX_IMPORTS_PER_DLL} (no terminator)"
    ))
}

// ---------------------------------------------------------------- ledger

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NkState {
    Implemented,
    Partial,
    Traps,
    Missing,
    Library,
}

impl NkState {
    pub fn label(self) -> &'static str {
        match self {
            NkState::Implemented => "implemented",
            NkState::Partial => "partial",
            NkState::Traps => "traps",
            NkState::Missing => "missing",
            NkState::Library => "library",
        }
    }
    fn parse(s: &str) -> Result<Self> {
        Ok(match s {
            "implemented" => NkState::Implemented,
            "partial" => NkState::Partial,
            "traps" => NkState::Traps,
            "missing" => NkState::Missing,
            "library" => NkState::Library,
            other => return err(format!("ledger: unknown export state {other:?}")),
        })
    }
}

#[derive(Debug, Default)]
pub struct Ledger {
    /// (module lowercased, symbol exact) -> state, from fixtures[].imports[].
    pub states: HashMap<(String, String), NkState>,
    /// Microsoft ntoskrnl ordinal -> name (None = ordinal-only export).
    pub ms_ntoskrnl_ordinals: BTreeMap<u32, Option<String>>,
    /// Microsoft ntoskrnl named exports.
    pub ms_ntoskrnl_names: BTreeSet<String>,
    pub reference: Option<String>,
    pub fixture_count: usize,
}

impl Ledger {
    pub fn from_dir(dir: &Path, arch: &str) -> Result<Self> {
        let json_path = dir.join(format!("{arch}.json"));
        let text = std::fs::read_to_string(&json_path)
            .map_err(|e| ProbeError(format!("ledger: cannot read {}: {e}", json_path.display())))?;
        let mut ledger = Self::from_json(&text)?;
        let txt_path = dir.join(format!("ntoskrnl.{arch}.txt"));
        match std::fs::read_to_string(&txt_path) {
            Ok(txt) => ledger.parse_ms_ntoskrnl(&txt)?,
            Err(_) => {
                // Not fatal: ordinal imports then resolve as unknown.
                // The caller reports this via ms_ntoskrnl_ordinals.is_empty().
            }
        }
        Ok(ledger)
    }

    pub fn from_json(text: &str) -> Result<Self> {
        let root = json::parse(text)?;
        let mut ledger = Ledger::default();
        ledger.reference = root
            .get("reference")
            .and_then(|v| v.as_str())
            .map(str::to_owned);
        let fixtures = root
            .get("fixtures")
            .and_then(|v| v.as_arr())
            .ok_or_else(|| ProbeError("ledger: no fixtures[] array".into()))?;
        ledger.fixture_count = fixtures.len();
        for fixture in fixtures {
            let imports = match fixture.get("imports").and_then(|v| v.as_arr()) {
                Some(i) => i,
                None => continue,
            };
            for imp in imports {
                let module = imp
                    .get("module")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| ProbeError("ledger: import without module".into()))?;
                let name = imp
                    .get("name")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| ProbeError("ledger: import without name".into()))?;
                let state = NkState::parse(
                    imp.get("state")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| ProbeError("ledger: import without state".into()))?,
                )?;
                let key = (module.to_ascii_lowercase(), name.to_owned());
                match ledger.states.get(&key) {
                    Some(&prev) if prev != state => {
                        return err(format!(
                            "ledger: conflicting states for {module}!{name}: {} vs {}",
                            prev.label(),
                            state.label()
                        ));
                    }
                    _ => {
                        ledger.states.insert(key, state);
                    }
                }
            }
        }
        if ledger.states.is_empty() {
            return err("ledger: fixtures record no imports; refusing empty surface");
        }
        Ok(ledger)
    }

    /// Parse `ntoskrnl.<arch>.txt`: `<ordinal> <name|-> code|forward:<t>`.
    pub fn parse_ms_ntoskrnl(&mut self, text: &str) -> Result<()> {
        for (lineno, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut parts = line.split_whitespace();
            let ordinal: u32 = parts.next().and_then(|s| s.parse().ok()).ok_or_else(|| {
                ProbeError(format!("ledger txt line {}: bad ordinal", lineno + 1))
            })?;
            let name = parts.next().ok_or_else(|| {
                ProbeError(format!("ledger txt line {}: missing name", lineno + 1))
            })?;
            if name == "-" {
                self.ms_ntoskrnl_ordinals.insert(ordinal, None);
            } else {
                self.ms_ntoskrnl_ordinals
                    .insert(ordinal, Some(name.to_owned()));
                self.ms_ntoskrnl_names.insert(name.to_owned());
            }
        }
        Ok(())
    }

    pub fn state(&self, module: &str, symbol: &str) -> Option<NkState> {
        self.states
            .get(&(module.to_ascii_lowercase(), symbol.to_owned()))
            .copied()
    }
}

// ---------------------------------------------------------------- resolve

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// NK ledger state, by name.
    State(NkState),
    /// Ordinal import named via MS ntoskrnl table, then ledger state.
    OrdinalState {
        ordinal: u16,
        name: String,
        state: NkState,
    },
    /// Ordinal import named via MS table, but no NK ledger entry.
    OrdinalUnknown { ordinal: u16, name: String },
    /// Ordinal-only MS export, or ordinal from a module with no table.
    OrdinalUnnamed { ordinal: u16 },
    /// Named import absent from ledger; `ms_export` = MS ntoskrnl exports it
    /// (only meaningful for ntoskrnl.exe; false elsewhere).
    Unknown { ms_export: bool },
    /// Module on the caller's allowlist (e.g. genuine user-mode DLLs the
    /// kernel ledger does not cover). Not a resolution claim.
    AllowedModule,
}

impl Verdict {
    pub fn label(&self) -> String {
        match self {
            Verdict::State(s) => s.label().to_owned(),
            Verdict::OrdinalState { name, state, .. } => {
                format!("{} (ordinal -> {name})", state.label())
            }
            Verdict::OrdinalUnknown { name, .. } => {
                format!("unknown (ordinal -> {name}, no NK ledger entry)")
            }
            Verdict::OrdinalUnnamed { .. } => "unknown (ordinal, no name table)".to_owned(),
            Verdict::Unknown { ms_export: true } => {
                "unknown (MS ntoskrnl exports it; no NK ledger entry)".to_owned()
            }
            Verdict::Unknown { ms_export: false } => "unknown (no NK ledger entry)".to_owned(),
            Verdict::AllowedModule => "allowed-module (not checked)".to_owned(),
        }
    }

    /// Resolved for exit-code purposes. Partial and library resolve by
    /// default (with warnings in the report); `strict` makes them fail.
    pub fn is_resolved(&self, strict: bool) -> bool {
        match self {
            Verdict::State(NkState::Implemented) => true,
            Verdict::State(NkState::Partial) | Verdict::State(NkState::Library) => !strict,
            Verdict::OrdinalState { state, .. } => {
                matches!(state, NkState::Implemented)
                    || (!strict && matches!(state, NkState::Partial | NkState::Library))
            }
            Verdict::AllowedModule => true,
            _ => false,
        }
    }

    pub fn is_warning(&self) -> bool {
        matches!(
            self,
            Verdict::State(NkState::Partial)
                | Verdict::State(NkState::Library)
                | Verdict::OrdinalState {
                    state: NkState::Partial | NkState::Library,
                    ..
                }
        )
    }
}

pub fn resolve(
    ledger: &Ledger,
    dll: &str,
    import: &ImportKind,
    allow_modules: &BTreeSet<String>,
) -> Verdict {
    if allow_modules.contains(&dll.to_ascii_lowercase()) {
        return Verdict::AllowedModule;
    }
    match import {
        ImportKind::Name { name, .. } => match ledger.state(dll, name) {
            Some(s) => Verdict::State(s),
            None => Verdict::Unknown {
                ms_export: dll.eq_ignore_ascii_case("ntoskrnl.exe")
                    && ledger.ms_ntoskrnl_names.contains(name),
            },
        },
        ImportKind::Ordinal(ord) => {
            if !dll.eq_ignore_ascii_case("ntoskrnl.exe") {
                return Verdict::OrdinalUnnamed { ordinal: *ord };
            }
            match ledger.ms_ntoskrnl_ordinals.get(&(*ord as u32)) {
                Some(Some(name)) => match ledger.state(dll, name) {
                    Some(state) => Verdict::OrdinalState {
                        ordinal: *ord,
                        name: name.clone(),
                        state,
                    },
                    None => Verdict::OrdinalUnknown {
                        ordinal: *ord,
                        name: name.clone(),
                    },
                },
                _ => Verdict::OrdinalUnnamed { ordinal: *ord },
            }
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Counts {
    pub total: usize,
    pub resolved: usize,
    pub warnings: usize,
    pub unresolved: usize,
    pub allowed: usize,
}

#[derive(Debug)]
pub struct FileReport {
    pub path: PathBuf,
    pub pe: PeImports,
    /// (dll index, import, verdict) flattened in PE order.
    pub rows: Vec<(String, bool, ImportKind, Verdict)>,
    pub counts: Counts,
}

pub fn probe_bytes(
    path: PathBuf,
    data: &[u8],
    ledger: &Ledger,
    allow_modules: &BTreeSet<String>,
    strict: bool,
) -> Result<FileReport> {
    let pe = parse_pe_imports(data)?;
    let mut rows = Vec::new();
    let mut counts = Counts::default();
    for dll in &pe.dlls {
        for import in &dll.imports {
            let verdict = resolve(ledger, &dll.dll, import, allow_modules);
            counts.total += 1;
            if verdict == Verdict::AllowedModule {
                counts.allowed += 1;
            }
            if verdict.is_warning() {
                counts.warnings += 1;
            }
            if verdict.is_resolved(strict) {
                counts.resolved += 1;
            } else {
                counts.unresolved += 1;
            }
            rows.push((dll.dll.clone(), dll.delay_load, import.clone(), verdict));
        }
    }
    Ok(FileReport {
        path,
        pe,
        rows,
        counts,
    })
}

impl FileReport {
    pub fn to_text(&self, strict: bool) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "{}: {} machine={:#06x} dlls={} imports={}\n",
            self.path.display(),
            if self.pe.pe32_plus { "PE32+" } else { "PE32" },
            self.pe.machine,
            self.pe.dlls.len(),
            self.counts.total
        ));
        let mut current: Option<(&str, bool)> = None;
        for (dll, delay, import, verdict) in &self.rows {
            if current != Some((dll.as_str(), *delay)) {
                out.push_str(&format!(
                    "  {}{}:\n",
                    dll,
                    if *delay { " (delay-load)" } else { "" }
                ));
                current = Some((dll.as_str(), *delay));
            }
            let mark = if verdict.is_resolved(strict) {
                if verdict.is_warning() {
                    "WARN"
                } else {
                    "OK  "
                }
            } else {
                "MISS"
            };
            out.push_str(&format!(
                "    [{mark}] {} -> {}\n",
                import.label(),
                verdict.label()
            ));
        }
        out.push_str(&format!(
            "  total={} resolved={} warnings={} unresolved={} allowed-module={}\n",
            self.counts.total,
            self.counts.resolved,
            self.counts.warnings,
            self.counts.unresolved,
            self.counts.allowed
        ));
        out
    }

    pub fn to_json(&self, strict: bool) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "{{\"file\":{},\"pe32_plus\":{},\"machine\":{},\"counts\":{{\"total\":{},\"resolved\":{},\"warnings\":{},\"unresolved\":{},\"allowed_module\":{}}},\"imports\":[",
            json::quote(&self.path.display().to_string()),
            self.pe.pe32_plus,
            self.pe.machine,
            self.counts.total,
            self.counts.resolved,
            self.counts.warnings,
            self.counts.unresolved,
            self.counts.allowed
        ));
        for (i, (dll, delay, import, verdict)) in self.rows.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"dll\":{},\"delay_load\":{},\"import\":{},\"verdict\":{},\"resolved\":{}}}",
                json::quote(dll),
                delay,
                json::quote(&import.label()),
                json::quote(&verdict.label()),
                verdict.is_resolved(strict)
            ));
        }
        out.push_str("]}");
        out
    }
}

// ---------------------------------------------------------------- minimal JSON
// Std-only JSON parser, just enough for the ledger. Depth-capped, fail-closed.

pub mod json {
    use super::{err, Result};

    #[derive(Debug, Clone, PartialEq)]
    pub enum Value {
        Null,
        Bool(bool),
        Num(f64),
        Str(String),
        Arr(Vec<Value>),
        Obj(Vec<(String, Value)>),
    }

    impl Value {
        pub fn get(&self, key: &str) -> Option<&Value> {
            match self {
                Value::Obj(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
                _ => None,
            }
        }
        pub fn as_str(&self) -> Option<&str> {
            match self {
                Value::Str(s) => Some(s),
                _ => None,
            }
        }
        pub fn as_arr(&self) -> Option<&[Value]> {
            match self {
                Value::Arr(a) => Some(a),
                _ => None,
            }
        }
    }

    pub fn quote(s: &str) -> String {
        let mut out = String::with_capacity(s.len() + 2);
        out.push('"');
        for c in s.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }

    struct Parser<'a> {
        bytes: &'a [u8],
        pos: usize,
    }

    pub fn parse(text: &str) -> Result<Value> {
        let mut p = Parser {
            bytes: text.as_bytes(),
            pos: 0,
        };
        let v = p.value(0)?;
        p.ws();
        if p.pos != p.bytes.len() {
            return err(format!("json: trailing bytes at {}", p.pos));
        }
        Ok(v)
    }

    impl Parser<'_> {
        fn ws(&mut self) {
            while self.pos < self.bytes.len()
                && matches!(self.bytes[self.pos], b' ' | b'\t' | b'\n' | b'\r')
            {
                self.pos += 1;
            }
        }
        fn peek(&mut self) -> Result<u8> {
            self.ws();
            self.bytes
                .get(self.pos)
                .copied()
                .ok_or_else(|| super::ProbeError("json: unexpected EOF".into()))
        }
        fn expect(&mut self, b: u8) -> Result<()> {
            if self.peek()? != b {
                return err(format!("json: expected {:?} at {}", b as char, self.pos));
            }
            self.pos += 1;
            Ok(())
        }
        fn value(&mut self, depth: usize) -> Result<Value> {
            if depth > 128 {
                return err("json: nesting too deep");
            }
            match self.peek()? {
                b'{' => {
                    self.pos += 1;
                    let mut pairs = Vec::new();
                    if self.peek()? == b'}' {
                        self.pos += 1;
                        return Ok(Value::Obj(pairs));
                    }
                    loop {
                        let key = match self.value(depth + 1)? {
                            Value::Str(s) => s,
                            _ => return err("json: object key not a string"),
                        };
                        self.expect(b':')?;
                        let val = self.value(depth + 1)?;
                        pairs.push((key, val));
                        match self.peek()? {
                            b',' => self.pos += 1,
                            b'}' => {
                                self.pos += 1;
                                return Ok(Value::Obj(pairs));
                            }
                            c => return err(format!("json: bad object separator {:?}", c as char)),
                        }
                    }
                }
                b'[' => {
                    self.pos += 1;
                    let mut items = Vec::new();
                    if self.peek()? == b']' {
                        self.pos += 1;
                        return Ok(Value::Arr(items));
                    }
                    loop {
                        items.push(self.value(depth + 1)?);
                        match self.peek()? {
                            b',' => self.pos += 1,
                            b']' => {
                                self.pos += 1;
                                return Ok(Value::Arr(items));
                            }
                            c => return err(format!("json: bad array separator {:?}", c as char)),
                        }
                    }
                }
                b'"' => Ok(Value::Str(self.string()?)),
                b't' => self.literal("true", Value::Bool(true)),
                b'f' => self.literal("false", Value::Bool(false)),
                b'n' => self.literal("null", Value::Null),
                _ => self.number(),
            }
        }
        fn literal(&mut self, lit: &str, v: Value) -> Result<Value> {
            if self.bytes[self.pos..].starts_with(lit.as_bytes()) {
                self.pos += lit.len();
                Ok(v)
            } else {
                err(format!("json: bad literal at {}", self.pos))
            }
        }
        fn number(&mut self) -> Result<Value> {
            let start = self.pos;
            while self.pos < self.bytes.len()
                && matches!(
                    self.bytes[self.pos],
                    b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'
                )
            {
                self.pos += 1;
            }
            if start == self.pos {
                return err(format!("json: bad value at {}", self.pos));
            }
            std::str::from_utf8(&self.bytes[start..self.pos])
                .ok()
                .and_then(|s| s.parse::<f64>().ok())
                .map(Value::Num)
                .ok_or_else(|| super::ProbeError("json: bad number".into()))
        }
        fn string(&mut self) -> Result<String> {
            self.expect(b'"')?;
            let mut out = String::new();
            loop {
                let b = *self
                    .bytes
                    .get(self.pos)
                    .ok_or_else(|| super::ProbeError("json: unterminated string".into()))?;
                self.pos += 1;
                match b {
                    b'"' => return Ok(out),
                    b'\\' => {
                        let e = *self
                            .bytes
                            .get(self.pos)
                            .ok_or_else(|| super::ProbeError("json: unterminated escape".into()))?;
                        self.pos += 1;
                        match e {
                            b'"' => out.push('"'),
                            b'\\' => out.push('\\'),
                            b'/' => out.push('/'),
                            b'b' => out.push('\u{0008}'),
                            b'f' => out.push('\u{000c}'),
                            b'n' => out.push('\n'),
                            b'r' => out.push('\r'),
                            b't' => out.push('\t'),
                            b'u' => {
                                let hex =
                                    self.bytes.get(self.pos..self.pos + 4).ok_or_else(|| {
                                        super::ProbeError("json: bad \\u escape".into())
                                    })?;
                                let code =
                                    u32::from_str_radix(std::str::from_utf8(hex).unwrap_or(""), 16)
                                        .map_err(|_| {
                                            super::ProbeError("json: bad \\u escape".into())
                                        })?;
                                self.pos += 4;
                                // Surrogate pairs: ledger names are ASCII; a lone
                                // surrogate becomes U+FFFD rather than failing.
                                out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                            }
                            _ => return err("json: bad escape"),
                        }
                    }
                    _ => {
                        // Copy the full UTF-8 sequence starting at b.
                        let start = self.pos - 1;
                        let len = if b < 0x80 {
                            1
                        } else if b >> 5 == 0b110 {
                            2
                        } else if b >> 4 == 0b1110 {
                            3
                        } else {
                            4
                        };
                        let end = start + len;
                        let s = self
                            .bytes
                            .get(start..end)
                            .and_then(|x| std::str::from_utf8(x).ok())
                            .ok_or_else(|| super::ProbeError("json: bad UTF-8".into()))?;
                        out.push_str(s);
                        self.pos = end;
                    }
                }
            }
        }
    }
}
