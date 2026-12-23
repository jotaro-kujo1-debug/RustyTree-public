#![no_std]

use core::mem::size_of;
use nk_ntabi::NtStatus;
use nk_pod::Pod;

pub const HIVE_SIGNATURE: u32 = 0x6667_6572; // "regf"
pub const KEY_NODE_SIGNATURE: u16 = 0x6B6E; // "nk"
pub const KEY_VALUE_SIGNATURE: u16 = 0x6B76; // "vk"

pub const MAX_REG_KEYS: usize = 512;
pub const MAX_REG_VALUES: usize = 1024;
pub const MAX_KEY_NAME: usize = 64;
pub const MAX_VALUE_DATA: usize = 256;

/// Windows Registry Value Types (`REG_*`).
pub mod reg_type {
    pub const REG_NONE: u32 = 0;
    pub const REG_SZ: u32 = 1;
    pub const REG_EXPAND_SZ: u32 = 2;
    pub const REG_BINARY: u32 = 3;
    pub const REG_DWORD: u32 = 4;
    pub const REG_DWORD_BIG_ENDIAN: u32 = 5;
    pub const REG_LINK: u32 = 6;
    pub const REG_MULTI_SZ: u32 = 7;
    pub const REG_QWORD: u32 = 11;
}

/// Windows Registry Key Create Options (`REG_OPTION_*`).
pub mod reg_options {
    pub const REG_OPTION_NON_VOLATILE: u32 = 0x0000_0000;
    pub const REG_OPTION_VOLATILE: u32 = 0x0000_0001;
    pub const REG_OPTION_CREATE_LINK: u32 = 0x0000_0002;
    pub const REG_OPTION_BACKUP_RESTORE: u32 = 0x0000_0004;
}

/// Disposition returned by `NtCreateKey`.
pub mod reg_disposition {
    pub const REG_CREATED_NEW_KEY: u32 = 0x0000_0001;
    pub const REG_OPENED_EXISTING_KEY: u32 = 0x0000_0002;
}

/// On-disk Windows Registry Hive Base Block (`HBASE_BLOCK`, first 48 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct HiveBaseBlockHeader {
    pub signature: u32, // "regf"
    pub sequence1: u32,
    pub sequence2: u32,
    pub time_stamp: u64,
    pub major: u32,
    pub minor: u32,
    pub hive_type: u32,
    pub format: u32,
    pub root_cell: u32,
    pub length: u32,
    pub cluster: u32,
}
unsafe impl Pod for HiveBaseBlockHeader {}

/// On-disk Windows Registry Key Node (`CM_KEY_NODE`, 76 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct CmKeyNodeRaw {
    pub signature: u16, // "nk"
    pub flags: u16,
    pub last_write_time: u64,
    pub access_bits: u32,
    pub parent_cell: u32,
    pub subkey_counts: [u32; 2], // [0] = Stable, [1] = Volatile
    pub subkey_lists: [u32; 2],
    pub value_count: u32,
    pub value_list_cell: u32,
    pub security_cell: u32,
    pub class_cell: u32,
    pub max_name_len: u32,
    pub max_class_len: u32,
    pub max_value_name_len: u32,
    pub max_value_data_len: u32,
    pub work_var: u32,
    pub name_length: u16,
    pub class_length: u16,
}
unsafe impl Pod for CmKeyNodeRaw {}

/// On-disk Windows Registry Key Value (`CM_KEY_VALUE`, 20 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct CmKeyValueRaw {
    pub signature: u16, // "vk"
    pub name_length: u16,
    pub data_length: u32, // High bit (0x8000_0000) set if data stored inline in `data_cell`
    pub data_cell: u32,
    pub data_type: u32,
    pub flags: u16,
    pub spare: u16,
}
unsafe impl Pod for CmKeyValueRaw {}

