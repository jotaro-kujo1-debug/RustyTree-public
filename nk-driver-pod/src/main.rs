//! NK driver pod: NeptuneOS pattern re-housed on Linux, NK as tenant.
//!
//! NeptuneOS (cl91, GPL-3.0, donor pattern only — no code copied) proved:
//! NT Executive as a userspace process, each driver as an isolated
//! userspace process, IRPs packaged by the I/O manager and queued to the
//! driver over rings + notifications, driver crash completes pending
//! IRPs with error instead of blocking clients.
//!
//! This slice puts that shape on Linux with NK (jgarzik/nk, MIT,
//! vendored nk-object) as the Executive's object namespace:
//!
//!   client (outside) --unix socket--> NK Executive (pod boundary)
//!                                        |  IRP descriptor seam
//!                                        v
//!                                     driver process (net namespace,
//!                                     own address space, supervised)
//!
//! Descriptors, not pointers: an IRP on the wire is
//! {id, major, ioctl, payload-bytes}. No host pointers cross. Wakeups
//! are socket readiness (coalesced by the kernel); /dev/ntsync is the
//! intended sync fast lane where present, labelled fallback otherwise.
//!
//! Anti-cheat kernel drivers are deliberately blocked by policy.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nk_object::tree::{Found, Options, Tree};

// IRP major function codes (real NT values).
const IRP_MJ_CREATE: u8 = 0x00;
const IRP_MJ_READ: u8 = 0x03;
const IRP_MJ_WRITE: u8 = 0x04;
const IRP_MJ_DEVICE_CONTROL: u8 = 0x0e;

const STATUS_SUCCESS: u32 = 0x0000_0000;
const STATUS_INVALID_DEVICE_REQUEST: u32 = 0xC000_0010;
const STATUS_DEVICE_NOT_READY: u32 = 0xC000_00A3;
const STATUS_ACCESS_DENIED: u32 = 0xC000_0022;
const STATUS_OBJECT_NAME_NOT_FOUND: u32 = 0xC000_0034;

const IOCTL_QUERY: u32 = 0x800;
const IOCTL_SLOW: u32 = 0x801; // sleeps in dispatch; kill-mid-request probe

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    (0..b.len() / 2)
        .filter_map(|i| {
            let hi = (b[2 * i] as char).to_digit(16)?;
            let lo = (b[2 * i + 1] as char).to_digit(16)?;
            Some((hi * 16 + lo) as u8)
        })
        .collect()
}

/// Anti-cheat kernel drivers stay blocked, deliberately, by name policy.
fn driver_allowed(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    !["battleye", "easyanticheat", "vanguard", "vgk", "faceit"]
        .iter()
        .any(|bad| n.contains(bad))
}

// ---------------------------------------------------------------- driver

/// Driver-shaped process: DriverEntry registers a device, dispatch
/// routine answers IRPs. This is the honest subset a real .sys would
/// fill with a PE loader + import resolution (see README gap list).
fn run_driver(sock: &Path) -> std::io::Result<()> {
    let _ = std::fs::remove_file(sock);
    let listener = UnixListener::bind(sock)?;
    let _ = std::fs::write(
        sock.with_file_name("driver.pid"),
        std::process::id().to_string(),
    );
    println!(
        "driver pid={} DriverEntry ok device=\\Device\\RustyEcho0",
        std::process::id()
    );
    let mut stored: Vec<u8> = Vec::new();
    let mut served: u64 = 0;
    for stream in listener.incoming() {
        let mut stream = stream?;
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut line = String::new();
        while reader.read_line(&mut line)? > 0 {
            let f: Vec<&str> = line.trim().split(' ').collect();
            if f.len() < 3 {
                line.clear();
                continue;
            }
            let id: u64 = f[0].parse().unwrap_or(0);
            let major: u8 = f[1].parse().unwrap_or(0xff);
            let ioctl: u32 = u32::from_str_radix(f[2], 16).unwrap_or(0);
            let payload = if f.len() > 3 { unhex(f[3]) } else { Vec::new() };
            served += 1;
            let (status, info, out): (u32, usize, Vec<u8>) = match major {
                IRP_MJ_CREATE => (STATUS_SUCCESS, 0, Vec::new()),
                IRP_MJ_WRITE => {
                    let n = payload.len();
                    stored = payload;
                    (STATUS_SUCCESS, n, Vec::new())
                }
                IRP_MJ_READ => (STATUS_SUCCESS, stored.len(), stored.clone()),
                IRP_MJ_DEVICE_CONTROL if ioctl == IOCTL_QUERY => {
                    let body = format!(
                        "driver_pid={} served={} stored_len={}",
                        std::process::id(),
                        served,
                        stored.len()
                    );
                    (STATUS_SUCCESS, body.len(), body.into_bytes())
                }
                IRP_MJ_DEVICE_CONTROL if ioctl == IOCTL_SLOW => {
                    std::thread::sleep(Duration::from_secs(3));
                    (STATUS_SUCCESS, 0, b"slow-done".to_vec())
                }
                _ => (STATUS_INVALID_DEVICE_REQUEST, 0, Vec::new()),
            };
            writeln!(stream, "{id} {status:08x} {info} {}", hex(&out))?;
            stream.flush()?;
            line.clear();
        }
    }
    Ok(())
}

