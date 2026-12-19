# RustyTree — Master Spec implementation progress

Running record of the incremental implementation run under the Master
Architecture and Implementation Specification. Every stage is committed
separately. Nothing here claims a test passed unless it did; statuses use
VERIFIED / PARTIALLY VERIFIED / UNVERIFIED / BLOCKED / NOT TESTED.

Tool versions (this run): cargo 1.99.1 (5f94df478 2026-08-27),
rustc 1.99.1 (58cf8f9c3 2026-10-13), via rustup (not on default PATH).
Zero external crates (std only) throughout.

## Stage 0 — Baseline (2026-10-28)

Commands:
- `git status --short --branch` → clean tree, branch `master`
- `git log --oneline -5` → single commit `16b0b71 RustyTree: initial
  implementation (spoof, PE loader, ladder, docs)`
- `git rev-parse HEAD` → `16b0b71c8fb4c4b0348c4a93899fd7690f33356c`
- `cargo test --offline` → 27 passed, 0 failed, 5 ignored:
  synthetic_hive 6, synthetic_pe 7, synthetic_spoof 7,
  synthetic_ladder 7; real_disk_hive 2 ignored, real_disk_pe 3 ignored.
- `cargo test --offline -- --ignored` → 5 passed (SKIP messages), 0 failed.

Baseline status: VERIFIED (test counts re-run in this session).
Tree was clean; no concurrent-work dirt observed.

## Stage 1 — Windows ISO for reference

PRIORITY CORRECTION (parent handoff, 2026-10-28): Windows 10 Pro is the
first-priority reference generation. Windows 11 only as fallback, labeled
honestly. Windows 98/XP/7 stay NOT TESTED / planned.

CLI attempts made (official Microsoft endpoints only; no ISO downloaded
by CLI — see handoff below):

- Disk space: `/home/hatch` 99 GB free (100G volume, 1% used).
  `~/workspace/iso/` created; empty.
- Eval Center, Windows 11 Enterprise page
  (`https://www.microsoft.com/en-us/evalcenter/download-windows-11-enterprise`):
  HTTP 200. Page contains official fwlink `LinkId=2382600` → HEAD
  request resolved (302) to
  `26300.9457.260913-1737.26h2_ge_release_svc_refresh_CLIENTENTERPRISEEVAL_OEMRET_x64FRE_en-us.iso`
  on `software-static.download.prss.microsoft.com`, Content-Length
  8,225,329,152, Content-Type application/octet-stream. NOT downloaded:
  priority correction (Windows 10 first) arrived before any download.
- Eval Center, Windows 10 Enterprise page
  (`https://www.microsoft.com/en-us/evalcenter/download-windows-10-enterprise`):
  redirects to the Windows Experience Blog post "How to prepare for
  Windows 10 end of support by moving to Windows 11 today". The Windows 10
  Enterprise evaluation download is RETIRED. No ISO available there.
- `https://www.microsoft.com/en-us/software-download/windows11ISO`:
  HTTP 404 ("Page cannot be found"). Wrong/retired path.
- `https://www.microsoft.com/en-us/software-download/windows10ISO`:
  HTTP 200, title "Download Windows 10 Disc Image (ISO File)".
  Edition option value `2618` = "Windows 10 (multi-edition ISO)".
  Endpoint service embedded in page:
  `https://www.microsoft.com/software-download-connector/api/`.
  SDS methods found in Microsoft's own page JS: `GetSkuInformationByKey`,
  `GetProductDownloadLinksBySku`, `GetProductDownloadLinkForFriendlyFileName`;
  session flow via CMS mashup `ContentInclude2` rendering. CLI link
  generation was NOT pursued further: see handoff.
- No published SHA-256 checksum was retrieved from any page fetched
  (none was present in the fetched HTML). Any ISO obtained later is
  UNVERIFIED until a checksum from an official source is compared.

HANDOFF: the parent started a browser task to download the Windows 10
Pro (multi-edition) 64-bit English ISO directly from Microsoft's
official download page. All CLI download attempts STOPPED by parent
instruction — no double download, no other source. Browser task in
progress at time of writing; its result (ISO path or failure) will be
delivered by the parent. Until then, Stages 2–6 proceed with synthetic
fixtures and gated real-file tests. ISO status: NOT OBTAINED (pending
browser task). No unofficial mirrors, torrents, or UUP sources were used.
Nothing was installed, booted, or modified.

