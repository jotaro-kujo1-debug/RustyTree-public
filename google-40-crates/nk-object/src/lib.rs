#![no_std]

use core::sync::atomic::{AtomicU32, Ordering};
use nk_ntabi::{Handle, NtStatus};
use nk_security::{se_access_check, AccessMask, GenericMapping, SecurityDescriptor, Token};

pub const MAX_OBJECT_NAME_LEN: usize = 128;
pub const MAX_OBJECTS: usize = 1024;
pub const MAX_DIR_CHILDREN: usize = 64;
pub const MAX_HANDLE_ENTRIES: usize = 1024;
pub const MAX_SYMLINK_DEPTH: usize = 8;

/// Built-in NT Object Types (`OBJECT_TYPE`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectTypeKind {
    Directory = 1,
    SymbolicLink = 2,
    Event = 3,
    Mutant = 4,
    Semaphore = 5,
    Section = 6,
    Process = 7,
    Thread = 8,
    Token = 9,
    File = 10,
    Key = 11,
    AlpcPort = 12,
}

impl ObjectTypeKind {
    pub const fn generic_mapping(self) -> GenericMapping {
        GenericMapping {
            generic_read: AccessMask(AccessMask::READ_CONTROL.0 | 0x0001),
            generic_write: AccessMask(AccessMask::READ_CONTROL.0 | 0x0002),
            generic_execute: AccessMask(AccessMask::READ_CONTROL.0 | AccessMask::SYNCHRONIZE.0),
            generic_all: AccessMask(AccessMask::STANDARD_RIGHTS_ALL.0 | 0xFFFF),
        }
    }
}

/// Inline fixed-capacity UTF-16LE name buffer for `#![no_std]` kernel objects.
#[derive(Clone, Copy)]
pub struct ObjectName {
    pub units: [u16; MAX_OBJECT_NAME_LEN],
    pub len: usize,
}

impl ObjectName {
    pub const fn empty() -> Self {
        Self {
            units: [0; MAX_OBJECT_NAME_LEN],
            len: 0,
        }
    }

    pub fn from_ascii(s: &[u8]) -> Result<Self, NtStatus> {
        if s.len() > MAX_OBJECT_NAME_LEN {
            return Err(NtStatus::STATUS_OBJECT_NAME_INVALID);
        }
        let mut out = Self::empty();
        for (i, &b) in s.iter().enumerate() {
            out.units[i] = u16::from(b);
        }
        out.len = s.len();
        Ok(out)
    }

    pub fn from_utf16(slice: &[u16]) -> Result<Self, NtStatus> {
        if slice.len() > MAX_OBJECT_NAME_LEN {
            return Err(NtStatus::STATUS_OBJECT_NAME_INVALID);
        }
        let mut out = Self::empty();
        out.units[..slice.len()].copy_from_slice(slice);
        out.len = slice.len();
        Ok(out)
    }

    #[inline]
    pub fn as_slice(&self) -> &[u16] {
        &self.units[..self.len]
    }

    /// Case-insensitive ASCII-range UTF-16 comparison matching Windows `OBJ_CASE_INSENSITIVE`.
    pub fn eq_ignore_case(&self, other: &[u16]) -> bool {
        if self.len != other.len {
            return false;
        }
        for i in 0..self.len {
            let a = self.units[i];
            let b = other[i];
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
            if al != bl {
                return false;
            }
        }
        true
    }
}

/// Object-specific payload stored inside the Object Manager table.
#[derive(Clone, Copy)]
pub enum ObjectBody {
    Directory {
        children: [Option<u32>; MAX_DIR_CHILDREN],
        child_count: usize,
    },
    SymbolicLink {
        target: ObjectName,
    },
    /// External subsystem ID (e.g., index into `Executive` event/mutant table or `Mm` section ID).
    SubsystemRef {
        subsystem_id: u32,
    },
}

/// `OBJECT_HEADER` + payload managed by `ObjectManager`.
pub struct ObjectEntry {
    pub id: u32,
    pub kind: ObjectTypeKind,
    pub name: ObjectName,
    pub parent_dir_id: Option<u32>,
    pub pointer_count: AtomicU32,
    pub handle_count: AtomicU32,
    pub permanent: bool,
    pub security: SecurityDescriptor,
    pub body: ObjectBody,
}

