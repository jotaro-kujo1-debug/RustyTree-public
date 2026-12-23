#![no_std]

use nk_ntabi::NtStatus;

/// Windows NT Cache Manager standard VACB view granularity (256 KiB).
pub const VACB_MAPPING_GRANULARITY: u64 = 256 * 1024;
pub const CACHE_PAGE_SIZE: u64 = 4096;
/// 64 pages * 4096 bytes = 256 KiB per VACB bitmap.
pub const PAGES_PER_VACB: usize = 64;

pub const MAX_SHARED_CACHE_MAPS: usize = 128;
pub const MAX_VACBS: usize = 256;
pub const MAX_BCBS: usize = 256;

/// Host operation emitted when the Cache Manager needs the Linux host to populate or flush data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheHostOp {
    /// Populate VACB backing buffer from USB host file (`pread`).
    PopulateView {
        file_id: u64,
        vacb_index: u32,
        file_offset: u64,
        length: u32,
    },
    /// Lazy-writer write-behind or explicit `CcFlushCache` to USB host file (`pwrite`).
    FlushDirtyRange {
        file_id: u64,
        file_offset: u64,
        length: u32,
    },
    /// Sequential read-ahead hint for the Linux host (`posix_fadvise` / async `pread`).
    ReadAhead {
        file_id: u64,
        file_offset: u64,
        length: u32,
    },
}

/// Virtual Address Control Block (`VACB`) representing one 256 KiB cached view of a file.
#[derive(Debug, Clone, Copy)]
pub struct Vacb {
    pub id: u32,
    pub file_id: u64,
    pub base_offset: u64, // Aligned to 256 KiB
    pub host_buffer_va: u64,
    pub pin_count: u32,
    pub dirty_page_bitmap: u64, // Bit `i` = 4 KiB page `i` within this 256 KiB view is dirty
    pub valid: bool,
}

impl Vacb {
    #[inline]
    pub const fn is_dirty(&self) -> bool {
        self.dirty_page_bitmap != 0
    }

    pub fn mark_dirty_range(&mut self, offset_in_vacb: u64, length: u64) {
        if length == 0 || offset_in_vacb >= VACB_MAPPING_GRANULARITY {
            return;
        }
        let end = offset_in_vacb
            .saturating_add(length)
            .min(VACB_MAPPING_GRANULARITY);
        let first_page = (offset_in_vacb / CACHE_PAGE_SIZE) as usize;
        let last_page = ((end - 1) / CACHE_PAGE_SIZE) as usize;
        for p in first_page..=last_page {
            if p < PAGES_PER_VACB {
                self.dirty_page_bitmap |= 1u64 << p;
            }
        }
    }
}

/// Buffer Control Block (`BCB`) tracking a pinned byte range (`CcPinRead` / `CcPreparePinWrite`).
#[derive(Debug, Clone, Copy)]
pub struct Bcb {
    pub id: u32,
    pub file_id: u64,
    pub vacb_id: u32,
    pub file_offset: u64,
    pub length: u32,
    pub pin_count: u32,
    pub dirty: bool,
}

/// Per-file `SHARED_CACHE_MAP` tracking file sizes and sequential read-ahead history.
#[derive(Debug, Clone, Copy)]
pub struct SharedCacheMap {
    pub file_id: u64,
    pub file_size: u64,
    pub valid_data_length: u64,
    pub last_read_offset: u64,
    pub last_read_length: u32,
    pub sequential_streak: u32,
    pub read_ahead_granularity: u32,
}

/// Windows NT Cache Manager (`Cc`).
pub struct CacheManager {
    maps: [Option<SharedCacheMap>; MAX_SHARED_CACHE_MAPS],
    vacbs: [Option<Vacb>; MAX_VACBS],
    bcbs: [Option<Bcb>; MAX_BCBS],
    next_id: u32,
}

impl CacheManager {
    pub const fn new() -> Self {
        Self {
            maps: [None; MAX_SHARED_CACHE_MAPS],
            vacbs: [None; MAX_VACBS],
            bcbs: [None; MAX_BCBS],
            next_id: 1,
        }
    }

