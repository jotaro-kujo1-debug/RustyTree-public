//! .NET remoting over the LXCore ring. Direction: HOST asks, GUEST answers.
//! Mono/.NET outside Linux holds transparent proxies; genuine .NET inside
//! the guest executes real classes (WPF/WCF holes, shell objects, COM
//! interop) and returns results/exceptions. Shape follows .NET Remoting /
//! WCF: activate object, invoke method on proxy, release, event callback.
//!
//! Ring service numbers (60-69 free in lx-direct dispatch map; used:
//! 1-5, window 10-15, files 20-27, gpu 30-31, stdio 40-43,
//! registry-deep 50-58, reverse 101-102):
pub const SVC_DOTNET_ACTIVATE: u32 = 60;
pub const SVC_DOTNET_INVOKE: u32 = 61;
pub const SVC_DOTNET_RELEASE: u32 = 62;
pub const SVC_DOTNET_PING: u32 = 63;
/// Reverse channel: guest raises event, host proxy receives callback.
pub const REV_DOTNET_EVENT: u32 = 103;

pub const MAX_NAME: usize = 256;
pub const MAX_ARGS: usize = 65_536;
pub const MAX_FRAME: usize = MAX_ARGS + 1024;

pub const ST_OK: u32 = 0;
pub const ST_UNKNOWN_TYPE: u32 = 1;
pub const ST_UNKNOWN_METHOD: u32 = 2;
pub const ST_UNKNOWN_OBJECT: u32 = 3;
pub const ST_OVERSIZE: u32 = 4;
pub const ST_EXCEPTION: u32 = 5;
pub const ST_NOT_IMPLEMENTED: u32 = 6;

#[derive(Debug, PartialEq)]
pub enum ProtoError { Oversize, Truncated, BadUtf8 }

fn put_str(out: &mut Vec<u8>, s: &str) -> Result<(), ProtoError> {
    if s.len() > MAX_NAME { return Err(ProtoError::Oversize); }
    out.extend_from_slice(&(s.len() as u32).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
    Ok(())
}
fn put_bytes(out: &mut Vec<u8>, b: &[u8]) -> Result<(), ProtoError> {
    if b.len() > MAX_ARGS { return Err(ProtoError::Oversize); }
    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    out.extend_from_slice(b);
    Ok(())
}
struct Rd<'a> { buf: &'a [u8], pos: usize }
impl<'a> Rd<'a> {
    fn u32(&mut self) -> Result<u32, ProtoError> {
        let s = self.buf.get(self.pos..self.pos + 4).ok_or(ProtoError::Truncated)?;
        self.pos += 4;
        Ok(u32::from_le_bytes(s.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, ProtoError> {
        let s = self.buf.get(self.pos..self.pos + 8).ok_or(ProtoError::Truncated)?;
        self.pos += 8;
        Ok(u64::from_le_bytes(s.try_into().unwrap()))
    }
    fn bytes(&mut self, max: usize) -> Result<&'a [u8], ProtoError> {
        let n = self.u32()? as usize;
        if n > max { return Err(ProtoError::Oversize); }
        let s = self.buf.get(self.pos..self.pos + n).ok_or(ProtoError::Truncated)?;
        self.pos += n;
        Ok(s)
    }
    fn string(&mut self) -> Result<String, ProtoError> {
        String::from_utf8(self.bytes(MAX_NAME)?.to_vec()).map_err(|_| ProtoError::BadUtf8)
    }
}

/// Frame: service u32 LE, payload_len u32 LE, payload. Oversize rejected.
pub fn frame(service: u32, payload: &[u8]) -> Result<Vec<u8>, ProtoError> {
    if payload.len() > MAX_FRAME { return Err(ProtoError::Oversize); }
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(&service.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

#[derive(Debug, PartialEq)]
pub enum Request {
    Activate { type_name: String },
    Invoke { object_id: u64, method: String, args: Vec<u8> },
    Release { object_id: u64 },
    Ping,
}

pub fn encode_request(req: &Request) -> Result<(u32, Vec<u8>), ProtoError> {
    let mut p = Vec::new();
    let svc = match req {
        Request::Activate { type_name } => { put_str(&mut p, type_name)?; SVC_DOTNET_ACTIVATE }
        Request::Invoke { object_id, method, args } => {
            p.extend_from_slice(&object_id.to_le_bytes());
            put_str(&mut p, method)?;
            put_bytes(&mut p, args)?;
            SVC_DOTNET_INVOKE
        }
        Request::Release { object_id } => {
            p.extend_from_slice(&object_id.to_le_bytes());
            SVC_DOTNET_RELEASE
        }
        Request::Ping => SVC_DOTNET_PING,
    };
    Ok((svc, p))
}

pub fn decode_request(service: u32, payload: &[u8]) -> Result<Request, ProtoError> {
    let mut r = Rd { buf: payload, pos: 0 };
    Ok(match service {
        SVC_DOTNET_ACTIVATE => Request::Activate { type_name: r.string()? },
        SVC_DOTNET_INVOKE => Request::Invoke {
            object_id: r.u64()?, method: r.string()?,
            args: r.bytes(MAX_ARGS)?.to_vec(),
        },
        SVC_DOTNET_RELEASE => Request::Release { object_id: r.u64()? },
        SVC_DOTNET_PING => Request::Ping,
        _ => return Err(ProtoError::Truncated),
    })
}

/// Reply payload: status u32, object_id u64, result bytes (or exception text).
pub fn encode_reply(status: u32, object_id: u64, result: &[u8]) -> Result<Vec<u8>, ProtoError> {
    let mut p = Vec::new();
    p.extend_from_slice(&status.to_le_bytes());
    p.extend_from_slice(&object_id.to_le_bytes());
    put_bytes(&mut p, result)?;
    Ok(p)
}
pub fn decode_reply(payload: &[u8]) -> Result<(u32, u64, Vec<u8>), ProtoError> {
    let mut r = Rd { buf: payload, pos: 0 };
    Ok((r.u32()?, r.u64()?, r.bytes(MAX_ARGS)?.to_vec()))
}

/// Reverse event frame payload: object_id u64, event name, args bytes.
pub fn encode_event(object_id: u64, name: &str, args: &[u8]) -> Result<Vec<u8>, ProtoError> {
    let mut p = Vec::new();
    p.extend_from_slice(&object_id.to_le_bytes());
    put_str(&mut p, name)?;
    put_bytes(&mut p, args)?;
    Ok(p)
}
pub fn decode_event(payload: &[u8]) -> Result<(u64, String, Vec<u8>), ProtoError> {
    let mut r = Rd { buf: payload, pos: 0 };
    Ok((r.u64()?, r.string()?, r.bytes(MAX_ARGS)?.to_vec()))
}

pub mod host;
pub mod fake_guest;
