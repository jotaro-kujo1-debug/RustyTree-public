#![no_std]

use nk_ntabi::NtStatus;
use nk_pod::Pod;

pub const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
pub const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;

/// Windows file share access bitflags.
pub mod share_access {
    pub const FILE_SHARE_NONE: u32 = 0x0000_0000;
    pub const FILE_SHARE_READ: u32 = 0x0000_0001;
    pub const FILE_SHARE_WRITE: u32 = 0x0000_0002;
    pub const FILE_SHARE_DELETE: u32 = 0x0000_0004;
}

/// Windows `FsRtlDissectName`: splits `path` at the first `\` or `/` into `(head, tail)`.
/// Leading separators are trimmed.
pub fn dissect_name(path: &[u16]) -> (&[u16], &[u16]) {
    let mut start = 0;
    while start < path.len() && (path[start] == b'\\' as u16 || path[start] == b'/' as u16) {
        start += 1;
    }
    if start >= path.len() {
        return (&[], &[]);
    }
    let mut end = start;
    while end < path.len() && path[end] != b'\\' as u16 && path[end] != b'/' as u16 {
        end += 1;
    }
    let head = &path[start..end];
    let mut tail_start = end;
    while tail_start < path.len()
        && (path[tail_start] == b'\\' as u16 || path[tail_start] == b'/' as u16)
    {
        tail_start += 1;
    }
    (head, &path[tail_start..])
}

/// `FsRtlIsNameInExpression`: case-insensitive wildcard matcher supporting `*` and `?`.
pub fn is_name_in_expression(expression: &[u16], name: &[u16], ignore_case: bool) -> bool {
    let eq_char = |a: u16, b: u16| -> bool {
        if !ignore_case {
            return a == b;
        }
        let al = if a <= 0x7F {
            (a as u8).to_ascii_lowercase() as u16
        } else {
            a
        };
        let bl = if b <= 0x7F {
            (b as u8).to_ascii_lowercase() as u16
        } else {
            b
        };
        al == bl
    };

    let (mut ei, mut ni) = (0usize, 0usize);
    let (mut star_ei, mut star_ni) = (None, 0usize);

    while ni < name.len() {
        if ei < expression.len() && expression[ei] == b'*' as u16 {
            star_ei = Some(ei);
            star_ni = ni;
            ei += 1;
        } else if ei < expression.len()
            && (expression[ei] == b'?' as u16 || eq_char(expression[ei], name[ni]))
        {
            ei += 1;
            ni += 1;
        } else if let Some(se) = star_ei {
            ei = se + 1;
            star_ni += 1;
            ni = star_ni;
        } else {
            return false;
        }
    }

    while ei < expression.len() && expression[ei] == b'*' as u16 {
        ei += 1;
    }
    ei == expression.len()
}

/// Tracks active read/write/delete opens and share modes (`SHARE_ACCESS` in Windows NT).
#[derive(Debug, Clone, Copy, Default)]
pub struct ShareAccess {
    pub open_count: u32,
    pub readers: u32,
    pub writers: u32,
    pub deleters: u32,
    pub shared_read: u32,
    pub shared_write: u32,
    pub shared_delete: u32,
}

impl ShareAccess {
    /// `IoCheckShareAccess`: checks whether a new open with `(want_read, want_write, want_delete)`
    /// and `share_flags` conflicts with existing opens, and updates counters if allowed.
    pub fn check_and_update(
        &mut self,
        want_read: bool,
        want_write: bool,
        want_delete: bool,
        share_flags: u32,
    ) -> Result<(), NtStatus> {
        let allow_read = (share_flags & share_access::FILE_SHARE_READ) != 0;
        let allow_write = (share_flags & share_access::FILE_SHARE_WRITE) != 0;
        let allow_delete = (share_flags & share_access::FILE_SHARE_DELETE) != 0;

        if self.open_count > 0 {
            if (want_read && self.shared_read < self.open_count)
                || (want_write && self.shared_write < self.open_count)
                || (want_delete && self.shared_delete < self.open_count)
                || (!allow_read && self.readers > 0)
                || (!allow_write && self.writers > 0)
                || (!allow_delete && self.deleters > 0)
            {
                return Err(NtStatus::STATUS_ACCESS_DENIED);
            }
        }

        self.open_count += 1;
        if want_read {
            self.readers += 1;
        }
        if want_write {
            self.writers += 1;
        }
        if want_delete {
            self.deleters += 1;
        }
        if allow_read {
            self.shared_read += 1;
        }
        if allow_write {
            self.shared_write += 1;
        }
        if allow_delete {
            self.shared_delete += 1;
        }
        Ok(())
    }

