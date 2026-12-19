//! Hosted boundary between RustyTree's Norn Kernel and the external NK NT kernel.
//!
//! This module is deliberately transport-neutral. NK is currently a
//! `no_std`, bare-metal kernel; this adapter does NOT claim to host or boot it.
//! A future hosted transport can feed observations through `observe` and poll
//! validated control requests through `take_control_requests`.
//!
//! Observations are read-only and bounded. Control is disabled until a transport
//! explicitly negotiates capabilities and the caller enables the control lane.

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};

use nornnt::kernel::context::KernelContext;
use nornnt::kernel::event_bus::{
    Event, EventPayload, SpikeMsg, BROADCAST, PRIORITY_SPIKE,
};
use nornnt::kernel::time::{Kernel, Subsystem, SubsystemDescriptor, MASK_SPIKE};

pub const NK_REGION_ID: u16 = 0x0012;
pub const MAX_PENDING_OBSERVATIONS: usize = 1024;
pub const MAX_PENDING_CONTROLS: usize = 128;
pub const NK_SUPERVISOR_DESCRIPTOR: SubsystemDescriptor = SubsystemDescriptor {
    name: "nk-supervisor",
    min_interval: 0.1,
    event_mask: MASK_SPIKE,
    region_id: NK_REGION_ID,
};

const CAP_SCHEDULER_CONTROL: u32 = 1 << 0;
const CAP_MEMORY_CONTROL: u32 = 1 << 1;

/// Which NK subsystem emitted an observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum NkDomain {
    Executive = 1,
    Scheduler = 2,
    Memory = 3,
    ObjectManager = 4,
    IoManager = 5,
    Driver = 6,
    Hal = 7,
    Graphics = 8,
    Other = 255,
}

/// A compact, transport-independent event emitted by NK.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NkObservation {
    pub sequence: u64,
    pub timestamp_ns: u64,
    pub process_id: u32,
    pub thread_id: u32,
    pub domain: NkDomain,
    /// Stable event/syscall identifier assigned by the NK-side transport.
    pub code: u32,
    /// NTSTATUS or subsystem status. STATUS_SUCCESS is zero.
    pub status: u32,
    /// Optional scalar result/measurement; never interpreted as a pointer.
    pub value: u64,
    pub duration_ns: u64,
}

impl NkObservation {
    pub fn new(
        timestamp_ns: u64,
        process_id: u32,
        thread_id: u32,
        domain: NkDomain,
        code: u32,
        status: u32,
        value: u64,
        duration_ns: u64,
    ) -> Self {
        Self {
            sequence: 0,
            timestamp_ns,
            process_id,
            thread_id,
            domain,
            code,
            status,
            value,
            duration_ns,
        }
    }
}

/// Explicitly negotiated capabilities. No control capability is assumed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NkCapabilities(u32);

impl NkCapabilities {
    pub const NONE: Self = Self(0);

    pub fn scheduler_control() -> Self {
        Self(CAP_SCHEDULER_CONTROL)
    }

    pub fn memory_control() -> Self {
        Self(CAP_MEMORY_CONTROL)
    }

    pub fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    fn contains(self, required: u32) -> bool {
        self.0 & required == required
    }
}