impl ObjectEntry {
    pub fn ref_object(&self) {
        self.pointer_count.fetch_add(1, Ordering::AcqRel);
    }

    /// Decrements `pointer_count`; returns `true` when object should be freed.
    pub fn deref_object(&self) -> bool {
        let prev = self.pointer_count.fetch_sub(1, Ordering::AcqRel);
        prev == 1 && !self.permanent
    }
}

/// Entry inside a per-process Handle Table (`HANDLE_TABLE_ENTRY`).
#[derive(Debug, Clone, Copy)]
pub struct HandleTableEntry {
    pub object_id: u32,
    pub granted_access: AccessMask,
    pub inherit: bool,
}

/// Per-process Handle Table (`EPROCESS::ObjectTable`).
pub struct HandleTable {
    entries: [Option<HandleTableEntry>; MAX_HANDLE_ENTRIES],
}

impl HandleTable {
    pub const fn new() -> Self {
        Self {
            entries: [None; MAX_HANDLE_ENTRIES],
        }
    }

    pub fn insert(&mut self, entry: HandleTableEntry) -> Result<Handle, NtStatus> {
        for (idx, slot) in self.entries.iter_mut().enumerate() {
            if slot.is_none() {
                *slot = Some(entry);
                return Ok(Handle(((idx as u64) + 1) << 2));
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    pub fn lookup(&self, handle: Handle) -> Result<HandleTableEntry, NtStatus> {
        if handle.0 == 0 || (handle.0 & 0x3) != 0 {
            return Err(NtStatus::STATUS_INVALID_HANDLE);
        }
        let idx = ((handle.0 >> 2) - 1) as usize;
        self.entries
            .get(idx)
            .and_then(|e| *e)
            .ok_or(NtStatus::STATUS_INVALID_HANDLE)
    }

    pub fn remove(&mut self, handle: Handle) -> Result<HandleTableEntry, NtStatus> {
        if handle.0 == 0 || (handle.0 & 0x3) != 0 {
            return Err(NtStatus::STATUS_INVALID_HANDLE);
        }
        let idx = ((handle.0 >> 2) - 1) as usize;
        let slot = self.entries.get_mut(idx).ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
        slot.take().ok_or(NtStatus::STATUS_INVALID_HANDLE)
    }
}

/// Central NT Object Manager (`Ob`) managing the root namespace `\`, directories, symlinks, and objects.
pub struct ObjectManager {
    objects: [Option<ObjectEntry>; MAX_OBJECTS],
    next_id: u32,
    pub root_dir_id: u32,
}

impl ObjectManager {
    pub fn new() -> Self {
        let mut mgr = Self {
            objects: [const { None }; MAX_OBJECTS],
            next_id: 1,
            root_dir_id: 0,
        };
        // Object ID 1 is always the root namespace directory `\`
        let root_id = mgr
            .create_directory(None, ObjectName::from_ascii(b"\\").unwrap(), true)
            .expect("root dir");
        mgr.root_dir_id = root_id;

        // Standard Windows Object Manager directories
        let _ = mgr.create_directory(
            Some(root_id),
            ObjectName::from_ascii(b"BaseNamedObjects").unwrap(),
            true,
        );
        let _ = mgr.create_directory(
            Some(root_id),
            ObjectName::from_ascii(b"Device").unwrap(),
            true,
        );
        let _ = mgr.create_directory(
            Some(root_id),
            ObjectName::from_ascii(b"KnownDlls").unwrap(),
            true,
        );
        let _ = mgr.create_directory(
            Some(root_id),
            ObjectName::from_ascii(b"Sessions").unwrap(),
            true,
        );
        let global_dir = mgr
            .create_directory(
                Some(root_id),
                ObjectName::from_ascii(b"Global??").unwrap(),
                true,
            )
            .unwrap();
        let _ = mgr.create_symbolic_link(
            Some(root_id),
            ObjectName::from_ascii(b"??").unwrap(),
            ObjectName::from_ascii(b"\\Global??").unwrap(),
            true,
        );
        let _ = mgr.create_symbolic_link(
            Some(global_dir),
            ObjectName::from_ascii(b"C:").unwrap(),
            ObjectName::from_ascii(b"\\Device\\HarddiskVolume1").unwrap(),
            true,
        );

        mgr
    }

    fn alloc_object(&mut self, mut entry: ObjectEntry) -> Result<u32, NtStatus> {
        let id = self.next_id;
        for slot in &mut self.objects {
            if slot.is_none() {
                entry.id = id;
                *slot = Some(entry);
                self.next_id += 1;
                return Ok(id);
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    pub fn get_object(&self, id: u32) -> Option<&ObjectEntry> {
        self.objects.iter().flatten().find(|o| o.id == id)
    }

    fn get_object_mut(&mut self, id: u32) -> Option<&mut ObjectEntry> {
        self.objects.iter_mut().flatten().find(|o| o.id == id)
    }

    fn attach_to_directory(&mut self, dir_id: u32, child_id: u32) -> Result<(), NtStatus> {
        let dir = self
            .get_object_mut(dir_id)
            .ok_or(NtStatus::STATUS_OBJECT_PATH_NOT_FOUND)?;
        match &mut dir.body {
            ObjectBody::Directory {
                children,
                child_count,
            } => {
                if *child_count >= MAX_DIR_CHILDREN {
                    return Err(NtStatus::STATUS_NO_MEMORY);
                }
                children[*child_count] = Some(child_id);
                *child_count += 1;
                Ok(())
            }
            _ => Err(NtStatus::STATUS_OBJECT_PATH_NOT_FOUND),
        }
    }

    pub fn create_directory(
        &mut self,
        parent_dir: Option<u32>,
        name: ObjectName,
        permanent: bool,
    ) -> Result<u32, NtStatus> {
        let id = self.alloc_object(ObjectEntry {
            id: 0,
            kind: ObjectTypeKind::Directory,
            name,
            parent_dir_id: parent_dir,
            pointer_count: AtomicU32::new(1),
            handle_count: AtomicU32::new(0),
            permanent,
            security: SecurityDescriptor::permissive_default(),
            body: ObjectBody::Directory {
                children: [None; MAX_DIR_CHILDREN],
                child_count: 0,
            },
        })?;
        if let Some(pid) = parent_dir {
            self.attach_to_directory(pid, id)?;
        }
        Ok(id)
    }

    pub fn create_symbolic_link(
&mut self,
parent_dir: Option,
name: ObjectName,
target: ObjectName,
permanent: bool,
) -> Result<u32, NtStatus> {
let id = self.alloc_object(ObjectEntry {
id: 0,
kind: ObjectTypeKind::SymbolicLink,
name,
parent_dir_id: parent_dir,
pointer_count: AtomicU32::new(1),
handle_count: AtomicU32::new(0),
permanent,
security: SecurityDescriptor::permissive_default(),
body: ObjectBody::SymbolicLink { target },
})?;
if let Some(pid) = parent_dir {
self.attach_to_directory(pid, id)?;
}
Ok(id)
}
pub fn insert_subsystem_object(
&mut self,
kind: ObjectTypeKind,
parent_dir: Option,
name: ObjectName,
subsystem_id: u32,
security: SecurityDescriptor,
) -> Result<u32, NtStatus> {
if let Some(pid) = parent_dir {
if name.len > 0 && self.lookup_child(pid, name.as_slice()).is_some() {
return Err(NtStatus::STATUS_OBJECT_NAME_COLLISION);
}
}
let id = self.alloc_object(ObjectEntry {
id: 0,
kind,
name,
parent_dir_id: parent_dir,
pointer_count: AtomicU32::new(1),
handle_count: AtomicU32::new(0),
permanent: false,
security,
body: ObjectBody::SubsystemRef { subsystem_id },
})?;
if let Some(pid) = parent_dir {
self.attach_to_directory(pid, id)?;
}
Ok(id)
}
fn lookup_child(&self, dir_id: u32, segment: &[u16]) -> Option {
let dir = self.get_object(dir_id)?;
let ObjectBody::Directory {
children,
child_count,
} = &dir.body
else {
return None;
};
for child_id in children[..*child_count].iter().flatten() {
if let Some(child) = self.get_object(*child_id) {
if child.name.eq_ignore_case(segment) {
return Some(*child_id);
}
}
}
None
}
/// Resolves a full namespace path (e.g. \BaseNamedObjects\MyEvent or \??\C:\Windows)
/// following symbolic links up to MAX_SYMLINK_DEPTH.
pub fn lookup_path(&self, root_override: Option, path: &[u16]) -> Result<u32, NtStatus> {
let mut active_path = ObjectName::from_utf16(path)?;
let mut start_dir = root_override.unwrap_or(self.root_dir_id);
for _symlink_hop in 0..MAX_SYMLINK_DEPTH {
let slice = active_path.as_slice();
if slice.is_empty() {
return Err(NtStatus::STATUS_OBJECT_NAME_INVALID);
}
let mut cursor = if slice[0] == b'\' as u16 {
start_dir = self.root_dir_id;
1
} else {
0
};
let mut current_id = start_dir;
let mut redirected = false;
while cursor < slice.len() {
// Skip repeated backslashes
while cursor < slice.len() && slice[cursor] == b'\' as u16 {
cursor += 1;
}
if cursor >= slice.len() {
break;
}
let seg_start = cursor;
while cursor < slice.len() && slice[cursor] != b'\' as u16 {
cursor += 1;
}
let segment = &slice[seg_start..cursor];
let next_id = self
.lookup_child(current_id, segment)
.ok_or(NtStatus::STATUS_OBJECT_NAME_NOT_FOUND)?;
let obj = self
.get_object(next_id)
.ok_or(NtStatus::STATUS_OBJECT_NAME_NOT_FOUND)?;
if let ObjectBody::SymbolicLink { target } = obj.body {
// Build target + remaining_tail and restart traversal
let mut combined = ObjectName::empty();
let t_slice = target.as_slice();
let rem = &slice[cursor..];
if t_slice.len() + rem.len() > MAX_OBJECT_NAME_LEN {
return Err(NtStatus::STATUS_OBJECT_NAME_INVALID);
}
combined.units[..t_slice.len()].copy_from_slice(t_slice);
combined.units[t_slice.len()..t_slice.len() + rem.len()].copy_from_slice(rem);
combined.len = t_slice.len() + rem.len();
active_path = combined;
redirected = true;
break;
}
current_id = next_id;
}
if !redirected {
return Ok(current_id);
}
}
Err(NtStatus::STATUS_OBJECT_PATH_NOT_FOUND)
}
/// ObOpenObjectById: performs SeAccessCheck and inserts a new handle into table.
pub fn open_handle(
&self,
table: &mut HandleTable,
object_id: u32,
token: &Token,
desired_access: AccessMask,
inherit: bool,
) -> Result<Handle, NtStatus> {
let obj = self
.get_object(object_id)
.ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
let granted = se_access_check(
&obj.security,
token,
desired_access,
&obj.kind.generic_mapping(),
)?;
obj.ref_object();
obj.handle_count.fetch_add(1, Ordering::AcqRel);
table.insert(HandleTableEntry {
object_id,
granted_access: granted,
inherit,
})
}
/// ObCloseHandle: removes handle from table and decrements handle/pointer refcounts.
pub fn close_handle(&mut self, table: &mut HandleTable, handle: Handle) -> NtStatus {
let Ok(entry) = table.remove(handle) else {
return NtStatus::STATUS_INVALID_HANDLE;
};
let mut should_reclaim = false;
if let Some(obj) = self.get_object(entry.object_id) {
obj.handle_count.fetch_sub(1, Ordering::AcqRel);
should_reclaim = obj.deref_object();
}
if should_reclaim {
for slot in &mut self.objects {
if let Some(o) = slot {
if o.id == entry.object_id {
*slot = None;
break;
}
}
}
}
NtStatus::STATUS_SUCCESS
}
}

