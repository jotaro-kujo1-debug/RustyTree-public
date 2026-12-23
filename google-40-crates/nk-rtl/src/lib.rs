#![no_std]

use core::mem::{align_of, size_of};
use core::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering};
use nk_nls::nls_compare_utf16;
use nk_ntabi::{Handle, NtStatus, UnicodeString64};
use nk_pe::{DirectoryIndex, ImageDataDirectory, ImageFileHeader, ImageOptionalHeader64, PeError, PeImage};
use nk_pod::Pod;

pub const HEAP_ZERO_MEMORY: u32 = 0x0000_0008;

/// 64-bit Windows `ANSI_STRING` / `STRING` (16 bytes on x86_64).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct AnsiString64 {
    pub length: u16,
    pub maximum_length: u16,
    pub _pad: u32,
    pub buffer: u64,
}
unsafe impl Pod for AnsiString64 {}

const _: () = assert!(size_of::<AnsiString64>() == 16);

/// `RtlInitUnicodeString`: initializes a `UnicodeString64` descriptor from a UTF-16 slice pointer.
pub fn rtl_init_unicode_string(dest: &mut UnicodeString64, buf_va: u64, utf16_len_chars: usize) {
    let byte_len = (utf16_len_chars * 2).min(u16::MAX as usize - 2) as u16;
    dest.length = byte_len;
    dest.maximum_length = if buf_va == 0 { 0 } else { byte_len + 2 };
    dest._pad = 0;
    dest.buffer = buf_va;
}

/// `RtlCompareUnicodeString`: compares two UTF-16 slices using `nk-nls` case-folding rules.
#[inline]
pub fn rtl_compare_unicode_slice(a: &[u16], b: &[u16], case_insensitive: bool) -> i32 {
    nls_compare_utf16(a, b, case_insensitive)
}

/// `RTL_CRITICAL_SECTION` state machine.
pub struct RtlCriticalSection {
    pub lock_count: AtomicI32, // -1 = unlocked, >= 0 = locked + waiter count
    pub recursion_count: AtomicU32,
    pub owning_thread: AtomicU64,
    pub lock_semaphore: Handle,
    pub spin_count: u64,
}

impl RtlCriticalSection {
    pub const fn new(spin_count: u64) -> Self {
        Self {
            lock_count: AtomicI32::new(-1),
            recursion_count: AtomicU32::new(0),
            owning_thread: AtomicU64::new(0),
            lock_semaphore: Handle::NULL,
            spin_count,
        }
    }

    /// `RtlTryEnterCriticalSection`: non-blocking acquisition attempt for `tid`.
    pub fn try_enter(&self, tid: u64) -> bool {
        if tid == 0 {
            return false;
        }
        if self.owning_thread.load(Ordering::Acquire) == tid {
            self.lock_count.fetch_add(1, Ordering::AcqRel);
            self.recursion_count.fetch_add(1, Ordering::AcqRel);
            return true;
        }
        if self
            .lock_count
            .compare_exchange(-1, 0, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
        {
            self.owning_thread.store(tid, Ordering::Release);
            self.recursion_count.store(1, Ordering::Release);
            return true;
        }
        false
    }

    /// `RtlEnterCriticalSection`: spins up to `spin_count` iterations before yielding.
    pub fn enter(&self, tid: u64) {
        for _ in 0..self.spin_count.max(1) {
            if self.try_enter(tid) {
                return;
            }
            core::hint::spin_loop();
        }
        while !self.try_enter(tid) {
            core::hint::spin_loop();
        }
    }

    /// `RtlLeaveCriticalSection`: releases one recursion level for `tid`.
    pub fn leave(&self, tid: u64) -> Result<(), NtStatus> {
        if self.owning_thread.load(Ordering::Acquire) != tid {
            return Err(NtStatus::STATUS_ACCESS_DENIED);
        }
        let prev_rec = self.recursion_count.fetch_sub(1, Ordering::AcqRel);
        if prev_rec == 1 {
            self.owning_thread.store(0, Ordering::Release);
        }
        self.lock_count.fetch_sub(1, Ordering::AcqRel);
        Ok(())
    }
}

/// `RTL_BITMAP` over a caller-owned `&mut [u32]` word buffer.
pub struct RtlBitmap<'a> {
    pub size_of_bit_map: u32,
    pub buffer: &'a mut [u32],
}

