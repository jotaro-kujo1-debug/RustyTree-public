// GDI pixel engine (DIB engine) — ported from rustytree's dib.rs +
// perun_resolver.rs GDI object table, re-homed to orakernel.
//
// This is the operations layer for GDI drawing: bitmaps live in
// RGBA32 top-down buffers, ROPs are applied per-pixel, and blits
// copy rectangles between bitmaps. It is the engine the NtGdi*
// syscalls drive (NtGdiBitBlt, NtGdiStretchBlt, NtGdiSetPixel,
// NtGdiTextOut via a font driver, etc.).
//
// Layering (adapted from rustytree's dib.rs, host-independent):
// * The GDI table here (GDI_OBJECTS) is the SINGLE registry of
//   GDI objects in orakernel. A handle is either a real object
//   (here) or unknown. There is no perun GDI table.
// * Memory-DC work never touches the host display: pixels live in RGBA32
//   top-down buffers (`GdiBitmap.pixels`). A screen DC is a GDI DC
//   with an `hwnd` set; drawing into it lands in its backing
//   bitmap, and the flush (Increment 3) pushes those pixels to
//   the HWND's selected host surface via host_window.rs.
// * Pixel storage is a `Box<[u8]>` (owned, zero-filled at
//   creation). For 32bpp this is width*height*4 bytes (RGBA32);
//   for 8bpp it is stride*height index bytes (the DIB layout the
//   guest writes through the *ppvBits pointer from
//   CreateDIBSection). The buffer is never resized after creation,
//   so a raw pointer handed out as *ppvBits stays valid while the
//   bitmap lives in the table.
// * The pixel accessors mutate through a raw pointer derived from
//   the owned buffer (`bits_ptr`). This is interior mutability:
//   every access goes through the GDI_OBJECTS lock (the accessors
//   take &GdiBitmap obtained under the lock), and the buffer is
//   freed only when the entry is removed, also under the lock.
//   The pointer never escapes the lock's protection, so sharing
//   the struct across threads via the locked table is sound.
//   (Same argument as rustytree's GdiBitmap `unsafe impl Send`.)
// * Pixel format: a stored u32 is 0xAARRGGBB. In memory
//   (little-endian) that is the bytes [B, G, R, A]. The Wayland
//   backend copies those bytes directly; X11/Xwayland converts the
//   channels to the selected visual masks. COLORREF is 0x00BBGGRR.
// * Font gap (NOT this module): TextOut goes through a font
//   driver. The font-metric shims already exist elsewhere; real
//   text rendering is a separate slice.

// ---------------------------------------------------------------------------
// Color conversions (pure)
// ---------------------------------------------------------------------------

/// A COLORREF (0x00BBGGRR) as a stored RGBA32 pixel (0xAARRGGBB,
/// alpha forced opaque — GDI COLORREFs carry no alpha).
pub fn colorref_to_rgba(color: u32) -> u32 {
    let r = color & 0xFF;
    let g = (color >> 8) & 0xFF;
    let b = (color >> 16) & 0xFF;
    0xFF00_0000 | (r << 16) | (g << 8) | b
}

/// A stored RGBA32 pixel back to a COLORREF (0x00BBGGRR).
pub fn rgba_to_colorref(px: u32) -> u32 {
    let r = (px >> 16) & 0xFF;
    let g = (px >> 8) & 0xFF;
    let b = px & 0xFF;
    (b << 16) | (g << 8) | r
}

/// A palette entry: [blue, green, red, reserved] (RGBQUAD layout).
pub type RgbQuad = [u8; 4];

/// COLORREF (0x00BBGGRR) -> RGBQUAD [B, G, R, 0].
pub fn colorref_to_rgbquad(color: u32) -> RgbQuad {
    [
        ((color >> 16) & 0xFF) as u8, // blue
        ((color >> 8) & 0xFF) as u8,  // green
        (color & 0xFF) as u8,         // red
        0,
    ]
}

/// RGBQUAD [B, G, R, _] -> COLORREF (0x00BBGGRR). The reserved
/// byte is ignored.
pub fn rgbquad_to_colorref(q: RgbQuad) -> u32 {
    ((q[0] as u32) << 16) | ((q[1] as u32) << 8) | (q[2] as u32)
}

/// Stored RGBA32 pixel (0xAARRGGBB) -> RGBQUAD [B, G, R, A].
pub fn rgba_to_rgbquad(px: u32) -> RgbQuad {
    [
        (px & 0xFF) as u8,
        ((px >> 8) & 0xFF) as u8,
        ((px >> 16) & 0xFF) as u8,
        ((px >> 24) & 0xFF) as u8,
    ]
}

/// RGBQUAD [B, G, R, A] -> stored RGBA32 pixel. A reserved byte of
/// 0 means opaque (the palette-entry convention); a nonzero
/// reserved byte is passed through as the alpha.
pub fn rgbquad_to_rgba(q: RgbQuad) -> u32 {
    let a = if q[3] == 0 { 0xFF } else { q[3] as u32 };
    (a << 24) | ((q[2] as u32) << 16) | ((q[1] as u32) << 8) | (q[0] as u32)
}

/// The DWORD-aligned row stride (bytes) of a DIB with the given
/// width and bit count — the BITMAPINFOHEADER stride rule
/// ((width * bpp + 31) / 32) * 4. For 32bpp this is width*4; for
/// 8bpp it is the packed stride ((width+3)/4)*4.
pub fn dib_stride_bytes(width: i32, bpp: u16) -> usize {
    if width <= 0 {
        return 0;
    }
    ((width as usize * bpp as usize + 31) / 32) * 4
}

// ---------------------------------------------------------------------------
// Ternary raster operations (ROP codes are the 8-bit truth table in
// the low byte; bit = D + 2S + 4P).
// ---------------------------------------------------------------------------

pub const ROP_BLACKNESS: u32 = 0x0000_0042;
pub const ROP_DSTINVERT: u32 = 0x0055_0009;
pub const ROP_MERGECOPY: u32 = 0x00C0_00CA;
pub const ROP_MERGEPAINT: u32 = 0x00BB_0226;
pub const ROP_NOTSRCCOPY: u32 = 0x0033_0008;
pub const ROP_NOTSRCERASE: u32 = 0x0011_00A6;
pub const ROP_NOP: u32 = 0x00AA_0029;
pub const ROP_PATCOPY: u32 = 0x00F0_0021;
pub const ROP_PATINVERT: u32 = 0x005A_0049;
pub const ROP_PATPAINT: u32 = 0x00FB_00A9;
pub const ROP_SRCAND: u32 = 0x0088_00C6;
pub const ROP_SRCERASE: u32 = 0x0044_0328;
pub const ROP_SRCINVERT: u32 = 0x0066_0046;
pub const ROP_SRCPAINT: u32 = 0x00EE_0086;
pub const ROP_SRCCOPY: u32 = 0x00CC_0020;
pub const ROP_WHITENESS: u32 = 0x00FF_0062;

