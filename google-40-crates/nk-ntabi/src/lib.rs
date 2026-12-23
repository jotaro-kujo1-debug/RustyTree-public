#![no_std]

use core::mem::size_of;
use nk_pod::Pod;

/// 32-bit Windows NTSTATUS code.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NtStatus(pub i32);

unsafe impl Pod for NtStatus {}

impl NtStatus {
    pub const STATUS_SUCCESS: Self = Self(0x0000_0000);
    pub const STATUS_PENDING: Self = Self(0x0000_0103);
    pub const STATUS_BUFFER_OVERFLOW: Self = Self(0x8000_0005u32 as i32);
    pub const STATUS_UNSUCCESSFUL: Self = Self(0xC000_0001u32 as i32);
    pub const STATUS_NOT_IMPLEMENTED: Self = Self(0xC000_0002u32 as i32);
    pub const STATUS_INVALID_INFO_CLASS: Self = Self(0xC000_0003u32 as i32);
    pub const STATUS_ACCESS_VIOLATION: Self = Self(0xC000_0005u32 as i32);
    pub const STATUS_INVALID_HANDLE: Self = Self(0xC000_0008u32 as i32);
    pub const STATUS_INVALID_PARAMETER: Self = Self(0xC000_000Du32 as i32);
    pub const STATUS_NO_SUCH_FILE: Self = Self(0xC000_000Fu32 as i32);
    pub const STATUS_END_OF_FILE: Self = Self(0xC000_0011u32 as i32);
    pub const STATUS_NO_MEMORY: Self = Self(0xC000_0017u32 as i32);
    pub const STATUS_ACCESS_DENIED: Self = Self(0xC000_0022u32 as i32);
    pub const STATUS_BUFFER_TOO_SMALL: Self = Self(0xC000_0023u32 as i32);
    pub const STATUS_OBJECT_NAME_INVALID: Self = Self(0xC000_0033u32 as i32);
    pub const STATUS_OBJECT_NAME_NOT_FOUND: Self = Self(0xC000_0034u32 as i32);
    pub const STATUS_OBJECT_NAME_COLLISION: Self = Self(0xC000_0035u32 as i32);
    pub const STATUS_OBJECT_PATH_NOT_FOUND: Self = Self(0xC000_003Au32 as i32);
    pub const STATUS_INVALID_IMAGE_FORMAT: Self = Self(0xC000_007Bu32 as i32);
    pub const STATUS_PROCEDURE_NOT_FOUND: Self = Self(0xC000_007Au32 as i32);

    #[inline]
    pub const fn is_success(self) -> bool {
        self.0 >= 0
    }
}

/// 64-bit Windows NT Handle (`HANDLE` / `PVOID`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Handle(pub u64);

unsafe impl Pod for Handle {}

impl Handle {
    pub const NULL: Self = Self(0);
    pub const CURRENT_PROCESS: Self = Self(u64::MAX); // (HANDLE)-1
    pub const CURRENT_THREAD: Self = Self(u64::MAX - 1); // (HANDLE)-2
}

/// 64-bit `UNICODE_STRING` (16 bytes on x86_64).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct UnicodeString64 {
    pub length: u16,
    pub maximum_length: u16,
    pub _pad: u32,
    pub buffer: u64, // User/Kernel VA pointer to UTF-16LE buffer
}

unsafe impl Pod for UnicodeString64 {}

/// 64-bit `OBJECT_ATTRIBUTES` (48 bytes on x86_64).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ObjectAttributes64 {
    pub length: u32,
    pub _pad0: u32,
    pub root_directory: Handle,
    pub object_name: u64, // Pointer to UnicodeString64
    pub attributes: u32,
    pub _pad1: u32,
    pub security_descriptor: u64,
    pub security_quality_of_service: u64,
}

unsafe impl Pod for ObjectAttributes64 {}

/// 64-bit `IO_STATUS_BLOCK` (16 bytes on x86_64).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct IoStatusBlock64 {
    pub status_or_pointer: u64,
    pub information: u64,
}

unsafe impl Pod for IoStatusBlock64 {}

/// 64-bit `CLIENT_ID` (16 bytes on x86_64).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ClientId64 {
    pub unique_process: Handle,
    pub unique_thread: Handle,
}

unsafe impl Pod for ClientId64 {}

/// Doubly-linked list node (`LIST_ENTRY` on x86_64).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ListEntry64 {
    pub flink: u64,
    pub blink: u64,
}

unsafe impl Pod for ListEntry64 {}

/// Fixed user-mode address of KUSER_SHARED_DATA on x86_64 Windows.
pub const KUSER_SHARED_DATA_USER_VA: u64 = 0x0000_0000_7FFE_0000;

/// Partial layout of `KUSER_SHARED_DATA` mapped read-only into every Windows process.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct KUserSharedData {
    pub tick_count_low_deprecated: u32,
    pub tick_count_multiplier: u32,
    pub interrupt_time: KSystemTime,
    pub system_time: KSystemTime,
    pub time_zone_bias: KSystemTime,
    pub image_number_low: u16,
    pub image_number_high: u16,
    pub nt_system_root: [u16; 260],
    pub max_stack_trace_depth: u32,
    pub crypto_exponent: u32,
    pub time_zone_id: u32,
    pub large_page_minimum: u32,
    pub ait_sampling_value: u32,
    pub app_compat_flag: u32,
    pub rng_seed_version: u64,
    pub global_validation_runlevel: u32,
    pub time_zone_bias_stamp: i32,
    pub nt_build_number: u32,
    pub nt_product_type: u32,
    pub product_type_is_valid: u8,
    pub reserved0: [u8; 1],
    pub native_processor_architecture: u16,
    pub nt_major_version: u32,
    pub nt_minor_version: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct KSystemTime {
    pub low_part: u32,
    pub high1_time: i32,
    pub high2_time: i32,
}

// Compile-time Windows 10 x86_64 ABI verification
const _: () = assert!(size_of::<NtStatus>() == 4);
const _: () = assert!(size_of::<Handle>() == 8);
const _: () = assert!(size_of::<UnicodeString64>() == 16);
const _: () = assert!(size_of::<ObjectAttributes64>() == 48);
const _: () = assert!(size_of::<IoStatusBlock64>() == 16);
const _: () = assert!(size_of::<ClientId64>() == 16);
const _: () = assert!(size_of::<ListEntry64>() == 16);
const _: () = assert!(size_of::<KSystemTime>() == 12);
