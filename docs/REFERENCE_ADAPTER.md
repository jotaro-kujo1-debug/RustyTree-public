# Windows Reference Adapter

The adapter (`src/reference_adapter.rs`, exposed via
`rustytree-inspect reference`) inspects a genuine Windows
installation ONLY when one is available, and produces a report in
the SAME shape as the synthetic verification output — same
dimensions, same outcome vocabulary, one data-source label — so
that stage-D evidence (tested against a genuine reference) can be
compared field-for-field with stage-C evidence (synthetic
fixtures).

Harkinian separation: the adapter lives in the inspection tooling
only. It is NOT part of the distributable runtime binary.

## What it does (read-only, by construction)

- Runs the verification subsystem (`verify_winroot`): installation
  identity, file integrity, licensing evidence, fail-closed gate
  semantics — unchanged.
- Inventories expected system components (`CORE_FILES`: ntdll.dll,
  kernel32.dll, user32.dll, SOFTWARE, SYSTEM): present/missing,
  size, SHA-256, PE architecture, certificate-table presence.
  Missing components are recorded explicitly, never assumed.
- Lists UNAVAILABLE checks separately from failures: signature /
  catalog verification (no tooling/trusted root), activation-state
  verification (needs a running system + sppsvc/tokens.dat),
  physical-vs-VM determination (weak heuristic only), and — for
  extracted images — live disk identity. UNAVAILABLE is never a
  pass and never a failure.
- Dimension D, runtime compatibility, when `--exe <exe>` is given:
  ladder stages 1–2 + import closure for that executable, capped at
  PARTIALLY VERIFIED (Contract only; no execution exists). Without
  an executable the dimension is NOT APPLICABLE.
- Per-generation mechanism notes: older generations lose modern
  mechanisms; those checks become NOT APPLICABLE with reasons.
  Windows 98 registry files use the Win9x format, not the NT `regf`
  hive format: registry-based identity is NOT APPLICABLE for Win98
  with this parser.

## What it never does

- Never modifies the installation: no writes, no read-write mounts,
  no registry writes, no process launches. Only `std::fs` reads.
- Never collects product keys, passwords, credentials, or private
  user data. Licensing evidence reuses the presence-only collection
  in `verify.rs` (see `docs/VERIFICATION.md` §C1: hive licensing
  evidence is WEAK, caps at UNVERIFIED, fail-closed gating rests on
  integrity evidence).
- Never infers authenticity from "boots" or "appears activated":
  no such input exists anywhere in the adapter.

## Composable verification

Four dimension outcomes, reported independently:

| Dimension | Source |
|---|---|
| Installation identity | `verify::identify_installation` |
| File integrity | `verify::inventory_system_files` + reference comparisons |
| Licensing evidence | `verify::licensing_evidence` (weak, capped) |
| Runtime compatibility | ladder + import closure (capped at PARTIALLY VERIFIED) |

Each dimension is VERIFIED / PARTIALLY VERIFIED / UNVERIFIED /
FAILED / NOT APPLICABLE. Dimensions vary independently: licensing
NOT APPLICABLE (offline image) does not drag identity/integrity
down, and compatibility PARTIALLY VERIFIED never upgrades the
others.

## Usage

```sh
rustytree-inspect --winroot /mnt/win reference [--language ja-JP] [--extracted-image] [--exe /path/to/app.exe]
```

## Tests

- `tests/synthetic_adapter.rs` (7 tests): source labeling,
  component listing incl. explicitly-missing SYSTEM, unavailable
  checks, compatibility cap, key-material redaction, empty-winroot
  behavior, Win7 generation notes, per-dimension outcomes, CLI
  smoke test.
- `tests/real_disk_adapter.rs` (1 test, gated
  `LINDOWS_REAL_DISK=1`): collects on a real winroot without
  modifying it; skips cleanly without real files.

## Status

UNVERIFIED / NOT TESTED against a genuine reference: no authentic
Windows files exist in the build VM. The adapter is implemented and
synthetic-tested (stage C); stage D awaits the reference ISO (see
`docs/MASTER_SPEC_PROGRESS.md`, Stage 1).
