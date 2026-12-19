//! Minimal PE32+ loader for the orakernel nt-seam.
//!
//! Maps a Windows image at a fixed base (default 0x7f00_0000_0000), copies
//! sections, applies base relocations and section protections, and returns
//! the entry point. No import resolution: an image with a non-empty import
//! directory is rejected with a clear error (gap, not a silent stub).
//! The returned span [base, base+size) is the SUD INCLUSIVE_ON blocked
//! range — every syscall from the image is trapped to the dispatcher.

use std::os::raw::{c_int, c_void};

const MAP_PRIVATE: c_int = 2;
const MAP_ANONYMOUS: c_int = 0x20;
const MAP_FIXED_NOREPLACE: c_int = 0x100000;
const MAP_FAILED: *mut c_void = -1isize as *mut c_void;
const PROT_READ: c_int = 1;
const PROT_WRITE: c_int = 2;
const PROT_EXEC: c_int = 4;

/// Preferred load base for Windows images. The task fixes this address.
pub const PREFERRED_BASE: u64 = 0x7f00_0000_0000;
/// Fallbacks if the preferred base is already occupied.
const FALLBACK_BASES: [u64; 3] = [0x7e00_0000_0000, 0x7d00_0000_0000, 0x7c00_0000_0000];

extern "C" {
    fn mmap(addr: *mut c_void, length: usize, prot: c_int, flags: c_int, fd: c_int, offset: i64) -> *mut c_void;
    fn mprotect(addr: *mut c_void, len: usize, prot: c_int) -> c_int;
}

fn rd_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}
fn rd_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}
fn rd_u64(b: &[u8], off: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[off..off + 8]);
    u64::from_le_bytes(a)
}

/// Map an RVA to a file offset via the section table. None if unmapped.
fn rva_to_offset(sections: &[Section], rva: usize) -> Option<usize> {
    for sec in sections {
        let start = sec.va as usize;
        let span = (sec.vsize.max(sec.raw_size)) as usize;
        if rva >= start && rva < start + span {
            return Some(sec.raw_ptr as usize + (rva - start));
        }
    }
    None
}

fn page_align_down(x: u64) -> u64 {
    x & !0xFFF
}
fn page_align_up(x: u64) -> u64 {
    (x + 0xFFF) & !0xFFF
}

#[derive(Debug)]
pub struct LoadedImage {
    /// Actual load base (preferred base, or a fallback if it was occupied).
    pub base: u64,
    /// SizeOfImage from the PE headers.
    pub size: u64,
    /// Absolute address of the entry point.
    pub entry: u64,
    /// File path the image was loaded from.
    pub path: String,
}

impl LoadedImage {
    /// SUD INCLUSIVE_ON blocked span: [base, base+size).
    pub fn span(&self) -> (u64, u64) {
        (self.base, self.size)
    }
}

struct Section {
    va: u32,
    vsize: u32,
    raw_ptr: u32,
    raw_size: u32,
    characteristics: u32,
}

/// Load a PE32+ file at the fixed base. Returns the loaded image or a
/// one-line error. Imports are NOT resolved — see module docs.
pub fn load_pe(path: &str) -> Result<LoadedImage, String> {
    let data = std::fs::read(path).map_err(|e| format!("read {}: {}", path, e))?;
    load_pe_bytes(&data, path)
}

pub fn load_pe_bytes(data: &[u8], name: &str) -> Result<LoadedImage, String> {
    if data.len() < 64 || rd_u16(data, 0) != 0x5A4D {
        return Err(format!("{}: not a PE (bad MZ)", name));
    }
    let pe_off = rd_u32(data, 0x3C) as usize;
    if data.len() < pe_off + 24 || rd_u32(data, pe_off) != 0x0000_4550 {
        return Err(format!("{}: bad PE signature", name));
    }
    let coff = pe_off + 4;
    let machine = rd_u16(data, coff);
    if machine != 0x8664 {
        return Err(format!("{}: not x86-64 (machine {:#x})", name, machine));
    }
    let num_sections = rd_u16(data, coff + 2) as usize;
    let opt_size = rd_u16(data, coff + 16) as usize;
    let opt = coff + 20;
    if data.len() < opt + opt_size || rd_u16(data, opt) != 0x20B {
        return Err(format!("{}: not PE32+ (optional magic)", name));
    }
    let entry_rva = rd_u32(data, opt + 16) as u64;
    let image_base = rd_u64(data, opt + 24);
    let size_of_image = rd_u32(data, opt + 56) as u64;
    let size_of_headers = rd_u32(data, opt + 60) as usize;
    let num_dirs = rd_u32(data, opt + 108) as usize;
    let dirs = opt + 112;

    let sec_off = opt + opt_size;
    if data.len() < sec_off + num_sections * 40 {
        return Err(format!("{}: truncated section table", name));
    }
    let mut sections = Vec::with_capacity(num_sections);
    for i in 0..num_sections {
        let s = sec_off + i * 40;
        sections.push(Section {
            va: rd_u32(data, s + 12),
            vsize: rd_u32(data, s + 8),
            raw_ptr: rd_u32(data, s + 20),
            raw_size: rd_u32(data, s + 16),
            characteristics: rd_u32(data, s + 36),
        });
    }

    // Import directory present? Gap — reject honestly, do not stub.
    // A directory whose first descriptor is all zeros is empty (the
    // linker emits a bare .idata for freestanding images) — allow it.
    if num_dirs > 1 {
        let imp_rva = rd_u32(data, dirs + 1 * 8) as usize;
        let imp_size = rd_u32(data, dirs + 1 * 8 + 4);
        if imp_rva != 0 && imp_size != 0 {
            let off = rva_to_offset(&sections, imp_rva);
            let empty = match off {
                Some(o) if o + 20 <= data.len() => {
                    rd_u32(data, o) == 0 && rd_u32(data, o + 4) == 0 && rd_u32(data, o + 8) == 0
                }
                _ => false,
            };
            if !empty {
                return Err(format!(
                    "{}: import directory present (RVA {:#x}, {} bytes) — import resolution not implemented",
                    name, imp_rva, imp_size
                ));
            }
        }
    }

    // Map the whole image at the preferred base (fallbacks if occupied).
    let mut bases = vec![image_base, PREFERRED_BASE];
    bases.extend_from_slice(&FALLBACK_BASES);
    bases.dedup();
    let mut mapped: *mut c_void = MAP_FAILED;
    let mut base: u64 = 0;
    for b in bases {
        if b == 0 || size_of_image == 0 {
            continue;
        }
        let addr = unsafe {
            mmap(
                b as *mut c_void,
                size_of_image as usize,
                PROT_READ | PROT_WRITE,
                MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE,
                -1,
                0,
            )
        };
        if addr != MAP_FAILED {
            mapped = addr;
            base = b;
            break;
        }
    }
    if mapped == MAP_FAILED {
        return Err(format!(
            "{}: cannot map {:#x} bytes at any fixed base",
            name, size_of_image
        ));
    }

    // Copy headers + sections.
    unsafe {
        std::ptr::copy_nonoverlapping(
            data.as_ptr(),
            mapped as *mut u8,
            size_of_headers.min(data.len()),
        );
        for sec in &sections {
            if sec.raw_size == 0 {
                continue;
            }
            let dst = (mapped as *mut u8).add(sec.va as usize);
            let src_off = sec.raw_ptr as usize;
            let n = (sec.raw_size as usize).min(data.len().saturating_sub(src_off));
            std::ptr::copy_nonoverlapping(data.as_ptr().add(src_off), dst, n);
        }
    }

    // Base relocations if we did not land on the preferred ImageBase.
    let delta = (base as i64).wrapping_sub(image_base as i64);
    if delta != 0 && num_dirs > 5 {
        let reloc_rva = rd_u32(data, dirs + 5 * 8) as usize;
        let reloc_size = rd_u32(data, dirs + 5 * 8 + 4) as usize;
        let mut off = reloc_rva;
        while off + 8 <= reloc_rva + reloc_size && off + 8 <= data.len() {
            let page_rva = rd_u32(data, off) as usize;
            let block_size = rd_u32(data, off + 4) as usize;
            if block_size < 8 {
                break;
            }
            let entries = (block_size - 8) / 2;
            for i in 0..entries {
                let e = rd_u16(data, off + 8 + i * 2);
                let typ = e >> 12;
                let o = (e & 0x0FFF) as usize;
                if typ == 10 {
                    // IMAGE_REL_BASED_DIR64 (unaligned-safe: packed pointers).
                    let p = mapped as u64 + page_rva as u64 + o as u64;
                    let v = unsafe { std::ptr::read_unaligned(p as *const u64) };
                    unsafe { std::ptr::write_unaligned(p as *mut u64, (v as i64).wrapping_add(delta) as u64) };
                }
                // type 0 = padding, type 3 = HIGHLOW (32-bit only) — skipped.
            }
            off += block_size;
        }
    }

    // Section protections (page-aligned; sections are page-aligned here).
    for sec in &sections {
        let mut prot = 0;
        if sec.characteristics & 0x4000_0000 != 0 {
            prot |= PROT_READ;
        }
        if sec.characteristics & 0x8000_0000 != 0 {
            prot |= PROT_WRITE;
        }
        if sec.characteristics & 0x2000_0000 != 0 {
            prot |= PROT_EXEC;
        }
        if prot == 0 {
            continue;
        }
        let start = page_align_down(base + sec.va as u64);
        let end = page_align_up(base + sec.va as u64 + sec.vsize.max(sec.raw_size) as u64);
        if end > start {
            let rc = unsafe { mprotect(start as *mut c_void, (end - start) as usize, prot) };
            if rc != 0 {
                return Err(format!("{}: mprotect section {:#x} failed", name, sec.va));
            }
        }
    }

    Ok(LoadedImage {
        base,
        size: size_of_image,
        entry: base + entry_rva,
        path: name.to_string(),
    })
}

