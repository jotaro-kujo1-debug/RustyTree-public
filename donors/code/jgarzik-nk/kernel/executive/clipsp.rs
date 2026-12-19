//! Ordinal-only kernel exports genuine `ClipSp.sys` imports by number
//! (#12-17, #19-24), identified 2026-12-16 by matching the genuine
//! ntoskrnl export table against its matching public PDB
//! (GUID 89284D0C-A6AC-C827-4B9A-44BD5AF9290B, age 1) and cross-checked
//! against Geoff Chappell's ordinal-only export table for 10.0.
//!
//! NK has no licensing engine and must not fabricate policy: routines
//! whose genuine semantics are a query NK can answer truthfully do so;
//! the rest fail honestly with `STATUS_NOT_SUPPORTED` /
//! `STATUS_NOT_FOUND`, matching the genuine absent-engine paths where
//! those exist. No zero-filled success, no activation tampering.
//!
//! Visible .sys hook discipline (Mikal correction 2026-12-16):
//! modifying .sys handling is routing/visibility/hooks only.
//! NK verdicts remain truth; no fabricated policy, security, or
//! identity. Every hook below forwards the genuine status
//! unchanged and only counts/logs the crossing.

#![allow(non_snake_case)]

use core::ffi::c_void;
use nk_ntabi::status::*;

/// #12 `MmGetNumberOfPhysicalPages`: physical pages on NUMA `node`.
/// NK is single-node: node 0 reports the usable frame count recorded
/// at boot, any other node has no pages.
pub(crate) extern "C" fn MmGetNumberOfPhysicalPages(node: u16) -> u64 {
    if node == 0 {
        crate::memory::total_usable_frames()
    } else {
        0
    }
}

/// #16 `PnpGetSystemPdoList` / #13 `PnpFreeSystemPdoList`: NK keeps no
/// system PDO list in the genuine shape; fail honestly rather than
/// hand ClipSp a fabricated list.
pub(crate) extern "C" fn PnpGetSystemPdoList(
    _a: *mut c_void,
    _b: *mut c_void,
    _c: *mut c_void,
    _d: *mut c_void,
) -> NTSTATUS {
    STATUS_NOT_SUPPORTED
}

pub(crate) extern "C" fn PnpFreeSystemPdoList(_list: *mut c_void) -> NTSTATUS {
    STATUS_NOT_SUPPORTED
}

/// #14 `PnpGetDeviceInstancePropertyData` / #15
/// `PnpGetDeviceInstanceRegistryValue`: device-instance property reads
/// in the genuine internal shape are not implemented; honest failure.
pub(crate) extern "C" fn PnpGetDeviceInstancePropertyData(
    _a: *mut c_void,
    _b: *mut c_void,
    _c: *mut c_void,
    _d: *mut c_void,
    _e: *mut c_void,
    _f: *mut c_void,
) -> NTSTATUS {
    STATUS_NOT_SUPPORTED
}

pub(crate) extern "C" fn PnpGetDeviceInstanceRegistryValue(
    _a: *mut c_void,
    _b: *mut c_void,
    _c: *mut c_void,
    _d: *mut c_void,
    _e: *mut c_void,
    _f: *mut c_void,
) -> NTSTATUS {
    STATUS_NOT_SUPPORTED
}

/// #17 `RtlGetHostNtSystemRoot`: NK has no host silo distinct from the
/// system root, so this is `RtlGetNtSystemRoot`.
pub(crate) extern "C" fn RtlGetHostNtSystemRoot() -> *const u16 {
    crate::rtl::exports::RtlGetNtSystemRoot()
}

/// #20 `ExpSetKernelDataProtection`: NK stores no kernel data
/// protection state; refuse rather than pretend it was stored.
pub(crate) extern "C" fn ExpSetKernelDataProtection(
    _a: *mut c_void,
    _b: *mut c_void,
    _c: u32,
    _d: u32,
) -> NTSTATUS {
    STATUS_NOT_SUPPORTED
}

