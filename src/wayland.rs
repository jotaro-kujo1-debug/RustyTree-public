//! wayland — HWND -> Wayland surface hookup (step 3).
//!
//! A minimal Wayland client speaking the wire protocol directly
//! (std + raw libc externs only, the same pattern as sud.rs — no
//! external crates, builds offline). It connects to the running
//! compositor on the host (KWin on the user's box), creates one
//! xdg_toplevel surface per shown HWND, paints the window content
//! into a wl_shm buffer, and commits it. The compositor is the
//! display server; the Qt holder shell is the next piece — the
//! surface protocol is identical either way, so this hookup transfers
//! to it unchanged.
//!
//! Design notes:
//! - The client is lazy and best-effort: if there is no compositor
//!   reachable, surface ops become no-ops and the window-object core
//!   keeps working exactly as before. A window never fails to create
//!   because the display is missing.
//! - Buffers are plain files under /dev/shm (ftruncate + write_at) —
//!   no mmap needed on the client side; the compositor maps them.
//!   The fd is passed with the create_pool request via SCM_RIGHTS.
//! - Proof chain: wl_surface.frame callback (the compositor consumed
//!   and presented the buffer) + a real screenshot pixel read (see
//!   wayland-test.rs). A harness-drawn rectangle is not proof; the
//!   screenshot is.
//!
//! Wire protocol reference (stable Wayland core + xdg-shell):
//! wl_display: sync=0, get_registry=1. wl_registry: bind=0,
//! global=0, global_remove=1. wl_compositor: create_surface=0.
//! wl_shm: create_pool=0. wl_shm_pool: create_buffer=0, destroy=1.
//! wl_surface: destroy=0, attach=1, damage=2, frame=3, commit=6.
//! xdg_wm_base: get_xdg_surface=2, pong=3; ping=0 (event).
//! xdg_surface: get_toplevel=1, ack_configure=4; configure=0 (event).
//! xdg_toplevel: set_title=2, set_app_id=3; configure=0 (event).
//! wl_callback: done=0 (event). wl_shm format XRGB8888 = 1.

use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::ob::Handle;

// ------------------------------------------------------------ libc externs

type CInt = i32;
type CVoid = std::ffi::c_void;

#[repr(C)]
struct SockaddrUn {
    sun_family: u16,
    sun_path: [u8; 108],
}

#[repr(C)]
struct Iovec {
    iov_base: *mut CVoid,
    iov_len: usize,
}

#[repr(C)]
struct Msghdr {
    msg_name: *mut CVoid,
    msg_namelen: u32,
    msg_iov: *mut Iovec,
    msg_iovlen: usize,
    msg_control: *mut CVoid,
    msg_controllen: usize,
    msg_flags: CInt,
}

#[repr(C)]
struct Cmsghdr {
    cmsg_len: usize,
    cmsg_level: CInt,
    cmsg_type: CInt,
}

#[repr(C)]
struct Pollfd {
    fd: CInt,
    events: i16,
    revents: i16,
}

extern "C" {
    fn socket(domain: CInt, ty: CInt, protocol: CInt) -> CInt;
    fn connect(fd: CInt, addr: *const CVoid, len: u32) -> CInt;
    fn write(fd: CInt, buf: *const CVoid, count: usize) -> isize;
    fn read(fd: CInt, buf: *mut CVoid, count: usize) -> isize;
    fn sendmsg(fd: CInt, msg: *const Msghdr, flags: CInt) -> isize;
    fn poll(fds: *mut Pollfd, nfds: u64, timeout: CInt) -> CInt;
    fn close(fd: CInt) -> CInt;
    fn getpid() -> CInt;
}

const AF_UNIX: CInt = 1;
const SOCK_STREAM: CInt = 1;
const POLLIN: i16 = 1;
const WL_SHM_FORMAT_XRGB8888: u32 = 1;

/// Paint color (RGB). The present path still uses a gold border
/// marker; the initial window frame is plain white (see paint()).
pub const BORDER_RGB: (u8, u8, u8) = (0xFF, 0xD7, 0x00); // gold, 4px border
const BORDER_PX: i32 = 4;

// ------------------------------------------------------------ wire encoding

