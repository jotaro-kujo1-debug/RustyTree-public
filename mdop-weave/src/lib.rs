//! MDOP shapes woven into RustyTree, overlap only.
//!
//! App-V: package manifest (name/id/version/entry, extension points),
//! isolated filesystem+registry view over the one root, dynamic-config
//! precedence user > deployment > manifest, stream-map feature blocks.
//! UE-V: settings-location templates (HKCU + AppData\Roaming only),
//! capture on close / apply on start-or-logon, profile preserved.
//! MED-V / RAIL / FreeRDP seamless: DROPPED per Mikal correction
//! 2026-12-21 ("we don't need RAIL"). Not woven, not probed.
//!
//! Own Rust implementation from Microsoft Learn concept docs.
//! No Microsoft binaries, no .appv/OPC compatibility claimed.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

// ---------- App-V shape ----------

#[derive(Debug, Default, Clone, PartialEq)]
pub struct PackageManifest {
    pub name: String,
    pub id: String,
    pub version: String,
    pub entry: String,
    /// virtual path -> (stream block, size) ; block 0 = primary feature
    pub files: BTreeMap<String, (u32, u64)>,
    /// opaque dirs hide the root view underneath (App-V opaque)
    pub opaque_dirs: Vec<String>,
    /// registry key -> value (tokenized in real App-V; plain here)
    pub registry: BTreeMap<String, String>,
    pub shortcuts: Vec<String>,
    pub file_type_associations: Vec<String>,
    pub settings: BTreeMap<String, String>,
}

/// Manifest text format, one `key=value` per line:
/// name/id/version/entry, file=<path>:<block>:<size>,
/// opaque=<dir>, reg=<key>=<value>, shortcut=, fta=, setting=<k>=<v>
pub fn parse_manifest(text: &str) -> Result<PackageManifest, String> {
    let mut m = PackageManifest::default();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (k, v) = line
            .split_once('=')
            .ok_or_else(|| format!("line {}: no '='", n + 1))?;
        match k {
            "name" => m.name = v.into(),
            "id" => m.id = v.into(),
            "version" => m.version = v.into(),
            "entry" => m.entry = v.into(),
            "file" => {
                let mut p = v.rsplitn(3, ':');
                let size: u64 = p.next().unwrap_or("0").parse().map_err(|_| "bad size")?;
                let block: u32 = p.next().unwrap_or("0").parse().map_err(|_| "bad block")?;
                let path = p.next().ok_or("bad file")?.to_string();
                m.files.insert(path, (block, size));
            }
            "opaque" => m.opaque_dirs.push(v.into()),
            "reg" => {
                let (rk, rv) = v.split_once('=').ok_or("bad reg")?;
                m.registry.insert(rk.into(), rv.into());
            }
            "shortcut" => m.shortcuts.push(v.into()),
            "fta" => m.file_type_associations.push(v.into()),
            "setting" => {
                let (sk, sv) = v.split_once('=').ok_or("bad setting")?;
                m.settings.insert(sk.into(), sv.into());
            }
            other => return Err(format!("line {}: unknown key {other}", n + 1)),
        }
    }
    if m.name.is_empty() || m.id.is_empty() || m.entry.is_empty() {
        return Err("manifest needs name, id, entry".into());
    }
    Ok(m)
}

/// Dynamic configuration precedence: user config read last wins,
/// then deployment config, then manifest defaults.
pub fn effective_settings(
    m: &PackageManifest,
    deployment: &BTreeMap<String, String>,
    user: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut out = m.settings.clone();
    out.extend(deployment.iter().map(|(k, v)| (k.clone(), v.clone())));
    out.extend(user.iter().map(|(k, v)| (k.clone(), v.clone())));
    out
}

#[derive(Debug, PartialEq)]
pub enum ViewHit {
    Package,
    Root,
    HiddenByOpaque,
    Absent,
}

