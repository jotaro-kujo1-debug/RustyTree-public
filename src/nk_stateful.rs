//! Stateful NK answers cut over per Norns weaver route.
//!
//! Slice after the five pure ops (src/nk_answers.rs, 77ad479):
//! answers that need live NK state held across calls, served by
//! the linked vendored NK crates instead of guest crossing or
//! local reimplementation:
//!
//! - live hive open/query   -> nk-registry::Hive (root/open/value)
//! - token/SID construction -> nk-security::token::Token::system,
//!   nk-security::Sid::new
//! - ALPC message roundtrip -> nk-alpc::Engine (connection port,
//!   connect/accept, request, reply; sequence state persists)
//! - object directory       -> nk-object::tree::Tree (directories,
//!   objects, symbolic links, lookup with remainder)
//!
//! State lives in [`NkState`], owned by the caller (the PAL /
//! translator), never in globals. Weaver route per operation:
//! Dirty serves the caller-supplied dirty answer, Clean serves
//! the linked NK answer, DualRun computes both and fails closed
//! on divergence. Op ids are not on the win32k crossing
//! allowlist, so WeaverTable defaults them to Clean; kill_switch
//! routes back to Dirty. Counters record every route.
//!
//! Without the nk-native feature the clean side and the seed
//! helpers are honest NotImplemented, never fake answers.

use crate::nk_answers::{AnswerSource, routed};
use crate::pal::{PalError, WeaverTable};

pub const OP_HIVE_QUERY: u32 = 0x2201;
pub const OP_TOKEN_SYSTEM: u32 = 0x2202;
pub const OP_SID_BUILD: u32 = 0x2203;
pub const OP_ALPC_ROUNDTRIP: u32 = 0x2204;
pub const OP_OBJECT_LOOKUP: u32 = 0x2205;

pub const NK_STATEFUL_OPS: &[u32] = &[
    OP_HIVE_QUERY,
    OP_TOKEN_SYSTEM,
    OP_SID_BUILD,
    OP_ALPC_ROUNDTRIP,
    OP_OBJECT_LOOKUP,
];

/// Live NK state: one hive, one token, one ALPC engine with its
/// connected ports, one object namespace tree.
pub struct NkState {
    #[cfg(feature = "nk-native")]
    hive: nk_registry::Hive,
    #[cfg(feature = "nk-native")]
    token: Option<nk_security::token::Token>,
    #[cfg(feature = "nk-native")]
    alpc: nk_alpc::Engine,
    #[cfg(feature = "nk-native")]
    alpc_ports: Option<(nk_alpc::PortId, nk_alpc::PortId, nk_alpc::PortId)>,
    #[cfg(feature = "nk-native")]
    objects: nk_object::tree::Tree<u32>,
}

impl Default for NkState {
    fn default() -> Self {
        Self {
            #[cfg(feature = "nk-native")]
            hive: nk_registry::Hive::new(),
            #[cfg(feature = "nk-native")]
            token: None,
            #[cfg(feature = "nk-native")]
            alpc: nk_alpc::Engine::new(),
            #[cfg(feature = "nk-native")]
            alpc_ports: None,
            #[cfg(feature = "nk-native")]
            objects: nk_object::tree::Tree::new(),
        }
    }
}

impl NkState {
    pub fn new() -> Self {
        Self::default()
    }
}

#[cfg(not(feature = "nk-native"))]
fn clean_unavailable<T>() -> Result<T, PalError> {
    Err(PalError::NotImplemented("nk-native feature disabled"))
}

#[cfg(feature = "nk-native")]
fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

// ------------------------------------------------------------ hive

/// Seed a value into the live hive, creating key components as
/// needed (Hive::create only creates the last component).
pub fn hive_seed(
    state: &mut NkState,
    key_path: &str,
    value_name: &str,
    kind: u32,
    data: &[u8],
) -> Result<(), PalError> {
    #[cfg(feature = "nk-native")]
    {
        let root = state.hive.root().map_err(|_| PalError::InvalidArgument)?;
        let mut key = root;
        let mut prefix = String::new();
        for part in key_path.split('\\').filter(|p| !p.is_empty()) {
            if !prefix.is_empty() {
                prefix.push('\\');
            }
            prefix.push_str(part);
            key = state
                .hive
                .create(root, &w(&prefix))
                .map_err(|_| PalError::InvalidArgument)?
                .0;
        }
        state
            .hive
            .set_value(key, &w(value_name), kind, data)
            .map_err(|_| PalError::InvalidArgument)
    }
    #[cfg(not(feature = "nk-native"))]
    {
        let _ = (state, key_path, value_name, kind, data);
        clean_unavailable()
    }
}

