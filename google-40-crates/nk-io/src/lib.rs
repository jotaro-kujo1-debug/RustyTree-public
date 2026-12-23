#![no_std]

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use nk_fsrtl::{share_access, Ccb, CommonFcbHeader};
use nk_ntabi::{Handle, IoStatusBlock64, NtStatus};

pub const MAX_DEVICES: usize = 32;
pub const MAX_FCBS: usize = 256;
pub const MAX_FILE_OBJECTS: usize = 512;
pub const MAX_IRPS: usize = 256;
pub const MAX_IOCPS: usize = 32;
pub const MAX_IOCP_PACKETS: usize = 128;
pub const MAX_DEV_NAME: usize = 64;

/// Major I/O Request Packet function codes (`IRP_MJ_*`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IrpMajorFunction {
    Create = 0x00,
    Close = 0x02,
    Read = 0x03,
    Write = 0x04,
    QueryInformation = 0x05,
    SetInformation = 0x06,
    FlushBuffers = 0x09,
    DirectoryControl = 0x0C,
    FileSystemControl = 0x0D,
    DeviceControl = 0x0E,
    Cleanup = 0x12,
    CreateNamedPipe = 0x13,
}

/// Windows `CreateDisposition` values for `NtCreateFile`.
pub mod create_disposition {
    pub const FILE_SUPERSEDE: u32 = 0;
    pub const FILE_OPEN: u32 = 1;
    pub const FILE_CREATE: u32 = 2;
    pub const FILE_OPEN_IF: u32 = 3;
    pub const FILE_OVERWRITE: u32 = 4;
    pub const FILE_OVERWRITE_IF: u32 = 5;
}

/// Windows `CreateOptions` flags for `NtCreateFile`.
pub mod create_options {
    pub const FILE_DIRECTORY_FILE: u32 = 0x0000_0001;
    pub const FILE_SYNCHRONOUS_IO_ALERT: u32 = 0x0000_0010;
    pub const FILE_SYNCHRONOUS_IO_NONALERT: u32 = 0x0000_0020;
    pub const FILE_NON_DIRECTORY_FILE: u32 = 0x0000_0040;
    pub const FILE_DELETE_ON_CLOSE: u32 = 0x0000_1000;
}

/// Windows `FILE_OBJECT` representing an open instance of a file or device.
#[derive(Debug, Clone, Copy)]
pub struct FileObject {
    pub id: u32,
    pub device_id: u32,
    pub ccb: Ccb,
    pub flags: u32,
    pub current_byte_offset: u64,
    pub iocp_id: Option<u32>,
    pub completion_key: u64,
    pub path_utf16: [u16; MAX_DEV_NAME],
    pub path_len: usize,
}

/// Current I/O stack location parameters inside an `IRP`.
#[derive(Debug, Clone, Copy)]
pub struct IoStackLocation {
    pub major_function: IrpMajorFunction,
    pub minor_function: u8,
    pub file_object_id: u32,
    pub length: u32,
    pub byte_offset: u64,
    pub ioctl_code: u32,
    pub user_buffer_va: u64,
}

/// I/O Request Packet (`IRP`).
#[derive(Debug)]
pub struct Irp {
    pub id: u32,
    pub device_id: u32,
    pub thread_id: u64,
    pub user_iosb_va: u64,
    pub user_event_handle: Handle,
    pub io_status: IoStatusBlock64,
    pub stack: IoStackLocation,
    pub pending: AtomicBool,
    pub cancelled: AtomicBool,
    pub completed: AtomicBool,
}

impl Irp {
    pub fn cancel(&self) -> bool {
        if self.completed.load(Ordering::Acquire) {
            return false;
        }
        self.cancelled.store(true, Ordering::Release);
        true
    }
}

/// Packet queued into an I/O Completion Port (`IOCP`).
#[derive(Debug, Clone, Copy)]
pub struct IoCompletionPacket {
    pub key_context: u64,
    pub apc_context: u64, // OVERLAPPED* pointer
    pub status: NtStatus,
    pub information: u64,
}

/// Windows I/O Completion Port (`KQUEUE` / `IOCP`).
pub struct IoCompletionPort {
    pub id: u32,
    pub max_concurrency: u32,
    packets: [Option<IoCompletionPacket>; MAX_IOCP_PACKETS],
    head: usize,
    tail: usize,
    count: usize,
}

impl IoCompletionPort {
    pub const fn new(id: u32, max_concurrency: u32) -> Self {
        Self {
            id,
            max_concurrency,
            packets: [None; MAX_IOCP_PACKETS],
            head: 0,
            tail: 0,
            count: 0,
        }
    }

