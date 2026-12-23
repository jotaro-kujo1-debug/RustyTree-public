//! Synthetic SDB round-trip: bytes are constructed in-code from the
//! documented tag format. No Microsoft database is used or committed.

use appcompat_shims::fixes::{ActionTag, FixKind};
use appcompat_shims::matcher::{match_exe, ExeIdentity};
use appcompat_shims::Sdb;
use std::collections::HashMap;

struct Builder {
    strings: Vec<String>,
    refs: HashMap<String, u32>,
}

impl Builder {
    fn new() -> Builder {
        Builder {
            strings: Vec::new(),
            refs: HashMap::new(),
        }
    }
    fn intern(&mut self, s: &str) -> u32 {
        if let Some(r) = self.refs.get(s) {
            return *r;
        }
        // Stringref = offset from the TAG_STRINGTABLE tag to the item tag.
        // First item sits after the table tag (2) + size (4).
        let mut offset = 6u32;
        for existing in &self.strings {
            offset += 6 + ((existing.chars().count() as u32 + 1) * 2);
        }
        self.strings.push(s.to_string());
        self.refs.insert(s.to_string(), offset);
        offset
    }
    fn stringref(&mut self, tag: u16, s: &str) -> Vec<u8> {
        let r = self.intern(s);
        let mut out = tag.to_le_bytes().to_vec();
        out.extend_from_slice(&r.to_le_bytes());
        out
    }
    fn stringtable(&self) -> Vec<u8> {
        let mut items = Vec::new();
        for s in &self.strings {
            let mut data = Vec::new();
            for u in s.encode_utf16().chain(std::iter::once(0)) {
                data.extend_from_slice(&u.to_le_bytes());
            }
            items.extend_from_slice(&0x8801u16.to_le_bytes());
            items.extend_from_slice(&(data.len() as u32).to_le_bytes());
            items.extend_from_slice(&data);
        }
        list(0x7801, items)
    }
}

fn list(tag: u16, children: Vec<u8>) -> Vec<u8> {
    let mut out = tag.to_le_bytes().to_vec();
    out.extend_from_slice(&(children.len() as u32).to_le_bytes());
    out.extend_from_slice(&children);
    out
}

fn dword(tag: u16, v: u32) -> Vec<u8> {
    let mut out = tag.to_le_bytes().to_vec();
    out.extend_from_slice(&v.to_le_bytes());
    out
}

fn qword(tag: u16, v: u64) -> Vec<u8> {
    let mut out = tag.to_le_bytes().to_vec();
    out.extend_from_slice(&v.to_le_bytes());
    out
}

fn concat(parts: Vec<Vec<u8>>) -> Vec<u8> {
    parts.concat()
}

