#![no_std]

use nk_ntabi::NtStatus;
use nk_pe::{DirectoryIndex, ImageExportDirectory, ImportSymbol, PeError, PeImage};
use nk_pod::{read_cstr_bytes, read_pod};

pub const MAX_LOADED_MODULES: usize = 64;
pub const MAX_FORWARD_DEPTH: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportError {
    Pe(PeError),
    NoExportDirectory,
    SymbolNotFound,
    InvalidForwarder,
    ForwardDepthExceeded,
    ModuleTableFull,
    ModuleNotFound,
}

impl From<PeError> for ExportError {
    fn from(e: PeError) -> Self {
        Self::Pe(e)
    }
}

impl From<ExportError> for NtStatus {
    fn from(e: ExportError) -> Self {
        match e {
            ExportError::SymbolNotFound => NtStatus::STATUS_PROCEDURE_NOT_FOUND,
            ExportError::ModuleNotFound => NtStatus::STATUS_OBJECT_NAME_NOT_FOUND,
            ExportError::ModuleTableFull => NtStatus::STATUS_NO_MEMORY,
            _ => NtStatus::STATUS_INVALID_IMAGE_FORMAT,
        }
    }
}

/// Result of resolving an export entry inside a single PE module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportTarget<'a> {
    /// Direct function address inside the module (`base_va + rva`).
    Address(u64),
    /// Forwarded export string (e.g. `b"NTDLL.RtlEnterCriticalSection"`).
    Forwarder(&'a [u8]),
}

/// Parses a Windows forwarder string `"TARGET_DLL.ExportName"` or `"TARGET_DLL.#123"`.
pub fn parse_forwarder<'a>(raw: &'a [u8]) -> Result<(&'a [u8], ImportSymbol<'a>), ExportError> {
    let dot_pos = raw
        .iter()
        .position(|&b| b == b'.')
        .ok_or(ExportError::InvalidForwarder)?;
    if dot_pos == 0 || dot_pos + 1 >= raw.len() {
        return Err(ExportError::InvalidForwarder);
    }
    let dll = &raw[..dot_pos];
    let sym_part = &raw[dot_pos + 1..];

    if sym_part.first() == Some(&b'#') {
        let digits = &sym_part[1..];
        if digits.is_empty() {
            return Err(ExportError::InvalidForwarder);
        }
        let mut ord: u16 = 0;
        for &b in digits {
            if !b.is_ascii_digit() {
                return Err(ExportError::InvalidForwarder);
            }
            ord = ord
                .checked_mul(10)
                .and_then(|v| v.checked_add((b - b'0') as u16))
                .ok_or(ExportError::InvalidForwarder)?;
        }
        Ok((dll, ImportSymbol::Ordinal(ord)))
    } else {
        Ok((dll, ImportSymbol::Name(sym_part)))
    }
}

/// Resolves an export by name or ordinal inside a single parsed `PeImage`.
pub fn resolve_in_image<'a>(
    pe: &PeImage<'a>,
    base_va: u64,
    symbol: ImportSymbol<'_>,
) -> Result<ExportTarget<'a>, ExportError> {
    let exp_dir = pe
        .data_directory(DirectoryIndex::Export)
        .ok_or(ExportError::NoExportDirectory)?;
    let exp_off = pe.rva_to_offset(exp_dir.virtual_address)?;
    let exp: ImageExportDirectory = read_pod(pe.raw, exp_off).map_err(PeError::from)?;

    let funcs_off = pe.rva_to_offset(exp.address_of_functions)?;

    let func_index: usize = match symbol {
        ImportSymbol::Ordinal(ord) => {
            let ord32 = u32::from(ord);
            if ord32 < exp.base {
                return Err(ExportError::SymbolNotFound);
            }
            let idx = (ord32 - exp.base) as usize;
            if idx >= exp.number_of_functions as usize {
                return Err(ExportError::SymbolNotFound);
            }
            idx
        }
        ImportSymbol::Name(target_name) => {
            let names_off = pe.rva_to_offset(exp.address_of_names)?;
            let ords_off = pe.rva_to_offset(exp.address_of_name_ordinals)?;
            let mut found_idx = None;

            // Binary search over lexicographically sorted export names
            let mut low = 0usize;
            let mut high = exp.number_of_names as usize;
            while low < high {
                let mid = low + (high - low) / 2;
                let name_rva: u32 =
                    read_pod(pe.raw, names_off + mid * 4).map_err(PeError::from)?;
                let name_off = pe.rva_to_offset(name_rva)?;
                let name = read_cstr_bytes(pe.raw, name_off).map_err(PeError::from)?;

                match name.cmp(target_name) {
                    core::cmp::Ordering::Equal => {
                        let ord_idx: u16 =
                            read_pod(pe.raw, ords_off + mid * 2).map_err(PeError::from)?;
                        found_idx = Some(usize::from(ord_idx));
                        break;
                    }
                    core::cmp::Ordering::Less => low = mid + 1,
                    core::cmp::Ordering::Greater => high = mid,
                }
            }
            found_idx.ok_or(ExportError::SymbolNotFound)?
        }
    };

    let func_rva: u32 =
        read_pod(pe.raw, funcs_off + func_index * 4).map_err(PeError::from)?;
    if func_rva == 0 {
        return Err(ExportError::SymbolNotFound);
    }

    // PE/COFF spec: If `func_rva` falls within `[exp_dir.virtual_address, exp_dir.virtual_address + exp_dir.size)`,
    // it points to a NUL-terminated forwarder string rather than code.
    let dir_start = exp_dir.virtual_address;
    let dir_end = dir_start.saturating_add(exp_dir.size);
    if func_rva >= dir_start && func_rva < dir_end {
        let fwd_off = pe.rva_to_offset(func_rva)?;
        let fwd_str = read_cstr_bytes(pe.raw, fwd_off).map_err(PeError::from)?;
        Ok(ExportTarget::Forwarder(fwd_str))
    } else {
        Ok(ExportTarget::Address(base_va.wrapping_add(u64::from(func_rva))))
    }
}

