//! Registry value + backend trait. Path shape matches the seat:
//! `HKCU\Software\App\Key` plus a value name (empty name = default
//! value). Types use the NT REG_* numbers the seat already speaks
//! (vmci-seat REG_SZ=1, REG_DWORD=4, ...).

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

pub const REG_SZ: u32 = 1;
pub const REG_EXPAND_SZ: u32 = 2;
pub const REG_BINARY: u32 = 3;
pub const REG_DWORD: u32 = 4;
pub const REG_MULTI_SZ: u32 = 7;
pub const REG_QWORD: u32 = 11;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegValue {
    pub ty: u32,
    pub data: Vec<u8>,
}

impl RegValue {
    pub fn sz(s: &str) -> Self {
        RegValue { ty: REG_SZ, data: s.as_bytes().to_vec() }
    }
    pub fn dword(v: u32) -> Self {
        RegValue { ty: REG_DWORD, data: v.to_le_bytes().to_vec() }
    }
    pub fn as_sz(&self) -> Option<String> {
        if self.ty != REG_SZ && self.ty != REG_EXPAND_SZ {
            return None;
        }
        let end = self.data.iter().position(|&b| b == 0).unwrap_or(self.data.len());
        String::from_utf8(self.data[..end].to_vec()).ok()
    }
    /// Seat client-side validation, mirrored: known type, DWORD is
    /// 4 bytes, QWORD is 8. Unknown types fail closed.
    pub fn validate(&self) -> std::result::Result<(), Error> {
        match self.ty {
            REG_SZ | REG_EXPAND_SZ | REG_BINARY | REG_MULTI_SZ => Ok(()),
            REG_DWORD if self.data.len() == 4 => Ok(()),
            REG_QWORD if self.data.len() == 8 => Ok(()),
            _ => Err(Error::Invalid(format!(
                "bad registry type {} len {}",
                self.ty,
                self.data.len()
            ))),
        }
    }
}

/// One captured value: full key path, value name, value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegEntryValue {
    pub path: String,
    pub name: String,
    pub value: RegValue,
}

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Invalid(String),
    /// Package timestamp older than last applied (last-write-wins).
    OlderPackage { package_ts: u64, applied_ts: u64 },
    Unsupported(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "io: {e}"),
            Error::Invalid(s) => write!(f, "invalid: {s}"),
            Error::OlderPackage { package_ts, applied_ts } => write!(
                f,
                "refusing older settings package: package ts {package_ts} < last applied ts {applied_ts} (force to override)"
            ),
            Error::Unsupported(s) => write!(f, "unsupported: {s}"),
        }
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Registry storage the bridge captures from / applies to. The NK
/// guest (via seat), a Wine prefix hive adapter, or a plain file
/// can all sit behind this. `list_under` returns values at `path`
/// and, when `recursive`, in all subkeys below it.
pub trait RegistryBackend {
    fn get(&mut self, path: &str, name: &str) -> Result<Option<RegValue>>;
    fn set(&mut self, path: &str, name: &str, value: &RegValue) -> Result<()>;
    fn list_under(&mut self, path: &str, recursive: bool) -> Result<Vec<RegEntryValue>>;
}

fn key(path: &str, name: &str) -> (String, String) {
    (path.to_ascii_lowercase(), name.to_ascii_lowercase())
}

fn under(path: &str, root: &str, recursive: bool) -> bool {
    let (p, r) = (path.to_ascii_lowercase(), root.to_ascii_lowercase());
    if p == r {
        return true;
    }
    recursive && p.starts_with(&r) && p.as_bytes().get(r.len()) == Some(&b'\\')
}

#[derive(Default, Debug)]
pub struct MemoryBackend {
    map: BTreeMap<(String, String), RegEntryValue>,
}