// ------------------------------------------------------------- executive

struct Executive {
    rundir: PathBuf,
    tree: Tree<Arc<str>>,
    driver: Option<Child>,
    driver_stream: Option<UnixStream>,
    next_irp: u64,
    respawns: u64,
}

impl Executive {
    fn driver_sock(&self) -> PathBuf {
        self.rundir.join("driver.sock")
    }

    fn spawn_driver(&mut self) -> std::io::Result<()> {
        let exe = std::env::current_exe()?;
        let sock = self.driver_sock();
        // Pod-shaped boundary: network namespace when unshare works,
        // plain separate process otherwise. Labelled, never faked.
        let ns = Command::new("unshare")
            .args(["--net", "--fork"])
            .arg(&exe)
            .arg("driver")
            .arg(&sock)
            .spawn();
        let (child, boundary) = match ns {
            Ok(c) => (c, "net-namespace"),
            Err(_) => (
                Command::new(&exe).arg("driver").arg(&sock).spawn()?,
                "process-only (unshare unavailable)",
            ),
        };
        let pid = child.id();
        self.driver = Some(child);
        // Wait for the driver socket, then hold one ring connection.
        for _ in 0..100 {
            if let Ok(s) = UnixStream::connect(&sock) {
                s.set_read_timeout(Some(Duration::from_secs(10)))?;
                self.driver_stream = Some(s);
                println!(
                    "executive pid={} driver spawned pid={pid} boundary={boundary} respawns={}",
                    std::process::id(),
                    self.respawns
                );
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "driver socket never appeared",
        ))
    }

    fn ensure_driver(&mut self) -> std::io::Result<()> {
        let alive = match self.driver.as_mut() {
            Some(c) => matches!(c.try_wait(), Ok(None)),
            None => false,
        };
        if !alive || self.driver_stream.is_none() {
            if self.driver.is_some() {
                self.respawns += 1;
            }
            self.driver_stream = None;
            self.spawn_driver()?;
        }
        Ok(())
    }

    /// I/O manager: package the request as an IRP descriptor, queue it
    /// to the driver, complete with error if the driver dies pending.
    fn dispatch(&mut self, major: u8, ioctl: u32, payload: &[u8]) -> (u32, usize, Vec<u8>) {
        // NK object namespace is the authority for the device name.
        match self
            .tree
            .lookup(None, &wide("\\Device\\RustyEcho0"), Options::new(true))
        {
            Ok(outcome) if matches!(outcome.found, Found::Object(_)) => {}
            _ => return (STATUS_OBJECT_NAME_NOT_FOUND, 0, Vec::new()),
        }
        if self.ensure_driver().is_err() {
            return (STATUS_DEVICE_NOT_READY, 0, Vec::new());
        }
        self.next_irp += 1;
        let id = self.next_irp;
        let stream = self.driver_stream.as_mut().unwrap();
        if writeln!(stream, "{id} {major} {ioctl:x} {}", hex(payload)).is_err()
            || stream.flush().is_err()
        {
            self.driver_stream = None;
            return (STATUS_DEVICE_NOT_READY, 0, Vec::new());
        }
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => {
                // Driver died with the IRP pending: complete with error,
                // client unblocks, Executive and client stay alive.
                println!("executive irp={id} driver died pending -> STATUS_DEVICE_NOT_READY");
                self.driver_stream = None;
                (STATUS_DEVICE_NOT_READY, 0, Vec::new())
            }
            Ok(_) => {
                let f: Vec<&str> = line.trim().split(' ').collect();
                if f.len() < 3 {
                    return (STATUS_DEVICE_NOT_READY, 0, Vec::new());
                }
                (
                    u32::from_str_radix(f[1], 16).unwrap_or(STATUS_DEVICE_NOT_READY),
                    f[2].parse().unwrap_or(0),
                    if f.len() > 3 { unhex(f[3]) } else { Vec::new() },
                )
            }
        }
    }
}

