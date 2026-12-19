//! Host-to-guest Windows oracle transport.
//!
//! Requests are framed as a 4-byte length followed by UTF-8 JSON.  The
//! in-process implementation is kept independent of the transport so one
//! protocol can be exercised over Unix sockets, VSock, or TCP.

use std::ffi::c_void;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::fd::FromRawFd;
use std::os::unix::net::UnixStream;

const AF_VSOCK: i32 = 40;
const SOCK_STREAM: i32 = 1;
const VMADDR_NO_FLAGS: u8 = 0;

#[repr(C)]
#[derive(Clone, Copy)]
struct SockAddrVm {
    family: u16,
    reserved1: u16,
    port: u32,
    cid: u32,
    flags: u8,
    zero: [u8; 3],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OracleTransport {
    Unix(String),
    Tcp(String),
    Vsock { cid: u32, port: u32 },
}

impl OracleTransport {
    pub fn from_environment() -> Option<Self> {
        if let Ok(path) = std::env::var("ORAKERNEL_ORACLE_UNIX") {
            return Some(Self::Unix(path));
        }
        if let Ok(address) = std::env::var("ORAKERNEL_ORACLE_TCP") {
            return Some(Self::Tcp(address));
        }
        let cid = std::env::var("ORAKERNEL_ORACLE_VSOCK_CID").ok()?;
        let port =
            std::env::var("ORAKERNEL_ORACLE_VSOCK_PORT").unwrap_or_else(|_| "1024".to_string());
        Some(Self::Vsock {
            cid: cid.parse().ok()?,
            port: port.parse().ok()?,
        })
    }
}

extern "C" {
    fn socket(domain: i32, ty: i32, protocol: i32) -> i32;
    #[link_name = "connect"]
    fn vsock_connect(fd: i32, address: *const c_void, address_len: u32) -> i32;
    fn close(fd: i32) -> i32;
}

fn connect_vsock(cid: u32, port: u32) -> Result<Box<dyn ReadWrite>, String> {
    let fd = unsafe { socket(AF_VSOCK, SOCK_STREAM, 0) };
    if fd < 0 {
        return Err(format!(
            "oracle: VSock socket creation failed: errno {}",
            std::io::Error::last_os_error()
        ));
    }
    let address = SockAddrVm {
        family: AF_VSOCK as u16,
        reserved1: 0,
        port,
        cid,
        flags: VMADDR_NO_FLAGS,
        zero: [0; 3],
    };
    let result = unsafe {
        vsock_connect(
            fd,
            &address as *const SockAddrVm as *const c_void,
            std::mem::size_of::<SockAddrVm>() as u32,
        )
    };
    if result < 0 {
        let error = std::io::Error::last_os_error();
        unsafe {
            close(fd);
        }
        return Err(format!("oracle: VSock connect failed: {}", error));
    }
    Ok(Box::new(unsafe { UnixStream::from_raw_fd(fd) }))
}

trait ReadWrite: Read + Write {}
impl<T: Read + Write> ReadWrite for T {}

fn connect_transport(transport: &OracleTransport) -> Result<Box<dyn ReadWrite>, String> {
    match transport {
        OracleTransport::Unix(path) => UnixStream::connect(path)
            .map(|stream| Box::new(stream) as Box<dyn ReadWrite>)
            .map_err(|e| format!("oracle: Unix socket connect failed: {}", e)),
        OracleTransport::Tcp(address) => TcpStream::connect(address)
            .map(|stream| Box::new(stream) as Box<dyn ReadWrite>)
            .map_err(|e| format!("oracle: TCP connect failed: {}", e)),
        OracleTransport::Vsock { cid, port } => connect_vsock(*cid, *port),
    }
}

fn json_string(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            ch if ch.is_control() => {
                escaped.push_str(&format!("\\u{:04x}", ch as u32));
            }
            ch => escaped.push(ch),
        }
    }
    escaped
}

pub fn query_registry_value(
    transport: &OracleTransport,
    path: &str,
    value: &str,
) -> Result<String, String> {
    let request = format!(
        "{{\"op\":\"registry.query\",\"path\":\"{}\",\"value\":\"{}\"}}",
        json_string(path),
        json_string(value)
    );
    let mut stream = connect_transport(transport)?;
    let mut frame = Vec::with_capacity(4 + request.len());
    frame.extend_from_slice(&(request.len() as u32).to_le_bytes());
    frame.extend_from_slice(request.as_bytes());
    stream
        .write_all(&frame)
        .map_err(|e| format!("oracle: request write failed: {}", e))?;

    let mut length = [0u8; 4];
    stream
        .read_exact(&mut length)
        .map_err(|e| format!("oracle: response header read failed: {}", e))?;
    let length = u32::from_le_bytes(length) as usize;
    if length > 16 * 1024 * 1024 {
        return Err("oracle: response exceeds 16 MiB".to_string());
    }
    let mut body = vec![0u8; length];
    stream
        .read_exact(&mut body)
        .map_err(|e| format!("oracle: response read failed: {}", e))?;
    let response =
        String::from_utf8(body).map_err(|e| format!("oracle: response is not UTF-8: {}", e))?;
    if response.starts_with("{\"error\":") {
        return Err(format!("oracle: guest rejected request: {}", response));
    }
    Ok(response)
}

/// Extract the registry string returned by the guest oracle JSON response.
/// The first pass handles escaped quotes, slashes, and control characters.
pub fn parse_registry_string_response(response: &str) -> Option<String> {
    let marker = "\"value\":\"";
    let start = response.find(marker)? + marker.len();
    let rest = &response[start..];
    let mut value = String::new();
    let mut escaped = false;
    for ch in rest.chars() {
        if escaped {
            match ch {
                '"' => value.push('"'),
                '\\' => value.push('\\'),
                '/' => value.push('/'),
                'n' => value.push('\n'),
                'r' => value.push('\r'),
                't' => value.push('\t'),
                _ => value.push(ch),
            }
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Some(value);
        } else {
            value.push(ch);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use std::thread;

    #[test]
    fn unix_registry_round_trip() {
        let path =
            std::env::temp_dir().join(format!("orakernel-oracle-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();

        let server_path = path.clone();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut length = [0u8; 4];
            stream.read_exact(&mut length).unwrap();
            let length = u32::from_le_bytes(length) as usize;
            let mut body = vec![0u8; length];
            stream.read_exact(&mut body).unwrap();
            assert_eq!(
                String::from_utf8(body).unwrap(),
                "{\"op\":\"registry.query\",\"path\":\"HKLM\\\\SOFTWARE\\\\Microsoft\\\\Windows NT\\\\CurrentVersion\",\"value\":\"ProductName\"}"
            );
            let response = "{\"ok\":true,\"value\":\"Windows 11 Pro\"}";
            stream
                .write_all(&(response.len() as u32).to_le_bytes())
                .unwrap();
            stream.write_all(response.as_bytes()).unwrap();
        });

        let result = query_registry_value(
            &OracleTransport::Unix(path.to_string_lossy().to_string()),
            r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "ProductName",
        )
        .unwrap();
        server.join().unwrap();
        let _ = std::fs::remove_file(&server_path);
        assert_eq!(result, "{\"ok\":true,\"value\":\"Windows 11 Pro\"}");
    }

    #[test]
    fn parses_registry_string_response() {
        assert_eq!(
            parse_registry_string_response("{\"ok\":true,\"value\":\"Windows 11 Pro\"}"),
            Some("Windows 11 Pro".to_string())
        );
    }
}