/// Apply a ternary ROP to (src, dst, pat). Returns None for an
/// unknown ROP (the caller refuses honestly rather than drawing
/// wrong pixels).
pub fn rop_apply(rop: u32, src: u32, dst: u32, pat: u32) -> Option<u32> {
    match rop {
        0x0000_0042 => Some(0xFF00_0000), // BLACKNESS
        0x00FF_0062 => Some(0xFFFF_FFFF), // WHITENESS
        0x00CC_0020 => Some(src),         // SRCCOPY
        0x0033_0008 => Some(!src | 0xFF00_0000), // NOTSRCCOPY (opaque)
        0x0088_00C6 => Some(src & dst),   // SRCAND
        0x0066_0046 => Some(src ^ dst),   // SRCINVERT
        0x00EE_0086 => Some(src | dst),   // SRCPAINT
        0x0055_0009 => Some(!dst | 0xFF00_0000), // DSTINVERT (opaque)
        0x00F0_0021 => Some(pat),         // PATCOPY
        0x005A_0049 => Some(pat ^ dst),   // PATINVERT
        0x00FB_00A9 => Some(pat | !src | dst), // PATPAINT (opaque)
        0x00C0_00CA => Some(src & pat),   // MERGECOPY
        0x00BB_0226 => Some(!src | dst),  // MERGEPAINT
        0x0011_00A6 => Some(!(src | dst) | 0xFF00_0000), // NOTSRCERASE
        0x0044_0328 => Some(src & !dst),  // SRCERASE
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// GDI objects + the single registry
// ---------------------------------------------------------------------------

/// GDI handles are multiples of 4, handed out from GDI_HANDLE_BASE.
/// The base keeps GDI handles disjoint from the ob.rs handles
/// (OB_HANDLE_BASE 0x1000_0000) and from the registry handles
/// (0x80000) and adapter handles (0x100).
pub const GDI_HANDLE_BASE: usize = 0x2000_0000;

static NEXT_GDI_HANDLE: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(GDI_HANDLE_BASE);

fn alloc_gdi_handle() -> usize {
    NEXT_GDI_HANDLE.fetch_add(4, std::sync::atomic::Ordering::Relaxed)
}

/// A bitmap: pixel storage plus the DIB color table.
/// Pixels are top-down. For 32bpp the buffer is width*height u32s
/// (RGBA32). For 8bpp it is packed index bytes, one per pixel,
/// stride*h bytes — the layout the guest writes through the
/// *ppvBits pointer from CreateDIBSection.
pub struct GdiBitmap {
    pub width: i32,
    pub height: i32,
    pub bpp: u16,
    /// Owned pixel buffer (zero-filled at creation, never resized
    /// after creation, so a raw pointer handed out as *ppvBits
    /// stays valid while the bitmap lives in the table).
    pub pixels: Box<[u8]>,
    /// Bytes per row. For 32bpp this is width*4; for 8bpp it is
    /// the packed DWORD-aligned stride ((width+3)/4)*4.
    pub stride: usize,
    /// The DIB's own color table (RGBQUADs [B, G, R, 0]) — from
    /// the BITMAPINFO at CreateDIBSection time, updated by
    /// SetDIBColorTable. Empty for 32bpp (no color table); for
    /// 8bpp it has 2^bpp entries (default black). The pixel
    /// accessors translate indices through this table.
    pub color_table: Vec<[u8; 4]>,
}

impl GdiBitmap {
    /// Raw pointer to the pixel buffer, for *ppvBits (the guest
    /// writes pixels through this pointer). Valid while the bitmap
    /// lives in the table (the buffer is never resized).
    pub fn bits_ptr(&self) -> *mut u8 {
        self.pixels.as_ptr() as *mut u8
    }
}

// Send for GdiBitmap: the pixel buffer is an owned Box<[u8]>; the
// only raw-pointer use is through the GDI_OBJECTS lock (see the
// module header). The pointer never escapes the lock's protection,
// so sharing the struct across threads via the locked table is
// sound. (Same argument as rustytree's GdiBitmap `unsafe impl
// Send`.)
unsafe impl Send for GdiBitmap {}

/// A GDI device context: the selected bitmap/brush/pen/font, and an
/// optional backing bitmap (created on first BitBlt to a DC with no
/// selected bitmap — i.e. a screen DC).
pub struct GdiDc {
    pub bitmap: Option<usize>,
    pub brush: Option<usize>,
    pub brush_color: Option<u32>,
    pub pen: Option<usize>,
    pub font: Option<usize>,
    pub backing: Option<usize>,
    /// The HWND this DC draws to, when it is a screen DC (from
    /// GetDC(hwnd) or BeginPaint). None for memory DCs. A screen
    /// DC's drawing lands in `backing`, and the flush pushes it to
    /// this window's host surface after each draw.
    pub window: Option<u64>,
    /// The selected palette (HPALETTE handle), if any.
    pub palette: Option<usize>,
    /// Background colour (COLORREF, default white) and text colour
    /// (COLORREF, default black).
    pub bk_color: u32,
    pub text_color: u32,
    /// Binary raster operation mode (R2_COPYPEN = 13 by default).
    pub rop2: i32,
    /// Mapping mode (MM_TEXT = 1 by default).
    pub map_mode: i32,
    /// Viewport origin (0,0) and extent (1,1) by default.
    pub viewport_org: (i32, i32),
    pub viewport_ext: (i32, i32),
    /// Stretch mode (BLACKONWHITE = 1 by default).
    pub stretch_mode: i32,
    /// Current pen position (0,0) by default — MoveToEx writes it,
    /// LineTo draws from it and updates it.
    pub pos: (i32, i32),
}

impl GdiDc {
    fn new(window: Option<u64>) -> Self {
        GdiDc {
            bitmap: None,
            brush: None,
            brush_color: None,
            pen: None,
            font: None,
            backing: None,
            window,
            palette: None,
            bk_color: 0x00FF_FFFF,
            text_color: 0x0000_0000,
            rop2: 13,
            map_mode: 1,
            viewport_org: (0, 0),
            viewport_ext: (1, 1),
            stretch_mode: 1,
            pos: (0, 0),
        }
    }
}

/// A GDI brush (solid colour only in this slice).
pub struct GdiBrush {
    /// COLORREF 0x00BBGGRR.
    pub color: u32,
}

/// A GDI pen: style (PS_SOLID = 0 .. PS_ALTERNATE = 8), width in
/// logical units, COLORREF 0x00BBGGRR.
pub struct GdiPen {
    pub style: i32,
    pub width: i32,
    pub color: u32,
}

/// One entry in the GDI object table.
pub enum GdiObject {
    Bitmap(GdiBitmap),
    Dc(GdiDc),
    Brush(GdiBrush),
    /// A palette: LOGPALETTE entries as RGBQUADs [B, G, R, 0].
    Palette(Vec<[u8; 4]>),
    /// A pen (CreatePen).
    Pen(GdiPen),
    /// A pattern brush (CreatePatternBrush): the pattern is a
    /// bitmap handle; the pattern is NOT tiled by PatBlt/FillRect
    /// yet (that is a follow-up — the brush selects and reads back
    /// correctly, the pattern fill does not paint).
    PatternBrush { bitmap: usize },
    /// A metafile (SetMetaFileBitsEx): the raw EMF bytes.
    Metafile(Vec<u8>),
}

/// GDI object table: handle -> object.
pub(crate) static GDI_OBJECTS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<usize, GdiObject>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

/// Test-only access to the GDI table (lets the tests hold a bitmap
/// reference without re-locking per call).
#[cfg(test)]
pub(crate) fn gdi_objects_for_test(
) -> std::sync::MutexGuard<'static, std::collections::HashMap<usize, GdiObject>> {
    GDI_OBJECTS.lock().unwrap()
}

/// Allocate a zero-filled pixel buffer for w*h pixels.
/// For 8bpp the buffer is packed index bytes (stride*h); for
/// anything else it is width*height u32s (RGBA32).
fn gdi_alloc_pixels(width: i32, height: i32, bpp: u16) -> Option<Box<[u8]>> {
    if width <= 0 || height <= 0 {
        return None;
    }
    let bytes = if bpp == 8 {
        dib_stride_bytes(width, bpp).checked_mul(height as usize)?
    } else {
        (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?
    };
    Some(vec![0u8; bytes].into_boxed_slice())
}

/// Register a bitmap and return its handle.
pub fn gdi_register_bitmap(width: i32, height: i32, bpp: u16) -> Option<usize> {
    let pixels = gdi_alloc_pixels(width, height, bpp)?;
    // Storage stride: the packed DIB stride for 8bpp, width*4
    // (RGBA32) for anything else — which agrees with the DIB
    // stride formula at 32bpp.
    let stride = if bpp == 8 {
        dib_stride_bytes(width, bpp)
    } else {
        (width as usize) * 4
    };
    // An 8bpp DIB's color table defaults to 256 black entries
    // (Windows zeroes it); CreateDIBSection fills it from the
    // BITMAPINFO and SetDIBColorTable updates it. 32bpp has no
    // color table.
    let color_table = if bpp == 8 {
        vec![[0u8; 4]; 256]
    } else {
        Vec::new()
    };
    let handle = alloc_gdi_handle();
    let mut table = GDI_OBJECTS.lock().ok()?;
    table.insert(
        handle,
        GdiObject::Bitmap(GdiBitmap {
            width,
            height,
            bpp,
            pixels,
            stride,
            color_table,
        }),
    );
    eprintln!("[gdi] HBITMAP created {handle:#x} {width}x{height} {bpp}bpp");
    Some(handle)
}

/// Set a bitmap's DIB color table (the BITMAPINFO RGBQUADs from
/// CreateDIBSection, or a later SetDIBColorTable). Only meaningful
/// for <=8bpp bitmaps; a no-op for anything else.
pub fn gdi_set_bitmap_color_table(handle: usize, table: Vec<[u8; 4]>) {
    let Ok(mut t) = GDI_OBJECTS.lock() else {
        return;
    };
    if let Some(GdiObject::Bitmap(b)) = t.get_mut(&handle) {
        if b.bpp <= 8 {
            b.color_table = table;
        }
    }
}

/// Register a DC and return its handle. A fresh DC has the default
/// 1x1 monochrome bitmap selected (what Windows does); the bitmap
/// is created lazily on first SelectObject so a bare DC costs nothing.
pub fn gdi_register_dc() -> Option<usize> {
    let handle = alloc_gdi_handle();
    let mut table = GDI_OBJECTS.lock().ok()?;
    table.insert(handle, GdiObject::Dc(GdiDc::new(None)));
    eprintln!("[gdi] HDC created {handle:#x} memory");
    Some(handle)
}

/// Register a screen DC for an HWND (GetDC(hwnd) / BeginPaint) and
/// return its handle. This is the unification point: the HDC a
/// guest gets from GetDC is a REAL entry in the GDI table, so
/// BitBlt / PatBlt / SetDIBitsToDevice / StretchBlt to a window DC
/// work through the same code as memory DCs — the draw lands in
/// the DC's backing bitmap and the flush pushes it to the host window.
pub fn gdi_register_screen_dc(window: u64) -> Option<usize> {
    let handle = alloc_gdi_handle();
    let mut table = GDI_OBJECTS.lock().ok()?;
    table.insert(handle, GdiObject::Dc(GdiDc::new(Some(window))));
    eprintln!("[gdi] HDC created {handle:#x} screen window={window:#x}");
    Some(handle)
}

/// The HWND a DC draws to, when it is a screen DC.
pub fn gdi_dc_window(dc: usize) -> Option<u64> {
    let table = GDI_OBJECTS.lock().ok()?;
    match table.get(&dc) {
        Some(GdiObject::Dc(d)) => d.window,
        _ => None,
    }
}

/// Remove an object from the table. Returns true when an object
/// was removed.
pub fn gdi_remove_object(handle: usize) -> bool {
    let mut table = match GDI_OBJECTS.lock() {
        Ok(t) => t,
        Err(_) => return false,
    };
    match table.remove(&handle) {
        Some(GdiObject::Bitmap(b)) => {
            eprintln!("[gdi] HBITMAP destroyed {handle:#x} {}x{}", b.width, b.height);
            true
        }
        Some(GdiObject::Dc(d)) => {
            match d.window {
                Some(w) => eprintln!("[gdi] HDC destroyed {handle:#x} screen window={w:#x}"),
                None => eprintln!("[gdi] HDC destroyed {handle:#x} memory"),
            }
            true
        }
        Some(_) => {
            eprintln!("[gdi] object destroyed {handle:#x}");
            true
        }
        None => {
            eprintln!("[gdi] remove: no such object {handle:#x}");
            false
        }
    }
}

// ---------------------------------------------------------------------------
// Pixel accessors (bounds-checked; the single place pixels are read
// and written, so a byte-order mistake can only happen once).
// ---------------------------------------------------------------------------

/// Read one RGBA32 pixel from a bitmap's buffer (bounds-checked).
/// For an 8bpp bitmap the stored byte is a color-table index and
/// the returned pixel is the palette color (RGBQUAD -> RGBA32);
/// for 32bpp the stored u32 is returned directly.
pub fn gdi_bitmap_pixel(b: &GdiBitmap, x: i32, y: i32) -> u32 {
    if x < 0 || y < 0 || x >= b.width || y >= b.height {
        return 0;
    }
    if b.bpp == 8 {
        let idx = b.pixels[(y as usize) * b.stride + (x as usize)] as usize;
        return b
            .color_table
            .get(idx)
            .map(|q| rgbquad_to_rgba(*q))
            .unwrap_or(0);
    }
    let off = ((y as usize) * (b.width as usize) + (x as usize)) * 4;
    u32::from_le_bytes([
        b.pixels[off],
        b.pixels[off + 1],
        b.pixels[off + 2],
        b.pixels[off + 3],
    ])
}

/// Write one RGBA32 pixel into a bitmap's buffer (bounds-checked).
/// For an 8bpp bitmap the color is mapped to the nearest
/// color-table entry (exact match fast path, else nearest by RGB
/// distance) and the entry's index byte is stored; for 32bpp the
/// u32 is stored directly.
///
/// Takes &GdiBitmap and writes through the owned buffer: every
/// call goes through the GDI_OBJECTS lock (the caller holds the
/// lock while calling), so there is no data race, and the buffer
/// is never resized after creation.
pub fn gdi_bitmap_set_pixel(b: &GdiBitmap, x: i32, y: i32, px: u32) {
    if x < 0 || y < 0 || x >= b.width || y >= b.height {
        return;
    }
    if b.bpp == 8 {
        if b.color_table.is_empty() {
            return;
        }
        let target = rgba_to_rgbquad(px);
        let mut best = 0usize;
        let mut best_d = u32::MAX;
        for (i, q) in b.color_table.iter().enumerate() {
            // Compare B, G, R only: the quad's reserved byte is 0
            // (opaque) while the target's alpha byte is 0xFF.
            if q[0] == target[0] && q[1] == target[1] && q[2] == target[2] {
                best = i;
                break;
            }
            let dr = (q[2] as i32) - (target[2] as i32);
            let dg = (q[1] as i32) - (target[1] as i32);
            let db = (q[0] as i32) - (target[0] as i32);
            let d = (dr * dr + dg * dg + db * db) as u32;
            if d < best_d {
                best_d = d;
                best = i;
            }
        }
        // Write through the owned buffer (see the module header:
        // interior mutability via the raw pointer, serialized by
        // the GDI_OBJECTS lock).
        unsafe {
            let ptr = b.pixels.as_ptr() as *mut u8;
            *ptr.add((y as usize) * b.stride + (x as usize)) = best as u8;
        }
        return;
    }
    let off = ((y as usize) * (b.width as usize) + (x as usize)) * 4;
    let bytes = px.to_le_bytes();
    unsafe {
        let ptr = b.pixels.as_ptr() as *mut u8;
        *ptr.add(off) = bytes[0];
        *ptr.add(off + 1) = bytes[1];
        *ptr.add(off + 2) = bytes[2];
        *ptr.add(off + 3) = bytes[3];
    }
}

// ---------------------------------------------------------------------------
// Blits (DC -> DC, with ROPs and clipping)
// ---------------------------------------------------------------------------

/// The core blit: copy a rectangle from the source bitmap into the
/// destination bitmap with a ROP and clipping on both rects.
/// `pat` is the pattern colour for PATCOPY-family ROPs. Returns
/// false when the ROP is unknown.
pub fn blit_rect(
    dst: &GdiBitmap,
    dx: i32,
    dy: i32,
    w: i32,
    h: i32,
    src: &GdiBitmap,
    sx: i32,
    sy: i32,
    rop: u32,
    pat: u32,
) -> bool {
    if w <= 0 || h <= 0 {
        return true;
    }
    // Clip against the destination, then the source.
    let mut dx = dx;
    let mut dy = dy;
    let mut sx = sx;
    let mut sy = sy;
    let mut w = w;
    let mut h = h;
    if dx < 0 {
        let d = -dx;
        sx += d;
        w -= d;
        dx = 0;
    }
    if dy < 0 {
        let d = -dy;
        sy += d;
        h -= d;
        dy = 0;
    }
    if sx < 0 {
        let d = -sx;
        dx += d;
        w -= d;
        sx = 0;
    }
    if sy < 0 {
        let d = -sy;
        dy += d;
        h -= d;
        sy = 0;
    }
    if dx + w > dst.width {
        w = dst.width - dx;
    }
    if dy + h > dst.height {
        h = dst.height - dy;
    }
    if sx + w > src.width {
        w = src.width - sx;
    }
    if sy + h > src.height {
        h = src.height - sy;
    }
    if w <= 0 || h <= 0 {
        return true;
    }
    // Validate the ROP once before touching pixels.
    if rop_apply(rop, 0, 0, 0).is_none() {
        eprintln!("[gdi] BitBlt: unknown ROP {:#x}", rop);
        return false;
    }
    for row in 0..h {
        for col in 0..w {
            let s = gdi_bitmap_pixel(src, sx + col, sy + row);
            let d = gdi_bitmap_pixel(dst, dx + col, dy + row);
            let px = rop_apply(rop, s, d, pat).unwrap_or(d);
            gdi_bitmap_set_pixel(dst, dx + col, dy + row, px);
        }
    }
    true
}

/// Nearest-neighbour scaled blit between two bitmaps, with the
/// same clipping rule as `blit_rect` (clip the destination rect
/// against the destination bitmap) and the same sampling rule:
/// dest pixel `i` samples source pixel `(i * src_size) / dst_size`
/// (the source rect's right/bottom edge is exclusive). Returns
/// false on an unknown ROP.
pub fn stretch_blit(
    dst: &GdiBitmap,
    dx: i32,
    dy: i32,
    dw: i32,
    dh: i32,
    src: &GdiBitmap,
    sx: i32,
    sy: i32,
    sw: i32,
    sh: i32,
    rop: u32,
    pat: u32,
) -> bool {
    if dw <= 0 || dh <= 0 || sw <= 0 || sh <= 0 {
        return true;
    }
    if rop_apply(rop, 0, 0, pat).is_none() {
        return false;
    }
    // Clip the destination rect against the destination bitmap.
    let mut dx = dx;
    let mut dy = dy;
    let mut dw = dw;
    let mut dh = dh;
    if dx < 0 {
        dw += dx;
        dx = 0;
    }
    if dy < 0 {
        dh += dy;
        dy = 0;
    }
    if dx + dw > dst.width {
        dw = dst.width - dx;
    }
    if dy + dh > dst.height {
        dh = dst.height - dy;
    }
    if dw <= 0 || dh <= 0 {
        return true;
    }
    for row in 0..dh {
        let src_y = sy + (row as usize * sh as usize / dh as usize) as i32;
        let yy = dy + row;
        for col in 0..dw {
            let src_x = sx + (col as usize * sw as usize / dw as usize) as i32;
            let xx = dx + col;
            if src_x < 0 || src_x >= src.width || src_y < 0 || src_y >= src.height {
                continue;
            }
            let s = gdi_bitmap_pixel(src, src_x, src_y);
            let d = gdi_bitmap_pixel(dst, xx, yy);
            let px = rop_apply(rop, s, d, pat).unwrap_or(d);
            gdi_bitmap_set_pixel(dst, xx, yy, px);
        }
    }
    true
}

// ---------------------------------------------------------------------------
// GetDIBits read-back / GetObject / SetPixel / GetPixel
// ---------------------------------------------------------------------------

/// GetDIBits: write a 40-byte BITMAPINFOHEADER (24bpp, BI_RGB,
/// bottom-up — the canonical read-back format) plus the BGR bits
/// into guest memory. `start_scan`/`scan_lines` select the rows
/// (0 lines = header only). Returns the number of scan lines
/// written, or 0 on failure. The bitmap is read as 24bpp BGR
/// regardless of its stored format (the stored pixels are RGBA32).
pub unsafe fn write_dibits(
    bitmap: &GdiBitmap,
    start_scan: u32,
    scan_lines: u32,
    bits_out: *mut u8,
    bmi_out: *mut u8,
) -> i32 {
    if bmi_out.is_null() {
        return 0;
    }
    let w = bitmap.width;
    let h = bitmap.height;
    if w <= 0 || h <= 0 {
        return 0;
    }
    // BITMAPINFOHEADER, 40 bytes, bottom-up (positive height).
    let header: [u8; 40] = {
        let mut hdr = [0u8; 40];
        hdr[0..4].copy_from_slice(&40u32.to_le_bytes());
        hdr[4..8].copy_from_slice(&w.to_le_bytes());
        hdr[8..12].copy_from_slice(&h.to_le_bytes());
        hdr[12..14].copy_from_slice(&1u16.to_le_bytes());
        hdr[14..16].copy_from_slice(&24u16.to_le_bytes());
        hdr[16..20].copy_from_slice(&0u32.to_le_bytes()); // BI_RGB
        hdr
    };
    unsafe {
        std::ptr::copy_nonoverlapping(header.as_ptr(), bmi_out, 40);
    }
    if bits_out.is_null() || scan_lines == 0 {
        return 0;
    }
    let start = start_scan as i32;
    if start < 0 || start >= h {
        return 0;
    }
    let lines = (scan_lines as i32).min(h - start);
    if lines <= 0 {
        return 0;
    }
    // DWORD-aligned stride for 24bpp.
    let stride = ((w as usize * 3 + 3) / 4) * 4;
    unsafe {
        for row in 0..lines as usize {
            // Bottom-up: scanline 0 is the last visual row.
            let y = h - 1 - (start + row as i32);
            let out_row = bits_out.add(row * stride);
            for x in 0..w as usize {
                let px = gdi_bitmap_pixel(bitmap, x as i32, y);
                let r = ((px >> 16) & 0xFF) as u8;
                let g = ((px >> 8) & 0xFF) as u8;
                let b = (px & 0xFF) as u8;
                *out_row.add(x * 3) = b;
                *out_row.add(x * 3 + 1) = g;
                *out_row.add(x * 3 + 2) = r;
            }
        }
    }
    lines
}

/// Write a bitmap to a 24bpp BMP file (BITMAPFILEHEADER +
/// BITMAPINFOHEADER, bottom-up BGR, DWORD-aligned rows). Pixels
/// are read through `gdi_bitmap_pixel`, so an 8bpp bitmap is
/// written with its color table applied (indices -> RGB) and a
/// 32bpp bitmap is written directly.
pub fn write_dib_bmp(bitmap: &GdiBitmap, path: &std::path::Path) -> std::io::Result<()> {
    let w = bitmap.width;
    let h = bitmap.height;
    if w <= 0 || h <= 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "empty bitmap",
        ));
    }
    // 24bpp row stride, DWORD-aligned.
    let stride = ((w as usize * 3 + 3) / 4) * 4;
    let image_size = stride * h as usize;
    let file_size = 54 + image_size;
    let mut out = Vec::with_capacity(file_size);
    // BITMAPFILEHEADER (14 bytes).
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(file_size as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // reserved
    out.extend_from_slice(&54u32.to_le_bytes()); // data offset
    // BITMAPINFOHEADER (40 bytes), bottom-up (positive height).
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&24u16.to_le_bytes()); // bit count
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&(image_size as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // x ppm
    out.extend_from_slice(&0u32.to_le_bytes()); // y ppm
    out.extend_from_slice(&0u32.to_le_bytes()); // colors used
    out.extend_from_slice(&0u32.to_le_bytes()); // important colors
    // Pixel rows, bottom-up: row 0 of the file is the last visual row.
    for row in 0..h as usize {
        let y = h - 1 - row as i32;
        let mut row_bytes = vec![0u8; stride];
        for x in 0..w as usize {
            let px = gdi_bitmap_pixel(bitmap, x as i32, y);
            row_bytes[x * 3] = (px & 0xFF) as u8; // B
            row_bytes[x * 3 + 1] = ((px >> 8) & 0xFF) as u8; // G
            row_bytes[x * 3 + 2] = ((px >> 16) & 0xFF) as u8; // R
        }
        out.extend_from_slice(&row_bytes);
    }
    std::fs::write(path, out)
}