impl<'a> RtlBitmap<'a> {
    pub fn new(buffer: &'a mut [u32], size_of_bit_map: u32) -> Self {
        Self {
            size_of_bit_map,
            buffer,
        }
    }

    pub fn set_bit(&mut self, bit_index: u32) {
        if bit_index >= self.size_of_bit_map {
            return;
        }
        let word = (bit_index / 32) as usize;
        let bit = bit_index % 32;
        if word < self.buffer.len() {
            self.buffer[word] |= 1u32 << bit;
        }
    }

    pub fn clear_bit(&mut self, bit_index: u32) {
        if bit_index >= self.size_of_bit_map {
            return;
        }
        let word = (bit_index / 32) as usize;
        let bit = bit_index % 32;
        if word < self.buffer.len() {
            self.buffer[word] &= !(1u32 << bit);
        }
    }

    pub fn test_bit(&self, bit_index: u32) -> bool {
        if bit_index >= self.size_of_bit_map {
            return false;
        }
        let word = (bit_index / 32) as usize;
        let bit = bit_index % 32;
        if word < self.buffer.len() {
            (self.buffer[word] & (1u32 << bit)) != 0
        } else {
            false
        }
    }

    /// `RtlFindClearBitsAndSet`: finds `number_to_find` contiguous zero bits, sets them, and returns starting index.
    pub fn find_clear_bits_and_set(&mut self, number_to_find: u32, hint_index: u32) -> Option<u32> {
        if number_to_find == 0 || number_to_find > self.size_of_bit_map {
            return None;
        }
        let start_search = if hint_index < self.size_of_bit_map {
            hint_index
        } else {
            0
        };

        for offset in 0..self.size_of_bit_map {
            let candidate = (start_search + offset) % self.size_of_bit_map;
            if candidate + number_to_find > self.size_of_bit_map {
                continue;
            }
            let mut all_clear = true;
            for b in 0..number_to_find {
                if self.test_bit(candidate + b) {
                    all_clear = false;
                    break;
                }
            }
            if all_clear {
                for b in 0..number_to_find {
                    self.set_bit(candidate + b);
                }
                return Some(candidate);
            }
        }
        None
    }
}

/// Header placed immediately before every block inside `RtlHeap`.
#[repr(C)]
#[derive(Clone, Copy)]
struct HeapBlockHeader {
    size: usize, // Payload size in bytes (16-byte aligned)
    in_use: bool,
    _pad: [u8; 7],
}

const _: () = assert!(size_of::<HeapBlockHeader>() == 16);

/// `#![no_std]` First-Fit Coalescing Heap (`RtlCreateHeap` / `RtlAllocateHeap` / `RtlFreeHeap`).
pub struct RtlHeap<'a> {
    arena: &'a mut [u8],
}

impl<'a> RtlHeap<'a> {
    pub fn create(arena: &'a mut [u8]) -> Result<Self, NtStatus> {
        let align_pad = arena.as_ptr().align_offset(align_of::<HeapBlockHeader>());
        if align_pad >= arena.len() || arena.len() - align_pad <= size_of::<HeapBlockHeader>() {
            return Err(NtStatus::STATUS_BUFFER_TOO_SMALL);
        }
        let aligned = &mut arena[align_pad..];
        let initial_payload = (aligned.len() - size_of::<HeapBlockHeader>()) & !0xF;
        let hdr = HeapBlockHeader {
            size: initial_payload,
            in_use: false,
            _pad: [0; 7],
        };
        // SAFETY: `aligned` is properly aligned to 8 bytes and large enough for `HeapBlockHeader`.
        unsafe {
            *(aligned.as_mut_ptr() as *mut HeapBlockHeader) = hdr;
        }
        Ok(Self { arena: aligned })
    }

