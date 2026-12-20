//! PAL answers from linked NK crates, per Norns weaver route.
//!
//! The two NK pieces are in and nk-native links the vendored NK
//! lib crates (third_party/, jgarzik/nk @d629c20). This module
//! cuts individual PAL/crossing answers over to those linked
//! crates where semantics match, instead of local reimplementation
//! or guest crossing:
//!
//! - API-set resolve      -> nk-apiset::resolve_default
//! - registry value query -> nk-registry::partial_information
//!   (KEY_VALUE_PARTIAL_INFORMATION marshaling)
//! - SID validation       -> nk-security::valid_sid
//! - object name equality -> nk-rtl::names_equal (full upcase table)
//! - executive UUID/time  -> nk-executive::uuid::version1/timestamp
//!
//! Weaver route per operation (WeaverTable, src/pal.rs):
//! Dirty serves the caller-supplied dirty answer (guest/oracle/
//! legacy local), Clean serves the linked NK crate answer,
//! DualRun computes both, compares value equality, and fails
//! closed on divergence. These operation ids are not on the
//! win32k crossing allowlist, so WeaverTable defaults them to
//! Clean: the cutover is done, dual-run remains available for
//! regression checks, kill_switch routes back to Dirty.
//!
//! Without the nk-native feature the clean side is an honest
//! NotImplemented, never a fake answer.

use crate::pal::{OpRoute, PalError, WeaverTable};

pub const OP_APISET_RESOLVE: u32 = 0x2101;
pub const OP_REGISTRY_PARTIAL: u32 = 0x2102;
pub const OP_SECURITY_SID_VALID: u32 = 0x2103;
pub const OP_OBJECT_NAMES_EQUAL: u32 = 0x2104;
pub const OP_EXECUTIVE_UUID: u32 = 0x2105;