CORRECTION (user, via MEMORY.md, 2026-10-28): the reference ISO
language is Japanese — a Windows 10 Pro Japanese install is the
reference target; Windows 11 only as a labeled fallback. DISCREPANCY
FLAGGED FOR THE PARENT: the browser task described in the handoff
targets the English ISO. This run does not conflate the two: any
English ISO delivered will be validated and labeled honestly as
English, and the Japanese reference remains pending unless the parent
confirms otherwise. Language is recorded per reference in the
verification subsystem (Stage 2) and the compatibility matrix
(Stage 4). No action on the browser task is taken from here.

## Stage 2 — Windows Reference Verification subsystem

Implemented (commit pending at record time; see git log):

- New modules: `src/sha256.rs` (FIPS 180-4, std only; constants
  cross-checked against Python `decimal` at 60 digits; tested against
  FIPS known-answer vectors incl. 1,000,000 × 'a') and
  `src/verify.rs` (identity / integrity / licensing / fail-closed
  gate / render). Registered in `src/lib.rs`; exposed via
  `rustytree-inspect verify` only (runtime binary untouched).
- CLI: `verify [--language TAG] [--extracted-image] [--strict]
  [--require-licensing]`; exit 0 unless overall FAILED (or, with
  --strict, unless overall VERIFIED). Language is caller-declared
  provenance, never inferred. Docs: `docs/VERIFICATION.md`;
  module map updated in `docs/MODULES.md`.
- Tests: `tests/synthetic_verify.rs` (15 tests) +
  `tests/real_disk_verify.rs` (3 tests, gated, skip cleanly).
  Full suite after Stage 2: 42 passed, 0 failed, 8 ignored;
  `--ignored` run: 8 passed (SKIP messages). `cargo build --release`:
  0 warnings. Clippy: 6 pre-existing warnings in older files only;
  none in new code.
- Verification semantics: outcomes VERIFIED / PARTIALLY VERIFIED /
  UNVERIFIED / FAILED / NOT APPLICABLE with written proofs;
  provenance required for reference comparisons; signature status
  always UNVERIFIED here (no tooling/trusted root); licensing
  NOT APPLICABLE for extracted images, UNVERIFIED otherwise, no key
  material ever read (denylist tested); fail-closed gate tested both
  ways. Disk identity via stable /dev/disk/by-id resolution;
  environment classification honest (Synthetic only when
  caller-labeled; VM only as labeled weak heuristic).
- Real-file status: UNVERIFIED / NOT TESTED — no authentic files in
  this VM; gated suites skip. Awaiting the browser-downloaded ISO
  (Stage 1 handoff) for real-file runs.

### Stage 2 correction — hive licensing evidence is WEAK evidence only

Applied after the initial Stage 2 commit (separate commit):

- `Hive::has_value` added to `src/registry.rs`: presence-only, never
  touches value bytes.
- Licensing section of `src/verify.rs` rewritten: presence markers
  (`ProductId`, `DigitalProductId`, `InstallDate`) via `has_value`;
  value markers `EditionID`/`ProductName` only; WPA key + SPP key
  presence; `LicensingReport` gained a `markers` field; outcome caps
  at Unverified for live installs (NotApplicable for extracted
  images); guidance note when no markers exist; `verify_mandatory`
  docs updated.
- Fixtures: `build_software_hive_with_markers` (FAKE values) and
  `build_system_hive` (optional `WPA` subkey);
  `write_fixture_winroot_with_markers`.
- Tests: 4 new tests in `tests/synthetic_verify.rs` (presence
  detected, key material never rendered, presence never upgrades to
  VERIFIED, guidance note). Full suite at correction time: 56 passed
  (incl. 10 Stage 3 tests, committed separately), 0 failed,
  8 ignored.
- Docs: `docs/VERIFICATION.md` §C1 documents all four corrections
  (markers on unactivated/evaluation/pirated installs;
  DigitalProductId presence ≠ cryptographic validation; slmgr state
  from sppsvc/tokens.dat; KMS/emulated-KMS carries activation-looking
  data).

## Stage 3 — Protected-disk installation safety subsystem

Implemented (committed separately):

- New module `src/install_safety.rs` (517 lines): read-only
  discovery via `lsblk -P` + `/dev/disk/by-id` stable identity;
  Windows markers on mounted partitions via read-only path presence
  incl. case-insensitive EFI walk; whole-disk protection when ANY
  partition contains Windows; fail-closed `evaluate_target` with NO
  override parameter; `fingerprint_disk` + `revalidate_target`; no
  destructive operations anywhere in the module.