fn run_executive(rundir: &Path, driver_name: &str) -> std::io::Result<()> {
    if !driver_allowed(driver_name) {
        println!("executive REFUSED driver={driver_name} policy=anti-cheat-blocked");
        std::process::exit(2);
    }
    std::fs::create_dir_all(rundir)?;
    let ntsync = Path::new("/dev/ntsync").exists();
    println!(
        "executive pid={} driver={driver_name} ntsync={}",
        std::process::id(),
        if ntsync {
            "/dev/ntsync present (fast lane available)"
        } else {
            "absent, labelled fallback: socket readiness wakeups"
        }
    );
    // NK namespace: \Device and \Driver directories, device object.
    let mut tree: Tree<Arc<str>> = Tree::new();
    let opts = Options::new(true);
    let _ = tree.create_directory(None, &wide("\\Device"), opts);
    let _ = tree.create_directory(None, &wide("\\Driver"), opts);
    let _ = tree.insert_object(
        None,
        &wide("\\Device\\RustyEcho0"),
        opts,
        Arc::from("RustyEcho device object"),
    );
    let _ = tree.insert_object(
        None,
        &wide("\\Driver\\RustyEcho"),
        opts,
        Arc::from("RustyEcho driver object"),
    );

    let exec = Arc::new(Mutex::new(Executive {
        rundir: rundir.to_path_buf(),
        tree,
        driver: None,
        driver_stream: None,
        next_irp: 0,
        respawns: 0,
    }));
    exec.lock().unwrap().ensure_driver()?;

    let sock = rundir.join("executive.sock");
    let _ = std::fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock)?;
    std::fs::write(rundir.join("executive.pid"), std::process::id().to_string())?;
    println!("executive listening {}", sock.display());
    for stream in listener.incoming() {
        let mut stream = stream?;
        let exec = Arc::clone(&exec);
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                let f: Vec<&str> = line.trim().split(' ').collect();
                if f.len() >= 2 {
                    let major: u8 = f[0].parse().unwrap_or(0xff);
                    let ioctl: u32 = u32::from_str_radix(f[1], 16).unwrap_or(0);
                    let payload = if f.len() > 2 { unhex(f[2]) } else { Vec::new() };
                    let (status, info, out) =
                        exec.lock().unwrap().dispatch(major, ioctl, &payload);
                    let _ = writeln!(stream, "{status:08x} {info} {}", hex(&out));
                    let _ = stream.flush();
                }
                line.clear();
            }
        });
    }
    Ok(())
}

// ---------------------------------------------------------------- client

fn run_client(rundir: &Path, op: &str, arg: &str) -> std::io::Result<()> {
    let (major, ioctl, payload): (u8, u32, Vec<u8>) = match op {
        "create" => (IRP_MJ_CREATE, 0, Vec::new()),
        "write" => (IRP_MJ_WRITE, 0, arg.as_bytes().to_vec()),
        "read" => (IRP_MJ_READ, 0, Vec::new()),
        "ioctl" => (IRP_MJ_DEVICE_CONTROL, IOCTL_QUERY, Vec::new()),
        "slow" => (IRP_MJ_DEVICE_CONTROL, IOCTL_SLOW, Vec::new()),
        other => {
            eprintln!("unknown op {other}");
            std::process::exit(2);
        }
    };
    let mut stream = UnixStream::connect(rundir.join("executive.sock"))?;
    stream.set_read_timeout(Some(Duration::from_secs(15)))?;
    writeln!(stream, "{major} {ioctl:x} {}", hex(&payload))?;
    stream.flush()?;
    let mut buf = String::new();
    BufReader::new(stream).read_line(&mut buf)?;
    let f: Vec<&str> = buf.trim().split(' ').collect();
    if f.len() < 2 {
        println!("client pid={} op={op} NO RESPONSE", std::process::id());
        std::process::exit(1);
    }
    let out = if f.len() > 2 { unhex(f[2]) } else { Vec::new() };
    println!(
        "client pid={} op={op} status=0x{} info={} data={:?}",
        std::process::id(),
        f[0],
        f[1],
        String::from_utf8_lossy(&out)
    );
    Ok(())
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("executive") => run_executive(
            Path::new(args.get(2).map(String::as_str).unwrap_or("/tmp/nk-pod")),
            args.get(3).map(String::as_str).unwrap_or("RustyEcho"),
        ),
        Some("driver") => run_driver(Path::new(
            args.get(2).map(String::as_str).unwrap_or("/tmp/nk-pod/driver.sock"),
        )),
        Some("client") => run_client(
            Path::new(args.get(2).map(String::as_str).unwrap_or("/tmp/nk-pod")),
            args.get(3).map(String::as_str).unwrap_or("ioctl"),
            args.get(4).map(String::as_str).unwrap_or(""),
        ),
        _ => {
            eprintln!("usage: nk-driver-pod executive|driver|client ...");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_names() {
        assert!(!driver_allowed("BattlEye"));
        assert!(!driver_allowed("EasyAntiCheat"));
        assert!(!driver_allowed("vgk"));
        assert!(driver_allowed("RustyEcho"));
        assert!(driver_allowed("FocusriteUSB"));
    }
}
