//! Container tests over the loopback TCP stand-in, same framing
//! as the vsock channel. Fake guest answers registry-style query
//! (service 1) from a map; everything else fails closed.

use rt_vmci_seat::*;
use std::collections::HashMap;
use std::io::Write;
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

fn fake_guest() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    thread::spawn(move || {
        let (tcp, _) = listener.accept().unwrap();
        let mut stream = SeatStream::Tcp(tcp);
        let mut reg: HashMap<Vec<u8>, Vec<u8>> = HashMap::new();
        let mut events: HashMap<Vec<u8>, bool> = HashMap::new();
        let mut file_data: Vec<u8> = Vec::new();
        // Dummy GPU state persists across 77/78 calls so the
        // presented_count record is real, not per-call fresh.
        let mut dummy_gpu = DummyGpu::new();
        let mut fence_state = DxgFenceState::default();
        let mut fence_establish_state = FenceEstablishState::default();
        let mut logon_arm_state = LogonArmState::default();
        let mut clipboard_state = ClipboardState::default();
        // Fake window 12345: visible+foreground 10,20 800x600.
        let mut win = (STATE_FLAG_VISIBLE | STATE_FLAG_FOREGROUND,
                       10i32, 20i32, 800i32, 600i32);
        reg.insert(b"LXDirect\\Version".to_vec(), b"10.0.19045".to_vec());
        let _ = serve_connection(&mut stream, &mut |service, payload| match service {
            SVC_SEAT_PING => (STATUS_OK, payload.to_vec()),
            SVC_GPU_QUERY_ADAPTER => {
                if payload != GPU_VERSION.to_le_bytes() {
                    (STATUS_INVALID_PARAMETER, Vec::new())
                } else {
                    let mut v = vec![0u8; ADAPTER_SIZE];
                    for (i, x) in [0x10DEu32, 0x1C02, 0, 0, 0x4E54_4C59, 0, 3, 1, 3072, 8]
                        .iter().enumerate()
                    {
                        v[i * 4..i * 4 + 4].copy_from_slice(&x.to_le_bytes());
                    }
                    v[40..40 + 23].copy_from_slice(b"NVIDIA GeForce GTX 1060");
                    v[104..104 + 13].copy_from_slice(b"avgpu_umd.dll");
                    (STATUS_OK, v)
                }
            }
            SVC_GPU_ADAPTER_CAPS => answer_gpu_adapter_caps(payload),
            SVC_GPU_SUBMIT => answer_gpu_submit(payload),
            SVC_GPU_PRESENT =>
                answer_gpu_present_with_state(&mut dummy_gpu, payload),
            SVC_REG_ENUM => answer_reg_enum(payload),
            SVC_DXG_FENCE =>
                answer_dxg_fence_with_state(&mut fence_state, payload),
            SVC_FENCE_ESTABLISH =>
                answer_fence_establish_with_state(&mut fence_establish_state, payload),
            SVC_LOGON_ARM =>
                answer_logon_arm_with_state(&mut logon_arm_state, payload),
            SVC_LOGOFF =>
                answer_logoff_with_state(&mut logon_arm_state, payload),
            SVC_SHUTDOWN =>
                answer_shutdown_with_state(&mut logon_arm_state, payload),
            SVC_CLIPBOARD =>
                answer_clipboard_with_state(&mut clipboard_state, payload),
            SVC_SURFACE_LIST => {
                if payload.is_empty() {
                    (STATUS_OK, b"12345\t4242\t10\t20\t800\t600\tBGRA8\t0\tNotepad\n67890\t4242\t-5\t0\t1920\t1080\tBGRA8\t0\tExplorer\n".to_vec())
                } else {
                    (STATUS_INVALID_PARAMETER, Vec::new())
                }
            }
            SVC_INPUT => {
                // 32-byte v1 event; button/wheel inject 2, else 1.
                if payload.len() != INPUT_SIZE
                    || payload[0..4] != INPUT_VERSION.to_le_bytes()
                {
                    (STATUS_INVALID_PARAMETER, Vec::new())
                } else {
                    let kind = u32::from_le_bytes(payload[12..16].try_into().unwrap());
                    let n: u32 = if kind == INPUT_MOUSE_BUTTON
                        || kind == INPUT_MOUSE_WHEEL { 2 } else { 1 };
                    (STATUS_OK, n.to_le_bytes().to_vec())
                }
            }
            SVC_DOORBELL => {
                // Fixed 2-window desktop: seq 1, hash fixed.
                // since != 1 (incl. 0 baseline) = changed.
                if payload.len() < 12
                    || payload[0..4] != DOORBELL_VERSION.to_le_bytes()
                {
                    (STATUS_INVALID_PARAMETER, Vec::new())
                } else {
                    let since = u32::from_le_bytes(payload[4..8].try_into().unwrap());
                    let nlen = u32::from_le_bytes(payload[8..12].try_into().unwrap()) as usize;
                    if payload.len() != 12 + nlen {
                        (STATUS_INVALID_PARAMETER, Vec::new())
                    } else {
                        let name = &payload[12..];
                        let (state, eflag) = if name.is_empty() {
                            (DOORBELL_EVENT_NONE, 0)
                        } else if events.get(name).copied().unwrap_or(false) {
                            (DOORBELL_EVENT_SIGNALED_STATE, DOORBELL_EVENT_SIGNALED)
                        } else {
                            (DOORBELL_EVENT_NOT_YET, 0)
                        };
                        let mut flags = eflag;
                        if since != 1 { flags |= DOORBELL_CHANGED; }
                        if since == 0 { flags |= DOORBELL_BASELINE; }
                        let mut v = Vec::new();
                        for x in [1u32, flags, 2, 0xDEAD_BEEF, state] {
                            v.extend_from_slice(&x.to_le_bytes());
                        }
                        (STATUS_OK, v)
                    }
                }
            }
            SVC_WINDOW_STATE => {
                if payload.len() != STATE_REQ_SIZE
                    || payload[0..4] != STATE_VERSION.to_le_bytes()
                {
                    (STATUS_INVALID_PARAMETER, Vec::new())
                } else {
                    let hwnd = u64::from_le_bytes(payload[4..12].try_into().unwrap());
                    let op = u32::from_le_bytes(payload[12..16].try_into().unwrap());
                    let g = |o: usize| i32::from_le_bytes(
                        payload[o..o + 4].try_into().unwrap());
                    if hwnd != 12345 {
                        (0xC000_0008u32 as i32, Vec::new())
                    } else {
                        let mut closing = 0;
                        match op {
                            STATE_MOVE_RESIZE => {
                                win.1 = g(16); win.2 = g(20);
                                win.3 = g(24); win.4 = g(28);
                                win.0 &= !STATE_FLAG_MINIMIZED;
                            }
                            STATE_MINIMIZE => {
                                win.0 |= STATE_FLAG_MINIMIZED;
                                win.0 &= !STATE_FLAG_MAXIMIZED;
                            }
                            STATE_MAXIMIZE => {
                                win.0 |= STATE_FLAG_MAXIMIZED;
                                win.0 &= !STATE_FLAG_MINIMIZED;
                            }
                            STATE_RESTORE => {
                                win.0 &= !(STATE_FLAG_MINIMIZED
                                           | STATE_FLAG_MAXIMIZED);
                            }
                            STATE_CLOSE => closing = STATE_FLAG_CLOSING,
                            STATE_QUERY => {}
                            _ => return (STATUS_INVALID_PARAMETER, Vec::new()),
                        }
                        let mut v = Vec::new();
                        v.extend_from_slice(&hwnd.to_le_bytes());
                        for x in [win.0 | closing] {
                            v.extend_from_slice(&x.to_le_bytes());
                        }
                        for x in [win.1, win.2, win.3, win.4] {
                            v.extend_from_slice(&x.to_le_bytes());
                        }
                        v.extend_from_slice(&4242u32.to_le_bytes());
                        (STATUS_OK, v)
                    }
                }
            }
            SVC_EVENT_SIGNAL => {
                events.insert(payload.to_vec(), true);
                (STATUS_OK, Vec::new())
            }
            SVC_EVENT_WAIT_CHECK => {
                if events.get(payload).copied().unwrap_or(false) {
                    (STATUS_OK, Vec::new())
                } else {
                    events.entry(payload.to_vec()).or_insert(false);
                    (STATUS_WAIT_TIMEOUT, Vec::new())
                }
            }
            SVC_REG_SET => {
                // type u32, path_len u32, path, value; store SZ
                // without trailing NUL like guest query strips it.
                if payload.len() < 8 {
                    (STATUS_INVALID_PARAMETER, Vec::new())
                } else {
                    let ty = u32::from_le_bytes(payload[0..4].try_into().unwrap());
                    let plen = u32::from_le_bytes(payload[4..8].try_into().unwrap()) as usize;
                    if 8 + plen > payload.len() || ![1,2,3,4,7,11].contains(&ty) {
                        (STATUS_INVALID_PARAMETER, Vec::new())
                    } else {
                        let mut v = payload[8 + plen..].to_vec();
                        if v.last() == Some(&0) { v.pop(); }
                        reg.insert(payload[8..8 + plen].to_vec(), v);
                        (STATUS_OK, Vec::new())
                    }
                }
            }

            SVC_FILE_LIST => (STATUS_OK,
                format!("SeatProof.txt\t{}\t0\nDocs\t0\t1\n", file_data.len()).into_bytes()),
            SVC_FILE_STAT => {
                let mut v = vec![0u8; 24];
                v[0..8].copy_from_slice(&(file_data.len() as u64).to_le_bytes());
                (STATUS_OK, v)
            }
            SVC_FILE_READ | SVC_FILE_WRITE => {
                if payload.len() < 16 {
                    (STATUS_INVALID_PARAMETER, Vec::new())
                } else {
                    let off = u64::from_le_bytes(payload[0..8].try_into().unwrap()) as usize;
                    let word = u32::from_le_bytes(payload[8..12].try_into().unwrap());
                    let plen = u32::from_le_bytes(payload[12..16].try_into().unwrap()) as usize;
                    if 16 + plen > payload.len() {
                        (STATUS_INVALID_PARAMETER, Vec::new())
                    } else if service == SVC_FILE_READ {
                        let end = (off + word as usize).min(file_data.len());
                        let start = off.min(file_data.len());
                        (STATUS_OK, file_data[start..end].to_vec())
                    } else {
                        let data = &payload[16 + plen..];
                        if word & FILE_FLAG_CREATE != 0 && off == 0 {
                            file_data.clear();
                        }
                        if file_data.len() < off + data.len() {
                            file_data.resize(off + data.len(), 0);
                        }
                        file_data[off..off + data.len()].copy_from_slice(data);
                        (STATUS_OK, (data.len() as u32).to_le_bytes().to_vec())
                    }
                }
            }
            SVC_REG_QUERY => match reg.get(payload) {
                Some(v) => (STATUS_OK, v.clone()),
                None => (STATUS_INVALID_PARAMETER, Vec::new()),
            },
            _ => (STATUS_NOT_IMPLEMENTED, Vec::new()),
        });
    });
    addr
}

#[test]
fn registry_query_round_trip() {
    let addr = fake_guest();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    client.ping().unwrap();
    let v = client.call(SVC_REG_QUERY, b"LXDirect\\Version").unwrap();
    assert_eq!(v, b"10.0.19045");
    // Missing value: guest status surfaces, not empty success.
    let err = client.call(SVC_REG_QUERY, b"LXDirect\\Nope").unwrap_err();
    assert_eq!(err, SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
}

#[test]
fn unknown_service_fail_closed() {
    let addr = fake_guest();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    let err = client.call(999, b"x").unwrap_err();
    assert_eq!(err, SeatError::UnknownService(999));
}

#[test]
fn oversize_rejected_both_directions() {
    // Client refuses to send oversize.
    let addr = fake_guest();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    let big = vec![0u8; MAX_FRAME + 1];
    assert_eq!(client.call(SVC_REG_QUERY, &big).unwrap_err(), SeatError::Oversize);
    assert_eq!(frame(SVC_REG_QUERY, &big).unwrap_err(), SeatError::Oversize);

    // Reader rejects an oversize length header without reading body.
    let mut hdr = Vec::new();
    hdr.extend_from_slice(&SVC_REG_QUERY.to_le_bytes());
    hdr.extend_from_slice(&((MAX_FRAME + 1) as u32).to_le_bytes());
    let mut cursor = std::io::Cursor::new(hdr);
    assert_eq!(read_frame(&mut cursor).unwrap_err(), SeatError::Oversize);
}

#[test]
fn timeout_fail_closed() {
    // Guest accepts and never answers.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    thread::spawn(move || {
        let (_tcp, _) = listener.accept().unwrap();
        thread::sleep(Duration::from_secs(5));
    });
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_millis(200)).unwrap();
    let err = client.call(SVC_SEAT_PING, b"rt-seat").unwrap_err();
    assert_eq!(err, SeatError::Timeout);
}

#[test]
fn guest_death_detected() {
    // Guest accepts, reads nothing, hangs up: EOF, not success.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    thread::spawn(move || {
        let (mut tcp, _) = listener.accept().unwrap();
        let _ = tcp.write_all(&[1, 0, 0]); // partial header, then drop
    });
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    let err = client.call(SVC_SEAT_PING, b"rt-seat").unwrap_err();
    assert_eq!(err, SeatError::GuestDead);
}

#[test]
fn vmx_cid_parse() {
    let vmx = "displayName = \"Mikals\"\nvmci0.present = \"TRUE\"\nvmci0.id = \"1456032017\"\n";
    assert_eq!(parse_vmx_cid(vmx), Some(1456032017));
    assert_eq!(parse_vmx_cid("vmci0.present = \"TRUE\"\n"), None);
    // Reserved/host CIDs are never a guest.
    assert_eq!(parse_vmx_cid("vmci0.id = \"2\"\n"), None);
    // Real VMware writes the id signed; same bits as u32 CID.
    assert_eq!(
        parse_vmx_cid("vmci0.id = \"-1235632484\"\n"),
        Some(3059334812)
    );
}

#[test]
fn gpu_adapter_round_trip() {
    let addr = fake_guest();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    let data = client
        .call(SVC_GPU_QUERY_ADAPTER, &GPU_VERSION.to_le_bytes())
        .unwrap();
    let a = parse_gpu_adapter(&data).expect("168-byte adapter struct");
    assert_eq!(a.vendor, 0x10DE);
    assert_eq!(a.device, 0x1C02);
    assert_eq!(a.vram_mb, 3072);
    assert_eq!(a.wddm, (3, 1));
    assert_eq!(a.name, "NVIDIA GeForce GTX 1060");
    assert_eq!(a.driver, "avgpu_umd.dll");
    // Bad version and bad struct length fail closed.
    assert!(client.call(SVC_GPU_QUERY_ADAPTER, &99u32.to_le_bytes()).is_err());
    assert!(parse_gpu_adapter(&data[..100]).is_none());
}

#[test]
fn surface_list_round_trip() {
    let addr = fake_guest();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    let data = client.call(SVC_SURFACE_LIST, b"").unwrap();
    let surfaces = parse_surface_list(&data).expect("surface lines parse");
    assert_eq!(surfaces.len(), 2);
    assert_eq!(surfaces[0].hwnd, 12345);
    assert_eq!(surfaces[0].pid, 4242);
    assert_eq!((surfaces[0].x, surfaces[0].y), (10, 20));
    assert_eq!((surfaces[0].w, surfaces[0].h), (800, 600));
    assert_eq!(surfaces[0].format, "BGRA8");
    assert_eq!(surfaces[0].shm_id, 0);
    assert_eq!(surfaces[0].title, "Notepad");
    assert_eq!(surfaces[1].x, -5);
    // Payload is malformed; malformed lines fail closed.
    assert!(client.call(SVC_SURFACE_LIST, b"x").is_err());
    assert!(parse_surface_list(b"12345\t4242\tNotepad\n").is_none());
    assert_eq!(parse_surface_list(b"").unwrap().len(), 0);
}

#[test]
fn event_signal_wait_check_round_trip() {
    let addr = fake_guest();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    // Before signal: not-yet is Ok(false), not an error.
    assert_eq!(client.event_wait_check("RustyTreeProof"), Ok(false));
    client.event_signal("RustyTreeProof").unwrap();
    assert_eq!(client.event_wait_check("RustyTreeProof"), Ok(true));
    // Manual-reset: check does not consume the signal.
    assert_eq!(client.event_wait_check("RustyTreeProof"), Ok(true));
    // Other names stay unsignaled; bad names fail closed client-side.
    assert_eq!(client.event_wait_check("Other"), Ok(false));
    assert!(client.event_signal("").is_err());
    assert!(client.event_wait_check("bad\0name").is_err());
}

