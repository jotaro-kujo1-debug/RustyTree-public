#!/usr/bin/env python3
"""Generate all boundary bindings from schema/arm.capnp.

Wire format (Cap'n Proto-style segment framing, documented subset):
  segment table: u32 segment_count-1=0, u32 segment_words
  segment: 'RTAR' magic, u16 version=1, u16 door, u64 seq, u64 epoch,
           u32 name_len, u32 payload_len, name, payload, sha256[32]
All little-endian. This is NOT full Cap'n Proto serialization (no capnp
lib in container); schema is real .capnp, framing is the segment-table
shape so a capnp runtime can replace encode/decode without schema change.
"""
import hashlib, pathlib, re, struct
ROOT = pathlib.Path(__file__).parent
schema = (ROOT/"schema/arm.capnp").read_text()
doors = re.findall(r"^\s+(\w+)\s+@(\d+);", schema, re.M)
assert doors, "no doors parsed"
GEN = ROOT/"gen"; GEN.mkdir(exist_ok=True)
hdr = "// GENERATED from schema/arm.capnp by codegen.py - do not edit\n"

# --- Rust core (compiles standalone, no deps) ---
variants = "\n".join(f"    {d[0][0].upper()+d[0][1:]} = {d[1]}," for d in doors)
(GEN/"arm.rs").write_text(hdr + f'''
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum Door {{
{variants}
}}
impl Door {{ pub fn from_u16(v:u16)->Option<Self>{{ match v {{ ''' +
" ".join(f"{d[1]}=>Some(Door::{d[0][0].upper()+d[0][1:]})," for d in doors) +
''' _=>None } } }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arm { pub seq:u64, pub epoch:u64, pub door:Door,
                 pub name:String, pub payload:Vec<u8>, pub sha256:[u8;32] }
pub fn encode(a:&Arm)->Vec<u8>{
    let seg_len = 4+2+2+8+8+4+4 + a.name.len() + a.payload.len() + 32;
    let words = (seg_len + 7) / 8;
    let mut out = Vec::with_capacity(8 + words*8);
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(words as u32).to_le_bytes());
    out.extend_from_slice(b"RTAR");
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(a.door as u16).to_le_bytes());
    out.extend_from_slice(&a.seq.to_le_bytes());
    out.extend_from_slice(&a.epoch.to_le_bytes());
    out.extend_from_slice(&(a.name.len() as u32).to_le_bytes());
    out.extend_from_slice(&(a.payload.len() as u32).to_le_bytes());
    out.extend_from_slice(a.name.as_bytes());
    out.extend_from_slice(&a.payload);
    out.extend_from_slice(&a.sha256);
    out.resize(8 + words*8, 0);
    out
}
pub fn decode(b:&[u8])->Option<Arm>{
    if b.len()<8 || u32::from_le_bytes(b[0..4].try_into().ok()?)!=0 { return None; }
    let words = u32::from_le_bytes(b[4..8].try_into().ok()?) as usize;
    let s = b.get(8..8+words*8)?;
    if &s[0..4]!=b"RTAR" || u16::from_le_bytes(s[4..6].try_into().ok()?)!=1 { return None; }
    let door = Door::from_u16(u16::from_le_bytes(s[6..8].try_into().ok()?))?;
    let seq = u64::from_le_bytes(s[8..16].try_into().ok()?);
    let epoch = u64::from_le_bytes(s[16..24].try_into().ok()?);
    let nl = u32::from_le_bytes(s[24..28].try_into().ok()?) as usize;
    let pl = u32::from_le_bytes(s[28..32].try_into().ok()?) as usize;
    if nl>4096 || pl>1_000_000 || 32+nl+pl+32 > s.len() { return None; }
    let name = String::from_utf8(s[32..32+nl].to_vec()).ok()?;
    let payload = s[32+nl..32+nl+pl].to_vec();
    let mut sha256=[0u8;32]; sha256.copy_from_slice(&s[32+nl+pl..32+nl+pl+32]);
    Some(Arm{seq,epoch,door,name,payload,sha256})
}
#[cfg(test)] mod tests { use super::*;
  #[test] fn roundtrip_and_golden(){
    let a=Arm{seq:7,epoch:1,door:Door::WinlogonShell,name:"Shell".into(),
              payload:b"explorer.exe".to_vec(),sha256:[0xab;32]};
    let enc=encode(&a);
    assert_eq!(decode(&enc).unwrap(), a);
    println!("GOLDEN {}", enc.iter().map(|x|format!("{x:02x}")).collect::<String>());
    assert!(decode(&enc[..10]).is_none());
  } }
''')