// ---------------------------------------------------------------------------
// Import resolution against genuine Windows DLLs (nt-seam).
//
// Loads the import DLLs named by a PE from the winroot System32, resolves
// each imported function by name or ordinal from the DLL export table,
// follows forwarders, and writes the absolute address into the IAT.
// ApiSet names (api-ms-win-*) are mapped with the static prefix table
// mirrored from the C loader. DllMains are NOT called in v1 (documented
// gap); delay-load imports are NOT resolved in v1 (documented gap).
// ---------------------------------------------------------------------------

/// Parsed PE headers (subset the loader needs).
struct PeInfo {
    entry_rva: u64,
    image_base: u64,
    size_of_image: u64,
    size_of_headers: usize,
    num_dirs: usize,
    dirs_off: usize,
    sections: Vec<Section>,
}

/// A loaded DLL module.
#[derive(Debug, Clone)]
pub struct LoadedModule {
    /// Lowercase DLL file name, e.g. kernel32.dll.
    pub name: String,
    pub base: u64,
    pub size: u64,
    /// Absolute address of the DLL entry point (DllMain). 0 if none.
    pub entry: u64,
    /// Full file path the module was loaded from.
    pub path: String,
}

/// Everything the main image plus its import DLLs map to.
pub struct LoadedSet {
    pub main: LoadedImage,
    /// DLLs loaded for the main image (not including the main image).
    pub modules: Vec<LoadedModule>,
    /// End of the contiguous span [main.base, span_end) - the SUD
    /// INCLUSIVE_ON blocked range.
    pub span_end: u64,
    /// Dependency edges (importer base -> provider base), recorded
    /// while resolving imports. Drives the DllMain call order.
    pub dep_edges: Vec<(u64, u64)>,
}

fn align_up_64k(x: u64) -> u64 {
    (x + 0xFFFF) & !0xFFFF
}

/// Normalize a module key: lowercase, ensure a ".dll" (or ".exe")
/// suffix. Forwarder targets ("ntdll") and import names ("ntdll.dll")
/// must resolve to the same key so a module loads once.
fn normalize_module_key(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".dll") || lower.ends_with(".exe") {
        lower
    } else {
        format!("{}.dll", lower)
    }
}

// --- mapped-memory access helpers (absolute addresses in a mapped image) ---

fn m_rd_u16(addr: u64) -> u16 {
    unsafe { std::ptr::read_unaligned(addr as *const u16) }
}
fn m_rd_u8(addr: u64) -> u8 {
    unsafe { *(addr as *const u8) }
}
fn m_rd_u32(addr: u64) -> u32 {
    unsafe { std::ptr::read_unaligned(addr as *const u32) }
}
fn m_rd_u64(addr: u64) -> u64 {
    unsafe { std::ptr::read_unaligned(addr as *const u64) }
}
fn m_wr_u64(addr: u64, v: u64) {
    unsafe { std::ptr::write_unaligned(addr as *mut u64, v) }
}
/// NUL-terminated ASCII string at an absolute address (max 512 bytes).
fn m_cstr(addr: u64) -> String {
    let mut s = Vec::new();
    let mut p = addr;
    for _ in 0..512 {
        let b = unsafe { *(p as *const u8) };
        if b == 0 {
            break;
        }
        s.push(b);
        p += 1;
    }
    String::from_utf8_lossy(&s).into_owned()
}

/// Read a data-directory entry (rva, size) from a MAPPED image.
fn data_dir_mapped(base: u64, index: usize) -> Option<(u32, u32)> {
    let pe_off = m_rd_u32(base + 0x3C) as u64;
    if m_rd_u32(base + pe_off) != 0x0000_4550 {
        return None;
    }
    let opt = base + pe_off + 24;
    if m_rd_u16(opt) != 0x20B {
        return None;
    }
    let num_dirs = m_rd_u32(opt + 108) as usize;
    if index >= num_dirs {
        return None;
    }
    let dirs = opt + 112;
    Some((m_rd_u32(dirs + (index as u64) * 8), m_rd_u32(dirs + (index as u64) * 8 + 4)))
}

fn parse_pe_info(data: &[u8], name: &str) -> Result<PeInfo, String> {
    if data.len() < 64 || rd_u16(data, 0) != 0x5A4D {
        return Err(format!("{}: not a PE (bad MZ)", name));
    }
    let pe_off = rd_u32(data, 0x3C) as usize;
    if data.len() < pe_off + 24 || rd_u32(data, pe_off) != 0x0000_4550 {
        return Err(format!("{}: bad PE signature", name));
    }
    let coff = pe_off + 4;
    let machine = rd_u16(data, coff);
    if machine != 0x8664 {
        return Err(format!("{}: not x86-64 (machine {:#x})", name, machine));
    }
    let num_sections = rd_u16(data, coff + 2) as usize;
    let opt_size = rd_u16(data, coff + 16) as usize;
    let opt = coff + 20;
    if data.len() < opt + opt_size || rd_u16(data, opt) != 0x20B {
        return Err(format!("{}: not PE32+ (optional magic)", name));
    }
    let entry_rva = rd_u32(data, opt + 16) as u64;
    let image_base = rd_u64(data, opt + 24);
    let size_of_image = rd_u32(data, opt + 56) as u64;
    let size_of_headers = rd_u32(data, opt + 60) as usize;
    let num_dirs = rd_u32(data, opt + 108) as usize;
    let dirs_off = opt + 112;
    let sec_off = opt + opt_size;
    if data.len() < sec_off + num_sections * 40 {
        return Err(format!("{}: truncated section table", name));
    }
    let mut sections = Vec::with_capacity(num_sections);
    for i in 0..num_sections {
        let s = sec_off + i * 40;
        sections.push(Section {
            va: rd_u32(data, s + 12),
            vsize: rd_u32(data, s + 8),
            raw_ptr: rd_u32(data, s + 20),
            raw_size: rd_u32(data, s + 16),
            characteristics: rd_u32(data, s + 36),
        });
    }
    Ok(PeInfo {
        entry_rva,
        image_base,
        size_of_image,
        size_of_headers,
        num_dirs,
        dirs_off,
        sections,
    })
}

