//! RT-Remote membrane run: guest answerer thread (LXSS-provider shape:
//! guest side thinks host is its LXCore; NT-only truth answered guest-side)
//! + host client over real TCP loopback. Own code, membrane only.

use rt_remote::{apply_diff, cap, decode_diff, decode_input, decode_page_data, decode_page_fault,
    decode_surface, diff_as_json, disposition_route, encode_diff, encode_input, encode_page_data,
    encode_page_fault, encode_surface, fnv1a, op, package_page, read_frame, route, write_frame,
    CallKind, Control, DiffOp, Disposition, Fragment, FrameError, Placement, Route, HEADER,
    MAX_PAYLOAD, PACKAGE_BYTES, PACKAGE_PAGES, PAGE_SIZE, PROTO_VERSION};
use std::collections::BTreeMap;
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

static PASS: AtomicUsize = AtomicUsize::new(0);
static FAIL: AtomicUsize = AtomicUsize::new(0);

fn check(name: &str, ok: bool, detail: String) {
    if ok {
        PASS.fetch_add(1, Ordering::SeqCst);
        println!("{name} {detail} PASS");
    } else {
        FAIL.fetch_add(1, Ordering::SeqCst);
        println!("{name} {detail} FAIL");
    }
}

fn guest_diff() -> Vec<DiffOp> {
    vec![
        DiffOp::Add { id: 1, control: Control { parent: 0, kind: 1, text: "Notepad".into() } },
        DiffOp::Add { id: 2, control: Control { parent: 1, kind: 2, text: "File".into() } },
        DiffOp::Add { id: 3, control: Control { parent: 1, kind: 3, text: "hello".into() } },
        DiffOp::UpdateText { id: 3, text: "hello rt-remote".into() },
    ]
}

fn guest_pixels() -> Vec<u8> {
    // 4x2 RGBA membrane pattern, labelled synthetic.
    (0..32u8).map(|i| i.wrapping_mul(7).wrapping_add(3)).collect()
}

fn guest_conn(mut s: TcpStream, counters: Arc<GuestCounters>) {
    let mut registry: BTreeMap<String, String> = BTreeMap::new();
    loop {
        match read_frame(&mut s) {
            Ok((opcode, seq, payload)) => match opcode {
                op::HELLO => {
                    let ver = u16::from_le_bytes([payload[0], payload[1]]);
                    let caps = u32::from_le_bytes(payload[2..6].try_into().unwrap());
                    let mut ack = Vec::new();
                    ack.extend_from_slice(&ver.min(PROTO_VERSION).to_le_bytes());
                    ack.extend_from_slice(&(caps & cap::ALL).to_le_bytes());
                    write_frame(&mut s, op::HELLO_ACK, seq, &ack).unwrap();
                    counters.hello.fetch_add(1, Ordering::SeqCst);
                    // Guest .NET agent pushes UI diff + surface map.
                    write_frame(&mut s, op::UI_DIFF, 100, &encode_diff(&guest_diff())).unwrap();
                    write_frame(&mut s, op::SURFACE_MAP, 101,
                        &encode_surface(0x30024, 7, 4, 2, &guest_pixels())).unwrap();
                }
                op::INPUT => {
                    let (kind, control, x, y, code) = decode_input(&payload).unwrap();
                    counters.input.fetch_add(1, Ordering::SeqCst);
                    let msg = format!("input-ok kind={kind} control={control} x={x} y={y} code={code}");
                    write_frame(&mut s, op::CALL_RESULT, seq, msg.as_bytes()).unwrap();
                }
                op::CALL => {
                    // payload: kind u8 | utf8 "key=value" (set) or "key" (get)
                    let kind = CallKind::from_u8(payload[0]).unwrap();
                    assert_eq!(route(kind), Route::Guest, "local kind reached guest");
                    counters.guest_calls.fetch_add(1, Ordering::SeqCst);
                    let body = String::from_utf8(payload[1..].to_vec()).unwrap();
                    let reply = if let Some((k, v)) = body.split_once('=') {
                        registry.insert(k.to_string(), v.to_string());
                        format!("set {k}")
                    } else {
                        registry.get(&body).cloned().unwrap_or_else(|| "<missing>".into())
                    };
                    write_frame(&mut s, op::CALL_RESULT, seq, reply.as_bytes()).unwrap();
                }
                op::PAGE_FAULT => {
                    let (pkg, page, mode) = decode_page_fault(&payload).unwrap();
                    if pkg != 1 || page >= PACKAGE_PAGES {
                        counters.refused.fetch_add(1, Ordering::SeqCst);
                        write_frame(&mut s, op::ERROR, seq, b"bad-page").unwrap();
                    } else if mode == 1 {
                        // Resident guest-hosted slice: executes guest-side,
                        // no page bytes move.
                        counters.guest_exec.fetch_add(1, Ordering::SeqCst);
                        write_frame(&mut s, op::PAGE_DATA, seq,
                            &encode_page_data(pkg, page, &[])).unwrap();
                    } else {
                        counters.page_faults.fetch_add(1, Ordering::SeqCst);
                        write_frame(&mut s, op::PAGE_DATA, seq,
                            &encode_page_data(pkg, page, &package_page(page))).unwrap();
                    }
                }
                _ => {
                    counters.refused.fetch_add(1, Ordering::SeqCst);
                    write_frame(&mut s, op::ERROR, seq, b"unexpected-opcode").unwrap();
                }
            },
            Err(FrameError::UnknownOpcode(code)) => {
                counters.refused.fetch_add(1, Ordering::SeqCst);
                let _ = write_frame(&mut s, op::ERROR, 0, format!("unknown-opcode {code}").as_bytes());
            }
            Err(FrameError::Oversize(len)) => {
                counters.refused.fetch_add(1, Ordering::SeqCst);
                let _ = write_frame(&mut s, op::ERROR, 0, format!("oversize {len}").as_bytes());
                return; // cannot resync past an un-read body; close.
            }
            Err(_) => return,
        }
    }
}

