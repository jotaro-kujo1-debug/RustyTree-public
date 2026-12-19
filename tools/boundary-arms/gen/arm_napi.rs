// GENERATED from schema/arm.capnp by codegen.py - do not edit

// Build with napi-rs when crate+node available; gen/arm.js mirrors wire.
use napi_derive::napi;
#[napi] pub fn encode_arm(seq:u32, epoch:u32, door:u16, name:String, payload:Buffer) -> Buffer {
    let d = crate::arm::Door::from_u16(door).unwrap_or(crate::arm::Door::RegistryQuery);
    crate::arm::encode(&crate::arm::Arm{seq:seq as u64,epoch:epoch as u64,door:d,name,payload:payload.to_vec(),sha256:[0;32]}).into()
}
