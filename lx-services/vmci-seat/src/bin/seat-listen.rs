// Host listens on AF_VSOCK CID_ANY:27351, guest connects to CID 2.
// Then same ping/registry/window proof as seat-ping.
use rt_vmci_seat::{SeatClient, SVC_REG_QUERY, SVC_SEAT_PING, SVC_WINDOW_LIST};
use std::os::unix::io::FromRawFd;
use std::time::Duration;
fn main() {
    let port: u32 = std::env::args().nth(1).and_then(|v| v.parse().ok()).unwrap_or(27351);
    unsafe {
        let fd = libc_socket();
        assert!(fd >= 0, "socket AF_VSOCK failed: {}", std::io::Error::last_os_error());
        let addr = SockaddrVm { svm_family: 40, svm_reserved1: 0, svm_port: port, svm_cid: std::env::var("RT_BIND_CID").ok().and_then(|v| v.parse().ok()).unwrap_or(0xFFFFFFFF), svm_flags: 0, svm_zero: [0;3] };
        assert!(libc_bind(fd, &addr) == 0, "bind vsock {port}: {}", std::io::Error::last_os_error());
        assert!(libc_listen(fd, 4) == 0, "listen: {}", std::io::Error::last_os_error());
        println!("listening vsock port {port}, waiting guest connect to cid 2...");
        let conn = libc_accept(fd);
        assert!(conn >= 0, "accept: {}", std::io::Error::last_os_error());
        println!("guest connected");
        let stream = std::os::unix::net::UnixStream::from_raw_fd(conn);
        let mut client = SeatClient::from_vsock_stream(stream, Duration::from_secs(10)).expect("client");
        let echo = client.call(SVC_SEAT_PING, b"rustytree").expect("ping");
        println!("ping echo: {}", String::from_utf8_lossy(&echo));
        let build = client.call(SVC_REG_QUERY, br"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\CurrentBuild").expect("registry");
        println!("guest CurrentBuild: {}", String::from_utf8_lossy(&build));
        match client.call(SVC_WINDOW_LIST, b"") {
            Ok(w) => println!("windows:\n{}", String::from_utf8_lossy(&w)),
            Err(e) => println!("window-list note: {e:?}"),
        }
        println!("VMCI SEAT PROVEN");
    }
}
#[repr(C)] struct SockaddrVm { svm_family: u16, svm_reserved1: u16, svm_port: u32, svm_cid: u32, svm_flags: u8, svm_zero: [u8;3] }
extern "C" { fn socket(d:i32,t:i32,p:i32)->i32; fn bind(fd:i32,a:*const SockaddrVm,l:u32)->i32; fn listen(fd:i32,b:i32)->i32; fn accept(fd:i32,a:*mut std::ffi::c_void,l:*mut u32)->i32; }
unsafe fn libc_socket()->i32{ socket(40,1,0) }
unsafe fn libc_bind(fd:i32,a:&SockaddrVm)->i32{ bind(fd,a,16) }
unsafe fn libc_listen(fd:i32,b:i32)->i32{ listen(fd,b) }
unsafe fn libc_accept(fd:i32)->i32{ accept(fd,std::ptr::null_mut(),std::ptr::null_mut()) }