/// (value kind, data) or None if key/value absent in live hive.
pub type HiveQueryAnswer = Option<(u32, Vec<u8>)>;

pub fn hive_query(
    weaver: &mut WeaverTable,
    state: &mut NkState,
    key_path: &str,
    value_name: &str,
    dirty: Option<HiveQueryAnswer>,
) -> Result<(HiveQueryAnswer, AnswerSource), PalError> {
    routed(weaver, OP_HIVE_QUERY, dirty, || {
        #[cfg(feature = "nk-native")]
        {
            let root = state.hive.root().map_err(|_| PalError::InvalidArgument)?;
            let key = match state.hive.open(root, &w(key_path)) {
                Ok(k) => k,
                Err(_) => return Ok(None),
            };
            Ok(match state.hive.value(key, &w(value_name)) {
                Ok((_name, kind, data)) => Some((kind, data.to_vec())),
                Err(_) => None,
            })
        }
        #[cfg(not(feature = "nk-native"))]
        {
            let _ = (state, key_path, value_name);
            clean_unavailable()
        }
    })
}

// ------------------------------------------------------------ token / SID

/// (user SID, owner SID, group count, privilege count,
/// integrity RID, session id) of the stored SYSTEM token.
pub type TokenAnswer = (Vec<u8>, Vec<u8>, usize, usize, u32, u32);

pub fn token_system(
    weaver: &mut WeaverTable,
    state: &mut NkState,
    dirty: Option<TokenAnswer>,
) -> Result<(TokenAnswer, AnswerSource), PalError> {
    routed(weaver, OP_TOKEN_SYSTEM, dirty, || {
        #[cfg(feature = "nk-native")]
        {
            let token = state
                .token
                .get_or_insert_with(nk_security::token::Token::system);
            Ok((
                token.user.sid.as_bytes().to_vec(),
                token.owner.as_bytes().to_vec(),
                token.groups.len(),
                token.privileges.len(),
                token.integrity_level(),
                token.session_id,
            ))
        }
        #[cfg(not(feature = "nk-native"))]
        {
            let _ = state;
            clean_unavailable()
        }
    })
}

/// SID wire bytes, or None for >15 sub-authorities.
pub fn sid_build(
    weaver: &mut WeaverTable,
    authority: u8,
    sub_authorities: &[u32],
    dirty: Option<Option<Vec<u8>>>,
) -> Result<(Option<Vec<u8>>, AnswerSource), PalError> {
    routed(weaver, OP_SID_BUILD, dirty, || {
        #[cfg(feature = "nk-native")]
        {
            Ok(nk_security::Sid::new(authority, sub_authorities)
                .map(|s| s.as_bytes().to_vec()))
        }
        #[cfg(not(feature = "nk-native"))]
        {
            let _ = (authority, sub_authorities);
            clean_unavailable()
        }
    })
}

// ------------------------------------------------------------ ALPC

/// (request msg_type, request payload, request sequence,
/// reply msg_type, reply payload). Sequence persists in the
/// engine, so successive roundtrips differ: state is real.
pub type AlpcAnswer = (u16, Vec<u8>, u32, u16, Vec<u8>);

