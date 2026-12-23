#![no_std]

use nk_ntabi::{Handle, NtStatus};

pub const PAGE_SIZE: u64 = 0x1000; // 4 KiB
pub const ALLOCATION_GRANULARITY: u64 = 0x10000; // 64 KiB Windows VA alignment
pub const USER_VA_MIN: u64 = 0x0000_0000_0001_0000;
pub const USER_VA_MAX: u64 = 0x0000_7FFF_FFFE_FFFF;

pub const MAX_VADS: usize = 1024;
pub const MAX_SECTIONS: usize = 128;

/// Windows NT Memory Allocation / Free Type Flags (`MEM_*`).
pub mod mem_flags {
    pub const MEM_COMMIT: u32 = 0x0000_1000;
    pub const MEM_RESERVE: u32 = 0x0000_2000;
    pub const MEM_DECOMMIT: u32 = 0x0000_4000;
    pub const MEM_RELEASE: u32 = 0x0000_8000;
    pub const MEM_FREE: u32 = 0x0001_0000;
    pub const MEM_PRIVATE: u32 = 0x0002_0000;
    pub const MEM_MAPPED: u32 = 0x0004_0000;
    pub const MEM_RESET: u32 = 0x0008_0000;
    pub const MEM_TOP_DOWN: u32 = 0x0010_0000;
    pub const MEM_IMAGE: u32 = 0x0100_0000;
}

/// Windows NT Page Protection Constants (`PAGE_*`).
pub mod page_protect {
    pub const PAGE_NOACCESS: u32 = 0x01;
    pub const PAGE_READONLY: u32 = 0x02;
    pub const PAGE_READWRITE: u32 = 0x04;
    pub const PAGE_WRITECOPY: u32 = 0x08;
    pub const PAGE_EXECUTE: u32 = 0x10;
    pub const PAGE_EXECUTE_READ: u32 = 0x20;
    pub const PAGE_EXECUTE_READWRITE: u32 = 0x40;
    pub const PAGE_EXECUTE_WRITECOPY: u32 = 0x80;
    pub const PAGE_GUARD: u32 = 0x100;
    pub const PAGE_NOCACHE: u32 = 0x200;
    pub const PAGE_WRITECOMBINE: u32 = 0x400;

    /// Converts Windows `PAGE_*` flags to Linux `PROT_*` bitmask (`READ=1, WRITE=2, EXEC=4`).
    pub const fn to_posix_prot(win_prot: u32) -> i32 {
        if (win_prot & PAGE_GUARD) != 0 {
            return 0; // PROT_NONE so hardware traps first access
        }
        match win_prot & 0xFF {
            PAGE_NOACCESS => 0,
            PAGE_READONLY => 1,
            PAGE_READWRITE | PAGE_WRITECOPY => 1 | 2,
            PAGE_EXECUTE => 4,
            PAGE_EXECUTE_READ => 1 | 4,
            PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY => 1 | 2 | 4,
            _ => 0,
        }
    }

    pub const fn is_valid(win_prot: u32) -> bool {
        let base = win_prot & 0xFF;
        matches!(
            base,
            PAGE_NOACCESS
                | PAGE_READONLY
                | PAGE_READWRITE
                | PAGE_WRITECOPY
                | PAGE_EXECUTE
                | PAGE_EXECUTE_READ
                | PAGE_EXECUTE_READWRITE
                | PAGE_EXECUTE_WRITECOPY
        )
    }
}

#[inline]
pub const fn align_down(addr: u64, align: u64) -> u64 {
    addr & !(align - 1)
}

#[inline]
pub const fn align_up(addr: u64, align: u64) -> u64 {
    (addr + (align - 1)) & !(align - 1)
}

/// Backing type of a Virtual Address Descriptor (`VAD`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VadKind {
    Private,
    MappedSection { section_id: u32, section_offset: u64 },
    MappedImage { section_id: u32 },
}

