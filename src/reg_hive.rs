//! Registry hive mounts + copy-on-write overlay journal.
//!
//! The read-through: genuine Windows hive files (`regf`) are mounted
//! read-only under their NT prefixes (`\Registry\Machine\SOFTWARE`,
//! ...). The in-memory object-manager registry (`crate::reg`) is the
//! overlay / cache over them: a key is materialized from its hive on
//! first open, its values are loaded on first query, its subkeys on
//! first enumerate. Writes (`NtSetValueKey` / `NtCreateKey` /
//! `NtDeleteValueKey`) land only in the in-memory objects — the hive
//! files are opened with `std::fs::read` and are never written, so a
//! guest can never corrupt the real Windows install.
//!
//! A materialized key, and any key an app creates under a hive prefix,
//! is permanent, so overlay writes survive handle close. The
//! append-only overlay journal (env-gated) makes them survive a
//! process restart: every mutation appends one line, replayed at boot
//! after the hives are mounted. The journal is best-effort — a failed
//! write is swallowed, never a guest-visible error — and it is only
//! active when an overlay dir is configured.
//!
//! Mounts are boot-time only: mount the hives before any guest code
//! runs (see `nanokrnl.rs`), then replay the journal. The parser is
//! `crate::hive` (the workspace's proven regf reader, Class 2
//! adaptation); the mount/prefix layout follows the old tree's
//! `RealHiveBackend` (`registry_cow.rs`), adapted to this crate's
//! object-manager registry instead of that tree's handle table.
//! LiberNT's Configuration Manager is NOT used (kernel-mode, heavy
//! to port); Wine's registry is NOT used.

use crate::hive::Hive;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

// ------------------------------------------------------------ mounts

/// The machine-hive mounts: (lowercase NT prefix, file name in the
/// config dir). Prefixes are lowercase because every lookup
/// normalizes the path first.
const HIVE_MOUNTS: [(&str, &str); 5] = [
    ("\\registry\\machine\\system", "SYSTEM"),
    ("\\registry\\machine\\software", "SOFTWARE"),
    ("\\registry\\machine\\sam", "SAM"),
    ("\\registry\\machine\\security", "SECURITY"),
    ("\\registry\\user\\.default", "DEFAULT"),
];

/// The Windows user: mikal, SID
/// S-1-5-21-2407588657-3026998291-3648661691-1001 (RID 1001).
/// The Default user's NTUSER.DAT (the template Windows copies when
/// it creates a new profile) mounts here, as the old tree did.
pub const MIKAL_USER_PREFIX: &str =
    "\\registry\\user\\s-1-5-21-2407588657-3026998291-3648661691-1001";

/// One mounted hive: the lowercase NT prefix it answers for, and the
/// parsed hive (whole file in memory, read-only).
struct Mount {
    prefix: String,
    hive: Hive,
}

/// Global hive state. `values_loaded` holds the lowercase NT paths
/// whose values have already been copied out of their hive (so a
/// second query does not re-probe the hive, and a deleted base value
/// is not resurrected). `replaying` is true while the overlay journal
/// is being replayed, so replay does not re-append to the journal.
struct MountState {
    mounts: Vec<Mount>,
    values_loaded: HashSet<String>,
    overlay_dir: Option<PathBuf>,
    replaying: bool,
}

fn mounts() -> &'static Mutex<MountState> {
    static STATE: OnceLock<Mutex<MountState>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(MountState {
            mounts: Vec::new(),
            values_loaded: HashSet::new(),
            overlay_dir: None,
            replaying: false,
        })
    })
}

/// Mount one hive file read-only at `nt_prefix` (an NT path such as
/// `\Registry\Machine\SOFTWARE`). Replaces an existing mount at the
/// same prefix. True when the file parsed as a hive; false (no mount)
/// when it is missing or corrupt.
pub fn mount_hive_file(path: &Path, nt_prefix: &str) -> bool {
    let hive = match Hive::open(path) {
        Ok(h) => h,
        Err(_) => return false,
    };
    let prefix = nt_prefix.to_lowercase();
    let mut st = mounts().lock().unwrap();
    st.mounts.retain(|m| m.prefix != prefix);
    st.mounts.push(Mount { prefix, hive });
    true
}