/// Map an image at an exact base: mmap RW, copy headers + sections,
/// apply DIR64 base relocations. No protections yet (the caller applies
/// them after import resolution, while the IAT is still writable).
fn map_image(info: &PeInfo, data: &[u8], base: u64) -> Result<(), String> {
    if base == 0 || info.size_of_image == 0 {
        return Err("map_image: bad base/size".to_string());
    }
    let mapped = unsafe {
        mmap(
            base as *mut c_void,
            info.size_of_image as usize,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE,
            -1,
            0,
        )
    };
    if mapped == MAP_FAILED || mapped as u64 != base {
        return Err(format!(
            "map_image: cannot map {:#x} bytes at {:#x}",
            info.size_of_image, base
        ));
    }
    unsafe {
        std::ptr::copy_nonoverlapping(
            data.as_ptr(),
            mapped as *mut u8,
            info.size_of_headers.min(data.len()),
        );
        for sec in &info.sections {
            if sec.raw_size == 0 {
                continue;
            }
            let dst = (mapped as *mut u8).add(sec.va as usize);
            let src_off = sec.raw_ptr as usize;
            let n = (sec.raw_size as usize).min(data.len().saturating_sub(src_off));
            std::ptr::copy_nonoverlapping(data.as_ptr().add(src_off), dst, n);
        }
    }
    // Base relocations, read from the MAPPED image (correct regardless of
    // file alignment). DIR64 entries only; type 0 is padding.
    let delta = (base as i64).wrapping_sub(info.image_base as i64);
    if delta != 0 {
        if let Some((reloc_rva, reloc_size)) = data_dir_mapped(base, 5) {
            let mut off = reloc_rva as u64;
            let end = off + reloc_size as u64;
            while off + 8 <= end {
                let page_rva = m_rd_u32(base + off) as u64;
                let block_size = m_rd_u32(base + off + 4) as u64;
                if block_size < 8 {
                    break;
                }
                let entries = (block_size - 8) / 2;
                for i in 0..entries {
                    let e = m_rd_u16(base + off + 8 + i * 2);
                    let typ = e >> 12;
                    let o = (e & 0x0FFF) as u64;
                    if typ == 10 {
                        // DIR64: the target need not be 8-aligned
                        // (packed pointers); Windows writes unaligned.
                        let p = base + page_rva + o;
                        let v = m_rd_u64(p);
                        m_wr_u64(p, (v as i64).wrapping_add(delta) as u64);
                    }
                }
                off += block_size;
            }
        }
    }
    // __security_cookie: the Windows loader writes a random value to the
    // load config's SecurityCookie slot at load time. The linker's
    // default (0x2b992ddfa232) makes __security_init_cookie
    // __fastfail(FAST_FAIL_GS_COOKIE_INIT=6), so a driver dies in
    // GsDriverEntry before DriverEntry runs. Do what the kernel loader
    // does: write a random non-default value.
    init_security_cookie(base, info.size_of_image);
    Ok(())
}

/// Read the load config (data directory 10) from the mapped image and
/// write a random __security_cookie. The SecurityCookie VA is read from
/// the mapped image (post-relocation), so it is the live address. No-op
/// if the image has no load config or no cookie slot.
fn init_security_cookie(base: u64, size_of_image: u64) {
    let Some((lc_rva, lc_size)) = data_dir_mapped(base, 10) else {
        return;
    };
    if lc_size < 96 {
        return;
    }
    let lc = base + lc_rva as u64;
    // IMAGE_LOAD_CONFIG_DIRECTORY64: EditList @80, SecurityCookie @88.
    let cookie_va = m_rd_u64(lc + 88);
    if cookie_va == 0 {
        return;
    }
    if cookie_va < base || cookie_va + 8 > base + size_of_image {
        return;
    }
    // Windows cookies are 48-bit: __security_check_cookie does
    // rol rcx,16; test cx,0xFFFF and fails if the top 16 bits are set.
    let mut cookie = random_cookie() & 0x0000_FFFF_FFFF_FFFF;
    if cookie == 0 || cookie == 0x2b99_2ddf_a232 {
        cookie ^= 0x0000_A5A5_A5A5_A5A5;
    }
    m_wr_u64(cookie_va, cookie);
}

/// A random 64-bit value: /dev/urandom first, time+pid xorshift fallback.
fn random_cookie() -> u64 {
    use std::io::Read;
    let mut buf = [0u8; 8];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        if f.read_exact(&mut buf).is_ok() {
            let v = u64::from_le_bytes(buf);
            if v != 0 && v != 0x2b99_2ddf_a232 {
                return v;
            }
        }
    }
    let mut x = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9e37_79b9_7f4a_7c15)
        ^ (std::process::id() as u64).wrapping_mul(0x2545_F491_4F6C_DD1D);
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    x
}

/// Apply per-section R/W/X protections (page-aligned).
fn apply_protections(base: u64, sections: &[Section]) -> Result<(), String> {
    for sec in sections {
        let mut prot = 0;
        if sec.characteristics & 0x4000_0000 != 0 {
            prot |= PROT_READ;
        }
        if sec.characteristics & 0x8000_0000 != 0 {
            prot |= PROT_WRITE;
        }
        if sec.characteristics & 0x2000_0000 != 0 {
            prot |= PROT_EXEC;
        }
        if prot == 0 {
            continue;
        }
        let start = page_align_down(base + sec.va as u64);
        let end = page_align_up(base + sec.va as u64 + sec.vsize.max(sec.raw_size) as u64);
        if end > start {
            let rc = unsafe { mprotect(start as *mut c_void, (end - start) as usize, prot) };
            if rc != 0 {
                return Err(format!("mprotect section {:#x} failed", sec.va));
            }
        }
    }
    Ok(())
}

// --- ApiSet (api-ms-win-*) -> host DLL, static prefix table ---
// Mirrors the C loader g_apiset_map. Unknown api-ms-win-* falls back to
// KERNEL32.dll (its exports are mostly forwarders to KERNELBASE/NTDLL).

// --- ApiSet (api-ms-win-*) -> host DLLs, ordered candidate lists ---
// Derived from the genuine Win11 26H2 ApiSet schema (apisetschema.dll,
// .apiset section, v6) for every apiset family the DLL chain imports.
// An apiset maps to an ORDERED list of host DLLs; the loader tries each
// in turn until the export is found (this is what the schema value list
// means). Prefixes are matched longest-first. Unknown api-ms-win-*
// falls back to KERNEL32.dll.

// --- Real ApiSet schema (apisetschema.dll, .apiset section, v6) ---
// The static prefix table below is only a fallback. The authoritative
// mapping is the schema itself: an apiset name maps to an ORDERED list
// of host DLLs for that EXACT version. Aggregating hosts across versions
// is wrong: e.g. api-ms-win-core-processenvironment-l1-1-0 resolves to
// kernelbase only, but the union across versions adds kernel32, whose
// GetStdHandle export is a jmp stub through KERNEL32 own IAT, which
// self-loops when the slot is filled with the stub address.

/// Parse the ApiSet schema into a map from lowercase apiset name (no
/// .dll) to the ordered host DLLs. Empty map if unreadable/unparseable.
fn load_apiset_schema(system32: &str) -> std::collections::HashMap<String, Vec<String>> {
    let mut map = std::collections::HashMap::new();
    let path = format!("{}/apisetschema.dll", system32);
    let data = match std::fs::read(&path) {
        Ok(d) => d,
        Err(_) => return map,
    };
    if data.len() < 64 || rd_u16(&data, 0) != 0x5A4D {
        return map;
    }
    let pe_off = rd_u32(&data, 0x3C) as usize;
    if data.len() < pe_off + 24 || rd_u32(&data, pe_off) != 0x0000_4550 {
        return map;
    }
    let coff = pe_off + 4;
    let num_sections = rd_u16(&data, coff + 2) as usize;
    let opt_size = rd_u16(&data, coff + 16) as usize;
    let sec_off = coff + 20 + opt_size;
    if data.len() < sec_off + num_sections * 40 {
        return map;
    }
    let mut apiset_off: Option<usize> = None;
    let mut apiset_size = 0usize;
    for i in 0..num_sections {
        let s = sec_off + i * 40;
        let mut name = String::new();
        for k in 0..8 {
            let b = data[s + k];
            if b == 0 {
                break;
            }
            name.push(b as char);
        }
        if name == ".apiset" {
            apiset_off = Some(rd_u32(&data, s + 20) as usize);
            apiset_size = rd_u32(&data, s + 16) as usize;
            break;
        }
    }
    let base = match apiset_off {
        Some(o) => o,
        None => return map,
    };
    if base + 28 > data.len() || base + apiset_size > data.len() {
        return map;
    }
    let rd32 = |off: usize| -> u32 {
        if off + 4 <= data.len() {
            rd_u32(&data, off)
        } else {
            0
        }
    };
    if rd32(base) != 6 {
        return map;
    }
    let count = rd32(base + 12) as usize;
    let entry_off = rd32(base + 16) as usize;
    let wstr = |off: usize, len_bytes: usize| -> String {
        let mut u16s = Vec::new();
        let mut p = base + off;
        let end = (base + off + len_bytes).min(data.len());
        while p + 2 <= end {
            u16s.push(rd_u16(&data, p));
            p += 2;
        }
        String::from_utf16_lossy(&u16s)
    };
    for i in 0..count {
        let e = base + entry_off + i * 24;
        if e + 24 > data.len() {
            break;
        }
        let name_off = rd32(e + 4) as usize;
        let name_len = rd32(e + 8) as usize;
        let val_off = rd32(e + 16) as usize;
        let val_count = rd32(e + 20) as usize;
        let name = wstr(name_off, name_len).to_ascii_lowercase();
        let mut hosts = Vec::new();
        for j in 0..val_count {
            let v = base + val_off + j * 20;
            if v + 20 > data.len() {
                break;
            }
            let vv_off = rd32(v + 12) as usize;
            let vv_len = rd32(v + 16) as usize;
            let host = wstr(vv_off, vv_len).to_ascii_lowercase();
            if !host.is_empty() {
                hosts.push(host);
            }
        }
        if !name.is_empty() && !hosts.is_empty() {
            map.insert(name, hosts);
        }
    }
    map
}

