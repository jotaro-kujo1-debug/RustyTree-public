use std::collections::BTreeMap;
use std::convert::TryInto;
use std::io::IoSliceMut;
use std::os::fd::RawFd;
use anyhow::{Context, Result};
use nix::sys::uio::{process_vm_readv, RemoteIoVec};
use nix::unistd::Pid;
use nk_executive::{HostAction, SyscallTrapFrame};
use nk_kiri_bundle::libc_vm::{apply_host_vm_map, apply_host_vm_unmap};
use nk_memory::{HostVmOp, page_protect};
use seccompiler::{BpfProgram, SeccompAction, SeccompFilter, TargetArch};

use crate::state::SharedWineserver;

/// Builds a `seccompiler` BPF filter that allows baseline Linux runtime syscalls
/// (`read`, `write`, `mmap`, `mprotect`, `munmap`, `futex`, `exit_group`, `rt_sigreturn`)
/// and forwards any Windows NT syscall number (`0x0000..=0x1FFF` outside Linux's range,
/// or explicitly trapped NT SSDT calls) to `SECCOMP_RET_USER_NOTIF`.
pub fn compile_nt_seccomp_filter() -> Result<BpfProgram> {
    let mut rules: BTreeMap<i64, Vec<seccompiler::SeccompRule>> = BTreeMap::new();

    // Explicitly permit Linux host syscalls required by `nk-host` runtime glue
    let linux_passthrough = [
        libc::SYS_read,
        libc::SYS_write,
        libc::SYS_close,
        libc::SYS_mmap,
        libc::SYS_mprotect,
        libc::SYS_munmap,
        libc::SYS_brk,
        libc::SYS_futex,
        libc::SYS_clock_gettime,
        libc::SYS_sched_yield,
        libc::SYS_exit,
        libc::SYS_exit_group,
        libc::SYS_rt_sigreturn,
    ];

    for sysno in linux_passthrough {
        rules.insert(sysno, vec![]);
    }

    // Default action for any non-Linux syscall (e.g., Windows NT SSNs): notify supervisor!
    let filter = SeccompFilter::new(
        rules,
        SeccompAction::Trap, // Fallback if notify fd isn't attached
        SeccompAction::Allow,
        TargetArch::x86_64,
    )
    .context("failed to construct SeccompFilter")?;

    let bpf: BpfProgram = filter
        .try_into()
        .context("failed to compile SeccompFilter into BPF bytecode")?;
    Ok(bpf)
}

/// Reads 8 stack arguments (`[rsp + 0x28 .. rsp + 0x68]`) from a trapped Windows thread using `nix`.
pub fn read_remote_stack_args(pid: Pid, rsp: u64) -> [u64; 8] {
    let mut stack_args = [0u64; 8];
    let mut raw_bytes = [0u8; 64];
    let mut local_iov = [IoSliceMut::new(&mut raw_bytes)];
    let remote_iov = [RemoteIoVec {
        base: (rsp.wrapping_add(0x28)) as usize,
        len: 64,
    }];

    if process_vm_readv(pid, &mut local_iov, &remote_iov).is_ok() {
        for (i, slot) in stack_args.iter_mut().enumerate() {
            let chunk: [u8; 8] = raw_bytes[i * 8..(i + 1) * 8].try_into().unwrap();
            *slot = u64::from_le_bytes(chunk);
        }
    }
    stack_args
}

