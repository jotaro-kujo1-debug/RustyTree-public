mod pe_loader;
mod seccomp_trap;
mod state;

use std::env;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use anyhow::{bail, Context, Result};
use nix::unistd::Pid;
use nk_executive::SyscallTrapFrame;
use nk_kiri_bundle::{boot_usb_kiri_pod, init_in_container_kernel};
use nk_selftest::run_all_selftests;
use tokio::signal;
use tokio::time;

use crate::pe_loader::load_usb_executable;
use crate::seccomp_trap::{compile_nt_seccomp_filter, handle_trapped_nt_syscall};
use crate::state::WineserverState;

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<()> {
    // 1. Run all in-kernel `#![no_std]` subsystem self-tests (`nk-selftest`)
    let report = run_all_selftests();
    if report.failed > 0 {
        bail!(
            "nk-selftest failed ({} passed, {} failed, first: {:?})",
            report.passed,
            report.failed,
            report.first_failure
        );
    }
    println!(
        "[nk-host] Kernel self-tests passed: {}/{}",
        report.passed,
        report.passed + report.failed
    );

    // 2. Parse USB mount path and Windows `.exe` path (defaults to `/mnt/usb` and `C:\Windows\System32\cmd.exe`)
    let args: Vec<String> = env::args().collect();
    let usb_mount = args.get(1).map(String::as_str).unwrap_or("/mnt/usb");
    let target_win_exe = args
        .get(2)
        .map(String::as_str)
        .unwrap_or("C:\\Windows\\System32\\cmd.exe");

    // 3. Prepare portable Kiri OCI container bundle on USB & map `KUSER_SHARED_DATA` at `0x7FFE0000`
    let bundle = boot_usb_kiri_pod(usb_mount, target_win_exe)
        .with_context(|| format!("failed to prepare Kiri USB bundle at {}", usb_mount))?;
    let _mapped_kernel = init_in_container_kernel()
        .map_err(|st| anyhow::anyhow!("failed to map 0x7FFE0000 KUSER_SHARED_DATA: 0x{:08X}", st.0 as u32))?;
    println!(
        "[nk-host] Kiri USB bundle ready at {:?} | KUSER_SHARED_DATA mapped at 0x7FFE0000",
        bundle.bundle_dir
    );

    // 4. Initialize unified `WineserverState` (`parking_lot::Mutex`)
    let boot_instant = Instant::now();
    let state = WineserverState::initialize(0)?;

    // 5. Compile `seccompiler` BPF syscall trap filter
    let _seccomp_bpf = compile_nt_seccomp_filter()?;
    println!("[nk-host] seccompiler BPF filter compiled for x86_64 Windows NT SSDT");

    // 6. Spawn background `tokio` 64 Hz (15.625 ms) HAL clock & `DbgPrint` trace-drain task
    let clock_state = state.clone();
    let clock_task = tokio::spawn(async move {
        let mut ticker = time::interval(Duration::from_micros(15_625));
        loop {
            ticker.tick().await;
            let mono_ns = boot_instant.elapsed().as_nanos() as u64;
            let real_ns = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64;

            let mut ws = clock_state.lock();
            if ws.shutdown_requested {
                break;
            }
            ws.tick_shared_data(mono_ns, real_ns);

            while let Some(rec) = ws.tracer.pop_record() {
                if let Ok(line) = core::str::from_utf8(rec.as_bytes()) {
                    println!("[KdPrint #{} PID={} TID={}] {}", rec.sequence, rec.pid, rec.tid, line);
                }
            }
        }
    });

    // 7. Resolve the Windows executable on the USB stick and load it if present
    let host_exe_path = bundle.resolve_nt_path(target_win_exe);
    if host_exe_path.exists() {
        let booted = load_usb_executable(&state, &host_exe_path, b"target.exe")?;
        println!(
            "[nk-host] Loaded {:?}: PID={} TID={} Base=0x{:X} Entry=0x{:X} PEB=0x{:X} TEB=0x{:X}",
            host_exe_path,
            booted.pid,
            booted.tid,
            booted.image_base_va,
            booted.entry_point_va,
            booted.peb_va,
            booted.teb_va
        );
    } else {
        println!(
            "[nk-host] Target {:?} not found on USB yet; running synthetic NtYieldExecution check...",
            host_exe_path
        );
        let test_frame = SyscallTrapFrame {
            rax: nk_executive::ssn::NT_YIELD_EXECUTION as u64,
            ..SyscallTrapFrame::default()
        };
        let status = handle_trapped_nt_syscall(&state, Pid::this(), 8, test_frame)?;
        println!("[nk-host] Synthetic NT_YIELD_EXECUTION returned NTSTATUS=0x{:08X}", status);
    }

    // 8. Wait for Ctrl+C (`SIGINT`) or container shutdown request
    println!("[nk-host] Userspace NT kernel active. Press Ctrl+C to shut down.");
    tokio::select! {
        _ = signal::ctrl_c() => {
            println!("\n[nk-host] SIGINT received, shutting down userspace NT kernel...");
            state.lock().shutdown_requested = true;
        }
        _ = clock_task => {}
    }

    Ok(())
}
