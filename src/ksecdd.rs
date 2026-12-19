//! ksecdd.sys stub — the export driver lsass loads at boot.
//!
//! Real ksecdd.sys is an export driver (~20 KsecDD* functions, mostly an
//! ALPC buffer validate/copy surface) that lsass loads early; lsass calls
//! ZwOpenFile on `\Device\KsecDD` during boot and crashes if the open
//! fails. This stub gives lsass what it needs to get through init:
//!   - `\Device\KsecDD` registered on the IRP/device-object core
//!     (crate::io), owned by the `\Driver\ksecdd` driver object, with
//!     IRP_MJ_CREATE / CLOSE / DEVICE_CONTROL dispatch that succeeds.
//!     The device is permanent: closing the last handle must not remove
//!     it from `\Device\` — lsass opens it on every boot.
//!   - the KsecDD* export surface as plain Rust functions: ALPC buffer
//!     validate/copy with null + length checks, and a fixed valid token
//!     (validate accepts exactly that token, rejects anything else).
//!   - the dispatcher routes NtCreateFile on `\Device\...` paths to the
//!     object manager (see sud::open_device_file), so the lsass
//!     tripwire open succeeds through the real syscall path.
//!
//! Everything is accept-all-but-checked: valid buffers succeed, invalid
//! buffers (null pointer, zero length, over the 64 KiB per-call cap,
//! declared ALPC length beyond the buffer) are rejected with
//! STATUS_INVALID_PARAMETER / STATUS_ACCESS_DENIED without touching the
//! memory — no probe, no SEH, no crash. A real ksecdd would validate
//! against the caller's token and the ALPC port; the stub's fixed token
//! is the stand-in until ksecpkg lands.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use crate::io::{
    IoManager, Irp, IRP_MJ_CLOSE, IRP_MJ_CREATE, IRP_MJ_DEVICE_CONTROL, FILE_DEVICE_UNKNOWN,
};
use crate::ob::{manager, Handle, Object, ObjectManager, ObjectType};
use crate::sud::{
    STATUS_ACCESS_DENIED, STATUS_INVALID_PARAMETER, STATUS_OBJECT_TYPE_MISMATCH, STATUS_SUCCESS,
};

/// NT path of the ksecdd device object (the lsass tripwire).
pub const KSEC_DD_DEVICE_PATH: &str = "\\\\Device\\\\KsecDD";
/// Driver object name under `\Driver\`.
pub const KSEC_DD_DRIVER_NAME: &str = "ksecdd";
/// Max bytes per validate/copy call. ALPC messages are small; anything
/// bigger is a caller bug, not a message.
pub const KSEC_DD_MAX_BUFFER: usize = 64 * 1024;
/// Fixed token length, in bytes.
pub const KSEC_DD_TOKEN_LEN: usize = 16;
/// The fixed valid token: "KSEC" magic + version 1 + "KSECDD" + flags.
/// validate_token accepts exactly these bytes and nothing else.
pub const KSEC_DD_FIXED_TOKEN: [u8; KSEC_DD_TOKEN_LEN] =
    *b"KSEC\x01\x00\x00\x00KSECDD\x01\x00";

// ------------------------------------------------------------ export surface

/// KsecDDValidateBuffer: the buffer must be non-null, non-empty, and no
/// bigger than KSEC_DD_MAX_BUFFER. The buffer is never dereferenced
/// here — a dangling pointer is rejected by the length checks alone, so
/// validation can never fault.
pub fn ksecdd_validate_buffer(buf: *const u8, len: usize) -> u64 {
    if buf.is_null() || len == 0 || len > KSEC_DD_MAX_BUFFER {
        return STATUS_INVALID_PARAMETER;
    }
    STATUS_SUCCESS
}

/// KsecDDCopyBuffer: copy `len` bytes src -> dst (memmove semantics, so
/// overlap is safe). Both pointers must be non-null and the length within
/// the cap; a zero-length copy is a no-op success.
pub fn ksecdd_copy_buffer(dst: *mut u8, src: *const u8, len: usize) -> u64 {
    if dst.is_null() || src.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    if len > KSEC_DD_MAX_BUFFER {
        return STATUS_INVALID_PARAMETER;
    }
    if len == 0 {
        return STATUS_SUCCESS;
    }
    unsafe {
        std::ptr::copy(src, dst, len);
    }
    STATUS_SUCCESS
}

/// KsecDDGetToken: the fixed valid token (a copy, not a reference into
/// the module — callers may hold it).
pub fn ksecdd_token() -> [u8; KSEC_DD_TOKEN_LEN] {
    KSEC_DD_FIXED_TOKEN
}