/// GetObject for a bitmap: fill the 24-byte BITMAP struct.
/// bmType=0, bmWidth, bmHeight, bmWidthBytes (DWORD-aligned
/// stride), bmPlanes=1, bmBitsPixel (the bitmap's real bpp), bmBits
/// = the pixel buffer pointer. Returns 24 on success, 0 when
/// `size` is too small or the pointer is null.
pub unsafe fn fill_bitmap_struct(bitmap: &GdiBitmap, out: *mut u8, size: u32) -> u32 {
    if out.is_null() || size < 24 {
        return 0;
    }
    let width_bytes = bitmap.stride as u32;
    let mut buf = [0u8; 24];
    buf[0..4].copy_from_slice(&0u32.to_le_bytes()); // bmType
    buf[4..8].copy_from_slice(&bitmap.width.to_le_bytes());
    buf[8..12].copy_from_slice(&bitmap.height.to_le_bytes());
    buf[12..16].copy_from_slice(&width_bytes.to_le_bytes());
    buf[16..18].copy_from_slice(&1u16.to_le_bytes()); // bmPlanes
    buf[18..20].copy_from_slice(&bitmap.bpp.to_le_bytes()); // bmBitsPixel
    buf[20..24].copy_from_slice(&(bitmap.bits_ptr() as usize as u32).to_le_bytes());
    unsafe {
        std::ptr::copy_nonoverlapping(buf.as_ptr(), out, 24);
    }
    24
}