#[test]
fn registry_set_round_trip() {
    let addr = fake_guest();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    client.reg_set_sz(r"HKCU\Software\RustyTree\SeatProof", "seat-set").unwrap();
    let v = client.call(SVC_REG_QUERY, br"HKCU\Software\RustyTree\SeatProof").unwrap();
    assert_eq!(v, b"seat-set");
    client.reg_set(r"HKCU\Software\RustyTree\Num", REG_DWORD, &42u32.to_le_bytes()).unwrap();
    // Bad type / DWORD size / empty path fail client-side.
    assert_eq!(client.reg_set(r"HKCU\Software\RustyTree\X", 99, b"v").unwrap_err(),
               SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
    assert_eq!(client.reg_set(r"HKCU\Software\RustyTree\X", REG_DWORD, b"ab").unwrap_err(),
               SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
    assert_eq!(client.reg_set("", REG_SZ, b"v").unwrap_err(),
               SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
}

#[test]
fn input_inject_round_trip() {
    let addr = fake_guest();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    // Mouse button = move+down, key = single, move = single.
    assert_eq!(client.input(&InputEvent::mouse_button(12345, 100, 200, 0, true)), Ok(2));
    assert_eq!(client.input(&InputEvent::key(0, 13, true)), Ok(1));
    assert_eq!(client.input(&InputEvent::mouse_move(0, 10, 20)), Ok(1));
    // Encode shape: version, hwnd, kind at fixed offsets.
    let enc = InputEvent::mouse_button(12345, 100, 200, 0, true).encode().unwrap();
    assert_eq!(&enc[0..4], &INPUT_VERSION.to_le_bytes());
    assert_eq!(u64::from_le_bytes(enc[4..12].try_into().unwrap()), 12345);
    assert_eq!(u32::from_le_bytes(enc[12..16].try_into().unwrap()), INPUT_MOUSE_BUTTON);
    // Invalid events fail closed client-side, never sent.
    assert!(InputEvent::mouse_button(0, 0, 0, 7, true).encode().is_none());
    assert!(InputEvent::key(0, 0, true).encode().is_none());
    assert!(client.input(&InputEvent::key(0, 13, true)).is_ok());
    let bad = InputEvent { hwnd: 0, kind: 99, x: 0, y: 0, code: 0, flags: 0 };
    assert!(client.input(&bad).is_err());
}

#[test]
fn file_symbiosis_round_trip() {
    let addr = fake_guest();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    let path = r"C:\Users\Public\SeatProof.txt";
    // Write chunk (create), stat, read chunk at offset, list.
    assert_eq!(client.file_write(path, 0, b"hello-seat!", true), Ok(11));
    let st = client.file_stat(path).unwrap();
    assert_eq!(st.size, 11);
    assert!(!st.is_dir);
    assert_eq!(client.file_read(path, 6, 60000).unwrap(), b"seat!");
    assert_eq!(client.file_read(path, 11, 60000).unwrap(), b"");
    let entries = client.file_list(r"C:\Users\Public").unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].name, "SeatProof.txt");
    assert_eq!(entries[0].size, 11);
    assert!(entries[1].is_dir);
    // Traversal / relative / oversize chunk fail client-side.
    assert!(client.file_list(r"C:\Users\..\Windows").is_err());
    assert!(client.file_stat(r"relative\path.txt").is_err());
    assert!(client.file_read(path, 0, 60001).is_err());
    assert!(client.file_write(path, 0, &vec![0u8; FILE_CHUNK + 1], true).is_err());
    // Malformed list/stat fail closed.
    assert!(parse_file_list(b"onlyname\n").is_none());
    assert!(parse_file_stat(&[0u8; 10]).is_none());
}

#[test]
fn doorbell_poll_round_trip() {
    let addr = fake_guest();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    // First poll: baseline + changed, event not-yet.
    let d = client.doorbell(0, Some("DoorbellProof")).unwrap();
    assert_eq!(d.seq, 1);
    assert!(d.baseline() && d.changed());
    assert_eq!(d.window_count, 2);
    assert_eq!(d.event_state, DOORBELL_EVENT_NOT_YET);
    assert!(!d.event_signaled());
    // Caught up: unchanged. Signal folds into the next poll.
    let d = client.doorbell(1, Some("DoorbellProof")).unwrap();
    assert!(!d.changed() && !d.baseline());
    client.event_signal("DoorbellProof").unwrap();
    let d = client.doorbell(1, Some("DoorbellProof")).unwrap();
    assert!(!d.changed() && d.event_signaled());
    // No event asked = state none; bad name fails client-side.
    assert_eq!(client.doorbell(1, None).unwrap().event_state,
               DOORBELL_EVENT_NONE);
    assert!(client.doorbell(0, Some("bad\0name")).is_err());
    // Malformed replies fail closed: short, seq 0, flag/state lie.
    assert!(parse_doorbell(&[0u8; 19]).is_none());
    assert!(parse_doorbell(&[0u8; DOORBELL_SIZE]).is_none());
    let mut lie = vec![0u8; DOORBELL_SIZE];
    lie[0..4].copy_from_slice(&1u32.to_le_bytes());
    lie[4..8].copy_from_slice(&DOORBELL_EVENT_SIGNALED.to_le_bytes());
    assert!(parse_doorbell(&lie).is_none());
}

#[test]
fn window_state_round_trip() {
    let addr = fake_guest();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    // Query: real fake state, no change.
    let s = client.query_window_state(12345).unwrap();
    assert_eq!((s.hwnd, s.pid), (12345, 4242));
    assert!(s.visible() && s.foreground() && !s.minimized() && !s.closing());
    assert_eq!((s.x, s.y, s.w, s.h), (10, 20, 800, 600));
    // Move/resize, minimize, restore, maximize: re-read each time.
    let s = client.window_state(12345, STATE_MOVE_RESIZE, 100, 120, 1024, 768).unwrap();
    assert_eq!((s.x, s.y, s.w, s.h), (100, 120, 1024, 768));
    assert!(client.window_state(12345, STATE_MINIMIZE, 0, 0, 0, 0).unwrap().minimized());
    let s = client.window_state(12345, STATE_RESTORE, 0, 0, 0, 0).unwrap();
    assert!(!s.minimized() && !s.maximized());
    assert!(client.window_state(12345, STATE_MAXIMIZE, 0, 0, 0, 0).unwrap().maximized());
    // Close: closing flag on the pre-close snapshot.
    assert!(client.window_state(12345, STATE_CLOSE, 0, 0, 0, 0).unwrap().closing());
    // Dead hwnd surfaces guest status; bad requests fail client-side.
    assert_eq!(client.query_window_state(99999).unwrap_err(),
               SeatError::GuestStatus(0xC000_0008u32 as i32));
    assert!(client.query_window_state(0).is_err());
    assert!(client.window_state(12345, 99, 0, 0, 0, 0).is_err());
    assert!(client.window_state(12345, STATE_MOVE_RESIZE, 0, 0, 0, 600).is_err());
    assert!(client.window_state(12345, STATE_MINIMIZE, 5, 0, 0, 0).is_err());
    // Malformed replies fail closed.
    assert!(parse_window_state(&[0u8; STATE_RESP_SIZE]).is_none());
    assert!(parse_window_state(&[0u8; 31]).is_none());
}

#[test]
fn gpu_adapter_caps_round_trip() {
    let addr = fake_guest();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    let c = client.gpu_adapter_caps(GPU_CAPS_ALL).unwrap();
    assert_eq!((c.vendor, c.device, c.vram_mb), (0x10DE, 0x1C02, 3072));
    assert_eq!(c.wddm, (3, 1));
    assert_eq!(c.name, "NVIDIA GeForce GTX 1060");
    assert_eq!(c.driver, "avgpu_umd.dll");
    // Honest caps: none known, all requested unknown, values zero.
    assert_eq!(c.caps_known_mask, 0);
    assert_eq!(c.caps_unknown_mask, GPU_CAPS_ALL);
    assert_eq!((c.d3d_feature_level, c.vulkan_api_version,
                c.shader_model, c.ray_tracing), (0, 0, 0, 0));
    assert!(!c.cap_known(GPU_CAP_D3D_FEATURE_LEVEL));
    // Bad masks fail client-side and at the answerer.
    assert!(client.gpu_adapter_caps(0).is_err());
    assert!(client.gpu_adapter_caps(16).is_err());
    assert_eq!(answer_gpu_adapter_caps(&[1, 0, 0, 0]).0,
               STATUS_INVALID_PARAMETER);
    assert_eq!(answer_gpu_adapter_caps(&99u32.to_le_bytes()).0,
               STATUS_INVALID_PARAMETER);
    // Parser fail-closed: truncated, bad version, invented cap
    // value without known bit, known/unknown overlap.
    let good = host_gpu_adapter_caps(GPU_CAPS_ALL).unwrap();
    assert!(parse_gpu_adapter_caps(&good).is_some());
    assert!(parse_gpu_adapter_caps(&good[..100]).is_none());
    let mut lie = good;
    lie[48..52].copy_from_slice(&0x0C01u32.to_le_bytes()); // FL 12.1, not known
    assert!(parse_gpu_adapter_caps(&lie).is_none());
    let mut overlap = good;
    overlap[40..44].copy_from_slice(&GPU_CAP_VULKAN_API.to_le_bytes());
    assert!(parse_gpu_adapter_caps(&overlap).is_none());
    let mut badver = good;
    badver[0..4].copy_from_slice(&99u32.to_le_bytes());
    assert!(parse_gpu_adapter_caps(&badver).is_none());
    assert!(host_gpu_adapter_caps(0).is_none());
    assert!(host_gpu_adapter_caps(16).is_none());
}

#[test]
fn gpu_submit_round_trip() {
    let addr = fake_guest();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    let r = client.gpu_submit(1, 42, &[
        GpuPacket::nop(),
        GpuPacket::clear(0xFF00_0000, 1000, 0),
        GpuPacket::draw(3, 1, 0, 0, 4),
        GpuPacket::dispatch(8, 8, 1),
        GpuPacket::barrier(1, 2),
    ]).unwrap();
    // Honest execution: dummy/software GPU ran all five,
    // flagged dummy, never claimed real GTX/Vulkan work.
    assert_eq!(r.validated_packets, 5);
    assert_eq!(r.executed_packets, 5);
    assert!(!r.executor_unavailable());
    assert!(r.executed());
    assert!(r.dummy_executed());
    assert_eq!((r.queue_id, r.submit_id), (1, 42));
    // Bad submissions fail client-side, never reach the wire.
    assert!(client.gpu_submit(0, 42, &[GpuPacket::nop()]).is_err());
    assert!(client.gpu_submit(1, 0, &[GpuPacket::nop()]).is_err());
    assert!(client.gpu_submit(1, 42, &[]).is_err());
    assert!(client.gpu_submit(1, 42, &[GpuPacket::draw(0, 1, 0, 0, 4)]).is_err());
    assert!(client.gpu_submit(1, 42, &[GpuPacket::draw(3, 1, 0, 0, 99)]).is_err());
    assert!(client.gpu_submit(1, 42, &[GpuPacket::clear(0, 1001, 0)]).is_err());
    assert!(client.gpu_submit(1, 42, &[GpuPacket::barrier(0, 2)]).is_err());
    assert!(client.gpu_submit(1, 42,
        &[GpuPacket { opcode: 99, words: vec![] }]).is_err());
    // Answerer fail-closed: truncated, bad version, count lie.
    assert_eq!(answer_gpu_submit(&[1, 0, 0, 0]).0,
               STATUS_INVALID_PARAMETER);
    assert_eq!(answer_gpu_submit(&[0u8; 32]).0,
               STATUS_INVALID_PARAMETER);
    // Parser fail-closed: truncated, executed without flag,
    // executed > validated, unavailable + execution claim.
    let (_, good) = answer_gpu_submit(&{
        let mut p = Vec::new();
        for v in [GPU_SUBMIT_VERSION, 1, 7, 1, 8, 0] {
            p.extend_from_slice(&v.to_le_bytes());
        }
        p.extend_from_slice(&GPU_OP_NOP.to_le_bytes());
        p.extend_from_slice(&0u32.to_le_bytes());
        p
    });
    assert!(parse_gpu_submit_result(&good).is_some());
    assert!(parse_gpu_submit_result(&good[..20]).is_none());
    let mut lie = good.clone();
    lie[20..24].copy_from_slice(&0u32.to_le_bytes()); // dummy, executed!=validated
    assert!(parse_gpu_submit_result(&lie).is_none());
    let mut lie1b = good.clone();
    lie1b[24..28].copy_from_slice(
        &GPU_SUBMIT_VALIDATED.to_le_bytes()); // executed=1, no EXECUTED flag
    assert!(parse_gpu_submit_result(&lie1b).is_none());
    let mut lie2 = good.clone();
    lie2[20..24].copy_from_slice(&2u32.to_le_bytes()); // executed > validated
    lie2[24..28].copy_from_slice(
        &(GPU_SUBMIT_VALIDATED | GPU_SUBMIT_EXECUTED).to_le_bytes());
    assert!(parse_gpu_submit_result(&lie2).is_none());
    let mut lie3 = good;
    lie3[20..24].copy_from_slice(&1u32.to_le_bytes());
    lie3[24..28].copy_from_slice(&(GPU_SUBMIT_VALIDATED
        | GPU_SUBMIT_EXECUTED | GPU_SUBMIT_EXECUTOR_UNAVAILABLE).to_le_bytes());
    assert!(parse_gpu_submit_result(&lie3).is_none());
}

#[test]
fn gpu_present_round_trip() {
    let addr = fake_guest();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    // Present the dummy-executor frame shape: 64x64 BGRA8,
    // checksum from the service-77 dummy framebuffer.
    let r = client.gpu_present(7, 64, 64, 0xb7c9_03a8).unwrap();
    // Honest presentation: recorded in dummy state, flagged
    // dummy, never claimed as a real Wayland/Vulkan present.
    assert_eq!((r.frame_id, r.width, r.height), (7, 64, 64));
    assert_eq!(r.format, GPU_PRESENT_FORMAT_BGRA8);
    assert_eq!(r.checksum, 0xb7c9_03a8);
    assert!(r.presented());
    assert!(r.dummy_presented());
    assert!(!r.presenter_unavailable());
    assert_eq!(r.presented_count, 1);
    // Second present bumps the recorded count in dummy state.
    let r2 = client.gpu_present(8, 1920, 1080, 0x1234_5678).unwrap();
    assert_eq!(r2.presented_count, 2);
    assert!(r2.dummy_presented());
    // Bad presents fail client-side, never reach the wire.
    assert!(client.gpu_present(0, 64, 64, 0xb7c9_03a8).is_err());
    assert!(client.gpu_present(7, 0, 64, 0xb7c9_03a8).is_err());
    assert!(client.gpu_present(7, 64, 8193, 0xb7c9_03a8).is_err());
    assert!(client.gpu_present(7, 8192, 8192, 0xb7c9_03a8).is_err());
    assert!(client.gpu_present(7, 64, 64, 0).is_err());
    // Answerer fail-closed: truncated, bad version, bad format.
    assert_eq!(answer_gpu_present(&[1, 0, 0, 0]).0,
               STATUS_INVALID_PARAMETER);
    assert_eq!(answer_gpu_present(&[0u8; 32]).0,
               STATUS_INVALID_PARAMETER);
    let mut bad_fmt = GpuPresentRequest::bgra8(7, 64, 64, 0xb7c9_03a8)
        .encode().unwrap();
    bad_fmt[16..20].copy_from_slice(&99u32.to_le_bytes());
    assert_eq!(answer_gpu_present(&bad_fmt).0,
               STATUS_INVALID_PARAMETER);
    // Parser fail-closed: truncated, dummy without presented,
    // presented_count without PRESENTED flag, unavailable +
    // presentation claim, nonzero reserved.
    let (_, good) = answer_gpu_present(
        &GpuPresentRequest::bgra8(7, 64, 64, 0xb7c9_03a8)
            .encode().unwrap());
    assert!(parse_gpu_present_result(&good).is_some());
    assert!(parse_gpu_present_result(&good[..20]).is_none());
    let mut lie = good.clone();
    lie[24..28].copy_from_slice(&0u32.to_le_bytes()); // dummy, count 0
    assert!(parse_gpu_present_result(&lie).is_none());
    let mut lie1b = good.clone();
    lie1b[20..24].copy_from_slice(
        &GPU_PRESENT_VALIDATED.to_le_bytes()); // count=1, no PRESENTED
    assert!(parse_gpu_present_result(&lie1b).is_none());
    let mut lie2 = good.clone();
    lie2[20..24].copy_from_slice(&(GPU_PRESENT_VALIDATED
        | GPU_PRESENT_PRESENTED | GPU_PRESENT_DUMMY_PRESENTED
        | GPU_PRESENT_PRESENTER_UNAVAILABLE).to_le_bytes());
    assert!(parse_gpu_present_result(&lie2).is_none());
    let mut lie3 = good;
    lie3[36..40].copy_from_slice(&1u32.to_le_bytes()); // reserved
    assert!(parse_gpu_present_result(&lie3).is_none());
}

#[test]
fn dxg_fence_round_trip() {
    let addr = fake_guest();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    let a = client.dxg_fence(DXG_FENCE_WAIT_CHECK, 42, 7).unwrap();
    assert!(!a.signaled()); assert_eq!(a.completed, 0); assert!(a.ntsync_shape());
    let b = client.dxg_fence(DXG_FENCE_SIGNAL, 42, 7).unwrap();
    assert!(b.signaled()); assert_eq!(b.completed, 7);
    let c = client.dxg_fence(DXG_FENCE_WAIT_CHECK, 42, 7).unwrap();
    assert!(c.signaled());
    // Monotonic: regressing signal fails closed guest-side.
    assert!(client.dxg_fence(DXG_FENCE_SIGNAL, 42, 3).is_err());
    assert!(client.dxg_fence(99, 42, 7).is_err());
    assert!(client.dxg_fence(DXG_FENCE_SIGNAL, 0, 7).is_err());
    assert_eq!(answer_dxg_fence(&[0u8; 32]).0, STATUS_INVALID_PARAMETER);
    let (_, good) = answer_dxg_fence(&DxgFenceRequest{op:1,fence_id:9,value:5}.encode().unwrap());
    assert!(parse_dxg_fence_result(&good).is_some());
    let mut lie = good.clone(); lie[16..20].copy_from_slice(&1u32.to_le_bytes());
    assert!(parse_dxg_fence_result(&lie).is_none()); // no NTSYNC_SHAPE honesty flag
}

#[test]
fn reg_enum_round_trip() {
    let addr = fake_guest();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    // Subkeys of the fake tree, one page.
    let page = client.reg_enum(REG_ENUM_SUBKEYS, r"HKCU\Software\RustyTree", 0, 256).unwrap();
    assert!(!page.has_more());
    assert_eq!(page.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
               vec!["SeatProof", "Doorbell"]);
    // Values paged 1 at a time: default, Seat, Count.
    let p1 = client.reg_enum(REG_ENUM_VALUES, r"HKCU\Software\RustyTree", 0, 1).unwrap();
    assert!(p1.has_more());
    assert_eq!(p1.entries[0].name, "");
    assert_eq!(p1.entries[0].value_type, REG_SZ);
    assert_eq!(p1.entries[0].data, b"root\0");
    // Whole walk via reg_enum_all.
    let all = client.reg_enum_all(REG_ENUM_VALUES, r"HKCU\Software\RustyTree").unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!(all[1].name, "Seat");
    assert_eq!(all[2].name, "Count");
    assert_eq!(all[2].value_type, REG_DWORD);
    assert_eq!(all[2].data, vec![7, 0, 0, 0]);
    // Start past end: empty page, still OK. Bare hive root.
    let past = client.reg_enum(REG_ENUM_VALUES, r"HKCU\Software\RustyTree", 99, 8).unwrap();
    assert!(past.entries.is_empty() && !past.has_more());
    let root = client.reg_enum_all(REG_ENUM_SUBKEYS, "HKCU").unwrap();
    assert_eq!(root[0].name, "Software");
    // Unknown key fails closed with NOT_FOUND status.
    assert_eq!(client.reg_enum(REG_ENUM_VALUES, r"HKCU\Software\Nope", 0, 8).unwrap_err(),
               SeatError::GuestStatus(STATUS_OBJECT_NAME_NOT_FOUND));
    // Bad kind/count/path never reach the wire.
    for (kind, max, path) in [(3, 8, r"HKCU\Software"), (1, 0, r"HKCU\Software"),
                              (1, 257, r"HKCU\Software"), (1, 8, r"HKXX\Software"),
                              (1, 8, r"HKCU\\Software"), (1, 8, r"HKCU\Software\")] {
        assert_eq!(client.reg_enum(kind, path, 0, max).unwrap_err(),
                   SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
    }
    // Answerer-side validation: bad version/reserved/truncated.
    assert_eq!(answer_reg_enum(&[0u8; 24]).0, STATUS_INVALID_PARAMETER);
    let mut bad = encode_reg_enum(1, 0, 8, r"HKCU\Software").unwrap();
    bad[16] = 1; // reserved nonzero
    assert_eq!(answer_reg_enum(&bad).0, STATUS_INVALID_PARAMETER);
    let good = encode_reg_enum(2, 0, 8, r"HKCU\Software\RustyTree").unwrap();
    assert_eq!(answer_reg_enum(&good[..good.len() - 1]).0, STATUS_INVALID_PARAMETER);
    // Parser rejects lying pages: HAS_MORE on a short page,
    // trailing bytes, missing VALIDATED.
    let (_, page_bytes) = answer_reg_enum(&good);
    let mut lying = page_bytes.clone();
    lying[16] = (REG_ENUM_VALIDATED | REG_ENUM_HAS_MORE) as u8;
    assert!(parse_reg_enum(&lying, 2, 0, 8).is_none());
    let mut trailing = page_bytes.clone();
    trailing.push(0);
    assert!(parse_reg_enum(&trailing, 2, 0, 8).is_none());
    let mut unvalidated = page_bytes;
    unvalidated[16] = 0;
    assert!(parse_reg_enum(&unvalidated, 2, 0, 8).is_none());
}

fn fence_plan_payload() -> Vec<u8> {
    // Wire shape exactly as fence_root::encode_arm_request:
    // version u32=1 + plan render() text. Built by hand here so
    // the seat test pins the wire, not the emitter.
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
fn fence_establish_round_trip() {
    let addr = fake_guest();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    let payload = fence_plan_payload();
    let r = client.fence_establish(&payload).unwrap();
    assert!(r.established);
    assert_eq!((r.steps_ok, r.steps_total, r.unwound), (5, 5, 0));
    assert!(r.text.contains("arm step dirs ZwCreateDirectoryObject nk=partial ok"));
    assert!(r.text.contains("arm step token SeFilterToken nk=partial ok"));
    assert!(r.text.contains("membrane stub NK"));
    // Same fence again over the same seat: answerer state is
    // persistent, duplicate mount fails closed, established=false
    // travels back with the record instead of a bare status.
    let r2 = client.fence_establish(&payload).unwrap();
    assert!(!r2.established);
    assert_eq!((r2.steps_ok, r2.steps_total, r2.unwound), (0, 1, 0));
    // Bad version/size never reach the wire client-side;
    // answerer rejects bad version and escape-root plans.
    let mut bad = payload.clone(); bad[0] = 9;
    assert_eq!(client.fence_establish(&bad).unwrap_err(),
               SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
    assert_eq!(answer_fence_establish(&bad).0, STATUS_INVALID_PARAMETER);
    let escape = {
        let t = String::from_utf8(payload[4..].to_vec()).unwrap()
            .replace(r"\REGISTRY\USER\RustyTree_", r"\REGISTRY\USER\Other_");
        let mut v = FENCE_ESTABLISH_VERSION.to_le_bytes().to_vec();
        v.extend_from_slice(t.as_bytes()); v
    };
    assert_eq!(answer_fence_establish(&escape).0, STATUS_INVALID_PARAMETER);
    // Parser rejects lying headers: established with unwound,
    // header/text disagreement, truncated text.
    let (_, good) = answer_fence_establish(&payload);
    assert!(parse_fence_establish_result(&good).unwrap().established);
    let mut lie = good.clone(); lie[16..20].copy_from_slice(&1u32.to_le_bytes());
    assert!(parse_fence_establish_result(&lie).is_none());
    let mut lie2 = good.clone(); lie2[4..8].copy_from_slice(&0u32.to_le_bytes());
    assert!(parse_fence_establish_result(&lie2).is_none());
    assert!(parse_fence_establish_result(&good[..good.len() - 1]).is_none());
}

fn logon_plan_payload() -> Vec<u8> {
    // Literal wire text: the seat test pins the wire, not the
    // nk-logon emitter. LSA-secret reference only, no password.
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

#[test]
fn logon_arm_round_trip() {
    let addr = fake_guest();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    let payload = logon_plan_payload();
    let r = client.logon_arm(&payload).unwrap();
    assert!(r.established);
    assert_eq!((r.steps_ok, r.steps_total, r.unwound), (6, 6, 0));
    assert!(r.text.contains("logon-arm step validate ok"));
    assert!(r.text.contains("logon-arm step session-arm ok"));
    assert!(r.text.contains("membrane stub NK"));
    assert!(r.text.contains("autologon not applied in NK guest"));
    assert!(r.text.contains("AutoAdminLogon REG_SZ \"1\""));
    assert!(r.text.contains("DefaultPassword DELETE"));
    // Same arm again over the same seat: answerer state is
    // persistent, single-session guard refuses, established=false
    // travels back with the refusal record.
    let r2 = client.logon_arm(&payload).unwrap();
    assert!(!r2.established);
    assert_eq!((r2.steps_ok, r2.steps_total, r2.unwound), (0, 1, 0));
    assert!(r2.text.contains("already exist"));
    // Bad target (nk-overlay, SYSTEM-only) refused with reason.
    let overlay = {
        let t = String::from_utf8(payload[4..].to_vec()).unwrap()
            .replace("target=software-hive", "target=nk-overlay");
        let mut v = 1u32.to_le_bytes().to_vec();
        v.extend_from_slice(t.as_bytes()); v
    };
    let r3 = client.logon_arm(&overlay).unwrap();
    assert!(!r3.established);
    assert!(r3.text.contains("nk-overlay refused"));
    // Plaintext password field on the wire: invalid parameter,
    // value never echoed in any reply.
    let evil = {
        let t = String::from_utf8(payload[4..].to_vec()).unwrap()
            .replace("secret-ref=lsa:DefaultPassword", "password=hunter2");
        let mut v = 1u32.to_le_bytes().to_vec();
        v.extend_from_slice(t.as_bytes()); v
    };
    assert_eq!(client.logon_arm(&evil).unwrap_err(),
               SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
    let (st, data) = answer_logon_arm(&evil);
    assert_eq!(st, STATUS_INVALID_PARAMETER);
    assert!(!String::from_utf8_lossy(&data).contains("hunter2"));
    // Bad version never reaches the wire client-side.
    let mut bad = payload.clone(); bad[0] = 9;
    assert_eq!(client.logon_arm(&bad).unwrap_err(),
               SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
    assert_eq!(answer_logon_arm(&bad).0, STATUS_INVALID_PARAMETER);
    // Parser rejects lying headers.
    let (_, good) = answer_logon_arm(&payload);
    assert!(parse_logon_arm_result(&good).unwrap().established);
    let mut lie = good.clone(); lie[16..20].copy_from_slice(&1u32.to_le_bytes());
    assert!(parse_logon_arm_result(&lie).is_none());
    let mut lie2 = good.clone(); lie2[4..8].copy_from_slice(&0u32.to_le_bytes());
    assert!(parse_logon_arm_result(&lie2).is_none());
    assert!(parse_logon_arm_result(&good[..good.len() - 1]).is_none());
}

fn logoff_payload(session: u32, user: &str, force: u32) -> Vec<u8> {
    // Literal wire text: the seat test pins the wire.
    let text = format!("session={session}\nuser={user}\nforce={force}\n");
    let mut v = 1u32.to_le_bytes().to_vec();
    v.extend_from_slice(text.as_bytes());
    v
}

#[test]
fn logoff_round_trip() {
    let addr = fake_guest();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    // Logoff before any arm: refused, logged_off=0, established
    // stays false, refusal record travels back.
    let r = client.logoff(&logoff_payload(1, "mikal", 0)).unwrap();
    assert!(!r.logged_off && !r.established);
    assert_eq!((r.steps_ok, r.steps_total), (0, 1));
    assert!(r.text.contains("no interactive session is armed"));
    // Arm the session (svc82), then logoff naming a wrong
    // session / wrong user refuses and changes nothing.
    assert!(client.logon_arm(&logon_plan_payload()).unwrap().established);
    let r = client.logoff(&logoff_payload(2, "mikal", 0)).unwrap();
    assert!(!r.logged_off);
    assert!(r.text.contains("armed interactive session is 1"));
    let r = client.logoff(&logoff_payload(1, "other", 0)).unwrap();
    assert!(!r.logged_off);
    assert!(r.text.contains("different user"));
    let r = client.logoff(&logoff_payload(0, "mikal", 0)).unwrap();
    assert!(!r.logged_off);
    assert!(r.text.contains("session 0 is services-only"));
    // Exact session+user: stub accepts, disarms, established
    // still false (membrane, no NK guest session ended).
    let r = client.logoff(&logoff_payload(1, "mikal", 0)).unwrap();
    assert!(r.logged_off && !r.established);
    assert_eq!((r.steps_ok, r.steps_total), (3, 3));
    assert!(r.text.contains("logoff step logoff-session ok"));
    assert!(r.text.contains("no NK guest session was logged off"));
    // Second logoff refused; re-arm + force logoff lifecycle.
    assert!(!client.logoff(&logoff_payload(1, "mikal", 0)).unwrap().logged_off);
    assert!(client.logon_arm(&logon_plan_payload()).unwrap().established);
    let r = client.logoff(&logoff_payload(1, "mikal", 1)).unwrap();
    assert!(r.logged_off && r.text.contains("force=1"));
    // Plaintext password field: invalid parameter, un-echoed.
    let evil = {
        let t = "session=1\npassword=hunter2\nforce=0\n";
        let mut v = 1u32.to_le_bytes().to_vec();
        v.extend_from_slice(t.as_bytes()); v
    };
    assert_eq!(client.logoff(&evil).unwrap_err(),
               SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
    let (st, data) = answer_logoff(&evil);
    assert_eq!(st, STATUS_INVALID_PARAMETER);
    assert!(!String::from_utf8_lossy(&data).contains("hunter2"));
    // Bad version never reaches the wire client-side.
    let mut bad = logoff_payload(1, "mikal", 0); bad[0] = 9;
    assert_eq!(client.logoff(&bad).unwrap_err(),
               SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
    assert_eq!(answer_logoff(&bad).0, STATUS_INVALID_PARAMETER);
    // Parser rejects lying headers: established=1, logged_off
    // with a failed step, truncated text.
    let mut st = LogonArmState::default();
    let _ = answer_logon_arm_with_state(&mut st, &logon_plan_payload());
    let (_, good) = answer_logoff_with_state(
        &mut st, &logoff_payload(1, "mikal", 0));
    assert!(parse_logoff_result(&good).unwrap().logged_off);
    let mut lie = good.clone(); lie[16..20].copy_from_slice(&1u32.to_le_bytes());
    assert!(parse_logoff_result(&lie).is_none());
    let mut lie2 = good.clone(); lie2[8..12].copy_from_slice(&2u32.to_le_bytes());
    assert!(parse_logoff_result(&lie2).is_none());
    assert!(parse_logoff_result(&good[..good.len() - 1]).is_none());
}

fn shutdown_payload(session: u32, user: &str, force: u32) -> Vec<u8> {
    // Literal wire text: the seat test pins the wire.
    let text = format!("session={session}\nuser={user}\nforce={force}\n");
    let mut v = 1u32.to_le_bytes().to_vec();
    v.extend_from_slice(text.as_bytes());
    v
}

#[test]
fn shutdown_round_trip() {
    let addr = fake_guest();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    // Shutdown before any arm: refused, shut_down=0, established
    // stays false, refusal record travels back.
    let r = client.shutdown(&shutdown_payload(1, "mikal", 0)).unwrap();
    assert!(!r.shut_down && !r.established);
    assert_eq!((r.steps_ok, r.steps_total), (0, 1));
    assert!(r.text.contains("no interactive session is armed"));
    // Arm the session (svc82), then shutdown naming a wrong
    // session / wrong user refuses and changes nothing.
    assert!(client.logon_arm(&logon_plan_payload()).unwrap().established);
    let r = client.shutdown(&shutdown_payload(2, "mikal", 0)).unwrap();
    assert!(!r.shut_down);
    assert!(r.text.contains("armed interactive session is 1"));
    let r = client.shutdown(&shutdown_payload(1, "other", 0)).unwrap();
    assert!(!r.shut_down);
    assert!(r.text.contains("different user"));
    let r = client.shutdown(&shutdown_payload(0, "mikal", 0)).unwrap();
    assert!(!r.shut_down);
    assert!(r.text.contains("session 0 is services-only"));
    // Exact session+user: stub accepts, disarms, established
    // still false (membrane, no NK guest session ended).
    let r = client.shutdown(&shutdown_payload(1, "mikal", 0)).unwrap();
    assert!(r.shut_down && !r.established);
    assert_eq!((r.steps_ok, r.steps_total), (3, 3));
    assert!(r.text.contains("shutdown step shutdown-session ok"));
    assert!(r.text.contains("no NK guest session was shut down and nothing was powered off"));
    // Second shutdown refused; re-arm + force shutdown lifecycle.
    assert!(!client.shutdown(&shutdown_payload(1, "mikal", 0)).unwrap().shut_down);
    assert!(client.logon_arm(&logon_plan_payload()).unwrap().established);
    let r = client.shutdown(&shutdown_payload(1, "mikal", 1)).unwrap();
    assert!(r.shut_down && r.text.contains("force=1"));
    // Plaintext password field: invalid parameter, un-echoed.
    let evil = {
        let t = "session=1\npassword=hunter2\nforce=0\n";
        let mut v = 1u32.to_le_bytes().to_vec();
        v.extend_from_slice(t.as_bytes()); v
    };
    assert_eq!(client.shutdown(&evil).unwrap_err(),
               SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
    let (st, data) = answer_shutdown(&evil);
    assert_eq!(st, STATUS_INVALID_PARAMETER);
    assert!(!String::from_utf8_lossy(&data).contains("hunter2"));
    // Bad version never reaches the wire client-side.
    let mut bad = shutdown_payload(1, "mikal", 0); bad[0] = 9;
    assert_eq!(client.shutdown(&bad).unwrap_err(),
               SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
    assert_eq!(answer_shutdown(&bad).0, STATUS_INVALID_PARAMETER);
    // Parser rejects lying headers: established=1, shut_down
    // with a failed step, truncated text.
    let mut st = LogonArmState::default();
    let _ = answer_logon_arm_with_state(&mut st, &logon_plan_payload());
    let (_, good) = answer_shutdown_with_state(
        &mut st, &shutdown_payload(1, "mikal", 0));
    assert!(parse_shutdown_result(&good).unwrap().shut_down);
    let mut lie = good.clone(); lie[16..20].copy_from_slice(&1u32.to_le_bytes());
    assert!(parse_shutdown_result(&lie).is_none());
    let mut lie2 = good.clone(); lie2[8..12].copy_from_slice(&2u32.to_le_bytes());
    assert!(parse_shutdown_result(&lie2).is_none());
    assert!(parse_shutdown_result(&good[..good.len() - 1]).is_none());
}

fn clipboard_payload(verb: &str, session: u32, user: &str, extra: &str) -> Vec<u8> {
    // Literal wire text: the seat test pins the wire.
    let text = format!("verb={verb}\nsession={session}\nuser={user}\n{extra}");
    let mut v = 1u32.to_le_bytes().to_vec();
    v.extend_from_slice(text.as_bytes());
    v
}

#[test]
fn clipboard_round_trip() {
    let addr = fake_guest();
    let mut client = SeatClient::connect_tcp(&addr, Duration::from_secs(2)).unwrap();
    // Advertise before any arm: refused, accepted=0, generation
    // 0, established stays false, refusal record travels back.
    let r = client.clipboard(&clipboard_payload(
        "advertise", 1, "mikal", "formats=cf-unicodetext\n")).unwrap();
    assert!(!r.accepted && !r.established);
    assert_eq!((r.generation, r.formats_count), (0, 0));
    assert!(r.text.contains("no clipboard owner is armed"));
    // Session 0 arm refused (no session-0 fallback); exact
    // session+user arm accepted, generation still 0.
    let r = client.clipboard(&clipboard_payload("arm", 0, "mikal", "")).unwrap();
    assert!(!r.accepted && r.text.contains("session 0 is services-only"));
    let r = client.clipboard(&clipboard_payload("arm", 1, "mikal", "")).unwrap();
    assert!(r.accepted && !r.established);
    assert_eq!((r.generation, r.formats_count), (0, 0));
    // Second owner (different session or user) refused whole;
    // same-owner re-arm idempotent ok.
    assert!(!client.clipboard(&clipboard_payload("arm", 2, "mikal", ""))
        .unwrap().accepted);
    assert!(!client.clipboard(&clipboard_payload("arm", 1, "other", ""))
        .unwrap().accepted);
    assert!(client.clipboard(&clipboard_payload("arm", 1, "mikal", ""))
        .unwrap().accepted);
    // Advertise formats only (delayed render, no data yet).
    let r = client.clipboard(&clipboard_payload(
        "advertise", 1, "mikal", "formats=cf-unicodetext,cf-hdrop\n")).unwrap();
    assert!(r.accepted && !r.established);
    assert_eq!((r.generation, r.formats_count), (1, 2));
    // Unknown format, duplicate, wrong session/user: refused
    // whole, generation does not move.
    for p in [
        clipboard_payload("advertise", 1, "mikal", "formats=text/html\n"),
        clipboard_payload("advertise", 1, "mikal", "formats=png,png\n"),
        clipboard_payload("advertise", 2, "mikal", "formats=png\n"),
        clipboard_payload("advertise", 1, "other", "formats=png\n"),
        clipboard_payload("clear", 0, "mikal", ""),
    ] {
        let r = client.clipboard(&p).unwrap();
        assert!(!r.accepted && !r.established);
        assert_eq!((r.generation, r.formats_count), (1, 2));
    }
    // Delayed render: stale generation and unadvertised format
    // refused; current generation + advertised format issues
    // the one outstanding ticket; second request refused.
    let r = client.clipboard(&clipboard_payload("request", 1, "mikal",
        "format=cf-unicodetext\ngeneration=0\n")).unwrap();
    assert!(!r.accepted && r.text.contains("stale generation"));
    let r = client.clipboard(&clipboard_payload("request", 1, "mikal",
        "format=png\ngeneration=1\n")).unwrap();
    assert!(!r.accepted && r.text.contains("not in the current advertisement"));
    let r = client.clipboard(&clipboard_payload("request", 1, "mikal",
        "format=cf-unicodetext\ngeneration=1\n")).unwrap();
    assert!(r.accepted && r.text.contains("ticket=1"));
    let r = client.clipboard(&clipboard_payload("request", 1, "mikal",
        "format=cf-hdrop\ngeneration=1\n")).unwrap();
    assert!(!r.accepted && r.text.contains("already outstanding"));
    // Bad-hex supply: invalid parameter, un-echoed, ticket NOT
    // consumed (malformed wire never reaches the membrane).
    let evil_hex = clipboard_payload("supply", 1, "mikal",
        "ticket=1\ndata-hex=zz\n");
    assert_eq!(client.clipboard(&evil_hex).unwrap_err(),
               SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
    // Wrong ticket refused; the real ticket still supplies.
    // Payload bytes never appear in the reply, only the length.
    let bytes: Vec<u8> = "hello".encode_utf16().chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes).collect();
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let r = client.clipboard(&clipboard_payload("supply", 1, "mikal",
        &format!("ticket=99\ndata-hex={hex}\n"))).unwrap();
    assert!(!r.accepted && r.text.contains("no outstanding render ticket"));
    let r = client.clipboard(&clipboard_payload("supply", 1, "mikal",
        &format!("ticket=1\ndata-hex={hex}\n"))).unwrap();
    assert!(r.accepted && !r.established);
    assert!(r.text.contains("verb=supply") && r.text.contains("bytes=12"));
    assert!(!r.text.contains(&hex));
    // Ticket is single-use; clear increments generation and
    // renders refuse until re-advertise.
    let r = client.clipboard(&clipboard_payload("supply", 1, "mikal",
        &format!("ticket=1\ndata-hex={hex}\n"))).unwrap();
    assert!(!r.accepted);
    let r = client.clipboard(&clipboard_payload("clear", 1, "mikal", "")).unwrap();
    assert!(r.accepted);
    assert_eq!((r.generation, r.formats_count), (2, 0));
    let r = client.clipboard(&clipboard_payload("request", 1, "mikal",
        "format=cf-unicodetext\ngeneration=2\n")).unwrap();
    assert!(!r.accepted && r.text.contains("nothing advertised"));
    // Plaintext password field: invalid parameter, un-echoed,
    // no state change (direct answerer check).
    let mut st = ClipboardState::default();
    let _ = answer_clipboard_with_state(
        &mut st, &clipboard_payload("arm", 1, "mikal", ""));
    let _ = answer_clipboard_with_state(&mut st, &clipboard_payload(
        "advertise", 1, "mikal", "formats=cf-unicodetext\n"));
    let evil = {
        let t = "verb=clear\nsession=1\nuser=mikal\npassword=hunter2\n";
        let mut v = 1u32.to_le_bytes().to_vec();
        v.extend_from_slice(t.as_bytes()); v
    };
    assert_eq!(client.clipboard(&evil).unwrap_err(),
               SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
    let (status, data) = answer_clipboard_with_state(&mut st, &evil);
    assert_eq!(status, STATUS_INVALID_PARAMETER);
    assert!(data.is_empty());
    assert_eq!(st.clipboard.generation(), 1);
    // Oversize past the frame cap: invalid parameter both
    // sides, no state change, ticket semantics untouched.
    let mut big = vec![0u8; CLIPBOARD_MAX + 1];
    big[..4].copy_from_slice(&1u32.to_le_bytes());
    assert_eq!(client.clipboard(&big).unwrap_err(),
               SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
    assert_eq!(answer_clipboard_with_state(&mut st, &big).0,
               STATUS_INVALID_PARAMETER);
    assert_eq!(st.clipboard.generation(), 1);
    // Bad version never reaches the wire client-side.
    let mut bad = clipboard_payload("clear", 1, "mikal", ""); bad[0] = 9;
    assert_eq!(client.clipboard(&bad).unwrap_err(),
               SeatError::GuestStatus(STATUS_INVALID_PARAMETER));
    assert_eq!(answer_clipboard(&bad).0, STATUS_INVALID_PARAMETER);
    // Parser rejects lying headers: established=1, generation
    // or formats_count disagreeing with the render, truncated.
    let (_, good) = answer_clipboard_with_state(
        &mut st, &clipboard_payload("clear", 1, "mikal", ""));
    let parsed = parse_clipboard_result(&good).unwrap();
    assert!(parsed.accepted && !parsed.established);
    assert_eq!((parsed.generation, parsed.formats_count), (2, 0));
    let mut lie = good.clone(); lie[16..20].copy_from_slice(&1u32.to_le_bytes());
    assert!(parse_clipboard_result(&lie).is_none());
    let mut lie2 = good.clone(); lie2[8..12].copy_from_slice(&7u32.to_le_bytes());
    assert!(parse_clipboard_result(&lie2).is_none());
    let mut lie3 = good.clone(); lie3[12..16].copy_from_slice(&1u32.to_le_bytes());
    assert!(parse_clipboard_result(&lie3).is_none());
    assert!(parse_clipboard_result(&good[..good.len() - 1]).is_none());
}

#[test]
fn svc85_host_wayland_selection_same_state() {
    // Host Wayland data-control bridge drives the same svc85
    // state the guest wire answers from: one clipboard truth.
    let mut st = ClipboardState::default();
    let (status, _) = answer_clipboard_with_state(
        &mut st, &clipboard_payload("arm", 1, "mikal", ""));
    assert_eq!(status, STATUS_OK);
    let out = st.host_selection_changed(
        1, "mikal", 10, &["text/plain;charset=utf-8"]).unwrap();
    assert_eq!(format!("{out:?}"), "Advertised { generation: 1 }");
    // Guest wire sees the host advertisement, established=0.
    let (status, data) = answer_clipboard_with_state(
        &mut st, &clipboard_payload("request", 1, "mikal",
            "format=cf-unicodetext\ngeneration=1\n"));
    assert_eq!(status, STATUS_OK);
    let r = parse_clipboard_result(&data).unwrap();
    assert!(r.accepted && !r.established);
    assert_eq!((r.generation, r.formats_count), (1, 1));
    // Host supply answers the guest ticket in the same state.
    assert_eq!(st.host_supply_text(1, "mikal", b"host text").unwrap(), 20);
    assert!(st.clipboard.rendered(
        seat_clipboard::Format::UnicodeText).is_some());
    // Duplicate host sequence deduped; unknown MIME refused
    // whole; generation does not move on either.
    let out = st.host_selection_changed(
        1, "mikal", 10, &["text/plain"]).unwrap();
    assert_eq!(format!("{out:?}"), "Deduped { generation: 1 }");
    assert!(st.host_selection_changed(
        1, "mikal", 11, &["text/html"]).is_err());
    assert_eq!(st.clipboard.generation(), 1);
    assert!(!st.host.established());
}

#[test]
fn svc85_guest_supply_offered_to_host() {
    // Guest advertise/supply over the svc85 wire, host send
    // answered from that same state (delayed render first).
    let mut st = ClipboardState::default();
    let _ = answer_clipboard_with_state(
        &mut st, &clipboard_payload("arm", 1, "mikal", ""));
    let _ = answer_clipboard_with_state(&mut st, &clipboard_payload(
        "advertise", 1, "mikal", "formats=cf-unicodetext\n"));
    let first = st.answer_host_send(
        1, "mikal", "text/plain;charset=utf-8").unwrap();
    let ticket = match first {
        seat_clipboard_wayland::HostSend::RenderRequested {
            ticket, generation } => {
            assert_eq!(generation, 1);
            ticket
        }
        other => panic!("expected RenderRequested, got {other:?}"),
    };
    let hex: String = "guest text".encode_utf16().chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes).map(|b| format!("{b:02x}")).collect();
    let (status, data) = answer_clipboard_with_state(
        &mut st, &clipboard_payload("supply", 1, "mikal",
            &format!("ticket={ticket}\ndata-hex={hex}\n")));
    assert_eq!(status, STATUS_OK);
    assert!(parse_clipboard_result(&data).unwrap().accepted);
    assert_eq!(
        st.answer_host_send(1, "mikal", "text/plain;charset=utf-8").unwrap(),
        seat_clipboard_wayland::HostSend::Bytes(b"guest text".to_vec()));
    assert!(!st.host.established());
}

#[test]
fn svc85_host_uri_list_and_bad_file_list_same_state() {
    // CF_HDROP <-> text/uri-list through the one svc85 state:
    // host uri-list selection advertises cf-hdrop, guest wire
    // request + host supply lands the canonical seat list;
    // guest POSIX list offered back as uri-list; a relative
    // guest supply refuses bad-file-list, ticket consumed.
    let mut st = ClipboardState::default();
    let _ = answer_clipboard_with_state(
        &mut st, &clipboard_payload("arm", 1, "mikal", ""));
    let out = st.host_selection_changed(
        1, "mikal", 20, &["text/uri-list"]).unwrap();
    assert_eq!(format!("{out:?}"), "Advertised { generation: 1 }");
    let (status, data) = answer_clipboard_with_state(
        &mut st, &clipboard_payload("request", 1, "mikal",
            "format=cf-hdrop\ngeneration=1\n"));
    assert_eq!(status, STATUS_OK);
    assert!(parse_clipboard_result(&data).unwrap().accepted);
    // Malformed uri-list refused whole, ticket kept.
    assert!(st.host_supply(1, "mikal",
        b"https://example.com/a.txt\r\n").is_err());
    assert!(st.clipboard.pending_ticket().is_some());
    let n = st.host_supply(1, "mikal",
        b"file:///home/mikal/a%20b.txt\r\n").unwrap();
    assert_eq!(n, "/home/mikal/a b.txt\n".len());
    assert_eq!(
        st.clipboard.rendered(seat_clipboard::Format::Hdrop)
            .unwrap().bytes,
        b"/home/mikal/a b.txt\n");
    // Same recorded list offered to host as uri-list.
    assert_eq!(
        st.answer_host_send(1, "mikal", "text/uri-list").unwrap(),
        seat_clipboard_wayland::HostSend::Bytes(
            b"file:///home/mikal/a%20b.txt\r\n".to_vec()));
    // Guest relative-path supply: semantic refusal travels,
    // accepted=0, ticket consumed, record unchanged.
    let _ = answer_clipboard_with_state(&mut st, &clipboard_payload(
        "advertise", 1, "mikal", "formats=cf-hdrop\n"));
    let (status, data) = answer_clipboard_with_state(
        &mut st, &clipboard_payload("request", 1, "mikal",
            "format=cf-hdrop\ngeneration=2\n"));
    assert_eq!(status, STATUS_OK);
    let r = parse_clipboard_result(&data).unwrap();
    assert!(r.accepted && r.text.contains("ticket=2"));
    let hex: String = b"relative.txt\n".iter()
        .map(|b| format!("{b:02x}")).collect();
    let (status, data) = answer_clipboard_with_state(
        &mut st, &clipboard_payload("supply", 1, "mikal",
            &format!("ticket=2\ndata-hex={hex}\n")));
    assert_eq!(status, STATUS_OK);
    let r = parse_clipboard_result(&data).unwrap();
    assert!(!r.accepted && !r.established);
    assert!(r.text.contains("bad CF_HDROP file-list"));
    assert!(!r.text.contains("relative.txt"));
    assert!(st.clipboard.pending_ticket().is_none());
    assert!(st.clipboard.rendered(
        seat_clipboard::Format::Hdrop).is_none());
}

#[test]
fn svc85_shared_root_file_copy_both_ways_same_state() {
    // Shared-root mapping through the one svc85 state:
    // host file copy under the root lands in the seat as
    // guest drive paths (guest edge can DROPFILES them);
    // guest drive copy under the root pastes to the host
    // as file:// URIs; outside-root refuses whole both
    // ways, established stays false.
    let mut st = ClipboardState::default();
    st.set_shared_root(Some(
        seat_clipboard::SharedRoot::new(r"Z:\share", "/srv/share")
            .unwrap()));
    let _ = answer_clipboard_with_state(
        &mut st, &clipboard_payload("arm", 1, "mikal", ""));
    let out = st.host_selection_changed(
        1, "mikal", 30, &["text/uri-list"]).unwrap();
    assert_eq!(format!("{out:?}"), "Advertised { generation: 1 }");
    let (status, _) = answer_clipboard_with_state(
        &mut st, &clipboard_payload("request", 1, "mikal",
            "format=cf-hdrop\ngeneration=1\n"));
    assert_eq!(status, STATUS_OK);
    // Outside-root host copy refused whole, ticket kept.
    assert!(st.host_supply(1, "mikal",
        b"file:///home/mikal/a.txt\r\n").is_err());
    assert!(st.clipboard.pending_ticket().is_some());
    st.host_supply(1, "mikal",
        b"file:///srv/share/a%20b.txt\r\n").unwrap();
    assert_eq!(
        st.clipboard.rendered(seat_clipboard::Format::Hdrop)
            .unwrap().bytes,
        b"Z:\\share\\a b.txt\n");
    // Guest copy under the root offered to host as URI.
    let _ = answer_clipboard_with_state(&mut st, &clipboard_payload(
        "advertise", 1, "mikal", "formats=cf-hdrop\n"));
    let (status, data) = answer_clipboard_with_state(
        &mut st, &clipboard_payload("request", 1, "mikal",
            "format=cf-hdrop\ngeneration=2\n"));
    assert_eq!(status, STATUS_OK);
    let r = parse_clipboard_result(&data).unwrap();
    assert!(r.accepted && r.text.contains("ticket=2"));
    let hex: String = b"Z:\\share\\a b.txt\n".iter()
        .map(|b| format!("{b:02x}")).collect();
    let (status, data) = answer_clipboard_with_state(
        &mut st, &clipboard_payload("supply", 1, "mikal",
            &format!("ticket=2\ndata-hex={hex}\n")));
    assert_eq!(status, STATUS_OK);
    let r = parse_clipboard_result(&data).unwrap();
    assert!(r.accepted && !r.established);
    assert_eq!(
        st.answer_host_send(1, "mikal", "text/uri-list").unwrap(),
        seat_clipboard_wayland::HostSend::Bytes(
            b"file:///srv/share/a%20b.txt\r\n".to_vec()));
    assert!(!st.host.established());
    assert!(!st.clipboard.established());
}

#[test]
fn svc85_virtual_file_stream_stages_same_state() {
    // Virtual-file FileContents streaming through svc85:
    // descriptor delayed-rendered at paste time, bounded
    // chunks transit the wire and land incrementally in
    // the explicit staging dir, uri-list paste points at
    // the staged file; a sequence mismatch aborts whole
    // and discards partial staged bytes.
    let dir = std::env::temp_dir().join(format!(
        "rt-vmci-staging-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut st = ClipboardState::default();
    st.set_staging_dir(Some(dir.clone())).unwrap();
    let call = |st: &mut ClipboardState, verb: &str, extra: &str| {
        let (status, data) = answer_clipboard_with_state(
            st, &clipboard_payload(verb, 1, "mikal", extra));
        assert_eq!(status, STATUS_OK, "{verb}");
        parse_clipboard_result(&data).unwrap()
    };
    assert!(call(&mut st, "arm", "").accepted);
    let r = call(&mut st, "advertise",
        "formats=filegroupdescriptorw,filecontents\n");
    assert!(r.accepted && r.generation == 1 && r.formats_count == 2);
    let desc = seat_clipboard::build_file_group_descriptor(&[
        seat_clipboard::VirtualFile {
            name: "streamed.bin".into(),
            size: Some(20000),
            attributes: 0,
        },
    ]).unwrap();
    let hex = seat_clipboard::supply_data_hex(&desc);
    let r = call(&mut st, "host-supply", &format!(
        "format=filegroupdescriptorw\ngeneration=1\ndata-hex={hex}\n"));
    assert!(r.accepted, "{}", r.text);
    // Mismatch leg first: wrong seq aborts, partial gone.
    let r = call(&mut st, "stream-begin",
        "generation=1\nindex=0\ntotal=20000\n");
    assert!(r.accepted && r.text.contains("verb=stream-begin ticket=1"));
    let chunk = vec![9u8; 100];
    let hex = seat_clipboard::supply_data_hex(&chunk);
    let r = call(&mut st, "stream-chunk", &format!(
        "ticket=1\nseq=0\noffset=0\ndata-hex={hex}\n"));
    assert!(r.accepted);
    let r = call(&mut st, "stream-chunk", &format!(
        "ticket=1\nseq=2\noffset=100\ndata-hex={hex}\n"));
    assert!(!r.accepted && r.text.contains("stream refused whole"));
    assert!(st.clipboard.active_stream().is_none());
    let gen_dir = dir.join("generation-1");
    assert_eq!(std::fs::read_dir(&gen_dir).unwrap().count(), 0);
    // Clean leg: 20000 bytes in bounded chunks.
    let data: Vec<u8> = (0..20000u32).map(|i| (i % 251) as u8).collect();
    let r = call(&mut st, "stream-begin",
        "generation=1\nindex=0\ntotal=20000\n");
    assert!(r.accepted && r.text.contains("ticket=2"));
    let mut seq = 0u64;
    for part in data.chunks(seat_clipboard::MAX_STREAM_CHUNK_BYTES) {
        let hex = seat_clipboard::supply_data_hex(part);
        let r = call(&mut st, "stream-chunk", &format!(
            "ticket=2\nseq={seq}\noffset={}\ndata-hex={hex}\n",
            seq * seat_clipboard::MAX_STREAM_CHUNK_BYTES as u64));
        assert!(r.accepted, "{}", r.text);
        assert!(!r.text.contains(&hex[..64]));
        seq += 1;
    }
    let r = call(&mut st, "stream-finish", "ticket=2\ntotal=20000\n");
    assert!(r.accepted && r.text.contains("verb=stream-finish"));
    let staged = gen_dir.join("streamed.bin");
    assert_eq!(std::fs::read(&staged).unwrap(), data);
    match st.answer_host_send(1, "mikal", "text/uri-list").unwrap() {
        seat_clipboard_wayland::HostSend::Bytes(uri) => {
            let text = String::from_utf8(uri).unwrap();
            assert!(text.contains("generation-1/streamed.bin"), "{text}");
        }
        other => panic!("expected uri-list, got {other:?}"),
    }
    assert!(!st.clipboard.established());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn svc85_host_virtual_writer_and_staging_cleanup() {
    // Host->guest: host files pumped into bounded seat
    // queue, guest pulls exact via wire; staged guest
    // files from a stale generation are cleaned bounded
    // on advertise, never outside the staging dir.
    let dir = std::env::temp_dir().join(format!(
        "rt-vmci-hostvirt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("host.bin");
    let data: Vec<u8> = (0..50000u32).map(|i| (i % 239) as u8).collect();
    std::fs::write(&src, &data).unwrap();
    let staging = dir.join("staging");
    std::fs::create_dir_all(&staging).unwrap();
    let mut st = ClipboardState::default();
    st.set_staging_dir(Some(staging.clone())).unwrap();
    let call = |st: &mut ClipboardState, verb: &str, extra: &str| {
        let (status, data) = answer_clipboard_with_state(
            st, &clipboard_payload(verb, 1, "mikal", extra));
        assert_eq!(status, STATUS_OK, "{verb}");
        parse_clipboard_result(&data).unwrap()
    };
    assert!(call(&mut st, "arm", "").accepted);
    let g = st.host_virtual_begin(1, "mikal",
        &[("host.bin".into(), src.clone())]).unwrap();
    let mut got = Vec::new();
    loop {
        match st.host_virtual_pump(1, "mikal").unwrap() {
            seat_clipboard_wayland::HostVirtualPump::Complete => break,
            seat_clipboard_wayland::HostVirtualPump::WaitingPull { .. } => {
                loop {
                    let r = call(&mut st, "host-stream-pull", &format!(
                        "generation={g}\nindex=0\noffset={}\ntotal=16384\n",
                        got.len()));
                    if !r.accepted {
                        assert!(r.text.contains("pull would block"),
                            "{}", r.text);
                        break;
                    }
                    let hex = r.text.lines().next().unwrap()
                        .split("data-hex=").nth(1).unwrap().to_string();
                    let eof = r.text.contains("eof=1");
                    for i in (0..hex.len()).step_by(2) {
                        got.push(u8::from_str_radix(
                            &hex[i..i + 2], 16).unwrap());
                    }
                    if eof { break; }
                }
            }
        }
    }
    assert_eq!(got, data);
    assert_eq!(st.clipboard.completed_host_streams().len(), 1);
    // Stale staged file under staging generation dir is
    // removed on next advertise; outside file kept.
    let stale_dir = staging.join(format!("generation-{g}"));
    std::fs::create_dir_all(&stale_dir).unwrap();
    std::fs::write(stale_dir.join("old.bin"), b"old").unwrap();
    let outside = dir.join("keep.bin");
    std::fs::write(&outside, b"keep").unwrap();
    // Age it past TTL via policy + cleanup clock is now;
    // stale generation alone must remove it on advertise.
    let r = call(&mut st, "advertise",
        "formats=cf-unicodetext\n");
    assert!(r.accepted);
    assert!(!stale_dir.join("old.bin").exists());
    assert_eq!(std::fs::read(&outside).unwrap(), b"keep");
    assert!(!st.clipboard.established());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn svc86_shell_records_snapshot_click_refusals() {
    // Shell-merge guest records over svc86: recorded records
    // (stub agent) -> snapshot reads merged guest truth back,
    // click-route guest-focus/guest-tray, duplicate/stale/
    // unknown/zero-surface refused exact mirroring
    // shell-merge Host::apply_guest; established=false
    // throughout, no real ManagedShell agent touched.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    let r = call(&mut st, "snapshot");
    assert!(r.accepted && !r.established);
    assert_eq!((r.wins, r.tray), (0, 0));
    assert!(r.text.contains("taskbar groups= tray=[] wins=0"));
    assert!(r.text.contains("gen=0"), "snapshot must not move gen");
    for rec in [
        "win|hwnd:1001|notepad|Untitled - Notepad|1|7",
        "win|hwnd:1002|notepad|notes.txt - Notepad|0|8",
        "win|hwnd:2001|explorer|Documents|0|9",
        "tray-add|tray:simplewall|simplewall 3.8.7",
        "tray-add|tray:volume|Volume",
        "tray-update|tray:volume|Volume 40%",
    ] {
        let r = call(&mut st, rec);
        assert!(r.accepted && !r.established, "{rec}: {}", r.text);
    }
    // Refusals exact, state unchanged, counters move.
    for (rec, reason) in [
        ("win|hwnd:1001|notepad|duplicate|0|10", "duplicate-window hwnd:1001"),
        ("tray-add|tray:volume|dup", "duplicate-tray tray:volume"),
        ("tray-update|tray:ghost|nope", "stale-tray tray:ghost"),
        ("bogus|record", "unknown-record bogus|record"),
        ("win|hwnd:3001|bad|ZeroSurface|0|0", "rail-surface-zero"),
        ("win|hwnd:3002|bad|BadSurface|0|x", "bad-surface"),
        ("win|hwnd:3003|bad|PlusSurface|0|+7", "bad-surface"),
        ("win|hwnd:3004|bad|BadFocus|2|7", "bad-focused"),
        ("win||bad|EmptyId|0|7", "empty-id"),
        ("win|hwnd:3005||EmptyGroup|0|7", "empty-group"),
        ("win-remove|hwnd:9999", "stale-window hwnd:9999"),
        ("click|hwnd:9999", "stale-window hwnd:9999"),
        ("tray-click|tray:ghost", "stale-tray tray:ghost"),
    ] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && !r.established, "{rec}");
        assert!(r.text.contains(&format!("shell refusal: {reason}")),
            "{rec}: {}", r.text);
        assert_eq!((r.wins, r.tray), (3, 2), "{rec} changed state");
    }
    // hwnd:1001 is the focused top window: task-button
    // toggle queues minimize, not redundant focus.
    let r = call(&mut st, "click|hwnd:1001");
    assert!(r.accepted);
    assert!(r.text.contains(
        "click hwnd:1001 route=guest-minimize-toggle group=notepad rail_surface=7 minimize-pending=1"),
        "{}", r.text);
    let r = call(&mut st, "tray-click|tray:volume");
    assert!(r.accepted);
    assert!(r.text.contains(
        "tray-click tray:volume route=guest-tray pending=2"));
    assert!(call(&mut st, "tray-remove|tray:simplewall").accepted);
    let r = call(&mut st, "tray-remove|tray:simplewall");
    assert!(!r.accepted && r.text.contains("stale-tray tray:simplewall"));
    assert!(call(&mut st, "win-remove|hwnd:2001").accepted);
    let r = call(&mut st, "win-remove|hwnd:2001");
    assert!(!r.accepted && r.text.contains("stale-window hwnd:2001"));
    let r = call(&mut st, "snapshot");
    assert!(r.accepted && !r.established);
    assert_eq!((r.wins, r.tray), (2, 1));
    assert!(r.text.contains(
        "taskbar groups=notepad:[hwnd:1001,hwnd:1002] tray=[tray:volume] wins=2"),
        "{}", r.text);
    assert!(r.text.contains(
        "win hwnd:1001 group=notepad title=Untitled - Notepad focused=1 surface=7"));
    assert!(r.text.contains("tray tray:volume tip=Volume 40%"));
    // Pending minimize intent exact; guest focus truth
    // unflipped by the queued host click.
    assert!(r.text.contains(
        "focus-pending count=2 ids=[minimize:hwnd:1001,tray:tray:volume]"), "{}", r.text);
    // 6 records + 13 refusals + 2 clicks + 2 removes +
    // 2 stale removes = gen 25, refused 15; snapshots free.
    assert!(r.text.contains("shell wins=2 tray=1 refused=15 gen=25"),
        "{}", r.text);
}

#[test]
fn svc86_shell_tray_hidden_overflow() {
    // Tray hidden/overflow (2026-12-24): trailing
    // hidden:0|1 on tray-add/update (4/8-field), old
    // 3/7-field visible, malformed refuses
    // bad-tray-hidden whole, snapshot carries hidden=1,
    // hidden click still queues kind-7 intent.
    // established=false throughout.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    let r = call(&mut st,
        "tray-add|tray:vol|Volume|hwnd:9301|uid:7|cb:32769|ver:0|hidden:0");
    assert!(r.accepted && r.text.contains(
        "tray-added tray:vol owner=hwnd:9301 uid=7 cb=32769 ver=0\n"),
        "{}", r.text);
    let r = call(&mut st, "tray-add|tray:hid|Hid|hidden:1");
    assert!(r.accepted && r.text.contains(
        "tray-added tray:hid hidden=1\n"), "{}", r.text);
    for rec in ["tray-add|tray:bad|Bad|hidden:2",
                "tray-add|tray:bad|Bad|hidden:01",
                "tray-add|tray:bad|Bad|hid:1",
                "tray-update|tray:hid|Hid|hidden:x"] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && r.text.contains(
            "shell refusal: bad-tray-hidden"),
            "{rec}: {}", r.text);
        assert_eq!(r.tray, 2, "{rec} changed state");
    }
    // Old 3-field update keeps hidden truth.
    let r = call(&mut st, "tray-update|tray:hid|Hid2");
    assert!(r.accepted && r.text.contains(
        "tray-updated tray:hid tip=Hid2 hidden=1\n"),
        "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("tray tray:hid tip=Hid2 hidden=1\n"),
        "{}", r.text);
    assert!(r.text.contains("tray tray:vol tip=Volume\n"),
        "{}", r.text);
    // Hidden click still routes (kind-7 intent queued).
    let r = call(&mut st, "tray-click|tray:hid");
    assert!(r.accepted && r.text.contains(
        "tray-click tray:hid route=guest-tray pending=1"),
        "{}", r.text);
    // hidden:0 clears; snapshot suffix gone.
    let r = call(&mut st, "tray-update|tray:hid|Hid2|hidden:0");
    assert!(r.accepted && r.text.contains(
        "tray-updated tray:hid tip=Hid2\n"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("tray tray:hid tip=Hid2\n")
        && !r.text.contains("tip=Hid2 hidden=1"), "{}", r.text);
    assert!(!r.established);
}

#[test]
fn svc86_shell_tray_icon_ref() {
    // Tray icon-ref (2026-12-24): trailing icon:<ref|->
    // after owner/hidden, win field-13 validation exact,
    // bad-tray-icon whole, markers excluded, absent
    // update keeps, icon:- clears, snapshot icon= exact,
    // click/context unchanged. established=false.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    let r = call(&mut st,
        "tray-add|tray:vol|Volume|hwnd:9301|uid:7|cb:32769|ver:0|hidden:0|icon:win-explorer");
    assert!(r.accepted && r.text.contains(
        "tray-added tray:vol owner=hwnd:9301 uid=7 cb=32769 ver=0 icon=win-explorer\n"),
        "{}", r.text);
    let r = call(&mut st, "tray-add|tray:hid|Hid|hidden:1|icon:win-simplewall");
    assert!(r.accepted && r.text.contains(
        "tray-added tray:hid hidden=1 icon=win-simplewall\n"),
        "{}", r.text);
    let r = call(&mut st, "tray-add|tray:plain|Plain|icon:-");
    assert!(r.accepted && r.text.contains(
        "tray-added tray:plain\n"), "{}", r.text);
    for rec in ["tray-add|tray:bad|Bad|icon:",
                "tray-add|tray:bad|Bad|icon: x",
                "tray-add|tray:bad|Bad|icon:x ",
                "tray-add|tray:start|Start|icon:win-explorer",
                "tray-add|tray:identity|sid=S-1-5-21-1 session=1|icon:-",
                "tray-add|tray:bad|Bad|icon:win-x|hidden:1",
                "tray-update|tray:vol|Volume|icon:"] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && r.text.contains(
            "shell refusal: bad-tray-icon"),
            "{rec}: {}", r.text);
        assert_eq!(r.tray, 3, "{rec} changed state");
    }
    let long = format!("tray-add|tray:bad|Bad|icon:{}", "x".repeat(257));
    let r = call(&mut st, &long);
    assert!(!r.accepted && r.text.contains(
        "shell refusal: bad-tray-icon"), "{}", r.text);
    // Absent icon on update keeps; snapshot exact order.
    let r = call(&mut st, "tray-update|tray:vol|Volume 40%");
    assert!(r.accepted && r.text.contains(
        "tray-updated tray:vol tip=Volume 40% icon=win-explorer\n"),
        "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "tray tray:vol tip=Volume 40% icon=win-explorer\n"),
        "{}", r.text);
    assert!(r.text.contains(
        "tray tray:hid tip=Hid hidden=1 icon=win-simplewall\n"),
        "{}", r.text);
    assert!(r.text.contains("tray tray:plain tip=Plain\n"),
        "{}", r.text);
    // Click + context unchanged with icon present.
    let r = call(&mut st, "tray-click|tray:vol");
    assert!(r.accepted && r.text.contains("route=guest-tray"),
        "{}", r.text);
    let r = call(&mut st, "tray-context|tray:vol");
    assert!(r.accepted && r.text.contains("route=guest-tray"),
        "{}", r.text);
    // icon:- clears exact.
    let r = call(&mut st, "tray-update|tray:vol|Volume 40%|icon:-");
    assert!(r.accepted && r.text.contains(
        "tray-updated tray:vol tip=Volume 40%\n"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(!r.text.contains("icon=win-explorer"), "{}", r.text);
    assert!(!r.established);
}

#[test]
fn svc86_shell_tray_tooltip() {
    // Tray tooltip (2026-12-24): trailing
    // tooltip:<text|-> after icon, real szTip hover
    // text, bad-tray-tooltip whole, markers excluded,
    // absent update keeps, tooltip:- clears, snapshot
    // tooltip= last exact, click unchanged.
    // established=false.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    let r = call(&mut st,
        "tray-add|tray:vol|Volume|hwnd:9301|uid:7|cb:32769|ver:0|hidden:0|icon:win-explorer|tooltip:Volume 40%");
    assert!(r.accepted && r.text.contains(
        "tray-added tray:vol owner=hwnd:9301 uid=7 cb=32769 ver=0 icon=win-explorer tooltip=Volume 40%\n"),
        "{}", r.text);
    let r = call(&mut st,
        "tray-add|tray:hid|Hid|hidden:1|tooltip:Hid tip");
    assert!(r.accepted && r.text.contains(
        "tray-added tray:hid hidden=1 tooltip=Hid tip\n"),
        "{}", r.text);
    let r = call(&mut st, "tray-add|tray:plain|Plain|tooltip:-");
    assert!(r.accepted && r.text.contains(
        "tray-added tray:plain\n"), "{}", r.text);
    for rec in ["tray-add|tray:bad|Bad|tooltip:",
                "tray-add|tray:bad|Bad|tooltip: x",
                "tray-add|tray:bad|Bad|tooltip:x ",
                "tray-add|tray:start|Start|tooltip:Start",
                "tray-add|tray:identity|sid=S-1-5-21-1 session=1|tooltip:-",
                "tray-add|tray:bad|Bad|tooltip:X|hidden:1",
                "tray-update|tray:vol|Volume|tooltip:"] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && r.text.contains(
            "shell refusal: bad-tray-tooltip"),
            "{rec}: {}", r.text);
        assert_eq!(r.tray, 3, "{rec} changed state");
    }
    let long = format!("tray-add|tray:bad|Bad|tooltip:{}",
                       "x".repeat(129));
    let r = call(&mut st, &long);
    assert!(!r.accepted && r.text.contains(
        "shell refusal: bad-tray-tooltip"), "{}", r.text);
    // Absent tooltip on update keeps; snapshot exact.
    let r = call(&mut st, "tray-update|tray:vol|Volume 41%");
    assert!(r.accepted && r.text.contains(
        "tray-updated tray:vol tip=Volume 41% icon=win-explorer tooltip=Volume 40%\n"),
        "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "tray tray:vol tip=Volume 41% icon=win-explorer tooltip=Volume 40%\n"),
        "{}", r.text);
    assert!(r.text.contains(
        "tray tray:hid tip=Hid hidden=1 tooltip=Hid tip\n"),
        "{}", r.text);
    assert!(r.text.contains("tray tray:plain tip=Plain\n"),
        "{}", r.text);
    let r = call(&mut st, "tray-click|tray:vol");
    assert!(r.accepted && r.text.contains("route=guest-tray"),
        "{}", r.text);
    // tooltip:- clears exact, icon kept.
    let r = call(&mut st,
        "tray-update|tray:vol|Volume 41%|tooltip:-");
    assert!(r.accepted && r.text.contains(
        "tray-updated tray:vol tip=Volume 41% icon=win-explorer\n"),
        "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(!r.text.contains("tooltip=Volume"), "{}", r.text);
    assert!(!r.established);
}

#[test]
fn svc86_shell_tray_px() {
    // Tray px pixels (2026-12-24): trailing
    // px:<-|16:<2048 lower hex>> after icon, before
    // tooltip; real guest 16x16 BGRA, bad-tray-px
    // whole, markers excluded, absent update keeps,
    // px:- clears, snapshot px= before tooltip=,
    // click unchanged. established=false.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    let px = format!("16:{}", "00112233".repeat(256));
    let rec = format!(
        "tray-add|tray:vol|Volume|hwnd:9301|uid:7|cb:32769|ver:0|hidden:0|icon:win-explorer|px:{px}|tooltip:Volume 40%");
    assert!(rec.len() + 4 <= SHELL_MAX);
    let r = call(&mut st, &rec);
    assert!(r.accepted && r.text.contains(&format!(
        "tray-added tray:vol owner=hwnd:9301 uid=7 cb=32769 ver=0 icon=win-explorer px={px} tooltip=Volume 40%\n")),
        "{}", r.text);
    let r = call(&mut st, &format!(
        "tray-add|tray:hid|Hid|hidden:1|px:{px}"));
    assert!(r.accepted && r.text.contains(&format!(
        "tray-added tray:hid hidden=1 px={px}\n")),
        "{}", r.text);
    let r = call(&mut st, "tray-add|tray:plain|Plain|px:-");
    assert!(r.accepted && r.text.contains(
        "tray-added tray:plain\n"), "{}", r.text);
    for rec in [
        "tray-add|tray:bad|Bad|px:".to_string(),
        format!("tray-add|tray:bad|Bad|px:16:{}",
                "ab".repeat(100)),
        format!("tray-add|tray:bad|Bad|px:16:{}",
                "AB".repeat(1024)),
        format!("tray-add|tray:bad|Bad|px:32:{}",
                "ab".repeat(1024)),
        format!("tray-add|tray:bad|Bad|px:16:{}",
                "ab".repeat(1025)),
        format!("tray-add|tray:start|Start|px:{px}"),
        format!("tray-add|tray:identity|sid=S-1-5-21-1 session=1|px:-"),
        format!("tray-add|tray:bad|Bad|px:{px}|hidden:1"),
        "tray-update|tray:vol|Volume|px:16:zz".to_string(),
    ] {
        let r = call(&mut st, &rec);
        assert!(!r.accepted && r.text.contains(
            "shell refusal: bad-tray-px"),
            "{rec}: {}", r.text);
        assert_eq!(r.tray, 3, "{rec} changed state");
    }
    // Absent px on update keeps; snapshot exact order.
    let r = call(&mut st, "tray-update|tray:vol|Volume 41%");
    assert!(r.accepted && r.text.contains(&format!(
        "tray-updated tray:vol tip=Volume 41% icon=win-explorer px={px} tooltip=Volume 40%\n")),
        "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(&format!(
        "tray tray:vol tip=Volume 41% icon=win-explorer px={px} tooltip=Volume 40%\n")),
        "{}", r.text);
    assert!(r.text.contains(&format!(
        "tray tray:hid tip=Hid hidden=1 px={px}\n")),
        "{}", r.text);
    let r = call(&mut st, "tray-click|tray:vol");
    assert!(r.accepted && r.text.contains("route=guest-tray"),
        "{}", r.text);
    // px:- clears exact, icon/tooltip kept.
    let r = call(&mut st,
        "tray-update|tray:vol|Volume 41%|px:-");
    assert!(r.accepted && r.text.contains(
        "tray-updated tray:vol tip=Volume 41% icon=win-explorer tooltip=Volume 40%\n"),
        "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(!r.text.contains(&format!(
        "tray tray:vol tip=Volume 41% icon=win-explorer px=")),
        "{}", r.text);
    assert!(!r.established);
}

#[test]
fn svc86_shell_task_button_toggle_minimize() {
    // Classic taskbar toggle end to end at the seat:
    // focused top click queues minimize (kind 5 drain
    // shape), repeat dedups, focused/min truth stays
    // guest-originated until minimize| truth lands,
    // then click restores (focus + restore chain);
    // modal child takes owner click, no toggle.
    // established=false, membrane only.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    for rec in [
        "win|hwnd:7001|notepad|agent notes - Notepad|1|7001",
        "win|hwnd:7002|explorer|Documents|0|7002",
    ] { assert!(call(&mut st, rec).accepted, "{rec}"); }
    let r = call(&mut st, "click|hwnd:7001");
    assert!(r.accepted && r.text.contains(
        "click hwnd:7001 route=guest-minimize-toggle \
         group=notepad rail_surface=7001 \
         minimize-pending=1"), "{}", r.text);
    let r = call(&mut st, "click|hwnd:7001");
    assert!(r.accepted && r.text.contains(
        "minimize-pending=1"), "toggle dedup: {}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "focus-pending count=1 ids=[minimize:hwnd:7001]")
        && r.text.contains("win hwnd:7001 group=notepad \
            title=agent notes - Notepad focused=1"),
        "truth unflipped: {}", r.text);
    // Guest applies kind 5, re-originates min truth;
    // next click is restore/raise, never toggle.
    assert!(call(&mut st, "minimize|hwnd:7001").accepted);
    let r = call(&mut st, "click|hwnd:7001");
    assert!(r.accepted && r.text.contains(
        "click hwnd:7001 route=guest-focus group=notepad \
         rail_surface=7001 focus-pending=3 \
         restore=[hwnd:7001]"), "{}", r.text);
    // Modal child focused: owner click focuses modal.
    for rec in [
        "restore|hwnd:7001",
        "win|hwnd:7003|notepad|Save As|1|7003|hwnd:7001|owned|1|-|0|0",
    ] { assert!(call(&mut st, rec).accepted, "{rec}"); }
    let r = call(&mut st, "click|hwnd:7001");
    assert!(r.accepted && r.text.contains(
        "route=guest-focus-modal modal=hwnd:7003"),
        "no toggle under modal: {}", r.text);
    assert!(!r.established);
}

#[test]
fn svc86_shell_focus_intent_queue_sync() {
    // Focus/taskbar sync both sides: host click queues a
    // pending focus intent (deduped), tray:start click
    // queues start, snapshot pending line exact, focused
    // flags stay guest truth, remove purges pending,
    // queue full refuses whole. established=false.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    for rec in [
        "win|hwnd:7001|notepad|agent notes - Notepad|1|7001",
        "win|hwnd:7002|explorer|Documents|0|7002",
        "tray-add|tray:start|Start",
        "tray-add|tray:identity|sid=S-1-5-21-111-222-333-1001 session=1",
        "tray-add|tray:profile|C:\\Users\\mikal",
    ] { assert!(call(&mut st, rec).accepted, "{rec}"); }
    let r = call(&mut st, "click|hwnd:7002");
    assert!(r.accepted && r.text.contains("focus-pending=1"));
    let r = call(&mut st, "click|hwnd:7002");
    assert!(r.accepted && r.text.contains("focus-pending=1"),
        "dedup exact: {}", r.text);
    let r = call(&mut st, "tray-click|tray:start");
    assert!(r.accepted && r.text.contains("pending=2"));
    // Non-start icon click queues tray intent (kind 7),
    // deduped; markers refuse marker-tray whole.
    assert!(call(&mut st, "tray-add|tray:volume|Volume").accepted);
    let r = call(&mut st, "tray-click|tray:volume");
    assert!(r.accepted && r.text.contains("pending=3"), "{}", r.text);
    let r = call(&mut st, "tray-click|tray:volume");
    assert!(r.accepted && r.text.contains("pending=3"),
        "tray dedup exact: {}", r.text);
    let r = call(&mut st, "tray-click|tray:identity");
    assert!(!r.accepted && r.text.contains(
        "shell refusal: marker-tray tray:identity"), "{}", r.text);
    let r = call(&mut st, "click|hwnd:9999");
    assert!(!r.accepted && r.text.contains("stale-window"));
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "focus-pending count=3 ids=[focus:hwnd:7002,start:tray:start,tray:tray:volume]"),
        "{}", r.text);
    assert!(r.text.contains(
        "win hwnd:7001 group=notepad title=agent notes - Notepad focused=1"));
    assert!(r.text.contains(
        "win hwnd:7002 group=explorer title=Documents focused=0"));
    // Remove purges pending intents for the gone ids.
    assert!(call(&mut st, "win-remove|hwnd:7002").accepted);
    assert!(call(&mut st, "tray-remove|tray:start").accepted);
    assert!(call(&mut st, "tray-remove|tray:volume").accepted);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("focus-pending count=0 ids=[]"),
        "{}", r.text);
    // Queue full: 16 distinct focus intents queue, the
    // 17th refuses intent-queue-full, state exact.
    for i in 0..17 {
        let rec = format!("win|hwnd:8{i:03}|g|t|0|{}", 8000 + i);
        assert!(call(&mut st, &rec).accepted, "{rec}");
    }
    for i in 0..16 {
        let r = call(&mut st, &format!("click|hwnd:8{i:03}"));
        assert!(r.accepted, "click {i}: {}", r.text);
    }
    let r = call(&mut st, "click|hwnd:8016");
    assert!(!r.accepted && !r.established
        && r.text.contains("shell refusal: intent-queue-full"),
        "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("focus-pending count=16 ids=[focus:hwnd:8000,"),
        "{}", r.text);
}

#[test]
fn svc86_shell_malformed_and_bounds_fail_closed() {
    let mut st = ShellState::default();
    // Bad version, empty record, non-printable, oversize:
    // INVALID + empty reply, no state touched.
    let mut bad = encode_shell_request("snapshot").unwrap();
    bad[0] = 99;
    assert_eq!(answer_shell_with_state(&mut st, &bad),
        (STATUS_INVALID_PARAMETER, Vec::new()));
    assert_eq!(answer_shell_with_state(&mut st, &1u32.to_le_bytes()),
        (STATUS_INVALID_PARAMETER, Vec::new()));
    let mut evil = 1u32.to_le_bytes().to_vec();
    evil.extend_from_slice(b"win|hwnd:1|g|t\n|1|7");
    assert_eq!(answer_shell_with_state(&mut st, &evil),
        (STATUS_INVALID_PARAMETER, Vec::new()));
    let big = encode_shell_request(&"x".repeat(SHELL_MAX));
    assert!(big.is_none(), "oversize record must not encode");
    assert!(encode_shell_request("").is_none());
    assert!(encode_shell_request("win|hwnd:1|g|t\t|1|7").is_none());
    let (status, data) = answer_shell_with_state(
        &mut st, &encode_shell_request("snapshot").unwrap());
    assert_eq!(status, STATUS_OK);
    let r = parse_shell_result(&data).unwrap();
    assert!(r.text.contains("shell wins=0 tray=0 refused=0 gen=0"),
        "malformed touched state: {}", r.text);
    // Field bounds refuse semantic, exact.
    let long_id = format!("win|{}|g|t|1|7", "i".repeat(SHELL_MAX_ID + 1));
    let (_, data) = answer_shell_with_state(
        &mut st, &encode_shell_request(&long_id).unwrap());
    let r = parse_shell_result(&data).unwrap();
    assert!(!r.accepted && r.text.contains("shell refusal: field-too-long"));
    // Lying header fails closed in the parser.
    let (_, mut data) = answer_shell_with_state(
        &mut st, &encode_shell_request("snapshot").unwrap());
    data[16] = 1; // established=1 is a lie in the membrane
    assert!(parse_shell_result(&data).is_none());
    let (_, mut data) = answer_shell_with_state(
        &mut st, &encode_shell_request("snapshot").unwrap());
    data[8] = 3; // wins header disagrees with render
    assert!(parse_shell_result(&data).is_none());
    // Count caps refuse whole, never evict.
    let mut st = ShellState::default();
    for i in 0..SHELL_MAX_WINS {
        let rec = format!("win|hwnd:{i}|g|t|0|{}", i + 1);
        let (_, data) = answer_shell_with_state(
            &mut st, &encode_shell_request(&rec).unwrap());
        assert!(parse_shell_result(&data).unwrap().accepted);
    }
    let (_, data) = answer_shell_with_state(&mut st,
        &encode_shell_request("win|hwnd:over|g|t|0|999").unwrap());
    let r = parse_shell_result(&data).unwrap();
    assert!(!r.accepted && r.text.contains("too-many-windows"));
    assert_eq!(r.wins as usize, SHELL_MAX_WINS);
}

#[test]
fn svc86_records_bound_to_svc82_armed_session() {
    // One-user session binding: svc86 identity/profile
    // markers must match the svc82-armed record (SID +
    // session + profile) or refuse whole, exact reason,
    // no session-0 fallback. established=false always:
    // a passing binding in this container is not an
    // established real guest session.
    const SID: &str = "S-1-5-21-111-222-333-1001";
    const PROFILE: &str = r"C:\Users\mikal";
    fn arm(seat: &mut StubNkSeat, sid: &str, profile: &str) {
        let cfg = nk_logon::LogonConfig {
            user: "mikal".into(), domain: "RUSTYTREE".into(),
            secret_ref: "lsa:DefaultPassword".into(),
            target_session: 1, sid: sid.into(),
            profile: profile.into(), ..Default::default()
        };
        let payload = nk_logon::encode_arm_request(&cfg).unwrap();
        let (status, data) = seat.handle(SVC_LOGON_ARM, &payload);
        assert_eq!(status, STATUS_OK);
        assert!(parse_logon_arm_result(&data).unwrap().established);
    }
    fn shell(seat: &mut StubNkSeat, rec: &str) {
        let (status, data) = seat.handle(
            SVC_SHELL, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        let r = parse_shell_result(&data).unwrap();
        assert!(r.accepted && !r.established, "{rec}: {}", r.text);
    }
    fn snapshot_text(seat: &mut StubNkSeat) -> String {
        let (status, data) = seat.handle(
            SVC_SHELL, &encode_shell_request("snapshot").unwrap());
        assert_eq!(status, STATUS_OK);
        let r = parse_shell_result(&data).unwrap();
        assert!(r.accepted && !r.established);
        r.text
    }
    fn markers(seat: &mut StubNkSeat, sid: &str, session: u32,
               profile: &str) {
        shell(seat, &format!(
            "tray-add|tray:identity|sid={sid} session={session}"));
        shell(seat, &format!("tray-add|tray:profile|{profile}"));
        shell(seat, "win|hwnd:7001|notepad|notes - Notepad|1|7001");
    }
    // Matched binding passes, established stays false.
    let mut seat = StubNkSeat::default();
    arm(&mut seat, SID, PROFILE);
    markers(&mut seat, SID, 1, PROFILE);
    let bound = seat.shell_binding().unwrap();
    assert_eq!(bound.user, "mikal");
    assert_eq!(bound.sid, SID);
    assert_eq!(bound.session, 1);
    assert_eq!(bound.profile, PROFILE);
    assert!(!bound.established);
    // Snapshot binding line: seat serves its own svc82-armed
    // record back so presenters fetch armed truth from the
    // seat and an env copy cannot drift.
    assert!(snapshot_text(&mut seat).contains(&format!(
        "shell binding state=armed sid={SID} session=1 \
         profile={PROFILE} established=false\n")));
    // Each mismatch refuses whole with its exact reason.
    for (sid, session, profile, reason) in [
        ("S-1-5-21-111-222-333-1002", 1, PROFILE, "sid-mismatch"),
        (SID, 2, PROFILE, "session-mismatch"),
        (SID, 0, PROFILE, "session-mismatch"),
        (SID, 1, r"C:\Users\other", "profile-mismatch"),
    ] {
        let mut seat = StubNkSeat::default();
        arm(&mut seat, SID, PROFILE);
        markers(&mut seat, sid, session, profile);
        assert_eq!(seat.shell_binding().unwrap_err(),
            format!("session-binding refused: {reason}"));
    }
    // Unarmed refuses even with perfect markers.
    let mut seat = StubNkSeat::default();
    markers(&mut seat, SID, 1, PROFILE);
    assert_eq!(seat.shell_binding().unwrap_err(),
        "session-binding refused: unarmed-session");
    assert!(snapshot_text(&mut seat).contains(
        "shell binding state=unarmed established=false\n"));
    // Legacy arm without SID/profile cannot bind.
    let mut seat = StubNkSeat::default();
    arm(&mut seat, "", "");
    markers(&mut seat, SID, 1, PROFILE);
    assert_eq!(seat.shell_binding().unwrap_err(),
        "session-binding refused: armed-record-incomplete");
    assert!(snapshot_text(&mut seat).contains(
        "shell binding state=armed-record-incomplete \
         session=1 established=false\n"));
    // Missing / malformed markers refuse whole.
    let mut seat = StubNkSeat::default();
    arm(&mut seat, SID, PROFILE);
    assert_eq!(seat.shell_binding().unwrap_err(),
        "session-binding refused: missing-identity-marker");
    shell(&mut seat, "tray-add|tray:identity|sid=bogus session=1");
    shell(&mut seat, &format!("tray-add|tray:profile|{PROFILE}"));
    assert_eq!(seat.shell_binding().unwrap_err(),
        "session-binding refused: malformed-identity-marker");
    let mut seat = StubNkSeat::default();
    arm(&mut seat, SID, PROFILE);
    shell(&mut seat,
        &format!("tray-add|tray:identity|sid={SID} session=1"));
    assert_eq!(seat.shell_binding().unwrap_err(),
        "session-binding refused: missing-profile-marker");
    // Logoff disarms: binding refuses again afterwards.
    let mut seat = StubNkSeat::default();
    arm(&mut seat, SID, PROFILE);
    markers(&mut seat, SID, 1, PROFILE);
    assert!(seat.shell_binding().is_ok());
    let cfg = nk_logon::LogoffConfig {
        session: 1, user: "mikal".into(), force: false,
    };
    let payload = nk_logon::encode_logoff_request(&cfg).unwrap();
    let (status, data) = seat.handle(SVC_LOGOFF, &payload);
    assert_eq!(status, STATUS_OK);
    assert!(parse_logoff_result(&data).unwrap().logged_off);
    assert_eq!(seat.shell_binding().unwrap_err(),
        "session-binding refused: unarmed-session");
    assert!(snapshot_text(&mut seat).contains(
        "shell binding state=unarmed established=false\n"));
}

#[test]
fn svc87_frame_input_ring_bound_to_armed_session() {
    // Frame/input ring: guest frames paint into the host
    // presenter and host input queues only for the focused
    // window, both bound to the one svc82-armed session +
    // svc86 identity/focus truth. Membrane pattern frames,
    // not a real Windows window; established=false always.
    const SID: &str = "S-1-5-21-111-222-333-1001";
    const PROFILE: &str = r"C:\Users\mikal";
    fn arm(seat: &mut StubNkSeat, sid: &str, profile: &str) {
        let cfg = nk_logon::LogonConfig {
            user: "mikal".into(), domain: "RUSTYTREE".into(),
            secret_ref: "lsa:DefaultPassword".into(),
            target_session: 1, sid: sid.into(),
            profile: profile.into(), ..Default::default()
        };
        let payload = nk_logon::encode_arm_request(&cfg).unwrap();
        let (status, data) = seat.handle(SVC_LOGON_ARM, &payload);
        assert_eq!(status, STATUS_OK);
        assert!(parse_logon_arm_result(&data).unwrap().established);
    }
    fn shell(seat: &mut StubNkSeat, rec: &str) {
        let (status, data) = seat.handle(
            SVC_SHELL, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        let r = parse_shell_result(&data).unwrap();
        assert!(r.accepted, "{rec}: {}", r.text);
    }
    fn markers(seat: &mut StubNkSeat) {
        shell(seat, &format!(
            "tray-add|tray:identity|sid={SID} session=1"));
        shell(seat, &format!("tray-add|tray:profile|{PROFILE}"));
        shell(seat, "win|hwnd:7001|notepad|notes - Notepad|1|7001");
        shell(seat, "win|hwnd:7002|explorer|Documents|0|7002");
    }
    fn frame(seq: u64, kind: u32) -> FrameRecord {
        FrameRecord {
            hwnd: 7001, seq, x: 10, y: 20, w: 64, h: 48,
            format: FRAME_FORMAT_BGRA8, payload_kind: kind,
            buffer_id: 42, buffer_offset: 4096,
            dirty: vec![(0, 0, 64, 48)],
            pixels: render_test_frame(64, 48, seq),
        }
    }
    fn send(seat: &mut StubNkSeat, payload: &[u8])
        -> FrameInputResult
    {
        let (status, data) = seat.handle(SVC_FRAME_INPUT, payload);
        assert_eq!(status, STATUS_OK);
        let r = parse_frame_input_result(&data).unwrap();
        assert!(!r.established);
        r
    }
    // Unarmed / incomplete / sid / session refusals whole.
    let p = encode_frame_request(SID, 1, &frame(1, 1)).unwrap();
    let mut seat = StubNkSeat::default();
    markers(&mut seat);
    let r = send(&mut seat, &p);
    assert!(!r.accepted
        && r.text.contains("refusal: unarmed-session"), "{}", r.text);
    let mut seat = StubNkSeat::default();
    arm(&mut seat, "", "");
    markers(&mut seat);
    let r = send(&mut seat, &p);
    assert!(!r.accepted && r.text.contains(
        "refusal: armed-record-incomplete"), "{}", r.text);
    let mut seat = StubNkSeat::default();
    arm(&mut seat, SID, PROFILE);
    markers(&mut seat);
    let r = send(&mut seat, &encode_frame_request(
        "S-1-5-21-111-222-333-1002", 1, &frame(1, 1)).unwrap());
    assert!(!r.accepted
        && r.text.contains("refusal: sid-mismatch"), "{}", r.text);
    let r = send(&mut seat, &encode_frame_request(
        SID, 2, &frame(1, 1)).unwrap());
    assert!(!r.accepted
        && r.text.contains("refusal: session-mismatch"), "{}", r.text);
    assert_eq!(seat.frame_input.presenter.surface_count(), 0);
    // Frame seq1 paints; presenter pixel-read exact.
    let r = send(&mut seat, &p);
    assert!(r.accepted && r.verb == FRAME_VERB_FRAME
        && r.text.contains("nonzero-pixels=3072")
        && r.text.contains("transport=inline"), "{}", r.text);
    let (nonzero, checksum, corner, center) =
        seat.frame_input.presenter.pixel_read(7001).unwrap();
    assert_eq!(nonzero, 3072);
    assert_eq!(checksum,
        frame_checksum(&render_test_frame(64, 48, 1)));
    assert_eq!(corner, [32, 128, 64, 255]);
    assert_eq!(center, [127, 127, 200, 255]);
    // Duplicate seq identical: idempotent, no repaint.
    let r = send(&mut seat, &p);
    assert!(r.accepted && r.text.contains("frame-duplicate")
        && r.text.contains("repainted=0"), "{}", r.text);
    // Duplicate seq different pixels: conflict refused.
    let mut conflict = frame(1, 1);
    conflict.pixels = render_test_frame(64, 48, 9);
    let r = send(&mut seat,
        &encode_frame_request(SID, 1, &conflict).unwrap());
    assert!(!r.accepted && r.text.contains(
        "refusal: duplicate-seq-conflict"), "{}", r.text);
    // Torn frame (flipped pixel, stale checksum) refused,
    // surface unchanged; truncated payload also torn.
    let mut torn = encode_frame_request(
        SID, 1, &frame(2, 1)).unwrap();
    let last = torn.len() - 1;
    torn[last] ^= 0xff;
    let r = send(&mut seat, &torn);
    assert!(!r.accepted
        && r.text.contains("refusal: torn-frame"), "{}", r.text);
    let mut short = encode_frame_request(
        SID, 1, &frame(2, 1)).unwrap();
    short.truncate(short.len() - 100);
    let r = send(&mut seat, &short);
    assert!(!r.accepted
        && r.text.contains("refusal: torn-frame"), "{}", r.text);
    let (_, checksum, _, _) =
        seat.frame_input.presenter.pixel_read(7001).unwrap();
    assert_eq!(checksum,
        frame_checksum(&render_test_frame(64, 48, 1)));
    // Unknown window refused; seq2 IVSHMEM-shaped accepted;
    // then seq1 is stale.
    let mut unknown = frame(2, 1);
    unknown.hwnd = 9999;
    let r = send(&mut seat,
        &encode_frame_request(SID, 1, &unknown).unwrap());
    assert!(!r.accepted
        && r.text.contains("refusal: unknown-window"), "{}", r.text);
    let r = send(&mut seat, &encode_frame_request(
        SID, 1, &frame(2, FRAME_PAYLOAD_IVSHMEM_SHAPED)).unwrap());
    assert!(r.accepted && r.text.contains(
        "transport=ivshmem-shaped-descriptor buffer=42 offset=4096")
        && r.text.contains("no real IVSHMEM"), "{}", r.text);
    let r = send(&mut seat, &p);
    assert!(!r.accepted
        && r.text.contains("refusal: stale-seq"), "{}", r.text);
    // Input: focused only, seq truth, poll drains exact.
    let key = InputEvent::key(7001, 0x41, true);
    let r = send(&mut seat,
        &encode_frame_input_request(SID, 1, 1, &key).unwrap());
    assert!(r.accepted && r.count == 1
        && r.text.contains("input hwnd=7001 seq=1 kind=4"),
        "{}", r.text);
    let r = send(&mut seat,
        &encode_frame_input_request(SID, 1, 1, &key).unwrap());
    assert!(r.accepted && r.text.contains("input-duplicate")
        && r.text.contains("requeued=0"), "{}", r.text);
    let other = InputEvent::key(7001, 0x42, true);
    let r = send(&mut seat,
        &encode_frame_input_request(SID, 1, 1, &other).unwrap());
    assert!(!r.accepted && r.text.contains(
        "refusal: duplicate-input-seq-conflict"), "{}", r.text);
    let click = InputEvent::mouse_button(7001, 5, 6, 0, true);
    let r = send(&mut seat,
        &encode_frame_input_request(SID, 1, 2, &click).unwrap());
    assert!(r.accepted && r.count == 2, "{}", r.text);
    let r = send(&mut seat,
        &encode_frame_input_request(SID, 1, 1, &key).unwrap());
    assert!(!r.accepted
        && r.text.contains("refusal: stale-input-seq"), "{}", r.text);
    let unfocused = InputEvent::key(7002, 0x41, true);
    let r = send(&mut seat, &encode_frame_input_request(
        SID, 1, 1, &unfocused).unwrap());
    assert!(!r.accepted && r.text.contains(
        "refusal: unfocused-input-target"), "{}", r.text);
    // Focus-request kind 9 (2026-12-25 weave): known
    // unfocused 7002 queues seat-exempt, focused
    // truth unchanged (key still refuses), bad
    // shapes encode None.
    let foc = InputEvent::focus_request(7002);
    assert_eq!(foc.kind, INPUT_FOCUS_REQUEST);
    let r = send(&mut seat,
        &encode_frame_input_request(SID, 1, 1, &foc)
            .unwrap());
    assert!(r.accepted && r.text.contains(
        "input hwnd=7002 seq=1 kind=9 x=0 y=0 \
         code=0 flags=0"), "{}", r.text);
    let r = send(&mut seat, &encode_frame_input_request(
        SID, 1, 2, &unfocused).unwrap());
    assert!(!r.accepted && r.text.contains(
        "refusal: unfocused-input-target"), "{}", r.text);
    assert!(InputEvent::focus_request(0).encode()
        .is_none());
    let mut bad_foc = InputEvent::focus_request(7002);
    bad_foc.code = 1;
    assert!(bad_foc.encode().is_none());
    // Close-request kind 10 (2026-12-25 weave): known
    // unfocused 7002 queues seat-exempt, window truth
    // unchanged (key still refuses), bad shapes None.
    let cls = InputEvent::close_request(7002);
    assert_eq!(cls.kind, INPUT_CLOSE_REQUEST);
    let r = send(&mut seat,
        &encode_frame_input_request(SID, 1, 2, &cls)
            .unwrap());
    assert!(r.accepted && r.text.contains(
        "input hwnd=7002 seq=2 kind=10 x=0 y=0 \
         code=0 flags=0"), "{}", r.text);
    let r = send(&mut seat, &encode_frame_input_request(
        SID, 1, 3, &unfocused).unwrap());
    assert!(!r.accepted && r.text.contains(
        "refusal: unfocused-input-target"), "{}", r.text);
    assert!(InputEvent::close_request(0).encode()
        .is_none());
    let mut bad_cls = InputEvent::close_request(7002);
    bad_cls.flags = 1;
    assert!(bad_cls.encode().is_none());
    // Resize-request kind 11 (2026-12-25 weave):
    // known unfocused 7002 queues seat-exempt,
    // undrained tail resize coalesces in place,
    // geometry/focus truth unchanged, bad shapes
    // encode None.
    let rsz = InputEvent::resize_request(7002, 800, 600);
    assert_eq!(rsz.kind, INPUT_RESIZE_REQUEST);
    let r = send(&mut seat,
        &encode_frame_input_request(SID, 1, 3, &rsz)
            .unwrap());
    assert!(r.accepted && r.text.contains(
        "input hwnd=7002 seq=3 kind=11 x=800 y=600 \
         code=0 flags=0"), "{}", r.text);
    let rsz = InputEvent::resize_request(7002, 1024, 768);
    let r = send(&mut seat,
        &encode_frame_input_request(SID, 1, 4, &rsz)
            .unwrap());
    assert!(r.accepted && r.text.contains(
        "input-coalesced hwnd=7002 seq=4 kind=11 \
         x=1024 y=768 queued=5"), "{}", r.text);
    let r = send(&mut seat, &encode_frame_input_request(
        SID, 1, 5, &unfocused).unwrap());
    assert!(!r.accepted && r.text.contains(
        "refusal: unfocused-input-target"), "{}", r.text);
    assert!(InputEvent::resize_request(0, 800, 600)
        .encode().is_none());
    assert!(InputEvent::resize_request(7002, 0, 600)
        .encode().is_none());
    assert!(InputEvent::resize_request(7002, 8193, 600)
        .encode().is_none());
    let mut bad_rsz = InputEvent::resize_request(
        7002, 800, 600);
    bad_rsz.code = 1;
    assert!(bad_rsz.encode().is_none());
    // Maximize/unmaximize-request kind 12/13
    // (2026-12-25 weave): known unfocused 7002
    // queues seat-exempt, maximized/focus truth
    // unchanged, bad shapes encode None.
    let mx = InputEvent::maximize_request(7002);
    assert_eq!(mx.kind, INPUT_MAXIMIZE_REQUEST);
    let r = send(&mut seat,
        &encode_frame_input_request(SID, 1, 5, &mx)
            .unwrap());
    assert!(r.accepted && r.text.contains(
        "input hwnd=7002 seq=5 kind=12 x=0 y=0 \
         code=0 flags=0"), "{}", r.text);
    let um = InputEvent::unmaximize_request(7002);
    assert_eq!(um.kind, INPUT_UNMAXIMIZE_REQUEST);
    let r = send(&mut seat,
        &encode_frame_input_request(SID, 1, 6, &um)
            .unwrap());
    assert!(r.accepted && r.text.contains(
        "input hwnd=7002 seq=6 kind=13 x=0 y=0 \
         code=0 flags=0"), "{}", r.text);
    assert!(InputEvent::maximize_request(0)
        .encode().is_none());
    assert!(InputEvent::unmaximize_request(0)
        .encode().is_none());
    let mut bad_mx = InputEvent::maximize_request(7002);
    bad_mx.x = 1;
    assert!(bad_mx.encode().is_none());
    let mut bad_um =
        InputEvent::unmaximize_request(7002);
    bad_um.flags = 1;
    assert!(bad_um.encode().is_none());
    // Fullscreen/unfullscreen kind 14/15
    // (2026-12-25 weave): known unfocused 7002
    // queues seat-exempt, truth unchanged (no
    // svc86 fs= yet), bad shapes encode None.
    let fs = InputEvent::fullscreen_request(7002);
    assert_eq!(fs.kind, INPUT_FULLSCREEN_REQUEST);
    let r = send(&mut seat,
        &encode_frame_input_request(SID, 1, 7, &fs)
            .unwrap());
    assert!(r.accepted && r.text.contains(
        "input hwnd=7002 seq=7 kind=14 x=0 y=0 \
         code=0 flags=0"), "{}", r.text);
    let uf = InputEvent::unfullscreen_request(7002);
    assert_eq!(uf.kind, INPUT_UNFULLSCREEN_REQUEST);
    let r = send(&mut seat,
        &encode_frame_input_request(SID, 1, 8, &uf)
            .unwrap());
    assert!(r.accepted && r.text.contains(
        "input hwnd=7002 seq=8 kind=15 x=0 y=0 \
         code=0 flags=0"), "{}", r.text);
    assert!(InputEvent::fullscreen_request(0)
        .encode().is_none());
    assert!(InputEvent::unfullscreen_request(0)
        .encode().is_none());
    let mut bad_fs =
        InputEvent::fullscreen_request(7002);
    bad_fs.y = 1;
    assert!(bad_fs.encode().is_none());
    let mut bad_uf =
        InputEvent::unfullscreen_request(7002);
    bad_uf.code = 1;
    assert!(bad_uf.encode().is_none());
    let ghost = InputEvent::key(9999, 0x41, true);
    let r = send(&mut seat,
        &encode_frame_input_request(SID, 1, 1, &ghost).unwrap());
    assert!(!r.accepted
        && r.text.contains("refusal: unknown-window"), "{}", r.text);
    let r = send(&mut seat, &encode_frame_poll_request(
        SID, 1, FRAME_VERB_POLL_INPUT).unwrap());
    assert!(r.accepted && r.count == 9
        && r.text.contains("drained=9")
        && r.text.contains("input-record hwnd=7001 seq=1 kind=4")
        && r.text.contains("input-record hwnd=7001 seq=2 kind=2")
        && r.text.contains(
            "input-record hwnd=7002 seq=1 kind=9")
        && r.text.contains(
            "input-record hwnd=7002 seq=2 kind=10")
        && r.text.contains(
            "input-record hwnd=7002 seq=4 kind=11 \
             x=1024 y=768 code=0 flags=0")
        && !r.text.contains("seq=3 kind=11")
        && r.text.contains(
            "input-record hwnd=7002 seq=5 kind=12 \
             x=0 y=0 code=0 flags=0")
        && r.text.contains(
            "input-record hwnd=7002 seq=6 kind=13 \
             x=0 y=0 code=0 flags=0")
        && r.text.contains(
            "input-record hwnd=7002 seq=7 kind=14 \
             x=0 y=0 code=0 flags=0")
        && r.text.contains(
            "input-record hwnd=7002 seq=8 kind=15 \
             x=0 y=0 code=0 flags=0"),
        "{}", r.text);
    let r = send(&mut seat, &encode_frame_poll_request(
        SID, 1, FRAME_VERB_POLL_INPUT).unwrap());
    assert!(r.accepted && r.count == 0
        && r.text.contains("drained=0"), "{}", r.text);
    // Hover-move coalescing: tail move replaced in place
    // (newer seq/pos wins, queue stays 1), button tail
    // breaks coalescing, drain has no stale move seq.
    let mv = InputEvent::mouse_move(7001, 5, 6);
    let r = send(&mut seat,
        &encode_frame_input_request(SID, 1, 3, &mv).unwrap());
    assert!(r.accepted && r.count == 1
        && r.text.contains("input hwnd=7001 seq=3 kind=1"),
        "{}", r.text);
    let mv = InputEvent::mouse_move(7001, 9, 11);
    let r = send(&mut seat,
        &encode_frame_input_request(SID, 1, 4, &mv).unwrap());
    assert!(r.accepted && r.count == 1
        && r.text.contains(
            "input-coalesced hwnd=7001 seq=4 kind=1 x=9 y=11 queued=1"),
        "{}", r.text);
    let click = InputEvent::mouse_button(7001, 9, 11, 0, true);
    let r = send(&mut seat,
        &encode_frame_input_request(SID, 1, 5, &click).unwrap());
    assert!(r.accepted && r.count == 2, "{}", r.text);
    let mv = InputEvent::mouse_move(7001, 12, 13);
    let r = send(&mut seat,
        &encode_frame_input_request(SID, 1, 6, &mv).unwrap());
    assert!(r.accepted && r.count == 3
        && r.text.contains("input hwnd=7001 seq=6 kind=1"),
        "{}", r.text);
    let r = send(&mut seat, &encode_frame_poll_request(
        SID, 1, FRAME_VERB_POLL_INPUT).unwrap());
    assert!(r.accepted && r.count == 3
        && r.text.contains("drained=3")
        && r.text.contains(
            "input-record hwnd=7001 seq=4 kind=1 x=9 y=11")
        && r.text.contains("input-record hwnd=7001 seq=5 kind=2")
        && r.text.contains(
            "input-record hwnd=7001 seq=6 kind=1 x=12 y=13")
        && !r.text.contains("seq=3"), "{}", r.text);
    // Snapshot: bound surface exact, established=false.
    let r = send(&mut seat, &encode_frame_poll_request(
        SID, 1, FRAME_VERB_SNAPSHOT).unwrap());
    assert!(r.accepted && r.count == 1
        && r.text.contains("surface hwnd=7001 rail_surface=7001 seq=2")
        && r.text.contains("nonzero-pixels=3072")
        && r.text.contains("frames=2 duplicates=1"), "{}", r.text);
    // Pull-pixels (verb 5): deposited bytes exact for the
    // bound surface, seq/checksum named from the snapshot
    // record; drift/unknown refuse whole, no fake pixels.
    let want_px = render_test_frame(64, 48, 2);
    let want_sum = frame_checksum(&want_px);
    let pull = encode_frame_pull_request(
        SID, 1, 7001, 2, want_sum).unwrap();
    let (status, data) = seat.handle(SVC_FRAME_INPUT, &pull);
    assert_eq!(status, STATUS_OK);
    let r = parse_frame_pull_result(&data).unwrap();
    assert!(r.accepted && !r.established && r.count == 1
        && r.pixels == want_px
        && r.text.contains("frame-input verb=pull-pixels")
        && r.text.contains(&format!(
            "pixels hwnd=7001 rail_surface=7001 seq=2 \
             geometry=10,20 64x48 format=1 \
             nonzero-pixels=3072 checksum={want_sum:08x} \
             pixel-bytes=12288")), "{}", r.text);
    // Generic parser refuses the binary tail whole.
    assert!(parse_frame_input_result(&data).is_none());
    // Torn/short/oversize tails refuse in the pull parser.
    let mut torn = data.clone();
    let last = torn.len() - 1;
    torn[last] ^= 0xff;
    assert!(parse_frame_pull_result(&torn).is_none());
    assert!(parse_frame_pull_result(
        &data[..data.len() - 100]).is_none());
    let mut over = data.clone();
    over.push(0);
    assert!(parse_frame_pull_result(&over).is_none());
    // Drift: stale seq, wrong checksum, unknown surface,
    // wrong sid -- refused whole, empty pixels.
    for (payload, reason) in [
        (encode_frame_pull_request(SID, 1, 7001, 1, want_sum)
            .unwrap(), "pixel-drift"),
        (encode_frame_pull_request(SID, 1, 7001, 2, 0xdeadbeef)
            .unwrap(), "pixel-drift"),
        (encode_frame_pull_request(SID, 1, 7002, 2, want_sum)
            .unwrap(), "unknown-surface"),
        (encode_frame_pull_request(
            "S-1-5-21-111-222-333-1002", 1, 7001, 2, want_sum)
            .unwrap(), "sid-mismatch"),
    ] {
        let (status, data) =
            seat.handle(SVC_FRAME_INPUT, &payload);
        assert_eq!(status, STATUS_OK);
        let r = parse_frame_pull_result(&data).unwrap();
        assert!(!r.accepted && r.pixels.is_empty()
            && r.text.contains(
                &format!("refusal: {reason}")), "{}", r.text);
    }
    assert!(encode_frame_pull_request("nope", 1, 7001, 2, 1)
        .is_none());
    assert!(encode_frame_pull_request(SID, 0, 7001, 2, 1)
        .is_none());
    assert!(encode_frame_pull_request(SID, 1, 0, 2, 1)
        .is_none());
    // Native chunked transport (2026-12-25 weave):
    // 256x192 = 196608 bytes past the inline cap crosses
    // begin/chunk/finish, surface replaced only at
    // finish, verb 5 refuses too-large, pull-chunk
    // reassembles exact. Membrane, established=false.
    let native = render_test_frame(256, 192, 3);
    let native_sum = frame_checksum(&native);
    let begin = |seq: u64, sum: u32| {
        encode_frame_begin_request(SID, 1, 7001, seq,
            10, 20, 256, 192, FRAME_FORMAT_BGRA8,
            native.len() as u64, sum).unwrap()
    };
    let r = send(&mut seat, &begin(3, native_sum));
    assert!(r.accepted && r.verb == FRAME_VERB_FRAME_BEGIN
        && r.text.contains("transport=chunked-native")
        && r.text.contains("pixel-bytes=196608"),
        "{}", r.text);
    // Snapshot still shows seq2 surface: no partial paint.
    let r = send(&mut seat, &encode_frame_poll_request(
        SID, 1, FRAME_VERB_SNAPSHOT).unwrap());
    assert!(r.text.contains("seq=2")
        && r.text.contains("64x48"), "{}", r.text);
    // Wrong offset refuses + discards staging.
    let r = send(&mut seat, &encode_frame_chunk_request(
        SID, 1, 7001, 3, 100, &native[..100]).unwrap());
    assert!(!r.accepted && r.text.contains(
        "refusal: chunk-offset-mismatch"), "{}", r.text);
    let r = send(&mut seat, &encode_frame_finish_request(
        SID, 1, FRAME_VERB_FRAME_FINISH, 7001, 3).unwrap());
    assert!(!r.accepted && r.text.contains(
        "refusal: no-staging"), "{}", r.text);
    // Abort discards; finish after abort no-staging.
    let r = send(&mut seat, &begin(3, native_sum));
    assert!(r.accepted, "{}", r.text);
    let r = send(&mut seat, &encode_frame_chunk_request(
        SID, 1, 7001, 3, 0, &native[..1000]).unwrap());
    assert!(r.accepted && r.text.contains("staged=1000"),
        "{}", r.text);
    let r = send(&mut seat, &encode_frame_finish_request(
        SID, 1, FRAME_VERB_FRAME_ABORT, 7001, 3).unwrap());
    assert!(r.accepted && r.text.contains(
        "frame-abort hwnd=7001 seq=3 discarded=1000"),
        "{}", r.text);
    // Torn: full bytes, wrong checksum at finish.
    let r = send(&mut seat, &begin(3, 0xdeadbeef));
    assert!(r.accepted, "{}", r.text);
    for (off, chunk) in native.chunks(FRAME_CHUNK_MAX)
        .enumerate()
    {
        let r = send(&mut seat,
            &encode_frame_chunk_request(SID, 1, 7001, 3,
                (off * FRAME_CHUNK_MAX) as u64, chunk)
                .unwrap());
        assert!(r.accepted, "{}", r.text);
    }
    let r = send(&mut seat, &encode_frame_finish_request(
        SID, 1, FRAME_VERB_FRAME_FINISH, 7001, 3).unwrap());
    assert!(!r.accepted && r.text.contains(
        "refusal: torn-frame"), "{}", r.text);
    // Clean native deposit seq3 lands exact.
    let r = send(&mut seat, &begin(3, native_sum));
    assert!(r.accepted, "{}", r.text);
    for (off, chunk) in native.chunks(FRAME_CHUNK_MAX)
        .enumerate()
    {
        let r = send(&mut seat,
            &encode_frame_chunk_request(SID, 1, 7001, 3,
                (off * FRAME_CHUNK_MAX) as u64, chunk)
                .unwrap());
        assert!(r.accepted, "{}", r.text);
    }
    let r = send(&mut seat, &encode_frame_finish_request(
        SID, 1, FRAME_VERB_FRAME_FINISH, 7001, 3).unwrap());
    assert!(r.accepted && r.text.contains(
        "geometry=10,20 256x192")
        && r.text.contains("transport=chunked-native")
        && r.text.contains("frames=3"), "{}", r.text);
    let (nonzero, checksum, _, _) =
        seat.frame_input.presenter.pixel_read(7001).unwrap();
    assert_eq!(nonzero, 256 * 192);
    assert_eq!(checksum, native_sum);
    // Verb 5 refuses native whole; pull-chunk exact.
    let (status, data) = seat.handle(SVC_FRAME_INPUT,
        &encode_frame_pull_request(SID, 1, 7001, 3,
            native_sum).unwrap());
    assert_eq!(status, STATUS_OK);
    let r = parse_frame_pull_result(&data).unwrap();
    assert!(!r.accepted && r.pixels.is_empty()
        && r.text.contains(
            "refusal: frame-too-large-for-pull"),
        "{}", r.text);
    let mut got = Vec::new();
    let mut off = 0usize;
    while off < native.len() {
        let len = FRAME_CHUNK_MAX
            .min(native.len() - off) as u32;
        let (status, data) = seat.handle(SVC_FRAME_INPUT,
            &encode_frame_pull_chunk_request(SID, 1, 7001,
                3, native_sum, off as u64, len).unwrap());
        assert_eq!(status, STATUS_OK);
        let r = parse_frame_chunk_result(&data).unwrap();
        assert!(r.accepted && !r.established
            && r.text.contains("verb=pull-chunk")
            && r.text.contains(&format!(
                "chunk hwnd=7001 seq=3 offset={off} \
                 chunk-bytes={len}")), "{}", r.text);
        got.extend_from_slice(&r.pixels);
        off += len as usize;
    }
    assert_eq!(got, native);
    // Pull-chunk drift / out-of-range refuse empty tail.
    for (payload, reason) in [
        (encode_frame_pull_chunk_request(SID, 1, 7001, 2,
            native_sum, 0, 100).unwrap(), "pixel-drift"),
        (encode_frame_pull_chunk_request(SID, 1, 7001, 3,
            native_sum, native.len() as u64, 100)
            .unwrap(), "chunk-out-of-range"),
        (encode_frame_pull_chunk_request(SID, 1, 7002, 3,
            native_sum, 0, 100).unwrap(),
            "unknown-surface"),
    ] {
        let (status, data) =
            seat.handle(SVC_FRAME_INPUT, &payload);
        assert_eq!(status, STATUS_OK);
        let r = parse_frame_chunk_result(&data).unwrap();
        assert!(!r.accepted && r.pixels.is_empty()
            && r.text.contains(
                &format!("refusal: {reason}")), "{}", r.text);
    }
    assert!(encode_frame_begin_request(SID, 1, 7001, 4,
        0, 0, 8192, 8192, FRAME_FORMAT_BGRA8,
        8192u64 * 8192 * 4, 0).is_none());
    assert!(encode_frame_chunk_request(SID, 1, 7001, 4,
        0, &[]).is_none());
    // Cursor shape verb 11 (guest->host): standard IDC
    // shape for a known window crosses, snapshot renders
    // it, unknown shape / unknown window / stale /
    // duplicate-conflict refuse whole, duplicate exact
    // idempotent, mouse-leave input clears it (leave
    // reset), closed window purged at snapshot.
    assert!(encode_frame_cursor_request(
        SID, 1, 7001, 1, 99).is_none());
    let cur = encode_frame_cursor_request(
        SID, 1, 7001, 1, CURSOR_TEXT).unwrap();
    let r = send(&mut seat, &cur);
    assert!(r.accepted && r.verb == FRAME_VERB_CURSOR
        && r.text.contains(
            "cursor hwnd=7001 seq=1 shape=2 name=text"),
        "{}", r.text);
    let r = send(&mut seat, &cur);
    assert!(r.accepted && r.text.contains(
        "cursor-duplicate hwnd=7001 seq=1 shape=2 \
         name=text reapplied=0"), "{}", r.text);
    let mut bad = cur.clone();
    let n = bad.len();
    bad[n - 16] = 99; // shape field, unknown custom
    let r = send(&mut seat, &bad);
    assert!(!r.accepted && r.text.contains(
        "refusal: unknown-cursor-shape"), "{}", r.text);
    let r = send(&mut seat, &encode_frame_cursor_request(
        SID, 1, 7999, 1, CURSOR_WAIT).unwrap());
    assert!(!r.accepted && r.text.contains(
        "refusal: unknown-window"), "{}", r.text);
    let r = send(&mut seat, &encode_frame_cursor_request(
        SID, 1, 7001, 1, CURSOR_WAIT).unwrap());
    assert!(!r.accepted && r.text.contains(
        "refusal: duplicate-cursor-seq-conflict"),
        "{}", r.text);
    let r = send(&mut seat, &encode_frame_cursor_request(
        SID, 1, 7001, 2, CURSOR_WAIT).unwrap());
    assert!(r.accepted && r.text.contains("name=wait"),
        "{}", r.text);
    let r = send(&mut seat, &encode_frame_cursor_request(
        SID, 1, 7001, 1, CURSOR_TEXT).unwrap());
    assert!(!r.accepted && r.text.contains(
        "refusal: stale-cursor-seq"), "{}", r.text);
    let r = send(&mut seat, &encode_frame_poll_request(
        SID, 1, FRAME_VERB_SNAPSHOT).unwrap());
    assert!(r.accepted && r.text.contains(
        "cursor hwnd=7001 seq=2 shape=3 name=wait"),
        "{}", r.text);
    // Leave reset: kind=5 input clears cursor truth.
    let leave = InputEvent::mouse_leave(7001, 9, 11);
    let r = send(&mut seat, &encode_frame_input_request(
        SID, 1, 7, &leave).unwrap());
    assert!(r.accepted, "{}", r.text);
    let r = send(&mut seat, &encode_frame_poll_request(
        SID, 1, FRAME_VERB_SNAPSHOT).unwrap());
    assert!(r.accepted
        && !r.text.contains("cursor hwnd="), "{}", r.text);
    // Close reset: deposit, remove win, snapshot purges.
    let r = send(&mut seat, &encode_frame_cursor_request(
        SID, 1, 7002, 1, CURSOR_POINTER).unwrap());
    assert!(r.accepted, "{}", r.text);
    shell(&mut seat, "win-remove|hwnd:7002");
    let r = send(&mut seat, &encode_frame_poll_request(
        SID, 1, FRAME_VERB_SNAPSHOT).unwrap());
    assert!(r.accepted
        && !r.text.contains("cursor hwnd="), "{}", r.text);
    // Key release-all kind 6 (2026-12-25 weave):
    // pressed VKs tracked from accepted kind=4 down/up
    // (65 still held from seq1), snapshot keys-down
    // exact sorted + extended suffix; focus flip away,
    // key down refuses unfocused but tracked key up and
    // kind 6 queue exempt (known window only), untracked
    // up refuses; kind 6 clears pressed truth and
    // drains exact; closed window purged at snapshot.
    let shift = InputEvent::key(7001, 160, true);
    let r = send(&mut seat, &encode_frame_input_request(
        SID, 1, 8, &shift).unwrap());
    assert!(r.accepted, "{}", r.text);
    let mut arrow = InputEvent::key(7001, 38, true);
    arrow.flags |= INPUT_FLAG_EXTENDED;
    let r = send(&mut seat, &encode_frame_input_request(
        SID, 1, 9, &arrow).unwrap());
    assert!(r.accepted, "{}", r.text);
    let r = send(&mut seat, &encode_frame_poll_request(
        SID, 1, FRAME_VERB_SNAPSHOT).unwrap());
    assert!(r.accepted && r.text.contains(
        "keys-down hwnd=7001 count=3 codes=38e,65,160"),
        "{}", r.text);
    let mut bad6 = InputEvent::key_release_all(7001);
    bad6.code = 1;
    assert!(bad6.encode().is_none());
    assert!(encode_frame_input_request(
        SID, 1, 10, &bad6).is_none());
    shell(&mut seat,
        "win|hwnd:7002|explorer|Documents|0|7002");
    shell(&mut seat, "focus|hwnd:7002");
    let down = InputEvent::key(7001, 66, true);
    let r = send(&mut seat, &encode_frame_input_request(
        SID, 1, 10, &down).unwrap());
    assert!(!r.accepted && r.text.contains(
        "refusal: unfocused-input-target"), "{}", r.text);
    let up = InputEvent::key(7001, 65, false);
    let r = send(&mut seat, &encode_frame_input_request(
        SID, 1, 10, &up).unwrap());
    assert!(r.accepted && r.text.contains(
        "input hwnd=7001 seq=10 kind=4"), "{}", r.text);
    let r = send(&mut seat, &encode_frame_poll_request(
        SID, 1, FRAME_VERB_SNAPSHOT).unwrap());
    assert!(r.accepted && r.text.contains(
        "keys-down hwnd=7001 count=2 codes=38e,160"),
        "{}", r.text);
    let up = InputEvent::key(7001, 66, false);
    let r = send(&mut seat, &encode_frame_input_request(
        SID, 1, 11, &up).unwrap());
    assert!(!r.accepted && r.text.contains(
        "refusal: unfocused-input-target"), "{}", r.text);
    let rel = InputEvent::key_release_all(7001);
    let r = send(&mut seat, &encode_frame_input_request(
        SID, 1, 11, &rel).unwrap());
    assert!(r.accepted && r.text.contains(
        "input hwnd=7001 seq=11 kind=6 x=0 y=0 code=0 \
         flags=0"), "{}", r.text);
    let r = send(&mut seat, &encode_frame_poll_request(
        SID, 1, FRAME_VERB_SNAPSHOT).unwrap());
    assert!(r.accepted
        && !r.text.contains("keys-down hwnd="), "{}", r.text);
    let r = send(&mut seat, &encode_frame_poll_request(
        SID, 1, FRAME_VERB_POLL_INPUT).unwrap());
    assert!(r.accepted && r.text.contains(
        "input-record hwnd=7001 seq=11 kind=6 x=0 y=0 \
         code=0 flags=0"), "{}", r.text);
    // Close purge: press again focused, remove win.
    shell(&mut seat, "focus|hwnd:7001");
    let down = InputEvent::key(7001, 67, true);
    let r = send(&mut seat, &encode_frame_input_request(
        SID, 1, 12, &down).unwrap());
    assert!(r.accepted, "{}", r.text);
    shell(&mut seat, "win-remove|hwnd:7001");
    let r = send(&mut seat, &encode_frame_poll_request(
        SID, 1, FRAME_VERB_SNAPSHOT).unwrap());
    assert!(r.accepted
        && !r.text.contains("keys-down hwnd="), "{}", r.text);
    // Button release-all kind 7 (2026-12-25 weave):
    // pressed buttons tracked from accepted kind=2
    // down/up, snapshot buttons-down exact sorted;
    // focus flip away, button down refuses unfocused
    // but tracked button up and kind 7 queue exempt
    // (known window only), untracked up refuses;
    // kind 7 clears pressed truth and drains exact;
    // closed window purged at snapshot.
    shell(&mut seat,
        "win|hwnd:7003|notepad|buttons - Notepad|1|7003");
    for (seq, code) in [(1, 0), (2, 4), (3, 3)] {
        let down = InputEvent::mouse_button(
            7003, 10, 12, code, true);
        let r = send(&mut seat,
            &encode_frame_input_request(
                SID, 1, seq, &down).unwrap());
        assert!(r.accepted, "{}", r.text);
    }
    let r = send(&mut seat, &encode_frame_poll_request(
        SID, 1, FRAME_VERB_SNAPSHOT).unwrap());
    assert!(r.accepted && r.text.contains(
        "buttons-down hwnd=7003 count=3 codes=0,3,4"),
        "{}", r.text);
    let up = InputEvent::mouse_button(7003, 10, 12, 0, false);
    let r = send(&mut seat, &encode_frame_input_request(
        SID, 1, 4, &up).unwrap());
    assert!(r.accepted, "{}", r.text);
    let r = send(&mut seat, &encode_frame_poll_request(
        SID, 1, FRAME_VERB_SNAPSHOT).unwrap());
    assert!(r.accepted && r.text.contains(
        "buttons-down hwnd=7003 count=2 codes=3,4"),
        "{}", r.text);
    let mut bad7 = InputEvent::button_release_all(7003);
    bad7.code = 1;
    assert!(bad7.encode().is_none());
    assert!(encode_frame_input_request(
        SID, 1, 5, &bad7).is_none());
    shell(&mut seat, "focus|hwnd:7002");
    let down = InputEvent::mouse_button(7003, 10, 12, 1, true);
    let r = send(&mut seat, &encode_frame_input_request(
        SID, 1, 5, &down).unwrap());
    assert!(!r.accepted && r.text.contains(
        "refusal: unfocused-input-target"), "{}", r.text);
    let up = InputEvent::mouse_button(7003, 10, 12, 4, false);
    let r = send(&mut seat, &encode_frame_input_request(
        SID, 1, 5, &up).unwrap());
    assert!(r.accepted && r.text.contains(
        "input hwnd=7003 seq=5 kind=2"), "{}", r.text);
    let up = InputEvent::mouse_button(7003, 10, 12, 1, false);
    let r = send(&mut seat, &encode_frame_input_request(
        SID, 1, 6, &up).unwrap());
    assert!(!r.accepted && r.text.contains(
        "refusal: unfocused-input-target"), "{}", r.text);
    let rel = InputEvent::button_release_all(7003);
    let r = send(&mut seat, &encode_frame_input_request(
        SID, 1, 6, &rel).unwrap());
    assert!(r.accepted && r.text.contains(
        "input hwnd=7003 seq=6 kind=7 x=0 y=0 code=0 \
         flags=0"), "{}", r.text);
    let r = send(&mut seat, &encode_frame_poll_request(
        SID, 1, FRAME_VERB_SNAPSHOT).unwrap());
    assert!(r.accepted
        && !r.text.contains("buttons-down hwnd="),
        "{}", r.text);
    let r = send(&mut seat, &encode_frame_poll_request(
        SID, 1, FRAME_VERB_POLL_INPUT).unwrap());
    assert!(r.accepted && r.text.contains(
        "input-record hwnd=7003 seq=6 kind=7 x=0 y=0 \
         code=0 flags=0"), "{}", r.text);
    // Close purge: press again focused, remove win.
    shell(&mut seat, "focus|hwnd:7003");
    let down = InputEvent::mouse_button(7003, 10, 12, 2, true);
    let r = send(&mut seat, &encode_frame_input_request(
        SID, 1, 7, &down).unwrap());
    assert!(r.accepted, "{}", r.text);
    shell(&mut seat, "win-remove|hwnd:7003");
    let r = send(&mut seat, &encode_frame_poll_request(
        SID, 1, FRAME_VERB_SNAPSHOT).unwrap());
    assert!(r.accepted
        && !r.text.contains("buttons-down hwnd="),
        "{}", r.text);
    // Key repeat flag 16 (2026-12-25 weave): down A,
    // repeat A queues flags=17 pressed truth unchanged,
    // repeat of unpressed B refuses repeat-not-pressed,
    // repeat+up shape encodes None, drain exact.
    shell(&mut seat,
        "win|hwnd:7004|notepad|repeat - Notepad|1|7004");
    let down = InputEvent::key(7004, 65, true);
    let r = send(&mut seat, &encode_frame_input_request(
        SID, 1, 1, &down).unwrap());
    assert!(r.accepted, "{}", r.text);
    let rep = InputEvent::key_repeat(7004, 65);
    assert_eq!(rep.flags,
        INPUT_FLAG_DOWN | INPUT_FLAG_REPEAT);
    let r = send(&mut seat, &encode_frame_input_request(
        SID, 1, 2, &rep).unwrap());
    assert!(r.accepted && r.text.contains(
        "input hwnd=7004 seq=2 kind=4 x=0 y=0 code=65 \
         flags=17"), "{}", r.text);
    let rep_b = InputEvent::key_repeat(7004, 66);
    let r = send(&mut seat, &encode_frame_input_request(
        SID, 1, 3, &rep_b).unwrap());
    assert!(!r.accepted && r.text.contains(
        "refusal: repeat-not-pressed"), "{}", r.text);
    let mut bad_rep = InputEvent::key(7004, 65, false);
    bad_rep.flags |= INPUT_FLAG_REPEAT;
    assert!(bad_rep.encode().is_none());
    assert!(encode_frame_input_request(
        SID, 1, 3, &bad_rep).is_none());
    let r = send(&mut seat, &encode_frame_poll_request(
        SID, 1, FRAME_VERB_SNAPSHOT).unwrap());
    assert!(r.accepted && r.text.contains(
        "keys-down hwnd=7004 count=1 codes=65"),
        "{}", r.text);
    let r = send(&mut seat, &encode_frame_poll_request(
        SID, 1, FRAME_VERB_POLL_INPUT).unwrap());
    assert!(r.accepted && r.text.contains(
        "input-record hwnd=7004 seq=2 kind=4 x=0 y=0 \
         code=65 flags=17"), "{}", r.text);
    // Char-text kind 8 (2026-12-25 weave): e-acute +
    // non-BMP scalar queue exact, surrogate/control/
    // flags shapes encode None, drain exact.
    for (seq, cp) in [(4u64, 233u32), (5, 128512)] {
        let ch = InputEvent::char_text(7004, cp);
        assert_eq!(ch.kind, INPUT_CHAR_TEXT);
        let r = send(&mut seat,
            &encode_frame_input_request(
                SID, 1, seq, &ch).unwrap());
        assert!(r.accepted && r.text.contains(&format!(
            "input hwnd=7004 seq={seq} kind=8 x=0 y=0 \
             code={cp} flags=0")), "{}", r.text);
    }
    for bad_cp in [0u32, 9, 0x7f, 0xd800, 0x110000] {
        assert!(InputEvent::char_text(7004, bad_cp)
            .encode().is_none());
    }
    let mut bad_flags = InputEvent::char_text(7004, 233);
    bad_flags.flags = 1;
    assert!(bad_flags.encode().is_none());
    let r = send(&mut seat, &encode_frame_poll_request(
        SID, 1, FRAME_VERB_POLL_INPUT).unwrap());
    assert!(r.accepted && r.text.contains(
        "input-record hwnd=7004 seq=5 kind=8 x=0 y=0 \
         code=128512 flags=0"), "{}", r.text);
    // Malformed structure: invalid parameter, empty reply.
    let (status, data) = seat.handle(SVC_FRAME_INPUT, &[9, 9, 9]);
    assert_eq!(status, STATUS_INVALID_PARAMETER);
    assert!(data.is_empty());
}

#[test]
fn svc86_popup_owned_parenting_records() {
    // Popup/owned parenting (2026-12-24): optional
    // |owner|kind on win records; snapshot carries
    // owner/kind for non-top only, taskbar groups list
    // top windows only, bad-kind/bad-owner refuse whole,
    // dangling owner allowed (owner record may land
    // later), 6-field stays top. established=false.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    let r = call(&mut st,
        "win|hwnd:1001|notepad|Untitled - Notepad|0|7");
    assert!(r.accepted && !r.established);
    let r = call(&mut st,
        "win|hwnd:1002|notepad|Save As|1|8|hwnd:1001|owned");
    assert!(r.accepted, "{}", r.text);
    assert!(r.text.contains(
        "win-added hwnd:1002 group=notepad rail_surface=8 \
         owner=hwnd:1001 kind=owned"), "{}", r.text);
    let r = call(&mut st,
        "win|hwnd:1003|notepad|File menu|0|9|hwnd:1001|popup");
    assert!(r.accepted, "{}", r.text);
    // Dangling owner: seat accepts, host defers.
    let r = call(&mut st,
        "win|hwnd:1004|calc|About|0|10|hwnd:9999|owned");
    assert!(r.accepted, "{}", r.text);
    for (rec, reason) in [
        ("win|hwnd:2001|g|T|0|7|hwnd:1001|child", "bad-kind"),
        ("win|hwnd:2002|g|T|0|7|-|owned", "bad-owner"),
        ("win|hwnd:2003|g|T|0|7|hwnd:1001|top", "bad-owner"),
        ("win|hwnd:2004|g|T|0|7|hwnd:2004|popup", "bad-owner"),
        ("win|hwnd:2005|g|T|0|7||popup", "bad-owner"),
        ("win|hwnd:2006|g|T|0|7|hwnd:1001", "unknown-record \
         win|hwnd:2006|g|T|0|7|hwnd:1001"),
    ] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && !r.established, "{rec}");
        assert!(r.text.contains(
            &format!("shell refusal: {reason}")),
            "{rec}: {}", r.text);
        assert_eq!(r.wins, 4, "{rec} changed state");
    }
    let r = call(&mut st, "snapshot");
    assert!(r.accepted && !r.established);
    assert_eq!(r.wins, 4);
    // Taskbar groups: top only (1001), wins counts all.
    assert!(r.text.contains(
        "taskbar groups=notepad:[hwnd:1001] tray=[] wins=4"),
        "{}", r.text);
    assert!(r.text.contains(
        "win hwnd:1001 group=notepad title=Untitled - Notepad \
         focused=0 surface=7\n"), "{}", r.text);
    assert!(r.text.contains(
        "win hwnd:1002 group=notepad title=Save As focused=1 \
         surface=8 owner=hwnd:1001 kind=owned"), "{}", r.text);
    assert!(r.text.contains(
        "surface=9 owner=hwnd:1001 kind=popup"), "{}", r.text);
    assert!(r.text.contains(
        "surface=10 owner=hwnd:9999 kind=owned"), "{}", r.text);
}

#[test]
fn svc86_modal_geometry_redirect_records() {
    // Modal + geometry (2026-12-24): 10-field
    // |modal|geom; click on modal owner redirects focus
    // intent to the modal (chain descended), modal
    // remove queues focus-return, bad-modal/bad-geometry
    // and modal-cycle refuse whole. established=false.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    let r = call(&mut st,
        "win|hwnd:1001|notepad|notes|0|7|-|top|0|100,50,800,600");
    assert!(r.accepted && !r.established, "{}", r.text);
    assert!(r.text.contains(
        "win-added hwnd:1001 group=notepad rail_surface=7 \
         geom=100,50,800,600"), "{}", r.text);
    let r = call(&mut st,
        "win|hwnd:1002|notepad|Save As|1|8|hwnd:1001|owned|1|300,200,400,300");
    assert!(r.accepted, "{}", r.text);
    assert!(r.text.contains(
        "owner=hwnd:1001 kind=owned modal=1 \
         geom=300,200,400,300"), "{}", r.text);
    // Nested modal: owned by the modal dialog.
    let r = call(&mut st,
        "win|hwnd:1003|notepad|Confirm|0|9|hwnd:1002|owned|1|-");
    assert!(r.accepted, "{}", r.text);
    let r = call(&mut st,
        "win|hwnd:1004|notepad|File menu|0|10|hwnd:1001|popup|0|120,80,220,300");
    assert!(r.accepted, "{}", r.text);
    for (rec, reason) in [
        ("win|hwnd:2001|g|T|0|7|hwnd:1001|popup|1|-",
         "bad-modal"),
        ("win|hwnd:2002|g|T|0|7|-|top|1|-", "bad-modal"),
        ("win|hwnd:2003|g|T|0|7|hwnd:1001|owned|2|-",
         "bad-modal"),
        ("win|hwnd:2004|g|T|0|7|hwnd:1001|popup|0|1,2,0,4",
         "bad-geometry"),
        ("win|hwnd:2005|g|T|0|7|hwnd:1001|popup|0|1,2,3",
         "bad-geometry"),
        ("win|hwnd:2006|g|T|0|7|hwnd:1001|popup|0|01,2,3,4",
         "bad-geometry"),
        ("win|hwnd:2007|g|T|0|7|hwnd:1001|popup|0|1,2,16385,4",
         "bad-geometry"),
        ("win|hwnd:2008|g|T|0|7|hwnd:1001|popup|0|-0,2,3,4",
         "bad-geometry"),
    ] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && !r.established, "{rec}");
        assert!(r.text.contains(
            &format!("shell refusal: {reason}")),
            "{rec}: {}", r.text);
        assert_eq!(r.wins, 4, "{rec} changed state");
    }
    // Owner click descends the modal chain to hwnd:1003;
    // owner itself never queues focus.
    let r = call(&mut st, "click|hwnd:1001");
    assert!(r.accepted, "{}", r.text);
    assert!(r.text.contains(
        "click hwnd:1001 route=guest-focus-modal \
         modal=hwnd:1003 group=notepad rail_surface=9 \
         focus-pending=1"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "win hwnd:1001 group=notepad title=notes focused=0 \
         surface=7 geom=100,50,800,600"), "{}", r.text);
    assert!(r.text.contains(
        "surface=8 owner=hwnd:1001 kind=owned modal=1 \
         geom=300,200,400,300"), "{}", r.text);
    assert!(r.text.contains(
        "focus-pending count=1 ids=[focus:hwnd:1003]"),
        "{}", r.text);
    assert!(r.text.contains(
        "taskbar groups=notepad:[hwnd:1001] tray=[] wins=4"),
        "{}", r.text);
    // Closing nested modal returns focus to its owner.
    let r = call(&mut st, "win-remove|hwnd:1003");
    assert!(r.accepted, "{}", r.text);
    assert!(r.text.contains(
        "win-removed hwnd:1003 focus-return=hwnd:1002 \
         focus-pending=1"), "{}", r.text);
    // Now owner click redirects one level to hwnd:1002.
    let r = call(&mut st, "click|hwnd:1001");
    assert!(r.text.contains(
        "route=guest-focus-modal modal=hwnd:1002"),
        "{}", r.text);
    // Closing last modal returns focus to top owner;
    // owner click is plain guest-focus again.
    let r = call(&mut st, "win-remove|hwnd:1002");
    assert!(r.text.contains(
        "win-removed hwnd:1002 focus-return=hwnd:1001"),
        "{}", r.text);
    let r = call(&mut st, "click|hwnd:1001");
    assert!(r.text.contains(
        "click hwnd:1001 route=guest-focus group=notepad"),
        "{}", r.text);
    // Modal cycle refuses whole, nothing queues.
    let mut st2 = ShellState::default();
    for rec in [
        "win|hwnd:3001|g|A|0|1|hwnd:3002|owned|1|-",
        "win|hwnd:3002|g|B|0|2|hwnd:3001|owned|1|-",
    ] {
        assert!(call(&mut st2, rec).accepted, "{rec}");
    }
    let r = call(&mut st2, "click|hwnd:3001");
    assert!(!r.accepted, "{}", r.text);
    assert!(r.text.contains("shell refusal: modal-cycle"),
        "{}", r.text);
    let r = call(&mut st2, "snapshot");
    assert!(r.text.contains("focus-pending count=0 ids=[]"),
        "{}", r.text);
}

