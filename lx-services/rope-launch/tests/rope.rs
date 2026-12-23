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
        fence_user: "mikal".into(),
        fence_box: "oldgame".into(),
        fence_session: 1,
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
    let fence = rep.fence_plan.as_ref().expect("fence plan carried");
    assert_eq!(fence.key_root, r"\REGISTRY\USER\RustyTree_mikal_oldgame");
    assert!(rep.render().contains("fence-root: fence user=mikal box=oldgame session=1"));
    assert!(rep.render().contains("fence-root: trap ZwLoadKey/ZwUnloadKey nk=implemented"));
    assert!(rep.render().contains("fence-arm svc81: arm established=true"));
    assert!(rep.render().contains("fence-arm transport: seat frame loopback"));
    assert!(rep.render().contains("arm step dirs ZwCreateDirectoryObject nk=partial ok"));
    assert!(rep.render().contains("arm step token SeFilterToken nk=partial ok"));
    assert_eq!(rep.fence_arm_calls, 1);
    assert!(rep.fence_arm.as_ref().unwrap().established);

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

#[test]
fn fence_escape_fails_closed_no_launch() {
    for (user, bx, session) in [
        ("../etc", "oldgame", 1),
        ("mikal", "..", 1),
        ("mikal", "a/b", 1),
        ("mikal", "oldgame", 0),
    ] {
        let work = tmpdir("fence-bad");
        let mut c = cfg(&work, None);
        c.fence_user = user.into();
        c.fence_box = bx.into();
        c.fence_session = session;
        let err = run_rope(&c).unwrap_err();
        assert!(err.contains("fence-root"), "{err}");
        assert!(err.contains("launch not proceeding"), "{err}");
        assert!(!work.join("package-out").exists(), "no capture after fence failure");
        // Bad plan fails at plan stage, before any arm call:
        // run_rope returns Err with no report, so no arm result
        // exists to carry; error names fence-root, not fence-arm.
        assert!(!err.contains("fence-arm"), "arm must not be called: {err}");
    }
}
