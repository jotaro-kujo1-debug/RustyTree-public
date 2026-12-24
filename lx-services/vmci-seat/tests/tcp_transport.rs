//! Real TCP transport for the seat frame, svc81 fence-establish
//! + svc82 logon-arm. Length-prefixed frames over a TcpStream
//! to a stub NK seat on 127.0.0.1. Membrane exact: loopback
//! socket in-container, stub answerer; not PC, not vsock, not
//! an NK guest. What is proven: the socket round-trip and
//! fail-closed behavior (refusal, truncated/corrupt frame,
//! timeout) on the same framing the proven PC seat path uses.

use rt_vmci_seat::*;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::{Duration, Instant};

fn logon_payload() -> Vec<u8> {
    // Literal wire text, LSA-secret reference only.
    let text = concat!(
        "user=mikal\n",
        "domain=RUSTYTREE\n",
        "secret-ref=lsa:DefaultPassword\n",
        "count=omit\n",
        "force=0\n",
        "target-session=1\n",
        "existing-sessions=\n",
        "target=software-hive\n",
    );
    let mut v = 1u32.to_le_bytes().to_vec();
    v.extend_from_slice(text.as_bytes());
    v
}

fn fence_payload() -> Vec<u8> {
    let text = concat!(
        "fence user=mikal box=oldgame session=1\n",
        "file-root /tmp/profile/mikal/oldgame\n",
        "hive-file /tmp/profile/mikal/oldgame/RegHive\n",
        "key-root \\REGISTRY\\USER\\RustyTree_mikal_oldgame\n",
        "ipc-root \\RustyTree\\mikal\\oldgame\\Session_1\n",
        "pipe-root \\Device\\NamedPipe\\RustyTree\\mikal\\oldgame\\Session_1\n",
        "object-dir \\RustyTree\\mikal\n",
        "object-dir \\RustyTree\\mikal\\oldgame\n",
        "object-dir \\RustyTree\\mikal\\oldgame\\Session_1\n",
        "symlink \\RustyTree\\mikal\\oldgame\\Session_1\\BaseNamedObjects -> \\RustyTree\\mikal\\oldgame\\Session_1\n",
        "process-tag tag descendants box=oldgame\n",
        "token restrict token before launch\n",
    );
    let mut v = FENCE_ESTABLISH_VERSION.to_le_bytes().to_vec();
    v.extend_from_slice(text.as_bytes());
    v
}

#[test]
fn svc82_then_svc81_one_tcp_connection() {
    let (addr, _server) = spawn_stub_nk_tcp().unwrap();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    client.ping().unwrap();
    let logon = client.logon_arm(&logon_payload()).unwrap();
    assert!(logon.established);
    assert_eq!((logon.steps_ok, logon.steps_total, logon.unwound), (6, 6, 0));
    let fence = client.fence_establish(&fence_payload()).unwrap();
    assert!(fence.established);
    assert_eq!((fence.steps_ok, fence.steps_total, fence.unwound), (5, 5, 0));
    // Unknown service on the arm seat fails closed, not empty ok.
    assert_eq!(client.call(999, b"x").unwrap_err(), SeatError::UnknownService(999));
}

#[test]
fn established_false_travels_over_tcp() {
    // Second logon arm on the same seat: single-session guard,
    // established=false with the refusal record, not a bare
    // status. Caller must treat it as no launch (rope does).
    let (addr, _server) = spawn_stub_nk_tcp().unwrap();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    assert!(client.logon_arm(&logon_payload()).unwrap().established);
    let again = client.logon_arm(&logon_payload()).unwrap();
    assert!(!again.established);
    assert!(again.text.contains("already exist"));
    // State also persists across a fresh connection.
    drop(client);
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    assert!(!client.logon_arm(&logon_payload()).unwrap().established);
}