#[test]
fn svc86_popup_grab_dismiss_minimize_coupling() {
    // Popup grab/dismiss + owned minimize/restore
    // (2026-12-24): 12-field |grab|min, grab/dismiss/
    // minimize/restore verbs, hidden derived under a
    // minimized owner, click queues restore+focus to
    // the modal target, bad tokens refuse whole.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    for rec in [
        "win|hwnd:1001|notepad|notes|1|7|-|top|0|100,50,800,600|0|0",
        "win|hwnd:1002|notepad|Save|0|8|hwnd:1001|owned|1|-|0|0",
        "win|hwnd:1003|notepad|File|0|9|hwnd:1001|popup|0|120,80,220,300|1|0",
    ] {
        let r = call(&mut st, rec);
        assert!(r.accepted && !r.established, "{rec}: {}", r.text);
    }
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("kind=popup geom=120,80,220,300 grab=1"),
        "{}", r.text);
    assert!(r.text.contains(
        "taskbar groups=notepad:[hwnd:1001] tray=[] wins=3"),
        "{}", r.text);
    for (rec, reason) in [
        ("win|hwnd:2001|g|T|0|7|-|top|0|-|1|0", "bad-grab"),
        ("win|hwnd:2002|g|T|0|7|hwnd:1001|owned|0|-|1|0",
         "bad-grab"),
        ("win|hwnd:2003|g|T|0|7|hwnd:1001|popup|0|-|2|0",
         "bad-grab"),
        ("win|hwnd:2004|g|T|0|7|-|top|0|-|0|2",
         "bad-minimized"),
        ("grab|hwnd:1001|1", "bad-grab"),
        ("grab|hwnd:1003|2", "bad-grab"),
        ("grab|hwnd:9999|1", "stale-window hwnd:9999"),
        ("dismiss|hwnd:1002", "bad-dismiss"),
        ("dismiss|hwnd:9999", "stale-window hwnd:9999"),
        ("minimize|hwnd:9999", "stale-window hwnd:9999"),
        ("restore|hwnd:9999", "stale-window hwnd:9999"),
    ] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && !r.established, "{rec}");
        assert!(r.text.contains(
            &format!("shell refusal: {reason}")),
            "{rec}: {}", r.text);
        assert_eq!(r.wins, 3, "{rec} changed state");
    }
    // Host dismiss routes intent to guest; grab truth
    // stays set until guest originates grab end.
    let r = call(&mut st, "dismiss|hwnd:1003");
    assert!(r.accepted, "{}", r.text);
    assert!(r.text.contains(
        "dismiss hwnd:1003 route=guest-dismiss grab=1 \
         dismiss-pending=1"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("grab=1"), "{}", r.text);
    assert!(r.text.contains(
        "focus-pending count=1 ids=[dismiss:hwnd:1003]"),
        "{}", r.text);
    let r = call(&mut st, "grab|hwnd:1003|0");
    assert!(r.text.contains("grab hwnd:1003 grab=0"),
        "{}", r.text);
    let r = call(&mut st, "dismiss|hwnd:1003");
    assert!(!r.accepted
        && r.text.contains("shell refusal: not-grabbed"),
        "{}", r.text);
    // Owner minimize hides owned modal + popup derived;
    // top keeps its taskbar button, min=1 exact.
    let r = call(&mut st, "minimize|hwnd:1001");
    assert!(r.text.contains(
        "minimize hwnd:1001 min=1 coupled=2"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("surface=7 geom=100,50,800,600 min=1"),
        "{}", r.text);
    assert!(r.text.contains("kind=owned modal=1 hidden=1"),
        "{}", r.text);
    assert!(r.text.contains("kind=popup geom=120,80,220,300 hidden=1"),
        "{}", r.text);
    assert!(r.text.contains(
        "taskbar groups=notepad:[hwnd:1001]"), "{}", r.text);
    // Click minimized owner: restore intent for owner,
    // focus intent redirected to modal, exact order.
    let r = call(&mut st, "click|hwnd:1001");
    assert!(r.accepted, "{}", r.text);
    assert!(r.text.contains(
        "route=guest-focus-modal modal=hwnd:1002"),
        "{}", r.text);
    assert!(r.text.contains("restore=[hwnd:1001]"),
        "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "ids=[dismiss:hwnd:1003,restore:hwnd:1001,\
         focus:hwnd:1002]"), "{}", r.text);
    // Guest restore truth brings owned/popup back.
    let r = call(&mut st, "restore|hwnd:1001");
    assert!(r.text.contains(
        "restore hwnd:1001 min=0 coupled=2"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(!r.text.contains("hidden=1")
        && !r.text.contains("min=1"), "{}", r.text);
    // Removing popup purges its dismiss intent.
    let r = call(&mut st, "win-remove|hwnd:1003");
    assert!(r.accepted, "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(!r.text.contains("dismiss:hwnd:1003"),
        "{}", r.text);
}

#[test]
fn svc86_task_menu_minimize_close_intents() {
    // Classic task-button menu (2026-12-24):
    // task-minimize|id / task-close|id host intents
    // queue minimize/close for the guest agent; top
    // only, already-minimized / modal-open refuse
    // whole, guest min truth never faked, win-remove
    // purges queued menu intents.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    for rec in [
        "win|hwnd:5001|notepad|notes|1|7|-|top|0|-|0|0",
        "win|hwnd:5002|notepad|Save|0|8|hwnd:5001|owned|1|-|0|0",
        "win|hwnd:5003|wordpad|doc|0|9|-|top|0|-|0|1",
        "win|hwnd:5004|notepad|File|0|10|hwnd:5001|popup|0|-|1|0",
    ] {
        let r = call(&mut st, rec);
        assert!(r.accepted && !r.established,
            "{rec}: {}", r.text);
    }
    for (rec, reason) in [
        ("task-minimize|hwnd:5002",
         "not-task-window hwnd:5002"),
        ("task-close|hwnd:5004",
         "not-task-window hwnd:5004"),
        ("task-close|hwnd:9999", "stale-window hwnd:9999"),
        ("task-minimize|hwnd:5003",
         "already-minimized hwnd:5003"),
        ("task-close|hwnd:5001",
         "modal-open modal=hwnd:5002"),
    ] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && !r.established, "{rec}");
        assert!(r.text.contains(
            &format!("shell refusal: {reason}")),
            "{rec}: {}", r.text);
        assert_eq!(r.wins, 4, "{rec} changed state");
    }
    // Minimize with modal open queues intent for the
    // owner unit; min truth stays guest-side (no min=1
    // faked in snapshot until guest originates it).
    let r = call(&mut st, "task-minimize|hwnd:5001");
    assert!(r.accepted, "{}", r.text);
    assert!(r.text.contains(
        "task-minimize hwnd:5001 route=guest-minimize \
         minimize-pending=1"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "ids=[minimize:hwnd:5001]"), "{}", r.text);
    assert!(!r.text.contains(
        "win hwnd:5001 group=notepad title=notes \
         focused=1 surface=7 min=1"), "{}", r.text);
    // Deduped exact on repeat.
    let r = call(&mut st, "task-minimize|hwnd:5001");
    assert!(r.text.contains("minimize-pending=1"),
        "{}", r.text);
    // Close queues after modal gone.
    let r = call(&mut st, "win-remove|hwnd:5002");
    assert!(r.accepted, "{}", r.text);
    let r = call(&mut st, "task-close|hwnd:5001");
    assert!(r.accepted, "{}", r.text);
    assert!(r.text.contains(
        "task-close hwnd:5001 route=guest-close \
         close-pending=3"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "ids=[minimize:hwnd:5001,focus:hwnd:5001,\
         close:hwnd:5001]"), "{}", r.text);
    // Removing the window purges its menu intents.
    let r = call(&mut st, "win-remove|hwnd:5001");
    assert!(r.accepted, "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(!r.text.contains("hwnd:5001]"), "{}", r.text);
    assert!(r.text.contains(
        "focus-pending count=0 ids=[]"), "{}", r.text);
}

#[test]
fn svc86_task_menu_maximize_intent_and_max_truth() {
    // Maximize (2026-12-24 weave): win 13-field
    // |max:0|1 guest truth (max:1 top only,
    // bad-maximized whole), snapshot max=1,
    // task-maximize queues maximize intent; already-
    // minimized/already-maximized/not-task-window
    // refuse whole, max truth never faked seat-side,
    // win-remove purges. established=false.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    for rec in [
        "win|hwnd:5101|notepad|notes|1|7|-|top|0|-|0|0|max:0",
        "win|hwnd:5102|wordpad|max|0|8|-|top|0|-|0|0|max:1",
        "win|hwnd:5103|wordpad|doc|0|9|-|top|0|-|0|1",
        "win|hwnd:5104|notepad|Save|0|10|hwnd:5101|owned|1|-|0|0",
    ] {
        let r = call(&mut st, rec);
        assert!(r.accepted && !r.established,
            "{rec}: {}", r.text);
    }
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "win hwnd:5102 group=wordpad title=max \
         focused=0 surface=8 max=1"), "{}", r.text);
    for (rec, reason) in [
        ("task-maximize|hwnd:5102",
         "already-maximized hwnd:5102"),
        ("task-maximize|hwnd:5103",
         "already-minimized hwnd:5103"),
        ("task-maximize|hwnd:5104",
         "not-task-window hwnd:5104"),
        ("task-maximize|hwnd:9999",
         "stale-window hwnd:9999"),
        ("win|hwnd:5105|a|t|0|11|hwnd:5101|owned|0|-|0|0|max:1",
         "bad-maximized"),
        ("win|hwnd:5105|a|t|0|11|-|top|0|-|0|0|max:2",
         "bad-maximized"),
    ] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && !r.established, "{rec}");
        assert!(r.text.contains(
            &format!("shell refusal: {reason}")),
            "{rec}: {}", r.text);
        assert_eq!(r.wins, 4, "{rec} changed state");
    }
    // Maximize with modal open queues (minimize shape);
    // dedup exact; max=1 not faked until guest truth.
    let r = call(&mut st, "task-maximize|hwnd:5101");
    assert!(r.accepted, "{}", r.text);
    assert!(r.text.contains(
        "task-maximize hwnd:5101 route=guest-maximize \
         maximize-pending=1"), "{}", r.text);
    let r = call(&mut st, "task-maximize|hwnd:5101");
    assert!(r.text.contains("maximize-pending=1"),
        "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("ids=[maximize:hwnd:5101]"),
        "{}", r.text);
    assert!(!r.text.contains(
        "title=notes focused=1 surface=7 max=1"),
        "{}", r.text);
    let r = call(&mut st, "win-remove|hwnd:5101");
    assert!(r.accepted, "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "focus-pending count=0 ids=[]"), "{}", r.text);
}

