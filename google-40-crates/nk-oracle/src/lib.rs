#![no_std]

use core::mem::{align_of, size_of};
use nk_memory::{USER_VA_MAX, USER_VA_MIN};
use nk_ntabi::{
    ClientId64, Handle, IoStatusBlock64, KSystemTime, KUserSharedData, ListEntry64, NtStatus,
    ObjectAttributes64, UnicodeString64, KUSER_SHARED_DATA_USER_VA,
};
use nk_process::{NtTib64, Peb64, Teb64};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OracleViolation {
    NullUserPointer,
    KernelAddressInUserArg(u64),
    MisalignedPointer { addr: u64, required_align: usize },
    BufferOverflowUserSpace { addr: u64, len: u64 },
    InvalidUnicodeStringLength { length: u16, maximum_length: u16 },
    InvalidObjectAttributesSize(u32),
    InvalidHandleAlignment(u64),
    CorruptSharedDataVersion { major: u32, minor: u32 },
    CorruptTebSelfPointer { expected: u64, actual: u64 },
}

impl From<OracleViolation> for NtStatus {
    fn from(v: OracleViolation) -> Self {
        match v {
            OracleViolation::MisalignedPointer { .. } => NtStatus::STATUS_DATATYPE_MISALIGNMENT,
            OracleViolation::NullUserPointer
            | OracleViolation::KernelAddressInUserArg(_)
            | OracleViolation::BufferOverflowUserSpace { .. } => NtStatus::STATUS_ACCESS_VIOLATION,
            OracleViolation::InvalidHandleAlignment(_) => NtStatus::STATUS_INVALID_HANDLE,
            _ => NtStatus::STATUS_INVALID_PARAMETER,
        }
    }
}

/// Validates that `[addr, addr + len)` lies strictly inside canonical user-mode VA space
/// and obeys `required_align` (`ProbeForRead` / `ProbeForWrite` equivalent).
pub fn probe_user_buffer(
    addr: u64,
    len: u64,
    required_align: usize,
) -> Result<(), OracleViolation> {
    if addr == 0 {
        return Err(OracleViolation::NullUserPointer);
    }
    if required_align > 1 && (addr % (required_align as u64)) != 0 {
        return Err(OracleViolation::MisalignedPointer {
            addr,
            required_align,
        });
    }
    let end = addr
        .checked_add(len)
        .ok_or(OracleViolation::BufferOverflowUserSpace { addr, len })?;
    if addr < USER_VA_MIN || end > USER_VA_MAX {
        return Err(OracleViolation::KernelAddressInUserArg(addr));
    }
    Ok(())
}

/// Validates a typed user-mode pointer `*const T` / `*mut T`.
pub fn probe_user_struct<T>(addr: u64) -> Result<(), OracleViolation> {
    probe_user_buffer(addr, size_of::<T>() as u64, align_of::<T>())
}

/// Validates a Windows `UNICODE_STRING` invariant (`Length <= MaximumLength`, even byte counts, valid buffer).
pub fn verify_unicode_string(us: &UnicodeString64) -> Result<(), OracleViolation> {
    if us.length > us.maximum_length || (us.length & 1) != 0 || (us.maximum_length & 1) != 0 {
        return Err(OracleViolation::InvalidUnicodeStringLength {
            length: us.length,
            maximum_length: us.maximum_length,
        });
    }
    if us.length > 0 {
        probe_user_buffer(us.buffer, u64::from(us.length), 2)?;
    }
    Ok(())
}

/// Validates a 64-bit `OBJECT_ATTRIBUTES` structure passed from user mode.
pub fn verify_object_attributes(oa: &ObjectAttributes64) -> Result<(), OracleViolation> {
    if oa.length as usize != size_of::<ObjectAttributes64>() {
        return Err(OracleViolation::InvalidObjectAttributesSize(oa.length));
    }
    if oa.object_name != 0 {
        probe_user_struct::<UnicodeString64>(oa.object_name)?;
    }
    if oa.security_descriptor != 0 {
        probe_user_buffer(oa.security_descriptor, 20, 4)?;
    }
    Ok(())
}

/// Validates a user-mode `IO_STATUS_BLOCK` pointer.
pub fn verify_io_status_block_ptr(iosb_va: u64) -> Result<(), OracleViolation> {
    probe_user_struct::<IoStatusBlock64>(iosb_va)
}

/// Validates an NT `Handle` (allowing pseudo-handles `-1` and `-2`, otherwise requiring 4-byte alignment).
pub fn verify_handle(handle: Handle) -> Result<(), OracleViolation> {
    if handle == Handle::NULL
        || handle == Handle::CURRENT_PROCESS
        || handle == Handle::CURRENT_THREAD
    {
        return Ok(());
    }
    if (handle.0 & 0x3) != 0 {
        return Err(OracleViolation::InvalidHandleAlignment(handle.0));
    }
    Ok(())
}

/// Verifies `KUSER_SHARED_DATA` invariants before exposing `0x7FFE0000` to Windows user binaries.
pub fn verify_kuser_shared_data(ksd: &KUserSharedData) -> Result<(), OracleViolation> {
    if ksd.nt_major_version != 10 || ksd.nt_minor_version != 0 {
        return Err(OracleViolation::CorruptSharedDataVersion {
            major: ksd.nt_major_version,
            minor: ksd.nt_minor_version,
        });
    }
    Ok(())
}

/// Verifies that a constructed `Teb64` matches its mapped user-mode virtual address (`gs:[0x30]`).
pub fn verify_teb_invariants(expected_teb_va: u64, teb: &Teb64) -> Result<(), OracleViolation> {
    if teb.nt_tib.self_ptr != expected_teb_va {
        return Err(OracleViolation::CorruptTebSelfPointer {
            expected: expected_teb_va,
            actual: teb.nt_tib.self_ptr,
        });
    }
    probe_user_struct::<Peb64>(teb.process_environment_block)?;
    Ok(())
}

/// Compile-time ABI snapshot checked whenever `nk-oracle` is compiled.
pub const fn verify_compile_time_abi() -> bool {
    size_of::<Handle>() == 8
        && size_of::<NtStatus>() == 4
        && size_of::<UnicodeString64>() == 16
        && size_of::<ObjectAttributes64>() == 48
        && size_of::<IoStatusBlock64>() == 16
        && size_of::<ClientId64>() == 16
        && size_of::<ListEntry64>() == 16
        && size_of::<KSystemTime>() == 12
        && size_of::<NtTib64>() == 56
        && KUSER_SHARED_DATA_USER_VA == 0x7FFE_0000
}

const _: () = assert!(verify_compile_time_abi());
