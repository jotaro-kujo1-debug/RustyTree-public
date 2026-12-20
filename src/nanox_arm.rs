//! Trimmed NK arms inside a nanox-shaped thin emulator host.
//!
//! Shape borrowed (pattern only, no code copied) from
//! msuiche/nanokrnl's nanox (MIT, emu/ @c8a1555): a bespoke
//! x86-64 emulator that skips BIOS/reset, boots a kernel image
//! directly in long mode, and emulates only the devices the
//! kernel touches (16550 UART, Local APIC + timer, PS/2), plus
//! a dumb byte-port device for host file service (their 9P
//! port). QEMU lineage, thin: CPU + RAM + handful of devices.
//!
//! RustyTree glue: instead of booting all of jgarzik NK
//! (UEFI GOP, storage, HID, shadow SSDT, dwm session — that
//! stays in the QEMU/NK guest, heart-backed stitch slices),
//! the trimmed arm slice lives in-process here. The host owns
//! RAM, a CPU slice, UART/APIC-shaped device state, and one
//! byte-port arm channel. Requests arriving on the channel
//! are answered by the already-linked vendored NK crates
//! (third_party/, jgarzik/nk @d629c20, MIT) through
//! src/nk_stateful.rs: object directory lookup, live hive
//! query, SYSTEM token. Same answers, thinner host: no VM,
//! no guest boot, no file witness.
//!
//! Honest limits: the CPU slice is a stub, not nanox. It
//! executes a hand-assembled subset (NOP, MOV AL,imm8,
//! OUT/IN arm port, INT3, HLT) and fails closed with
//! StepResult::Unknown(byte) on anything else, nanox-style
//! trace-driven growth. It does not decode real NK kernel
//! code, does no paging/ring transitions, and answers come
//! from linked NK lib crates, not a booted nkkrnl. Membrane,
//! not heart-backed. Full win32k/dwm stays QEMU guest work.

use std::collections::VecDeque;

use crate::nk_stateful::{self, NkState, ObjectAnswer};
use crate::pal::{PalError, WeaverTable};

/// Default RAM: nanokrnl reaches its prompt in ~4 MiB.
pub const DEFAULT_RAM_BYTES: usize = 4 * 1024 * 1024;
/// Arm channel byte ports (data / status), nanox 9P-port shape:
/// write appends a request byte, read pops a response byte,
/// status bit0 = response ready. Distinct from nanox 0x9F0/1.
pub const ARM_PORT_DATA: u16 = 0xF2;
pub const ARM_PORT_STATUS: u16 = 0xF3;
/// COM1 UART base, nanox device set.
pub const UART_BASE: u16 = 0x3F8;

pub const ARM_MAGIC: &[u8; 4] = b"RTNA";
pub const OP_ARM_OBJECT_LOOKUP: u32 = 0x2301;
pub const OP_ARM_HIVE_QUERY: u32 = 0x2302;
pub const OP_ARM_TOKEN_SYSTEM: u32 = 0x2303;

