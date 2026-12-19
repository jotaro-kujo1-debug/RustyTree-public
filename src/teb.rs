//! Minimal TEB + PEB for the orakernel nt-seam.
//!
//! Genuine Win32 code reads the TEB via GS (gs:0x30 is Self,
//! gs:0x60 is the PEB) and the PEB for process parameters
//! (GetStdHandle reads PEB ProcessParameters StandardOutput).
//! We allocate a 2-page TEB and a PEB page, point GS at the TEB with
//! arch_prctl ARCH_SET_GS, and fill the fields the test path needs.
//! PEB.Ldr points at the PEB_LDR_DATA built by ldr::build_ldr_data
//! (passed in by the caller). DllMains are called by nanokrnl after
//! SUD is armed, in dependency-first order.

use std::os::raw::{c_int, c_long, c_void};

use crate::dllmain::call_win64_6;
use crate::ntshim::guest_alloc;
use crate::pe::resolve_export_direct;

const ARCH_SET_GS: c_int = 0x1001;
const SYS_ARCH_PRCTL: c_long = 158;
const MAP_PRIVATE: c_int = 2;
const MAP_ANONYMOUS: c_int = 0x20;
const MAP_FAILED: *mut c_void = -1isize as *mut c_void;
const PROT_READ: c_int = 1;
const PROT_WRITE: c_int = 2;

extern "C" {
    fn mmap(
        addr: *mut c_void,
        length: usize,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        offset: i64,
    ) -> *mut c_void;
    fn syscall(num: c_long, ...) -> c_long;
}

fn wr_u64(p: *mut u8, off: usize, v: u64) {
    unsafe { std::ptr::write_unaligned(p.add(off) as *mut u64, v) }
}
fn wr_u32(p: *mut u8, off: usize, v: u32) {
    unsafe { std::ptr::write_unaligned(p.add(off) as *mut u32, v) }
}

fn rd_u16_at(addr: u64) -> u16 {
    unsafe { std::ptr::read_unaligned(addr as *const u16) }
}

fn rd_u64_at(addr: u64) -> u64 {
    unsafe { std::ptr::read_unaligned(addr as *const u64) }
}

fn rd_u32_at(addr: u64) -> u32 {
    unsafe { std::ptr::read_unaligned(addr as *const u32) }
}

fn loader_name_hash(name: &[u16]) -> u32 {
    name.iter().fold(0u32, |hash, unit| {
        let upper = if (b'a' as u16..=b'z' as u16).contains(unit) {
            unit - 0x20
        } else {
            *unit
        };
        hash.wrapping_mul(0x1003f).wrapping_add(upper as u32)
    })
}