/// Split an apiset name into (family, version triple). The version is
/// the trailing -lA-B-C, e.g. api-ms-win-core-file-l1-1-0 gives family
/// api-ms-win-core-file and version (1, 1, 0).
fn split_apiset_version(name: &str) -> (String, Option<(u32, u32, u32)>) {
    if let Some(idx) = name.rfind("-l") {
        let ver_part = &name[idx + 2..];
        let parts: Vec<&str> = ver_part.split("-").collect();
        if parts.len() == 3 {
            if let (Ok(a), Ok(b), Ok(c)) = (
                parts[0].parse::<u32>(),
                parts[1].parse::<u32>(),
                parts[2].parse::<u32>(),
            ) {
                return (name[..idx].to_string(), Some((a, b, c)));
            }
        }
    }
    (name.to_string(), None)
}

/// Import loader state: the winroot System32, a case-insensitive file
/// listing, the loaded modules, and the bump allocator for DLL bases.
/// Static ApiSet prefix table (fallback when the real schema has no
/// entry for a family). Prefixes are matched longest-first; the table
/// above is generated sorted by prefix length descending.
const APISET_PREFIX_MAP: &[(&str, &[&str])] = &[
        ("api-ms-win-core-localization-obsolete", &["kernelbase.dll"]),
        ("api-ms-win-appmodel-runtime", &["kernelbase.dll"]),
        ("api-ms-win-core-misc", &["kernel32.dll", "kernelbase.dll"]),
        ("api-ms-win-core-path", &["kernelbase.dll"]),
        ("api-ms-win-core-processtopology-obsolete", &["kernelbase.dll"]),
        ("api-ms-win-core-shlwapi-obsolete", &["kernelbase.dll"]),
        ("api-ms-win-core-toolhelp", &["kernel32.dll", "kernelbase.dll"]),
        ("api-ms-win-core-version", &["kernelbase.dll"]),
        ("api-ms-win-core-version-private", &["kernelbase.dll"]),
        ("api-ms-win-core-versionansi", &["kernelbase.dll"]),
        ("api-ms-win-core-winrt-error", &["combase.dll"]),
        ("api-ms-win-core-winrt", &["combase.dll"]),
        ("api-ms-win-core-winrt-string", &["combase.dll"]),
        ("api-ms-win-eventing-classicprovider", &["advapi32.dll"]),
        ("api-ms-win-ntuser-sysparams", &["user32.dll"]),
        ("api-ms-win-oobe-notification", &["kernelbase.dll"]),
        ("api-ms-win-security-grouppolicy", &["kernelbase.dll"]),
        ("api-ms-win-shcore-obsolete", &["shcore.dll"]),
        ("api-ms-win-shcore-path", &["shcore.dll"]),
        ("api-ms-win-shcore-scaling", &["shcore.dll"]),
        ("api-ms-win-core-windowserrorreporting", &["kernelbase.dll"]),
        ("api-ms-win-core-localization-private", &["kernelbase.dll"]),
        ("api-ms-win-core-processenvironment", &["kernel32.dll", "kernelbase.dll"]),
        ("api-ms-win-core-threadpool-private", &["kernelbase.dll"]),
        ("api-ms-win-core-threadpool-legacy", &["kernelbase.dll"]),
        ("api-ms-win-core-kernel32-private", &["kernel32.dll"]),
        ("api-ms-win-security-appcontainer", &["kernelbase.dll"]),
        ("api-ms-win-security-base-private", &["kernelbase.dll"]),
        ("api-ms-win-core-kernel32-legacy", &["kernel32.dll"]),
        ("api-ms-win-core-processsnapshot", &["kernelbase.dll"]),
        ("api-ms-win-core-processtopology", &["kernel32.dll", "kernelbase.dll"]),
        ("api-ms-win-core-string-obsolete", &["kernel32.dll"]),
        ("api-ms-win-core-privateprofile", &["kernel32.dll"]),
        ("api-ms-win-core-processthreads", &["kernel32.dll", "kernelbase.dll"]),
        ("api-ms-win-core-shlwapi-legacy", &["kernelbase.dll"]),
        ("api-ms-win-core-systemtopology", &["kernelbase.dll"]),
        ("api-ms-win-eventing-controller", &["sechost.dll"]),
        ("api-ms-win-core-errorhandling", &["kernelbase.dll"]),
        ("api-ms-win-core-heap-obsolete", &["kernel32.dll"]),
        ("api-ms-win-core-libraryloader", &["kernelbase.dll"]),
        ("api-ms-win-core-normalization", &["kernelbase.dll"]),
        ("api-ms-win-service-management", &["sechost.dll"]),
        ("api-ms-win-core-largeinteger", &["kernelbase.dll"]),
        ("api-ms-win-core-localization", &["kernel32.dll", "kernelbase.dll"]),
        ("api-ms-win-eventing-consumer", &["sechost.dll"]),
        ("api-ms-win-eventing-provider", &["kernelbase.dll"]),
        ("api-ms-win-core-interlocked", &["kernelbase.dll"]),
        ("api-ms-win-gdi-internal-uap", &["gdi32full.dll"]),
        ("api-ms-win-core-psapi-ansi", &["kernelbase.dll"]),
        ("api-ms-win-core-rtlsupport", &["ntdll.dll"]),
        ("api-ms-win-core-sidebyside", &["kernel32.dll", "kernelbase.dll"]),
        ("api-ms-win-core-stringansi", &["kernelbase.dll"]),
        ("api-ms-win-core-threadpool", &["kernelbase.dll"]),
        ("api-ms-win-crt-environment", &["ucrtbase.dll"]),
        ("api-ms-win-service-private", &["sechost.dll"]),
        ("api-ms-win-core-appcompat", &["kernelbase.dll"]),
        ("api-ms-win-core-delayload", &["kernelbase.dll"]),
        ("api-ms-win-core-namedpipe", &["kernel32.dll", "kernelbase.dll"]),
        ("api-ms-win-core-namespace", &["kernel32.dll", "kernelbase.dll"]),
        ("api-ms-win-security-audit", &["sechost.dll"]),
        ("api-ms-win-service-winsvc", &["sechost.dll"]),
        ("api-ms-win-core-apiquery", &["kernelbase.dll", "ntdll.dll"]),
        ("api-ms-win-core-datetime", &["kernelbase.dll"]),
        ("api-ms-win-core-realtime", &["kernelbase.dll"]),
        ("api-ms-win-core-registry", &["advapi32.dll", "kernelbase.dll", "reguwpapi.dll"]),
        ("api-ms-win-core-timezone", &["kernelbase.dll"]),
        ("api-ms-win-security-base", &["advapi32.dll", "kernelbase.dll"]),
        ("api-ms-win-core-appinit", &["kernel32.dll", "kernelbase.dll"]),
        ("api-ms-win-core-console", &["kernel32.dll", "kernelbase.dll"]),
        ("api-ms-win-core-marshal", &["combase.dll"]),
        ("api-ms-win-core-profile", &["kernelbase.dll"]),
        ("api-ms-win-core-psm-key", &["kernelbase.dll"]),
        ("api-ms-win-core-sysinfo", &["advapi32.dll", "kernelbase.dll"]),
        ("api-ms-win-service-core", &["advapi32.dll", "sechost.dll"]),
        ("api-ms-win-core-fibers", &["kernelbase.dll"]),
        ("api-ms-win-core-handle", &["kernelbase.dll"]),
        ("api-ms-win-core-memory", &["kernelbase.dll"]),
        ("api-ms-win-core-quirks", &["kernelbase.dll"]),
        ("api-ms-win-core-string", &["kernel32.dll", "kernelbase.dll"]),
        ("api-ms-win-core-xstate", &["kernelbase.dll", "ntdll.dll"]),
        ("api-ms-win-crt-private", &["ucrtbase.dll"]),
        ("api-ms-win-crt-runtime", &["ucrtbase.dll"]),
        ("api-ms-win-core-atoms", &["kernel32.dll"]),
        ("api-ms-win-core-debug", &["dbgcore.dll", "kernelbase.dll"]),
        ("api-ms-win-core-psapi", &["kernelbase.dll"]),
        ("api-ms-win-core-synch", &["kernel32.dll", "kernelbase.dll"]),
        ("api-ms-win-core-wow64", &["kernelbase.dll"]),
        ("api-ms-win-crt-locale", &["ucrtbase.dll"]),
        ("api-ms-win-crt-string", &["ucrtbase.dll"]),
        ("api-ms-win-core-comm", &["kernelbase.dll"]),
        ("api-ms-win-core-file", &["kernel32.dll", "kernelbase.dll", "windows.storage.onecore.dll"]),
        ("api-ms-win-core-heap", &["kernel32.dll", "kernelbase.dll"]),
        ("api-ms-win-core-util", &["kernel32.dll", "kernelbase.dll"]),
        ("api-ms-win-crt-stdio", &["ucrtbase.dll"]),
        ("api-ms-win-core-com", &["ole32.dll"]),
        ("api-ms-win-core-crt", &["kernelbase.dll", "ntdll.dll"]),
        ("api-ms-win-core-job", &["kernel32.dll", "kernelbase.dll"]),
        ("api-ms-win-core-pcw", &["kernelbase.dll"]),
        ("api-ms-win-crt-heap", &["ucrtbase.dll"]),
        ("api-ms-win-crt-math", &["ucrtbase.dll"]),
        ("api-ms-win-core-io", &["kernel32.dll", "kernelbase.dll"]),
        ("api-ms-win-ntuser", &["user32.dll"]),
        ("api-ms-win-crt-", &["ucrtbase.dll"]),
        ("api-ms-win-dx", &["gdi32.dll"]),
];