const _: () = assert!(size_of::<HiveBaseBlockHeader>() == 48);
const _: () = assert!(size_of::<CmKeyNodeRaw>() == 76);
const _: () = assert!(size_of::<CmKeyValueRaw>() == 20);

/// Inline UTF-16LE name for Registry keys and values.
#[derive(Clone, Copy)]
pub struct RegName {
    pub units: [u16; MAX_KEY_NAME],
    pub len: usize,
}

impl RegName {
    pub const fn empty() -> Self {
        Self {
            units: [0; MAX_KEY_NAME],
            len: 0,
        }
    }

    pub fn from_ascii(s: &[u8]) -> Result<Self, NtStatus> {
        if s.len() > MAX_KEY_NAME {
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
        if slice.len() > MAX_KEY_NAME {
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

/// In-memory Configuration Manager Key Node (`CM_KEY_NODE`).
#[derive(Clone, Copy)]
pub struct RegKeyNode {
    pub id: u32,
    pub parent_id: Option<u32>,
    pub name: RegName,
    pub is_volatile: bool,
    pub hive_dirty: bool,
}

/// In-memory Configuration Manager Value Entry (`CM_KEY_VALUE`).
#[derive(Clone, Copy)]
pub struct RegValueEntry {
    pub id: u32,
    pub key_id: u32,
    pub name: RegName, // Empty name = "(Default)" value
    pub value_type: u32,
    pub data: [u8; MAX_VALUE_DATA],
    pub data_len: usize,
}

/// Windows Configuration Manager (`Cm`) managing `\Registry\Machine` and `\Registry\User`.
pub struct RegistryManager {
    keys: [Option<RegKeyNode>; MAX_REG_KEYS],
    values: [Option<RegValueEntry>; MAX_REG_VALUES],
    next_id: u32,
    pub registry_root_id: u32,
    pub machine_root_id: u32,
    pub user_root_id: u32,
}

impl RegistryManager {
    pub fn new() -> Self {
        let mut mgr = Self {
            keys: [None; MAX_REG_KEYS],
            values: [None; MAX_REG_VALUES],
            next_id: 1,
            registry_root_id: 0,
            machine_root_id: 0,
            user_root_id: 0,
        };

        // Bootstrap standard NT registry hierarchy
        let reg_root = mgr
            .insert_key(None, RegName::from_ascii(b"Registry").unwrap(), false)
            .unwrap();
        let machine = mgr
            .insert_key(Some(reg_root), RegName::from_ascii(b"Machine").unwrap(), false)
            .unwrap();
        let user = mgr
            .insert_key(Some(reg_root), RegName::from_ascii(b"User").unwrap(), false)
            .unwrap();
        mgr.registry_root_id = reg_root;
        mgr.machine_root_id = machine;
        mgr.user_root_id = user;

        // Pre-seed HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion
        let (cv_id, _) = mgr
            .create_key(
                None,
                RegName::from_ascii(
                    b"\\Registry\\Machine\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion",
                )
                .unwrap()
                .as_slice(),
                reg_options::REG_OPTION_NON_VOLATILE,
            )
            .unwrap();

        let _ = mgr.set_value_utf16(cv_id, b"ProductName", reg_type::REG_SZ, b"Windows 10 Pro");
        let _ = mgr.set_value_utf16(cv_id, b"CurrentBuild", reg_type::REG_SZ, b"19045");
        let _ = mgr.set_value_utf16(cv_id, b"CurrentVersion", reg_type::REG_SZ, b"6.3");
        let _ = mgr.set_value_utf16(cv_id, b"SystemRoot", reg_type::REG_SZ, b"C:\\Windows");

        // Pre-seed volatile HKLM\HARDWARE
        let _ = mgr.create_key(
            None,
            RegName::from_ascii(b"\\Registry\\Machine\\HARDWARE")
                .unwrap()
                .as_slice(),
            reg_options::REG_OPTION_VOLATILE,
        );

        // Pre-seed HKU\.DEFAULT\Environment
        let (env_id, _) = mgr
            .create_key(
                None,
                RegName::from_ascii(b"\\Registry\\User\\.DEFAULT\\Environment")
                    .unwrap()
                    .as_slice(),
                reg_options::REG_OPTION_NON_VOLATILE,
            )
            .unwrap();
        let _ = mgr.set_value_utf16(env_id, b"TEMP", reg_type::REG_EXPAND_SZ, b"C:\\Windows\\Temp");

        mgr
    }

    fn insert_key(
        &mut self,
        parent_id: Option<u32>,
        name: RegName,
        is_volatile: bool,
    ) -> Result<u32, NtStatus> {
        let id = self.next_id;
        for slot in &mut self.keys {
            if slot.is_none() {
                *slot = Some(RegKeyNode {
                    id,
                    parent_id,
                    name,
                    is_volatile,
                    hive_dirty: !is_volatile,
                });
                self.next_id += 1;
                return Ok(id);
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    fn find_child(&self, parent_id: Option<u32>, segment: &[u16]) -> Option<u32> {
        for key in self.keys.iter().flatten() {
            if key.parent_id == parent_id && key.name.eq_ignore_case(segment) {
                return Some(key.id);
            }
        }
        None
    }

    pub fn get_key(&self, key_id: u32) -> Option<&RegKeyNode> {
        self.keys.iter().flatten().find(|k| k.id == key_id)
    }

    /// `NtOpenKey`: traverses `path` relative to `root_key` (or `\Registry` if `None`).
    pub fn open_key(&self, root_key: Option<u32>, path: &[u16]) -> Result<u32, NtStatus> {
        let mut cursor = 0usize;
        let mut current_parent = if !path.is_empty() && path[0] == b'\\' as u16 {
            while cursor < path.len() && path[cursor] == b'\\' as u16 {
                cursor += 1;
            }
            None
        } else {
            Some(root_key.unwrap_or(self.registry_root_id))
        };

        if cursor >= path.len() {
            return current_parent.ok_or(NtStatus::STATUS_OBJECT_NAME_INVALID);
        }

        let mut last_id = 0u32;
        while cursor < path.len() {
            while cursor < path.len() && path[cursor] == b'\\' as u16 {
                cursor += 1;
            }
            if cursor >= path.len() {
                break;
            }
            let start = cursor;
while cursor < path.len() && path[cursor] != b'\' as u16 {
cursor += 1;
}
let seg = &path[start..cursor];
let child_id = self
.find_child(current_parent, seg)
.ok_or(NtStatus::STATUS_OBJECT_NAME_NOT_FOUND)?;
last_id = child_id;
current_parent = Some(child_id);
}
Ok(last_id)
}
/// NtCreateKey: opens an existing key or creates intermediate/leaf subkeys.
pub fn create_key(
&mut self,
root_key: Option,
path: &[u16],
create_options: u32,
) -> Result<(u32, u32), NtStatus> {
let is_volatile = (create_options & reg_options::REG_OPTION_VOLATILE) != 0;
let mut cursor = 0usize;
let mut current_parent = if !path.is_empty() && path[0] == b'\' as u16 {
while cursor < path.len() && path[cursor] == b'\' as u16 {
cursor += 1;
}
None
} else {
Some(root_key.unwrap_or(self.registry_root_id))
};
let mut created_any = false;
let mut last_id = current_parent.unwrap_or(self.registry_root_id);
while cursor < path.len() {
while cursor < path.len() && path[cursor] == b'\' as u16 {
cursor += 1;
}
if cursor >= path.len() {
break;
}
let start = cursor;
while cursor < path.len() && path[cursor] != b'\' as u16 {
cursor += 1;
}
let seg = &path[start..cursor];
if let Some(existing_id) = self.find_child(current_parent, seg) {
last_id = existing_id;
current_parent = Some(existing_id);
} else {
// NT rule: stable keys cannot be created under a volatile parent key
if let Some(pid) = current_parent {
if let Some(parent_node) = self.get_key(pid) {
if parent_node.is_volatile && !is_volatile {
return Err(NtStatus::STATUS_ACCESS_DENIED);
}
}
}
let seg_name = RegName::from_utf16(seg)?;
let new_id = self.insert_key(current_parent, seg_name, is_volatile)?;
last_id = new_id;
current_parent = Some(new_id);
created_any = true;
}
}
let disp = if created_any {
reg_disposition::REG_CREATED_NEW_KEY
} else {
reg_disposition::REG_OPENED_EXISTING_KEY
};
Ok((last_id, disp))
}
/// NtSetValueKey: creates or overwrites a named value on key_id.
pub fn set_value_key(
&mut self,
key_id: u32,
value_name: &[u16],
value_type: u32,
data: &[u8],
) -> Result<(), NtStatus> {
if data.len() > MAX_VALUE_DATA {
return Err(NtStatus::STATUS_BUFFER_OVERFLOW);
}
let key = self
.keys
.iter_mut()
.flatten()
.find(|k| k.id == key_id)
.ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
if !key.is_volatile {
key.hive_dirty = true;
}
let name = RegName::from_utf16(value_name)?;
let mut buf = [0u8; MAX_VALUE_DATA];
buf[..data.len()].copy_from_slice(data);
// Update existing value if present
for val in self.values.iter_mut().flatten() {
if val.key_id == key_id && val.name.eq_ignore_case(value_name) {
val.value_type = value_type;
val.data = buf;
val.data_len = data.len();
return Ok(());
}
}
let id = self.next_id;
for slot in &mut self.values {
if slot.is_none() {
*slot = Some(RegValueEntry {
id,
key_id,
name,
value_type,
data: buf,
data_len: data.len(),
});
self.next_id += 1;
return Ok(());
}
}
Err(NtStatus::STATUS_NO_MEMORY)
}
/// Helper to write a NUL-terminated UTF-16LE REG_SZ / REG_EXPAND_SZ string from ASCII.
pub fn set_value_utf16(
&mut self,
key_id: u32,
ascii_name: &[u8],
value_type: u32,
ascii_val: &[u8],
) -> Result<(), NtStatus> {
let name = RegName::from_ascii(ascii_name)?;
let byte_len = (ascii_val.len() + 1) * 2;
if byte_len > MAX_VALUE_DATA {
return Err(NtStatus::STATUS_BUFFER_OVERFLOW);
}
let mut raw = [0u8; MAX_VALUE_DATA];
for (i, &b) in ascii_val.iter().enumerate() {
raw[i * 2] = b;
raw[i * 2 + 1] = 0;
}
self.set_value_key(key_id, name.as_slice(), value_type, &raw[..byte_len])
}
/// NtQueryValueKey: looks up a value on key_id by name.
pub fn query_value_key(&self, key_id: u32, value_name: &[u16]) -> Result<&RegValueEntry, NtStatus> {
if self.get_key(key_id).is_none() {
return Err(NtStatus::STATUS_INVALID_HANDLE);
}
for val in self.values.iter().flatten() {
if val.key_id == key_id && val.name.eq_ignore_case(value_name) {
return Ok(val);
}
}
Err(NtStatus::STATUS_OBJECT_NAME_NOT_FOUND)
}
/// NtDeleteKey: deletes a leaf key and all its values (fails if child subkeys exist).
pub fn delete_key(&mut self, key_id: u32) -> Result<(), NtStatus> {
if self.keys.iter().flatten().any(|k| k.parent_id == Some(key_id)) {
return Err(NtStatus::STATUS_ACCESS_DENIED);
}
let idx = self
.keys
.iter()
.position(|k| k.map(|x| x.id == key_id).unwrap_or(false))
.ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
self.keys[idx] = None;
for slot in &mut self.values {
if slot.map(|v| v.key_id == key_id).unwrap_or(false) {
*slot = None;
}
}
Ok(())
}
}

