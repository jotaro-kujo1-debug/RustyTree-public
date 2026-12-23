//! One integration run twisting every stage; second run applies
//! the captured package pre-launch (the UE-V/App-V knot).

use rope_launch::{default_template, run_rope, RopeConfig};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn tmpdir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("rope-{}-{tag}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn cfg(work: &PathBuf, package_in: Option<PathBuf>) -> RopeConfig {
    RopeConfig {
        exe_name: "oldgame.exe".into(),
        bin_file_version: Some((1 << 48) | (2 << 32)),
        sdb_path: None,
        layers: Some("~ RUNASADMIN WINXPSP3".into()),
        template_xml: default_template("oldgame.exe"),
        package_in,
        package_out: work.join("package-out"),
        profile_root: work.join("profile"),
        wine_prefix: None,
        dotnet_exe: None,
        fence_id: 79,
        timestamp: 1_700_000_000,
    }
}

#[test]
fn rope_end_to_end_then_apply_on_next_start() {
    let work = tmpdir("e2e");
    let rep = run_rope(&cfg(&work, None)).unwrap();
    assert!(rep.base_untouched, "virtual writes must not touch base");
    assert!(!rep.fixes.is_empty(), "layers must produce fixes");
    assert!(rep.fixes.iter().any(|f| f.action.to_string().contains("elevate")));
    assert!(rep.captured_values >= 2, "plan + RuntimePath captured: {}", rep.captured_values);
    assert_eq!(rep.fence_completed, 1);
    assert!(rep.render().contains("rope: COMPLETE"));

    // Second process-start: captured package applies pre-launch.
    let work2 = tmpdir("e2e2");
    let mut c2 = cfg(&work2, Some(work.join("package-out")));
    c2.timestamp = 1_700_000_100;
    let rep2 = run_rope(&c2).unwrap();
    assert!(rep2.applied_values >= 2, "stored settings applied: {}", rep2.applied_values);
    assert!(rep2.render().contains("uev-apply:"));
}

#[test]
fn malformed_sdb_fails_closed() {
    let work = tmpdir("bad");
    let bad = work.join("bad.sdb");
    std::fs::write(&bad, b"not an sdb").unwrap();
    let mut c = cfg(&work, None);
    c.sdb_path = Some(bad);
    assert!(run_rope(&c).is_err());
}
