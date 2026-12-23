use std::sync::Arc;
use anyhow::{anyhow, Result};
use nk_alpc::AlpcManager;
use nk_hal::UserspaceHal;
use nk_io::IoManager;
use nk_ntabi::{KUserSharedData, KUSER_SHARED_DATA_USER_VA};
use nk_object::ObjectManager;
use nk_process::ProcessManager;
use nk_registry::RegistryManager;
use nk_tracing::KernelTracer;
use nkkrnl::NkKernel;
use nkwin::Win32Subsystem;
use parking_lot::Mutex;

/// Unified userspace NT Executive / `wineserver` state shared across `tokio` tasks.
pub struct WineserverState {
    pub kernel: NkKernel,
    pub hal: UserspaceHal,
    pub processes: ProcessManager,
    pub objects: ObjectManager,
    pub io: IoManager,
    pub registry: RegistryManager,
    pub alpc: AlpcManager,
    pub win32: Win32Subsystem,
    pub tracer: KernelTracer,
    pub shutdown_requested: bool,
}

pub type SharedWineserver = Arc<Mutex<WineserverState>>;

impl WineserverState {
    pub fn initialize(initial_monotonic_ns: u64) -> Result<SharedWineserver> {
        let kernel = NkKernel::new();
        let hal = UserspaceHal::new();
        hal.initialize_clock(initial_monotonic_ns);

        let mut alpc = AlpcManager::new();
        // PID 8 represents `csrss.exe` owning `\Windows\ApiPort`
        let win32 = Win32Subsystem::bootstrap(&mut alpc, 8)
            .map_err(|st| anyhow!("Win32Subsystem::bootstrap failed: 0x{:08X}", st.0 as u32))?;

        let mut tracer = KernelTracer::new();
        tracer.dbg_print(0, 3, 4, 4, b"nk-host: NT Executive & Win32Subsystem initialized");

        Ok(Arc::new(Mutex::new(Self {
            kernel,
            hal,
            processes: ProcessManager::new(),
            objects: ObjectManager::new(),
            io: IoManager::new(),
            registry: RegistryManager::new(),
            alpc,
            win32,
            tracer,
            shutdown_requested: false,
        })))
    }

    /// Updates the live `KUSER_SHARED_DATA` page mapped at `0x7FFE0000` on every 64 Hz tick.
    pub fn tick_shared_data(&mut self, monotonic_ns: u64, realtime_ns: u64) {
        self.kernel.tick_clock();
        // SAFETY: `0x7FFE0000` was mapped RW via `map_kuser_shared_data` during startup.
        let live_ksd = unsafe { &mut *(KUSER_SHARED_DATA_USER_VA as *mut KUserSharedData) };
        self.hal
            .on_host_clock_tick(monotonic_ns, realtime_ns, live_ksd);
    }
}