pub fn alpc_roundtrip(
    weaver: &mut WeaverTable,
    state: &mut NkState,
    payload: &[u8],
    dirty: Option<AlpcAnswer>,
) -> Result<(AlpcAnswer, AnswerSource), PalError> {
    routed(weaver, OP_ALPC_ROUNDTRIP, dirty, || {
        #[cfg(feature = "nk-native")]
        {
            let err = |_| PalError::InvalidArgument;
            if state.alpc_ports.is_none() {
                let conn = state.alpc.create_connection_port(0, 65536).map_err(err)?;
                let mut waiter: Option<()> = None;
                let mut sender = ();
                let (client, msg_id, _wake) = state
                    .alpc
                    .begin_connect(conn, 4, 8, Vec::new(), None, &mut waiter, 0, 0, 2, &mut sender)
                    .map_err(err)?;
                // Server receives the connection request, accepts it.
                let _req = state.alpc.try_receive(conn).map_err(err)?;
                let (server, _wake) = state
                    .alpc
                    .accept_connect(conn, msg_id, true, 0xC0FFEE, Vec::new(), None, 0, 0)
                    .map_err(err)?;
                let server = server.ok_or(PalError::InvalidArgument)?;
                // Drain the connection-reply message queued to client.
                let _accept_reply = state.alpc.try_receive(client).map_err(err)?;
                state.alpc_ports = Some((conn, client, server));
            }
            let (conn, client, server) = state.alpc_ports.unwrap();
            let mut handle: Option<nk_alpc::HandleTransfer> = None;
            let mut waiter: Option<()> = None;
            let mut sender = ();
            let (msg_id, _wake) = state
                .alpc
                .send_message(
                    client,
                    nk_ntabi::alpc::LPC_REQUEST,
                    0,
                    4,
                    8,
                    0,
                    payload.to_vec(),
                    None,
                    &mut handle,
                    true,
                    &mut waiter,
                    2,
                    &mut sender,
                )
                .map_err(err)?;
            let req = state
                .alpc
                .try_receive(conn)
                .map_err(err)?
                .ok_or(PalError::InvalidArgument)?;
            let mut reply_handle: Option<nk_alpc::HandleTransfer> = None;
            let mut reply_sender = ();
            state
                .alpc
                .send_reply(
                    server,
                    msg_id,
                    4,
                    8,
                    req.payload.clone(),
                    None,
                    &mut reply_handle,
                    2,
                    &mut reply_sender,
                )
                .map_err(err)?;
            let reply = state
                .alpc
                .try_receive(client)
                .map_err(err)?
                .ok_or(PalError::InvalidArgument)?;
            Ok((
                req.msg_type,
                req.payload,
                req.sequence,
                reply.msg_type,
                reply.payload,
            ))
        }
        #[cfg(not(feature = "nk-native"))]
        {
            let _ = (state, payload);
            clean_unavailable()
        }
    })
}

// ------------------------------------------------------------ object directory

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObjectAnswer {
    Directory,
    Object(u32, String),
    SymbolicLink(String),
    NotFound,
}

/// Seed the namespace: \Device directory, \Device\RustyTree0
/// object (id 42), \??\RustyTree0 link to it.
pub fn object_seed(state: &mut NkState) -> Result<(), PalError> {
    #[cfg(feature = "nk-native")]
    {
        use nk_object::tree::Options;
        let any = Options::new(true);
        let err = |_| PalError::InvalidArgument;
        state.objects.create_directory(None, &w("\\Device"), any).map_err(err)?;
        state.objects.create_directory(None, &w("\\GLOBAL??"), any).map_err(err)?;
        state
            .objects
            .insert_object(None, &w("\\Device\\RustyTree0"), any, 42)
            .map_err(err)?;
        state
            .objects
            .insert_link(
                None,
                &w("\\GLOBAL??\\RustyTree0"),
                any,
                &w("\\Device\\RustyTree0"),
                43,
            )
            .map_err(err)?;
        Ok(())
    }
    #[cfg(not(feature = "nk-native"))]
    {
        let _ = state;
        clean_unavailable()
    }
}

pub fn object_lookup(
    weaver: &mut WeaverTable,
    state: &mut NkState,
    path: &str,
    dirty: Option<ObjectAnswer>,
) -> Result<(ObjectAnswer, AnswerSource), PalError> {
    routed(weaver, OP_OBJECT_LOOKUP, dirty, || {
        #[cfg(feature = "nk-native")]
        {
            use nk_object::tree::{Found, Options};
            Ok(match state.objects.lookup(None, &w(path), Options::new(true)) {
                Ok(outcome) => match outcome.found {
                    Found::Directory(_) => ObjectAnswer::Directory,
                    Found::Object(id) => ObjectAnswer::Object(
                        *id,
                        String::from_utf16_lossy(&outcome.remainder),
                    ),
                    Found::SymbolicLink(target, _) => {
                        ObjectAnswer::SymbolicLink(String::from_utf16_lossy(target))
                    }
                },
                Err(_) => ObjectAnswer::NotFound,
            })
        }
        #[cfg(not(feature = "nk-native"))]
        {
            let _ = (state, path);
            clean_unavailable()
        }
    })
}