/// Virtual Address Descriptor (`MMVAD`) representing a contiguous virtual range.
#[derive(Debug, Clone, Copy)]
pub struct VadEntry {
    pub allocation_base: u64,
    pub start_va: u64,
    pub end_va: u64, // Exclusive
    pub state: u32,  // MEM_RESERVE or MEM_COMMIT
    pub protect: u32,
    pub allocation_protect: u32,
    pub kind: VadKind,
}

impl VadEntry {
    #[inline]
    pub const fn size(&self) -> u64 {
        self.end_va - self.start_va
    }

    #[inline]
    pub const fn contains(&self, va: u64) -> bool {
        va >= self.start_va && va < self.end_va
    }
}

/// Kernel Section Object (`SECTION`) backing shared memory or PE image views.
#[derive(Debug, Clone, Copy)]
pub struct SectionObject {
    pub id: u32,
    pub max_size: u64,
    pub page_protect: u32,
    pub allocation_attributes: u32, // SEC_COMMIT, SEC_RESERVE, SEC_IMAGE
    pub file_handle: Handle,
}

/// Working-set accounting counters per process (`VM_COUNTERS`).
#[derive(Debug, Clone, Copy, Default)]
pub struct WorkingSetStats {
    pub reserved_bytes: u64,
    pub committed_bytes: u64,
    pub working_set_pages: u64,
    pub peak_working_set_pages: u64,
    pub page_fault_count: u64,
}

/// Action returned to the Linux host after `NtAllocateVirtualMemory`, `NtProtectVirtualMemory`, etc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostVmOp {
    pub base_va: u64,
    pub size: u64,
    pub win_protect: u32,
    pub posix_prot: i32,
}

/// Resolution returned when the Linux host catches `SIGSEGV` and forwards it to `MmAccessFault`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultResolution {
    /// Page was `PAGE_GUARD` (e.g. thread stack expansion); strip `PAGE_GUARD`, apply `new_posix_prot`,
    /// and raise single-shot `STATUS_GUARD_PAGE_VIOLATION` if not a stack growth page.
    GuardPageCleared {
        page_va: u64,
        new_win_protect: u32,
        new_posix_prot: i32,
    },
    /// Demand-zero / copy-on-write page fault satisfied; update host protection and retry instruction.
    FaultSatisfied {
        page_va: u64,
        posix_prot: i32,
    },
    /// Invalid access; deliver Windows SEH exception (`STATUS_ACCESS_VIOLATION`).
    AccessViolation(NtStatus),
}

/// Per-process Virtual Memory Manager (`Mm`).
pub struct VirtualMemoryManager {
    vads: [Option<VadEntry>; MAX_VADS],
    vad_count: usize,
    sections: [Option<SectionObject>; MAX_SECTIONS],
    next_section_id: u32,
    pub stats: WorkingSetStats,
}

impl VirtualMemoryManager {
    pub const fn new() -> Self {
        Self {
            vads: [None; MAX_VADS],
            vad_count: 0,
            sections: [None; MAX_SECTIONS],
            next_section_id: 1,
            stats: WorkingSetStats {
                reserved_bytes: 0,
                committed_bytes: 0,
                working_set_pages: 0,
                peak_working_set_pages: 0,
                page_fault_count: 0,
            },
        }
    }

    fn insert_vad(&mut self, entry: VadEntry) -> Result<(), NtStatus> {
        if self.vad_count >= MAX_VADS {
            return Err(NtStatus::STATUS_NO_MEMORY);
        }
        // Keep `vads[..vad_count]` sorted by `start_va`
        let pos = self.vads[..self.vad_count]
            .iter()
            .position(|v| v.unwrap().start_va > entry.start_va)
            .unwrap_or(self.vad_count);

        for i in (pos..self.vad_count).rev() {
            self.vads[i + 1] = self.vads[i];
        }
        self.vads[pos] = Some(entry);
        self.vad_count += 1;
        Ok(())
    }