/// Mount the standard hives from a Windows `System32\config` dir:
/// SYSTEM, SOFTWARE, SAM, SECURITY, DEFAULT under
/// `\Registry\Machine\...` / `\Registry\User\.DEFAULT`, plus the
/// Default user's NTUSER.DAT (the new-profile template) at the user
/// SID prefix. Returns how many hives loaded. Missing or corrupt
/// files are skipped, never fatal. Read-only: the files are only
/// ever read (`Hive::open` uses `std::fs::read`).
pub fn load_hives_from_dir(config_dir: &Path) -> usize {
    let mut count = 0;
    for (prefix, file) in HIVE_MOUNTS {
        if mount_hive_file(&config_dir.join(file), prefix) {
            count += 1;
        }
    }
    // The winroot is three levels above the config dir
    // ({winroot}\Windows\System32\config).
    if let Some(winroot) = config_dir
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
    {
        let ntuser = winroot.join("Users").join("Default").join("NTUSER.DAT");
        if mount_hive_file(&ntuser, MIKAL_USER_PREFIX) {
            count += 1;
        }
    }
    count
}

/// How many hives are mounted.
pub fn mounted_hive_count() -> usize {
    mounts().lock().unwrap().mounts.len()
}

/// The mount prefixes, for diagnostics.
pub fn mounted_prefixes() -> Vec<String> {
    mounts()
        .lock()
        .unwrap()
        .mounts
        .iter()
        .map(|m| m.prefix.clone())
        .collect()
}

// ------------------------------------------------------------ lookup

/// Split a normalized (lowercased) NT path into (mount prefix,
/// hive-relative path). Longest prefix wins, so a mount at
/// `\registry\machine\software` beats one at `\registry\machine`.
/// The relative path keeps the caller's original case. None when no
/// mount covers the path.
pub fn hive_rel_path(nt_path: &str) -> Option<(String, String)> {
    let lower = nt_path.to_lowercase();
    let st = mounts().lock().unwrap();
    let mut best: Option<&Mount> = None;
    for m in &st.mounts {
        if lower == m.prefix
            || lower
                .strip_prefix(m.prefix.as_str())
                .map(|rest| rest.starts_with('\\'))
                .unwrap_or(false)
        {
            if best.map(|b| b.prefix.len() < m.prefix.len()).unwrap_or(true) {
                best = Some(m);
            }
        }
    }
    let m = best?;
    let rel = if lower.len() == m.prefix.len() {
        String::new()
    } else {
        // Slice the ORIGINAL path at the prefix's byte length (the
        // prefix is ASCII, so lowercasing does not change its length).
        nt_path[m.prefix.len() + 1..].to_string()
    };
    Some((m.prefix.clone(), rel))
}

/// True when a mounted hive covers `nt_path`.
pub fn is_hive_backed(nt_path: &str) -> bool {
    hive_rel_path(nt_path).is_some()
}

/// Run `f` with the hive covering `nt_path` and its hive-relative
/// path. The mount lock is held only while `f` runs, and `f` must
/// not call back into this module (it returns owned data). None when
/// no mount covers the path.
pub fn with_hive<R>(nt_path: &str, f: impl FnOnce(&Hive, &str) -> R) -> Option<R> {
    let (prefix, rel) = hive_rel_path(nt_path)?;
    let st = mounts().lock().unwrap();
    let m = st.mounts.iter().find(|m| m.prefix == prefix)?;
    Some(f(&m.hive, &rel))
}

/// True when the values of `nt_path` have already been copied out of
/// its hive (or the key was determined to have none).
pub fn values_loaded(nt_path: &str) -> bool {
    mounts()
        .lock()
        .unwrap()
        .values_loaded
        .contains(&nt_path.to_lowercase())
}

/// Mark the values of `nt_path` as loaded (copied or confirmed absent).
pub fn mark_values_loaded(nt_path: &str) {
    mounts()
        .lock()
        .unwrap()
        .values_loaded
        .insert(nt_path.to_lowercase());
}

// ------------------------------------------------------------ overlay journal

/// Where the overlay journal lives. Env var
/// `NANOKRNL_REGISTRY_OVERLAY_DIR`, falling back to the old tree's
/// `RUSTYTREE_REGISTRY_OVERLAY_DIR`. `None` means in-memory only.
pub fn default_overlay_dir() -> Option<PathBuf> {
    for var in ["NANOKRNL_REGISTRY_OVERLAY_DIR", "RUSTYTREE_REGISTRY_OVERLAY_DIR"] {
        if let Ok(d) = std::env::var(var) {
            if !d.is_empty() {
                return Some(PathBuf::from(d));
            }
        }
    }
    None
}

/// Set the overlay dir explicitly (tests use a temp dir). Also used
/// by the nanokrnl boot path.
pub fn set_overlay_dir(dir: PathBuf) {
    mounts().lock().unwrap().overlay_dir = Some(dir);
}