#[test]
fn tcp_refusal_fail_closed() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    drop(listener);
    let started = Instant::now();
    let err = SeatClient::connect_tcp(&addr, Duration::from_secs(2))
        .err()
        .expect("refused connect must fail");
    assert_eq!(err, SeatError::Refused);
    assert!(started.elapsed() < Duration::from_secs(2));
    // Zero timeout and unparseable address also fail closed.
    assert!(SeatClient::connect_tcp(&addr, Duration::ZERO).is_err());
    assert!(SeatClient::connect_tcp("not an addr", Duration::from_secs(1)).is_err());
}

#[test]
fn tcp_truncated_frame_fail_closed() {
    // Server reads the svc81 request, replies with a header
    // promising a body, sends part of it, hangs up.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    thread::spawn(move || {
        let (mut tcp, _) = listener.accept().unwrap();
        let mut buf = [0u8; 4096];
        let _ = tcp.read(&mut buf);
        let mut hdr = Vec::new();
        hdr.extend_from_slice(&SVC_FENCE_ESTABLISH.to_le_bytes());
        hdr.extend_from_slice(&64u32.to_le_bytes());
        hdr.extend_from_slice(&[0u8; 10]); // short body, then drop
        let _ = tcp.write_all(&hdr);
    });
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    let err = client.fence_establish(&fence_payload()).unwrap_err();
    assert_eq!(err, SeatError::GuestDead);
}

#[test]
fn tcp_corrupt_frame_fail_closed() {
    // Wrong service in the reply frame: mismatch, never success.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    thread::spawn(move || {
        let (mut tcp, _) = listener.accept().unwrap();
        let mut buf = [0u8; 4096];
        let _ = tcp.read(&mut buf);
        let body = STATUS_OK.to_le_bytes();
        let _ = tcp.write_all(&frame(SVC_LOGON_ARM, &body).unwrap());
    });
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    assert_eq!(
        client.fence_establish(&fence_payload()).unwrap_err(),
        SeatError::ServiceMismatch { want: SVC_FENCE_ESTABLISH, got: SVC_LOGON_ARM }
    );

    // Reply body shorter than the 4-byte status: truncated.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    thread::spawn(move || {
        let (mut tcp, _) = listener.accept().unwrap();
        let mut buf = [0u8; 4096];
        let _ = tcp.read(&mut buf);
        let _ = tcp.write_all(&frame(SVC_LOGON_ARM, &[0u8; 2]).unwrap());
    });
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    assert_eq!(
        client.logon_arm(&logon_payload()).unwrap_err(),
        SeatError::Truncated
    );

    // Oversize length header: rejected before body allocation.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    thread::spawn(move || {
        let (mut tcp, _) = listener.accept().unwrap();
        let mut buf = [0u8; 4096];
        let _ = tcp.read(&mut buf);
        let mut hdr = Vec::new();
        hdr.extend_from_slice(&SVC_LOGON_ARM.to_le_bytes());
        hdr.extend_from_slice(&((MAX_FRAME + 1) as u32).to_le_bytes());
        let _ = tcp.write_all(&hdr);
        thread::sleep(Duration::from_millis(300));
    });
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    assert_eq!(
        client.logon_arm(&logon_payload()).unwrap_err(),
        SeatError::Oversize
    );
}