#[test]
fn svc86_task_menu_restore_from_maximized() {
    // Restore-from-maximized (2026-12-24 weave):
    // task-restore queues task-restore intent (guest
    // kind 13) for maximized or minimized truth;
    // neither/not-task-window/stale/marker refuse
    // whole, modal does not block, dedup exact,
    // max truth not faked seat-side, win-remove
    // purges. established=false.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    for rec in [
        "win|hwnd:5201|notepad|notes|1|7|-|top|0|-|0|0|max:0",
        "win|hwnd:5202|wordpad|max|0|8|-|top|0|-|0|0|max:1",
        "win|hwnd:5203|wordpad|doc|0|9|-|top|0|-|0|1",
        "win|hwnd:5204|notepad|Save|0|10|hwnd:5202|owned|1|-|0|0",
    ] {
        let r = call(&mut st, rec);
        assert!(r.accepted && !r.established,
            "{rec}: {}", r.text);
    }
    for (rec, reason) in [
        ("task-restore|hwnd:5201",
         "not-restorable hwnd:5201"),
        ("task-restore|hwnd:5204",
         "not-task-window hwnd:5204"),
        ("task-restore|hwnd:9999",
         "stale-window hwnd:9999"),
        ("task-restore|tray:identity",
         "stale-window tray:identity"),
    ] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && !r.established, "{rec}");
        assert!(r.text.contains(
            &format!("shell refusal: {reason}")),
            "{rec}: {}", r.text);
        assert_eq!(r.wins, 4, "{rec} changed state");
    }
    // Maximized with modal open queues; dedup exact;
    // max=1 stays until guest truth clears it.
    let r = call(&mut st, "task-restore|hwnd:5202");
    assert!(r.accepted, "{}", r.text);
    assert!(r.text.contains(
        "task-restore hwnd:5202 route=guest-restore \
         task-restore-pending=1"), "{}", r.text);
    let r = call(&mut st, "task-restore|hwnd:5202");
    assert!(r.text.contains("task-restore-pending=1"),
        "{}", r.text);
    let r = call(&mut st, "task-restore|hwnd:5203");
    assert!(r.text.contains("task-restore-pending=2"),
        "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "ids=[task-restore:hwnd:5202,\
         task-restore:hwnd:5203]"), "{}", r.text);
    assert!(r.text.contains(
        "title=max focused=0 surface=8 max=1"),
        "{}", r.text);
    let r = call(&mut st, "win-remove|hwnd:5202");
    assert!(r.accepted, "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "ids=[task-restore:hwnd:5203]"), "{}", r.text);
}

#[test]
fn svc86_shell_tray_context_right_click() {
    // Tray right-click (2026-12-24): tray-context queues
    // a distinct pending kind from tray-click (left+right
    // both queue, dedup per kind), owner suffix exact,
    // markers incl. tray:start + stale refuse whole,
    // tray-remove purges both kinds. established=false.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    for rec in [
        "tray-add|tray:vol|Volume|hwnd:9301|uid:7|cb:32769|ver:4",
        "tray-add|tray:start|Start",
        "tray-add|tray:identity|sid=S-1-5-21-1 session=1",
    ] { assert!(call(&mut st, rec).accepted, "{rec}"); }
    let r = call(&mut st, "tray-click|tray:vol");
    assert!(r.accepted && r.text.contains(
        "tray-click tray:vol route=guest-tray pending=1 owner=hwnd:9301"),
        "{}", r.text);
    let r = call(&mut st, "tray-context|tray:vol");
    assert!(r.accepted && r.text.contains("shell verb=tray-context")
        && r.text.contains(
        "tray-context tray:vol route=guest-tray pending=2 owner=hwnd:9301"),
        "{}", r.text);
    let r = call(&mut st, "tray-context|tray:vol");
    assert!(r.accepted && r.text.contains("pending=2"),
        "context dedup exact: {}", r.text);
    for rec in ["tray-context|tray:start",
                "tray-context|tray:identity"] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && r.text.contains("marker-tray"),
            "{rec}: {}", r.text);
    }
    let r = call(&mut st, "tray-context|tray:ghost");
    assert!(!r.accepted && r.text.contains(
        "shell refusal: stale-tray tray:ghost"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "focus-pending count=2 ids=[tray:tray:vol,tray-context:tray:vol]"),
        "{}", r.text);
    // Tray double-click (2026-12-24): third distinct
    // pending kind (guest kind 9), dedup per kind,
    // markers incl. tray:start + stale refuse whole.
    let r = call(&mut st, "tray-dblclick|tray:vol");
    assert!(r.accepted && r.text.contains("shell verb=tray-dblclick")
        && r.text.contains(
        "tray-dblclick tray:vol route=guest-tray pending=3 owner=hwnd:9301"),
        "{}", r.text);
    let r = call(&mut st, "tray-dblclick|tray:vol");
    assert!(r.accepted && r.text.contains("pending=3"),
        "dblclick dedup exact: {}", r.text);
    for rec in ["tray-dblclick|tray:start",
                "tray-dblclick|tray:profile"] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && r.text.contains("marker-tray"),
            "{rec}: {}", r.text);
    }
    let r = call(&mut st, "tray-dblclick|tray:ghost");
    assert!(!r.accepted && r.text.contains(
        "shell refusal: stale-tray tray:ghost"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "focus-pending count=3 ids=[tray:tray:vol,tray-context:tray:vol,tray-dblclick:tray:vol]"),
        "{}", r.text);
    // Tray middle-click (2026-12-24): fourth distinct
    // pending kind (guest kind 10), dedup per kind,
    // markers incl. tray:start + stale refuse whole.
    let r = call(&mut st, "tray-middleclick|tray:vol");
    assert!(r.accepted && r.text.contains("shell verb=tray-middleclick")
        && r.text.contains(
        "tray-middleclick tray:vol route=guest-tray pending=4 owner=hwnd:9301"),
        "{}", r.text);
    let r = call(&mut st, "tray-middleclick|tray:vol");
    assert!(r.accepted && r.text.contains("pending=4"),
        "middleclick dedup exact: {}", r.text);
    for rec in ["tray-middleclick|tray:start",
                "tray-middleclick|tray:profile"] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && r.text.contains("marker-tray"),
            "{rec}: {}", r.text);
    }
    let r = call(&mut st, "tray-middleclick|tray:ghost");
    assert!(!r.accepted && r.text.contains(
        "shell refusal: stale-tray tray:ghost"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "focus-pending count=4 ids=[tray:tray:vol,tray-context:tray:vol,tray-dblclick:tray:vol,tray-middleclick:tray:vol]"),
        "{}", r.text);
    // Start choose-side launch (2026-12-24): guest
    // side queues kind launch beside tray kinds,
    // dedup exact; host side, marker, bad id refuse
    // whole; tray-remove does not purge launch (no
    // catalog purge source in svc86, labelled).
    let r = call(&mut st, "launch|notepad|guest");
    assert!(r.accepted && r.text.contains("shell verb=launch")
        && r.text.contains(
        "launch notepad side=guest route=guest-launch pending=5"),
        "{}", r.text);
    let r = call(&mut st, "launch|notepad|guest");
    assert!(r.accepted && r.text.contains("pending=5"),
        "launch dedup exact: {}", r.text);
    for (rec, want) in [
        ("launch|notepad|host", "bad-launch-side host"),
        ("launch|notepad|local", "bad-launch-side local"),
        ("launch|tray:identity|guest",
         "marker-app tray:identity"),
        ("launch|Bad Id|guest", "bad-app-id Bad Id"),
        ("launch||guest", "empty-id"),
    ] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && r.text.contains(want),
            "{rec}: {}", r.text);
    }
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "focus-pending count=5 ids=[tray:tray:vol,tray-context:tray:vol,tray-dblclick:tray:vol,tray-middleclick:tray:vol,launch:notepad]"),
        "{}", r.text);
    assert!(call(&mut st, "tray-remove|tray:vol").accepted);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "focus-pending count=1 ids=[launch:notepad]"),
        "remove purges tray four, launch stays: {}",
        r.text);
    assert!(!r.established);
}