/// #21 `ExpGetKernelDataProtection`: with no state stored, the
/// genuine routine answers `STATUS_NOT_FOUND` (0xC0000225) and copies
/// nothing out. Same here.
pub(crate) extern "C" fn ExpGetKernelDataProtection(
    _a: *mut c_void,
    _out: *mut c_void,
) -> NTSTATUS {
    STATUS_NOT_FOUND
}

/// #22 `ExpReducedLicenseData`: BOOLEAN, whether reduced license data
/// is present. NK carries none.
pub(crate) extern "C" fn ExpReducedLicenseData() -> u8 {
    0
}

/// #23 `SeCodeIntegrityGetBuildExpiryTime`: with no CI build-expiry
/// provider registered, the genuine routine writes 0 to `*out` and
/// returns success. Same absent-provider semantics.
///
/// # Safety
/// `out` is null or writable for one `i64`.
pub(crate) unsafe extern "C" fn SeCodeIntegrityGetBuildExpiryTime(out: *mut i64) -> NTSTATUS {
    if out.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    // SAFETY: `out` is writable per caller contract.
    unsafe { out.write(0) };
    STATUS_SUCCESS
}

/// #24 `ExpEtwTraceLicensingCacheChange`: genuine routine forwards one
/// event descriptor to `EtwWrite` under the kernel provider handle.
/// NK has no kernel-provider ETW session to write to; tracing is
/// observational, so dropping the event is the honest partial.
pub(crate) extern "C" fn ExpEtwTraceLicensingCacheChange(_descriptor: *const c_void) -> NTSTATUS {
    STATUS_SUCCESS
}

/// `ExUpdateLicenseData` (named import): the kernel routine ClipSp
/// registers through `g_kernelCallbacks` to push license data into the
/// engine. NK has no engine; refuse, never fabricate acceptance.
pub(crate) extern "C" fn ExUpdateLicenseData(
    _a: *mut c_void,
    _b: *mut c_void,
    _c: u32,
    _d: *mut c_void,
) -> NTSTATUS {
    STATUS_NOT_SUPPORTED
}

/// `MmChangeImageProtection` (named import): Warbird segment decrypt
/// in genuine ClipSp.sys calls this as
/// `(MDL, image_addr, size, prot)` with prot 2 on the decrypt path
/// (make the PAGEwx segment writable) and prot 1 on teardown
/// (restore read/execute), verified by disassembly of the genuine
/// call site (RVA 0x2f00, wrapper 0x2e9c). Implement the real
/// protection change on the already-mapped image pages: same frames,
/// new write bit, execute kept (decrypted code is called), user and
/// cache attributes preserved. Unknown prot values fail honestly.
pub(crate) extern "C" fn MmChangeImageProtection(
    mdl: *mut c_void,
    addr: *mut c_void,
    size: usize,
    prot: u32,
) -> NTSTATUS {
    let crossings = HOOK_PROTECTION
        .fetch_add(1, core::sync::atomic::Ordering::Relaxed)
        + 1;
    kprintln!(
        "sys-hook: ClipSp.sys MmChangeImageProtection mdl={mdl:p} addr={addr:p} size={size:#x} prot={prot:#x} crossings={crossings} truth=unchanged"
    );
    let write = match prot {
        1 => false,
        2 => true,
        _ => return STATUS_NOT_SUPPORTED,
    };
    let start = addr as usize;
    if start == 0 || size == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let page_size = crate::memory::PAGE_SIZE;
    let first = start & !(page_size - 1);
    let end = match start.checked_add(size) {
        Some(e) => e.div_ceil(page_size) * page_size,
        None => return STATUS_INVALID_PARAMETER,
    };
    let mut page = first;
    while page < end {
        let Some((pa, old)) = crate::memory::map::lookup_prot(page as u64) else {
            kprintln!("clipsp: MmChangeImageProtection page {page:#x} not mapped");
            return STATUS_INVALID_PARAMETER;
        };
        let new_prot = nk_memory::pt::Prot {
            write,
            exec: true,
            user: old.user,
            cache: old.cache,
        };
        // SAFETY: page is a mapped kernel image page (lookup just
        // proved it); remapping the same frame with a new write bit
        // is exactly the protection change the caller asked for.
        if unsafe { crate::memory::map::remap(page as u64, 1, |_| pa, Some(new_prot)) }.is_err() {
            kprintln!("clipsp: MmChangeImageProtection remap {page:#x} failed");
            return 0xC000_00E5u32.cast_signed(); // STATUS_INTERNAL_ERROR
        }
        page += page_size;
    }
    STATUS_SUCCESS
}