/// Two named apps plus a wildcard installer entry, a library with a
/// layer definition, and one shim nobody has mapped yet.
fn synthetic_sdb() -> Vec<u8> {
    let mut b = Builder::new();

    let library = list(
        0x7002, // TAG_LIBRARY
        concat(vec![
            list(
                0x7004, // TAG_SHIM
                concat(vec![
                    b.stringref(0x6001, "WinXPSP3VersionLie"),
                    b.stringref(0x600A, "AcGenral.dll"),
                ]),
            ),
            list(0x7004, b.stringref(0x6001, "ForceAdminAccess")),
            list(0x7004, b.stringref(0x6001, "TotallyUnknownShim")),
            list(0x7013, b.stringref(0x6001, "HIGHDPIAWARE")), // TAG_FLAG
            list(
                0x700B, // TAG_LAYER
                concat(vec![
                    b.stringref(0x6001, "WINXPSP3"),
                    list(0x7009, b.stringref(0x6001, "WinXPSP3VersionLie")),
                ]),
            ),
        ]),
    );

    let old_game = list(
        0x7006, // TAG_APP
        concat(vec![
            b.stringref(0x6001, "Old Game"),
            b.stringref(0x6005, "Example Softworks"),
            list(
                0x7007, // TAG_EXE
                concat(vec![
                    b.stringref(0x6001, "oldgame.exe"),
                    list(
                        0x7008, // TAG_MATCHING_FILE
                        concat(vec![
                            b.stringref(0x6001, "oldgame.exe"),
                            dword(0x4001, 12345),       // TAG_SIZE
                            dword(0x4003, 0xDEAD_BEEF), // TAG_CHECKSUM
                            qword(0x5002, 0x0001_0002_0003_0004), // BIN_FILE_VERSION
                        ]),
                    ),
                    list(
                        0x7009, // TAG_SHIM_REF
                        concat(vec![
                            b.stringref(0x6001, "ForceAdminAccess"),
                            b.stringref(0x6008, "--force"),
                        ]),
                    ),
                    list(0x7009, b.stringref(0x6001, "TotallyUnknownShim")),
                    list(0x7015, b.stringref(0x6001, "HIGHDPIAWARE")), // FLAG_REF
                    list(0x700B, b.stringref(0x6001, "WINXPSP3")),     // LAYER ref
                ]),
            ),
        ]),
    );

    let other_app = list(
        0x7006,
        concat(vec![
            b.stringref(0x6001, "Other App"),
            list(
                0x7007,
                concat(vec![
                    b.stringref(0x6001, "other.exe"),
                    list(0x7009, b.stringref(0x6001, "ForceAdminAccess")),
                ]),
            ),
        ]),
    );

    let installer = list(
        0x7006,
        concat(vec![
            b.stringref(0x6001, "Any Installer"),
            list(
                0x7007,
                concat(vec![
                    b.stringref(0x600B, "setup*.exe"), // TAG_WILDCARD_NAME
                    list(0x7009, b.stringref(0x6001, "ForceAdminAccess")),
                ]),
            ),
        ]),
    );

    let database = list(0x7001, concat(vec![library, old_game, other_app, installer]));
    let table = b.stringtable();

    let mut out = Vec::new();
    out.extend_from_slice(&2u32.to_le_bytes()); // major
    out.extend_from_slice(&1u32.to_le_bytes()); // minor
    out.extend_from_slice(b"sdbf");
    out.extend_from_slice(&database);
    out.extend_from_slice(&table);
    out
}

fn oldgame_identity() -> ExeIdentity {
    let mut id = ExeIdentity::named("C:\\Games\\OldGame\\OLDGAME.EXE");
    id.size = Some(12345);
    id.checksum = Some(0xDEAD_BEEF);
    id.bin_file_version = Some(0x0001_0002_0003_0004);
    id
}

#[test]
fn parses_and_matches_one_app_not_the_other() {
    let sdb = Sdb::parse(&synthetic_sdb()).expect("synthetic SDB parses");
    assert_eq!((sdb.major, sdb.minor), (2, 1));

    let results = match_exe(&sdb, &oldgame_identity());
    assert_eq!(results.len(), 1);
    let r = &results[0];
    assert_eq!(r.app_name.as_deref(), Some("Old Game"));
    assert_eq!(r.vendor.as_deref(), Some("Example Softworks"));
    assert_eq!(r.layers, vec!["WINXPSP3".to_string()]);

    let names: Vec<&str> = r.fixes.iter().map(|f| f.name.as_str()).collect();
    assert!(names.contains(&"ForceAdminAccess"), "{names:?}");
    assert!(names.contains(&"HIGHDPIAWARE"), "{names:?}");
    assert!(names.contains(&"WINXPSP3"), "{names:?}");
    // Layer expanded through the library definition.
    assert!(names.contains(&"WinXPSP3VersionLie"), "{names:?}");
    // Unknown shim preserved, not dropped.
    let unknown = r
        .fixes
        .iter()
        .find(|f| f.name == "TotallyUnknownShim")
        .expect("unknown shim preserved");
    assert_eq!(unknown.action, ActionTag::Unknown);
    assert_eq!(unknown.kind, FixKind::Shim);
    // Command line carried through.
    let admin = r.fixes.iter().find(|f| f.name == "ForceAdminAccess").unwrap();
    assert_eq!(admin.command_line.as_deref(), Some("--force"));
    assert_eq!(admin.action, ActionTag::AdminSpoof);

    // The other app matches only itself.
    let other = match_exe(&sdb, &ExeIdentity::named("other.exe"));
    assert_eq!(other.len(), 1);
    assert_eq!(other[0].app_name.as_deref(), Some("Other App"));
    assert_eq!(other[0].fixes.len(), 1);

    // An unlisted exe matches nothing.
    assert!(match_exe(&sdb, &ExeIdentity::named("random.exe")).is_empty());
}