#[cfg(all(test, feature = "nk-native"))]
mod tests {
    use super::*;
    use crate::pal::OpRoute;

    fn seeded() -> NkState {
        let mut s = NkState::new();
        hive_seed(&mut s, "Machine\\Software\\RustyTree", "Build", 1, b"stateful\0").unwrap();
        hive_seed(&mut s, "Machine\\Software\\RustyTree", "Count", 4, &7u32.to_le_bytes())
            .unwrap();
        object_seed(&mut s).unwrap();
        s
    }

    #[test]
    fn all_ops_default_clean_and_serve_stateful_nk() {
        let mut w = WeaverTable::default();
        for op in NK_STATEFUL_OPS {
            assert_eq!(w.route_for(*op), OpRoute::Clean, "op {op:#x} cut to Clean");
        }
        let mut s = seeded();

        // Live hive: case-insensitive open, typed values, absent = None.
        let (a, src) = hive_query(&mut w, &mut s, "machine\\software\\rustytree", "build", None)
            .unwrap();
        assert_eq!(a, Some((1, b"stateful\0".to_vec())));
        assert_eq!(src, AnswerSource::Clean);
        assert_eq!(
            hive_query(&mut w, &mut s, "Machine\\Software\\RustyTree", "Count", None)
                .unwrap()
                .0,
            Some((4, 7u32.to_le_bytes().to_vec()))
        );
        assert_eq!(hive_query(&mut w, &mut s, "Machine\\Nope", "X", None).unwrap().0, None);
        // Mutation is visible to later queries: state persists.
        hive_seed(&mut s, "Machine\\Software\\RustyTree", "Count", 4, &8u32.to_le_bytes())
            .unwrap();
        assert_eq!(
            hive_query(&mut w, &mut s, "Machine\\Software\\RustyTree", "Count", None)
                .unwrap()
                .0,
            Some((4, 8u32.to_le_bytes().to_vec()))
        );

        // SYSTEM token: user S-1-5-18, session 0, system integrity.
        let ((user, _owner, groups, privs, integrity, session), _) =
            token_system(&mut w, &mut s, None).unwrap();
        assert_eq!(user, vec![1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0]);
        assert!(groups >= 3 && privs >= 20, "groups={groups} privs={privs}");
        assert_eq!((integrity, session), (16384, 0));

        // SID construction: Administrators S-1-5-32-544; >15 subs = None.
        assert_eq!(
            sid_build(&mut w, 5, &[32, 544], None).unwrap().0,
            Some(vec![1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 0x20, 0x02, 0, 0])
        );
        assert_eq!(sid_build(&mut w, 5, &[0; 16], None).unwrap().0, None);

        // ALPC: request/reply types, payload echo, sequence advances.
        let (a1, _) = alpc_roundtrip(&mut w, &mut s, b"ping", None).unwrap();
        assert_eq!((a1.0, &a1.1, a1.3, &a1.4), (1, &b"ping".to_vec(), 2, &b"ping".to_vec()));
        let (a2, _) = alpc_roundtrip(&mut w, &mut s, b"pong", None).unwrap();
        assert!(a2.2 > a1.2, "sequence {} -> {}", a1.2, a2.2);

        // Object namespace: directory, object+remainder, link follow, absent.
        assert_eq!(
            object_lookup(&mut w, &mut s, "\\Device", None).unwrap().0,
            ObjectAnswer::Directory
        );
        assert_eq!(
            object_lookup(&mut w, &mut s, "\\device\\rustytree0\\extra", None).unwrap().0,
            ObjectAnswer::Object(42, "\\extra".into())
        );
        assert_eq!(
            object_lookup(&mut w, &mut s, "\\??\\RustyTree0", None).unwrap().0,
            ObjectAnswer::Object(42, String::new())
        );
        assert_eq!(
            object_lookup(&mut w, &mut s, "\\Device\\Nope", None).unwrap().0,
            ObjectAnswer::NotFound
        );
        assert_eq!(w.dirty_served(), 0);
        assert!(w.clean_served() >= 12);
    }

