//! Useful Google AI copy-box shapes lifted into RustyTree glue.
//! Own Rust implementation, std only. Credit + primary sources:
//! donors/google-ai-inverted-virt.md. Stubs from the copy boxes
//! (SUD skeleton, NT dispatch, TEB/PEB GS, ntsync wait, unchecked
//! DXGI COM capture) are NOT woven and never fake success.

#[cfg(unix)]
pub mod fd_handoff;
pub mod usb_wineserver;

// ------------------------------------------------------------------
// Shared frame (ivshmem / memfd): header + validated crop reader.
// Layout lifted from the copy-box SharedFrameHeader (magic
// 0x4E544642 "NTFB", sequence, width, height, stride), fixed:
// sequence is a seqlock (odd = writer mid-frame, reader rejects),
// matching ntview-wl's word-[14] seqlock shape; format field added
// so BGRA vs XRGB is never guessed; every length checked.
// ------------------------------------------------------------------

pub const FRAME_MAGIC: u32 = 0x4E54_4642; // "NTFB"
pub const FRAME_HEADER_LEN: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PixelFormat {
    /// wl_shm argb8888 = 0, memory bytes B,G,R,A (premultiplied).
    Argb8888 = 0,
    /// wl_shm xrgb8888 = 1, memory bytes B,G,R,X. ntview-wl default.
    Xrgb8888 = 1,
}

