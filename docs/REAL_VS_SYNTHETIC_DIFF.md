# Real vs Synthetic Diff — Plan (blocked until a genuine reference lands)

Date: 2026-10-28. Decision (user, 2026-10-28): diff real Windows
DLLs against synthetic fixtures when the ISO lands. This document
is the preparation only. **No diff against real files has been
run.** No genuine Windows reference existed in the build VM at
writing time: `~/workspace/iso/` was empty, the browser ISO
download was still running with nothing landed, and no authentic
Windows files were present.

## Scope and prohibitions

- Read-only only. Never mount the reference read-write, never
  install or modify an ISO or a Windows installation, never write
  to the reference winroot, never copy Windows binaries into the
  repository or the tarball, never collect product keys,
  passwords, credentials, or private user data.
- No unofficial Windows sources. The reference must be the
  official Japanese Windows 10 Pro ISO/install the user supplies,
  or a user-authorized install. If no official checksum can be
  established, the reference stays UNVERIFIED and the diff is
  labelled as such.
- A diff proves parsing, inventory, and Contract only. It never
  proves execution, authenticity, activation, or licensing.
  Licensing evidence stays presence-only, weak, and capped at
  UNVERIFIED (`docs/VERIFICATION.md` §C1).
- Synthetic and real results are never mixed. Every output line
  carries its data source. The known labelling hazard (audit
  B12) applies here directly: `rustytree-inspect deps` labels a
  resolved DLL file "loaded-from-authentic-windows-files" even
  when the winroot is a synthetic fixture. Do not quote that
  label as proof of authenticity; the data-source label on the
  report is the authority.

## Synthetic baseline (verified 2026-10-28, `cargo run --bin rustytree -- demo`)

Generated fixture winroot, data source "synthetic fixture":

| File | Size | SHA-256 | Characteristics (from `fixtures.rs` + inspect output) |
|---|---|---|---|
| `Windows/System32/config/SOFTWARE` | 8,192 B | `dae8c796158861f4859493de525474aa27886ff0abb7c8a6c76c8ea941034c1b` | Hive reporting 10.0 build 19045; no edition/product name recorded; no SYSTEM hive in the plain fixture |
| `Windows/System32/ntdll.dll` | 1,536 B | `3237a745e4695fb0024119f99a76ef456052e257732d0d9cd98d745c4076bc48` | PE32+ x64, 2 sections (`.rdata`, `.reloc`), exports `NtCreateFile`, `RtlGetVersion` + 1 ordinal-only stub; code stubs are single `0xC3` bytes, never executed; cert table absent |
| `Windows/System32/kernel32.dll` | 1,536 B | `d511d45cbc6134f38440901b979160580773fb1eeee02a3802801378a435bd4c` | PE32+ x64, same 2-section layout, exports `ExitProcess` + 1 ordinal-only stub; cert table absent |
| `Windows/System32/user32.dll` | 1,536 B | `dffbdd90edc69ed456d72a44f7064ae9d133eb2b1804e0a14815d81d0f98acb9` | PE32+ x64, same 2-section layout, exports `MessageBoxA` + 1 ordinal-only stub; cert table absent |
| `hello32.exe` (fixture, at winroot root) | 1,024 B | `42429e89db5313c6a29d867370d4633be2cfdebea24cbc71697a1dafd79f1031` | PE32+ x64, imports `user32.dll!MessageBoxA` and `kernel32.dll!ExitProcess` only; no other imports |

Baseline inspect outcomes on the synthetic winroot (verified):

- `rustytree-inspect reference`: overall PARTIALLY VERIFIED;
  identity VERIFIED (10.0.19045, x64, machine 0x8664); integrity
  PARTIALLY VERIFIED (4 files inventoried, SYSTEM missing);
  licensing UNVERIFIED; compatibility PARTIALLY VERIFIED
  (ladder stages 1–2 PASSED, 3–10 BLOCKED).
- `rustytree-inspect deps hello32.exe`: both imports resolve
  from DLL files under the winroot; verdict "mapped, not
  functional".

All three fixture DLLs are the same size (1,536 B) and differ
only in the DLL-name string and the one or two export names.
That alone is the expected shape of the diff: real DLLs are
not minimal stubs.

