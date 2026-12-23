//! Seat-shaped registry adapter (vmci-seat services 1/2).
//!
//! Shapes copied from `lx-services/vmci-seat/src/lib.rs` (read
//! 2026-12-22, head 8ea9c3e) — glue, no donor code moved:
//! - Service 1 (SVC_REG_QUERY): payload is the raw path bytes, the
//!   value name is the last path component
//!   (`HKCU\Software\RustyTree\SeatProof`); reply data is the raw
//!   value bytes (status stripped by the client).
//! - Service 2 (SVC_REG_SET): payload is
//!   `type u32 LE, path_len u32 LE, path, raw value bytes`.
//!
//! This crate does NOT depend on rt-vmci-seat (detached std-only
//! crates in lx-services don't depend on each other; the seat
//! owner wires dispatch). Instead the adapter takes a transport
//! closure `FnMut(service, payload) -> Result<Vec<u8>, String>` —
//! production passes `|s, p| client.call(s, p).map_err(...)`,
//! tests pass a fake guest. Encode/decode are pure and tested.
//!
//! Service 80 (SVC_REG_ENUM, landed 2026-12-22) enumerates
//! subkeys/values with paging; `list_under` runs over it, so
//! all-values and recursive capture work over the seat with
//! real value types and raw data. Shapes copied from
//! `lx-services/vmci-seat/src/lib.rs` service 80 (24-byte LE
//! header both ways, HAS_MORE/VALIDATED flags), fail-closed on
//! any malformed page.
//!
//! Honest limits: service 1 returns no type tag, so queried
//! values come back as REG_BINARY unless the caller knows better
//! (named capture through service 1 loses types — documented,
//! not hidden; enumeration through service 80 keeps them).

use crate::registry::{Error, RegEntryValue, RegValue, RegistryBackend, Result, REG_BINARY};

pub const SVC_REG_QUERY: u32 = 1;
pub const SVC_REG_SET: u32 = 2;
pub const SVC_REG_ENUM: u32 = 80;

const REG_ENUM_VERSION: u32 = 1;
const REG_ENUM_HDR: usize = 24;
const REG_ENUM_SUBKEYS: u32 = 1;
const REG_ENUM_VALUES: u32 = 2;
const REG_ENUM_MAX_COUNT: u32 = 256;
const REG_ENUM_MAX_NAME: usize = 1024;
const REG_ENUM_HAS_MORE: u32 = 1;
const REG_ENUM_VALIDATED: u32 = 2;
/// Recursion guards: a hostile/broken guest tree must not loop
/// capture forever.
const REG_ENUM_MAX_KEYS: usize = 4096;
const REG_ENUM_MAX_DEPTH: usize = 32;

fn full_path(path: &str, name: &str) -> Result<String> {
    if path.is_empty() || path.contains('\0') || name.contains('\0') || name.contains('\\') {
        return Err(Error::Invalid(format!("bad seat registry path/name: {path:?} {name:?}")));
    }
    // Default value has no name component the seat can address.
    if name.is_empty() {
        return Err(Error::Unsupported(
            "seat services 1/2 cannot address the default value (empty name)".into(),
        ));
    }
    Ok(format!("{path}\\{name}"))
}

/// Service 1 payload: raw path bytes.
pub fn encode_reg_query(path: &str, name: &str) -> Result<Vec<u8>> {
    Ok(full_path(path, name)?.into_bytes())
}

/// Service 2 payload, byte-identical to vmci-seat `reg_set`.
pub fn encode_reg_set(path: &str, name: &str, value: &RegValue) -> Result<Vec<u8>> {
    value.validate()?;
    let full = full_path(path, name)?;
    let mut payload = Vec::with_capacity(8 + full.len() + value.data.len());
    payload.extend_from_slice(&value.ty.to_le_bytes());
    payload.extend_from_slice(&(full.len() as u32).to_le_bytes());
    payload.extend_from_slice(full.as_bytes());
    payload.extend_from_slice(&value.data);
    Ok(payload)
}

/// Decode a service 2 payload (fake-guest side / tests).
pub fn decode_reg_set(payload: &[u8]) -> Result<(String, RegValue)> {
    if payload.len() < 8 {
        return Err(Error::Invalid("reg_set payload truncated".into()));
    }
    let ty = u32::from_le_bytes(payload[0..4].try_into().unwrap());
    let path_len = u32::from_le_bytes(payload[4..8].try_into().unwrap()) as usize;
    if payload.len() < 8 + path_len {
        return Err(Error::Invalid("reg_set path truncated".into()));
    }
    let path = String::from_utf8(payload[8..8 + path_len].to_vec())
        .map_err(|_| Error::Invalid("reg_set path not UTF-8".into()))?;
    let value = RegValue { ty, data: payload[8 + path_len..].to_vec() };
    value.validate()?;
    Ok((path, value))
}


