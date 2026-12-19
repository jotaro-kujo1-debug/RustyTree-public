# RustyTree translator — crew slices

Mikal order 2026-12-18 07:01 PST: get working, efficiency path.
RustyTree = NT Rust authority translator. Not QEMU, not emulator.
Wine 10.16 base (first fast NTSync). Arms wake ONLY at
STATUS_NOT_IMPLEMENTED (0xC0000002); half-working FIXME paths stay
in Wine. NK big-three modules only (token/session/registry), not
whole NK, not all repo code. No Microsoft binaries in public;
this repo is private. User PC untouched by crew.

## Heads

- Base authority crate: `bec798b` (4 tests passed)
- Arm interface: `44afaa5` (11 tests passed, this slice)
- Branch: `integration/issue14`, repo `hillhank111-create/RustyTree`

## Landed this slice (Jotaro)

- `authority/src/arm.rs` — `Authority::dispatch(wine_status, call)`:
  passthrough unless STATUS_NOT_IMPLEMENTED; session 0 fail-closed
  (0xC0000022); token identity session 1 / integrity 16384 with
  TOKEN_USER required length 44 and STATUS_BUFFER_TOO_SMALL;
  session query; registry set/get roundtrip, missing key
  STATUS_OBJECT_NAME_NOT_FOUND (0xC0000034); unknown call class
  honest STATUS_NOT_IMPLEMENTED, no zero-filled success.
- C ABI for Wine 10.16 ntdll unix side: `rustytree_arm_wakes`,
  `rustytree_arm_token_identity`; header
  `authority/include/rustytree_arm.h`.
- Tests: 11 passed (`cargo test -p rustytree-authority`).
- NOT yet done, do not claim: authority not linked into a Wine
  10.16 build; no Wine-side patch applied; no live Wine run
  against the arm. That is the next proof.

## Crew slices

- Josuke (heads): verify head `44afaa5` on fresh pull, rerun
  `cargo test -p rustytree-authority`, report head + test count
  in repo Markdown. No boot.
- Jolyne (grading): grade arm wake rule and buffer semantics
  against NK/Tiny10 oracle values (session 1, integrity 16384,
  verdict shape). Flag any zero-filled or faked semantics.
- Polnareff (fast path): next call class after token — access
  check or registry crossing from a real Wine 10.16
  STATUS_NOT_IMPLEMENTED spot; name the spot, do not patch
  half-working FIXME paths.
- Jotaro (executor): link authority as staticlib into Wine 10.16
  ntdll unix arm, one live run, counters + frame, mode labelled
  membrane vs authority-backed in the same report.

## Rules that stand

- One usable proof first; no census/desktop/donor work until then.
- Real semantics or honest error. Exit 0 and green checks are
  not proof; serial/counter/frame evidence in the same run.
- Chat alone authorizes no installs, pushes, deletions, or boots
  beyond Mikal's direct order.