    #[test]
    fn dual_run_match_all_ops() {
        // Capture clean answers on one state, dual-run on a fresh
        // identically-seeded state: deterministic ids/sequences.
        let mut wc = WeaverTable::default();
        let mut sc = seeded();
        let hive = hive_query(&mut wc, &mut sc, "Machine\\Software\\RustyTree", "Build", None)
            .unwrap()
            .0;
        let token = token_system(&mut wc, &mut sc, None).unwrap().0;
        let sid = sid_build(&mut wc, 5, &[32, 544], None).unwrap().0;
        let alpc = alpc_roundtrip(&mut wc, &mut sc, b"ping", None).unwrap().0;
        let object = object_lookup(&mut wc, &mut sc, "\\Device\\RustyTree0", None).unwrap().0;

        let mut w = WeaverTable::default();
        for op in NK_STATEFUL_OPS {
            w.set_route(*op, OpRoute::DualRun);
        }
        let mut s = seeded();
        hive_query(&mut w, &mut s, "Machine\\Software\\RustyTree", "Build", Some(hive)).unwrap();
        token_system(&mut w, &mut s, Some(token)).unwrap();
        sid_build(&mut w, 5, &[32, 544], Some(sid)).unwrap();
        alpc_roundtrip(&mut w, &mut s, b"ping", Some(alpc)).unwrap();
        object_lookup(&mut w, &mut s, "\\Device\\RustyTree0", Some(object)).unwrap();
        assert_eq!(w.dual_run_matches(), 5);
        assert_eq!(w.dual_served(), 5);
        assert_eq!(w.divergences(), 0);
    }

    #[test]
    fn dual_run_divergence_fails_closed() {
        let mut w = WeaverTable::default();
        w.set_route(OP_HIVE_QUERY, OpRoute::DualRun);
        w.set_route(OP_ALPC_ROUNDTRIP, OpRoute::DualRun);
        let mut s = seeded();
        assert_eq!(
            hive_query(
                &mut w,
                &mut s,
                "Machine\\Software\\RustyTree",
                "Build",
                Some(Some((1, b"wrong".to_vec()))),
            ),
            Err(PalError::Divergence)
        );
        assert_eq!(
            alpc_roundtrip(&mut w, &mut s, b"ping", Some((1, b"ping".to_vec(), 999, 2, b"ping".to_vec()))),
            Err(PalError::Divergence)
        );
        assert_eq!(w.divergences(), 2);
        assert_eq!(w.dual_served(), 0);
    }

    #[test]
    fn dirty_route_and_kill_switch() {
        let mut w = WeaverTable::default();
        w.kill_switch(OP_OBJECT_LOOKUP);
        assert_eq!(w.route_for(OP_OBJECT_LOOKUP), OpRoute::Dirty);
        let mut s = seeded();
        // Dirty answer served as-is even where NK would disagree.
        let (v, src) =
            object_lookup(&mut w, &mut s, "\\Device", Some(ObjectAnswer::NotFound)).unwrap();
        assert_eq!(v, ObjectAnswer::NotFound);
        assert_eq!(src, AnswerSource::Dirty);
        assert_eq!(w.dirty_served(), 1);
        assert_eq!(
            object_lookup(&mut w, &mut s, "\\Device", None),
            Err(PalError::InvalidArgument)
        );
    }
}

#[cfg(all(test, not(feature = "nk-native")))]
mod gate_off_tests {
    use super::*;

    #[test]
    fn gate_off_clean_is_honest_not_implemented() {
        let mut w = WeaverTable::default();
        let mut s = NkState::new();
        assert_eq!(
            hive_seed(&mut s, "Machine", "X", 1, b"y"),
            Err(PalError::NotImplemented("nk-native feature disabled"))
        );
        assert_eq!(
            hive_query(&mut w, &mut s, "Machine", "X", None),
            Err(PalError::NotImplemented("nk-native feature disabled"))
        );
        assert_eq!(
            token_system(&mut w, &mut s, None),
            Err(PalError::NotImplemented("nk-native feature disabled"))
        );
        assert_eq!(
            alpc_roundtrip(&mut w, &mut s, b"ping", None),
            Err(PalError::NotImplemented("nk-native feature disabled"))
        );
        assert_eq!(
            object_lookup(&mut w, &mut s, "\\Device", None),
            Err(PalError::NotImplemented("nk-native feature disabled"))
        );
        assert_eq!(w.clean_served(), 0);
    }
}