# --- CXX-Qt bridge (generated source; needs cxx-qt crate + Qt to build) ---
(GEN/"arm_cxxqt.rs").write_text(hdr + '''
// Build with cxx-qt when Qt dev present; not compiled in container proof.
#[cxx_qt::bridge]
mod ffi {
    unsafe extern "C++" { include!("arm_qt.h"); type ArmCarrier; }
    extern "RustQt" {
        #[qobject] #[qml_element] type ArmBridge = super::ArmBridgeRust;
        #[qinvokable] fn send_arm(self: Pin<&mut ArmBridge>, door: u16, name: &QString) -> bool;
    }
}
''')
(GEN/"arm_qt.h").write_text(hdr.replace("//","//") + '''
#pragma once
#include <cstdint>
#include <cstring>
// Qt-independent core so g++ -fsyntax-only proves the header shape;
// real build wraps this in QObject with Q_INVOKABLE sendArm().
struct ArmHeader { char magic[4]; uint16_t version; uint16_t door;
                   uint64_t seq; uint64_t epoch; uint32_t name_len; uint32_t payload_len; };
static_assert(sizeof(ArmHeader) == 32, "arm header layout");
''')

# --- PyO3 binding (generated source; needs pyo3 crate) ---
(GEN/"arm_pyo3.rs").write_text(hdr + '''
// Build with pyo3 when crate available; Python mirror gen/arm.py runs proof.
use pyo3::prelude::*;
#[pyfunction] fn encode_arm(seq:u64, epoch:u64, door:u16, name:&str, payload:&[u8]) -> PyResult<Vec<u8>> {
    let d = crate::arm::Door::from_u16(door).ok_or_else(|| pyo3::exceptions::PyValueError::new_err("bad door"))?;
    Ok(crate::arm::encode(&crate::arm::Arm{seq,epoch,door:d,name:name.into(),payload:payload.to_vec(),sha256:[0;32]}))
}
#[pymodule] fn rt_arm(m:&Bound<'_,PyModule>)->PyResult<()>{ m.add_function(wrap_pyfunction!(encode_arm,m)?) }
''')

# --- napi-rs binding + TS types (generated; needs napi crate + node) ---
(GEN/"arm_napi.rs").write_text(hdr + '''
// Build with napi-rs when crate+node available; gen/arm.js mirrors wire.
use napi_derive::napi;
#[napi] pub fn encode_arm(seq:u32, epoch:u32, door:u16, name:String, payload:Buffer) -> Buffer {
    let d = crate::arm::Door::from_u16(door).unwrap_or(crate::arm::Door::RegistryQuery);
    crate::arm::encode(&crate::arm::Arm{seq:seq as u64,epoch:epoch as u64,door:d,name,payload:payload.to_vec(),sha256:[0;32]}).into()
}
''')
(GEN/"arm.d.ts").write_text(hdr + "export declare function encodeArm(seq:number,epoch:number,door:number,name:string,payload:Buffer):Buffer;\n")

# --- Python mirror (runnable proof) ---
door_py = ", ".join(f'"{d[0]}": {d[1]}' for d in doors)
(GEN/"arm.py").write_text(hdr.replace("//","#") + f'''
import hashlib, struct
DOORS = {{{door_py}}}
def arm_hash(door, name, payload):
    return hashlib.sha256(struct.pack("<H", door) + name.encode() + b"\\0" + payload).digest()
def encode(seq, epoch, door, name, payload):
    sha = arm_hash(door, name, payload)
    seg = b"RTAR" + struct.pack("<HHQQII", 1, door, seq, epoch, len(name), len(payload)) + name.encode() + payload + sha
    words = (len(seg) + 7) // 8
    return struct.pack("<II", 0, words) + seg.ljust(words*8, b"\\0")
def decode(b):
    if len(b) < 8: return None
    cnt, words = struct.unpack_from("<II", b)
    if cnt != 0 or len(b) < 8 + words*8: return None
    s = b[8:8+words*8]
    if s[:4] != b"RTAR": return None
    ver, door, seq, epoch, nl, pl = struct.unpack_from("<HHQQII", s, 4)
    if ver != 1 or door not in DOORS.values() or nl > 4096 or pl > 1000000: return None
    if 32 + nl + pl + 32 > len(s): return None
    name = s[32:32+nl].decode(); payload = s[32+nl:32+nl+pl]; sha = s[32+nl+pl:32+nl+pl+32]
    if arm_hash(door, name, payload) != sha: return None  # fail closed
    return dict(seq=seq, epoch=epoch, door=door, name=name, payload=payload)
''')

# --- JS mirror (generated; no node in container, not run) ---
(GEN/"arm.js").write_text(hdr + '''
// Mirror of gen/arm.py wire format. Not run: no node in container.
export function encodeArm(seq, epoch, door, name, payload, sha256) {
  const nameB = Buffer.from(name);
  const segLen = 32 + nameB.length + payload.length + 32;
  const words = Math.ceil(segLen / 8);
  const out = Buffer.alloc(8 + words * 8);
  out.writeUInt32LE(0, 0); out.writeUInt32LE(words, 4);
  out.write("RTAR", 8); out.writeUInt16LE(1, 12); out.writeUInt16LE(door, 14);
  out.writeBigUInt64LE(BigInt(seq), 16); out.writeBigUInt64LE(BigInt(epoch), 24);
  out.writeUInt32LE(nameB.length, 32); out.writeUInt32LE(payload.length, 36);
  nameB.copy(out, 40); payload.copy(out, 40 + nameB.length);
  sha256.copy(out, 40 + nameB.length + payload.length);
  return out;
}
''')
print("generated:", sorted(p.name for p in GEN.iterdir()))
