//! End-to-end membrane tests: template -> capture -> package ->
//! apply to a fresh profile; last-write-wins; hostile package;
//! file backend persistence; seat backend named-value capture.

use lx_uev_bridge::registry::{Error, RegValue, RegistryBackend};
use lx_uev_bridge::{apply, capture, parse_template, FileBackend, MemoryBackend};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn tmpdir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("uev-bridge-{}-{tag}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const TEMPLATE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<SettingsLocationTemplate xmlns="https://schemas.microsoft.com/UserExperienceVirtualization/2012/SettingsLocationTemplate">
  <Name>Example App</Name><ID>ExampleApp</ID><Version>3</Version>
  <Processes><Process><Filename>example.exe</Filename></Process></Processes>
  <Settings>
    <Registry><Path Recursive="true">Software\Example\Settings</Path>
      <Exclude><Name>SessionToken</Name></Exclude></Registry>
    <Registry><Path>HKCU\Software\Example\Window</Path><Name>Width</Name></Registry>
    <Registry><Path>HKLM\Software\Example</Path></Registry>
    <File><Root><EnvironmentVariable>AppData</EnvironmentVariable></Root>
      <Path Recursive="true">Example</Path><FileMask>*.json</FileMask></File>
  </Settings>
</SettingsLocationTemplate>"#;

fn seed_profile(root: &PathBuf, backend: &mut MemoryBackend) {
    backend.set(r"HKCU\Software\Example\Settings", "Theme", &RegValue::sz("dark")).unwrap();
    backend.set(r"HKCU\Software\Example\Settings", "SessionToken", &RegValue::sz("secret")).unwrap();
    backend.set(r"HKCU\Software\Example\Settings\Sub", "Level", &RegValue::dword(7)).unwrap();
    backend.set(r"HKCU\Software\Example\Window", "Width", &RegValue::dword(1280)).unwrap();
    backend.set(r"HKCU\Software\Example\Window", "Height", &RegValue::dword(720)).unwrap();
    let roaming = root.join("AppData/Roaming/Example");
    std::fs::create_dir_all(roaming.join("nested")).unwrap();
    std::fs::write(roaming.join("cfg.json"), b"{\"a\":1}").unwrap();
    std::fs::write(roaming.join("nested/deep.json"), b"{\"b\":2}").unwrap();
    std::fs::write(roaming.join("ignore.tmp"), b"nope").unwrap();
}

#[test]
fn capture_apply_roundtrip_between_profiles() {
    let src = tmpdir("src");
    let dst = tmpdir("dst");
    let pkg = tmpdir("pkg");
    let template = parse_template(TEMPLATE).unwrap();
    let mut src_reg = MemoryBackend::new();
    seed_profile(&src, &mut src_reg);

    let cap = capture(&src, &template, &mut src_reg, &pkg, 1_700_000_000).unwrap();
    assert_eq!(cap.registry_values, 3, "Theme, Sub\\Level, Width (token excluded, Height not in template)");
    assert_eq!(cap.files, 2, "cfg.json + nested/deep.json, .tmp masked out");
    assert_eq!(cap.rejected.len(), 1, "HKLM entry rejected at parse");
    assert!(pkg.join("manifest.txt").exists());
    assert!(pkg.join("files/Example/cfg.json").exists());

    let mut dst_reg = MemoryBackend::new();
    let app = apply(&pkg, &dst, &mut dst_reg, false).unwrap();
    assert_eq!(app.registry_values, 3);
    assert_eq!(app.files, 2);
    assert_eq!(
        dst_reg.get(r"HKCU\Software\Example\Settings", "Theme").unwrap().unwrap().as_sz().unwrap(),
        "dark"
    );
    assert!(dst_reg.get(r"HKCU\Software\Example\Settings", "SessionToken").unwrap().is_none());
    assert_eq!(
        std::fs::read(dst.join("AppData/Roaming/Example/nested/deep.json")).unwrap(),
        b"{\"b\":2}"
    );
    assert!(!dst.join("AppData/Roaming/Example/ignore.tmp").exists());
}

#[test]
fn last_write_wins_refuses_older_unless_forced() {
    let src = tmpdir("src");
    let dst = tmpdir("dst");
    let pkg_new = tmpdir("pkg-new");
    let pkg_old = tmpdir("pkg-old");
    let template = parse_template(TEMPLATE).unwrap();
    let mut src_reg = MemoryBackend::new();
    seed_profile(&src, &mut src_reg);
    capture(&src, &template, &mut src_reg, &pkg_new, 2000).unwrap();
    capture(&src, &template, &mut src_reg, &pkg_old, 1000).unwrap();

    let mut dst_reg = MemoryBackend::new();
    apply(&pkg_new, &dst, &mut dst_reg, false).unwrap();
    // Equal timestamp re-applies (idempotent).
    apply(&pkg_new, &dst, &mut dst_reg, false).unwrap();
    // Older refused...
    match apply(&pkg_old, &dst, &mut dst_reg, false) {
        Err(Error::OlderPackage { package_ts: 1000, applied_ts: 2000 }) => {}
        other => panic!("want OlderPackage, got {other:?}"),
    }
    // ...unless forced.
    apply(&pkg_old, &dst, &mut dst_reg, true).unwrap();
}

#[test]
fn hostile_package_cannot_write_hklm_or_escape_roaming() {
    let dst = tmpdir("dst");
    let pkg = tmpdir("pkg");
    std::fs::create_dir_all(pkg.join("files/LocalLow")).unwrap();
    std::fs::write(
        pkg.join("manifest.txt"),
        "format=1\ntemplate_id=Evil\ntemplate_name=Evil\ntemplate_version=1\ntimestamp=5000\n",
    )
    .unwrap();
    // HKLM value + one good HKCU value (hex "ok" = 6f6b)
    std::fs::write(
        pkg.join("registry.tsv"),
        "HKLM\\Software\\Bad\tX\t1\t6f6b\nHKCU\\Software\\Good\tY\t1\t6f6b\n",
    )
    .unwrap();
    std::fs::write(pkg.join("files/LocalLow/evil.txt"), b"evil").unwrap();
    std::fs::write(pkg.join("files/good.txt"), b"good").unwrap();

    let mut dst_reg = MemoryBackend::new();
    let app = apply(&pkg, &dst, &mut dst_reg, false).unwrap();
    assert_eq!(app.registry_values, 1);
    assert_eq!(app.files, 1);
    assert_eq!(app.rejected.len(), 2, "{:?}", app.rejected);
    assert!(dst_reg.get(r"HKLM\Software\Bad", "X").unwrap().is_none());
    assert!(!dst.join("AppData/Roaming/LocalLow/evil.txt").exists());
    assert!(dst.join("AppData/Roaming/good.txt").exists());
}

#[test]
fn file_backend_persists_across_reopen() {
    let dir = tmpdir("filebe");
    let path = dir.join("registry.tsv");
    {
        let mut b = FileBackend::open(&path).unwrap();
        b.set(r"HKCU\Software\Wine\Mono", "RuntimePath", &RegValue::sz("/srv/mono")).unwrap();
    }
    let mut b = FileBackend::open(&path).unwrap();
    assert_eq!(
        b.get(r"HKCU\Software\Wine\Mono", "RuntimePath").unwrap().unwrap().as_sz().unwrap(),
        "/srv/mono"
    );
    assert_eq!(b.list_under(r"HKCU\Software\Wine", true).unwrap().len(), 1);
}

#[test]
fn capture_with_missing_locations_is_reported_not_fatal() {
    let src = tmpdir("empty-src");
    let pkg = tmpdir("pkg");
    let template = parse_template(TEMPLATE).unwrap();
    let mut reg = MemoryBackend::new();
    let cap = capture(&src, &template, &mut reg, &pkg, 42).unwrap();
    assert_eq!(cap.registry_values, 0);
    assert_eq!(cap.files, 0);
    assert!(!cap.missing.is_empty());
}
