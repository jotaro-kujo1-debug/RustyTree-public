//! Fixed-width guest/host Norn relay protocol and shared-memory rings.

use std::cell::UnsafeCell;
use std::mem::{align_of, size_of};
use std::ptr;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

pub const RELAY_ABI_VERSION: u32 = 1;
pub const RELAY_MAGIC: u64 = 0x4E4F_524E_524C_4159;
pub const RELAY_RING_CAPACITY: usize = 64;
pub const RELAY_MAX_ARGS: usize = 6;

pub mod kind {
    pub const OBSERVATION: u8 = 1;
    pub const REQUEST: u8 = 2;
    pub const REPLY: u8 = 3;
    pub const OUTCOME: u8 = 4;
}

pub mod operation {
    pub const NT_CREATE_MUTANT: u32 = 0x1001;
    pub const NT_CREATE_EVENT: u32 = 0x1002;
    pub const NT_CREATE_SEMAPHORE: u32 = 0x1003;
    pub const NT_ALLOCATE_VIRTUAL_MEMORY: u32 = 0x2001;
    pub const NT_FREE_VIRTUAL_MEMORY: u32 = 0x2002;
    pub const NT_QUERY_VIRTUAL_MEMORY: u32 = 0x2003;
}

pub mod side {
    pub const HOST: u8 = 1;
    pub const GUEST: u8 = 2;
}

fn operation_schema(operation_id: u32) -> Option<(u8, u32)> {
    match operation_id {
        operation::NT_CREATE_MUTANT => Some((2, 0b000011)),
        operation::NT_CREATE_EVENT | operation::NT_CREATE_SEMAPHORE => Some((4, 0b001111)),
        operation::NT_ALLOCATE_VIRTUAL_MEMORY => Some((6, 0b111000)),
        operation::NT_FREE_VIRTUAL_MEMORY => Some((4, 0b001000)),
        operation::NT_QUERY_VIRTUAL_MEMORY => Some((6, 0b000100)),
        _ => None,
    }
}

fn operation_subsystem(operation_id: u32) -> Option<u8> {
    match operation_id {
        operation::NT_CREATE_MUTANT
        | operation::NT_CREATE_EVENT
        | operation::NT_CREATE_SEMAPHORE => Some(2),
        operation::NT_ALLOCATE_VIRTUAL_MEMORY
        | operation::NT_FREE_VIRTUAL_MEMORY
        | operation::NT_QUERY_VIRTUAL_MEMORY => Some(3),
        _ => None,
    }
}

fn semantic_arguments_are_valid(message: &RelayMessage) -> bool {
    let value = |index: usize| {
        if message.args_mask & (1 << index) != 0 {
            message.args[index]
        } else {
            0
        }
    };
    let scalar32 = |index| value(index) <= u32::MAX as u64;
    let boolean = |index| value(index) <= 1;

    match message.operation_id {
        operation::NT_CREATE_MUTANT => scalar32(0) && boolean(1),
        operation::NT_CREATE_EVENT => {
            scalar32(0) && boolean(1) && boolean(2) && boolean(3)
        }
        operation::NT_CREATE_SEMAPHORE => {
            scalar32(0) && boolean(1) && scalar32(2) && scalar32(3)
        }
        operation::NT_ALLOCATE_VIRTUAL_MEMORY => {
            value(3) <= (1u64 << 48) && scalar32(4) && scalar32(5)
        }
        operation::NT_FREE_VIRTUAL_MEMORY => scalar32(3),
        operation::NT_QUERY_VIRTUAL_MEMORY => scalar32(2),
        _ => false,
    }
}

pub fn operation_name(operation_id: u32) -> Option<&'static str> {
    match operation_id {
        operation::NT_CREATE_MUTANT => Some("NtCreateMutant"),
        operation::NT_CREATE_EVENT => Some("NtCreateEvent"),
        operation::NT_CREATE_SEMAPHORE => Some("NtCreateSemaphore"),
        operation::NT_ALLOCATE_VIRTUAL_MEMORY => Some("NtAllocateVirtualMemory"),
        operation::NT_FREE_VIRTUAL_MEMORY => Some("NtFreeVirtualMemory"),
        operation::NT_QUERY_VIRTUAL_MEMORY => Some("NtQueryVirtualMemory"),
        _ => None,
    }
}

