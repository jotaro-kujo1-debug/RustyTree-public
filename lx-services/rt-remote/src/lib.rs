//! RT-Remote: RustyTree's own remote-app protocol (membrane, own code).
//!
//! Pattern credit only, no donor code: RAIL window orders + per-window
//! surface map (MS-RDPERP/MS-RDPEGFX shape), Blazor Server UI-diff over a
//! circuit, .NET Remoting delegate/event flavour, LXSS provider flip
//! (guest thinks host is its LXCore/LXSS provider).
//!
//! Hot path: length-prefixed binary frames, no JSON. Frame:
//!   magic "RTR1" | opcode u16 LE | seq u32 LE | payload_len u32 LE | payload
//! Max payload 64 KiB; oversize refused before allocation of body beyond cap.

use std::collections::BTreeMap;
use std::io::{self, Read, Write};

pub const MAGIC: &[u8; 4] = b"RTR1";
pub const HEADER: usize = 14;
pub const MAX_PAYLOAD: usize = 64 * 1024;
pub const PROTO_VERSION: u16 = 1;

pub mod op {
    pub const HELLO: u16 = 1;
    pub const HELLO_ACK: u16 = 2;
    pub const UI_DIFF: u16 = 3;
    pub const SURFACE_MAP: u16 = 4;
    pub const INPUT: u16 = 5;
    pub const CALL: u16 = 6;
    pub const CALL_RESULT: u16 = 7;
    pub const ERROR: u16 = 8;
    pub const PAGE_FAULT: u16 = 9;
    pub const PAGE_DATA: u16 = 10;
}

/// Capability bits negotiated in HELLO/HELLO_ACK.
pub mod cap {
    pub const UI_DIFF: u32 = 1 << 0;
    pub const SURFACE: u32 = 1 << 1;
    pub const INPUT: u32 = 1 << 2;
    pub const LXSS_ROUTE: u32 = 1 << 3;
    pub const PAGE: u32 = 1 << 4;
    pub const ALL: u32 = UI_DIFF | SURFACE | INPUT | LXSS_ROUTE | PAGE;
}

/// Call kinds the route table splits. Linux-capable work stays host-local;
/// NT-only truth (what Linux sucks at) goes to the guest. This is the
/// LXSS-inside idea inverted: Windows already knows from WSL1/WSL2 which
/// side can answer what; the table encodes that split per call.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CallKind {
    FileRead = 1,
    FileWrite = 2,
    Time = 3,
    Process = 4,
    Registry = 5,
    Win32kWindow = 6,
    ObjectSecurity = 7,
    Driver = 8,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Route {
    Local,
    Guest,
}

pub fn route(kind: CallKind) -> Route {
    match kind {
        CallKind::FileRead | CallKind::FileWrite | CallKind::Time | CallKind::Process => {
            Route::Local
        }
        CallKind::Registry
        | CallKind::Win32kWindow
        | CallKind::ObjectSecurity
        | CallKind::Driver => Route::Guest,
    }
}

impl CallKind {
    pub fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            1 => Self::FileRead,
            2 => Self::FileWrite,
            3 => Self::Time,
            4 => Self::Process,
            5 => Self::Registry,
            6 => Self::Win32kWindow,
            7 => Self::ObjectSecurity,
            8 => Self::Driver,
            _ => return None,
        })
    }
}

#[derive(Debug)]
pub enum FrameError {
    Io(io::Error),
    BadMagic,
    Oversize(usize),
    UnknownOpcode(u16),
}

impl From<io::Error> for FrameError {
    fn from(e: io::Error) -> Self {
        FrameError::Io(e)
    }
}

pub fn encode(opcode: u16, seq: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER + payload.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&opcode.to_le_bytes());
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

pub fn write_frame<W: Write>(w: &mut W, opcode: u16, seq: u32, payload: &[u8]) -> io::Result<usize> {
    let bytes = encode(opcode, seq, payload);
    w.write_all(&bytes)?;
    w.flush()?;
    Ok(bytes.len())
}

