//! Host-side proxy: Linux/Mono side asks, guest answers. Bounded wait,
//! fail closed on timeout, unknown status, or guest death. Transport here
//! is a Unix socket standing in for the ring slot; frame bytes identical.
use crate::*;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

pub struct Proxy { stream: UnixStream }

#[derive(Debug)]
pub enum ProxyError {
    Oversize,
    Io(std::io::Error),
    Guest { status: u32, message: String },
    BadReply,
}

impl Proxy {
    pub fn connect(path: &std::path::Path, timeout: Duration) -> Result<Self, ProxyError> {
        let stream = UnixStream::connect(path).map_err(ProxyError::Io)?;
        stream.set_read_timeout(Some(timeout)).map_err(ProxyError::Io)?;
        stream.set_write_timeout(Some(timeout)).map_err(ProxyError::Io)?;
        Ok(Self { stream })
    }
    fn call(&mut self, req: &Request) -> Result<(u64, Vec<u8>), ProxyError> {
        let (svc, payload) = encode_request(req).map_err(|_| ProxyError::Oversize)?;
        let bytes = frame(svc, &payload).map_err(|_| ProxyError::Oversize)?;
        self.stream.write_all(&bytes).map_err(ProxyError::Io)?;
        let mut hdr = [0u8; 8];
        self.stream.read_exact(&mut hdr).map_err(ProxyError::Io)?;
        let len = u32::from_le_bytes(hdr[4..8].try_into().unwrap()) as usize;
        if len > MAX_FRAME { return Err(ProxyError::BadReply); }
        let mut body = vec![0u8; len];
        self.stream.read_exact(&mut body).map_err(ProxyError::Io)?;
        let (status, object_id, result) = decode_reply(&body).map_err(|_| ProxyError::BadReply)?;
        if status != ST_OK {
            return Err(ProxyError::Guest {
                status,
                message: String::from_utf8_lossy(&result).into_owned(),
            });
        }
        Ok((object_id, result))
    }
    pub fn ping(&mut self) -> Result<(), ProxyError> { self.call(&Request::Ping).map(|_| ()) }
    pub fn activate(&mut self, type_name: &str) -> Result<u64, ProxyError> {
        Ok(self.call(&Request::Activate { type_name: type_name.into() })?.0)
    }
    pub fn invoke(&mut self, object_id: u64, method: &str, args: &[u8]) -> Result<Vec<u8>, ProxyError> {
        Ok(self.call(&Request::Invoke {
            object_id, method: method.into(), args: args.to_vec(),
        })?.1)
    }
    pub fn release(&mut self, object_id: u64) -> Result<(), ProxyError> {
        self.call(&Request::Release { object_id }).map(|_| ())
    }
}