#[test]
fn tcp_timeout_fail_closed() {
    // Server accepts and never answers the svc82 request.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    thread::spawn(move || {
        let (_tcp, _) = listener.accept().unwrap();
        thread::sleep(Duration::from_secs(5));
    });
    let mut client =
        SeatClient::connect_tcp(&addr, Duration::from_millis(200)).unwrap();
    let started = Instant::now();
    let err = client.logon_arm(&logon_payload()).unwrap_err();
    assert_eq!(err, SeatError::Timeout);
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn second_fence_root_refused_over_tcp() {
    // svc81 one-root semantics over the real socket: first
    // fence establishes on the stub seat; a second establish
    // for a different user/box/session travels back as
    // established=false with the refusal record (exact counts
    // 0/1/0, guest seat_core.c dup shape), never a second
    // root. State persists across a fresh connection too.
    let (addr, _server) = spawn_stub_nk_tcp().unwrap();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    assert!(client.fence_establish(&fence_payload()).unwrap().established);
    let other = {
        let t = String::from_utf8(fence_payload()[4..].to_vec()).unwrap()
            .replace("mikal", "other")
            .replace("oldgame", "newgame")
            .replace("Session_1", "Session_2")
            .replace("session=1", "session=2");
        let mut v = FENCE_ESTABLISH_VERSION.to_le_bytes().to_vec();
        v.extend_from_slice(t.as_bytes());
        v
    };
    let r = client.fence_establish(&other).unwrap();
    assert!(!r.established);
    assert_eq!((r.steps_ok, r.steps_total, r.unwound), (0, 1, 0));
    assert!(r.text.contains("arm refusal duplicate/second fence establish refused"));
    assert!(r.text.contains("one root/session/shell/profile"));
    drop(client);
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    let r = client.fence_establish(&other).unwrap();
    assert!(!r.established);
    assert_eq!((r.steps_ok, r.steps_total, r.unwound), (0, 1, 0));
}

#[test]
fn svc82_arm_then_svc83_logoff_one_tcp_seat() {
    // Full session lifecycle over real TCP: arm, wrong-user
    // logoff refused (session stays up), exact logoff accepted
    // with established=false, second logoff refused, re-arm.
    let (addr, _server) = spawn_stub_nk_tcp().unwrap();
    let logoff = |session: u32, user: &str| {
        let text = format!("session={session}\nuser={user}\nforce=0\n");
        let mut v = 1u32.to_le_bytes().to_vec();
        v.extend_from_slice(text.as_bytes());
        v
    };
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    assert!(!client.logoff(&logoff(1, "mikal")).unwrap().logged_off);
    assert!(client.logon_arm(&logon_payload()).unwrap().established);
    assert!(!client.logoff(&logoff(1, "other")).unwrap().logged_off);
    // State persists across connections, same seat.
    drop(client);
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    let r = client.logoff(&logoff(1, "mikal")).unwrap();
    assert!(r.logged_off && !r.established);
    assert_eq!((r.steps_ok, r.steps_total), (3, 3));
    assert!(!client.logoff(&logoff(1, "mikal")).unwrap().logged_off);
    assert!(client.logon_arm(&logon_payload()).unwrap().established);
}

#[test]
fn svc82_arm_then_svc84_shutdown_one_tcp_seat() {
    // Full session lifecycle over real TCP: arm, wrong-user
    // shutdown refused (session stays up), exact shutdown accepted
    // with established=false, second shutdown refused, re-arm.
    let (addr, _server) = spawn_stub_nk_tcp().unwrap();
    let shutdown = |session: u32, user: &str| {
        let text = format!("session={session}\nuser={user}\nforce=0\n");
        let mut v = 1u32.to_le_bytes().to_vec();
        v.extend_from_slice(text.as_bytes());
        v
    };
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    assert!(!client.shutdown(&shutdown(1, "mikal")).unwrap().shut_down);
    assert!(client.logon_arm(&logon_payload()).unwrap().established);
    assert!(!client.shutdown(&shutdown(1, "other")).unwrap().shut_down);
    // State persists across connections, same seat.
    drop(client);
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    let r = client.shutdown(&shutdown(1, "mikal")).unwrap();
    assert!(r.shut_down && !r.established);
    assert_eq!((r.steps_ok, r.steps_total), (3, 3));
    assert!(!client.shutdown(&shutdown(1, "mikal")).unwrap().shut_down);
    assert!(client.logon_arm(&logon_payload()).unwrap().established);
}

