//! Wine Mono RuntimePath resolution (SDD Phase 3/5 shape).
//!
//! Order, first existing candidate wins:
//! 1. Registry `HKCU\Software\Wine\Mono` value `RuntimePath`
//!    (Wine's own override; may be a Unix path or a Windows path
//!    like `C:\windows\mono\mono-2.0` / `Z:\...`, mapped into the
//!    prefix).
//! 2. `<prefix>/share/wine/mono/wine-mono-<ver>` — scan, highest
//!    version wins (shared Mono install in the prefix).
//! 3. `<prefix>/drive_c/windows/mono/mono-2.0` — the in-prefix
//!    `c:\windows\mono\mono-2.0` layout Wine Mono's MSI creates.
//! 4. Env fallbacks: `MONO_PATH` (first `:` entry that exists),
//!    then `WINEDATADIR` (`$WINEDATADIR/mono/wine-mono-<ver>` and
//!    `$WINEDATADIR/wine/mono/wine-mono-<ver>` scans).
//!
//! Pure over injected probes (`exists`, `list_dir`, `env`) so the
//! order is unit-tested without a Mono payload — which matters,
//! because this container has none (see README). `resolve_mono_fs`
//! wires the real filesystem/env for production.

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonoSource {
    Registry,
    PrefixShare,
    DriveCWindows,
    MonoPathEnv,
    WineDataDirEnv,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonoResolution {
    pub path: PathBuf,
    pub source: MonoSource,
}

/// Map a Windows path into the prefix: `C:\...` -> drive_c,
/// `Z:\...` -> filesystem root (Wine's default Z: mapping).
/// Unix paths pass through. Anything else returns None.
pub fn windows_to_prefix_path(value: &str, prefix: &Path) -> Option<PathBuf> {
    let v = value.trim().trim_matches('"');
    if v.starts_with('/') {
        return Some(PathBuf::from(v));
    }
    let b = v.as_bytes();
    if b.len() >= 3 && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') {
        let rest = v[3..].replace('\\', "/");
        return match (b[0] as char).to_ascii_lowercase() {
            'c' => Some(prefix.join("drive_c").join(rest)),
            'z' => Some(PathBuf::from("/").join(rest)),
            _ => None,
        };
    }
    None
}

/// `wine-mono-9.4.0` -> [9,4,0]; non-matching names -> None.
pub fn wine_mono_version(dir_name: &str) -> Option<Vec<u64>> {
    let rest = dir_name.strip_prefix("wine-mono-")?;
    let mut parts = Vec::new();
    for p in rest.split('.') {
        parts.push(p.parse::<u64>().ok()?);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts)
    }
}

fn best_wine_mono(
    dir: &Path,
    exists: &dyn Fn(&Path) -> bool,
    list_dir: &dyn Fn(&Path) -> Vec<String>,
) -> Option<PathBuf> {
    let mut best: Option<(Vec<u64>, PathBuf)> = None;
    for name in list_dir(dir) {
        if let Some(ver) = wine_mono_version(&name) {
            let candidate = dir.join(&name);
            if exists(&candidate) && best.as_ref().map(|(bv, _)| ver > *bv).unwrap_or(true) {
                best = Some((ver, candidate));
            }
        }
    }
    best.map(|(_, p)| p)
}

pub fn resolve_mono(
    registry_runtime_path: Option<&str>,
    prefix: &Path,
    env: &dyn Fn(&str) -> Option<String>,
    exists: &dyn Fn(&Path) -> bool,
    list_dir: &dyn Fn(&Path) -> Vec<String>,
) -> Option<MonoResolution> {
    // 1. Registry override. A set-but-missing RuntimePath does not
    //    win; resolution falls through (Wine would fail the .NET
    //    load — the bridge prefers a working runtime and the
    //    caller can log source != Registry to spot the stale key).
    if let Some(raw) = registry_runtime_path {
        if let Some(p) = windows_to_prefix_path(raw, prefix) {
            if exists(&p) {
                return Some(MonoResolution { path: p, source: MonoSource::Registry });
            }
        }
    }
    // 2. Shared install under the prefix.
    let share_mono = prefix.join("share").join("wine").join("mono");
    if let Some(p) = best_wine_mono(&share_mono, exists, list_dir) {
        return Some(MonoResolution { path: p, source: MonoSource::PrefixShare });
    }
    // 3. c:\windows\mono\mono-2.0 inside drive_c.
    let drive_c = prefix.join("drive_c").join("windows").join("mono").join("mono-2.0");
    if exists(&drive_c) {
        return Some(MonoResolution { path: drive_c, source: MonoSource::DriveCWindows });
    }
    // 4a. MONO_PATH.
    if let Some(mp) = env("MONO_PATH") {
        for entry in mp.split(':').filter(|s| !s.is_empty()) {
            let p = PathBuf::from(entry);
            if exists(&p) {
                return Some(MonoResolution { path: p, source: MonoSource::MonoPathEnv });
            }
        }
    }
    // 4b. WINEDATADIR.
    if let Some(dd) = env("WINEDATADIR") {
        let base = PathBuf::from(dd);
        for dir in [base.join("mono"), base.join("wine").join("mono")] {
            if let Some(p) = best_wine_mono(&dir, exists, list_dir) {
                return Some(MonoResolution { path: p, source: MonoSource::WineDataDirEnv });
            }
        }
    }
    None
}