pub fn read_frame<R: Read>(r: &mut R) -> Result<(u16, u32, Vec<u8>), FrameError> {
    let mut hdr = [0u8; HEADER];
    r.read_exact(&mut hdr)?;
    if &hdr[0..4] != MAGIC {
        return Err(FrameError::BadMagic);
    }
    let opcode = u16::from_le_bytes([hdr[4], hdr[5]]);
    let seq = u32::from_le_bytes([hdr[6], hdr[7], hdr[8], hdr[9]]);
    let len = u32::from_le_bytes([hdr[10], hdr[11], hdr[12], hdr[13]]) as usize;
    if len > MAX_PAYLOAD {
        return Err(FrameError::Oversize(len));
    }
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload)?;
    match opcode {
        op::HELLO | op::HELLO_ACK | op::UI_DIFF | op::SURFACE_MAP | op::INPUT | op::CALL
        | op::CALL_RESULT | op::ERROR | op::PAGE_FAULT | op::PAGE_DATA => {}
        other => return Err(FrameError::UnknownOpcode(other)),
    }
    Ok((opcode, seq, payload))
}

// ---- UI diff channel (Blazor-style: control tree diffs, no pixels) ----

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Control {
    pub parent: u32,
    pub kind: u8, // 1=window 2=button 3=text 4=edit
    pub text: String,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DiffOp {
    Add { id: u32, control: Control },
    UpdateText { id: u32, text: String },
    Remove { id: u32 },
}

pub fn encode_diff(ops: &[DiffOp]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(ops.len() as u16).to_le_bytes());
    for op in ops {
        match op {
            DiffOp::Add { id, control } => {
                out.push(1);
                out.extend_from_slice(&id.to_le_bytes());
                out.extend_from_slice(&control.parent.to_le_bytes());
                out.push(control.kind);
                out.extend_from_slice(&(control.text.len() as u16).to_le_bytes());
                out.extend_from_slice(control.text.as_bytes());
            }
            DiffOp::UpdateText { id, text } => {
                out.push(2);
                out.extend_from_slice(&id.to_le_bytes());
                out.extend_from_slice(&(text.len() as u16).to_le_bytes());
                out.extend_from_slice(text.as_bytes());
            }
            DiffOp::Remove { id } => {
                out.push(3);
                out.extend_from_slice(&id.to_le_bytes());
            }
        }
    }
    out
}

pub fn decode_diff(payload: &[u8]) -> Option<Vec<DiffOp>> {
    let mut p = 0usize;
    let take = |p: &mut usize, n: usize| -> Option<&[u8]> {
        let s = payload.get(*p..*p + n)?;
        *p += n;
        Some(s)
    };
    let count = u16::from_le_bytes(take(&mut p, 2)?.try_into().ok()?) as usize;
    let mut ops = Vec::with_capacity(count);
    for _ in 0..count {
        match take(&mut p, 1)?[0] {
            1 => {
                let id = u32::from_le_bytes(take(&mut p, 4)?.try_into().ok()?);
                let parent = u32::from_le_bytes(take(&mut p, 4)?.try_into().ok()?);
                let kind = take(&mut p, 1)?[0];
                let tl = u16::from_le_bytes(take(&mut p, 2)?.try_into().ok()?) as usize;
                let text = String::from_utf8(take(&mut p, tl)?.to_vec()).ok()?;
                ops.push(DiffOp::Add { id, control: Control { parent, kind, text } });
            }
            2 => {
                let id = u32::from_le_bytes(take(&mut p, 4)?.try_into().ok()?);
                let tl = u16::from_le_bytes(take(&mut p, 2)?.try_into().ok()?) as usize;
                let text = String::from_utf8(take(&mut p, tl)?.to_vec()).ok()?;
                ops.push(DiffOp::UpdateText { id, text });
            }
            3 => {
                let id = u32::from_le_bytes(take(&mut p, 4)?.try_into().ok()?);
                ops.push(DiffOp::Remove { id });
            }
            _ => return None,
        }
    }
    if p != payload.len() {
        return None;
    }
    Some(ops)
}