#[test]
fn svc86_window_flashing_attention_truth() {
    // Attention/flashing (2026-12-24 weave): win
    // 14-field |flash:0|1 after max guest truth
    // (flash:1 top+unfocused only, bad-flashing
    // whole), snapshot/win-added flash=1, old records
    // not flashing, clear re-originates without it.
    // established=false.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    let r = call(&mut st,
        "win|hwnd:5301|chat|ping|0|7|-|top|0|-|0|0|max:0|flash:1");
    assert!(r.accepted && !r.established, "{}", r.text);
    assert!(r.text.contains(
        "win-added hwnd:5301 group=chat rail_surface=7 flash=1"),
        "{}", r.text);
    let r = call(&mut st,
        "win|hwnd:5302|wordpad|max|0|8|-|top|0|-|0|0|max:1|flash:1");
    assert!(r.accepted, "{}", r.text);
    assert!(r.text.contains("max=1 flash=1"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "win hwnd:5301 group=chat title=ping focused=0 \
         surface=7 flash=1"), "{}", r.text);
    for rec in [
        // focused flashing contradicts foreground truth
        "win|hwnd:5303|a|t|1|9|-|top|0|-|0|0|max:0|flash:1",
        // owned/popup have no task button to flash
        "win|hwnd:5303|a|t|0|9|hwnd:5301|owned|0|-|0|0|max:0|flash:1",
        "win|hwnd:5303|a|t|0|9|-|top|0|-|0|0|max:0|flash:2",
        "win|hwnd:5303|a|t|0|9|-|top|0|-|0|0|flash:1",
    ] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && !r.established, "{rec}");
        assert!(r.text.contains(
            "shell refusal: bad-flashing")
            || r.text.contains("shell refusal: bad-maximized"),
            "{rec}: {}", r.text);
        assert_eq!(r.wins, 2, "{rec} changed state");
    }
    // Clear: remove + re-add without flash (activation
    // truth), snapshot no longer carries flash=1.
    assert!(call(&mut st, "win-remove|hwnd:5301").accepted);
    assert!(call(&mut st,
        "win|hwnd:5301|chat|ping|1|7").accepted);
    let r = call(&mut st, "snapshot");
    assert!(!r.text.contains("title=ping focused=1 surface=7 flash=1"),
        "{}", r.text);
}

