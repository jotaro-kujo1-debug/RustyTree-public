use rt_vmci_seat::{parse_gpu_adapter, parse_surface_list, DxgFenceRequest, GpuPacket, InputEvent, SeatClient, GPU_CAPS_ALL, GPU_VERSION, SVC_GPU_QUERY_ADAPTER, SVC_REG_QUERY, SVC_SEAT_PING, SVC_CREATE_PROCESS, SVC_SURFACE_LIST, SVC_WINDOW_LIST, REG_ENUM_SUBKEYS, REG_ENUM_VALUES, REG_SZ};
use std::net::TcpListener;
use std::time::Duration;

/// Per-service proof ledger. "SEAT PROVEN" is printed only when
/// every required service recorded a pass; any failure (error,
/// malformed reply, or sane-value check) makes the run PARTIAL
/// with the failed names listed and a nonzero exit. Opt-in
/// --input-move / --spawn are not part of the ledger.
#[derive(Default)]
struct Proof {
    results: Vec<(&'static str, bool)>,
}

impl Proof {
    fn record(&mut self, name: &'static str, ok: bool) {
        println!("proof {name}: {}", if ok { "PASS" } else { "FAIL" });
        self.results.push((name, ok));
    }
    fn passed(&self) -> usize {
        self.results.iter().filter(|(_, ok)| *ok).count()
    }
    fn failed(&self) -> Vec<&'static str> {
        self.results.iter().filter(|(_, ok)| !*ok).map(|(n, _)| *n).collect()
    }
    fn all_passed(&self) -> bool {
        !self.results.is_empty() && self.failed().is_empty()
    }
}

