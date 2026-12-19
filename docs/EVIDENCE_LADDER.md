# Evidence Ladder A–E

For every feature, what is proven at each stage — with the evidence
cited. No stage is marked complete without evidence. A missing
Windows reference must NOT block stages A–C.

## Stages

| Stage | Meaning | Data source | Evidence required |
|---|---|---|---|
| A | Implemented | code | Real code exists. An explicit stub is NOT implementation. |
| B | Unit-tested | unit tests | Deterministic `#[cfg(test)]` unit tests (TEST CLASS: unit). |
| C | Synthetic integration-tested | synthetic fixture | A test in `tests/synthetic_*.rs` exercises the feature on fixtures. Proves the mechanism; nothing about real files. |
| D | Tested against a genuine Windows reference | genuine reference | The reference adapter ran against genuine files; results recorded. Blocked until a reference exists. |
| E | Tested with a real Windows application running | execution | A real application ran under RustyTree. Blocked until an execution harness exists. NOT APPLICABLE for inspection tooling. |

## Rules

- A `true` cell cites its evidence in `src/evidence.rs`. A `false`
  cell states the blocker.
- D and E are false for every feature today. The fail-closed test
  `tests/synthetic_evidence.rs::no_feature_claims_reference_or_execution_evidence_without_a_reference`
  asserts that; flipping a D or E cell requires citing the new
  evidence AND updating that test.
- The 10-stage PE execution ladder (`src/ladder.rs`) is a different
  axis: it reports per-executable progress (parse → execute → GUI
  → …). The A–E ladder reports per-feature evidence. Both are
  shown by `rustytree-inspect` (`ladder` and `evidence`).
- Theseus levels (Identity / Contract / Behavior / Integration)
  classify what a stage proves; inspection tooling is labeled
  "Inspection" (it inspects rather than reproduces Windows).

## Current summary

See `rustytree-inspect evidence` for the live table. At the time
of writing: 23 of 32 features implemented, 2 unit-tested, 25
synthetic-tested, 0 reference-tested, 0 real-app-tested. (The 25
includes stub-behavior tests for the GUI/message-box/graphics
stubs, labeled as such in the table.) The two
unit-tested features are the verification gate rules and the
lsblk-line parser. Notable honest gaps: TLS parsing, .pdata
parsing, forwarder chain resolution, the execution harness, WoW64,
and the EditionBuildNumber nuance are NOT IMPLEMENTED; GUI /
message-box / graphics are stubs only; NTFS mount code is
implemented but untested; sandbox enforcement is planning-only
(Zorin OS checks PENDING).

## Usage

```sh
rustytree-inspect evidence
```