impl MemoryBackend {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn len(&self) -> usize {
        self.map.len()
    }
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

impl RegistryBackend for MemoryBackend {
    fn get(&mut self, path: &str, name: &str) -> Result<Option<RegValue>> {
        Ok(self.map.get(&key(path, name)).map(|e| e.value.clone()))
    }
    fn set(&mut self, path: &str, name: &str, value: &RegValue) -> Result<()> {
        value.validate()?;
        self.map.insert(
            key(path, name),
            RegEntryValue { path: path.into(), name: name.into(), value: value.clone() },
        );
        Ok(())
    }
    fn list_under(&mut self, path: &str, recursive: bool) -> Result<Vec<RegEntryValue>> {
        Ok(self
            .map
            .values()
            .filter(|e| under(&e.path, path, recursive))
            .cloned()
            .collect())
    }
}

/// Serialize values as TSV lines: path \t name \t type \t hex.
/// This is both the file-backend store and the settings package's
/// registry file. Names/paths containing TAB/CR/LF are rejected on
/// write (fail closed, never a corrupt store).
pub fn serialize_values(values: &[RegEntryValue]) -> Result<String> {
    let mut out = String::from("# lx-uev-bridge registry v1: path<TAB>name<TAB>type<TAB>hex\n");
    for e in values {
        if e.path.contains(['\t', '\n', '\r']) || e.name.contains(['\t', '\n', '\r']) {
            return Err(Error::Invalid(format!("tab/newline in registry path/name: {:?}", e.path)));
        }
        e.value.validate()?;
        out.push_str(&format!("{}\t{}\t{}\t{}\n", e.path, e.name, e.value.ty, hex(&e.value.data)));
    }
    Ok(out)
}

pub fn parse_values(text: &str) -> Result<Vec<RegEntryValue>> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() != 4 {
            return Err(Error::Invalid(format!("registry line {}: want 4 fields", i + 1)));
        }
        let ty: u32 = f[2]
            .parse()
            .map_err(|_| Error::Invalid(format!("registry line {}: bad type", i + 1)))?;
        let value = RegValue { ty, data: unhex(f[3])? };
        value.validate()?;
        out.push(RegEntryValue { path: f[0].into(), name: f[1].into(), value });
    }
    Ok(out)
}

pub fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(s: &str) -> Result<Vec<u8>> {
    if s.len() % 2 != 0 {
        return Err(Error::Invalid("odd hex length".into()));
    }
    (0..s.len())
        .step_by(2)
        .map(|i| {
            u8::from_str_radix(&s[i..i + 2], 16)
                .map_err(|_| Error::Invalid(format!("bad hex at {i}")))
        })
        .collect()
}

/// File-backed backend: whole store rewritten atomically
/// (tmp + rename) on every set. Fine at settings-package scale;
/// not a hive. Missing file = empty store.
pub struct FileBackend {
    path: PathBuf,
    inner: MemoryBackend,
}

impl FileBackend {
    pub fn open(path: &Path) -> Result<Self> {
        let mut inner = MemoryBackend::new();
        if path.exists() {
            for e in parse_values(&std::fs::read_to_string(path)?)? {
                inner.set(&e.path, &e.name, &e.value)?;
            }
        }
        Ok(FileBackend { path: path.to_path_buf(), inner })
    }
    fn flush(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let values: Vec<RegEntryValue> = self.inner.map.values().cloned().collect();
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, serialize_values(&values)?)?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}

impl RegistryBackend for FileBackend {
    fn get(&mut self, path: &str, name: &str) -> Result<Option<RegValue>> {
        self.inner.get(path, name)
    }
    fn set(&mut self, path: &str, name: &str, value: &RegValue) -> Result<()> {
        self.inner.set(path, name, value)?;
        self.flush()
    }
    fn list_under(&mut self, path: &str, recursive: bool) -> Result<Vec<RegEntryValue>> {
        self.inner.list_under(path, recursive)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_roundtrip_case_insensitive() {
        let mut b = MemoryBackend::new();
        b.set(r"HKCU\Software\App", "Theme", &RegValue::sz("dark")).unwrap();
        assert_eq!(b.get(r"hkcu\software\app", "theme").unwrap().unwrap().as_sz().unwrap(), "dark");
        assert!(b.get(r"HKCU\Software\App", "Nope").unwrap().is_none());
    }

    #[test]
    fn list_recursive_vs_shallow() {
        let mut b = MemoryBackend::new();
        b.set(r"HKCU\Software\App", "A", &RegValue::dword(1)).unwrap();
        b.set(r"HKCU\Software\App\Sub", "B", &RegValue::dword(2)).unwrap();
        b.set(r"HKCU\Software\AppOther", "C", &RegValue::dword(3)).unwrap();
        assert_eq!(b.list_under(r"HKCU\Software\App", false).unwrap().len(), 1);
        assert_eq!(b.list_under(r"HKCU\Software\App", true).unwrap().len(), 2);
    }

    #[test]
    fn bad_type_and_dword_len_fail_closed() {
        let mut b = MemoryBackend::new();
        assert!(b.set(r"HKCU\X", "A", &RegValue { ty: 99, data: vec![] }).is_err());
        assert!(b.set(r"HKCU\X", "A", &RegValue { ty: REG_DWORD, data: vec![1, 2] }).is_err());
    }

    #[test]
    fn serialize_parse_roundtrip_binary() {
        let v = vec![RegEntryValue {
            path: r"HKCU\Software\App".into(),
            name: "Blob".into(),
            value: RegValue { ty: REG_BINARY, data: vec![0, 0xff, 0x10] },
        }];
        assert_eq!(parse_values(&serialize_values(&v).unwrap()).unwrap(), v);
        assert!(parse_values("only\ttwo\n").is_err());
        assert!(parse_values("HKCU\\X\tA\t1\tzz\n").is_err());
    }
}