    /// `RtlAllocateHeap`: returns byte offset inside `arena` of an allocated block.
    pub fn allocate(&mut self, flags: u32, bytes: usize) -> Option<usize> {
        let req = (bytes.max(1) + 0xF) & !0xF;
        let hdr_sz = size_of::<HeapBlockHeader>();
        let mut cursor = 0usize;

        while cursor + hdr_sz <= self.arena.len() {
            // SAFETY: Every block boundary is 16-byte aligned inside `self.arena`.
            let hdr = unsafe { &mut *(self.arena.as_mut_ptr().add(cursor) as *mut HeapBlockHeader) };
            if !hdr.in_use && hdr.size >= req {
                let remainder = hdr.size - req;
                if remainder > hdr_sz + 16 {
                    // Split block
                    let next_off = cursor + hdr_sz + req;
                    let next_hdr = HeapBlockHeader {
                        size: remainder - hdr_sz,
                        in_use: false,
                        _pad: [0; 7],
                    };
                    unsafe {
                        *(self.arena.as_mut_ptr().add(next_off) as *mut HeapBlockHeader) = next_hdr;
                    }
                    hdr.size = req;
                }
                hdr.in_use = true;
                let payload_off = cursor + hdr_sz;
                if (flags & HEAP_ZERO_MEMORY) != 0 {
                    self.arena[payload_off..payload_off + req].fill(0);
                }
                return Some(payload_off);
            }
            cursor += hdr_sz + hdr.size;
        }
        None
    }

