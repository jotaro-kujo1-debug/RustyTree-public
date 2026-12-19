# perun-core — NOTICE

Source: https://github.com/lazyeel/perun, `crates/perun-core/`
HEAD fetched: `c622ca951169fe2f801c6c3e034dd3ade366a786`
License: Apache-2.0 (see LICENSE in this directory, copied from the upstream repo).
Copyright: 2026 lazyeel.

Vendored 2026-11-12 as a RustyTree workspace member (edition 2024, standalone
Cargo.toml — the upstream workspace inheritance was replaced with explicit
version/edition/license/repository so it builds in this workspace).
Only change from upstream: Cargo.toml (standalone, no workspace inheritance).
The source files are unmodified, EXCEPT:
- `src/stub.rs` (2026-11-12): the Win64 trap-stub pool now grows one page at
  a time (like the SysV pool) instead of being a fixed single page. Upstream
  capped it at 204 stubs (one 4 KiB page / 20-byte stubs) and panicked with
  "trap stub pool exhausted" past that; a real binary like notepad.exe
  imports 258 symbols, so the fixed cap made the loader unusable for it.
  `PoolInner.page: *mut u8` became `pages: Vec<*mut u8>`; `MAX_STUBS` was
  removed. The SysV pool was already growing and is untouched.

Dependency: `libc` 0.2 (MIT/Apache-2.0, crates.io, cached in the offline registry).