/// Narrow, high-level requests. The NK transport must translate these into
/// operations actually supported by its negotiated protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NkControlRequest {
    SetSchedulingProfile(SchedulingProfile),
    SetMemoryPressure(MemoryPressure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchedulingProfile {
    Throughput,
    Balanced,
    LatencySensitive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryPressure {
    Normal,
    Reclaim,
    Critical,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NkAdapterStats {
    pub observations_received: u64,
    pub observations_forwarded: u64,
    pub observations_dropped: u64,
    pub controls_queued: u64,
    pub controls_rejected: u64,
    pub controls_dropped: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NkAdapterError {
    ControlDisabled,
    CapabilityNotNegotiated,
    ControlQueueFull,
}

struct State {
    next_sequence: u64,
    observations: VecDeque<NkObservation>,
    controls: VecDeque<NkControlRequest>,
    capabilities: NkCapabilities,
    control_enabled: bool,
    stats: NkAdapterStats,
}

impl State {
    fn new() -> Self {
        Self {
            next_sequence: 1,
            observations: VecDeque::with_capacity(MAX_PENDING_OBSERVATIONS),
            controls: VecDeque::with_capacity(MAX_PENDING_CONTROLS),
            capabilities: NkCapabilities::NONE,
            control_enabled: false,
            stats: NkAdapterStats::default(),
        }
    }
}

/// Thread-safe bridge shared by the NK transport and the Norn tick path.
pub struct NkAdapter {
    state: Mutex<State>,
}

impl NkAdapter {
    pub fn new() -> Self {
        Self { state: Mutex::new(State::new()) }
    }

    /// Ingest one NK observation. Safe to call from a transport thread.
    /// The queue is bounded; overflow drops the oldest record and accounts for it.
    pub fn observe(&self, mut observation: NkObservation) -> u64 {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        observation.sequence = state.next_sequence;
        state.next_sequence = state.next_sequence.wrapping_add(1).max(1);
        state.stats.observations_received += 1;
        if state.observations.len() == MAX_PENDING_OBSERVATIONS {
            state.observations.pop_front();
            state.stats.observations_dropped += 1;
        }
        let sequence = observation.sequence;
        state.observations.push_back(observation);
        sequence
    }

    /// Publish capabilities reported by the connected NK transport.
    /// Every renegotiation disables control until explicitly re-enabled.
    pub fn negotiate(&self, capabilities: NkCapabilities) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.capabilities = capabilities;
        state.control_enabled = false;
        state.controls.clear();
    }

    pub fn enable_control(&self, enabled: bool) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.control_enabled = enabled;
        if !enabled {
            state.controls.clear();
        }
    }

    /// Queue a bounded control request. It is not applied to NK here:
    /// the negotiated transport must explicitly take and deliver it.
    pub fn propose_control(
        &self,
        request: NkControlRequest,
    ) -> Result<(), NkAdapterError> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !state.control_enabled {
            state.stats.controls_rejected += 1;
            return Err(NkAdapterError::ControlDisabled);
        }
        let required = match request {
            NkControlRequest::SetSchedulingProfile(_) => CAP_SCHEDULER_CONTROL,
            NkControlRequest::SetMemoryPressure(_) => CAP_MEMORY_CONTROL,
        };
        if !state.capabilities.contains(required) {
            state.stats.controls_rejected += 1;
            return Err(NkAdapterError::CapabilityNotNegotiated);
        }
        if state.controls.len() == MAX_PENDING_CONTROLS {
            state.stats.controls_dropped += 1;
            return Err(NkAdapterError::ControlQueueFull);
        }
        state.controls.push_back(request);
        state.stats.controls_queued += 1;
        Ok(())
    }

    /// Called by the NK transport to retrieve requests for delivery.
    pub fn take_control_requests(&self, limit: usize) -> Vec<NkControlRequest> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let count = limit.min(state.controls.len());
        state.controls.drain(..count).collect()
    }

    /// Feed pending NK observations into the existing Norn Kernel event bus.
    /// Detail remains available in the adapter's observation queue only until
    /// forwarded; the bus receives a compact spike carrying domain/code/status.
    pub fn drain_into_kernel(&self, kernel: &mut Kernel) -> usize {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let observations: Vec<_> = state.observations.drain(..).collect();
        let count = observations.len();
        let now = kernel.time;
        for observation in observations {
            let success_weight = if observation.status == 0 { 0.1 } else { -0.1 };
            let domain_code = ((observation.domain as u32) << 24)
                | (observation.code & 0x00ff_ffff);
            let status_code = observation.status;
            kernel.post(Event::new(
                now,
                PRIORITY_SPIKE,
                NK_REGION_ID,
                BROADCAST,
                EventPayload::Spike(SpikeMsg {
                    src_neuron: domain_code,
                    dst_neuron: status_code,
                    weight: success_weight,
                    delay_ms: 0.0,
                }),
            ));
        }
        state.stats.observations_forwarded += count as u64;
        count
    }

    pub fn stats(&self) -> NkAdapterStats {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).stats
    }

    pub fn pending_observations(&self) -> usize {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).observations.len()
    }
}

impl Default for NkAdapter {
    fn default() -> Self {
        Self::new()
    }
}

/// Norn-Kernel subsystem that watches NK telemetry and may request a
/// conservative scheduler profile after repeated scheduler-domain failures.
/// The adapter's negotiated-capability gate remains the final authority:
/// with no live NK transport, this cannot change NK behavior.
pub struct NkSupervisor {
    scheduler_failure_streak: u8,
    last_scheduler_request: f64,
}

impl NkSupervisor {
    pub fn new() -> Self {
        Self {
            scheduler_failure_streak: 0,
            last_scheduler_request: -10.0,
        }
    }
}

impl Default for NkSupervisor {
    fn default() -> Self {
        Self::new()
    }
}

impl Subsystem for NkSupervisor {
    fn init(&mut self, _ctx: &mut KernelContext) {}

    fn tick(&mut self, _ctx: &mut KernelContext, _dt: f64) {}

    fn on_event(&mut self, event: &Event, ctx: &mut KernelContext) {
        if event.src != NK_REGION_ID {
            return;
        }
        let EventPayload::Spike(spike) = &event.payload else {
            return;
        };
        let domain = (spike.src_neuron >> 24) as u16;
        if domain != NkDomain::Scheduler as u16 {
            return;
        }
        if spike.weight < 0.0 {
            self.scheduler_failure_streak = self.scheduler_failure_streak.saturating_add(1);
        } else {
            self.scheduler_failure_streak = 0;
        }
        if self.scheduler_failure_streak >= 3
            && ctx.time - self.last_scheduler_request >= 10.0
        {
            // This is a proposal, not a direct kernel mutation. It succeeds
            // only after a transport advertises scheduler control and the
            // operator/host explicitly enables the control lane.
            let _ = adapter().propose_control(NkControlRequest::SetSchedulingProfile(
                SchedulingProfile::Balanced,
            ));
            self.last_scheduler_request = ctx.time;
            self.scheduler_failure_streak = 0;
        }
    }

