//! SCM_RIGHTS fd handoff over AF_UNIX, lifted from the copy-box
//! fd_handoff.rs shape and written against the primary API:
//! sendmsg/recvmsg ancillary data, SOL_SOCKET/SCM_RIGHTS,
//! MSG_CMSG_CLOEXEC on receive, MSG_CTRUNC rejected (descriptors
//! that do not fit are closed by the kernel; a truncated message
//! is an error here, never partial success). One fd + up to
//! MAX_METADATA bytes per message; at least one payload byte is
//! always sent (Linux stream sockets require it with ancillary).

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;

pub const MAX_METADATA: usize = 128;

const SOL_SOCKET: i32 = 1;
const SCM_RIGHTS: i32 = 1;
const MSG_CTRUNC: i32 = 0x8;
const MSG_CMSG_CLOEXEC: i32 = 0x4000_0000;

#[repr(C)]
struct Iovec {
    iov_base: *mut std::ffi::c_void,
    iov_len: usize,
}

#[repr(C)]
struct Msghdr {
    msg_name: *mut std::ffi::c_void,
    msg_namelen: u32,
    msg_iov: *mut Iovec,
    msg_iovlen: usize,
    msg_control: *mut std::ffi::c_void,
    msg_controllen: usize,
    msg_flags: i32,
}

#[repr(C)]
struct Cmsghdr {
    cmsg_len: usize,
    cmsg_level: i32,
    cmsg_type: i32,
}

extern "C" {
    fn sendmsg(fd: RawFd, msg: *const Msghdr, flags: i32) -> isize;
    fn recvmsg(fd: RawFd, msg: *mut Msghdr, flags: i32) -> isize;
}

const fn cmsg_align(len: usize) -> usize {
    (len + 7) & !7
}
/// CMSG_SPACE(sizeof(int)) on Linux x86_64/aarch64.
const CONTROL_LEN: usize = cmsg_align(std::mem::size_of::<Cmsghdr>()) + cmsg_align(4);
/// CMSG_LEN(sizeof(int)).
const CMSG_LEN_FD: usize = cmsg_align(std::mem::size_of::<Cmsghdr>()) + 4;

pub fn send_fd(sock: &UnixStream, fd: RawFd, metadata: &[u8]) -> io::Result<()> {
    if metadata.len() > MAX_METADATA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "metadata too large for fd handoff",
        ));
    }
    let payload: &[u8] = if metadata.is_empty() { &[0] } else { metadata };
    let mut iov = Iovec {
        iov_base: payload.as_ptr() as *mut std::ffi::c_void,
        iov_len: payload.len(),
    };
    let mut control = [0u8; CONTROL_LEN];
    let cmsg = control.as_mut_ptr() as *mut Cmsghdr;
    unsafe {
        (*cmsg).cmsg_len = CMSG_LEN_FD;
        (*cmsg).cmsg_level = SOL_SOCKET;
        (*cmsg).cmsg_type = SCM_RIGHTS;
        let data = control
            .as_mut_ptr()
            .add(cmsg_align(std::mem::size_of::<Cmsghdr>())) as *mut RawFd;
        *data = fd;
    }
    let msg = Msghdr {
        msg_name: std::ptr::null_mut(),
        msg_namelen: 0,
        msg_iov: &mut iov,
        msg_iovlen: 1,
        msg_control: control.as_mut_ptr() as *mut std::ffi::c_void,
        msg_controllen: CONTROL_LEN,
        msg_flags: 0,
    };
    let sent = unsafe { sendmsg(sock.as_raw_fd(), &msg, 0) };
    if sent < 0 {
        return Err(io::Error::last_os_error());
    }
    if sent as usize != payload.len() {
        return Err(io::Error::new(
            io::ErrorKind::WriteZero,
            "short sendmsg on fd handoff",
        ));
    }
    Ok(())
}

pub fn recv_fd(sock: &UnixStream) -> io::Result<(OwnedFd, Vec<u8>)> {
    let mut payload = [0u8; MAX_METADATA];
    let mut iov = Iovec {
        iov_base: payload.as_mut_ptr() as *mut std::ffi::c_void,
        iov_len: payload.len(),
    };
    let mut control = [0u8; CONTROL_LEN];
    let mut msg = Msghdr {
        msg_name: std::ptr::null_mut(),
        msg_namelen: 0,
        msg_iov: &mut iov,
        msg_iovlen: 1,
        msg_control: control.as_mut_ptr() as *mut std::ffi::c_void,
        msg_controllen: CONTROL_LEN,
        msg_flags: 0,
    };
    let got = unsafe { recvmsg(sock.as_raw_fd(), &mut msg, MSG_CMSG_CLOEXEC) };
    if got < 0 {
        return Err(io::Error::last_os_error());
    }
    if msg.msg_flags & MSG_CTRUNC != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "ancillary data truncated on fd handoff",
        ));
    }
    if msg.msg_controllen < CMSG_LEN_FD {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "no fd in handoff message",
        ));
    }
    let cmsg = control.as_ptr() as *const Cmsghdr;
    let (len, level, ty) = unsafe { ((*cmsg).cmsg_len, (*cmsg).cmsg_level, (*cmsg).cmsg_type) };
    if level != SOL_SOCKET || ty != SCM_RIGHTS || len < CMSG_LEN_FD {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unexpected control message on fd handoff",
        ));
    }
    let raw = unsafe {
        *(control
            .as_ptr()
            .add(cmsg_align(std::mem::size_of::<Cmsghdr>())) as *const RawFd)
    };
    if raw < 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "negative fd in handoff message",
        ));
    }
    // SAFETY: kernel installed this fd in our table via SCM_RIGHTS
    // with MSG_CMSG_CLOEXEC; we take sole ownership here.
    let owned = unsafe { OwnedFd::from_raw_fd(raw) };
    Ok((owned, payload[..got as usize].to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::os::fd::AsFd;

    #[test]
    fn fd_roundtrip_shares_open_file_description() {
        let (a, b) = UnixStream::pair().unwrap();
        let path = std::env::temp_dir().join(format!(
            "pod-weave-fd-test-{}",
            std::process::id()
        ));
        let mut file = std::fs::File::create(&path).unwrap();
        file.write_all(b"hello").unwrap();
        // Offset at 5; received fd shares the description, so a
        // write through it appends at the shared offset.
        send_fd(&a, file.as_raw_fd(), b"frame-fd").unwrap();
        let (owned, meta) = recv_fd(&b).unwrap();
        assert_eq!(meta, b"frame-fd");
        let mut received = std::fs::File::from(owned);
        received.write_all(b" world").unwrap();
        drop(received);
        drop(file);
        let mut check = std::fs::File::open(&path).unwrap();
        let mut s = String::new();
        check.seek(SeekFrom::Start(0)).unwrap();
        check.read_to_string(&mut s).unwrap();
        assert_eq!(s, "hello world");
        let _ = std::fs::remove_file(&path);
        // Oversize metadata refused before any send.
        assert!(send_fd(&a, a.as_fd().as_raw_fd(), &[0u8; MAX_METADATA + 1]).is_err());
    }
}