/// Real-filesystem wiring. Registry value comes from the caller's
/// backend (`HKCU\Software\Wine\Mono` / `RuntimePath`).
pub fn resolve_mono_fs(registry_runtime_path: Option<&str>, prefix: &Path) -> Option<MonoResolution> {
    resolve_mono(
        registry_runtime_path,
        prefix,
        &|k| std::env::var(k).ok(),
        &|p| p.is_dir(),
        &|d| {
            std::fs::read_dir(d)
                .map(|rd| {
                    rd.filter_map(|e| e.ok())
                        .map(|e| e.file_name().to_string_lossy().into_owned())
                        .collect()
                })
                .unwrap_or_default()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn probe(existing: &[&str]) -> (impl Fn(&Path) -> bool, impl Fn(&Path) -> Vec<String>) {
        let set: HashSet<PathBuf> = existing.iter().map(PathBuf::from).collect();
        let set2 = set.clone();
        (
            move |p: &Path| set.contains(p),
            move |d: &Path| {
                set2.iter()
                    .filter(|p| p.parent() == Some(d))
                    .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                    .collect()
            },
        )
    }

    const PREFIX: &str = "/srv/nk-share/wineprefix";

    #[test]
    fn registry_wins_over_everything() {
        let (exists, list) = probe(&[
            "/opt/mono-custom",
            "/srv/nk-share/wineprefix/share/wine/mono/wine-mono-9.4.0",
        ]);
        let r = resolve_mono(Some("/opt/mono-custom"), Path::new(PREFIX), &|_| None, &exists, &list).unwrap();
        assert_eq!(r.source, MonoSource::Registry);
        assert_eq!(r.path, PathBuf::from("/opt/mono-custom"));
    }

    #[test]
    fn registry_windows_path_maps_into_drive_c() {
        let (exists, list) = probe(&["/srv/nk-share/wineprefix/drive_c/windows/mono/mono-2.0"]);
        let r = resolve_mono(
            Some(r"C:\windows\mono\mono-2.0"),
            Path::new(PREFIX),
            &|_| None,
            &exists,
            &list,
        )
        .unwrap();
        assert_eq!(r.source, MonoSource::Registry);
    }

    #[test]
    fn stale_registry_falls_through_to_highest_share_version() {
        let (exists, list) = probe(&[
            "/srv/nk-share/wineprefix/share/wine/mono/wine-mono-8.1.0",
            "/srv/nk-share/wineprefix/share/wine/mono/wine-mono-9.4.0",
            "/srv/nk-share/wineprefix/share/wine/mono/wine-mono-9.10.0",
            "/srv/nk-share/wineprefix/share/wine/mono/not-mono",
        ]);
        let r = resolve_mono(Some("/gone"), Path::new(PREFIX), &|_| None, &exists, &list).unwrap();
        assert_eq!(r.source, MonoSource::PrefixShare);
        assert!(r.path.ends_with("wine-mono-9.10.0"), "{:?}", r.path);
    }

    #[test]
    fn drive_c_then_env_order() {
        let (exists, list) = probe(&[
            "/srv/nk-share/wineprefix/drive_c/windows/mono/mono-2.0",
            "/usr/lib/mono",
        ]);
        let env = |k: &str| (k == "MONO_PATH").then(|| "/nope:/usr/lib/mono".to_string());
        let r = resolve_mono(None, Path::new(PREFIX), &env, &exists, &list).unwrap();
        assert_eq!(r.source, MonoSource::DriveCWindows);

        let (exists, list) = probe(&["/usr/lib/mono", "/usr/share/wine/mono/wine-mono-9.0.0"]);
        let env = |k: &str| match k {
            "MONO_PATH" => Some("/usr/lib/mono".into()),
            "WINEDATADIR" => Some("/usr/share/wine".into()),
            _ => None,
        };
        let r = resolve_mono(None, Path::new(PREFIX), &env, &exists, &list).unwrap();
        assert_eq!(r.source, MonoSource::MonoPathEnv);

        let env = |k: &str| (k == "WINEDATADIR").then(|| "/usr/share/wine".to_string());
        let r = resolve_mono(None, Path::new(PREFIX), &env, &exists, &list).unwrap();
        assert_eq!(r.source, MonoSource::WineDataDirEnv);
        assert!(r.path.ends_with("wine-mono-9.0.0"));
    }

    #[test]
    fn nothing_anywhere_is_none_not_fake() {
        let (exists, list) = probe(&[]);
        assert!(resolve_mono(None, Path::new(PREFIX), &|_| None, &exists, &list).is_none());
        assert_eq!(wine_mono_version("wine-mono-9.4.0"), Some(vec![9, 4, 0]));
        assert_eq!(wine_mono_version("wine-mono-x"), None);
    }
}
