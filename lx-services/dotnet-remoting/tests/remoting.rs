use rt_dotnet_remoting::fake_guest::serve_one;
use rt_dotnet_remoting::host::{Proxy, ProxyError};
use rt_dotnet_remoting::*;
use std::time::{Duration, Instant};

fn sock(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("rt-dotnet-{name}-{}.sock", std::process::id()))
}
fn proxy(name: &str) -> Proxy {
    let path = sock(name);
    serve_one(path.clone());
    for _ in 0..50 {
        if let Ok(p) = Proxy::connect(&path, Duration::from_secs(2)) { return p; }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("fake guest never came up");
}

#[test]
fn invoke_round_trip_byte_identical() {
    let mut p = proxy("add");
    p.ping().unwrap();
    let id = p.activate("RustyTree.Test.Calculator").unwrap();
    assert!(id > 0);
    let mut args = Vec::new();
    args.extend_from_slice(&40i64.to_le_bytes());
    args.extend_from_slice(&2i64.to_le_bytes());
    let t = Instant::now();
    let out = p.invoke(id, "Add", &args).unwrap();
    println!("invoke latency: {:?}", t.elapsed());
    assert_eq!(out, 42i64.to_le_bytes().to_vec());
    let echo = p.invoke(id, "Echo", b"OliverTree").unwrap();
    assert_eq!(echo, b"OliverTree".to_vec());
    p.release(id).unwrap();
}

#[test]
fn unknown_type_method_object_fail_closed() {
    let mut p = proxy("unknown");
    match p.activate("No.Such.Type") {
        Err(ProxyError::Guest { status, .. }) => assert_eq!(status, ST_UNKNOWN_TYPE),
        other => panic!("expected unknown type, got {other:?}"),
    }
    let id = p.activate("RustyTree.Test.Calculator").unwrap();
    match p.invoke(id, "NoSuchMethod", &[]) {
        Err(ProxyError::Guest { status, .. }) => assert_eq!(status, ST_UNKNOWN_METHOD),
        other => panic!("expected unknown method, got {other:?}"),
    }
    match p.invoke(9999, "Add", &[0u8; 16]) {
        Err(ProxyError::Guest { status, .. }) => assert_eq!(status, ST_UNKNOWN_OBJECT),
        other => panic!("expected unknown object, got {other:?}"),
    }
    // Exception crosses as status, not fake success.
    match p.invoke(id, "Add", &[0u8; 3]) {
        Err(ProxyError::Guest { status, message }) => {
            assert_eq!(status, ST_EXCEPTION);
            assert!(message.contains("ArgumentException"));
        }
        other => panic!("expected exception, got {other:?}"),
    }
}

#[test]
fn oversize_rejected_never_truncated() {
    let mut p = proxy("oversize");
    let id = p.activate("RustyTree.Test.Calculator").unwrap();
    let big = vec![0u8; MAX_ARGS + 1];
    match p.invoke(id, "Echo", &big) {
        Err(ProxyError::Oversize) => {}
        other => panic!("expected oversize, got {other:?}"),
    }
    // Guest still alive and exact after rejection.
    assert_eq!(p.invoke(id, "Echo", b"ok").unwrap(), b"ok".to_vec());
}

#[test]
fn guest_death_fails_closed_bounded() {
    // No server on this path: connect fails immediately, no hang, no fake.
    let path = sock("dead");
    let _ = std::fs::remove_file(&path);
    let t = Instant::now();
    assert!(Proxy::connect(&path, Duration::from_millis(500)).is_err());
    assert!(t.elapsed() < Duration::from_secs(2));
}

#[test]
fn event_reverse_shape() {
    let payload = encode_event(7, "Click", b"args").unwrap();
    assert_eq!(decode_event(&payload).unwrap(), (7, "Click".into(), b"args".to_vec()));
    assert_eq!(REV_DOTNET_EVENT, 103);
    assert!(encode_event(7, &"x".repeat(MAX_NAME + 1), b"").is_err());
}