- CLI: `rustytree-inspect disks` (read-only). Live smoke test on
  this VM: 4 disks (vda–vdd), no Windows markers, all ALLOWED;
  stable IDs reported as unresolved (no /dev/disk/by-id entries in
  this VM) — reported honestly, not fabricated.
- Tests: `tests/synthetic_install_safety.rs` (10 tests, synthetic
  layouts only): protected whole-disk, uninspectable partition
  refuses, fingerprint changes detected, no-override API shape.
- Docs: `docs/INSTALL_SAFETY.md` (design + test results).
- Full suite at commit time: 56 passed, 0 failed, 8 ignored.
  Clippy: 6 pre-existing warnings in older files only.

## Stage 4 — Ladder extension + multi-generation matrix

(To be filled in.)

## Stage 5 — Security / Linux-host protection

(To be filled in.)

## Architectural redirection — reference-independent work first

Per parent handoff (2026-10-28): do not stall on the Windows
reference. New priority order: reference-requirements audit,
reference-independent test suite, Windows Reference Adapter,
composable verification, evidence ladder A–E, external validation
procedure. The browser ISO download continues in parallel
(parent-owned); nothing below blocks on it.

### Reference-independent test suite (gap coverage)

- `src/pe_loader.rs`: forwarder export detection (audit B9, first
  step only — detection, not chain resolution). `Export` gained
  `is_forwarder`; `PeImage` stores the export-directory size;
  `MappedImage::resolve`/`resolve_ordinal` skip forwarders;
  `MappedImage::resolve_forwarder` returns the target string.
  Fixture builder generalized (`build_dll_pe_named_fwd`) with a
  forwarder-string region inside the export directory; the declared
  directory size now covers tables + forwarder strings but NOT the
  code stubs (stub RVAs must not look like forwarders).
- New synthetic-integration tests: PE32 ABI constants, truncated /
  corrupt PE handling (incl. map-time failure when section data is
  missing), RVA mapping edges, forwarder detection; hive
  truncation / corrupt root offset / corrupt nk signature / missing
  version key; version-triple consistency across all five views
  (KUSER/PEB/RtlGetVersion/GetVersionEx/uname) with a 6.3.9600
  triple; corrupted-hive verification, reference-mismatch
  fail-closed, cert-table presence recorded but never verified.
- Unit tests (TEST CLASS: unit) inside `src/verify.rs`
  (`combine_overall` transitions) and `src/install_safety.rs`
  (`parse_lsblk_line`).
- Full suite at commit time: 73 passed, 0 failed, 8 ignored
  (unit 6, synthetic_hive 9, synthetic_install_safety 10,
  synthetic_ladder 7, synthetic_pe 11, synthetic_spoof 8,
  synthetic_verify 22); `--ignored` run: 8 passed (SKIP).

### Windows Reference Adapter (read-only, inspect tooling only)

- New module `src/reference_adapter.rs`: composes `verify_winroot`
  (dimensions A–C) with a component inventory (`CORE_FILES`,
  present/missing + size + SHA-256 + arch + cert presence),
  explicit UNAVAILABLE checks (signature verification, activation
  state, physical-vs-VM, live disk identity for extracted images),
  dimension D (compatibility: ladder + import closure for a
  supplied `--exe`, capped at PARTIALLY VERIFIED), and
  per-generation mechanism notes (Win98 Win9x-format caveat, XP/7
  SPP differences, Win10/11 reference priority).
- CLI: `rustytree-inspect reference [--language TAG]
  [--extracted-image] [--exe <exe>]`. No keys/credentials/private
  data collected (reuses presence-only licensing collection).
- Tests: `tests/synthetic_adapter.rs` (7 tests) +
  `tests/real_disk_adapter.rs` (1 gated test, skips cleanly).
  Docs: `docs/REFERENCE_ADAPTER.md`; module map updated.
- Status: implemented + synthetic-tested (stage C); stage D
  NOT TESTED — no genuine reference in this VM.

## Stage 4 — Ladder extension + multi-generation matrix

- Ladder extended to the spec's 10 stages (`src/ladder.rs`):
  stages 7–10 BLOCKED with reasons (7: small real app — no
  execution harness; 8: GUI window + message loop — no GUI
  backend; 9: graphics/audio/network/launchers/anti-cheat/DRM —
  no backends, launchers/anti-cheat/DRM deferred; 10: expansion by
  dependency evidence — no execution + no genuine reference import
  data). Stages 3–6 remain BLOCKED as before. Tests updated
  (`tests/synthetic_ladder.rs`: 10 results, stages 3–10 blocked,
  level annotations + stage names asserted).