#[test]
fn matching_file_attributes_fail_closed() {
    let sdb = Sdb::parse(&synthetic_sdb()).unwrap();

    let mut wrong_size = oldgame_identity();
    wrong_size.size = Some(999);
    assert!(match_exe(&sdb, &wrong_size).is_empty(), "wrong size must not match");

    let mut missing = oldgame_identity();
    missing.checksum = None;
    assert!(
        match_exe(&sdb, &missing).is_empty(),
        "unsupplied checksum must fail closed"
    );

    let mut wrong_version = oldgame_identity();
    wrong_version.bin_file_version = Some(0x0009_0009_0009_0009);
    assert!(match_exe(&sdb, &wrong_version).is_empty());
}

#[test]
fn wildcard_exe_matches() {
    let sdb = Sdb::parse(&synthetic_sdb()).unwrap();
    let results = match_exe(&sdb, &ExeIdentity::named("Setup32.exe"));
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].app_name.as_deref(), Some("Any Installer"));
}

#[test]
fn dump_resolves_stringrefs() {
    let sdb = Sdb::parse(&synthetic_sdb()).unwrap();
    let dump = sdb.dump();
    assert!(dump.contains("TAG_DATABASE"), "{dump}");
    assert!(dump.contains("\"oldgame.exe\""), "{dump}");
    assert!(dump.contains("\"WinXPSP3VersionLie\""), "{dump}");
    assert!(dump.contains("TAG_STRINGTABLE"), "{dump}");
}

#[test]
fn malformed_inputs_fail_closed() {
    // Too short / bad signature / bad major.
    assert!(Sdb::parse(&[]).is_err());
    assert!(Sdb::parse(b"12345678901").is_err());
    let mut bad_sig = synthetic_sdb();
    bad_sig[8] = b'X';
    assert!(Sdb::parse(&bad_sig).is_err());
    let mut bad_major = synthetic_sdb();
    bad_major[0] = 9;
    assert!(Sdb::parse(&bad_major).is_err());

    // Truncation at several points.
    let full = synthetic_sdb();
    for cut in [12, 20, full.len() / 2, full.len() - 1] {
        assert!(Sdb::parse(&full[..cut]).is_err(), "cut at {cut}");
    }

    // List size overrun.
    let mut overrun = Vec::new();
    overrun.extend_from_slice(&2u32.to_le_bytes());
    overrun.extend_from_slice(&1u32.to_le_bytes());
    overrun.extend_from_slice(b"sdbf");
    overrun.extend_from_slice(&0x7001u16.to_le_bytes());
    overrun.extend_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
    assert!(Sdb::parse(&overrun).is_err());

    // Unknown tag type 0xA.
    let mut unknown_type = overrun.clone();
    unknown_type.truncate(12);
    unknown_type.extend_from_slice(&0xA001u16.to_le_bytes());
    assert!(Sdb::parse(&unknown_type).is_err());

    // Dangling stringref (table present, ref points nowhere).
    let mut b = Builder::new();
    let database = list(
        0x7001,
        list(0x7006, {
            let mut node = 0x6001u16.to_le_bytes().to_vec();
            node.extend_from_slice(&0x00FF_FFF0u32.to_le_bytes());
            node
        }),
    );
    let _ = b.intern("present");
    let table = b.stringtable();
    let mut dangling = Vec::new();
    dangling.extend_from_slice(&2u32.to_le_bytes());
    dangling.extend_from_slice(&1u32.to_le_bytes());
    dangling.extend_from_slice(b"sdbf");
    dangling.extend_from_slice(&database);
    dangling.extend_from_slice(&table);
    assert!(Sdb::parse(&dangling).is_err());

    // Stringref with no string table at all.
    let mut no_table = Vec::new();
    no_table.extend_from_slice(&2u32.to_le_bytes());
    no_table.extend_from_slice(&1u32.to_le_bytes());
    no_table.extend_from_slice(b"sdbf");
    no_table.extend_from_slice(&database);
    assert!(Sdb::parse(&no_table).is_err());

    // Nesting bomb.
    let mut bomb = Vec::new();
    bomb.extend_from_slice(&2u32.to_le_bytes());
    bomb.extend_from_slice(&1u32.to_le_bytes());
    bomb.extend_from_slice(b"sdbf");
    let mut inner = vec![0x01u8, 0x10]; // TAG_INCLUDE null
    for _ in 0..200 {
        inner = list(0x7001, inner);
    }
    bomb.extend_from_slice(&inner);
    assert!(Sdb::parse(&bomb).is_err());
}
