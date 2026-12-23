//! lx-bench: latency/throughput numbers for every lx-direct ring
//! service, measured through the real ring against the real seat
//! (security gate + norn cache + NK registry/object brain + window
//! / file / GPU services). No mock dispatch.
//!
//! Honest scope, membrane: both ends are host threads in this
//! container, hot spin path. That is the seat-side cost only. The
//! guest crossing (ivshmem BAR + driver poll/MSI) is unmeasured
//! until the PC guest load; do not quote these as guest numbers.
//! Single client: the ring contract is SPSC, so throughput here is
//! sequential round trips per second, not parallel clients.
//!
//! Usage: lx-bench [iterations-per-service]
//!   RT_BENCH_N env also works. Default 20000, warmup 1000.
//! Exit 0 + "BENCH PASS" only if every correctness check held
//! during the timed runs (statuses and sampled payloads).

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::{Duration, Instant};

use lx_direct::{
    call, reverse_call, serve, serve_reverse, SeatState, Shm, DATA_MAX, REV_NT_QUERY_VERSION,
    STATUS_NOT_FOUND, STATUS_NOT_IMPLEMENTED, STATUS_OK, SVC_EVENT_SIGNAL, SVC_EVENT_WAIT_CHECK,
    SVC_FILE_CLOSE, SVC_FILE_OPEN, SVC_FILE_READ, SVC_FILE_WRITE, SVC_GPU_GET_CAPSETS,
    SVC_GPU_QUERY_ADAPTER, SVC_REG_QUERY, SVC_REG_SET, SVC_WIN_GET_MESSAGE, SVC_WIN_POST,
    SVC_WIN_REGISTER_CLASS, SVC_WIN_CREATE,
};

const TIMEOUT: Duration = Duration::from_secs(5);

struct Row {
    name: &'static str,
    note: &'static str,
    calls_per_op: u32,
    bytes_per_op: usize,
    samples_ns: Vec<u64>,
    wall: Duration,
}

impl Row {
    fn report(&self) {
        let mut s = self.samples_ns.clone();
        s.sort_unstable();
        let n = s.len();
        let pct = |p: f64| s[((n as f64 * p) as usize).min(n - 1)];
        let mean = s.iter().sum::<u64>() as f64 / n as f64;
        let ops = n as f64 / self.wall.as_secs_f64();
        let mbps = if self.bytes_per_op > 0 {
            format!("{:.1}", ops * self.bytes_per_op as f64 / 1e6)
        } else {
            "-".to_string()
        };
        println!(
            "| {} | {} | {} | {:.0} | {} | {} | {} | {:.0} | {} |",
            self.name,
            self.calls_per_op,
            pct(0.50),
            mean,
            pct(0.95),
            pct(0.99),
            s[n - 1],
            ops,
            mbps,
        );
        println!(
            "BENCH {} p50_ns={} mean_ns={:.0} p95_ns={} p99_ns={} max_ns={} ops_per_sec={:.0} note={}",
            self.name,
            pct(0.50),
            mean,
            pct(0.95),
            pct(0.99),
            s[n - 1],
            ops,
            self.note
        );
    }
}

struct Harness {
    checks: u32,
    fails: u32,
}

impl Harness {
    fn check(&mut self, ok: bool, what: &str) {
        self.checks += 1;
        if !ok {
            self.fails += 1;
            println!("FAIL {what}");
        }
    }

    /// Time `op` for warmup + n iterations. `op` returns true when
    /// the reply was exactly as expected; every iteration checked,
    /// so a fast-but-wrong path cannot produce a clean table.
    fn bench<F: FnMut() -> bool>(
        &mut self,
        name: &'static str,
        note: &'static str,
        calls_per_op: u32,
        bytes_per_op: usize,
        warmup: usize,
        n: usize,
        mut op: F,
    ) -> Row {
        for _ in 0..warmup {
            if !op() {
                self.check(false, &format!("{name} warmup reply"));
                break;
            }
        }
        let mut samples = Vec::with_capacity(n);
        let wall_start = Instant::now();
        let mut bad = 0u32;
        for _ in 0..n {
            let t = Instant::now();
            let ok = op();
            samples.push(t.elapsed().as_nanos() as u64);
            if !ok {
                bad += 1;
            }
        }
        let wall = wall_start.elapsed();
        self.check(bad == 0, &format!("{name} {bad}/{n} bad replies"));
        Row {
            name,
            note,
            calls_per_op,
            bytes_per_op,
            samples_ns: samples,
            wall,
        }
    }
}

fn utf16_bytes(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect()
}

