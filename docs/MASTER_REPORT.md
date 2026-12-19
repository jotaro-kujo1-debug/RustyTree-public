# RustyTree — Master Report

Date: 2026-10-28. Scope: Master Architecture Spec incremental
implementation run (Stages 0–6) plus the architectural redirection
(reference-independent work first). All statuses use the outcome
vocabulary VERIFIED / PARTIALLY VERIFIED / UNVERIFIED / FAILED /
NOT APPLICABLE, plus BLOCKED / NOT TESTED where noted. Nothing in
this report claims real execution, Zorin verification, or
authenticity without evidence.

## 1. Build and test results

- Toolchain: cargo 1.99.1, rustc 1.99.1, zero external crates,
  fully offline (`cargo test --offline`). No installs were needed
  during this run (no packages, no tools, no downloads by this
  agent; the only downloads probed were the Stage 1 Microsoft
  endpoint checks, which fetched pages/headers only and saved
  nothing).
- `cargo build --release`: 0 warnings.
- Clippy (`cargo clippy --offline`): 6 warnings, all pre-existing
  in older files (fixtures, pe_loader, registry, spoof_nt,
  sandbox); none in any code written during this run.
- Full suite: **90 passed, 0 failed, 9 ignored** (2026-10-28):

| Suite | Passed | Ignored | Class |
|---|---|---|---|
| unit tests (in `src/verify.rs`, `src/install_safety.rs`) | 6 | 0 | unit |
| `synthetic_hive` | 9 | 0 | synthetic-integration |
| `synthetic_install_safety` | 10 | 0 | synthetic-integration |
| `synthetic_ladder` | 7 | 0 | synthetic-integration |
| `synthetic_pe` | 11 | 0 | synthetic-integration |
| `synthetic_spoof` | 8 | 0 | synthetic-integration |
| `synthetic_verify` | 22 | 0 | synthetic-integration |
| `synthetic_adapter` | 7 | 0 | synthetic-integration |
| `synthetic_evidence` | 4 | 0 | synthetic-integration |
| `synthetic_security` | 6 | 0 | synthetic-integration |
| `real_disk_hive` / `real_disk_pe` / `real_disk_verify` / `real_disk_adapter` | 0 | 9 | real-interop (gated) |

- `--ignored` run: 9 passed (all SKIP with clear messages — no
  real Windows files in this VM).
- Git: incremental commits per stage/milestone (see
  `docs/MASTER_SPEC_PROGRESS.md` for the running record and
  `git log` for the 10 commits in this run, from the Stage 2
  correction through the clippy fixup, on top of the 4 earlier
  commits).

## 2. Verification capabilities and limitations

Implemented (`src/verify.rs`, `src/sha256.rs`, exposed via
`rustytree-inspect verify` only; the runtime binary is untouched):