/// KsecDDValidateToken: the token must be exactly KSEC_DD_TOKEN_LEN
/// bytes equal to the fixed token. Null or short is INVALID_PARAMETER;
/// a well-formed but wrong token is ACCESS_DENIED.
pub fn ksecdd_validate_token(tok: *const u8, len: usize) -> u64 {
    if tok.is_null() || len != KSEC_DD_TOKEN_LEN {
        return STATUS_INVALID_PARAMETER;
    }
    let bytes = unsafe { std::slice::from_raw_parts(tok, KSEC_DD_TOKEN_LEN) };
    if bytes == KSEC_DD_FIXED_TOKEN {
        STATUS_SUCCESS
    } else {
        STATUS_ACCESS_DENIED
    }
}

/// KsecDDValidateAlpcMessage: the buffer starts with a u32 total length
/// (including the 4-byte header). The declared length must be at least
/// the header size and no bigger than the buffer. Null, truncated
/// header, or a declared length past the end of the buffer is rejected.
pub fn ksecdd_validate_alpc_message(buf: *const u8, len: usize) -> u64 {
    if buf.is_null() || len < 4 {
        return STATUS_INVALID_PARAMETER;
    }
    let declared = unsafe { u32::from_le_bytes(*(buf as *const [u8; 4])) } as usize;
    if declared < 4 || declared > len {
        return STATUS_INVALID_PARAMETER;
    }
    STATUS_SUCCESS
}

// ------------------------------------------------------------ dispatch routines

/// IRP_MJ_CREATE for \Device\KsecDD: the lsass tripwire. Always
/// succeeds — the device exists, so the open exists.
fn ksecdd_create_dispatch(io: &mut IoManager, _ob: &mut ObjectManager, irp: &mut Irp) -> u64 {
    irp.trace.push(format!(
        "KsecDD dispatch major={:#04x} minor={:#04x}",
        irp.major_function, irp.minor_function
    ));
    irp.status = STATUS_SUCCESS;
    io.complete_request(irp)
}

/// IRP_MJ_CLOSE for \Device\KsecDD: always succeeds.
fn ksecdd_close_dispatch(io: &mut IoManager, _ob: &mut ObjectManager, irp: &mut Irp) -> u64 {
    irp.trace.push(format!(
        "KsecDD dispatch major={:#04x} minor={:#04x}",
        irp.major_function, irp.minor_function
    ));
    irp.status = STATUS_SUCCESS;
    io.complete_request(irp)
}

/// IRP_MJ_DEVICE_CONTROL for \Device\KsecDD: the stub has no IOCTLs of
/// its own yet, so every control code is accepted and completed with
/// success (information 0). Real IOCTL handling comes with ksecpkg.
fn ksecdd_device_control_dispatch(
    io: &mut IoManager,
    _ob: &mut ObjectManager,
    irp: &mut Irp,
) -> u64 {
    irp.trace.push(format!(
        "KsecDD dispatch major={:#04x} minor={:#04x}",
        irp.major_function, irp.minor_function
    ));
    irp.status = STATUS_SUCCESS;
    irp.information = 0;
    io.complete_request(irp)
}

// ------------------------------------------------------------ registration

/// Register \Device\KsecDD on the IRP/device-object core, owned by the
/// `\Driver\ksecdd` driver object. Idempotent: if the device already
/// exists, the existing object is returned (dispatch was installed on
/// the first call). The device is permanent, so closing the last handle
/// never removes it from `\Device\`. Returns the registration handle
/// and the device object; the caller closes the handle.
pub fn init_ksecdd(
    ob: &mut ObjectManager,
    io: &mut IoManager,
) -> Result<(Handle, Arc<Object>), u64> {
    if let Ok((h, obj)) = ob.open_by_name(KSEC_DD_DEVICE_PATH) {
        if obj.ty == ObjectType::Device {
            return Ok((h, obj));
        }
        let _ = ob.close_handle(h);
        return Err(STATUS_OBJECT_TYPE_MISMATCH);
    }
    let (h, dev) = io.create_device(ob, Some("KsecDD"), KSEC_DD_DRIVER_NAME, FILE_DEVICE_UNKNOWN, 0)?;
    // A boot-driver device is permanent: lsass opens it on every boot,
    // so the last handle close must not drop it from the directory.
    dev.permanent.store(true, Ordering::Relaxed);
    io.install_default_dispatch(&dev);
    io.set_dispatch(&dev, IRP_MJ_CREATE, ksecdd_create_dispatch);
    io.set_dispatch(&dev, IRP_MJ_CLOSE, ksecdd_close_dispatch);
    io.set_dispatch(&dev, IRP_MJ_DEVICE_CONTROL, ksecdd_device_control_dispatch);
    Ok((h, dev))
}

/// Register \Device\KsecDD in the process-wide (dispatcher) object
/// manager. Call once at boot, before any guest code runs. The
/// registration handle is closed at once (like the driver object and
/// the registry roots): the permanent device stays in the directory
/// and the handle table does not leak.
pub fn init_ksecdd_global() -> Result<Arc<Object>, u64> {
    let mut mgr = manager().lock().unwrap();
    let mut io = IoManager::new();
    let (h, dev) = init_ksecdd(&mut mgr, &mut io)?;
    let _ = mgr.close_handle(h);
    Ok(dev)
}
