//! lx-files: file service over the lx-direct ring.
//!
//! Shape: guest asks, host answers — same host-as-LXCore flip as
//! registry/events. The guest stub/driver already forwards any
//! (service number, args <= 240) through dispatch-marshal, so file
//! open/read/write/close/list/delete/rename/stat need no new guest transport, only seat
//! dispatch arms. This crate is that seat-side service plus a
//! chunking client helper; wiring the arms into lx-direct's
//! SeatState is the seat owner's one match block (see README).
//!
//! Scope, named plainly: profile only. Guest paths under
//! `C:\users\<user>\` (or the junction target form
//! `\\10.0.2.4\qemu\`) translate into the one-root profile on the
//! Linux side — the same single copy the SMB junctions point at.
//! Everything else (other drives, other users, C:\Windows) is
//! denied. Registry hives (NTUSER.DAT & friends) are denied too,
//! matching junctions.cmd: hives stay guest-local, registry goes
//! through the seat, not through a file.
//!
//! Fail closed everywhere: traversal components, ADS colons,
//! trailing dot/space (Windows strips them — classic bypass),
//! symlink components, oversize payloads, unknown handles, write
//! to a read handle. Nothing is truncated or guessed.
//!
//! Membrane: dispatch + client proven against a temp profile with
//! real bytes. Not yet wired into the seat, no guest-side file
//! commands, no locking coherence vs the SMB junction path.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// Ring slot payload cap, mirrors lx-direct DATA_MAX. Payloads over
/// this are rejected, never truncated.
pub const DATA_MAX: usize = 240;
/// Read reply is raw bytes; keep headroom under the slot cap.
pub const READ_CHUNK_MAX: usize = 200;
/// Write payload is handle(4) + offset(8) + data.
pub const WRITE_CHUNK_MAX: usize = DATA_MAX - 12;
pub const MAX_HANDLES: usize = 64;
pub const MAX_FILE_SIZE: u64 = 64 * 1024 * 1024;
pub const MAX_GUEST_PATH: usize = 200;

// Integration service numbers 20-27 (renumbered from proposed
// 6-9 to resolve collisions with window/gpu services). 1-5 are
// taken in lx-direct; reverse channel starts at 101.
pub const SVC_FILE_OPEN: u32 = 20;
pub const SVC_FILE_READ: u32 = 21;
pub const SVC_FILE_WRITE: u32 = 22;
pub const SVC_FILE_CLOSE: u32 = 23;
pub const SVC_FILE_LIST: u32 = 24;
pub const SVC_FILE_DELETE: u32 = 25;
pub const SVC_FILE_RENAME: u32 = 26;
pub const SVC_FILE_STAT: u32 = 27;

// Open modes (payload byte 0).
pub const MODE_READ: u8 = 0;
pub const MODE_WRITE_TRUNCATE: u8 = 1;
pub const MODE_APPEND: u8 = 2;
pub const MODE_READ_WRITE: u8 = 3;
// Share-mode bits ORed into the open mode byte (NT FILE_SHARE_*
// shape). Low two bits are the access mode above; no share bits
// means exclusive, exactly like NT default sharing.
pub const SHARE_READ: u8 = 0x04;
pub const SHARE_WRITE: u8 = 0x08;
pub const SHARE_DELETE: u8 = 0x10;
pub const SHARE_ALL: u8 = SHARE_READ | SHARE_WRITE | SHARE_DELETE;
const MODE_MASK: u8 = 0x03;
const SHARE_MASK: u8 = SHARE_ALL;

// NTSTATUS values, same family lx-direct returns.
pub const STATUS_OK: i32 = 0;
pub const STATUS_NOT_IMPLEMENTED: i32 = 0xC000_0002u32 as i32;
pub const STATUS_INVALID_HANDLE: i32 = 0xC000_0008u32 as i32;
pub const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
pub const STATUS_ACCESS_DENIED: i32 = 0xC000_0022u32 as i32;
pub const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;
pub const STATUS_OBJECT_NAME_NOT_FOUND: i32 = 0xC000_0034u32 as i32;
pub const STATUS_OBJECT_PATH_NOT_FOUND: i32 = 0xC000_003Au32 as i32;
pub const STATUS_DISK_FULL: i32 = 0xC000_007Fu32 as i32;
pub const STATUS_FILE_IS_A_DIRECTORY: i32 = 0xC000_00BAu32 as i32;
pub const STATUS_OBJECT_NAME_COLLISION: i32 = 0xC000_0035u32 as i32;
pub const STATUS_SHARING_VIOLATION: i32 = 0xC000_0043u32 as i32;
pub const STATUS_DIRECTORY_NOT_EMPTY: i32 = 0xC000_0101u32 as i32;
pub const STATUS_NOT_A_DIRECTORY: i32 = 0xC000_0103u32 as i32;

// Stat/list entry kinds.
pub const KIND_FILE: u8 = 0;
pub const KIND_DIR: u8 = 1;
pub const KIND_OTHER: u8 = 2; // symlink / special: named, never followed

const O_NOFOLLOW: i32 = 0o400000;

/// Junction target prefix from pod/rustytree-pod/guest/junctions.cmd:
/// the profile share as the guest sees it.
const JUNCTION_SHARE: &str = "\\\\10.0.2.4\\qemu";

struct OpenFile {
    file: File,
    mode: u8,  // access mode, low two bits only
    share: u8, // SHARE_* bits this handle grants to later opens
    host: PathBuf,
}

fn wants_read(mode: u8) -> bool { matches!(mode, MODE_READ | MODE_READ_WRITE) }
fn wants_write(mode: u8) -> bool { mode != MODE_READ }

/// Seat-side file service. One instance per seat; dispatch takes
/// &mut self like SeatState::dispatch, single seat thread, no
/// locking needed inside.
pub struct FileService {
    /// One-root profile dir on the Linux side, e.g.
    /// ~/.local/share/rustytree/root/users/mikal
    root: PathBuf,
    root_canonical: PathBuf,
    /// Guest profile user name, matched case-insensitively.
    user: String,
    handles: HashMap<u32, OpenFile>,
    next_handle: u32,
}

impl FileService {
    /// Root is created if missing (pod.sh up does the same for the
    /// profile). User defaults to the profile dir's file name.
    pub fn new(root: PathBuf) -> Result<FileService, String> {
        let user = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .ok_or_else(|| format!("profile root {root:?} has no user name"))?;
        std::fs::create_dir_all(&root).map_err(|e| format!("create {root:?}: {e}"))?;
        let root_canonical = root
            .canonicalize()
            .map_err(|e| format!("canonicalize {root:?}: {e}"))?;
        Ok(FileService {
            root,
            root_canonical,
            user,
            handles: HashMap::new(),
            next_handle: 1,
        })
    }