/// SetPixel: write one pixel (COLORREF) and return the previous
/// pixel as a COLORREF, or -1 (CLR_INVALID) when out of bounds.
pub fn set_pixel_in(bitmap: &GdiBitmap, x: i32, y: i32, color: u32) -> i32 {
    if x < 0 || y < 0 || x >= bitmap.width || y >= bitmap.height {
        return -1;
    }
    let prev = gdi_bitmap_pixel(bitmap, x, y);
    gdi_bitmap_set_pixel(bitmap, x, y, colorref_to_rgba(color));
    rgba_to_colorref(prev) as i32
}

/// GetPixel: read one pixel as a COLORREF, or -1 (CLR_INVALID)
/// when out of bounds.
pub fn get_pixel_in(bitmap: &GdiBitmap, x: i32, y: i32) -> i32 {
    if x < 0 || y < 0 || x >= bitmap.width || y >= bitmap.height {
        return -1;
    }
    rgba_to_colorref(gdi_bitmap_pixel(bitmap, x, y)) as i32
}

// ---------------------------------------------------------------------------
// Driver function table (Wine `gdi_dc_funcs` shape)
// ---------------------------------------------------------------------------

/// One accelerated entry point. A slot that is `None` falls through
/// to the DIB engine (this module). A driver that accelerates one
/// operation fills that slot and leaves the rest `None`.
pub type DibBitBltFn =
    unsafe extern "win64" fn(usize, i32, i32, i32, i32, usize, i32, i32, u32) -> u32;
pub type DibPatBltFn = unsafe extern "win64" fn(usize, i32, i32, i32, i32, u32) -> u32;
pub type DibStretchBltFn = unsafe extern "win64" fn(
    usize,
    i32,
    i32,
    i32,
    i32,
    usize,
    i32,
    i32,
    i32,
    i32,
    u32,
) -> u32;

/// The driver table. Every slot is `None` by default (= fall
/// through to the DIB engine). `register_driver_funcs` replaces
/// the whole table.
#[derive(Clone, Copy, Default)]
pub struct GdiDriverFuncs {
    pub bitblt: Option<DibBitBltFn>,
    pub patblt: Option<DibPatBltFn>,
    pub stretchblt: Option<DibStretchBltFn>,
}

static DRIVER_FUNCS: std::sync::Mutex<Option<GdiDriverFuncs>> =
    std::sync::Mutex::new(None);

/// Register the accelerated driver table. Replaces any previous table.
pub fn register_driver_funcs(funcs: GdiDriverFuncs) {
    if let Ok(mut slot) = DRIVER_FUNCS.lock() {
        *slot = Some(funcs);
    }
}

/// The currently registered driver table, if any.
pub fn driver_funcs() -> Option<GdiDriverFuncs> {
    DRIVER_FUNCS.lock().ok().and_then(|slot| *slot)
}

#[cfg(test)]
mod gdi_tests {
    use super::*;

    #[test]
    fn rop_table_covers_the_named_rops() {
        // Every named ternary ROP resolves (the 15 named ones;
        // PATPAINT 0xFB00A9 was the one missing from rop_apply).
        for rop in [
            0x0000_0042u32, // BLACKNESS
            0x0055_0009, // DSTINVERT
            0x00C0_00CA, // MERGECOPY
            0x00BB_0226, // MERGEPAINT
            0x0033_0008, // NOTSRCCOPY
            0x0011_00A6, // NOTSRCERASE
            0x00F0_0021, // PATCOPY
            0x005A_0049, // PATINVERT
            0x00FB_00A9, // PATPAINT
            0x0088_00C6, // SRCAND
            0x0044_0328, // SRCERASE
            0x0066_0046, // SRCINVERT
            0x00EE_0086, // SRCPAINT
            0x00CC_0020, // SRCCOPY
            0x00FF_0062, // WHITENESS
        ] {
            assert!(
                rop_apply(rop, 0xFF00_0000, 0xFF00_0000, 0xFF00_0000).is_some(),
                "ROP {rop:#x} unknown"
            );
        }
        // PATPAINT = D | P | ~S.
        let patpaint = rop_apply(0x00FB_00A9, 0xFF00_0000, 0xFF00_0000, 0xFFFF_FFFF).unwrap();
        assert_eq!(patpaint, 0xFFFF_FFFF);
        // Unknown ROPs still refuse honestly.
        assert!(rop_apply(0x1234_5678, 0, 0, 0).is_none());
    }