/// `g_kernelCallbacks`: the table the kernel hands
/// `ClipSpInitialize` (layout from Mime's LGPL guest stub, offsets
/// EngineE8=0xE8 and Engine110=0x110 check the indexing). The kernel
/// fills four entries (36-39) before the call; the engine writes its
/// routines into others (29 EngineE8, 34 Engine110, 44
/// TimeRefreshed, 45 WatchProductType, 46 QueryLicenseValue, 47
/// UpdateOsPfn, 49 TamperStateChanged, 50 UpdateLicenseData). Every
/// engine entry is null-tested before any use; absent entries keep
/// the kernel's own honest fallbacks. No entry is fabricated.
///
/// Genuine ntoskrnl (19041.2913, disassembly 2026-12-16) keeps a
/// 31-entry Warbird decrypt-routine array at table+0x1a0 (entries
/// 52..83 in this indexing, selected by program bytes < 0x1f) and
/// references entry 51 at table+0x198 separately. Dropin12 boot
/// proved the engine does NOT fill entry 51 or the decrypt array
/// (callbacks stayed 47, decrypt_routines=0/31): those routines
/// are kernel-side Warbird, not ClipSp registrations. The table
/// stays 83 entries so that fact remains observable and no engine
/// write can land on adjacent statics.
const CALLBACK_ENTRIES: usize = 83;
/// First Warbird decrypt-routine entry (`g_kernelCallbacks[52]`).
const DECRYPT_FIRST: usize = 52;
/// Warbird decrypt routines the engine registers (52..83).
const DECRYPT_COUNT: usize = 31;
static CALLBACKS: [core::sync::atomic::AtomicUsize; CALLBACK_ENTRIES] =
    [const { core::sync::atomic::AtomicUsize::new(0) }; CALLBACK_ENTRIES];
static INIT_STATE: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
const INIT_UNTRIED: usize = 0;
const INIT_RUNNING: usize = 1;
const INIT_DONE: usize = 2;
const INIT_FAILED: usize = 3;
// Visible-hook counters: crossings only, statuses forwarded as-is.
static HOOK_DLL_INIT: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);
static HOOK_INITIALIZE: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);
static HOOK_PROTECTION: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);

/// Kernel routine handed to the engine at entry 37 (`KernelRoutine`):
/// signature not established offline; refuse honestly if called.
extern "C" fn kernel_routine_refused(_a: *mut c_void, _b: *mut c_void) -> NTSTATUS {
    STATUS_NOT_SUPPORTED
}

/// Kernel routine at entry 38 (`ExUpdateOsPfnInRegistry`): NK keeps
/// no OS PFN registry value to update; refuse honestly.
extern "C" fn update_os_pfn_refused(_a: *mut c_void) -> NTSTATUS {
    STATUS_NOT_SUPPORTED
}

/// Load genuine `ClipSp.sys` in-guest and register the callbacks
/// table with `ClipSpInitialize`, once. Lazy: first SPCall (class
/// 134) or explicit boot call, whichever finds the image readable
/// (boot bundle or `System32\drivers` on the mounted volume).
/// Failure leaves every engine entry null and callers on their
/// honest fallbacks; it never fabricates policy. Returns whether
/// the engine registered (initialize returned success).
pub(crate) fn ensure_initialized() -> bool {
    use core::sync::atomic::Ordering;
    match INIT_STATE.compare_exchange(
        INIT_UNTRIED,
        INIT_RUNNING,
        Ordering::SeqCst,
        Ordering::SeqCst,
    ) {
        Ok(_) => {}
        Err(INIT_DONE) => return true,
        Err(_) => return false,
    }
    let done = initialize_once();
    INIT_STATE.store(
        if done { INIT_DONE } else { INIT_FAILED },
        Ordering::SeqCst,
    );
    done
}

