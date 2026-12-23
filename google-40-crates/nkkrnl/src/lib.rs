#![no_std]

pub use nk_executive as executive;
pub use nk_kcore as kcore;
pub use nk_ntabi as ntabi;
pub use nk_pe as pe;
pub use nk_pod as pod;

use core::mem::zeroed;
use nk_executive::{Executive, HostAction, SyscallTrapFrame};
use nk_kcore::KPcr;
use nk_ntabi::{KUserSharedData, NtStatus};
use nk_pe::{ImportSymbol, PeError, PeImage};

/// Metadata returned when `NkKernel` loads a Windows PE32+ module into user address space.
#[derive(Debug, Clone, Copy)]
pub struct LoadedImageInfo {
    pub base_va: u64,
    pub entry_point_va: u64,
    pub size_of_image: u32,
    pub relocations_applied: usize,
    pub imports_resolved: usize,
}

/// Top-level Windows 10 NT Kernel instance designed to run inside a Linux/Kiri userspace host.
pub struct NkKernel {
    pub pcr: KPcr,
    pub executive: Executive,
    pub shared_data: KUserSharedData,
}

impl NkKernel {
    pub const fn new() -> Self {
        // SAFETY: `KUserSharedData` is a plain C layout where all-zero is a valid baseline.
        let mut shared_data: KUserSharedData = unsafe { zeroed() };
        shared_data.nt_major_version = 10;
        shared_data.nt_minor_version = 0;
        shared_data.nt_build_number = 19045; // Windows 10 22H2
        shared_data.native_processor_architecture = 9; // PROCESSOR_ARCHITECTURE_AMD64
        shared_data.large_page_minimum = 2 * 1024 * 1024;

        Self {
            pcr: KPcr::new(0),
            executive: Executive::new(),
            shared_data,
        }
    }

    /// Advances the 64 Hz (15.625 ms) kernel clock tick and updates `KUSER_SHARED_DATA`.
    pub fn tick_clock(&mut self) -> u64 {
        let ticks = self.pcr.advance_clock_tick();
        self.shared_data.tick_count_low_deprecated = ticks as u32;
        // 156,250 * 100ns = 15.625ms per tick
        let interrupt_100ns = ticks.saturating_mul(156_250);
        self.shared_data.interrupt_time.low_part = interrupt_100ns as u32;
        let high = (interrupt_100ns >> 32) as i32;
        self.shared_data.interrupt_time.high1_time = high;
        self.shared_data.interrupt_time.high2_time = high;
        ticks
    }

    /// Loads a PE32+ executable or DLL (`raw_pe`) into `target_buffer` mapped at `actual_base_va`,
    /// applies base relocations, and snaps imports via `import_resolver`.
    pub fn load_pe_image<F>(
        &self,
        raw_pe: &[u8],
        target_buffer: &mut [u8],
        actual_base_va: u64,
        mut import_resolver: F,
    ) -> Result<LoadedImageInfo, PeError>
    where
        F: FnMut(&[u8], ImportSymbol<'_>) -> Result<u64, PeError>,
    {
        let pe = PeImage::parse(raw_pe)?;
        pe.map_into_buffer(target_buffer)?;
        let relocations_applied = pe.apply_relocations(target_buffer, actual_base_va)?;
        let imports_resolved = pe.resolve_imports(target_buffer, |dll, sym| {
            import_resolver(dll, sym)
        })?;

        let entry_rva = pe.optional_header.address_of_entry_point as u64;
        let entry_point_va = if entry_rva == 0 {
            0
        } else {
            actual_base_va.wrapping_add(entry_rva)
        };

        Ok(LoadedImageInfo {
            base_va: actual_base_va,
            entry_point_va,
            size_of_image: pe.optional_header.size_of_image,
            relocations_applied,
            imports_resolved,
        })
    }

    /// Spawns a new initial or worker Windows thread inside `Executive`.
    pub fn create_user_thread(
        &self,
        pid: u64,
        teb_va: u64,
        entry_point_va: u64,
    ) -> Result<u64, NtStatus> {
        self.executive.register_thread(pid, teb_va, entry_point_va)
    }

    /// Entry point invoked by the Linux `seccomp_unotify` / `ptrace` supervisor whenever a
    /// Windows thread executes `SYSCALL`.
    pub fn handle_syscall(&self, caller_tid: u64, frame: &SyscallTrapFrame) -> HostAction {
        self.pcr.current_tid.store(caller_tid, core::sync::atomic::Ordering::Release);
        self.executive.dispatch_syscall(caller_tid, frame)
    }
}

