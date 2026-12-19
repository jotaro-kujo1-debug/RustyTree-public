# Boundary arms — one definition, all carriers (2026-12-15)

Mikal's go: NK heart + proven QEMU boot stay; boundary arms generated
from ONE definition via CXX-Qt / PyO3 / napi-rs, no hand glue; chatter
on shared-memory ring, vhost-user shares memory, vsock rings doorbell.

Relevance: app must not know it crossed the VM boundary; this is the
carrier that moves execution arms membrane<->NK while stub hides it.

## Built
- `schema/arm.capnp` — canonical Cap'n Proto schema (Door enum, Arm).
- `codegen.py` — parses schema, generates everything in `gen/`:
  `arm.rs` (Rust core), `arm_cxxqt.rs`+`arm_qt.h` (CXX-Qt),
  `arm_pyo3.rs` (PyO3), `arm_napi.rs`+`arm.d.ts` (napi-rs/TS),
  `arm.py`, `arm.js`. Regenerate: `python3 codegen.py`.
- `proof.py` — mmap SPSC shared-memory ring (1 MiB, 4 KiB slots)
  between two processes, 1-byte doorbell, vhost-user handshake.

## Proven by real run (container, 2026-12-15)
- Rust core: `rustc --test gen/arm.rs` 1/1 pass, golden vector printed.
- Cross-language: Python encode prefix byte-identical to Rust golden
  (96-byte arm, Shell/explorer.exe); only sha256 field differs
  (Rust test uses 0xab filler, Python computes real hash).
- C++ header: `g++ -fsyntax-only gen/arm_qt.h` ok, static_assert 32B.
- Ring+doorbell: 2000 arms in 117.9 ms = 16,958 arms/s, 59.0 us/arm,
  Shell=explorer.exe, Userinit ok, tampered payload refused (hash).
- vhost-user: GET_FEATURES handshake over unix socket, reply
  req=1 flags=0x4 features=0x1. That is the real vhost-user transport.
- Run: `PYTHONHOME=~/workspace/toolroot/usr ~/workspace/toolroot/usr/bin/python3.12 proof.py`
  (system python stdlib mmap wiped in container; toolroot python works)

## Honest limits — generated, NOT run here
- CXX-Qt / PyO3 / napi-rs bindings: source generated from schema, not
  compiled — no cxx-qt/pyo3/napi crates cached, no node in container.
- Cap'n Proto: schema is real .capnp; wire framing is segment-table
  shape subset, NOT full capnp serialization (no capnp lib present).
  A capnp runtime can replace encode/decode without schema change.
- vsock: AF_VSOCK bind fails errno 99 in container (no guest);
  AF_UNIX doorbell used, same 1-byte protocol. No /dev/vhost either;
  vhost-user backend side needs only the unix socket, proven above.
- Guest is stand-in process, NOT NK, NOT VM. heart_backed=false.
- No zero-filled placeholders: unknown/tampered arms refused.

## Next
Wire ring+doorbell to NK served door (COM2 today) when vsock/vhost
device exists on host; compile bindings where crates/Qt/node exist.