fn initialize_once() -> bool {
    use core::sync::atomic::Ordering;
    // The four kernel-filled entries, before the call.
    CALLBACKS[36].store(ExUpdateLicenseData as *const () as usize, Ordering::SeqCst);
    CALLBACKS[37].store(kernel_routine_refused as *const () as usize, Ordering::SeqCst);
    CALLBACKS[38].store(update_os_pfn_refused as *const () as usize, Ordering::SeqCst);
    CALLBACKS[39].store(
        crate::security::SeExports.0.table() as usize,
        Ordering::SeqCst,
    );
    let Some(bytes) = crate::loader::read_driver_image_bytes("ClipSp.sys") else {
        kprintln!("clipsp: ClipSp.sys image not readable; engine absent, honest fallback");
        return false;
    };
    if crate::loader::module_named("ClipSp.sys").is_none() {
        match crate::loader::load("ClipSp.sys", &bytes) {
            // The engine stays resident for the kernel's lifetime,
            // as in Windows; dropping the Image would bugcheck.
            Ok(image) => image.keep_resident(),
            Err(e) => {
                kprintln!("clipsp: ClipSp.sys load refused: {e:?}");
                return false;
            }
        }
    }
    // Genuine kernel load order for a system image with a
    // `DllInitialize` export: DllInitialize(registry path) first
    // (ETW/feature-configuration registration in genuine ClipSp),
    // then ClipSpInitialize(flags, callbacks). Dropin8 skipped
    // DllInitialize and the engine returned STATUS_INTERNAL_ERROR
    // registering nothing; call it now and log both statuses.
    if let Some(dll_init) = crate::loader::module_export("ClipSp.sys", b"DllInitialize") {
        const REG_PATH: &str =
            "\\Registry\\Machine\\System\\CurrentControlSet\\Services\\ClipSp";
        let mut wide: alloc::vec::Vec<u16> = REG_PATH.encode_utf16().collect();
        wide.push(0);
        let bytes = (wide.len() - 1) * 2;
        let mut registry = nk_ntabi::io::UNICODE_STRING {
            Length: u16::try_from(bytes).unwrap_or(0),
            MaximumLength: u16::try_from(bytes + 2).unwrap_or(0),
            Buffer: wide.as_mut_ptr(),
        };
        // SAFETY: genuine export, standard DllInitialize signature;
        // the string outlives the call.
        let dll_initialize: extern "C" fn(*mut nk_ntabi::io::UNICODE_STRING) -> NTSTATUS =
            unsafe { core::mem::transmute(dll_init as usize) };
        let dll_status = dll_initialize(&raw mut registry);
        HOOK_DLL_INIT.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        kprintln!(
            "sys-hook: ClipSp.sys DllInitialize status={dll_status:#010x} truth=unchanged"
        );
    } else {
        kprintln!("clipsp: DllInitialize export absent");
    }
    let Some(init) = crate::loader::module_export("ClipSp.sys", b"ClipSpInitialize") else {
        kprintln!("clipsp: ClipSpInitialize export absent");
        return false;
    };
    // SAFETY: `init` is the genuine export resolved from the loaded
    // image; signature ClipSpInitialize(ULONG, PVOID) per Mime stub.
    let initialize: extern "C" fn(u32, *mut usize) -> NTSTATUS =
        unsafe { core::mem::transmute(init as usize) };
    let table = CALLBACKS.as_ptr() as *mut usize;
    let status = initialize(0, table);
    let mut registered = [0usize; CALLBACK_ENTRIES];
    let mut count = 0;
    for (i, entry) in CALLBACKS.iter().enumerate() {
        if entry.load(Ordering::SeqCst) != 0 {
            registered[count] = i;
            count += 1;
        }
    }
    HOOK_INITIALIZE.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    kprintln!(
        "sys-hook: ClipSp.sys ClipSpInitialize status={status:#010x} callbacks non-null={count} indices={:?} truth=unchanged",
        &registered[..count]
    );
    status == STATUS_SUCCESS
}

/// Whether the engine registered a routine at table `index`.
pub(crate) fn engine_routine(index: usize) -> Option<usize> {
    let addr = CALLBACKS
        .get(index)?
        .load(core::sync::atomic::Ordering::SeqCst);
    (addr != 0).then_some(addr)
}

