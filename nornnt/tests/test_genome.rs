//! Genome serialization roundtrip + size budget tests.

use nornnt::genome::Genome;
use nornnt::NornError;

#[test]
fn genome_roundtrip_sync_default() {
    let g = Genome::sync_default(*b"SYNC");
    let bytes = g.to_bytes();
    let back = Genome::from_bytes(&bytes).expect("roundtrip must parse");
    assert_eq!(back, g);
    assert_eq!(back.moniker, *b"SYNC");
    assert_eq!(back.subsystem, nornnt::subsystem::SYNC);
    assert_eq!(back.lobes.len(), 5);
}

#[test]
fn genome_size_under_10k() {
    // The whole point of a Norn genome: the blueprint is tiny. A sync Norn's
    // genome must fit comfortably inside the ~10 KB budget.
    let g = Genome::sync_default(*b"SYNC");
    let bytes = g.to_bytes();
    println!("sync genome size: {} bytes", bytes.len());
    assert!(bytes.len() < 10 * 1024, "genome over 10 KB: {}", bytes.len());
}

#[test]
fn genome_rejects_bad_magic() {
    let mut bytes = Genome::sync_default(*b"SYNC").to_bytes();
    bytes[0] = b'X';
    assert_eq!(Genome::from_bytes(&bytes), Err(NornError::BadMagic));
}

#[test]
fn genome_rejects_bad_version() {
    let mut bytes = Genome::sync_default(*b"SYNC").to_bytes();
    // version is bytes 4..8 (LE u32); set it to 999.
    bytes[4..8].copy_from_slice(&999u32.to_le_bytes());
    assert_eq!(
        Genome::from_bytes(&bytes),
        Err(NornError::VersionMismatch {
            expected: nornnt::genome::GENOME_VERSION,
            found: 999
        })
    );
}

#[test]
fn genome_rejects_truncated() {
    let bytes = Genome::sync_default(*b"SYNC").to_bytes();
    let cut = &bytes[..bytes.len() / 2];
    assert_eq!(Genome::from_bytes(cut), Err(NornError::CorruptGenome));
}