    fn remove_vad_at(&mut self, idx: usize) {
        for i in idx..self.vad_count - 1 {
            self.vads[i] = self.vads[i + 1];
        }
        self.vads[self.vad_count - 1] = None;
        self.vad_count -= 1;
    }

    /// Finds a free 64 KiB-aligned gap of `aligned_size` bytes in user VA space.
    fn find_free_va(&self, aligned_size: u64, top_down: bool) -> Result<u64, NtStatus> {
        if !top_down {
            let mut candidate = USER_VA_MIN;
            for vad in self.vads[..self.vad_count].iter().flatten() {
                if candidate.saturating_add(aligned_size) <= vad.start_va {
                    return Ok(candidate);
                }
                candidate = align_up(vad.end_va, ALLOCATION_GRANULARITY);
            }
            if candidate.saturating_add(aligned_size) <= USER_VA_MAX {
                return Ok(candidate);
            }
        } else {
            let mut ceiling = align_down(USER_VA_MAX - aligned_size, ALLOCATION_GRANULARITY);
            for vad in self.vads[..self.vad_count].iter().rev().flatten() {
                if vad.end_va <= ceiling {
                    return Ok(ceiling);
                }
                if vad.start_va < aligned_size + USER_VA_MIN {
                    break;
                }
                ceiling = align_down(vad.start_va - aligned_size, ALLOCATION_GRANULARITY);
            }
            if ceiling >= USER_VA_MIN {
                return Ok(ceiling);
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    /// `NtAllocateVirtualMemory`: supports `MEM_RESERVE`, `MEM_COMMIT`, or `MEM_RESERVE | MEM_COMMIT`.
    pub fn allocate_virtual_memory(
        &mut self,
        requested_base: u64,
        region_size: u64,
        allocation_type: u32,
        protect: u32,
    ) -> Result<HostVmOp, NtStatus> {
        if region_size == 0 || !page_protect::is_valid(protect) {
            return Err(NtStatus::STATUS_INVALID_PARAMETER);
        }
        let is_reserve = (allocation_type & mem_flags::MEM_RESERVE) != 0;
        let is_commit = (allocation_type & mem_flags::MEM_COMMIT) != 0;
        if !is_reserve && !is_commit {
            return Err(NtStatus::STATUS_INVALID_PARAMETER);
        }

        // Case 1: Committing pages inside an already-reserved VAD (`MEM_COMMIT` without `MEM_RESERVE`)
        if is_commit && !is_reserve && requested_base != 0 {
            let start = align_down(requested_base, PAGE_SIZE);
            let end = align_up(requested_base.saturating_add(region_size), PAGE_SIZE);
            return self.commit_existing_range(start, end, protect);
        }

        // Case 2: New reservation (and optional immediate commit)
        let size = align_up(region_size, PAGE_SIZE);
        let base = if requested_base != 0 {
            let b = align_down(requested_base, ALLOCATION_GRANULARITY);
            let end = b.saturating_add(size);
            if b < USER_VA_MIN || end > USER_VA_MAX {
                return Err(NtStatus::STATUS_INVALID_PARAMETER);
            }
            // Verify no overlap with existing VADs
            for vad in self.vads[..self.vad_count].iter().flatten() {
                if b < vad.end_va && end > vad.start_va {
                    return Err(NtStatus::STATUS_OBJECT_NAME_COLLISION);
                }
            }
            b
        } else {
            let top_down = (allocation_type & mem_flags::MEM_TOP_DOWN) != 0;
            self.find_free_va(size, top_down)?
        };

let effective_state = if is_commit {
mem_flags::MEM_COMMIT
} else {
mem_flags::MEM_RESERVE
};
let effective_protect = if is_commit {
protect
} else {
page_protect::PAGE_NOACCESS
};
let vad = VadEntry {
allocation_base: base,
start_va: base,
end_va: base + size,
state: effective_state,
protect: effective_protect,
allocation_protect: protect,
kind: VadKind::Private,
};
self.insert_vad(vad)?;
self.stats.reserved_bytes += size;
if is_commit {
self.stats.committed_bytes += size;
let pages = size / PAGE_SIZE;
self.stats.working_set_pages += pages;
if self.stats.working_set_pages > self.stats.peak_working_set_pages {
self.stats.peak_working_set_pages = self.stats.working_set_pages;
}
}
Ok(HostVmOp {
base_va: base,
size,
win_protect: effective_protect,
posix_prot: page_protect::to_posix_prot(effective_protect),
})
}
fn commit_existing_range(
&mut self,
start: u64,
end: u64,
protect: u32,
) -> Result<HostVmOp, NtStatus> {
let idx = self.vads[..self.vad_count]
.iter()
.position(|v| {
let vad = v.unwrap();
start >= vad.start_va && end <= vad.end_va
})
.ok_or(NtStatus::STATUS_INVALID_PARAMETER)?;
let vad = self.vads[idx].unwrap();
if vad.state == mem_flags::MEM_RESERVE {
self.stats.committed_bytes += end - start;
let pages = (end - start) / PAGE_SIZE;
self.stats.working_set_pages += pages;
if self.stats.working_set_pages > self.stats.peak_working_set_pages {
self.stats.peak_working_set_pages = self.stats.working_set_pages;
}
}
// Exact match: upgrade entire VAD in-place
if start == vad.start_va && end == vad.end_va {
let mut updated = vad;
updated.state = mem_flags::MEM_COMMIT;
updated.protect = protect;
self.vads[idx] = Some(updated);
} else {
// Split VAD into up to 3 sub-ranges: [left_reserve][committed][right_reserve]
self.remove_vad_at(idx);
if start > vad.start_va {
self.insert_vad(VadEntry {
end_va: start,
..vad
})?;
}
self.insert_vad(VadEntry {
start_va: start,
end_va: end,
state: mem_flags::MEM_COMMIT,
protect,
..vad
})?;
if end < vad.end_va {
self.insert_vad(VadEntry {
start_va: end,
..vad
})?;
}
}
Ok(HostVmOp {
base_va: start,
size: end - start,
win_protect: protect,
posix_prot: page_protect::to_posix_prot(protect),
})
}
/// NtProtectVirtualMemory: updates protection on committed pages and returns previous PAGE_*.
pub fn protect_virtual_memory(
&mut self,
base_va: u64,
region_size: u64,
new_protect: u32,
) -> Result<(HostVmOp, u32), NtStatus> {
if region_size == 0 || !page_protect::is_valid(new_protect) {
return Err(NtStatus::STATUS_INVALID_PARAMETER);
}
let start = align_down(base_va, PAGE_SIZE);
let end = align_up(base_va.saturating_add(region_size), PAGE_SIZE);
let idx = self.vads[..self.vad_count]
.iter()
.position(|v| {
let vad = v.unwrap();
start >= vad.start_va && end <= vad.end_va
})
.ok_or(NtStatus::STATUS_INVALID_PARAMETER)?;
let vad = self.vads[idx].unwrap();
if vad.state != mem_flags::MEM_COMMIT {
return Err(NtStatus::STATUS_ACCESS_VIOLATION);
}
let old_protect = vad.protect;
if start == vad.start_va && end == vad.end_va {
let mut updated = vad;
updated.protect = new_protect;
self.vads[idx] = Some(updated);
} else {
self.remove_vad_at(idx);
if start > vad.start_va {
self.insert_vad(VadEntry {
end_va: start,
..vad
})?;
}
self.insert_vad(VadEntry {
start_va: start,
end_va: end,
protect: new_protect,
..vad
})?;
if end < vad.end_va {
self.insert_vad(VadEntry {
start_va: end,
..vad
})?;
}
}
Ok((
HostVmOp {
base_va: start,
size: end - start,
win_protect: new_protect,
posix_prot: page_protect::to_posix_prot(new_protect),
},
old_protect,
))
}
/// NtFreeVirtualMemory: handles MEM_DECOMMIT and MEM_RELEASE.
pub fn free_virtual_memory(
&mut self,
base_va: u64,
region_size: u64,
free_type: u32,
) -> Result<HostVmOp, NtStatus> {
match free_type {
mem_flags::MEM_RELEASE => {
if region_size != 0 {
return Err(NtStatus::STATUS_INVALID_PARAMETER);
}
let alloc_base = align_down(base_va, PAGE_SIZE);
let mut released_start = u64::MAX;
let mut released_end = 0u64;
let mut idx = 0;
while idx < self.vad_count {
let vad = self.vads[idx].unwrap();
if vad.allocation_base == alloc_base {
released_start = released_start.min(vad.start_va);
released_end = released_end.max(vad.end_va);
let sz = vad.size();
self.stats.reserved_bytes = self.stats.reserved_bytes.saturating_sub(sz);
if vad.state == mem_flags::MEM_COMMIT {
self.stats.committed_bytes =
self.stats.committed_bytes.saturating_sub(sz);
self.stats.working_set_pages =
self.stats.working_set_pages.saturating_sub(sz / PAGE_SIZE);
}
self.remove_vad_at(idx);
} else {
idx += 1;
}
}
if released_end == 0 {
return Err(NtStatus::STATUS_INVALID_PARAMETER);
}
Ok(HostVmOp {
base_va: released_start,
size: released_end - released_start,
win_protect: page_protect::PAGE_NOACCESS,
posix_prot: 0,
})
}
mem_flags::MEM_DECOMMIT => {
if region_size == 0 {
return Err(NtStatus::STATUS_INVALID_PARAMETER);
}
let start = align_down(base_va, PAGE_SIZE);
let end = align_up(base_va.saturating_add(region_size), PAGE_SIZE);
let idx = self.vads[..self.vad_count]
.iter()
.position(|v| {
let vad = v.unwrap();
start >= vad.start_va && end <= vad.end_va
})
.ok_or(NtStatus::STATUS_INVALID_PARAMETER)?;
let vad = self.vads[idx].unwrap();
if vad.state == mem_flags::MEM_COMMIT {
let sz = end - start;
self.stats.committed_bytes = self.stats.committed_bytes.saturating_sub(sz);
self.stats.working_set_pages =
self.stats.working_set_pages.saturating_sub(sz / PAGE_SIZE);
}
let mut updated = vad;
updated.state = mem_flags::MEM_RESERVE;
updated.protect = page_protect::PAGE_NOACCESS;
self.vads[idx] = Some(updated);
Ok(HostVmOp {
base_va: start,
size: end - start,
win_protect: page_protect::PAGE_NOACCESS,
posix_prot: 0,
})
}
_ => Err(NtStatus::STATUS_INVALID_PARAMETER),
}
}
/// NtCreateSection: creates a kernel Section object for shared memory or PE image mapping.
pub fn create_section(
&mut self,
max_size: u64,
page_protect: u32,
allocation_attributes: u32,
file_handle: Handle,
) -> Result<u32, NtStatus> {
if max_size == 0 || !page_protect::is_valid(page_protect) {
return Err(NtStatus::STATUS_INVALID_PARAMETER);
}
let id = self.next_section_id;
for slot in &mut self.sections {
if slot.is_none() {
*slot = Some(SectionObject {
id,
max_size: align_up(max_size, PAGE_SIZE),
page_protect,
allocation_attributes,
file_handle,
});
self.next_section_id += 1;
return Ok(id);
}
}
Err(NtStatus::STATUS_NO_MEMORY)
}
/// NtMapViewOfSection: maps a view of section_id into user virtual address space.
pub fn map_view_of_section(
&mut self,
section_id: u32,
requested_base: u64,
section_offset: u64,
view_size: u64,
win_protect: u32,
) -> Result<HostVmOp, NtStatus> {
let sec = self
.sections
.iter()
.flatten()
.find(|s| s.id == section_id)
.copied()
.ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
let size = if view_size == 0 {
sec.max_size.saturating_sub(section_offset)
} else {
align_up(view_size, PAGE_SIZE)
};
if size == 0 || section_offset + size > sec.max_size {
return Err(NtStatus::STATUS_INVALID_PARAMETER);
}
let base = if requested_base != 0 {
align_down(requested_base, ALLOCATION_GRANULARITY)
} else {
self.find_free_va(size, false)?
};
let kind = if (sec.allocation_attributes & mem_flags::MEM_IMAGE) != 0 {
VadKind::MappedImage { section_id }
} else {
VadKind::MappedSection {
section_id,
section_offset,
}
};
self.insert_vad(VadEntry {
allocation_base: base,
start_va: base,
end_va: base + size,
state: mem_flags::MEM_COMMIT,
protect: win_protect,
allocation_protect: sec.page_protect,
kind,
})?;
self.stats.committed_bytes += size;
self.stats.working_set_pages += size / PAGE_SIZE;
Ok(HostVmOp {
base_va: base,
size,
win_protect,
posix_prot: page_protect::to_posix_prot(win_protect),
})
}
/// MmAccessFault: called when the Linux host catches SIGSEGV at fault_va.
pub fn handle_page_fault(
&mut self,
fault_va: u64,
is_write: bool,
is_exec: bool,
) -> FaultResolution {
self.stats.page_fault_count += 1;
let page_va = align_down(fault_va, PAGE_SIZE);
let Some(idx) = self.vads[..self.vad_count]
.iter()
.position(|v| v.unwrap().contains(fault_va))
else {
return FaultResolution::AccessViolation(NtStatus::STATUS_ACCESS_VIOLATION);
};
let vad = self.vads[idx].unwrap();
if vad.state != mem_flags::MEM_COMMIT {
return FaultResolution::AccessViolation(NtStatus::STATUS_ACCESS_VIOLATION);
}
// Handle single-shot Windows PAGE_GUARD (used for automatic thread stack growth)
if (vad.protect & page_protect::PAGE_GUARD) != 0 {
let cleared_prot = vad.protect & !page_protect::PAGE_GUARD;
let mut updated = vad;
updated.protect = cleared_prot;
self.vads[idx] = Some(updated);
return FaultResolution::GuardPageCleared {
page_va,
new_win_protect: cleared_prot,
new_posix_prot: page_protect::to_posix_prot(cleared_prot),
};
}
// Check permission compatibility for soft/demand faults
let base_prot = vad.protect & 0xFF;
let allowed = match (is_exec, is_write) {
(true, _) => matches!(
base_prot,
page_protect::PAGE_EXECUTE
| page_protect::PAGE_EXECUTE_READ
| page_protect::PAGE_EXECUTE_READWRITE
| page_protect::PAGE_EXECUTE_WRITECOPY
),
(false, true) => matches!(
base_prot,
page_protect::PAGE_READWRITE
| page_protect::PAGE_WRITECOPY
| page_protect::PAGE_EXECUTE_READWRITE
| page_protect::PAGE_EXECUTE_WRITECOPY
),
(false, false) => base_prot != page_protect::PAGE_NOACCESS,
};
if !allowed {
FaultResolution::AccessViolation(NtStatus::STATUS_ACCESS_VIOLATION)
} else {
FaultResolution::FaultSatisfied {
page_va,
posix_prot: page_protect::to_posix_prot(vad.protect),
}
}
}
pub fn query_vad(&self, va: u64) -> Option {
self.vads[..self.vad_count]
.iter()
.flatten()
.find(|v| v.contains(va))
.copied()
}
}