pub struct Loader {
    /// Lowercase filename -> full path, built once from a System32 listing.
    dir_cache: Vec<(String, String)>,
    /// Override directory (our DLLs). Checked before dir_cache in
    /// find_dll_file, so our ntdll/kernelbase/kernel32 load instead of
    /// the genuine ones when present. None = no override.
    override_dir: Option<String>,
    /// Loaded DLLs (registered immediately after mapping, before their
    /// own imports resolve - so a DLL importing from itself via an
    /// ApiSet alias does not look like a cycle).
    pub modules: Vec<LoadedModule>,
    /// Next free base for a DLL (bump allocator, 64K-aligned).
    next_base: u64,
    /// Dependency edges (importer base -> provider base), recorded
    /// while resolving imports. Drives the DllMain call order.
    pub dep_edges: Vec<(u64, u64)>,
    /// Real ApiSet schema (apisetschema.dll): lowercase apiset name
    /// (no .dll) -> ordered host DLLs. Empty if unreadable; the static
    /// prefix table is the fallback.
    apiset_schema: std::collections::HashMap<String, Vec<String>>,
}

impl Loader {
    pub fn new(system32: &str) -> Result<Loader, String> {
        let mut dir_cache = Vec::new();
        let rd = std::fs::read_dir(system32)
            .map_err(|e| format!("read System32 {}: {}", system32, e))?;
        for ent in rd.flatten() {
            let p = ent.path();
            if let Some(fname) = p.file_name().and_then(|n| n.to_str()) {
                dir_cache.push((fname.to_ascii_lowercase(), p.to_string_lossy().into_owned()));
            }
        }
        Ok(Loader {
            dir_cache,
            override_dir: None,
            modules: Vec::new(),
            next_base: 0,
            dep_edges: Vec::new(),
            apiset_schema: load_apiset_schema(system32),
        })
    }

    /// Set the override directory (our DLLs). Checked first in
    /// find_dll_file.
    pub fn set_override_dir(&mut self, dir: &str) {
        self.override_dir = Some(dir.to_string());
    }

    /// Ordered candidate host DLLs for a (possibly ApiSet) import name.
    /// Consults the real ApiSet schema first (exact versioned name,
    /// then closest version in the same family), then the static
    /// prefix table. Non-ApiSet names return themselves.
    fn apiset_candidates(&self, dll_name: &str) -> Vec<String> {
        let lower = dll_name.to_ascii_lowercase();
        if !lower.starts_with("api-ms-win-") && !lower.starts_with("ext-ms-win-") {
            return vec![dll_name.to_string()];
        }
        let key = lower.strip_suffix(".dll").unwrap_or(&lower).to_string();
        if let Some(hosts) = self.apiset_schema.get(&key) {
            return hosts.clone();
        }
        // Version fallback: same family AND same contract level (the
        // number after -l). l1 and l2 are different contracts; comparing
        // the full (level, a, b) tuple across levels picks the wrong
        // host (e.g. xstate-l1-1-3 -> ntdll for a l2-1-0 request, when
        // the l2 contract lives in kernelbase). Within one level, take
        // the greatest version <= requested, else the smallest above.
        let (family, want_ver) = split_apiset_version(&key);
        if let Some((wlevel, wa, wb)) = want_ver {
            let mut best: Option<((u32, u32), Vec<String>)> = None;
            let mut best_above: Option<((u32, u32), Vec<String>)> = None;
            for (name, hosts) in &self.apiset_schema {
                let (fam, ver) = split_apiset_version(name);
                if fam != family {
                    continue;
                }
                let (level, a, b) = match ver {
                    Some(v) => v,
                    None => continue,
                };
                if level != wlevel {
                    continue;
                }
                let vab = (a, b);
                let wab = (wa, wb);
                if vab <= wab {
                    if best.as_ref().map_or(true, |(bv, _)| vab > *bv) {
                        best = Some((vab, hosts.clone()));
                    }
                } else if best_above.as_ref().map_or(true, |(bv, _)| vab < *bv) {
                    best_above = Some((vab, hosts.clone()));
                }
            }
            if let Some((_, hosts)) = best {
                return hosts;
            }
            if let Some((_, hosts)) = best_above {
                return hosts;
            }
        }
        for (prefix, hosts) in APISET_PREFIX_MAP {
            if lower.starts_with(prefix) {
                return hosts.iter().map(|h| h.to_string()).collect();
            }
        }
        vec!["KERNEL32.dll".to_string()]
    }

    /// Case-insensitive DLL file lookup. Tries the name as-is, then with
    /// ".dll" appended (forwarder targets often omit the extension).
    fn find_dll_file(&self, lower_name: &str) -> Option<String> {
        // Our-DLL override: checked before the System32 dir_cache.
        if let Some(od) = &self.override_dir {
            let p = format!("{}/{}", od, lower_name);
            if std::path::Path::new(&p).exists() {
                return Some(p);
            }
            let p2 = format!("{}/{}.dll", od, lower_name);
            if std::path::Path::new(&p2).exists() {
                return Some(p2);
            }
        }
        if let Some((_, p)) = self.dir_cache.iter().find(|(n, _)| n == lower_name) {
            return Some(p.clone());
        }
        let with_ext = format!("{}.dll", lower_name);
        self.dir_cache
            .iter()
            .find(|(n, _)| n == &with_ext)
            .map(|(_, p)| p.clone())
    }

    /// Base of the loaded module containing `addr`, if any. Used to
    /// record the dependency edge for a resolved import address.
    fn module_containing(&self, addr: u64) -> Option<u64> {
        self.modules
            .iter()
            .find(|m| addr >= m.base && addr < m.base + m.size)
            .map(|m| m.base)
    }

    /// Base of an already-loaded module for a (possibly ApiSet) import
    /// name, without loading anything. None if it is not loaded yet.
    /// Delay-load resolution uses this so it never pulls in a new DLL
    /// (and its whole tree) at load time: Windows resolves delay
    /// imports lazily, on first call.
    fn loaded_base(&self, dll_name: &str) -> Option<u64> {
        for cand in self.apiset_candidates(dll_name) {
            let key = normalize_module_key(&cand);
            if let Some(m) = self.modules.iter().find(|m| m.name == key) {
                return Some(m.base);
            }
        }
        None
    }
}