/// The journal file: `<overlay_dir>/overlay.log`.
fn journal_path() -> Option<PathBuf> {
    mounts()
        .lock()
        .unwrap()
        .overlay_dir
        .clone()
        .map(|d| d.join("overlay.log"))
}

/// Escape a path/value name for a tab-separated journal line.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out
}

/// Unescape a journal field. Returns None on a malformed escape.
fn unescape(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next()? {
                '\\' => out.push('\\'),
                't' => out.push('\t'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                _ => return None,
            }
        } else {
            out.push(c);
        }
    }
    Some(out)
}

fn to_hex(data: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(data.len() * 2);
    for b in data {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    out
}

fn from_hex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len() / 2);
    let val = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    for pair in b.chunks_exact(2) {
        out.push((val(pair[0])? << 4) | val(pair[1])?);
    }
    Some(out)
}

/// Append one line to the journal. Best-effort: silently ignored when
/// no overlay dir is set, while replaying (replay must not re-append),
/// or when the write fails. Never a guest-visible error.
fn journal_record(line: &str) {
    let (path, replaying) = {
        let st = mounts().lock().unwrap();
        (st.overlay_dir.clone(), st.replaying)
    };
    if replaying {
        return;
    }
    let Some(dir) = path else { return };
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join("overlay.log");
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file)
    {
        let _ = writeln!(f, "{}", line);
    }
}

/// Record a key creation (app-created, not materialized from a hive).
pub fn journal_create(nt_path: &str) {
    journal_record(&format!("CREATE\t{}", escape(nt_path)));
}

/// Record a value write.
pub fn journal_set(nt_path: &str, name: &str, ty: u32, data: &[u8]) {
    journal_record(&format!(
        "SET\t{}\t{}\t{}\t{}",
        escape(nt_path),
        escape(name),
        ty,
        to_hex(data)
    ));
}

/// Record a value deletion.
pub fn journal_delete_value(nt_path: &str, name: &str) {
    journal_record(&format!("DELVAL\t{}\t{}", escape(nt_path), escape(name)));
}

/// Replay the journal into the live registry. Call after the hives
/// are mounted. Returns the number of lines applied. A line that
/// fails to apply (a key deleted since, a corrupt line) is skipped,
/// never fatal.
pub fn replay_overlay() -> Result<usize, String> {
    let Some(path) = journal_path() else {
        return Ok(0);
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(format!("cannot read overlay journal {}: {}", path.display(), e)),
    };
    {
        let mut st = mounts().lock().unwrap();
        st.replaying = true;
    }
    let mut applied = 0usize;
    for line in text.lines() {
        if line.is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let ok = match fields.first().copied() {
            Some("CREATE") if fields.len() == 2 => match unescape(fields[1]) {
                Some(p) => {
                    let _ = crate::reg::create_key(&p);
                    true
                }
                None => false,
            },
            Some("SET") if fields.len() == 5 => {
                let parsed = (|| {
                    let p = unescape(fields[1])?;
                    let name = unescape(fields[2])?;
                    let ty: u32 = fields[3].parse().ok()?;
                    let data = from_hex(fields[4])?;
                    Some((p, name, ty, data))
                })();
                match parsed {
                    Some((p, name, ty, data)) => {
                        if let Ok(h) = crate::reg::open_key(&p) {
                            let s = crate::reg::set_value(h, &name, ty, &data);
                            let _ = crate::ob::close_handle_global(h);
                            s == crate::sud::STATUS_SUCCESS
                        } else {
                            false
                        }
                    }
                    None => false,
                }
            }
            Some("DELVAL") if fields.len() == 3 => {
                let parsed = (|| Some((unescape(fields[1])?, unescape(fields[2])?)))();
                match parsed {
                    Some((p, name)) => {
                        if let Ok(h) = crate::reg::open_key(&p) {
                            let s = crate::reg::delete_value(h, &name);
                            let _ = crate::ob::close_handle_global(h);
                            s == crate::sud::STATUS_SUCCESS
                        } else {
                            false
                        }
                    }
                    None => false,
                }
            }
            _ => false,
        };
        if ok {
            applied += 1;
        }
    }
    mounts().lock().unwrap().replaying = false;
    Ok(applied)
}

// ------------------------------------------------------------ test helpers

/// The hive config dir tests read from: env `RUSTYTREE_TEST_HIVES`,
/// else the extracted Windows image in this workspace. None when
/// neither exists.
pub fn test_hive_dir() -> Option<PathBuf> {
    if let Ok(d) = std::env::var("RUSTYTREE_TEST_HIVES") {
        if !d.is_empty() && Path::new(&d).is_dir() {
            return Some(PathBuf::from(d));
        }
    }
    let def = PathBuf::from(
        "/home/hatch/workspace/flatpak-verify/extract-test/3/Windows/System32/config",
    );
    if def.is_dir() {
        Some(def)
    } else {
        None
    }
}