#[test]
fn svc86_task_button_tooltip_truth() {
    // Task-button tooltip (2026-12-24 weave): trailing
    // |tooltip:<text|-> after any win form, real
    // full-title hover text top only, tooltip:-
    // explicit none, absent old-record none,
    // malformed/misplaced/non-top bad-win-tooltip
    // whole, snapshot/win-added tooltip= last.
    // established=false.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    let r = call(&mut st,
        "win|hwnd:5401|notepad|agent notes - Notepad|0|7\
         |tooltip:agent notes - Notepad");
    assert!(r.accepted && !r.established, "{}", r.text);
    assert!(r.text.contains(
        "win-added hwnd:5401 group=notepad rail_surface=7 \
         tooltip=agent notes - Notepad"), "{}", r.text);
    let r = call(&mut st,
        "win|hwnd:5402|chat|ping|0|8|-|top|0|-|0|0|max:0\
         |flash:1|tooltip:ping");
    assert!(r.accepted, "{}", r.text);
    assert!(r.text.contains("flash=1 tooltip=ping"),
        "{}", r.text);
    // Explicit clear + old record: no tooltip= rides.
    assert!(call(&mut st,
        "win|hwnd:5403|wordpad|doc|0|9|tooltip:-").accepted);
    assert!(call(&mut st,
        "win|hwnd:5404|wordpad|old|0|10").accepted);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "win hwnd:5401 group=notepad \
         title=agent notes - Notepad focused=0 surface=7 \
         tooltip=agent notes - Notepad"), "{}", r.text);
    assert!(!r.text.contains("title=doc focused=0 surface=9 tooltip="),
        "{}", r.text);
    assert!(!r.text.contains("title=old focused=0 surface=10 tooltip="),
        "{}", r.text);
    for rec in [
        "win|hwnd:5405|a|t|0|11|tooltip:",
        "win|hwnd:5405|a|t|0|11|tooltip: x",
        "win|hwnd:5405|a|t|0|11|tooltip:X|hidden:1",
        "win|hwnd:5405|a|t|0|11|hwnd:5401|owned|tooltip:X",
        "win|hwnd:5405|a|t|0|11|hwnd:5401|popup|tooltip:X",
    ] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && !r.established, "{rec}");
        assert!(r.text.contains(
            "shell refusal: bad-win-tooltip"),
            "{rec}: {}", r.text);
        assert_eq!(r.wins, 4, "{rec} changed state");
    }
    // Title change re-originates remove+add, new hover
    // truth exact, stale tooltip gone.
    assert!(call(&mut st, "win-remove|hwnd:5401").accepted);
    assert!(call(&mut st,
        "win|hwnd:5401|notepad|v2 - Notepad|0|7\
         |tooltip:v2 - Notepad").accepted);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("tooltip=v2 - Notepad")
        && !r.text.contains("tooltip=agent notes"),
        "{}", r.text);
}

