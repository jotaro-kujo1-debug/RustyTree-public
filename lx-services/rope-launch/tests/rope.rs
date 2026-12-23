//! One integration run twisting every stage; second run applies
//! the captured package pre-launch (the UE-V/App-V knot).

use rope_launch::{default_template, run_rope, RopeConfig, SeatTransport};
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
        logon_user: "mikal".into(),
        logon_domain: "RUSTYTREE".into(),
        logon_secret_ref: "lsa:DefaultPassword".into(),
        logon_count: None,
        logon_force: false,
        seat_transport: SeatTransport::Stub,
        seat_timeout_ms: 2000,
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
    // Logon arm svc82 ran over the seat frame before fence-arm.
    assert_eq!(rep.logon_arm_calls, 1);
    assert!(rep.logon_arm.as_ref().unwrap().established);
    let rendered = rep.render();
    assert!(rendered.contains("logon-arm svc82: logon-arm established=true"));
    assert!(rendered.contains("logon-arm transport: seat frame loopback"));
    assert!(rendered.contains("autologon not applied in NK guest"));
    assert!(rendered.find("logon-arm svc82").unwrap()
        < rendered.find("fence-arm svc81").unwrap(),
        "logon arm before fence establish");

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

#[test]
fn logon_arm_refusal_fails_closed_no_launch() {
    for (user, domain, secret) in [
        ("", "RUSTYTREE", "lsa:DefaultPassword"),
        ("mikal", "", "lsa:DefaultPassword"),
        ("mikal", "RUSTYTREE", ""),
        ("mikal", "RUSTYTREE", "lsa:SomethingElse"),
    ] {
        let work = tmpdir("logon-bad");
        let mut c = cfg(&work, None);
        c.logon_user = user.into();
        c.logon_domain = domain.into();
        c.logon_secret_ref = secret.into();
        let err = run_rope(&c).unwrap_err();
        assert!(err.contains("logon-arm"), "{err}");
        assert!(err.contains("launch not proceeding"), "{err}");
        assert!(!work.join("package-out").exists(), "no capture after logon refusal");
    }
    // Count 0 is the exhausted state, refused by the arm.
    let work = tmpdir("logon-count0");
    let mut c = cfg(&work, None);
    c.logon_count = Some(0);
    let err = run_rope(&c).unwrap_err();
    assert!(err.contains("logon-arm"), "{err}");
    assert!(!work.join("package-out").exists());
}

#[test]
fn seat_tcp_external_round_trip_then_refusal_no_launch() {
    // External seat: stub NK seat listening on its own socket,
    // rope connects by address over a real TcpStream, one
    // connection for svc82 then svc81. Membrane: loopback
    // socket in-container, stub answerer; not PC/vsock/NK guest.
    let (addr, _server) = rt_vmci_seat::spawn_stub_nk_tcp().unwrap();
    let work = tmpdir("tcp-e2e");
    let mut c = cfg(&work, None);
    c.seat_transport = SeatTransport::Tcp(addr.clone());
    let rep = run_rope(&c).unwrap();
    assert_eq!(rep.logon_arm_calls, 1);
    assert_eq!(rep.fence_arm_calls, 1);
    assert!(rep.logon_arm.as_ref().unwrap().established);
    assert!(rep.fence_arm.as_ref().unwrap().established);
    let rendered = rep.render();
    assert!(rendered.contains(&format!("logon-arm transport: seat frame tcp {addr}")), "{rendered}");
    assert!(rendered.contains(&format!("fence-arm transport: seat frame tcp {addr}")), "{rendered}");
    assert!(rendered.contains("rope: COMPLETE"));

    // Same seat again: answerer state persisted across
    // connections, single-session guard refuses svc82 with
    // established=false, and launch does not proceed.
    let work2 = tmpdir("tcp-again");
    let mut c2 = cfg(&work2, None);
    c2.seat_transport = SeatTransport::Tcp(addr);
    let err = run_rope(&c2).unwrap_err();
    assert!(err.contains("logon-arm: not established"), "{err}");
    assert!(err.contains("launch not proceeding"), "{err}");
    assert!(!work2.join("package-out").exists(), "no capture after refusal");
}

#[test]
fn seat_tcp_refused_and_zero_timeout_fail_closed_no_launch() {
    // Nothing listening: bind, take the address, drop it.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    drop(listener);
    let work = tmpdir("tcp-refused");
    let mut c = cfg(&work, None);
    c.seat_transport = SeatTransport::Tcp(addr);
    let err = run_rope(&c).unwrap_err();
    assert!(err.contains("seat connect"), "{err}");
    assert!(err.contains("Refused"), "{err}");
    assert!(err.contains("launch not proceeding"), "{err}");
    assert!(!work.join("package-out").exists());

    let work = tmpdir("tcp-zero-timeout");
    let mut c = cfg(&work, None);
    c.seat_timeout_ms = 0;
    let err = run_rope(&c).unwrap_err();
    assert!(err.contains("zero timeout"), "{err}");
    assert!(!work.join("package-out").exists());
}