    /// From environment, seat shape: RT_PROFILE_DIR overrides,
    /// default ~/.local/share/rustytree/root/users/mikal — the same
    /// default pod.sh uses.
    pub fn from_env() -> Result<FileService, String> {
        let root = match std::env::var("RT_PROFILE_DIR") {
            Ok(r) if !r.is_empty() => PathBuf::from(r),
            _ => {
                let home = std::env::var("HOME").map_err(|_| "HOME unset".to_string())?;
                PathBuf::from(home).join(".local/share/rustytree/root/users/mikal")
            }
        };
        FileService::new(root)
    }

    /// Translate a guest path to a host path inside the profile.
    /// Accepted forms (prefix matched case-insensitively, remainder
    /// case preserved):
    ///   C:\users\<user>\Documents\a.txt
    ///   \\10.0.2.4\qemu\Documents\a.txt   (junction target form)
    /// Everything else is denied, not reinterpreted.
    pub fn translate(&self, guest: &str) -> Result<PathBuf, i32> {
        if guest.is_empty() || guest.len() > MAX_GUEST_PATH {
            return Err(STATUS_INVALID_PARAMETER);
        }
        if guest.chars().any(|c| (c as u32) < 0x20) {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let norm = guest.replace('/', "\\");
        let lower = norm.to_ascii_lowercase();

        let rest: &str = if let Some(r) = strip_prefix_ci(&norm, &lower, JUNCTION_SHARE) {
            // Share root itself or share\<rest>; anything glued to
            // the share name (\\10.0.2.4\qemux) is not ours.
            if r.is_empty() {
                ""
            } else if let Some(r2) = r.strip_prefix('\\') {
                r2
            } else {
                return Err(STATUS_ACCESS_DENIED);
            }
        } else if lower.len() >= 3
            && lower.as_bytes()[1] == b':'
            && lower.as_bytes()[2] == b'\\'
            && lower.as_bytes()[0].is_ascii_alphabetic()
        {
            // Drive form: only C:\users\<user> is in scope.
            let profile_prefix = format!("c:\\users\\{}", self.user.to_ascii_lowercase());
            match strip_prefix_ci(&norm, &lower, &profile_prefix) {
                Some(r) if r.is_empty() => "",
                Some(r) => match r.strip_prefix('\\') {
                    Some(r2) => r2,
                    // C:\users\mikalx — different user, denied.
                    None => return Err(STATUS_ACCESS_DENIED),
                },
                None => return Err(STATUS_ACCESS_DENIED),
            }
        } else if norm.starts_with("\\\\") {
            // Some other UNC share: not ours.
            return Err(STATUS_ACCESS_DENIED);
        } else {
            // Relative or malformed: ambiguous cwd, fail closed.
            return Err(STATUS_INVALID_PARAMETER);
        };

        let mut out = self.root.clone();
        let mut components = 0usize;
        for comp in rest.split('\\') {
            if comp.is_empty() {
                continue; // collapsed separators, not traversal
            }
            validate_component(comp)?;
            out.push(comp);
            components += 1;
        }
        if components > 0 {
            let base = out
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            // Hives stay guest-local, same rule as junctions.cmd.
            if base.starts_with("ntuser.dat") || base == "usrclass.dat" {
                return Err(STATUS_ACCESS_DENIED);
            }
        }
        Ok(out)
    }

    /// Walk existing components from the root: any symlink
    /// component is denied outright (fail closed; legitimate
    /// in-profile symlinks are a named casualty). Then canonical
    /// containment as belt and braces.
    fn check_no_symlink_escape(&self, host: &Path) -> Result<(), i32> {
        let rel = host
            .strip_prefix(&self.root)
            .map_err(|_| STATUS_ACCESS_DENIED)?;
        let mut cur = self.root.clone();
        for comp in rel.components() {
            cur.push(comp);
            match std::fs::symlink_metadata(&cur) {
                Ok(md) => {
                    if md.file_type().is_symlink() {
                        return Err(STATUS_ACCESS_DENIED);
                    }
                }
                // Missing tail is fine for create modes; the parent
                // chain that exists has been checked.
                Err(_) => break,
            }
        }
        if let Ok(canon) = host.canonicalize() {
            if !canon.starts_with(&self.root_canonical) {
                return Err(STATUS_ACCESS_DENIED);
            }
        }
        Ok(())
    }

    fn open(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() < 2 {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let mode = data[0] & MODE_MASK;
        let share = data[0] & SHARE_MASK;
        if data[0] & !(MODE_MASK | SHARE_MASK) != 0 {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let guest = match std::str::from_utf8(&data[1..]) {
            Ok(g) => g,
            Err(_) => return (STATUS_INVALID_PARAMETER, Vec::new()),
        };
        if self.handles.len() >= MAX_HANDLES {
            return (STATUS_ACCESS_DENIED, Vec::new());
        }
        let host = match self.translate(guest) {
            Ok(p) => p,
            Err(st) => return (st, Vec::new()),
        };
        if host == self.root {
            return (STATUS_FILE_IS_A_DIRECTORY, Vec::new());
        }
        if let Err(st) = self.check_no_symlink_escape(&host) {
            return (st, Vec::new());
        }
        let exists = host.exists();
        if exists && host.is_dir() {
            return (STATUS_FILE_IS_A_DIRECTORY, Vec::new());
        }
        // NT share-mode enforcement against handles this seat
        // holds: new access needs existing share grants, and
        // existing access needs the new handle's share grants.
        for other in self.handles.values() {
            if other.host == host {
                if (wants_read(mode) && other.share & SHARE_READ == 0)
                    || (wants_write(mode) && other.share & SHARE_WRITE == 0)
                    || (wants_read(other.mode) && share & SHARE_READ == 0)
                    || (wants_write(other.mode) && share & SHARE_WRITE == 0)
                {
                    return (STATUS_SHARING_VIOLATION, Vec::new());
                }
            }
        }
        if mode == MODE_READ && !exists {
            return (STATUS_OBJECT_NAME_NOT_FOUND, Vec::new());
        }
        if mode != MODE_READ {
            // Write modes create parent dirs inside the profile,
            // then re-check: creation must not have followed a
            // symlink planted in the chain.
            if let Some(parent) = host.parent() {
                if std::fs::create_dir_all(parent).is_err() {
                    return (STATUS_OBJECT_PATH_NOT_FOUND, Vec::new());
                }
            }
            if let Err(st) = self.check_no_symlink_escape(&host) {
                return (st, Vec::new());
            }
        }
        let mut opts = OpenOptions::new();
        opts.custom_flags(O_NOFOLLOW);
        match mode {
            MODE_READ => {
                opts.read(true);
            }
            MODE_WRITE_TRUNCATE => {
                opts.write(true).create(true).truncate(true);
            }
            MODE_APPEND => {
                opts.write(true).create(true).append(true);
            }
            _ => {
                opts.read(true).write(true).create(true);
            }
        }
        let file = match opts.open(&host) {
            Ok(f) => f,
            Err(e) => {
                return (
                    match e.kind() {
                        std::io::ErrorKind::NotFound => STATUS_OBJECT_NAME_NOT_FOUND,
                        std::io::ErrorKind::PermissionDenied => STATUS_ACCESS_DENIED,
                        _ => STATUS_ACCESS_DENIED,
                    },
                    Vec::new(),
                )
            }
        };
        // Final containment on the real path, after any creation.
        match host.canonicalize() {
            Ok(canon) if canon.starts_with(&self.root_canonical) => {}
            _ => return (STATUS_ACCESS_DENIED, Vec::new()),
        }
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        let handle = self.next_handle;
        self.next_handle = self.next_handle.wrapping_add(1).max(1);
        self.handles.insert(handle, OpenFile { file, mode, share, host });
        let mut reply = Vec::with_capacity(12);
        reply.extend_from_slice(&handle.to_le_bytes());
        reply.extend_from_slice(&size.to_le_bytes());
        (STATUS_OK, reply)
    }

    fn read(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() != 14 {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let handle = u32::from_le_bytes(data[0..4].try_into().unwrap());
        let offset = u64::from_le_bytes(data[4..12].try_into().unwrap());
        let len = u16::from_le_bytes(data[12..14].try_into().unwrap()) as usize;
        if len == 0 || len > READ_CHUNK_MAX {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let open = match self.handles.get_mut(&handle) {
            Some(o) => o,
            None => return (STATUS_INVALID_HANDLE, Vec::new()),
        };
        if open.mode == MODE_WRITE_TRUNCATE || open.mode == MODE_APPEND {
            return (STATUS_ACCESS_DENIED, Vec::new());
        }
        if open.file.seek(SeekFrom::Start(offset)).is_err() {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let mut buf = vec![0u8; len];
        match open.file.read(&mut buf) {
            Ok(n) => {
                buf.truncate(n);
                (STATUS_OK, buf)
            }
            Err(_) => (STATUS_ACCESS_DENIED, Vec::new()),
        }
    }

    fn write(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() < 12 {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let handle = u32::from_le_bytes(data[0..4].try_into().unwrap());
        let offset = u64::from_le_bytes(data[4..12].try_into().unwrap());
        let bytes = &data[12..];
        if bytes.is_empty() || bytes.len() > WRITE_CHUNK_MAX {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let open = match self.handles.get_mut(&handle) {
            Some(o) => o,
            None => return (STATUS_INVALID_HANDLE, Vec::new()),
        };
        if open.mode == MODE_READ {
            return (STATUS_ACCESS_DENIED, Vec::new());
        }
        // Size cap, fail closed: offset writes zero-fill the gap
        // (NT/POSIX semantics), but never past the cap.
        let end = match offset.checked_add(bytes.len() as u64) {
            Some(e) => e,
            None => return (STATUS_INVALID_PARAMETER, Vec::new()),
        };
        if open.mode != MODE_APPEND && end > MAX_FILE_SIZE {
            return (STATUS_DISK_FULL, Vec::new());
        }
        if open.mode == MODE_APPEND {
            let cur = open.file.metadata().map(|m| m.len()).unwrap_or(0);
            if cur + bytes.len() as u64 > MAX_FILE_SIZE {
                return (STATUS_DISK_FULL, Vec::new());
            }
            // Append mode: offset ignored, writes land at EOF.
        } else if open.file.seek(SeekFrom::Start(offset)).is_err() {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        match open.file.write_all(bytes).and_then(|_| open.file.flush()) {
            Ok(()) => (STATUS_OK, (bytes.len() as u32).to_le_bytes().to_vec()),
            Err(_) => (STATUS_ACCESS_DENIED, Vec::new()),
        }
    }

    fn close(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() != 4 {
            return (STATUS_INVALID_PARAMETER, Vec::new());
        }
        let handle = u32::from_le_bytes(data[0..4].try_into().unwrap());
        match self.handles.remove(&handle) {
            Some(_) => (STATUS_OK, Vec::new()),
            None => (STATUS_INVALID_HANDLE, Vec::new()),
        }
    }


    fn guest_path(data: &[u8]) -> Result<&str, i32> {
        std::str::from_utf8(data).map_err(|_| STATUS_INVALID_PARAMETER)
    }

    /// Open-handle gate for delete/rename: any seat handle on the
    /// path without SHARE_DELETE blocks it, NT shape.
    fn delete_share_ok(&self, host: &Path) -> bool {
        self.handles.values().all(|o| o.host != host || o.share & SHARE_DELETE != 0)
    }

    /// List one directory page. Request: start_index u16 LE +
    /// guest path. Reply: next_index u16 LE (0xFFFF = done) +
    /// entries [kind u8, size u64 LE, name_len u8, name]. Sorted
    /// by name so pages are stable; entries that do not fit the
    /// 240-byte slot roll to the next page, never truncated.
    /// Hive files are omitted, same rule as open/stat.
    fn list(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() < 3 { return (STATUS_INVALID_PARAMETER, Vec::new()); }
        let start = u16::from_le_bytes(data[0..2].try_into().unwrap()) as usize;
        let guest = match Self::guest_path(&data[2..]) { Ok(g) => g, Err(st) => return (st, Vec::new()) };
        let host = match self.translate(guest) { Ok(p) => p, Err(st) => return (st, Vec::new()) };
        if let Err(st) = self.check_no_symlink_escape(&host) { return (st, Vec::new()); }
        let md = match std::fs::symlink_metadata(&host) {
            Ok(m) => m,
            Err(_) => return (STATUS_OBJECT_PATH_NOT_FOUND, Vec::new()),
        };
        if !md.is_dir() { return (STATUS_NOT_A_DIRECTORY, Vec::new()); }
        let mut entries: Vec<(String, u8, u64)> = Vec::new();
        let rd = match std::fs::read_dir(&host) { Ok(r) => r, Err(_) => return (STATUS_ACCESS_DENIED, Vec::new()) };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let lower = name.to_ascii_lowercase();
            if lower.starts_with("ntuser.dat") || lower == "usrclass.dat" { continue; }
            if name.len() > 200 { continue; } // cannot fit a slot; named casualty
            let (kind, size) = match e.file_type() {
                Ok(ft) if ft.is_dir() => (KIND_DIR, 0),
                Ok(ft) if ft.is_file() => (KIND_FILE, e.metadata().map(|m| m.len()).unwrap_or(0)),
                _ => (KIND_OTHER, 0),
            };
            entries.push((name, kind, size));
        }
        entries.sort_by(|a, b| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()).then(a.0.cmp(&b.0)));
        if start > entries.len() { return (STATUS_INVALID_PARAMETER, Vec::new()); }
        let mut reply = vec![0u8, 0];
        let mut idx = start;
        while idx < entries.len() {
            let (name, kind, size) = &entries[idx];
            let need = 1 + 8 + 1 + name.len();
            if reply.len() + need > DATA_MAX { break; }
            reply.push(*kind);
            reply.extend_from_slice(&size.to_le_bytes());
            reply.push(name.len() as u8);
            reply.extend_from_slice(name.as_bytes());
            idx += 1;
        }
        if idx == start && start < entries.len() {
            return (STATUS_BUFFER_TOO_SMALL, Vec::new()); // single entry cannot fit
        }
        let next: u16 = if idx >= entries.len() { 0xFFFF } else { idx as u16 };
        reply[0..2].copy_from_slice(&next.to_le_bytes());
        (STATUS_OK, reply)
    }

    /// Delete a file or an empty directory. No recursion: a
    /// non-empty directory is STATUS_DIRECTORY_NOT_EMPTY, the
    /// profile root is never deletable.
    fn delete(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        let guest = match Self::guest_path(data) { Ok(g) => g, Err(st) => return (st, Vec::new()) };
        let host = match self.translate(guest) { Ok(p) => p, Err(st) => return (st, Vec::new()) };
        if host == self.root { return (STATUS_ACCESS_DENIED, Vec::new()); }
        if let Err(st) = self.check_no_symlink_escape(&host) { return (st, Vec::new()); }
        let md = match std::fs::symlink_metadata(&host) {
            Ok(m) => m,
            Err(_) => return (STATUS_OBJECT_NAME_NOT_FOUND, Vec::new()),
        };
        if !self.delete_share_ok(&host) { return (STATUS_SHARING_VIOLATION, Vec::new()); }
        let r = if md.is_dir() { std::fs::remove_dir(&host) } else { std::fs::remove_file(&host) };
        match r {
            Ok(()) => (STATUS_OK, Vec::new()),
            Err(e) if md.is_dir() && e.kind() == std::io::ErrorKind::DirectoryNotEmpty => {
                (STATUS_DIRECTORY_NOT_EMPTY, Vec::new())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (STATUS_OBJECT_NAME_NOT_FOUND, Vec::new()),
            Err(_) => (STATUS_ACCESS_DENIED, Vec::new()),
        }
    }

    /// Rename within the profile. Request: replace byte (0/1) +
    /// src guest path + NUL + dst guest path. Parent of dst must
    /// already exist (NT shape, no implicit mkdir). Replacing a
    /// directory or renaming into own subtree is denied.
    fn rename(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() < 4 || data[0] > 1 { return (STATUS_INVALID_PARAMETER, Vec::new()); }
        let replace = data[0] == 1;
        let body = match Self::guest_path(&data[1..]) { Ok(g) => g, Err(st) => return (st, Vec::new()) };
        let mut parts = body.splitn(2, '\0');
        let (src_g, dst_g) = match (parts.next(), parts.next()) {
            (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() => (a, b),
            _ => return (STATUS_INVALID_PARAMETER, Vec::new()),
        };
        let src = match self.translate(src_g) { Ok(p) => p, Err(st) => return (st, Vec::new()) };
        let dst = match self.translate(dst_g) { Ok(p) => p, Err(st) => return (st, Vec::new()) };
        if src == self.root || dst == self.root || dst.starts_with(&src) {
            return (STATUS_ACCESS_DENIED, Vec::new());
        }
        if let Err(st) = self.check_no_symlink_escape(&src) { return (st, Vec::new()); }
        if let Err(st) = self.check_no_symlink_escape(&dst) { return (st, Vec::new()); }
        let src_md = match std::fs::symlink_metadata(&src) {
            Ok(m) => m,
            Err(_) => return (STATUS_OBJECT_NAME_NOT_FOUND, Vec::new()),
        };
        if !self.delete_share_ok(&src) { return (STATUS_SHARING_VIOLATION, Vec::new()); }
        if let Some(parent) = dst.parent() {
            if !parent.is_dir() { return (STATUS_OBJECT_PATH_NOT_FOUND, Vec::new()); }
        }
        if let Ok(dst_md) = std::fs::symlink_metadata(&dst) {
            if !replace { return (STATUS_OBJECT_NAME_COLLISION, Vec::new()); }
            if dst_md.is_dir() || src_md.is_dir() { return (STATUS_ACCESS_DENIED, Vec::new()); }
            if !self.delete_share_ok(&dst) { return (STATUS_SHARING_VIOLATION, Vec::new()); }
        }
        match std::fs::rename(&src, &dst) {
            Ok(()) => {
                // Keep open-handle path tracking truthful.
                for o in self.handles.values_mut() { if o.host == src { o.host = dst.clone(); } }
                (STATUS_OK, Vec::new())
            }
            Err(_) => (STATUS_ACCESS_DENIED, Vec::new()),
        }
    }

    /// Stat by path. Reply 26 bytes: kind u8, size u64 LE,
    /// modified unix secs u64 LE, created unix secs u64 LE
    /// (0 = unavailable), flags u8 (bit0 = readonly).
    fn stat(&mut self, data: &[u8]) -> (i32, Vec<u8>) {
        let guest = match Self::guest_path(data) { Ok(g) => g, Err(st) => return (st, Vec::new()) };
        let host = match self.translate(guest) { Ok(p) => p, Err(st) => return (st, Vec::new()) };
        if let Err(st) = self.check_no_symlink_escape(&host) { return (st, Vec::new()); }
        let md = match std::fs::symlink_metadata(&host) {
            Ok(m) => m,
            Err(_) => return (STATUS_OBJECT_NAME_NOT_FOUND, Vec::new()),
        };
        let kind = if md.is_dir() { KIND_DIR } else if md.is_file() { KIND_FILE } else { KIND_OTHER };
        let secs = |t: std::io::Result<std::time::SystemTime>| {
            t.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0)
        };
        let mut reply = Vec::with_capacity(26);
        reply.push(kind);
        reply.extend_from_slice(&md.len().to_le_bytes());
        reply.extend_from_slice(&secs(md.modified()).to_le_bytes());
        reply.extend_from_slice(&secs(md.created()).to_le_bytes());
        reply.push(if md.permissions().readonly() { 1 } else { 0 });
        (STATUS_OK, reply)
    }

    /// Seat dispatch entry, same signature as
    /// lx_direct::SeatState::dispatch. Unknown service and
    /// oversize payload fail closed.
    pub fn dispatch(&mut self, service: u32, data: &[u8]) -> (i32, Vec<u8>) {
        if data.len() > DATA_MAX {
            return (STATUS_BUFFER_TOO_SMALL, Vec::new());
        }
        match service {
            SVC_FILE_OPEN => self.open(data),
            SVC_FILE_READ => self.read(data),
            SVC_FILE_WRITE => self.write(data),
            SVC_FILE_CLOSE => self.close(data),
            SVC_FILE_LIST => self.list(data),
            SVC_FILE_DELETE => self.delete(data),
            SVC_FILE_RENAME => self.rename(data),
            SVC_FILE_STAT => self.stat(data),
            _ => (STATUS_NOT_IMPLEMENTED, Vec::new()),
        }
    }
}

/// Case-insensitive ASCII prefix strip: `lower` is `norm`
/// lowercased, `prefix_lower` already lowercase. Returns the
/// remainder of the original-case string. Byte-index safe because
/// to_ascii_lowercase preserves byte length.
fn strip_prefix_ci<'a>(norm: &'a str, lower: &str, prefix_lower: &str) -> Option<&'a str> {
    if lower.starts_with(prefix_lower) {
        Some(&norm[prefix_lower.len()..])
    } else {
        None
    }
}

fn validate_component(comp: &str) -> Result<(), i32> {
    if comp == "." || comp == ".." || comp.len() > 255 {
        return Err(STATUS_ACCESS_DENIED);
    }
    // Windows strips trailing dots/spaces before lookup; a
    // component relying on that is a bypass attempt or a bug.
    if comp.ends_with('.') || comp.ends_with(' ') {
        return Err(STATUS_ACCESS_DENIED);
    }
    // ':' is the ADS separator (file.txt:hidden) and drive marker;
    // the rest are Win32-illegal. Deny, never sanitize.
    if comp
        .chars()
        .any(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') || (c as u32) < 0x20)
    {
        return Err(STATUS_ACCESS_DENIED);
    }
    Ok(())
}

/// Guest-side helper: chunking over a transport. Production
/// transport is lx_direct::call bound to the ring; tests bind the
/// dispatch directly. Either way every payload stays within the
/// 240-byte slot, enforced here and re-checked seat-side.
pub struct FileClient<F: FnMut(u32, &[u8]) -> (i32, Vec<u8>)> {
    transport: F,
}

impl<F: FnMut(u32, &[u8]) -> (i32, Vec<u8>)> FileClient<F> {
    pub fn new(transport: F) -> FileClient<F> {
        FileClient { transport }
    }

    pub fn open(&mut self, mode: u8, guest_path: &str) -> Result<(u32, u64), i32> {
        let mut payload = Vec::with_capacity(1 + guest_path.len());
        payload.push(mode);
        payload.extend_from_slice(guest_path.as_bytes());
        if payload.len() > DATA_MAX {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let (st, reply) = (self.transport)(SVC_FILE_OPEN, &payload);
        if st != STATUS_OK {
            return Err(st);
        }
        if reply.len() != 12 {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let handle = u32::from_le_bytes(reply[0..4].try_into().unwrap());
        let size = u64::from_le_bytes(reply[4..12].try_into().unwrap());
        Ok((handle, size))
    }

    pub fn read_chunk(&mut self, handle: u32, offset: u64, len: usize) -> Result<Vec<u8>, i32> {
        if len == 0 || len > READ_CHUNK_MAX {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let mut payload = Vec::with_capacity(14);
        payload.extend_from_slice(&handle.to_le_bytes());
        payload.extend_from_slice(&offset.to_le_bytes());
        payload.extend_from_slice(&(len as u16).to_le_bytes());
        let (st, reply) = (self.transport)(SVC_FILE_READ, &payload);
        if st != STATUS_OK {
            return Err(st);
        }
        Ok(reply)
    }

    pub fn write_chunk(&mut self, handle: u32, offset: u64, bytes: &[u8]) -> Result<usize, i32> {
        if bytes.is_empty() || bytes.len() > WRITE_CHUNK_MAX {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let mut payload = Vec::with_capacity(12 + bytes.len());
        payload.extend_from_slice(&handle.to_le_bytes());
        payload.extend_from_slice(&offset.to_le_bytes());
        payload.extend_from_slice(bytes);
        let (st, reply) = (self.transport)(SVC_FILE_WRITE, &payload);
        if st != STATUS_OK {
            return Err(st);
        }
        if reply.len() != 4 {
            return Err(STATUS_INVALID_PARAMETER);
        }
        Ok(u32::from_le_bytes(reply[0..4].try_into().unwrap()) as usize)
    }

    pub fn close(&mut self, handle: u32) -> Result<(), i32> {
        let (st, _) = (self.transport)(SVC_FILE_CLOSE, &handle.to_le_bytes());
        if st != STATUS_OK {
            return Err(st);
        }
        Ok(())
    }


    /// Open with NT share-mode bits ORed into the mode byte.
    pub fn open_shared(&mut self, mode: u8, share: u8, guest_path: &str) -> Result<(u32, u64), i32> {
        self.open(mode | (share & SHARE_MASK), guest_path)
    }

    /// List a whole directory, paging over the ring slot.
    /// Returns (name, kind, size) sorted by name.
    pub fn list_all(&mut self, guest_path: &str) -> Result<Vec<(String, u8, u64)>, i32> {
        let mut out = Vec::new();
        let mut start: u16 = 0;
        loop {
            let mut payload = Vec::with_capacity(2 + guest_path.len());
            payload.extend_from_slice(&start.to_le_bytes());
            payload.extend_from_slice(guest_path.as_bytes());
            if payload.len() > DATA_MAX { return Err(STATUS_INVALID_PARAMETER); }
            let (st, reply) = (self.transport)(SVC_FILE_LIST, &payload);
            if st != STATUS_OK { return Err(st); }
            if reply.len() < 2 { return Err(STATUS_INVALID_PARAMETER); }
            let next = u16::from_le_bytes(reply[0..2].try_into().unwrap());
            let mut i = 2;
            while i < reply.len() {
                if i + 10 > reply.len() { return Err(STATUS_INVALID_PARAMETER); }
                let kind = reply[i];
                let size = u64::from_le_bytes(reply[i+1..i+9].try_into().unwrap());
                let nlen = reply[i+9] as usize;
                if i + 10 + nlen > reply.len() { return Err(STATUS_INVALID_PARAMETER); }
                let name = String::from_utf8_lossy(&reply[i+10..i+10+nlen]).into_owned();
                out.push((name, kind, size));
                i += 10 + nlen;
            }
            if next == 0xFFFF { return Ok(out); }
            if next <= start { return Err(STATUS_INVALID_PARAMETER); } // no progress = broken seat
            start = next;
        }
    }

    pub fn delete(&mut self, guest_path: &str) -> Result<(), i32> {
        if guest_path.len() > DATA_MAX { return Err(STATUS_INVALID_PARAMETER); }
        let (st, _) = (self.transport)(SVC_FILE_DELETE, guest_path.as_bytes());
        if st == STATUS_OK { Ok(()) } else { Err(st) }
    }

    pub fn rename(&mut self, src: &str, dst: &str, replace: bool) -> Result<(), i32> {
        let mut payload = vec![replace as u8];
        payload.extend_from_slice(src.as_bytes());
        payload.push(0);
        payload.extend_from_slice(dst.as_bytes());
        if payload.len() > DATA_MAX { return Err(STATUS_INVALID_PARAMETER); }
        let (st, _) = (self.transport)(SVC_FILE_RENAME, &payload);
        if st == STATUS_OK { Ok(()) } else { Err(st) }
    }

    /// (kind, size, modified_secs, created_secs, readonly)
    pub fn stat(&mut self, guest_path: &str) -> Result<(u8, u64, u64, u64, bool), i32> {
        if guest_path.len() > DATA_MAX { return Err(STATUS_INVALID_PARAMETER); }
        let (st, reply) = (self.transport)(SVC_FILE_STAT, guest_path.as_bytes());
        if st != STATUS_OK { return Err(st); }
        if reply.len() != 26 { return Err(STATUS_INVALID_PARAMETER); }
        Ok((reply[0],
            u64::from_le_bytes(reply[1..9].try_into().unwrap()),
            u64::from_le_bytes(reply[9..17].try_into().unwrap()),
            u64::from_le_bytes(reply[17..25].try_into().unwrap()),
            reply[25] & 1 != 0))
    }

    /// Whole-file read via chunks. Short read / empty chunk = EOF.
    pub fn read_all(&mut self, guest_path: &str) -> Result<Vec<u8>, i32> {
        let (handle, size) = self.open(MODE_READ, guest_path)?;
        let mut out = Vec::with_capacity(size.min(MAX_FILE_SIZE) as usize);
        let mut result = Ok(());
        loop {
            match self.read_chunk(handle, out.len() as u64, READ_CHUNK_MAX) {
                Ok(chunk) => {
                    if chunk.is_empty() {
                        break;
                    }
                    out.extend_from_slice(&chunk);
                    if out.len() as u64 >= size && size != 0 {
                        break;
                    }
                }
                Err(st) => {
                    result = Err(st);
                    break;
                }
            }
        }
        let _ = self.close(handle);
        result.map(|_| out)
    }

    /// Whole-file write (truncate) via chunks. Close attempted
    /// even when a chunk fails.
    pub fn write_all(&mut self, guest_path: &str, bytes: &[u8]) -> Result<(), i32> {
        let (handle, _) = self.open(MODE_WRITE_TRUNCATE, guest_path)?;
        let mut result = Ok(());
        let mut offset = 0usize;
        while offset < bytes.len() {
            let end = (offset + WRITE_CHUNK_MAX).min(bytes.len());
            match self.write_chunk(handle, offset as u64, &bytes[offset..end]) {
                Ok(n) if n == end - offset => offset = end,
                Ok(_) => {
                    result = Err(STATUS_ACCESS_DENIED);
                    break;
                }
                Err(st) => {
                    result = Err(st);
                    break;
                }
            }
        }
        let _ = self.close(handle);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn fixture(name: &str) -> (FileService, PathBuf) {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let base = std::env::temp_dir().join(format!(
            "lx-files-test-{}-{name}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("root/users/mikal");
        let svc = FileService::new(root).unwrap();
        (svc, base)
    }

    fn client(svc: &mut FileService) -> FileClient<impl FnMut(u32, &[u8]) -> (i32, Vec<u8>) + '_> {
        FileClient::new(move |service, data| svc.dispatch(service, data))
    }

    #[test]
    fn real_bytes_round_trip_chunked() {
        let (mut svc, base) = fixture("roundtrip");
        // 1000 binary bytes: forces multiple write/read chunks.
        let bytes: Vec<u8> = (0..1000u32).map(|i| (i % 256) as u8).collect();
        {
            let mut c = client(&mut svc);
            c.write_all(r"C:\users\mikal\Documents\save.bin", &bytes)
                .unwrap();
            let back = c.read_all(r"C:\users\mikal\Documents\save.bin").unwrap();
            assert_eq!(back, bytes);
        }
        // Same single copy on the Linux side, byte for byte.
        let on_disk =
            std::fs::read(base.join("root/users/mikal/Documents/save.bin")).unwrap();
        assert_eq!(on_disk, bytes);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn path_forms_hit_same_file() {
        let (mut svc, base) = fixture("forms");
        {
            let mut c = client(&mut svc);
            c.write_all(r"C:\users\mikal\Desktop\note.txt", b"OliverTree")
                .unwrap();
            // Case-insensitive prefix, junction target form, and
            // forward slashes all land on the one copy.
            assert_eq!(
                c.read_all(r"c:\USERS\MIKAL\Desktop\note.txt").unwrap(),
                b"OliverTree"
            );
            assert_eq!(
                c.read_all(r"\\10.0.2.4\qemu\Desktop\note.txt").unwrap(),
                b"OliverTree"
            );
            assert_eq!(
                c.read_all("C:/users/mikal/Desktop/note.txt").unwrap(),
                b"OliverTree"
            );
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn traversal_and_out_of_scope_denied() {
        let (mut svc, base) = fixture("traversal");
        let denied = [
            r"C:\users\mikal\..\..\etc\passwd",
            r"C:\users\mikal\Documents\..\..\..\escape.txt",
            r"C:\Windows\System32\evil.dll",
            r"C:\users\other\Documents\a.txt",
            r"C:\users\mikalx\a.txt",
            r"D:\users\mikal\a.txt",
            r"\\10.0.2.4\qemux\a.txt",
            r"\\evil\share\a.txt",
            r"C:\users\mikal\Documents\a.txt:hidden",
            r"C:\users\mikal\Documents\a.txt.",
            r"C:\users\mikal\Documents\a.txt ",
            r"C:\users\mikal\.\Documents\a.txt",
        ];
        for path in denied {
            let mut payload = vec![MODE_WRITE_TRUNCATE];
            payload.extend_from_slice(path.as_bytes());
            let (st, _) = svc.dispatch(SVC_FILE_OPEN, &payload);
            assert_ne!(st, STATUS_OK, "must deny {path}");
        }
        // Relative path: ambiguous, invalid parameter.
        let mut payload = vec![MODE_READ];
        payload.extend_from_slice(br"Documents\a.txt");
        let (st, _) = svc.dispatch(SVC_FILE_OPEN, &payload);
        assert_eq!(st, STATUS_INVALID_PARAMETER);
        // Nothing escaped: no file outside the profile root.
        assert!(!base.join("escape.txt").exists());
        assert!(!base.join("root/etc").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn symlink_escape_denied() {
        let (mut svc, base) = fixture("symlink");
        let outside = base.join("outside-secret.txt");
        std::fs::write(&outside, b"secret").unwrap();
        let link = base.join("root/users/mikal/Documents");
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&base, &link).unwrap();
        let mut c = client(&mut svc);
        // Directory-component symlink escape.
        assert_eq!(
            c.read_all(r"C:\users\mikal\Documents\outside-secret.txt"),
            Err(STATUS_ACCESS_DENIED)
        );
        // Final-component symlink.
        std::os::unix::fs::symlink(
            &outside,
            base.join("root/users/mikal/link.txt"),
        )
        .unwrap();
        assert_eq!(
            c.read_all(r"C:\users\mikal\link.txt"),
            Err(STATUS_ACCESS_DENIED)
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn hive_files_denied_like_junctions() {
        let (mut svc, base) = fixture("hive");
        std::fs::write(base.join("root/users/mikal/NTUSER.DAT"), b"hive").unwrap();
        let mut c = client(&mut svc);
        assert_eq!(
            c.read_all(r"C:\users\mikal\NTUSER.DAT"),
            Err(STATUS_ACCESS_DENIED)
        );
        assert_eq!(
            c.write_all(r"C:\users\mikal\ntuser.dat", b"x"),
            Err(STATUS_ACCESS_DENIED)
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn handle_discipline_fails_closed() {
        let (mut svc, base) = fixture("handles");
        {
            let mut c = client(&mut svc);
            c.write_all(r"C:\users\mikal\a.txt", b"hello").unwrap();
            // Unknown handle on every op.
            assert_eq!(c.read_chunk(9999, 0, 4), Err(STATUS_INVALID_HANDLE));
            assert_eq!(c.write_chunk(9999, 0, b"x"), Err(STATUS_INVALID_HANDLE));
            assert_eq!(c.close(9999), Err(STATUS_INVALID_HANDLE));
            // Write to a read handle denied; read from write denied.
            let (h, size) = c.open(MODE_READ, r"C:\users\mikal\a.txt").unwrap();
            assert_eq!(size, 5);
            assert_eq!(c.write_chunk(h, 0, b"x"), Err(STATUS_ACCESS_DENIED));
            c.close(h).unwrap();
            assert_eq!(c.close(h), Err(STATUS_INVALID_HANDLE)); // double close
            let (h, _) = c.open(MODE_APPEND, r"C:\users\mikal\a.txt").unwrap();
            assert_eq!(c.read_chunk(h, 0, 4), Err(STATUS_ACCESS_DENIED));
            c.close(h).unwrap();
            // Missing file, directory open.
            assert_eq!(
                c.open(MODE_READ, r"C:\users\mikal\missing.txt"),
                Err(STATUS_OBJECT_NAME_NOT_FOUND)
            );
            assert_eq!(
                c.open(MODE_READ, r"C:\users\mikal"),
                Err(STATUS_FILE_IS_A_DIRECTORY)
            );
        }
        // Unknown service + oversize payload fail closed.
        let (st, _) = svc.dispatch(4242, b"x");
        assert_eq!(st, STATUS_NOT_IMPLEMENTED);
        let (st, _) = svc.dispatch(SVC_FILE_OPEN, &vec![0u8; DATA_MAX + 1]);
        assert_eq!(st, STATUS_BUFFER_TOO_SMALL);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn append_offset_and_eof_semantics() {
        let (mut svc, base) = fixture("append");
        let mut c = client(&mut svc);
        c.write_all(r"C:\users\mikal\log.txt", b"abc").unwrap();
        // Append ignores offset, lands at EOF.
        let (h, _) = c.open(MODE_APPEND, r"C:\users\mikal\log.txt").unwrap();
        c.write_chunk(h, 0, b"def").unwrap();
        c.close(h).unwrap();
        assert_eq!(c.read_all(r"C:\users\mikal\log.txt").unwrap(), b"abcdef");
        // Offset write zero-fills the gap; EOF read is empty OK.
        let (h, _) = c.open(MODE_READ_WRITE, r"C:\users\mikal\log.txt").unwrap();
        c.write_chunk(h, 8, b"z").unwrap();
        assert_eq!(c.read_chunk(h, 6, 3).unwrap(), vec![0, 0, b'z']);
        assert_eq!(c.read_chunk(h, 100, 4).unwrap(), Vec::<u8>::new());
        c.close(h).unwrap();
        let _ = std::fs::remove_dir_all(&base);
    }
    #[test]
    fn list_pages_sorted_and_hides_hives() {
        let (mut svc, base) = fixture("list");
        {
            let mut c = client(&mut svc);
            for i in 0..30 {
                c.write_all(&format!(r"C:\users\mikal\Documents\f{i:02}.txt"), b"x").unwrap();
            }
            c.write_all(r"C:\users\mikal\Documents\sub\a.txt", b"yy").unwrap();
        }
        std::fs::write(base.join("root/users/mikal/Documents/NTUSER.DAT"), b"h").unwrap();
        std::os::unix::fs::symlink("/etc", base.join("root/users/mikal/Documents/linkdir")).unwrap();
        let mut c = client(&mut svc);
        let entries = c.list_all(r"C:\users\mikal\Documents").unwrap();
        assert_eq!(entries.len(), 32); // 30 files + sub + linkdir, hive omitted
        assert_eq!(entries[0].0, "f00.txt");
        assert!(entries.iter().all(|e| e.0 != "NTUSER.DAT"));
        let sub = entries.iter().find(|e| e.0 == "sub").unwrap();
        assert_eq!(sub.1, KIND_DIR);
        let link = entries.iter().find(|e| e.0 == "linkdir").unwrap();
        assert_eq!(link.1, KIND_OTHER);
        assert_eq!(c.list_all(r"C:\users\mikal\Documents\f00.txt"), Err(STATUS_NOT_A_DIRECTORY));
        assert_eq!(c.list_all(r"C:\users\mikal\Nope"), Err(STATUS_OBJECT_PATH_NOT_FOUND));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn delete_file_empty_dir_and_refusals() {
        let (mut svc, base) = fixture("delete");
        let mut c = client(&mut svc);
        c.write_all(r"C:\users\mikal\a.txt", b"hello").unwrap();
        c.write_all(r"C:\users\mikal\keep\b.txt", b"x").unwrap();
        c.delete(r"C:\users\mikal\a.txt").unwrap();
        assert_eq!(c.read_all(r"C:\users\mikal\a.txt"), Err(STATUS_OBJECT_NAME_NOT_FOUND));
        assert_eq!(c.delete(r"C:\users\mikal\a.txt"), Err(STATUS_OBJECT_NAME_NOT_FOUND));
        assert_eq!(c.delete(r"C:\users\mikal\keep"), Err(STATUS_DIRECTORY_NOT_EMPTY));
        assert_eq!(c.delete(r"C:\users\mikal"), Err(STATUS_ACCESS_DENIED));
        assert_eq!(c.delete(r"C:\users\mikal\..\mikal\keep\b.txt"), Err(STATUS_ACCESS_DENIED));
        c.delete(r"C:\users\mikal\keep\b.txt").unwrap();
        c.delete(r"C:\users\mikal\keep").unwrap(); // now empty
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn rename_collision_replace_and_subtree() {
        let (mut svc, base) = fixture("rename");
        let mut c = client(&mut svc);
        c.write_all(r"C:\users\mikal\a.txt", b"aaa").unwrap();
        c.write_all(r"C:\users\mikal\b.txt", b"bbb").unwrap();
        c.write_all(r"C:\users\mikal\dir\c.txt", b"ccc").unwrap();
        assert_eq!(c.rename(r"C:\users\mikal\a.txt", r"C:\users\mikal\b.txt", false),
                   Err(STATUS_OBJECT_NAME_COLLISION));
        c.rename(r"C:\users\mikal\a.txt", r"C:\users\mikal\b.txt", true).unwrap();
        assert_eq!(c.read_all(r"C:\users\mikal\b.txt").unwrap(), b"aaa");
        c.rename(r"C:\users\mikal\b.txt", r"C:\users\mikal\dir\moved.txt", false).unwrap();
        assert_eq!(c.read_all(r"C:\users\mikal\dir\moved.txt").unwrap(), b"aaa");
        assert_eq!(c.rename(r"C:\users\mikal\dir", r"C:\users\mikal\dir\inner", false),
                   Err(STATUS_ACCESS_DENIED));
        assert_eq!(c.rename(r"C:\users\mikal\missing.txt", r"C:\users\mikal\x.txt", false),
                   Err(STATUS_OBJECT_NAME_NOT_FOUND));
        assert_eq!(c.rename(r"C:\users\mikal\dir\c.txt", r"C:\users\mikal\nope\x.txt", false),
                   Err(STATUS_OBJECT_PATH_NOT_FOUND));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn stat_file_dir_missing_hive() {
        let (mut svc, base) = fixture("stat");
        let mut c = client(&mut svc);
        c.write_all(r"C:\users\mikal\Documents\s.bin", &[7u8; 123]).unwrap();
        let (kind, size, mtime, _, ro) = c.stat(r"C:\users\mikal\Documents\s.bin").unwrap();
        assert_eq!((kind, size, ro), (KIND_FILE, 123, false));
        assert!(mtime > 1_700_000_000);
        let (kind, _, _, _, _) = c.stat(r"C:\users\mikal\Documents").unwrap();
        assert_eq!(kind, KIND_DIR);
        let (kind, _, _, _, _) = c.stat(r"C:\users\mikal").unwrap();
        assert_eq!(kind, KIND_DIR);
        assert_eq!(c.stat(r"C:\users\mikal\missing"), Err(STATUS_OBJECT_NAME_NOT_FOUND));
        assert_eq!(c.stat(r"C:\users\mikal\NTUSER.DAT"), Err(STATUS_ACCESS_DENIED));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn share_modes_enforced() {
        let (mut svc, base) = fixture("share");
        let mut c = client(&mut svc);
        c.write_all(r"C:\users\mikal\s.txt", b"data").unwrap();
        // Exclusive read blocks second read.
        let (h1, _) = c.open(MODE_READ, r"C:\users\mikal\s.txt").unwrap();
        assert_eq!(c.open(MODE_READ, r"C:\users\mikal\s.txt"), Err(STATUS_SHARING_VIOLATION));
        assert_eq!(c.delete(r"C:\users\mikal\s.txt"), Err(STATUS_SHARING_VIOLATION));
        c.close(h1).unwrap();
        // Shared read allows read, blocks write and delete.
        let (h1, _) = c.open_shared(MODE_READ, SHARE_READ, r"C:\users\mikal\s.txt").unwrap();
        let (h2, _) = c.open_shared(MODE_READ, SHARE_READ, r"C:\users\mikal\s.txt").unwrap();
        assert_eq!(c.open_shared(MODE_READ_WRITE, SHARE_ALL, r"C:\users\mikal\s.txt"),
                   Err(STATUS_SHARING_VIOLATION));
        assert_eq!(c.delete(r"C:\users\mikal\s.txt"), Err(STATUS_SHARING_VIOLATION));
        c.close(h1).unwrap(); c.close(h2).unwrap();
        // Share-all read-write allows writer; delete needs SHARE_DELETE grant.
        let (h1, _) = c.open_shared(MODE_READ_WRITE, SHARE_ALL, r"C:\users\mikal\s.txt").unwrap();
        let (h2, _) = c.open_shared(MODE_APPEND, SHARE_ALL, r"C:\users\mikal\s.txt").unwrap();
        c.write_chunk(h2, 0, b"!").unwrap();
        c.close(h2).unwrap();
        c.delete(r"C:\users\mikal\s.txt").unwrap(); // h1 grants SHARE_DELETE
        c.close(h1).unwrap();
        let _ = std::fs::remove_dir_all(&base);
    }

}
