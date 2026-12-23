#![no_std]

use core::mem::size_of;
use nk_pod::{read_cstr_bytes, read_pod, Pod, PodError};

pub const MSF7_MAGIC: [u8; 32] = *b"Microsoft C/C++ MSF 7.00\r\n\x1ADS\0\0\0";

/// CodeView Symbol Record Types (`SYM_ENUM_e`).
pub mod cv_sym {
    pub const S_PUB32: u16 = 0x110E;
    pub const S_LPROC32: u16 = 0x110F;
    pub const S_GPROC32: u16 = 0x1110;
    pub const S_LPROC32_ID: u16 = 0x1146;
    pub const S_GPROC32_ID: u16 = 0x1147;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdbError {
    Pod(PodError),
    BadMsfMagic,
    InvalidBlockSize(u32),
    InvalidStreamIndex(usize),
    StreamOutOfBounds,
}

impl From<PodError> for PdbError {
    fn from(e: PodError) -> Self {
        Self::Pod(e)
    }
}

/// MSF 7.0 SuperBlock at offset `0x00` of a `.pdb` file (56 bytes).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MsfSuperBlock {
    pub magic: [u8; 32],
    pub block_size: u32,
    pub free_block_map_block: u32,
    pub num_blocks: u32,
    pub num_directory_bytes: u32,
    pub unknown: u32,
    pub block_map_addr: u32,
}
unsafe impl Pod for MsfSuperBlock {}

/// DBI Stream Header (Stream 3, 64 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DbiStreamHeader {
    pub version_signature: i32,
    pub version_header: u32,
    pub age: u32,
    pub global_stream_index: u16,
    pub build_number: u16,
    pub public_stream_index: u16,
    pub pdb_dll_version: u16,
    pub sym_record_stream: u16,
    pub pdb_dll_rbld: u16,
    pub mod_info_size: i32,
    pub section_contribution_size: i32,
    pub section_map_size: i32,
    pub source_info_size: i32,
    pub type_server_map_size: i32,
    pub mfc_type_server_index: u32,
    pub optional_dbg_header_size: i32,
    pub ec_substream_size: i32,
    pub flags: u16,
    pub machine: u16,
    pub padding: u32,
}
unsafe impl Pod for DbiStreamHeader {}

/// CodeView `PUBSYM32` (`S_PUB32 = 0x110E`, 14 bytes header followed by NUL-terminated name).
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct PubSym32Header {
    pub rec_len: u16,
    pub rec_typ: u16,
    pub pub_sym_flags: u32,
    pub offset: u32,
    pub segment: u16,
}
unsafe impl Pod for PubSym32Header {}

const _: () = assert!(size_of::<MsfSuperBlock>() == 56);
const _: () = assert!(size_of::<DbiStreamHeader>() == 64);
const _: () = assert!(size_of::<PubSym32Header>() == 14);

/// Parsed view over a `.pdb` MSF 7.0 byte slice.
pub struct PdbFile<'a> {
    pub raw: &'a [u8],
    pub superblock: MsfSuperBlock,
}

impl<'a> PdbFile<'a> {
    pub fn parse(raw: &'a [u8]) -> Result<Self, PdbError> {
        let sb: MsfSuperBlock = read_pod(raw, 0)?;
        if sb.magic != MSF7_MAGIC {
            return Err(PdbError::BadMsfMagic);
        }
        if !matches!(sb.block_size, 512 | 1024 | 2048 | 4096 | 8192) {
            return Err(PdbError::InvalidBlockSize(sb.block_size));
        }
        Ok(Self { raw, superblock: sb })
    }

    #[inline]
    fn block_offset(&self, block_idx: u32) -> Result<usize, PdbError> {
        let off = (block_idx as usize)
            .checked_mul(self.superblock.block_size as usize)
            .ok_or(PdbError::StreamOutOfBounds)?;
        if off + (self.superblock.block_size as usize) > self.raw.len() {
            return Err(PdbError::StreamOutOfBounds);
        }
        Ok(off)
    }

