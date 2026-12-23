//! AF_VSOCK guest probe, std-only (no libc crate).
//!
//! Design lifted from the Google AI Mode "MORE" vsock_probe.rs
//! copy box relayed 2026-12-21: direct AF_VSOCK socket to guest
//! CID 3 port 5000, round-trip latency, HWND count query.
//! Re-implemented own Rust: the handful of libc calls are
//! declared `extern "C"` and `sockaddr_vm` is laid out by hand.
//!
//! Honest alive/rtt: a missing /dev/vhost-vsock, a refused or
//! timed-out connect, or a malformed reply returns
//! `alive=false`, `rtt_us=None`, and the real error string.
//! Nothing here simulates a guest. The unix-socket fallback
//! speaks the identical framing for a local guest-agent socket
//! (and is what the tests run against a real local server).
//!
//! Wire framing (shared with pod-weave guest protocol shape):
//! u32 little-endian length + payload. Probe sends `PING`,
//! guest answers `PONG` or `PONG <hwnd_count>`.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const AF_VSOCK: i32 = 40;
pub const GUEST_CID: u32 = 3;
pub const GUEST_PORT: u32 = 5000;
const SOCK_STREAM: i32 = 1;
const SOL_SOCKET: i32 = 1;
const SO_ERROR: i32 = 4;
const SO_RCVTIMEO: i32 = 20;
const SO_SNDTIMEO: i32 = 21;
const F_GETFL: i32 = 3;
const F_SETFL: i32 = 4;
const O_NONBLOCK: i32 = 0o4000;
const POLLOUT: i16 = 0x0004;
const EINPROGRESS: i32 = 115;
const MAX_FRAME: usize = 64 * 1024;

#[derive(Clone, Debug)]
pub struct VsockConfig {
    pub cid: u32,
    pub port: u32,
    pub timeout: Duration,
    /// Device whose existence gates the probe (host side of
    /// vsock). Missing device = honest not-alive, no attempt.
    pub device_path: PathBuf,
    pub require_device: bool,
}