/// Resolve one export from a loaded DLL. Handles forwarders by loading
/// the target DLL and resolving recursively (depth limit 8).
fn finish_export(
    loader: &mut Loader,
    dll_base: u64,
    exp_rva: u32,
    exp_size: u32,
    func_rva: u32,
    depth: usize,
) -> Result<u64, String> {
    if func_rva >= exp_rva && func_rva < exp_rva + exp_size {
        let fwd = m_cstr(dll_base + func_rva as u64);
        let dot = fwd
            .find(".")
            .ok_or_else(|| format!("bad forwarder string {:?}", fwd))?;
        let (dll_part, func_part) = (&fwd[..dot], &fwd[dot + 1..]);
        let target = load_dll(loader, dll_part)?;
        if let Some(ord) = func_part.strip_prefix("#") {
            let o: u16 = ord
                .parse()
                .map_err(|_| format!("bad forwarder ordinal {:?}", fwd))?;
            return resolve_export_by_ordinal(loader, target, o, depth + 1);
        }
        return resolve_export_by_name(loader, target, func_part, depth + 1);
    }
    Ok(dll_base + func_rva as u64)
}

fn module_name(loader: &Loader, base: u64) -> String {
    loader
        .modules
        .iter()
        .find(|m| m.base == base)
        .map(|m| m.name.clone())
        .unwrap_or_else(|| format!("{:#x}", base))
}

/// Resolve an export by name from an already-mapped module, without
/// following forwarders: the export must be implemented in the module
/// itself (RtlCreateHeap is, in ntdll). Used by the heap setup to find
/// RtlCreateHeap in the loaded ntdll without needing the Loader.
pub fn resolve_export_direct(module_base: u64, name: &str) -> Result<u64, String> {
    let (exp_rva, _exp_size) = data_dir_mapped(module_base, 0)
        .ok_or_else(|| format!("no export directory in module at {:#x}", module_base))?;
    if exp_rva == 0 {
        return Err(format!("module at {:#x} has no exports", module_base));
    }
    let exp = module_base + exp_rva as u64;
    let num_names = m_rd_u32(exp + 24) as usize;
    let addr_names = m_rd_u32(exp + 32) as u64;
    let addr_ordinals = m_rd_u32(exp + 36) as u64;
    let addr_funcs = m_rd_u32(exp + 28) as u64;
    for i in 0..num_names {
        let name_rva = m_rd_u32(module_base + addr_names + (i * 4) as u64);
        let cand = m_cstr(module_base + name_rva as u64);
        if cand == name {
            let ord_idx = m_rd_u16(module_base + addr_ordinals + (i * 2) as u64) as usize;
            let func_rva = m_rd_u32(module_base + addr_funcs + (ord_idx * 4) as u64);
            return Ok(module_base + func_rva as u64);
        }
    }
    Err(format!("{:#x}!{} not found", module_base, name))
}

fn resolve_export_by_name(
    loader: &mut Loader,
    dll_base: u64,
    name: &str,
    depth: usize,
) -> Result<u64, String> {
    if depth > 8 {
        return Err(format!("forwarder chain too deep resolving {}", name));
    }
    let (exp_rva, exp_size) = data_dir_mapped(dll_base, 0)
        .ok_or_else(|| format!("no export directory in module at {:#x}", dll_base))?;
    if exp_rva == 0 {
        return Err(format!("module at {:#x} has no exports", dll_base));
    }
    let exp = dll_base + exp_rva as u64;
    let num_names = m_rd_u32(exp + 24) as usize;
    let addr_names = m_rd_u32(exp + 32) as u64;
    let addr_ordinals = m_rd_u32(exp + 36) as u64;
    let addr_funcs = m_rd_u32(exp + 28) as u64;
    for i in 0..num_names {
        let name_rva = m_rd_u32(dll_base + addr_names + (i * 4) as u64);
        let cand = m_cstr(dll_base + name_rva as u64);
        if cand == name {
            let ord_idx = m_rd_u16(dll_base + addr_ordinals + (i * 2) as u64) as usize;
            let func_rva = m_rd_u32(dll_base + addr_funcs + (ord_idx * 4) as u64);
            return finish_export(loader, dll_base, exp_rva, exp_size, func_rva, depth);
        }
    }
    Err(format!(
        "{}!{} not found",
        module_name(loader, dll_base),
        name
    ))
}

fn resolve_export_by_ordinal(
    loader: &mut Loader,
    dll_base: u64,
    ordinal: u16,
    depth: usize,
) -> Result<u64, String> {
    if depth > 8 {
        return Err(format!(
            "forwarder chain too deep resolving ordinal {}",
            ordinal
        ));
    }
    let (exp_rva, exp_size) = data_dir_mapped(dll_base, 0)
        .ok_or_else(|| format!("no export directory in module at {:#x}", dll_base))?;
    if exp_rva == 0 {
        return Err(format!("module at {:#x} has no exports", dll_base));
    }
    let exp = dll_base + exp_rva as u64;
    let base_ord = m_rd_u32(exp + 16);
    let num_funcs = m_rd_u32(exp + 20) as usize;
    let idx = (ordinal as u32)
        .checked_sub(base_ord)
        .ok_or_else(|| format!("ordinal {} below base {}", ordinal, base_ord))? as usize;
    if idx >= num_funcs {
        return Err(format!(
            "ordinal {} out of range in {}",
            ordinal,
            module_name(loader, dll_base)
        ));
    }
    let addr_funcs = m_rd_u32(exp + 28) as u64;
    let func_rva = m_rd_u32(dll_base + addr_funcs + (idx * 4) as u64);
    finish_export(loader, dll_base, exp_rva, exp_size, func_rva, depth)
}

/// Load a DLL from the winroot System32 (ApiSet names resolved first),
/// map it at the next free base, resolve its own imports recursively,
/// apply its section protections. Returns its base.
fn load_dll(loader: &mut Loader, dll_name: &str) -> Result<u64, String> {
    let host = loader.apiset_candidates(dll_name).into_iter().next().unwrap_or_else(|| dll_name.to_string());
    let key = normalize_module_key(&host);
    if let Some(m) = loader.modules.iter().find(|m| m.name == key) {
        return Ok(m.base);
    }
    let path = loader.find_dll_file(&key).ok_or_else(|| {
        format!(
            "DLL not found in System32: {} (imported as {})",
            host, dll_name
        )
    })?;
    let data = std::fs::read(&path).map_err(|e| format!("read {}: {}", path, e))?;
    let info = parse_pe_info(&data, &path)?;
    let base = loader.next_base;
    loader.next_base = align_up_64k(base + info.size_of_image);
    map_image(&info, &data, base)?;
    // Register immediately: the DLL own imports may reference itself
    // through an ApiSet alias, and that is not a cycle.
    loader.modules.push(LoadedModule {
        name: key,
        base,
        size: info.size_of_image,
        entry: base + info.entry_rva,
        path: path.clone(),
    });
    resolve_imports(loader, base, &info)?;
    resolve_delay_imports(loader, base, &info)?;
    apply_protections(base, &info.sections)?;
    Ok(base)
}

/// Resolve one image import directory: for each descriptor, load the
/// named DLL and write each resolved function address into the IAT.
/// True if `addr` is a re-export stub that jumps through the importing
/// module's own IAT: `jmp qword ptr [rip+disp32]` (FF 25) whose target
/// lies inside [importer_base, importer_base + importer_size).
/// kernel32's exports for ApiSet functions (e.g. GetCurrentProcessId,
/// GetStdHandle) are exactly this: a stub in kernel32 .text that jumps
/// through kernel32's own IAT slot for the ApiSet import. If that stub
/// address is written into the slot itself, the stub jumps to itself
/// forever (ucrtbase DllMain hangs calling GetCurrentProcessId).
/// A genuine implementation never jumps back into the importer, so a
/// stub result must be skipped and the next candidate tried.
fn is_self_iat_stub(addr: u64, importer_base: u64, importer_size: u64) -> bool {
    // A self-IAT stub is `jmp [rip+disp32]` (FF 25), optionally prefixed
    // by a REX byte (0x48 REX.W in practice: `48 FF 25 disp32`, 7 bytes).
    // The old check only matched the 6-byte form, so the 534 REX-prefixed
    // kernel32 stubs (e.g. TlsAlloc) were never skipped and a self-loop
    // was written into the IAT (ucrtbase DllMain hang).
    let mut off: u64 = 0;
    if (0x40..=0x4f).contains(&m_rd_u8(addr)) {
        off = 1;
    }
    if m_rd_u8(addr + off) != 0xFF || m_rd_u8(addr + off + 1) != 0x25 {
        return false;
    }
    let disp = m_rd_u32(addr + off + 2) as i32 as i64;
    let target = addr as i64 + off as i64 + 6 + disp;
    target >= importer_base as i64 && target < (importer_base + importer_size) as i64
}

