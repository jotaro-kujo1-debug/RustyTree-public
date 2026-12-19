# Reference Requirements Audit

Which RustyTree checks genuinely require a genuine Windows reference,
and which can be proven without one. This document exists so that a
missing reference never blocks reference-independent work — and so
that no check is ever claimed proven by evidence that cannot prove
it.

Rules:

- **"Requires reference" means the check's correctness or coverage
  cannot be established without genuine Windows bytes** (real hive
  bytes, real DLL imports/exports, real signature/catalog data, real
  activation state, a running Windows system). Everything else is
  provable with synthetic fixtures + public specifications.
- A check marked **No** is proven (or provable) by the substitute
  evidence listed. A check marked **Yes** is NOT TESTED until stage-D
  evidence exists (see the evidence ladder, `docs/EVIDENCE_LADDER.md`
  when it lands; until then: `docs/MASTER_SPEC_PROGRESS.md`).
- **Partial** means the mechanism is provable without a reference
  but real-world coverage needs one.
- Nothing in this table authorizes claiming authenticity from
  "boots", "appears activated", or hive presence. See
  `docs/VERIFICATION.md` §C1.
- Data-source labels are mandatory on every test and report:
  `synthetic fixture`, `real Windows reference`, or `live Linux host`.

## Audit table

| # | Check | Requires reference? | Why / what the reference adds | Substitute evidence meanwhile |
|---|---|---|---|---|
| R1 | PE header validation (DOS/COFF/optional-header magic, section table, malformed input) | No | Format is public (MS PE/COFF spec); malformed-input behavior is a property of our parser, not of Windows | Synthetic malformed fixtures: non-PE file, bad magic, truncated headers, bad section table (`tests/synthetic_pe.rs`, extended) |
| R2 | PE32 vs PE32+ ABI differences (thunk size, ordinal flag, reloc type, ImageBase width) | No | Constants are public (PE spec, Wine winternl.h); both magics are parsed | Dual-arch synthetic fixtures (PE32 + PE32+) asserting thunk/reloc/ordinal constants |
| R3 | RVA→offset mapping incl. unmapped/edge RVAs | No | Mapping is arithmetic over the section table | Synthetic sections with gaps, overlaps, RVAs outside any section |
| R4 | Import directory parsing (named + ordinal thunks, bound imports) | Partial | Parsing is public-format; real ordinal ranges and bound-import layouts only occur in real DLLs | Synthetic import tables incl. ordinal thunks; real coverage needs reference DLLs |
| R5 | Forwarder export detection (RVA inside export directory) | No (mechanism) / Yes (chains) | Detection rule is public; resolving a forwarder chain needs the target DLL's real exports | Synthetic forwarder fixture (gap: add fixture + detection — B9) |
| R6 | Export table parsing (names, ordinals, address table) | Partial | Parsing is public-format; large real tables and forwarder-heavy tables only occur in real DLLs | Synthetic export fixtures; real coverage needs reference DLLs |
| R7 | Base relocation application (HIGHLOW/DIR64) | Partial | Relocation math is public; relocation density and edge cases only occur in real DLLs | Synthetic relocated images, both archs |
| R8 | TLS directory / TLS callbacks | Yes (behavior) / No (parsing) | TLS directory layout is public, but TLS *parsing is not implemented at all*; callback behavior is only observable with execution | Nothing yet — parser unimplemented (B4-adjacent). Synthetic TLS fixture once parsed; real callback behavior needs execution + reference |
| R9 | Exception/unwind info (.pdata/.xdata) | Yes (behavior) / No (parsing) | Layout is public, but parsing is not implemented; unwind behavior is only observable with execution | Nothing yet — unimplemented (B5). Synthetic .pdata fixture once parsed |
| R10 | Certificate-table presence parsing | No | Directory-entry read is public-format | GAP: no synthetic fixture emits a nonzero cert entry yet — add one; outcome stays UNVERIFIED regardless |
| R11 | Signature/catalog verification | Yes | Needs real signed files AND a trusted root / verification tooling; neither exists in this environment | None. Status is UNVERIFIED by construction (`signature_status`); never fabricate |
| R12 | SHA-256 inventory of System32 files | No (mechanism) / Yes (meaning) | Hashing is format-independent; a hash is only meaningful against a known-good reference with stated provenance | FIPS vectors + synthetic files prove the hasher; reference hashes need provenance (Stage 2 `ReferenceHash`) |
| R13 | Hive parsing (regf/hbin/nk/vk/li, value types) | No | Format is public (documented hive format); parser behavior is ours | Synthetic hives incl. malformed/corrupt variants |
| R14 | Hive dialect coverage (real-world hives: transaction logs, `db` big-data records, multiple hbins, dirty hives) | Yes | Real hives contain structures synthetic fixtures do not generate (log replay, `db` records — B10) | None for those structures. Parser must fail cleanly (error, never panic) on unknown structures — test with synthetic corrupt hives |
| R15 | Version reporting consistency (KUSER/PEB/RtlGetVersion/GetVersionEx/uname view) | No | All five views are built from one `WinVersion`; consistency is a property of our code, offsets are public (NTDoc/Wine) | One fixture triple asserted identical across all five views, incl. a non-10.0 triple (proves no hardcoding) |
| R16 | KUSER/PEB field offsets | No | Offsets verified against public references (NTDoc/Wine winternl.h); struct sizes asserted in code | Offset/size assertions in tests; live-behavior confirmation (stage D) still needs a reference |
| R17 | Version-source nuance (CurrentBuildNumber vs EditionBuildNumber/BuildLayers) | Yes | Which value Windows actually reports at boot time is observable only from a real install (B11) | Documented as a known nuance; code reads CurrentBuildNumber and says so |
| R18 | NT syscall surface / API classification (which APIs exist, which class) | Yes | The real import surface (ntdll/kernel32/user32 exports) is only knowable from real DLLs | Classification rules + synthetic closure tests; the API *list* is provisional until reference DLLs are inventoried |
| R19 | Import-closure / dependency map correctness | Partial | Closure math is ours; the input (real import tables) needs reference DLLs | Synthetic closure incl. missing DLLs, cycles, ordinal imports |
| R20 | Win32 API behavior (what an API *does*) | Yes | Behavior is only observable by executing against a real implementation or a running system | Nothing. All Win32 entry points are explicit stubs (`NotImplemented`) or shims labeled as such |
| R21 | GUI behavior (window creation, message loop) | Partial | Stub-vs-backend boundary is testable here (stubs return NotImplemented); real Win32 semantics need a reference + a backend | Stub tests + backend-absence detection; no backend exists (B8) |
| R22 | Graphics/audio/network behavior | Yes | No backend exists; real behavior needs reference + implementation | Nothing beyond stub tests (B15) |
| R23 | Execution of a real PE (harness, entry point, TLS, SEH, process model) | Yes | Execution is the thing itself; no harness exists (B1) | Ladder stages 1–2 (parse/map/resolve) only; stages 3–6 BLOCKED |
| R24 | NTFS read-only mount behavior (ntfs3/ntfs-3g/mount(2) fallback) | Partial | Mount code paths are ours and testable for failure modes; real NTFS volumes only exist on real disks | Failure-mode tests (missing partition, bad target); real NTFS behavior needs a real volume, read-only |
| R25 | Protected-disk detection | No | Detection is over synthetic layouts by design (Stage 3); live discovery is read-only reporting | Synthetic disk layouts (10 tests); live `disks` smoke test reports what it finds, claims nothing more |
| R26 | Sandbox/isolation enforcement (bwrap/namespaces/seccomp) | Partial | Policy construction is ours; *enforcement* is a property of the Linux kernel on the target machine | Simulated policy tests here; real enforcement tests only on the target OS (Zorin: PENDING, never claimed from Ubuntu) |
| R27 | Licensing/activation genuineness | Yes — and unprovable offline | Genuine validation needs Microsoft's activation infrastructure + signed license data + a running system; hive presence is weak evidence (VERIFICATION.md §C1) | Presence-only collection capped at UNVERIFIED; NOT APPLICABLE for offline images; fail-closed gating on integrity evidence |
| R28 | Generation identification (98/XP/7/10/11) from hive/PE data | Partial | Version-number→generation mapping is a table (public); real hives per generation are needed to confirm dialect differences | Mapping table tested synthetically; all generations NOT TESTED without reference systems |
| R29 | Older-generation verification mechanisms (98/XP/7: no SPP, different signing/catalog story) | Yes | What mechanisms exist per generation is only confirmable against those systems | Documented as NOT APPLICABLE with reasons where age/architecture removes a mechanism; never silent passes |
| R30 | Performance / resource behavior | Yes | Needs real binaries under real load | Nothing; not claimed |

## Summary

- **No reference needed (mechanism provable now):** R1, R2, R3, R10, R12 (mechanism), R13, R15, R16, R25 — plus R5/R8/R9 parsing once implemented.
- **Partial (mechanism now, coverage needs a reference):** R4, R6, R7, R19, R21, R24, R26, R28.
- **Yes (blocked on a genuine reference, or on implementation + reference):** R8/R9 (behavior), R11, R14, R17, R18, R20, R22, R23, R27, R29, R30.
- **Not implemented at all (reference-independent work still owed):** TLS parsing (R8), .pdata parsing (R9), forwarder detection (R5), cert-table fixture (R10).

A missing reference must NOT block A–C evidence (implemented,
unit-tested, synthetic integration-tested) for any row. Stage-D
evidence (tested against a genuine reference) is recorded per
feature in the evidence ladder; stage E (real application running)
requires execution, which does not exist yet.