- Installation identity: generation (heuristic version-number
  mapping incl. 98/XP/7/8/8.1/10/11), edition, build, arch (from
  ntdll.dll's PE machine field), install location, physical disk
  via STABLE device identity (`/dev/disk/by-id`, partition UUIDs —
  never bare `/dev/sdX` alone); environment classified as
  Physical / VM / Synthetic / Unknown, with VM-vs-physical
  documented as a weak heuristic, never proof.
- System-file integrity: inventory of exe/dll/sys/efi/mui (+
  hives), SHA-256 per file (hand-rolled FIPS 180-4, tested against
  FIPS vectors incl. 1,000,000 × 'a'), byte-for-byte comparison
  when two candidates exist, reference comparison only with stated
  provenance (empty provenance can never yield VERIFIED),
  certificate-table PRESENCE recorded only. Signature/catalog
  verification is UNVERIFIED by construction (no tooling, no
  trusted root here); presence is never a verified signature.
  Hash mismatches do NOT imply malware.
- Licensing/activation: presence + edition/channel markers only,
  read-only; NEVER reads or stores product keys, passwords, or
  credentials (denylist tested). Hive licensing evidence is WEAK
  evidence only (see §2.1) and caps at UNVERIFIED; offline images
  are NOT APPLICABLE with a written explanation. Fail-closed gate
  (`verify_mandatory`, `--strict`) rests on integrity evidence,
  not hive-key presence.
- Outcomes: VERIFIED / PARTIALLY VERIFIED / UNVERIFIED / FAILED /
  NOT APPLICABLE with written proofs; overall rule: any FAILED →
  FAILED; identity/integrity UNVERIFIED → UNVERIFIED; any
  PARTIALLY VERIFIED → PARTIALLY VERIFIED; licensing NOT
  APPLICABLE (offline) does not drag the overall result down.

### 2.1 The licensing-evidence correction (user-confirmed)

Hive licensing checks are EVIDENCE, never proof, because: (1)
ProductId, DigitalProductId, InstallTime/InstallDate exist on
unactivated, evaluation, and pirated installs too; (2)
DigitalProductId presence is not cryptographic validation —
genuine validation needs Microsoft's activation infrastructure
and signed license data; (3) slmgr state comes from sppsvc and
tokens.dat, not hive keys, and WPA data exists on unactivated
machines; (4) KMS-activated installs (including emulated KMS)
carry full activation-looking data. Documented in
`docs/VERIFICATION.md` §C1, in code comments, and tested
(presence detected, key material never rendered, presence never
upgrades to VERIFIED, guidance note when no evidence exists).

### 2.2 Composable verification

Four dimensions reported independently by the Reference Adapter
(see §5): installation identity, file integrity, licensing
evidence, runtime compatibility — each with its own outcome.
Overall results never infer authenticity from "boots" or "appears
activated": no such input exists anywhere in the code.

### 2.3 Limitations

- No authentic Windows files in this VM: all real-file results are
  UNVERIFIED / NOT TESTED.
- No signature-verification tooling or trusted root.
- No WIM/ESD extraction tooling installed.
- Hive parser: no transaction-log replay, no `db` big-data
  records (fails cleanly on unknown structures; never panics).
- Reference language (Japanese) is caller-declared provenance
  only; nothing infers language from file contents.

## 3. Binary inventory and integrity results

- **No authentic Windows files exist in the build VM.** The
  bounded read-only audit found zero authentic Windows files
  (mounted volumes, `/mnt`, `/media`, `/opt`, `/tmp`, home dirs,
  `/efi`, `/boot`, `/srv`); no NTFS partition exists here.
- SHA-256 inventory of core System32 files (ntdll/kernel32/
  user32) against genuine files: NOT TESTED — no reference.
  The inventory code is implemented and synthetic-tested
  (fixture DLLs inventoried with hashes, arch, cert-table
  presence); it awaits stage-D evidence.
- The adapter's component inventory lists all five expected core
  files (present/missing, size, hash, arch, cert presence) on
  every run; on fixture trees the SYSTEM hive is explicitly
  MISSING (the fixture has none) — recorded, never assumed.

## 4. Compatibility matrix

See `docs/COMPATIBILITY_MATRIX.md`. Summary: every
per-generation cell (Win98/XP/7/10/11) is NOT TESTED — no
reference systems exist here. Synthetic-generic evidence is
labeled as such and proves nothing per generation. Windows 10
Pro is first priority; Windows 11 only as a labeled fallback;
Win98/XP/7 stay NOT TESTED / planned. Win98's registry files use
the Win9x format (not NT `regf`), so registry-based identity is
NOT APPLICABLE for Win98 with this parser. 32-bit execution
(WoW64), GUI, graphics/audio/network, drivers (.sys),
launchers/anti-cheat/DRM are BLOCKED with reasons.

## 5. Reference adapter and evidence ladder

- Windows Reference Adapter (`src/reference_adapter.rs`,
  `rustytree-inspect reference`): read-only inspection of a
  genuine installation when available; same report shape and
  outcome vocabulary as synthetic verification; component
  inventory; UNAVAILABLE checks listed separately from failures
  (signature verification, activation state, physical-vs-VM,
  live disk identity for extracted images); dimension D
  (compatibility) capped at PARTIALLY VERIFIED; per-generation
  mechanism notes. Harkinian separation: inspection tooling only,
  never in the distributable runtime. Status: implemented +
  synthetic-tested (7 tests + 1 gated); stage D NOT TESTED.
- Evidence ladder A–E (`src/evidence.rs`,
  `rustytree-inspect evidence`): 32 features with per-stage
  evidence/blocker notes. Current summary: **23/32 implemented,
  2 unit-tested, 25 synthetic-tested, 0 reference-tested, 0
  real-app-tested.** D/E are false everywhere, enforced by a
  fail-closed test. Not implemented: TLS parsing, .pdata
  parsing, forwarder chain resolution, execution harness, WoW64,
  EditionBuildNumber nuance; GUI/message-box/graphics are stubs
  only; NTFS mount code is implemented but untested; sandbox
  enforcement is planning-only.
- Reference-requirements audit (`docs/REFERENCE_REQUIREMENTS.md`,
  R1–R30): which checks genuinely need a reference vs. which are
  provable with fixtures + public specs. Mechanism rows need no
  reference; coverage/behavior/activation/execution rows do.
- 10-stage PE execution ladder (`src/ladder.rs`): stages 1–2 pass
  on fixtures (Contract only); stages 3–10 BLOCKED with reasons.
  No execution exists.

## 6. Dependency-map summary

`rustytree-inspect deps` / `nt_services::walk_import_closure`
classifies every import as implemented / delegated-to-Linux /
loaded-from-authentic-Windows-files / stubbed / unsupported, with
Theseus levels; verdict is always "mapped, not functional"
without an NT layer. Forwarder exports are now detected
(`is_forwarder`; `resolve()` never returns a forwarder RVA as an
address; `resolve_forwarder()` returns the target string) —
chain resolution is NOT implemented. The API list is provisional:
extending the map to the ISO's real DLLs (real export tables,
forwarder chains, NT syscall surface) requires the genuine
reference and is pending Stage 1. NT syscall imports are
detected and reported missing (no NT layer).