fn main() {
    let addr = std::env::args().nth(1).unwrap_or_else(|| "192.168.75.1:27351".into());
    let listener = TcpListener::bind(&addr).expect("bind");
    println!("listening TCP {addr}, waiting guest...");
    let (stream, peer) = listener.accept().expect("accept");
    println!("guest connected {peer}");
    let mut client = SeatClient::connect_tcp_stream(stream, Duration::from_secs(10)).expect("client");
    let mut proof = Proof::default();
    // Fresh event name per run so the signal transition is real
    // even against a long-lived answerer (manual-reset events
    // stay signaled once set).
    let event_name = format!("RustyTreeSeatProof{}", std::process::id());

    match client.call(SVC_SEAT_PING, b"rustytree") {
        Ok(echo) => {
            println!("ping echo: {}", String::from_utf8_lossy(&echo));
            proof.record("ping", echo == b"rustytree");
        }
        Err(e) => {
            println!("ping note: {e:?}");
            proof.record("ping", false);
        }
    }
    match client.call(SVC_REG_QUERY, br"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\CurrentBuild") {
        Ok(build) => {
            println!("guest CurrentBuild: {}", String::from_utf8_lossy(&build));
            proof.record("registry-query",
                !build.is_empty() && build.iter().all(|b| b.is_ascii_digit()));
        }
        Err(e) => {
            println!("registry note: {e:?}");
            proof.record("registry-query", false);
        }
    }
    match client.call(SVC_WINDOW_LIST, b"") {
        Ok(w) => {
            println!("windows:\n{}", String::from_utf8_lossy(&w));
            proof.record("window-list",
                String::from_utf8_lossy(&w).lines().any(|l| l.contains('\t')));
        }
        Err(e) => {
            println!("window-list note: {e:?}");
            proof.record("window-list", false);
        }
    }
    let mut first_hwnd: Option<u64> = None;
    match client.call(SVC_SURFACE_LIST, b"") {
        Ok(data) => match parse_surface_list(&data) {
            Some(surfaces) => {
                println!("surfaces: {}", surfaces.len());
                first_hwnd = surfaces.first().map(|s| s.hwnd);
                for s in &surfaces {
                    println!("surface hwnd={} pid={} {}x{}+{}+{} {} shm={} {}",
                        s.hwnd, s.pid, s.w, s.h, s.x, s.y, s.format, s.shm_id, s.title);
                }
                proof.record("surface-list", !surfaces.is_empty());
            }
            None => {
                println!("surface-list note: malformed {} bytes", data.len());
                proof.record("surface-list", false);
            }
        },
        Err(e) => {
            println!("surface-list note: {e:?}");
            proof.record("surface-list", false);
        }
    }
    match client.reg_set_sz(r"HKCU\Software\RustyTree\SeatProof", "seat-set")
        .and_then(|()| client.call(SVC_REG_QUERY, br"HKCU\Software\RustyTree\SeatProof"))
    {
        Ok(v) => {
            println!("reg set HKCU\\Software\\RustyTree\\SeatProof = {}",
                       String::from_utf8_lossy(&v));
            proof.record("reg-set", v == b"seat-set");
        }
        Err(e) => {
            println!("reg set note: {e:?}");
            proof.record("reg-set", false);
        }
    }
    // Service 80 reg-enum: the SeatProof value just set must
    // appear when enumerating values of its parent key, and
    // subkey enumeration of the same key must answer. This is
    // the recursive-capture primitive UE-V needs. Membrane
    // until this ledger passes against the real PC guest.
    match client.reg_enum_all(REG_ENUM_VALUES, r"HKCU\Software\RustyTree")
        .and_then(|vals| client.reg_enum_all(REG_ENUM_SUBKEYS, r"HKCU\Software\RustyTree")
            .map(|subs| (vals, subs)))
    {
        Ok((vals, subs)) => {
            let proof_val = vals.iter().find(|e| e.name == "SeatProof");
            println!("reg enum HKCU\\Software\\RustyTree: {} values {} subkeys SeatProof={:?}",
                vals.len(), subs.len(),
                proof_val.map(|e| String::from_utf8_lossy(&e.data).into_owned()));
            proof.record("reg-enum",
                proof_val.map(|e| e.value_type == REG_SZ
                    && e.data.starts_with(b"seat-set")).unwrap_or(false));
        }
        Err(e) => {
            println!("reg enum note: {e:?}");
            proof.record("reg-enum", false);
        }
    }
    match client.event_wait_check(&event_name) {
        Ok(before) => {
            match client.event_signal(&event_name)
                .and_then(|()| client.event_wait_check(&event_name))
            {
                Ok(after) => {
                    println!(
                        "event {event_name}: before={} signaled after={}",
                        if before { "signaled" } else { "not-yet" },
                        after
                    );
                    proof.record("event", !before && after);
                }
                Err(e) => {
                    println!("event note: {e:?}");
                    proof.record("event", false);
                }
            }
        }
        Err(e) => {
            println!("event note: {e:?}");
            proof.record("event", false);
        }
    }
    match client.call(SVC_GPU_QUERY_ADAPTER, &GPU_VERSION.to_le_bytes()) {
        Ok(data) => match parse_gpu_adapter(&data) {
            Some(a) => {
                println!("gpu adapter: {} vendor={:#06x} device={:#06x} vram={}MB wddm={}.{} driver={} flags={:#x}",
                    a.name, a.vendor, a.device, a.vram_mb, a.wddm.0, a.wddm.1, a.driver, a.flags);
                proof.record("gpu-adapter",
                    a.vendor == 0x10DE && !a.name.is_empty() && a.vram_mb > 0);
            }
            None => {
                println!("gpu adapter note: bad adapter struct {} bytes", data.len());
                proof.record("gpu-adapter", false);
            }
        },
        Err(e) => {
            println!("gpu adapter note: {e:?}");
            proof.record("gpu-adapter", false);
        }
    }
    // Service 76: host avgpu identity + caps. Pass requires the
    // real card identity and honest caps accounting (known and
    // unknown masks together cover the request; unknown caps
    // are zero, enforced by the parser).
    match client.gpu_adapter_caps(GPU_CAPS_ALL) {
        Ok(c) => {
            println!("gpu adapter caps: {} vendor={:#06x} device={:#06x} vram={}MB caps_known={:#x} caps_unknown={:#x} d3d_fl={:#x} vulkan={:#x}",
                c.name, c.vendor, c.device, c.vram_mb,
                c.caps_known_mask, c.caps_unknown_mask,
                c.d3d_feature_level, c.vulkan_api_version);
            proof.record("gpu-adapter-caps",
                c.vendor == 0x10DE && c.device == 0x1C02
                    && c.vram_mb == 3072 && !c.name.is_empty()
                    && (c.caps_known_mask | c.caps_unknown_mask) == GPU_CAPS_ALL);
        }
        Err(e) => {
            println!("gpu adapter caps note: {e:?}");
            proof.record("gpu-adapter-caps", false);
        }
    }
    // Service 77: command packets validated, execution honest.
    // Pass = NOP+CLEAR+DRAW validated, checksum echoed, and
    // executed=3 flagged dummy-executed (Winlator-style
    // software GPU, no host Vulkan executor wired yet) --
    // never a claim of real GTX/Vulkan completion.
    match client.gpu_submit(1, std::process::id(), &[
        GpuPacket::nop(),
        GpuPacket::clear(0xFF00_0000, 1000, 0),
        GpuPacket::draw(3, 1, 0, 0, 4),
    ]) {
        Ok(r) => {
            println!("gpu submit: validated={} executed={} dummy_executed={} bytes={} checksum={:#010x}",
                r.validated_packets, r.executed_packets,
                r.dummy_executed(), r.packet_bytes, r.checksum);
            proof.record("gpu-submit",
                r.validated_packets == 3 && r.executed_packets == 3
                    && r.dummy_executed() && r.executed()
                    && !r.executor_unavailable());
        }
        Err(e) => {
            println!("gpu submit note: {e:?}");
            proof.record("gpu-submit", false);
        }
    }
    // Service 78: present the dummy-executor frame. Pass =
    // 64x64 BGRA8 frame recorded in dummy state, flagged
    // dummy-presented -- never a claim of a real
    // Wayland/Vulkan present. Checksum is the dummy
    // framebuffer FNV-1a32 after the submit above
    // (CLEAR black + DRAW 3 pattern).
    match client.gpu_present(std::process::id(), 64, 64, 0xb7c9_03a8) {
        Ok(r) => {
            println!("gpu present: frame={} {}x{} presented_count={} dummy_presented={} checksum={:#010x}",
                r.frame_id, r.width, r.height, r.presented_count,
                r.dummy_presented(), r.checksum);
            proof.record("gpu-present",
                r.width == 64 && r.height == 64
                    && r.presented_count >= 1
                    && r.presented() && r.dummy_presented()
                    && !r.presenter_unavailable());
        }
        Err(e) => {
            println!("gpu present note: {e:?}");
            proof.record("gpu-present", false);
        }
    }
    // Service 79 fence: wait-check unsignaled, signal, wait-check signaled.
    {
        let fid = std::process::id();
        let r = client.dxg_fence(2, fid, 7)
            .and_then(|a| client.dxg_fence(1, fid, 7).map(|b| (a, b)))
            .and_then(|(a, b)| client.dxg_fence(2, fid, 7).map(|c| (a, b, c)));
        match r {
            Ok((a, b, c)) => {
                println!("dxg fence: before_signaled={} signal_completed={} after_signaled={} ntsync_shape={}", a.signaled(), b.completed, c.signaled(), c.ntsync_shape());
                proof.record("dxg-fence", !a.signaled() && b.completed == 7 && c.signaled() && c.ntsync_shape());
            }
            Err(e) => { println!("dxg fence note: {e:?}"); proof.record("dxg-fence", false); }
        }
        let _ = DxgFenceRequest { op: 1, fence_id: fid, value: 7 };
    }
    match client.file_write(r"C:\Users\Public\RustyTreeSeatProof.txt", 0, b"hello-seat!", true)
        .and_then(|n| client.file_stat(r"C:\Users\Public\RustyTreeSeatProof.txt").map(|st| (n, st)))
        .and_then(|(n, st)| client.file_read(r"C:\Users\Public\RustyTreeSeatProof.txt", 6, 60000)
            .map(|chunk| (n, st, chunk)))
    {
        Ok((n, st, chunk)) => {
            println!(
                "file symbiosis: wrote {n} stat size={} read[6..]={:?}",
                st.size, String::from_utf8_lossy(&chunk));
            proof.record("file-write-read",
                n == 11 && st.size == 11 && !st.is_dir && chunk == b"seat!");
        }
        Err(e) => {
            println!("file note: {e:?}");
            proof.record("file-write-read", false);
        }
    }
    match client.file_list(r"C:\Users\Public") {
        Ok(entries) => {
            println!("file list C:\\Users\\Public: {} entries", entries.len());
            proof.record("file-list",
                entries.iter().any(|e| e.name == "RustyTreeSeatProof.txt"));
        }
        Err(e) => {
            println!("file list note: {e:?}");
            proof.record("file-list", false);
        }
    }
    match client.doorbell(0, Some(&event_name)) {
        Ok(d) => {
            println!("doorbell seq={} changed={} baseline={} windows={} hash={:#010x} event_signaled={}",
                d.seq, d.changed(), d.baseline(), d.window_count, d.hash, d.event_signaled());
            match client.doorbell(d.seq, Some(&event_name)) {
                Ok(d2) => {
                    println!("doorbell repoll seq={} changed={} windows={}",
                        d2.seq, d2.changed(), d2.window_count);
                    proof.record("doorbell",
                        d.window_count > 0 && d.event_signaled()
                            && d2.seq >= d.seq && d2.event_signaled());
                }
                Err(e) => {
                    println!("doorbell repoll note: {e:?}");
                    proof.record("doorbell", false);
                }
            }
        }
        Err(e) => {
            println!("doorbell note: {e:?}");
            proof.record("doorbell", false);
        }
    }
    // State 75 query only: non-destructive, first real window.
    // No first hwnd = nothing to query = FAIL, never skipped.
    match first_hwnd {
        Some(hwnd) => match client.query_window_state(hwnd) {
            Ok(s) => {
                println!("window state hwnd={} pid={} flags={:#x} visible={} minimized={} maximized={} foreground={} rect={}x{}+{}+{}",
                    s.hwnd, s.pid, s.flags, s.visible(), s.minimized(),
                    s.maximized(), s.foreground(), s.w, s.h, s.x, s.y);
                proof.record("window-state",
                    s.hwnd == hwnd && s.pid != 0 && s.w > 0 && s.h > 0);
            }
            Err(e) => {
                println!("window state note: {e:?}");
                proof.record("window-state", false);
            }
        },
        None => {
            println!("window state note: no first hwnd from surface-list");
            proof.record("window-state", false);
        }
    }
    let args: Vec<String> = std::env::args().collect();
    // Opt-in only: never inject input unless explicitly asked.
    if let Some(i) = args.iter().position(|a| a == "--input-move") {
        let x: i32 = args.get(i + 1).and_then(|v| v.parse().ok()).expect("--input-move X Y");
        let y: i32 = args.get(i + 2).and_then(|v| v.parse().ok()).expect("--input-move X Y");
        match client.input(&InputEvent::mouse_move(0, x, y)) {
            Ok(n) => println!("input mouse-move {x},{y} injected={n}"),
            Err(e) => println!("input note: {e:?}"),
        }
    }
    if let Some(i) = args.iter().position(|a| a == "--spawn") {
        let cmd = args[i+1..].join(" ");
        let pid = client.call(SVC_CREATE_PROCESS, cmd.as_bytes()).expect("spawn");
        println!("spawned pid: {}", String::from_utf8_lossy(&pid));
        std::thread::sleep(Duration::from_millis(800));
        let w = client.call(SVC_WINDOW_LIST, b"").expect("windows after spawn");
        println!("windows after spawn:\n{}", String::from_utf8_lossy(&w));
    }
    println!("seat proof: {}/{} passed", proof.passed(), proof.results.len());
    if proof.all_passed() {
        println!("SEAT PROVEN (TCP NAT)");
    } else {
        println!("SEAT PARTIAL (TCP NAT) failed: {}", proof.failed().join(", "));
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::Proof;

    #[test]
    fn all_pass_is_proven() {
        let mut p = Proof::default();
        p.record("ping", true);
        p.record("doorbell", true);
        assert!(p.all_passed());
        assert_eq!(p.passed(), 2);
        assert!(p.failed().is_empty());
    }

    #[test]
    fn any_fail_is_partial_with_names() {
        let mut p = Proof::default();
        p.record("ping", true);
        p.record("gpu-adapter", false);
        p.record("window-state", false);
        assert!(!p.all_passed());
        assert_eq!(p.passed(), 1);
        assert_eq!(p.failed(), vec!["gpu-adapter", "window-state"]);
    }

    #[test]
    fn empty_ledger_is_not_proven() {
        assert!(!Proof::default().all_passed());
    }
}
