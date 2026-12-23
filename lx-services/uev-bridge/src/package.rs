//! Settings package: capture from a profile, apply to a profile.
//!
//! Layout (a directory, so virtio-fs / a shared folder can carry
//! it between Linux host and NK guest as-is):
//! ```text
//! <package>/manifest.txt   format, template id/name/version, ts
//! <package>/registry.tsv   path<TAB>name<TAB>type<TAB>hex lines
//! <package>/files/<rel>    AppData\Roaming-relative file tree
//! ```
//! Profile root layout: `<profile>/AppData/Roaming/...` for files
//! (the Windows profile shape, mapped onto a Linux directory) and
//! the registry behind a `RegistryBackend`. Last-write-wins: the
//! manifest carries a capture timestamp; apply refuses a package
//! older than the last one applied to that profile (recorded in
//! `<profile>/.uev-bridge/<template-id>.applied`) unless forced.
//! Equal timestamps apply (idempotent re-apply).
//!
//! Apply re-validates everything in the package against the same
//! exclusions as template parsing — a hand-edited or hostile
//! package cannot write HKLM or escape Roaming. Violations are
//! skipped and recorded, never silently applied.

use crate::registry::{parse_values, serialize_values, Error, RegEntryValue, RegistryBackend, Result};
use crate::template::{clean_rel, mask_matches, normalize_registry_path, Rejected, Template};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub template_id: String,
    pub template_name: String,
    pub template_version: u32,
    /// Capture time, seconds since epoch (caller-supplied so tests
    /// and the seat clock stay deterministic).
    pub timestamp: u64,
}

#[derive(Clone, Debug, Default)]
pub struct CaptureReport {
    pub manifest: Option<Manifest>,
    pub registry_values: usize,
    pub files: usize,
    pub rejected: Vec<Rejected>,
    /// Template locations that simply had no data (normal).
    pub missing: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ApplyReport {
    pub manifest: Option<Manifest>,
    pub registry_values: usize,
    pub files: usize,
    pub rejected: Vec<Rejected>,
}

fn roaming_root(profile_root: &Path) -> PathBuf {
    profile_root.join("AppData").join("Roaming")
}

fn rel_to_fs(base: &Path, rel: &str) -> PathBuf {
    let mut p = base.to_path_buf();
    for c in rel.split('\\').filter(|c| !c.is_empty()) {
        p.push(c);
    }
    p
}

fn write_manifest(dir: &Path, m: &Manifest) -> Result<()> {
    let text = format!(
        "format=1\ntemplate_id={}\ntemplate_name={}\ntemplate_version={}\ntimestamp={}\n",
        m.template_id, m.template_name, m.template_version, m.timestamp
    );
    std::fs::write(dir.join("manifest.txt"), text)?;
    Ok(())
}

pub fn read_manifest(dir: &Path) -> Result<Manifest> {
    let text = std::fs::read_to_string(dir.join("manifest.txt"))?;
    let get = |k: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(&format!("{k}=")))
            .map(|v| v.trim().to_string())
    };
    if get("format").as_deref() != Some("1") {
        return Err(Error::Invalid("settings package format != 1".into()));
    }
    Ok(Manifest {
        template_id: get("template_id").filter(|s| !s.is_empty())
            .ok_or_else(|| Error::Invalid("manifest missing template_id".into()))?,
        template_name: get("template_name").unwrap_or_default(),
        template_version: get("template_version").and_then(|v| v.parse().ok()).unwrap_or(0),
        timestamp: get("timestamp").and_then(|v| v.parse().ok())
            .ok_or_else(|| Error::Invalid("manifest missing/invalid timestamp".into()))?,
    })
}