/// Entry representing a loaded PE module inside the process/kernel module list (`LDR_DATA_TABLE_ENTRY` analog).
#[derive(Clone, Copy)]
pub struct LoadedModule<'a> {
    pub name: &'a [u8], // e.g., b"ntdll.dll" (case-insensitive matching)
    pub base_va: u64,
    pub raw_pe: &'a [u8],
}

/// ASCII case-insensitive comparison ignoring optional `.dll` suffix on forwarder target names.
pub fn module_name_matches(loaded_name: &[u8], query_name: &[u8]) -> bool {
    let strip_dll = |s: &[u8]| -> &[u8] {
        if s.len() > 4 && s[s.len() - 4..].eq_ignore_ascii_case(b".dll") {
            &s[..s.len() - 4]
        } else {
            s
        }
    };
    strip_dll(loaded_name).eq_ignore_ascii_case(strip_dll(query_name))
}

/// System-wide or per-process Export Resolver handling arbitrary forwarder chains.
pub struct ExportResolver<'a> {
    modules: [Option<LoadedModule<'a>>; MAX_LOADED_MODULES],
    count: usize,
}

impl<'a> ExportResolver<'a> {
    pub const fn new() -> Self {
        Self {
            modules: [None; MAX_LOADED_MODULES],
            count: 0,
        }
    }

    pub fn register_module(&mut self, module: LoadedModule<'a>) -> Result<(), ExportError> {
        if self.count >= MAX_LOADED_MODULES {
            return Err(ExportError::ModuleTableFull);
        }
        self.modules[self.count] = Some(module);
        self.count += 1;
        Ok(())
    }

    pub fn find_module(&self, name: &[u8]) -> Option<LoadedModule<'a>> {
        for slot in self.modules[..self.count].iter().flatten() {
            if module_name_matches(slot.name, name) {
                return Some(*slot);
            }
        }
        None
    }

    /// Resolves `(dll_name, symbol)` to a final virtual address, chasing up to `MAX_FORWARD_DEPTH` hops.
    pub fn resolve_symbol(
        &self,
        initial_dll: &[u8],
        initial_symbol: ImportSymbol<'_>,
    ) -> Result<u64, ExportError> {
        let mut cur_dll = initial_dll;
        let mut cur_sym = initial_symbol;

        for _depth in 0..MAX_FORWARD_DEPTH {
            let module = self
                .find_module(cur_dll)
                .ok_or(ExportError::ModuleNotFound)?;
            let pe = PeImage::parse(module.raw_pe)?;
            match resolve_in_image(&pe, module.base_va, cur_sym)? {
                ExportTarget::Address(va) => return Ok(va),
                ExportTarget::Forwarder(fwd_bytes) => {
                    let (next_dll, next_sym) = parse_forwarder(fwd_bytes)?;
                    cur_dll = next_dll;
                    cur_sym = next_sym;
                }
            }
        }
        Err(ExportError::ForwardDepthExceeded)
    }
}