fn put_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn put_i32(buf: &mut Vec<u8>, v: i32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn put_string(buf: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    let len = (bytes.len() + 1) as u32;
    put_u32(buf, len);
    buf.extend_from_slice(bytes);
    buf.push(0);
    let pad = (4 - (len % 4)) % 4;
    for _ in 0..pad {
        buf.push(0);
    }
}

/// Build a request: 8-byte header (object id, opcode, total size)
/// followed by the payload.
fn request(obj: u32, opcode: u16, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(&obj.to_le_bytes());
    out.extend_from_slice(&opcode.to_le_bytes());
    out.extend_from_slice(&((8 + payload.len()) as u16).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

fn read_string(payload: &[u8], off: usize) -> Option<(String, usize)> {
    if payload.len() < off + 4 {
        return None;
    }
    let len = u32::from_le_bytes(payload[off..off + 4].try_into().ok()?) as usize;
    if len == 0 || payload.len() < off + 4 + len {
        return None;
    }
    let s = String::from_utf8_lossy(&payload[off + 4..off + 4 + len - 1]).into_owned();
    let next = off + 4 + len + ((4 - (len % 4)) % 4);
    Some((s, next))
}

// ------------------------------------------------------------ surface record

struct Surface {
    #[allow(dead_code)]
    hwnd: Handle,
    wl_surface: u32,
    xdg_surface: u32,
    xdg_toplevel: u32,
    buffer: u32,
    pool: u32,
    #[allow(dead_code)]
    shm_file: File,
    width: i32,
    height: i32,
}

// ------------------------------------------------------------ client

pub struct WaylandClient {
    fd: CInt,
    next_id: u32,
    read_buf: Vec<u8>,
    registry_id: u32,
    compositor_id: u32,
    shm_id: u32,
    xdg_id: u32,
    globals: HashMap<String, (u32, u32)>, // interface -> (name, version)
    surfaces: HashMap<Handle, Surface>,
    xdg_surface_to_hwnd: HashMap<u32, Handle>,
    toplevel_to_hwnd: HashMap<u32, Handle>,
    frame_callbacks: HashMap<u32, Handle>, // callback id -> hwnd
    presented: HashSet<Handle>,
    close_requests: Vec<Handle>,
    /// HWNDs whose xdg_surface.configure has arrived (and been acked).
    configured: HashSet<Handle>,
    sync_done: bool,
    sync_id: u32,
    /// Last wl_display.error from the compositor, if any.
    error: Option<String>,
}

impl WaylandClient {
    fn socket_path() -> String {
        let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/run/user/1000".into());
        let disp = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-1".into());
        if disp.starts_with('/') {
            disp
        } else {
            format!("{}/{}", dir, disp)
        }
    }

    /// Connect and bind wl_compositor / wl_shm / xdg_wm_base.
    pub fn connect() -> Result<WaylandClient, String> {
        let path = Self::socket_path();
        let fd = unsafe { socket(AF_UNIX, SOCK_STREAM, 0) };
        if fd < 0 {
            return Err(format!("wayland: socket() failed for {}", path));
        }
        let mut addr = SockaddrUn {
            sun_family: AF_UNIX as u16,
            sun_path: [0u8; 108],
        };
        let bytes = path.as_bytes();
        if bytes.len() >= 108 {
            unsafe { close(fd) };
            return Err("wayland: socket path too long".into());
        }
        addr.sun_path[..bytes.len()].copy_from_slice(bytes);
        let len = (2 + bytes.len() + 1) as u32;
        let r = unsafe { connect(fd, &addr as *const SockaddrUn as *const CVoid, len) };
        if r != 0 {
            unsafe { close(fd) };
            return Err(format!("wayland: connect({}) failed", path));
        }
        let mut client = WaylandClient {
            fd,
            next_id: 2,
            read_buf: Vec::new(),
            registry_id: 0,
            compositor_id: 0,
            shm_id: 0,
            xdg_id: 0,
            globals: HashMap::new(),
            surfaces: HashMap::new(),
            xdg_surface_to_hwnd: HashMap::new(),
            toplevel_to_hwnd: HashMap::new(),
            frame_callbacks: HashMap::new(),
            presented: HashSet::new(),
            close_requests: Vec::new(),
            configured: HashSet::new(),
            sync_done: false,
            sync_id: 0,
            error: None,
        };
        // wl_display.get_registry -> registry id 2.
        client.registry_id = client.alloc_id();
        let reg = client.registry_id;
        let mut p = Vec::new();
        put_u32(&mut p, reg);
        client.send(&request(1, 1, &p))?;
        client.roundtrip(2000)?;
        let comp = client
            .globals
            .get("wl_compositor")
            .copied()
            .ok_or("wayland: no wl_compositor global")?;
        let shm = client
            .globals
            .get("wl_shm")
            .copied()
            .ok_or("wayland: no wl_shm global")?;
        let xdg = client
            .globals
            .get("xdg_wm_base")
            .copied()
            .ok_or("wayland: no xdg_wm_base global")?;
        client.compositor_id = client.alloc_id();
        client.shm_id = client.alloc_id();
        client.xdg_id = client.alloc_id();
        client.bind(comp.0, "wl_compositor", comp.1.min(6), client.compositor_id)?;
        client.bind(shm.0, "wl_shm", shm.1.min(2), client.shm_id)?;
        client.bind(xdg.0, "xdg_wm_base", xdg.1.min(6), client.xdg_id)?;
        client.roundtrip(2000)?;
        Ok(client)
    }

    fn alloc_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        let mut off = 0;
        while off < bytes.len() {
            let n = unsafe {
                write(
                    self.fd,
                    bytes[off..].as_ptr() as *const CVoid,
                    bytes.len() - off,
                )
            };
            if n <= 0 {
                return Err("wayland: write to compositor failed".into());
            }
            off += n as usize;
        }
        Ok(())
    }

    fn send_with_fd(&mut self, bytes: &[u8], fd: CInt) -> Result<(), String> {
        let iov = Iovec {
            iov_base: bytes.as_ptr() as *mut CVoid,
            iov_len: bytes.len(),
        };
        let mut cbuf = [0u8; 24];
        let cmsg = cbuf.as_mut_ptr() as *mut Cmsghdr;
        unsafe {
            (*cmsg).cmsg_len = 20; // CMSG_LEN(sizeof(int))
            (*cmsg).cmsg_level = 1; // SOL_SOCKET
            (*cmsg).cmsg_type = 1; // SCM_RIGHTS
            *(cbuf.as_mut_ptr().add(16) as *mut CInt) = fd;
        }
        let msg = Msghdr {
            msg_name: std::ptr::null_mut(),
            msg_namelen: 0,
            msg_iov: &iov as *const Iovec as *mut Iovec,
            msg_iovlen: 1,
            msg_control: cbuf.as_mut_ptr() as *mut CVoid,
            msg_controllen: 24, // CMSG_SPACE(sizeof(int))
            msg_flags: 0,
        };
        let n = unsafe { sendmsg(self.fd, &msg, 0) };
        if n < 0 || n as usize != bytes.len() {
            return Err("wayland: sendmsg with fd failed".into());
        }
        Ok(())
    }

    fn bind(
        &mut self,
        name: u32,
        interface: &str,
        version: u32,
        new_id: u32,
    ) -> Result<(), String> {
        let mut p = Vec::new();
        put_u32(&mut p, name);
        put_string(&mut p, interface);
        put_u32(&mut p, version);
        put_u32(&mut p, new_id);
        self.send(&request(self.registry_id, 0, &p))
    }

    /// Send wl_display.sync and wait until the callback fires.
    fn roundtrip(&mut self, timeout_ms: i32) -> Result<(), String> {
        let cb = self.alloc_id();
        self.sync_id = cb;
        self.sync_done = false;
        let mut p = Vec::new();
        put_u32(&mut p, cb);
        self.send(&request(1, 0, &p))?;
        self.pump_until(timeout_ms, |c| c.sync_done)?;
        if !self.sync_done {
            return Err("wayland: roundtrip timed out".into());
        }
        Ok(())
    }

    /// Pump events until `check` is true or the timeout expires.
    fn pump_until<F: Fn(&WaylandClient) -> bool>(
        &mut self,
        timeout_ms: i32,
        check: F,
    ) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(0) as u64);
        loop {
            while let Some((oid, op, payload)) = self.next_message() {
                self.dispatch(oid, op, &payload)?;
            }
            if check(self) {
                return Ok(());
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(());
            }
            let remain = (deadline - now).as_millis() as CInt;
            let mut pfd = Pollfd {
                fd: self.fd,
                events: POLLIN,
                revents: 0,
            };
            let r = unsafe { poll(&mut pfd, 1, remain) };
            if r < 0 {
                return Err("wayland: poll failed".into());
            }
            if r == 0 {
                return Ok(());
            }
            if pfd.revents & POLLIN != 0 {
                let mut chunk = [0u8; 65536];
                let n = unsafe { read(self.fd, chunk.as_mut_ptr() as *mut CVoid, chunk.len()) };
                if n <= 0 {
                    return Err("wayland: compositor closed the connection".into());
                }
                self.read_buf.extend_from_slice(&chunk[..n as usize]);
            }
        }
    }

    /// Pull one complete message out of the read buffer, if any.
    fn next_message(&mut self) -> Option<(u32, u16, Vec<u8>)> {
        if self.read_buf.len() < 8 {
            return None;
        }
        let oid = u32::from_le_bytes(self.read_buf[0..4].try_into().ok()?);
        let op = u16::from_le_bytes(self.read_buf[4..6].try_into().ok()?);
        let size = u16::from_le_bytes(self.read_buf[6..8].try_into().ok()?) as usize;
        if size < 8 || self.read_buf.len() < size {
            return None;
        }
        let payload = self.read_buf[8..size].to_vec();
        self.read_buf.drain(..size);
        Some((oid, op, payload))
    }

    fn dispatch(&mut self, oid: u32, op: u16, payload: &[u8]) -> Result<(), String> {
        // wl_display.error: object id, code, message. Record it — a
        // protocol error means the compositor is about to drop us, and
        // silently swallowing it looks like "never presented".
        if oid == 1 && op == 0 {
            if payload.len() >= 8 {
                let obj = u32::from_le_bytes(payload[0..4].try_into().unwrap());
                let code = u32::from_le_bytes(payload[4..8].try_into().unwrap());
                let msg = read_string(payload, 8).map(|(m, _)| m).unwrap_or_default();
                let e = format!(
                    "wayland: compositor error object={} code={}: {}",
                    obj, code, msg
                );
                eprintln!("{}", e);
                self.error = Some(e);
            }
            return Ok(());
        }
        // wl_registry.global
        if oid == self.registry_id && op == 0 {
            if payload.len() >= 8 {
                let name = u32::from_le_bytes(payload[0..4].try_into().unwrap());
                if let Some((iface, next)) = read_string(payload, 4) {
                    if payload.len() >= next + 4 {
                        let ver = u32::from_le_bytes(payload[next..next + 4].try_into().unwrap());
                        self.globals.insert(iface, (name, ver));
                    }
                }
            }
            return Ok(());
        }
        // xdg_wm_base.ping -> pong
        if oid == self.xdg_id && op == 0 {
            if payload.len() >= 4 {
                let serial = u32::from_le_bytes(payload[0..4].try_into().unwrap());
                let mut p = Vec::new();
                put_u32(&mut p, serial);
                self.send(&request(self.xdg_id, 3, &p))?;
            }
            return Ok(());
        }
        // xdg_surface.configure -> ack + commit
        if op == 0 {
            if let Some(&hwnd) = self.xdg_surface_to_hwnd.get(&oid) {
                if payload.len() >= 4 {
                    let serial = u32::from_le_bytes(payload[0..4].try_into().unwrap());
                    let mut p = Vec::new();
                    put_u32(&mut p, serial);
                    self.send(&request(oid, 4, &p))?;
                    self.configured.insert(hwnd);
                    if let Some(s) = self.surfaces.get(&hwnd) {
                        let ws = s.wl_surface;
                        self.send(&request(ws, 6, &[]))?;
                    }
                }
                return Ok(());
            }
        }
        // xdg_toplevel.configure — size is advisory; we keep our buffer size.
        if op == 0 && self.toplevel_to_hwnd.contains_key(&oid) {
            return Ok(());
        }
        // xdg_toplevel.close -> deliver WM_CLOSE on the guest message queue.
        if op == 1 {
            if let Some(&hwnd) = self.toplevel_to_hwnd.get(&oid) {
                self.close_requests.push(hwnd);
                return Ok(());
            }
        }
        // wl_callback.done
        if op == 0 {
            if let Some(&hwnd) = self.frame_callbacks.get(&oid) {
                self.presented.insert(hwnd);
                self.frame_callbacks.remove(&oid);
                return Ok(());
            }
            if oid == self.sync_id {
                self.sync_done = true;
                return Ok(());
            }
        }
        Ok(())
    }

    /// Paint the window content into an XRGB8888 buffer: FILL everywhere,
    /// BORDER_PX gold border, CENTER red block in the middle.
    fn paint(width: i32, height: i32) -> Vec<u8> {
        // Blank window background (white, XRGB). A real app paints its
        // own content via GDI after this; the initial frame must be a
        // blank window, not the old blue/gold/red test pattern.
        let mut buf = vec![0u8; (width * height * 4) as usize];
        for i in (0..buf.len()).step_by(4) {
            buf[i..i + 4].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
        }
        buf
    }

    /// Create (or return the existing) surface for an HWND and commit
    /// its first frame. Returns the wl_surface id.
    pub fn show_surface(
        &mut self,
        hwnd: Handle,
        title: &str,
        width: i32,
        height: i32,
    ) -> Result<u32, String> {
        if let Some(s) = self.surfaces.get(&hwnd) {
            return Ok(s.wl_surface);
        }
        // Clamp to the display: a guest window can carry garbage
        // dimensions, and width*4 / stride*height in i32 overflows and
        // panics the whole process. A window bigger than the display
        // is clamped, never fullscreen. (win32k already sanitizes the
        // rect; this is the safety net.)
        let width = width.clamp(1, 1920);
        let height = height.clamp(1, 1080);
        let stride = width.saturating_mul(4);
        let size = (stride as usize).saturating_mul(height as usize);
        let pid = unsafe { getpid() };
        let shm_path = format!("/dev/shm/orakernel-wl-{}-{:x}", pid, hwnd);
        // The fd is passed to the compositor, which mmaps it PROT_READ.
        // File::create opens O_WRONLY, and mmap(PROT_READ) on a
        // write-only fd fails ("failed to map shm pool") — so open
        // read+write.
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&shm_path)
            .map_err(|e| format!("wayland: cannot create shm file {}: {}", shm_path, e))?;
        file.set_len(size as u64)
            .map_err(|e| format!("wayland: ftruncate {}: {}", shm_path, e))?;
        let pixels = Self::paint(width, height);
        file.write_all_at(&pixels, 0)
            .map_err(|e| format!("wayland: writing pixels: {}", e))?;
        use std::os::unix::io::AsRawFd;
        let shm_fd = file.as_raw_fd();

        let wl_surface = self.alloc_id();
        let pool = self.alloc_id();
        let buffer = self.alloc_id();
        let xdg_surface = self.alloc_id();
        let xdg_toplevel = self.alloc_id();
        let frame_cb = self.alloc_id();

        // wl_compositor.create_surface
        let mut p = Vec::new();
        put_u32(&mut p, wl_surface);
        self.send(&request(self.compositor_id, 0, &p))?;
        // wl_shm.create_pool: payload is (new_id, size) ONLY — the fd
        // travels solely as SCM_RIGHTS ancillary data. Putting the fd
        // in the payload desyncs the stream and the compositor kills
        // the client (that was the gate-1 presentation failure).
        let mut p = Vec::new();
        put_u32(&mut p, pool);
        put_i32(&mut p, size as i32);
        self.send_with_fd(&request(self.shm_id, 0, &p), shm_fd)?;
        // wl_shm_pool.create_buffer
        let mut p = Vec::new();
        put_u32(&mut p, buffer);
        put_i32(&mut p, 0);
        put_i32(&mut p, width);
        put_i32(&mut p, height);
        put_i32(&mut p, stride);
        put_u32(&mut p, WL_SHM_FORMAT_XRGB8888);
        self.send(&request(pool, 0, &p))?;
        // xdg_wm_base.get_xdg_surface
        let mut p = Vec::new();
        put_u32(&mut p, xdg_surface);
        put_u32(&mut p, wl_surface);
        self.send(&request(self.xdg_id, 2, &p))?;
        // xdg_surface.get_toplevel
        let mut p = Vec::new();
        put_u32(&mut p, xdg_toplevel);
        self.send(&request(xdg_surface, 1, &p))?;
        // xdg_toplevel.set_title / set_app_id
        let mut p = Vec::new();
        put_string(&mut p, title);
        self.send(&request(xdg_toplevel, 2, &p))?;
        let mut p = Vec::new();
        put_string(&mut p, "orakernel");
        self.send(&request(xdg_toplevel, 3, &p))?;
        self.xdg_surface_to_hwnd.insert(xdg_surface, hwnd);
        self.toplevel_to_hwnd.insert(xdg_toplevel, hwnd);
        self.frame_callbacks.insert(frame_cb, hwnd);
        self.surfaces.insert(
            hwnd,
            Surface {
                hwnd,
                wl_surface,
                xdg_surface,
                xdg_toplevel,
                buffer,
                pool,
                shm_file: file,
                width,
                height,
            },
        );
        // Phase A: bare commit (no buffer) — this is what makes the
        // compositor send the initial xdg_surface.configure. Attaching
        // a buffer before configure is a fatal protocol error
        // ("attached a buffer before configure event").
        self.send(&request(wl_surface, 6, &[]))?;
        let _ = self.pump_until(3000, |c| c.configured.contains(&hwnd));
        if let Some(e) = &self.error {
            return Err(e.clone());
        }
        if !self.configured.contains(&hwnd) {
            return Err("wayland: no initial xdg_surface.configure".into());
        }
        // Phase B: now the buffer may be attached.
        let mut p = Vec::new();
        put_u32(&mut p, buffer);
        put_i32(&mut p, 0);
        put_i32(&mut p, 0);
        self.send(&request(wl_surface, 1, &p))?;
        let mut p = Vec::new();
        put_i32(&mut p, 0);
        put_i32(&mut p, 0);
        put_i32(&mut p, width);
        put_i32(&mut p, height);
        self.send(&request(wl_surface, 2, &p))?;
        let mut p = Vec::new();
        put_u32(&mut p, frame_cb);
        self.send(&request(wl_surface, 3, &p))?;
        self.send(&request(wl_surface, 6, &[]))?;
        // Wait for the frame presentation.
        let _ = self.pump_until(3000, |c| c.presented.contains(&hwnd));
        if let Some(e) = &self.error {
            return Err(e.clone());
        }
        Ok(wl_surface)
    }

    /// Destroy the surface for an HWND, if any. Best-effort.
    pub fn hide_surface(&mut self, hwnd: Handle) -> bool {
        if let Some(s) = self.surfaces.remove(&hwnd) {
            let _ = self.send(&request(s.xdg_toplevel, 0, &[]));
            let _ = self.send(&request(s.xdg_surface, 0, &[]));
            let _ = self.send(&request(s.wl_surface, 0, &[]));
            let _ = self.send(&request(s.buffer, 0, &[]));
            let _ = self.send(&request(s.pool, 1, &[]));
            self.xdg_surface_to_hwnd.remove(&s.xdg_surface);
            self.toplevel_to_hwnd.remove(&s.xdg_toplevel);
            // The destroys above are sent via unbuffered write, but the
            // compositor needs a moment to process them and unmap the
            // window. The old pump_until(200, |_| true) returned
            // immediately (the predicate is always true), so the test
            // process exited while the window was still up on the
            // user's desktop, where it lingered eating keyboard input.
            // Wait for real so the window is gone before we return.
            std::thread::sleep(Duration::from_millis(500));
            let _ = std::fs::remove_file(format!(
                "/dev/shm/orakernel-wl-{}-{:x}",
                unsafe { getpid() },
                hwnd
            ));
            true
        } else {
            false
        }
    }

    /// Wait until the compositor has presented a frame for this HWND.
    pub fn wait_presented(&mut self, hwnd: Handle, timeout_ms: i32) -> bool {
        if self.presented.contains(&hwnd) {
            return true;
        }
        let _ = self.pump_until(timeout_ms, |c| c.presented.contains(&hwnd));
        self.presented.contains(&hwnd)
    }

    /// Repaint a live surface with a solid color (gold border kept),
    /// re-attach + damage + frame + commit, and wait for the compositor
    /// to present the new frame. The miniport Present target.
    pub fn fill_surface(&mut self, hwnd: Handle, rgb: (u8, u8, u8)) -> Result<(), String> {
        let (wl_surface, buffer, width, height) = {
            let s = self
                .surfaces
                .get(&hwnd)
                .ok_or("wayland: no surface for hwnd")?;
            (s.wl_surface, s.buffer, s.width, s.height)
        };
        let mut buf = vec![0u8; (width * height * 4) as usize];
        let px = |c: (u8, u8, u8)| [c.2, c.1, c.0, 0xFF];
        let fill = px(rgb);
        let border = px(BORDER_RGB);
        for y in 0..height {
            for x in 0..width {
                let i = ((y * width + x) * 4) as usize;
                let c = if x < BORDER_PX
                    || y < BORDER_PX
                    || x >= width - BORDER_PX
                    || y >= height - BORDER_PX
                {
                    border
                } else {
                    fill
                };
                buf[i..i + 4].copy_from_slice(&c);
            }
        }
        {
            let s = self
                .surfaces
                .get(&hwnd)
                .ok_or("wayland: no surface for hwnd")?;
            use std::os::unix::fs::FileExt;
            s.shm_file
                .write_all_at(&buf, 0)
                .map_err(|e| format!("wayland: repaint pixels: {}", e))?;
        }
        // Re-attach the (same) buffer, damage the whole surface, request
        // a frame callback, commit. Clear `presented` first so the wait
        // proves a NEW frame landed.
        self.presented.remove(&hwnd);
        let mut p = Vec::new();
        put_u32(&mut p, buffer);
        put_i32(&mut p, 0);
        put_i32(&mut p, 0);
        self.send(&request(wl_surface, 1, &p))?;
        let mut p = Vec::new();
        put_i32(&mut p, 0);
        put_i32(&mut p, 0);
        put_i32(&mut p, width);
        put_i32(&mut p, height);
        self.send(&request(wl_surface, 2, &p))?;
        let frame_cb = self.alloc_id();
        let mut p = Vec::new();
        put_u32(&mut p, frame_cb);
        self.send(&request(wl_surface, 3, &p))?;
        self.frame_callbacks.insert(frame_cb, hwnd);
        self.send(&request(wl_surface, 6, &[]))?;
        let _ = self.pump_until(3000, |c| c.presented.contains(&hwnd));
        if let Some(e) = &self.error {
            return Err(e.clone());
        }
        Ok(())
    }

    /// Present an RGBA32 bitmap to a live surface: copy the pixel
    /// buffer into the SHM pool, re-attach + damage + frame + commit,
    /// and wait for the compositor to present. The GDI flush target.
    /// `pixels` is width*height*4 bytes in BGRA order ([B, G, R, A]
    /// per pixel, little-endian 0xAARRGGBB) — exactly the XRGB8888
    /// layout the compositor wants, so the bytes are copied straight
    /// through with no conversion. The bitmap must match the surface
    /// size exactly (the GDI backing bitmap is created at the window
    /// size); a mismatch returns an error rather than drawing wrong
    /// pixels.
    pub fn present_bitmap(
        &mut self,
        hwnd: Handle,
        pixels: &[u8],
        width: i32,
        height: i32,
    ) -> Result<(), String> {
        let (wl_surface, buffer, sw, sh) = {
            let s = self
                .surfaces
                .get(&hwnd)
                .ok_or("wayland: no surface for hwnd")?;
            (s.wl_surface, s.buffer, s.width, s.height)
        };
        if width != sw || height != sh {
            return Err(format!(
                "wayland: present_bitmap size mismatch: bitmap {}x{} vs surface {}x{}",
                width, height, sw, sh
            ));
        }
        let need = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or("wayland: present_bitmap size overflow")?;
        if pixels.len() < need {
            return Err(format!(
                "wayland: present_bitmap short buffer: {} < {}",
                pixels.len(),
                need
            ));
        }
        {
            let s = self
                .surfaces
                .get(&hwnd)
                .ok_or("wayland: no surface for hwnd")?;
            use std::os::unix::fs::FileExt;
            s.shm_file
                .write_all_at(&pixels[..need], 0)
                .map_err(|e| format!("wayland: present bitmap pixels: {}", e))?;
        }
        // Re-attach the (same) buffer, damage the whole surface, request
        // a frame callback, commit. Clear `presented` first so the wait
        // proves a NEW frame landed.
        self.presented.remove(&hwnd);
        let mut p = Vec::new();
        put_u32(&mut p, buffer);
        put_i32(&mut p, 0);
        put_i32(&mut p, 0);
        self.send(&request(wl_surface, 1, &p))?;
        let mut p = Vec::new();
        put_i32(&mut p, 0);
        put_i32(&mut p, 0);
        put_i32(&mut p, width);
        put_i32(&mut p, height);
        self.send(&request(wl_surface, 2, &p))?;
        let frame_cb = self.alloc_id();
        let mut p = Vec::new();
        put_u32(&mut p, frame_cb);
        self.send(&request(wl_surface, 3, &p))?;
        self.frame_callbacks.insert(frame_cb, hwnd);
        self.send(&request(wl_surface, 6, &[]))?;
        let _ = self.pump_until(3000, |c| c.presented.contains(&hwnd));
        if let Some(e) = &self.error {
            return Err(e.clone());
        }
        Ok(())
    }

    pub fn surface_count(&self) -> usize {
        self.surfaces.len()
    }

    pub fn pump_events(&mut self) -> Result<Vec<Handle>, String> {
        let mut pfd = Pollfd {
            fd: self.fd,
            events: POLLIN,
            revents: 0,
        };
        let ready = unsafe { poll(&mut pfd, 1, 0) };
        if ready < 0 {
            return Err("wayland: poll failed while pumping window events".into());
        }
        if ready > 0 && pfd.revents & POLLIN != 0 {
            let mut chunk = [0u8; 65536];
            let count = unsafe { read(self.fd, chunk.as_mut_ptr() as *mut CVoid, chunk.len()) };
            if count <= 0 {
                return Err("wayland: compositor closed the connection".into());
            }
            self.read_buf.extend_from_slice(&chunk[..count as usize]);
        }
        while let Some((oid, op, payload)) = self.next_message() {
            self.dispatch(oid, op, &payload)?;
        }
        Ok(std::mem::take(&mut self.close_requests))
    }
}