/// Mount the test hives (idempotent). Returns the number loaded, or
/// None when no test hive dir exists.
pub fn mount_test_hives() -> Option<usize> {
    test_hive_dir().map(|d| load_hives_from_dir(&d))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reg;

    /// The genuine SOFTWARE hive version, read live (not hardcoded
    /// here — the test prints it and asserts the shape).
    #[test]
    fn genuine_software_hive_reads() {
        let Some(dir) = test_hive_dir() else {
            eprintln!("SKIPPED: no test hive dir (set RUSTYTREE_TEST_HIVES)");
            return;
        };
        let hive = Hive::open(&dir.join("SOFTWARE")).expect("open genuine SOFTWARE");
        let v = hive.read_current_version().expect("read CurrentVersion");
        assert_eq!(v.major, 10, "major version");
        assert_eq!(v.minor, 0, "minor version");
        assert!(v.build >= 10000, "build {}", v.build);
        eprintln!("genuine SOFTWARE version: {}.{}.{}", v.major, v.minor, v.build);
        // ProductName is a real REG_SZ in every Windows install.
        let (ty, data) = hive
            .read_value_raw(r"Microsoft\Windows NT\CurrentVersion", "ProductName")
            .expect("ProductName");
        assert_eq!(ty, reg::REG_SZ);
        let name = String::from_utf16_lossy(
            &data
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect::<Vec<u16>>(),
        );
        let name = name.trim_end_matches('\0');
        assert!(name.contains("Windows"), "ProductName {:?}", name);
        eprintln!("genuine ProductName: {:?}", name);
        // Subkeys of CurrentVersion include real entries.
        let subs = hive
            .list_subkeys(r"Microsoft\Windows NT\CurrentVersion")
            .expect("list CurrentVersion subkeys");
        assert!(!subs.is_empty());
        assert!(
            subs.iter().any(|s| s.eq_ignore_ascii_case("AeDebug")),
            "AeDebug among {:?}",
            &subs[..subs.len().min(12)]
        );
        // The hive root has the top-level keys.
        let root = hive.list_subkeys("").expect("root subkeys");
        assert!(root.iter().any(|s| s.eq_ignore_ascii_case("Microsoft")));
    }

    #[test]
    fn genuine_system_hive_current_control_set() {
        let Some(dir) = test_hive_dir() else {
            eprintln!("SKIPPED: no test hive dir (set RUSTYTREE_TEST_HIVES)");
            return;
        };
        let hive = Hive::open(&dir.join("SYSTEM")).expect("open genuine SYSTEM");
        // CurrentControlSet is a boot-time link, not stored — the
        // reader resolves it to ControlSet001.
        let subs = hive
            .list_subkeys(r"ControlSet001\Control")
            .expect("ControlSet001\\Control");
        assert!(!subs.is_empty(), "Control has subkeys");
        // Select\Current is a DWORD naming the current control set.
        let (ty, data) = hive
            .read_value_raw(r"Select", "Current")
            .expect("Select\\Current");
        assert_eq!(ty, reg::REG_DWORD);
        assert_eq!(data.len(), 4);
        assert_eq!(u32::from_le_bytes([data[0], data[1], data[2], data[3]]), 1);
    }

    #[test]
    fn non_hive_file_is_rejected() {
        let bad = Hive::open(Path::new("/etc/hostname"));
        assert!(bad.is_err(), "a non-hive file must not parse");
        let bad2 = Hive::from_bytes(vec![0u8; 0x2000]);
        assert!(bad2.is_err(), "zeroed bytes must not parse");
    }

    #[test]
    fn journal_escape_round_trip() {
        for s in ["plain", "with\\backslash", "with\ttab", "with\nnewline", "a\\b\tc\nd"] {
            assert_eq!(unescape(&escape(s)).as_deref(), Some(s), "escape {:?}", s);
        }
        for (hex, bytes) in [("00", vec![0u8]), ("00ff10", vec![0, 0xff, 0x10]), ("", vec![])] {
            assert_eq!(from_hex(hex).as_deref(), Some(bytes.as_slice()));
            assert_eq!(to_hex(&from_hex(hex).unwrap()), hex);
        }
        assert!(from_hex("0").is_none());
        assert!(from_hex("zz").is_none());
        assert!(unescape("bad\\x").is_none());
    }
}