    fn cleanup(&mut self, _ctx: &mut KernelContext) {}

    fn descriptor(&self) -> &SubsystemDescriptor {
        &NK_SUPERVISOR_DESCRIPTOR
    }
}

static ADAPTER: OnceLock<NkAdapter> = OnceLock::new();

/// Process-wide adapter used by RustyTree's Norn dispatch/tick integration.
pub fn adapter() -> &'static NkAdapter {
    ADAPTER.get_or_init(NkAdapter::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observations_are_sequenced_and_bounded() {
        let adapter = NkAdapter::new();
        let first = adapter.observe(NkObservation::new(
            10, 1, 2, NkDomain::Executive, 0x55, 0, 7, 100,
        ));
        assert_eq!(first, 1);
        for n in 0..(MAX_PENDING_OBSERVATIONS + 1) {
            adapter.observe(NkObservation::new(
                n as u64, 1, 2, NkDomain::Memory, 3, 0, 0, 1,
            ));
        }
        let stats = adapter.stats();
        assert_eq!(stats.observations_received, (MAX_PENDING_OBSERVATIONS + 2) as u64);
        assert_eq!(stats.observations_dropped, 2);
        assert_eq!(adapter.pending_observations(), MAX_PENDING_OBSERVATIONS);
    }

    #[test]
    fn controls_require_explicit_capability_and_enablement() {
        let adapter = NkAdapter::new();
        let request = NkControlRequest::SetSchedulingProfile(
            SchedulingProfile::LatencySensitive,
        );
        assert_eq!(
            adapter.propose_control(request),
            Err(NkAdapterError::ControlDisabled)
        );
        adapter.negotiate(NkCapabilities::scheduler_control());
        assert_eq!(
            adapter.propose_control(request),
            Err(NkAdapterError::ControlDisabled)
        );
        adapter.enable_control(true);
        assert_eq!(adapter.propose_control(request), Ok(()));
        assert_eq!(adapter.take_control_requests(8), vec![request]);
    }

    #[test]
    fn renegotiation_revokes_control_until_reenabled() {
        let adapter = NkAdapter::new();
        adapter.negotiate(NkCapabilities::scheduler_control());
        adapter.enable_control(true);
        adapter.negotiate(NkCapabilities::NONE);
        assert_eq!(
            adapter.propose_control(NkControlRequest::SetSchedulingProfile(
                SchedulingProfile::Balanced,
            )),
            Err(NkAdapterError::ControlDisabled)
        );
    }
}



// ---------------------------------------------------------------------------
// Logical-channel transport
//
// The adapter speaks in channels and framed messages. A transport only moves
// opaque frames; it does not know about NT, Norns, process placement, or NK.
// This lets the exact same session run over an in-process pair, Unix socket,
// shared memory, a VM channel, or a remote byte stream.

use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TryRecvError, TrySendError};

pub const NK_WIRE_MAGIC: [u8; 4] = *b"NKVC";
pub const NK_WIRE_VERSION: u16 = 1;
pub const NK_MAX_FRAME: usize = 1024 * 1024;
const NK_WIRE_HEADER: usize = 24;
const MSG_OBSERVATION: u16 = 1;
const MSG_CONTROL: u16 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum ChannelId {
    Session = 0,
    Telemetry = 1,
    Control = 2,
    Memory = 3,
    Io = 4,
    Graphics = 5,
}

