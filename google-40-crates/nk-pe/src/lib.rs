#![no_std]

use core::mem::size_of;
use nk_ntabi::NtStatus;
use nk_pod::{read_cstr_bytes, read_pod, write_pod, Pod, PodError};

pub const IMAGE_DOS_SIGNATURE: u16 = 0x5A4D; // "MZ"
pub const IMAGE_NT_SIGNATURE: u32 = 0x0000_4550; // "PE\0\0"
pub const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;
pub const IMAGE_NT_OPTIONAL_HDR64_MAGIC: u16 = 0x020B;
pub const IMAGE_NUMBEROF_DIRECTORY_ENTRIES: usize = 16;
pub const IMAGE_ORDINAL_FLAG64: u64 = 0x8000_0000_0000_0000;

/// Indices into `ImageOptionalHeader64::data_directory`.
#[repr(usize)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectoryIndex {
    Export = 0,
    Import = 1,
    Resource = 2,
    Exception = 3,
    Security = 4,
    BaseReloc = 5,
    Debug = 6,
    Architecture = 7,
    GlobalPtr = 8,
    Tls = 9,
    LoadConfig = 10,
    BoundImport = 11,
    Iat = 12,
    DelayImport = 13,
    ComDescriptor = 14,
    Reserved = 15,
}

/// Section permission flags (`ImageSectionHeader::characteristics`).
pub mod section_flags {
    pub const IMAGE_SCN_CNT_CODE: u32 = 0x0000_0020;
    pub const IMAGE_SCN_CNT_INITIALIZED_DATA: u32 = 0x0000_0040;
    pub const IMAGE_SCN_CNT_UNINITIALIZED_DATA: u32 = 0x0000_0080;
    pub const IMAGE_SCN_MEM_DISCARDABLE: u32 = 0x0200_0000;
    pub const IMAGE_SCN_MEM_NOT_CACHED: u32 = 0x0400_0000;
    pub const IMAGE_SCN_MEM_NOT_PAGED: u32 = 0x0800_0000;
    pub const IMAGE_SCN_MEM_SHARED: u32 = 0x1000_0000;
    pub const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;
    pub const IMAGE_SCN_MEM_READ: u32 = 0x4000_0000;
    pub const IMAGE_SCN_MEM_WRITE: u32 = 0x8000_0000;
}