    /// Reads `byte_offset` inside the MSF Stream Directory (which spans blocks listed at `block_map_addr`).
    fn read_directory_u32(&self, dir_byte_offset: usize) -> Result<u32, PdbError> {
        let bs = self.superblock.block_size as usize;
        let dir_block_idx = dir_byte_offset / bs;
        let in_block_off = dir_byte_offset % bs;

        let map_off = self.block_offset(self.superblock.block_map_addr)?;
        let actual_block: u32 = read_pod(self.raw, map_off + dir_block_idx * 4)?;
        let data_off = self.block_offset(actual_block)?;
        Ok(read_pod(self.raw, data_off + in_block_off)?)
    }

    pub fn stream_count(&self) -> Result<usize, PdbError> {
        Ok(self.read_directory_u32(0)? as usize)
    }

    pub fn stream_size(&self, stream_idx: usize) -> Result<u32, PdbError> {
        let count = self.stream_count()?;
        if stream_idx >= count {
            return Err(PdbError::InvalidStreamIndex(stream_idx));
        }
        self.read_directory_u32(4 + stream_idx * 4)
    }

    /// Copies up to `out.len()` bytes of `stream_idx` into `out`, returning bytes copied.
    pub fn read_stream(&self, stream_idx: usize, out: &mut [u8]) -> Result<usize, PdbError> {
        let count = self.stream_count()?;
        if stream_idx >= count {
            return Err(PdbError::InvalidStreamIndex(stream_idx));
        }
        let size = self.stream_size(stream_idx)? as usize;
        let bs = self.superblock.block_size as usize;

        // Calculate starting u32 word index of `stream_idx`'s block list inside the Stream Directory
        let mut word_cursor = 1 + count;
        for s in 0..stream_idx {
            let s_bytes = self.read_directory_u32(4 + s * 4)? as usize;
            word_cursor += (s_bytes + bs - 1) / bs;
        }

        let to_copy = size.min(out.len());
        let mut copied = 0usize;
        let mut block_seq = 0usize;
        while copied < to_copy {
            let block_num = self.read_directory_u32((word_cursor + block_seq) * 4)?;
            let src_off = self.block_offset(block_num)?;
            let chunk = (to_copy - copied).min(bs);
            out[copied..copied + chunk].copy_from_slice(&self.raw[src_off..src_off + chunk]);
            copied += chunk;
            block_seq += 1;
        }
        Ok(copied)
    }

    /// Reads the DBI Stream Header (Stream 3).
    pub fn dbi_header(&self) -> Result<DbiStreamHeader, PdbError> {
        let mut buf = [0u8; size_of::<DbiStreamHeader>()];
        let n = self.read_stream(3, &mut buf)?;
        if n < size_of::<DbiStreamHeader>() {
            return Err(PdbError::StreamOutOfBounds);
        }
        Ok(read_pod(&buf, 0)?)
    }
}

/// Scans a loaded Symbol Record Stream buffer (`sym_record_stream`) for the closest `S_PUB32`
/// symbol at or before `(target_segment, target_offset)` and returns `(symbol_name, byte_delta)`.
pub fn lookup_public_symbol<'a>(
    sym_stream: &'a [u8],
    target_segment: u16,
    target_offset: u32,
) -> Result<Option<(&'a [u8], u32)>, PdbError> {
    let mut cursor = 0usize;
    let mut best_match: Option<(&'a [u8], u32)> = None;

    while cursor + 4 <= sym_stream.len() {
        let rec_len: u16 = read_pod(sym_stream, cursor)?;
        let rec_typ: u16 = read_pod(sym_stream, cursor + 2)?;
        let next_rec = cursor + 2 + usize::from(rec_len);
        if next_rec > sym_stream.len() || rec_len < 2 {
            break;
        }

        if rec_typ == cv_sym::S_PUB32 && usize::from(rec_len) >= 12 {
            let hdr: PubSym32Header = read_pod(sym_stream, cursor)?;
            if hdr.segment == target_segment && hdr.offset <= target_offset {
                let delta = target_offset - hdr.offset;
                let is_closer = best_match.map(|(_, d)| delta < d).unwrap_or(true);
                if is_closer {
                    if let Ok(name) = read_cstr_bytes(sym_stream, cursor + size_of::<PubSym32Header>()) {
                        best_match = Some((name, delta));
                    }
                }
            }
        }
        cursor = next_rec;
    }

    Ok(best_match)
}

