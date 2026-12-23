//! lx-direct CLI: seat | client | ask | bench. Plain output, exit 0/1/2.

use lx_direct::*;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::{Duration, Instant};

fn usage() -> ! {
    eprintln!("usage:");
    eprintln!("  lx-direct seat <shmfile> [stop-after-N]");
    eprintln!("  lx-direct client <shmfile> reg-query <key>");
    eprintln!("  lx-direct client <shmfile> reg-set <key> <value>");
    eprintln!("  lx-direct client <shmfile> event-signal <name>");
    eprintln!("  lx-direct client <shmfile> event-wait-check <name>");
    eprintln!("  lx-direct client <shmfile> create-process <exe> [cwd|-] [--cwd <guest-dir>] [--env KEY=VAL]... [-- args...]");
    eprintln!("    cwd / --cwd is the shortcut \"Start in\" directory: absolute guest");
    eprintln!("    path (C:\\...), seat resolves it inside the create root; empty/- = root");
    eprintln!("    --env forwards one appcompat shim tag (__COMPAT_LAYER / RT_SHIM_*)");
    eprintln!("    or RT_SHOW=normal|minimized|maximized (shortcut Run: state) into");
    eprintln!("    the seat child env; unknown/malformed entry refuses, no spawn");
    eprintln!("  lx-direct lnk-parse <file.lnk>  (Shell Link target/args/Start-in/Run)");
    eprintln!("    prints target=/show=/args=/working_dir=/name=/relative_path=/");
    eprintln!("    icon_location= lines; malformed shortcut refused=lnk reason=.. rc=2");
    eprintln!("  lx-direct client <shmfile> stdio-drain <pid>  (poll 40 + wait 43: exit code, reap)");
    eprintln!("  lx-direct client <shmfile> gpu-adapter|gpu-capsets");
    eprintln!("  lx-direct client <shmfile> win-register <class> | win-create <atom> <title>");
    eprintln!("  lx-direct client <shmfile> file-write <guestpath> <text> | file-read <guestpath>");
    eprintln!("  seat create-process env: RT_LX_CREATE_ROOT + RT_LX_CREATE_ALLOW (comma basenames)");
    eprintln!("    optional RT_LX_CREATE_LAUNCHER (one-root launcher); unset = launches denied");
    eprintln!("  lx-direct ask <shmfile> nt-query-version");
    eprintln!("  lx-direct bench [round-trips]");
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        usage();
    }
    match args[1].as_str() {
        // Shell Link (.lnk) parse for the profile start menu:
        // menu-launch.sh maps an item to a shortcut inside the
        // create root and reads target/args/"Start in"/"Run:"
        // from the shortcut itself. One key=value per line,
        // value raw (parser refuses control chars, so a value
        // never spans lines; split on the first '='). Absent
        // optional fields print empty. Malformed = refused
        // whole, rc=2, nothing launched by anyone.
        "lnk-parse" => {
            if args.len() < 3 {
                usage();
            }
            let data = match std::fs::metadata(&args[2]) {
                Ok(m) if m.is_file() && m.len() <= 1_048_576 => {
                    match std::fs::read(&args[2]) {
                        Ok(d) => d,
                        Err(_) => {
                            println!("refused=lnk reason=unreadable spawned=0");
                            std::process::exit(2);
                        }
                    }
                }
                Ok(m) if m.is_file() => {
                    println!("refused=lnk reason=too-large spawned=0");
                    std::process::exit(2);
                }
                _ => {
                    println!("refused=lnk reason=unreadable spawned=0");
                    std::process::exit(2);
                }
            };
            match parse_shell_link(&data) {
                Ok(link) => {
                    println!("target={}", link.target);
                    println!("show={}", link.show);
                    println!("args={}", link.arguments.as_deref().unwrap_or(""));
                    println!(
                        "working_dir={}",
                        link.working_dir.as_deref().unwrap_or("")
                    );
                    println!("name={}", link.name.as_deref().unwrap_or(""));
                    println!(
                        "relative_path={}",
                        link.relative_path.as_deref().unwrap_or("")
                    );
                    println!(
                        "icon_location={}",
                        link.icon_location.as_deref().unwrap_or("")
                    );
                }
                Err(reason) => {
                    println!("refused=lnk reason={reason} spawned=0");
                    std::process::exit(2);
                }
            }
        }
        "seat" => {
            if args.len() < 3 {
                usage();
            }
            let stop_after: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(0);
            let shm = Shm::create(&args[2]).unwrap_or_else(|e| {
                eprintln!("ERR {e}");
                std::process::exit(1);
            });
            let mut state = SeatState::from_env();
            println!("seat ready shm={} services=1-5,window10-15,files20-23,gpu30-31,reverse101-102 create_configured={}", args[2], state.create_configured());
            let served = serve(&shm, &mut state, stop_after);
            println!("seat served={served}");
        }
        "client" => {
            if args.len() < 4
                || (args.len() < 5 && args[3] != "gpu-adapter" && args[3] != "gpu-capsets")
            {
                usage();
            }
            let (service, data): (u32, Vec<u8>) = match args[3].as_str() {
                "reg-query" => (SVC_REG_QUERY, args[4].clone().into_bytes()),
                "reg-set" => {
                    if args.len() < 6 {
                        usage();
                    }
                    (SVC_REG_SET, format!("{}\0{}", args[4], args[5]).into_bytes())
                }
                "event-signal" => (SVC_EVENT_SIGNAL, args[4].clone().into_bytes()),
                "event-wait-check" => (SVC_EVENT_WAIT_CHECK, args[4].clone().into_bytes()),
                // exe NUL cwd NUL [env block] args... cwd "-" = empty.
                // --cwd <guest-dir> (before args) is the "Start in"
                // directory, same field as the legacy positional
                // cwd; giving both, or a cwd shape the seat would
                // refuse (relative/UNC/host/control/>160B), refuses
                // locally, nothing sent, nothing spawned. Existence
                // inside the create root is the seat's call.
                // --env KEY=VAL (repeatable, before args) forwards
                // appcompat shim tags into the seat child env;
                // validated here and again at the seat. Unknown/
                // malformed/duplicate tag, or tags that do not fit
                // the ring slot: refused locally, nothing sent,
                // nothing spawned. "--" ends --env parsing; plain
                // args without --env keep the old shape exactly.
                "create-process" => {
                    let mut cwd: Option<String> = None;
                    let mut i = 5;
                    if let Some(c) = args.get(5) {
                        if c != "--cwd" && c != "--env" && c != "--" {
                            cwd = Some(if c == "-" { String::new() } else { c.clone() });
                            i = 6;
                        }
                    }
                    let mut env: Vec<String> = Vec::new();
                    let mut child_args: Vec<&String> = Vec::new();
                    while i < args.len() {
                        if args[i] == "--cwd" && child_args.is_empty() {
                            let entry = match args.get(i + 1) {
                                Some(e) => e,
                                None => {
                                    println!("refused=cwd reason=missing-value spawned=0");
                                    std::process::exit(2);
                                }
                            };
                            if cwd.is_some() {
                                println!("refused=cwd reason=duplicate spawned=0");
                                std::process::exit(2);
                            }
                            cwd = Some(if entry == "-" {
                                String::new()
                            } else {
                                entry.clone()
                            });
                            i += 2;
                        } else if args[i] == "--env" && child_args.is_empty() {
                            let entry = match args.get(i + 1) {
                                Some(e) => e,
                                None => {
                                    println!("refused=env reason=missing-value spawned=0");
                                    std::process::exit(2);
                                }
                            };
                            let ok = entry
                                .split_once('=')
                                .map(|(k, v)| {
                                    create_env_entry_ok(k, v)
                                        && !env.iter().any(|e: &String| {
                                            e.split('=').next() == Some(k)
                                        })
                                })
                                .unwrap_or(false);
                            if !ok {
                                println!("refused=env entry={entry} spawned=0");
                                std::process::exit(2);
                            }
                            env.push(entry.clone());
                            i += 2;
                        } else if args[i] == "--" && child_args.is_empty() {
                            child_args.extend(args.iter().skip(i + 1));
                            break;
                        } else {
                            child_args.extend(args.iter().skip(i));
                            break;
                        }
                    }
                    let cwd = cwd.unwrap_or_default();
                    if !cwd_guest_ok(&cwd) {
                        println!("refused=cwd reason=not-absolute-guest-path spawned=0");
                        std::process::exit(2);
                    }
                    let mut payload = format!("{}\0{}", args[4], cwd);
                    if !env.is_empty() {
                        payload.push('\0');
                        payload.push_str(ENV_BLOCK_BEGIN);
                        for e in &env {
                            payload.push('\0');
                            payload.push_str(e);
                        }
                        payload.push('\0');
                        payload.push_str(ENV_BLOCK_END);
                    }
                    for a in child_args {
                        payload.push('\0');
                        payload.push_str(a);
                    }
                    if payload.len() > DATA_MAX {
                        // Name the marginal block exactly: tags
                        // present = env refusal (unchanged), else
                        // the cwd/args payload itself.
                        let kind = if !env.is_empty() { "env" } else { "payload" };
                        println!(
                            "refused={kind} reason=payload-{}-over-ring-max-{DATA_MAX} spawned=0",
                            payload.len()
                        );
                        std::process::exit(2);
                    }
                    (SVC_CREATE_PROCESS, payload.into_bytes())
                }
                "gpu-adapter" => (SVC_GPU_QUERY_ADAPTER, 1u32.to_le_bytes().to_vec()),
                "gpu-capsets" => (SVC_GPU_GET_CAPSETS, 1u32.to_le_bytes().to_vec()),
                "win-register" => {
                    let mut p = vec![0u8; 24];
                    p[0..8].copy_from_slice(&1u64.to_le_bytes());
                    p.extend(args[4].encode_utf16().flat_map(|u| u.to_le_bytes()));
                    (SVC_WIN_REGISTER_CLASS, p)
                }
                "win-create" => {
                    if args.len() < 6 {
                        usage();
                    }
                    let atom: u16 = args[4].parse().unwrap_or_else(|_| usage());
                    let mut p = vec![0u8; 52];
                    p[0..8].copy_from_slice(&1u64.to_le_bytes());
                    p[8..16].copy_from_slice(&7u64.to_le_bytes());
                    p[16..18].copy_from_slice(&atom.to_le_bytes());
                    p.extend(args[5].encode_utf16().flat_map(|u| u.to_le_bytes()));
                    (SVC_WIN_CREATE, p)
                }
                // Handled multi-call below; placeholder never sent.
                "file-write" | "file-read" | "stdio-drain" => (SVC_FILE_OPEN, Vec::new()),
                other => {
                    eprintln!("ERR unknown service {other}");
                    std::process::exit(2);
                }
            };
            let shm = Shm::open(&args[2], Duration::from_secs(2)).unwrap_or_else(|e| {
                eprintln!("ERR {e}");
                std::process::exit(1);
            });
            // Multi-call file legs: open/write/close, open/read/close
            // over the real ring in one CLI invocation.
            if args[3] == "file-write" || args[3] == "file-read" {
                if args.len() < 5 || (args[3] == "file-write" && args.len() < 6) {
                    usage();
                }
                let mode: u8 = if args[3] == "file-write" { 1 } else { 0 };
                let mut open = vec![mode];
                open.extend_from_slice(args[4].as_bytes());
                let (st, v) = call(&shm, SVC_FILE_OPEN, &open, Duration::from_secs(2))
                    .unwrap_or_else(|e| { eprintln!("ERR {e}"); std::process::exit(1) });
                if st != STATUS_OK || v.len() < 4 {
                    println!("status={st} payload=");
                    std::process::exit(1);
                }
                let handle = u32::from_le_bytes(v[..4].try_into().unwrap());
                let (st, payload) = if mode == 1 {
                    let mut w = Vec::new();
                    w.extend_from_slice(&handle.to_le_bytes());
                    w.extend_from_slice(&0u64.to_le_bytes());
                    w.extend_from_slice(args[5].as_bytes());
                    call(&shm, SVC_FILE_WRITE, &w, Duration::from_secs(2))
                        .unwrap_or_else(|e| { eprintln!("ERR {e}"); std::process::exit(1) })
                } else {
                    let mut r = Vec::new();
                    r.extend_from_slice(&handle.to_le_bytes());
                    r.extend_from_slice(&0u64.to_le_bytes());
                    r.extend_from_slice(&200u16.to_le_bytes());
                    call(&shm, SVC_FILE_READ, &r, Duration::from_secs(2))
                        .unwrap_or_else(|e| { eprintln!("ERR {e}"); std::process::exit(1) })
                };
                let _ = call(&shm, SVC_FILE_CLOSE, &handle.to_le_bytes(), Duration::from_secs(2));
                println!("status={st} payload={}", String::from_utf8_lossy(&payload));
                std::process::exit(if st == STATUS_OK { 0 } else { 1 });
            }
            // Stdio drain: poll both streams (svc40) until EOF +
            // EXITED, then wait (svc43) reaps; a second wait must
            // answer NOT_FOUND, proving the pid is gone from the
            // relay. Bounded rounds, never spins forever; timeout
            // or unknown pid fails closed with the seat status.
            if args[3] == "stdio-drain" {
                let pid: u32 = args[4].parse().unwrap_or_else(|_| usage());
                let mut out: Vec<u8> = Vec::new();
                let mut err: Vec<u8> = Vec::new();
                let mut eof = [false; 3];
                let mut exit_code: Option<i32> = None;
                for _ in 0..2000 {
                    for stream in [1u8, 2u8] {
                        if eof[stream as usize] {
                            continue;
                        }
                        let mut req = pid.to_le_bytes().to_vec();
                        req.push(stream);
                        let (st, reply) = call(&shm, SVC_STDIO_POLL, &req, Duration::from_secs(2))
                            .unwrap_or_else(|e| { eprintln!("ERR {e}"); std::process::exit(1) });
                        if st != STATUS_OK || reply.len() < 9 {
                            println!("status={st} pid={pid} reaped=0");
                            std::process::exit(1);
                        }
                        if reply[0] & 1 != 0 {
                            eof[stream as usize] = true;
                        }
                        if reply[0] & 2 != 0 {
                            exit_code =
                                Some(i32::from_le_bytes(reply[5..9].try_into().unwrap()));
                        }
                        if stream == 1 {
                            out.extend_from_slice(&reply[9..]);
                        } else {
                            err.extend_from_slice(&reply[9..]);
                        }
                    }
                    if eof[1] && eof[2] && exit_code.is_some() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                let exit_code = match exit_code {
                    Some(c) if eof[1] && eof[2] => c,
                    _ => {
                        println!("status={WAIT_TIMEOUT} pid={pid} reaped=0");
                        std::process::exit(1);
                    }
                };
                let (st, reply) = call(&shm, SVC_STDIO_WAIT, &pid.to_le_bytes(), Duration::from_secs(2))
                    .unwrap_or_else(|e| { eprintln!("ERR {e}"); std::process::exit(1) });
                if st != STATUS_OK || reply.len() != 5 || reply[0] & 2 == 0
                    || i32::from_le_bytes(reply[1..5].try_into().unwrap()) != exit_code
                {
                    println!("status={st} pid={pid} exit_code={exit_code} reaped=0");
                    std::process::exit(1);
                }
                let (st2, _) = call(&shm, SVC_STDIO_WAIT, &pid.to_le_bytes(), Duration::from_secs(2))
                    .unwrap_or_else(|e| { eprintln!("ERR {e}"); std::process::exit(1) });
                let reaped = if st2 == STATUS_NOT_FOUND { 1 } else { 0 };
                println!(
                    "status=0 pid={pid} exit_code={exit_code} reaped={reaped} stdout_bytes={} stderr_bytes={}",
                    out.len(),
                    err.len()
                );
                for line in String::from_utf8_lossy(&out).lines() {
                    println!("stdout: {line}");
                }
                for line in String::from_utf8_lossy(&err).lines() {
                    println!("stderr: {line}");
                }
                std::process::exit(if reaped == 1 { 0 } else { 1 });
            }
            match call(&shm, service, &data, Duration::from_secs(2)) {
                Ok((status, payload)) => {
                    let hex: String = payload.iter().map(|b| format!("{b:02x}")).collect();
                    println!(
                        "status={status} payload={} payload_hex={hex}",
                        String::from_utf8_lossy(&payload)
                    );
                    std::process::exit(if status == STATUS_OK || status == WAIT_TIMEOUT { 0 } else { 1 });
                }
                Err(e) => {
                    eprintln!("ERR {e}");
                    std::process::exit(1);
                }
            }
        }
        // Reverse channel from a second host process: seat asks the
        // guest stub an NT question over the same ring.
        "ask" => {
            if args.len() < 4 || args[3] != "nt-query-version" {
                usage();
            }
            let shm = Shm::open(&args[2], Duration::from_secs(2)).unwrap_or_else(|e| {
                eprintln!("ERR {e}");
                std::process::exit(1);
            });
            match reverse_call(&shm, REV_NT_QUERY_VERSION, b"", Duration::from_secs(5)) {
                Ok((status, payload)) => {
                    println!("status={status} payload={}", String::from_utf8_lossy(&payload));
                    std::process::exit(if status == STATUS_OK { 0 } else { 1 });
                }
                Err(e) => {
                    eprintln!("ERR {e}");
                    std::process::exit(1);
                }
            }
        }
        "bench" => {
            let n: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(10_000);
            bench(n);
        }
        _ => usage(),
    }
}