    pub fn post(&mut self, pkt: IoCompletionPacket) -> Result<(), NtStatus> {
        if self.count >= MAX_IOCP_PACKETS {
            return Err(NtStatus::STATUS_NO_MEMORY);
        }
        self.packets[self.tail] = Some(pkt);
        self.tail = (self.tail + 1) % MAX_IOCP_PACKETS;
        self.count += 1;
        Ok(())
    }

    pub fn pop(&mut self) -> Option<IoCompletionPacket> {
        if self.count == 0 {
            return None;
        }
        let pkt = self.packets[self.head].take();
        self.head = (self.head + 1) % MAX_IOCP_PACKETS;
        self.count -= 1;
        pkt
    }

    #[inline]
    pub const fn pending_count(&self) -> usize {
        self.count
    }
}

/// Action returned to the Linux host when an IRP requires host filesystem or device I/O.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostIoRequest {
    CompletedSync {
        irp_id: u32,
        status: NtStatus,
        information: u64,
    },
    HostOpenFile {
        irp_id: u32,
        file_object_id: u32,
        disposition: u32,
        options: u32,
    },
    HostReadFile {
        irp_id: u32,
        file_object_id: u32,
        offset: u64,
        length: u32,
        user_buffer_va: u64,
    },
    HostWriteFile {
        irp_id: u32,
        file_object_id: u32,
        offset: u64,
        length: u32,
        user_buffer_va: u64,
    },
    HostDeviceIoControl {
        irp_id: u32,
        file_object_id: u32,
        ioctl_code: u32,
        in_len: u32,
        user_buffer_va: u64,
    },
}

/// Registered Kernel Device Object (`DEVICE_OBJECT`).
#[derive(Debug, Clone, Copy)]
pub struct DeviceObject {
    pub id: u32,
    pub device_type: u32,
    pub name: [u16; MAX_DEV_NAME],
    pub name_len: usize,
    pub is_usb_rootfs: bool,
}

/// Central NT I/O Manager (`Io`).
pub struct IoManager {
    devices: [Option<DeviceObject>; MAX_DEVICES],
    fcbs: [Option<CommonFcbHeader>; MAX_FCBS],
    files: [Option<FileObject>; MAX_FILE_OBJECTS],
    irps: [Option<Irp>; MAX_IRPS],
    iocps: [Option<IoCompletionPort>; MAX_IOCPS],
    next_id: AtomicU32,
    next_file_id: AtomicU64,
}

impl IoManager {
    pub fn new() -> Self {
        let mut mgr = Self {
            devices: [None; MAX_DEVICES],
            fcbs: [const { None }; MAX_FCBS],
            files: [None; MAX_FILE_OBJECTS],
            irps: [const { None }; MAX_IRPS],
            iocps: [const { None }; MAX_IOCPS],
            next_id: AtomicU32::new(1),
            next_file_id: AtomicU64::new(1),
        };
        // Register default USB root volume `\Device\HarddiskVolume1`
        let _ = mgr.create_device(0x0000_0008, b"\\Device\\HarddiskVolume1", true);
        let _ = mgr.create_device(0x0000_0011, b"\\Device\\NamedPipe", false);
        let _ = mgr.create_device(0x0000_0050, b"\\Device\\ConDrv", false);
        mgr
    }

