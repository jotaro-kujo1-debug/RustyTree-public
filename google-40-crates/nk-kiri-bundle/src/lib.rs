pub mod image_layout;
pub mod libc_vm;
pub mod proto_ipc;

use std::io;
use std::os::unix::net::UnixStream;
use std::path::Path;

use image_layout::UsbOciBundle;
use libc_vm::map_kuser_shared_data;
use nkkrnl::NkKernel;
use proto_ipc::{NkContainerCommand, NkControlFrame};

/// Launches the Kiri container from `usb_mount` using `kiri` and `kiri-init` as PID 1.
pub fn boot_usb_kiri_pod(usb_mount: impl AsRef<Path>, target_exe: &str) -> io::Result<UsbOciBundle> {
    let bundle = UsbOciBundle::prepare_on_usb(usb_mount, target_exe)?;

    // Ensure `/proc` and `/dev/pts` are mounted when running as `kiri-init` PID 1
    unsafe {
        if libc::getpid() == 1 {
            let proc_src = b"proc\0".as_ptr() as *const libc::c_char;
            let proc_dst = b"/proc\0".as_ptr() as *const libc::c_char;
            let proc_type = b"proc\0".as_ptr() as *const libc::c_char;
            libc::mount(proc_src, proc_dst, proc_type, 0, core::ptr::null());
        }
    }

    // Create paired `kiri-proto` control sockets between supervisor and container PID 1
    let (mut host_sock, mut init_sock) = UnixStream::pair()?;

    let boot_frame = NkControlFrame::new(
        NkContainerCommand::BootWineserver,
        4, // Windows System PID 4
        target_exe.as_bytes().to_vec(),
    );
    boot_frame.write_to(&mut host_sock)?;

    let received = NkControlFrame::read_from(&mut init_sock)?;
    assert_eq!(received.command, NkContainerCommand::BootWineserver);

    Ok(bundle)
}

/// Initializes the in-container `NkKernel` and maps `KUSER_SHARED_DATA` at `0x7FFE0000`.
pub fn init_in_container_kernel() -> Result<NkKernel, nk_ntabi::NtStatus> {
    let kernel = NkKernel::new();
    // SAFETY: Called once at container startup before loading PE images.
    let _shared_page = unsafe { map_kuser_shared_data(&kernel.shared_data)? };
    Ok(kernel)
}
