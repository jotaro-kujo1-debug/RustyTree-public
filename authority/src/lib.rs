//! Standalone NT authority: NK big-three structs/semantics only.
//! Not whole NK kernel. Wine 10.16 base noted (first fast NTSync).
//! Registry: viva_uefi_regf. Security descriptor: windows_sddl.
//! Token/session shapes: local Token/Session below. The vmi_os_windows
//! WindowsToken/WindowsSession/WindowsSid reference shapes sit behind
//! the `vmi-shapes` feature, off by default: that crate drags a TLS
//! download stack into the staticlib Wine links against.

pub mod access_check;
pub mod arm;
pub mod bottle;
pub mod bottle_ext;
pub mod donor_checkpoint;
pub mod donor_compat;
pub mod donor_ipc_trace;
pub mod donor_kernel;
pub mod donor_shell;
pub mod donor_input;
pub mod donor_neko_qpc;
pub mod donor_graphics;
pub mod donor_pe;
pub mod donor_sync;
pub mod donor_identity;
pub mod donor_profile;
pub mod donor_slice;
pub mod donor_object;
pub mod donor_registry;
pub mod donor_file;
pub mod donor_session;
pub mod donor_token;
pub mod donor_access;
pub mod donor_system;
pub mod donor_arm;
pub mod donor_topo;
pub mod donor_ivy;
pub mod donor_oracle;
pub mod donor_bottle;
pub mod donor_hub;
pub mod donor_brain;
pub mod brain;
pub mod hub;
pub mod linux_boss;
pub mod automation;
pub mod ivy;
pub mod oracle;
pub mod registry_authority;
pub mod system;
pub mod topology;

pub use viva_uefi_regf as registry;
pub use windows_sddl as sddl;
#[cfg(feature = "vmi-shapes")]
pub use vmi_os_windows as vmi;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token { pub session: u32, pub integrity_rid: u32, pub epoch: u64 }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session { pub id: u32, pub principal_bound: bool }

impl Token {
    pub fn nk_proven() -> Self { Self { session: 1, integrity_rid: 16384, epoch: 1 } }
    pub fn finish(&self, verdict_allow: bool) -> u32 {
        if self.session == 0 { return 0xC000_0022; }
        if verdict_allow { 0 } else { 0xC000_0002 }
    }
}

pub fn parse_security_descriptor(bytes: &[u8]) -> Result<windows_sddl::SecurityDescriptor, String> {
    windows_sddl::parse(bytes).map_err(|e| format!("{e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn token_session1_integrity16384() {
        let t = Token::nk_proven();
        assert_eq!(t.session, 1); assert_eq!(t.integrity_rid, 16384);
        assert_eq!(t.finish(true), 0);
        assert_eq!(Token{session:0,integrity_rid:0,epoch:1}.finish(true), 0xC000_0022);
    }
    #[test] fn registry_read_write() {
        let mut hive = registry::Hive::new_empty("SOFTWARE").unwrap();
        hive.set_value(r"RustyTree", "Integrity", registry::RegValue::Dword(16384)).unwrap();
        match hive.get_value(r"RustyTree", "Integrity").unwrap() {
            registry::RegValue::Dword(v) => assert_eq!(v, 16384),
            other => panic!("wrong value {other:?}"),
        }
        let bytes = hive.to_bytes();
        assert_eq!(&bytes[0..4], b"regf");
    }
    #[test] fn sddl_rejects_garbage() {
        assert!(parse_security_descriptor(&[0u8; 4]).is_err());
    }
    #[cfg(feature = "vmi-shapes")]
    #[test] fn vmi_linked() { let _ = std::any::type_name::<vmi::WindowsTokenType>(); }
}