## 7. Protected-disk design and test results

`src/install_safety.rs` (detection + decision API only — no
installer exists and no destructive disk operations exist
anywhere in the codebase):

- Read-only discovery (`lsblk -P`, `/dev/disk/by-id` stable
  identity, `/sys` fallback) + Windows markers on mounted
  partitions via read-only path presence (incl.
  case-insensitive EFI walk).
- Fail-closed rules: whole physical disk protected if ANY
  partition contains Windows; protected targets REFUSED with NO
  override parameter and no confirmation bypass; refuse on
  ambiguity/uninspectable; `fingerprint_disk` +
  `revalidate_target` for pre-write revalidation; abort if
  identity/contents change.
- Tests: 10 synthetic-layout tests + 1 unit test; live `disks`
  smoke test on this VM reported 4 disks, no Windows markers,
  all ALLOWED, stable IDs honestly unresolved. No reference
  install, EFI partition, boot file, recovery partition, or
  shared partition is ever modified (nothing in the module can
  modify anything). See `docs/INSTALL_SAFETY.md`.

## 8. Security enforcement evidence

`src/security.rs` + `rustytree-inspect security` (see
`docs/SECURITY.md`):

- Sealed `Policy`: no setters, no relaxation API; construction
  rejects writable winroot, network, devices, new privileges,
  and out-of-scratch writes (fail-closed).
- Host detection (read-only): this Ubuntu VM reports bwrap
  UNAVAILABLE, user namespaces available, seccomp active
  (mode 2, filter), Landlock unknown, OS id `ubuntu`.
- Enforcement trial (run `true` in bwrap, read-only): UNAVAILABLE
  (bwrap not installed). Result: **HOST PROTECTED: NOT ENFORCED
  — simulated policy only**, with gaps listed. No host changes,
  no privileges, nothing persistent.
- Zorin OS checks: PENDING verification on the user's machine;
  nothing claims Zorin verification from Ubuntu. Installing
  bwrap (user-space, no host changes) is the single action that
  would let the trial prove enforcement here; a seccomp filter
  policy is future work.

## 9. Verified / partial / blockers / untested

| Status | Items |
|---|---|
| VERIFIED (mechanism, synthetic) | PE parsing/mapping/relocations (both archs), import/export parsing, forwarder detection, hive parsing, version reporting + 5-view consistency, SHA-256, verification subsystem + gate, protected-disk decisions, policy validation, evidence-ladder reporting |
| PARTIALLY VERIFIED | Verification overall on fixture winroots (identity/integrity PARTIALLY VERIFIED — no provenance references, no signature tooling); compatibility dimension (Contract only, capped) |
| UNVERIFIED | All real-file results; signature/catalog status; licensing evidence (capped); generation identification from real hives |
| BLOCKED | Execution harness (B1), NT syscall layer (B2), IAT binding (B3), TLS (B4), exception/unwind (B5), GUI backend (B8), graphics/audio/network (B15), WoW64 (B14), .sys drivers, launchers/anti-cheat/DRM (B19); ladder stages 3–10; enforcement (bwrap absent) |
| NOT TESTED | Every per-generation matrix cell; stage-D adapter runs; real-DLL dependency map; NTFS mount against a real volume; the external-validation script (never executed — no Windows/PowerShell here); Zorin-specific checks |

