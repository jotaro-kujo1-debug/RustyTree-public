#![no_std]

use core::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, Ordering};
use nk_ntabi::NtStatus;

/// Windows `SYSTEM_POWER_STATE` (`S0` working through `S5` shutdown).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemPowerState {
    Unspecified = 0,
    WorkingS0 = 1,
    Sleeping1S1 = 2,
    Sleeping2S2 = 3,
    Sleeping3S3 = 4,
    HibernateS4 = 5,
    ShutdownS5 = 6,
}

/// Windows `DEVICE_POWER_STATE` (`D0..=D3`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DevicePowerState {
    Unspecified = 0,
    D0 = 1,
    D1 = 2,
    D2 = 3,
    D3 = 4,
}

/// `SetThreadExecutionState` flags (`ES_*`).
pub mod exec_state {
    pub const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
    pub const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;
    pub const ES_USER_PRESENT: u32 = 0x0000_0004;
    pub const ES_AWAYMODE_REQUIRED: u32 = 0x0000_0040;
    pub const ES_CONTINUOUS: u32 = 0x8000_0000;
}

/// Host power transition requested by `NtShutdownSystem` / `NtInitiatePowerAction`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostPowerAction {
    None,
    IdleYield,
    SuspendContainer,
    ExitWineserver { reboot: bool },
}

/// Windows NT Power Manager (`Po`).
pub struct PowerManager {
    system_state: AtomicU8,
    system_inhibit_count: AtomicU32,
    display_inhibit_count: AtomicU32,
    idle_ticks: AtomicU64,
}

impl PowerManager {
    pub const fn new() -> Self {
        Self {
            system_state: AtomicU8::new(SystemPowerState::WorkingS0 as u8),
            system_inhibit_count: AtomicU32::new(0),
            display_inhibit_count: AtomicU32::new(0),
            idle_ticks: AtomicU64::new(0),
        }
    }

    #[inline]
    pub fn current_system_state(&self) -> SystemPowerState {
        match self.system_state.load(Ordering::Acquire) {
            1 => SystemPowerState::WorkingS0,
            2 => SystemPowerState::Sleeping1S1,
            3 => SystemPowerState::Sleeping2S2,
            4 => SystemPowerState::Sleeping3S3,
            5 => SystemPowerState::HibernateS4,
            6 => SystemPowerState::ShutdownS5,
            _ => SystemPowerState::Unspecified,
        }
    }

    /// `PoSetSystemState` / `NtSetThreadExecutionState`.
    pub fn set_execution_state(&self, flags: u32) -> u32 {
        if (flags & exec_state::ES_SYSTEM_REQUIRED) != 0 {
            self.system_inhibit_count.fetch_add(1, Ordering::AcqRel);
        }
        if (flags & exec_state::ES_DISPLAY_REQUIRED) != 0 {
            self.display_inhibit_count.fetch_add(1, Ordering::AcqRel);
        }
        flags
    }

    /// `NtInitiatePowerAction`: transitions system power state and emits a `HostPowerAction`.
    pub fn initiate_power_action(
        &self,
        target: SystemPowerState,
        reboot: bool,
    ) -> Result<HostPowerAction, NtStatus> {
        match target {
            SystemPowerState::WorkingS0 => {
                self.system_state
                    .store(SystemPowerState::WorkingS0 as u8, Ordering::Release);
                Ok(HostPowerAction::None)
            }
            SystemPowerState::Sleeping1S1
            | SystemPowerState::Sleeping2S2
            | SystemPowerState::Sleeping3S3
            | SystemPowerState::HibernateS4 => {
                if self.system_inhibit_count.load(Ordering::Acquire) > 0 {
                    return Err(NtStatus::STATUS_ACCESS_DENIED);
                }
                self.system_state.store(target as u8, Ordering::Release);
                Ok(HostPowerAction::SuspendContainer)
            }
            SystemPowerState::ShutdownS5 => {
                self.system_state
                    .store(SystemPowerState::ShutdownS5 as u8, Ordering::Release);
                Ok(HostPowerAction::ExitWineserver { reboot })
            }
            SystemPowerState::Unspecified => Err(NtStatus::STATUS_INVALID_PARAMETER),
        }
    }

    /// `PoProcessorIdle`: records idle ticks and notifies host to park worker thread (`futex`/`sched_yield`).
    pub fn record_processor_idle(&self) -> HostPowerAction {
        self.idle_ticks.fetch_add(1, Ordering::AcqRel);
        HostPowerAction::IdleYield
    }

    #[inline]
    pub fn is_display_awake_required(&self) -> bool {
        self.display_inhibit_count.load(Ordering::Acquire) > 0
    }
}