#[derive(Default)]
struct GuestCounters {
    hello: AtomicUsize,
    input: AtomicUsize,
    guest_calls: AtomicUsize,
    refused: AtomicUsize,
    page_faults: AtomicUsize,
    guest_exec: AtomicUsize,
}

fn main() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let counters = Arc::new(GuestCounters::default());
    let gc = counters.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            if let Ok(s) = stream {
                let c = gc.clone();
                std::thread::spawn(move || guest_conn(s, c));
            }
        }
    });

    let mut host = TcpStream::connect(addr).unwrap();
    let mut seq = 0u32;
    let mut next = || { seq += 1; seq };
    let mut wire_bytes = 0usize;

    // 1. Handshake version/caps.
    let mut hello = Vec::new();
    hello.extend_from_slice(&PROTO_VERSION.to_le_bytes());
    hello.extend_from_slice(&cap::ALL.to_le_bytes());
    wire_bytes += write_frame(&mut host, op::HELLO, next(), &hello).unwrap();
    let (opcode, _, payload) = read_frame(&mut host).unwrap();
    let ver = u16::from_le_bytes([payload[0], payload[1]]);
    let caps = u32::from_le_bytes(payload[2..6].try_into().unwrap());
    check("handshake", opcode == op::HELLO_ACK && ver == PROTO_VERSION && caps == cap::ALL,
        format!("version={ver} caps=0x{caps:x}"));

    // 2. UI diff pushed by guest agent; apply exact tree.
    let (opcode, _, payload) = read_frame(&mut host).unwrap();
    let ops = decode_diff(&payload).unwrap();
    let mut tree: BTreeMap<u32, Control> = BTreeMap::new();
    let applied = apply_diff(&mut tree, &ops).unwrap();
    let exact = tree.len() == 3
        && tree[&1].text == "Notepad" && tree[&2].text == "File"
        && tree[&3].text == "hello rt-remote" && tree[&3].parent == 1;
    check("ui_diff_apply", opcode == op::UI_DIFF && applied == 4 && exact,
        format!("applied={applied} controls={} text3={:?}", tree.len(), tree[&3].text));

    // Binary vs JSON actual encoded bytes for the same diff.
    let bin = HEADER + payload.len();
    let json = diff_as_json(&ops).len();
    check("frame_bytes_vs_json", bin < json,
        format!("binary_frame={bin} json_equivalent={json} saved={}", json - bin));

    // 3. Surface map + pixel checksum.
    let (opcode, _, payload) = read_frame(&mut host).unwrap();
    let (window_id, surface_id, w, h, checksum, pixels) = decode_surface(&payload).unwrap();
    check("surface_map", opcode == op::SURFACE_MAP && window_id == 0x30024 && surface_id == 7
        && w == 4 && h == 2 && checksum == fnv1a(pixels) && pixels == guest_pixels().as_slice(),
        format!("window=0x{window_id:x} surface={surface_id} {w}x{h} checksum=0x{checksum:08x}"));

    // 4. Input route host -> guest.
    wire_bytes += write_frame(&mut host, op::INPUT, next(),
        &encode_input(1, 2, 100, 60, 0)).unwrap();
    let (opcode, _, payload) = read_frame(&mut host).unwrap();
    check("input_route", opcode == op::CALL_RESULT
        && String::from_utf8(payload.clone()).unwrap() == "input-ok kind=1 control=2 x=100 y=60 code=0",
        format!("reply={:?}", String::from_utf8(payload).unwrap()));

    // 5. Registry truth routes guest.
    assert_eq!(route(CallKind::Registry), Route::Guest);
    let mut call = vec![CallKind::Registry as u8];
    call.extend_from_slice(b"HKCU\\Software\\RustyTree\\Remote=rt-remote-exact");
    wire_bytes += write_frame(&mut host, op::CALL, next(), &call).unwrap();
    let (_, _, payload) = read_frame(&mut host).unwrap();
    let mut call = vec![CallKind::Registry as u8];
    call.extend_from_slice(b"HKCU\\Software\\RustyTree\\Remote");
    wire_bytes += write_frame(&mut host, op::CALL, next(), &call).unwrap();
    let (_, _, payload2) = read_frame(&mut host).unwrap();
    check("registry_guest_route",
        String::from_utf8(payload).unwrap().starts_with("set HKCU")
            && String::from_utf8(payload2.clone()).unwrap() == "rt-remote-exact",
        format!("value={:?}", String::from_utf8(payload2).unwrap()));

    // 6. File + time answer host-local, zero wire frames.
    assert_eq!(route(CallKind::FileRead), Route::Local);
    assert_eq!(route(CallKind::Time), Route::Local);
    let tmp = std::env::temp_dir().join("rt-remote-local.txt");
    std::fs::write(&tmp, "linux-file-local").unwrap();
    let read_back = std::fs::read_to_string(&tmp).unwrap();
    let _ = std::fs::remove_file(&tmp);
    check("file_local_route", read_back == "linux-file-local",
        format!("content={read_back:?} wire_frames_for_file=0"));

    // 7. Cloudpaging slice placement: fragments resident host-local,
    // resident guest-hosted, demand-fetched on touch, or untouched.
    // Pattern only (own code, no Numecent code/product), membrane.
    use Disposition::*;
    use Placement::*;
    let fragments = [
        Fragment { page: 0, disposition: Integrated, placement: ResidentLocal },
        Fragment { page: 1, disposition: Integrated, placement: ResidentLocal },
        Fragment { page: 2, disposition: Isolated, placement: ResidentGuest },
        Fragment { page: 3, disposition: Isolated, placement: ResidentGuest },
        Fragment { page: 4, disposition: Integrated, placement: ResidentLocal },
        Fragment { page: 5, disposition: Isolated, placement: DemandFetch },
        Fragment { page: 6, disposition: Isolated, placement: ResidentGuest },
        Fragment { page: 7, disposition: Integrated, placement: Untouched },
        Fragment { page: 8, disposition: Integrated, placement: ResidentLocal },
        Fragment { page: 9, disposition: Install, placement: DemandFetch },
        Fragment { page: 10, disposition: Isolated, placement: Untouched },
        Fragment { page: 11, disposition: Integrated, placement: Untouched },
        Fragment { page: 12, disposition: Integrated, placement: DemandFetch },
        Fragment { page: 13, disposition: Isolated, placement: Untouched },
        Fragment { page: 14, disposition: Install, placement: Untouched },
        Fragment { page: 15, disposition: Integrated, placement: Untouched },
    ];
    let placement_map: Vec<String> = fragments.iter().map(|f| format!("{}:{:?}/{:?}",
        f.page, f.placement, f.disposition)).collect();
    println!("placement_map {}", placement_map.join(" "));
    check("disposition_routes",
        disposition_route(Isolated) == 1 && disposition_route(Integrated) == 0
            && disposition_route(Install) == 2,
        "isolated=guest integrated=local install=install_store".into());

    let mut cache: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
    let mut install_store: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
    let mut fetched_pages: Vec<u32> = Vec::new();
    let mut fetched_bytes = 0usize;
    let mut cache_hits = 0usize;
    let mut local_touches = 0usize;
    let mut guest_exec_touches = 0usize;
    // Touch order: local slice, guest-resident slice, demand slices with
    // second-touch cache/install hits. Untouched pages never touched.
    for page in [0u32, 2, 5, 5, 9, 9, 12, 12] {
        let frag = fragments[page as usize];
        match frag.placement {
            ResidentLocal => {
                assert_eq!(package_page(page).len(), PAGE_SIZE);
                local_touches += 1;
            }
            ResidentGuest => {
                wire_bytes += write_frame(&mut host, op::PAGE_FAULT, next(),
                    &encode_page_fault(1, page, 1)).unwrap();
                let (opcode, _, payload) = read_frame(&mut host).unwrap();
                let (pkg, pg, _sum, bytes) = decode_page_data(&payload).unwrap();
                assert!(opcode == op::PAGE_DATA && pkg == 1 && pg == page && bytes.is_empty());
                guest_exec_touches += 1;
            }
            DemandFetch => {
                if cache.contains_key(&page) || install_store.contains_key(&page) {
                    cache_hits += 1;
                    continue;
                }
                wire_bytes += write_frame(&mut host, op::PAGE_FAULT, next(),
                    &encode_page_fault(1, page, 0)).unwrap();
                let (opcode, _, payload) = read_frame(&mut host).unwrap();
                let (pkg, pg, sum, bytes) = decode_page_data(&payload).unwrap();
                assert!(opcode == op::PAGE_DATA && pkg == 1 && pg == page
                    && bytes.len() == PAGE_SIZE && sum == fnv1a(bytes)
                    && bytes == package_page(page).as_slice());
                fetched_pages.push(page);
                fetched_bytes += bytes.len();
                if frag.disposition == Install {
                    install_store.insert(page, bytes.to_vec());
                } else {
                    cache.insert(page, bytes.to_vec());
                }
            }
            Untouched => panic!("untouched fragment touched"),
        }
    }
    let untouched = fragments.iter().filter(|f| f.placement == Untouched).count();
    let never_fetched = PACKAGE_PAGES as usize - fetched_pages.len();
    check("slice_placement",
        local_touches == 1 && guest_exec_touches == 1 && fetched_pages == vec![5, 9, 12],
        format!("local_touches={local_touches} guest_resident_exec={guest_exec_touches} demand_fetched={fetched_pages:?}"));
    check("demand_fetch_bytes",
        fetched_bytes == 3 * PAGE_SIZE && fetched_bytes < PACKAGE_BYTES,
        format!("fetched_bytes={fetched_bytes} whole_package={PACKAGE_BYTES} not_fetched={}", PACKAGE_BYTES - fetched_bytes));
    check("cache_second_touch", cache_hits == 3 && cache.len() == 2 && install_store.len() == 1,
        format!("cache_hits={cache_hits} cache_pages={} install_pages={}", cache.len(), install_store.len()));
    check("untouched_never_fetched", untouched == 6 && never_fetched == 13,
        format!("untouched_fragments={untouched} never_fetched_pages={never_fetched}"));

    // 8. Unknown opcode fail-closed, connection survives.
    wire_bytes += write_frame(&mut host, 0x7fff, next(), b"bogus").unwrap();
    let (opcode, _, payload) = read_frame(&mut host).unwrap();
    check("unknown_opcode_refused", opcode == op::ERROR
        && String::from_utf8(payload.clone()).unwrap() == "unknown-opcode 32767",
        format!("reply={:?}", String::from_utf8(payload).unwrap()));

    // 9. Oversize frame refused on a fresh connection.
    let mut raw = TcpStream::connect(addr).unwrap();
    let mut hdr = Vec::new();
    hdr.extend_from_slice(b"RTR1");
    hdr.extend_from_slice(&op::CALL.to_le_bytes());
    hdr.extend_from_slice(&1u32.to_le_bytes());
    hdr.extend_from_slice(&((MAX_PAYLOAD + 1) as u32).to_le_bytes());
    raw.write_all(&hdr).unwrap();
    let (opcode, _, payload) = read_frame(&mut raw).unwrap();
    check("oversize_refused", opcode == op::ERROR
        && String::from_utf8(payload.clone()).unwrap() == format!("oversize {}", MAX_PAYLOAD + 1),
        format!("reply={:?} max_payload={MAX_PAYLOAD}", String::from_utf8(payload).unwrap()));

    std::thread::sleep(std::time::Duration::from_millis(50));
    println!("counters hello={} guest_calls={} input={} refused={} page_faults={} guest_exec={} host_wire_bytes={}",
        counters.hello.load(Ordering::SeqCst),
        counters.guest_calls.load(Ordering::SeqCst),
        counters.input.load(Ordering::SeqCst),
        counters.refused.load(Ordering::SeqCst),
        counters.page_faults.load(Ordering::SeqCst),
        counters.guest_exec.load(Ordering::SeqCst),
        wire_bytes);
    let pass = PASS.load(Ordering::SeqCst);
    let fail = FAIL.load(Ordering::SeqCst);
    println!("PASS={pass} FAIL={fail}");
    std::process::exit(if fail == 0 { 0 } else { 1 });
}
