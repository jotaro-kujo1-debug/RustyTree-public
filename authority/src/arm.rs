//! Wine 10.16 arm interface: Wine executes, authority answers.
//!
//! Wake rule (Mikal, 2026-12-17): arms wake ONLY at
//! STATUS_NOT_IMPLEMENTED (0xC0000002). Half-working FIXME paths stay
//! in Wine untouched — their status passes through byte-for-byte.
//! Session 0 fails closed. Unknown call classes answer honest
//! STATUS_NOT_IMPLEMENTED, never a zero-filled success.

use crate::{registry, Session, Token};

pub const STATUS_SUCCESS: u32 = 0x0000_0000;
pub const STATUS_NOT_IMPLEMENTED: u32 = 0xC000_0002;
pub const STATUS_ACCESS_DENIED: u32 = 0xC000_0022;
pub const STATUS_BUFFER_TOO_SMALL: u32 = 0xC000_0023;
pub const STATUS_OBJECT_NAME_NOT_FOUND: u32 = 0xC000_0034;

/// TOKEN_USER (16 bytes with alignment) + SID S-1-5-21-0-0-0-1000
/// (8-byte header + 5 subauthorities * 4 = 28 bytes).
pub const TOKEN_USER_REQUIRED: u32 = 44;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArmCall {
    TokenIdentity { buffer_len: u32 },
    SessionQuery,
    RegistryGet { key: String, value: String },
    RegistrySet { key: String, value: String, dword: u32 },
    Unknown(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArmReply {
    pub ntstatus: u32,
    pub required_len: u32,
    pub session: u32,
    pub integrity_rid: u32,
    pub dword: Option<u32>,
}

impl ArmReply {
    fn bare(ntstatus: u32) -> Self {
        Self { ntstatus, required_len: 0, session: 0, integrity_rid: 0, dword: None }
    }
}

/// The local authority the Wine arm calls. NK big-three only:
/// token, session, registry. No guest, no serial round trip.
pub struct Authority {
    pub token: Token,
    pub session: Session,
    hive: registry::Hive,
}

impl Authority {
    pub fn nk_proven() -> Self {
        Self {
            token: Token::nk_proven(),
            session: Session { id: 1, principal_bound: true },
            hive: registry::Hive::new_empty("SOFTWARE")
                .expect("empty SOFTWARE hive"),
        }
    }

    /// Dispatch one Wine arm call. `wine_status` is what Wine's
    /// ntdll path returned; anything but STATUS_NOT_IMPLEMENTED
    /// is Wine's answer and passes through untouched.
    pub fn dispatch(&mut self, wine_status: u32, call: ArmCall) -> ArmReply {
        if wine_status != STATUS_NOT_IMPLEMENTED {
            return ArmReply::bare(wine_status);
        }
        if self.token.session == 0 || !self.session.principal_bound {
            return ArmReply::bare(STATUS_ACCESS_DENIED);
        }
        match call {
            ArmCall::TokenIdentity { buffer_len } => {
                let mut reply = ArmReply::bare(STATUS_SUCCESS);
                reply.required_len = TOKEN_USER_REQUIRED;
                reply.session = self.token.session;
                reply.integrity_rid = self.token.integrity_rid;
                if buffer_len < TOKEN_USER_REQUIRED {
                    reply.ntstatus = STATUS_BUFFER_TOO_SMALL;
                }
                reply
            }
            ArmCall::SessionQuery => {
                let mut reply = ArmReply::bare(STATUS_SUCCESS);
                reply.session = self.session.id;
                reply.integrity_rid = self.token.integrity_rid;
                reply
            }
            ArmCall::RegistryGet { key, value } => {
                match self.hive.get_value(&key, &value) {
                    Ok(registry::RegValue::Dword(dword)) => {
                        let mut reply = ArmReply::bare(STATUS_SUCCESS);
                        reply.dword = Some(dword);
                        reply
                    }
                    Ok(_) => ArmReply::bare(STATUS_NOT_IMPLEMENTED),
                    Err(_) => ArmReply::bare(STATUS_OBJECT_NAME_NOT_FOUND),
                }
            }
            ArmCall::RegistrySet { key, value, dword } => {
                match self.hive.set_value(&key, &value, registry::RegValue::Dword(dword)) {
                    Ok(()) => ArmReply::bare(STATUS_SUCCESS),
                    Err(_) => ArmReply::bare(STATUS_ACCESS_DENIED),
                }
            }
            ArmCall::Unknown(_) => ArmReply::bare(STATUS_NOT_IMPLEMENTED),
        }
    }
}

/// C ABI for the Wine 10.16 ntdll unix side. See
/// `authority/include/rustytree_arm.h`.
#[no_mangle]
pub extern "C" fn rustytree_arm_wakes(wine_status: u32) -> i32 {
    i32::from(wine_status == STATUS_NOT_IMPLEMENTED)
}

/// # Safety
/// `out_required`, `out_session`, `out_integrity` must be null or
/// point to writable u32s.
#[no_mangle]
pub unsafe extern "C" fn rustytree_arm_token_identity(
    wine_status: u32,
    session: u32,
    integrity_rid: u32,
    buffer_len: u32,
    out_required: *mut u32,
    out_session: *mut u32,
    out_integrity: *mut u32,
) -> u32 {
    let mut authority = Authority::nk_proven();
    authority.token.session = session;
    authority.token.integrity_rid = integrity_rid;
    authority.session.id = session;
    authority.session.principal_bound = session != 0;
    let reply = authority.dispatch(wine_status, ArmCall::TokenIdentity { buffer_len });
    unsafe {
        if !out_required.is_null() { *out_required = reply.required_len; }
        if !out_session.is_null() { *out_session = reply.session; }
        if !out_integrity.is_null() { *out_integrity = reply.integrity_rid; }
    }
    reply.ntstatus
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_not_implemented_wakes() {
        let mut auth = Authority::nk_proven();
        // Wine answered (success or half-working FIXME status): passthrough.
        assert_eq!(auth.dispatch(0, ArmCall::SessionQuery).ntstatus, 0);
        assert_eq!(auth.dispatch(0xC000_0022, ArmCall::SessionQuery).ntstatus, 0xC000_0022);
        assert_eq!(rustytree_arm_wakes(STATUS_NOT_IMPLEMENTED), 1);
        assert_eq!(rustytree_arm_wakes(0), 0);
    }

    #[test]
    fn token_identity_session1_integrity16384() {
        let mut auth = Authority::nk_proven();
        let reply = auth.dispatch(
            STATUS_NOT_IMPLEMENTED,
            ArmCall::TokenIdentity { buffer_len: TOKEN_USER_REQUIRED },
        );
        assert_eq!(reply.ntstatus, STATUS_SUCCESS);
        assert_eq!(reply.session, 1);
        assert_eq!(reply.integrity_rid, 16384);
        assert_eq!(reply.required_len, TOKEN_USER_REQUIRED);
    }

    #[test]
    fn token_identity_small_buffer_reports_required() {
        let mut auth = Authority::nk_proven();
        let reply = auth.dispatch(
            STATUS_NOT_IMPLEMENTED,
            ArmCall::TokenIdentity { buffer_len: 8 },
        );
        assert_eq!(reply.ntstatus, STATUS_BUFFER_TOO_SMALL);
        assert_eq!(reply.required_len, TOKEN_USER_REQUIRED);
    }

    #[test]
    fn session_zero_fails_closed() {
        let mut auth = Authority::nk_proven();
        auth.token.session = 0;
        auth.session = Session { id: 0, principal_bound: false };
        assert_eq!(
            auth.dispatch(STATUS_NOT_IMPLEMENTED, ArmCall::SessionQuery).ntstatus,
            STATUS_ACCESS_DENIED
        );
    }

    #[test]
    fn registry_set_get_roundtrip_and_missing() {
        let mut auth = Authority::nk_proven();
        let set = auth.dispatch(
            STATUS_NOT_IMPLEMENTED,
            ArmCall::RegistrySet {
                key: "RustyTree".into(),
                value: "Integrity".into(),
                dword: 16384,
            },
        );
        assert_eq!(set.ntstatus, STATUS_SUCCESS);
        let get = auth.dispatch(
            STATUS_NOT_IMPLEMENTED,
            ArmCall::RegistryGet { key: "RustyTree".into(), value: "Integrity".into() },
        );
        assert_eq!(get.ntstatus, STATUS_SUCCESS);
        assert_eq!(get.dword, Some(16384));
        let missing = auth.dispatch(
            STATUS_NOT_IMPLEMENTED,
            ArmCall::RegistryGet { key: "RustyTree".into(), value: "Nope".into() },
        );
        assert_eq!(missing.ntstatus, STATUS_OBJECT_NAME_NOT_FOUND);
    }

    #[test]
    fn unknown_call_honest_not_implemented() {
        let mut auth = Authority::nk_proven();
        assert_eq!(
            auth.dispatch(STATUS_NOT_IMPLEMENTED, ArmCall::Unknown(0x9999)).ntstatus,
            STATUS_NOT_IMPLEMENTED
        );
    }

    #[test]
    fn c_abi_token_identity() {
        let (mut required, mut session, mut integrity) = (0u32, 0u32, 0u32);
        let status = unsafe {
            rustytree_arm_token_identity(
                STATUS_NOT_IMPLEMENTED, 1, 16384, TOKEN_USER_REQUIRED,
                &mut required, &mut session, &mut integrity,
            )
        };
        assert_eq!(status, STATUS_SUCCESS);
        assert_eq!((required, session, integrity), (TOKEN_USER_REQUIRED, 1, 16384));
        // Wine already answered: C ABI passes Wine's status through.
        let status = unsafe {
            rustytree_arm_token_identity(0, 1, 16384, 0, &mut required, &mut session, &mut integrity)
        };
        assert_eq!(status, 0);
    }
}