impl PixelFormat {
    fn from_u32(v: u32) -> Option<Self> {
        match v {
            0 => Some(Self::Argb8888),
            1 => Some(Self::Xrgb8888),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FrameHeader {
    pub sequence: u64,
    pub width: u32,
    pub height: u32,
    pub stride: u32, // bytes per row, >= width*4
    pub format: PixelFormat,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum FrameError {
    TooSmall,
    BadMagic(u32),
    WriterMidFrame(u64),
    BadFormat(u32),
    BadStride,
    Truncated { need: usize, have: usize },
    Overflow,
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for FrameError {}

impl FrameHeader {
    pub fn pixel_bytes(&self) -> Result<usize, FrameError> {
        (self.stride as usize)
            .checked_mul(self.height as usize)
            .ok_or(FrameError::Overflow)
    }
    pub fn total_bytes(&self) -> Result<usize, FrameError> {
        FRAME_HEADER_LEN
            .checked_add(self.pixel_bytes()?)
            .ok_or(FrameError::Overflow)
    }
    fn validate(&self) -> Result<(), FrameError> {
        if self.width == 0 || self.height == 0 {
            return Err(FrameError::BadStride);
        }
        let min = (self.width as usize)
            .checked_mul(4)
            .ok_or(FrameError::Overflow)?;
        if (self.stride as usize) < min {
            return Err(FrameError::BadStride);
        }
        Ok(())
    }
    pub fn encode(&self, out: &mut [u8]) -> Result<(), FrameError> {
        if out.len() < FRAME_HEADER_LEN {
            return Err(FrameError::TooSmall);
        }
        self.validate()?;
        out[0..4].copy_from_slice(&FRAME_MAGIC.to_le_bytes());
        out[4..12].copy_from_slice(&self.sequence.to_le_bytes());
        out[12..16].copy_from_slice(&self.width.to_le_bytes());
        out[16..20].copy_from_slice(&self.height.to_le_bytes());
        out[20..24].copy_from_slice(&self.stride.to_le_bytes());
        out[24..28].copy_from_slice(&(self.format as u32).to_le_bytes());
        out[28..32].copy_from_slice(&0u32.to_le_bytes());
        Ok(())
    }
    pub fn decode(buf: &[u8]) -> Result<Self, FrameError> {
        if buf.len() < FRAME_HEADER_LEN {
            return Err(FrameError::TooSmall);
        }
        let magic = u32::from_le_bytes(buf[0..4].try_into().unwrap());
        if magic != FRAME_MAGIC {
            return Err(FrameError::BadMagic(magic));
        }
        let sequence = u64::from_le_bytes(buf[4..12].try_into().unwrap());
        if sequence % 2 == 1 {
            return Err(FrameError::WriterMidFrame(sequence));
        }
        let format_raw = u32::from_le_bytes(buf[24..28].try_into().unwrap());
        let h = FrameHeader {
            sequence,
            width: u32::from_le_bytes(buf[12..16].try_into().unwrap()),
            height: u32::from_le_bytes(buf[16..20].try_into().unwrap()),
            stride: u32::from_le_bytes(buf[20..24].try_into().unwrap()),
            format: PixelFormat::from_u32(format_raw)
                .ok_or(FrameError::BadFormat(format_raw))?,
        };
        h.validate()?;
        let need = h.total_bytes()?;
        if buf.len() < need {
            return Err(FrameError::Truncated {
                need,
                have: buf.len(),
            });
        }
        Ok(h)
    }
}

/// Write one complete frame into a shared buffer: header with odd
/// sequence first (writer mid-frame), pixels, then even sequence.
/// On a real ivshmem/memfd mapping the caller must order these
/// stores (volatile/fence); here the byte contract is what tests pin.
pub fn write_frame(
    buf: &mut [u8],
    sequence: u64,
    width: u32,
    height: u32,
    format: PixelFormat,
    pixels_bgra: &[u8],
) -> Result<FrameHeader, FrameError> {
    let stride = width.checked_mul(4).ok_or(FrameError::Overflow)?;
    let h = FrameHeader {
        sequence: sequence & !1,
        width,
        height,
        stride,
        format,
    };
    let need = h.total_bytes()?;
    if buf.len() < need {
        return Err(FrameError::Truncated {
            need,
            have: buf.len(),
        });
    }
    if pixels_bgra.len() < h.pixel_bytes()? {
        return Err(FrameError::Truncated {
            need: h.pixel_bytes()?,
            have: pixels_bgra.len(),
        });
    }
    let mut writing = h;
    writing.sequence = h.sequence | 1;
    writing.encode(buf)?;
    buf[FRAME_HEADER_LEN..need].copy_from_slice(&pixels_bgra[..h.pixel_bytes()?]);
    h.encode(buf)?;
    Ok(h)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CropRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Crop a window rectangle out of a shared frame into `dst`
/// (dst_stride bytes/row). Negative origin clamps by intersection:
/// the destination offset shifts, pixels never slide (the copy-box
/// cropper shifted the crop; fixed here). Pixels outside the frame
/// are left untouched in dst. Returns copied pixel count.
pub fn crop_frame(
    frame: &[u8],
    rect: CropRect,
    dst: &mut [u8],
    dst_stride: usize,
) -> Result<usize, FrameError> {
    let h = FrameHeader::decode(frame)?;
    if dst_stride < (rect.width as usize) * 4 {
        return Err(FrameError::BadStride);
    }
    // Intersection of rect with frame bounds, in frame coords.
    let x0 = rect.x.max(0);
    let y0 = rect.y.max(0);
    let x1 = (rect.x as i64 + rect.width as i64).min(h.width as i64);
    let y1 = (rect.y as i64 + rect.height as i64).min(h.height as i64);
    if x1 <= x0 as i64 || y1 <= y0 as i64 {
        return Ok(0);
    }
    let copy_w = (x1 - x0 as i64) as usize;
    let copy_h = (y1 - y0 as i64) as usize;
    let dst_x = (x0 - rect.x) as usize;
    let dst_y = (y0 - rect.y) as usize;
    let need_dst = dst_y
        .checked_add(copy_h)
        .and_then(|rows| rows.checked_mul(dst_stride))
        .ok_or(FrameError::Overflow)?;
    if dst.len() < need_dst {
        return Err(FrameError::Truncated {
            need: need_dst,
            have: dst.len(),
        });
    }
    for row in 0..copy_h {
        let src_off = FRAME_HEADER_LEN
            + (y0 as usize + row) * h.stride as usize
            + x0 as usize * 4;
        let dst_off = (dst_y + row) * dst_stride + dst_x * 4;
        dst[dst_off..dst_off + copy_w * 4]
            .copy_from_slice(&frame[src_off..src_off + copy_w * 4]);
    }
    Ok(copy_w * copy_h)
}

// ------------------------------------------------------------------
// wl_shm viewer buffer spec, matching existing ntview-wl:
// wl_shm_pool over memfd, XRGB8888 buffers, stride = width*4,
// double-buffered pool with per-buffer offsets. Copy-box viewer
// used Argb8888 SlotPool; both formats carried, XRGB is default
// because the NT desktop frame has no meaningful alpha.
// ------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WlShmSpec {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub format: PixelFormat,
    pub buffers: u32,
}

impl WlShmSpec {
    pub fn new(width: u32, height: u32, format: PixelFormat) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        Some(Self {
            width,
            height,
            stride: width.checked_mul(4)?,
            format,
            buffers: 2,
        })
    }
    pub fn buffer_bytes(&self) -> Option<usize> {
        (self.stride as usize).checked_mul(self.height as usize)
    }
    pub fn pool_bytes(&self) -> Option<usize> {
        self.buffer_bytes()?
            .checked_mul(self.buffers as usize)
    }
    pub fn buffer_offset(&self, index: u32) -> Option<usize> {
        if index >= self.buffers {
            return None;
        }
        self.buffer_bytes()?.checked_mul(index as usize)
    }
    /// wl_shm format enum value for create_buffer.
    pub fn wl_format(&self) -> u32 {
        self.format as u32
    }
}

// ------------------------------------------------------------------
// Guest-agent protocol dispatch shape (copy-box PodRequest /
// PodResponse, length-prefixed). Binary framing instead of JSON:
// no serde dependency, exact bytes testable. Transport (vsock /
// unix socket / pipe) is the caller's; dispatch never fakes a
// wired handler -- default handler errors honestly.
// ------------------------------------------------------------------

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum PodRequest {
    Ping,
    MountAppV { name: String },
    UnmountAppV { name: String },
    SyncUevIn { profile: String },
    SyncUevOut { profile: String },
    LaunchProcess { exe: String, args: Vec<String> },
    DropFiles { hwnd: u64, paths: Vec<String> },
    GetWindows,
    GetClipboardText,
    SetClipboardText { text: String },
    SendInput { hwnd: u64, msg: u32, wparam: u64, lparam: u64 },
    Shutdown,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct WindowInfo {
    pub hwnd: u64,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub title: String,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum PodResponse {
    Pong,
    Ok,
    Error { message: String },
    Windows { windows: Vec<WindowInfo> },
    ClipboardText { text: String },
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u16).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}
fn get_str(buf: &[u8], pos: &mut usize) -> Option<String> {
    let len = u16::from_le_bytes(buf.get(*pos..*pos + 2)?.try_into().ok()?) as usize;
    *pos += 2;
    let bytes = buf.get(*pos..*pos + len)?;
    *pos += len;
    String::from_utf8(bytes.to_vec()).ok()
}
fn put_strs(out: &mut Vec<u8>, v: &[String]) {
    out.extend_from_slice(&(v.len() as u16).to_le_bytes());
    for s in v {
        put_str(out, s);
    }
}
fn get_strs(buf: &[u8], pos: &mut usize) -> Option<Vec<String>> {
    let n = u16::from_le_bytes(buf.get(*pos..*pos + 2)?.try_into().ok()?) as usize;
    *pos += 2;
    let mut v = Vec::with_capacity(n);
    for _ in 0..n {
        v.push(get_str(buf, pos)?);
    }
    Some(v)
}

impl PodRequest {
    /// Frame: u32 LE payload length, then tag + fields.
    pub fn encode(&self) -> Vec<u8> {
        let mut p = Vec::new();
        match self {
            Self::Ping => p.push(0),
            Self::MountAppV { name } => {
                p.push(1);
                put_str(&mut p, name);
            }
            Self::UnmountAppV { name } => {
                p.push(2);
                put_str(&mut p, name);
            }
            Self::SyncUevIn { profile } => {
                p.push(3);
                put_str(&mut p, profile);
            }
            Self::SyncUevOut { profile } => {
                p.push(4);
                put_str(&mut p, profile);
            }
            Self::LaunchProcess { exe, args } => {
                p.push(5);
                put_str(&mut p, exe);
                put_strs(&mut p, args);
            }
            Self::DropFiles { hwnd, paths } => {
                p.push(6);
                p.extend_from_slice(&hwnd.to_le_bytes());
                put_strs(&mut p, paths);
            }
            Self::GetWindows => p.push(7),
            Self::GetClipboardText => p.push(8),
            Self::SetClipboardText { text } => {
                p.push(9);
                put_str(&mut p, text);
            }
            Self::SendInput {
                hwnd,
                msg,
                wparam,
                lparam,
            } => {
                p.push(10);
                p.extend_from_slice(&hwnd.to_le_bytes());
                p.extend_from_slice(&msg.to_le_bytes());
                p.extend_from_slice(&wparam.to_le_bytes());
                p.extend_from_slice(&lparam.to_le_bytes());
            }
            Self::Shutdown => p.push(11),
        }
        let mut out = (p.len() as u32).to_le_bytes().to_vec();
        out.extend_from_slice(&p);
        out
    }
    /// Decode one frame; returns (request, bytes consumed).
    pub fn decode(buf: &[u8]) -> Option<(Self, usize)> {
        let len = u32::from_le_bytes(buf.get(0..4)?.try_into().ok()?) as usize;
        let p = buf.get(4..4 + len)?;
        let mut pos = 1usize;
        let req = match *p.first()? {
            0 => Self::Ping,
            1 => Self::MountAppV {
                name: get_str(p, &mut pos)?,
            },
            2 => Self::UnmountAppV {
                name: get_str(p, &mut pos)?,
            },
            3 => Self::SyncUevIn {
                profile: get_str(p, &mut pos)?,
            },
            4 => Self::SyncUevOut {
                profile: get_str(p, &mut pos)?,
            },
            5 => Self::LaunchProcess {
                exe: get_str(p, &mut pos)?,
                args: get_strs(p, &mut pos)?,
            },
            6 => {
                let hwnd = u64::from_le_bytes(p.get(pos..pos + 8)?.try_into().ok()?);
                pos += 8;
                Self::DropFiles {
                    hwnd,
                    paths: get_strs(p, &mut pos)?,
                }
            }
            7 => Self::GetWindows,
            8 => Self::GetClipboardText,
            9 => Self::SetClipboardText {
                text: get_str(p, &mut pos)?,
            },
            10 => {
                let hwnd = u64::from_le_bytes(p.get(pos..pos + 8)?.try_into().ok()?);
                let msg = u32::from_le_bytes(p.get(pos + 8..pos + 12)?.try_into().ok()?);
                let wparam =
                    u64::from_le_bytes(p.get(pos + 12..pos + 20)?.try_into().ok()?);
                let lparam =
                    u64::from_le_bytes(p.get(pos + 20..pos + 28)?.try_into().ok()?);
                Self::SendInput {
                    hwnd,
                    msg,
                    wparam,
                    lparam,
                }
            }
            11 => Self::Shutdown,
            _ => return None,
        };
        Some((req, 4 + len))
    }
}

pub trait PodHandler {
    fn handle(&mut self, req: &PodRequest) -> PodResponse;
}

/// Honest default: Ping answers, everything else is not wired yet.
/// Real handlers (App-V mount, UE-V sync, clipboard, windows list)
/// plug in behind this trait; none are faked here.
pub struct NotWiredHandler;
impl PodHandler for NotWiredHandler {
    fn handle(&mut self, req: &PodRequest) -> PodResponse {
        match req {
            PodRequest::Ping => PodResponse::Pong,
            other => PodResponse::Error {
                message: format!("not wired in pod-weave yet: {other:?}"),
            },
        }
    }
}

pub fn dispatch<H: PodHandler>(handler: &mut H, frame: &[u8]) -> Option<(PodResponse, usize)> {
    let (req, used) = PodRequest::decode(frame)?;
    Some((handler.handle(&req), used))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_frame() -> Vec<u8> {
        // 4x3, pixel (x,y) = B=x*10, G=y*20, R=99, X=255
        let mut px = Vec::new();
        for y in 0..3u8 {
            for x in 0..4u8 {
                px.extend_from_slice(&[x * 10, y * 20, 99, 255]);
            }
        }
        let mut buf = vec![0u8; FRAME_HEADER_LEN + px.len()];
        write_frame(&mut buf, 42, 4, 3, PixelFormat::Xrgb8888, &px).unwrap();
        buf
    }

    #[test]
    fn frame_header_roundtrip_and_seqlock() {
        let buf = test_frame();
        let h = FrameHeader::decode(&buf).unwrap();
        assert_eq!(h.sequence, 42);
        assert_eq!((h.width, h.height, h.stride), (4, 3, 16));
        assert_eq!(h.format, PixelFormat::Xrgb8888);
        // Odd sequence = writer mid-frame, rejected.
        let mut odd = buf.clone();
        odd[4] = 43;
        assert_eq!(
            FrameHeader::decode(&odd),
            Err(FrameError::WriterMidFrame(43))
        );
        // Bad magic / truncated rejected, never guessed.
        let mut bad = buf.clone();
        bad[0] = 0;
        assert!(matches!(FrameHeader::decode(&bad), Err(FrameError::BadMagic(_))));
        assert!(matches!(
            FrameHeader::decode(&buf[..buf.len() - 4]),
            Err(FrameError::Truncated { .. })
        ));
    }

    #[test]
    fn crop_pixels_exact_including_negative_origin() {
        let buf = test_frame();
        // Interior crop x=1,y=1,w=2,h=2
        let mut dst = vec![0u8; 2 * 4 * 2];
        let n = crop_frame(
            &buf,
            CropRect { x: 1, y: 1, width: 2, height: 2 },
            &mut dst,
            8,
        )
        .unwrap();
        assert_eq!(n, 4);
        assert_eq!(&dst[0..4], &[10, 20, 99, 255]); // (1,1)
        assert_eq!(&dst[4..8], &[20, 20, 99, 255]); // (2,1)
        assert_eq!(&dst[8..12], &[10, 40, 99, 255]); // (1,2)
        // Negative origin: rect (-1,-1,3,3), frame pixel (0,0) must
        // land at dst (1,1), dst border untouched (0xEE sentinel).
        let mut dst2 = vec![0xEEu8; 3 * 4 * 3];
        let n2 = crop_frame(
            &buf,
            CropRect { x: -1, y: -1, width: 3, height: 3 },
            &mut dst2,
            12,
        )
        .unwrap();
        assert_eq!(n2, 4); // frame (0..2, 0..2)
        assert_eq!(&dst2[0..4], &[0xEE; 4]);
        let at = |x: usize, y: usize| &dst2[(y * 3 + x) * 4..(y * 3 + x) * 4 + 4];
        assert_eq!(at(1, 1), &[0, 0, 99, 255]);
        assert_eq!(at(2, 1), &[10, 0, 99, 255]);
        assert_eq!(at(1, 2), &[0, 20, 99, 255]);
        // Fully outside: zero copied, no error, dst untouched.
        let mut dst3 = vec![0xEEu8; 16];
        assert_eq!(
            crop_frame(&buf, CropRect { x: 100, y: 0, width: 2, height: 2 }, &mut dst3, 8)
                .unwrap(),
            0
        );
        assert!(dst3.iter().all(|b| *b == 0xEE));
    }

    #[test]
    fn wl_shm_spec_matches_ntview() {
        let s = WlShmSpec::new(1280, 720, PixelFormat::Xrgb8888).unwrap();
        assert_eq!(s.stride, 5120);
        assert_eq!(s.wl_format(), 1);
        assert_eq!(s.buffer_bytes(), Some(5120 * 720));
        assert_eq!(s.pool_bytes(), Some(5120 * 720 * 2));
        assert_eq!(s.buffer_offset(1), Some(5120 * 720));
        assert_eq!(s.buffer_offset(2), None);
        assert_eq!(WlShmSpec::new(0, 720, PixelFormat::Argb8888), None);
        assert_eq!(PixelFormat::Argb8888 as u32, 0);
    }

    #[test]
    fn protocol_roundtrip_and_honest_dispatch() {
        let reqs = vec![
            PodRequest::Ping,
            PodRequest::MountAppV { name: "WordPad".into() },
            PodRequest::SyncUevOut { profile: "Mikal Walton".into() },
            PodRequest::LaunchProcess {
                exe: "notepad.exe".into(),
                args: vec!["a.txt".into()],
            },
            PodRequest::DropFiles {
                hwnd: 0x200fe,
                paths: vec!["C:\\users\\mikal\\a.txt".into()],
            },
            PodRequest::SendInput { hwnd: 7, msg: 0x0201, wparam: 1, lparam: 2 },
            PodRequest::Shutdown,
        ];
        let mut stream = Vec::new();
        for r in &reqs {
            stream.extend_from_slice(&r.encode());
        }
        let mut off = 0;
        for r in &reqs {
            let (got, used) = PodRequest::decode(&stream[off..]).unwrap();
            assert_eq!(&got, r);
            off += used;
        }
        assert_eq!(off, stream.len());
        let mut h = NotWiredHandler;
        let (resp, _) = dispatch(&mut h, &PodRequest::Ping.encode()).unwrap();
        assert_eq!(resp, PodResponse::Pong);
        let (resp, _) =
            dispatch(&mut h, &PodRequest::MountAppV { name: "X".into() }.encode()).unwrap();
        assert!(matches!(resp, PodResponse::Error { .. }));
    }
}
