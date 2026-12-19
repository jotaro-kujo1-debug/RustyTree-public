//! Unicorn micro-slice backend (router backend enum: UnicornSlice).
//!
//! Scope: foreign ring-0 instruction slices only — one export/IOCTL/
//! function from a PE image, executed in a Unicorn micro-VM with its
//! kernel imports stubbed back to the NK Rust translator/router or
//! wineserver. No full Windows boot, no scheduler/DPC/timers/async I/O,
//! no anti-cheat or VM-stealth circumvention, and a slice never takes
//! handle/descriptor/object ownership from wineserver/NK authority.
//! Unsupported dependencies return explicit NTSTATUS values, never
//! silent fake stubs.
//!
//! Slice contract:
//! - Input: PE image (mapped by `map_pe`) or raw section bytes +
//!   entrypoint offset, CPU context seed (regs), stub table mapping
//!   import names to stub addresses + return values.
//! - Execution stops at return (sentinel), hooked stub import, or
//!   unmapped access.
//! - Output: status, hook hits (in order), final RAX, written buffer
//!   bytes read back from a named memory range.
//!
//! Hardened contract (explicit failures, atomic write-back):
//! - Every failure is a distinct NTSTATUS + `SliceFault` kind:
//!   unmapped instruction fetch / unknown stub import ->
//!   STATUS_NOT_SUPPORTED (unsupported dependency); unmapped data
//!   read/write or other emu error -> STATUS_ACCESS_VIOLATION;
//!   instruction budget exhausted without reaching the sentinel ->
//!   STATUS_UNSUCCESSFUL (SliceFault::InstructionLimit); malformed
//!   image/entry/readback ranges -> STATUS_INVALID_PARAMETER.
//! - No partial write-back: on any non-success status `readback` is
//!   empty and `state` is the input state unchanged, even if the
//!   routine wrote output/state pages before faulting. Callers must
//!   only copy out / commit state on STATUS_SUCCESS.
//! - Stateful snapshot/restore: `SliceState` (STATE_BASE page bytes +
//!   general regs) is seeded before the run and, on success only,
//!   returned as the new committed state. On fault the original
//!   snapshot is returned byte-identical (no partial commit). This
//!   is the first stateful slice; scheduler/DPC/timers/async I/O and
//!   cross-slice locks remain out of scope.

use std::cell::RefCell;
use std::rc::Rc;

use unicorn_engine::unicorn_const::{Arch, HookType, MemType, Mode};
use unicorn_engine::{Prot, RegisterX86, Unicorn};

pub const STATUS_SUCCESS: i32 = 0;
pub const STATUS_NOT_SUPPORTED: i32 = 0xC000_00BBu32 as i32;
pub const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
pub const STATUS_ACCESS_VIOLATION: i32 = 0xC000_0005u32 as i32;
pub const STATUS_UNSUCCESSFUL: i32 = 0xC000_0001u32 as i32;

pub const IMAGE_BASE: u64 = 0x1000_0000;
pub const IMAGE_SIZE: u64 = 0x20_0000; // 2 MiB
pub const STACK_BASE: u64 = 0x2000_0000;
pub const STACK_SIZE: u64 = 0x1_0000;
pub const STUB_BASE: u64 = 0x3000_0000;
pub const SENTINEL: u64 = 0x4000_0000;
pub const DATA_BASE: u64 = 0x5000_0000;
pub const DATA_SIZE: u64 = 0x2000;
/// Persistent state page for stateful slices (snapshot/restore).
pub const STATE_BASE: u64 = 0x6000_0000;
pub const STATE_SIZE: u64 = 0x2000;
/// Instruction budget per slice; exhaustion is an explicit fault.
pub const INSTRUCTION_BUDGET: usize = 1_000_000;

#[derive(Debug, Clone)]
pub struct Stub {
    pub name: String,
    pub return_value: u64,
}

/// Snapshot of a stateful slice: STATE_BASE page + general regs.
/// Seeded before a run; committed (returned updated) only on
/// STATUS_SUCCESS. On fault the input snapshot returns unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SliceState {
    pub page: Vec<u8>, // STATE_SIZE bytes (shorter = zero-padded)
    pub rax: u64,
    pub rbx: u64,
    pub rcx: u64,
    pub rdx: u64,
    pub rsi: u64,
    pub rdi: u64,
}

