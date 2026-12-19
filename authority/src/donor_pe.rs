//! PE header/import parser model: DOS stub, PE signature, COFF header,
//! optional header + data directories, section table, import / delay-import
//! descriptors with hint/name and ordinal thunks, export names, and a
//! driver-vs-user classification derived from subsystem + imported modules.
//!
//! Original, std-only, self-contained. This is a read-only model over a
//! caller-supplied byte slice: it never loads, maps, relocates, or executes
//! anything, and it does not verify the Authenticode signature (the
//! certificate directory is only reported). Malformed input yields a typed
//! [`PeError`], never a panic: every read is bounds- and overflow-checked,
//! and descriptor/thunk/name counts are capped so a hostile header cannot
//! force unbounded work.
//!
//! Pinned semantics:
//! * `e_lfanew` (DOS header offset 0x3c) must point past the 64-byte DOS
//!   header at a `PE\0\0` signature; section count is capped at 96, the
//!   loader limit.
//! * Only PE32 (`0x10b`) and PE32+ (`0x20b`) optional headers are decoded;
//!   a zero optional-header size is a COFF object, not an error.
//! * RVA mapping: RVAs below `SizeOfHeaders` map identically into the file;
//!   otherwise the containing section maps them, but only within its raw
//!   data — the zero-fill tail past raw size is reported unmapped, because
//!   there are no file bytes to read there.
//! * Import thunks come from the original first thunk when present, else
//!   the first thunk (bound imports). Delay-import descriptors honour the
//!   RVA-based attribute bit; VA-based addresses are rebased by image base.
//! * Classification is evidence-based: a native-subsystem image, or any
//!   image importing a kernel module (`ntoskrnl.exe`, `hal.dll`,
//!   `wdfldr.sys`, ...), is a kernel driver regardless of file name.
use std::fmt;
// --- Limits (loader-shaped caps, not guesses about real images) ---
pub const MAX_SECTIONS: usize = 96; pub const MAX_IMPORT_DLLS: usize = 1024; pub const MAX_THUNKS_PER_DLL: usize = 16384;
pub const MAX_EXPORT_NAMES: usize = 65536; pub const MAX_NAME_LEN: usize = 4096; pub const DOS_MAGIC: u16 = 0x5a4d; // "MZ"
pub const PE_SIGNATURE: u32 = 0x0000_4550; // "PE\0\0"
pub const OPT_MAGIC_PE32: u16 = 0x10b; pub const OPT_MAGIC_PE32_PLUS: u16 = 0x20b;
// Data-directory indices used by this model.
pub const DIR_EXPORT: usize = 0; pub const DIR_IMPORT: usize = 1; pub const DIR_RESOURCE: usize = 2;
pub const DIR_EXCEPTION: usize = 3; pub const DIR_CERTIFICATE: usize = 4; // file offset, not an RVA
pub const DIR_RELOCATION: usize = 5; pub const DIR_DEBUG: usize = 6; pub const DIR_TLS: usize = 9;
pub const DIR_LOAD_CONFIG: usize = 10; pub const DIR_IAT: usize = 12; pub const DIR_DELAY_IMPORT: usize = 13;
// --- Errors ---
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PeError {
    TooSmall { len: usize }, BadDosSignature { found: u16 }, BadPeSignature { offset: u32, found: u32 },
    InvalidPeOffset { offset: u32 }, Truncated { what: &'static str, offset: usize, needed: usize, len: usize },
    TooManySections { count: u16 }, UnsupportedOptionalMagic { magic: u16 }, RvaNotMapped { rva: u32 },
    UnterminatedString { rva: u32 }, InvalidString { rva: u32 }, TooManyImportDlls, TooManyThunks { dll: String },
    TooManyExportNames { count: u32 }, InvalidImport { dll_index: usize, reason: &'static str }, Overflow { what: &'static str },
}
impl fmt::Display for PeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooSmall { len } => write!(f, "file too small for a DOS header: {len} bytes"),
            Self::BadDosSignature { found } => write!(f, "bad DOS signature {found:#06x}, want MZ"),
            Self::BadPeSignature { offset, found } => {
                write!(f, "bad PE signature {found:#010x} at {offset:#x}")
            }
            Self::InvalidPeOffset { offset } => write!(f, "e_lfanew {offset:#x} overlaps DOS header"),
            Self::Truncated { what, offset, needed, len } => {
                write!(f, "{what} truncated at {offset:#x}: need {needed} bytes, file is {len}")
            }
            Self::TooManySections { count } => write!(f, "{count} sections exceeds loader cap 96"),
            Self::UnsupportedOptionalMagic { magic } => {
                write!(f, "unsupported optional-header magic {magic:#06x}")
            }
            Self::RvaNotMapped { rva } => write!(f, "RVA {rva:#x} has no file bytes"),
            Self::UnterminatedString { rva } => write!(f, "string at RVA {rva:#x} is not terminated"),
            Self::InvalidString { rva } => write!(f, "string at RVA {rva:#x} is not printable ASCII"),
            Self::TooManyImportDlls => write!(f, "import descriptor count exceeds cap"),
            Self::TooManyThunks { dll } => write!(f, "thunk count for {dll} exceeds cap"),
            Self::TooManyExportNames { count } => write!(f, "{count} export names exceeds cap"),
            Self::InvalidImport { dll_index, reason } => {
                write!(f, "import descriptor {dll_index}: {reason}")
            }
            Self::Overflow { what } => write!(f, "arithmetic overflow computing {what}"),
        }
    }
}
impl std::error::Error for PeError {}
pub type PeResult<T> = Result<T, PeError>;
// --- Checked little-endian reads over the file bytes ---
fn slice_at<'a>(b: &'a [u8], what: &'static str, off: usize, n: usize) -> PeResult<&'a [u8]> {
    let end = off.checked_add(n).ok_or(PeError::Overflow { what })?;
    b.get(off..end).ok_or(PeError::Truncated { what, offset: off, needed: n, len: b.len() })
}
fn u16_at(b: &[u8], what: &'static str, off: usize) -> PeResult<u16> {
    let s = slice_at(b, what, off, 2)?; Ok(u16::from_le_bytes([s[0], s[1]]))
}
fn u32_at(b: &[u8], what: &'static str, off: usize) -> PeResult<u32> {
    let s = slice_at(b, what, off, 4)?; Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
fn u64_at(b: &[u8], what: &'static str, off: usize) -> PeResult<u64> {
    let s = slice_at(b, what, off, 8)?; Ok(u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}
// --- COFF machine / characteristics / subsystem ---
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Machine { Unknown(u16), I386, Amd64, Arm, ArmNt, Arm64, Ia64, RiscV64, LoongArch64 }
impl Machine {
    pub fn from_u16(v: u16) -> Self {
        match v {
            0x014c => Self::I386, 0x8664 => Self::Amd64, 0x01c0 => Self::Arm,
            0x01c4 => Self::ArmNt, 0xaa64 => Self::Arm64, 0x0200 => Self::Ia64,
            0x5064 => Self::RiscV64, 0x6264 => Self::LoongArch64, other => Self::Unknown(other),
        }
    }
    pub fn to_u16(self) -> u16 {
        match self {
            Self::I386 => 0x014c, Self::Amd64 => 0x8664, Self::Arm => 0x01c0,
            Self::ArmNt => 0x01c4, Self::Arm64 => 0xaa64, Self::Ia64 => 0x0200,
            Self::RiscV64 => 0x5064, Self::LoongArch64 => 0x6264, Self::Unknown(v) => v,
        }
    }
    pub fn is_64bit(self) -> bool {
        matches!(self, Self::Amd64 | Self::Arm64 | Self::Ia64 | Self::RiscV64 | Self::LoongArch64)
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::I386 => "i386", Self::Amd64 => "amd64", Self::Arm => "arm",
            Self::ArmNt => "armnt", Self::Arm64 => "arm64", Self::Ia64 => "ia64",
            Self::RiscV64 => "riscv64", Self::LoongArch64 => "loongarch64", Self::Unknown(_) => "unknown",
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Characteristics(pub u16);
impl Characteristics {
    pub const RELOCS_STRIPPED: u16 = 0x0001; pub const EXECUTABLE_IMAGE: u16 = 0x0002;
    pub const LARGE_ADDRESS_AWARE: u16 = 0x0020; pub const MACHINE_32BIT: u16 = 0x0100; pub const DEBUG_STRIPPED: u16 = 0x0200;
    pub const SYSTEM: u16 = 0x1000; pub const DLL: u16 = 0x2000;
    pub fn contains(self, flag: u16) -> bool { self.0 & flag == flag }
    pub fn is_dll(self) -> bool { self.contains(Self::DLL) }
    pub fn is_executable(self) -> bool { self.contains(Self::EXECUTABLE_IMAGE) }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Subsystem {
    Unknown(u16), Native, WindowsGui, WindowsCui, Os2Cui, PosixCui,
    NativeWindows, WindowsCeGui, EfiApplication, EfiBootServiceDriver, EfiRuntimeDriver, EfiRom, Xbox, WindowsBootApplication,
}
impl Subsystem {
    pub fn from_u16(v: u16) -> Self {
        match v {
            1 => Self::Native, 2 => Self::WindowsGui, 3 => Self::WindowsCui,
            5 => Self::Os2Cui, 7 => Self::PosixCui, 8 => Self::NativeWindows, 9 => Self::WindowsCeGui, 10 => Self::EfiApplication,
            11 => Self::EfiBootServiceDriver, 12 => Self::EfiRuntimeDriver,
            13 => Self::EfiRom, 14 => Self::Xbox, 16 => Self::WindowsBootApplication, other => Self::Unknown(other),
        }
    }
    pub fn to_u16(self) -> u16 {
        match self {
            Self::Native => 1, Self::WindowsGui => 2, Self::WindowsCui => 3,
            Self::Os2Cui => 5, Self::PosixCui => 7, Self::NativeWindows => 8, Self::WindowsCeGui => 9, Self::EfiApplication => 10,
            Self::EfiBootServiceDriver => 11, Self::EfiRuntimeDriver => 12,
            Self::EfiRom => 13, Self::Xbox => 14, Self::WindowsBootApplication => 16, Self::Unknown(v) => v,
        }
    }
    pub fn is_efi(self) -> bool {
        matches!(self, Self::EfiApplication | Self::EfiBootServiceDriver
            | Self::EfiRuntimeDriver | Self::EfiRom)
    }
}
// --- Headers ---
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoffHeader {
    pub machine: Machine, pub number_of_sections: u16, pub time_date_stamp: u32,
    pub pointer_to_symbol_table: u32, pub number_of_symbols: u32, pub size_of_optional_header: u16,
    pub characteristics: Characteristics,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DataDirectory { pub rva: u32, pub size: u32 }
impl DataDirectory {
    pub fn is_present(self) -> bool { self.rva != 0 && self.size != 0 }
    pub fn end_rva(self) -> Option<u32> { self.rva.checked_add(self.size) }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionalHeader {
    pub is_64bit: bool, pub linker_version: (u8, u8), pub size_of_code: u32,
    pub size_of_initialized_data: u32, pub size_of_uninitialized_data: u32, pub address_of_entry_point: u32,
    pub base_of_code: u32, pub image_base: u64, pub section_alignment: u32, pub file_alignment: u32,
    pub size_of_image: u32, pub size_of_headers: u32, pub check_sum: u32, pub subsystem: Subsystem,
    pub dll_characteristics: u16, pub number_of_rva_and_sizes: u32, pub directories: Vec<DataDirectory>,
}
impl OptionalHeader {
    pub const DLL_DYNAMIC_BASE: u16 = 0x0040; pub const DLL_FORCE_INTEGRITY: u16 = 0x0080; pub const DLL_NX_COMPAT: u16 = 0x0100;
    pub const DLL_NO_SEH: u16 = 0x0400; pub const DLL_GUARD_CF: u16 = 0x4000;
    pub fn directory(&self, index: usize) -> DataDirectory {
        self.directories.get(index).copied().unwrap_or_default()
    }
    pub fn has_dll_flag(&self, flag: u16) -> bool { self.dll_characteristics & flag == flag }
    /// Certificate table location: a file offset/size pair, unlike every
    /// other directory. `None` when unsigned.
    pub fn certificate(&self) -> Option<(u32, u32)> {
        let d = self.directory(DIR_CERTIFICATE); if d.rva != 0 && d.size != 0 { Some((d.rva, d.size)) } else { None }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub name: String, // 8 raw bytes, NUL-trimmed; "/<n>" = COFF string-table ref
    pub raw_name: [u8; 8], pub virtual_size: u32, pub virtual_address: u32, pub size_of_raw_data: u32,
    pub pointer_to_raw_data: u32, pub characteristics: u32,
}
impl Section {
    pub const CNT_CODE: u32 = 0x0000_0020; pub const CNT_INITIALIZED_DATA: u32 = 0x0000_0040;
    pub const CNT_UNINITIALIZED_DATA: u32 = 0x0000_0080; pub const MEM_DISCARDABLE: u32 = 0x0200_0000;
    pub const MEM_NOT_PAGED: u32 = 0x0800_0000; // nonpaged pool, kernel images
    pub const MEM_EXECUTE: u32 = 0x2000_0000; pub const MEM_READ: u32 = 0x4000_0000; pub const MEM_WRITE: u32 = 0x8000_0000;
    pub fn has(&self, flag: u32) -> bool { self.characteristics & flag == flag }
    pub fn is_code(&self) -> bool { self.has(Self::CNT_CODE) }
    pub fn is_executable(&self) -> bool { self.has(Self::MEM_EXECUTE) }
    pub fn is_readable(&self) -> bool { self.has(Self::MEM_READ) }
    pub fn is_writable(&self) -> bool { self.has(Self::MEM_WRITE) }
    pub fn is_non_paged(&self) -> bool { self.has(Self::MEM_NOT_PAGED) }
    /// Virtual span; a zero virtual size means the raw size is the span.
    pub fn virtual_span(&self) -> u32 {
        if self.virtual_size == 0 { self.size_of_raw_data } else { self.virtual_size }
    }
    pub fn contains_rva(&self, rva: u32) -> bool {
        rva >= self.virtual_address
            && (rva - self.virtual_address) < self.virtual_span().max(self.size_of_raw_data)
    }
    pub fn raw_end(&self) -> Option<u32> {
        self.pointer_to_raw_data.checked_add(self.size_of_raw_data)
    }
    pub fn raw_exceeds_file(&self, file_len: usize) -> bool {
        self.size_of_raw_data > 0
            && self.raw_end().map_or(true, |end| end as usize > file_len)
    }
}
// --- Imports / exports ---
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportBy {
    Name { hint: u16, name: String }, Ordinal(u16),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedFunction {
    pub by: ImportBy, pub thunk_rva: u32, // RVA of this thunk slot in the lookup table
}
impl ImportedFunction {
    pub fn name(&self) -> Option<&str> {
        match &self.by { ImportBy::Name { name, .. } => Some(name), ImportBy::Ordinal(_) => None }
    }
    pub fn ordinal(&self) -> Option<u16> {
        match &self.by { ImportBy::Ordinal(o) => Some(*o), ImportBy::Name { .. } => None }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportDll {
    pub name: String, pub original_first_thunk: u32, pub first_thunk: u32, pub time_date_stamp: u32,
    pub forwarder_chain: u32, pub delay_loaded: bool, pub functions: Vec<ImportedFunction>,
}
impl ImportDll {
    pub fn imports_function(&self, name: &str) -> bool {
        self.functions.iter().any(|f| f.name().map_or(false, |n| n.eq_ignore_ascii_case(name)))
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exports {
    pub dll_name: Option<String>, pub ordinal_base: u32, pub number_of_functions: u32,
    pub names: Vec<String>, // as stored (loader expects them sorted)
}
// --- Classification ---
/// Modules that only exist in kernel mode; importing one is conclusive
/// evidence the image is a driver, whatever its subsystem claims.
pub const KERNEL_IMPORTS: &[&str] = &[
    "ntoskrnl.exe", "hal.dll", "kdcom.dll", "wdfldr.sys", "fltmgr.sys",
    "ndis.sys", "storport.sys", "scsiport.sys", "classpnp.sys", "win32k.sys",
    "dxgkrnl.sys", "ks.sys", "portcls.sys", "fwpkclnt.sys", "netio.sys",
    "clfs.sys", "ksecdd.sys", "cng.sys", "usbport.sys", "usbd.sys",
    "videoprt.sys", "watchdog.sys", "wmilib.sys", "pci.sys", "acpi.sys",
];
pub fn is_kernel_import(dll: &str) -> bool {
    KERNEL_IMPORTS.iter().any(|k| k.eq_ignore_ascii_case(dll))
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageClass {
    Object, KernelDriver, NativeImage, UserExecutable, UserLibrary, EfiApplication, EfiBootDriver, EfiRuntimeDriver, Unknown,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DriverKind {
    NotDriver, Wdm, Kmdf, Minifilter, Ndis, Storage, Display, Win32k, Audio, Usb, NetworkFilter, Hal, GenericKernel,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PeWarning {
    EntryPointZero, EntryPointNotExecutable, WritableExecutableSection, SectionRawBeyondEof,
    ImportDirectoryWritable, DllWithoutRelocations, NoNxCompat, OverlappingSections,
}
// --- The parsed image ---
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeImage {
    pub pe_offset: u32, // e_lfanew
    pub coff: CoffHeader, pub optional: Option<OptionalHeader>, // None = COFF object
    pub sections: Vec<Section>, pub imports: Vec<ImportDll>, pub delay_imports: Vec<ImportDll>,
    pub exports: Option<Exports>, pub file_len: usize,
}
impl PeImage {
    /// Full parse: headers, sections, imports, delay imports, export names.
    pub fn parse(bytes: &[u8]) -> PeResult<Self> {
        let mut img = Self::parse_headers(bytes)?; if img.optional.is_some() {
            img.imports = img.parse_import_dir(bytes, DIR_IMPORT, false)?;
            img.delay_imports = img.parse_import_dir(bytes, DIR_DELAY_IMPORT, true)?; img.exports = img.parse_exports(bytes)?;
        }
        Ok(img)
    }
    /// Headers and sections only; import/export lists stay empty. Use when
    /// classifying many files cheaply or when the import data may be absent.
    pub fn parse_headers(bytes: &[u8]) -> PeResult<Self> {
        if bytes.len() < 64 {
            // Still distinguish a wrong magic in a short file from mere size.
            if bytes.len() >= 2 {
                let magic = u16_at(bytes, "DOS header", 0)?;
                if magic != DOS_MAGIC { return Err(PeError::BadDosSignature { found: magic }); }
            }
            return Err(PeError::TooSmall { len: bytes.len() });
        }
        let magic = u16_at(bytes, "DOS header", 0)?;
        if magic != DOS_MAGIC { return Err(PeError::BadDosSignature { found: magic }); }
        let pe_offset = u32_at(bytes, "e_lfanew", 0x3c)?;
        if pe_offset < 64 { return Err(PeError::InvalidPeOffset { offset: pe_offset }); }
        let pe = pe_offset as usize; let sig = u32_at(bytes, "PE signature", pe)?; if sig != PE_SIGNATURE {
            return Err(PeError::BadPeSignature { offset: pe_offset, found: sig });
        }
        let coff_off = pe + 4; let coff = CoffHeader {
            machine: Machine::from_u16(u16_at(bytes, "COFF header", coff_off)?),
            number_of_sections: u16_at(bytes, "COFF header", coff_off + 2)?,
            time_date_stamp: u32_at(bytes, "COFF header", coff_off + 4)?,
            pointer_to_symbol_table: u32_at(bytes, "COFF header", coff_off + 8)?,
            number_of_symbols: u32_at(bytes, "COFF header", coff_off + 12)?,
            size_of_optional_header: u16_at(bytes, "COFF header", coff_off + 16)?,
            characteristics: Characteristics(u16_at(bytes, "COFF header", coff_off + 18)?),
        }; if coff.number_of_sections as usize > MAX_SECTIONS {
            return Err(PeError::TooManySections { count: coff.number_of_sections });
        }
        let opt_off = coff_off + 20; let opt_size = coff.size_of_optional_header as usize; let optional = if opt_size == 0 {
            None
        } else {
            slice_at(bytes, "optional header", opt_off, opt_size)?; Some(Self::parse_optional(bytes, opt_off, opt_size)?)
        }; let sect_off = opt_off + opt_size; let mut sections = Vec::with_capacity(coff.number_of_sections as usize);
        for i in 0..coff.number_of_sections as usize {
            let o = sect_off + i * 40; let raw = slice_at(bytes, "section table", o, 40)?;
            let mut raw_name = [0u8; 8]; raw_name.copy_from_slice(&raw[..8]);
            let name_bytes: Vec<u8> = raw_name.iter().copied().take_while(|&c| c != 0).collect(); sections.push(Section {
                name: String::from_utf8_lossy(&name_bytes).into_owned(), raw_name, virtual_size: u32_at(bytes, "section", o + 8)?,
                virtual_address: u32_at(bytes, "section", o + 12)?, size_of_raw_data: u32_at(bytes, "section", o + 16)?,
                pointer_to_raw_data: u32_at(bytes, "section", o + 20)?, characteristics: u32_at(bytes, "section", o + 36)?,
            });
        }
        Ok(Self { pe_offset, coff, optional, sections,
                  imports: Vec::new(), delay_imports: Vec::new(), exports: None, file_len: bytes.len() })
    }
    fn parse_optional(b: &[u8], o: usize, opt_size: usize) -> PeResult<OptionalHeader> {
        let magic = u16_at(b, "optional header", o)?; let is_64bit = match magic {
            OPT_MAGIC_PE32 => false, OPT_MAGIC_PE32_PLUS => true,
            other => return Err(PeError::UnsupportedOptionalMagic { magic: other }),
        };
        // Fixed part up to the directories: 96 bytes PE32, 112 PE32+.
        let fixed = if is_64bit { 112 } else { 96 }; if opt_size < fixed {
            return Err(PeError::Truncated {
                what: "optional header", offset: o, needed: fixed, len: o + opt_size,
            });
        }
        let image_base = if is_64bit {
            u64_at(b, "optional header", o + 24)?
        } else {
            u32_at(b, "optional header", o + 28)? as u64
        }; let num_dirs_off = o + if is_64bit { 108 } else { 92 };
        let number_of_rva_and_sizes = u32_at(b, "optional header", num_dirs_off)?; let avail = (opt_size - fixed) / 8;
        let count = (number_of_rva_and_sizes as usize).min(16).min(avail);
        let mut directories = Vec::with_capacity(count); for i in 0..count {
            let d = o + fixed + i * 8; directories.push(DataDirectory {
                rva: u32_at(b, "data directory", d)?, size: u32_at(b, "data directory", d + 4)?,
            });
        }
        Ok(OptionalHeader {
            is_64bit, linker_version: (b[o + 2], b[o + 3]), size_of_code: u32_at(b, "optional header", o + 4)?,
            size_of_initialized_data: u32_at(b, "optional header", o + 8)?,
            size_of_uninitialized_data: u32_at(b, "optional header", o + 12)?,
            address_of_entry_point: u32_at(b, "optional header", o + 16)?,
            base_of_code: u32_at(b, "optional header", o + 20)?, image_base,
            section_alignment: u32_at(b, "optional header", o + 32)?, file_alignment: u32_at(b, "optional header", o + 36)?,
            size_of_image: u32_at(b, "optional header", o + 56)?, size_of_headers: u32_at(b, "optional header", o + 60)?,
            check_sum: u32_at(b, "optional header", o + 64)?,
            subsystem: Subsystem::from_u16(u16_at(b, "optional header", o + 68)?),
            dll_characteristics: u16_at(b, "optional header", o + 70)?, number_of_rva_and_sizes, directories,
        })
    }
    // --- RVA translation ---
    pub fn rva_to_offset(&self, rva: u32) -> PeResult<usize> {
        if let Some(opt) = &self.optional {
            if rva < opt.size_of_headers && (rva as usize) < self.file_len {
                return Ok(rva as usize);
            }
        }
        for s in &self.sections {
            if s.contains_rva(rva) {
                let delta = rva - s.virtual_address; if delta >= s.size_of_raw_data {
                    return Err(PeError::RvaNotMapped { rva }); // zero-fill tail
                }
                let off = s.pointer_to_raw_data.checked_add(delta)
                    .ok_or(PeError::Overflow { what: "section file offset" })?; if (off as usize) >= self.file_len {
                    return Err(PeError::RvaNotMapped { rva });
                }
                return Ok(off as usize);
            }
        }
        Err(PeError::RvaNotMapped { rva })
    }
    fn u16_rva(&self, b: &[u8], rva: u32) -> PeResult<u16> {
        u16_at(b, "RVA data", self.rva_to_offset(rva)?)
    }
    fn u32_rva(&self, b: &[u8], rva: u32) -> PeResult<u32> {
        u32_at(b, "RVA data", self.rva_to_offset(rva)?)
    }
    fn cstr_rva(&self, b: &[u8], rva: u32) -> PeResult<String> {
        let start = self.rva_to_offset(rva)?; let mut end = start; loop {
            if end >= b.len() || end - start > MAX_NAME_LEN {
                return Err(PeError::UnterminatedString { rva });
            }
            let c = b[end]; if c == 0 { break; }
            if !(0x20..=0x7e).contains(&c) { return Err(PeError::InvalidString { rva }); }
            end += 1;
        }
        if end == start { return Err(PeError::InvalidString { rva }); }
        Ok(String::from_utf8_lossy(&b[start..end]).into_owned())
    }
    fn parse_thunks(&self, b: &[u8], table_rva: u32, dll: &str) -> PeResult<Vec<ImportedFunction>> {
        let is64 = self.optional.as_ref().map_or(false, |o| o.is_64bit); let step: u32 = if is64 { 8 } else { 4 };
        let ordinal_flag: u64 = if is64 { 1 << 63 } else { 1 << 31 }; let mut out = Vec::new(); for i in 0..MAX_THUNKS_PER_DLL {
            let thunk_rva = table_rva.checked_add((i as u32) * step)
                .ok_or(PeError::Overflow { what: "thunk RVA" })?; let off = self.rva_to_offset(thunk_rva)?;
            let value = if is64 { u64_at(b, "thunk", off)? } else { u32_at(b, "thunk", off)? as u64 };
            if value == 0 { return Ok(out); }
            let by = if value & ordinal_flag != 0 {
                ImportBy::Ordinal((value & 0xffff) as u16)
            } else {
                let hn_rva = (value & 0x7fff_ffff) as u32; let hint = self.u16_rva(b, hn_rva)?;
                let name = self.cstr_rva(b, hn_rva.checked_add(2)
                    .ok_or(PeError::Overflow { what: "hint/name RVA" })?)?; ImportBy::Name { hint, name }
            }; out.push(ImportedFunction { by, thunk_rva });
        }
        Err(PeError::TooManyThunks { dll: dll.to_string() })
    }
    fn parse_import_dir(&self, b: &[u8], dir_index: usize, delay: bool) -> PeResult<Vec<ImportDll>> {
        let opt = match &self.optional { Some(o) => o, None => return Ok(Vec::new()) };
        let dir = opt.directory(dir_index); if !dir.is_present() { return Ok(Vec::new()); }
        let desc_size: u32 = if delay { 32 } else { 20 }; let mut out = Vec::new(); for i in 0..MAX_IMPORT_DLLS {
            let base = dir.rva.checked_add((i as u32) * desc_size)
                .ok_or(PeError::Overflow { what: "import descriptor RVA" })?; let field = |n: u32| self.u32_rva(b, base + n);
            // Delay descriptors: attrs, name, module handle, IAT, INT, ...
            // Normal descriptors: OFT, stamp, forwarder, name, FT.
            let (name_field, thunk_field, first_thunk, stamp, forwarder, rva_based) = if delay {
                let attrs = field(0)?; (field(4)?, field(16)?, field(12)?, field(28)?, 0, attrs & 1 != 0)
            } else {
                (field(12)?, field(0)?, field(16)?, field(4)?, field(8)?, true)
            }; if name_field == 0 && thunk_field == 0 && first_thunk == 0 {
                return Ok(out); // all-zero terminator (remaining fields too)
            }
            if name_field == 0 {
                return Err(PeError::InvalidImport { dll_index: i, reason: "null DLL name RVA" });
            }
            // VA-based delay descriptors store virtual addresses, not RVAs.
            let rebase = |v: u32| -> PeResult<u32> {
                if rva_based || v == 0 { return Ok(v); }
                (v as u64).checked_sub(opt.image_base)
                    .and_then(|r| u32::try_from(r).ok())
                    .ok_or(PeError::InvalidImport { dll_index: i, reason: "VA below image base" })
            }; let name = self.cstr_rva(b, rebase(name_field)?)?;
            let lookup = if thunk_field != 0 { thunk_field } else { first_thunk }; if lookup == 0 {
                return Err(PeError::InvalidImport { dll_index: i, reason: "no thunk table" });
            }
            let functions = self.parse_thunks(b, rebase(lookup)?, &name)?; out.push(ImportDll {
                name, original_first_thunk: if delay { rebase(thunk_field)? } else { thunk_field },
                first_thunk: rebase(first_thunk)?, time_date_stamp: stamp, forwarder_chain: forwarder,
                delay_loaded: delay, functions,
            });
        }
        Err(PeError::TooManyImportDlls)
    }
    fn parse_exports(&self, b: &[u8]) -> PeResult<Option<Exports>> {
        let opt = match &self.optional { Some(o) => o, None => return Ok(None) };
        let dir = opt.directory(DIR_EXPORT); if !dir.is_present() { return Ok(None); }
        if dir.size < 40 {
            return Err(PeError::Truncated {
                what: "export directory", offset: dir.rva as usize, needed: 40, len: dir.size as usize,
            });
        }
        let f = |n: u32| self.u32_rva(b, dir.rva + n); let name_rva = f(12)?;
        let dll_name = if name_rva != 0 { Some(self.cstr_rva(b, name_rva)?) } else { None };
        let number_of_names = f(24)?; if number_of_names as usize > MAX_EXPORT_NAMES {
            return Err(PeError::TooManyExportNames { count: number_of_names });
        }
        let names_rva = f(32)?; let mut names = Vec::with_capacity(number_of_names as usize); for i in 0..number_of_names {
            let entry = names_rva.checked_add(i * 4)
                .ok_or(PeError::Overflow { what: "export name table" })?; names.push(self.cstr_rva(b, self.u32_rva(b, entry)?)?);
        }
        Ok(Some(Exports {
            dll_name, ordinal_base: f(16)?, number_of_functions: f(20)?, names,
        }))
    }
    // --- Queries ---
    pub fn is_dll(&self) -> bool { self.coff.characteristics.is_dll() }
    pub fn is_64bit(&self) -> bool {
        self.optional.as_ref().map_or(self.coff.machine.is_64bit(), |o| o.is_64bit)
    }
    pub fn subsystem(&self) -> Option<Subsystem> { self.optional.as_ref().map(|o| o.subsystem) }
    pub fn section(&self, name: &str) -> Option<&Section> {
        self.sections.iter().find(|s| s.name.eq_ignore_ascii_case(name))
    }
    pub fn section_containing(&self, rva: u32) -> Option<&Section> {
        self.sections.iter().find(|s| s.contains_rva(rva))
    }
    pub fn entry_section(&self) -> Option<&Section> {
        let entry = self.optional.as_ref()?.address_of_entry_point; if entry == 0 { None } else { self.section_containing(entry) }
    }
    pub fn import_dll_names(&self) -> Vec<&str> {
        self.imports.iter().chain(&self.delay_imports).map(|d| d.name.as_str()).collect()
    }
    pub fn imports_dll(&self, name: &str) -> bool {
        self.imports.iter().chain(&self.delay_imports)
            .any(|d| d.name.eq_ignore_ascii_case(name))
    }
    pub fn imports_function(&self, dll: &str, function: &str) -> bool {
        self.imports.iter().chain(&self.delay_imports)
            .filter(|d| d.name.eq_ignore_ascii_case(dll))
            .any(|d| d.imports_function(function))
    }
    pub fn total_imported_functions(&self) -> usize {
        self.imports.iter().chain(&self.delay_imports).map(|d| d.functions.len()).sum()
    }
    pub fn has_kernel_imports(&self) -> bool {
        self.import_dll_names().iter().any(|n| is_kernel_import(n))
    }
    /// Bytes past the last section's raw data (overlay; a certificate table
    /// normally lives there, so signed files report nonzero).
    pub fn overlay_len(&self) -> usize {
        let end = self.sections.iter().filter_map(|s| s.raw_end()).max().unwrap_or(0) as usize; self.file_len.saturating_sub(end)
    }
    pub fn classify(&self) -> ImageClass {
        let opt = match &self.optional { Some(o) => o, None => return ImageClass::Object }; match opt.subsystem {
            Subsystem::EfiApplication => return ImageClass::EfiApplication,
            Subsystem::EfiBootServiceDriver => return ImageClass::EfiBootDriver,
            Subsystem::EfiRuntimeDriver => return ImageClass::EfiRuntimeDriver, _ => {}
        }
        if self.has_kernel_imports()
            || (opt.subsystem == Subsystem::Native && self.is_dll()) {
            return ImageClass::KernelDriver;
        }
        if opt.subsystem == Subsystem::Native { return ImageClass::NativeImage; }
        if self.is_dll() { ImageClass::UserLibrary } else { ImageClass::UserExecutable }
    }
    pub fn is_driver(&self) -> bool { self.classify() == ImageClass::KernelDriver }
    /// Finer driver family from the most specific imported kernel module.
    /// Priority is deliberate: a minifilter also imports `ntoskrnl.exe`,
    /// and a KMDF driver imports both `wdfldr.sys` and `ntoskrnl.exe`.
    pub fn driver_kind(&self) -> DriverKind {
        if !self.is_driver() { return DriverKind::NotDriver; }
        let has = |n: &str| self.imports_dll(n); if has("fltmgr.sys") { DriverKind::Minifilter }
        else if has("wdfldr.sys") { DriverKind::Kmdf }
        else if has("ndis.sys") { DriverKind::Ndis }
        else if has("storport.sys") || has("scsiport.sys") || has("classpnp.sys") {
            DriverKind::Storage
        } else if has("win32k.sys") { DriverKind::Win32k }
        else if has("dxgkrnl.sys") || has("videoprt.sys") { DriverKind::Display }
        else if has("portcls.sys") || has("ks.sys") { DriverKind::Audio }
        else if has("usbport.sys") || has("usbd.sys") { DriverKind::Usb }
        else if has("fwpkclnt.sys") || has("netio.sys") { DriverKind::NetworkFilter }
        else if has("ntoskrnl.exe") { DriverKind::Wdm }
        else if has("hal.dll") { DriverKind::Hal }
        else { DriverKind::GenericKernel }
    }
    /// Structural red flags a loader or reviewer would care about. Absence
    /// of warnings is not a safety claim; presence is concrete evidence.
    pub fn warnings(&self) -> Vec<PeWarning> {
        let mut out = Vec::new(); if let Some(opt) = &self.optional {
            if opt.address_of_entry_point == 0 && !self.is_dll() {
                out.push(PeWarning::EntryPointZero);
            } else if opt.address_of_entry_point != 0
                && self.entry_section().map_or(true, |s| !s.is_executable()) {
                out.push(PeWarning::EntryPointNotExecutable);
            }
            let imp = opt.directory(DIR_IMPORT); if imp.is_present()
                && self.section_containing(imp.rva).map_or(false, |s| s.is_writable()) {
                out.push(PeWarning::ImportDirectoryWritable);
            }
            if self.is_dll() && !opt.directory(DIR_RELOCATION).is_present()
                && !self.coff.characteristics.contains(Characteristics::RELOCS_STRIPPED) {
                out.push(PeWarning::DllWithoutRelocations);
            }
            if !opt.has_dll_flag(OptionalHeader::DLL_NX_COMPAT) {
                out.push(PeWarning::NoNxCompat);
            }
        }
        if self.sections.iter().any(|s| s.is_writable() && s.is_executable()) {
            out.push(PeWarning::WritableExecutableSection);
        }
        if self.sections.iter().any(|s| s.raw_exceeds_file(self.file_len)) {
            out.push(PeWarning::SectionRawBeyondEof);
        }
        let mut spans: Vec<(u32, u32)> = self.sections.iter()
            .map(|s| (s.virtual_address, s.virtual_address.saturating_add(s.virtual_span())))
            .collect(); spans.sort_unstable(); if spans.windows(2).any(|w| w[1].0 < w[0].1) {
            out.push(PeWarning::OverlappingSections);
        }
        out
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    // Synthetic PE builder (original): DOS+PE at 0x80, .text VA 0x1000 raw
    // 0x200, .rdata VA 0x2000 raw 0x400 size 0x400, file length 0x800.
    #[derive(Clone)]
    enum Fn { Name(&'static str), Ordinal(u16) }
    struct Build {
        is64: bool, subsystem: u16, characteristics: u16, imports: Vec<(&'static str, Vec<Fn>)>,
        delay: Vec<(&'static str, Vec<Fn>)>, exports: Vec<&'static str>, export_dll: Option<&'static str>, rdata_flags: u32,
    }
    fn spec() -> Build {
        Build { is64: true, subsystem: 1, characteristics: 0x2022, imports: Vec::new(), delay: Vec::new(), exports: Vec::new(),
                export_dll: None, rdata_flags: 0x4000_0040 }
    }
    fn w16(b: &mut [u8], o: usize, v: u16) { b[o..o + 2].copy_from_slice(&v.to_le_bytes()); }
    fn w32(b: &mut [u8], o: usize, v: u32) { b[o..o + 4].copy_from_slice(&v.to_le_bytes()); }
    fn w64(b: &mut [u8], o: usize, v: u64) { b[o..o + 8].copy_from_slice(&v.to_le_bytes()); }
    fn raw_of(rva: u32) -> usize { 0x400 + (rva - 0x2000) as usize }
    fn build(s: &Build) -> Vec<u8> {
        let mut b = vec![0u8; 0x800]; let opt_size: usize = if s.is64 { 240 } else { 224 };
        let fixed: usize = if s.is64 { 112 } else { 96 };
        w16(&mut b, 0, DOS_MAGIC); w32(&mut b, 0x3c, 0x80); w32(&mut b, 0x80, PE_SIGNATURE);
        let coff = 0x84; w16(&mut b, coff, if s.is64 { 0x8664 } else { 0x014c });
        w16(&mut b, coff + 2, 2); w32(&mut b, coff + 4, 0x5e2a_5a00);
        w16(&mut b, coff + 16, opt_size as u16); w16(&mut b, coff + 18, s.characteristics);
        let opt = coff + 20; w16(&mut b, opt, if s.is64 { OPT_MAGIC_PE32_PLUS } else { OPT_MAGIC_PE32 });
        w32(&mut b, opt + 16, 0x1010); // entry in .text
        if s.is64 { w64(&mut b, opt + 24, 0x1_4000_0000); }
        else { w32(&mut b, opt + 28, 0x0040_0000); }
        w32(&mut b, opt + 32, 0x1000); w32(&mut b, opt + 36, 0x200); w32(&mut b, opt + 56, 0x3000);
        w32(&mut b, opt + 60, 0x200); w16(&mut b, opt + 68, s.subsystem);
        w16(&mut b, opt + 70, 0x8160); // NX + dynamic base + guard CF etc.
        w32(&mut b, opt + if s.is64 { 108 } else { 92 }, 16);
        let sect = opt + opt_size; for (i, (name, vsz, va, rawsz, rawptr, flags)) in [
            (".text", 0x123u32, 0x1000u32, 0x200u32, 0x200u32, 0x6000_0020u32),
            (".rdata", 0x400, 0x2000, 0x400, 0x400, s.rdata_flags),
        ].iter().enumerate() {
            let o = sect + i * 40; b[o..o + name.len()].copy_from_slice(name.as_bytes());
            w32(&mut b, o + 8, *vsz); w32(&mut b, o + 12, *va);
            w32(&mut b, o + 16, *rawsz); w32(&mut b, o + 20, *rawptr); w32(&mut b, o + 36, *flags);
        }
        // Bump allocator inside .rdata.
        let mut cursor = 0x2000u32; let mut alloc = |b: &mut Vec<u8>, n: u32, align: u32| -> u32 {
            cursor = (cursor + align - 1) & !(align - 1); let rva = cursor; cursor += n;
            assert!(cursor <= 0x2400, "builder .rdata overflow"); let _ = b; rva
        }; let dir = |b: &mut Vec<u8>, idx: usize, rva: u32, size: u32| {
            w32(b, opt + fixed + idx * 8, rva); w32(b, opt + fixed + idx * 8 + 4, size);
        }; let write_thunks = |b: &mut Vec<u8>, table: u32, fns: &[Fn], alloc: &mut dyn FnMut(&mut Vec<u8>, u32, u32) -> u32| {
            let step = if s.is64 { 8 } else { 4 }; for (i, f) in fns.iter().enumerate() {
                let slot = raw_of(table) + i * step as usize; let value: u64 = match f {
                    Fn::Ordinal(o) => (if s.is64 { 1u64 << 63 } else { 1u64 << 31 }) | *o as u64, Fn::Name(name) => {
                        let hn = alloc(b, 2 + name.len() as u32 + 1, 2); w16(b, raw_of(hn), 7); // hint
                        b[raw_of(hn) + 2..raw_of(hn) + 2 + name.len()]
                            .copy_from_slice(name.as_bytes()); hn as u64
                    }
                }; if s.is64 { w64(b, slot, value); } else { w32(b, slot, value as u32); }
            }
        }; let write_name = |b: &mut Vec<u8>, name: &str, alloc: &mut dyn FnMut(&mut Vec<u8>, u32, u32) -> u32| -> u32 {
            let rva = alloc(b, name.len() as u32 + 1, 1);
            b[raw_of(rva)..raw_of(rva) + name.len()].copy_from_slice(name.as_bytes()); rva
        }; if !s.imports.is_empty() {
            let desc = alloc(&mut b, (s.imports.len() as u32 + 1) * 20, 4);
            dir(&mut b, DIR_IMPORT, desc, (s.imports.len() as u32 + 1) * 20);
            for (i, (dll, fns)) in s.imports.iter().enumerate() {
                let name_rva = write_name(&mut b, dll, &mut alloc); let step = if s.is64 { 8 } else { 4 };
                let ilt = alloc(&mut b, (fns.len() as u32 + 1) * step, step);
                let iat = alloc(&mut b, (fns.len() as u32 + 1) * step, step);
                write_thunks(&mut b, ilt, fns, &mut alloc); let o = raw_of(desc) + i * 20;
                w32(&mut b, o, ilt); w32(&mut b, o + 12, name_rva); w32(&mut b, o + 16, iat);
            }
        }
        if !s.delay.is_empty() {
            let desc = alloc(&mut b, (s.delay.len() as u32 + 1) * 32, 4);
            dir(&mut b, DIR_DELAY_IMPORT, desc, (s.delay.len() as u32 + 1) * 32);
            for (i, (dll, fns)) in s.delay.iter().enumerate() {
                let name_rva = write_name(&mut b, dll, &mut alloc); let step = if s.is64 { 8 } else { 4 };
                let int = alloc(&mut b, (fns.len() as u32 + 1) * step, step);
                let iat = alloc(&mut b, (fns.len() as u32 + 1) * step, step);
                write_thunks(&mut b, int, fns, &mut alloc); let o = raw_of(desc) + i * 32; w32(&mut b, o, 1); // RVA-based
                w32(&mut b, o + 4, name_rva); w32(&mut b, o + 12, iat); w32(&mut b, o + 16, int);
            }
        }
        if !s.exports.is_empty() || s.export_dll.is_some() {
            let dir_rva = alloc(&mut b, 40, 4); dir(&mut b, DIR_EXPORT, dir_rva, 40);
            let dll_rva = s.export_dll.map(|n| write_name(&mut b, n, &mut alloc)).unwrap_or(0);
            let n = s.exports.len() as u32; let funcs = alloc(&mut b, n.max(1) * 4, 4);
            let names = alloc(&mut b, n.max(1) * 4, 4); let ords = alloc(&mut b, n.max(1) * 2, 2);
            for (i, name) in s.exports.iter().enumerate() {
                let nrva = write_name(&mut b, name, &mut alloc); w32(&mut b, raw_of(funcs) + i * 4, 0x1010);
                w32(&mut b, raw_of(names) + i * 4, nrva); w16(&mut b, raw_of(ords) + i * 2, i as u16);
            }
            let o = raw_of(dir_rva); w32(&mut b, o + 12, dll_rva); w32(&mut b, o + 16, 1);
            w32(&mut b, o + 20, n); w32(&mut b, o + 24, n);
            w32(&mut b, o + 28, funcs); w32(&mut b, o + 32, names); w32(&mut b, o + 36, ords);
        }
        b
    }
    fn driver() -> Vec<u8> {
        let mut s = spec(); s.imports = vec![
            ("ntoskrnl.exe", vec![Fn::Name("KeInitializeSpinLock"), Fn::Name("IoCreateDevice")]),
            ("hal.dll", vec![Fn::Ordinal(5), Fn::Name("KeStallExecutionProcessor")]),
        ]; build(&s)
    }
    #[test]
    fn pe32plus_driver_parses_across_5_cycles() {
        let bytes = driver(); for _ in 0..5 {
            let img = PeImage::parse(&bytes).unwrap(); assert_eq!(img.pe_offset, 0x80);
            assert_eq!(img.coff.machine, Machine::Amd64); assert!(img.is_64bit() && img.is_dll() && img.is_driver());
            assert_eq!(img.classify(), ImageClass::KernelDriver); assert_eq!(img.driver_kind(), DriverKind::Wdm);
            assert_eq!(img.subsystem(), Some(Subsystem::Native)); let opt = img.optional.as_ref().unwrap();
            assert_eq!(opt.image_base, 0x1_4000_0000); assert_eq!(opt.address_of_entry_point, 0x1010);
            assert!(opt.has_dll_flag(OptionalHeader::DLL_NX_COMPAT)); assert_eq!(img.sections.len(), 2);
            assert_eq!(img.entry_section().unwrap().name, ".text"); assert!(img.section(".TEXT").unwrap().is_executable());
            assert!(img.section(".rdata").unwrap().is_readable()); assert!(!img.section(".rdata").unwrap().is_writable());
            assert_eq!(img.import_dll_names(), vec!["ntoskrnl.exe", "hal.dll"]);
            assert!(img.imports_function("NTOSKRNL.EXE", "iocreatedevice"));
            assert_eq!(img.imports[1].functions[0].ordinal(), Some(5));
            assert_eq!(img.imports[1].functions[1].name(), Some("KeStallExecutionProcessor"));
            match &img.imports[0].functions[0].by {
                ImportBy::Name { hint, name } => assert_eq!((*hint, name.as_str()), (7, "KeInitializeSpinLock")),
                other => panic!("expected named import, got {other:?}"),
            }
            assert_eq!(img.total_imported_functions(), 4); assert!(img.has_kernel_imports()); assert_eq!(img.overlay_len(), 0);
        }
    }
    #[test]
    fn pe32_user_exe_and_gui_dll_classify_across_5_cycles() {
        let mut s = spec(); s.is64 = false; s.subsystem = 3; s.characteristics = 0x0102; // CUI exe
        s.imports = vec![("kernel32.dll", vec![Fn::Name("CreateFileW"), Fn::Ordinal(42)])];
        let exe = build(&s); let mut s = spec(); s.subsystem = 2; s.characteristics = 0x2022; // GUI dll
        s.imports = vec![("user32.dll", vec![Fn::Name("MessageBoxW")])]; let dll = build(&s); for _ in 0..5 {
            let img = PeImage::parse(&exe).unwrap(); assert_eq!(img.coff.machine, Machine::I386);
            assert!(!img.is_64bit() && !img.is_dll() && !img.is_driver()); assert_eq!(img.classify(), ImageClass::UserExecutable);
            assert_eq!(img.driver_kind(), DriverKind::NotDriver);
            assert_eq!(img.optional.as_ref().unwrap().image_base, 0x40_0000);
            assert_eq!(img.imports[0].functions[1].ordinal(), Some(42));
            let img = PeImage::parse(&dll).unwrap(); assert_eq!(img.classify(), ImageClass::UserLibrary);
            assert!(img.imports_dll("USER32.DLL"));
        }
    }
    #[test]
    fn driver_kind_priority_across_5_cycles() {
        let cases: Vec<(Vec<&'static str>, DriverKind)> = vec![
            (vec!["fltmgr.sys", "ntoskrnl.exe"], DriverKind::Minifilter), (vec!["wdfldr.sys", "ntoskrnl.exe"], DriverKind::Kmdf),
            (vec!["ndis.sys", "ntoskrnl.exe"], DriverKind::Ndis), (vec!["storport.sys", "ntoskrnl.exe"], DriverKind::Storage),
            (vec!["win32k.sys", "ntoskrnl.exe"], DriverKind::Win32k), (vec!["dxgkrnl.sys", "ntoskrnl.exe"], DriverKind::Display),
            (vec!["portcls.sys", "ntoskrnl.exe"], DriverKind::Audio),
            (vec!["fwpkclnt.sys", "ntoskrnl.exe"], DriverKind::NetworkFilter), (vec!["hal.dll"], DriverKind::Hal),
        ]; for _ in 0..5 {
            for (dlls, kind) in &cases {
                let mut s = spec(); s.imports = dlls.iter().map(|d| (*d, vec![Fn::Name("Entry")])).collect();
                let img = PeImage::parse(&build(&s)).unwrap(); assert_eq!(img.driver_kind(), *kind, "imports {dlls:?}");
            }
            // Kernel import wins even with a lying GUI subsystem.
            let mut s = spec(); s.subsystem = 2; s.imports = vec![("ntoskrnl.exe", vec![Fn::Name("IoCreateDevice")])];
            assert_eq!(PeImage::parse(&build(&s)).unwrap().classify(), ImageClass::KernelDriver);
            // Native exe importing only ntdll is a native image, not a driver.
            let mut s = spec(); s.characteristics = 0x0022; s.imports = vec![("ntdll.dll", vec![Fn::Name("NtCreateFile")])];
            assert_eq!(PeImage::parse(&build(&s)).unwrap().classify(), ImageClass::NativeImage);
        }
    }
    #[test]
    fn exports_and_delay_imports_across_5_cycles() {
        let mut s = spec(); s.subsystem = 3; s.characteristics = 0x0022;
        s.imports = vec![("kernel32.dll", vec![Fn::Name("ExitProcess")])];
        s.delay = vec![("winmm.dll", vec![Fn::Name("PlaySoundW"), Fn::Ordinal(9)])];
        s.exports = vec!["Alpha", "Beta"]; s.export_dll = Some("sample.exe"); let bytes = build(&s); for _ in 0..5 {
            let img = PeImage::parse(&bytes).unwrap(); assert_eq!(img.delay_imports.len(), 1);
            assert!(img.delay_imports[0].delay_loaded); assert_eq!(img.delay_imports[0].name, "winmm.dll");
            assert!(img.imports_function("winmm.dll", "PlaySoundW"));
            assert_eq!(img.delay_imports[0].functions[1].ordinal(), Some(9));
            assert_eq!(img.total_imported_functions(), 3); let exp = img.exports.as_ref().unwrap();
            assert_eq!(exp.dll_name.as_deref(), Some("sample.exe")); assert_eq!(exp.ordinal_base, 1);
            assert_eq!(exp.names, vec!["Alpha".to_string(), "Beta".to_string()]);
        }
    }
    #[test]
    fn bad_signatures_and_truncation_are_typed_errors() {
        for _ in 0..5 {
            assert_eq!(PeImage::parse(&[]), Err(PeError::TooSmall { len: 0 }));
            assert_eq!(PeImage::parse(b"NOPE"), Err(PeError::BadDosSignature { found: 0x4f4e }));
            let mut b = driver(); b[0] = b'X'; assert!(matches!(PeImage::parse(&b), Err(PeError::BadDosSignature { .. })));
            let mut b = driver(); b[0x80] = b'X';
            assert!(matches!(PeImage::parse(&b), Err(PeError::BadPeSignature { offset: 0x80, .. })));
            let mut b = driver(); w32(&mut b, 0x3c, 0x10); // e_lfanew inside DOS header
            assert_eq!(PeImage::parse(&b), Err(PeError::InvalidPeOffset { offset: 0x10 }));
            let b = driver(); assert!(matches!(PeImage::parse(&b[..0x90]), Err(PeError::Truncated { .. })));
            assert!(matches!(PeImage::parse(&b[..0x120]), Err(PeError::Truncated { .. })));
            let mut b = driver(); w16(&mut b, 0x84 + 2, 200); // section count past loader cap
            assert_eq!(PeImage::parse(&b), Err(PeError::TooManySections { count: 200 }));
            let mut b = driver(); w16(&mut b, 0x84 + 20, 0x107); // ROM optional magic: unsupported
            assert_eq!(PeImage::parse(&b), Err(PeError::UnsupportedOptionalMagic { magic: 0x107 }));
        }
    }
    #[test]
    fn malformed_imports_are_typed_errors() {
        for _ in 0..5 {
            // First descriptor sits at .rdata start; name RVA field at +12.
            let mut b = driver(); w32(&mut b, 0x400 + 12, 0x9999);
            assert_eq!(PeImage::parse(&b), Err(PeError::RvaNotMapped { rva: 0x9999 }));
            let mut b = driver(); w32(&mut b, 0x400 + 12, 0); // null name, live thunks
            assert!(matches!(PeImage::parse(&b), Err(PeError::InvalidImport { dll_index: 0, .. })));
            let mut b = driver(); for x in &mut b[0x7f0..0x800] { *x = b'A'; }
            w32(&mut b, 0x400 + 12, 0x23f0); // name runs off EOF unterminated
            assert_eq!(PeImage::parse(&b), Err(PeError::UnterminatedString { rva: 0x23f0 }));
            // Headers-only parse stays usable on the same malformed file.
            let img = PeImage::parse_headers(&b).unwrap(); assert_eq!(img.sections.len(), 2); assert!(img.imports.is_empty());
        }
    }
    #[test]
    fn rva_mapping_edges_across_5_cycles() {
        let bytes = driver(); for _ in 0..5 {
            let img = PeImage::parse(&bytes).unwrap(); assert_eq!(img.rva_to_offset(0x40), Ok(0x40)); // headers map identically
            assert_eq!(img.rva_to_offset(0x1000), Ok(0x200)); assert_eq!(img.rva_to_offset(0x11ff), Ok(0x3ff));
            assert_eq!(img.rva_to_offset(0x2000), Ok(0x400));
            assert_eq!(img.rva_to_offset(0x9000), Err(PeError::RvaNotMapped { rva: 0x9000 }));
            assert_eq!(img.section_containing(0x2100).unwrap().name, ".rdata"); assert!(img.section_containing(0x9000).is_none());
        }
        // Virtual size past raw size: the tail is zero-fill, no file bytes.
        let mut b = driver(); let sect = 0x84 + 20 + 240; w32(&mut b, sect + 8, 0x300); // .text virtual size, raw stays 0x200
        let img = PeImage::parse_headers(&b).unwrap();
        assert_eq!(img.rva_to_offset(0x1200), Err(PeError::RvaNotMapped { rva: 0x1200 }));
    }
    #[test]
    fn warnings_flag_structural_problems() {
        for _ in 0..5 {
            let clean = PeImage::parse(&driver()).unwrap();
            assert!(!clean.warnings().contains(&PeWarning::WritableExecutableSection));
            assert!(!clean.warnings().contains(&PeWarning::EntryPointNotExecutable)); let mut s = spec();
            s.rdata_flags = 0xe000_0040; // writable + executable + readable
            s.imports = vec![("ntoskrnl.exe", vec![Fn::Name("IoCreateDevice")])]; let img = PeImage::parse(&build(&s)).unwrap();
            assert!(img.warnings().contains(&PeWarning::WritableExecutableSection));
            assert!(img.warnings().contains(&PeWarning::ImportDirectoryWritable)); let mut b = driver();
            w32(&mut b, 0x84 + 20 + 16, 0x2010); // entry point into .rdata
            let img = PeImage::parse(&b).unwrap();
            assert!(img.warnings().contains(&PeWarning::EntryPointNotExecutable)); let mut b = driver();
            let sect = 0x84 + 20 + 240; w32(&mut b, sect + 40 + 16, 0x9000); // .rdata raw size past EOF
            let img = PeImage::parse_headers(&b).unwrap(); assert!(img.warnings().contains(&PeWarning::SectionRawBeyondEof));
        }
    }
    #[test]
    fn coff_object_and_efi_and_certificate() {
        for _ in 0..5 {
            // Minimal COFF object: PE signature, no optional header, 1 section.
            let mut b = vec![0u8; 0x100]; w16(&mut b, 0, DOS_MAGIC); w32(&mut b, 0x3c, 0x40);
            w32(&mut b, 0x40, PE_SIGNATURE); w16(&mut b, 0x44, 0x8664); w16(&mut b, 0x46, 1);
            let sect = 0x44 + 20; b[sect..sect + 5].copy_from_slice(b".text");
            w32(&mut b, sect + 36, 0x6000_0020); let img = PeImage::parse(&b).unwrap();
            assert!(img.optional.is_none()); assert_eq!(img.classify(), ImageClass::Object);
            assert_eq!(img.sections[0].name, ".text");
            // EFI subsystems classify before the driver test.
            let mut s = spec(); s.subsystem = 11; assert_eq!(PeImage::parse(&build(&s)).unwrap().classify(),
                       ImageClass::EfiBootDriver);
            // Certificate directory is a file offset; overlay follows sections.
            let mut b = driver(); let dir4 = 0x84 + 20 + 112 + DIR_CERTIFICATE * 8;
            w32(&mut b, dir4, 0x800); w32(&mut b, dir4 + 4, 16); b.extend_from_slice(&[0u8; 16]);
            let img = PeImage::parse(&b).unwrap(); assert_eq!(img.optional.as_ref().unwrap().certificate(), Some((0x800, 16)));
            assert_eq!(img.overlay_len(), 16);
        }
    }
    #[test]
    fn machine_and_subsystem_round_trip() {
        for _ in 0..5 {
            for v in [0x014cu16, 0x8664, 0x01c0, 0x01c4, 0xaa64, 0x0200, 0x5064, 0x9999] {
                assert_eq!(Machine::from_u16(v).to_u16(), v);
            }
            assert!(Machine::Arm64.is_64bit() && !Machine::I386.is_64bit()); assert_eq!(Machine::Amd64.name(), "amd64");
            for v in [1u16, 2, 3, 5, 7, 8, 9, 10, 11, 12, 13, 14, 16, 99] {
                assert_eq!(Subsystem::from_u16(v).to_u16(), v);
            }
            assert!(Subsystem::EfiRuntimeDriver.is_efi()); assert!(!Subsystem::Native.is_efi());
            assert!(is_kernel_import("NTOSKRNL.EXE")); assert!(!is_kernel_import("kernel32.dll"));
        }
    }
    #[test]
    fn parse_is_deterministic_across_5_cycles() {
        let bytes = driver(); let first = PeImage::parse(&bytes).unwrap(); for _ in 0..5 {
            assert_eq!(PeImage::parse(&bytes).unwrap(), first);
        }
    }
}