    pub fn create_device(
        &mut self,
        device_type: u32,
        ascii_name: &[u8],
        is_usb_rootfs: bool,
    ) -> Result<u32, NtStatus> {
        if ascii_name.len() > MAX_DEV_NAME {
            return Err(NtStatus::STATUS_OBJECT_NAME_INVALID);
        }
        let id = self.next_id.fetch_add(1, Ordering::AcqRel);
        let mut name = [0u16; MAX_DEV_NAME];
        for (i, &b) in ascii_name.iter().enumerate() {
            name[i] = u16::from(b);
        }
        for slot in &mut self.devices {
            if slot.is_none() {
                *slot = Some(DeviceObject {
                    id,
                    device_type,
                    name,
                    name_len: ascii_name.len(),
                    is_usb_rootfs,
                });
                return Ok(id);
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    /// `IoCreateFile`: allocates FCB/CCB + `FILE_OBJECT` and emits `HostIoRequest::HostOpenFile`.
    pub fn create_file(
        &mut self,
        thread_id: u64,
        device_id: u32,
        rel_path: &[u16],
        desired_access: u32,
        share_flags: u32,
        disposition: u32,
        options: u32,
        user_iosb_va: u64,
    ) -> Result<(u32, HostIoRequest), NtStatus> {
        if rel_path.len() > MAX_DEV_NAME {
            return Err(NtStatus::STATUS_OBJECT_NAME_INVALID);
        }
        let is_dir = (options & create_options::FILE_DIRECTORY_FILE) != 0;
        let fcb_idx = self.alloc_fcb(is_dir)?;

        let want_read = (desired_access & 0x8000_0001) != 0;
        let want_write = (desired_access & 0x4000_0002) != 0;
        let want_delete = (desired_access & 0x0001_0000) != 0;

        if let Some(fcb) = &mut self.fcbs[fcb_idx] {
            fcb.share_access
                .check_and_update(want_read, want_write, want_delete, share_flags)?;
        }

        let file_id = self.next_id.fetch_add(1, Ordering::AcqRel);
        let mut path_utf16 = [0u16; MAX_DEV_NAME];
        path_utf16[..rel_path.len()].copy_from_slice(rel_path);

        let fo = FileObject {
            id: file_id,
            device_id,
            ccb: Ccb {
                fcb_index: fcb_idx,
                current_byte_offset: 0,
                desired_access,
                share_flags: if share_flags == 0 {
                    share_access::FILE_SHARE_NONE
                } else {
                    share_flags
                },
                delete_on_close: (options & create_options::FILE_DELETE_ON_CLOSE) != 0,
                dir_enum_index: 0,
            },
            flags: options,
            current_byte_offset: 0,
            iocp_id: None,
            completion_key: 0,
            path_utf16,
            path_len: rel_path.len(),
        };

        let mut inserted = false;
        for slot in &mut self.files {
            if slot.is_none() {
                *slot = Some(fo);
                inserted = true;
                break;
            }
        }
        if !inserted {
            return Err(NtStatus::STATUS_NO_MEMORY);
        }

        let irp_id = self.alloc_irp(
            device_id,
            thread_id,
            user_iosb_va,
            Handle::NULL,
            IoStackLocation {
                major_function: IrpMajorFunction::Create,
                minor_function: 0,
                file_object_id: file_id,
                length: 0,
                byte_offset: 0,
                ioctl_code: 0,
                user_buffer_va: 0,
},
)?;
Ok((
file_id,
HostIoRequest::HostOpenFile {
irp_id,
file_object_id: file_id,
disposition,
options,
},
))
}
/// NtReadFile: builds an IRP_MJ_READ and delegates buffer transfer to the Linux host.
pub fn read_file(
&mut self,
thread_id: u64,
file_object_id: u32,
user_buffer_va: u64,
length: u32,
byte_offset: Option,
user_iosb_va: u64,
event: Handle,
) -> Result<HostIoRequest, NtStatus> {
let fo = self
.get_file(file_object_id)
.ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
let offset = byte_offset.unwrap_or(fo.current_byte_offset);
if let Some(fcb) = self.fcbs.get(fo.ccb.fcb_index).and_then(|f| f.as_ref()) {
if !fcb.check_byte_range_access(thread_id, offset, u64::from(length), false) {
return Err(NtStatus::STATUS_ACCESS_DENIED);
}
}
let irp_id = self.alloc_irp(
fo.device_id,
thread_id,
user_iosb_va,
event,
IoStackLocation {
major_function: IrpMajorFunction::Read,
minor_function: 0,
file_object_id,
length,
byte_offset: offset,
ioctl_code: 0,
user_buffer_va,
},
)?;
Ok(HostIoRequest::HostReadFile {
irp_id,
file_object_id,
offset,
length,
user_buffer_va,
})
}
/// NtWriteFile: builds an IRP_MJ_WRITE and delegates buffer transfer to the Linux host.
pub fn write_file(
&mut self,
thread_id: u64,
file_object_id: u32,
user_buffer_va: u64,
length: u32,
byte_offset: Option,
user_iosb_va: u64,
event: Handle,
) -> Result<HostIoRequest, NtStatus> {
let fo = self
.get_file(file_object_id)
.ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
let offset = byte_offset.unwrap_or(fo.current_byte_offset);
if let Some(fcb) = self.fcbs.get(fo.ccb.fcb_index).and_then(|f| f.as_ref()) {
if !fcb.check_byte_range_access(thread_id, offset, u64::from(length), true) {
return Err(NtStatus::STATUS_ACCESS_DENIED);
}
}
let irp_id = self.alloc_irp(
fo.device_id,
thread_id,
user_iosb_va,
event,
IoStackLocation {
major_function: IrpMajorFunction::Write,
minor_function: 0,
file_object_id,
length,
byte_offset: offset,
ioctl_code: 0,
user_buffer_va,
},
)?;
Ok(HostIoRequest::HostWriteFile {
irp_id,
file_object_id,
offset,
length,
user_buffer_va,
})
}
/// IoCompleteRequest: completes irp_id, advances file offset for synchronous files,
/// and posts a completion packet if the FILE_OBJECT is bound to an IOCP.
pub fn complete_irp(
&mut self,
irp_id: u32,
status: NtStatus,
information: u64,
apc_context: u64,
) -> Result<IoStatusBlock64, NtStatus> {
let irp_idx = self
.irps
.iter()
.position(|i| i.as_ref().map(|x| x.id == irp_id).unwrap_or(false))
.ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
let irp = self.irps[irp_idx].take().unwrap();
let final_status = if irp.cancelled.load(Ordering::Acquire) {
NtStatus::STATUS_UNSUCCESSFUL
} else {
status
};
let iosb = IoStatusBlock64 {
status_or_pointer: final_status.0 as u64,
information,
};
let mut target_iocp = None;
if let Some(fo) = self
.files
.iter_mut()
.flatten()
.find(|f| f.id == irp.stack.file_object_id)
{
if final_status.is_success()
&& matches!(
irp.stack.major_function,
IrpMajorFunction::Read | IrpMajorFunction::Write
)
{
fo.current_byte_offset = irp.stack.byte_offset.saturating_add(information);
fo.ccb.current_byte_offset = fo.current_byte_offset;
}
if let Some(iocp_id) = fo.iocp_id {
target_iocp = Some((iocp_id, fo.completion_key));
}
}
if let Some((iocp_id, key)) = target_iocp {
if let Some(iocp) = self.iocps.iter_mut().flatten().find(|c| c.id == iocp_id) {
let _ = iocp.post(IoCompletionPacket {
key_context: key,
apc_context,
status: final_status,
information,
});
}
}
Ok(iosb)
}
pub fn cancel_irp(&self, irp_id: u32) -> bool {
self.irps
.iter()
.flatten()
.find(|i| i.id == irp_id)
.map(|i| i.cancel())
.unwrap_or(false)
}
pub fn create_io_completion(&mut self, max_concurrency: u32) -> Result<u32, NtStatus> {
let id = self.next_id.fetch_add(1, Ordering::AcqRel);
for slot in &mut self.iocps {
if slot.is_none() {
*slot = Some(IoCompletionPort::new(id, max_concurrency));
return Ok(id);
}
}
Err(NtStatus::STATUS_NO_MEMORY)
}
pub fn associate_iocp(
&mut self,
file_object_id: u32,
iocp_id: u32,
completion_key: u64,
) -> Result<(), NtStatus> {
if !self.iocps.iter().flatten().any(|c| c.id == iocp_id) {
return Err(NtStatus::STATUS_INVALID_HANDLE);
}
let fo = self
.files
.iter_mut()
.flatten()
.find(|f| f.id == file_object_id)
.ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
fo.iocp_id = Some(iocp_id);
fo.completion_key = completion_key;
Ok(())
}
pub fn remove_io_completion(&mut self, iocp_id: u32) -> Result<Option, NtStatus> {
let iocp = self
.iocps
.iter_mut()
.flatten()
.find(|c| c.id == iocp_id)
.ok_or(NtStatus::STATUS_INVALID_HANDLE)?;
Ok(iocp.pop())
}
pub fn get_file(&self, file_object_id: u32) -> Option<&FileObject> {
self.files.iter().flatten().find(|f| f.id == file_object_id)
}
fn alloc_fcb(&mut self, is_directory: bool) -> Result<usize, NtStatus> {
let fid = self.next_file_id.fetch_add(1, Ordering::AcqRel);
for (idx, slot) in self.fcbs.iter_mut().enumerate() {
if slot.is_none() {
*slot = Some(CommonFcbHeader::new(fid, is_directory, 0));
return Ok(idx);
}
}
Err(NtStatus::STATUS_NO_MEMORY)
}
fn alloc_irp(
&mut self,
device_id: u32,
thread_id: u64,
user_iosb_va: u64,
user_event_handle: Handle,
stack: IoStackLocation,
) -> Result<u32, NtStatus> {
let id = self.next_id.fetch_add(1, Ordering::AcqRel);
for slot in &mut self.irps {
if slot.is_none() {
*slot = Some(Irp {
id,
device_id,
thread_id,
user_iosb_va,
user_event_handle,
io_status: IoStatusBlock64 {
status_or_pointer: NtStatus::STATUS_PENDING.0 as u64,
information: 0,
},
stack,
pending: AtomicBool::new(true),
cancelled: AtomicBool::new(false),
completed: AtomicBool::new(false),
});
return Ok(id);
}
}
Err(NtStatus::STATUS_NO_MEMORY)
}
}