## Diff dimensions (when the reference lands)

Run the script `tools/diff_real_vs_synthetic.sh` (see below).
It compares, side by side, synthetic vs real, on:

1. **Inventory and identity** — file presence for `CORE_FILES`
   (`ntdll.dll`, `kernel32.dll`, `user32.dll`, `SOFTWARE`,
   `SYSTEM`), sizes, SHA-256, PE machine/arch, certificate-table
   presence (presence only, never a verified signature), hive
   version/edition/product-name values. Expected direction
   (hypothesis, NOT TESTED): real files are orders of magnitude
   larger, SYSTEM is present, edition/product name are recorded,
   cert tables are present.
2. **PE structure** — section count/names, optional-header
   fields, data directories present (export, import, reloc,
   TLS, exception/`.pdata`, debug, certificate). Expected:
   synthetic has export + reloc only; real files are expected
   to carry import, TLS, and exception directories. Any
   directory present in one side and absent in the other is
   listed explicitly; absence in the synthetic side is a
   fixture limit, not a real-file finding.
3. **Exports and imports** — export-name sets and import
   closures for the three core DLLs and for the fixture
   `hello32.exe` against each winroot, via
   `rustytree-inspect deps` and the import-closure walk.
   Expected: synthetic export sets are 1–2 names; real
   export sets are large, and real import closures include
   `Nt*`/`Zw*` syscalls, forwarder targets, and
   `api-ms-win-*` / `KERNELBASE` dependencies that the
   fixtures do not model. GAP: no CLI today dumps a full
   export/import list for an arbitrary PE; the script uses
   the existing `deps`/`reference` reports plus `objdump -p`
   when available, read-only, and records when that fallback
   was unavailable. Do not invent export counts from memory.
4. **Ladder and verdict** — ladder stages 1–10 and the
   "mapped, not functional" verdict on both sides. Expected:
   stages 1–2 pass on both (Contract); stages 3–10 stay
   BLOCKED on both until an execution harness exists. A
   real-file diff must not upgrade any stage.
5. **Licensing dimension, separately** — presence-only
   licensing evidence on both sides, reported in its own
   section, never merged into identity/integrity outcomes.
   For an extracted ISO image, licensing is NOT APPLICABLE
   and the script must be run with `--extracted-image`.

## Procedure when the ISO lands

1. Confirm the file: exact path, size in bytes, and — if an
   official checksum can be established — SHA-256 comparison.
   Record provenance (source, edition, language `ja-JP`,
   extracted-image or mounted install) in the diff report.
   Do not run, mount read-write, or install the ISO.
2. Obtain a read-only winroot from the reference (read-only
   mount at `/mnt/win`, or a read-only extraction of the
   image contents). Verify with `rustytree-inspect disks`
   that no installer target is involved; the protected-disk
   rule (`docs/INSTALL_SAFETY.md`) applies throughout.
3. Run:
   ```sh
   ./tools/diff_real_vs_synthetic.sh --real-winroot /mnt/win --language ja-JP --extracted-image
   ```
   Omit `--extracted-image` only for a mounted live install.
   The script refuses a synthetic path, a missing winroot,
   and a winroot without the core DLLs, and exits without
   producing a diff.
4. Read the report for differences, not for a verdict. Fold
   stage-D evidence into `docs/EVIDENCE_LADDER.md` and the
   fail-closed D/E test only with the new evidence cited;
   update `docs/DEPENDENCY_MAP.md` with the real import
   sets, labelled as real-file parsing/resolution only.
5. Keep the synthetic baseline above unchanged. If a fixture
   builder changes, re-record the baseline hashes in this
   document first, with the commit that changed them.

## What this diff will not do

- No execution of any PE, real or synthetic. No entry point
  is called, no IAT is bound, no DLL code runs.
- No signature/catalog verification (no tooling/trusted
  root here; status stays UNVERIFIED).
- No decompilation, no transplant, no copying of Windows
  code or data into RustyTree. Inspection output is
  metadata (names, sizes, hashes, directory presence)
  only.
- No claim that a matching hash, a matching export name,
  or a passing ladder stage 1–2 means a program runs.