- Compatibility matrix: `docs/COMPATIBILITY_MATRIX.md` covering
  Win98/XP/7/10/11. Every per-generation cell NOT TESTED (no
  reference systems); synthetic-generic evidence labeled as such;
  Win10 Pro first priority, Win11 labeled fallback; Win98
  registry-format caveat recorded. Dependency-map extension to
  real DLLs documented as pending the reference (Stage 1).
- Staged evidence ladder A–E: new module `src/evidence.rs`
  (32 features, per-stage evidence/blocker notes, fail-closed D/E
  assertions in `tests/synthetic_evidence.rs`), CLI
  `rustytree-inspect evidence`, doc `docs/EVIDENCE_LADDER.md`.
  Current summary: 23/32 implemented, 2 unit-tested, 25
  synthetic-tested, 0 reference-tested, 0 real-app-tested.

### External validation procedure

- `docs/EXTERNAL_VALIDATION.md`: read-only, user-run procedure for
  a Windows PC the user is authorized to inspect; sanitized report
  (hashes, versions, PE metadata, status outputs only); prohibitions
  stated explicitly (no connections, no uploads, no privileged
  installs, no host security changes, no destructive disk ops).
- Collection script `tools/Collect-RustyTreeReference.ps1`:
  allowlisted version values only (never ProductId /
  DigitalProductId / key material), SHA-256 hashes of core files +
  hives, FileVersionInfo metadata, license STATUS only with a weak-
  evidence warning; writes only the local report file; degrades to
  "unavailable" entries instead of failing; never requests
  elevation. Reviewed (brace/paren balance + forbidden-cmdlet
  scan) but NEVER EXECUTED — no PowerShell/Windows environment in
  this VM; first run is the user's, on their own machine.

## Stage 5 — Security / Linux-host protection (Master Spec §7)

Implemented (inspect-first, smallest architecture):

- New module `src/security.rs`: sealed `Policy` (no setters — a
  policy cannot be relaxed after construction; `custom` rejects
  writable winroot / network / devices / new privileges and
  out-of-scratch writes, fail-closed), read-only `assess_host`
  (bwrap, user namespaces, seccomp mode, Landlock, OS id),
  `trial_enforcement` (runs `true` inside bwrap, read-only),
  `assess_enforcement` distinguishing SIMULATED (policy valid)
  from ENFORCED (trial proved), with a gap list.
- CLI: `rustytree-inspect security`. Observed on this Ubuntu VM:
  bwrap unavailable, user namespaces available, seccomp active
  (mode 2), Landlock unknown, OS id ubuntu, Zorin checks PENDING,
  HOST PROTECTED: NOT ENFORCED (gaps listed). No host changes,
  no privileges, nothing persistent.
- Tests: `tests/synthetic_security.rs` (6 tests: policy
  validation/rejection, host detection invariants, simulated-vs-
  enforced distinction, CLI smoke). Docs: `docs/SECURITY.md`.
- The bwrap command builder stays in `sandbox.rs` (unchanged);
  this module owns the policy it must satisfy, and any future
  execution path must pass `Policy::validate` +
  `assess_enforcement` first.

## Stage 6 — Master report + deliverables

- README.md / STATUS.md updated: 10-stage ladder, 90-test suite,
  new modules (verify, install_safety, reference_adapter,
  evidence, security), forwarder detection row, stale counts
  fixed (hive 9 tests, PE 11 tests).
- `docs/MASTER_REPORT.md` written: build/test results,
  verification capabilities + limitations (+ the §C1 licensing
  correction), binary inventory + integrity (no authentic files),
  compatibility matrix, dependency-map summary, protected-disk
  design + tests, security enforcement evidence, verified /
  partial / blockers / untested, human actions, single top
  milestone, ISO outcome, external-validation path.
- Tarball rebuilt: `/tmp/rustytree.tar.gz` (141,412 bytes, 68
  entries, built with `git archive --prefix=rustytree/ HEAD`;
  excludes `target/` + `.git` by construction — only `.gitignore`
  matches ".git"; no Windows files inside — verified by listing
  scan), re-verified by extracting to `/tmp/rt-verify` and
  running `cargo test --offline` there: 90 passed, 0 failed,
  9 ignored. NOTE: the pre-existing `/tmp/rustytree.tar.gz` from
  the initial build was gone when Stage 6 ran (/tmp is
  ephemeral); this tarball was rebuilt fresh from HEAD.
- Final suite state: 90 passed, 0 failed, 9 ignored (gated
  real-disk suites SKIP); clippy 6 pre-existing warnings only;
  release build 0 warnings.
