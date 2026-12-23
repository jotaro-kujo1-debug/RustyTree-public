//! Window (10-15) and GPU (30-31) seat services, ported from the
//! lx-services/window and lx-services/gpu Python prototypes
//! (PASS=20 / PASS=19 there) into the Rust seat. Same wire shapes,
//! renumbered collision-free: prototypes proposed 6-11 and 6-7,
//! integration assigns window 10-15, files 20-23, gpu 30-31,
//! reverse 101 version / 102 input.
//!
//! Window shape sources, credited, no code copied: LiberNT lxwin
//! interface facts (donors/libernt-lx.md, GPL-3.0), nkgui donor
//! shape (atoms 0xC001, HWND 0x10002 step 2, caps, WinMsg64 48B).
//! GPU: dummy Lavapipe identity from docs/AVGPU-DIRECT-DXG.md,
//! VENUS capset 4, GTX 1060 identity only from host env
//! RT_GPU_DEVICE_ID (never guessed). Membrane: no Wayland surface,
//! no pixels, guest never asked yet.

use std::collections::HashMap;

use crate::{
    DATA_MAX, STATUS_INVALID_PARAMETER, STATUS_NOT_FOUND, STATUS_NOT_IMPLEMENTED, STATUS_OK,
};

pub const STATUS_INVALID_HANDLE: i32 = 0xC000_0008u32 as i32;
pub const STATUS_NO_MEMORY: i32 = 0xC000_0017u32 as i32;
pub const STATUS_OBJECT_NAME_INVALID: i32 = 0xC000_0033u32 as i32;

pub const WM_CREATE: u32 = 0x0001;
pub const WM_DESTROY: u32 = 0x0002;
pub const WM_PAINT: u32 = 0x000F;
const WS_VISIBLE: u32 = 0x1000_0000;
const MAX_CLASSES: usize = 64;
const MAX_WINDOWS: usize = 128;
const MAX_QUEUES: usize = 64;
const MAX_MSGS: usize = 64;
const MAX_TITLE_UNITS: usize = 64;
const MAX_CLASS_UNITS: usize = 32;
pub const MSG_SIZE: usize = 48;
pub const INPUT_SIZE: usize = 40;

fn rd_u64(d: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(d[o..o + 8].try_into().unwrap())
}
fn rd_u32(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}
fn rd_i32(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}