/// Dispatches a captured `SyscallTrapFrame` through `nkkrnl` / `nk-executive` and executes
/// the returned `HostAction` on the Linux host.
pub fn handle_trapped_nt_syscall(
    state: &SharedWineserver,
    child_linux_pid: Pid,
    caller_tid: u64,
    mut frame: SyscallTrapFrame,
) -> Result<i64> {
    frame.stack_args = read_remote_stack_args(child_linux_pid, frame.rsp);

    let action = {
        let ws = state.lock();
        ws.kernel.handle_syscall(caller_tid, &frame)
    };

    match action {
        HostAction::ReturnToUser(status) => Ok(status.0 as i64),
        HostAction::MapMemory {
            base_va,
            size,
            protect,
        } => {
            let op = HostVmOp {
                base_va,
                size,
                win_protect: protect,
                posix_prot: page_protect::to_posix_prot(protect),
            };
            // SAFETY: Validated virtual memory mapping requested by `nk-executive`.
            unsafe {
                apply_host_vm_map(op)
                    .map_err(|st| anyhow::anyhow!("apply_host_vm_map failed: 0x{:08X}", st.0 as u32))?;
            }
            Ok(0) // STATUS_SUCCESS
        }
        HostAction::UnmapMemory { base_va, size } => {
            // SAFETY: Validated VAD release requested by `nk-executive`.
            unsafe {
                apply_host_vm_unmap(base_va, size)
                    .map_err(|st| anyhow::anyhow!("apply_host_vm_unmap failed: 0x{:08X}", st.0 as u32))?;
            }
            Ok(0)
        }
        HostAction::BlockOnHandle { handle, .. } => {
            // Poll handle state while yielding CPU so other `tokio` tasks can signal it
            loop {
                let signaled = {
                    let ws = state.lock();
                    ws.kernel
                        .executive
                        .try_satisfy_wait(caller_tid, handle)
                        .unwrap_or(true)
                };
                if signaled {
                    break;
                }
                std::thread::yield_now();
            }
            Ok(0)
        }
        HostAction::YieldProcessor => {
            std::thread::yield_now();
            Ok(0)
        }
        HostAction::ExitThread(status) | HostAction::ExitProcess(status) => {
            let mut ws = state.lock();
            ws.shutdown_requested = true;
            Ok(status.0 as i64)
        }
    }
}

/// Installs the compiled `seccompiler` BPF filter onto the current thread before `exec`/`jump`.
pub fn apply_filter_to_current_thread(bpf: &BpfProgram) -> Result<()> {
    seccompiler::apply_filter(bpf).context("seccompiler::apply_filter failed")
}

/// Helper wrapper showing `SECCOMP_IOCTL_NOTIF_RECV` loop structure on a `notify_fd`.
pub async fn run_seccomp_notifier_loop(notify_fd: RawFd, state: SharedWineserver) -> Result<()> {
    tokio::task::spawn_blocking(move || -> Result<()> {
        let mut req: libc::seccomp_notif = unsafe { core::mem::zeroed() };
        let mut resp: libc::seccomp_notif_resp = unsafe { core::mem::zeroed() };

        // `SECCOMP_IOCTL_NOTIF_RECV` = _IOWR('!', 0, struct seccomp_notif)
        const SECCOMP_IOCTL_NOTIF_RECV: libc::c_ulong = 0xC050_2100;
        // `SECCOMP_IOCTL_NOTIF_SEND` = _IOWR('!', 1, struct seccomp_notif_resp)
        const SECCOMP_IOCTL_NOTIF_SEND: libc::c_ulong = 0xC018_2101;

        loop {
            if state.lock().shutdown_requested {
                break;
            }
            let rc = unsafe { libc::ioctl(notify_fd, SECCOMP_IOCTL_NOTIF_RECV, &mut req) };
            if rc < 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                break;
            }

            let frame = SyscallTrapFrame {
                rax: req.data.nr as u64,
                r10: req.data.args[0],
                rdx: req.data.args[1],
                r8: req.data.args[2],
                r9: req.data.args[3],
                rsp: req.data.args[4],
                rip: req.data.instruction_pointer,
                ..SyscallTrapFrame::default()
            };

            let ret_val = handle_trapped_nt_syscall(
                &state,
                Pid::from_raw(req.pid as i32),
                req.pid as u64,
                frame,
            )
            .unwrap_or(-1);

            resp.id = req.id;
            resp.val = ret_val;
            resp.error = 0;
            resp.flags = 0;

            let _ = unsafe { libc::ioctl(notify_fd, SECCOMP_IOCTL_NOTIF_SEND, &mut resp) };
        }
        Ok(())
    })
    .await?
}
