#![no_std]

use core::mem::{align_of, size_of};
use core::ptr;
use core::slice;

/// Marker trait for Plain-Old-Data types where any bit pattern is valid
/// and the type contains no padding bytes with uninitialized state or pointers.
///
/// # Safety
/// Implementors must be `#[repr(C)]` or `#[repr(transparent)]` or primitive integers,
/// `Copy`, and valid for all bit patterns.
pub unsafe trait Pod: Copy + 'static {}

unsafe impl Pod for u8 {}
unsafe impl Pod for i8 {}
unsafe impl Pod for u16 {}
unsafe impl Pod for i16 {}
unsafe impl Pod for u32 {}
unsafe impl Pod for i32 {}
unsafe impl Pod for u64 {}
unsafe impl Pod for i64 {}
unsafe impl Pod for usize {}
unsafe impl Pod for isize {}

unsafe impl<T: Pod, const N: usize> Pod for [T; N] {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PodError {
    OutOfBounds,
    Unaligned,
    ArithmeticOverflow,
}

/// Reads a `Pod` value from `buf` at `offset` using unaligned pointer read.
/// Safe against alignment faults on packed PE/NT headers.
pub fn read_pod<T: Pod>(buf: &[u8], offset: usize) -> Result<T, PodError> {
    let end = offset
        .checked_add(size_of::<T>())
        .ok_or(PodError::ArithmeticOverflow)?;
    if end > buf.len() {
        return Err(PodError::OutOfBounds);
    }
    // SAFETY: Bounds checked above; `T: Pod` guarantees any bit pattern is valid.
    let val = unsafe { ptr::read_unaligned(buf.as_ptr().add(offset) as *const T) };
    Ok(val)
}

/// Writes a `Pod` value into `buf` at `offset` using unaligned pointer write.
pub fn write_pod<T: Pod>(buf: &mut [u8], offset: usize, val: T) -> Result<(), PodError> {
    let end = offset
        .checked_add(size_of::<T>())
        .ok_or(PodError::ArithmeticOverflow)?;
    if end > buf.len() {
        return Err(PodError::OutOfBounds);
    }
    // SAFETY: Bounds checked above; `T: Pod` has no drop glue.
    unsafe {
        ptr::write_unaligned(buf.as_mut_ptr().add(offset) as *mut T, val);
    }
    Ok(())
}

/// Casts a byte slice directly to a zero-copy reference `&T` if aligned and sized.
pub fn cast_ref<T: Pod>(buf: &[u8], offset: usize) -> Result<&T, PodError> {
    let end = offset
        .checked_add(size_of::<T>())
        .ok_or(PodError::ArithmeticOverflow)?;
    if end > buf.len() {
        return Err(PodError::OutOfBounds);
    }
    let ptr = unsafe { buf.as_ptr().add(offset) };
    if (ptr as usize) % align_of::<T>() != 0 {
        return Err(PodError::Unaligned);
    }
    // SAFETY: Alignment and bounds verified; lifetime tied to `buf`.
    Ok(unsafe { &*(ptr as *const T) })
}

/// Casts a byte slice into a slice `&[T]` of `count` elements.
pub fn cast_slice<T: Pod>(buf: &[u8], offset: usize, count: usize) -> Result<&[T], PodError> {
    let byte_len = count
        .checked_mul(size_of::<T>())
        .ok_or(PodError::ArithmeticOverflow)?;
    let end = offset
        .checked_add(byte_len)
        .ok_or(PodError::ArithmeticOverflow)?;
    if end > buf.len() {
        return Err(PodError::OutOfBounds);
    }
    let ptr = unsafe { buf.as_ptr().add(offset) };
    if (ptr as usize) % align_of::<T>() != 0 {
        return Err(PodError::Unaligned);
    }
    // SAFETY: Bounds, overflow, and alignment verified.
    Ok(unsafe { slice::from_raw_parts(ptr as *const T, count) })
}

/// Reads a NUL-terminated ASCII/UTF-8 C string slice from `buf` starting at `offset`.
pub fn read_cstr_bytes(buf: &[u8], offset: usize) -> Result<&[u8], PodError> {
    if offset >= buf.len() {
        return Err(PodError::OutOfBounds);
    }
    let tail = &buf[offset..];
    let nul_pos = tail
        .iter()
        .position(|&b| b == 0)
        .ok_or(PodError::OutOfBounds)?;
    Ok(&tail[..nul_pos])
}