/// Apply a diff to the host-side control tree. Returns ops applied;
/// unknown-id update/remove is an error (fail closed, no partial apply:
/// validate first, then mutate).
pub fn apply_diff(tree: &mut BTreeMap<u32, Control>, ops: &[DiffOp]) -> Result<usize, String> {
    let mut sim: BTreeMap<u32, ()> = tree.keys().map(|k| (*k, ())).collect();
    for op in ops {
        match op {
            DiffOp::Add { id, .. } => {
                if sim.insert(*id, ()).is_some() {
                    return Err(format!("duplicate add id={id}"));
                }
            }
            DiffOp::UpdateText { id, .. } => {
                if !sim.contains_key(id) {
                    return Err(format!("update unknown id={id}"));
                }
            }
            DiffOp::Remove { id } => {
                if sim.remove(id).is_none() {
                    return Err(format!("remove unknown id={id}"));
                }
            }
        }
    }
    for op in ops {
        match op {
            DiffOp::Add { id, control } => {
                tree.insert(*id, control.clone());
            }
            DiffOp::UpdateText { id, text } => {
                tree.get_mut(id).unwrap().text = text.clone();
            }
            DiffOp::Remove { id } => {
                tree.remove(id);
            }
        }
    }
    Ok(ops.len())
}

/// JSON equivalent of a diff, only to measure actual encoded bytes of the
/// slow way vs the binary frame. Never sent on the hot path.
pub fn diff_as_json(ops: &[DiffOp]) -> String {
    let mut s = String::from("[");
    for (i, op) in ops.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        match op {
            DiffOp::Add { id, control } => s.push_str(&format!(
                "{{\"op\":\"add\",\"id\":{},\"parent\":{},\"kind\":{},\"text\":\"{}\"}}",
                id, control.parent, control.kind, control.text
            )),
            DiffOp::UpdateText { id, text } => s.push_str(&format!(
                "{{\"op\":\"update_text\",\"id\":{},\"text\":\"{}\"}}",
                id, text
            )),
            DiffOp::Remove { id } => {
                s.push_str(&format!("{{\"op\":\"remove\",\"id\":{}}}", id))
            }
        }
    }
    s.push(']');
    s
}

// ---- Surface map frame (RAIL-style: surfaceId -> windowId + pixels) ----

