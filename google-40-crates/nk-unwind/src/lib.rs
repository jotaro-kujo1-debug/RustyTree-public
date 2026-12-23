#![no_std]

use core::mem::size_of;
use nk_ntabi::NtStatus;
use nk_pe::{DirectoryIndex, PeError, PeImage};
use nk_pod::{read_pod, Pod, PodError};

/// `UNWIND_INFO` flags (`UNW_FLAG_*`).
pub mod unw_flags {
    pub const UNW_FLAG_NHANDLER: u8 = 0x0;
    pub const UNW_FLAG_EHANDLER: u8 = 0x1;
    pub const UNW_FLAG_UHANDLER: u8 = 0x2;
    pub const UNW_FLAG_CHAININFO: u8 = 0x4;
}

/// x64 `UNWIND_CODE` operation codes (`UWOP_*`).
pub mod uwop {
    pub const UWOP_PUSH_NONVOL: u8 = 0;
    pub const UWOP_ALLOC_LARGE: u8 = 1;
    pub const UWOP_ALLOC_SMALL: u8 = 2;
    pub const UWOP_SET_FPREG: u8 = 3;
    pub const UWOP_SAVE_NONVOL: u8 = 4;
    pub const UWOP_SAVE_NONVOL_FAR: u8 = 5;
    pub const UWOP_EPILOG: u8 = 6;
    pub const UWOP_SPARE_CODE: u8 = 7;
    pub const UWOP_SAVE_XMM128: u8 = 8;
    pub const UWOP_SAVE_XMM128_FAR: u8 = 9;
    pub const UWOP_PUSH_MACHFRAME: u8 = 10;
}

/// `.pdata` entry (`RUNTIME_FUNCTION`, 12 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct RuntimeFunction {
    pub begin_address: u32,
    pub end_address: u32,
    pub unwind_data: u32,
}
unsafe impl Pod for RuntimeFunction {}

/// Header of `UNWIND_INFO` (4 bytes, followed by `count_of_codes` 2-byte `UnwindCode` slots).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct UnwindInfoHeader {
    pub version_and_flags: u8, // Low 3 bits = Version (1 or 2), High 5 bits = Flags
    pub size_of_prolog: u8,
    pub count_of_codes: u8,
    pub frame_register_and_offset: u8, // Low 4 bits = FrameReg, High 4 bits = ScaledOffset (* 16)
}
unsafe impl Pod for UnwindInfoHeader {}

impl UnwindInfoHeader {
    #[inline]
    pub const fn version(self) -> u8 {
        self.version_and_flags & 0x07
    }

    #[inline]
    pub const fn flags(self) -> u8 {
        self.version_and_flags >> 3
    }

    #[inline]
    pub const fn frame_register(self) -> u8 {
        self.frame_register_and_offset & 0x0F
    }

    #[inline]
    pub const fn frame_offset(self) -> u64 {
        ((self.frame_register_and_offset >> 4) as u64) * 16
    }
}

/// 2-byte `UNWIND_CODE` slot.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct UnwindCode {
    pub code_offset: u8,
    pub op_and_info: u8, // Low 4 bits = UnwindOp, High 4 bits = OpInfo
}
unsafe impl Pod for UnwindCode {}

impl UnwindCode {
    #[inline]
    pub const fn unwind_op(self) -> u8 {
        self.op_and_info & 0x0F
    }

    #[inline]
    pub const fn op_info(self) -> u8 {
        self.op_and_info >> 4
    }
}

/// Windows `EXCEPTION_RECORD` (152 bytes on x86_64).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ExceptionRecord64 {
    pub exception_code: NtStatus,
    pub exception_flags: u32,
    pub exception_record: u64,
    pub exception_address: u64,
    pub number_parameters: u32,
    pub _pad: u32,
    pub exception_information: [u64; 15],
}
unsafe impl Pod for ExceptionRecord64 {}

/// x86_64 integer & instruction register state (`CONTEXT` subset for virtual unwinding).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct Context64 {
    pub rax: u64,
    pub rcx: u64,
    pub rdx: u64,
    pub rbx: u64,
    pub rsp: u64,
    pub rbp: u64,
    pub rsi: u64,
    pub rdi: u64,
    pub r8: u64,
    pub r9: u64,
    pub r10: u64,
    pub r11: u64,
    pub r12: u64,
    pub r13: u64,
    pub r14: u64,
    pub r15: u64,
    pub rip: u64,
    pub eflags: u32,
    pub _pad: u32,
}
unsafe impl Pod for Context64 {}

impl Context64 {
    /// Reads general-purpose register by Windows x64 `UNWIND_CODE` register index (`0..=15`).
    pub const fn get_gpr(&self, reg_idx: u8) -> u64 {
        match reg_idx {
            0 => self.rax,
            1 => self.rcx,
            2 => self.rdx,
            3 => self.rbx,
            4 => self.rsp,
            5 => self.rbp,
            6 => self.rsi,
            7 => self.rdi,
            8 => self.r8,
            9 => self.r9,
            10 => self.r10,
            11 => self.r11,
            12 => self.r12,
            13 => self.r13,
            14 => self.r14,
            15 => self.r15,
            _ => 0,
        }
    }