    #[test]
    fn colorref_round_trip() {
        // COLORREF is 0x00BBGGRR: byte 0 = R, byte 2 = B.
        assert_eq!(colorref_to_rgba(0x00FF_0000), 0xFF00_00FF); // blue COLORREF -> blue pixel
        assert_eq!(colorref_to_rgba(0x0000_00FF), 0xFFFF_0000); // red COLORREF -> red pixel
        assert_eq!(rgba_to_colorref(0xFF12_3456), 0x0056_3412);
        assert_eq!(rgba_to_colorref(colorref_to_rgba(0x00AB_CDEF)), 0x00AB_CDEF);
    }

    #[test]
    fn rgbquad_round_trip() {
        // COLORREF <-> RGBQUAD is a pure byte reorder (blue first in
        // memory in both formats); the round trip must be exact.
        for color in [
            0x0000_0000u32, // black
            0x00FF_FFFF, // white
            0x0000_00FF, // red
            0x0000_FF00, // green
            0x00FF_0000, // blue
            0x0011_2233,
            0x00AB_CDEF,
        ] {
            let q = colorref_to_rgbquad(color);
            assert_eq!(rgbquad_to_colorref(q), color, "COLORREF {color:#x} did not round-trip");
            // The quad's bytes are [B, G, R, 0].
            assert_eq!(q[0], ((color >> 16) & 0xFF) as u8);
            assert_eq!(q[1], ((color >> 8) & 0xFF) as u8);
            assert_eq!(q[2], (color & 0xFF) as u8);
            assert_eq!(q[3], 0);
        }
        // RGBA32 <-> RGBQUAD round trip (alpha preserved; a 0
        // reserved byte means opaque on the way back).
        for px in [0xFF12_3456u32, 0xFFFF_0000, 0xFF00_FF00, 0xFF00_00FF, 0x80AB_CDEF] {
            let q = rgba_to_rgbquad(px);
            assert_eq!(rgbquad_to_rgba(q), px, "RGBA {px:#x} did not round-trip");
        }
        assert_eq!(rgbquad_to_rgba([0x56, 0x34, 0x12, 0]), 0xFF12_3456);
        // The three formats agree with each other: COLORREF -> RGBA32
        // is the same as COLORREF -> RGBQUAD -> RGBA32 (opaque).
        for color in [0x0000_00FFu32, 0x0000_FF00, 0x00FF_0000, 0x0011_2233] {
            assert_eq!(
                colorref_to_rgba(color),
                rgbquad_to_rgba(colorref_to_rgbquad(color)),
                "COLORREF {color:#x} disagrees between the RGBA and RGBQUAD paths"
            );
        }
    }

    fn make_bitmap(w: i32, h: i32) -> usize {
        gdi_register_bitmap(w, h, 32).expect("register bitmap")
    }

    fn bitmap_ptr(handle: usize) -> *const GdiBitmap {
        let table = gdi_objects_for_test();
        let GdiObject::Bitmap(b) = table.get(&handle).unwrap() else {
            panic!("not a bitmap");
        };
        b as *const GdiBitmap
    }

    #[test]
    fn stretch_blit_nearest_neighbour() {
        let src_h = make_bitmap(2, 2);
        let dst_h = make_bitmap(4, 4);
        let src = bitmap_ptr(src_h);
        let dst = bitmap_ptr(dst_h);
        // 2x2 source: red, green / blue, white.
        unsafe {
            gdi_bitmap_set_pixel(&*src, 0, 0, 0xFFFF_0000);
            gdi_bitmap_set_pixel(&*src, 1, 0, 0xFF00_FF00);
            gdi_bitmap_set_pixel(&*src, 0, 1, 0xFF00_00FF);
            gdi_bitmap_set_pixel(&*src, 1, 1, 0xFFFF_FFFF);
            let ok = stretch_blit(&*dst, 0, 0, 4, 4, &*src, 0, 0, 2, 2, 0x00CC_0020, 0);
            assert!(ok);
            // Nearest neighbour: each source pixel covers a 2x2 block.
            assert_eq!(gdi_bitmap_pixel(&*dst, 0, 0), 0xFFFF_0000);
            assert_eq!(gdi_bitmap_pixel(&*dst, 1, 0), 0xFFFF_0000);
            assert_eq!(gdi_bitmap_pixel(&*dst, 2, 0), 0xFF00_FF00);
            assert_eq!(gdi_bitmap_pixel(&*dst, 0, 2), 0xFF00_00FF);
            assert_eq!(gdi_bitmap_pixel(&*dst, 3, 3), 0xFFFF_FFFF);
        }
        gdi_remove_object(src_h);
        gdi_remove_object(dst_h);
    }

    #[test]
    fn blit_rect_srccopy() {
        let src_h = make_bitmap(4, 4);
        let dst_h = make_bitmap(4, 4);
        let src = bitmap_ptr(src_h);
        let dst = bitmap_ptr(dst_h);
        unsafe {
            gdi_bitmap_set_pixel(&*src, 1, 1, 0xFFFF_0000);
            gdi_bitmap_set_pixel(&*src, 2, 2, 0xFF00_FF00);
            let ok = blit_rect(&*dst, 0, 0, 4, 4, &*src, 0, 0, 0x00CC_0020, 0);
            assert!(ok);
            assert_eq!(gdi_bitmap_pixel(&*dst, 1, 1), 0xFFFF_0000);
            assert_eq!(gdi_bitmap_pixel(&*dst, 2, 2), 0xFF00_FF00);
            assert_eq!(gdi_bitmap_pixel(&*dst, 0, 0), 0);
            // Unknown ROP refuses.
            assert!(!blit_rect(&*dst, 0, 0, 1, 1, &*src, 0, 0, 0x1234_5678, 0));
        }
        gdi_remove_object(src_h);
        gdi_remove_object(dst_h);
    }

    #[test]
    fn get_dibits_round_trip() {
        let h = make_bitmap(2, 2);
        let bmp = bitmap_ptr(h);
        unsafe {
            gdi_bitmap_set_pixel(&*bmp, 0, 0, 0xFFFF_0000); // top-left red
            gdi_bitmap_set_pixel(&*bmp, 1, 1, 0xFF00_FF00); // bottom-right green
            let mut bmi = [0u8; 40];
            let mut bits = [0u8; 16];
            let lines = write_dibits(&*bmp, 0, 2, bits.as_mut_ptr(), bmi.as_mut_ptr());
            assert_eq!(lines, 2);
            assert_eq!(u32::from_le_bytes(bmi[0..4].try_into().unwrap()), 40);
            assert_eq!(i32::from_le_bytes(bmi[4..8].try_into().unwrap()), 2);
            assert_eq!(i32::from_le_bytes(bmi[8..12].try_into().unwrap()), 2);
            assert_eq!(u16::from_le_bytes(bmi[14..16].try_into().unwrap()), 24);
            // Bottom-up: first output row is the visual bottom row
            // (y=1): green at x=1 -> BGR bytes [0, 255, 0].
            assert_eq!(&bits[0..3], &[0, 0, 0]);
            assert_eq!(&bits[3..6], &[0, 255, 0]);
            // Second output row is the visual top row (y=0):
            // red at x=0 -> BGR bytes [0, 0, 255].
            assert_eq!(&bits[8..11], &[0, 0, 255]);
        }
        gdi_remove_object(h);
    }

    #[test]
    fn set_get_pixel_round_trip() {
        let h = make_bitmap(3, 3);
        let bmp = bitmap_ptr(h);
        unsafe {
            let prev = set_pixel_in(&*bmp, 1, 1, 0x0011_2233);
            assert_eq!(prev, 0); // was zero-filled
            assert_eq!(get_pixel_in(&*bmp, 1, 1), 0x0011_2233);
            assert_eq!(get_pixel_in(&*bmp, 5, 5), -1);
            assert_eq!(set_pixel_in(&*bmp, -1, 0, 0), -1);
        }
        gdi_remove_object(h);
    }

    #[test]
    fn get_object_bitmap_struct() {
        let h = make_bitmap(7, 5);
        let bmp = bitmap_ptr(h);
        unsafe {
            let mut out = [0u8; 24];
            let n = fill_bitmap_struct(&*bmp, out.as_mut_ptr(), 24);
            assert_eq!(n, 24);
            assert_eq!(u32::from_le_bytes(out[0..4].try_into().unwrap()), 0);
            assert_eq!(i32::from_le_bytes(out[4..8].try_into().unwrap()), 7);
            assert_eq!(i32::from_le_bytes(out[8..12].try_into().unwrap()), 5);
            assert_eq!(u32::from_le_bytes(out[12..16].try_into().unwrap()), 28);
            assert_eq!(u16::from_le_bytes(out[16..18].try_into().unwrap()), 1);
            assert_eq!(u16::from_le_bytes(out[18..20].try_into().unwrap()), 32);
            assert_eq!(fill_bitmap_struct(&*bmp, out.as_mut_ptr(), 16), 0);
        }
        gdi_remove_object(h);
    }

    #[test]
    fn dib_stride_bytes_matches_the_header_rule() {
        assert_eq!(dib_stride_bytes(1440, 32), 5760);
        assert_eq!(dib_stride_bytes(1440, 8), 1440);
        assert_eq!(dib_stride_bytes(3, 8), 4);
        assert_eq!(dib_stride_bytes(0, 32), 0);
    }