/// A pointer-free event record that has the same layout in host and guest builds.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RelayMessage {
    pub abi_version: u32,
    pub kind: u8,
    pub source: u8,
    pub subsystem: u8,
    pub args_len: u8,
    pub sequence: u64,
    pub correlation_id: u64,
    pub caller_id: u32,
    pub operation_id: u32,
    pub args_mask: u32,
    pub nt_status: u32,
    pub args: [u64; RELAY_MAX_ARGS],
    pub result: u64,
    pub reserved: u64,
}

impl RelayMessage {
    pub fn new(
        kind: u8,
        source: u8,
        subsystem: u8,
        sequence: u64,
        correlation_id: u64,
        caller_id: u32,
        operation_id: u32,
        args: [u64; RELAY_MAX_ARGS],
        args_len: u8,
        args_mask: u32,
        nt_status: u32,
        result: u64,
    ) -> Option<Self> {
        let message = Self {
            abi_version: RELAY_ABI_VERSION,
            kind,
            source,
            subsystem,
            args_len,
            sequence,
            correlation_id,
            caller_id,
            operation_id,
            args_mask,
            nt_status,
            args,
            result,
            reserved: 0,
        };
        message.is_valid().then_some(message)
    }

    /// Validate the schema and ensure omitted arguments cannot leak pointer values.
    pub fn is_valid(&self) -> bool {
        let valid_direction = matches!(
            (self.kind, self.source),
            (kind::OBSERVATION | kind::REPLY | kind::OUTCOME, side::GUEST)
                | (kind::REQUEST, side::HOST)
        );
        let schema = operation_schema(self.operation_id);
        let valid_schema = schema.map_or(false, |(args_len, allowed_mask)| {
            self.args_len == args_len
                && self.args_mask & !allowed_mask == 0
                && operation_subsystem(self.operation_id) == Some(self.subsystem)
        });
        let valid_correlation = !matches!(self.kind, kind::REQUEST | kind::REPLY | kind::OUTCOME)
            || self.correlation_id != 0;
        let valid_len = (self.args_len as usize) <= RELAY_MAX_ARGS;
        let valid_mask = valid_len && self.args_mask & !((1u32 << self.args_len) - 1) == 0;
        let omitted_args_are_zero = self
            .args
            .iter()
            .enumerate()
            .all(|(index, value)| self.args_mask & (1 << index) != 0 || *value == 0);

        self.abi_version == RELAY_ABI_VERSION
            && valid_direction
            && valid_schema
            && valid_correlation
            && valid_mask
            && omitted_args_are_zero
            && semantic_arguments_are_valid(self)
            && self.result == 0
            && self.reserved == 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayError {
    RegionTooSmall { expected: usize, actual: usize },
    NullRegion,
    MisalignedRegion,
    IncompatibleRegion { magic: u64, version: u32 },
    AlreadyAttached,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelaySendError {
    InvalidMessage,
    Full,
}

#[repr(C, align(64))]
struct RingSlot {
    sequence: AtomicU64,
    value: UnsafeCell<RelayMessage>,
}

impl RingSlot {
    fn new(sequence: u64) -> Self {
        Self {
            sequence: AtomicU64::new(sequence),
            value: UnsafeCell::new(RelayMessage::default()),
        }
    }
}

// SAFETY: the sequence atomic grants exclusive access to `value` to one
// producer or consumer at a time.
unsafe impl Sync for RingSlot {}

/// Bounded MPMC queue suitable for placement in a coherent shared-memory mapping.
#[repr(C, align(64))]
pub struct RingBuffer<const N: usize> {
    enqueue_position: AtomicU64,
    dequeue_position: AtomicU64,
    slots: [RingSlot; N],
}

impl<const N: usize> RingBuffer<N> {
    pub fn new() -> Self {
        assert!(N > 0);
        assert!(N <= i64::MAX as usize);
        Self {
            enqueue_position: AtomicU64::new(0),
            dequeue_position: AtomicU64::new(0),
            slots: std::array::from_fn(|index| RingSlot::new(index as u64)),
        }
    }

    /// Enqueue without waiting. The original message is returned when full.
    pub fn try_push(&self, message: RelayMessage) -> Result<(), RelayMessage> {
        let mut position = self.enqueue_position.load(Ordering::Relaxed);
        loop {
            let slot = &self.slots[position as usize % N];
            let sequence = slot.sequence.load(Ordering::Acquire);
            let difference = sequence.wrapping_sub(position) as i64;
            if difference == 0 {
                if self
                    .enqueue_position
                    .compare_exchange_weak(
                        position,
                        position.wrapping_add(1),
                        Ordering::Relaxed,
                        Ordering::Relaxed,
                    )
                    .is_ok()
                {
                    // SAFETY: this producer owns the slot until publishing its sequence.
                    unsafe { *slot.value.get() = message };
                    slot.sequence
                        .store(position.wrapping_add(1), Ordering::Release);
                    return Ok(());
                }
                position = self.enqueue_position.load(Ordering::Relaxed);
            } else if difference < 0 {
                return Err(message);
            } else {
                position = self.enqueue_position.load(Ordering::Relaxed);
            }
        }
    }

    /// Dequeue without waiting. Returns `None` when empty.
    pub fn try_pop(&self) -> Option<RelayMessage> {
        let mut position = self.dequeue_position.load(Ordering::Relaxed);
        loop {
            let slot = &self.slots[position as usize % N];
            let expected = position.wrapping_add(1);
            let sequence = slot.sequence.load(Ordering::Acquire);
            let difference = sequence.wrapping_sub(expected) as i64;
            if difference == 0 {
                if self
                    .dequeue_position
                    .compare_exchange_weak(
                        position,
                        expected,
                        Ordering::Relaxed,
                        Ordering::Relaxed,
                    )
                    .is_ok()
                {
                    // SAFETY: this consumer owns the published slot until it is released.
                    let message = unsafe { *slot.value.get() };
                    slot.sequence
                        .store(position.wrapping_add(N as u64), Ordering::Release);
                    return Some(message);
                }
                position = self.dequeue_position.load(Ordering::Relaxed);
            } else if difference < 0 {
                return None;
            } else {
                position = self.dequeue_position.load(Ordering::Relaxed);
            }
        }
    }
}

impl<const N: usize> Default for RingBuffer<N> {
    fn default() -> Self {
        Self::new()
    }
}

/// Shared bidirectional relay region. The host initializes it once; both sides
/// then use one queue per direction and validate the ABI before exchanging data.
#[repr(C, align(64))]
pub struct SharedNornRelay {
    magic: AtomicU64,
    abi_version: AtomicU32,
    reserved: u32,
    pub guest_to_host: RingBuffer<RELAY_RING_CAPACITY>,
    pub host_to_guest: RingBuffer<RELAY_RING_CAPACITY>,
}

impl SharedNornRelay {
    pub fn new() -> Self {
        Self {
            magic: AtomicU64::new(RELAY_MAGIC),
            abi_version: AtomicU32::new(RELAY_ABI_VERSION),
            reserved: 0,
            guest_to_host: RingBuffer::new(),
            host_to_guest: RingBuffer::new(),
        }
    }

    fn unpublished() -> Self {
        Self {
            magic: AtomicU64::new(0),
            abi_version: AtomicU32::new(0),
            reserved: 0,
            guest_to_host: RingBuffer::new(),
            host_to_guest: RingBuffer::new(),
        }
    }

    pub fn is_compatible(&self) -> bool {
        self.magic.load(Ordering::Acquire) == RELAY_MAGIC
            && self.abi_version.load(Ordering::Acquire) == RELAY_ABI_VERSION
            && self.reserved == 0
    }

    pub fn host_endpoint(&self) -> HostRelay<'_> {
        HostRelay { relay: self }
    }

    pub fn guest_endpoint(&self) -> GuestRelay<'_> {
        GuestRelay { relay: self }
    }

    /// Initialize a fresh writable shared-memory region.
    ///
    /// # Safety
    /// `region` must point to `length` writable, suitably aligned, uninitialized
    /// memory that remains mapped for the returned reference's lifetime. No
    /// other participant may access the region until this function returns.
    pub unsafe fn initialize_at<'a>(
        region: *mut u8,
        length: usize,
    ) -> Result<&'a Self, RelayError> {
        Self::check_region(region, length)?;
        let relay = region.cast::<Self>();
        // SAFETY: upheld by the caller and checked for size and alignment above.
        unsafe { relay.write(Self::unpublished()) };
        // SAFETY: the shared region now contains a fully initialized relay.
        let relay = unsafe { &*relay };
        relay.abi_version.store(RELAY_ABI_VERSION, Ordering::Relaxed);
        relay.magic.store(RELAY_MAGIC, Ordering::Release);
        Ok(relay)
    }

    /// Attach to a region initialized by the other side.
    ///
    /// # Safety
    /// `region` must point to a fully initialized `SharedNornRelay` in a
    /// coherent shared-memory mapping that remains valid for the returned
    /// reference's lifetime. The other side must not be initializing it.
    pub unsafe fn attach_at<'a>(
        region: *mut u8,
        length: usize,
    ) -> Result<&'a Self, RelayError> {
        Self::check_region(region, length)?;
        let relay = region.cast::<Self>();
        // SAFETY: upheld by the caller and checked for size and alignment above.
        let relay = unsafe { &*relay };
        if !relay.is_compatible() {
            return Err(RelayError::IncompatibleRegion {
                magic: relay.magic.load(Ordering::Relaxed),
                version: relay.abi_version.load(Ordering::Relaxed),
            });
        }
        Ok(relay)
    }

    fn check_region(region: *mut u8, length: usize) -> Result<(), RelayError> {
        let expected = size_of::<Self>();
        if length < expected {
            return Err(RelayError::RegionTooSmall {
                expected,
                actual: length,
            });
        }
        if region.is_null() {
            return Err(RelayError::NullRegion);
        }
        if region as usize % align_of::<Self>() != 0 {
            return Err(RelayError::MisalignedRegion);
        }
        Ok(())
    }
}