    /// Writes general-purpose register by Windows x64 `UNWIND_CODE` register index (`0..=15`).
    pub fn set_gpr(&mut self, reg_idx: u8, val: u64) {
        match reg_idx {
            0 => self.rax = val,
            1 => self.rcx = val,
            2 => self.rdx = val,
            3 => self.rbx = val,
            4 => self.rsp = val,
            5 => self.rbp = val,
            6 => self.rsi = val,
            7 => self.rdi = val,
            8 => self.r8 = val,
            9 => self.r9 = val,
            10 => self.r10 = val,
            11 => self.r11 = val,
            12 => self.r12 = val,
            13 => self.r13 = val,
            14 => self.r14 = val,
            15 => self.r15 = val,
            _ => {}
        }
    }
}

const _: () = assert!(size_of::<RuntimeFunction>() == 12);
const _: () = assert!(size_of::<UnwindInfoHeader>() == 4);
const _: () = assert!(size_of::<UnwindCode>() == 2);
const _: () = assert!(size_of::<ExceptionRecord64>() == 152);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnwindError {
    Pe(PeError),
    Pod(PodError),
    NoExceptionDirectory,
    FunctionNotFound,
    UnsupportedUnwindVersion(u8),
    InvalidUnwindCode,
    ChainDepthExceeded,
}

impl From<PeError> for UnwindError {
    fn from(e: PeError) -> Self {
        Self::Pe(e)
    }
}

impl From<PodError> for UnwindError {
    fn from(e: PodError) -> Self {
        Self::Pod(e)
    }
}

/// Result of unwinding a single call frame (`RtlVirtualUnwind`).
#[derive(Debug, Clone, Copy)]
pub struct VirtualUnwindResult {
    pub handler_va: Option<u64>,
    pub handler_data_va: Option<u64>,
    pub establisher_frame: u64,
}

/// `RtlLookupFunctionEntry`: binary-searches `.pdata` for `control_pc_rva`.
pub fn lookup_function_entry(
    pe: &PeImage<'_>,
    control_pc_rva: u32,
) -> Result<Option<RuntimeFunction>, UnwindError> {
    let Some(exc_dir) = pe.data_directory(DirectoryIndex::Exception) else {
        return Ok(None);
    };
    let table_off = pe.rva_to_offset(exc_dir.virtual_address)?;
    let count = (exc_dir.size as usize) / size_of::<RuntimeFunction>();

    let mut low = 0usize;
    let mut high = count;
    while low < high {
        let mid = low + (high - low) / 2;
        let rf: RuntimeFunction =
            read_pod(pe.raw, table_off + mid * size_of::<RuntimeFunction>())?;
        if control_pc_rva < rf.begin_address {
            high = mid;
        } else if control_pc_rva >= rf.end_address {
            low = mid + 1;
        } else {
            return Ok(Some(rf));
        }
    }
    Ok(None)
}