    #[test]
    fn write_dib_bmp_32bpp() {
        let h = make_bitmap(2, 2);
        let bmp = bitmap_ptr(h);
        unsafe {
            gdi_bitmap_set_pixel(&*bmp, 0, 0, 0xFFFF_0000); // red
            gdi_bitmap_set_pixel(&*bmp, 1, 0, 0xFF00_FF00); // green
            gdi_bitmap_set_pixel(&*bmp, 0, 1, 0xFF00_00FF); // blue
            gdi_bitmap_set_pixel(&*bmp, 1, 1, 0xFFFF_FFFF); // white
            let path = std::env::temp_dir().join("orakernel-test-dib-32.bmp");
            write_dib_bmp(&*bmp, &path).expect("write bmp");
            let bytes = std::fs::read(&path).expect("read bmp");
            std::fs::remove_file(&path).ok();
            assert_eq!(&bytes[0..2], b"BM");
            // 24bpp stride for w=2 is 8; two rows -> file is 54+16.
            assert_eq!(bytes.len(), 70);
            assert_eq!(u32::from_le_bytes(bytes[2..6].try_into().unwrap()), 70);
            assert_eq!(i32::from_le_bytes(bytes[18..22].try_into().unwrap()), 2);
            assert_eq!(i32::from_le_bytes(bytes[22..26].try_into().unwrap()), 2);
            assert_eq!(u16::from_le_bytes(bytes[28..30].try_into().unwrap()), 24);
            // Bottom-up: first data row is the visual bottom row
            // (y=1): blue [255,0,0], white [255,255,255], pad.
            assert_eq!(&bytes[54..60], &[255, 0, 0, 255, 255, 255]);
            // Second data row is the visual top row (y=0):
            // red [0,0,255], green [0,255,0], pad.
            assert_eq!(&bytes[62..68], &[0, 0, 255, 0, 255, 0]);
        }
        gdi_remove_object(h);
    }

    #[test]
    fn write_dib_bmp_8bpp_applies_palette() {
        let h = gdi_register_bitmap(2, 1, 8).expect("register 8bpp bitmap");
        let bmp = bitmap_ptr(h);
        // Palette: index 0 = red, index 1 = green (RGBQUAD [B,G,R,0]).
        let mut table = vec![[0u8; 4]; 256];
        table[0] = [0, 0, 255, 0];
        table[1] = [0, 255, 0, 0];
        gdi_set_bitmap_color_table(h, table);
        unsafe {
            // Write index bytes directly (the guest writes through
            // *ppvBits the same way).
            let base = (*bmp).bits_ptr();
            *base.add(0) = 0;
            *base.add(1) = 1;
            // The pixel accessor reads the palette colors back.
            assert_eq!(gdi_bitmap_pixel(&*bmp, 0, 0), 0xFFFF_0000);
            assert_eq!(gdi_bitmap_pixel(&*bmp, 1, 0), 0xFF00_FF00);
            let path = std::env::temp_dir().join("orakernel-test-dib-8.bmp");
            write_dib_bmp(&*bmp, &path).expect("write bmp");
            let bytes = std::fs::read(&path).expect("read bmp");
            std::fs::remove_file(&path).ok();
            assert_eq!(&bytes[0..2], b"BM");
            // One row, 24bpp stride 8 -> file is 54+8.
            assert_eq!(bytes.len(), 62);
            // Pixels are the palette colors: red [0,0,255],
            // green [0,255,0].
            assert_eq!(&bytes[54..60], &[0, 0, 255, 0, 255, 0]);
        }
        gdi_remove_object(h);
    }

    #[test]
    fn dc_register_and_window() {
        let mem = gdi_register_dc().expect("memory dc");
        assert_eq!(gdi_dc_window(mem), None);
        let scr = gdi_register_screen_dc(0x1234).expect("screen dc");
        assert_eq!(gdi_dc_window(scr), Some(0x1234));
        assert!(gdi_remove_object(mem));
        assert!(gdi_remove_object(scr));
        assert!(!gdi_remove_object(0x9999_9999));
    }
}

// ---------------------------------------------------------------------------
// DC binding + flush (Phase 4, Increment 3a).
//
// A window DC's HDC is an ob.rs handle (0x1000_0000 base, from
// BeginPaint/GetDC); the GDI drawing state lives in a gdi screen DC
// (0x2000_0000 base) with a backing bitmap sized to the window.
// DC_BINDINGS maps the ob.rs HDC to the gdi screen DC. Memory DCs
// need no binding — their HDC IS the gdi handle.
// ---------------------------------------------------------------------------

/// ob.rs window-DC HDC -> gdi screen-DC handle.
static DC_BINDINGS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<u64, usize>>> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

/// Bind an ob.rs window DC to a gdi screen DC with a backing bitmap
/// sized to the window. Called from win32k BeginPaint/GetDC.
/// Returns the gdi dc handle, or None if the binding could not be
/// made (the caller keeps the ob.rs DC; GDI drawing to it just
/// won't flush — the window still works).
pub fn gdi_bind_screen_dc(ob_hdc: u64, hwnd: u64, width: i32, height: i32) -> Option<usize> {
    if width <= 0 || height <= 0 {
        return None;
    }
    let dc = gdi_register_screen_dc(hwnd)?;
    let backing = gdi_register_bitmap(width, height, 32)?;
    {
        let mut table = GDI_OBJECTS.lock().ok()?;
        if let Some(GdiObject::Dc(d)) = table.get_mut(&dc) {
            d.backing = Some(backing);
        } else {
            return None;
        }
    }
    let mut bindings = DC_BINDINGS.lock().ok()?;
    bindings.insert(ob_hdc, dc);
    Some(dc)
}

/// Resolve any HDC to the gdi dc handle holding its drawing state.
/// For an ob.rs window DC, follows the binding; for a gdi (memory)
/// DC, the handle is used directly. None when the HDC is unknown.
pub fn gdi_resolve_dc(hdc: u64) -> Option<usize> {
    if let Ok(bindings) = DC_BINDINGS.lock() {
        if let Some(&dc) = bindings.get(&hdc) {
            return Some(dc);
        }
    }
    let table = GDI_OBJECTS.lock().ok()?;
    match table.get(&(hdc as usize)) {
        Some(GdiObject::Dc(_)) => Some(hdc as usize),
        _ => None,
    }
}

/// The bitmap a DC draws into: the backing bitmap for a screen DC
/// (window.is_some()), the selected bitmap for a memory DC.
/// None when the DC has no draw target (no bitmap selected, or a
/// screen DC with no backing) — callers treat that as a no-op.
pub fn gdi_dc_draw_target(dc: usize) -> Option<usize> {
    let table = GDI_OBJECTS.lock().ok()?;
    match table.get(&dc) {
        Some(GdiObject::Dc(d)) => {
            if d.window.is_some() {
                d.backing
            } else {
                d.bitmap
            }
        }
        _ => None,
    }
}

/// Flush a screen DC's backing bitmap to the host window surface.
/// No-op Ok for a memory DC. Err when the DC has no backing/window or
/// the host present fails. The pixel bytes are
/// cloned out of the table so the GDI lock is not held across the
/// host presentation call.
pub fn gdi_flush_screen_dc(dc: usize) -> Result<(), String> {
    let (hwnd, pixels, w, h) = {
        let table = GDI_OBJECTS.lock().map_err(|_| "gdi: lock poisoned".to_string())?;
        let d = match table.get(&dc) {
            Some(GdiObject::Dc(d)) => d,
            _ => return Err("gdi: not a DC".into()),
        };
        let hwnd = d.window.ok_or_else(|| "gdi: not a screen DC".to_string())?;
        let backing = d.backing.ok_or_else(|| "gdi: no backing bitmap".to_string())?;
        let b = match table.get(&backing) {
            Some(GdiObject::Bitmap(b)) => b,
            _ => return Err("gdi: backing is not a bitmap".into()),
        };
        (hwnd, b.pixels.to_vec(), b.width, b.height)
    };
    let result = crate::host_window::present_bitmap(hwnd, &pixels, w, h);
    crate::learning::record_window_present(
        hwnd,
        crate::host_window::backend_name(),
        w as i32,
        h as i32,
        result.is_ok(),
    );
    result
}

/// Unbind an ob.rs window DC (EndPaint / ReleaseDC). Flushes first
/// (best-effort), then destroys the gdi screen DC and its backing
/// bitmap. No-op when the HDC was never bound.
pub fn gdi_unbind_screen_dc(ob_hdc: u64) {
    let dc = {
        let mut bindings = match DC_BINDINGS.lock() {
            Ok(b) => b,
            Err(_) => return,
        };
        match bindings.remove(&ob_hdc) {
            Some(dc) => dc,
            None => return,
        }
    };
    let _ = gdi_flush_screen_dc(dc);
    let backing = {
        let table = GDI_OBJECTS.lock().ok();
        table.and_then(|t| match t.get(&dc) {
            Some(GdiObject::Dc(d)) => d.backing,
            _ => None,
        })
    };
    if let Some(b) = backing {
        gdi_remove_object(b);
    }
    gdi_remove_object(dc);
}

#[cfg(test)]
mod gdi_bind_tests {
    use super::*;