/// Isolated view over the one root: package file wins; under an
/// opaque dir the root is hidden; otherwise root shows through.
pub fn resolve_file(m: &PackageManifest, root_files: &[&str], path: &str) -> ViewHit {
    if m.files.contains_key(path) {
        return ViewHit::Package;
    }
    let opaque = m
        .opaque_dirs
        .iter()
        .any(|d| path == d || path.starts_with(&format!("{d}\\")));
    if opaque {
        return ViewHit::HiddenByOpaque;
    }
    if root_files.contains(&path) {
        ViewHit::Root
    } else {
        ViewHit::Absent
    }
}

pub fn resolve_registry<'a>(
    m: &'a PackageManifest,
    root: &'a BTreeMap<String, String>,
    key: &str,
) -> Option<&'a str> {
    m.registry.get(key).or_else(|| root.get(key)).map(|s| s.as_str())
}

/// Streaming shape: bytes needed to launch = primary block only.
pub fn launch_bytes(m: &PackageManifest) -> u64 {
    m.files.values().filter(|(b, _)| *b == 0).map(|(_, s)| s).sum()
}

// ---------- UE-V shape ----------

#[derive(Debug, Clone, PartialEq)]
pub struct SettingsTemplate {
    pub app: String,
    pub registry_keys: Vec<String>, // HKCU only
    pub roaming_files: Vec<String>, // under AppData\Roaming only
    pub apply_on: String,           // "start" (app) or "logon" (windows)
}

pub fn validate_template(t: &SettingsTemplate) -> Result<(), String> {
    for k in &t.registry_keys {
        if !k.starts_with("HKEY_CURRENT_USER\\") {
            return Err(format!("UE-V syncs HKCU only, rejected {k}"));
        }
    }
    for f in &t.roaming_files {
        if f.contains("..") || f.starts_with('\\') || f.contains(':') {
            return Err(format!("roaming file must be relative, rejected {f}"));
        }
    }
    if t.apply_on != "start" && t.apply_on != "logon" {
        return Err("apply_on must be start or logon".into());
    }
    Ok(())
}