pub struct HostRelay<'a> {
    relay: &'a SharedNornRelay,
}

impl HostRelay<'_> {
    pub fn send_request(&self, message: RelayMessage) -> Result<(), RelaySendError> {
        if !message.is_valid() || message.kind != kind::REQUEST || message.source != side::HOST {
            return Err(RelaySendError::InvalidMessage);
        }
        self.relay
            .host_to_guest
            .try_push(message)
            .map_err(|_| RelaySendError::Full)
    }

    pub fn try_receive_guest_event(&self) -> Option<RelayMessage> {
        for _ in 0..RELAY_RING_CAPACITY {
            let message = self.relay.guest_to_host.try_pop()?;
            if message.is_valid()
                && message.source == side::GUEST
                && matches!(message.kind, kind::OBSERVATION | kind::REPLY | kind::OUTCOME)
            {
                return Some(message);
            }
        }
        None
    }
}

pub struct GuestRelay<'a> {
    relay: &'a SharedNornRelay,
}

impl GuestRelay<'_> {
    pub fn try_receive_request(&self) -> Option<RelayMessage> {
        for _ in 0..RELAY_RING_CAPACITY {
            let message = self.relay.host_to_guest.try_pop()?;
            if message.is_valid() && message.kind == kind::REQUEST && message.source == side::HOST {
                return Some(message);
            }
        }
        None
    }

    pub fn send_event(&self, message: RelayMessage) -> Result<(), RelaySendError> {
        if !message.is_valid()
            || message.source != side::GUEST
            || !matches!(message.kind, kind::OBSERVATION | kind::REPLY | kind::OUTCOME)
        {
            return Err(RelaySendError::InvalidMessage);
        }
        self.relay
            .guest_to_host
            .try_push(message)
            .map_err(|_| RelaySendError::Full)
    }
}

