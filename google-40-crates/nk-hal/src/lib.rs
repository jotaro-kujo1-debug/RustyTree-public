#![no_std]

use core::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, Ordering};
use nk_kcore::Kirql;
use nk_ntabi::KUserSharedData;

/// Standard Windows 10 Performance Counter frequency (10 MHz = 100ns resolution).
pub const HAL_QPC_FREQUENCY_HZ: u64 = 10_000_000;
/// Standard Windows NT 64 Hz clock tick interval (15.625 ms = 156,250 * 100ns).
pub const HAL_CLOCK_INCREMENT_100NS: u64 = 156_250;
/// Windows `FILETIME` epoch (1601-01-01) to Unix epoch (1970-01-01) delta in 100ns units.
pub const WIN32_UNIX_EPOCH_DELTA_100NS: u64 = 116_444_736_000_000_000;

/// Software interrupt pending bits (`APC_LEVEL = 1`, `DISPATCH_LEVEL = 2`).
pub mod sw_int_mask {
    pub const APC_INTERRUPT: u32 = 1 << 1;
    pub const DISPATCH_INTERRUPT: u32 = 1 << 2;
}

/// Userspace Hardware Abstraction Layer (`Hal`) bridging `nkkrnl` to a Linux host process.
pub struct UserspaceHal {
    pub current_irql: AtomicU8,
    pub pending_sw_interrupts: AtomicU32,
    pub boot_monotonic_ns: AtomicU64,
    pub last_monotonic_ns: AtomicU64,
    pub qpc_frequency: u64,
}

impl UserspaceHal {
    pub const fn new() -> Self {
        Self {
            current_irql: AtomicU8::new(Kirql::PassiveLevel as u8),
            pending_sw_interrupts: AtomicU32::new(0),
            boot_monotonic_ns: AtomicU64::new(0),
            last_monotonic_ns: AtomicU64::new(0),
            qpc_frequency: HAL_QPC_FREQUENCY_HZ,
        }
    }

    /// Initializes the HAL timebase from the Linux host's initial `clock_gettime(CLOCK_MONOTONIC)`.
    pub fn initialize_clock(&self, initial_monotonic_ns: u64) {
        self.boot_monotonic_ns
            .store(initial_monotonic_ns, Ordering::Release);
        self.last_monotonic_ns
            .store(initial_monotonic_ns, Ordering::Release);
    }

    /// `KeRaiseIrql`: raises virtual IRQL and returns the previous IRQL.
    pub fn raise_irql(&self, new_irql: Kirql) -> Kirql {
        let prev = self
            .current_irql
            .swap(new_irql as u8, Ordering::AcqRel);
        match prev {
            0 => Kirql::PassiveLevel,
            1 => Kirql::ApcLevel,
            2 => Kirql::DispatchLevel,
            13 => Kirql::ClockLevel,
            14 => Kirql::IpiLevel,
            _ => Kirql::HighLevel,
        }
    }

    /// `KeLowerIrql`: lowers virtual IRQL and returns pending software interrupt mask if unmasked.
    pub fn lower_irql(&self, new_irql: Kirql) -> u32 {
        let target = new_irql as u8;
        self.current_irql.store(target, Ordering::Release);
        let pending = self.pending_sw_interrupts.load(Ordering::Acquire);
        if target < Kirql::DispatchLevel as u8 && (pending & sw_int_mask::DISPATCH_INTERRUPT) != 0 {
            return sw_int_mask::DISPATCH_INTERRUPT;
        }
        if target < Kirql::ApcLevel as u8 && (pending & sw_int_mask::APC_INTERRUPT) != 0 {
            return sw_int_mask::APC_INTERRUPT;
        }
        0
    }

    /// `HalRequestSoftwareInterrupt`: queues a deferred APC or DPC software interrupt.
    pub fn request_software_interrupt(&self, level: Kirql) {
        let bit = match level {
            Kirql::ApcLevel => sw_int_mask::APC_INTERRUPT,
            Kirql::DispatchLevel => sw_int_mask::DISPATCH_INTERRUPT,
            _ => 0,
        };
        if bit != 0 {
            self.pending_sw_interrupts.fetch_or(bit, Ordering::AcqRel);
        }
    }

    pub fn clear_software_interrupt(&self, mask: u32) {
        self.pending_sw_interrupts
            .fetch_and(!mask, Ordering::AcqRel);
    }

    /// `KeQueryPerformanceCounter`: returns `(counter_100ns, frequency_hz)`.
    pub fn query_performance_counter(&self, current_monotonic_ns: u64) -> (u64, u64) {
        let boot = self.boot_monotonic_ns.load(Ordering::Acquire);
        let elapsed_ns = current_monotonic_ns.saturating_sub(boot);
        (elapsed_ns / 100, self.qpc_frequency)
    }

    /// Called by the Linux host timer loop (`timerfd` / `nanosleep` at ~64 Hz) to update
    /// `KUSER_SHARED_DATA` (`InterruptTime`, `SystemTime`, `TickCount`) mapped at `0x7FFE0000`.
    pub fn on_host_clock_tick(
        &self,
        current_monotonic_ns: u64,
        unix_realtime_ns: u64,
        ksd: &mut KUserSharedData,
    ) -> u64 {
        self.last_monotonic_ns
            .store(current_monotonic_ns, Ordering::Release);

        let boot = self.boot_monotonic_ns.load(Ordering::Acquire);
        let interrupt_100ns = current_monotonic_ns.saturating_sub(boot) / 100;
        let tick_count = interrupt_100ns / HAL_CLOCK_INCREMENT_100NS;

        // Update InterruptTime (Windows dual-high-word atomic read protocol)
        ksd.interrupt_time.high2_time = (interrupt_100ns >> 32) as i32;
        ksd.interrupt_time.low_part = interrupt_100ns as u32;
        ksd.interrupt_time.high1_time = (interrupt_100ns >> 32) as i32;

        // Update SystemTime (Windows FILETIME 100ns since Jan 1, 1601)
        let win_system_100ns = WIN32_UNIX_EPOCH_DELTA_100NS.saturating_add(unix_realtime_ns / 100);
        ksd.system_time.high2_time = (win_system_100ns >> 32) as i32;
        ksd.system_time.low_part = win_system_100ns as u32;
        ksd.system_time.high1_time = (win_system_100ns >> 32) as i32;

        ksd.tick_count_low_deprecated = tick_count as u32;
        tick_count
    }

    /// `HalTranslateBusAddress` stub: userspace NT has no direct PCI/ISA hardware bus access.
    #[inline]
    pub const fn translate_bus_address(&self, _bus_number: u32, _bus_addr: u64) -> Option<u64> {
        None
    }

    /// `HalAllocateCommonBuffer` stub: DMA hardware buffers are unsupported in userspace.
    #[inline]
    pub const fn allocate_common_buffer(&self, _length: usize) -> Option<u64> {
        None
    }
}