pub fn fnv1a(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in bytes {
        h ^= *b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Payload: window_id u64 | surface_id u16 | width u32 | height u32 |
/// checksum u32 | pixels (RGBA, width*height*4, membrane pattern).
pub fn encode_surface(window_id: u64, surface_id: u16, w: u32, h: u32, pixels: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(22 + pixels.len());
    out.extend_from_slice(&window_id.to_le_bytes());
    out.extend_from_slice(&surface_id.to_le_bytes());
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    out.extend_from_slice(&fnv1a(pixels).to_le_bytes());
    out.extend_from_slice(pixels);
    out
}

pub fn decode_surface(payload: &[u8]) -> Option<(u64, u16, u32, u32, u32, &[u8])> {
    if payload.len() < 22 {
        return None;
    }
    let window_id = u64::from_le_bytes(payload[0..8].try_into().ok()?);
    let surface_id = u16::from_le_bytes(payload[8..10].try_into().ok()?);
    let w = u32::from_le_bytes(payload[10..14].try_into().ok()?);
    let h = u32::from_le_bytes(payload[14..18].try_into().ok()?);
    let checksum = u32::from_le_bytes(payload[18..22].try_into().ok()?);
    let pixels = &payload[22..];
    if pixels.len() != (w as usize) * (h as usize) * 4 {
        return None;
    }
    Some((window_id, surface_id, w, h, checksum, pixels))
}

// ---- Input frame ----

/// Payload: kind u8 (1=click 2=key) | control_id u32 | x i32 | y i32 | code u32
pub fn encode_input(kind: u8, control_id: u32, x: i32, y: i32, code: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(17);
    out.push(kind);
    out.extend_from_slice(&control_id.to_le_bytes());
    out.extend_from_slice(&x.to_le_bytes());
    out.extend_from_slice(&y.to_le_bytes());
    out.extend_from_slice(&code.to_le_bytes());
    out
}

pub fn decode_input(payload: &[u8]) -> Option<(u8, u32, i32, i32, u32)> {
    if payload.len() != 17 {
        return None;
    }
    Some((
        payload[0],
        u32::from_le_bytes(payload[1..5].try_into().ok()?),
        i32::from_le_bytes(payload[5..9].try_into().ok()?),
        i32::from_le_bytes(payload[9..13].try_into().ok()?),
        u32::from_le_bytes(payload[13..17].try_into().ok()?),
    ))
}


// ---- Cloudpaging pattern (own code; pattern only, no Numecent code) ----
// App packaged as page fragments. Slice placement explicit per fragment:
// some resident host-local, some resident guest-hosted, some demand-fetched
// on touch. Untouched fragments are never fetched. Disposition decides
// route: isolated -> guest, integrated -> local, install -> install store.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Disposition { Isolated = 1, Integrated = 2, Install = 3 }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Placement { ResidentLocal, ResidentGuest, DemandFetch, Untouched }

#[derive(Clone, Copy, Debug)]
pub struct Fragment {
    pub page: u32,
    pub disposition: Disposition,
    pub placement: Placement,
}

/// Disposition -> route code: 0 local, 1 guest, 2 install store.
pub fn disposition_route(d: Disposition) -> u8 {
    match d {
        Disposition::Integrated => 0,
        Disposition::Isolated => 1,
        Disposition::Install => 2,
    }
}

pub const PAGE_SIZE: usize = 4096;
pub const PACKAGE_PAGES: u32 = 16;
pub const PACKAGE_BYTES: usize = PAGE_SIZE * PACKAGE_PAGES as usize;

/// Deterministic membrane package page bytes (synthetic, labelled).
pub fn package_page(page: u32) -> Vec<u8> {
    (0..PAGE_SIZE).map(|i| ((page as usize * 31 + i) % 251) as u8).collect()
}

/// PAGE_FAULT payload: pkg_id u32 | page u32 | mode u8
/// (0 = demand-fetch bytes, 1 = resident-guest execute, no bytes move)
pub fn encode_page_fault(pkg_id: u32, page: u32, mode: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(9);
    out.extend_from_slice(&pkg_id.to_le_bytes());
    out.extend_from_slice(&page.to_le_bytes());
    out.push(mode);
    out
}

pub fn decode_page_fault(payload: &[u8]) -> Option<(u32, u32, u8)> {
    if payload.len() != 9 { return None; }
    Some((u32::from_le_bytes(payload[0..4].try_into().ok()?),
          u32::from_le_bytes(payload[4..8].try_into().ok()?),
          payload[8]))
}

/// PAGE_DATA payload: pkg_id u32 | page u32 | checksum u32 | page bytes
/// (empty bytes = resident-guest execute ack, nothing fetched).
pub fn encode_page_data(pkg_id: u32, page: u32, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + bytes.len());
    out.extend_from_slice(&pkg_id.to_le_bytes());
    out.extend_from_slice(&page.to_le_bytes());
    out.extend_from_slice(&fnv1a(bytes).to_le_bytes());
    out.extend_from_slice(bytes);
    out
}

pub fn decode_page_data(payload: &[u8]) -> Option<(u32, u32, u32, &[u8])> {
    if payload.len() < 12 { return None; }
    Some((u32::from_le_bytes(payload[0..4].try_into().ok()?),
          u32::from_le_bytes(payload[4..8].try_into().ok()?),
          u32::from_le_bytes(payload[8..12].try_into().ok()?),
          &payload[12..]))
}