/// Resolve a named import from a (possibly ApiSet) DLL name, trying each
/// candidate host DLL in schema order until the export is found.
/// A candidate that resolves to a self-IAT stub (see is_self_iat_stub)
/// is skipped: it is a re-export trampoline, not the implementation.
fn resolve_named_import(
    loader: &mut Loader,
    dll_name: &str,
    func: &str,
    importer_base: u64,
    importer_size: u64,
) -> Result<u64, String> {
    // Data imports resolve to guest data blocks, not function stubs:
    // data_addr() returns Some only for known data symbols
    // (HalDispatchTable, SeExports, object types, ...), None for real
    // functions, so trying it first is safe for every import.
    // SeExports is a PSE_EXPORTS pointer variable, not the struct --
    // without this the slot would hold a shim fn address and dxgkrnl
    // dereferencing it as the struct base faults.
    if let Some(a) = crate::ntshim::data_addr(dll_name, func)
        .or_else(|| crate::ntshim::data_addr("ntoskrnl.exe", func))
    {
        return Ok(a);
    }
    // ntoskrnl shim: genuine kernel imports resolve to Rust functions
    // before the ApiSet candidate loop (which would try to load the DLL
    // from disk and fail — ntoskrnl.sys is not a loadable DLL here).
    if let Some(a) = crate::ntshim::shim_lookup(dll_name, func) {
        return Ok(a);
    }
    // bcryptPrimitives.dll is not loaded (its DllMain returns FALSE),
    // but rpcrt4 delay-imports ProcessPrng from it. Our ntdll provides
    // a real ProcessPrng; resolve it there instead of leaving the slot
    // NULL (a NULL delay-import slot segfaults on first call).
    if dll_name.eq_ignore_ascii_case("bcryptprimitives.dll") && func == "ProcessPrng" {
        if let Some(b) = loader.loaded_base("ntdll.dll") {
            if let Ok(a) = resolve_export_by_name(loader, b, "ProcessPrng", 0) {
                return Ok(a);
            }
        }
    }
    // COM ApiSet: the genuine combase CoInitializeEx fails here (no
    // COM apartment in our env) and Notepad's WinMain exits on a
    // negative HRESULT. Route the COM ApiSet entry points to our
    // ntdll implementations instead.
    if dll_name.eq_ignore_ascii_case("api-ms-win-core-com-l1-1-0.dll")
        && matches!(func, "CoInitializeEx" | "CoUninitialize" | "CoCreateGuid")
    {
        if let Some(b) = loader.loaded_base("ntdll.dll") {
            if let Ok(a) = resolve_export_by_name(loader, b, func, 0) {
                return Ok(a);
            }
        }
    }
    // USER32 cursor/accelerator loads: the genuine user32 LoadCursorW
    // and LoadAcceleratorsW fail here (their FindResourceExW lookups
    // return NULL), so Notepad init dies on the NULL checks. Route
    // them to our kernelbase implementations (dummy non-NULL handles).
    if dll_name.eq_ignore_ascii_case("user32.dll")
        && matches!(func, "LoadCursorW" | "LoadAcceleratorsW" | "RegisterClassExW" | "CreateWindowExW")
    {
        if let Some(b) = loader.loaded_base("kernelbase.dll") {
            if let Ok(a) = resolve_export_by_name(loader, b, func, 0) {
                return Ok(a);
            }
        }
    }
    // Do not load bcryptPrimitives.dll for any other function: its
    // DllMain returns FALSE and would fail the whole load. Only
    // ProcessPrng (above) is shimmed; the rest stay unresolved.
    if dll_name.eq_ignore_ascii_case("bcryptprimitives.dll") {
        return Err(format!(
            "{} not loaded (DllMain fails); only ProcessPrng is shimmed",
            dll_name
        ));
    }
    let mut last_err = String::new();
    for cand in loader.apiset_candidates(dll_name) {
        match load_dll(loader, &cand) {
            Ok(base) => match resolve_export_by_name(loader, base, func, 0) {
                Ok(a) => {
                    if is_self_iat_stub(a, importer_base, importer_size) {
                        eprintln!(
                            "nanokrnl: {}!{}: {} resolved to self-IAT stub {:#x} (importer {:#x}), skipped",
                            dll_name, func, cand, a, importer_base
                        );
                        last_err = format!(
                            "{} resolved to self-IAT stub {:#x}",
                            cand, a
                        );
                        continue;
                    }
                    return Ok(a);
                }
                Err(e) => last_err = e,
            },
            Err(e) => last_err = e,
        }
    }
    Err(format!("{}!{} not found (tried {})", dll_name, func, last_err))
}

/// Resolve an ordinal import from a (possibly ApiSet) DLL name.
fn resolve_ordinal_import(
    loader: &mut Loader,
    dll_name: &str,
    ord: u16,
    importer_base: u64,
    importer_size: u64,
) -> Result<u64, String> {
    if let Some(a) = crate::ntshim::shim_lookup_ordinal(dll_name, ord) {
        return Ok(a);
    }
    let mut last_err = String::new();
    for cand in loader.apiset_candidates(dll_name) {
        match load_dll(loader, &cand) {
            Ok(base) => match resolve_export_by_ordinal(loader, base, ord, 0) {
                Ok(a) => {
                    if is_self_iat_stub(a, importer_base, importer_size) {
                        eprintln!(
                            "nanokrnl: {}!#{}: {} resolved to self-IAT stub {:#x} (importer {:#x}), skipped",
                            dll_name, ord, cand, a, importer_base
                        );
                        last_err = format!(
                            "{} resolved to self-IAT stub {:#x}",
                            cand, a
                        );
                        continue;
                    }
                    return Ok(a);
                }
                Err(e) => last_err = e,
            },
            Err(e) => last_err = e,
        }
    }
    Err(format!("{}!#{} not found (tried {})", dll_name, ord, last_err))
}

/// Resolve one thunk table: walk the import lookup table at `ilt_rva`,
/// resolve each entry (by name or ordinal) from `dll_name`, and write the
/// address into the first-thunk table at `ft_rva`. Records a dependency
/// edge (importer base -> provider base) for each resolved address.
/// If `tolerate` is set, an unresolvable entry is logged and its IAT
/// slot left untouched (Windows delay-load semantics: fail on first
/// call, not at load time); otherwise the first failure aborts.
fn resolve_thunks(
    loader: &mut Loader,
    base: u64,
    ilt_rva: u32,
    ft_rva: u32,
    dll_name: &str,
    tolerate: bool,
    importer_size: u64,
) -> Result<(), String> {
    let mut i = 0usize;
    loop {
        let thunk = m_rd_u64(base + ilt_rva as u64 + (i * 8) as u64);
        if thunk == 0 {
            break;
        }
        let r = if thunk & 0x8000_0000_0000_0000 != 0 {
            resolve_ordinal_import(loader, dll_name, (thunk & 0xFFFF) as u16, base, importer_size)
        } else {
            let nm = m_cstr(base + thunk + 2);
            resolve_named_import(loader, dll_name, &nm, base, importer_size)
        };
        let addr = match r {
            Ok(a) => a,
            Err(e) => {
                if tolerate {
                    eprintln!("nanokrnl: delay import {}: unresolved, left as-is: {}", dll_name, e);
                    i += 1;
                    continue;
                }
                return Err(e);
            }
        };
        if let Some(dep) = loader.module_containing(addr) {
            if dep != base {
                loader.dep_edges.push((base, dep));
            }
        }
        m_wr_u64(base + ft_rva as u64 + (i * 8) as u64, addr);
        i += 1;
    }
    Ok(())
}

/// Resolve one image import directory: for each descriptor, resolve each
/// imported function (by name or ordinal) across the candidate host DLLs
/// and write the address into the IAT.
fn resolve_imports(loader: &mut Loader, base: u64, info: &PeInfo) -> Result<(), String> {
    if info.num_dirs <= 1 {
        return Ok(());
    }
    let imp_rva = m_rd_u32(base + info.dirs_off as u64 + 1 * 8) as usize;
    if imp_rva == 0 {
        return Ok(());
    }
    let mut desc = base + imp_rva as u64;
    loop {
        let oft = m_rd_u32(desc);
        let name_rva = m_rd_u32(desc + 12);
        let ft = m_rd_u32(desc + 16);
        if oft == 0 && name_rva == 0 && ft == 0 {
            break;
        }
        let dll_name = m_cstr(base + name_rva as u64);
        if dll_name.is_empty() {
            return Err(format!("import descriptor at {:#x}: empty DLL name", desc));
        }
        eprintln!("nanokrnl: resolving imports from {}", dll_name);
        let ilt_rva = if oft != 0 { oft } else { ft };
        resolve_thunks(loader, base, ilt_rva, ft, &dll_name, false, info.size_of_image)?;
        desc += 20;
    }
    Ok(())
}