/// Capture the template's locations from `profile_root` +
/// `backend` into a fresh package directory.
pub fn capture<B: RegistryBackend>(
    profile_root: &Path,
    template: &Template,
    backend: &mut B,
    package_dir: &Path,
    timestamp: u64,
) -> Result<CaptureReport> {
    std::fs::create_dir_all(package_dir.join("files"))?;
    let mut report = CaptureReport { rejected: template.rejected.clone(), ..Default::default() };

    // Registry
    let mut values: Vec<RegEntryValue> = Vec::new();
    for setting in &template.registry {
        let mut got: Vec<RegEntryValue> = Vec::new();
        if setting.names.is_empty() {
            got = backend.list_under(&setting.path, setting.recursive)?;
        } else {
            for name in &setting.names {
                match backend.get(&setting.path, name)? {
                    Some(value) => got.push(RegEntryValue {
                        path: setting.path.clone(),
                        name: name.clone(),
                        value,
                    }),
                    None => report.missing.push(format!("{}\\{name}", setting.path)),
                }
            }
        }
        for e in got {
            let excluded = setting.exclude_names.iter().any(|n| n.eq_ignore_ascii_case(&e.name))
                || setting.exclude_paths.iter().any(|p| {
                    e.path.eq_ignore_ascii_case(p)
                        || e.path.to_ascii_lowercase().starts_with(&format!("{}\\", p.to_ascii_lowercase()))
                });
            if !excluded {
                values.push(e);
            }
        }
    }
    values.sort_by(|a, b| (&a.path, &a.name).cmp(&(&b.path, &b.name)));
    values.dedup_by(|a, b| a.path.eq_ignore_ascii_case(&b.path) && a.name.eq_ignore_ascii_case(&b.name));
    std::fs::write(package_dir.join("registry.tsv"), serialize_values(&values)?)?;
    report.registry_values = values.len();

    // Files
    let roaming = roaming_root(profile_root);
    for setting in &template.files {
        let src = rel_to_fs(&roaming, &setting.rel);
        if !src.exists() {
            report.missing.push(format!("AppData\\Roaming\\{}", setting.rel));
            continue;
        }
        let mut found: Vec<PathBuf> = Vec::new();
        collect_files(&src, setting.recursive, &mut found)?;
        for file in found {
            let rel_fs = file.strip_prefix(&roaming).unwrap_or(&file);
            let rel = rel_fs.to_string_lossy().replace('/', "\\");
            let fname = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if !setting.masks.is_empty() && !setting.masks.iter().any(|m| mask_matches(m, &fname)) {
                continue;
            }
            if setting.exclude_masks.iter().any(|m| mask_matches(m, &fname))
                || setting.exclude_rels.iter().any(|r| rel.eq_ignore_ascii_case(r))
            {
                continue;
            }
            let dst = rel_to_fs(&package_dir.join("files"), &rel);
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(&file, &dst)?;
            report.files += 1;
        }
    }

    let manifest = Manifest {
        template_id: template.id.clone(),
        template_name: template.name.clone(),
        template_version: template.version,
        timestamp,
    };
    write_manifest(package_dir, &manifest)?;
    report.manifest = Some(manifest);
    Ok(report)
}

fn collect_files(path: &Path, recursive: bool, out: &mut Vec<PathBuf>) -> Result<()> {
    if path.is_file() {
        out.push(path.to_path_buf());
        return Ok(());
    }
    // Directory: UE-V non-recursive still takes files at this
    // level; recursive descends. Symlinks are not followed
    // (fail closed against escaping the profile).
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let ft = entry.file_type()?;
        if ft.is_file() {
            out.push(entry.path());
        } else if ft.is_dir() && recursive {
            collect_files(&entry.path(), recursive, out)?;
        }
    }
    out.sort();
    Ok(())
}

fn applied_state_path(profile_root: &Path, template_id: &str) -> PathBuf {
    // Template IDs are IDString (no path separators) per schema;
    // sanitize anyway so a hostile manifest can't traverse.
    let safe: String = template_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    profile_root.join(".uev-bridge").join(format!("{safe}.applied"))
}

/// Apply a package to `profile_root` + `backend`.
/// Last-write-wins on manifest timestamp unless `force`.
pub fn apply<B: RegistryBackend>(
    package_dir: &Path,
    profile_root: &Path,
    backend: &mut B,
    force: bool,
) -> Result<ApplyReport> {
    let manifest = read_manifest(package_dir)?;
    let state_path = applied_state_path(profile_root, &manifest.template_id);
    if !force {
        if let Ok(prev) = std::fs::read_to_string(&state_path) {
            if let Ok(applied_ts) = prev.trim().parse::<u64>() {
                if manifest.timestamp < applied_ts {
                    return Err(Error::OlderPackage {
                        package_ts: manifest.timestamp,
                        applied_ts,
                    });
                }
            }
        }
    }
    let mut report = ApplyReport { manifest: Some(manifest.clone()), ..Default::default() };

    // Registry, re-validated against exclusions.
    let reg_text = std::fs::read_to_string(package_dir.join("registry.tsv")).unwrap_or_default();
    for e in parse_values(&reg_text)? {
        match normalize_registry_path(&e.path) {
            Ok(path) if path.eq_ignore_ascii_case(&e.path) => {
                backend.set(&e.path, &e.name, &e.value)?;
                report.registry_values += 1;
            }
            Ok(_) => report.rejected.push(Rejected {
                raw: e.path.clone(),
                reason: "package registry path not in normalized HKCU form".into(),
            }),
            Err(reason) => report.rejected.push(Rejected { raw: e.path.clone(), reason }),
        }
    }

    // Files, re-validated: every package file must land inside
    // AppData\Roaming with a clean relative path.
    let files_root = package_dir.join("files");
    let roaming = roaming_root(profile_root);
    if files_root.is_dir() {
        let mut found = Vec::new();
        collect_files(&files_root, true, &mut found)?;
        for file in found {
            let rel_fs = file.strip_prefix(&files_root).unwrap_or(&file).to_path_buf();
            let rel = rel_fs.to_string_lossy().replace('/', "\\");
            match clean_rel(&rel) {
                Ok(clean) if !clean.is_empty() => {
                    let dst = rel_to_fs(&roaming, &clean);
                    if let Some(parent) = dst.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    std::fs::copy(&file, &dst)?;
                    report.files += 1;
                }
                Ok(_) => {}
                Err(reason) => report.rejected.push(Rejected { raw: rel, reason }),
            }
        }
    }

    if let Some(parent) = state_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&state_path, format!("{}\n", manifest.timestamp))?;
    Ok(report)
}
