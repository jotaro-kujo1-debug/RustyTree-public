#![no_std]

use nk_ntabi::NtStatus;

pub const TRACE_RING_CAPACITY: usize = 64;
pub const MAX_TRACE_MSG_LEN: usize = 128;
pub const MAX_ETW_PROVIDERS: usize = 32;

/// Windows `DPFLTR_*` debug filter importance levels.
pub mod dbg_level {
    pub const DPFLTR_ERROR_LEVEL: u32 = 0;
    pub const DPFLTR_WARNING_LEVEL: u32 = 1;
    pub const DPFLTR_TRACE_LEVEL: u32 = 2;
    pub const DPFLTR_INFO_LEVEL: u32 = 3;
}

/// Single entry inside the `DbgPrint` / `EtwWrite` ring buffer.
#[derive(Clone, Copy)]
pub struct TraceRecord {
    pub sequence: u64,
    pub component_id: u32,
    pub level: u32,
    pub pid: u64,
    pub tid: u64,
    pub msg: [u8; MAX_TRACE_MSG_LEN],
    pub msg_len: usize,
}

impl TraceRecord {
    pub fn as_bytes(&self) -> &[u8] {
        &self.msg[..self.msg_len]
    }
}

/// Registered ETW Provider (`EtwRegister`).
#[derive(Debug, Clone, Copy)]
pub struct EtwProvider {
    pub handle_id: u32,
    pub provider_guid: u128,
    pub enabled: bool,
    pub match_any_keyword: u64,
    pub max_level: u8,
}

/// Kernel Tracing & `DbgPrint` Engine (`Etw` / `Kd`).
pub struct KernelTracer {
    ring: [Option<TraceRecord>; TRACE_RING_CAPACITY],
    head: usize,
    tail: usize,
    count: usize,
    next_seq: u64,
    providers: [Option<EtwProvider>; MAX_ETW_PROVIDERS],
    next_provider_id: u32,
    pub min_dbg_level: u32,
}

impl KernelTracer {
    pub const fn new() -> Self {
        Self {
            ring: [None; TRACE_RING_CAPACITY],
            head: 0,
            tail: 0,
            count: 0,
            next_seq: 1,
            providers: [None; MAX_ETW_PROVIDERS],
            next_provider_id: 1,
            min_dbg_level: dbg_level::DPFLTR_INFO_LEVEL,
        }
    }

    /// `DbgPrintEx` / `KdPrintEx`: pushes a trace record into the ring buffer (overwriting oldest if full).
    pub fn dbg_print(&mut self, component_id: u32, level: u32, pid: u64, tid: u64, text: &[u8]) {
        if level > self.min_dbg_level {
            return;
        }
        let mut msg = [0u8; MAX_TRACE_MSG_LEN];
        let len = text.len().min(MAX_TRACE_MSG_LEN);
        msg[..len].copy_from_slice(&text[..len]);

        let rec = TraceRecord {
            sequence: self.next_seq,
            component_id,
            level,
            pid,
            tid,
            msg,
            msg_len: len,
        };
        self.next_seq += 1;

        if self.count == TRACE_RING_CAPACITY {
            self.head = (self.head + 1) % TRACE_RING_CAPACITY;
            self.count -= 1;
        }
        self.ring[self.tail] = Some(rec);
        self.tail = (self.tail + 1) % TRACE_RING_CAPACITY;
        self.count += 1;
    }

    /// Pops the oldest trace record so the Linux host daemon can log it.
    pub fn pop_record(&mut self) -> Option<TraceRecord> {
        if self.count == 0 {
            return None;
        }
        let rec = self.ring[self.head].take();
        self.head = (self.head + 1) % TRACE_RING_CAPACITY;
        self.count -= 1;
        rec
    }

    /// `EtwRegister`: registers an ETW provider GUID and returns a registration handle ID.
    pub fn etw_register(&mut self, provider_guid: u128) -> Result<u32, NtStatus> {
        let id = self.next_provider_id;
        for slot in &mut self.providers {
            if slot.is_none() {
                *slot = Some(EtwProvider {
                    handle_id: id,
                    provider_guid,
                    enabled: true,
                    match_any_keyword: u64::MAX,
                    max_level: 5,
                });
                self.next_provider_id += 1;
                return Ok(id);
            }
        }
        Err(NtStatus::STATUS_NO_MEMORY)
    }

    /// `EtwWrite`: emits an ETW event if `provider_id` is registered and enabled.
    pub fn etw_write(
        &mut self,
        provider_id: u32,
        level: u8,
        keyword: u64,
        pid: u64,
        tid: u64,
        payload: &[u8],
    ) -> NtStatus {
        let Some(prov) = self
            .providers
            .iter()
            .flatten()
            .find(|p| p.handle_id == provider_id)
            .copied()
        else {
            return NtStatus::STATUS_INVALID_HANDLE;
        };

        if prov.enabled && level <= prov.max_level && (keyword & prov.match_any_keyword) != 0 {
            self.dbg_print(provider_id, u32::from(level), pid, tid, payload);
        }
        NtStatus::STATUS_SUCCESS
    }
}