impl ChannelId {
    fn from_raw(value: u16) -> Option<Self> {
        Some(match value {
            0 => Self::Session,
            1 => Self::Telemetry,
            2 => Self::Control,
            3 => Self::Memory,
            4 => Self::Io,
            5 => Self::Graphics,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelOffer {
    pub id: ChannelId,
    pub version: u16,
    pub max_frame: u32,
    pub flags: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelFrame {
    pub channel: ChannelId,
    pub message_type: u16,
    pub sequence: u64,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireError {
    TooShort,
    BadMagic,
    UnsupportedVersion,
    UnknownChannel,
    Oversized,
    LengthMismatch,
    MalformedPayload,
    ChannelNotNegotiated,
    TransportClosed,
    Backpressure,
    PendingQueueFull,
}

impl ChannelFrame {
    pub fn encode(&self) -> Result<Vec<u8>, WireError> {
        if self.payload.len() > NK_MAX_FRAME { return Err(WireError::Oversized); }
        let mut out = Vec::with_capacity(NK_WIRE_HEADER + self.payload.len());
        out.extend_from_slice(&NK_WIRE_MAGIC);
        out.extend_from_slice(&NK_WIRE_VERSION.to_le_bytes());
        out.extend_from_slice(&(self.channel as u16).to_le_bytes());
        out.extend_from_slice(&self.message_type.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&self.sequence.to_le_bytes());
        out.extend_from_slice(&(self.payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&self.payload);
        Ok(out)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, WireError> {
        if bytes.len() < NK_WIRE_HEADER { return Err(WireError::TooShort); }
        if bytes[0..4] != NK_WIRE_MAGIC { return Err(WireError::BadMagic); }
        let u16_at = |i: usize| u16::from_le_bytes([bytes[i], bytes[i + 1]]);
        let u32_at = |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
        let u64_at = |i: usize| u64::from_le_bytes([
            bytes[i], bytes[i+1], bytes[i+2], bytes[i+3],
            bytes[i+4], bytes[i+5], bytes[i+6], bytes[i+7],
        ]);
        if u16_at(4) != NK_WIRE_VERSION { return Err(WireError::UnsupportedVersion); }
        let channel = ChannelId::from_raw(u16_at(6)).ok_or(WireError::UnknownChannel)?;
        let len = u32_at(20) as usize;
        if len > NK_MAX_FRAME { return Err(WireError::Oversized); }
        if bytes.len() != NK_WIRE_HEADER + len { return Err(WireError::LengthMismatch); }
        Ok(Self {
            channel,
            message_type: u16_at(8),
            sequence: u64_at(12),
            payload: bytes[NK_WIRE_HEADER..].to_vec(),
        })
    }
}

/// Transport contract: move one complete frame. Framing, channel identity,
/// negotiation and message meaning stay above this boundary.
pub trait ChannelTransport: Send + Sync {
    fn send_frame(&self, frame: &[u8]) -> Result<(), WireError>;
    fn try_receive_frame(&self) -> Result<Option<Vec<u8>>, WireError>;
}

/// Bounded reference transport. Production transports implement the same
/// contract without changing the channel/session or application-facing API.
pub struct LocalTransport {
    tx: SyncSender<Vec<u8>>,
    rx: Mutex<Receiver<Vec<u8>>>,
}

impl LocalTransport {
    pub fn pair(capacity: usize) -> (Self, Self) {
        let (a_tx, a_rx) = sync_channel(capacity.max(1));
        let (b_tx, b_rx) = sync_channel(capacity.max(1));
        (
            Self { tx: a_tx, rx: Mutex::new(b_rx) },
            Self { tx: b_tx, rx: Mutex::new(a_rx) },
        )
    }
}

impl ChannelTransport for LocalTransport {
    fn send_frame(&self, frame: &[u8]) -> Result<(), WireError> {
        if frame.len() > NK_MAX_FRAME + NK_WIRE_HEADER { return Err(WireError::Oversized); }
        self.tx.try_send(frame.to_vec()).map_err(|e| match e {
            TrySendError::Full(_) => WireError::Backpressure,
            TrySendError::Disconnected(_) => WireError::TransportClosed,
        })
    }

    fn try_receive_frame(&self) -> Result<Option<Vec<u8>>, WireError> {
        let rx = self.rx.lock().unwrap_or_else(|e| e.into_inner());
        match rx.try_recv() {
            Ok(frame) => Ok(Some(frame)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(WireError::TransportClosed),
        }
    }
}


/// Unix-domain datagram backend. Each datagram carries exactly one encoded
/// frame, preserving message boundaries without exposing socket details to
/// callers. The backend is nonblocking and bounded by the platform datagram
/// limit; large bulk transfers should use a future stream/shared-memory lane.
#[cfg(unix)]
pub struct UnixDatagramTransport {
    socket: std::os::unix::net::UnixDatagram,
}

#[cfg(unix)]
impl UnixDatagramTransport {
    pub const MAX_FRAME_BYTES: usize = 60 * 1024;

    pub fn bind(path: impl AsRef<std::path::Path>) -> Result<Self, WireError> {
        let socket = std::os::unix::net::UnixDatagram::bind(path)
            .map_err(|_| WireError::TransportClosed)?;
        socket.set_nonblocking(true).map_err(|_| WireError::TransportClosed)?;
        Ok(Self { socket })
    }

    pub fn connect(&self, peer_path: impl AsRef<std::path::Path>) -> Result<(), WireError> {
        self.socket.connect(peer_path).map_err(|_| WireError::TransportClosed)
    }

    pub fn pair() -> Result<(Self, Self), WireError> {
        let (left, right) = std::os::unix::net::UnixDatagram::pair()
            .map_err(|_| WireError::TransportClosed)?;
        left.set_nonblocking(true).map_err(|_| WireError::TransportClosed)?;
        right.set_nonblocking(true).map_err(|_| WireError::TransportClosed)?;
        Ok((Self { socket: left }, Self { socket: right }))
    }
}

#[cfg(unix)]
impl ChannelTransport for UnixDatagramTransport {
    fn send_frame(&self, frame: &[u8]) -> Result<(), WireError> {
        if frame.len() > Self::MAX_FRAME_BYTES { return Err(WireError::Oversized); }
        match self.socket.send(frame) {
            Ok(n) if n == frame.len() => Ok(()),
            Ok(_) => Err(WireError::TransportClosed),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Err(WireError::Backpressure),
            Err(_) => Err(WireError::TransportClosed),
        }
    }

    fn try_receive_frame(&self) -> Result<Option<Vec<u8>>, WireError> {
        let mut bytes = vec![0u8; Self::MAX_FRAME_BYTES];
        match self.socket.recv(&mut bytes) {
            Ok(n) => {
                bytes.truncate(n);
                Ok(Some(bytes))
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(None),
            Err(_) => Err(WireError::TransportClosed),
        }
    }
}

/// Byte-stream transport for QEMU's bidirectional secondary UART socket.
///
/// NK's existing x86_64 boot harness exposes COM2 as a Unix stream socket
/// (`ser2.sock`). Unlike Unix datagrams, UART reads may split or coalesce
/// frames, so this transport buffers bytes and extracts NKVC frames using the
/// fixed 24-byte wire header. It is a host-side transport only: NK must still
/// implement the matching framed endpoint before live telemetry/control exists.
#[cfg(unix)]
struct UnixStreamState {
    stream: std::os::unix::net::UnixStream,
    receive: Vec<u8>,
}

#[cfg(unix)]
pub struct UnixStreamTransport {
    state: Mutex<UnixStreamState>,
}

#[cfg(unix)]
impl UnixStreamTransport {
    pub const MAX_FRAME_BYTES: usize = NK_WIRE_HEADER + NK_MAX_FRAME;

    /// Connect to the QEMU chardev socket created by NK's `serial2 = true`
    /// boot scenario.
    pub fn connect(path: impl AsRef<std::path::Path>) -> Result<Self, WireError> {
        let stream = std::os::unix::net::UnixStream::connect(path)
            .map_err(|_| WireError::TransportClosed)?;
        Self::from_stream(stream)
    }

    /// Wrap an already-connected stream. Primarily useful for in-process tests.
    pub fn from_stream(stream: std::os::unix::net::UnixStream) -> Result<Self, WireError> {
        stream.set_read_timeout(Some(std::time::Duration::from_millis(1)))
            .map_err(|_| WireError::TransportClosed)?;
        stream.set_write_timeout(Some(std::time::Duration::from_secs(2)))
            .map_err(|_| WireError::TransportClosed)?;
        Ok(Self {
            state: Mutex::new(UnixStreamState { stream, receive: Vec::new() }),
        })
    }

    /// Send an unframed byte sequence on the UART. This is for the existing
    /// NK COM2 self-test handshake only; do not mix raw UART mode with NKVC
    /// framed mode on the same connection.
    pub fn send_bytes(&self, bytes: &[u8]) -> Result<(), WireError> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        use std::io::Write;
        state.stream.write_all(bytes).map_err(|e| {
            if e.kind() == std::io::ErrorKind::WouldBlock
                || e.kind() == std::io::ErrorKind::TimedOut
            {
                WireError::Backpressure
            } else {
                WireError::TransportClosed
            }
        })
    }

    /// Read one raw UART chunk. This is deliberately separate from
    /// try_receive_frame: raw self-test bytes are not NKVC frames.
    pub fn try_receive_bytes(&self, max_bytes: usize) -> Result<Option<Vec<u8>>, WireError> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut chunk = vec![0u8; max_bytes.max(1).min(64 * 1024)];
        use std::io::Read;
        match state.stream.read(&mut chunk) {
            Ok(0) => Err(WireError::TransportClosed),
            Ok(n) => {
                chunk.truncate(n);
                Ok(Some(chunk))
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock
                || e.kind() == std::io::ErrorKind::TimedOut => Ok(None),
            Err(_) => Err(WireError::TransportClosed),
        }
    }

    fn complete_frame(receive: &mut Vec<u8>) -> Result<Option<Vec<u8>>, WireError> {
        if receive.len() < NK_WIRE_HEADER {
            return Ok(None);
        }
        if receive.get(..4) != Some(&NK_WIRE_MAGIC) {
            return Err(WireError::BadMagic);
        }
        let payload_len = u32::from_le_bytes(
            receive[20..24].try_into().map_err(|_| WireError::TooShort)?
        ) as usize;
        if payload_len > NK_MAX_FRAME {
            return Err(WireError::Oversized);
        }
        let frame_len = NK_WIRE_HEADER + payload_len;
        if receive.len() < frame_len {
            return Ok(None);
        }
        let remainder = receive.split_off(frame_len);
        let frame = std::mem::replace(receive, remainder);
        Ok(Some(frame))
    }
}

#[cfg(unix)]
impl ChannelTransport for UnixStreamTransport {
    fn send_frame(&self, frame: &[u8]) -> Result<(), WireError> {
        if frame.len() > Self::MAX_FRAME_BYTES {
            return Err(WireError::Oversized);
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        use std::io::Write;
        state.stream.write_all(frame).map_err(|e| {
            if e.kind() == std::io::ErrorKind::WouldBlock
                || e.kind() == std::io::ErrorKind::TimedOut
            {
                WireError::Backpressure
            } else {
                WireError::TransportClosed
            }
        })
    }

    fn try_receive_frame(&self) -> Result<Option<Vec<u8>>, WireError> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(frame) = Self::complete_frame(&mut state.receive)? {
            return Ok(Some(frame));
        }
        let mut chunk = [0u8; 4096];
        loop {
            use std::io::Read;
            match state.stream.read(&mut chunk) {
                Ok(0) => return Err(WireError::TransportClosed),
                Ok(n) => {
                    state.receive.extend_from_slice(&chunk[..n]);
                    if state.receive.len() > Self::MAX_FRAME_BYTES * 2 {
                        return Err(WireError::Oversized);
                    }
                    if let Some(frame) = Self::complete_frame(&mut state.receive)? {
                        return Ok(Some(frame));
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut => return Ok(None),
                Err(_) => return Err(WireError::TransportClosed),
            }
        }
    }
}

/// A negotiated channel session. Peer location is intentionally not part of
/// this type: the application uses the same send/receive API for every backend.
pub struct NkChannelSession {
    transport: Box<dyn ChannelTransport>,
    offered: Vec<ChannelOffer>,
    negotiated: Vec<ChannelOffer>,
    next_sequence: u64,
    pending_frames: VecDeque<ChannelFrame>,
}

impl NkChannelSession {
    pub fn new(transport: Box<dyn ChannelTransport>, offered: Vec<ChannelOffer>) -> Self {
        Self { transport, offered, negotiated: Vec::new(), next_sequence: 1, pending_frames: VecDeque::new() }
    }

    pub fn negotiate(&mut self, peer: &[ChannelOffer]) -> Vec<ChannelOffer> {
        self.negotiated.clear();
        for local in &self.offered {
            if let Some(remote) = peer.iter().find(|p| p.id == local.id && p.version == local.version) {
                self.negotiated.push(ChannelOffer {
                    id: local.id,
                    version: local.version,
                    max_frame: local.max_frame.min(remote.max_frame),
                    flags: local.flags & remote.flags,
                });
            }
        }
        self.negotiated.clone()
    }

    pub fn negotiated_channels(&self) -> &[ChannelOffer] { &self.negotiated }

    pub fn send(&mut self, channel: ChannelId, message_type: u16, payload: &[u8]) -> Result<(), WireError> {
        let offer = self.negotiated.iter().find(|o| o.id == channel)
            .ok_or(WireError::ChannelNotNegotiated)?;
        if payload.len() > offer.max_frame as usize { return Err(WireError::Oversized); }
        let frame = ChannelFrame {
            channel, message_type, sequence: self.next_sequence, payload: payload.to_vec(),
        };
        self.next_sequence = self.next_sequence.wrapping_add(1).max(1);
        self.transport.send_frame(&frame.encode()?)
    }

    pub fn try_receive(&mut self) -> Result<Option<ChannelFrame>, WireError> {
        if let Some(frame) = self.pending_frames.pop_front() { return Ok(Some(frame)); }
        self.read_validated_frame()
    }

    fn read_validated_frame(&self) -> Result<Option<ChannelFrame>, WireError> {
        let Some(bytes) = self.transport.try_receive_frame()? else { return Ok(None); };
        let frame = ChannelFrame::decode(&bytes)?;
        let offer = self.negotiated.iter().find(|o| o.id == frame.channel)
            .ok_or(WireError::ChannelNotNegotiated)?;
        if frame.payload.len() > offer.max_frame as usize { return Err(WireError::Oversized); }
        Ok(Some(frame))
    }

    fn try_receive_matching(
        &mut self,
        channel: ChannelId,
        message_type: u16,
    ) -> Result<Option<ChannelFrame>, WireError> {
        if let Some(index) = self.pending_frames.iter()
            .position(|f| f.channel == channel && f.message_type == message_type) {
            return Ok(self.pending_frames.remove(index));
        }
        loop {
            let Some(frame) = self.read_validated_frame()? else { return Ok(None); };
            if frame.channel == channel && frame.message_type == message_type {
                return Ok(Some(frame));
            }
            if self.pending_frames.len() >= 256 { return Err(WireError::PendingQueueFull); }
            self.pending_frames.push_back(frame);
        }
    }

    /// Serialize an NK observation onto the telemetry channel.
    pub fn send_observation(&mut self, observation: &NkObservation) -> Result<(), WireError> {
        let mut p = Vec::with_capacity(42);
        p.extend_from_slice(&observation.timestamp_ns.to_le_bytes());
        p.extend_from_slice(&observation.process_id.to_le_bytes());
        p.extend_from_slice(&observation.thread_id.to_le_bytes());
        p.extend_from_slice(&(observation.domain as u16).to_le_bytes());
        p.extend_from_slice(&observation.code.to_le_bytes());
        p.extend_from_slice(&observation.status.to_le_bytes());
        p.extend_from_slice(&observation.value.to_le_bytes());
        p.extend_from_slice(&observation.duration_ns.to_le_bytes());
        self.send(ChannelId::Telemetry, MSG_OBSERVATION, &p)
    }

    /// Receive telemetry and feed it into the existing bounded Norn adapter.
    pub fn receive_observations(&mut self, adapter: &NkAdapter, limit: usize) -> Result<usize, WireError> {
        let mut received = 0;
        while received < limit {
            let Some(frame) = self.try_receive_matching(ChannelId::Telemetry, MSG_OBSERVATION)? else { break; };
            let o = decode_nk_observation(&frame.payload)?;
            adapter.observe(o);
            received += 1;
        }
        Ok(received)
    }

    pub fn send_control(&mut self, request: NkControlRequest) -> Result<(), WireError> {
        let p = match request {
            NkControlRequest::SetSchedulingProfile(profile) => vec![1, match profile {
                SchedulingProfile::Throughput => 0,
                SchedulingProfile::Balanced => 1,
                SchedulingProfile::LatencySensitive => 2,
            }],
            NkControlRequest::SetMemoryPressure(level) => vec![2, match level {
                MemoryPressure::Normal => 0,
                MemoryPressure::Reclaim => 1,
                MemoryPressure::Critical => 2,
            }],
        };
        self.send(ChannelId::Control, MSG_CONTROL, &p)
    }

    /// NK-side receive path. The caller still decides whether/how to apply it.
    pub fn try_receive_control(&mut self) -> Result<Option<NkControlRequest>, WireError> {
        let Some(frame) = self.try_receive_matching(ChannelId::Control, MSG_CONTROL)? else {
            return Ok(None);
        };
        decode_nk_control(&frame.payload).map(Some)
    }

    /// Deliver queued Norn control proposals through the negotiated control
    /// channel. The peer still validates and applies each request on its side.
    pub fn pump_controls(&mut self, adapter: &NkAdapter, limit: usize) -> Result<usize, WireError> {
        let mut sent = 0;
        while sent < limit {
            let request = {
                let mut state = adapter.state.lock().unwrap_or_else(|e| e.into_inner());
                state.controls.pop_front()
            };
            let Some(request) = request else { break; };
            if let Err(error) = self.send_control(request) {
                let mut state = adapter.state.lock().unwrap_or_else(|e| e.into_inner());
                state.controls.push_front(request);
                return Err(error);
            }
            sent += 1;
        }
        Ok(sent)
    }
}

fn decode_nk_observation(b: &[u8]) -> Result<NkObservation, WireError> {
    if b.len() != 42 { return Err(WireError::MalformedPayload); }
    let timestamp_ns = u64::from_le_bytes(b[0..8].try_into().map_err(|_| WireError::MalformedPayload)?);
    let process_id = u32::from_le_bytes(b[8..12].try_into().map_err(|_| WireError::MalformedPayload)?);
    let thread_id = u32::from_le_bytes(b[12..16].try_into().map_err(|_| WireError::MalformedPayload)?);
    let domain = match u16::from_le_bytes([b[16], b[17]]) {
        1 => NkDomain::Executive, 2 => NkDomain::Scheduler, 3 => NkDomain::Memory,
        4 => NkDomain::ObjectManager, 5 => NkDomain::IoManager, 6 => NkDomain::Driver,
        7 => NkDomain::Hal, 8 => NkDomain::Graphics, 255 => NkDomain::Other,
        _ => return Err(WireError::MalformedPayload),
    };
    let code = u32::from_le_bytes(b[18..22].try_into().map_err(|_| WireError::MalformedPayload)?);
    let status = u32::from_le_bytes(b[22..26].try_into().map_err(|_| WireError::MalformedPayload)?);
    let value = u64::from_le_bytes(b[26..34].try_into().map_err(|_| WireError::MalformedPayload)?);
    let duration_ns = u64::from_le_bytes(b[34..42].try_into().map_err(|_| WireError::MalformedPayload)?);
    Ok(NkObservation::new(timestamp_ns, process_id, thread_id, domain, code, status, value, duration_ns))
}

fn decode_nk_control(b: &[u8]) -> Result<NkControlRequest, WireError> {
    if b.len() != 2 { return Err(WireError::MalformedPayload); }
    match (b[0], b[1]) {
        (1, 0) => Ok(NkControlRequest::SetSchedulingProfile(SchedulingProfile::Throughput)),
        (1, 1) => Ok(NkControlRequest::SetSchedulingProfile(SchedulingProfile::Balanced)),
        (1, 2) => Ok(NkControlRequest::SetSchedulingProfile(SchedulingProfile::LatencySensitive)),
        (2, 0) => Ok(NkControlRequest::SetMemoryPressure(MemoryPressure::Normal)),
        (2, 1) => Ok(NkControlRequest::SetMemoryPressure(MemoryPressure::Reclaim)),
        (2, 2) => Ok(NkControlRequest::SetMemoryPressure(MemoryPressure::Critical)),
        _ => Err(WireError::MalformedPayload),
    }
}

#[cfg(test)]
mod channel_transport_tests {
    use super::*;

    fn offers() -> Vec<ChannelOffer> {
        vec![
            ChannelOffer { id: ChannelId::Telemetry, version: 1, max_frame: 4096, flags: 0 },
            ChannelOffer { id: ChannelId::Control, version: 1, max_frame: 4096, flags: 0 },
        ]
    }

    #[cfg(unix)]
    #[test]
    fn unix_stream_transport_reassembles_split_uart_frames() {
        use std::io::Write;
        use std::os::unix::net::UnixStream;

        let (host, mut guest) = UnixStream::pair().unwrap();
        let transport = UnixStreamTransport::from_stream(host).unwrap();
        let frame = ChannelFrame {
            channel: ChannelId::Telemetry,
            message_type: MSG_OBSERVATION,
            sequence: 7,
            payload: vec![0x5a; 128],
        }.encode().unwrap();

        guest.write_all(&frame[..9]).unwrap();
        assert_eq!(transport.try_receive_frame().unwrap(), None);
        guest.write_all(&frame[9..]).unwrap();
        let received = loop {
            if let Some(bytes) = transport.try_receive_frame().unwrap() {
                break bytes;
            }
        };
        assert_eq!(received, frame);
    }

    #[cfg(unix)]
    #[test]
    fn unix_stream_transport_preserves_coalesced_frames() {
        use std::io::Write;
        use std::os::unix::net::UnixStream;

        let (host, mut guest) = UnixStream::pair().unwrap();
        let transport = UnixStreamTransport::from_stream(host).unwrap();
        let make = |sequence| ChannelFrame {
            channel: ChannelId::Telemetry,
            message_type: MSG_OBSERVATION,
            sequence,
            payload: vec![sequence as u8],
        }.encode().unwrap();
        let first = make(1);
        let second = make(2);
        guest.write_all(&[first.clone(), second.clone()].concat()).unwrap();
        let a = loop {
            if let Some(bytes) = transport.try_receive_frame().unwrap() { break bytes; }
        };
        let b = loop {
            if let Some(bytes) = transport.try_receive_frame().unwrap() { break bytes; }
        };
        assert_eq!(a, first);
        assert_eq!(b, second);
    }

    #[test]
    fn framed_messages_round_trip() {
        let frame = ChannelFrame {
            channel: ChannelId::Telemetry, message_type: 77, sequence: 9, payload: vec![1, 2, 3],
        };
        assert_eq!(ChannelFrame::decode(&frame.encode().unwrap()).unwrap(), frame);
    }

    #[test]
    fn location_independent_telemetry_uses_same_session_api() {
        let (a, b) = LocalTransport::pair(8);
        let mut sender = NkChannelSession::new(Box::new(a), offers());
        let receiver = NkChannelSession::new(Box::new(b), offers());
        sender.negotiate(&offers());
        let mut receiver = receiver;
        receiver.negotiate(&offers());
        let observation = NkObservation::new(123, 4, 5, NkDomain::Scheduler, 0x42, 0, 99, 7);
        sender.send_observation(&observation).unwrap();
        let adapter = NkAdapter::new();
        assert_eq!(receiver.receive_observations(&adapter, 8).unwrap(), 1);
        assert_eq!(adapter.pending_observations(), 1);
        assert_eq!(adapter.stats().observations_received, 1);
    }

    #[test]
    fn control_channel_round_trips_without_exposing_transport_to_caller() {
        let (a, b) = LocalTransport::pair(8);
        let mut sender = NkChannelSession::new(Box::new(a), offers());
        let mut receiver = NkChannelSession::new(Box::new(b), offers());
        sender.negotiate(&offers());
        receiver.negotiate(&offers());
        let request = NkControlRequest::SetSchedulingProfile(SchedulingProfile::Balanced);
        sender.send_control(request).unwrap();
        assert_eq!(receiver.try_receive_control().unwrap(), Some(request));
    }

 
    #[test]
    fn channel_receivers_demultiplex_without_losing_other_channels() {
        let (a, b) = LocalTransport::pair(8);
        let mut sender = NkChannelSession::new(Box::new(a), offers());
        let mut receiver = NkChannelSession::new(Box::new(b), offers());
        sender.negotiate(&offers());
        receiver.negotiate(&offers());
        let request = NkControlRequest::SetSchedulingProfile(SchedulingProfile::Balanced);
        sender.send_control(request).unwrap();
        sender.send_observation(&NkObservation::new(
            1, 2, 3, NkDomain::Scheduler, 4, 0, 5, 6,
        )).unwrap();
        let adapter = NkAdapter::new();
        assert_eq!(receiver.receive_observations(&adapter, 1).unwrap(), 1);
        assert_eq!(receiver.try_receive_control().unwrap(), Some(request));
    }

    #[cfg(unix)]
    #[test]
    fn unix_datagram_backend_uses_the_same_session_contract() {
        let (a, b) = UnixDatagramTransport::pair().unwrap();
        let mut sender = NkChannelSession::new(Box::new(a), offers());
        let mut receiver = NkChannelSession::new(Box::new(b), offers());
        sender.negotiate(&offers());
        receiver.negotiate(&offers());
        let observation = NkObservation::new(123, 4, 5, NkDomain::Memory, 7, 0, 8, 9);
        sender.send_observation(&observation).unwrap();
        let adapter = NkAdapter::new();
        assert_eq!(receiver.receive_observations(&adapter, 1).unwrap(), 1);
        assert_eq!(adapter.pending_observations(), 1);
    }

    #[test]
    fn unnegotiated_channel_is_rejected() {
        let (a, _b) = LocalTransport::pair(1);
        let mut session = NkChannelSession::new(Box::new(a), offers());
        assert_eq!(session.send(ChannelId::Graphics, 1, &[]), Err(WireError::ChannelNotNegotiated));
    }
}