const STATUS_OK: u32 = 0;
const STATUS_REJECTED: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepResult {
    Stepped,
    Halted,
    Trap,
    /// Unimplemented opcode, fail closed (nanox trace-driven).
    Unknown(u8),
    /// RIP outside RAM.
    Fault,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStop {
    Halted,
    Trap,
    Unknown(u8),
    Fault,
    BudgetExhausted,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ArmCounters {
    pub steps: u64,
    pub unknown_opcodes: u64,
    pub uart_tx_bytes: u64,
    pub arm_requests_served: u64,
    pub arm_requests_rejected: u64,
    pub apic_timer_ticks: u64,
}

/// Nanox-shaped in-process arm host: RAM + CPU slice + UART /
/// APIC-timer device state + byte-port arm channel dispatching
/// to linked NK crates. State owned here, never globals.
pub struct NanoxArmHost {
    ram: Vec<u8>,
    pub regs: [u64; 16],
    pub rip: u64,
    pub rflags: u64,
    /// Long-mode machine state, set by boot_long_mode. No
    /// paging is performed by the CPU slice stub.
    pub machine_mode: bool,
    pub cpl: u8,
    uart_tx: VecDeque<u8>,
    uart_rx: VecDeque<u8>,
    apic_timer: u32,
    arm_rx: Vec<u8>,
    arm_tx: VecDeque<u8>,
    weaver: WeaverTable,
    nk: NkState,
    pub counters: ArmCounters,
}

impl NanoxArmHost {
    pub fn new(ram_bytes: usize) -> Self {
        Self {
            ram: vec![0; ram_bytes],
            regs: [0; 16],
            rip: 0,
            rflags: 0,
            machine_mode: false,
            cpl: 0,
            uart_tx: VecDeque::new(),
            uart_rx: VecDeque::new(),
            apic_timer: 0,
            arm_rx: Vec::new(),
            arm_tx: VecDeque::new(),
            weaver: WeaverTable::default(),
            nk: NkState::new(),
            counters: ArmCounters::default(),
        }
    }

    /// Seed the trimmed NK arm state: object namespace and a
    /// live hive value, same seeds nk_stateful tests use.
    /// Without nk-native this is honest NotImplemented.
    pub fn seed_arms(&mut self) -> Result<(), PalError> {
        nk_stateful::object_seed(&mut self.nk)?;
        nk_stateful::hive_seed(
            &mut self.nk,
            "Machine\\Software\\RustyTree",
            "Build",
            1,
            b"nanox-arm\0",
        )
    }

    pub fn write_phys(&mut self, phys: u64, bytes: &[u8]) -> Result<(), PalError> {
        let start = usize::try_from(phys).map_err(|_| PalError::InvalidArgument)?;
        let end = start
            .checked_add(bytes.len())
            .ok_or(PalError::InvalidArgument)?;
        if end > self.ram.len() {
            return Err(PalError::InvalidArgument);
        }
        self.ram[start..end].copy_from_slice(bytes);
        Ok(())
    }

    /// Nanox boot shape: no reset vector, enter long mode at
    /// entry with a stack, CPL0. The stub performs no paging.
    pub fn boot_long_mode(&mut self, entry: u64, rsp: u64) {
        self.rip = entry;
        self.regs[4] = rsp; // RSP
        self.cpl = 0;
        self.machine_mode = true;
    }

    pub fn set_apic_timer(&mut self, ticks: u32) {
        self.apic_timer = ticks;
    }

    pub fn take_uart_output(&mut self) -> Vec<u8> {
        self.uart_tx.drain(..).collect()
    }

    pub fn push_uart_input(&mut self, bytes: &[u8]) {
        self.uart_rx.extend(bytes.iter().copied());
    }

    fn fetch(&self, at: u64) -> Option<u8> {
        usize::try_from(at).ok().and_then(|i| self.ram.get(i).copied())
    }

    /// One CPU slice step. Subset only; unknown fails closed.
    pub fn step(&mut self) -> StepResult {
        if self.apic_timer > 0 {
            self.apic_timer -= 1;
            self.counters.apic_timer_ticks += 1;
        }
        let Some(op) = self.fetch(self.rip) else {
            return StepResult::Fault;
        };
        self.counters.steps += 1;
        match op {
            0x90 => {
                // NOP
                self.rip += 1;
                StepResult::Stepped
            }
            0xF4 => StepResult::Halted, // HLT
            0xCC => StepResult::Trap,   // INT3
            0xB0 => {
                // MOV AL, imm8
                let Some(imm) = self.fetch(self.rip + 1) else {
                    return StepResult::Fault;
                };
                self.regs[0] = (self.regs[0] & !0xFF) | u64::from(imm);
                self.rip += 2;
                StepResult::Stepped
            }
            0xE6 => {
                // OUT imm8, AL
                let Some(port) = self.fetch(self.rip + 1) else {
                    return StepResult::Fault;
                };
                self.port_out(u16::from(port), (self.regs[0] & 0xFF) as u8);
                self.rip += 2;
                StepResult::Stepped
            }
            0xE4 => {
                // IN AL, imm8
                let Some(port) = self.fetch(self.rip + 1) else {
                    return StepResult::Fault;
                };
                let v = self.port_in(u16::from(port));
                self.regs[0] = (self.regs[0] & !0xFF) | u64::from(v);
                self.rip += 2;
                StepResult::Stepped
            }
            other => {
                self.counters.unknown_opcodes += 1;
                StepResult::Unknown(other)
            }
        }
    }

    pub fn run(&mut self, max_steps: usize) -> RunStop {
        for _ in 0..max_steps {
            match self.step() {
                StepResult::Stepped => {}
                StepResult::Halted => return RunStop::Halted,
                StepResult::Trap => return RunStop::Trap,
                StepResult::Unknown(b) => return RunStop::Unknown(b),
                StepResult::Fault => return RunStop::Fault,
            }
        }
        RunStop::BudgetExhausted
    }

    pub fn port_out(&mut self, port: u16, val: u8) {
        match port {
            ARM_PORT_DATA => {
                self.arm_rx.push(val);
                self.try_serve_arm_frame();
            }
            UART_BASE => {
                self.uart_tx.push_back(val);
                self.counters.uart_tx_bytes += 1;
            }
            _ => {}
        }
    }

    pub fn port_in(&mut self, port: u16) -> u8 {
        match port {
            ARM_PORT_DATA => self.arm_tx.pop_front().unwrap_or(0),
            ARM_PORT_STATUS => u8::from(!self.arm_tx.is_empty()),
            UART_BASE => self.uart_rx.pop_front().unwrap_or(0),
            _ => 0,
        }
    }

    /// Submit one whole request frame on the arm channel,
    /// return the response frame. Same path guest OUT bytes
    /// take, without hand-assembling the frame in RAM.
    pub fn submit(&mut self, frame: &[u8]) -> Vec<u8> {
        for &b in frame {
            self.port_out(ARM_PORT_DATA, b);
        }
        let mut out = Vec::new();
        while self.port_in(ARM_PORT_STATUS) != 0 {
            out.push(self.port_in(ARM_PORT_DATA));
        }
        out
    }

    fn try_serve_arm_frame(&mut self) {
        // Frame: magic(4) op u32le corr u64le payload_len u32le payload
        if self.arm_rx.len() < 20 {
            return;
        }
        if &self.arm_rx[0..4] != ARM_MAGIC {
            self.arm_rx.clear();
            self.counters.arm_requests_rejected += 1;
            return;
        }
        let payload_len =
            u32::from_le_bytes(self.arm_rx[16..20].try_into().unwrap()) as usize;
        if self.arm_rx.len() < 20 + payload_len {
            return; // wait for the rest of the frame
        }
        let frame: Vec<u8> = self.arm_rx.drain(..20 + payload_len).collect();
        let op = u32::from_le_bytes(frame[4..8].try_into().unwrap());
        let corr = u64::from_le_bytes(frame[8..16].try_into().unwrap());
        let payload = &frame[20..];
        let (status, answer) = match self.dispatch(op, payload) {
            Ok(a) => {
                self.counters.arm_requests_served += 1;
                (STATUS_OK, a)
            }
            Err(_) => {
                self.counters.arm_requests_rejected += 1;
                (STATUS_REJECTED, Vec::new())
            }
        };
        // Response: magic op corr status u32le payload_len u32le payload
        let mut resp = Vec::with_capacity(24 + answer.len());
        resp.extend_from_slice(ARM_MAGIC);
        resp.extend_from_slice(&op.to_le_bytes());
        resp.extend_from_slice(&corr.to_le_bytes());
        resp.extend_from_slice(&status.to_le_bytes());
        resp.extend_from_slice(&(answer.len() as u32).to_le_bytes());
        resp.extend_from_slice(&answer);
        self.arm_tx.extend(resp);
    }

    fn dispatch(&mut self, op: u32, payload: &[u8]) -> Result<Vec<u8>, PalError> {
        match op {
            OP_ARM_OBJECT_LOOKUP => {
                let path = read_str(payload, 0)?.0;
                let (answer, _src) =
                    nk_stateful::object_lookup(&mut self.weaver, &mut self.nk, path, None)?;
                Ok(match answer {
                    ObjectAnswer::Directory => vec![1],
                    ObjectAnswer::Object(id, remainder) => {
                        let mut v = vec![2];
                        v.extend_from_slice(&id.to_le_bytes());
                        v.extend_from_slice(remainder.as_bytes());
                        v
                    }
                    ObjectAnswer::SymbolicLink(target) => {
                        let mut v = vec![3];
                        v.extend_from_slice(target.as_bytes());
                        v
                    }
                    ObjectAnswer::NotFound => vec![0],
                })
            }
            OP_ARM_HIVE_QUERY => {
                let (key, used) = read_str(payload, 0)?;
                let (value, _) = read_str(payload, used)?;
                let (answer, _src) =
                    nk_stateful::hive_query(&mut self.weaver, &mut self.nk, key, value, None)?;
                Ok(match answer {
                    Some((kind, data)) => {
                        let mut v = vec![1];
                        v.extend_from_slice(&kind.to_le_bytes());
                        v.extend_from_slice(&data);
                        v
                    }
                    None => vec![0],
                })
            }
            OP_ARM_TOKEN_SYSTEM => {
                let (answer, _src) =
                    nk_stateful::token_system(&mut self.weaver, &mut self.nk, None)?;
                let (user_sid, _owner, groups, privileges, integrity, session) = answer;
                let mut v = Vec::new();
                v.extend_from_slice(&(user_sid.len() as u32).to_le_bytes());
                v.extend_from_slice(&user_sid);
                v.extend_from_slice(&(groups as u32).to_le_bytes());
                v.extend_from_slice(&(privileges as u32).to_le_bytes());
                v.extend_from_slice(&integrity.to_le_bytes());
                v.extend_from_slice(&session.to_le_bytes());
                Ok(v)
            }
            _ => Err(PalError::InvalidArgument),
        }
    }
}

fn read_str(payload: &[u8], at: usize) -> Result<(&str, usize), PalError> {
    let len_bytes = payload
        .get(at..at + 4)
        .ok_or(PalError::InvalidArgument)?;
    let len = u32::from_le_bytes(len_bytes.try_into().unwrap()) as usize;
    let bytes = payload
        .get(at + 4..at + 4 + len)
        .ok_or(PalError::InvalidArgument)?;
    let s = std::str::from_utf8(bytes).map_err(|_| PalError::InvalidArgument)?;
    Ok((s, at + 4 + len))
}

/// Build one arm request frame (host/test helper).
pub fn arm_request(op: u32, corr: u64, payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(20 + payload.len());
    v.extend_from_slice(ARM_MAGIC);
    v.extend_from_slice(&op.to_le_bytes());
    v.extend_from_slice(&corr.to_le_bytes());
    v.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    v.extend_from_slice(payload);
    v
}

pub fn arm_str_payload(parts: &[&str]) -> Vec<u8> {
    let mut v = Vec::new();
    for p in parts {
        v.extend_from_slice(&(p.len() as u32).to_le_bytes());
        v.extend_from_slice(p.as_bytes());
    }
    v
}

/// Parse a response frame: (op, corr, status, payload).
pub fn parse_arm_response(frame: &[u8]) -> Option<(u32, u64, u32, &[u8])> {
    if frame.len() < 24 || &frame[0..4] != ARM_MAGIC {
        return None;
    }
    let op = u32::from_le_bytes(frame[4..8].try_into().ok()?);
    let corr = u64::from_le_bytes(frame[8..16].try_into().ok()?);
    let status = u32::from_le_bytes(frame[16..20].try_into().ok()?);
    let len = u32::from_le_bytes(frame[20..24].try_into().ok()?) as usize;
    let payload = frame.get(24..24 + len)?;
    Some((op, corr, status, payload))
}

#[cfg(all(test, feature = "nk-native"))]
mod tests {
    use super::*;

    fn seeded_host() -> NanoxArmHost {
        let mut h = NanoxArmHost::new(DEFAULT_RAM_BYTES);
        h.seed_arms().unwrap();
        h
    }

    #[test]
    fn object_registry_token_answered_through_arm_channel() {
        let mut h = seeded_host();

        let resp = h.submit(&arm_request(
            OP_ARM_OBJECT_LOOKUP,
            7,
            &arm_str_payload(&["\\GLOBAL??\\RustyTree0"]),
        ));
        let (op, corr, status, payload) = parse_arm_response(&resp).unwrap();
        assert_eq!((op, corr, status), (OP_ARM_OBJECT_LOOKUP, 7, STATUS_OK));
        // nk-object lookup follows \GLOBAL?? link to the
        // \Device\RustyTree0 object, id 42.
        assert_eq!(payload[0], 2);
        assert_eq!(u32::from_le_bytes(payload[1..5].try_into().unwrap()), 42);

        let resp = h.submit(&arm_request(
            OP_ARM_HIVE_QUERY,
            8,
            &arm_str_payload(&["Machine\\Software\\RustyTree", "Build"]),
        ));
        let (_, corr, status, payload) = parse_arm_response(&resp).unwrap();
        assert_eq!((corr, status), (8, STATUS_OK));
        assert_eq!(payload[0], 1);
        assert_eq!(u32::from_le_bytes(payload[1..5].try_into().unwrap()), 1);
        assert_eq!(&payload[5..], b"nanox-arm\0");

        let resp = h.submit(&arm_request(OP_ARM_TOKEN_SYSTEM, 9, &[]));
        let (_, corr, status, payload) = parse_arm_response(&resp).unwrap();
        assert_eq!((corr, status), (9, STATUS_OK));
        let sid_len = u32::from_le_bytes(payload[0..4].try_into().unwrap()) as usize;
        // SYSTEM SID S-1-5-18 wire bytes from nk-security token.
        assert_eq!(&payload[4..4 + sid_len], &[1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0]);
        let tail = &payload[4 + sid_len..];
        let integrity = u32::from_le_bytes(tail[8..12].try_into().unwrap());
        assert_eq!(integrity, 16384);

        assert_eq!(h.counters.arm_requests_served, 3);
        assert_eq!(h.counters.arm_requests_rejected, 0);
    }

    #[test]
    fn bad_magic_and_unknown_op_fail_closed() {
        let mut h = seeded_host();
        let mut bad = arm_request(OP_ARM_TOKEN_SYSTEM, 1, &[]);
        bad[0] = b'X';
        assert!(h.submit(&bad).is_empty());
        let resp = h.submit(&arm_request(0x2FFF, 2, &[]));
        let (_, _, status, payload) = parse_arm_response(&resp).unwrap();
        assert_eq!(status, STATUS_REJECTED);
        assert!(payload.is_empty());
        assert_eq!(h.counters.arm_requests_rejected, 2);
        assert_eq!(h.counters.arm_requests_served, 0);
    }

    #[test]
    fn cpu_slice_boots_long_mode_and_writes_arm_port() {
        let mut h = seeded_host();
        // MOV AL,'R' ; OUT ARM_PORT_DATA,AL ; NOP ; HLT
        let code = [0xB0, b'R', 0xE6, ARM_PORT_DATA as u8, 0x90, 0xF4];
        h.write_phys(0x1000, &code).unwrap();
        h.boot_long_mode(0x1000, 0x8000);
        assert!(h.machine_mode);
        assert_eq!(h.cpl, 0);
        assert_eq!(h.run(16), RunStop::Halted);
        assert_eq!(h.counters.steps, 4);
        // One partial frame byte sits in the arm channel;
        // nothing served, nothing on UART.
        assert_eq!(h.counters.arm_requests_served, 0);
        assert!(h.take_uart_output().is_empty());
    }

    #[test]
    fn cpu_slice_unknown_opcode_and_fault_fail_closed() {
        let mut h = NanoxArmHost::new(4096);
        h.write_phys(0, &[0x0F, 0x0B]).unwrap(); // UD2: not in slice
        h.boot_long_mode(0, 0x800);
        assert_eq!(h.run(4), RunStop::Unknown(0x0F));
        assert_eq!(h.counters.unknown_opcodes, 1);
        h.boot_long_mode(0x9999, 0x800);
        assert_eq!(h.run(4), RunStop::Fault);
    }

    #[test]
    fn uart_and_apic_timer_device_state() {
        let mut h = NanoxArmHost::new(4096);
        h.port_out(UART_BASE, b'N');
        h.port_out(UART_BASE, b'K');
        assert_eq!(h.take_uart_output(), b"NK");
        assert_eq!(h.counters.uart_tx_bytes, 2);
        h.push_uart_input(b"hi");
        assert_eq!(h.port_in(UART_BASE), b'h');
        h.set_apic_timer(2);
        h.write_phys(0, &[0x90, 0x90, 0xF4]).unwrap();
        h.boot_long_mode(0, 0x800);
        assert_eq!(h.run(8), RunStop::Halted);
        assert_eq!(h.counters.apic_timer_ticks, 2);
    }
}