fn main() {
    let n: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .or_else(|| std::env::var("RT_BENCH_N").ok().and_then(|a| a.parse().ok()))
        .unwrap_or(20_000);
    let warmup = 1_000usize.min(n);
    let pid = std::process::id();
    let shm_path = format!("/tmp/lx-bench-{pid}.shm");
    let profile = std::env::temp_dir()
        .join(format!("lx-bench-{pid}"))
        .join("root/users/mikal");
    let _ = std::fs::remove_dir_all(profile.parent().unwrap().parent().unwrap());

    // Real seat thread on the real ring, file service configured
    // against a temp one-root profile. serve(0) = forever; the
    // process exit ends it.
    let seat_shm = Shm::create(&shm_path).expect("create ring");
    let state = SeatState::default()
        .with_profile(profile.clone())
        .expect("profile");
    std::thread::spawn(move || {
        let mut state = state;
        serve(&seat_shm, &mut state, 0)
    });
    let client = Shm::open(&shm_path, TIMEOUT).expect("open ring");
    // Reverse channel: stub thread answers, second mapping asks.
    let stub_shm = Shm::open(&shm_path, TIMEOUT).expect("open ring stub");
    std::thread::spawn(move || serve_reverse(&stub_shm, 0));
    let asker = Shm::open(&shm_path, TIMEOUT).expect("open ring asker");

    let mut h = Harness { checks: 0, fails: 0 };
    let c = |svc: u32, data: &[u8]| call(&client, svc, data, TIMEOUT);

    // Seed state every bench depends on.
    let (st, _) = c(SVC_REG_SET, b"BenchKey\0RustyTree").unwrap();
    h.check(st == STATUS_OK, "seed reg-set");
    let (st, _) = c(SVC_EVENT_SIGNAL, b"BenchEvent").unwrap();
    h.check(st == STATUS_OK, "seed event-signal");
    let mut reg = vec![0u8; 24];
    reg.extend_from_slice(&utf16_bytes("BenchClass"));
    let (st, v) = c(SVC_WIN_REGISTER_CLASS, &reg).unwrap();
    h.check(st == STATUS_OK && v.len() >= 2, "seed register-class");
    let atom = u16::from_le_bytes(v[..2].try_into().unwrap());
    let mut create = vec![0u8; 52];
    create[8..16].copy_from_slice(&7u64.to_le_bytes()); // tid (pid at 0)
    create[16..18].copy_from_slice(&atom.to_le_bytes());
    create.extend_from_slice(&utf16_bytes("BenchWindow"));
    let (st, v) = c(SVC_WIN_CREATE, &create).unwrap();
    h.check(st == STATUS_OK && v.len() >= 8, "seed window-create");
    let hwnd = u64::from_le_bytes(v[..8].try_into().unwrap());
    // Drain WM_CREATE so post/get pairs start from an empty queue.
    let mut get = vec![0u8; 16];
    get[..8].copy_from_slice(&7u64.to_le_bytes());
    get[8] = 1;
    let _ = c(SVC_WIN_GET_MESSAGE, &get).unwrap();

    // File fixture: one read-write handle (mode 3 | SHARE_ALL
    // 0x1c; exclusive NT sharing would deny a second open),
    // 228-byte write = ring max chunk.
    let mut open_w = vec![0x1fu8];
    open_w.extend_from_slice(br"C:\users\mikal\Documents\bench.bin");
    let (st, v) = c(SVC_FILE_OPEN, &open_w).unwrap();
    h.check(st == STATUS_OK, "seed file-open write");
    let whandle = u32::from_le_bytes(v[..4].try_into().unwrap());
    let payload = vec![0xA5u8; DATA_MAX - 12];
    let mut write_req = Vec::new();
    write_req.extend_from_slice(&whandle.to_le_bytes());
    write_req.extend_from_slice(&0u64.to_le_bytes());
    write_req.extend_from_slice(&payload);
    let (st, _) = c(SVC_FILE_WRITE, &write_req).unwrap();
    h.check(st == STATUS_OK, "seed file-write");
    let rhandle = whandle;
    let mut read_req = Vec::new();
    read_req.extend_from_slice(&rhandle.to_le_bytes());
    read_req.extend_from_slice(&0u64.to_le_bytes());
    read_req.extend_from_slice(&200u16.to_le_bytes());

    println!("# lx-direct ring bench: n={n} warmup={warmup} per service, single client (SPSC), host threads both ends, membrane");
    println!("| service | calls/op | p50 ns | mean ns | p95 ns | p99 ns | max ns | ops/sec | MB/sec |");
    println!("|---|---|---|---|---|---|---|---|---|");
    let mut rows: Vec<Row> = Vec::new();

    rows.push(h.bench("reg-query-hot", "norn-provisional-after-promotion", 1, 0, warmup, n, || {
        matches!(c(SVC_REG_QUERY, b"BenchKey"), Ok((STATUS_OK, v)) if v == b"RustyTree")
    }));
    rows.push(h.bench("reg-query-miss", "seat-truth-not-found", 1, 0, warmup, n, || {
        matches!(c(SVC_REG_QUERY, b"NoSuchKey"), Ok((STATUS_NOT_FOUND, _)))
    }));
    rows.push(h.bench("reg-set", "mutation-invalidates-norn", 1, 0, warmup, n, || {
        matches!(c(SVC_REG_SET, b"BenchKey\0RustyTree"), Ok((STATUS_OK, _)))
    }));
    rows.push(h.bench("event-wait-signaled", "nk-object-lookup", 1, 0, warmup, n, || {
        matches!(c(SVC_EVENT_WAIT_CHECK, b"BenchEvent"), Ok((STATUS_OK, _)))
    }));
    rows.push(h.bench("event-signal-idempotent", "already-signaled", 1, 0, warmup, n, || {
        matches!(c(SVC_EVENT_SIGNAL, b"BenchEvent"), Ok((STATUS_OK, _)))
    }));
    rows.push(h.bench("gpu-query-adapter", "168B-dummy-identity", 1, 168, warmup, n, || {
        matches!(c(SVC_GPU_QUERY_ADAPTER, &1u32.to_le_bytes()), Ok((STATUS_OK, v)) if v.len() == 168)
    }));
    rows.push(h.bench("gpu-get-capsets", "capset-list", 1, 0, warmup, n, || {
        matches!(c(SVC_GPU_GET_CAPSETS, &1u32.to_le_bytes()), Ok((STATUS_OK, v)) if !v.is_empty())
    }));
    // Post+get pair: queue cap is 64, so post alone cannot loop.
    let mut post = vec![0u8; 48]; // WinMsg64 frame, MSG_SIZE
    post[..8].copy_from_slice(&hwnd.to_le_bytes());
    post[8..12].copy_from_slice(&0x0400u32.to_le_bytes()); // WM_USER
    let get2 = get.clone();
    rows.push(h.bench("window-post+get", "2-calls-48B-msg", 2, 48, warmup, n, || {
        matches!(c(SVC_WIN_POST, &post), Ok((STATUS_OK, _)))
            && matches!(c(SVC_WIN_GET_MESSAGE, &get2), Ok((STATUS_OK, v)) if v.len() == 48)
    }));
    let get3 = get.clone();
    rows.push(h.bench("window-get-empty", "not-found", 1, 0, warmup, n, || {
        matches!(c(SVC_WIN_GET_MESSAGE, &get3), Ok((STATUS_NOT_FOUND, _)))
    }));
    rows.push(h.bench("file-read-200B", "ring-chunk-from-profile", 1, 200, warmup, n, || {
        matches!(c(SVC_FILE_READ, &read_req), Ok((STATUS_OK, v)) if v.len() == 200 && v.iter().all(|b| *b == 0xA5))
    }));
    rows.push(h.bench("file-write-228B", "ring-max-chunk-to-profile", 1, 228, warmup, n, || {
        matches!(c(SVC_FILE_WRITE, &write_req), Ok((STATUS_OK, _)))
    }));
    rows.push(h.bench("unknown-service", "fail-closed-not-implemented", 1, 0, warmup, n, || {
        matches!(c(9999, b"x"), Ok((STATUS_NOT_IMPLEMENTED, _)))
    }));
    rows.push(h.bench("reverse-nt-version", "seat-asks-stub-101", 1, 0, warmup, n, || {
        matches!(reverse_call(&asker, REV_NT_QUERY_VERSION, b"", TIMEOUT), Ok((STATUS_OK, v)) if v == b"10.0.19045")
    }));

    // Baselines, same n: in-process dispatch (no ring) and Unix
    // socket echo (the transport the ring replaced).
    let mut direct = SeatState::default();
    direct.dispatch(SVC_REG_SET, b"BenchKey\0RustyTree");
    for _ in 0..warmup {
        direct.dispatch(SVC_REG_QUERY, b"BenchKey");
    }
    rows.push(h.bench("baseline-dispatch-inprocess", "no-ring-no-thread", 1, 0, 0, n, || {
        let (st, v) = direct.dispatch(SVC_REG_QUERY, b"BenchKey");
        st == STATUS_OK && v == b"RustyTree"
    }));

    let sock_path = format!("/tmp/lx-bench-{pid}.sock");
    let _ = std::fs::remove_file(&sock_path);
    let listener = UnixListener::bind(&sock_path).expect("bind echo socket");
    std::thread::spawn(move || {
        if let Ok((mut s, _)) = listener.accept() {
            let mut buf = [0u8; 64];
            loop {
                match s.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(k) => {
                        if s.write_all(&buf[..k]).is_err() {
                            break;
                        }
                    }
                }
            }
        }
    });
    let mut stream = UnixStream::connect(&sock_path).expect("connect echo socket");
    let msg: &[u8; 16] = b"BenchKey\0RustyTr"; // 16 bytes
    rows.push(h.bench("baseline-unix-socket-echo-16B", "old-transport", 1, 16, warmup, n, || {
        if stream.write_all(msg).is_err() {
            return false;
        }
        let mut buf = [0u8; 16];
        stream.read_exact(&mut buf).is_ok() && &buf == msg
    }));

    for row in &rows {
        row.report();
    }

    // Cleanup fixtures through the ring itself.
    let _ = c(SVC_FILE_CLOSE, &whandle.to_le_bytes());
    let _ = std::fs::remove_file(&shm_path);
    let _ = std::fs::remove_file(&sock_path);
    let _ = std::fs::remove_dir_all(profile.parent().unwrap().parent().unwrap());

    println!("checks={} fails={}", h.checks, h.fails);
    if h.fails == 0 {
        println!("BENCH PASS");
    } else {
        println!("BENCH FAIL");
        std::process::exit(1);
    }
}