impl Drop for WaylandClient {
    fn drop(&mut self) {
        unsafe { close(self.fd) };
    }
}

// ------------------------------------------------------------ global client

struct GlobalState {
    tried: bool,
    client: Option<WaylandClient>,
}

static GLOBAL: OnceLock<Mutex<GlobalState>> = OnceLock::new();

fn global() -> &'static Mutex<GlobalState> {
    GLOBAL.get_or_init(|| {
        Mutex::new(GlobalState {
            tried: false,
            client: None,
        })
    })
}

fn with_client<R>(f: impl FnOnce(&mut WaylandClient) -> R) -> Option<R> {
    let mut st = global().lock().unwrap();
    if !st.tried {
        st.tried = true;
        match WaylandClient::connect() {
            Ok(c) => st.client = Some(c),
            Err(e) => {
                eprintln!("wayland: backend unavailable: {}", e);
            }
        }
    }
    st.client.as_mut().map(f)
}

/// True if a compositor is reachable. Attempts the connection once.
pub fn available() -> bool {
    with_client(|_| ()).is_some()
}

/// Create/show the Wayland surface for an HWND. No-op (Err) when no
/// compositor is reachable — the window object itself is unaffected.
pub fn show_surface(
    hwnd: Handle,
    title: &str,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<u32, String> {
    let _ = (x, y);
    match with_client(|c| c.show_surface(hwnd, title, width, height)) {
        Some(r) => r,
        None => Err("wayland: no compositor".into()),
    }
}

/// Repaint a live surface with a solid color (gold border kept) and
/// present the new frame. No-op error if there is no surface.
pub fn fill_surface(hwnd: Handle, rgb: (u8, u8, u8)) -> Result<(), String> {
    match with_client(|c| c.fill_surface(hwnd, rgb)) {
        Some(r) => r,
        None => Err("wayland: no compositor".into()),
    }
}

/// Present an RGBA32 bitmap to a live surface and present the new
/// frame. No-op error if there is no surface, no compositor, or the
/// bitmap size does not match the surface.
pub fn present_bitmap(hwnd: Handle, pixels: &[u8], width: i32, height: i32) -> Result<(), String> {
    match with_client(|c| c.present_bitmap(hwnd, pixels, width, height)) {
        Some(r) => r,
        None => Err("wayland: no compositor".into()),
    }
}

/// Destroy the Wayland surface for an HWND, if any.
pub fn hide_surface(hwnd: Handle) -> bool {
    with_client(|c| c.hide_surface(hwnd)).unwrap_or(false)
}

/// Wait until the compositor has presented a frame for this HWND.
pub fn wait_presented(hwnd: Handle, timeout_ms: i32) -> bool {
    with_client(|c| c.wait_presented(hwnd, timeout_ms)).unwrap_or(false)
}

/// Number of live Wayland surfaces.
pub fn surface_count() -> usize {
    with_client(|c| c.surface_count()).unwrap_or(0)
}

/// Pump compositor events and return HWNDs that received a close request.
pub fn pump_events() -> Vec<Handle> {
    match with_client(WaylandClient::pump_events) {
        Some(Ok(requests)) => requests,
        Some(Err(error)) => {
            eprintln!("wayland: event pump failed: {}", error);
            Vec::new()
        }
        None => Vec::new(),
    }
}

/// CString helper (kept for parity with sud.rs FFI style).
#[allow(dead_code)]
fn cstring(s: &str) -> CString {
    CString::new(s).unwrap_or_else(|_| CString::new("").unwrap())
}

/// The socket path in use (for diagnostics). Not part of the gate.
#[allow(dead_code)]
pub fn socket_path() -> String {
    WaylandClient::socket_path()
}