#[test]
fn svc85_clipboard_one_tcp_seat() {
    // Clipboard lifecycle over real TCP: arm + advertise on one
    // connection, delayed-render request + supply on the next
    // (state persists across connections, same seat), wrong
    // user refused, clear increments generation; established
    // false throughout, no real clipboard touched.
    let (addr, _server) = spawn_stub_nk_tcp().unwrap();
    let clip = |verb: &str, session: u32, user: &str, extra: &str| {
        let text = format!("verb={verb}\nsession={session}\nuser={user}\n{extra}");
        let mut v = 1u32.to_le_bytes().to_vec();
        v.extend_from_slice(text.as_bytes());
        v
    };
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    let r = client.clipboard(&clip("advertise", 1, "mikal",
        "formats=cf-unicodetext\n")).unwrap();
    assert!(!r.accepted && !r.established);
    assert!(client.clipboard(&clip("arm", 1, "mikal", "")).unwrap().accepted);
    let r = client.clipboard(&clip("advertise", 1, "mikal",
        "formats=cf-unicodetext,cf-hdrop\n")).unwrap();
    assert!(r.accepted && !r.established);
    assert_eq!((r.generation, r.formats_count), (1, 2));
    // State persists across connections, same seat.
    drop(client);
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    let r = client.clipboard(&clip("request", 1, "other",
        "format=cf-unicodetext\ngeneration=1\n")).unwrap();
    assert!(!r.accepted && r.text.contains("different user"));
    let r = client.clipboard(&clip("request", 1, "mikal",
        "format=cf-unicodetext\ngeneration=1\n")).unwrap();
    assert!(r.accepted && r.text.contains("ticket=1"));
    let hex = "680065006c006c006f000000"; // UTF-16LE "hello\0"
    let r = client.clipboard(&clip("supply", 1, "mikal",
        &format!("ticket=1\ndata-hex={hex}\n"))).unwrap();
    assert!(r.accepted && !r.established && r.text.contains("bytes=12"));
    assert!(!r.text.contains(hex));
    let r = client.clipboard(&clip("clear", 1, "mikal", "")).unwrap();
    assert!(r.accepted);
    assert_eq!((r.generation, r.formats_count), (2, 0));
}

#[test]
fn svc86_shell_one_tcp_seat() {
    // Shell-merge guest records over real TCP: recorded
    // records on one connection, snapshot + click-route on
    // the next (state persists, same seat), duplicate/stale
    // refused exact; established false throughout, no real
    // ManagedShell agent or guest window touched.
    let (addr, _server) = spawn_stub_nk_tcp().unwrap();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    let r = client.shell("win|hwnd:1001|notepad|Untitled - Notepad|1|7").unwrap();
    assert!(r.accepted && !r.established);
    assert_eq!((r.wins, r.tray), (1, 0));
    let r = client.shell("tray-add|tray:volume|Volume").unwrap();
    assert!(r.accepted && !r.established);
    let r = client.shell("win|hwnd:1001|notepad|dup|0|8").unwrap();
    assert!(!r.accepted && r.text.contains("duplicate-window hwnd:1001"));
    drop(client);
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    let r = client.shell("snapshot").unwrap();
    assert!(r.accepted && !r.established);
    assert_eq!((r.wins, r.tray), (1, 1));
    assert!(r.text.contains(
        "taskbar groups=notepad:[hwnd:1001] tray=[tray:volume] wins=1"));
    // Focused top window: toggle queues minimize kind 5.
    let r = client.shell("click|hwnd:1001").unwrap();
    assert!(r.accepted && r.text.contains(
        "route=guest-minimize-toggle group=notepad rail_surface=7 minimize-pending=1"),
        "{}", r.text);
    let r = client.shell("snapshot").unwrap();
    assert!(r.accepted && r.text.contains(
        "focus-pending count=1 ids=[minimize:hwnd:1001]"));
    let r = client.shell("click|hwnd:9999").unwrap();
    assert!(!r.accepted && r.text.contains("stale-window hwnd:9999"));
    // Bad record shape fails client-side, never sent.
    assert!(client.shell("win|hwnd:1|g|t\n|1|7").is_err());
}