#[test]
fn svc86_envelope_epoch_lsn_idempotency() {
    // Seat envelope (2026-12-24 minimal interop):
    // per-origin epoch/LSN, replay/duplicate and
    // stale-epoch refuse whole, LSN commits only on
    // inner accept, newer epoch resets LSN, snapshot
    // carries envelope truth, established=false.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    assert!(call(&mut st,
        "env|guest|1|1|win|hwnd:100|notepad|Doc|1|7")
        .accepted);
    assert!(call(&mut st,
        "env|host|1|1|click|hwnd:100").accepted);
    // Replay exact + older LSN refuse, no double intent.
    for rec in ["env|host|1|1|click|hwnd:100",
                "env|guest|1|1|win-remove|hwnd:100"] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && !r.established, "{rec}");
        assert!(r.text.contains("shell refusal: duplicate-lsn"),
            "{rec}: {}", r.text);
        assert_eq!(r.wins, 1, "{rec} changed state");
    }
    // Refused inner record consumes no LSN: retry same
    // LSN with a valid record accepts.
    let r = call(&mut st, "env|host|1|2|click|hwnd:999");
    assert!(!r.accepted && r.text.contains("stale-window"),
        "{}", r.text);
    assert!(call(&mut st,
        "env|host|1|2|tray-add|tray:net|Network").accepted);
    // Newer epoch resets LSN; older epoch then stale.
    assert!(call(&mut st,
        "env|host|2|1|tray-update|tray:net|Network 2")
        .accepted);
    let r = call(&mut st,
        "env|host|1|99|tray-update|tray:net|old");
    assert!(!r.accepted && r.text.contains(
        "shell refusal: stale-epoch host epoch=1 current=2"),
        "{}", r.text);
    // Malformed / nested / enveloped snapshot refuse.
    for rec in ["env", "env|bogus|1|1|click|hwnd:100",
                "env|host|0|1|click|hwnd:100",
                "env|host|02|1|click|hwnd:100",
                "env|host|2|0|click|hwnd:100",
                "env|host|2|2|snapshot",
                "env|host|2|2|env|host|2|2|click|hwnd:100",
                "env|host|2|2|"] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && r.text.contains(
            "shell refusal: bad-envelope"), "{rec}: {}", r.text);
    }
    // Gap in LSN accepts (lost record labelled by jump,
    // not stuck); snapshot envelope truth exact.
    assert!(call(&mut st,
        "env|host|2|10|tray-update|tray:net|Network 3")
        .accepted);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "shell envelope host epoch=2 lsn=10 established=false"),
        "{}", r.text);
    assert!(r.text.contains(
        "shell envelope guest epoch=1 lsn=1 established=false"),
        "{}", r.text);
    assert!(r.text.contains("focus-pending count=1"),
        "replay queued twice: {}", r.text);
    // Bare legacy record still applies, envelope truth
    // unchanged (no replay protection claimed for it).
    assert!(call(&mut st, "tray-update|tray:net|bare")
        .accepted);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("shell envelope host epoch=2 lsn=10"),
        "{}", r.text);
}

