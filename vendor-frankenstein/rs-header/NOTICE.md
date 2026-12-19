# NOTICE — vendored rs-header (Frankenstein F2)

Source: mwemu, https://github.com/mwemu/mwemu —
`crates/libmwemu/libraries/rs-header/`
mwemu HEAD: `d4c5d2a4` (shallow clone, verified 2026-11-11)
Licence: Apache-2.0. Full text in `LICENSE` in this directory.

## What was taken

The whole rs-header crate, unmodified: `src/` (generic PE32/PE64
and ELF32/ELF64 parsers and loaders, generic over a backend trait),
`tests/`, `Cargo.toml`, `LICENSE`, `README.md`.

## Its own test fixtures

`tests/fixtures/loader32.exe` (3,901 B) and
`tests/fixtures/loader64.exe` (12,800 B) are mwemu-author-built
test fixture PEs (hand-built loader stubs), NOT Microsoft binaries.
They are required by the crate's own tests, which parse them.

## Dependencies

One: `log = "0.4"` (crates.io, MIT/Apache-2.0). No other
dependencies. The crate is used as a TEST-ONLY dev-dependency of
the RustyTree package, for the PE-loader cross-check in
`tests/frankenstein_loader_crosscheck.rs` — an independent second
PE parser. No production code depends on it.