#[test]
fn svc87_frame_input_one_tcp_seat() {
    // Frame/input ring over real TCP on one seat: arm
    // svc82, svc86 markers/focus, svc87 frame paints,
    // input queues + poll drains; unarmed second seat
    // refuses. Membrane pattern, established=false.
    const SID: &str = "S-1-5-21-111-222-333-1001";
    let (addr, _server) = spawn_stub_nk_tcp().unwrap();
    let mut client = SeatClient::connect_tcp(
        &addr, Duration::from_secs(2)).unwrap();
    let cfg = nk_logon::LogonConfig {
        user: "mikal".into(), domain: "RUSTYTREE".into(),
        secret_ref: "lsa:DefaultPassword".into(),
        target_session: 1, sid: SID.into(),
        profile: r"C:\Users\mikal".into(), ..Default::default()
    };
    let payload = nk_logon::encode_arm_request(&cfg).unwrap();
    let r = client.logon_arm(&payload).unwrap();
    assert!(r.established);
    for rec in [
        format!("tray-add|tray:identity|sid={SID} session=1"),
        r"tray-add|tray:profile|C:\Users\mikal".to_string(),
        "win|hwnd:7001|notepad|notes - Notepad|1|7001".to_string(),
    ] {
        assert!(client.shell(&rec).unwrap().accepted);
    }
    let frame_rec = FrameRecord {
        hwnd: 7001, seq: 1, x: 0, y: 0, w: 64, h: 48,
        format: FRAME_FORMAT_BGRA8,
        payload_kind: FRAME_PAYLOAD_INLINE,
        buffer_id: 0, buffer_offset: 0,
        dirty: vec![(0, 0, 64, 48)],
        pixels: render_test_frame(64, 48, 1),
    };
    let r = client.frame_input(
        &encode_frame_request(SID, 1, &frame_rec).unwrap())
        .unwrap();
    assert!(r.accepted && !r.established
        && r.text.contains("nonzero-pixels=3072"), "{}", r.text);
    let key = InputEvent::key(7001, 0x41, true);
    let r = client.frame_input(&encode_frame_input_request(
        SID, 1, 1, &key).unwrap()).unwrap();
    assert!(r.accepted && r.count == 1, "{}", r.text);
    drop(client);
    // State persists across connections on the same seat.
    let mut client = SeatClient::connect_tcp(
        &addr, Duration::from_secs(2)).unwrap();
    let r = client.frame_input(&encode_frame_poll_request(
        SID, 1, FRAME_VERB_POLL_INPUT).unwrap()).unwrap();
    assert!(r.accepted && r.count == 1
        && r.text.contains("input-record hwnd=7001 seq=1"),
        "{}", r.text);
    let r = client.frame_input(&encode_frame_poll_request(
        SID, 1, FRAME_VERB_SNAPSHOT).unwrap()).unwrap();
    assert!(r.accepted && r.count == 1
        && r.text.contains("surface hwnd=7001"), "{}", r.text);
    // Pull-pixels over the same TCP seat: bytes exact,
    // drift refuses whole with no pixels.
    let want_px = render_test_frame(64, 48, 1);
    let r = client.frame_pull(&encode_frame_pull_request(
        SID, 1, 7001, 1, frame_checksum(&want_px)).unwrap())
        .unwrap();
    assert!(r.accepted && !r.established
        && r.pixels == want_px, "{}", r.text);
    let r = client.frame_pull(&encode_frame_pull_request(
        SID, 1, 7001, 1, 0xdeadbeef).unwrap()).unwrap();
    assert!(!r.accepted && r.pixels.is_empty()
        && r.text.contains("refusal: pixel-drift"), "{}", r.text);
}