#[test]
fn svc86_pinned_quick_launch_truth() {
    // Pinned truth (2026-12-24): guest pin-add/
    // update/remove mutate, host pin/unpin queue
    // kind 14/15 only and never flip state, snapshot
    // pinned line order-sorted, purge stale intents,
    // marker/bad/dup/stale/already/not refuse whole.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("\npinned []\n"), "{}", r.text);
    let r = call(&mut st, "pin|notepad");
    assert!(r.accepted && r.text.contains(
        "pin notepad route=guest-pin pending=1"),
        "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("\npinned []\n")
        && r.text.contains("ids=[pin:notepad]"),
        "intent never flips truth: {}", r.text);
    let r = call(&mut st, "pin-add|wordpad|1");
    assert!(r.accepted && r.text.contains(
        "pin-added wordpad order=1 pins=1"), "{}", r.text);
    let r = call(&mut st, "pin-add|notepad|0");
    assert!(r.accepted, "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "\npinned [notepad@0,wordpad@1]\n")
        && r.text.contains("focus-pending count=0"),
        "pin-add purges pin intent: {}", r.text);
    for (rec, want) in [
        ("pin-add|notepad|2", "duplicate-pin notepad"),
        ("pin-add|steam|0", "duplicate-pin-order 0"),
        ("pin-add|steam|64", "bad-pin-order"),
        ("pin-add|steam|01", "bad-pin-order"),
        ("pin-add|tray:start|2", "marker-app tray:start"),
        ("pin-add|Bad Id|2", "bad-app-id Bad Id"),
        ("pin-update|steam|2", "stale-pin steam"),
        ("pin-remove|steam", "stale-pin steam"),
        ("pin|notepad", "already-pinned notepad"),
        ("unpin|steam", "not-pinned steam"),
    ] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && r.text.contains(want),
            "{rec}: {}", r.text);
    }
    let r = call(&mut st, "pin-update|wordpad|5");
    assert!(r.accepted && r.text.contains(
        "pin-updated wordpad order=5 pins=2"),
        "{}", r.text);
    let r = call(&mut st, "unpin|notepad");
    assert!(r.accepted && r.text.contains(
        "unpin notepad route=guest-unpin pending=1"),
        "{}", r.text);
    let r = call(&mut st, "pin-remove|notepad");
    assert!(r.accepted && r.text.contains(
        "pin-removed notepad pins=1"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("\npinned [wordpad@5]\n")
        && r.text.contains("focus-pending count=0"),
        "pin-remove purges unpin intent: {}", r.text);
    assert!(!r.established);
}

#[test]
fn svc86_toast_truth() {
    // Toast truth (2026-12-24 guest toast
    // origination): exact host grammar, owner current
    // top, re-add updates in place stack position
    // kept, stale/bad/bad-owner refuse whole, owner
    // win-remove cascades toast gone, snapshot
    // toasts segment + title lines exact.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("\ntoasts []\n"), "{}", r.text);
    let r = call(&mut st,
        "win|hwnd:9101|notepad|Toast Owner|0|9101");
    assert!(r.accepted, "{}", r.text);
    let r = call(&mut st,
        "toast-add|toast:save|hwnd:9101|Saved");
    assert!(r.accepted && r.text.contains(
        "toast-added toast:save owner=hwnd:9101 \
         toasts=1"), "{}", r.text);
    let r = call(&mut st,
        "toast-add|toast:dl|hwnd:9101|Download done");
    assert!(r.accepted, "{}", r.text);
    let r = call(&mut st,
        "toast-add|toast:save|hwnd:9101|Saved v2");
    assert!(r.accepted && r.text.contains(
        "toast-updated toast:save owner=hwnd:9101 \
         toasts=2"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "\ntoasts [toast:save@hwnd:9101,\
         toast:dl@hwnd:9101]\n\
         toast toast:save owner=hwnd:9101 \
         title=Saved v2\n\
         toast toast:dl owner=hwnd:9101 \
         title=Download done\n"),
        "stack order kept: {}", r.text);
    for (rec, want) in [
        ("toast-add|toast:Bad|hwnd:9101|X",
         "bad-toast toast:Bad"),
        ("toast-add|toast:x|hwnd:9999|X",
         "bad-toast-owner hwnd:9999"),
        ("toast-add|toast:x|hwnd:9101| lead",
         "bad-toast toast:x"),
        ("toast-remove|toast:ghost",
         "stale-toast toast:ghost"),
    ] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && r.text.contains(want),
            "{rec}: {}", r.text);
    }
    let r = call(&mut st, "toast-remove|toast:dl");
    assert!(r.accepted && r.text.contains(
        "toast-removed toast:dl toasts=1"),
        "{}", r.text);
    let r = call(&mut st, "win-remove|hwnd:9101");
    assert!(r.accepted, "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("\ntoasts []\n"),
        "cascade gone: {}", r.text);
    assert!(!r.established);
}

#[test]
fn svc86_jump_list_truth() {
    // Jump List truth (2026-12-24): guest-originated
    // per-app pinned/recent/task destinations, re-add
    // updates in place, host jump| queues kind 16 by
    // key only for a current key, stale/bad refuse
    // whole, snapshot jumps segment + pipe lines.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("\njumps []\n"), "{}", r.text);
    let r = call(&mut st,
        "jump-add|wordpad|recent|0|notes.rtf|\
         C:\\Users\\mikal\\notes.rtf");
    assert!(r.accepted && r.text.contains(
        "jump-added wordpad recent 0 jumps=1"),
        "{}", r.text);
    let r = call(&mut st,
        "jump-add|wordpad|task|0|New document|/new");
    assert!(r.accepted, "{}", r.text);
    let r = call(&mut st,
        "jump-add|wordpad|recent|0|notes v2.rtf|\
         C:\\n2.rtf");
    assert!(r.accepted && r.text.contains(
        "jump-updated wordpad recent 0 jumps=2"),
        "{}", r.text);
    let r = call(&mut st, "jump|wordpad|recent|0");
    assert!(r.accepted && r.text.contains(
        "jump wordpad:recent:0 route=guest-jump \
         pending=1"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "\njumps [wordpad:recent:0,wordpad:task:0]\n\
         jump wordpad|recent|0|notes v2.rtf|C:\\n2.rtf\n\
         jump wordpad|task|0|New document|/new\n")
        && r.text.contains("ids=[jump:wordpad:recent:0]"),
        "{}", r.text);
    for (rec, want) in [
        ("jump-add|wordpad|frequent|0|X|C:\\x",
         "bad-jump wordpad frequent 0"),
        ("jump-add|wordpad|recent|16|X|C:\\x",
         "bad-jump wordpad recent 16"),
        ("jump-add|WordPad|recent|1|X|C:\\x",
         "bad-jump WordPad recent 1"),
        ("jump|wordpad|recent|9",
         "stale-jump wordpad recent 9"),
        ("jump-remove|wordpad|recent|9",
         "stale-jump wordpad recent 9"),
    ] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && r.text.contains(want),
            "{rec}: {}", r.text);
    }
    let r = call(&mut st, "jump-remove|wordpad|recent|0");
    assert!(r.accepted && r.text.contains(
        "jump-removed wordpad recent 0 jumps=1"),
        "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("focus-pending count=0"),
        "remove purges jump intent: {}", r.text);
    // Custom category section (2026-12-25 weave):
    // guest CustomDestinations type-0 destinations
    // cross as section custom, key-only intent.
    let r = call(&mut st,
        "jump-add|wordpad|custom|0|Pinned: Doc|\
         C:\\docs\\a.txt");
    assert!(r.accepted && r.text.contains(
        "jump-added wordpad custom 0 jumps=2"),
        "{}", r.text);
    let r = call(&mut st, "jump|wordpad|custom|0");
    assert!(r.accepted && r.text.contains(
        "jump wordpad:custom:0 route=guest-jump"),
        "{}", r.text);
    assert!(!r.established);
}

#[test]
fn svc86_catalog_truth() {
    // Guest catalog origination (2026-12-25 weave):
    // svc88 app| records originate over svc86 exact
    // nested grammar, re-add updates in place,
    // snapshot apps segment + app lines byte-exact,
    // host-claim/bad/stale refuse whole.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("\napps []\n"), "{}", r.text);
    let r = call(&mut st,
        "app|notepad|Notepad|notepad|-|guest|guest|\
         profile:mikal|save:notepad|1");
    assert!(r.accepted && r.text.contains(
        "app-added notepad apps=1"), "{}", r.text);
    let r = call(&mut st,
        "app|steam|Steam|steam|-|guest|guest|\
         profile:mikal|save:steam|1");
    assert!(r.accepted, "{}", r.text);
    let r = call(&mut st,
        "app|notepad|Notepad 2|notepad|-|guest|guest|\
         profile:mikal|save:notepad|0");
    assert!(r.accepted && r.text.contains(
        "app-updated notepad apps=2"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "\napps [notepad,steam]\n\
         app|notepad|Notepad 2|notepad|-|guest|guest|\
         profile:mikal|save:notepad|0\n\
         app|steam|Steam|steam|-|guest|guest|\
         profile:mikal|save:steam|1\n"),
        "{}", r.text);
    for (rec, want) in [
        ("app|wordpad|WordPad|wordpad|-|host|host|\
          profile:mikal|save:wordpad|1", "bad-sides"),
        ("app|wordpad|WordPad|wordpad|-|guest|host|\
          profile:mikal|save:wordpad|1",
         "preferred-not-in-sides"),
        ("app|WordPad|WordPad|wordpad|-|guest|guest|\
          profile:mikal|save:wordpad|1",
         "bad-id WordPad"),
        ("app|wordpad|WordPad|wordpad|xyz|guest|guest|\
          profile:mikal|save:wordpad|1",
         "bad-icon-sha256"),
        ("app|wordpad|WordPad|wordpad|-|guest|guest|\
          profile:mikal|save:wordpad|2",
         "bad-app-record"),
        ("app-remove|wordpad", "stale-app wordpad"),
        ("app-remove|WordPad", "bad-id WordPad"),
    ] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && r.text.contains(want),
            "{rec}: {}", r.text);
    }
    let r = call(&mut st, "app-remove|steam");
    assert!(r.accepted && r.text.contains(
        "app-removed steam apps=1"), "{}", r.text);
    assert!(!r.established);
}

#[test]
fn svc86_assoc_truth() {
    // Assoc origination (2026-12-25 weave): rt-publish
    // assoc| records originate over svc86 exact nested
    // grammar, enabled names guest catalog truth,
    // re-add updates in place, snapshot assocs segment
    // + assoc lines byte-exact, app-remove cascades,
    // bad/stale refuse whole.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("\nassocs []\n"), "{}", r.text);
    // Enabled assoc before its app refuses stale-app;
    // disabled naming no app is kept truth.
    let r = call(&mut st,
        "assoc|notepad|txt|10|1|text/plain");
    assert!(!r.accepted && r.text.contains(
        "stale-app notepad"), "{}", r.text);
    let r = call(&mut st,
        "assoc|ghost|xyz|-5|0|application/x-ghost");
    assert!(r.accepted && r.text.contains(
        "assoc-added ghost xyz assocs=1"), "{}", r.text);
    for rec in [
        "app|notepad|Notepad|notepad|-|guest|guest|\
         profile:mikal|save:notepad|1",
        "assoc|notepad|txt|10|1|text/plain",
        "assoc|notepad|log|3|1|text/plain",
    ] {
        let r = call(&mut st, rec);
        assert!(r.accepted, "{rec}: {}", r.text);
    }
    let r = call(&mut st,
        "assoc|notepad|txt|20|1|text/plain");
    assert!(r.accepted && r.text.contains(
        "assoc-updated notepad txt assocs=3"),
        "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "\nassocs [ghost:xyz,notepad:txt,notepad:log]\n\
         assoc|ghost|xyz|-5|0|application/x-ghost\n\
         assoc|notepad|txt|20|1|text/plain\n\
         assoc|notepad|log|3|1|text/plain\n"),
        "{}", r.text);
    for (rec, want) in [
        ("assoc|notepad|TXT|1|1|text/plain",
         "bad-assoc-record"),
        ("assoc|notepad|txt|01|1|text/plain",
         "bad-assoc-record"),
        ("assoc|notepad|txt|-0|1|text/plain",
         "bad-assoc-record"),
        ("assoc|notepad|txt|1|2|text/plain",
         "bad-assoc-record"),
        ("assoc|notepad|txt|1|1|textplain",
         "bad-assoc-record"),
        ("assoc|Notepad|txt|1|1|text/plain",
         "bad-id Notepad"),
        ("assoc|notepad|txt|1|1", "bad-assoc-record"),
        ("assoc-remove|notepad|md",
         "stale-assoc notepad md"),
        ("assoc-remove|Notepad|txt", "bad-id Notepad"),
        ("assoc-remove|notepad|TXT",
         "bad-assoc-record"),
        ("assoc-remove|notepad|txt|extra",
         "unknown-record"),
    ] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && r.text.contains(want),
            "{rec}: {}", r.text);
    }
    let r = call(&mut st, "assoc-remove|notepad|log");
    assert!(r.accepted && r.text.contains(
        "assoc-removed notepad log assocs=2"),
        "{}", r.text);
    // App-remove cascades its assocs, ghost disabled
    // truth survives.
    let r = call(&mut st, "app-remove|notepad");
    assert!(r.accepted, "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "\nassocs [ghost:xyz]\n\
         assoc|ghost|xyz|-5|0|application/x-ghost\n"),
        "cascade: {}", r.text);
    assert!(!r.established);
}

#[test]
fn svc86_task_order_host_verb() {
    // Drag-reorder order (2026-12-25 weave): host
    // task-order| crosses env|host, grammar mirrors
    // nested intent arm exact, queues kind task-order
    // latest-wins, win-remove drops it whole.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    for rec in [
        "win|hwnd:100|notepad|Untitled|1|7",
        "win|hwnd:200|explorer|Documents|0|8",
        "win|hwnd:300|notepad|Find|0|9|hwnd:100|owned",
    ] {
        let r = call(&mut st, rec);
        assert!(r.accepted, "{rec}: {}", r.text);
    }
    let r = call(&mut st,
        "task-order|linux:-a1-|hwnd:200|hwnd:100");
    assert!(r.accepted && r.text.contains(
        "task-order linux:-a1-|hwnd:200|hwnd:100 \
         route=guest-task-order task-order-pending=1"),
        "{}", r.text);
    // Newer drag replaces pending in place, count same.
    let r = call(&mut st, "task-order|hwnd:100|hwnd:200");
    assert!(r.accepted && r.text.contains(
        "task-order-pending=1"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "ids=[task-order:hwnd:100|hwnd:200]"),
        "latest wins: {}", r.text);
    for (rec, want) in [
        ("task-order|linux:-a1-|linux:-b2-",
         "bad-task-order"),
        ("task-order|hwnd:100|hwnd:100",
         "bad-task-order"),
        ("task-order|tray:start|hwnd:100",
         "bad-task-order"),
        ("task-order|hwnd:999", "stale-window hwnd:999"),
        ("task-order|hwnd:300",
         "not-task-window hwnd:300"),
    ] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && r.text.contains(want),
            "{rec}: {}", r.text);
    }
    // Refusals left pending order untouched; closing a
    // named window drops the pending order whole.
    let r = call(&mut st, "win-remove|hwnd:200");
    assert!(r.accepted, "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("focus-pending count=0"),
        "order purged: {}", r.text);
    assert!(!r.established);
}

#[test]
fn svc86_focus_flip() {
    // Guest focus flip (2026-12-25 weave): focus|id
    // originates over svc86 exact nested _inner /
    // apply_focus grammar, target sole focused,
    // minimized+flashing clear, refusals whole.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    for rec in [
        "win|hwnd:100|notepad|Untitled|1|7",
        "win|hwnd:200|explorer|Documents|0|8|-|top|0|-|0|1|max:0|flash:1",
    ] {
        let r = call(&mut st, rec);
        assert!(r.accepted, "{rec}: {}", r.text);
    }
    // Already sole focused + not minimized refuses.
    let r = call(&mut st, "focus|hwnd:100");
    assert!(!r.accepted && r.text.contains(
        "already-focused hwnd:100"), "{}", r.text);
    // Minimized+flashing target: focus restores it,
    // flashing stops, old focused clears.
    let r = call(&mut st, "env|guest|1|1|focus|hwnd:200");
    assert!(r.accepted && r.text.contains(
        "focus hwnd:200 focused=1"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains(
        "win hwnd:100 group=notepad title=Untitled focused=0")
        && r.text.contains(
            "win hwnd:200 group=explorer title=Documents focused=1")
        && !r.text.contains("min=1")
        && !r.text.contains("flash=1"), "{}", r.text);
    // Replay of the enveloped flip refuses, no double.
    let r = call(&mut st, "env|guest|1|1|focus|hwnd:100");
    assert!(!r.accepted && r.text.contains(
        "duplicate-lsn guest epoch=1 lsn=1"), "{}", r.text);
    for (rec, want) in [
        ("focus|", "empty-id"),
        ("focus|hwnd:999", "stale-window hwnd:999"),
        ("focus|hwnd:200|extra", "unknown-record"),
    ] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && r.text.contains(want),
            "{rec}: {}", r.text);
    }
    let long = format!("focus|{}", "x".repeat(65));
    let r = call(&mut st, &long);
    assert!(!r.accepted && r.text.contains(
        "field-too-long"), "{}", r.text);
    assert!(!r.established);
}

#[test]
fn svc86_maximize_flip() {
    // Guest maximized flip (2026-12-25 weave):
    // maximize|id / unmaximize|id originate over
    // svc86 exact nested _inner grammar/refusal
    // order, snapshot max=1 follows guest truth,
    // refusals whole.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    for rec in [
        "win|hwnd:100|notepad|Untitled|1|7",
        "win|hwnd:200|explorer|Documents|0|8|-|top|0|-|0|1|max:0",
        "win|hwnd:300|notepad|Save As|0|9|hwnd:100|owned",
    ] {
        let r = call(&mut st, rec);
        assert!(r.accepted, "{rec}: {}", r.text);
    }
    // Minimized top refuses maximize whole; owned
    // refuses both flips not-task-window; plain top
    // unmaximize refuses not-restorable.
    for (rec, want) in [
        ("maximize|hwnd:200", "already-minimized hwnd:200"),
        ("maximize|hwnd:300", "not-task-window hwnd:300"),
        ("unmaximize|hwnd:300", "not-task-window hwnd:300"),
        ("unmaximize|hwnd:100", "not-restorable hwnd:100"),
    ] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && r.text.contains(want),
            "{rec}: {}", r.text);
    }
    // Enveloped maximize applies, snapshot paints
    // max=1, repeat refuses already-maximized,
    // replay refuses duplicate-lsn.
    let r = call(&mut st, "env|guest|1|1|maximize|hwnd:100");
    assert!(r.accepted && r.text.contains(
        "maximize hwnd:100 max=1"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("win hwnd:100") &&
        r.text.contains("max=1"), "{}", r.text);
    let r = call(&mut st, "maximize|hwnd:100");
    assert!(!r.accepted && r.text.contains(
        "already-maximized hwnd:100"), "{}", r.text);
    let r = call(&mut st, "env|guest|1|1|unmaximize|hwnd:100");
    assert!(!r.accepted && r.text.contains(
        "duplicate-lsn guest epoch=1 lsn=1"), "{}", r.text);
    // Unmaximize clears, snapshot drops max=1.
    let r = call(&mut st, "unmaximize|hwnd:100");
    assert!(r.accepted && r.text.contains(
        "unmaximize hwnd:100 max=0"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(!r.text.contains("max=1"), "{}", r.text);
    for (rec, want) in [
        ("maximize|", "empty-id"),
        ("maximize|hwnd:999", "stale-window hwnd:999"),
        ("maximize|hwnd:100|extra", "unknown-record"),
    ] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && r.text.contains(want),
            "{rec}: {}", r.text);
    }
    let long = format!("unmaximize|{}", "x".repeat(65));
    let r = call(&mut st, &long);
    assert!(!r.accepted && r.text.contains(
        "field-too-long"), "{}", r.text);
    assert!(!r.established);
}

#[test]
fn svc86_fullscreen_flip() {
    // Guest fullscreen flip (2026-12-25 weave):
    // relevance plain -- seat ring owns shared
    // window truth both faces paint into; a guest
    // window going fullscreen itself originates
    // fullscreen|id / unfullscreen|id + win |fs:0|1
    // exact maximize grammar/refusal order,
    // snapshot fs=1 follows guest truth, malformed
    // fs refuses bad-fullscreen whole.
    let mut st = ShellState::default();
    let call = |st: &mut ShellState, rec: &str| {
        let (status, data) = answer_shell_with_state(
            st, &encode_shell_request(rec).unwrap());
        assert_eq!(status, STATUS_OK, "{rec}");
        parse_shell_result(&data).unwrap()
    };
    for rec in [
        "win|hwnd:100|notepad|Untitled|1|7",
        "win|hwnd:200|explorer|Documents|0|8|-|top|0|-|0|1|max:0",
        "win|hwnd:300|notepad|Save As|0|9|hwnd:100|owned",
    ] {
        let r = call(&mut st, rec);
        assert!(r.accepted, "{rec}: {}", r.text);
    }
    for (rec, want) in [
        ("fullscreen|hwnd:200", "already-minimized hwnd:200"),
        ("fullscreen|hwnd:300", "not-task-window hwnd:300"),
        ("unfullscreen|hwnd:300", "not-task-window hwnd:300"),
        ("unfullscreen|hwnd:100", "not-fullscreen hwnd:100"),
        ("win|hwnd:400|g|T|0|10|-|top|0|-|0|0|max:0|flash:0|fs:2",
         "bad-fullscreen"),
        ("win|hwnd:400|g|T|0|10|hwnd:100|owned|0|-|0|0|max:0|flash:0|fs:1",
         "bad-fullscreen"),
        ("win|hwnd:400|g|T|0|10|-|top|0|-|0|1|max:0|flash:0|fs:1",
         "bad-fullscreen"),
    ] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && r.text.contains(want),
            "{rec}: {}", r.text);
    }
    // Enveloped fullscreen applies, snapshot paints
    // fs=1, repeat refuses already-fullscreen,
    // replay refuses duplicate-lsn.
    let r = call(&mut st, "env|guest|1|1|fullscreen|hwnd:100");
    assert!(r.accepted && r.text.contains(
        "fullscreen hwnd:100 fs=1"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("win hwnd:100") &&
        r.text.contains("surface=7 fs=1"), "{}", r.text);
    let r = call(&mut st, "fullscreen|hwnd:100");
    assert!(!r.accepted && r.text.contains(
        "already-fullscreen hwnd:100"), "{}", r.text);
    let r = call(&mut st, "env|guest|1|1|unfullscreen|hwnd:100");
    assert!(!r.accepted && r.text.contains(
        "duplicate-lsn guest epoch=1 lsn=1"), "{}", r.text);
    // Win-add fs:1 truth paints fs=1; minimize
    // clears fs; unfullscreen clears flip truth.
    let r = call(&mut st,
        "win|hwnd:400|game|Game|0|10|-|top|0|0,0,1920,1080|0|0|max:0|flash:0|fs:1");
    assert!(r.accepted && r.text.contains(
        "win-added hwnd:400") &&
        r.text.contains("fs=1"), "{}", r.text);
    let r = call(&mut st, "minimize|hwnd:400");
    assert!(r.accepted, "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(r.text.contains("win hwnd:400") &&
        !r.text.contains("hwnd:400 group=game title=Game focused=0 surface=10 geom=0,0,1920,1080 min=1 fs=1"),
        "{}", r.text);
    let r = call(&mut st, "unfullscreen|hwnd:100");
    assert!(r.accepted && r.text.contains(
        "unfullscreen hwnd:100 fs=0"), "{}", r.text);
    let r = call(&mut st, "snapshot");
    assert!(!r.text.contains("fs=1"), "{}", r.text);
    for (rec, want) in [
        ("fullscreen|", "empty-id"),
        ("fullscreen|hwnd:999", "stale-window hwnd:999"),
        ("fullscreen|hwnd:100|extra", "unknown-record"),
    ] {
        let r = call(&mut st, rec);
        assert!(!r.accepted && r.text.contains(want),
            "{rec}: {}", r.text);
    }
    let long = format!("unfullscreen|{}", "x".repeat(65));
    let r = call(&mut st, &long);
    assert!(!r.accepted && r.text.contains(
        "field-too-long"), "{}", r.text);
    assert!(!r.established);
}

#[test]
fn horizontal_wheel_flag_encodes_exact() {
    // flags=8 horizontal, positive delta = right;
    // vertical flags=0 unchanged; other flag bits and
    // zero/oversize delta refuse encode whole.
    let h = InputEvent::mouse_wheel(7001, 10, 12, 120, true);
    let enc = h.encode().expect("horizontal wheel encodes");
    assert_eq!(u32::from_le_bytes(enc[24..28].try_into().unwrap()), 120);
    assert_eq!(u32::from_le_bytes(enc[28..32].try_into().unwrap()),
               INPUT_FLAG_HORIZONTAL);
    let v = InputEvent::mouse_wheel(7001, 10, 12, -120, false);
    let enc = v.encode().expect("vertical wheel encodes");
    assert_eq!(u32::from_le_bytes(enc[28..32].try_into().unwrap()), 0);
    for flags in [1u32, 2, 4, 9, 16] {
        let bad = InputEvent { flags, ..h };
        assert!(bad.encode().is_none(), "flags={flags}");
    }
    assert!(InputEvent::mouse_wheel(7001, 10, 12, 0, true)
        .encode().is_none());
    assert!(InputEvent::mouse_wheel(7001, 10, 12, 12001, true)
        .encode().is_none());
}

#[test]
fn xbutton_codes_encode_exact() {
    // code 3/4 = XBUTTON1/2 side buttons; 5+ refuse.
    for code in 0..=4u32 {
        let ev = InputEvent::mouse_button(7001, 10, 12, code, true);
        let enc = ev.encode().expect("button encodes");
        assert_eq!(u32::from_le_bytes(enc[24..28].try_into().unwrap()), code);
    }
    assert!(InputEvent::mouse_button(7001, 10, 12, 5, true)
        .encode().is_none());
}

#[test]
fn mouse_leave_encodes_exact() {
    // kind 5 = WM_MOUSELEAVE; code/flags pinned 0.
    let ev = InputEvent::mouse_leave(7001, 10, 12);
    let enc = ev.encode().expect("leave encodes");
    assert_eq!(u32::from_le_bytes(enc[12..16].try_into().unwrap()), 5);
    for bad in [InputEvent { code: 1, ..ev },
                InputEvent { flags: 1, ..ev }] {
        assert!(bad.encode().is_none());
    }
}