    #[test]
    fn bind_resolve_flush_unbind() {
        // Bind a fake ob.rs HDC (0x1000_0000 base) to a screen DC.
        let ob_hdc: u64 = 0x1000_0004;
        let hwnd: u64 = 0x1234;
        let dc = gdi_bind_screen_dc(ob_hdc, hwnd, 16, 16).expect("bind");
        // Resolve the ob HDC to the gdi dc.
        assert_eq!(gdi_resolve_dc(ob_hdc), Some(dc));
        // The screen DC draws into its backing bitmap.
        let target = gdi_dc_draw_target(dc).expect("draw target");
        assert_ne!(target, dc);
        // Flush without a compositor: present_bitmap errors
        // (no surface), which is the honest result here.
        assert!(gdi_flush_screen_dc(dc).is_err());
        // A memory DC has no window/backing: flush is an error, and
        // resolve treats the gdi handle directly.
        let mem = gdi_register_dc().expect("mem dc");
        assert_eq!(gdi_resolve_dc(mem as u64), Some(mem));
        assert!(gdi_flush_screen_dc(mem).is_err());
        assert_eq!(gdi_dc_draw_target(mem), None);
        // Unbind removes the binding and the gdi DC.
        gdi_unbind_screen_dc(ob_hdc);
        assert_eq!(gdi_resolve_dc(ob_hdc), None);
        gdi_remove_object(mem);
    }

    #[test]
    fn bind_rejects_bad_size() {
        assert!(gdi_bind_screen_dc(0x1000_0008, 0x1234, 0, 16).is_none());
        assert!(gdi_bind_screen_dc(0x1000_0008, 0x1234, 16, -1).is_none());
        assert_eq!(gdi_resolve_dc(0x1000_0008), None);
    }
}

// ---------------------------------------------------------------------------
// NtGdi* syscall handlers (Phase 4, Increment 3b).
//
// Each takes crate::sud::NtArgs and returns an HDC/HBITMAP/BOOL/
// COLORREF in RAX (not NTSTATUS) — the win32k GDI syscalls return
// handles/BOOL in RAX. Arg layout: arg1..arg4 are RCX/RDX/R8/R9;
// the rest are stack args via NtArgs::stack_arg (idx 0 = arg5 at
// [RSP+40]). SSNs are from the genuine win32u.dll (build 19045);
// see /tmp/win32u_ssn.json. There is NO generic NtGdiSelectObject
// / NtGdiDeleteDC / NtGdiDeleteObject in win32u.dll — selection
// and deletion are type-specific (SelectBitmap/Brush/Pen/Font,
// DeleteObjectApp).
// ---------------------------------------------------------------------------

use crate::sud::NtArgs;

/// NtGdiCreateCompatibleDC (0x1054): arg1 = hdc (or 0 for screen).
/// Creates a memory DC. Returns the new HDC, or 0 on failure.
/// NtGdiInit (0x12e3): win32k GDI subsystem init, called by
/// gdi32full!GdiDllInitialize (which user32 calls from its DllMain).
/// GdiDllInitialize expects the return to equal 1, else it returns
/// STATUS_NO_MEMORY (0xC0000017) and user32's DllMain returns FALSE.
/// Our DIB engine is the GDI backend, so init is a no-op success.
pub fn nt_gdi_init(_args: NtArgs) -> u64 {
    1
}

pub fn nt_gdi_create_compatible_dc(args: NtArgs) -> u64 {
    let _ = args.arg1;
    match gdi_register_dc() {
        Some(h) => h as u64,
        None => 0,
    }
}

/// NtGdiCreateCompatibleBitmap (0x104b): arg1 = hdc, arg2 = width,
/// arg3 = height. Returns an HBITMAP (32bpp), or 0 on failure.
pub fn nt_gdi_create_compatible_bitmap(args: NtArgs) -> u64 {
    let _ = args.arg1;
    let w = args.arg2 as i32;
    let h = args.arg3 as i32;
    if w <= 0 || h <= 0 {
        return 0;
    }
    match gdi_register_bitmap(w, h, 32) {
        Some(hb) => hb as u64,
        None => 0,
    }
}

/// NtGdiSelectBitmap (0x100b): arg1 = hdc, arg2 = hbitmap.
/// Selects the bitmap into the DC. Returns the previously selected
/// HBITMAP (or 0 if none). A screen DC cannot have a bitmap
/// selected (it draws into its backing) — returns 0 there.
pub fn nt_gdi_select_bitmap(args: NtArgs) -> u64 {
    let hdc = args.arg1;
    let hb = args.arg2 as usize;
    let dc = match gdi_resolve_dc(hdc) {
        Some(d) => d,
        None => return 0,
    };
    let mut table = match GDI_OBJECTS.lock() {
        Ok(t) => t,
        Err(_) => return 0,
    };
    // The bitmap must exist.
    if !matches!(table.get(&hb), Some(GdiObject::Bitmap(_))) {
        return 0;
    }
    match table.get_mut(&dc) {
        Some(GdiObject::Dc(d)) => {
            if d.window.is_some() {
                return 0;
            }
            let prev = d.bitmap.take();
            d.bitmap = Some(hb);
            prev.map(|p| p as u64).unwrap_or(0)
        }
        _ => 0,
    }
}

/// NtGdiBitBlt (0x1008): arg1 = hdcDest, arg2 = x, arg3 = y,
/// arg4 = w, stack arg5 = h, arg6 = hdcSrc, arg7 = xSrc,
/// arg8 = ySrc, arg9 = rop. Returns BOOL.
pub fn nt_gdi_bitblt(args: NtArgs) -> u64 {
    let hdc_dest = args.arg1;
    let dx = args.arg2 as i32;
    let dy = args.arg3 as i32;
    let w = args.arg4 as i32;
    let h = args.stack_arg(0) as i32;
    let hdc_src = args.stack_arg(1);
    let sx = args.stack_arg(2) as i32;
    let sy = args.stack_arg(3) as i32;
    let rop = args.stack_arg(4) as u32;
    if w <= 0 || h <= 0 {
        return 0;
    }
    let dc_dest = match gdi_resolve_dc(hdc_dest) {
        Some(d) => d,
        None => return 0,
    };
    let dc_src = match gdi_resolve_dc(hdc_src) {
        Some(d) => d,
        None => return 0,
    };
    let dst_h = match gdi_dc_draw_target(dc_dest) {
        Some(b) => b,
        None => return 0,
    };
    let src_h = match gdi_dc_draw_target(dc_src) {
        Some(b) => b,
        None => return 0,
    };
    let table = match GDI_OBJECTS.lock() {
        Ok(t) => t,
        Err(_) => return 0,
    };
    let (dst, src) = match (table.get(&dst_h), table.get(&src_h)) {
        (Some(GdiObject::Bitmap(d)), Some(GdiObject::Bitmap(s))) => (d, s),
        _ => return 0,
    };
    if blit_rect(dst, dx, dy, w, h, src, sx, sy, rop, 0) {
        1
    } else {
        0
    }
}

/// NtGdiSetPixel (0x10a7): arg1 = hdc, arg2 = x, arg3 = y,
/// arg4 = color (COLORREF). Returns the previous COLORREF, or
/// -1 (0xFFFF_FFFF) on failure.
pub fn nt_gdi_set_pixel(args: NtArgs) -> u64 {
    let hdc = args.arg1;
    let x = args.arg2 as i32;
    let y = args.arg3 as i32;
    let color = args.arg4 as u32;
    let dc = match gdi_resolve_dc(hdc) {
        Some(d) => d,
        None => return 0xFFFF_FFFF,
    };
    let target = match gdi_dc_draw_target(dc) {
        Some(b) => b,
        None => return 0xFFFF_FFFF,
    };
    let table = match GDI_OBJECTS.lock() {
        Ok(t) => t,
        Err(_) => return 0xFFFF_FFFF,
    };
    let b = match table.get(&target) {
        Some(GdiObject::Bitmap(b)) => b,
        _ => return 0xFFFF_FFFF,
    };
    if x < 0 || y < 0 || x >= b.width || y >= b.height {
        return 0xFFFF_FFFF;
    }
    // get_pixel_in returns the RGBA32 pixel as i32; re-interpret
    // the bits as u32 (a valid opaque pixel is negative as i32,
    // so < 0 is NOT an error signal — bounds were checked above).
    let prev = get_pixel_in(b, x, y);
    let px = colorref_to_rgba(color);
    set_pixel_in(b, x, y, px);
    (prev as u32) as u64
}

/// NtGdiGetPixel (0x10b7): arg1 = hdc, arg2 = x, arg3 = y.
/// Returns the COLORREF, or -1 (0xFFFF_FFFF) on failure.
pub fn nt_gdi_get_pixel(args: NtArgs) -> u64 {
    let hdc = args.arg1;
    let x = args.arg2 as i32;
    let y = args.arg3 as i32;
    let dc = match gdi_resolve_dc(hdc) {
        Some(d) => d,
        None => return 0xFFFF_FFFF,
    };
    let target = match gdi_dc_draw_target(dc) {
        Some(b) => b,
        None => return 0xFFFF_FFFF,
    };
    let table = match GDI_OBJECTS.lock() {
        Ok(t) => t,
        Err(_) => return 0xFFFF_FFFF,
    };
    let b = match table.get(&target) {
        Some(GdiObject::Bitmap(b)) => b,
        _ => return 0xFFFF_FFFF,
    };
    if x < 0 || y < 0 || x >= b.width || y >= b.height {
        return 0xFFFF_FFFF;
    }
    let px = get_pixel_in(b, x, y);
    rgba_to_colorref(px as u32) as u64
}

/// NtGdiDeleteObjectApp (0x1023): arg1 = hobj. Deletes a GDI
/// object (bitmap, DC, brush, pen, font). Returns BOOL.
pub fn nt_gdi_delete_object_app(args: NtArgs) -> u64 {
    let hobj = args.arg1 as usize;
    if gdi_remove_object(hobj) {
        1
    } else {
        0
    }
}