pub const NK_ANSWER_OPS: &[u32] = &[
    OP_APISET_RESOLVE,
    OP_REGISTRY_PARTIAL,
    OP_SECURITY_SID_VALID,
    OP_OBJECT_NAMES_EQUAL,
    OP_EXECUTIVE_UUID,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerSource {
    Dirty,
    Clean,
    DualRunMatch,
}

/// Route one answer. Dirty answer is caller-supplied (guest
/// crossing / oracle / legacy); clean is computed lazily so the
/// Dirty route never pays for or depends on the NK call.
pub(crate) fn routed<T: PartialEq>(
    weaver: &mut WeaverTable,
    op: u32,
    dirty: Option<T>,
    clean: impl FnOnce() -> Result<T, PalError>,
) -> Result<(T, AnswerSource), PalError> {
    match weaver.route_for(op) {
        OpRoute::Dirty => {
            let dirty = dirty.ok_or(PalError::InvalidArgument)?;
            weaver.record_dirty_served();
            Ok((dirty, AnswerSource::Dirty))
        }
        OpRoute::Clean => {
            let clean = clean()?;
            weaver.record_clean_served();
            Ok((clean, AnswerSource::Clean))
        }
        OpRoute::DualRun => {
            let dirty = dirty.ok_or(PalError::InvalidArgument)?;
            let clean = clean()?;
            weaver.dual_run_check(&dirty, &clean)?;
            weaver.record_dual_served();
            Ok((clean, AnswerSource::DualRunMatch))
        }
    }
}

#[cfg(not(feature = "nk-native"))]
fn clean_unavailable<T>() -> Result<T, PalError> {
    Err(PalError::NotImplemented("nk-native feature disabled"))
}

// ------------------------------------------------------------ apiset

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApisetAnswer {
    Host(String),
    EmptyHost,
    Unknown,
}

pub fn apiset_resolve(
    weaver: &mut WeaverTable,
    contract: &str,
    parent: Option<&str>,
    dirty: Option<ApisetAnswer>,
) -> Result<(ApisetAnswer, AnswerSource), PalError> {
    routed(weaver, OP_APISET_RESOLVE, dirty, || {
        #[cfg(feature = "nk-native")]
        {
            Ok(match nk_apiset::resolve_default(contract, parent) {
                nk_apiset::Resolution::Host(h) => ApisetAnswer::Host(h.to_string()),
                nk_apiset::Resolution::EmptyHost => ApisetAnswer::EmptyHost,
                nk_apiset::Resolution::Unknown => ApisetAnswer::Unknown,
            })
        }
        #[cfg(not(feature = "nk-native"))]
        {
            let _ = (contract, parent);
            clean_unavailable()
        }
    })
}

// ------------------------------------------------------------ registry

/// (buffer bytes as written, needed length, fit: 0=all 1=part 2=nothing)
pub type RegistryPartialAnswer = (Vec<u8>, usize, u8);

pub fn registry_partial(
    weaver: &mut WeaverTable,
    kind: u32,
    data: &[u8],
    out_len: usize,
    dirty: Option<RegistryPartialAnswer>,
) -> Result<(RegistryPartialAnswer, AnswerSource), PalError> {
    routed(weaver, OP_REGISTRY_PARTIAL, dirty, || {
        #[cfg(feature = "nk-native")]
        {
            let mut out = vec![0u8; out_len];
            let (fit, needed) = nk_registry::partial_information(kind, data, &mut out);
            let fit = match fit {
                nk_registry::Fit::All => 0,
                nk_registry::Fit::Part => 1,
                nk_registry::Fit::Nothing => 2,
            };
            Ok((out, needed, fit))
        }
        #[cfg(not(feature = "nk-native"))]
        {
            let _ = (kind, data, out_len);
            clean_unavailable()
        }
    })
}

// ------------------------------------------------------------ security

/// Valid SID length in bytes, or None if not a valid SID.
pub fn security_sid_valid(
    weaver: &mut WeaverTable,
    bytes: &[u8],
    dirty: Option<Option<usize>>,
) -> Result<(Option<usize>, AnswerSource), PalError> {
    routed(weaver, OP_SECURITY_SID_VALID, dirty, || {
        #[cfg(feature = "nk-native")]
        {
            Ok(nk_security::valid_sid(bytes))
        }
        #[cfg(not(feature = "nk-native"))]
        {
            let _ = bytes;
            clean_unavailable()
        }
    })
}

// ------------------------------------------------------------ object name

pub fn object_names_equal(
    weaver: &mut WeaverTable,
    a: &[u16],
    b: &[u16],
    dirty: Option<bool>,
) -> Result<(bool, AnswerSource), PalError> {
    routed(weaver, OP_OBJECT_NAMES_EQUAL, dirty, || {
        #[cfg(feature = "nk-native")]
        {
            Ok(nk_rtl::names_equal(a, b))
        }
        #[cfg(not(feature = "nk-native"))]
        {
            let _ = (a, b);
            clean_unavailable()
        }
    })
}

// ------------------------------------------------------------ executive

/// ExUuidCreate shape: version-1 UUID from system time
/// (100 ns units since 1601), clock sequence, node.
pub fn executive_uuid(
    weaver: &mut WeaverTable,
    system_time: u64,
    clock_sequence: u16,
    node: [u8; 6],
    dirty: Option<[u8; 16]>,
) -> Result<([u8; 16], AnswerSource), PalError> {
    routed(weaver, OP_EXECUTIVE_UUID, dirty, || {
        #[cfg(feature = "nk-native")]
        {
            Ok(nk_executive::uuid::version1(
                nk_executive::uuid::timestamp(system_time),
                clock_sequence,
                node,
            ))
        }
        #[cfg(not(feature = "nk-native"))]
        {
            let _ = (system_time, clock_sequence, node);
            clean_unavailable()
        }
    })
}

#[cfg(all(test, feature = "nk-native"))]
mod tests {
    use super::*;

    fn utf16(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn all_ops_default_clean_and_serve_nk() {
        let mut w = WeaverTable::default();
        for op in NK_ANSWER_OPS {
            assert_eq!(w.route_for(*op), OpRoute::Clean, "op {op:#x} cut to Clean");
        }
        // Dirty answers deliberately wrong: Clean route ignores them.
        let (a, src) = apiset_resolve(
            &mut w,
            "ext-ms-win-core-win32k-dxgk-l1-1-0.dll",
            Some("win32k.sys"),
            Some(ApisetAnswer::Unknown),
        )
        .unwrap();
        assert_eq!(a, ApisetAnswer::Host("dxgkrnl.sys".into()));
        assert_eq!(src, AnswerSource::Clean);

        let ((buf, needed, fit), _) =
            registry_partial(&mut w, 1, b"hello", 64, None).unwrap();
        assert_eq!((needed, fit), (17, 0));
        assert_eq!(&buf[12..17], b"hello");

        // S-1-5-18: revision 1, one sub-authority, authority 5, sub 18.
        let sid = [1u8, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0];
        assert_eq!(security_sid_valid(&mut w, &sid, None).unwrap().0, Some(12));
        assert_eq!(security_sid_valid(&mut w, &[9, 9], None).unwrap().0, None);

        assert!(object_names_equal(&mut w, &utf16("\\Device"), &utf16("\\device"), None)
            .unwrap()
            .0);
        assert!(!object_names_equal(&mut w, &utf16("\\Device"), &utf16("\\Driver"), None)
            .unwrap()
            .0);

        let (uuid, _) = executive_uuid(&mut w, 0, 1, [0x02, 0, 0, 0, 0, 1], None).unwrap();
        assert_ne!(uuid, [0u8; 16]);
        assert_eq!(uuid[7] & 0xf0, 0x10, "version 1");
        assert_eq!(w.clean_served(), 7);
        assert_eq!(w.dirty_served(), 0);
    }

    #[test]
    fn dual_run_match_all_ops() {
        let mut w = WeaverTable::default();
        for op in NK_ANSWER_OPS {
            w.set_route(*op, OpRoute::DualRun);
        }
        let (_, s) = apiset_resolve(
            &mut w,
            "ext-ms-win-core-win32k-dxgk-l1-1-0.dll",
            Some("win32k.sys"),
            Some(ApisetAnswer::Host("dxgkrnl.sys".into())),
        )
        .unwrap();
        assert_eq!(s, AnswerSource::DualRunMatch);

        // Dirty registry answer built by hand: header + data.
        let mut expect = vec![0u8; 64];
        expect[4..8].copy_from_slice(&1u32.to_le_bytes());
        expect[8..12].copy_from_slice(&5u32.to_le_bytes());
        expect[12..17].copy_from_slice(b"hello");
        registry_partial(&mut w, 1, b"hello", 64, Some((expect, 17, 0))).unwrap();

        let sid = [1u8, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0];
        security_sid_valid(&mut w, &sid, Some(Some(12))).unwrap();
        object_names_equal(&mut w, &utf16("\\Device"), &utf16("\\DEVICE"), Some(true))
            .unwrap();
        let clean_uuid = nk_executive::uuid::version1(
            nk_executive::uuid::timestamp(12345),
            7,
            [0x02, 1, 2, 3, 4, 5],
        );
        executive_uuid(&mut w, 12345, 7, [0x02, 1, 2, 3, 4, 5], Some(clean_uuid)).unwrap();

        assert_eq!(w.dual_run_matches(), 5);
        assert_eq!(w.dual_served(), 5);
        assert_eq!(w.divergences(), 0);
    }

    #[test]
    fn dual_run_divergence_fails_closed() {
        let mut w = WeaverTable::default();
        w.set_route(OP_APISET_RESOLVE, OpRoute::DualRun);
        let r = apiset_resolve(
            &mut w,
            "ext-ms-win-core-win32k-dxgk-l1-1-0.dll",
            Some("win32k.sys"),
            Some(ApisetAnswer::Host("wrong.sys".into())),
        );
        assert_eq!(r, Err(PalError::Divergence));
        assert_eq!(w.divergences(), 1);
        assert_eq!(w.dual_served(), 0);
    }

    #[test]
    fn dirty_route_and_kill_switch() {
        let mut w = WeaverTable::default();
        w.kill_switch(OP_OBJECT_NAMES_EQUAL);
        assert_eq!(w.route_for(OP_OBJECT_NAMES_EQUAL), OpRoute::Dirty);
        // Dirty answer served as-is even where NK would disagree.
        let (v, src) =
            object_names_equal(&mut w, &utf16("\\A"), &utf16("\\B"), Some(true)).unwrap();
        assert!(v);
        assert_eq!(src, AnswerSource::Dirty);
        assert_eq!(w.dirty_served(), 1);
        // Dirty route without a dirty answer fails closed.
        assert_eq!(
            object_names_equal(&mut w, &utf16("\\A"), &utf16("\\A"), None),
            Err(PalError::InvalidArgument)
        );
    }
}