/// Same payload both ways: reg-query "bench-key" -> "bench-value".
/// Shared-memory ring + futex doorbell vs Unix socket line protocol
/// (the seat_route.py shape). Seat/server in a thread both times.
fn bench(n: u32) {
    // --- shared memory ---
    let path = format!("/tmp/lx-direct-bench-{}.shm", std::process::id());
    let seat_shm = Shm::create(&path).expect("create shm");
    let client_shm = Shm::open(&path, Duration::from_secs(2)).expect("open shm");
    let handle = std::thread::spawn(move || {
        let mut state = SeatState::default();
        state.dispatch(SVC_REG_SET, b"bench-key\0bench-value");
        serve(&seat_shm, &mut state, n)
    });
    let t0 = Instant::now();
    for _ in 0..n {
        let (st, v) = call(&client_shm, SVC_REG_QUERY, b"bench-key", Duration::from_secs(5))
            .expect("shm call");
        assert_eq!(st, STATUS_OK);
        assert_eq!(v, b"bench-value");
    }
    let shm_elapsed = t0.elapsed();
    handle.join().unwrap();
    let _ = std::fs::remove_file(&path);

    // --- unix socket line protocol ---
    let sock = format!("/tmp/lx-direct-bench-{}.sock", std::process::id());
    let _ = std::fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock).expect("bind sock");
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut writer = stream;
        let mut line = String::new();
        for _ in 0..n {
            line.clear();
            reader.read_line(&mut line).unwrap();
            // "reg-query bench-key\n" -> "0 bench-value\n"
            writer.write_all(b"0 bench-value\n").unwrap();
        }
    });
    let stream = UnixStream::connect(&sock).expect("connect sock");
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut writer = stream;
    let mut line = String::new();
    let t0 = Instant::now();
    for _ in 0..n {
        writer.write_all(b"reg-query bench-key\n").unwrap();
        line.clear();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line, "0 bench-value\n");
    }
    let sock_elapsed = t0.elapsed();
    server.join().unwrap();
    let _ = std::fs::remove_file(&sock);

    println!("bench round-trips={n} payload=reg-query bench-key -> bench-value");
    println!("shm-ring-futex total={shm_elapsed:?} ns/op={}", shm_elapsed.as_nanos() / n as u128);
    println!("unix-socket-line total={sock_elapsed:?} ns/op={}", sock_elapsed.as_nanos() / n as u128);
}