impl Default for SharedNornRelay {
    fn default() -> Self {
        Self::new()
    }
}

const _: () = assert!(size_of::<RelayMessage>() == 104);

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    fn message(sequence: u64) -> RelayMessage {
        RelayMessage::new(
            kind::OBSERVATION,
            side::GUEST,
            3,
            sequence,
            sequence,
            42,
            operation::NT_ALLOCATE_VIRTUAL_MEMORY,
            [0, 0, 0, sequence, 0, 0],
            6,
            0b111000,
            0,
            0,
        )
        .unwrap()
    }

    #[test]
    fn ring_reports_full_and_reuses_slots() {
        let ring = RingBuffer::<2>::new();
        let first = message(1);
        let second = message(2);
        let third = message(3);

        assert_eq!(ring.try_push(first), Ok(()));
        assert_eq!(ring.try_push(second), Ok(()));
        assert_eq!(ring.try_push(third), Err(third));
        assert_eq!(ring.try_pop(), Some(first));
        assert_eq!(ring.try_push(third), Ok(()));
        assert_eq!(ring.try_pop(), Some(second));
        assert_eq!(ring.try_pop(), Some(third));
        assert_eq!(ring.try_pop(), None);
    }

    #[test]
    fn ring_supports_multiple_producers() {
        const PRODUCERS: u64 = 4;
        const PER_PRODUCER: u64 = 500;
        let ring = Arc::new(RingBuffer::<64>::new());
        let consumer_ring = Arc::clone(&ring);
        let consumer = thread::spawn(move || {
            let mut seen = vec![false; (PRODUCERS * PER_PRODUCER) as usize];
            let mut received = 0;
            while received < PRODUCERS * PER_PRODUCER {
                if let Some(message) = consumer_ring.try_pop() {
                    let index = message.sequence as usize;
                    assert!(index < seen.len());
                    assert!(!seen[index]);
                    seen[index] = true;
                    received += 1;
                } else {
                    thread::yield_now();
                }
            }
            assert!(seen.into_iter().all(|value| value));
        });

        let producers: Vec<_> = (0..PRODUCERS)
            .map(|producer| {
                let ring = Arc::clone(&ring);
                thread::spawn(move || {
                    for index in 0..PER_PRODUCER {
                        let sequence = producer * PER_PRODUCER + index;
                        let message = message(sequence);
                        let mut pending = message;
                        loop {
                            match ring.try_push(pending) {
                                Ok(()) => break,
                                Err(returned) => {
                                    pending = returned;
                                    thread::yield_now();
                                }
                            }
                        }
                    }
                })
            })
            .collect();

        for producer in producers {
            producer.join().unwrap();
        }
        consumer.join().unwrap();
    }

    #[test]
    fn message_rejects_unmasked_pointer_values() {
        let mut value = message(9);
        value.args[1] = 0x1234;
        assert!(!value.is_valid());
    }

    #[test]
    fn message_rejects_wrong_subsystem() {
        let mut value = message(9);
        value.subsystem = 2;
        assert!(!value.is_valid());
    }

    #[test]
    fn host_and_guest_exchange_requests_and_observations() {
        let relay = SharedNornRelay::new();
        let host = relay.host_endpoint();
        let guest = relay.guest_endpoint();
        let request = RelayMessage::new(
            kind::REQUEST,
            side::HOST,
            3,
            100,
            900,
            1,
            operation::NT_QUERY_VIRTUAL_MEMORY,
            [0, 0, 2, 0, 0, 0],
            6,
            0b000100,
            0,
            0,
        )
        .unwrap();
        let reply = RelayMessage::new(
            kind::REPLY,
            side::GUEST,
            3,
            101,
            900,
            2,
            operation::NT_QUERY_VIRTUAL_MEMORY,
            [0, 0, 2, 0, 0, 0],
            6,
            0b000100,
            0,
            0,
        )
        .unwrap();
        let observation = RelayMessage::new(
            kind::OBSERVATION,
            side::GUEST,
            3,
            102,
            0,
            2,
            operation::NT_QUERY_VIRTUAL_MEMORY,
            [0, 0, 2, 0, 0, 0],
            6,
            0b000100,
            0,
            0,
        )
        .unwrap();

        assert_eq!(host.send_request(request), Ok(()));
        assert_eq!(guest.try_receive_request(), Some(request));
        assert_eq!(guest.send_event(reply), Ok(()));
        assert_eq!(host.try_receive_guest_event(), Some(reply));
        assert_eq!(guest.send_event(observation), Ok(()));
        assert_eq!(host.try_receive_guest_event(), Some(observation));
    }

    #[test]
    fn shared_region_checks_abi_and_alignment() {
        let relay = SharedNornRelay::new();
        assert!(relay.is_compatible());
        assert_eq!(
            SharedNornRelay::check_region(ptr::null_mut(), 1),
            Err(RelayError::RegionTooSmall {
                expected: size_of::<SharedNornRelay>(),
                actual: 1,
            })
        );
    }
}