/// Service 80 request payload, byte-identical to vmci-seat
/// `encode_reg_enum`.
pub fn encode_reg_enum(kind: u32, start_index: u32, max_count: u32, path: &str) -> Result<Vec<u8>> {
    if !(REG_ENUM_SUBKEYS..=REG_ENUM_VALUES).contains(&kind)
        || max_count == 0
        || max_count > REG_ENUM_MAX_COUNT
        || path.is_empty()
        || path.len() > 1024
        || path.contains('\0')
        || path.starts_with('\\')
        || path.ends_with('\\')
        || path.contains("\\\\")
    {
        return Err(Error::Invalid(format!("bad reg-enum request kind={kind} path={path:?}")));
    }
    let mut out = Vec::with_capacity(REG_ENUM_HDR + path.len());
    for v in [REG_ENUM_VERSION, kind, start_index, max_count, 0, path.len() as u32] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(path.as_bytes());
    Ok(out)
}

struct EnumEntry {
    name: String,
    value: Option<RegValue>,
}

/// Parse one service-80 response page, fail closed on any
/// inconsistency (mirrors vmci-seat `parse_reg_enum`).
fn parse_reg_enum_page(
    data: &[u8],
    want_kind: u32,
    want_start: u32,
    max_count: u32,
) -> Result<(Vec<EnumEntry>, bool)> {
    let bad = |why: &str| Error::Invalid(format!("reg-enum page rejected: {why}"));
    if data.len() < REG_ENUM_HDR {
        return Err(bad("truncated header"));
    }
    let f = |i: usize| u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
    let (kind, start, returned, flags) = (f(1), f(2), f(3), f(4));
    if f(0) != REG_ENUM_VERSION
        || kind != want_kind
        || start != want_start
        || f(5) != 0
        || flags & !(REG_ENUM_HAS_MORE | REG_ENUM_VALIDATED) != 0
        || flags & REG_ENUM_VALIDATED == 0
        || returned > max_count
        || (flags & REG_ENUM_HAS_MORE != 0 && returned != max_count)
    {
        return Err(bad("header mismatch"));
    }
    let mut off = REG_ENUM_HDR;
    let mut entries = Vec::new();
    for _ in 0..returned {
        let hdr = if kind == REG_ENUM_VALUES { 12 } else { 4 };
        if off + hdr > data.len() {
            return Err(bad("truncated entry"));
        }
        let g = |o: usize| u32::from_le_bytes(data[o..o + 4].try_into().unwrap()) as usize;
        let name_len = g(off);
        let (value_type, data_len) = if kind == REG_ENUM_VALUES {
            (g(off + 4) as u32, g(off + 8))
        } else {
            (0, 0)
        };
        if name_len > REG_ENUM_MAX_NAME
            || (kind == REG_ENUM_SUBKEYS && name_len == 0)
            || off + hdr + name_len + data_len > data.len()
        {
            return Err(bad("entry overrun"));
        }
        let name = std::str::from_utf8(&data[off + hdr..off + hdr + name_len])
            .map_err(|_| bad("name not UTF-8"))?;
        if name.bytes().any(|c| c < 0x20 || c == 0x7f)
            || (kind == REG_ENUM_SUBKEYS && name.contains('\\'))
        {
            return Err(bad("bad entry name"));
        }
        let value = if kind == REG_ENUM_VALUES {
            let v = RegValue {
                ty: value_type,
                data: data[off + hdr + name_len..off + hdr + name_len + data_len].to_vec(),
            };
            v.validate()?;
            Some(v)
        } else {
            None
        };
        entries.push(EnumEntry { name: name.to_string(), value });
        off += hdr + name_len + data_len;
    }
    if off != data.len() {
        return Err(bad("trailing bytes"));
    }
    Ok((entries, flags & REG_ENUM_HAS_MORE != 0))
}

pub struct SeatBackend<F>
where
    F: FnMut(u32, &[u8]) -> std::result::Result<Vec<u8>, String>,
{
    transport: F,
}