    /// `IoRemoveShareAccess`: decrements counters when a `FILE_OBJECT` handle closes.
    pub fn remove(
        &mut self,
        had_read: bool,
        had_write: bool,
        had_delete: bool,
        share_flags: u32,
    ) {
        if self.open_count == 0 {
            return;
        }
        self.open_count -= 1;
        if had_read {
            self.readers = self.readers.saturating_sub(1);
        }
        if had_write {
            self.writers = self.writers.saturating_sub(1);
        }
        if had_delete {
            self.deleters = self.deleters.saturating_sub(1);
        }
        if (share_flags & share_access::FILE_SHARE_READ) != 0 {
            self.shared_read = self.shared_read.saturating_sub(1);
        }
        if (share_flags & share_access::FILE_SHARE_WRITE) != 0 {
            self.shared_write = self.shared_write.saturating_sub(1);
        }
        if (share_flags & share_access::FILE_SHARE_DELETE) != 0 {
            self.shared_delete = self.shared_delete.saturating_sub(1);
        }
    }
}

/// Opportunistic Lock (`OPLOCK`) state machine (`FsRtlOplockFsctrl`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OplockLevel {
    None,
    Level1,
    Level2,
    Batch,
    Filter,
}

#[derive(Debug, Clone, Copy)]
pub struct OplockState {
    pub level: OplockLevel,
    pub owner_handle_id: u64,
    pub break_in_progress: bool,
}

impl OplockState {
    pub const fn new() -> Self {
        Self {
            level: OplockLevel::None,
            owner_handle_id: 0,
            break_in_progress: false,
        }
    }

    pub fn request(&mut self, handle_id: u64, requested: OplockLevel, total_opens: u32) -> Result<(), NtStatus> {
        if self.level != OplockLevel::None || self.break_in_progress {
            return Err(NtStatus::STATUS_ACCESS_DENIED);
        }
        if matches!(requested, OplockLevel::Level1 | OplockLevel::Batch) && total_opens > 1 {
            return Err(NtStatus::STATUS_ACCESS_DENIED);
        }
        self.level = requested;
        self.owner_handle_id = handle_id;
        Ok(())
    }

    /// Checks whether a conflicting open triggers an oplock break; returns `true` if break initiated.
    pub fn check_break_on_open(&mut self, opener_handle_id: u64) -> bool {
        if self.level == OplockLevel::None || self.owner_handle_id == opener_handle_id {
            return false;
        }
        self.break_in_progress = true;
        true
    }

    pub fn acknowledge_break(&mut self, new_level: OplockLevel) {
        self.break_in_progress = false;
        self.level = new_level;
        if new_level == OplockLevel::None {
            self.owner_handle_id = 0;
        }
    }
}

/// Byte-range file lock (`FsRtlProcessFileLock` / `LockFileEx`).
#[derive(Debug, Clone, Copy)]
pub struct ByteRangeLock {
    pub pid: u64,
    pub offset: u64,
    pub length: u64,
    pub exclusive: bool,
}

impl ByteRangeLock {
    #[inline]
    pub const fn overlaps(&self, offset: u64, length: u64) -> bool {
        if self.length == 0 || length == 0 {
            return false;
        }
        let self_end = self.offset.saturating_add(self.length);
        let other_end = offset.saturating_add(length);
        self.offset < other_end && offset < self_end
    }

    pub const fn blocks_access(&self, requester_pid: u64, offset: u64, length: u64, is_write: bool) -> bool {
        if !self.overlaps(offset, length) {
            return false;
        }
        if self.exclusive {
            self.pid != requester_pid
        } else {
            // Shared read lock blocks all writes (even by same process)
            is_write
        }
    }
}

/// Common File Control Block Header (`FSRTL_COMMON_FCB_HEADER`) shared across all open handles to a file.
pub struct CommonFcbHeader {
    pub file_id: u64,
    pub is_directory: bool,
    pub allocation_size: u64,
    pub file_size: u64,
    pub valid_data_length: u64,
    pub share_access: ShareAccess,
    pub oplock: OplockState,
    pub locks: [Option<ByteRangeLock>; 16],
}

impl CommonFcbHeader {
    pub const fn new(file_id: u64, is_directory: bool, file_size: u64) -> Self {
        let alloc = (file_size + 0xFFF) & !0xFFF;
        Self {
            file_id,
            is_directory,
            allocation_size: alloc,
            file_size,
            valid_data_length: file_size,
            share_access: ShareAccess {
                open_count: 0,
                readers: 0,
                writers: 0,
                deleters: 0,
                shared_read: 0,
                shared_write: 0,
                shared_delete: 0,
            },
            oplock: OplockState::new(),
            locks: [None; 16],
        }
    }

    pub fn check_byte_range_access(&self, pid: u64, offset: u64, length: u64, is_write: bool) -> bool {
        for lock in self.locks.iter().flatten() {
            if lock.blocks_access(pid, offset, length, is_write) {
                return false;
            }
        }
        true
    }
}

/// Context Control Block (`CCB`) representing per-handle state (current file offset, directory search cursor).
#[derive(Debug, Clone, Copy)]
pub struct Ccb {
    pub fcb_index: usize,
    pub current_byte_offset: u64,
    pub desired_access: u32,
    pub share_flags: u32,
    pub delete_on_close: bool,
    pub dir_enum_index: u32,
}

/// Header of a Windows Reparse Point (`REPARSE_DATA_BUFFER`).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ReparseDataHeader {
    pub reparse_tag: u32,
pub reparse_data_length: u16,
pub reserved: u16,
}
unsafe impl Pod for ReparseDataHeader {}