/// Class-134 SPCall dispatch, translated from genuine ntoskrnl
/// `ExHandleSPCall2` (RVA 0x689640) 2026-12-16:
///
/// Input is three TLVs: Warbird-encrypted command, 0xa0-byte
/// program, 8-byte seed. Decrypt is checksum-gated
/// (`super::warbird`); mismatch returns the genuine status
/// 0xC004D501 with no payload, never fabricated policy.
/// All 64 distinct captured Dropin12 inputs decrypt to command
/// 0 (license-value query: TLV4 UTF-16 name, TLV5 type, TLV6
/// requested size), handler RVA 0x688af0. The genuine handler
/// asks the ClipSp engine (QueryLicenseValue callback, table
/// index 46; indices 29/34 are other handlers' engine calls)
/// and appends reply TLVs [status|1<<28, data, status,
/// out_len, type]. NK answers from the same truth the engine
/// reads: the SYSTEM hive ProductPolicy via
/// `super::license::lookup_license_value`. Absent name returns
/// that lookup's honest STATUS_OBJECT_NAME_NOT_FOUND in the
/// reply status TLVs. Unknown commands return `None` so the
/// caller's heart-forward / honest-failure path stands.
/// Reply plain is count+dlen+TLVs padded to 8 with an 8-byte
/// tail, encrypted with the input program/seed, and returned
/// as TLV(enc)+TLV(prog)+TLV(seed), matching the genuine
/// output assembly (0xfc bytes for a 4-byte value).
pub(crate) fn spcall_dispatch(input: &[u8], out_cap: u32, _version: u32) -> Option<(NTSTATUS, alloc::vec::Vec<u8>)> {
    if !ensure_initialized() {
        return None;
    }
    let mut off = 0usize;
    let mut lens = [0usize; 3];
    let mut starts = [0usize; 3];
    for i in 0..3 {
        if off + 4 > input.len() {
            return None;
        }
        lens[i] = u32::from_le_bytes(input[off..off + 4].try_into().ok()?) as usize;
        starts[i] = off + 4;
        off += 4 + lens[i];
        if off > input.len() {
            return None;
        }
    }
    if off != input.len() || lens[0] <= 8 || lens[1] != 0xa0 || lens[2] != 8 {
        kprintln!(
            "clipsp: spcall dispatch shape rejected lens=[{:#x},{:#x},{:#x}] total={:#x}",
            lens[0], lens[1], lens[2], input.len()
        );
        return None;
    }
    let enc = &input[starts[0]..starts[0] + lens[0]];
    let prog = &input[starts[1]..starts[1] + lens[1]];
    let seed = u64::from_le_bytes(input[starts[2]..starts[2] + 8].try_into().ok()?);
    let Some(plain) = super::warbird::warbird_decrypt(enc, prog, seed) else {
        kprintln!("clipsp: spcall warbird checksum mismatch; genuine status 0xc004d501, no payload");
        return Some((0xc004_d501u32.cast_signed(), alloc::vec::Vec::new()));
    };
    if plain.len() < 8 {
        return None;
    }
    let count = u32::from_le_bytes(plain[0..4].try_into().ok()?) as usize;
    let dlen = u32::from_le_bytes(plain[4..8].try_into().ok()?) as usize;
    if count > 16 || 8 + dlen > plain.len() {
        kprintln!("clipsp: spcall plain shape rejected count={count} dlen={dlen:#x} plain={:#x}", plain.len());
        return None;
    }
    let mut tlvs: alloc::vec::Vec<&[u8]> = alloc::vec::Vec::new();
    let mut p = 8usize;
    for _ in 0..count {
        if p + 4 > 8 + dlen {
            return None;
        }
        let l = u32::from_le_bytes(plain[p..p + 4].try_into().ok()?) as usize;
        p += 4;
        if p + l > 8 + dlen {
            return None;
        }
        tlvs.push(&plain[p..p + l]);
        p += l;
    }
    let cmd = tlvs.first().and_then(|t| t.get(..4)).map(|b| u32::from_le_bytes(b.try_into().unwrap_or([0; 4])));
    if cmd != Some(0) || tlvs.len() < 7 {
        kprintln!(
            "clipsp: spcall command {:?} tlvs={} not translated; honest fallback idx29={} idx34={} idx46={}",
            cmd,
            tlvs.len(),
            engine_routine(29).is_some(),
            engine_routine(34).is_some(),
            engine_routine(46).is_some(),
        );
        return None;
    }
    // Command 0: TLV4 UTF-16 name (NUL-terminated), TLV5 type,
    // TLV6 requested size.
    let name_bytes = tlvs[4];
    if name_bytes.len() % 2 != 0 {
        return None;
    }
    let mut name: alloc::vec::Vec<u16> = name_bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    while name.last() == Some(&0) {
        name.pop();
    }
    let req_type = tlvs[5].get(..4).map(|b| u32::from_le_bytes(b.try_into().unwrap_or([0; 4]))).unwrap_or(0);
    let req_size = tlvs[6].get(..4).map(|b| u32::from_le_bytes(b.try_into().unwrap_or([0; 4]))).unwrap_or(0);
    let (status, kind, data): (NTSTATUS, u32, alloc::vec::Vec<u8>) =
        match super::license::lookup_license_value(&name) {
            Ok((kind, data)) => {
                let take = (req_size as usize).min(data.len());
                (STATUS_SUCCESS, kind, data[..take].to_vec())
            }
            Err(st) => (st, req_type, alloc::vec::Vec::new()),
        };
    let out_len = data.len() as u32;
    kprintln!(
        "clipsp: spcall cmd0 name={} req_type={req_type} req_size={req_size} status={status:#010x} kind={kind} out_len={out_len} idx29={} idx34={} idx46={} truth=product-policy",
        alloc::string::String::from_utf16_lossy(&name),
        engine_routine(29).is_some(),
        engine_routine(34).is_some(),
        engine_routine(46).is_some(),
    );
    // Reply TLVs: [status|1<<28, data, status, out_len, kind].
    let mut reply_tlvs: alloc::vec::Vec<u8> = alloc::vec::Vec::new();
    let mut push_tlv = |bytes: &[u8]| {
        reply_tlvs.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        reply_tlvs.extend_from_slice(bytes);
    };
    push_tlv(&((status as u32) | (1 << 28)).to_le_bytes());
    push_tlv(&data);
    push_tlv(&(status as u32).to_le_bytes());
    push_tlv(&out_len.to_le_bytes());
    push_tlv(&kind.to_le_bytes());
    let plain_len = (8 + reply_tlvs.len() + 8).div_ceil(8) * 8;
    let mut reply_plain = alloc::vec![0u8; plain_len];
    reply_plain[0..4].copy_from_slice(&5u32.to_le_bytes());
    reply_plain[4..8].copy_from_slice(&(reply_tlvs.len() as u32).to_le_bytes());
    reply_plain[8..8 + reply_tlvs.len()].copy_from_slice(&reply_tlvs);
    let reply_enc = super::warbird::warbird_encrypt(&reply_plain, prog, seed)?;
    let mut out: alloc::vec::Vec<u8> = alloc::vec::Vec::new();
    for part in [&reply_enc[..], prog, &seed.to_le_bytes()[..]] {
        out.extend_from_slice(&(part.len() as u32).to_le_bytes());
        out.extend_from_slice(part);
    }
    if out.len() > out_cap as usize {
        kprintln!("clipsp: spcall reply {:#x} exceeds out_cap {out_cap:#x}; honest fallback", out.len());
        return None;
    }
    Some((STATUS_SUCCESS, out))
}

/// Visible-hook crossing counters (DllInitialize, ClipSpInitialize,
/// MmChangeImageProtection). Observation only; no status is altered.
#[allow(dead_code)]
pub(crate) fn hook_counters() -> (u64, u64, u64) {
    use core::sync::atomic::Ordering;
    (
        HOOK_DLL_INIT.load(Ordering::Relaxed),
        HOOK_INITIALIZE.load(Ordering::Relaxed),
        HOOK_PROTECTION.load(Ordering::Relaxed),
    )
}