/// `RtlVirtualUnwind`: unwinds one stack frame in `mapped_image` using `rf` and updates `ctx`.
/// `read_stack_u64(va)` reads an 8-byte slot from the target process's user stack.
pub fn virtual_unwind<F>(
    mapped_image: &[u8],
    image_base: u64,
    control_pc: u64,
    rf: RuntimeFunction,
    ctx: &mut Context64,
    mut read_stack_u64: F,
) -> Result<VirtualUnwindResult, UnwindError>
where
    F: FnMut(u64) -> Result<u64, UnwindError>,
{
    let prolog_offset = control_pc.saturating_sub(image_base + u64::from(rf.begin_address)) as u8;
    let mut cur_unwind_rva = rf.unwind_data & !1;
    let mut top_handler_va = None;
    let mut top_handler_data_va = None;
    let mut establisher_frame = ctx.rsp;

    for chain_depth in 0..8 {
        let hdr: UnwindInfoHeader = read_pod(mapped_image, cur_unwind_rva as usize)?;
        if hdr.version() != 1 && hdr.version() != 2 {
            return Err(UnwindError::UnsupportedUnwindVersion(hdr.version()));
        }

        // Establisher frame uses FrameRegister if present, else RSP
        if hdr.frame_register() != 0 {
            establisher_frame = ctx
                .get_gpr(hdr.frame_register())
                .saturating_sub(hdr.frame_offset());
        } else {
            establisher_frame = ctx.rsp;
        }

        let codes_base = (cur_unwind_rva as usize) + size_of::<UnwindInfoHeader>();
        let total_codes = usize::from(hdr.count_of_codes);
        let mut idx = 0usize;

        while idx < total_codes {
            let code: UnwindCode = read_pod(mapped_image, codes_base + idx * 2)?;
            let op = code.unwind_op();
            let info = code.op_info();

            // Determine slot count consumed by this opcode
            let slots_consumed = match op {
                uwop::UWOP_PUSH_NONVOL
                | uwop::UWOP_ALLOC_SMALL
                | uwop::UWOP_SET_FPREG
                | uwop::UWOP_EPILOG
                | uwop::UWOP_SPARE_CODE
                | uwop::UWOP_PUSH_MACHFRAME => 1,
                uwop::UWOP_ALLOC_LARGE => {
                    if info == 0 {
                        2
                    } else {
                        3
                    }
                }
                uwop::UWOP_SAVE_NONVOL | uwop::UWOP_SAVE_XMM128 => 2,
                uwop::UWOP_SAVE_NONVOL_FAR | uwop::UWOP_SAVE_XMM128_FAR => 3,
                _ => return Err(UnwindError::InvalidUnwindCode),
            };

            // Only undo prolog operations that already executed (`code_offset <= prolog_offset`)
            if code.code_offset <= prolog_offset {
                match op {
                    uwop::UWOP_PUSH_NONVOL => {
                        let val = read_stack_u64(ctx.rsp)?;
                        ctx.set_gpr(info, val);
                        ctx.rsp = ctx.rsp.wrapping_add(8);
                    }
                    uwop::UWOP_ALLOC_LARGE => {
                        let alloc_bytes = if info == 0 {
                            let s: u16 = read_pod(mapped_image, codes_base + (idx + 1) * 2)?;
                            u64::from(s) * 8
                        } else {
                            let lo: u16 = read_pod(mapped_image, codes_base + (idx + 1) * 2)?;
                            let hi: u16 = read_pod(mapped_image, codes_base + (idx + 2) * 2)?;
u64::from(lo) | (u64::from(hi) << 16)
};
ctx.rsp = ctx.rsp.wrapping_add(alloc_bytes);
}
uwop::UWOP_ALLOC_SMALL => {
let alloc_bytes = (u64::from(info) * 8) + 8;
ctx.rsp = ctx.rsp.wrapping_add(alloc_bytes);
}
uwop::UWOP_SET_FPREG => {
let fp_val = ctx.get_gpr(hdr.frame_register());
ctx.rsp = fp_val.saturating_sub(hdr.frame_offset());
}
uwop::UWOP_SAVE_NONVOL => {
let scaled_off: u16 =
read_pod(mapped_image, codes_base + (idx + 1) * 2)?;
let addr = establisher_frame.wrapping_add(u64::from(scaled_off) * 8);
let val = read_stack_u64(addr)?;
ctx.set_gpr(info, val);
}
uwop::UWOP_SAVE_NONVOL_FAR => {
let lo: u16 = read_pod(mapped_image, codes_base + (idx + 1) * 2)?;
let hi: u16 = read_pod(mapped_image, codes_base + (idx + 2) * 2)?;
let off = u64::from(lo) | (u64::from(hi) << 16);
let addr = establisher_frame.wrapping_add(off);
let val = read_stack_u64(addr)?;
ctx.set_gpr(info, val);
}
uwop::UWOP_PUSH_MACHFRAME => {
// Machine frame pushes SS, OldRSP, EFLAGS, CS, RIP (+ ErrorCode if info == 1)
let rip_offset = if info == 1 { 8 } else { 0 };
let new_rip = read_stack_u64(ctx.rsp + rip_offset)?;
let new_rsp = read_stack_u64(ctx.rsp + rip_offset + 24)?;
ctx.rip = new_rip;
ctx.rsp = new_rsp;
return Ok(VirtualUnwindResult {
handler_va: top_handler_va,
handler_data_va: top_handler_data_va,
establisher_frame,
});
}
_ => {}
}
}
idx += slots_consumed;
}
// Trailer immediately after UnwindCode array (padded to 4-byte boundary)
let aligned_codes = (total_codes + 1) & !1;
let trailer_rva = codes_base + aligned_codes * 2;
let flags = hdr.flags();
if (flags & unw_flags::UNW_FLAG_CHAININFO) != 0 {
let chained: RuntimeFunction = read_pod(mapped_image, trailer_rva)?;
cur_unwind_rva = chained.unwind_data & !1;
if chain_depth == 7 {
return Err(UnwindError::ChainDepthExceeded);
}
continue;
}
if chain_depth == 0
&& (flags & (unw_flags::UNW_FLAG_EHANDLER | unw_flags::UNW_FLAG_UHANDLER)) != 0
{
let handler_rva: u32 = read_pod(mapped_image, trailer_rva)?;
if handler_rva != 0 {
top_handler_va = Some(image_base.wrapping_add(u64::from(handler_rva)));
top_handler_data_va =
Some(image_base.wrapping_add((trailer_rva + 4) as u64));
}
}
// Leaf/standard return: pop caller RIP from top of stack
let ret_addr = read_stack_u64(ctx.rsp)?;
ctx.rip = ret_addr;
ctx.rsp = ctx.rsp.wrapping_add(8);
return Ok(VirtualUnwindResult {
handler_va: top_handler_va,
handler_data_va: top_handler_data_va,
establisher_frame,
});
}
Err(UnwindError::ChainDepthExceeded)
}