impl Default for SliceState {
    fn default() -> Self {
        SliceState { page: vec![0u8; STATE_SIZE as usize], rax: 0, rbx: 0, rcx: 0, rdx: 0, rsi: 0, rdi: 0 }
    }
}

/// Why a slice failed, distinct per failure class.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SliceFault {
    /// Jump/call into unmapped memory (unsupported dependency).
    UnmappedFetch(u64),
    /// Data read/write to unmapped memory.
    UnmappedAccess(u64),
    /// Call to a stub slot with no registered import.
    UnknownStub(u64),
    /// Instruction budget exhausted, sentinel never reached.
    InstructionLimit,
    /// Emulator error with no unmapped address recorded.
    EmuError,
}

#[derive(Debug, Clone, Default)]
pub struct SliceInput {
    /// Raw code/section bytes mapped at IMAGE_BASE (or PE image bytes
    /// when `is_pe` is set, mapped by section RVA).
    pub image: Vec<u8>,
    pub is_pe: bool,
    pub entry_offset: u64,
    pub seed_rax: u64,
    pub seed_rbx: u64,
    pub seed_rcx: u64,
    pub seed_rdx: u64,
    pub stubs: Vec<Stub>,
    /// (offset from IMAGE_BASE, length) read back after the run.
    pub readback: Option<(u64, usize)>,
    /// Caller buffer bytes mapped at DATA_BASE (hybrid hand-off:
    /// native input copied in, slice writes output page, copied out).
    pub data: Vec<u8>,
    /// (offset from DATA_BASE, length) read back after the run.
    pub readback_data: Option<(u64, usize)>,
    /// Stateful snapshot to seed STATE_BASE + regs (None = stateless,
    /// state page zeroed). Updated state returns in the output on
    /// success only.
    pub state: Option<SliceState>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SliceOutput {
    pub status: i32,
    pub rax: u64,
    pub hook_hits: Vec<String>,
    pub readback: Vec<u8>,
    pub unmapped: Option<u64>,
    /// uc_context_save/restore round-trip performed before emu_start
    /// (seed regs saved, RAX scrambled, restored, verified).
    pub context_roundtrip: bool,
    /// Distinct failure class when status != STATUS_SUCCESS.
    pub fault: Option<SliceFault>,
    /// Committed state on success; input state unchanged on fault;
    /// None when the input was stateless.
    pub state: Option<SliceState>,
}

/// Minimal PE32+ mapper: headers + sections copied to IMAGE_BASE+RVA.
/// Returns entry RVA from the optional header. No relocations/import
/// resolution: imports are the stub table's job, by address.
pub fn map_pe(uc: &mut Unicorn<()>, image: &[u8]) -> Result<u64, i32> {
    let rd16 = |o: usize| -> Result<u16, i32> {
        Ok(u16::from_le_bytes(
            image.get(o..o + 2).ok_or(STATUS_INVALID_PARAMETER)?.try_into().unwrap(),
        ))
    };
    let rd32 = |o: usize| -> Result<u32, i32> {
        Ok(u32::from_le_bytes(
            image.get(o..o + 4).ok_or(STATUS_INVALID_PARAMETER)?.try_into().unwrap(),
        ))
    };
    if image.len() < 0x40 || &image[0..2] != b"MZ" {
        return Err(STATUS_INVALID_PARAMETER);
    }
    let pe = rd32(0x3C)? as usize;
    if image.get(pe..pe + 4) != Some(b"PE\0\0".as_slice()) {
        return Err(STATUS_INVALID_PARAMETER);
    }
    let sections = rd16(pe + 6)? as usize;
    let opt_size = rd16(pe + 20)? as usize;
    let opt = pe + 24;
    if rd16(opt)? != 0x20B {
        return Err(STATUS_INVALID_PARAMETER); // PE32+ only
    }
    let entry_rva = rd32(opt + 16)? as u64;
    // Headers first (first page), then each section raw data at RVA.
    let hdr_len = image.len().min(0x1000);
    uc.mem_write(IMAGE_BASE, &image[..hdr_len]).map_err(|_| STATUS_ACCESS_VIOLATION)?;
    let sec_table = opt + opt_size;
    for i in 0..sections {
        let s = sec_table + i * 40;
        let raw_size = rd32(s + 16)? as usize;
        let raw_ptr = rd32(s + 20)? as usize;
        let rva = rd32(s + 12)? as u64;
        if raw_size == 0 {
            continue;
        }
        let data = image
            .get(raw_ptr..raw_ptr + raw_size)
            .ok_or(STATUS_INVALID_PARAMETER)?;
        if rva + raw_size as u64 > IMAGE_SIZE {
            return Err(STATUS_INVALID_PARAMETER);
        }
        uc.mem_write(IMAGE_BASE + rva, data).map_err(|_| STATUS_ACCESS_VIOLATION)?;
    }
    Ok(entry_rva)
}

/// Run one deterministic slice. Same input -> same output.
pub fn run_slice(input: &SliceInput) -> SliceOutput {
    let fail = |status: i32| SliceOutput {
        status,
        rax: 0,
        hook_hits: Vec::new(),
        readback: Vec::new(), // no partial write-back, ever
        unmapped: None,
        context_roundtrip: false,
        fault: None,
        state: input.state.clone(), // unchanged, no partial commit
    };
    // Validate readback ranges up front: malformed = explicit
    // STATUS_INVALID_PARAMETER before any execution.
    for (range, limit) in [(input.readback, IMAGE_SIZE), (input.readback_data, DATA_SIZE)] {
        if let Some((off, len)) = range {
            if off.checked_add(len as u64).map_or(true, |end| end > limit) {
                return fail(STATUS_INVALID_PARAMETER);
            }
        }
    }
    if input.data.len() as u64 > DATA_SIZE {
        return fail(STATUS_INVALID_PARAMETER);
    }
    if let Some(st) = &input.state {
        if st.page.len() as u64 > STATE_SIZE {
            return fail(STATUS_INVALID_PARAMETER);
        }
    }
    let mut uc = match Unicorn::new(Arch::X86, Mode::MODE_64) {
        Ok(u) => u,
        Err(_) => return fail(STATUS_NOT_SUPPORTED),
    };
    for (base, size) in [(IMAGE_BASE, IMAGE_SIZE), (STACK_BASE, STACK_SIZE), (STUB_BASE, 0x1000), (SENTINEL, 0x1000), (DATA_BASE, DATA_SIZE), (STATE_BASE, STATE_SIZE)] {
        if uc.mem_map(base, size, Prot::ALL).is_err() {
            return fail(STATUS_ACCESS_VIOLATION);
        }
    }
    let entry = if input.is_pe {
        match map_pe(&mut uc, &input.image) {
            Ok(rva) => IMAGE_BASE + rva + input.entry_offset,
            Err(s) => return fail(s),
        }
    } else {
        if input.image.len() as u64 > IMAGE_SIZE
            || uc.mem_write(IMAGE_BASE, &input.image).is_err()
        {
            return fail(STATUS_INVALID_PARAMETER);
        }
        if input.entry_offset >= IMAGE_SIZE {
            return fail(STATUS_INVALID_PARAMETER);
        }
        IMAGE_BASE + input.entry_offset
    };
    // Stub slots: one 16-byte slot per stub, `ret` opcode present but
    // the code hook intercepts before execution and supplies the value.
    for i in 0..input.stubs.len() {
        let _ = uc.mem_write(STUB_BASE + (i as u64) * 16, &[0xC3]);
    }
    let hits: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let unmapped: Rc<RefCell<Option<(u64, bool)>>> = Rc::new(RefCell::new(None)); // (addr, is_fetch)
    let unknown_stub: Rc<RefCell<Option<u64>>> = Rc::new(RefCell::new(None));
    {
        let hits = hits.clone();
        let unknown_stub = unknown_stub.clone();
        let stubs = input.stubs.clone();
        let _ = uc.add_code_hook(STUB_BASE, STUB_BASE + 0x1000, move |uc, addr, _size| {
            let idx = ((addr - STUB_BASE) / 16) as usize;
            // Only exact slot starts are imports; anything else in the
            // stub page is an unknown dependency, explicit fault.
            if (addr - STUB_BASE) % 16 != 0 || stubs.get(idx).is_none() {
                hits.borrow_mut().push(format!("<unknown-stub@{addr:#x}>"));
                *unknown_stub.borrow_mut() = Some(addr);
                let _ = uc.emu_stop();
                return;
            }
            let stub = &stubs[idx];
            hits.borrow_mut().push(stub.name.clone());
            let _ = uc.reg_write(RegisterX86::RAX, stub.return_value);
            // Return to caller: pop return address.
            let rsp = uc.reg_read(RegisterX86::RSP).unwrap_or(0);
            let mut buf = [0u8; 8];
            if uc.mem_read(rsp, &mut buf).is_ok() {
                let ret = u64::from_le_bytes(buf);
                let _ = uc.reg_write(RegisterX86::RSP, rsp + 8);
                let _ = uc.reg_write(RegisterX86::RIP, ret);
            }
        });
    }
    {
        let unmapped = unmapped.clone();
        let _ = uc.add_mem_hook(
            HookType::MEM_UNMAPPED,
            0,
            u64::MAX,
            move |_uc, ty: MemType, addr, _size, _val| {
                *unmapped.borrow_mut() = Some((addr, ty == MemType::FETCH_UNMAPPED));
                false
            },
        );
    }
    // Stack: sentinel return address at top.
    let rsp = STACK_BASE + STACK_SIZE - 16;
    let _ = uc.mem_write(rsp, &SENTINEL.to_le_bytes());
    let _ = uc.reg_write(RegisterX86::RSP, rsp);
    let _ = uc.reg_write(RegisterX86::RAX, input.seed_rax);
    let _ = uc.reg_write(RegisterX86::RBX, input.seed_rbx);
    let _ = uc.reg_write(RegisterX86::RCX, input.seed_rcx);
    let _ = uc.reg_write(RegisterX86::RDX, input.seed_rdx);
    if !input.data.is_empty() {
        if input.data.len() as u64 > DATA_SIZE
            || uc.mem_write(DATA_BASE, &input.data).is_err()
        {
            return fail(STATUS_INVALID_PARAMETER);
        }
    }
    // Stateful snapshot seed: STATE_BASE page + regs. Explicit
    // seed_rax/rcx/rdx in the input win over snapshot regs (hybrid
    // hand-off passes buffer pointers there); rsi/rdi come from the
    // snapshot unless the caller left them to the state.
    if let Some(st) = &input.state {
        if uc.mem_write(STATE_BASE, &st.page).is_err() {
            return fail(STATUS_ACCESS_VIOLATION);
        }
        let _ = uc.reg_write(RegisterX86::RSI, st.rsi);
        let _ = uc.reg_write(RegisterX86::RDI, st.rdi);
        if input.seed_rax == 0 { let _ = uc.reg_write(RegisterX86::RAX, st.rax); }
        if input.seed_rbx == 0 { let _ = uc.reg_write(RegisterX86::RBX, st.rbx); }
    }
    // Hybrid hand-off context discipline: save seeded CPU context via
    // uc_context_save, scramble, restore, verify seed survived.
    let mut context_roundtrip = false;
    let seeded_rax = uc.reg_read(RegisterX86::RAX).unwrap_or(0);
    let seeded_rcx = uc.reg_read(RegisterX86::RCX).unwrap_or(0);
    if let Ok(mut ctx) = uc.context_alloc() {
        if uc.context_save(&mut ctx).is_ok() {
            let _ = uc.reg_write(RegisterX86::RAX, 0xDEAD_BEEF);
            if uc.context_restore(&ctx).is_ok() {
                context_roundtrip =
                    uc.reg_read(RegisterX86::RAX).unwrap_or(0) == seeded_rax
                        && uc.reg_read(RegisterX86::RCX).unwrap_or(0) == seeded_rcx;
            }
        }
    }
    let run = uc.emu_start(entry, SENTINEL, 0, INSTRUCTION_BUDGET);
    let rax = uc.reg_read(RegisterX86::RAX).unwrap_or(0);
    let rip = uc.reg_read(RegisterX86::RIP).unwrap_or(0);
    let unmapped_rec = *unmapped.borrow();
    let unknown = *unknown_stub.borrow();
    // Explicit failure taxonomy; success only on clean sentinel return.
    let (status, fault) = if let Some(addr) = unknown {
        (STATUS_NOT_SUPPORTED, Some(SliceFault::UnknownStub(addr)))
    } else if let Some((addr, true)) = unmapped_rec {
        (STATUS_NOT_SUPPORTED, Some(SliceFault::UnmappedFetch(addr)))
    } else if let Some((addr, false)) = unmapped_rec {
        (STATUS_ACCESS_VIOLATION, Some(SliceFault::UnmappedAccess(addr)))
    } else if run.is_err() {
        (STATUS_ACCESS_VIOLATION, Some(SliceFault::EmuError))
    } else if rip != SENTINEL {
        (STATUS_UNSUCCESSFUL, Some(SliceFault::InstructionLimit))
    } else {
        (STATUS_SUCCESS, None)
    };
    let unmapped_addr = unmapped_rec.map(|(addr, _)| addr);
    // No partial write-back: readback + state commit only on success,
    // even if the routine wrote output/state pages before faulting.
    let readback = if status != STATUS_SUCCESS {
        Vec::new()
    } else {
        match input.readback_data {
            Some((off, len)) => {
                let mut buf = vec![0u8; len];
                let _ = uc.mem_read(DATA_BASE + off, &mut buf);
                buf
            }
            None => match input.readback {
                Some((off, len)) => {
                    let mut buf = vec![0u8; len];
                    let _ = uc.mem_read(IMAGE_BASE + off, &mut buf);
                    buf
                }
                None => Vec::new(),
            },
        }
    };
    let state = match (&input.state, status) {
        (Some(_), STATUS_SUCCESS) => {
            let mut page = vec![0u8; STATE_SIZE as usize];
            let _ = uc.mem_read(STATE_BASE, &mut page);
            Some(SliceState {
                page,
                rax,
                rbx: uc.reg_read(RegisterX86::RBX).unwrap_or(0),
                rcx: uc.reg_read(RegisterX86::RCX).unwrap_or(0),
                rdx: uc.reg_read(RegisterX86::RDX).unwrap_or(0),
                rsi: uc.reg_read(RegisterX86::RSI).unwrap_or(0),
                rdi: uc.reg_read(RegisterX86::RDI).unwrap_or(0),
            })
        }
        (Some(orig), _) => Some(orig.clone()), // unchanged, no partial commit
        (None, _) => None,
    };
    let hook_hits = hits.borrow().clone();
    SliceOutput {
        status,
        rax: if status == STATUS_SUCCESS { rax } else { 0 },
        hook_hits,
        readback,
        unmapped: unmapped_addr,
        context_roundtrip,
        fault,
        state,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stub_call_code() -> Vec<u8> {
        // mov rax,42 ; call STUB_BASE (rel32) ; add rax,rbx ; ret
        // call is at IMAGE_BASE+7, next insn IMAGE_BASE+12.
        let rel = (STUB_BASE as i64 - (IMAGE_BASE as i64 + 12)) as i32;
        let mut code = vec![0x48, 0xC7, 0xC0, 42, 0, 0, 0, 0xE8];
        code.extend_from_slice(&rel.to_le_bytes());
        code.extend_from_slice(&[0x48, 0x01, 0xD8, 0xC3]);
        code
    }

    #[test]
    fn slice_stub_hook_deterministic() {
        let input = SliceInput {
            image: stub_call_code(),
            seed_rbx: 100,
            stubs: vec![Stub { name: "ntoskrnl!KeQuerySystemTime".into(), return_value: 1000 }],
            ..Default::default()
        };
        let a = run_slice(&input);
        let b = run_slice(&input);
        assert_eq!(a, b); // deterministic
        assert_eq!(a.status, STATUS_SUCCESS);
        assert_eq!(a.rax, 1100); // stub 1000 + rbx 100 (mov 42 overwritten by stub)
        assert_eq!(a.hook_hits, vec!["ntoskrnl!KeQuerySystemTime".to_string()]);
        assert_eq!(a.unmapped, None);
    }

    #[test]
    fn slice_unmapped_is_explicit_not_supported() {
        // jmp to unmapped 0x5000000000 (mov rax,imm64; jmp rax)
        let mut code = vec![0x48, 0xB8];
        code.extend_from_slice(&0x50_0000_0000u64.to_le_bytes());
        code.extend_from_slice(&[0xFF, 0xE0]);
        let out = run_slice(&SliceInput { image: code, ..Default::default() });
        assert_eq!(out.status, STATUS_NOT_SUPPORTED);
        assert_eq!(out.unmapped, Some(0x50_0000_0000));
    }

    #[test]
    fn slice_pe_mapper_entry() {
        // Synthetic PE32+: headers 0x200, .text RVA 0x1000 raw 0x200,
        // entry RVA 0x1000, code: mov rax,7 ; ret
        let mut img = vec![0u8; 0x400];
        img[0] = b'M'; img[1] = b'Z';
        img[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        img[0x80..0x84].copy_from_slice(b"PE\0\0");
        img[0x86..0x88].copy_from_slice(&1u16.to_le_bytes()); // sections
        img[0x94..0x96].copy_from_slice(&0xF0u16.to_le_bytes()); // opt size
        let opt = 0x98;
        img[opt..opt + 2].copy_from_slice(&0x20Bu16.to_le_bytes());
        img[opt + 16..opt + 20].copy_from_slice(&0x1000u32.to_le_bytes()); // entry RVA
        let sec = opt + 0xF0;
        img[sec..sec + 5].copy_from_slice(b".text");
        img[sec + 12..sec + 16].copy_from_slice(&0x1000u32.to_le_bytes()); // RVA
        img[sec + 16..sec + 20].copy_from_slice(&0x200u32.to_le_bytes()); // raw size
        img[sec + 20..sec + 24].copy_from_slice(&0x200u32.to_le_bytes()); // raw ptr
        img[0x200..0x208].copy_from_slice(&[0x48, 0xC7, 0xC0, 7, 0, 0, 0, 0xC3]);
        let out = run_slice(&SliceInput { image: img, is_pe: true, ..Default::default() });
        assert_eq!(out.status, STATUS_SUCCESS);
        assert_eq!(out.rax, 7);
        // Garbage PE rejected explicitly.
        let out = run_slice(&SliceInput { image: vec![0u8; 64], is_pe: true, ..Default::default() });
        assert_eq!(out.status, STATUS_INVALID_PARAMETER);
    }

    #[test]
    fn slice_hybrid_data_context_roundtrip() {
        // Foreign routine: eax=[rcx]; ebx=eax; call stub(1000);
        // rax+=rbx; [rdx]=rax; xor eax,eax; ret
        let rel = (STUB_BASE as i64 - (IMAGE_BASE as i64 + 9)) as i32;
        let mut code = vec![0x8B, 0x01, 0x89, 0xC3, 0xE8];
        code.extend_from_slice(&rel.to_le_bytes());
        code.extend_from_slice(&[0x48, 0x01, 0xD8, 0x48, 0x89, 0x02, 0x31, 0xC0, 0xC3]);
        let mut data = vec![0u8; 0x1008];
        data[..4].copy_from_slice(&42u32.to_le_bytes());
        let out = run_slice(&SliceInput {
            image: code,
            seed_rcx: DATA_BASE,
            seed_rdx: DATA_BASE + 0x1000,
            stubs: vec![Stub { name: "ntoskrnl!KeQuerySystemTime".into(), return_value: 1000 }],
            data,
            readback_data: Some((0x1000, 8)),
            ..Default::default()
        });
        assert_eq!(out.status, STATUS_SUCCESS);
        assert_eq!(out.rax, 0); // NTSTATUS return
        assert!(out.context_roundtrip);
        assert_eq!(u64::from_le_bytes(out.readback.clone().try_into().unwrap()), 1042);
        assert_eq!(out.hook_hits.len(), 1);
    }

    #[test]
    fn slice_fault_no_partial_writeback() {
        // Routine writes 0xBAD to output page, bumps state counter,
        // then jumps unmapped. Output readback must be empty and the
        // returned state byte-identical to the input snapshot.
        // mov qword [rdx],0xBAD ; inc qword [rsi] ; jmp unmapped
        let mut code = vec![0x48, 0xC7, 0x02];
        code.extend_from_slice(&0xBADu32.to_le_bytes());
        code.extend_from_slice(&[0x48, 0xFF, 0x06, 0x48, 0xB8]);
        code.extend_from_slice(&0x50_0000_0000u64.to_le_bytes());
        code.extend_from_slice(&[0xFF, 0xE0]);
        let mut st = SliceState::default();
        st.page[..8].copy_from_slice(&7u64.to_le_bytes());
        st.rsi = STATE_BASE;
        let out = run_slice(&SliceInput {
            image: code,
            seed_rdx: DATA_BASE + 0x1000,
            data: vec![0u8; 0x1008],
            readback_data: Some((0x1000, 8)),
            state: Some(st.clone()),
            ..Default::default()
        });
        assert_eq!(out.status, STATUS_NOT_SUPPORTED);
        assert_eq!(out.fault, Some(SliceFault::UnmappedFetch(0x50_0000_0000)));
        assert!(out.readback.is_empty(), "no partial write-back");
        assert_eq!(out.state, Some(st), "state unchanged on fault");
        assert_eq!(out.rax, 0);
    }

    #[test]
    fn slice_stateful_snapshot_restore_counter() {
        // rax = [rsi] (counter); inc qword [rsi]; [rdx] = rax; ret 0
        let code = vec![0x48, 0x8B, 0x06, 0x48, 0xFF, 0x06, 0x48, 0x89, 0x02, 0x31, 0xC0, 0xC3];
        let mut st = SliceState::default();
        st.rsi = STATE_BASE;
        for expect in 0..5u64 {
            let out = run_slice(&SliceInput {
                image: code.clone(),
                seed_rdx: DATA_BASE,
                data: vec![0u8; 8],
                readback_data: Some((0, 8)),
                state: Some(st),
                ..Default::default()
            });
            assert_eq!(out.status, STATUS_SUCCESS);
            assert_eq!(u64::from_le_bytes(out.readback.clone().try_into().unwrap()), expect);
            st = out.state.unwrap();
            assert_eq!(u64::from_le_bytes(st.page[..8].try_into().unwrap()), expect + 1);
        }
    }

    #[test]
    fn slice_explicit_failure_classes() {
        // Unmapped data read -> ACCESS_VIOLATION / UnmappedAccess.
        // mov rax,[0x5000000000] via mov rcx,imm64; mov rax,[rcx]; ret
        let mut code = vec![0x48, 0xB9];
        code.extend_from_slice(&0x50_0000_0000u64.to_le_bytes());
        code.extend_from_slice(&[0x48, 0x8B, 0x01, 0xC3]);
        let out = run_slice(&SliceInput { image: code, ..Default::default() });
        assert_eq!(out.status, STATUS_ACCESS_VIOLATION);
        assert_eq!(out.fault, Some(SliceFault::UnmappedAccess(0x50_0000_0000)));
        // Unknown stub slot -> NOT_SUPPORTED / UnknownStub, stops.
        let rel = (STUB_BASE as i64 + 16 - (IMAGE_BASE as i64 + 5)) as i32;
        let mut code = vec![0xE8];
        code.extend_from_slice(&rel.to_le_bytes());
        code.push(0xC3);
        let out = run_slice(&SliceInput { image: code, ..Default::default() });
        assert_eq!(out.status, STATUS_NOT_SUPPORTED);
        assert!(matches!(out.fault, Some(SliceFault::UnknownStub(_))));
        // Infinite loop -> instruction limit, explicit, no readback.
        let out = run_slice(&SliceInput {
            image: vec![0xEB, 0xFE], // jmp $
            readback: Some((0, 2)),
            ..Default::default()
        });
        assert_eq!(out.status, STATUS_UNSUCCESSFUL);
        assert_eq!(out.fault, Some(SliceFault::InstructionLimit));
        assert!(out.readback.is_empty());
        // Malformed readback range / entry -> INVALID_PARAMETER.
        let out = run_slice(&SliceInput {
            image: vec![0xC3], readback_data: Some((DATA_SIZE, 8)), ..Default::default()
        });
        assert_eq!(out.status, STATUS_INVALID_PARAMETER);
        let out = run_slice(&SliceInput {
            image: vec![0xC3], entry_offset: IMAGE_SIZE, ..Default::default()
        });
        assert_eq!(out.status, STATUS_INVALID_PARAMETER);
    }
}