/// Allocate TEB + PEB pages, fill the minimal fields, set GS to the TEB.
/// image_base is stored in PEB ImageBaseAddress, ldr is the PEB_LDR_DATA
/// address (0 for none). Returns (TEB address, PEB address).
pub fn setup_teb_peb(image_base: u64, ldr: u64) -> Result<(u64, u64), String> {
    // 3-page region: TEB at pages 0-1 (0x2000 bytes), PEB (+params) at
    // page 2. The TEB must be 2 pages: the inline TLS slots array is at
    // TEB+0x1480 (proven by kernelbase TlsGetValue reading
    // GS:0x1480 + slot*8), and a 1-page TEB would put it at PEB+0x480,
    // corrupting the PEB.
    let mem = unsafe {
        mmap(
            std::ptr::null_mut(),
            12288,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if mem == MAP_FAILED {
        return Err("TEB: mmap failed".to_string());
    }
    let teb = mem as *mut u8;
    let peb = unsafe { (mem as *mut u8).add(8192) };
    let params = unsafe { peb.add(0x200) };
    unsafe { std::ptr::write_bytes(mem as *mut u8, 0, 12288) };

    // Current stack pointer for StackBase and StackLimit.
    let rsp: u64;
    unsafe { core::arch::asm!("mov {}, rsp", out(reg) rsp) };
    let stack_base = (rsp + 0x1000) & !0xFFF;
    let stack_limit = rsp.saturating_sub(0x800000) & !0xFFF;

    // TEB (x86-64 NT_TIB and TEB layout).
    wr_u64(teb, 0x08, stack_base); // StackBase
    wr_u64(teb, 0x10, stack_limit); // StackLimit
    wr_u64(teb, 0x30, teb as u64); // Self
    wr_u64(teb, 0x60, peb as u64); // ProcessEnvironmentBlock
    wr_u32(teb, 0x68, 0); // LastErrorValue
                          // Activation context stack (TEB+0x2c8): see init_activation_context_stack.
    init_activation_context_stack(teb as u64)?;

    // PEB.
    wr_u64(peb, 0x10, image_base); // ImageBaseAddress
    wr_u64(peb, 0x18, ldr); // Ldr -> PEB_LDR_DATA
    wr_u64(peb, 0x20, params as u64); // ProcessParameters

    // RTL_USER_PROCESS_PARAMETERS.
    wr_u32(params, 0x00, 0x200); // MaximumLength
    wr_u32(params, 0x04, 0x200); // Length
    wr_u64(params, 0x20, 0); // StandardInput
    wr_u64(params, 0x28, 1); // StandardOutput
    wr_u64(params, 0x30, 2); // StandardError

    // PEB shared-data pointers (kernel32 DllMain needs them).
    init_peb_shared_data(peb as u64)?;

    // GDI shared handle table (gdi32full GdiProcessSetup needs PEB+0xF8).
    init_peb_gdi_table(peb as u64)?;

    // PEB TLS bitmap (kernelbase TlsAlloc needs it).
    init_peb_tls_bitmap(peb as u64);

    // arch_prctl(ARCH_SET_GS, teb)
    let rc = unsafe { syscall(SYS_ARCH_PRCTL, ARCH_SET_GS as c_long, teb as c_long) };
    if rc != 0 {
        return Err(format!("TEB: arch_prctl ARCH_SET_GS failed, rc={}", rc));
    }
    Ok((teb as u64, peb as u64))
}

/// Allocate a fake KPCR + KTHREAD for kernel-mode guest code (dxgkrnl)
/// and point GS at the KPCR on this thread.
///
/// Why: dxgkrnl is kernel code. Its .text reads %gs:0x188 (KPCR.CurrentThread)
/// in 618 places, always as an identity compare against a lock-owner field
/// (e.g. dxgkrnl+0x15d00c: `mov %gs:0x188,%rcx; cmp %rcx,0x10(%rax)`),
/// never dereferenced. dxgkrnl-test never calls setup_teb_peb, so no
/// arch_prctl(ARCH_SET_GS) runs on this path and Linux leaves GS base 0,
/// so the first CurrentThread read faults at address 0x188 (SIGSEGV,
/// attempt #5, exit 139 x3).
///
/// Do NOT reuse the TEB: the TEB is the user-mode layout (GS:0x30 Self,
/// GS:0x60 PEB); kernel code expects the KPCR (KPRCB at +0x180,
/// CurrentThread at +0x188 = KPRCB+0x8).
///
/// CurrentThread MUST be a non-NULL fake KTHREAD pointer, not 0 — proven
/// by live gdb trace (/tmp/dxg6_trace.log, /tmp/dxg6_trace2.log):
/// 0x1c0009e00 returns the dxgkrnl global at 0x1c00b41a0; RAX =
/// global+0x140, [RAX+0x10] (lock owner) = 0, [RAX+0x18] (refcount) = 0.
/// With CurrentThread=0 the compare says EQUAL and the code takes the
/// spurious "already owner" watchdog-assertion path (rip 0x1c015d020,
/// then the recursive path 0x1c0029b82) — the lock ends up "owned by
/// thread 0". With a non-NULL fake, the compare says NOT equal, the
/// code takes the clean first-acquire path (rip 0x1c015d043) and the
/// owner-assign at 0x1c0008370 writes owner=fake, refcount=1.
/// The fake KTHREAD contents are never read (only the pointer identity),
/// so a zeroed block is sufficient; its address must be stable for the
/// thread's lifetime, so both blocks are leaked like the rest of the
/// loader's scratch.
/// Shims run on the same thread with GS=KPCR — Rust/glibc use FS for
/// TLS, not GS, so they are unaffected.
/// Returns (KPCR address, fake KTHREAD address).
pub fn setup_kpcr() -> Result<(u64, u64), String> {
    let kpcr = guest_alloc(0x200);
    if kpcr == 0 {
        return Err("KPCR: guest_alloc failed".to_string());
    }
    let kthread = guest_alloc(0x200);
    if kthread == 0 {
        return Err("KPCR: fake KTHREAD guest_alloc failed".to_string());
    }
    // guest_alloc zeroes; only CurrentThread needs a value.
    wr_u64(kpcr as *mut u8, 0x188, kthread);
    let rc = unsafe { syscall(SYS_ARCH_PRCTL, ARCH_SET_GS as c_long, kpcr as c_long) };
    if rc != 0 {
        return Err(format!("KPCR: arch_prctl ARCH_SET_GS failed, rc={}", rc));
    }
    Ok((kpcr, kthread))
}

/// Initialize TEB->ActivationContextStackPointer (TEB+0x2c8).
/// ntdll's thread init (which we skip) allocates a per-thread
/// _ACTIVATION_CONTEXT_STACK and points TEB+0x2c8 at it. Our minimal
/// TEB leaves it NULL, so the first SxS activation-context lookup
/// faults: ucrtbase DllMain -> ntdll+0x1c876 `cmp %rcx,0x308(%rax)`
/// then `mov 0x2c8(%r10),%rax` (r10 = TEB) and `cmp %rcx,(%rax)`
/// dereferences rax=0 (SIGSEGV, rip ntdll+0x1c88a). The status codes
/// in the surrounding function (0xc0150001 STATUS_SXS_CANT_GEN_ACTCTX,
/// 0xc0150008 STATUS_SXS_INVALID_ACTCTXDATA_FORMAT) and the "SHBd"
/// signature check confirm this is the SxS activation-context path
/// (ucrtbase has an embedded SxS manifest).
/// _ACTIVATION_CONTEXT_STACK (Win10 x64, 0x28 bytes, confirmed layout,
/// stable Vista through Win11): +0x00 ActiveFrame = NULL (no contexts
/// active), +0x08 FrameListCache = empty self-pointing LIST_ENTRY,
/// +0x18 Flags = 0, +0x1c NextCookieSequenceNumber = 0, +0x20 StackId = 0.
/// A separate zeroed page holds it (same pattern as
/// init_peb_shared_data's target page), so no TEB/PEB field can clobber
/// it. The previous code used the OLD pre-XP field order (Flags at
/// +0x00, NextCookieSequenceNumber=1 at +0x04, ActiveFrame at +0x08);
/// ntdll reads [stack] as a u64 at +0x00 expecting ActiveFrame, so it
/// got Flags|NextCookie<<32 = 0x100000000 and dereferenced it as a
/// frame pointer (SIGSEGV at ntdll+0x6c657, RBX=0x100000000).
/// TEB offset 0x2c8 and the 0x28-byte layout are specific to this
/// ntdll build (Win10 22H2 19045).
pub fn init_activation_context_stack(teb: u64) -> Result<(), String> {
    let mem = unsafe {
        mmap(
            std::ptr::null_mut(),
            4096,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if mem == MAP_FAILED {
        return Err("TEB: activation-context stack mmap failed".to_string());
    }
    let s = mem as *mut u8;
    // Zero the full 0x28-byte _ACTIVATION_CONTEXT_STACK (and the rest of
    // the page) BEFORE the TEB points at it. Confirmed layout (x64,
    // stable Vista through Win11):
    //   +0x00 ActiveFrame (u64) = NULL (no contexts active)
    //   +0x08 FrameListCache (LIST_ENTRY): Flink/Blink self-pointing
    //   +0x18 Flags (u32) = 0
    //   +0x1c NextCookieSequenceNumber (u32) = 0
    //   +0x20 StackId (u32) = 0
    unsafe { std::ptr::write_bytes(s, 0, 4096) };
    wr_u64(s, 0x00, 0); // ActiveFrame = NULL
                        // FrameListCache (LIST_ENTRY at +0x08): empty self-pointing list.
    let fl = s as u64 + 0x08;
    wr_u64(s, 0x08, fl); // Flink = self
    wr_u64(s, 0x10, fl); // Blink = self
    wr_u32(s, 0x18, 0); // Flags
    wr_u32(s, 0x1c, 0); // NextCookieSequenceNumber
    wr_u32(s, 0x20, 0); // StackId
    wr_u64(teb as *mut u8, 0x2c8, s as u64); // TEB.ActivationContextStackPointer
    Ok(())
}

/// PEB shared-data pointers for kernel32's DllMain init.
/// kernel32's DllMain helper (kernel32+0x171f8) unconditionally reads
/// PEB+0x98 (ReadOnlyStaticServerData, a VOID** array of pointers) and
/// computes a global as:
///   global = PEB+0x88 + (*(PEB+0x98+8) - PEB+0x380)
/// then reads 16 bytes from global+0x7f8. All three PEB fields are NULL
/// in our minimal PEB (ntdll's loader init, which we skip, sets them),
/// so the mov 0x8(%rcx) at kernel32+0x17328 faults on RCX=0.
/// Values: PEB+0x88 (ReadOnlySharedMemoryBase) = 0x7FFE0000
/// (KUSER_SHARED_DATA, mapped by kuser::map_kuser_shared_data).
/// PEB+0x380 = 0x7FFE0000 as well, so the rebase is identity and the
/// global is just *(PEB+0x98+8). PEB+0x98 points at a small pointer
/// array in the PEB page's free space (PEB+0x800, past the 0x7c0-byte
/// PEB struct); element [1] points at a zeroed 4KB page (the "static
/// server data" target), so the global is that page and the +0x7f8 read
/// lands in zeroed memory instead of faulting.
/// PEB+0x98 is VOID** per the PEB definition (gironsec PEB Evolution).
pub fn init_peb_shared_data(peb: u64) -> Result<(), String> {
    const KUSER_ADDR: u64 = 0x7FFE0000;
    // Target structure: a zeroed 4KB page. kernel32 reads global+0x7f8,
    // so it must be at least 0x808 bytes; a full page is safe.
    let target = unsafe {
        mmap(
            std::ptr::null_mut(),
            4096,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if target == MAP_FAILED {
        return Err("TEB: shared-data target mmap failed".to_string());
    }
    let p = peb as *mut u8;
    wr_u64(p, 0x88, KUSER_ADDR); // ReadOnlySharedMemoryBase
    wr_u64(p, 0x380, KUSER_ADDR); // rebase base (B1 == B2 -> identity)
                                  // ReadOnlyStaticServerData array at PEB+0x800 (free space past PEB).
    let arr = unsafe { p.add(0x800) };
    wr_u64(arr, 0x00, 0); // element [0]
    wr_u64(arr, 0x08, target as u64); // element [1] -> target page
    wr_u64(p, 0x98, peb + 0x800); // ReadOnlyStaticServerData -> array
    Ok(())
}

/// Initialize PEB->TlsBitmap (PEB+0x78) and PEB->TlsBitmapBits (PEB+0x80).
/// kernelbase's TlsAlloc reads [PEB+0x78] as a PRTL_BITMAP and passes it to
/// ntdll's RtlFindClearBitsAndSet, which reads SizeOfBitMap at +0x00.
/// With the field NULL, TlsAlloc faults (SIGSEGV in RtlFindClearBitsAndSet,
/// `mov (%rcx),%r15d`, RCX=0, called from kernelbase TlsAlloc+0x44).
/// The RTL_BITMAP header lives in the PEB page's free space (PEB+0x810,
/// past the shared-data array at 0x800); Buffer points at PEB+0x80
/// (TlsBitmapBits, 64 bits inline, all zero = all 64 slots free).
/// PEB+0x70 (TlsExpansionCounter) is 0 (no expansion yet).
/// Allocate the GDI shared handle table and point PEB+0xF8 at it.
///
/// Genuine win32k maps the GDI shared handle table into every GUI
/// process and stores the pointer in PEB->GdiSharedHandleTable (+0xF8).
/// gdi32full!GdiProcessSetup reads PEB+0xF8 and indexes far into the
/// table (e.g. [table+0x180094]); with the pointer NULL it faults.
/// There is no win32k here, so provide a zeroed table large enough to
/// cover the indexed offsets (2MB). All-zero entries read as "no
/// handle", which is the safe skip path for the checks that read it.
pub fn init_peb_gdi_table(peb: u64) -> Result<(), String> {
    const GDI_TABLE_SIZE: usize = 0x200000; // 2MB, covers +0x180094
    let table = unsafe {
        mmap(
            std::ptr::null_mut(),
            GDI_TABLE_SIZE,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if table == MAP_FAILED {
        return Err("TEB: GDI shared handle table mmap failed".to_string());
    }
    let p = peb as *mut u8;
    wr_u64(p, 0xF8, table as u64); // GdiSharedHandleTable
    Ok(())
}

pub fn init_peb_tls_bitmap(peb: u64) {
    let hdr = peb + 0x810;
    wr_u32(hdr as *mut u8, 0x00, 64); // SizeOfBitMap = 64
    wr_u64(hdr as *mut u8, 0x08, peb + 0x80); // Buffer -> TlsBitmapBits
    wr_u64(peb as *mut u8, 0x78, hdr); // TlsBitmap -> header
    wr_u64(peb as *mut u8, 0x80, 0); // TlsBitmapBits[0..1] = 0 (all free)
    wr_u32(peb as *mut u8, 0x70, 0); // TlsExpansionCounter = 0
}

/// Store the default process heap handle in PEB.ProcessHeap (PEB+0x30).
/// Called after RtlCreateHeap, before any DllMain runs.
pub fn set_process_heap(peb: u64, heap: u64) {
    wr_u64(peb as *mut u8, 0x30, heap);
}

/// Initialize the PEB's ProcessHeaps array (PEB+0xe8/0xec/0xf0).
/// ntdll's loader init (which we skip) sets these: NumberOfHeaps = 0,
/// MaximumNumberOfHeaps = 16, ProcessHeaps = ntdll's static array
/// (ntdll+0x16ad40). Without them, the first RtlCreateHeap triggers a
/// spurious array grow (capacity 0 == count 0) that allocates the new
/// array from PEB.ProcessHeap — which is NULL mid-creation — and
/// RtlAllocateHeap faults on the null heap handle (cmpl $0xddeeddee,
/// 0x10(%rbx), RBX=0). The static array is writable: it sits in the gap
/// between .data and .pdata that keeps the whole-image RW mmap (map_image
/// mmaps SizeOfImage RW; apply_protections only covers real sections).
/// Values verified against the genuine ntdll disassembly: the init code
/// at ntdll+0xf27c7 sets MaximumNumberOfHeaps=16 and ProcessHeaps to the
/// static array; the register-heap function at ntdll+0xc5dc grows the
/// array via RtlAllocateHeap(PEB.ProcessHeap) when count == capacity.
/// The 0x16ad40 RVA is specific to this ntdll build (Win10 22H2 19045).
pub fn init_process_heaps(peb: u64, ntdll_base: u64) {
    wr_u32(peb as *mut u8, 0xe8, 0); // NumberOfHeaps
    wr_u32(peb as *mut u8, 0xec, 16); // MaximumNumberOfHeaps
    wr_u64(peb as *mut u8, 0xf0, ntdll_base + 0x16ad40); // ProcessHeaps -> static array
}

/// Our-ntdll ProcessHeaps setup: resolve our ntdll's exported
/// RTL_PROCESS_HEAPS array (16 entries in our .data) and point
/// PEB.ProcessHeaps at it. Returns the array address. The genuine
/// init_process_heaps instead points at ntdll+0x16ad40 (a static array
/// in the genuine 19045 ntdll) — that RVA does not exist in our DLL.
/// Our RtlCreateHeap does not register itself in the array (it never
/// touches the PEB); nanokrnl registers the process heap via
/// register_process_heap after creating it.
pub fn init_process_heaps_our(peb: u64, ntdll_base: u64) -> Result<u64, String> {
    let arr = crate::pe::resolve_export_direct(ntdll_base, "RTL_PROCESS_HEAPS")?;
    wr_u32(peb as *mut u8, 0xe8, 0); // NumberOfHeaps
    wr_u32(peb as *mut u8, 0xec, 16); // MaximumNumberOfHeaps
    wr_u64(peb as *mut u8, 0xf0, arr); // ProcessHeaps -> our array
    Ok(arr)
}

/// Register the process heap in PEB.ProcessHeaps[0] and set
/// NumberOfHeaps=1. `arr` is the address from init_process_heaps_our.
pub fn register_process_heap(peb: u64, arr: u64, heap: u64) {
    if arr != 0 {
        wr_u64(arr as *mut u8, 0, heap);
    }
    wr_u32(peb as *mut u8, 0xe8, 1); // NumberOfHeaps
}
/// Initialize PEB->ApiSetMap (PEB+0x68) from the genuine apisetschema.dll,
/// and PEB->FastPebLock (PEB+0x38).
/// ntdll's ApiSet query (the hash lookup at ntdll+0x1d6f0) takes the
/// API_SET_NAMESPACE pointer as arg1 and reads HashFactor at +0x18.
/// Our minimal PEB leaves ApiSetMap NULL, so when ucrtbase's DllMain
/// triggers a runtime ApiSet resolution (e.g. for
/// 'api-ms-win-core-synch-l1-2-0'), ntdll dereferences NULL+0x18 and
/// faults (rip ntdll+0x1d71b, RCX=0). The .apiset section of the genuine
/// apisetschema.dll IS the API_SET_NAMESPACE (v6): all offsets inside it
/// are relative to its base, so copying the section to a fresh mapping
/// and pointing PEB+0x68 at it is exactly what real Windows does
/// (PEB->ApiSetMap points into the mapped apisetschema.dll).
/// FastPebLock: RTL_CRITICAL_SECTION at PEB+0x400 (free space in the PEB
/// page; params occupy 0x200..0x400, shared-data array at 0x800),
/// LockCount=-1, rest zeroed — the standard initialized state, so a later
/// RtlAcquirePebLock doesn't fault on a NULL lock pointer.
pub fn init_apiset_map(peb: u64, system32: &str) -> Result<(), String> {
    let path = format!("{}/apisetschema.dll", system32);
    let data = std::fs::read(&path).map_err(|e| format!("TEB: read {}: {}", path, e))?;
    // Minimal PE parse: find the .apiset section (raw file offset + size).
    if data.len() < 0x40 || &data[0..2] != b"MZ" {
        return Err("TEB: apisetschema.dll is not a PE".to_string());
    }
    let pe = u32::from_le_bytes(data[0x3c..0x40].try_into().unwrap()) as usize;
    if data.len() < pe + 24 || &data[pe..pe + 4] != b"PE\0\0" {
        return Err("TEB: apisetschema.dll bad PE signature".to_string());
    }
    let nsec = u16::from_le_bytes(data[pe + 6..pe + 8].try_into().unwrap()) as usize;
    let optsz = u16::from_le_bytes(data[pe + 20..pe + 22].try_into().unwrap()) as usize;
    let sec_table = pe + 24 + optsz;
    let mut apiset: Option<(usize, usize)> = None;
    for i in 0..nsec {
        let s = sec_table + i * 40;
        if data.len() < s + 40 {
            break;
        }
        if data[s..s + 8].starts_with(b".apiset") {
            let rawsz = u32::from_le_bytes(data[s + 16..s + 20].try_into().unwrap()) as usize;
            let rawptr = u32::from_le_bytes(data[s + 20..s + 24].try_into().unwrap()) as usize;
            apiset = Some((rawptr, rawsz));
            break;
        }
    }
    let (rawptr, rawsz) = apiset.ok_or("TEB: no .apiset section in apisetschema.dll")?;
    if rawptr + rawsz > data.len() {
        return Err("TEB: .apiset section out of bounds".to_string());
    }
    // Map a fresh RW region, copy the section in.
    let len = (rawsz + 0xfff) & !0xfff;
    let mem = unsafe {
        mmap(
            std::ptr::null_mut(),
            len,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if mem == MAP_FAILED {
        return Err("TEB: apiset mmap failed".to_string());
    }
    unsafe {
        std::ptr::copy_nonoverlapping(data.as_ptr().add(rawptr), mem as *mut u8, rawsz);
    }
    let p = peb as *mut u8;
    wr_u64(p, 0x68, mem as u64); // ApiSetMap -> mapped .apiset section
                                 // FastPebLock: RTL_CRITICAL_SECTION at PEB+0x400.
    let cs = unsafe { p.add(0x400) };
    wr_u64(cs, 0x00, 0); // DebugInfo
    wr_u32(cs, 0x08, u32::MAX); // LockCount = -1 (unlocked)
    wr_u32(cs, 0x0c, 0); // RecursionCount
    wr_u64(cs, 0x10, 0); // OwningThread
    wr_u64(cs, 0x18, 0); // LockSemaphore
    wr_u32(cs, 0x20, 0); // SpinCount
    wr_u64(p, 0x38, peb + 0x400); // FastPebLock -> critical section
    Ok(())
}
/// Initialize ntdll's 32-bucket loader hash table (ntdll+0x16c140) from
/// the PEB load-order list. Each LDR_DATA_TABLE_ENTRY contributes its
/// HashLinks at +0x70; bucket selection uses the low five bits of the
/// case-insensitive 65599 name hash. The table RVA, entry offset, and
/// bucket count are specific to this ntdll build (Win10 22H2 19045).
pub fn init_loader_hash_table(ntdll_base: u64, ldr: u64) {
    let table = ntdll_base + 0x16c140;
    for i in 0..32u64 {
        let bucket = table + i * 16;
        wr_u64(bucket as *mut u8, 0, bucket); // Flink = self
        wr_u64(bucket as *mut u8, 8, bucket); // Blink = self
    }

    // HashLinks is at +0x70 and the cached name hash at +0x108. The
    // genuine lookup uses RtlHashUnicodeString's case-insensitive 65599
    // hash for both the cache value and one of the 32 buckets.
    let head = ldr + 0x10;
    let mut entry = rd_u64_at(head);
    while entry != head && entry != 0 {
        let name_len = rd_u16_at(entry + 0x58) as usize / 2;
        let name_buffer = rd_u64_at(entry + 0x60) as *const u16;
        if name_len != 0 && !name_buffer.is_null() {
            let name = unsafe { std::slice::from_raw_parts(name_buffer, name_len) };
            let hash = loader_name_hash(name);
            wr_u32(entry as *mut u8, 0x108, hash);
            let bucket = table + ((hash & 0x1f) as u64) * 16;
            let hash_links = entry + 0x70;
            let tail = rd_u64_at(bucket + 8);
            wr_u64(tail as *mut u8, 0, hash_links);
            wr_u64(hash_links as *mut u8, 0, bucket);
            wr_u64(hash_links as *mut u8, 8, tail);
            wr_u64(bucket as *mut u8, 8, hash_links);
        }
        entry = rd_u64_at(entry);
    }
}

#[cfg(test)]
mod loader_hash_tests {
    use super::{
        init_loader_hash_table, init_loader_lists, init_loader_module_range_list, loader_name_hash,
        rd_u32_at, rd_u64_at, wr_u32, wr_u64,
    };

    #[test]
    fn hashes_module_names_case_insensitively() {
        let lower: Vec<u16> = "gdi32full.dll".encode_utf16().collect();
        let upper: Vec<u16> = "GDI32FULL.DLL".encode_utf16().collect();
        assert_eq!(loader_name_hash(&lower), 0xf668_0030);
        assert_eq!(loader_name_hash(&lower), loader_name_hash(&upper));
    }

    #[test]
    fn indexes_peb_modules_in_the_matching_hash_bucket() {
        let mut memory = vec![0u8; 0x1a_0000];
        let base = memory.as_mut_ptr() as u64;
        let ldr = base + 0x180000;
        let entry = base + 0x181000;
        let name_buffer = base + 0x182000;
        let head = ldr + 0x10;
        let name: Vec<u16> = "gdi32full.dll".encode_utf16().collect();

        wr_u64(head as *mut u8, 0, entry);
        wr_u64(entry as *mut u8, 0, head);
        wr_u64(entry as *mut u8, 8, head);
        unsafe {
            std::ptr::write_unaligned((entry + 0x58) as *mut u16, (name.len() * 2) as u16);
            std::ptr::write_unaligned((entry + 0x60) as *mut u64, name_buffer);
            for (i, unit) in name.iter().enumerate() {
                std::ptr::write_unaligned((name_buffer + (i * 2) as u64) as *mut u16, *unit);
            }
        }

        init_loader_hash_table(base, ldr);

        let bucket = base + 0x16c140 + 16 * 16;
        assert_eq!(rd_u32_at(entry + 0x108), 0xf668_0030);
        assert_eq!(rd_u64_at(bucket), entry + 0x70);
        assert_eq!(rd_u64_at(bucket + 8), entry + 0x70);
        assert_eq!(rd_u64_at(entry + 0x70), bucket);
        assert_eq!(rd_u64_at(entry + 0x78), bucket);
    }

    #[test]
    fn initializes_empty_ntdll_loader_list_heads() {
        let mut memory = vec![0u8; 0x16d000];
        let base = memory.as_mut_ptr() as u64;

        init_loader_lists(base);

        for offset in [0x16c3a0u64, 0x16c3f0, 0x16cbd0] {
            let head = base + offset;
            assert_eq!(rd_u64_at(head), head);
            assert_eq!(rd_u64_at(head + 8), head);
        }
    }

    #[test]
    fn indexes_module_ranges_for_procedure_lookup() {
        let mut memory = vec![0u8; 0x1a0000];
        let base = memory.as_mut_ptr() as u64;
        let ldr = base + 0x180000;
        let load_head = ldr + 0x10;
        let entry1 = base + 0x181000;
        let entry2 = entry1 + 0x120;

        wr_u64(load_head as *mut u8, 0, entry1);
        wr_u64(load_head as *mut u8, 8, entry2);
        wr_u64(entry1 as *mut u8, 0, entry2);
        wr_u64(entry1 as *mut u8, 8, load_head);
        wr_u64(entry2 as *mut u8, 0, load_head);
        wr_u64(entry2 as *mut u8, 8, entry1);
        wr_u64(entry1 as *mut u8, 0x30, 0x140000000);
        wr_u32(entry1 as *mut u8, 0x40, 0x1000);
        wr_u64(entry2 as *mut u8, 0x30, 0x141000000);
        wr_u32(entry2 as *mut u8, 0x40, 0x2000);

        init_loader_lists(base);
        init_loader_module_range_list(base, ldr).expect("initialize module range list");

        let head = base + 0x16cbd0;
        let range1 = rd_u64_at(head);
        let range2 = rd_u64_at(range1);
        assert_ne!(range1, head);
        assert_ne!(range2, head);
        assert_eq!(rd_u64_at(head + 8), range2);
        assert_eq!(rd_u64_at(range1 + 8), head);
        assert_eq!(rd_u64_at(range2), head);
        assert_eq!(rd_u64_at(range2 + 8), range1);
        assert_eq!(rd_u64_at(range1 + 0x48), 0x140000000);
        assert_eq!(rd_u64_at(range1 + 0x50), 0x1000);
        assert_eq!(rd_u64_at(range2 + 0x48), 0x141000000);
        assert_eq!(rd_u64_at(range2 + 0x50), 0x2000);
    }
}

/// Initialize ntdll's loader LIST_ENTRY heads. The first two are the loader
/// lists at ntdll+0x16c3a0 and ntdll+0x16c3f0; the third at ntdll+0x16cbd0
/// is traversed by LdrGetProcedureAddressForCaller under the lock at +0x16cbe0.
/// Same bug class as init_loader_hash_table: ntdll's loader init (which we
/// skip) initializes these global LIST_ENTRY heads to self-pointing empty
/// lists. Our minimal setup leaves them zeroed, so the first list operation
/// faults. Proven by the core dump: ucrtbase DllMain -> ntdll+0x5ff25
/// `mov [ntdll+0x16c3f0],%rbx` loads Flink=0, then ntdll+0x5ff2c
/// `cmp %r12,0x8(%rbx)` dereferences RBX=0 (SIGSEGV, rip ntdll+0x5ff2c).
/// R12 at the fault is ntdll+0x16c3f0 itself (the list head), confirming
/// 0x16c3f0 is the head and its Flink should be self when empty.
/// 0x16c3a0 is the second head in the same region (lea'd/compared/stored
/// at ntdll+0x5ffb4-0x60004); its Flink/Blink are at +0/+8 (0x16c3a8).
/// 0x16c3f8 is the Blink of the 0x16c3f0 head. The third is read as a
/// LIST_ENTRY head at ntdll+0x2fa48 and its critical section is entered at
/// ntdll+0x2fa43; a zero Flink is not the empty-list sentinel.
/// All three heads sit in the gap
/// between .data and .pdata that the whole-image RW mmap leaves writable
/// (same gap as the ProcessHeaps array at ntdll+0x16ad40 and the hash
/// table at ntdll+0x16c140). RVAs specific to this ntdll build (19045).
pub fn init_loader_lists(ntdll_base: u64) {
    for head in [0x16c3a0u64, 0x16c3f0u64, 0x16cbd0u64] {
        let h = ntdll_base + head;
        wr_u64(h as *mut u8, 0, h); // Flink = self
        wr_u64(h as *mut u8, 8, h); // Blink = self
    }
}

/// Link per-module base/size records for ntdll's GetProcAddress validation.
pub fn init_loader_module_range_list(ntdll_base: u64, ldr: u64) -> Result<(), String> {
    let head = ntdll_base + 0x16cbd0;
    let load_order_head = ldr + 0x10;
    let mut entry = rd_u64_at(load_order_head);
    let mut entries = Vec::new();
    while entry != load_order_head {
        entries.push(entry);
        entry = rd_u64_at(entry);
    }
    if entries.is_empty() {
        wr_u64(head as *mut u8, 0, head);
        wr_u64(head as *mut u8, 8, head);
        return Ok(());
    }

    const RANGE_NODE_SIZE: usize = 0x58;
    let range_region_size = entries
        .len()
        .checked_mul(RANGE_NODE_SIZE)
        .ok_or_else(|| "teb: module range list size overflow".to_string())?;
    let range_region = unsafe {
        mmap(
            std::ptr::null_mut(),
            range_region_size,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if range_region == MAP_FAILED {
        return Err("teb: mmap for module range list failed".to_string());
    }
    let range_base = range_region as u64;
    for (index, &entry) in entries.iter().enumerate() {
        let range_node = range_base + (index * RANGE_NODE_SIZE) as u64;
        let next = entries
            .get(index + 1)
            .map(|_| range_node + RANGE_NODE_SIZE as u64)
            .unwrap_or(head);
        let previous = if index == 0 {
            head
        } else {
            range_node - RANGE_NODE_SIZE as u64
        };
        wr_u64(range_node as *mut u8, 0, next);
        wr_u64(range_node as *mut u8, 8, previous);
        wr_u64(range_node as *mut u8, 0x48, rd_u64_at(entry + 0x30));
        wr_u64(range_node as *mut u8, 0x50, rd_u32_at(entry + 0x40) as u64);
    }
    wr_u64(head as *mut u8, 0, range_base);
    wr_u64(
        head as *mut u8,
        8,
        range_base + ((entries.len() - 1) * RANGE_NODE_SIZE) as u64,
    );
    Ok(())
}

/// Initialize ntdll's internal process-heap-handle global (ntdll+0x16c520).
/// Same bug class as init_loader_lists: ntdll's process init (which we
/// skip) sets this global to the RtlCreateHeap return value — the same
/// value it stores to PEB+0x30 (ProcessHeap). Our loader creates the heap
/// and sets PEB.ProcessHeap but never sets this global, so it stays NULL.
/// Proven by the core dump: ucrtbase DllMain -> loader path -> heap
/// function at ntdll+0x2a9a0 called from ntdll+0x6c391 with rcx =
/// *(ntdll+0x16c520) = 0; the function jumps to ntdll+0x1b3108 (the NULL
/// path), which zeroes the registers (rcx=0x13, rdx=r8=r9=rax=0 — exactly
/// the fault register state) and jumps to ntdll+0x2a9c0, where
/// `cmpl $0xddeeddee,0x10(%rbx)` dereferences RBX=0 (SIGSEGV).
/// The writer is the ONLY store to this global in ntdll, at
/// ntdll+0xd2890 in the process-init function: `mov %r12,0x16c520`
/// where r12 is the RtlCreateHeap return value (also stored to
/// PEB+0x30 at ntdll+0xd284d). The adjacent DWORD at ntdll+0x16c530 is
/// set by the same init function to the return of ntdll+0x7da50, which
/// returns 0 when PEB+0xbc bit 11 is clear — our PEB has it clear, and
/// the core already shows 0x16c530 == 0, so it needs no write.
/// The 0xddeeddee check is a heap-type discriminator (segment heap vs
/// NT heap), not a validation that must pass: our NT heap takes the
/// not-equal path (ntdll+0x2aa20 -> 0x2b26b, the NT heap allocator).
/// RVA specific to this ntdll build (Win10 22H2 19045).
pub fn init_ntdll_heap_handle(ntdll_base: u64, heap: u64) {
    wr_u64((ntdll_base + 0x16c520) as *mut u8, 0, heap);
}

/// Initialize PEB->AnsiCodePageData (PEB+0x0A0), PEB->OemCodePageData
/// (PEB+0x0A8) and PEB->UnicodeCaseTableData (PEB+0x0B0) from the genuine
/// winroot .NLS files.
///
/// Why: ucrtbase's DllMain runs _initialize_narrow_environment, which
/// calls WideCharToMultiByte(CP_ACP=0, ...) to convert the environment
/// block. CP_ACP resolves through the system ANSI code-page table, and
/// with all three PEB fields NULL the conversion returns 0 with
/// LastError ERROR_INVALID_PARAMETER (0x57), so the initializer returns
/// FALSE and DllMain fails (gdb: 5 runs, /tmp/gdb_crtinit5.log..9.log).
/// The PEB+0x200 params block was verified correct in the live process;
/// the environment is valid but empty - not the fault.
///
/// Layout (verified against the LiberNT clone's RtlInitNlsTables /
/// RtlInitCodePageTable, sdk/lib/rtl/nls.c, and the real NLS files):
/// the three files are laid out back-to-back in one contiguous block,
/// ANSI at offset 0 (mirroring the kernel's ExpInitNls: ANSI offset 0,
/// OEM and case-table offsets are raw pointer differences). Each PEB
/// field points at the START of its file: RtlInitCodePageTable reads the
/// NLS_FILE_HEADER (HeaderSize at +0, CodePage at +2, LeadByte at +0x0E)
/// from the table base and computes the MultiByte/WideChar table
/// pointers relative to it, and RtlInitNlsTables takes the case table's
/// UpperCaseTable at +2 USHORTs and LowerCaseTable at the USHORT[1]
/// offset + 2. Pointing past the header would make the parser read
/// garbage.
///
/// Code pages (verified from the winroot registry, SYSTEM hive
/// ControlSet001\Control\Nls\CodePage via hivexget): ACP=1252,
/// OEMCP=437, InstallLanguage=0409 (en-US). The reference ISO is
/// Japanese; the installed winroot is en-US, so C_1252.NLS/C_437.NLS.
pub fn init_nls_tables(peb: u64, system32: &str) -> Result<(), String> {
    const ACP: u16 = 1252;
    const OEMCP: u16 = 437;

    fn rd_u16(data: &[u8], off: usize) -> u16 {
        u16::from_le_bytes(data[off..off + 2].try_into().unwrap())
    }

    // Read and structurally verify one code-page file: 13-USHORT header,
    // expected code page, and the WideCharTable (65536-byte byte table)
    // ending exactly at the file end.
    fn load_codepage(system32: &str, cp: u16) -> Result<Vec<u8>, String> {
        let path = format!("{}/C_{}.NLS", system32, cp);
        let data = std::fs::read(&path).map_err(|e| format!("NLS: read {}: {}", path, e))?;
        if data.len() < 26 {
            return Err(format!("NLS: {} too short for NLS_FILE_HEADER", path));
        }
        let header_size = rd_u16(&data, 0);
        let codepage = rd_u16(&data, 2);
        if header_size != 13 {
            return Err(format!("NLS: {} HeaderSize {} != 13", path, header_size));
        }
        if codepage != cp {
            return Err(format!("NLS: {} CodePage {} != {}", path, codepage, cp));
        }
        // WideCharTable = base + HeaderSize + 1 + TableBase[HeaderSize]
        // (USHORT units); it is a 65536-byte table ending at the file end.
        let tbl13 = rd_u16(&data, 26) as usize;
        let wct_off = (header_size as usize + 1 + tbl13) * 2;
        if wct_off + 65536 != data.len() {
            return Err(format!(
                "NLS: {} WideCharTable end {} != file len {}",
                path,
                wct_off + 65536,
                data.len()
            ));
        }
        Ok(data)
    }

    let ansi = load_codepage(system32, ACP)?;
    let oem = load_codepage(system32, OEMCP)?;

    let case_path = format!("{}/l_intl.nls", system32);
    let case_table =
        std::fs::read(&case_path).map_err(|e| format!("NLS: read {}: {}", case_path, e))?;
    if case_table.len() < 4 {
        return Err(format!(
            "NLS: {} too short for case-table prefix",
            case_path
        ));
    }
    // LowerCaseTable = base + USHORT[1] + 2 (USHORT units); must be in bounds.
    let lcase_off = rd_u16(&case_table, 2) as usize;
    if (lcase_off + 2) * 2 > case_table.len() {
        return Err(format!(
            "NLS: {} LowerCaseTable offset {} out of bounds (len {})",
            case_path,
            lcase_off,
            case_table.len()
        ));
    }

    let total = ansi.len() + oem.len() + case_table.len();
    let len = (total + 0xfff) & !0xfff;
    let mem = unsafe {
        mmap(
            std::ptr::null_mut(),
            len,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if mem == MAP_FAILED {
        return Err("NLS: mmap failed".to_string());
    }
    let base = mem as u64;
    unsafe {
        std::ptr::copy_nonoverlapping(ansi.as_ptr(), mem as *mut u8, ansi.len());
        std::ptr::copy_nonoverlapping(oem.as_ptr(), (mem as *mut u8).add(ansi.len()), oem.len());
        std::ptr::copy_nonoverlapping(
            case_table.as_ptr(),
            (mem as *mut u8).add(ansi.len() + oem.len()),
            case_table.len(),
        );
    }
    let p = peb as *mut u8;
    wr_u64(p, 0x0A0, base); // AnsiCodePageData -> C_1252.NLS base
    wr_u64(p, 0x0A8, base + ansi.len() as u64); // OemCodePageData -> C_437.NLS base
    wr_u64(p, 0x0B0, base + (ansi.len() + oem.len()) as u64); // UnicodeCaseTableData -> l_intl.nls base
    Ok(())
}

/// Finish the NLS setup the loader starts in init_nls_tables: call the
/// genuine RtlInitNlsTables + RtlResetRtlTranslations so the conversion
/// functions can use the tables.
///
/// Why the PEB fields alone were not enough (gdb retrace,
/// /tmp/gdb_nls_retrace.log): the PEB fields were set correctly in the
/// live process (Ansi=...d000 HeaderSize=13 CodePage=1252, Oem=...222
/// CodePage=437, offsets exactly the file sizes), yet the first
/// WideCharToMultiByte still returned 0. The PEB fields are only the
/// input: the loader's LdrpInitialize normally feeds them to
/// RtlInitNlsTables, which builds the NLSTABLEINFO, and
/// RtlResetRtlTranslations, which publishes the table pointers and the
/// ANSI/OEM code-page numbers into ntdll globals (NlsAnsiToUnicodeTable,
/// NlsUnicodeToAnsiTable, NlsAnsiCodePage, ...). We skip ntdll's loader
/// init, so those globals stayed zero and CP_ACP resolved to code page
/// 0, which has no table - ERROR_INVALID_PARAMETER. This calls the
/// genuine functions with a loader-owned NLSTABLEINFO (144 bytes:
/// 2 x 64-byte CPTABLEINFO + 2 pointers); RtlResetRtlTranslations
/// publishes into ntdll's globals from whatever struct it is given, so
/// the struct need not be ntdll's own. Verified afterwards by reading
/// ntdll's exported NlsAnsiCodePage global: it must read 1252.
pub fn init_nls_translations(ntdll_base: u64, peb: u64) -> Result<u64, String> {
    fn rd_u64(p: u64, off: usize) -> u64 {
        unsafe { std::ptr::read_unaligned((p as *const u8).add(off) as *const u64) }
    }
    let ansi = rd_u64(peb, 0x0A0);
    let oem = rd_u64(peb, 0x0A8);
    let case_table = rd_u64(peb, 0x0B0);
    if ansi == 0 || oem == 0 || case_table == 0 {
        return Err(
            "NLS: PEB code-page pointers are NULL (init_nls_tables did not run)".to_string(),
        );
    }
    let init_fn = resolve_export_direct(ntdll_base, "RtlInitNlsTables")?;
    let reset_fn = resolve_export_direct(ntdll_base, "RtlResetRtlTranslations")?;
    // Loader-owned NLSTABLEINFO (4096-byte mmap; the struct itself is
    // 2 x 64-byte CPTABLEINFO + UpperCaseTable + LowerCaseTable = 144
    // bytes: OEM CPTABLEINFO at +0, ANSI at +64, UpperCaseTable at
    // +128, LowerCaseTable at +136 - proven by the /tmp/kb_trace.log
    // dump; the earlier "58 bytes / 132 bytes" assumption was wrong).
    let mem = unsafe {
        mmap(
            std::ptr::null_mut(),
            4096,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if mem == MAP_FAILED {
        return Err("NLS: NLSTABLEINFO mmap failed".to_string());
    }
    let table = mem as u64;
    unsafe {
        std::ptr::write_bytes(mem as *mut u8, 0, 4096);
        call_win64_6(init_fn, ansi, oem, case_table, table, 0, 0);
        call_win64_6(reset_fn, table, 0, 0, 0, 0, 0);
    }
    // Verify: ntdll's NlsAnsiCodePage global must now read 1252.
    let acp_addr = resolve_export_direct(ntdll_base, "NlsAnsiCodePage")?;
    let acp = unsafe { std::ptr::read_unaligned(acp_addr as *const u16) };
    if acp != 1252 {
        return Err(format!(
            "NLS: NlsAnsiCodePage is {} after RtlResetRtlTranslations, expected 1252",
            acp
        ));
    }
    Ok(table)
}

/// Populate kernelbase's private code-page cache (kernelbase+0x2b9220 /
/// +0x2b9224 / +0x2b98a0 / +0x2b98c0) by calling kernelbase's OWN init
/// (kernelbase+0x4ac08) via call_win64_6.
///
/// Why: kernelbase!WideCharToMultiByte resolves CP_ACP through its OWN
/// globals, not ntdll's NlsAnsiCodePage or the PEB NLS pointers. In the
/// loader environment nothing populates them (live gdb trace,
/// /tmp/kb_trace.log). The init reads PEB->AnsiCodePageData /
/// OemCodePageData (set by init_nls_tables), writes the cached ACP/OEMCP
/// DWORDs itself, and calls its helper (kernelbase+0x4acc4) which
/// allocates an 80-byte per-code-page struct on the process heap
/// (RtlAllocateHeap, via the resolved IAT slot [kernelbase+0x1e5380]),
/// fills the table pointers from the NLS file, and stores the struct
/// pointer into [kernelbase+0x2b98a0] / [+0x2b98c0].
///
/// DO NOT write the NLSTABLEINFO CPTABLEINFO address into those slots
/// directly (the earlier 4-write attempt): [kernelbase+0x2b98a0] must
/// hold the 80-byte heap struct, not a CPTABLEINFO. The converter
/// (kernelbase+0x4c05d) does `mov 0x8(%rbp),%rax` and CALLS RAX as the
/// per-code-page converter routine; the CPTABLEINFO's +8 qword is
/// TransDefaultChar/TransUniDefaultChar = 0x00000000003f003f, so the
/// direct write made the converter jump to 0x3f003f and SIGSEGV (exit
/// 139, 3/3 runs; live gdb traces /tmp/kb_conv.log, /tmp/kb_init.log).
/// The struct's +0x08 (converter routine pointer) is left by the helper
/// as fresh-heap memory (0 on a fresh heap); we explicitly zero it after
/// the init returns so the converter always takes the table-driven
/// fallback path, which is correct for CP 1252/437 and does not depend
/// on heap freshness.
/// Offsets are RVAs in this kernelbase build (Win10 22H2 19045).
pub fn init_kernelbase_codepage_cache(kernelbase_base: u64) -> Result<(), String> {
    fn rd_u64(p: *mut u8, off: usize) -> u64 {
        unsafe { std::ptr::read_unaligned(p.add(off) as *const u64) }
    }
    // kernelbase's code-page init (RVA 0x4ac08): no meaningful args, it
    // reads PEB->AnsiCodePageData / OemCodePageData via %gs:0x60.
    let init_fn = kernelbase_base + 0x4ac08;
    let status = unsafe { call_win64_6(init_fn, 0, 0, 0, 0, 0, 0) };
    if status != 0 {
        return Err(format!(
            "kernelbase code-page init at {:#x} returned status {:#x}",
            init_fn, status
        ));
    }
    // Force the table-driven fallback: zero the converter-routine pointer
    // at struct+0x08 for both the ANSI and OEM structs. The helper leaves
    // it as fresh-heap memory; a reused heap block could hold garbage and
    // the converter would call it as a function pointer (the 0x3f003f
    // crash). Zero is always safe: the fallback uses the struct's table
    // pointers, which the helper filled from the genuine NLS files.
    let kb = kernelbase_base as *mut u8;
    for slot in [0x2b98a0usize, 0x2b98c0usize] {
        let entry = rd_u64(kb, slot);
        if entry != 0 {
            unsafe { std::ptr::write_unaligned((entry as *mut u8).add(8) as *mut u64, 0) };
        }
    }
    Ok(())
}

/// Populate kernelbase's private case tables ([kernelbase+0x2b9290] /
/// +0x2b9298 / +0x2b9300 / +0x2b9308) by calling kernelbase's OWN
/// case-table init (kernelbase+0x4adc4) via call_win64_6.
///
/// Why: GetStringTypeW (kernelbase+0x37580) dereferences
/// [kernelbase+0x2b9298] (the CType table pointer) and faults on NULL
/// (live gdb trace, /tmp/kb_newcrash_trace.log: R8 = [0x1405b9298] =
/// NULL at the aligned `movzwl (%r8,%rcx,2),%edx` at kernelbase+0x375f5).
/// The init that populates all four globals never runs in the loader
/// environment (0 breakpoint hits on its entry, 0 hardware-watchpoint
/// fires), the same failure mode as the ACP init at +0x4ac08. The init
/// reads PEB->UnicodeCaseTableData (PEB+0xB0, set by init_nls_tables),
/// stores the Upper/Lower case-table pointers into [+0x2b9300]/[+0x2b9308],
/// then calls ntdll!RtlGetLocaleFileMappingAddress (IAT slot
/// [kernelbase+0x1e4208]) to get the locale file mapping and fills
/// [+0x2b9290]/[+0x2b9298] from it. It takes one arg (rcx, unused;
/// pass 0) and returns an NTSTATUS (0 = success).
/// Offsets are RVAs in this kernelbase build (Win10 22H2 19045).
pub fn init_kernelbase_case_tables(kernelbase_base: u64) -> Result<(), String> {
    fn rd_u64(p: *mut u8, off: usize) -> u64 {
        unsafe { std::ptr::read_unaligned(p.add(off) as *const u64) }
    }
    let kb = kernelbase_base as *mut u8;
    // RtlGetLocaleFileMappingAddress IAT slot (kernelbase+0x1e4208):
    // the init calls it through this slot; an unresolved slot would
    // jump to NULL. The loader resolves kernelbase's imports when it
    // loads the DLL, but verify rather than trust.
    if rd_u64(kb, 0x1e4208) == 0 {
        return Err(format!(
            "kernelbase case-table init: IAT slot for RtlGetLocaleFileMappingAddress at {:#x} is unresolved",
            kernelbase_base + 0x1e4208
        ));
    }
    // kernelbase's case-table init (RVA 0x4adc4): one arg (rcx, unused),
    // reads PEB->UnicodeCaseTableData via %gs:0x60.
    let init_fn = kernelbase_base + 0x4adc4;
    let status = unsafe { call_win64_6(init_fn, 0, 0, 0, 0, 0, 0) };
    if status != 0 {
        return Err(format!(
            "kernelbase case-table init at {:#x} returned status {:#x}",
            init_fn, status
        ));
    }
    Ok(())
}

/// Minimal win32k client state for user32 (same "prime a DLL global
/// before DllMains" pattern as the NLS / kernelbase inits above).
///
/// user32's .data holds a pointer at RVA 0xb4088 to the per-process
/// win32k client info structure. In real Windows NtUserInitialize
/// (win32u, SSN 0x1459) sets it up when the process connects to
/// win32k; our SUD dispatcher returns STATUS_NOT_IMPLEMENTED for
/// NtUserInitialize, so the pointer stays NULL (zero-filled .data
/// BSS) and any user32 helper that dereferences it segfaults
/// (user32+0x14e8e: mov 0x8(%rax),%r8 with rax=0, reached from
/// comctl32's DllMain init chain). Point it at a small stub:
/// [0] (DWORD) = 1 (initialized) and [8] (QWORD) = 0x80 (offset
/// into the shared-info base below, selecting the DPI struct).
/// The stub lives in a process-lifetime static; guest code reads it
/// in-process, no SUD involvement (plain memory access, not a syscall).
///
/// The companion global at RVA 0xb4090 is the shared-info base.
/// user32's DPI helper (user32+0x13b4c) takes rdx = base + [8] and
/// reads [rdx+0x1c] (16-byte rect) and [rdx+0x40]/[rdx+0x42] (WORD
/// DPI x/y). A zero [8] passes rdx=0 and segfaults there, so the
/// offset must be non-zero and the DPI struct must exist: the struct
/// at SHARED_INFO+0x80 has a zero rect and 96/96 DPI (100% scaling).
static mut USER32_CLIENT_STATE: [u64; 8] = [0; 8];
static mut USER32_SHARED_INFO: [u8; 0x200] = [0; 0x200];

#[allow(static_mut_refs)]
pub fn init_user32_client_state(user32_base: u64) -> Result<(), String> {
    unsafe {
        // DPI struct at SHARED_INFO+0x80: [0x1c] zero rect (buffer is
        // zero-initialised), [0x40]=96, [0x42]=96.
        let dpi = USER32_SHARED_INFO.as_mut_ptr().add(0x80);
        std::ptr::write_unaligned(dpi.add(0x40) as *mut u16, 96);
        std::ptr::write_unaligned(dpi.add(0x42) as *mut u16, 96);
        USER32_CLIENT_STATE[0] = 1; // [0] DWORD == 1 (initialized)
        USER32_CLIENT_STATE[1] = 0x80; // [8] offset to DPI struct
        let slot = (user32_base as *mut u8).add(0xb4088) as *mut u64;
        std::ptr::write_unaligned(slot, USER32_CLIENT_STATE.as_ptr() as u64);
        let base_slot = (user32_base as *mut u8).add(0xb4090) as *mut u64;
        std::ptr::write_unaligned(base_slot, USER32_SHARED_INFO.as_ptr() as u64);
    }
    Ok(())
}

fn wr_u16(p: *mut u8, off: usize, v: u16) {
    unsafe { std::ptr::write_unaligned(p.add(off) as *mut u16, v) }
}

/// Write one RTL_UNICODE_STRING (x64: Length u16 @+0, MaximumLength u16
/// @+2, Buffer u64 @+8) at `off` in the params block. `n_units` is the
/// string length in UTF-16 units, not counting the NUL terminator;
/// MaximumLength reserves room for it.
fn wr_unicode_string(p: *mut u8, off: usize, addr: u64, n_units: usize) {
    let bytes = (n_units * 2) as u16;
    wr_u16(p, off, bytes);
    wr_u16(p, off + 2, bytes + 2);
    wr_u64(p, off + 8, addr);
}

/// Fill PEB ProcessParameters UNICODE_STRINGs — the loader's half of
/// LdrpCopyProcessParameters (dll/ntdll/ldr/ldrinit.c:2408), which copies
/// each string into the process heap and rewires Buffer to the copy.
/// Our minimal params (setup_teb_peb) only set MaximumLength/Length and
/// the std handles, so every Buffer was NULL; the first CRT call that
/// measures one faults (ucrtbase+0x74f5 -> kernelbase+0x5ea50 wcslen on
/// a NULL UTF-16 string, RBX=0). We write real absolute pointers to
/// UTF-16 buffers in a fresh page (we are the loader side, so the
/// strings are denormalized — Flags stays 0, no NORMALIZED bit).
///
/// Offsets in RTL_USER_PROCESS_PARAMETERS (Win10 x64), computed from
/// the struct field order in sdk/include/ndk/rtltypes.h:1651
/// (UNICODE_STRING = 16 bytes; CURDIR = DosPath(16) + Handle(8)):
///   CurrentDirectory.DosPath +0x38, CurrentDirectory.Handle +0x48,
///   DllPath +0x50, ImagePathName +0x60, CommandLine +0x70,
///   Environment +0x80, WindowTitle +0xB0, DesktopInfo +0xC0,
///   ShellInfo +0xD0, RuntimeData +0xE0.
/// (An earlier draft had ImagePathName +0x38 / DllPath +0x48 — those
/// are CurrentDirectory.DosPath / .Handle. Do not use them.)
/// Length stays 0x200 (setup_teb_peb): the block is PEB+0x200..0x400
/// and the FastPebLock critical section lives at PEB+0x400, so the
/// full 0x448-byte struct would collide with it. Every field we write
/// is below +0x200; EnvironmentSize (+0x3F0) is deliberately left
/// unwritten — the CRT scans the environment block for its double NUL
/// and never reads the size.
pub fn init_process_parameters(peb: u64, image_path: &str) -> Result<(), String> {
    const OFF_CURDIR_DOSPATH: usize = 0x38;
    const OFF_CURDIR_HANDLE: usize = 0x48;
    const OFF_DLLPATH: usize = 0x50;
    const OFF_IMAGEPATH: usize = 0x60;
    const OFF_CMDLINE: usize = 0x70;
    const OFF_ENVIRONMENT: usize = 0x80;
    const OFF_WINDOWTITLE: usize = 0xB0;
    const OFF_DESKTOPINFO: usize = 0xC0;
    const OFF_SHELLINFO: usize = 0xD0;
    const OFF_RUNTIMEDATA: usize = 0xE0;

    // NT-form path: canonical Linux path, '/' -> '\', drive prefix.
    // The guest CRT parses this for _pgmptr / argv (drive letter +
    // backslashes); a Linux-form path would confuse its parsing.
    fn nt_path(p: &str) -> String {
        let abs = std::fs::canonicalize(p).unwrap_or_else(|_| std::path::PathBuf::from(p));
        let s = abs.to_string_lossy().replace('/', "\\");
        if s.starts_with('\\') {
            format!("C:{}", s)
        } else {
            s
        }
    }

    let image_nt = nt_path(image_path);
    let image_dir_nt = {
        let abs = std::fs::canonicalize(image_path)
            .unwrap_or_else(|_| std::path::PathBuf::from(image_path));
        match abs.parent() {
            Some(d) => nt_path(&d.to_string_lossy()),
            None => image_nt.clone(),
        }
    };
    let cwd_nt = match std::env::current_dir() {
        Ok(d) => nt_path(&d.to_string_lossy()),
        Err(_) => image_dir_nt.clone(),
    };
    let desktop: Vec<u16> = "WinSta0\\Default".encode_utf16().collect();

    let image_u: Vec<u16> = image_nt.encode_utf16().collect();
    let dir_u: Vec<u16> = image_dir_nt.encode_utf16().collect();
    let cwd_u: Vec<u16> = cwd_nt.encode_utf16().collect();
    let title_u: Vec<u16> = image_nt.encode_utf16().collect();

    // One page holds all the string buffers (placed sequentially,
    // 8-byte aligned, each NUL-terminated) plus the environment block.
    let mem = unsafe {
        mmap(
            std::ptr::null_mut(),
            4096,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if mem == MAP_FAILED {
        return Err("TEB: process-parameters strings mmap failed".to_string());
    }
    let page = mem as *mut u8;
    unsafe { std::ptr::write_bytes(page, 0, 4096) };
    let mut cur: usize = 0;
    // Write UTF-16 units + NUL at the cursor, return the buffer address.
    let mut put = |units: &[u16]| -> Result<u64, String> {
        cur = (cur + 7) & !7;
        let need = (units.len() + 1) * 2;
        if cur + need > 4096 {
            return Err("TEB: process-parameters strings overflow page".to_string());
        }
        let addr = page as u64 + cur as u64;
        for (i, u) in units.iter().enumerate() {
            wr_u16(page, cur + i * 2, *u);
        }
        wr_u16(page, cur + units.len() * 2, 0);
        cur += need;
        Ok(addr)
    };

    let image_addr = put(&image_u)?;
    let cmdline_addr = put(&image_u)?;
    let dllpath_addr = put(&dir_u)?;
    let curdir_addr = put(&cwd_u)?;
    let title_addr = put(&title_u)?;
    let desktop_addr = put(&desktop)?;
    // Shared empty string: one NUL unit, Length 0, MaximumLength 2.
    let nul_addr = put(&[])?;
    // Environment: a valid empty block = two consecutive NUL units
    // (double-NUL-terminated). The CRT builds _environ from this;
    // NULL would fault or return garbage.
    cur = (cur + 7) & !7;
    if cur + 4 > 4096 {
        return Err("TEB: process-parameters strings overflow page".to_string());
    }
    let env_addr = page as u64 + cur as u64;
    wr_u16(page, cur, 0);
    wr_u16(page, cur + 2, 0);

    let params = unsafe { (peb as *mut u8).add(0x200) };
    wr_unicode_string(params, OFF_IMAGEPATH, image_addr, image_u.len());
    wr_unicode_string(params, OFF_CMDLINE, cmdline_addr, image_u.len());
    wr_unicode_string(params, OFF_DLLPATH, dllpath_addr, dir_u.len());
    wr_unicode_string(params, OFF_CURDIR_DOSPATH, curdir_addr, cwd_u.len());
    wr_u64(params, OFF_CURDIR_HANDLE, 0);
    wr_unicode_string(params, OFF_WINDOWTITLE, title_addr, title_u.len());
    wr_unicode_string(params, OFF_DESKTOPINFO, desktop_addr, desktop.len());
    wr_unicode_string(params, OFF_SHELLINFO, nul_addr, 0);
    wr_unicode_string(params, OFF_RUNTIMEDATA, nul_addr, 0);
    wr_u64(params, OFF_ENVIRONMENT, env_addr);
    Ok(())
}
