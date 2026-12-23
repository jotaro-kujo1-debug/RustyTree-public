#![no_std]

use core::mem::size_of;

pub const IMAGE_DOS_SIGNATURE: u16 = 0x5A4D; // "MZ"
pub const IMAGE_NT_SIGNATURE: u32 = 0x0000_4550; // "PE\0\0"
pub const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;
pub const IMAGE_NT_OPTIONAL_HDR64_MAGIC: u16 = 0x020B; // PE32+
pub const IMAGE_NUMBEROF_DIRECTORY_ENTRIES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeError {
    BufferTooSmall,
    BadDosSignature,
    BadNtSignature,
    UnsupportedMachine,
    NotPe32Plus,
    SectionOutOfBounds,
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

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ImageFileHeader {
    pub machine: u16,
    pub number_of_sections: u16,
    pub time_date_stamp: u32,
    pub pointer_to_symbol_table: u32,
    pub number_of_symbols: u32,
    pub size_of_optional_header: u16,
    pub characteristics: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ImageDataDirectory {
    pub virtual_address: u32,
    pub size: u32,
}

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

#[repr(C)]
#[derive(Clone, Copy)]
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

// Compile-time ABI assertions matching Microsoft PE/COFF spec & jgarzik/nk rules
const _: () = assert!(size_of::<ImageDosHeader>() == 64);
const _: () = assert!(size_of::<ImageFileHeader>() == 20);
const _: () = assert!(size_of::<ImageDataDirectory>() == 8);
const _: () = assert!(size_of::<ImageOptionalHeader64>() == 240);
const _: () = assert!(size_of::<ImageSectionHeader>() == 40);

pub fn read_struct<T: Copy>(buf: &[u8], offset: usize) -> Result<T, PeError> {
    let end = offset.checked_add(size_of::<T>()).ok_or(PeError::BufferTooSmall)?;
    if end > buf.len() {
        return Err(PeError::BufferTooSmall);
    }
    // SAFETY: Bounds were verified above, and T is Copy with no invalid bit patterns.
    let val = unsafe { core::ptr::read_unaligned(buf.as_ptr().add(offset) as *const T) };
    Ok(val)
}

pub fn parse_pe64_headers(image: &[u8]) -> Result<(ImageFileHeader, ImageOptionalHeader64, usize), PeError> {
    let dos: ImageDosHeader = read_struct(image, 0)?;
    if dos.e_magic != IMAGE_DOS_SIGNATURE {
        return Err(PeError::BadDosSignature);
    }

    let nt_offset = usize::try_from(dos.e_lfanew).map_err(|_| PeError::BadNtSignature)?;
    let sig: u32 = read_struct(image, nt_offset)?;
    if sig != IMAGE_NT_SIGNATURE {
        return Err(PeError::BadNtSignature);
    }

    let file_hdr_offset = nt_offset + 4;
    let file_hdr: ImageFileHeader = read_struct(image, file_hdr_offset)?;
    if file_hdr.machine != IMAGE_FILE_MACHINE_AMD64 {
        return Err(PeError::UnsupportedMachine);
    }

    let opt_hdr_offset = file_hdr_offset + size_of::<ImageFileHeader>();
    let opt_hdr: ImageOptionalHeader64 = read_struct(image, opt_hdr_offset)?;
    if opt_hdr.magic != IMAGE_NT_OPTIONAL_HDR64_MAGIC {
        return Err(PeError::NotPe32Plus);
    }

    let sections_offset = opt_hdr_offset + usize::from(file_hdr.size_of_optional_header);
    Ok((file_hdr, opt_hdr, sections_offset))
}