/// Resolve delay-load imports (directory 13) the same way as regular
/// imports: for each delay descriptor, load the named DLL, resolve each
/// thunk, write the address into the delay IAT, and fill the module
/// handle slot with the DLL base. Resolving up front (instead of on
/// first call) keeps the CRT path from dying on its first delay-load.
fn resolve_delay_imports(loader: &mut Loader, base: u64, info: &PeInfo) -> Result<(), String> {
    if info.num_dirs <= 13 {
        return Ok(());
    }
    let (delay_rva, _delay_size) = match data_dir_mapped(base, 13) {
        Some(d) => d,
        None => return Ok(()),
    };
    if delay_rva == 0 {
        return Ok(());
    }
    let mut desc = base + delay_rva as u64;
    loop {
        let attrs = m_rd_u32(desc);
        let name_rva = m_rd_u32(desc + 4);
        let mod_handle_rva = m_rd_u32(desc + 8);
        let iat_rva = m_rd_u32(desc + 12);
        let int_rva = m_rd_u32(desc + 16);
        if attrs == 0 && name_rva == 0 && mod_handle_rva == 0 && iat_rva == 0 && int_rva == 0 {
            break;
        }
        if name_rva == 0 || iat_rva == 0 || int_rva == 0 {
            return Err(format!("delay descriptor at {:#x}: missing name/IAT/INT", desc));
        }
        let dll_name = m_cstr(base + name_rva as u64);
        if dll_name.is_empty() {
            return Err(format!("delay descriptor at {:#x}: empty DLL name", desc));
        }
        eprintln!("nanokrnl: resolving delay imports from {}", dll_name);
        // Surgical shim table: functions our ntdll provides for DLLs
        // that are not loaded (bcryptPrimitives DllMain FALSE; the
        // com-apartmentrestriction ApiSet has no host export). Resolve
        // ONLY these thunks; leave the rest of the descriptor NULL (as
        // before). Resolving every delay thunk up front pulls in ~90
        // DLLs and crashes rpcrtremote.
        // (func name, source DLL that provides it)
        const DELAY_SHIMS: &[(&str, &str)] = &[
            ("ProcessPrng", "ntdll.dll"),
            ("IsProcessRestrictedToSingleApartment", "ntdll.dll"),
            ("OnInitializationOfSingleThreadedApartment", "ntdll.dll"),
            ("GetCurrentPackageId", "kernelbase.dll"),
            ("SHGetKnownFolderPath", "kernelbase.dll"),
            ("DragAcceptFiles", "kernelbase.dll"),
        ];
        {
            let mut i = 0usize;
            let mut shimmed = false;
            loop {
                let thunk = m_rd_u64(base + int_rva as u64 + (i * 8) as u64);
                if thunk == 0 {
                    break;
                }
                if thunk & 0x8000_0000_0000_0000 == 0 {
                    let nm = m_cstr(base + thunk + 2);
                    for (fname, src) in DELAY_SHIMS {
                        if nm == *fname {
                            if let Some(sb) = loader.loaded_base(src) {
                                if let Ok(addr) = resolve_export_by_name(loader, sb, fname, 0) {
                                    m_wr_u64(base + iat_rva as u64 + (i * 8) as u64, addr);
                                    eprintln!(
                                        "nanokrnl: delay import {}!{} -> {:#x}",
                                        dll_name, fname, addr
                                    );
                                    shimmed = true;
                                }
                            }
                            break;
                        }
                    }
                }
                i += 1;
            }
            // If this descriptor is one whose host DLL is not loaded
            // AND we shimmed its only needed function, skip the normal
            // path (which would leave it lazy anyway). Otherwise fall
            // through to the normal loaded-or-lazy handling below.
            let _ = shimmed;
        }
        let dll_base = match loader.loaded_base(&dll_name) {
            Some(b) => b,
            None => {
                eprintln!("nanokrnl: delay import {}: not loaded yet, left lazy", dll_name);
                desc += 32;
                continue;
            }
        };
        m_wr_u64(base + mod_handle_rva as u64, dll_base);
        resolve_thunks(loader, base, int_rva, iat_rva, &dll_name, true, info.size_of_image)?;
        desc += 32;
    }
    Ok(())
}
/// Load a PE plus its import DLLs from the winroot System32. The main
/// image maps at its ImageBase (preferred base, then fallbacks); DLLs map
/// adjacent after it. Returns the main image, the loaded DLLs, and the
/// end of the contiguous span (the SUD INCLUSIVE_ON blocked range).
pub fn load_pe_full(path: &str, system32: &str) -> Result<LoadedSet, String> {
    load_pe_full_with_override(path, system32, None)
}

/// load_pe_full with an optional override directory (our DLLs).
/// When override_dir is Some, DLLs found there load instead of the
/// System32 copies (see Loader::find_dll_file).
pub fn load_pe_full_with_override(
    path: &str,
    system32: &str,
    override_dir: Option<&str>,
) -> Result<LoadedSet, String> {
    let data = std::fs::read(path).map_err(|e| format!("read {}: {}", path, e))?;
    let info = parse_pe_info(&data, path)?;
    let mut bases = vec![info.image_base, PREFERRED_BASE];
    bases.extend_from_slice(&FALLBACK_BASES);
    bases.dedup();
    let mut main_base = 0u64;
    for b in bases {
        if b == 0 || info.size_of_image == 0 {
            continue;
        }
        match map_image(&info, &data, b) {
            Ok(()) => {
                main_base = b;
                break;
            }
            Err(_) => continue,
        }
    }
    if main_base == 0 {
        return Err(format!(
            "{}: cannot map {:#x} bytes at any fixed base",
            path, info.size_of_image
        ));
    }
    let mut loader = Loader::new(system32)?;
    if let Some(od) = override_dir {
        loader.set_override_dir(od);
    }
    loader.next_base = align_up_64k(main_base + info.size_of_image);
    loader.modules.push(LoadedModule {
        name: path
            .rsplit("/")
            .next()
            .unwrap_or(path)
            .to_ascii_lowercase(),
        base: main_base,
        size: info.size_of_image,
        entry: main_base + info.entry_rva,
        path: path.to_string(),
    });
    resolve_imports(&mut loader, main_base, &info)?;
    resolve_delay_imports(&mut loader, main_base, &info)?;
    apply_protections(main_base, &info.sections)?;
    let span_end = loader.next_base;
    let mut dlls = loader.modules;
    dlls.remove(0); // the main image is modules[0]; the rest are DLLs
    let dep_edges = loader.dep_edges;
    Ok(LoadedSet {
        main: LoadedImage {
            base: main_base,
            size: info.size_of_image,
            entry: main_base + info.entry_rva,
            path: path.to_string(),
        },
        modules: dlls,
        span_end,
        dep_edges,
    })
}

/// Dependency-first (topological) order of the loaded DLLs for DllMain
/// calls: a module DllMain runs after all of its dependencies DllMains.
/// DFS post-order from the main image over dep_edges; the main image is
/// excluded (its entry point runs separately, after all DllMains).
/// Modules unreachable from the main image are appended in load order.
pub fn dllmain_order(loaded: &LoadedSet) -> Vec<LoadedModule> {
    fn visit(
        base: u64,
        loaded: &LoadedSet,
        order: &mut Vec<LoadedModule>,
        visited: &mut std::collections::HashSet<u64>,
        visiting: &mut std::collections::HashSet<u64>,
    ) {
        if visited.contains(&base) || !visiting.insert(base) {
            return;
        }
        for (from, to) in &loaded.dep_edges {
            if *from == base {
                visit(*to, loaded, order, visited, visiting);
            }
        }
        visiting.remove(&base);
        visited.insert(base);
        if base != loaded.main.base {
            if let Some(m) = loaded.modules.iter().find(|m| m.base == base) {
                order.push(m.clone());
            }
        }
    }
    let mut order: Vec<LoadedModule> = Vec::new();
    let mut visited: std::collections::HashSet<u64> = std::collections::HashSet::new();
    let mut visiting: std::collections::HashSet<u64> = std::collections::HashSet::new();
    visit(loaded.main.base, loaded, &mut order, &mut visited, &mut visiting);
    for m in &loaded.modules {
        if !visited.contains(&m.base) {
            order.push(m.clone());
        }
    }
    order
}
