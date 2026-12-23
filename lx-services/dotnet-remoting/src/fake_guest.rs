//! Fake guest answerer for container test: stands in for genuine .NET
//! inside the guest (guest/DotNetAnswerer.cs). Reflection-dispatch shape:
//! type registry, object table, method dispatch, exception as status.
//! Unknown type/method/object fails closed. No fake success.
use crate::*;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};

pub struct Answerer {
    objects: HashMap<u64, String>,
    next_id: u64,
}
impl Default for Answerer { fn default() -> Self { Self::new() } }
impl Answerer {
    pub fn new() -> Self { Self { objects: HashMap::new(), next_id: 1 } }

    pub fn handle(&mut self, service: u32, payload: &[u8]) -> Vec<u8> {
        let req = match decode_request(service, payload) {
            Ok(r) => r,
            Err(ProtoError::Oversize) => {
                return encode_reply(ST_OVERSIZE, 0, b"oversize rejected").unwrap()
            }
            Err(_) => return encode_reply(ST_NOT_IMPLEMENTED, 0, b"bad frame").unwrap(),
        };
        match req {
            Request::Ping => encode_reply(ST_OK, 0, b"pong").unwrap(),
            Request::Activate { type_name } => {
                if type_name != "RustyTree.Test.Calculator" {
                    return encode_reply(ST_UNKNOWN_TYPE, 0,
                        format!("unknown type {type_name}").as_bytes()).unwrap();
                }
                let id = self.next_id;
                self.next_id += 1;
                self.objects.insert(id, type_name);
                encode_reply(ST_OK, id, b"").unwrap()
            }
            Request::Invoke { object_id, method, args } => {
                if !self.objects.contains_key(&object_id) {
                    return encode_reply(ST_UNKNOWN_OBJECT, 0, b"unknown object").unwrap();
                }
                match method.as_str() {
                    // Args: two i64 LE. Result: i64 LE. Byte-identical check.
                    "Add" => {
                        if args.len() != 16 {
                            return encode_reply(ST_EXCEPTION, 0,
                                b"ArgumentException: Add wants two i64").unwrap();
                        }
                        let a = i64::from_le_bytes(args[0..8].try_into().unwrap());
                        let b = i64::from_le_bytes(args[8..16].try_into().unwrap());
                        match a.checked_add(b) {
                            Some(v) => encode_reply(ST_OK, object_id, &v.to_le_bytes()).unwrap(),
                            None => encode_reply(ST_EXCEPTION, 0,
                                b"OverflowException").unwrap(),
                        }
                    }
                    "Echo" => encode_reply(ST_OK, object_id, &args).unwrap(),
                    _ => encode_reply(ST_UNKNOWN_METHOD, 0,
                        format!("unknown method {method}").as_bytes()).unwrap(),
                }
            }
            Request::Release { object_id } => {
                if self.objects.remove(&object_id).is_some() {
                    encode_reply(ST_OK, object_id, b"").unwrap()
                } else {
                    encode_reply(ST_UNKNOWN_OBJECT, 0, b"unknown object").unwrap()
                }
            }
        }
    }
}

fn serve_conn(mut stream: UnixStream) {
    let mut answerer = Answerer::new();
    loop {
        let mut hdr = [0u8; 8];
        if stream.read_exact(&mut hdr).is_err() { return; }
        let service = u32::from_le_bytes(hdr[0..4].try_into().unwrap());
        let len = u32::from_le_bytes(hdr[4..8].try_into().unwrap()) as usize;
        if len > MAX_FRAME {
            let reply = encode_reply(ST_OVERSIZE, 0, b"oversize rejected").unwrap();
            let _ = stream.write_all(&frame(service, &reply).unwrap());
            return;
        }
        let mut body = vec![0u8; len];
        if stream.read_exact(&mut body).is_err() { return; }
        let reply = answerer.handle(service, &body);
        if stream.write_all(&frame(service, &reply).unwrap()).is_err() { return; }
    }
}

/// Bind Unix socket (loopback-equivalent, filesystem only), serve one
/// connection on a thread. Returns listener path handle via JoinHandle.
pub fn serve_one(path: std::path::PathBuf) -> std::thread::JoinHandle<()> {
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).expect("bind fake guest socket");
    std::thread::spawn(move || {
        if let Ok((stream, _)) = listener.accept() { serve_conn(stream); }
    })
}