## 10. Human actions genuinely required

1. **Provide the Windows reference.** The browser ISO download
   (Windows 10 Pro multi-edition 64-bit, English — see §11) is in
   progress with the parent agent. If it fails, the fallback is
   the external-validation procedure (§12) or mounting the
   user's real Windows install read-only on the target machine.
2. **Run the external-validation procedure** on a Windows PC the
   user is authorized to inspect, inspect the sanitized JSON,
   and share it back manually (see `docs/EXTERNAL_VALIDATION.md`).
3. **Confirm the target partition device** before any future
   install work (the protected-disk subsystem refuses protected
   targets regardless, but the human confirmation is still
   required by the original audit).
4. **Architectural decisions at milestones**: 64-bit-only vs
   WoW64, harness approach (JIT/interpreter/emulator core), GUI
   backend. No decision is needed now; no code assumes one.
5. **Approve any privileged operation before it happens.** None
   was performed or is needed for anything in this report.
   Installing bwrap (user-space) needs no approval beyond the
   existing tool-download authorization.

## 11. ISO outcome (Stage 1)

NOT OBTAINED by this agent. CLI routes probed (official
Microsoft endpoints only, pages/headers fetched, nothing
saved): Evaluation Center Windows 11 Enterprise page (HTTP 200,
official fwlink resolved to an 8,225,329,152-byte en-us ISO —
NOT downloaded, Win10 priority correction arrived first);
Evaluation Center Windows 10 Enterprise page (redirects to a
retired end-of-support post — no ISO); `software-download/
windows11ISO` (HTTP 404); `software-download/windows10ISO`
(HTTP 200, edition option `2618` = "Windows 10 (multi-edition
ISO)"). CLI link generation was STOPPED per handoff: the parent
started a browser task downloading the Windows 10 Pro
multi-edition 64-bit ISO from Microsoft's official page. No
published SHA-256 was retrieved from any fetched page — any ISO
obtained is UNVERIFIED until an official checksum is compared.
No unofficial mirrors, torrents, UUP, or bypasses were used.
`~/workspace/iso/` exists and is empty (99 GB free at probe
time). **Discrepancy, unresolved:** the reference language is
Japanese (user correction), but the browser task targets the
English ISO; any English ISO delivered must be labeled honestly
as English, and the Japanese reference stays pending unless the
parent confirms otherwise. No ISO was installed, booted, or
modified; no Windows files were modified.

## 12. External validation path

`docs/EXTERNAL_VALIDATION.md` + `tools/Collect-RustyTreeReference.ps1`:
a read-only, user-run procedure generating a sanitized report
(hashes, versions, PE metadata, status outputs only — no
binaries, keys, credentials, or personal data), with explicit
prohibitions (no connections, no uploads, no privileged
installs, no host security changes, no destructive disk
operations). The script was reviewed (structure + forbidden-
cmdlet scan) but NEVER EXECUTED — no PowerShell/Windows
environment exists here. First run is the user's, on their own
machine. This is how stage-D evidence is obtained without the
authors touching the user's installation.

## 13. Single highest-priority milestone

**Obtain a genuine Windows 10 Pro reference and complete
real-file (stage-D) verification**: run the real-disk suites +
SHA-256/manifest inventory of ntdll/kernel32/user32 + SOFTWARE/
SYSTEM hives against the browser-downloaded ISO (or the
external-validation report), and fold the results into the
evidence ladder. The first code milestone after that input
arrives is IAT binding (B3) + TLS parsing (B4) as prerequisites
to any execution harness (B1) — the harness itself remains the
highest-priority blocker after the reference.

## 14. Commands and tool versions (summary)

Exact per-stage commands, versions, and results are recorded in
`docs/MASTER_SPEC_PROGRESS.md`. Headlines: `cargo test
--offline` (cargo/rustc 1.99.1), `cargo build --release`,
`cargo clippy --offline`, `rustytree-inspect {verify,disks,
reference,evidence,security,ladder,diag}` smoke runs, `git`
commits per stage/milestone (repo-local identity "RustyTree
Builder"). No installs, no spending, no uploads, no
modifications to Windows sources, no destructive operations.