impl Default for VsockConfig {
    fn default() -> Self {
        VsockConfig {
            cid: GUEST_CID,
            port: GUEST_PORT,
            timeout: Duration::from_millis(750),
            device_path: PathBuf::from("/dev/vhost-vsock"),
            require_device: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProbeResult {
    pub alive: bool,
    pub rtt_us: Option<u64>,
    pub hwnd_count: Option<u32>,
    pub device_exists: bool,
    pub error: Option<String>,
}

impl ProbeResult {
    fn dead(device_exists: bool, error: String) -> Self {
        ProbeResult { alive: false, rtt_us: None, hwnd_count: None, device_exists, error: Some(error) }
    }
}

/// Length-prefixed frame: u32 LE length + payload.
pub fn encode_frame(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + payload.len());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

pub fn read_frame<R: Read>(r: &mut R) -> io::Result<Vec<u8>> {
    let mut hdr = [0u8; 4];
    r.read_exact(&mut hdr)?;
    let len = u32::from_le_bytes(hdr) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too large"));
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf)?;
    Ok(buf)
}

/// Parse a PONG payload: `PONG` or `PONG <hwnd_count>`.
pub fn parse_pong(payload: &[u8]) -> Option<Option<u32>> {
    let text = std::str::from_utf8(payload).ok()?.trim();
    if text == "PONG" {
        return Some(None);
    }
    let rest = text.strip_prefix("PONG ")?;
    rest.trim().parse::<u32>().ok().map(Some)
}

fn ping_over<S: Read + Write>(stream: &mut S, device_exists: bool) -> ProbeResult {
    let start = Instant::now();
    if let Err(e) = stream.write_all(&encode_frame(b"PING")) {
        return ProbeResult::dead(device_exists, format!("send ping: {e}"));
    }
    match read_frame(stream) {
        Ok(payload) => match parse_pong(&payload) {
            Some(hwnd_count) => ProbeResult {
                alive: true,
                rtt_us: Some(start.elapsed().as_micros() as u64),
                hwnd_count,
                device_exists,
                error: None,
            },
            None => ProbeResult::dead(
                device_exists,
                format!("bad pong reply: {:?}", String::from_utf8_lossy(&payload)),
            ),
        },
        Err(e) => ProbeResult::dead(device_exists, format!("read pong: {e}")),
    }
}

/// Unix-socket fallback: same framing, local guest-agent socket.
pub fn probe_unix(path: &Path, timeout: Duration) -> ProbeResult {
    match UnixStream::connect(path) {
        Ok(mut stream) => {
            let _ = stream.set_read_timeout(Some(timeout));
            let _ = stream.set_write_timeout(Some(timeout));
            ping_over(&mut stream, true)
        }
        Err(e) => ProbeResult::dead(false, format!("unix connect {}: {e}", path.display())),
    }
}

// ---- raw AF_VSOCK via extern "C" (no libc crate) ----

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct SockaddrVm {
    svm_family: u16,
    svm_reserved1: u16,
    svm_port: u32,
    svm_cid: u32,
    svm_flags: u8,
    svm_zero: [u8; 3],
}

#[repr(C)]
struct Timeval {
    tv_sec: i64,
    tv_usec: i64,
}

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

extern "C" {
    fn socket(domain: i32, ty: i32, protocol: i32) -> i32;
    fn connect(fd: i32, addr: *const SockaddrVm, len: u32) -> i32;
    fn setsockopt(fd: i32, level: i32, name: i32, val: *const Timeval, len: u32) -> i32;
    fn getsockopt(fd: i32, level: i32, name: i32, val: *mut i32, len: *mut u32) -> i32;
    fn fcntl(fd: i32, cmd: i32, arg: i32) -> i32;
    fn poll(fds: *mut PollFd, nfds: u64, timeout_ms: i32) -> i32;
    fn send(fd: i32, buf: *const u8, len: usize, flags: i32) -> isize;
    fn recv(fd: i32, buf: *mut u8, len: usize, flags: i32) -> isize;
    fn close(fd: i32) -> i32;
}

struct Fd(i32);
impl Drop for Fd {
    fn drop(&mut self) {
        unsafe { close(self.0) };
    }
}
impl Write for Fd {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        loop {
            let n = unsafe { send(self.0, buf.as_ptr(), buf.len(), 0) };
            if n >= 0 {
                return Ok(n as usize);
            }
            let e = io::Error::last_os_error();
            if e.kind() != io::ErrorKind::Interrupted {
                return Err(e);
            }
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Read for Fd {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let n = unsafe { recv(self.0, buf.as_mut_ptr(), buf.len(), 0) };
            if n >= 0 {
                return Ok(n as usize);
            }
            let e = io::Error::last_os_error();
            if e.kind() != io::ErrorKind::Interrupted {
                return Err(e);
            }
        }
    }
}

/// Probe the guest agent over AF_VSOCK. Honest failure at every
/// step; `alive` is true only after a real PONG round trip.
pub fn probe_vsock(cfg: &VsockConfig) -> ProbeResult {
    let device_exists = cfg.device_path.exists();
    if cfg.require_device && !device_exists {
        return ProbeResult::dead(
            false,
            format!("{} missing -- no vsock host device, guest not probed", cfg.device_path.display()),
        );
    }
    let raw = unsafe { socket(AF_VSOCK, SOCK_STREAM, 0) };
    if raw < 0 {
        return ProbeResult::dead(device_exists, format!("socket(AF_VSOCK): {}", io::Error::last_os_error()));
    }
    let mut fd = Fd(raw);

    // Non-blocking connect + poll, so the timeout is real.
    let flags = unsafe { fcntl(fd.0, F_GETFL, 0) };
    if flags >= 0 {
        unsafe { fcntl(fd.0, F_SETFL, flags | O_NONBLOCK) };
    }
    let addr = SockaddrVm {
        svm_family: AF_VSOCK as u16,
        svm_reserved1: 0,
        svm_port: cfg.port,
        svm_cid: cfg.cid,
        svm_flags: 0,
        svm_zero: [0; 3],
    };
    let rc = unsafe { connect(fd.0, &addr, std::mem::size_of::<SockaddrVm>() as u32) };
    if rc != 0 {
        let e = io::Error::last_os_error();
        if e.raw_os_error() != Some(EINPROGRESS) {
            return ProbeResult::dead(device_exists, format!("connect cid={} port={}: {e}", cfg.cid, cfg.port));
        }
        let mut pfd = PollFd { fd: fd.0, events: POLLOUT, revents: 0 };
        let ms = cfg.timeout.as_millis().min(i32::MAX as u128) as i32;
        let prc = unsafe { poll(&mut pfd, 1, ms) };
        if prc == 0 {
            return ProbeResult::dead(
                device_exists,
                format!("connect cid={} port={} timed out after {:?}", cfg.cid, cfg.port, cfg.timeout),
            );
        }
        if prc < 0 {
            return ProbeResult::dead(device_exists, format!("poll connect: {}", io::Error::last_os_error()));
        }
        let mut so_error: i32 = 0;
        let mut len: u32 = 4;
        let grc = unsafe { getsockopt(fd.0, SOL_SOCKET, SO_ERROR, &mut so_error, &mut len) };
        if grc != 0 || so_error != 0 {
            let e = if so_error != 0 {
                io::Error::from_raw_os_error(so_error)
            } else {
                io::Error::last_os_error()
            };
            return ProbeResult::dead(device_exists, format!("connect cid={} port={}: {e}", cfg.cid, cfg.port));
        }
    }
    // Back to blocking with real send/recv timeouts.
    if flags >= 0 {
        unsafe { fcntl(fd.0, F_SETFL, flags) };
    }
    let tv = Timeval {
        tv_sec: cfg.timeout.as_secs() as i64,
        tv_usec: cfg.timeout.subsec_micros() as i64,
    };
    unsafe {
        setsockopt(fd.0, SOL_SOCKET, SO_RCVTIMEO, &tv, std::mem::size_of::<Timeval>() as u32);
        setsockopt(fd.0, SOL_SOCKET, SO_SNDTIMEO, &tv, std::mem::size_of::<Timeval>() as u32);
    }
    ping_over(&mut fd, device_exists)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    #[test]
    fn sockaddr_vm_layout() {
        assert_eq!(std::mem::size_of::<SockaddrVm>(), 16);
        let a = SockaddrVm { svm_family: 40, svm_reserved1: 0, svm_port: 5000, svm_cid: 3, svm_flags: 0, svm_zero: [0; 3] };
        assert_eq!(a.svm_family, AF_VSOCK as u16);
        assert_eq!((a.svm_cid, a.svm_port), (GUEST_CID, GUEST_PORT));
    }

    #[test]
    fn frame_and_pong_parsing() {
        let frame = encode_frame(b"PING");
        assert_eq!(&frame[..4], &4u32.to_le_bytes());
        let mut cur = io::Cursor::new(frame);
        assert_eq!(read_frame(&mut cur).unwrap(), b"PING");
        assert_eq!(parse_pong(b"PONG"), Some(None));
        assert_eq!(parse_pong(b"PONG 7"), Some(Some(7)));
        assert_eq!(parse_pong(b"NOPE"), None);
        // Oversized frame header rejected, not allocated blindly.
        let mut cur = io::Cursor::new((u32::MAX).to_le_bytes().to_vec());
        assert!(read_frame(&mut cur).is_err());
    }

    #[test]
    fn unix_fallback_real_ping_pong() {
        let dir = std::env::temp_dir().join(format!("rt-norn-vsock-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("agent.sock");
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let req = read_frame(&mut s).unwrap();
            assert_eq!(req, b"PING");
            s.write_all(&encode_frame(b"PONG 5")).unwrap();
        });
        let r = probe_unix(&path, Duration::from_secs(2));
        server.join().unwrap();
        assert!(r.alive, "probe failed: {:?}", r.error);
        assert_eq!(r.hwnd_count, Some(5));
        assert!(r.rtt_us.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_sockets_are_honest_dead() {
        let r = probe_unix(Path::new("/nonexistent/rt-norn-agent.sock"), Duration::from_millis(100));
        assert!(!r.alive && r.rtt_us.is_none() && r.error.is_some());
        // Missing vsock device: no attempt, no fake alive.
        let cfg = VsockConfig { device_path: PathBuf::from("/nonexistent/vhost-vsock"), ..Default::default() };
        let r = probe_vsock(&cfg);
        assert!(!r.alive && !r.device_exists && r.rtt_us.is_none());
        assert!(r.error.unwrap().contains("missing"));
    }
}