/// Base relocation types.
pub mod reloc_type {
    pub const IMAGE_REL_BASED_ABSOLUTE: u16 = 0;
    pub const IMAGE_REL_BASED_HIGH: u16 = 1;
    pub const IMAGE_REL_BASED_LOW: u16 = 2;
    pub const IMAGE_REL_BASED_HIGHLOW: u16 = 3;
    pub const IMAGE_REL_BASED_DIR64: u16 = 10;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeError {
    Pod(PodError),
    BadDosSignature,
    BadNtSignature,
    UnsupportedMachine,
    NotPe32Plus,
    UnmappedRva(u32),
    InvalidRelocation,
    ImageBufferTooSmall,
}

impl From<PodError> for PeError {
    fn from(e: PodError) -> Self {
        Self::Pod(e)
    }
}

impl From<PeError> for NtStatus {
    fn from(_: PeError) -> Self {
        NtStatus::STATUS_INVALID_IMAGE_FORMAT
    }
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct ImageDosHeader {
    pub e_magic: u16,
    pub e_cblp: u16,
    pub e_cp: u16,
    pub e_crlc: u16,
    pub e_cparhdr: u16,
    pub e_minalloc: u16,
    pub e_maxalloc: u16,
    pub e_ss: u16,
    pub e_sp: u16,
    pub e_csum: u16,
    pub e_ip: u16,
    pub e_cs: u16,
    pub e_lfarlc: u16,
    pub e_ovno: u16,
    pub e_res: [u16; 4],
    pub e_oemid: u16,
    pub e_oeminfo: u16,
    pub e_res2: [u16; 10],
    pub e_lfanew: i32,
}
unsafe impl Pod for ImageDosHeader {}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ImageFileHeader {
    pub machine: u16,
    pub number_of_sections: u16,
    pub time_date_stamp: u32,
    pub pointer_to_symbol_table: u32,
    pub number_of_symbols: u32,
    pub size_of_optional_header: u16,
    pub characteristics: u16,
}
unsafe impl Pod for ImageFileHeader {}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct ImageDataDirectory {
    pub virtual_address: u32,
    pub size: u32,
}
unsafe impl Pod for ImageDataDirectory {}

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct ImageOptionalHeader64 {
    pub magic: u16,
    pub major_linker_version: u8,
    pub minor_linker_version: u8,
    pub size_of_code: u32,
    pub size_of_initialized_data: u32,
    pub size_of_uninitialized_data: u32,
    pub address_of_entry_point: u32,
    pub base_of_code: u32,
    pub image_base: u64,
    pub section_alignment: u32,
    pub file_alignment: u32,
    pub major_operating_system_version: u16,
    pub minor_operating_system_version: u16,
    pub major_image_version: u16,
    pub minor_image_version: u16,
    pub major_subsystem_version: u16,
    pub minor_subsystem_version: u16,
    pub win32_version_value: u32,
    pub size_of_image: u32,
    pub size_of_headers: u32,
    pub check_sum: u32,
    pub subsystem: u16,
    pub dll_characteristics: u16,
    pub size_of_stack_reserve: u64,
    pub size_of_stack_commit: u64,
    pub size_of_heap_reserve: u64,
    pub size_of_heap_commit: u64,
    pub loader_flags: u32,
    pub number_of_rva_and_sizes: u32,
    pub data_directory: [ImageDataDirectory; IMAGE_NUMBEROF_DIRECTORY_ENTRIES],
}
unsafe impl Pod for ImageOptionalHeader64 {}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ImageSectionHeader {
    pub name: [u8; 8],
    pub virtual_size: u32,
    pub virtual_address: u32,
    pub size_of_raw_data: u32,
    pub pointer_to_raw_data: u32,
    pub pointer_to_relocations: u32,
    pub pointer_to_linenumbers: u32,
    pub number_of_relocations: u16,
    pub number_of_linenumbers: u16,
    pub characteristics: u32,
}
unsafe impl Pod for ImageSectionHeader {}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ImageExportDirectory {
    pub characteristics: u32,
    pub time_date_stamp: u32,
    pub major_version: u16,
    pub minor_version: u16,
    pub name: u32,
    pub base: u32,
    pub number_of_functions: u32,
    pub number_of_names: u32,
    pub address_of_functions: u32,
    pub address_of_names: u32,
    pub address_of_name_ordinals: u32,
}
unsafe impl Pod for ImageExportDirectory {}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ImageImportDescriptor {
    pub original_first_thunk: u32,
    pub time_date_stamp: u32,
    pub forwarder_chain: u32,
    pub name: u32,
    pub first_thunk: u32,
}
unsafe impl Pod for ImageImportDescriptor {}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ImageDelayLoadDescriptor {
    pub attributes: u32,
    pub dll_name_rva: u32,
    pub module_handle_rva: u32,
    pub import_address_table_rva: u32,
    pub import_name_table_rva: u32,
    pub bound_import_address_table_rva: u32,
    pub unload_information_table_rva: u32,
    pub time_date_stamp: u32,
}
unsafe impl Pod for ImageDelayLoadDescriptor {}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ImageBaseRelocation {
    pub virtual_address: u32,
    pub size_of_block: u32,
}
unsafe impl Pod for ImageBaseRelocation {}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ImageTlsDirectory64 {
    pub start_address_of_raw_data: u64,
    pub end_address_of_raw_data: u64,
    pub address_of_index: u64,
    pub address_of_callbacks: u64,
    pub size_of_zero_fill: u32,
    pub characteristics: u32,
}
unsafe impl Pod for ImageTlsDirectory64 {}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ImageLoadConfigDirectory64 {
    pub size: u32,
    pub time_date_stamp: u32,
    pub major_version: u16,
    pub minor_version: u16,
    pub global_flags_clear: u32,
    pub global_flags_set: u32,
    pub critical_section_default_timeout: u32,
    pub de_commit_free_block_threshold: u64,
    pub de_commit_total_free_threshold: u64,
    pub lock_prefix_table: u64,
    pub maximum_allocation_size: u64,
    pub virtual_memory_threshold: u64,
    pub process_affinity_mask: u64,
    pub process_heap_flags: u32,
    pub csd_version: u16,
    pub dependent_load_flags: u16,
    pub edit_list: u64,
    pub security_cookie: u64,
    pub se_handler_table: u64,
    pub se_handler_count: u64,
}
unsafe impl Pod for ImageLoadConfigDirectory64 {}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ImageResourceDirectory {
    pub characteristics: u32,
    pub time_date_stamp: u32,
    pub major_version: u16,
    pub minor_version: u16,
    pub number_of_named_entries: u16,
    pub number_of_id_entries: u16,
}
unsafe impl Pod for ImageResourceDirectory {}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ImageDebugDirectory {
    pub characteristics: u32,
    pub time_date_stamp: u32,
    pub major_version: u16,
    pub minor_version: u16,
    pub debug_type: u32,
    pub size_of_data: u32,
    pub address_of_raw_data: u32,
    pub pointer_to_raw_data: u32,
}
unsafe impl Pod for ImageDebugDirectory {}

// Compile-time PE32+ ABI size assertions
const _: () = assert!(size_of::<ImageDosHeader>() == 64);
const _: () = assert!(size_of::<ImageFileHeader>() == 20);
const _: () = assert!(size_of::<ImageOptionalHeader64>() == 240);
const _: () = assert!(size_of::<ImageSectionHeader>() == 40);
const _: () = assert!(size_of::<ImageExportDirectory>() == 40);
const _: () = assert!(size_of::<ImageImportDescriptor>() == 20);
const _: () = assert!(size_of::<ImageDelayLoadDescriptor>() == 32);
const _: () = assert!(size_of::<ImageBaseRelocation>() == 8);
const _: () = assert!(size_of::<ImageTlsDirectory64>() == 40);
const _: () = assert!(size_of::<ImageResourceDirectory>() == 16);
const _: () = assert!(size_of::<ImageDebugDirectory>() == 28);

/// Parsed PE32+ view over an on-disk `.exe`, `.dll`, or `.sys` byte slice.
pub struct PeImage<'a> {
    pub raw: &'a [u8],
    pub file_header: ImageFileHeader,
    pub optional_header: ImageOptionalHeader64,
    pub sections_offset: usize,
}

impl<'a> PeImage<'a> {
    pub fn parse(raw: &'a [u8]) -> Result<Self, PeError> {
        let dos: ImageDosHeader = read_pod(raw, 0)?;
        if dos.e_magic != IMAGE_DOS_SIGNATURE {
            return Err(PeError::BadDosSignature);
        }

        let nt_off = usize::try_from(dos.e_lfanew).map_err(|_| PeError::BadNtSignature)?;
        let sig: u32 = read_pod(raw, nt_off)?;
        if sig != IMAGE_NT_SIGNATURE {
            return Err(PeError::BadNtSignature);
        }

        let file_off = nt_off + 4;
        let file_header: ImageFileHeader = read_pod(raw, file_off)?;
        if file_header.machine != IMAGE_FILE_MACHINE_AMD64 {
            return Err(PeError::UnsupportedMachine);
        }

        let opt_off = file_off + size_of::<ImageFileHeader>();
        let optional_header: ImageOptionalHeader64 = read_pod(raw, opt_off)?;
        if optional_header.magic != IMAGE_NT_OPTIONAL_HDR64_MAGIC {
return Err(PeError::NotPe32Plus);
}
let sections_offset = opt_off + usize::from(file_header.size_of_optional_header);
Ok(Self {
raw,
file_header,
optional_header,
sections_offset,
})
}
pub fn section(&self, index: u16) -> Result<ImageSectionHeader, PeError> {
if index >= self.file_header.number_of_sections {
return Err(PeError::Pod(PodError::OutOfBounds));
}
let off = self.sections_offset + usize::from(index) * size_of::();
Ok(read_pod(self.raw, off)?)
}
pub fn data_directory(&self, dir: DirectoryIndex) -> Option {
let idx = dir as usize;
if idx >= self.optional_header.number_of_rva_and_sizes as usize {
return None;
}
let entry = self.optional_header.data_directory[idx];
if entry.virtual_address == 0 || entry.size == 0 {
None
} else {
Some(entry)
}
}
/// Converts an RVA (Relative Virtual Address) into a raw file offset.
pub fn rva_to_offset(&self, rva: u32) -> Result<usize, PeError> {
if rva < self.optional_header.size_of_headers {
return Ok(rva as usize);
}
for i in 0..self.file_header.number_of_sections {
let sec = self.section(i)?;
let span = sec.virtual_size.max(sec.size_of_raw_data);
if rva >= sec.virtual_address && rva < sec.virtual_address.saturating_add(span) {
let delta = rva - sec.virtual_address;
if delta >= sec.size_of_raw_data {
return Err(PeError::UnmappedRva(rva));
}
return Ok((sec.pointer_to_raw_data + delta) as usize);
}
}
Err(PeError::UnmappedRva(rva))
}
/// Copies headers and sections into a virtual-memory-sized buffer (size_of_image).
pub fn map_into_buffer(&self, dest: &mut [u8]) -> Result<(), PeError> {
let img_size = self.optional_header.size_of_image as usize;
if dest.len() < img_size {
return Err(PeError::ImageBufferTooSmall);
}
dest[..img_size].fill(0);
let hdr_len = self.optional_header.size_of_headers as usize;
if hdr_len > self.raw.len() || hdr_len > dest.len() {
return Err(PeError::Pod(PodError::OutOfBounds));
}
dest[..hdr_len].copy_from_slice(&self.raw[..hdr_len]);
for i in 0..self.file_header.number_of_sections {
let sec = self.section(i)?;
if sec.size_of_raw_data == 0 {
continue;
}
let src_start = sec.pointer_to_raw_data as usize;
let src_end = src_start.saturating_add(sec.size_of_raw_data as usize);
let dst_start = sec.virtual_address as usize;
let dst_end = dst_start.saturating_add(sec.size_of_raw_data as usize);
if src_end > self.raw.len() || dst_end > dest.len() {
return Err(PeError::Pod(PodError::OutOfBounds));
}
dest[dst_start..dst_end].copy_from_slice(&self.raw[src_start..src_end]);
}
Ok(())
}
/// Applies .reloc base relocations to a mapped image buffer when loaded at actual_base.
pub fn apply_relocations(&self, mapped: &mut [u8], actual_base: u64) -> Result<usize, PeError> {
let delta = actual_base.wrapping_sub(self.optional_header.image_base) as i64;
if delta == 0 {
return Ok(0);
}
let Some(reloc_dir) = self.data_directory(DirectoryIndex::BaseReloc) else {
return Ok(0);
};
let mut cursor = reloc_dir.virtual_address as usize;
let end = cursor.saturating_add(reloc_dir.size as usize);
let mut applied = 0usize;
while cursor + size_of::() <= end {
let block: ImageBaseRelocation = read_pod(mapped, cursor)?;
if block.size_of_block < size_of::() as u32 {
return Err(PeError::InvalidRelocation);
}
let entry_count =
(block.size_of_block as usize - size_of::()) / 2;
let entries_base = cursor + size_of::();
for idx in 0..entry_count {
let raw_entry: u16 = read_pod(mapped, entries_base + idx * 2)?;
let kind = raw_entry >> 12;
let offset = (raw_entry & 0x0FFF) as usize;
let target_rva = (block.virtual_address as usize).saturating_add(offset);
match kind {
reloc_type::IMAGE_REL_BASED_ABSOLUTE => {}
reloc_type::IMAGE_REL_BASED_DIR64 => {
let orig: u64 = read_pod(mapped, target_rva)?;
write_pod(mapped, target_rva, orig.wrapping_add_signed(delta))?;
applied += 1;
}
reloc_type::IMAGE_REL_BASED_HIGHLOW => {
let orig: u32 = read_pod(mapped, target_rva)?;
write_pod(mapped, target_rva, orig.wrapping_add_signed(delta as i32))?;
applied += 1;
}
_ => return Err(PeError::InvalidRelocation),
}
}
cursor += block.size_of_block as usize;
}
Ok(applied)
}
/// Looks up an exported function's RVA by ASCII name in the Export Directory.
pub fn find_export_rva(&self, symbol_name: &[u8]) -> Result<Option, PeError> {
let Some(exp_dir) = self.data_directory(DirectoryIndex::Export) else {
return Ok(None);
};
let exp_off = self.rva_to_offset(exp_dir.virtual_address)?;
let exp: ImageExportDirectory = read_pod(self.raw, exp_off)?;
let names_off = self.rva_to_offset(exp.address_of_names)?;
let ords_off = self.rva_to_offset(exp.address_of_name_ordinals)?;
let funcs_off = self.rva_to_offset(exp.address_of_functions)?;
for i in 0..exp.number_of_names as usize {
let name_rva: u32 = read_pod(self.raw, names_off + i * 4)?;
let name_off = self.rva_to_offset(name_rva)?;
let name = read_cstr_bytes(self.raw, name_off)?;
if name == symbol_name {
let ordinal_idx: u16 = read_pod(self.raw, ords_off + i * 2)?;
let func_rva: u32 = read_pod(self.raw, funcs_off + usize::from(ordinal_idx) * 4)?;
return Ok(Some(func_rva));
}
}
Ok(None)
}
/// Walks the Import Directory and resolves IAT entries using a caller-supplied resolver.
pub fn resolve_imports(&self, mapped: &mut [u8], mut resolver: F) -> Result<usize, PeError>
where
F: FnMut(&[u8], ImportSymbol<'_>) -> Result<u64, PeError>,
{
let Some(imp_dir) = self.data_directory(DirectoryIndex::Import) else {
return Ok(0);
};
let mut desc_rva = imp_dir.virtual_address as usize;
let mut resolved = 0usize;
loop {
let desc: ImageImportDescriptor = read_pod(mapped, desc_rva)?;
if desc.name == 0 && desc.first_thunk == 0 {
break;
}
let dll_name = read_cstr_bytes(mapped, desc.name as usize)?;
let lookup_base = if desc.original_first_thunk != 0 {
desc.original_first_thunk as usize
} else {
desc.first_thunk as usize
};
let iat_base = desc.first_thunk as usize;
let mut slot = 0usize;
loop {
let thunk: u64 = read_pod(mapped, lookup_base + slot * 8)?;
if thunk == 0 {
break;
}
let sym = if (thunk & IMAGE_ORDINAL_FLAG64) != 0 {
ImportSymbol::Ordinal((thunk & 0xFFFF) as u16)
} else {
// Hint (u16) followed immediately by NUL-terminated ASCII name
let name_rva = (thunk as u32) as usize + 2;
ImportSymbol::Name(read_cstr_bytes(mapped, name_rva)?)
};
let addr = resolver(dll_name, sym)?;
write_pod(mapped, iat_base + slot * 8, addr)?;
resolved += 1;
slot += 1;
}
desc_rva += size_of::();
}
Ok(resolved)
}
pub fn tls_directory(&self) -> Result<Option, PeError> {
let Some(dir) = self.data_directory(DirectoryIndex::Tls) else {
return Ok(None);
};
let off = self.rva_to_offset(dir.virtual_address)?;
Ok(Some(read_pod(self.raw, off)?))
}
pub fn load_config_directory(&self) -> Result<Option, PeError> {
let Some(dir) = self.data_directory(DirectoryIndex::LoadConfig) else {
return Ok(None);
};
let off = self.rva_to_offset(dir.virtual_address)?;
Ok(Some(read_pod(self.raw, off)?))
}
pub fn delay_import_descriptor(&self, index: usize) -> Result<Option, PeError> {
let Some(dir) = self.data_directory(DirectoryIndex::DelayImport) else {
return Ok(None);
};
let off = self.rva_to_offset(dir.virtual_address)? + index * size_of::();
let desc: ImageDelayLoadDescriptor = read_pod(self.raw, off)?;
if desc.dll_name_rva == 0 {
Ok(None)
} else {
Ok(Some(desc))
}
}
pub fn resource_root(&self) -> Result<Option, PeError> {
let Some(dir) = self.data_directory(DirectoryIndex::Resource) else {
return Ok(None);
};
let off = self.rva_to_offset(dir.virtual_address)?;
Ok(Some(read_pod(self.raw, off)?))
}
pub fn debug_directory(&self) -> Result<Option, PeError> {
let Some(dir) = self.data_directory(DirectoryIndex::Debug) else {
return Ok(None);
};
let off = self.rva_to_offset(dir.virtual_address)?;
Ok(Some(read_pod(self.raw, off)?))
}
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportSymbol<'a> {
Name(&'a [u8]),
Ordinal(u16),
}

