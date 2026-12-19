// GENERATED from schema/arm.capnp by codegen.py - do not edit

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum Door {
    RegistryQuery = 0,
    WinlogonShell = 1,
    WinlogonUserinit = 2,
    HelpPaneClsid = 3,
}
impl Door { pub fn from_u16(v:u16)->Option<Self>{ match v { 0=>Some(Door::RegistryQuery), 1=>Some(Door::WinlogonShell), 2=>Some(Door::WinlogonUserinit), 3=>Some(Door::HelpPaneClsid), _=>None } } }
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
