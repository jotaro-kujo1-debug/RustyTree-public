//! Real implementations for the ntoskrnl imports dxgkrnl needs on its
//! init path. Everything here is a `pub extern "win64" fn shim_<Name>`
//! with the 8-arg Win64 signature; the generated table (ntshim_gen.rs)
//! maps the import name to the function address.
//!
//! The generic stubs (macro-generated in ntshim_gen.rs) cover the rest
//! and log once per name, so the trace tells us what to implement next.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::OnceLock;

use crate::io::{
    IoManager, IRP_MJ_CLOSE, IRP_MJ_CREATE, IRP_MJ_DEVICE_CONTROL,
    IRP_MJ_INTERNAL_DEVICE_CONTROL, IRP_MJ_PNP,
};
use crate::ntshim::*;
use crate::ob::{manager, Object, ObjectData, ObjectType};
use crate::sud::{
    dispatch, NtArgs,
    STATUS_BUFFER_TOO_SMALL, STATUS_INVALID_DEVICE_REQUEST,
    STATUS_INVALID_PARAMETER, STATUS_NO_MEMORY,
    STATUS_OBJECT_NAME_COLLISION, STATUS_OBJECT_NAME_NOT_FOUND, STATUS_OBJECT_TYPE_MISMATCH,
    STATUS_PENDING, STATUS_SUCCESS,
};
use std::sync::Arc;
use std::time::Duration;

// ---------------------------------------------------------------------------
// Ex* — pool

