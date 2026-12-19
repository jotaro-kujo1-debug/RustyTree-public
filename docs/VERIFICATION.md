# VERIFICATION.md — Windows Reference Verification subsystem

Master Spec §3. Implemented in `src/verify.rs` (+ `src/sha256.rs`),
exposed via `rustytree-inspect verify`. Inspection only, read-only,
kept separate from the distributable `rustytree` runtime binary.

## Purpose

Establish, as strongly as available evidence permits, that a reference
Windows installation is identifiable, that its protected system files
match the caller's expectations, and what licensing evidence (if any)
exists. It never fabricates hashes, signatures, or licensing evidence,
and never collects product keys, passwords, or credentials.

## Dimensions (kept separate)

### A. Installation identity

- Generation, edition (`EditionID`), product name, build, architecture
  (from ntdll.dll's PE machine field), install location.
- Generation mapping is a documented heuristic: Windows 10 and 11
  both report 10.0, separated by build number (22000+ = 11).
- Physical disk via STABLE identity (`/dev/disk/by-id`, by-uuid,
  by-partuuid); bare `/dev/sdX` names are never used alone.
- Physical vs VM vs synthetic: offline file inspection cannot prove
  physical vs VM. The only firm classifications are Synthetic
  (caller-labeled fixture input) and a weak VM heuristic (guest
  driver file present, labeled as heuristic, never proof).
  Everything else is Unknown, stated as such.
- Language is caller-declared provenance (e.g. `ja-JP` for the
  Japanese reference target), never inferred from files.

### B. System-file integrity

- Inventory of `.exe`, `.dll`, `.sys`, `.efi`, `.mui`, `.ocx`,
  `.cat`, `.cpl`, `.drv`, `.ax` under `Windows/System32` (+
  `SysWOW64`), plus the extensionless registry hives. Bounded at
  10,000 files; truncation is recorded, never silent. Symlinks are
  never followed.
- SHA-256 per file (hand-rolled FIPS 180-4 implementation, tested
  against the FIPS known-answer vectors).
- Byte-for-byte comparison when two candidate files exist (streaming).
- Signature/catalog status: certificate-table PRESENCE is recorded
  only. This environment has no signature-verification tooling and no
  trusted root, so signature verification is always UNVERIFIED here.
  Presence is never a verified signature.
- Reference comparison only with stated provenance. An empty
  provenance can never yield VERIFIED.
- Hash mismatches do NOT imply malware: versions, architectures,
  editions, and servicing updates differ legitimately.

### C. Licensing and activation

- Legitimate mechanisms only. Activation state is a property of a
  RUNNING system; for offline extracted images (ISO/WIM) the
  dimension is NOT APPLICABLE with a written explanation.
- For mounted installs: key-presence check only, no values read.
- A registry value, activation screen, key format, or local status
  report alone is NEVER conclusive.
- No product keys, passwords, or credentials are collected or stored.
  Value names that may contain key material (`DigitalProductId`,
  `ProductKey`, ...) are never read; the denylist is enforced and
  tested (`is_forbidden_licensing_value`).

#### C1. Hive licensing evidence is WEAK evidence only (correction)

Hive licensing-evidence collection (`licensing_evidence`) records
presence + edition/channel markers, read-only, and is capped at
UNVERIFIED — never VERIFIED on registry values alone (Master Spec
§3C). Four corrections are documented here and in code comments:

1. **Presence proves nothing about genuineness.** `ProductId`,
   `DigitalProductId`, `InstallTime`, and `InstallDate` exist on
   unactivated, evaluation, and pirated installs too. A torrented
   ISO installed normally generates all of them.
2. **`DigitalProductId` presence is not cryptographic validation.**
   Genuine validation requires Microsoft's activation infrastructure
   and signed license data — not determinable from hive bytes alone.
3. **Activation state comes from the Software Protection service
   (`sppsvc`) and `tokens.dat` (spp/store), not hive keys.** WPA
   registry data exists on unactivated machines too. `slmgr` state
   cannot be read from the SYSTEM hive alone.
4. **KMS-activated installs (including emulated KMS) carry full
   activation-looking data** and would pass a presence check.

Consequences: fail-closed gating rests on integrity evidence
(hashes, signatures, manifests), not on hive-key presence. When no
licensing evidence exists at all, the report says "no licensing
evidence found — mount a genuine activated Windows installation"
as GUIDANCE, not a verified verdict. No gate claims to prove
genuineness from hive presence.

## Outcomes

| Outcome | Proves |
|---|---|
| VERIFIED | The specified checks passed and the defined evidence threshold was met. |
| PARTIALLY VERIFIED | Some checks passed, but material checks remain unresolved. |
| UNVERIFIED | Evidence is insufficient, or a required verification method is unavailable. |
| FAILED | A required integrity, authenticity, or licensing check failed. |
| NOT APPLICABLE | The check does not apply to this installation. |

Overall outcome rule: any FAILED → FAILED; identity or integrity
UNVERIFIED → UNVERIFIED; any PARTIALLY VERIFIED → PARTIALLY
VERIFIED; otherwise VERIFIED (licensing NOT APPLICABLE for offline
images does not drag the overall result down; the render states that
explicitly).

## Fail-closed gate

`verify_mandatory(report, require_licensing)` passes only when
identity is VERIFIED, integrity is VERIFIED or PARTIALLY VERIFIED,
licensing is not FAILED, and (when required) licensing is VERIFIED.
Otherwise it errors listing the missing evidence and a safe recovery
path. The `verify --strict` CLI flag applies this gate (plus an
overall-VERIFIED requirement); without `--strict`, the CLI exits
non-zero only when the overall outcome is FAILED.

## Limitations (honest, current)

- No authentic Windows files exist in the build VM: all real-file
  results here are UNVERIFIED / NOT TESTED until the reference ISO
  arrives (see `docs/MASTER_SPEC_PROGRESS.md`, Stage 1).
- No signature verification tooling or trusted root: signature
  status is always UNVERIFIED.
- No WIM/ESD extraction tooling installed in the build VM.
- The reference language (Japanese, per user correction) is recorded
  only as caller-declared provenance; nothing in this subsystem
  infers language from file contents.
- Generation identification from version numbers is heuristic
  (see §A).

## Usage

```sh
rustytree-inspect --winroot /mnt/win verify [--language ja-JP] [--extracted-image] [--strict] [--require-licensing]
```

Tests: `tests/synthetic_verify.rs` (19 tests, synthetic fixtures),
`tests/real_disk_verify.rs` (3 tests, gated `LINDOWS_REAL_DISK=1`,
skip cleanly without real files).