    /// `CcInitializeCacheMap`: enables caching on `file_id`.
    pub fn initialize_cache_map(
        &mut self,
        file_id: u64,
        file_size: u64,
        valid_data_length: u64,
    ) -> Result<(), NtStatus> {
        if let Some(existing) = self.maps.iter_mut().flatten().find(|m| m.file_id == file_id) {
            existing.file_size = file_size;
            existing.valid_data_length = valid_data_length;
            return Ok(());
        }
        for slot in &mut self.maps {
            if slot.is_none() {
                *slot = Some(SharedCacheMap {
                    file_id,
                    file_size,
                    valid_data_length,
                    last_read_offset: 0,
                    last_read_length: 0,
                    sequential_streak: 0,
                    read_ahead_granularity: 64 * 1024, // 64 KiB initial read-ahead
                });
                return Ok(());
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    /// `CcUninitializeCacheMap`: tears down cache state when all handles close.
    pub fn uninitialize_cache_map(&mut self, file_id: u64) {
        for slot in &mut self.maps {
            if slot.map(|m| m.file_id == file_id).unwrap_or(false) {
                *slot = None;
            }
        }
        for slot in &mut self.vacbs {
            if slot.map(|v| v.file_id == file_id && v.pin_count == 0).unwrap_or(false) {
                *slot = None;
            }
        }
    }

    /// Maps or retrieves the 256 KiB `VACB` covering `file_offset`.
    pub fn get_or_map_vacb(
        &mut self,
        file_id: u64,
        file_offset: u64,
        host_buffer_va: u64,
    ) -> Result<(u32, Option<CacheHostOp>), NtStatus> {
        let base_offset = file_offset & !(VACB_MAPPING_GRANULARITY - 1);
        if let Some(v) = self
            .vacbs
            .iter_mut()
            .flatten()
            .find(|v| v.file_id == file_id && v.base_offset == base_offset)
        {
            return Ok((v.id, None));
        }

        let vacb_id = self.next_id;
        let vacb_index = (base_offset / VACB_MAPPING_GRANULARITY) as u32;
        for slot in &mut self.vacbs {
            if slot.is_none() {
                *slot = Some(Vacb {
                    id: vacb_id,
                    file_id,
                    base_offset,
                    host_buffer_va,
                    pin_count: 0,
                    dirty_page_bitmap: 0,
                    valid: true,
                });
                self.next_id += 1;
                return Ok((
                    vacb_id,
                    Some(CacheHostOp::PopulateView {
                        file_id,
                        vacb_index,
                        file_offset: base_offset,
                        length: VACB_MAPPING_GRANULARITY as u32,
                    }),
                ));
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    /// `CcPinRead` / `CcPreparePinWrite`: pins a byte range in memory and returns a `BCB` ID.
    pub fn pin_data(
        &mut self,
        file_id: u64,
        file_offset: u64,
        length: u32,
        host_buffer_va: u64,
        mark_dirty: bool,
    ) -> Result<(u32, Option<CacheHostOp>), NtStatus> {
        if length == 0 || u64::from(length) > VACB_MAPPING_GRANULARITY {
            return Err(NtStatus::STATUS_INVALID_PARAMETER);
        }
        let (vacb_id, host_op) = self.get_or_map_vacb(file_id, file_offset, host_buffer_va)?;
        if let Some(v) = self.vacbs.iter_mut().flatten().find(|v| v.id == vacb_id) {
            v.pin_count += 1;
            if mark_dirty {
                v.mark_dirty_range(file_offset - v.base_offset, u64::from(length));
            }
        }

        let bcb_id = self.next_id;
        for slot in &mut self.bcbs {
            if slot.is_none() {
                *slot = Some(Bcb {
                    id: bcb_id,
                    file_id,
                    vacb_id,
                    file_offset,
                    length,
                    pin_count: 1,
                    dirty: mark_dirty,
                });
                self.next_id += 1;
                return Ok((bcb_id, host_op));
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    /// `CcSetDirtyPinnedData`: marks a pinned `BCB` and its underlying `VACB` pages dirty.
    pub fn set_dirty_pinned_data(&mut self, bcb_id: u32) -> Result<(), NtStatus> {
        let bcb = self
            .bcbs
            .iter_mut()
            .flatten()
            .find(|b| b.id == bcb_id)
            .ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
        bcb.dirty = true;
        let (vacb_id, file_offset, length) = (bcb.vacb_id, bcb.file_offset, bcb.length);

        if let Some(v) = self.vacbs.iter_mut().flatten().find(|v| v.id == vacb_id) {
            v.mark_dirty_range(file_offset - v.base_offset, u64::from(length));
        }
        Ok(())
    }

    /// `CcUnpinData`: decrements pin counts on `BCB` and `VACB`.
    pub fn unpin_data(&mut self, bcb_id: u32) -> Result<(), NtStatus> {
        let idx = self
            .bcbs
            .iter()
            .position(|b| b.map(|x| x.id == bcb_id).unwrap_or(false))
            .ok_or(NtStatus::STATUS_INVALID_HANDLE)?;

        let bcb = self.bcbs[idx].unwrap();
        if let Some(v) = self.vacbs.iter_mut().flatten().find(|v| v.id == bcb.vacb_id) {
            v.pin_count = v.pin_count.saturating_sub(1);
        }
        self.bcbs[idx] = None;
        Ok(())
    }

    /// `CcScheduleReadAhead`: detects sequential read patterns and emits a `ReadAhead` hint.
    pub fn record_read_and_check_readahead(
        &mut self,
        file_id: u64,
        offset: u64,
        length: u32,
    ) -> Option<CacheHostOp> {
        let map = self.maps.iter_mut().flatten().find(|m| m.file_id == file_id)?;
        let expected_seq = map.last_read_offset.saturating_add(u64::from(map.last_read_length));
        map.last_read_offset = offset;
        map.last_read_length = length;

        if offset == expected_seq && length > 0 {
            map.sequential_streak += 1;
            if map.sequential_streak >= 2 {
                let ra_offset = offset.saturating_add(u64::from(length));
                if ra_offset < map.file_size {
                    let remaining = map.file_size - ra_offset;
                    let ra_len = remaining.min(u64::from(map.read_ahead_granularity)) as u32;
                    // Double read-ahead window up to 256 KiB on sustained sequential reads
                    map.read_ahead_granularity =
(map.read_ahead_granularity * 2).min(VACB_MAPPING_GRANULARITY as u32);
return Some(CacheHostOp::ReadAhead {
file_id,
file_offset: ra_offset,
length: ra_len,
});
}
}
} else {
map.sequential_streak = 0;
map.read_ahead_granularity = 64 * 1024;
}
None
}
/// CcFlushCache / Lazy Writer pass: collects dirty page ranges for file_id (or all files if None)
/// and clears their dirty bits.
pub fn flush_dirty_pages(
&mut self,
target_file_id: Option,
out_ops: &mut [CacheHostOp],
) -> usize {
let mut emitted = 0usize;
for vacb in self.vacbs.iter_mut().flatten() {
if emitted >= out_ops.len() {
break;
}
if let Some(fid) = target_file_id {
if vacb.file_id != fid {
continue;
}
}
if vacb.dirty_page_bitmap == 0 {
continue;
}
// Coalesce contiguous dirty pages into a single flush operation
let first_bit = vacb.dirty_page_bitmap.trailing_zeros() as u64;
let last_bit = 63 - (vacb.dirty_page_bitmap.leading_zeros() as u64);
let flush_offset = vacb.base_offset + first_bit * CACHE_PAGE_SIZE;
let flush_len = ((last_bit - first_bit + 1) * CACHE_PAGE_SIZE) as u32;
vacb.dirty_page_bitmap = 0;
out_ops[emitted] = CacheHostOp::FlushDirtyRange {
file_id: vacb.file_id,
file_offset: flush_offset,
length: flush_len,
};
emitted += 1;
}
emitted
}
}