#[allow(non_snake_case)]
pub extern "win64" fn shim_ExAllocatePoolWithTag(
    _pool_type: u64,
    size: u64,
    _tag: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    pool_alloc(size as usize)
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_ExAllocatePool2(
    _flags: u64,
    size: u64,
    _tag: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    pool_alloc(size as usize)
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_ExAllocatePoolZero(
    _pool_type: u64,
    size: u64,
    _tag: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    pool_alloc(size as usize)
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_ExAllocatePool(
    _pool_type: u64,
    size: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    pool_alloc(size as usize)
}

/// ExAllocatePoolWithQuotaTag — same as ExAllocatePoolWithTag for our
/// purposes (the quota charge is a no-op in the hosted core). Was a
/// generic stub returning NULL, so dxgkrnl+0x15d088 (PoolType 9,
/// 0x1f0 bytes, tag 'DxgP') got NULL and faulted dereferencing the
/// fallback pointer at dxgkrnl+0x15d0fd (attempt #6, exit 139).
#[allow(non_snake_case)]
pub extern "win64" fn shim_ExAllocatePoolWithQuotaTag(
    _pool_type: u64,
    size: u64,
    _tag: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    pool_alloc(size as usize)
}

/// ExAllocatePoolWithTagPriority — same fix, same bug class (stub
/// returned NULL). Priority is ignored; the pool is the hosted pool.
#[allow(non_snake_case)]
pub extern "win64" fn shim_ExAllocatePoolWithTagPriority(
    _pool_type: u64,
    size: u64,
    _tag: u64,
    _priority: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    pool_alloc(size as usize)
}

/// PsGetProcessImageFileName — returns a pointer to the NUL-terminated
/// ANSI image file name of the current process. Real NT returns PCHAR
/// (max 15 chars + NUL, stored in EPROCESS). All 12 dxgkrnl call sites
/// through IAT slot 0x1c00d04f0 treat the return as char*: 16-byte
/// inline copies (movups), strlen scans, or string args. No site reads
/// it as UNICODE_STRING. The generic stub returned NULL, so the
/// strlen at dxgkrnl+0x1c0108b39 scanned address 0 (attempt #6,
/// exit 139). The length is used as strlen+1 for an allocation at
/// dxgkrnl+0x1c0108b49, then strlen bytes are copied and NUL-terminated
/// at 0x1c0108b7a. Buffer is 32 bytes so the 16-byte movups copies at
/// the other call sites never read past the allocation. Allocated once,
/// never NULL (guest_alloc of 32 bytes).
#[allow(non_snake_case)]
pub extern "win64" fn shim_PsGetProcessImageFileName(
    _process: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    static NAME: OnceLock<u64> = OnceLock::new();
    *NAME.get_or_init(|| {
        let buf = guest_alloc(32);
        if buf != 0 {
            g_wr_bytes(buf, b"dxgkrnl-test\0");
        }
        buf
    })
}

/// RtlLengthRequiredSid — byte length of a SID with `count` sub-authorities:
/// 8-byte header (Revision + SubAuthorityCount + 6-byte IdentifierAuthority)
/// + 4 bytes per sub-authority. dxgkrnl calls it with rcx=6 (0x1c01864a4,
/// 0x1c003ecbe) and with a variable count (0x1c003f43e: rbx+7); the return
/// feeds ExAllocatePoolWithTag directly (mov %eax,%ecx), so a 0 return sized
/// the SID buffer 0 (attempt #7 fault chain: alloc returned a 0-byte buffer,
/// RtlSubAuthoritySid stub returned NULL, dxgkrnl wrote to it at
/// dxgkrnl+0x1c018651f). Real NT: 8 + 4*SubAuthorityCount.
#[allow(non_snake_case)]
pub extern "win64" fn shim_RtlLengthRequiredSid(
    count: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    8 + 4 * count
}

/// RtlInitializeSid — fill a SID: Revision=1 at +0, SubAuthorityCount at +1,
/// 6-byte IdentifierAuthority copied to +2..+7. Returns STATUS_SUCCESS (0).
/// dxgkrnl checks the return with `test %eax,%eax; js fail` (0x1c01864fd,
/// 0x1c003f47d, 0x1c00443f4), so it must be non-negative. The Sid buffer may
/// be heap-allocated (0x1c01864c7) or on the caller's stack (0x1c00443e4) —
/// either way it is just a guest pointer to write through. The authority
/// dxgkrnl passes is S-1-5 ({0,0,0,0,0,5}) at all three sites checked.
#[allow(non_snake_case)]
pub extern "win64" fn shim_RtlInitializeSid(
    sid: u64,
    authority: u64,
    count: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if sid == 0 || authority == 0 {
        return 0xC000000D; // STATUS_INVALID_PARAMETER
    }
    g_wr_u8(sid, 1);
    g_wr_u8(sid + 1, count as u8);
    let auth = g_rd_bytes(authority, 6);
    g_wr_bytes(sid + 2, &auth);
    0 // STATUS_SUCCESS
}

/// RtlSubAuthoritySid — pointer to the i-th sub-authority: Sid + 8 + i*4.
/// dxgkrnl writes the DWORD at the returned pointer unchecked (crash site
/// 0x1c018651f: movl $0x50,(%rax); same shape at 0x1c003ed26, 0x1c0044413),
/// so this must never return NULL for a valid index. Pure pointer
/// arithmetic — works for heap SIDs and stack SIDs alike.
#[allow(non_snake_case)]
pub extern "win64" fn shim_RtlSubAuthoritySid(
    sid: u64,
    index: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if sid == 0 {
        return 0;
    }
    sid + 8 + index * 4
}

/// ObCreateObject — allocate an object body and hand its pointer back.
/// Real NT signature (9 args, Win64 ABI — the 9th, Object**, arrives on
/// the stack; rustc's `extern "win64"` loads it from [rsp+0x48]):
///   ObCreateObject(ProbeMode, ObjectType, ObjectAttributes, AccessMode,
///     ParseContext, ObjectBodySize, PagedPoolCharge, NonPagedPoolCharge,
///     PVOID *Object) -> NTSTATUS.
/// dxgkrnl+0x1c015ebaf calls it with ProbeMode=0, ObjectType=0x1c00b50c8,
/// ObjectAttributes=NULL, AccessMode=0, ParseContext=NULL,
/// ObjectBodySize=0x30, charges 0, Object=&slot at [r11+0x8]. The generic
/// stub returned STATUS_SUCCESS without writing the out-param, so dxgkrnl
/// read a NULL body pointer and faulted at dxgkrnl+0x1c015ebda
/// (`andq $0x0,0x8(%rbx)`, si_addr=0x8). The body is just a zeroed guest
/// buffer of ObjectBodySize bytes — dxgkrnl writes its own fields at
/// +0/+8/+0x10/+0x18/+0x20/+0x24/+0x28. No object-manager registration
/// yet: this call site uses the body pointer directly.
#[allow(non_snake_case)]
pub extern "win64" fn shim_ObCreateObject(
    _probe_mode: u64,
    _object_type: u64,
    _object_attributes: u64,
    _access_mode: u64,
    _parse_context: u64,
    body_size: u64,
    _paged_charge: u64,
    _nonpaged_charge: u64,
    out_object: u64,
) -> u64 {
    if out_object == 0 || body_size == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let body = guest_alloc(body_size as usize);
    if body == 0 {
        return STATUS_NO_MEMORY;
    }
    g_zero(body, body_size as usize);
    g_wr_u64(out_object, body);
    0 // STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_ExFreePoolWithTag(
    addr: u64,
    _tag: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    pool_free(addr);
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_ExFreePool(
    addr: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    pool_free(addr);
    0
}

// ---------------------------------------------------------------------------
// Rtl* — strings and memory (pure, on guest memory)

#[allow(non_snake_case)]
pub extern "win64" fn shim_RtlInitUnicodeString(
    dest: u64,
    src: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if dest == 0 {
        return 0;
    }
    let s = g_rd_wstr(src);
    let bytes = (s.encode_utf16().count() * 2) as u16;
    g_wr_u16(dest + US_LENGTH, bytes);
    g_wr_u16(dest + US_MAX_LENGTH, bytes);
    g_wr_u64(dest + US_BUFFER, src);
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_RtlInitAnsiString(
    dest: u64,
    src: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if dest == 0 {
        return 0;
    }
    let s = g_rd_cstr(src);
    g_wr_u16(dest + US_LENGTH, s.len() as u16);
    g_wr_u16(dest + US_MAX_LENGTH, s.len() as u16);
    g_wr_u64(dest + US_BUFFER, src);
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_RtlCopyMemory(
    dest: u64,
    src: u64,
    len: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if dest != 0 && src != 0 && len > 0 {
        let data = g_rd_bytes(src, len as usize);
        g_wr_bytes(dest, &data);
    }
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_RtlMoveMemory(
    dest: u64,
    src: u64,
    len: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if dest != 0 && src != 0 && len > 0 {
        let data = g_rd_bytes(src, len as usize);
        g_wr_bytes(dest, &data);
    }
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_RtlZeroMemory(
    dest: u64,
    len: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    g_zero(dest, len as usize);
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_RtlFillMemory(
    dest: u64,
    len: u64,
    fill: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if dest != 0 {
        let b = fill as u8;
        for i in 0..len {
            g_wr_u8(dest + i, b);
        }
    }
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_RtlCompareMemory(
    a: u64,
    b: u64,
    len: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if a == 0 || b == 0 {
        return 0;
    }
    let x = g_rd_bytes(a, len as usize);
    let y = g_rd_bytes(b, len as usize);
    let mut n = 0u64;
    for i in 0..(len as usize) {
        if x[i] != y[i] {
            break;
        }
        n += 1;
    }
    n
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_RtlCompareUnicodeString(
    s1: u64,
    s2: u64,
    case_insensitive: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    let a = g_rd_unicode_string(s1).unwrap_or_default();
    let b = g_rd_unicode_string(s2).unwrap_or_default();
    let (a, b) = if case_insensitive != 0 {
        (a.to_lowercase(), b.to_lowercase())
    } else {
        (a, b)
    };
    match a.cmp(&b) {
        std::cmp::Ordering::Less => (-1i64) as u64,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_RtlEqualUnicodeString(
    s1: u64,
    s2: u64,
    case_insensitive: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    let a = g_rd_unicode_string(s1).unwrap_or_default();
    let b = g_rd_unicode_string(s2).unwrap_or_default();
    let eq = if case_insensitive != 0 {
        a.to_lowercase() == b.to_lowercase()
    } else {
        a == b
    };
    eq as u64
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_RtlCopyUnicodeString(
    dest: u64,
    src: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if dest == 0 || src == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let s = g_rd_unicode_string(src).unwrap_or_default();
    let dest_max = g_rd_u16(dest + US_MAX_LENGTH) as usize;
    let units: Vec<u16> = s.encode_utf16().collect();
    let bytes = units.len() * 2;
    if bytes > dest_max {
        return STATUS_BUFFER_TOO_SMALL;
    }
    let buf = g_rd_u64(dest + US_BUFFER);
    for (i, u) in units.iter().enumerate() {
        g_wr_u16(buf + (i as u64) * 2, *u);
    }
    g_wr_u16(dest + US_LENGTH, bytes as u16);
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_RtlAppendUnicodeStringToString(
    dest: u64,
    src: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if dest == 0 || src == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let cur = g_rd_unicode_string(dest).unwrap_or_default();
    let add = g_rd_unicode_string(src).unwrap_or_default();
    let joined = format!("{}{}", cur, add);
    let dest_max = g_rd_u16(dest + US_MAX_LENGTH) as usize;
    let units: Vec<u16> = joined.encode_utf16().collect();
    if units.len() * 2 > dest_max {
        return STATUS_BUFFER_TOO_SMALL;
    }
    let buf = g_rd_u64(dest + US_BUFFER);
    for (i, u) in units.iter().enumerate() {
        g_wr_u16(buf + (i as u64) * 2, *u);
    }
    g_wr_u16(dest + US_LENGTH, (units.len() * 2) as u16);
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_RtlUpcaseUnicodeString(
    dest: u64,
    src: u64,
    _allocate: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if dest == 0 || src == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let s = g_rd_unicode_string(src).unwrap_or_default();
    let up: String = s.to_uppercase();
    let units: Vec<u16> = up.encode_utf16().collect();
    let buf = g_rd_u64(dest + US_BUFFER);
    let max = g_rd_u16(dest + US_MAX_LENGTH) as usize;
    if units.len() * 2 > max {
        return STATUS_BUFFER_TOO_SMALL;
    }
    for (i, u) in units.iter().enumerate() {
        g_wr_u16(buf + (i as u64) * 2, *u);
    }
    g_wr_u16(dest + US_LENGTH, (units.len() * 2) as u16);
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_RtlFreeUnicodeString(
    s: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    // Only frees strings RtlAnsiStringToUnicodeString allocated (pool).
    // Buffer was pool_alloc'd; free it and clear the struct.
    if s != 0 {
        let buf = g_rd_u64(s + US_BUFFER);
        if buf != 0 {
            pool_free(buf);
        }
        g_wr_u16(s + US_LENGTH, 0);
        g_wr_u16(s + US_MAX_LENGTH, 0);
        g_wr_u64(s + US_BUFFER, 0);
    }
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_RtlAnsiStringToUnicodeString(
    dest: u64,
    src: u64,
    allocate: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if dest == 0 || src == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let s = g_rd_cstr(g_rd_u64(src + US_BUFFER));
    let units: Vec<u16> = s.encode_utf16().collect();
    if allocate != 0 {
        let buf = pool_alloc((units.len() * 2).max(2) as usize);
        if buf == 0 {
            return STATUS_NO_MEMORY;
        }
        for (i, u) in units.iter().enumerate() {
            g_wr_u16(buf + (i as u64) * 2, *u);
        }
        g_wr_u16(dest + US_LENGTH, (units.len() * 2) as u16);
        g_wr_u16(dest + US_MAX_LENGTH, (units.len() * 2) as u16);
        g_wr_u64(dest + US_BUFFER, buf);
    } else {
        let buf = g_rd_u64(dest + US_BUFFER);
        let max = g_rd_u16(dest + US_MAX_LENGTH) as usize;
        if units.len() * 2 > max {
            return STATUS_BUFFER_TOO_SMALL;
        }
        for (i, u) in units.iter().enumerate() {
            g_wr_u16(buf + (i as u64) * 2, *u);
        }
        g_wr_u16(dest + US_LENGTH, (units.len() * 2) as u16);
    }
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_RtlUnicodeStringToAnsiString(
    dest: u64,
    src: u64,
    allocate: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if dest == 0 || src == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let s = g_rd_unicode_string(src).unwrap_or_default();
    let bytes = s.as_bytes();
    if allocate != 0 {
        let buf = pool_alloc(bytes.len().max(1));
        if buf == 0 {
            return STATUS_NO_MEMORY;
        }
        g_wr_bytes(buf, bytes);
        g_wr_u8(buf + bytes.len() as u64, 0);
        g_wr_u16(dest + US_LENGTH, bytes.len() as u16);
        g_wr_u16(dest + US_MAX_LENGTH, bytes.len() as u16);
        g_wr_u64(dest + US_BUFFER, buf);
    } else {
        let buf = g_rd_u64(dest + US_BUFFER);
        let max = g_rd_u16(dest + US_MAX_LENGTH) as usize;
        if bytes.len() > max {
            return STATUS_BUFFER_TOO_SMALL;
        }
        g_wr_bytes(buf, bytes);
        g_wr_u16(dest + US_LENGTH, bytes.len() as u16);
    }
    STATUS_SUCCESS
}

// ---------------------------------------------------------------------------
// Ke* — events, mutants, semaphores, spinlocks, IRQL, timers, DPCs, time

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeInitializeEvent(
    event: u64,
    ty: u64,
    state: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if event == 0 {
        return 0;
    }
    init_dispatcher_header(
        event,
        ty as u8,
        KEVENT_SIZE as u8,
        state as i32,
    );
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeSetEvent(
    event: u64,
    _increment: u64,
    _wait: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if event == 0 {
        return 0;
    }
    let was = is_signaled(event);
    set_signaled(event, true);
    was as u64
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeResetEvent(
    event: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if event == 0 {
        return 0;
    }
    let was = is_signaled(event);
    set_signaled(event, false);
    was as u64
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeClearEvent(
    event: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if event == 0 {
        return 0;
    }
    set_signaled(event, false);
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeWaitForSingleObject(
    object: u64,
    _wait_reason: u64,
    _wait_mode: u64,
    _alertable: u64,
    timeout: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if object == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let t = if timeout == 0 {
        None
    } else {
        Some(g_rd_u64(timeout) as i64)
    };
    wait_object(object, t)
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeInitializeMutex(
    mutex: u64,
    _level: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if mutex == 0 {
        return 0;
    }
    init_dispatcher_header(mutex, OBJ_TYPE_MUTANT, KMUTANT_SIZE as u8, 1);
    g_wr_u64(mutex + 24, mutex + 24); // MutantListEntry Flink
    g_wr_u64(mutex + 32, mutex + 24); // MutantListEntry Blink
    g_wr_u64(mutex + KMUTANT_OWNER_THREAD, 0);
    g_wr_u8(mutex + 48, 0); // Abandoned
    g_wr_u8(mutex + 49, 0); // ApcDisable
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeReleaseMutex(
    mutex: u64,
    _wait: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if mutex == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    g_wr_u64(mutex + KMUTANT_OWNER_THREAD, 0);
    set_signaled(mutex, true);
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeInitializeSemaphore(
    sem: u64,
    count: u64,
    limit: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if sem == 0 {
        return 0;
    }
    init_dispatcher_header(sem, OBJ_TYPE_SEMAPHORE, KSEMAPHORE_SIZE as u8, count as i32);
    g_wr_u32(sem + KSEMAPHORE_LIMIT, limit as u32);
    g_wr_u32(sem + KSEMAPHORE_COUNT, count as u32);
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeReleaseSemaphore(
    sem: u64,
    _increment: u64,
    adjustment: u64,
    wait: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if sem == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let count = g_rd_i32(sem + KSEMAPHORE_COUNT);
    let limit = g_rd_i32(sem + KSEMAPHORE_LIMIT);
    let new = (count + adjustment as i32).min(limit);
    g_wr_u32(sem + KSEMAPHORE_COUNT, new as u32);
    g_wr_u32(sem + DH_SIGNAL_STATE, new as u32);
    let _ = wait;
    if new > 0 {
        notify_object(sem);
    }
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeInitializeSpinLock(
    lock: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    g_wr_u64(lock, 0);
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeAcquireSpinLock(
    lock: u64,
    old_irql: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if old_irql != 0 {
        g_wr_u8(old_irql, get_irql());
    }
    acquire_spinlock(lock);
    set_irql(2);
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeReleaseSpinLock(
    lock: u64,
    new_irql: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    release_spinlock(lock);
    set_irql(new_irql as u8);
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeAcquireSpinLockRaiseToDpc(
    lock: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    acquire_spinlock(lock);
    set_irql(2);
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeRaiseIrql(
    new_irql: u64,
    old_irql: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if old_irql != 0 {
        g_wr_u8(old_irql, get_irql());
    }
    set_irql(new_irql as u8);
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeLowerIrql(
    new_irql: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    set_irql(new_irql as u8);
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeGetCurrentIrql(
    _a1: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    get_irql() as u64
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeInitializeDpc(
    dpc: u64,
    routine: u64,
    context: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if dpc == 0 {
        return 0;
    }
    g_wr_u8(dpc, OBJ_TYPE_DPC);
    g_wr_u8(dpc + 1, 1); // Importance: Medium
    g_wr_u16(dpc + 2, 0); // Number
    g_wr_u64(dpc + 8, dpc + 8); // DpcListEntry Flink
    g_wr_u64(dpc + 16, dpc + 8); // DpcListEntry Blink
    g_wr_u64(dpc + KDPC_DEFERRED_ROUTINE, routine);
    g_wr_u64(dpc + KDPC_DEFERRED_CONTEXT, context);
    g_wr_u64(dpc + KDPC_SYSTEM_ARG1, 0);
    g_wr_u64(dpc + KDPC_SYSTEM_ARG2, 0);
    g_wr_u64(dpc + 56, 0); // DpcData
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeInsertQueueDpc(
    dpc: u64,
    arg1: u64,
    arg2: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if dpc == 0 {
        return 0;
    }
    let routine = g_rd_u64(dpc + KDPC_DEFERRED_ROUTINE);
    let context = g_rd_u64(dpc + KDPC_DEFERRED_CONTEXT);
    if routine == 0 {
        return 0;
    }
    g_wr_u64(dpc + KDPC_SYSTEM_ARG1, arg1);
    g_wr_u64(dpc + KDPC_SYSTEM_ARG2, arg2);
    queue_guest_dpc(GuestDpc {
        dpc_addr: dpc,
        routine,
        context,
        arg1,
        arg2,
    });
    1 // TRUE: queued
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeRemoveQueueDpc(
    _dpc: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    // The queue is drained by the worker; removal of a not-yet-run DPC
    // is a no-op here (returns FALSE = not removed).
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeDelayExecutionThread(
    _wait_mode: u64,
    _alertable: u64,
    interval: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if interval != 0 {
        let t = g_rd_u64(interval) as i64;
        if t < 0 {
            std::thread::sleep(Duration::from_nanos((-t as u64) * 100));
        }
    }
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeStallExecutionProcessor(
    microseconds: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    std::thread::sleep(Duration::from_micros(microseconds));
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeQueryPerformanceCounter(
    freq_out: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if freq_out != 0 {
        g_wr_u64(freq_out, 10_000_000);
    }
    let ns = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    ns / 100 // 10 MHz ticks
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeQueryTickCount(
    count_out: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    if count_out != 0 {
        g_wr_u64(count_out, ms);
    }
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_KeBugCheckEx(
    code: u64,
    p1: u64,
    p2: u64,
    p3: u64,
    p4: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    eprintln!(
        "[ntshim] *** BUGCHECK {:#x} p1={:#x} p2={:#x} p3={:#x} p4={:#x}",
        code, p1, p2, p3, p4
    );
    record_bugcheck(code, p1, p2, p3, p4);
    std::process::abort();
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_DbgPrintEx(
    _component: u64,
    _level: u64,
    format: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    let f = g_rd_cstr(format);
    if !f.is_empty() {
        eprintln!("[dxgkrnl] {}", f);
    }
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_DbgPrint(
    format: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    let f = g_rd_cstr(format);
    if !f.is_empty() {
        eprintln!("[dxgkrnl] {}", f);
    }
    STATUS_SUCCESS
}

// ---------------------------------------------------------------------------
// Zw* — thin wrappers over the dispatcher (same NtArgs, fake RSP stack)

/// Build NtArgs for a Zw call: a1..a4 in registers, a5..a8 (and zeros
/// for a9..a11) on a fake guest stack the dispatcher reads via stack_arg.
fn zw_args(a1: u64, a2: u64, a3: u64, a4: u64, stack: &[u64]) -> NtArgs {
    let rsp = guest_alloc(8 * 12);
    for (i, v) in stack.iter().enumerate() {
        g_wr_u64(rsp + 40 + (i as u64) * 8, *v);
    }
    NtArgs {
        arg1: a1,
        arg2: a2,
        arg3: a3,
        arg4: a4,
        rsp,
    }
}

macro_rules! zw {
    ($name:ident, $ssn:expr, $a1:ident, $a2:ident, $a3:ident, $a4:ident, $a5:ident, $a6:ident, $a7:ident, $a8:ident, [$($s:expr),*]) => {
        #[allow(non_snake_case)]
        pub extern "win64" fn $name(
            $a1: u64,
            $a2: u64,
            $a3: u64,
            $a4: u64,
            $a5: u64,
            $a6: u64,
            $a7: u64,
            $a8: u64,
        ) -> u64 {
            let args = zw_args($a1, $a2, $a3, $a4, &[$($s),*]);
            dispatch($ssn, args)
        }
    };
}

// NT syscall numbers (Win10 22H2, from sud.rs NT_* constants).
const SSN_CLOSE: u64 = 0x0F;
const SSN_CREATE_FILE: u64 = 0x55;
const SSN_CREATE_KEY: u64 = 0x1D;
const SSN_OPEN_KEY: u64 = 0x12;
const SSN_QUERY_VALUE_KEY: u64 = 0x17;
const SSN_SET_VALUE_KEY: u64 = 0x60;
const SSN_DELETE_VALUE_KEY: u64 = 0xD7;
const SSN_ENUMERATE_VALUE_KEY: u64 = 0x13;
const SSN_ENUMERATE_KEY: u64 = 0x32;
const SSN_QUERY_KEY: u64 = 0x16;
const SSN_QUERY_INFORMATION_FILE: u64 = 0x11;
const SSN_QUERY_SYSTEM_INFORMATION: u64 = 0x36;
const SSN_ALLOCATE_VIRTUAL_MEMORY: u64 = 0x18;
const SSN_FREE_VIRTUAL_MEMORY: u64 = 0x1e;
const SSN_QUERY_INFORMATION_PROCESS: u64 = 0x19;

zw!(shim_ZwClose, SSN_CLOSE, a1, _a2, _a3, _a4, _a5, _a6, _a7, _a8, []);
zw!(shim_ZwCreateKey, SSN_CREATE_KEY, a1, a2, a3, a4, a5, a6, a7, _a8, [a5, a6, a7]);
zw!(shim_ZwOpenKey, SSN_OPEN_KEY, a1, a2, a3, _a4, _a5, _a6, _a7, _a8, []);
zw!(shim_ZwQueryValueKey, SSN_QUERY_VALUE_KEY, a1, a2, a3, a4, a5, a6, _a7, _a8, [a5, a6]);
zw!(shim_ZwSetValueKey, SSN_SET_VALUE_KEY, a1, a2, a3, a4, a5, a6, _a7, _a8, [a5, a6]);
zw!(shim_ZwDeleteValueKey, SSN_DELETE_VALUE_KEY, a1, a2, _a3, _a4, _a5, _a6, _a7, _a8, []);
zw!(shim_ZwEnumerateValueKey, SSN_ENUMERATE_VALUE_KEY, a1, a2, a3, a4, a5, a6, _a7, _a8, [a5, a6]);
zw!(shim_ZwEnumerateKey, SSN_ENUMERATE_KEY, a1, a2, a3, a4, a5, a6, _a7, _a8, [a5, a6]);
zw!(shim_ZwQueryKey, SSN_QUERY_KEY, a1, a2, a3, a4, a5, _a6, _a7, _a8, [a5]);
zw!(shim_ZwQueryInformationFile, SSN_QUERY_INFORMATION_FILE, a1, a2, a3, a4, a5, _a6, _a7, _a8, [a5]);
zw!(shim_ZwQuerySystemInformation, SSN_QUERY_SYSTEM_INFORMATION, a1, a2, a3, a4, _a5, _a6, _a7, _a8, []);
zw!(shim_ZwAllocateVirtualMemory, SSN_ALLOCATE_VIRTUAL_MEMORY, a1, a2, a3, a4, a5, a6, _a7, _a8, [a5, a6]);
zw!(shim_ZwFreeVirtualMemory, SSN_FREE_VIRTUAL_MEMORY, a1, a2, a3, a4, _a5, _a6, _a7, _a8, []);
zw!(shim_ZwQueryInformationProcess, SSN_QUERY_INFORMATION_PROCESS, a1, a2, a3, a4, a5, _a6, _a7, _a8, [a5]);

/// ZwCreateFile (11 args; a9..a11 default to 0 — CreateOptions=0,
/// EaBuffer=NULL, EaLength=0 — which nt_create_file handles).
#[allow(non_snake_case)]
pub extern "win64" fn shim_ZwCreateFile(
    a1: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
    a6: u64,
    a7: u64,
    a8: u64,
) -> u64 {
    let args = zw_args(a1, a2, a3, a4, &[a5, a6, a7, a8, 0, 0, 0]);
    dispatch(SSN_CREATE_FILE, args)
}

/// ZwOpenFile (6 args).
#[allow(non_snake_case)]
pub extern "win64" fn shim_ZwOpenFile(
    a1: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    // NtCreateFile with CreateDisposition=FILE_OPEN (1) and no creation.
    // The dispatcher's nt_create_file opens by path; FILE_OPEN vs
    // FILE_OPEN_IF only matters for creation, and O_CREAT on an existing
    // file is a no-op, so route it through NtCreateFile directly.
    let args = zw_args(a1, a2, a3, a4, &[0, 0, a5, 1, 0, 0, 0]);
    dispatch(SSN_CREATE_FILE, args)
}

// ---------------------------------------------------------------------------
// Ob* — object manager by handle / pointer

/// Resolve an ob handle to its Arc. Returns None if the handle is bad.
fn resolve_handle(h: u64) -> Option<Arc<Object>> {
    crate::ob::resolve_handle_global(h)
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_ObReferenceObjectByHandle(
    handle: u64,
    _desired_access: u64,
    object_type: u64,
    _access_mode: u64,
    _context: u64,
    object_out: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    let obj = match resolve_handle(handle) {
        Some(o) => o,
        None => return STATUS_INVALID_PARAMETER,
    };
    if object_type != 0 {
        // Type check against the dummy object-type address.
        let want = crate::ntshim::data_type_name(object_type);
        let got = obj.ty.type_name();
        if let Some(w) = want {
            // Map the dummy name to the ob type name.
            let ok = match w {
                "Event" => obj.ty == ObjectType::Event,
                "Semaphore" => obj.ty == ObjectType::Semaphore,
                "Device" => obj.ty == ObjectType::Device,
                "File" => obj.ty == ObjectType::File,
                "Section" => obj.ty == ObjectType::Section,
                "Process" => obj.ty == ObjectType::Process,
                _ => true, // unknown dummy type: don't fail the init path
            };
            if !ok {
                eprintln!(
                    "[ntshim] ObReferenceObjectByHandle type mismatch: want {} got {}",
                    w, got
                );
                return STATUS_OBJECT_TYPE_MISMATCH;
            }
        }
    }
    // For a Device object the "body" is the guest DEVICE_OBJECT.
    let body = if obj.ty == ObjectType::Device {
        crate::io::guest_device_object(&obj)
    } else {
        Arc::as_ptr(&obj) as u64
    };
    if object_out != 0 {
        g_wr_u64(object_out, body);
    }
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_ObReferenceObjectByPointer(
    _object: u64,
    _desired_access: u64,
    _object_type: u64,
    _access_mode: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_ObDereferenceObject(
    _object: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_ObfReferenceObject(
    _object: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_ObfDereferenceObject(
    _object: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    0
}

// ---------------------------------------------------------------------------
// Ps* — process / thread

static NEXT_TID: OnceLock<std::sync::atomic::AtomicU64> = OnceLock::new();

fn next_tid() -> u64 {
    NEXT_TID
        .get_or_init(|| std::sync::atomic::AtomicU64::new(0x100))
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

thread_local! {
    static MY_TID: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub fn my_tid() -> u64 {
    MY_TID.with(|c| {
        let mut v = c.get();
        if v == 0 {
            v = next_tid();
            c.set(v);
        }
        v
    })
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_PsGetCurrentProcess(
    _a1: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    fake_eprocess()
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_PsGetCurrentThread(
    _a1: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    current_kthread()
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_PsGetCurrentProcessId(
    _a1: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    4 // System process
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_PsGetCurrentThreadId(
    _a1: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    my_tid()
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_PsGetProcessId(
    _process: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    4
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_PsGetThreadId(
    thread: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if thread == current_kthread() {
        my_tid()
    } else {
        0
    }
}

/// PsCreateSystemThread: spawn a host thread that runs the guest
/// StartRoutine via call_win64_6. Returns an ob Thread handle.
#[allow(non_snake_case)]
pub extern "win64" fn shim_PsCreateSystemThread(
    thread_handle_out: u64,
    _desired_access: u64,
    _object_attributes: u64,
    _process_handle: u64,
    client_id_out: u64,
    start_routine: u64,
    start_context: u64,
    _a8: u64,
) -> u64 {
    if start_routine == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let tid = next_tid();
    // Create the ob Thread object for the handle.
    let handle = {
        let mut mgr = manager().lock().unwrap();
        match mgr.create_object(ObjectType::Thread, None, ObjectData::None) {
            Ok((h, _)) => h,
            Err(s) => return s,
        }
    };
    let tid_for_thread = tid;
    std::thread::spawn(move || {
        MY_TID.with(|c| c.set(tid_for_thread));
        set_irql(0);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            crate::dllmain::call_win64_6(start_routine, start_context, 0, 0, 0, 0, 0);
        }));
        // Thread ended (returned or PsTerminateSystemThread panicked).
    });
    if thread_handle_out != 0 {
        g_wr_u64(thread_handle_out, handle);
    }
    if client_id_out != 0 {
        g_wr_u64(client_id_out, 4); // UniqueProcess = System
        g_wr_u64(client_id_out + 8, tid); // UniqueThread
    }
    STATUS_SUCCESS
}

/// PsTerminateSystemThread: unwind the current host thread (caught at
/// the PsCreateSystemThread closure's catch_unwind).
#[allow(non_snake_case)]
pub extern "win64" fn shim_PsTerminateSystemThread(
    exit_status: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    eprintln!("[ntshim] PsTerminateSystemThread exit={:#x}", exit_status);
    std::panic::panic_any("PsTerminateSystemThread");
}

// ---------------------------------------------------------------------------
// Se* / Hal*

#[allow(non_snake_case)]
pub extern "win64" fn shim_SeSinglePrivilegeCheck(
    _privilege: u64,
    _mode: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    1 // TRUE
}

static PCI_CONFIG: OnceLock<Mutex<[u8; 256]>> = OnceLock::new();

fn pci_config() -> &'static Mutex<[u8; 256]> {
    PCI_CONFIG.get_or_init(|| {
        let mut c = [0u8; 256];
        // Vendor 0x10DE (NVIDIA), Device 0x1C03 (GTX 1060 3GB)
        c[0..2].copy_from_slice(&0x10DEu16.to_le_bytes());
        c[2..4].copy_from_slice(&0x1C03u16.to_le_bytes());
        c[4..6].copy_from_slice(&0x0007u16.to_le_bytes()); // Command
        c[6..8].copy_from_slice(&0x0010u16.to_le_bytes()); // Status
        c[8] = 0xA1; // Revision
        c[9] = 0x00; // ProgIf
        c[10] = 0x00; // Subclass
        c[11] = 0x03; // Class: VGA
        c[12] = 0x00; // CacheLineSize
        c[13] = 0x00; // LatencyTimer
        c[14] = 0x00; // HeaderType
        // BAR0: MMIO 0xF0000000 (32-bit, 16MB)
        c[16..20].copy_from_slice(&0xF000_0000u32.to_le_bytes());
        // BAR1: framebuffer 0xE0000000 (64-bit, low)
        c[20..24].copy_from_slice(&0xE000_0000u32.to_le_bytes());
        // BAR2: framebuffer high dword
        c[24..28].copy_from_slice(&0x0000_0000u32.to_le_bytes());
        // Subsystem vendor/device
        c[44..46].copy_from_slice(&0x10DEu16.to_le_bytes());
        c[46..48].copy_from_slice(&0x0000u16.to_le_bytes());
        // Capabilities pointer
        c[52] = 0x60;
        // Interrupt line 11, pin 1
        c[60] = 11;
        c[61] = 1;
        Mutex::new(c)
    })
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_HalGetBusDataByOffset(
    _bus_data_type: u64,
    _bus_number: u64,
    _slot_number: u64,
    buffer: u64,
    offset: u64,
    length: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    let cfg = pci_config().lock().unwrap();
    let off = offset as usize;
    let len = length as usize;
    if buffer == 0 || off >= 256 {
        return 0;
    }
    let n = len.min(256 - off);
    let data = cfg[off..off + n].to_vec();
    drop(cfg);
    g_wr_bytes(buffer, &data);
    n as u64
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_HalSetBusDataByOffset(
    _bus_data_type: u64,
    _bus_number: u64,
    _slot_number: u64,
    buffer: u64,
    offset: u64,
    length: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    let mut cfg = pci_config().lock().unwrap();
    let off = offset as usize;
    let len = length as usize;
    if buffer == 0 || off >= 256 {
        return 0;
    }
    let n = len.min(256 - off);
    let data = g_rd_bytes(buffer, n);
    cfg[off..off + n].copy_from_slice(&data);
    n as u64
}

// ---------------------------------------------------------------------------
// Etw* / PoFx*

#[allow(non_snake_case)]
pub extern "win64" fn shim_EtwRegister(
    _provider_id: u64,
    _enable_callback: u64,
    _context: u64,
    reg_handle_out: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if reg_handle_out != 0 {
        g_wr_u64(reg_handle_out, 1);
    }
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_EtwUnregister(
    _handle: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_EtwWrite(
    _handle: u64,
    _descriptor: u64,
    _count: u64,
    _data: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_PoFxRegisterDevice(
    _device_object: u64,
    _po_fx_device: u64,
    _context: u64,
    _callbacks: u64,
    handle_out: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if handle_out != 0 {
        g_wr_u64(handle_out, 1);
    }
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_PoFxUnregisterDevice(
    _handle: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    STATUS_SUCCESS
}

// ---------------------------------------------------------------------------
// Io* — device objects, IRPs, interrupts, driver extensions
//
// The genuine DriverEntry installs its MajorFunction table into the guest
// DRIVER_OBJECT; the Rust IoManager device for the same driver carries
// the guest addresses (set_guest_device), and io.rs call_driver bridges
// Rust IRPs to the genuine dispatch via call_guest_dispatch (below).

/// Core IRP builder (9-arg Rust version; the Win64 shim wrapper below
/// drops the IoStatusBlock, which only the miniport's Rust caller needs).
pub fn build_ioctl_irp(
    code: u64,
    _device_object: u64,
    input: u64,
    input_len: u64,
    output: u64,
    output_len: u64,
    internal: u64,
    event: u64,
    iosb: u64,
) -> u64 {
    let method = (code & 3) as u32;
    let irp = guest_alloc(IRP_SIZE + IO_STACK_LOCATION_SIZE);
    g_wr_u16(irp, 6); // Type = IRP
    g_wr_u16(irp + 2, (IRP_SIZE + IO_STACK_LOCATION_SIZE) as u16);
    g_wr_u64(irp + IRP_MDL_ADDRESS, 0);
    g_wr_u32(irp + IRP_FLAGS, 0);
    // AssociatedIrp.SystemBuffer for METHOD_BUFFERED.
    if method == METHOD_BUFFERED {
        let n = input_len.max(output_len) as usize;
        let sysbuf = if n > 0 { guest_alloc(n) } else { 0 };
        if input != 0 && input_len > 0 {
            let data = g_rd_bytes(input, input_len as usize);
            g_wr_bytes(sysbuf, &data);
        }
        g_wr_u64(irp + IRP_ASSOCIATED_IRP, sysbuf);
    } else {
        g_wr_u64(irp + IRP_ASSOCIATED_IRP, 0);
    }
    g_wr_u64(irp + IRP_IO_STATUS, STATUS_PENDING);
    g_wr_u64(irp + IRP_IO_STATUS + 8, 0);
    g_wr_u8(irp + 64, 1); // RequestorMode = KernelMode
    g_wr_u8(irp + 65, 0); // PendingReturned
    g_wr_u8(irp + IRP_STACK_COUNT, 1);
    g_wr_u8(irp + IRP_CURRENT_LOCATION, 1);
    g_wr_u8(irp + 68, 0); // Cancel
    g_wr_u64(irp + IRP_USER_IOSB, iosb);
    g_wr_u64(irp + IRP_USER_EVENT, event);
    g_wr_u64(irp + IRP_CANCEL_ROUTINE, 0);
    g_wr_u64(irp + IRP_USER_BUFFER, if method == METHOD_NEITHER { output } else { 0 });
    let sl = irp + IRP_SIZE as u64;
    g_wr_u64(irp + IRP_TAIL_CURRENT_STACK_LOCATION, sl);
    g_wr_u64(irp + IRP_TAIL_ORIGINAL_FILE_OBJECT, 0);
    // Stack location.
    g_wr_u8(sl + SL_MAJOR, if internal != 0 {
        IRP_MJ_INTERNAL_DEVICE_CONTROL
    } else {
        IRP_MJ_DEVICE_CONTROL
    });
    g_wr_u8(sl + SL_MINOR, 0);
    g_wr_u8(sl + SL_PARAMETERS - 2, 0); // Flags
    g_wr_u8(sl + SL_PARAMETERS - 1, 0); // Control
    g_wr_u32(sl + SL_DIOC_OUTPUT_LEN, output_len as u32);
    g_wr_u32(sl + SL_DIOC_INPUT_LEN, input_len as u32);
    g_wr_u32(sl + SL_DIOC_CODE, code as u32);
    g_wr_u64(
        sl + SL_DIOC_TYPE3_INPUT,
        if method == METHOD_NEITHER { input } else { 0 },
    );
    g_wr_u64(sl + SL_DEVICE_OBJECT, 0); // set by IoCallDriver
    g_wr_u64(sl + SL_FILE_OBJECT, 0);
    g_wr_u64(sl + SL_COMPLETION_ROUTINE, 0);
    g_wr_u64(sl + SL_CONTEXT, 0);
    irp
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoBuildDeviceIoControlRequest(
    code: u64,
    device_object: u64,
    input: u64,
    input_len: u64,
    output: u64,
    output_len: u64,
    internal: u64,
    event: u64,
) -> u64 {
    // 9th arg (IoStatusBlock) is beyond the 8-arg shim signature; the
    // genuine caller loses its IoStatusBlock (it still gets the event).
    // The Rust miniport calls build_ioctl_irp directly with all 9 args.
    eprintln!("[ntshim] IoBuildDeviceIoControlRequest from genuine code: IoStatusBlock dropped");
    build_ioctl_irp(code, device_object, input, input_len, output, output_len, internal, event, 0)
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoAllocateIrp(
    stack_size: u64,
    _charge_quota: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    let n = (stack_size as usize).max(1);
    let irp = guest_alloc(IRP_SIZE + n * IO_STACK_LOCATION_SIZE);
    g_wr_u16(irp, 6);
    g_wr_u16(irp + 2, (IRP_SIZE + n * IO_STACK_LOCATION_SIZE) as u16);
    g_wr_u64(irp + IRP_IO_STATUS, STATUS_SUCCESS);
    g_wr_u64(irp + IRP_IO_STATUS + 8, 0);
    g_wr_u8(irp + IRP_STACK_COUNT, n as u8);
    g_wr_u8(irp + IRP_CURRENT_LOCATION, n as u8);
    g_wr_u64(
        irp + IRP_TAIL_CURRENT_STACK_LOCATION,
        irp + IRP_SIZE as u64 + ((n - 1) * IO_STACK_LOCATION_SIZE) as u64,
    );
    irp
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoFreeIrp(
    _irp: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    0 // arena is never freed
}

/// Run the completion routines from the current stack location upward,
/// signal the UserEvent, copy IoStatus to the UserIosb.
pub fn complete_guest_irp(irp: u64) {
    if irp == 0 {
        return;
    }
    let stack_count = g_rd_u8(irp + IRP_STACK_COUNT) as u64;
    let mut loc = g_rd_u64(irp + IRP_TAIL_CURRENT_STACK_LOCATION);
    let last = irp + IRP_SIZE as u64 + stack_count.saturating_sub(1) * IO_STACK_LOCATION_SIZE as u64;
    let mut guard = 0;
    while loc != 0 && loc <= last && guard < 64 {
        guard += 1;
        let routine = g_rd_u64(loc + SL_COMPLETION_ROUTINE);
        if routine != 0 {
            let dev = g_rd_u64(loc + SL_DEVICE_OBJECT);
            let ctx = g_rd_u64(loc + SL_CONTEXT);
            let cont = unsafe {
                crate::dllmain::call_win64_6(routine, dev, irp, ctx, 0, 0, 0)
            };
            if cont == 0 {
                break;
            }
        }
        loc += IO_STACK_LOCATION_SIZE as u64;
    }
    // Signal the event and fill the caller's IoStatusBlock.
    let event = g_rd_u64(irp + IRP_USER_EVENT);
    if event != 0 {
        set_signaled(event, true);
    }
    let iosb = g_rd_u64(irp + IRP_USER_IOSB);
    if iosb != 0 {
        g_wr_u64(iosb, g_rd_u64(irp + IRP_IO_STATUS));
        g_wr_u64(iosb + 8, g_rd_u64(irp + IRP_IO_STATUS + 8));
    }
    g_wr_u8(irp + 65, 1); // PendingReturned
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoCompleteRequest(
    irp: u64,
    _priority_boost: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    complete_guest_irp(irp);
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IofCallDriver(
    device_object: u64,
    irp: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if device_object == 0 || irp == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let cur = g_rd_u8(irp + IRP_CURRENT_LOCATION);
    if cur == 0 {
        g_wr_u64(irp + IRP_IO_STATUS, STATUS_INVALID_DEVICE_REQUEST);
        complete_guest_irp(irp);
        return STATUS_INVALID_DEVICE_REQUEST;
    }
    let new_loc = cur - 1;
    g_wr_u8(irp + IRP_CURRENT_LOCATION, new_loc);
    let sl = irp + IRP_SIZE as u64 + (new_loc as u64) * IO_STACK_LOCATION_SIZE as u64;
    g_wr_u64(irp + IRP_TAIL_CURRENT_STACK_LOCATION, sl);
    g_wr_u64(sl + SL_DEVICE_OBJECT, device_object);
    let major = g_rd_u8(sl + SL_MAJOR);
    let driver_object = g_rd_u64(device_object + DEV_DRIVER_OBJECT);
    if driver_object == 0 {
        g_wr_u64(irp + IRP_IO_STATUS, STATUS_INVALID_DEVICE_REQUEST);
        complete_guest_irp(irp);
        return STATUS_INVALID_DEVICE_REQUEST;
    }
    let dispatch = g_rd_u64(driver_object + DO_MAJOR_FUNCTION + (major as u64) * 8);
    if dispatch == 0 {
        g_wr_u64(irp + IRP_IO_STATUS, STATUS_INVALID_DEVICE_REQUEST);
        complete_guest_irp(irp);
        return STATUS_INVALID_DEVICE_REQUEST;
    }
    unsafe { crate::dllmain::call_win64_6(dispatch, device_object, irp, 0, 0, 0, 0) }
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoCallDriver(
    device_object: u64,
    irp: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    shim_IofCallDriver(device_object, irp, 0, 0, 0, 0, 0, 0)
}

/// Allocate and initialize a guest FILE_OBJECT for `device`.
fn new_guest_file_object(device: u64) -> u64 {
    let fo = guest_alloc(FILE_OBJECT_SIZE);
    g_wr_u16(fo, 5); // Type = FILE_OBJECT
    g_wr_u16(fo + 2, FILE_OBJECT_SIZE as u16);
    g_wr_u64(fo + FO_DEVICE_OBJECT, device);
    g_wr_u8(fo + 74, 1); // ReadAccess
    g_wr_u8(fo + 75, 1); // WriteAccess
    g_wr_u8(fo + 77, 1); // SharedRead
    g_wr_u8(fo + 78, 1); // SharedWrite
    init_dispatcher_header(fo + FO_LOCK, OBJ_TYPE_NOTIFICATION_EVENT, KEVENT_SIZE as u8, 1);
    init_dispatcher_header(fo + FO_EVENT, OBJ_TYPE_NOTIFICATION_EVENT, KEVENT_SIZE as u8, 1);
    fo
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoCreateDevice(
    driver_object: u64,
    device_extension_size: u64,
    device_name: u64,
    device_type: u64,
    device_characteristics: u64,
    _exclusive: u64,
    device_object_out: u64,
    _a8: u64,
) -> u64 {
    // L3FDO-TRACE (temporary): raw args as received.
    eprintln!("[l3fdo-trace] IoCreateDevice drv={:#x} extsize(rdx)={:#x} name(r8)={:#x} type(r9)={:#x} chars={:#x} out={:#x}",
        driver_object, device_extension_size, device_name, device_type, device_characteristics, device_object_out);
    if driver_object == 0 || device_object_out == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let dev_name = g_rd_unicode_string(device_name).unwrap_or_default();
    let driver_name = g_rd_unicode_string(driver_object + DO_DRIVER_NAME).unwrap_or_default();
    let dev_leaf = dev_name
        .trim_start_matches("\\Device\\")
        .trim_start_matches("\\device\\")
        .to_string();
    let drv_leaf = driver_name
        .trim_start_matches("\\Driver\\")
        .trim_start_matches("\\driver\\")
        .to_string();
    let mut mgr = manager().lock().unwrap();
    let mut io = IoManager::new();
    let (_h, obj) = match io.create_device(
        &mut mgr,
        if dev_leaf.is_empty() { None } else { Some(&dev_leaf) },
        if drv_leaf.is_empty() { "unknown" } else { &drv_leaf },
        device_type as u32,
        device_characteristics as u32,
    ) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let _ = mgr.close_handle(_h);
    // Guest DEVICE_OBJECT.
    let guest_dev = guest_alloc(DEVICE_OBJECT_SIZE);
    g_wr_u16(guest_dev, 3); // Type = DEVICE_OBJECT
    g_wr_u16(guest_dev + 2, DEVICE_OBJECT_SIZE as u16);
    g_wr_u64(guest_dev + DEV_DRIVER_OBJECT, driver_object);
    g_wr_u64(guest_dev + DEV_NEXT_DEVICE, g_rd_u64(driver_object + DO_DEVICE_OBJECT));
    g_wr_u64(guest_dev + DEV_DEVICE_EXTENSION, if device_extension_size > 0 {
        guest_alloc(device_extension_size as usize)
    } else {
        0
    });
    g_wr_u32(guest_dev + DEV_DEVICE_TYPE, device_type as u32);
    g_wr_u32(guest_dev + DEV_CHARACTERISTICS, device_characteristics as u32);
    g_wr_u8(guest_dev + DEV_STACK_SIZE, 1);
    g_wr_u64(driver_object + DO_DEVICE_OBJECT, guest_dev);
    register_guest_object(guest_dev, obj.clone());
    crate::io::set_guest_device(&obj, driver_object, guest_dev);
    g_wr_u64(device_object_out, guest_dev);
    eprintln!("[l3fdo-trace] IoCreateDevice -> SUCCESS guest_dev={:#x}", guest_dev);
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoAttachDeviceToDeviceStack(
    source_device: u64,
    target_device: u64,
) -> u64 {
    // L3FDO: minimal device-stack attach. The FDO sits on top of the PDO;
    // return the device the source was attached to (the stack top).
    // Must be non-NULL or DxgkpAddDevice takes the 0xC000000E error path.
    if source_device == 0 || target_device == 0 {
        return 0;
    }
    target_device
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoCreateDeviceSecure(
    driver_object: u64,
    device_extension_size: u64,
    device_name: u64,
    device_type: u64,
    device_characteristics: u64,
    _exclusive: u64,
    _sddl_string: u64,
    _device_class_guid: u64,
    device_object_out: u64,
) -> u64 {
    // IoCreateDeviceSecure(DriverObject, DeviceExtensionSize, DeviceName,
    // DeviceType, DeviceCharacteristics, Exclusive, DefaultSDDLString,
    // DeviceClassGuid, DeviceObject). The SDDL and class GUID are ignored:
    // this emulator does not enforce ACLs; the device object is what
    // matters. dxgkrnl resolves this routine via MmGetSystemRoutineAddress;
    // when that returned 0 it fell back to its own SDDL parser, whose
    // manual ACE walk returns STATUS_NONE_MAPPED.
    if driver_object == 0 || device_object_out == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let dev_name = g_rd_unicode_string(device_name).unwrap_or_default();
    let driver_name = g_rd_unicode_string(driver_object + DO_DRIVER_NAME).unwrap_or_default();
    let dev_leaf = dev_name
        .trim_start_matches("\\Device\\")
        .trim_start_matches("\\device\\")
        .to_string();
    let drv_leaf = driver_name
        .trim_start_matches("\\Driver\\")
        .trim_start_matches("\\driver\\")
        .to_string();
    let mut mgr = manager().lock().unwrap();
    let mut io = IoManager::new();
    let (_h, obj) = match io.create_device(
        &mut mgr,
        if dev_leaf.is_empty() { None } else { Some(&dev_leaf) },
        if drv_leaf.is_empty() { "unknown" } else { &drv_leaf },
        device_type as u32,
        device_characteristics as u32,
    ) {
        Ok(v) => v,
        Err(s) => return s,
    };
    // Keep the device in the directory until IoDeleteDevice: the
    // object manager removes a named object from its directory when
    // its last handle closes unless it is permanent.
    obj.permanent.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = mgr.close_handle(_h);
    // Guest DEVICE_OBJECT.
    let guest_dev = guest_alloc(DEVICE_OBJECT_SIZE);
    g_wr_u16(guest_dev, 3); // Type = DEVICE_OBJECT
    g_wr_u16(guest_dev + 2, DEVICE_OBJECT_SIZE as u16);
    g_wr_u64(guest_dev + DEV_DRIVER_OBJECT, driver_object);
    g_wr_u64(guest_dev + DEV_NEXT_DEVICE, g_rd_u64(driver_object + DO_DEVICE_OBJECT));
    g_wr_u64(guest_dev + DEV_DEVICE_EXTENSION, if device_extension_size > 0 {
        guest_alloc(device_extension_size as usize)
    } else {
        0
    });
    g_wr_u32(guest_dev + DEV_DEVICE_TYPE, device_type as u32);
    g_wr_u32(guest_dev + DEV_CHARACTERISTICS, device_characteristics as u32);
    g_wr_u8(guest_dev + DEV_STACK_SIZE, 1);
    g_wr_u64(driver_object + DO_DEVICE_OBJECT, guest_dev);
    register_guest_object(guest_dev, obj.clone());
    crate::io::set_guest_device(&obj, driver_object, guest_dev);
    g_wr_u64(device_object_out, guest_dev);
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_MmGetSystemRoutineAddress(
    system_routine_name: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    // MmGetSystemRoutineAddress(PUNICODE_STRING SystemRoutineName) -> PVOID.
    // Returns the host address of the shim for the named ntoskrnl routine,
    // or 0 if we have no shim for it.
    let name = match g_rd_unicode_string(system_routine_name) {
        Some(n) => n,
        None => return 0,
    };
    let addr = crate::ntshim_gen::lookup("ntoskrnl.exe", &name).unwrap_or(0);
    addr
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoDeleteDevice(
    device_object: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if device_object == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    if let Some(obj) = lookup_guest_object(device_object) {
        let mut mgr = manager().lock().unwrap();
        let mut io = IoManager::new();
        return io.delete_device(&mut mgr, &obj);
    }
    STATUS_OBJECT_NAME_NOT_FOUND
}

/// Ensure a directory exists in the object manager (permanent).
fn ensure_directory(path: &str) {
    let mut mgr = manager().lock().unwrap();
    if mgr.open_by_name(path).is_ok() {
        return;
    }
    if let Ok((h, obj)) = mgr.create_object(
        ObjectType::Directory,
        Some(path),
        ObjectData::Directory {
            children: HashMap::new(),
        },
    ) {
        use std::sync::atomic::Ordering;
        obj.permanent.store(true, Ordering::Relaxed);
        let _ = mgr.close_handle(h);
    }
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoCreateSymbolicLink(
    link_name: u64,
    device_name: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    let link = g_rd_unicode_string(link_name).unwrap_or_default();
    let target = g_rd_unicode_string(device_name).unwrap_or_default();
    if link.is_empty() || target.is_empty() {
        return STATUS_INVALID_PARAMETER;
    }
    // Parent directory must exist (\DosDevices or \??).
    if let Some(parent) = link.rfind('\\') {
        let dir = &link[..parent.max(1)];
        if !dir.is_empty() {
            ensure_directory(dir);
        }
    }
    let mut mgr = manager().lock().unwrap();
    match mgr.create_object(
        ObjectType::SymbolicLink,
        Some(&link),
        ObjectData::SymbolicLink { target: target.clone() },
    ) {
        Ok((h, obj)) => {
            use std::sync::atomic::Ordering;
            obj.permanent.store(true, Ordering::Relaxed);
            let _ = mgr.close_handle(h);
        }
        Err(STATUS_OBJECT_NAME_COLLISION) => {
            // Already exists: update the target on the link object.
            match mgr.open_by_name_no_follow(&link) {
                Ok((h, obj)) => {
                    if let ObjectData::SymbolicLink { target: t } =
                        &mut *obj.data.lock().unwrap()
                    {
                        *t = target.clone();
                    }
                    let _ = mgr.close_handle(h);
                }
                Err(s) => return s,
            }
        }
        Err(s) => return s,
    }
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoDeleteSymbolicLink(
    link_name: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    let link = g_rd_unicode_string(link_name).unwrap_or_default();
    let mut mgr = manager().lock().unwrap();
    // No-follow: delete the link itself, never its target.
    match mgr.open_by_name_no_follow(&link) {
        Ok((h, obj)) => {
            let _ = mgr.close_handle(h);
            mgr.delete_object(&obj);
            STATUS_SUCCESS
        }
        Err(s) => s,
    }
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoGetDeviceObjectPointer(
    object_name: u64,
    _desired_access: u64,
    file_object_out: u64,
    device_object_out: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    let mut name = g_rd_unicode_string(object_name).unwrap_or_default();
    if name.is_empty() {
        return STATUS_INVALID_PARAMETER;
    }
    if let Some(t) = resolve_symlink(&name) {
        name = t;
    }
    let mut mgr = manager().lock().unwrap();
    let (_h, obj) = match mgr.open_by_name(&name) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let _ = mgr.close_handle(_h);
    if obj.ty != ObjectType::Device {
        return STATUS_OBJECT_TYPE_MISMATCH;
    }
    let guest_dev = crate::io::guest_device_object(&obj);
    if guest_dev == 0 {
        return STATUS_OBJECT_NAME_NOT_FOUND;
    }
    let fo = new_guest_file_object(guest_dev);
    if file_object_out != 0 {
        g_wr_u64(file_object_out, fo);
    }
    if device_object_out != 0 {
        g_wr_u64(device_object_out, guest_dev);
    }
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoGetRelatedDeviceObject(
    file_object: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if file_object == 0 {
        return 0;
    }
    g_rd_u64(file_object + FO_DEVICE_OBJECT)
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoGetAttachedDevice(
    device_object: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    device_object // no attachment in the stub stack
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoGetAttachedDeviceReference(
    device_object: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    device_object
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoRequestDpc(
    device_object: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if device_object == 0 {
        return 0;
    }
    let dpc = device_object + 144; // DEVICE_OBJECT.Dpc
    let routine = g_rd_u64(dpc + KDPC_DEFERRED_ROUTINE);
    if routine == 0 {
        return 0;
    }
    let context = g_rd_u64(dpc + KDPC_DEFERRED_CONTEXT);
    queue_guest_dpc(GuestDpc {
        dpc_addr: dpc,
        routine,
        context,
        arg1: 0,
        arg2: 0,
    });
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoInitializeTimer(
    device_object: u64,
    timer_routine: u64,
    context: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if device_object == 0 {
        return 0;
    }
    // DEVICE_OBJECT.Timer -> guest IO_TIMER struct holding routine/context.
    let timer = guest_alloc(32);
    g_wr_u64(timer, timer_routine);
    g_wr_u64(timer + 8, context);
    g_wr_u64(device_object + 40, timer);
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoStartTimer(
    _device_object: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoStopTimer(
    _device_object: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    0
}

// Driver-object extensions: (DriverObject, ClientId) -> guest buffer.
static DRIVER_EXTENSIONS: OnceLock<Mutex<HashMap<(u64, u64), u64>>> = OnceLock::new();

fn driver_extensions() -> &'static Mutex<HashMap<(u64, u64), u64>> {
    DRIVER_EXTENSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoAllocateDriverObjectExtension(
    driver_object: u64,
    client_id: u64,
    size: u64,
    extension_out: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if driver_object == 0 || extension_out == 0 || size == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let ext = guest_alloc(size as usize);
    if ext == 0 {
        return STATUS_NO_MEMORY;
    }
    driver_extensions()
        .lock()
        .unwrap()
        .insert((driver_object, client_id), ext);
    g_wr_u64(extension_out, ext);
    STATUS_SUCCESS
}

// IoGetDriverObjectExtension — POINTER return, not NTSTATUS.
// Genuine dxgkrnl (all 3 call sites: 0x1c0188f09, 0x1c01a0959,
// 0x1c02c8c13) treats this as pointer-returning: it never sets r8 (the
// out-param) and uses rax as the extension pointer, NULL-checked then
// validated ('Dprt' at +0x10, 1 at +0x14). The WDK documents NTSTATUS,
// but dxgkrnl's actual contract is rax = extension or NULL. Returning
// NTSTATUS 0 (SUCCESS) made dxgkrnl see a NULL extension -> the error
// path dereferenced r13+0x540 -> SIGSEGV at 0x1c018aaca (r13 NULL).
// Return the pointer; still write *out when out != 0 for
// documented-style callers.
#[allow(non_snake_case)]
pub extern "win64" fn shim_IoGetDriverObjectExtension(
    driver_object: u64,
    client_id: u64,
    extension_out: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    let ext = driver_extensions()
        .lock()
        .unwrap()
        .get(&(driver_object, client_id))
        .copied();
    match ext {
        Some(e) => {
            if extension_out != 0 {
                g_wr_u64(extension_out, e);
            }
            // L3FDO-TRACE (temporary): extension fields AddDevice checks.
            eprintln!("[l3fdo-trace] GetDrvObjExt drv={:#x} ext={:#x} [ext+0x90]={:#x} [ext+0x268]={:#x}",
                driver_object, e, g_rd_u64(e + 0x90), g_rd_u64(e + 0x268));
            e
        }
        None => 0,
    }
}

// ---------------------------------------------------------------------------
// IoGetDeviceProperty — stub adapter identity (GTX 1060 3GB, PCI bus 1)

const DEVPROP_DEVICE_DESCRIPTION: u32 = 0;
const DEVPROP_HARDWARE_ID: u32 = 1;
const DEVPROP_COMPATIBLE_IDS: u32 = 2;
const DEVPROP_CLASS_NAME: u32 = 5;
const DEVPROP_CLASS_GUID: u32 = 6;
const DEVPROP_DRIVER_KEY_NAME: u32 = 7;
const DEVPROP_MANUFACTURER: u32 = 8;
const DEVPROP_FRIENDLY_NAME: u32 = 9;
const DEVPROP_LOCATION_INFORMATION: u32 = 10;
const DEVPROP_ENUMERATOR_NAME: u32 = 15;
const DEVPROP_ADDRESS: u32 = 16;
const DEVPROP_BUS_NUMBER: u32 = 14;
const DEVPROP_LEGACY_BUS_TYPE: u32 = 13;

fn devprop_string(prop: u32) -> Option<&'static str> {
    match prop {
        DEVPROP_DEVICE_DESCRIPTION => Some("NVIDIA GeForce GTX 1060 3GB"),
        DEVPROP_HARDWARE_ID => Some("PCI\\VEN_10DE&DEV_1C03&SUBSYS_00000000&REV_A1"),
        DEVPROP_COMPATIBLE_IDS => Some("PCI\\VEN_10DE&DEV_1C03&REV_A1"),
        DEVPROP_CLASS_NAME => Some("Display"),
        DEVPROP_CLASS_GUID => Some("{4d36e968-e325-11ce-bfc1-08002be10318}"),
        DEVPROP_DRIVER_KEY_NAME => Some("{4d36e968-e325-11ce-bfc1-08002be10318}\\0000"),
        DEVPROP_MANUFACTURER => Some("NVIDIA"),
        DEVPROP_FRIENDLY_NAME => Some("NVIDIA GeForce GTX 1060 3GB"),
        DEVPROP_LOCATION_INFORMATION => Some("PCI bus 1, device 0, function 0"),
        DEVPROP_ENUMERATOR_NAME => Some("PCI"),
        _ => None,
    }
}

fn devprop_u32(prop: u32) -> Option<u32> {
    match prop {
        DEVPROP_ADDRESS => Some(0),
        DEVPROP_BUS_NUMBER => Some(1),
        DEVPROP_LEGACY_BUS_TYPE => Some(5), // PCIBus
        _ => None,
    }
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoGetDeviceProperty(
    _physical_device_object: u64,
    property: u64,
    buffer_length: u64,
    device_information: u64,
    result_length_out: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    let prop = property as u32;
    if let Some(s) = devprop_string(prop) {
        let units: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
        let need = (units.len() * 2) as u64;
        if result_length_out != 0 {
            g_wr_u32(result_length_out, need as u32);
        }
        if buffer_length < need {
            return STATUS_BUFFER_TOO_SMALL;
        }
        if device_information == 0 {
            return STATUS_INVALID_PARAMETER;
        }
        for (i, u) in units.iter().enumerate() {
            g_wr_u16(device_information + (i as u64) * 2, *u);
        }
        return STATUS_SUCCESS;
    }
    if let Some(v) = devprop_u32(prop) {
        if result_length_out != 0 {
            g_wr_u32(result_length_out, 4);
        }
        if buffer_length < 4 {
            return STATUS_BUFFER_TOO_SMALL;
        }
        if device_information == 0 {
            return STATUS_INVALID_PARAMETER;
        }
        g_wr_u32(device_information, v);
        return STATUS_SUCCESS;
    }
    STATUS_INVALID_DEVICE_REQUEST
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoRegisterDeviceInterface(
    _physical_device_object: u64,
    _interface_class_guid: u64,
    _reference_string: u64,
    symbolic_link_name_out: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if symbolic_link_name_out == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let link = "\\??\\DISPLAY#VEN_10DE&DEV_1C03#0000#{1ca05180-a699-450a-9a0c-de4fbe3ddd89}";
    let us = guest_unicode_string(link);
    // Copy the UNICODE_STRING struct into the caller's out struct.
    g_wr_u16(symbolic_link_name_out + US_LENGTH, g_rd_u16(us + US_LENGTH));
    g_wr_u16(symbolic_link_name_out + US_MAX_LENGTH, g_rd_u16(us + US_MAX_LENGTH));
    g_wr_u64(symbolic_link_name_out + US_BUFFER, g_rd_u64(us + US_BUFFER));
    register_symlink(link, "\\Device\\Video0");
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoSetDeviceInterfaceState(
    _symbolic_link_name: u64,
    _enable: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoOpenDeviceRegistryKey(
    _device_object: u64,
    key_type: u64,
    _desired_access: u64,
    key_out: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if key_out == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let path = if key_type == 1 {
        // PLUGPLAY_REGKEY_DEVICE
        "\\Registry\\Machine\\SYSTEM\\CurrentControlSet\\Enum\\PCI\\VEN_10DE&DEV_1C03\\Device Parameters"
    } else {
        // PLUGPLAY_REGKEY_DRIVER
        "\\Registry\\Machine\\SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}\\0000"
    };
    let (status, handle, _disp) = crate::reg::create_key(path);
    if status != STATUS_SUCCESS {
        return status;
    }
    g_wr_u64(key_out, handle.unwrap_or(0));
    STATUS_SUCCESS
}

// ---------------------------------------------------------------------------
// IoConnectInterruptEx / IoDisconnectInterruptEx

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoConnectInterruptEx(
    parameters: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if parameters == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let version = g_rd_u32(parameters);
    // FullySpecified / LineBased share the layout; MessageBased puts the
    // message routine at the same offset (+24).
    let _pdo = g_rd_u64(parameters + 8);
    let interrupt_object_out = parameters + 16;
    let service_routine = g_rd_u64(parameters + 24);
    let service_context = g_rd_u64(parameters + 32);
    let vector = g_rd_u32(parameters + 48);
    if service_routine == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let int_obj = guest_alloc(256);
    g_wr_u64(interrupt_object_out, int_obj);
    register_interrupt(InterruptInfo {
        vector,
        isr: service_routine,
        isr_context: service_context,
        dpc_routine: 0, // the ISR calls IoRequestDpc for the device DPC
        dpc_context: 0,
        interrupt_object: int_obj,
    });
    let _ = version;
    STATUS_SUCCESS
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoDisconnectInterruptEx(
    parameters: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if parameters == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    // Best-effort: the test never disconnects; return success.
    STATUS_SUCCESS
}

// ---------------------------------------------------------------------------
// Mm* — memory management (host mmap as fake BAR / contiguous memory)

static CONTIG: OnceLock<Mutex<HashMap<u64, usize>>> = OnceLock::new();

fn contig() -> &'static Mutex<HashMap<u64, usize>> {
    CONTIG.get_or_init(|| Mutex::new(HashMap::new()))
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_MmMapIoSpaceEx(
    physical_address: u64,
    number_of_bytes: u64,
    _cache_type: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if number_of_bytes == 0 {
        return 0;
    }
    let va = crate::ntshim::host_mmap(number_of_bytes as usize);
    if va == 0 {
        return 0;
    }
    contig().lock().unwrap().insert(va, number_of_bytes as usize);
    // Record the fake PA for MmGetPhysicalAddress.
    crate::ntshim::bar_map_insert(va, physical_address);
    va
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_MmUnmapIoSpace(
    base_address: u64,
    number_of_bytes: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if base_address != 0 {
        crate::ntshim::host_munmap(base_address, number_of_bytes as usize);
        contig().lock().unwrap().remove(&base_address);
    }
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_MmAllocateContiguousMemorySpecifyCache(
    number_of_bytes: u64,
    _lowest: u64,
    _highest: u64,
    _boundary: u64,
    _cache_type: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if number_of_bytes == 0 {
        return 0;
    }
    let va = crate::ntshim::host_mmap(number_of_bytes as usize);
    if va != 0 {
        contig().lock().unwrap().insert(va, number_of_bytes as usize);
    }
    va
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_MmAllocateContiguousMemory(
    number_of_bytes: u64,
    _highest: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    shim_MmAllocateContiguousMemorySpecifyCache(number_of_bytes, 0, 0, 0, 0, 0, 0, 0)
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_MmFreeContiguousMemory(
    base_address: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if base_address != 0 {
        let size = contig().lock().unwrap().remove(&base_address).unwrap_or(0);
        if size > 0 {
            crate::ntshim::host_munmap(base_address, size);
        }
    }
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_MmGetPhysicalAddress(
    base_address: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    bar_fake_pa(base_address)
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_MmProbeAndLockPages(
    _mdl: u64,
    _access_mode: u64,
    _operation: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    STATUS_SUCCESS // memory is already resident in this process
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_MmUnlockPages(
    _mdl: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_MmMapLockedPagesSpecifyCache(
    mdl: u64,
    _access_mode: u64,
    _cache_type: u64,
    _base_address: u64,
    _bug_check: u64,
    _priority: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if mdl == 0 {
        return 0;
    }
    let mapped = g_rd_u64(mdl + MDL_MAPPED_SYSTEM_VA);
    if mapped != 0 {
        return mapped;
    }
    let start = g_rd_u64(mdl + MDL_START_VA);
    let off = g_rd_u32(mdl + MDL_BYTE_OFFSET) as u64;
    start + off
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_MmCreateMdl(
    mdl: u64,
    base: u64,
    length: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    let m = if mdl != 0 { mdl } else { guest_alloc(MDL_SIZE) };
    if m == 0 {
        return 0;
    }
    g_wr_u64(m + MDL_NEXT, 0);
    g_wr_u16(m + 8, MDL_SIZE as u16);
    g_wr_u16(m + 10, 0);
    g_wr_u64(m + 16, fake_eprocess()); // Process
    g_wr_u64(m + MDL_MAPPED_SYSTEM_VA, 0);
    g_wr_u64(m + MDL_START_VA, base & !0xFFF);
    g_wr_u32(m + MDL_BYTE_COUNT, length as u32);
    g_wr_u32(m + MDL_BYTE_OFFSET, (base & 0xFFF) as u32);
    m
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_MmGetSystemAddressForMdlSafe(
    mdl: u64,
    _priority: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    shim_MmMapLockedPagesSpecifyCache(mdl, 0, 0, 0, 0, 0, 0, 0)
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_MmSizeOfMdl(
    base: u64,
    length: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    let off = base & 0xFFF;
    let pages = (off + length + 0xFFF) / 0x1000;
    (MDL_SIZE as u64) + pages.saturating_sub(1) * 8
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_MmAllocateMdl(
    virtual_address: u64,
    length: u64,
    _secondary: u64,
    _charge_quota: u64,
    _irp: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    shim_MmCreateMdl(0, virtual_address, length, 0, 0, 0, 0, 0)
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_MmFreeMdl(
    _mdl: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    0
}

// ---------------------------------------------------------------------------
// CRT helpers + special ABI functions

#[allow(non_snake_case)]
pub extern "win64" fn shim_memcpy(
    dest: u64,
    src: u64,
    len: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    shim_RtlCopyMemory(dest, src, len, 0, 0, 0, 0, 0);
    dest
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_memmove(
    dest: u64,
    src: u64,
    len: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    shim_RtlMoveMemory(dest, src, len, 0, 0, 0, 0, 0);
    dest
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_memset(
    dest: u64,
    val: u64,
    len: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    shim_RtlFillMemory(dest, len, val, 0, 0, 0, 0, 0);
    dest
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_strncmp(
    s1: u64,
    s2: u64,
    n: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if s1 == 0 || s2 == 0 {
        return 0;
    }
    for i in 0..n {
        let a = g_rd_u8(s1 + i);
        let b = g_rd_u8(s2 + i);
        if a != b {
            return (a as i64 - b as i64) as u64;
        }
        if a == 0 {
            break;
        }
    }
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_wcslen(
    s: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if s == 0 {
        return 0;
    }
    let mut n = 0u64;
    loop {
        if g_rd_u16(s + n * 2) == 0 {
            break;
        }
        n += 1;
    }
    n
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_wcscmp(
    s1: u64,
    s2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    let a = g_rd_wstr(s1);
    let b = g_rd_wstr(s2);
    match a.cmp(&b) {
        std::cmp::Ordering::Less => (-1i64) as u64,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}

#[allow(non_snake_case)]
pub extern "win64" fn shim__wcsnicmp(
    s1: u64,
    s2: u64,
    n: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    // CRT _wcsnicmp: case-insensitive compare of at most n wide chars.
    // dxgkrnl's SDDL parser uses it to match ACE access mnemonics
    // (fn 0x1c02c5be8) and well-known-SID aliases (fn 0x1c02c5b14).
    // The stub always returned 0 (equal), so every token "matched" the
    // first table entry: the SID S-1-5-83-0 was misrouted to the alias
    // table (matched WD), out2 landed mid-SID, and the parse failed
    // 0xC0000077 -> teardown -> crash at 0x1c026a047.
    fn fold(u: u16) -> u16 {
        if (b'A' as u16) <= u && u <= (b'Z' as u16) {
            u + 32
        } else {
            u
        }
    }
    for i in 0..n {
        let a = fold(g_rd_u16(s1 + i * 2));
        let b = fold(g_rd_u16(s2 + i * 2));
        if a != b {
            return if a < b { (-1i64) as u64 } else { 1 };
        }
        if a == 0 {
            return 0;
        }
    }
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_wcsncpy(
    dest: u64,
    src: u64,
    n: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    if dest == 0 || src == 0 {
        return dest;
    }
    let s = g_rd_wstr(src);
    let units: Vec<u16> = s.encode_utf16().take(n as usize).collect();
    for (i, u) in units.iter().enumerate() {
        g_wr_u16(dest + (i as u64) * 2, *u);
    }
    if (units.len() as u64) < n {
        g_wr_u16(dest + (units.len() as u64) * 2, 0);
    }
    dest
}

#[allow(non_snake_case)]
pub extern "win64" fn shim__purecall(
    _a1: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    eprintln!("[ntshim] _purecall: pure virtual function called — aborting");
    std::process::abort();
}

/// __C_specific_handler: SEH dispatcher handler. Return
/// ExceptionContinueSearch (1) — this shim handles nothing.
#[allow(non_snake_case)]
pub extern "win64" fn shim___C_specific_handler(
    _record: u64,
    _frame: u64,
    _context: u64,
    _dispatcher: u64,
    _a5: u64,
    _a6: u64,
    _a7: u64,
    _a8: u64,
) -> u64 {
    1
}

/// sqrt: f64 in XMM0, out XMM0 (Rust win64 ABI handles the float regs).
#[allow(non_snake_case)]
pub extern "win64" fn shim_sqrt(x: f64) -> f64 {
    x.sqrt()
}

// ---------------------------------------------------------------------------
// Guest-IRP bridge (io.rs call_driver -> genuine dispatch)
//
// Materialize a Rust Irp into a guest IRP, call the genuine dispatch
// (read from the guest DRIVER_OBJECT's MajorFunction table), copy the
// IoStatus back. Used when a device has a guest driver object.


/// Build a guest CM_RESOURCE_LIST from DeviceResources (one full
/// resource descriptor: Memory BAR, I/O port, Interrupt). Layout (wdm.h):
/// Count @0, List[0].InterfaceType(PCIBus=5) @4, BusNumber @8,
/// PartialResourceList Version @12, Revision @14, Count @16, then
/// CM_PARTIAL_RESOURCE_DESCRIPTORs (0x18 bytes each) starting @20.
/// Descriptor: Type @0, ShareDisposition @1, Flags @2, union @8
/// (Memory/Port: Start u64 @8, Length u32 @16; Interrupt: Level u32 @8,
/// Vector u32 @12, Affinity u64 @16).
fn build_cm_resource_list(r: &crate::io::DeviceResources) -> u64 {
    let list = guest_alloc(96);
    g_zero(list, 96);
    g_wr_u32(list, 1); // Count
    g_wr_u32(list + 4, 5); // InterfaceType = PCIBus
    g_wr_u32(list + 8, 0); // BusNumber
    g_wr_u16(list + 12, 1); // Version
    g_wr_u16(list + 14, 1); // Revision
    g_wr_u32(list + 16, 3); // PartialDescriptor Count
    // Descriptor 0: Memory (BAR0).
    g_wr_u8(list + 20, 3); // CmResourceTypeMemory
    g_wr_u8(list + 21, 1); // CmResourceShareDeviceExclusive
    g_wr_u16(list + 22, 0);
    g_wr_u64(list + 28, r.mem_base);
    g_wr_u32(list + 36, r.mem_len as u32);
    // Descriptor 1: Port.
    g_wr_u8(list + 44, 1); // CmResourceTypePort
    g_wr_u8(list + 45, 1);
    g_wr_u16(list + 46, 0);
    g_wr_u64(list + 52, r.io_port_base);
    g_wr_u32(list + 60, r.io_port_len as u32);
    // Descriptor 2: Interrupt (level-sensitive, vector = irq).
    g_wr_u8(list + 68, 2); // CmResourceTypeInterrupt
    g_wr_u8(list + 69, 1);
    g_wr_u16(list + 70, 1); // level-sensitive
    g_wr_u32(list + 76, r.irq);
    g_wr_u32(list + 80, r.irq);
    g_wr_u64(list + 84, 1); // Affinity = CPU 0
    list
}

pub fn call_guest_dispatch(device: &Arc<Object>, irp: &mut crate::io::Irp) -> u64 {
    let (guest_driver, guest_device) = crate::io::guest_addrs(device);
    if guest_driver == 0 || guest_device == 0 {
        irp.status = STATUS_INVALID_DEVICE_REQUEST;
        return irp.status;
    }
    let major = irp.major_function;
    let dispatch = g_rd_u64(guest_driver + DO_MAJOR_FUNCTION + (major as u64) * 8);
    if dispatch == 0 {
        irp.status = STATUS_INVALID_DEVICE_REQUEST;
        return irp.status;
    }
    let g_irp = guest_alloc(IRP_SIZE + IO_STACK_LOCATION_SIZE);
    g_wr_u16(g_irp, 6);
    g_wr_u16(g_irp + 2, (IRP_SIZE + IO_STACK_LOCATION_SIZE) as u16);
    g_wr_u64(g_irp + IRP_IO_STATUS, STATUS_PENDING);
    g_wr_u64(g_irp + IRP_IO_STATUS + 8, 0);
    g_wr_u8(g_irp + 64, 1); // RequestorMode = KernelMode
    g_wr_u8(g_irp + IRP_STACK_COUNT, 1);
    g_wr_u8(g_irp + IRP_CURRENT_LOCATION, 0);
    g_wr_u64(g_irp + IRP_USER_IOSB, irp.user_iosb);
    g_wr_u64(g_irp + IRP_USER_EVENT, irp.user_event);
    g_wr_u64(g_irp + IRP_USER_BUFFER, irp.output_buffer);
    let sl = g_irp + IRP_SIZE as u64;
    g_wr_u64(g_irp + IRP_TAIL_CURRENT_STACK_LOCATION, sl);
    g_wr_u8(sl + SL_MAJOR, major);
    g_wr_u8(sl + SL_MINOR, irp.minor_function);
    g_wr_u64(sl + SL_DEVICE_OBJECT, guest_device);
    // Parameters per major.
    let mut file_object = 0u64;
    match major {
        IRP_MJ_CREATE | IRP_MJ_CLOSE => {
            file_object = new_guest_file_object(guest_device);
            g_wr_u64(sl + SL_FILE_OBJECT, file_object);
            g_wr_u64(g_irp + IRP_TAIL_ORIGINAL_FILE_OBJECT, file_object);
        }
        IRP_MJ_DEVICE_CONTROL | IRP_MJ_INTERNAL_DEVICE_CONTROL => {
            let code = match &irp.parameters {
                crate::io::IrpParameters::DeviceControl { code } => *code,
                _ => 0,
            };
            let method = code & 3;
            g_wr_u32(sl + SL_DIOC_OUTPUT_LEN, irp.output_len as u32);
            g_wr_u32(sl + SL_DIOC_INPUT_LEN, irp.input_len as u32);
            g_wr_u32(sl + SL_DIOC_CODE, code);
            if method == METHOD_BUFFERED {
                let n = (irp.input_len.max(irp.output_len)) as usize;
                let sysbuf = if n > 0 { guest_alloc(n) } else { 0 };
                if irp.input_buffer != 0 && irp.input_len > 0 {
                    let data = g_rd_bytes(irp.input_buffer, irp.input_len as usize);
                    g_wr_bytes(sysbuf, &data);
                }
                g_wr_u64(g_irp + IRP_ASSOCIATED_IRP, sysbuf);
                g_wr_u64(sl + SL_DIOC_TYPE3_INPUT, 0);
            } else {
                g_wr_u64(sl + SL_DIOC_TYPE3_INPUT, irp.input_buffer);
                g_wr_u64(g_irp + IRP_ASSOCIATED_IRP, 0);
            }
            g_wr_u64(sl + SL_FILE_OBJECT, 0);
        }
        IRP_MJ_PNP => {
            // START_DEVICE: if the Rust Irp carries assigned resources,
            // build a guest CM_RESOURCE_LIST so the genuine driver sees
            // its BARs and (critically) a nonzero interrupt vector —
            // dxgkrnl only connects the interrupt when InterruptVector
            // != 0, and the fence path needs that interrupt.
            let res = match &irp.parameters {
                crate::io::IrpParameters::Pnp { resources } => {
                    resources.as_ref().map(build_cm_resource_list)
                }
                _ => None,
            };
            let res = res.unwrap_or(0);
            g_wr_u64(sl + SL_START_RESOURCES, res);
            g_wr_u64(sl + SL_START_RESOURCES_TRANSLATED, res);
        }
        _ => {}
    }
    g_wr_u64(sl + SL_COMPLETION_ROUTINE, 0);
    g_wr_u64(sl + SL_CONTEXT, 0);
    let status = unsafe {
        crate::dllmain::call_win64_6(dispatch, guest_device, g_irp, 0, 0, 0, 0)
    };
    // Synchronous completion: copy the IoStatus back. If the dispatch
    // pended the IRP and an event was given, wait for it.
    let mut final_status = g_rd_u64(g_irp + IRP_IO_STATUS);
    if status == STATUS_PENDING || final_status == STATUS_PENDING {
        if irp.user_event != 0 {
            let w = wait_object(irp.user_event, Some(-10_000_000_0)); // 10s
            if w == STATUS_SUCCESS {
                final_status = g_rd_u64(g_irp + IRP_IO_STATUS);
            }
        }
    }
    // METHOD_BUFFERED: copy the output back from SystemBuffer.
    if (major == IRP_MJ_DEVICE_CONTROL || major == IRP_MJ_INTERNAL_DEVICE_CONTROL)
        && irp.output_buffer != 0
        && irp.output_len > 0
    {
        let code = match &irp.parameters {
            crate::io::IrpParameters::DeviceControl { code } => *code,
            _ => 0,
        };
        if code & 3 == METHOD_BUFFERED {
            let sysbuf = g_rd_u64(g_irp + IRP_ASSOCIATED_IRP);
            if sysbuf != 0 {
                let info = g_rd_u64(g_irp + IRP_IO_STATUS + 8) as usize;
                let n = info.min(irp.output_len as usize);
                let data = g_rd_bytes(sysbuf, n);
                g_wr_bytes(irp.output_buffer, &data);
            }
        }
    }
    irp.status = final_status;
    irp.information = g_rd_u64(g_irp + IRP_IO_STATUS + 8);
    let _ = file_object;
    final_status
}

// ---------------------------------------------------------------------------
// __chkstk — stack-probe helper. The guest calls it with the allocation
// size in RAX and expects RAX preserved (the caller does `sub rsp, rax`
// after the call). A normal Rust stub would return 0 in RAX and corrupt
// the stack, so this is a bare `ret` in assembly.
core::arch::global_asm!(
    ".globl shim___chkstk",
    "shim___chkstk:",
    "    ret",
);

extern "C" {
    pub fn shim___chkstk();
}

// ---------------------------------------------------------------------------
// WdLogNewEntry5_* / WdLogEvent5_* — watchdog log entries (watchdog.sys).
// WdLogNewEntry5 returns a PWD_LOG_ENTRY: dxgkrnl writes the status at
// +0x18 and passes the entry to WdLogEvent5. The generic stub returned 0,
// so dxgkrnl faulted on [NULL+0x18] (DriverEntry, dxgkrnl+0x3092ea).
// Allocate a zeroed scratch entry from the pool; the event shim just
// accepts it. Entries are leaked like the rest of the pool — tiny, few,
// and never reused after submission.

macro_rules! wd_new_entry_fn {
    ($name:ident) => {
        #[allow(non_snake_case)]
        pub extern "win64" fn $name(
            _a1: u64, _a2: u64, _a3: u64, _a4: u64,
            _a5: u64, _a6: u64, _a7: u64, _a8: u64,
        ) -> u64 {
            stub_once(stringify!($name));
            pool_alloc(0x100)
        }
    };
}

macro_rules! wd_log_event_fn {
    ($name:ident) => {
        #[allow(non_snake_case)]
        pub extern "win64" fn $name(
            _a1: u64, _a2: u64, _a3: u64, _a4: u64,
            _a5: u64, _a6: u64, _a7: u64, _a8: u64,
        ) -> u64 {
            stub_once(stringify!($name));
            0
        }
    };
}

wd_new_entry_fn!(shim_WdLogNewEntry5_WdAssertion);
wd_new_entry_fn!(shim_WdLogNewEntry5_WdCriticalError);
wd_new_entry_fn!(shim_WdLogNewEntry5_WdDmmEvent);
wd_new_entry_fn!(shim_WdLogNewEntry5_WdError);
wd_new_entry_fn!(shim_WdLogNewEntry5_WdEvent);
wd_new_entry_fn!(shim_WdLogNewEntry5_WdLowResource);
wd_new_entry_fn!(shim_WdLogNewEntry5_WdPower);
wd_new_entry_fn!(shim_WdLogNewEntry5_WdPresentTokenEvent);
wd_new_entry_fn!(shim_WdLogNewEntry5_WdTrace);
wd_new_entry_fn!(shim_WdLogNewEntry5_WdWarning);
wd_log_event_fn!(shim_WdLogEvent5_WdAssertion);
wd_log_event_fn!(shim_WdLogEvent5_WdCriticalError);
wd_log_event_fn!(shim_WdLogEvent5_WdDmmEvent);
wd_log_event_fn!(shim_WdLogEvent5_WdError);
wd_log_event_fn!(shim_WdLogEvent5_WdEvent);
wd_log_event_fn!(shim_WdLogEvent5_WdLowResource);
wd_log_event_fn!(shim_WdLogEvent5_WdPower);
wd_log_event_fn!(shim_WdLogEvent5_WdPresentTokenEvent);
wd_log_event_fn!(shim_WdLogEvent5_WdTrace);
wd_log_event_fn!(shim_WdLogEvent5_WdWarning);

// ---------------------------------------------------------------------------
// MmGetPhysicalMemoryRanges — physical memory map.
// dxgkrnl calls this in DriverEntry and treats a NULL return as "no
// physical memory" -> STATUS_INSUFFICIENT_RESOURCES, bailing before
// \Device\DxgKrnl is created. Return a pool-allocated
// PHYSICAL_MEMORY_RANGE array (16 bytes/entry: BaseAddress u64,
// NumberOfBytes u64), zero-terminated (NumberOfBytes == 0), filled from
// the host's real RAM ranges in /proc/iomem ("System RAM" lines); if
// parsing fails, fall back to a single range [0, sysinfo total RAM).
// The array is pool-allocated (zeroed) like the WdLog entries above;
// if dxgkrnl frees it via ExFreePool, pool_free handles it.

/// sysinfo(2) — only the fields up to mem_unit are read; layout matches
/// glibc struct sysinfo on x86_64 (112 bytes).
#[repr(C)]
struct Sysinfo {
    uptime: i64,
    loads: [u64; 3],
    totalram: u64,
    freeram: u64,
    sharedram: u64,
    bufferram: u64,
    totalswap: u64,
    freeswap: u64,
    procs: u16,
    pad: u16,
    totalhigh: u64,
    freehigh: u64,
    mem_unit: u32,
}

extern "C" {
    fn sysinfo(info: *mut Sysinfo) -> i32;
}

/// Host physical RAM ranges: parse /proc/iomem "System RAM" lines
/// ("00001000-0009b3ff : System RAM"); fall back to a single range
/// [0, sysinfo total RAM) if parsing yields nothing.
fn host_ram_ranges() -> Vec<(u64, u64)> {
    if let Ok(iomem) = std::fs::read_to_string("/proc/iomem") {
        let mut ranges = Vec::new();
        for line in iomem.lines() {
            let Some((span, desc)) = line.split_once(" : ") else {
                continue;
            };
            if desc.trim() != "System RAM" {
                continue;
            }
            let Some((start, end)) = span.split_once('-') else {
                continue;
            };
            let Ok(start) = u64::from_str_radix(start.trim(), 16) else {
                continue;
            };
            let Ok(end) = u64::from_str_radix(end.trim(), 16) else {
                continue;
            };
            if end >= start {
                ranges.push((start, end - start + 1));
            }
        }
        if !ranges.is_empty() {
            return ranges;
        }
    }
    // Fallback: sysinfo(2) total RAM as one range starting at 0.
    let mut info: Sysinfo = unsafe { std::mem::zeroed() };
    let total = unsafe {
        if sysinfo(&mut info) == 0 {
            info.totalram.saturating_mul(info.mem_unit as u64)
        } else {
            0
        }
    };
    if total > 0 {
        vec![(0, total)]
    } else {
        Vec::new()
    }
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_MmGetPhysicalMemoryRanges(
    _a1: u64, _a2: u64, _a3: u64, _a4: u64,
    _a5: u64, _a6: u64, _a7: u64, _a8: u64,
) -> u64 {
    let ranges = host_ram_ranges();
    if ranges.is_empty() {
        eprintln!("[ntshim] shim_MmGetPhysicalMemoryRanges: no ranges, returning NULL");
        return 0;
    }
    let addr = pool_alloc((ranges.len() + 1) * 16);
    if addr == 0 {
        return 0;
    }
    unsafe {
        let p = addr as *mut u64;
        for (i, (base, len)) in ranges.iter().enumerate() {
            *p.add(i * 2) = *base;
            *p.add(i * 2 + 1) = *len;
        }
        // Terminator entry: NumberOfBytes == 0 ends the array
        // (pool_alloc already zeroed it; write explicitly).
        *p.add(ranges.len() * 2) = 0;
        *p.add(ranges.len() * 2 + 1) = 0;
    }
    eprintln!(
        "[ntshim] shim_MmGetPhysicalMemoryRanges: {} range(s) at {:#x}",
        ranges.len(),
        addr
    );
    addr
}

// IO_WORKITEM shims: dxgkrnl DriverEntry calls IoAllocateWorkItem and bails
// with STATUS_NO_MEMORY if it returns NULL. In the host test the work item
// never fires -- it just has to be a non-NULL pointer the driver can store,
// queue, and free.
#[allow(dead_code)]
pub struct WorkItem {
    dpc: Option<unsafe extern "system" fn(*mut c_void)>,
    queued: bool,
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoAllocateWorkItem(
    _device_object: u64,
    worker_routine: u64,
    _context: u64,
) -> u64 {
    let dpc = if worker_routine != 0 {
        // Guest code address, recorded only -- never called directly.
        Some(unsafe {
            std::mem::transmute::<u64, unsafe extern "system" fn(*mut c_void)>(worker_routine)
        })
    } else {
        None
    };
    let item = Box::new(WorkItem { dpc, queued: false });
    let ptr = Box::into_raw(item) as u64;
    eprintln!("[ntshim] shim_IoAllocateWorkItem: {:#x}", ptr);
    ptr
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoQueueWorkItem(_work_item: u64, _queue_type: u64) -> u64 {
    // No-op: the host test never needs the work item to fire.
    0
}

#[allow(non_snake_case)]
pub extern "win64" fn shim_IoFreeWorkItem(work_item: u64) -> u64 {
    if work_item != 0 {
        unsafe {
            drop(Box::from_raw(work_item as *mut WorkItem));
        }
    }
    0
}

// HalQuerySystemInformation (reached via HalDispatchTable+8): dxgkrnl
// DriverEntry queries class 9 = HalDisplayBiosInformation with a 4-byte
// buffer and fails if the returned DWORD equals the pre-stored sentinel
// (2 = HalDisplayNoBios). The real HAL writes a HAL_DISPLAY_BIOS_INFORMATION
// value and returns STATUS_SUCCESS. This box is BIOS-era hardware with a
// real INT 10h display BIOS, so the answer is HalDisplayInt10Bios (0).
#[allow(non_snake_case)]
pub extern "win64" fn shim_HalQuerySystemInformation(
    info_class: u64,
    buffer_size: u64,
    buffer: u64,
    returned_length: u64,
) -> u64 {
    const HAL_DISPLAY_BIOS_INFORMATION: u64 = 9;
    const STATUS_NOT_IMPLEMENTED: u64 = 0xC0000002;
    if info_class != HAL_DISPLAY_BIOS_INFORMATION {
        eprintln!(
            "[ntshim] shim_HalQuerySystemInformation: class {} unimplemented",
            info_class
        );
        return STATUS_NOT_IMPLEMENTED;
    }
    // HalDisplayInt10Bios (0). Must differ from the sentinel 2.
    if buffer != 0 && buffer_size >= 4 {
        unsafe {
            *(buffer as *mut u32) = 0;
        }
    }
    if returned_length != 0 {
        unsafe {
            *(returned_length as *mut u32) = 4;
        }
    }
    eprintln!("[ntshim] shim_HalQuerySystemInformation: class 9 -> HalDisplayInt10Bios (0)");
    0
}