/// Capture (app close) -> store; apply (app start / logon) -> root.
/// Registry modeled as `registry.txt` key=value lines in the root,
/// roaming files under `AppData/Roaming/` in the root. Profile name
/// is carried in the store and must match on apply: no fresh user.
pub fn capture_settings(
    t: &SettingsTemplate,
    profile: &str,
    root: &Path,
    store: &Path,
) -> Result<usize, String> {
    validate_template(t)?;
    fs::create_dir_all(store).map_err(|e| e.to_string())?;
    fs::write(store.join("profile.txt"), profile).map_err(|e| e.to_string())?;
    let reg = read_kv(&root.join("registry.txt"));
    let mut saved = BTreeMap::new();
    for k in &t.registry_keys {
        if let Some(v) = reg.get(k) {
            saved.insert(k.clone(), v.clone());
        }
    }
    write_kv(&store.join("registry.txt"), &saved)?;
    let mut n = saved.len();
    for f in &t.roaming_files {
        let src = root.join("AppData/Roaming").join(f);
        if src.exists() {
            let dst = store.join("Roaming").join(f);
            if let Some(p) = dst.parent() {
                fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            fs::copy(&src, &dst).map_err(|e| e.to_string())?;
            n += 1;
        }
    }
    Ok(n)
}

pub fn apply_settings(
    t: &SettingsTemplate,
    profile: &str,
    store: &Path,
    root: &Path,
) -> Result<usize, String> {
    validate_template(t)?;
    let stored = fs::read_to_string(store.join("profile.txt")).map_err(|e| e.to_string())?;
    if stored.trim() != profile {
        return Err(format!(
            "profile mismatch: store is {}, refusing fresh-user apply to {profile}",
            stored.trim()
        ));
    }
    let mut reg = read_kv(&root.join("registry.txt"));
    let saved = read_kv(&store.join("registry.txt"));
    let mut n = 0;
    for k in &t.registry_keys {
        if let Some(v) = saved.get(k) {
            reg.insert(k.clone(), v.clone());
            n += 1;
        }
    }
    write_kv(&root.join("registry.txt"), &reg)?;
    for f in &t.roaming_files {
        let src = store.join("Roaming").join(f);
        if src.exists() {
            let dst = root.join("AppData/Roaming").join(f);
            if let Some(p) = dst.parent() {
                fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            fs::copy(&src, &dst).map_err(|e| e.to_string())?;
            n += 1;
        }
    }
    Ok(n)
}

fn read_kv(p: &Path) -> BTreeMap<String, String> {
    fs::read_to_string(p)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}
fn write_kv(p: &Path, m: &BTreeMap<String, String>) -> Result<(), String> {
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text: String = m.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
    fs::write(p, text).map_err(|e| e.to_string())
}


#[cfg(test)]
mod tests {
    use super::*;
    const MANIFEST: &str = "name=WordPad\nid={11111111-2222-3333-4444-555555555555}\nversion=1.0\nentry=C:\\Program Files\\WordPad\\wordpad.exe\nfile=C:\\Program Files\\WordPad\\wordpad.exe:0:409600\nfile=C:\\Program Files\\WordPad\\help.chm:1:2097152\nopaque=C:\\Program Files\\WordPad\\plugins\nreg=HKEY_CURRENT_USER\\Software\\WordPad\\Theme=Olive\nshortcut=Programs\\WordPad\nfta=.rtf\nsetting=theme=classic\n";
    #[test]
    fn manifest_view_and_precedence() {
        let m = parse_manifest(MANIFEST).unwrap();
        assert_eq!(launch_bytes(&m), 409600);
        let root = ["C:\\Windows\\notepad.exe", "C:\\Program Files\\WordPad\\plugins\\old.dll"];
        assert_eq!(resolve_file(&m, &root, "C:\\Program Files\\WordPad\\wordpad.exe"), ViewHit::Package);
        assert_eq!(resolve_file(&m, &root, "C:\\Windows\\notepad.exe"), ViewHit::Root);
        assert_eq!(resolve_file(&m, &root, "C:\\Program Files\\WordPad\\plugins\\old.dll"), ViewHit::HiddenByOpaque);
        let dep = BTreeMap::from([("theme".into(), "luna".into())]);
        let user = BTreeMap::from([("theme".into(), "olive".into())]);
        assert_eq!(effective_settings(&m, &dep, &user)["theme"], "olive");
        assert_eq!(effective_settings(&m, &dep, &BTreeMap::new())["theme"], "luna");
    }
    #[test]
    fn uev_round_trip_preserves_profile() {
        let base = std::env::temp_dir().join(format!("mdop-uev-{}", std::process::id()));
        let (a, b, store) = (base.join("a"), base.join("b"), base.join("store"));
        fs::create_dir_all(a.join("AppData/Roaming/WordPad")).unwrap();
        fs::create_dir_all(&b).unwrap();
        fs::write(a.join("registry.txt"), "HKEY_CURRENT_USER\\Software\\WordPad\\Theme=Olive\n").unwrap();
        fs::write(a.join("AppData/Roaming/WordPad/prefs.ini"), "font=Tahoma\n").unwrap();
        let t = SettingsTemplate { app: "WordPad".into(), registry_keys: vec!["HKEY_CURRENT_USER\\Software\\WordPad\\Theme".into()], roaming_files: vec!["WordPad/prefs.ini".into()], apply_on: "start".into() };
        assert_eq!(capture_settings(&t, "Mikal Walton", &a, &store).unwrap(), 2);
        assert_eq!(apply_settings(&t, "Mikal Walton", &store, &b).unwrap(), 2);
        assert_eq!(fs::read_to_string(b.join("AppData/Roaming/WordPad/prefs.ini")).unwrap(), "font=Tahoma\n");
        assert!(apply_settings(&t, "Someone Else", &store, &b).is_err());
        let bad = SettingsTemplate { registry_keys: vec!["HKEY_LOCAL_MACHINE\\Software\\X".into()], ..t.clone() };
        assert!(validate_template(&bad).is_err());
        fs::remove_dir_all(&base).ok();
    }
}