    /// `RtlFreeHeap`: frees the block at `payload_offset` and coalesces adjacent free blocks.
    pub fn free(&mut self, payload_offset: usize) -> bool {
        let hdr_sz = size_of::<HeapBlockHeader>();
        if payload_offset < hdr_sz || payload_offset > self.arena.len() {
            return false;
        }
        let target_hdr_off = payload_offset - hdr_sz;
        let mut cursor = 0usize;
        let mut found = false;

        while cursor + hdr_sz <= self.arena.len() {
            let hdr = unsafe { &mut *(self.arena.as_mut_ptr().add(cursor) as *mut HeapBlockHeader) };
            if cursor == target_hdr_off {
                if !hdr.in_use {
                    return false;
                }
                hdr.in_use = false;
                found = true;
                break;
            }
            cursor += hdr_sz + hdr.size;
        }
        if !found {
            return false;
        }

        // Forward coalesce pass across adjacent free blocks
        let mut scan = 0usize;
        while scan + hdr_sz <= self.arena.len() {
let cur = unsafe { &mut *(self.arena.as_mut_ptr().add(scan) as mut HeapBlockHeader) };
let next_off = scan + hdr_sz + cur.size;
if !cur.in_use && next_off + hdr_sz <= self.arena.len() {
let next = unsafe { &(self.arena.as_ptr().add(next_off) as *const HeapBlockHeader) };
if !next.in_use {
cur.size += hdr_sz + next.size;
continue;
}
}
scan = next_off;
}
true
}
}
/// Node inside a fixed-capacity self-balancing RTL_AVL_TABLE.
#[derive(Debug, Clone, Copy)]
struct AvlNode {
key: u64,
value: u64,
left: Option,
right: Option,
height: i8,
}
/// #![no_std] Balanced AVL Table (RtlInitializeGenericTableAvl / RtlInsertElementGenericTableAvl).
pub struct RtlAvlTable {
nodes: [Option; N],
root: Option,
count: usize,
}
impl RtlAvlTable {
pub const fn new() -> Self {
Self {
nodes: [None; N],
root: None,
count: 0,
}
}
#[inline]
pub const fn len(&self) -> usize {
self.count
}
fn height(&self, idx: Option) -> i8 {
idx.and_then(|i| self.nodes[i]).map(|n| n.height).unwrap_or(0)
}
fn update_height(&mut self, idx: usize) {
if let Some(mut node) = self.nodes[idx] {
let lh = self.height(node.left);
let rh = self.height(node.right);
node.height = 1 + if lh > rh { lh } else { rh };
self.nodes[idx] = Some(node);
}
}
fn balance_factor(&self, idx: usize) -> i8 {
let node = self.nodes[idx].unwrap();
self.height(node.left) - self.height(node.right)
}
fn rotate_right(&mut self, y: usize) -> usize {
let mut y_node = self.nodes[y].unwrap();
let x = y_node.left.unwrap();
let mut x_node = self.nodes[x].unwrap();
y_node.left = x_node.right;
x_node.right = Some(y);
self.nodes[y] = Some(y_node);
self.nodes[x] = Some(x_node);
self.update_height(y);
self.update_height(x);
x
}
fn rotate_left(&mut self, x: usize) -> usize {
let mut x_node = self.nodes[x].unwrap();
let y = x_node.right.unwrap();
let mut y_node = self.nodes[y].unwrap();
x_node.right = y_node.left;
y_node.left = Some(x);
self.nodes[x] = Some(x_node);
self.nodes[y] = Some(y_node);
self.update_height(x);
self.update_height(y);
y
}
fn alloc_node(&mut self, key: u64, value: u64) -> Option {
for (i, slot) in self.nodes.iter_mut().enumerate() {
if slot.is_none() {
*slot = Some(AvlNode {
key,
value,
left: None,
right: None,
height: 1,
});
self.count += 1;
return Some(i);
}
}
None
}
fn insert_rec(&mut self, cur: Option, key: u64, value: u64) -> Result<usize, NtStatus> {
let Some(idx) = cur else {
return self.alloc_node(key, value).ok_or(NtStatus::STATUS_NO_MEMORY);
};
let mut node = self.nodes[idx].unwrap();
if key < node.key {
node.left = Some(self.insert_rec(node.left, key, value)?);
} else if key > node.key {
node.right = Some(self.insert_rec(node.right, key, value)?);
} else {
node.value = value;
self.nodes[idx] = Some(node);
return Ok(idx);
}
self.nodes[idx] = Some(node);
self.update_height(idx);
let bf = self.balance_factor(idx);
if bf > 1 {
let left_idx = self.nodes[idx].unwrap().left.unwrap();
if key > self.nodes[left_idx].unwrap().key {
let mut n = self.nodes[idx].unwrap();
n.left = Some(self.rotate_left(left_idx));
self.nodes[idx] = Some(n);
}
return Ok(self.rotate_right(idx));
}
if bf < -1 {
let right_idx = self.nodes[idx].unwrap().right.unwrap();
if key < self.nodes[right_idx].unwrap().key {
let mut n = self.nodes[idx].unwrap();
n.right = Some(self.rotate_right(right_idx));
self.nodes[idx] = Some(n);
}
return Ok(self.rotate_left(idx));
}
Ok(idx)
}
pub fn insert(&mut self, key: u64, value: u64) -> Result<(), NtStatus> {
let new_root = self.insert_rec(self.root, key, value)?;
self.root = Some(new_root);
Ok(())
}
pub fn lookup(&self, key: u64) -> Option {
let mut cur = self.root;
while let Some(idx) = cur {
let node = self.nodes[idx]?;
if key == node.key {
return Some(node.value);
}
cur = if key < node.key { node.left } else { node.right };
}
None
}
}
/// RtlImageNtHeader: parses PE32+ file and optional headers from a raw image buffer.
pub fn rtl_image_nt_header(base: &[u8]) -> Result<(ImageFileHeader, ImageOptionalHeader64), PeError> {
let pe = PeImage::parse(base)?;
Ok((pe.file_header, pe.optional_header))
}
/// RtlImageDirectoryEntryToData: retrieves a DataDirectory descriptor from a PE32+ buffer.
pub fn rtl_image_directory_entry_to_data(
base: &[u8],
dir: DirectoryIndex,
) -> Result<Option, PeError> {
let pe = PeImage::parse(base)?;
Ok(pe.data_directory(dir))
}