impl<F> SeatBackend<F>
where
    F: FnMut(u32, &[u8]) -> std::result::Result<Vec<u8>, String>,
{
    pub fn new(transport: F) -> Self {
        SeatBackend { transport }
    }

    /// Page through one key's subkeys or values until HAS_MORE
    /// clears. A page that claims more but returns nothing new
    /// is rejected by the page parser (HAS_MORE needs a full
    /// page), so this loop always makes progress or errors.
    fn enum_all(&mut self, kind: u32, path: &str) -> Result<Vec<EnumEntry>> {
        let mut all = Vec::new();
        let mut start = 0u32;
        loop {
            let payload = encode_reg_enum(kind, start, REG_ENUM_MAX_COUNT, path)?;
            let data = (self.transport)(SVC_REG_ENUM, &payload)
                .map_err(|e| Error::Unsupported(format!("seat reg enum {path:?}: {e}")))?;
            let (entries, has_more) =
                parse_reg_enum_page(&data, kind, start, REG_ENUM_MAX_COUNT)?;
            start += entries.len() as u32;
            all.extend(entries);
            if !has_more {
                return Ok(all);
            }
        }
    }
}

impl<F> RegistryBackend for SeatBackend<F>
where
    F: FnMut(u32, &[u8]) -> std::result::Result<Vec<u8>, String>,
{
    fn get(&mut self, path: &str, name: &str) -> Result<Option<RegValue>> {
        let payload = encode_reg_query(path, name)?;
        match (self.transport)(SVC_REG_QUERY, &payload) {
            // Empty reply = not present (transport maps guest
            // not-found status to Ok(empty); other guest errors
            // must stay Err so capture fails closed).
            Ok(data) if data.is_empty() => Ok(None),
            Ok(data) => Ok(Some(RegValue { ty: REG_BINARY, data })),
            Err(e) => Err(Error::Unsupported(format!("seat reg query: {e}"))),
        }
    }
    fn set(&mut self, path: &str, name: &str, value: &RegValue) -> Result<()> {
        let payload = encode_reg_set(path, name, value)?;
        (self.transport)(SVC_REG_SET, &payload)
            .map(|_| ())
            .map_err(|e| Error::Unsupported(format!("seat reg set: {e}")))
    }
    fn list_under(&mut self, path: &str, recursive: bool) -> Result<Vec<RegEntryValue>> {
        // Values at `path`, plus every subkey below it when
        // recursive, paged through service 80. Any transport or
        // page error fails the whole capture closed — a partial
        // settings package is worse than none.
        let mut out = Vec::new();
        let mut stack: Vec<(String, usize)> = vec![(path.to_string(), 0)];
        let mut keys_seen = 0usize;
        while let Some((key_path, depth)) = stack.pop() {
            keys_seen += 1;
            if keys_seen > REG_ENUM_MAX_KEYS || depth > REG_ENUM_MAX_DEPTH {
                return Err(Error::Invalid(format!(
                    "reg-enum recursion guard tripped at {key_path:?} (keys={keys_seen} depth={depth})"
                )));
            }
            for entry in self.enum_all(REG_ENUM_VALUES, &key_path)? {
                out.push(RegEntryValue {
                    path: key_path.clone(),
                    name: entry.name,
                    value: entry.value.expect("values page carries values"),
                });
            }
            if recursive {
                for entry in self.enum_all(REG_ENUM_SUBKEYS, &key_path)? {
                    stack.push((format!("{key_path}\\{}", entry.name), depth + 1));
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{RegValue, REG_DWORD, REG_SZ};
    use std::collections::BTreeMap;

    #[test]
    fn set_payload_matches_vmci_seat_shape() {
        let p = encode_reg_set(r"HKCU\Software\RustyTree", "SeatProof", &RegValue::sz("ok")).unwrap();
        // type=1 LE, path_len=32 LE, path, value
        assert_eq!(&p[0..4], &1u32.to_le_bytes());
        let path = r"HKCU\Software\RustyTree\SeatProof";
        assert_eq!(&p[4..8], &(path.len() as u32).to_le_bytes());
        assert_eq!(&p[8..8 + path.len()], path.as_bytes());
        assert_eq!(&p[8 + path.len()..], b"ok");
        let (dp, dv) = decode_reg_set(&p).unwrap();
        assert_eq!(dp, path);
        assert_eq!(dv, RegValue { ty: REG_SZ, data: b"ok".to_vec() });
    }

    #[test]
    fn query_payload_is_raw_path() {
        assert_eq!(
            encode_reg_query(r"HKCU\Software\App", "Theme").unwrap(),
            br"HKCU\Software\App\Theme".to_vec()
        );
        assert!(encode_reg_query(r"HKCU\Software\App", "").is_err());
        assert!(encode_reg_set(r"HKCU\X", "A", &RegValue { ty: REG_DWORD, data: vec![1] }).is_err());
    }

    #[test]
    fn seat_backend_over_fake_guest() {
        let mut guest: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
        let mut backend = SeatBackend::new(move |service, payload| match service {
            SVC_REG_SET => {
                let (path, v) = decode_reg_set(payload).map_err(|e| e.to_string())?;
                guest.insert(path.into_bytes(), v.data);
                Ok(vec![])
            }
            SVC_REG_QUERY => Ok(guest.get(payload).cloned().unwrap_or_default()),
            other => Err(format!("unknown service {other}")),
        });
        backend.set(r"HKCU\Software\App", "Theme", &RegValue::sz("dark")).unwrap();
        let got = backend.get(r"HKCU\Software\App", "Theme").unwrap().unwrap();
        assert_eq!(got.data, b"dark");
        assert_eq!(got.ty, REG_BINARY); // type not on the wire, honest
        assert!(backend.get(r"HKCU\Software\App", "Nope").unwrap().is_none());
        assert!(backend.list_under(r"HKCU\Software\App", true).is_err());
    }

    #[test]
    fn list_under_recursive_over_svc80_fake_guest() {
        // Fake guest: HKCU\Software\App {Theme=dark, Count=7},
        // subkey Sub {Nested=yes}; everything else not found.
        fn page(kind: u32, start: u32, entries: &[(String, u32, Vec<u8>)], max: u32) -> Vec<u8> {
            let begin = (start as usize).min(entries.len());
            let end = (begin + max as usize).min(entries.len());
            let mut flags = REG_ENUM_VALIDATED;
            if end < entries.len() { flags |= REG_ENUM_HAS_MORE; }
            let mut out = Vec::new();
            for v in [REG_ENUM_VERSION, kind, start, (end - begin) as u32, flags, 0] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            for (name, ty, data) in &entries[begin..end] {
                if kind == REG_ENUM_SUBKEYS {
                    out.extend_from_slice(&(name.len() as u32).to_le_bytes());
                    out.extend_from_slice(name.as_bytes());
                } else {
                    for v in [name.len() as u32, *ty, data.len() as u32] {
                        out.extend_from_slice(&v.to_le_bytes());
                    }
                    out.extend_from_slice(name.as_bytes());
                    out.extend_from_slice(data);
                }
            }
            out
        }
        let mut backend = SeatBackend::new(move |service, payload| {
            if service != SVC_REG_ENUM {
                return Err(format!("unknown service {service}"));
            }
            let f = |i: usize| u32::from_le_bytes(payload[i * 4..i * 4 + 4].try_into().unwrap());
            let (kind, start, max) = (f(1), f(2), f(3));
            let path = std::str::from_utf8(&payload[REG_ENUM_HDR..]).unwrap().to_string();
            let many: Vec<(String, u32, Vec<u8>)> = (0..300)
                .map(|i| (format!("V{i}"), REG_DWORD, (i as u32).to_le_bytes().to_vec()))
                .collect();
            let entries: Vec<(String, u32, Vec<u8>)> = match (path.as_str(), kind) {
                (r"HKCU\Software\App", REG_ENUM_VALUES) => vec![
                    ("Theme".into(), REG_SZ, b"dark".to_vec()),
                    ("Count".into(), REG_DWORD, 7u32.to_le_bytes().to_vec()),
                ],
                (r"HKCU\Software\App", REG_ENUM_SUBKEYS) => {
                    vec![("Sub".into(), 0, vec![]), ("Many".into(), 0, vec![])]
                }
                (r"HKCU\Software\App\Sub", REG_ENUM_VALUES) => {
                    vec![("Nested".into(), REG_SZ, b"yes".to_vec())]
                }
                (r"HKCU\Software\App\Sub", REG_ENUM_SUBKEYS) => vec![],
                (r"HKCU\Software\App\Many", REG_ENUM_VALUES) => many,
                (r"HKCU\Software\App\Many", REG_ENUM_SUBKEYS) => vec![],
                _ => return Err("STATUS_OBJECT_NAME_NOT_FOUND".into()),
            };
            Ok(page(kind, start, &entries, max))
        });
        let flat = backend.list_under(r"HKCU\Software\App", false).unwrap();
        assert_eq!(flat.len(), 2);
        assert!(flat.iter().all(|e| e.path == r"HKCU\Software\App"));
        let all = backend.list_under(r"HKCU\Software\App", true).unwrap();
        // 2 + 1 nested + 300 paged (256 + 44, HAS_MORE exercised)
        assert_eq!(all.len(), 303);
        let nested = all.iter().find(|e| e.name == "Nested").unwrap();
        assert_eq!(nested.path, r"HKCU\Software\App\Sub");
        assert_eq!(nested.value.ty, REG_SZ); // type survives svc80
        assert!(backend.list_under(r"HKCU\Software\Nope", true).is_err());

        // Malformed page fails closed, no partial capture.
        let mut bad = SeatBackend::new(|_, _| Ok(vec![0u8; 24]));
        assert!(bad.list_under(r"HKCU\Software\App", true).is_err());
    }
}