/// WinMsg64 frame, 48 bytes: hwnd, message, pad, w, l, time, x, y, pad.
pub fn pack_msg(hwnd: u64, message: u32, w: u64, l: i64, x: i32, y: i32) -> Vec<u8> {
    let mut v = Vec::with_capacity(MSG_SIZE);
    v.extend_from_slice(&hwnd.to_le_bytes());
    v.extend_from_slice(&message.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(&w.to_le_bytes());
    v.extend_from_slice(&l.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes()); // time
    v.extend_from_slice(&x.to_le_bytes());
    v.extend_from_slice(&y.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v
}

struct Window {
    tid: u64,
    visible: bool,
}

/// Host-seat window authority, nkgui-shaped state.
#[derive(Default)]
pub struct WindowSeat {
    classes: HashMap<u16, Vec<u8>>,
    windows: HashMap<u64, Window>,
    queues: HashMap<u64, Vec<Vec<u8>>>,
    next_atom: u16,
    next_hwnd: u64,
}

impl WindowSeat {
    pub fn new() -> Self {
        WindowSeat {
            next_atom: 0xC001,
            next_hwnd: 0x0001_0002,
            ..Default::default()
        }
    }

    fn post(&mut self, tid: u64, frame: Vec<u8>) -> i32 {
        if !self.queues.contains_key(&tid) && self.queues.len() >= MAX_QUEUES {
            return STATUS_NO_MEMORY;
        }
        let q = self.queues.entry(tid).or_default();
        if q.len() >= MAX_MSGS {
            return STATUS_NO_MEMORY;
        }
        q.push(frame);
        STATUS_OK
    }

    /// Compositor input for a guest window: queue to owner tid and
    /// return the REV_WIN_INPUT (102) frame for the stub.
    pub fn inject_input(
        &mut self,
        hwnd: u64,
        wm: u32,
        w: u64,
        l: i64,
        x: i32,
        y: i32,
    ) -> (i32, Vec<u8>) {
        let tid = match self.windows.get(&hwnd) {
            Some(win) => win.tid,
            None => return (STATUS_INVALID_HANDLE, Vec::new()),
        };
        let mut frame = Vec::with_capacity(INPUT_SIZE);
        frame.extend_from_slice(&hwnd.to_le_bytes());
        frame.extend_from_slice(&wm.to_le_bytes());
        frame.extend_from_slice(&0u32.to_le_bytes());
        frame.extend_from_slice(&w.to_le_bytes());
        frame.extend_from_slice(&l.to_le_bytes());
        frame.extend_from_slice(&x.to_le_bytes());
        frame.extend_from_slice(&y.to_le_bytes());
        let st = self.post(tid, pack_msg(hwnd, wm, w, l, x, y));
        (st, frame)
    }

    pub fn dispatch(&mut self, service: u32, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() > DATA_MAX {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        match service {
            crate::SVC_WIN_REGISTER_CLASS => self.register(data),
            crate::SVC_WIN_CREATE => self.create(data),
            crate::SVC_WIN_SHOW => self.show(data),
            crate::SVC_WIN_DESTROY => self.destroy(data),
            crate::SVC_WIN_POST => self.post_msg(data),
            crate::SVC_WIN_GET_MESSAGE => self.get_msg(data),
            _ => (STATUS_NOT_IMPLEMENTED, Vec::new()),
        }
    }

    fn register(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        // REG: pid u64, style u32, pad u32, wnd_proc u64, utf16 name.
        if data.len() < 24 {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let name = &data[24..];
        if name.len() % 2 != 0 || name.len() / 2 > MAX_CLASS_UNITS {
            return (STATUS_OBJECT_NAME_INVALID, Vec::new());
        }
        if self.classes.len() >= MAX_CLASSES {
            return (STATUS_NO_MEMORY, Vec::new());
        }
        let atom = self.next_atom;
        self.next_atom = self.next_atom.wrapping_add(1);
        self.classes.insert(atom, name.to_vec());
        (STATUS_OK, atom.to_le_bytes().to_vec())
    }

    fn create(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        // CREATE: pid,tid u64; atom u16,pad u16; style,ex u32;
        // parent u64; rect 4xi32; utf16 title. Header 52 bytes
        // (prototype struct <QQHHIIQiiii).
        if data.len() < 52 {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let tid = rd_u64(data, 8);
        let atom = u16::from_le_bytes(data[16..18].try_into().unwrap());
        let style = rd_u32(data, 20);
        let parent = rd_u64(data, 28);
        let _rect = (
            rd_i32(data, 36),
            rd_i32(data, 40),
            rd_i32(data, 44),
            rd_i32(data, 48),
        );
        let title = &data[52..];
        if title.len() % 2 != 0 || title.len() / 2 > MAX_TITLE_UNITS {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        if !self.classes.contains_key(&atom) {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        if parent != 0 && !self.windows.contains_key(&parent) {
            return (STATUS_INVALID_HANDLE, Vec::new());
        }
        if self.windows.len() >= MAX_WINDOWS {
            return (STATUS_NO_MEMORY, Vec::new());
        }
        let hwnd = self.next_hwnd;
        self.next_hwnd += 2;
        self.windows.insert(
            hwnd,
            Window {
                tid,
                visible: style & WS_VISIBLE != 0,
            },
        );
        let st = self.post(tid, pack_msg(hwnd, WM_CREATE, 0, 0, 0, 0));
        if st != STATUS_OK {
            self.windows.remove(&hwnd);
            return (st, Vec::new());
        }
        (STATUS_OK, hwnd.to_le_bytes().to_vec())
    }

    fn show(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() != 16 {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let hwnd = rd_u64(data, 0);
        let visible = data[8] != 0;
        let (tid, was) = match self.windows.get_mut(&hwnd) {
            Some(w) => {
                let was = w.visible;
                w.visible = visible;
                (w.tid, was)
            }
            None => return (STATUS_INVALID_HANDLE, Vec::new()),
        };
        if visible {
            self.post(tid, pack_msg(hwnd, WM_PAINT, 0, 0, 0, 0));
        }
        (STATUS_OK, vec![was as u8])
    }

    fn destroy(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() != 8 {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let hwnd = rd_u64(data, 0);
        match self.windows.remove(&hwnd) {
            Some(w) => {
                self.post(w.tid, pack_msg(hwnd, WM_DESTROY, 0, 0, 0, 0));
                (STATUS_OK, Vec::new())
            }
            None => (STATUS_INVALID_HANDLE, Vec::new()),
        }
    }

    fn post_msg(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() != MSG_SIZE {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let hwnd = rd_u64(data, 0);
        match self.windows.get(&hwnd) {
            Some(w) => {
                let tid = w.tid;
                (self.post(tid, data.to_vec()), Vec::new())
            }
            None => (STATUS_INVALID_HANDLE, Vec::new()),
        }
    }

    fn get_msg(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() != 16 {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let tid = rd_u64(data, 0);
        let remove = data[8] != 0;
        match self.queues.get_mut(&tid) {
            Some(q) if !q.is_empty() => {
                let frame = if remove { q.remove(0) } else { q[0].clone() };
                (STATUS_OK, frame)
            }
            _ => (STATUS_NOT_FOUND, Vec::new()),
        }
    }
}

// --- GPU adapter / capsets (30-31), port of lx-services/gpu ---

const CAPSET_VIRGL2: u32 = 2;
const CAPSET_VENUS: u32 = 4; // VIRTIO_GPU_CAPSET_VENUS
const FLAG_DUMMY: u32 = 1;
const FLAG_VENUS: u32 = 2;
const FLAG_VIRGL2: u32 = 4;
const FLAG_HOST_PCI_IDENTITY: u32 = 8;
pub const GPU_VERSION: u32 = 1;
pub const ADAPTER_SIZE: usize = 168; // 10*u32 + name[64] + driver[64]

struct Adapter {
    vendor: u32,
    device: u32,
    wddm: (u32, u32),
    vram_mb: u32,
    flags: u32,
    name: String,
    capsets: Vec<(u32, u32)>,
}

fn select_adapter() -> Adapter {
    // GTX 1060 identity only when host supplies the real device id;
    // 3GB/6GB differ, missing/bad fails closed to dummy.
    if let Ok(raw) = std::env::var("RT_GPU_DEVICE_ID") {
        if let Ok(device) = u32::from_str_radix(raw.trim(), 16) {
            return Adapter {
                vendor: 0x10DE,
                device,
                wddm: (3, 1),
                vram_mb: std::env::var("RT_GPU_VRAM_MB")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(3072),
                flags: FLAG_HOST_PCI_IDENTITY | FLAG_VENUS | FLAG_VIRGL2,
                name: std::env::var("RT_GPU_NAME")
                    .unwrap_or_else(|_| "NVIDIA GeForce GTX 1060".to_string()),
                capsets: vec![(CAPSET_VIRGL2, 1), (CAPSET_VENUS, 1)],
            };
        }
    }
    Adapter {
        vendor: 0x1414,
        device: 0x008C,
        wddm: (1, 2),
        vram_mb: 0,
        flags: FLAG_DUMMY,
        name: "ntlayer software adapter (LLVMpipe)".to_string(),
        capsets: vec![(CAPSET_VIRGL2, 1)],
    }
}

fn pad64(text: &str) -> [u8; 64] {
    let mut out = [0u8; 64];
    let raw = text.as_bytes();
    let n = raw.len().min(63);
    out[..n].copy_from_slice(&raw[..n]);
    out
}

pub fn gpu_dispatch(service: u32, data: &[u8]) -> (i32, Vec<u8>) {
    if data.len() > DATA_MAX {
        return (STATUS_INVALID_PARAMETER, Vec::new());
    }
    if service != crate::SVC_GPU_QUERY_ADAPTER && service != crate::SVC_GPU_GET_CAPSETS {
        return (STATUS_NOT_IMPLEMENTED, Vec::new());
    }
    if data.len() != 4 || rd_u32(data, 0) != GPU_VERSION {
        return (STATUS_INVALID_PARAMETER, Vec::new());
    }
    let a = select_adapter();
    if service == crate::SVC_GPU_QUERY_ADAPTER {
        let mut v = Vec::with_capacity(ADAPTER_SIZE);
        for x in [
            a.vendor,
            a.device,
            0, // subsys
            0, // revision
            0x4E54_4C59, // luid_lo, container-proven identity
            0, // luid_hi
            a.wddm.0,
            a.wddm.1,
            a.vram_mb,
            a.flags,
        ] {
            v.extend_from_slice(&x.to_le_bytes());
        }
        v.extend_from_slice(&pad64(&a.name));
        v.extend_from_slice(&pad64("avgpu_umd.dll"));
        debug_assert_eq!(v.len(), ADAPTER_SIZE);
        (STATUS_OK, v)
    } else {
        let mut v = Vec::new();
        v.extend_from_slice(&(a.capsets.len() as u32).to_le_bytes());
        for (id, ver) in &a.capsets {
            v.extend_from_slice(&id.to_le_bytes());
            v.extend_from_slice(&ver.to_le_bytes());
        }
        (STATUS_OK, v)
    }
}