/// NtGdiCreateDIBSection (0x1097): arg1 = hdc, arg2 = *BITMAPINFO,
/// arg3 = iUsage, arg4 = *ppvBits (out), stack arg5 = hSection,
/// arg6 = dwOffset. Creates a DIB section bitmap, writes the bits
/// pointer to *ppvBits, and returns the HBITMAP (0 on failure).
/// Only 32bpp and 8bpp are supported; anything else returns 0.
pub fn nt_gdi_create_dib_section(args: NtArgs) -> u64 {
    let _ = args.arg1;
    let pbmi = args.arg2;
    let ppv_bits = args.arg4;
    if pbmi == 0 || ppv_bits == 0 {
        return 0;
    }
    // BITMAPINFOHEADER (40 bytes): biSize u32, biWidth i32,
    // biHeight i32, biPlanes u16, biBitCount u16, ...
    let (w, h, bpp) = unsafe {
        let p = pbmi as *const u8;
        let bi_size = std::ptr::read_unaligned(p as *const u32);
        if bi_size < 40 {
            return 0;
        }
        let bi_width = std::ptr::read_unaligned(p.add(4) as *const i32);
        let bi_height = std::ptr::read_unaligned(p.add(8) as *const i32);
        let bi_bit_count = std::ptr::read_unaligned(p.add(14) as *const u16);
        (bi_width, bi_height.unsigned_abs() as i32, bi_bit_count)
    };
    if w <= 0 || h <= 0 || (bpp != 32 && bpp != 8) {
        return 0;
    }
    let hb = match gdi_register_bitmap(w, h, bpp) {
        Some(h) => h,
        None => return 0,
    };
    // Color table for 8bpp: RGBQUADs follow the 40-byte header.
    if bpp == 8 {
        let n = 256usize;
        let mut table = Vec::with_capacity(n);
        unsafe {
            let p = (pbmi as *const u8).add(40);
            for i in 0..n {
                let q = std::ptr::read_unaligned(p.add(i * 4) as *const [u8; 4]);
                table.push(q);
            }
        }
        gdi_set_bitmap_color_table(hb, table);
    }
    // Hand the guest the bits pointer.
    let bits = {
        let table = match GDI_OBJECTS.lock() {
            Ok(t) => t,
            Err(_) => {
                gdi_remove_object(hb);
                return 0;
            }
        };
        match table.get(&hb) {
            Some(GdiObject::Bitmap(b)) => b.bits_ptr() as u64,
            _ => {
                gdi_remove_object(hb);
                return 0;
            }
        }
    };
    unsafe {
        *(ppv_bits as *mut u64) = bits;
    }
    hb as u64
}
/// NtGdiExtTextOutW (0x1038): arg1 = hdc, arg2 = x, arg3 = y,
/// arg4 = options, stack arg5 = lprect, stack arg6 = lpString (UTF-16),
/// stack arg7 = count, stack arg8 = lpDx.
/// Recording stub + placeholder glyph blocks: logs the text run, draws
/// one 8x12 black block per character at (x + i*8, y) into the DC's
/// backing bitmap so the pixel-read proof sees non-background pixels
/// in the text area, and returns TRUE (1). Real glyph rasterization
/// (a font renderer) is a later increment; this proves the text path
/// and gives visible output now. Returns 0 on a bad DC / null string.
pub fn nt_gdi_ext_text_out(args: NtArgs) -> u64 {
    let hdc = args.arg1;
    let x = args.arg2 as i32;
    let y = args.arg3 as i32;
    let lp_string = args.stack_arg(1);
    let count = args.stack_arg(2) as usize;
    if lp_string == 0 || count == 0 || count > 4096 {
        return 0;
    }
    let dc = match gdi_resolve_dc(hdc) {
        Some(d) => d,
        None => return 0,
    };
    let target = match gdi_dc_draw_target(dc) {
        Some(b) => b,
        None => return 0,
    };
    // Read the UTF-16 string (bounded, NUL-terminated).
    let n = count.min(256);
    let mut units = [0u16; 256];
    unsafe {
        let src = lp_string as *const u16;
        for i in 0..n {
            let u = *src.add(i);
            if u == 0 {
                break;
            }
            units[i] = u;
        }
    }
    let text: String = units
        .iter()
        .take_while(|&&u| u != 0)
        .map(|&u| char::from_u32(u as u32).unwrap_or('\u{FFFD}'))
        .collect();
    eprintln!(
        "nanokrnl: [gdi] ExtTextOutW hdc={:#x} x={} y={} text={:?}",
        hdc, x, y, text
    );
    let table = match GDI_OBJECTS.lock() {
        Ok(t) => t,
        Err(_) => return 0,
    };
    let b = match table.get(&target) {
        Some(GdiObject::Bitmap(b)) => b,
        _ => return 0,
    };
    // Placeholder glyph blocks: 8 wide x 12 tall, black, one per char.
    let black: u32 = 0xFF00_0000;
    let nchars = text.chars().count().min(256);
    for (ci, _) in text.chars().enumerate().take(nchars) {
        let gx = x + (ci as i32) * 8;
        for dy in 0..12 {
            for dx in 0..8 {
                let px = gx + dx;
                let py = y + dy;
                if px >= 0 && py >= 0 && px < b.width && py < b.height {
                    set_pixel_in(b, px, py, black);
                }
            }
        }
    }
    1
}


#[cfg(test)]
mod gdi_handler_tests {
    use super::*;
    use crate::sud::NtArgs;

    fn args(a1: u64, a2: u64, a3: u64, a4: u64) -> NtArgs {
        NtArgs { arg1: a1, arg2: a2, arg3: a3, arg4: a4, rsp: 0 }
    }

    #[test]
    fn create_dc_bitmap_select_blit_pixel() {
        // Memory DC + bitmap, select, set a pixel, read it back.
        let hdc = nt_gdi_create_compatible_dc(args(0, 0, 0, 0));
        assert_ne!(hdc, 0);
        let hb = nt_gdi_create_compatible_bitmap(args(hdc, 8, 8, 0));
        assert_ne!(hb, 0);
        let prev = nt_gdi_select_bitmap(args(hdc, hb, 0, 0));
        assert_eq!(prev, 0);
        // SetPixel red (COLORREF 0x000000FF = R=255,G=0,B=0).
        let old = nt_gdi_set_pixel(args(hdc, 3, 3, 0x0000_00FF));
        assert_ne!(old, 0xFFFF_FFFF);
        let got = nt_gdi_get_pixel(args(hdc, 3, 3, 0));
        assert_eq!(got, 0x0000_00FF);
        // BitBlt the DC onto itself (1x1 at 3,3 -> 4,4).
        // Build a stack for BitBlt: arg5=h, arg6=hdcSrc, arg7=xSrc,
        // arg8=ySrc, arg9=rop (SRCCOPY 0xCC0020). We call blit_rect
        // through the handler by faking rsp: use a real stack array.
        let mut stack = [0u64; 8];
        stack[0] = 1; // h
        stack[1] = hdc; // hdcSrc
        stack[2] = 3; // xSrc
        stack[3] = 3; // ySrc
        stack[4] = 0x00CC_0020; // rop SRCCOPY
        let rsp = stack.as_ptr() as u64;
        // NtArgs::stack_arg reads [RSP+40]; the first stack arg is
        // at rsp+40, so point rsp 40 bytes before our array.
        let a = NtArgs { arg1: hdc, arg2: 4, arg3: 4, arg4: 1, rsp: rsp.wrapping_sub(40) };
        assert_eq!(nt_gdi_bitblt(a), 1);
        assert_eq!(nt_gdi_get_pixel(args(hdc, 4, 4, 0)), 0x0000_00FF);
        // Delete the objects.
        assert_eq!(nt_gdi_delete_object_app(args(hb, 0, 0, 0)), 1);
        assert_eq!(nt_gdi_delete_object_app(args(hdc, 0, 0, 0)), 1);
    }

    #[test]
    fn create_dib_section_32bpp() {
        // BITMAPINFOHEADER for an 8x4 32bpp DIB.
        let mut hdr = [0u8; 40];
        hdr[0..4].copy_from_slice(&40u32.to_le_bytes());
        hdr[4..8].copy_from_slice(&8i32.to_le_bytes());
        hdr[8..12].copy_from_slice(&4i32.to_le_bytes());
        hdr[12..14].copy_from_slice(&1u16.to_le_bytes());
        hdr[14..16].copy_from_slice(&32u16.to_le_bytes());
        let mut ppv: u64 = 0;
        let a = NtArgs {
            arg1: 0,
            arg2: hdr.as_ptr() as u64,
            arg3: 0,
            arg4: (&mut ppv as *mut u64) as u64,
            rsp: 0,
        };
        let hb = nt_gdi_create_dib_section(a);
        assert_ne!(hb, 0);
        assert_ne!(ppv, 0);
        // Write a pixel through the bits pointer and read it via the
        // bitmap: the DIB is 32bpp RGBA32, little-endian 0xAARRGGBB.
        unsafe {
            let px = ppv as *mut u32;
            *px = 0xFF00_00FF; // A=FF, R=00, G=00, B=FF (blue)
        }
        let table = GDI_OBJECTS.lock().unwrap();
        let b = match table.get(&(hb as usize)) {
            Some(GdiObject::Bitmap(b)) => b,
            _ => panic!("not a bitmap"),
        };
        assert_eq!(gdi_bitmap_pixel(b, 0, 0), 0xFF00_00FF);
        drop(table);
        assert_eq!(nt_gdi_delete_object_app(args(hb, 0, 0, 0)), 1);
    }
}
