# Windows-Backed Execution Architecture

Date: 2026-10-28. Status: PROPOSAL / INVESTIGATION — no code rewritten
for this document. Inspected code and docs as they stood at
`77b5a77` (84 passed, 0 failed, 9 ignored/gated, `cargo test
--offline`, 2026-10-28). No genuine Windows reference existed in
the build VM at inspection time: `~/workspace/iso/` was empty, no
authentic Windows files were found in the earlier read-only audit,
and the file uploaded in chat on 2026-10-28 was an MHTML snapshot
of a YouTube Short, not a Windows ISO or installation. Everything
below about real DLL behaviour is therefore an investigation plan,
labelled NOT TESTED, not a verified claim about real files.

This document records the user's clarification of 2026-10-28 and
reconciles it with the existing architecture. Where it conflicts
with earlier wording, this document governs the interpretation:
earlier "mandatory verification" language is narrowed in §2.

## 0. Governing distinction

RustyTree has two different relationships to a Windows
installation, and they must never be conflated:

1. **Reference-file inspection** — reading bytes from a
   user-supplied installation or ISO, read-only, to learn what it
   contains: headers, export names, import lists, version values,
   hashes. This exists today, in inspection tooling only.
2. **Actual execution** — transferring control to PE code, letting
   that code call Windows APIs, and having those calls do what a
   Windows program expects. This does not exist today in any form.

Loading, mapping, hashing, or resolving an export is inspection.
It proves Contract (the file parses, the name exists at an RVA)
at most. It never proves Behavior or Integration. See
`docs/EXECUTION_BOUNDARY.md` and `docs/SHIP_OF_THESEUS.md`.

## 1. Private development build

### 1.1 What the private build may reference

The private development build may reference an existing Windows
installation that the developer owns and is authorized to access,
as an optional, local, read-only reference source. Concretely:

- Source: a mounted Windows partition, or an extracted ISO/WIM
  image, supplied by the developer at runtime via `--winroot` /
  `LINDOWS_WINROOT` (default `/mnt/win`). The reference is never
  copied wholesale into the repository, the tarball, or the
  distributable runtime.
- Access mode: read-only by default and by construction for every
  RustyTree path. Mounts are `ro` only (`src/mount.rs`: ntfs3,
  ntfs-3g, then `mount(2)` with `MS_RDONLY`; no write-capable mount
  is ever attempted). Inspection reads use `std::fs` reads only.
  The reference adapter (`src/reference_adapter.rs`) performs no
  writes, no read-write mounts, no registry writes, and no process
  launches against the reference.
- Authorization is the developer's own responsibility and sits
  outside RustyTree. RustyTree does not establish, check, or record
  that authorization, and must not be used to manufacture evidence
  of it.

### 1.2 No licence-checking system, no licence gate on development

The core compatibility and execution path must NOT depend on
RustyTree implementing its own Windows licence-checking system,
and licence verification must NOT be a prerequisite for unrelated
development or synthetic tests. Verified against the inspected
code:

- The runtime binary (`src/main.rs`: `mount`, `version`, `resolve`,
  `demo`, `box`) never calls `verify_winroot` or
  `verify_mandatory`. It reads the hive and resolves exports
  without any verification call.
- Synthetic tests run with no reference and no verification:
  `cargo test --offline` passes (84 passed at inspection) with
  the gated real-disk suites ignored. No synthetic test requires
  a Windows install, a licence check, or a verification outcome.
- Verification lives only in the inspection binary
  (`rustytree-inspect verify` / `reference`), as a reporting tool.
  Its fail-closed gate (`verify_mandatory`, `src/verify.rs`) is
  opt-in: it applies only when the caller explicitly asks for it
  (`--strict`, `--require-licensing`). It is a gate for workflows
  that *declare* they require a verified reference; it is not a
  gate for building, testing, parsing, mapping, or developing
  RustyTree.

This clarification narrows earlier master-spec wording that
called the verification subsystem "mandatory". Mandatory, in this
architecture, means only: *when* verification is reported, its
dimensions are kept separate, its outcomes use the shared
vocabulary, and no dimension may borrow another's evidence. It
does not mean every workflow must pass verification first.

### 1.3 What is NOT permitted, and what is NOT claimed

- No bypassing Windows activation, no tampering with licensing
  mechanisms, no emulating the Software Protection service, no
  reading or storing product keys, passwords, or credentials.
  The licensing-evidence path is presence-only, reads no key
  material (denylist in `src/verify.rs`, tested), and caps at
  UNVERIFIED. Hive licensing markers are WEAK evidence only
  (`docs/VERIFICATION.md` §C1): they are present on unactivated,
  evaluation, and pirated installs too, and presence never proves
  genuineness or activation.
- No misrepresentation of the installation's status. A report may
  say "licensing evidence: UNVERIFIED" or "NOT APPLICABLE
  (extracted image)". It may never say a reference is genuine,
  activated, or licensed on the basis of hive bytes, a version
  string, or the fact that files are present.
- RustyTree implements no activation check and must not be
  described as doing so. Activation state is a property of a
  running system (`sppsvc` / `tokens.dat`); offline file inspection
  cannot establish it, and that limitation is recorded as
  UNAVAILABLE, not papered over.

### 1.4 Preservation and disk protection (unchanged, reaffirmed)

- Preserve the existing Windows installation. Protect its entire
  physical disk from installer writes: if any partition on a disk
  contains Windows markers, the whole disk is protected
  (`src/install_safety.rs`, `docs/INSTALL_SAFETY.md`).
- There is no installer in RustyTree, no formatting /
  repartitioning / overwriting code, and no override parameter in
  the safety API. Ambiguous or uninspectable disks fail closed.
  Any future write must revalidate the target fingerprint
  immediately before writing and abort on change.
- No destructive operation without the user's explicit approval
  for that operation. This document authorizes none.

## 2. Public release

Licensing, redistribution, and verification requirements for a
public release are kept separate from the core runtime
architecture. The core runtime must build and run without a
Windows ISO, installation, or connected Windows PC; that property
is architectural, not a configuration option.

### 2.1 Component inventory for the public release

| Component | Status in this tree | Public-release treatment |
|---|---|---|
| Original Rust code (`src/`, `tests/`, `docs/`; std only, zero crates) | Independently implemented from public format/structure documentation; provenance per module in `PROVENANCE.md` | Redistributable under the crate's declared licence. GAP: `Cargo.toml` declares `license = "MIT"` but no `LICENSE` file exists in the tree. A public release needs the licence text added and every file's status checked before distribution. |
| Rust toolchain (rustc/cargo via rustup) | External tool, not shipped | Not redistributed by RustyTree. |
| Linux facilities used at runtime: `mount`/`ntfs3`/`ntfs-3g`, `lsblk`, `bwrap`, Wayland/X11 compositors, GPU/audio devices | External, host-provided; several absent in the build VM (no bwrap, no compositor, no `/dev/dri`) | Required only for the features that use them; absence degrades gracefully (planning/reporting only). No host change is made by RustyTree. |
| Windows system files: `ntdll.dll`, `kernel32.dll`, `user32.dll`, other DLLs/EXEs, `.sys` drivers, registry hives, fonts, `license.rtf`, ISO/WIM contents | NOT in this tree. No Windows binaries, hives, fonts, or ISO contents are present; synthetic fixtures are generated at test/demo time by Rust code and contain no Windows bytes | NEVER bundled or redistributed by RustyTree. User-supplied at runtime only, read-only, for inspection and (in the private build, once §4 exists) for interoperability testing. Presence on a user's machine is NOT evidence of redistributability. |
| Verification / reference-adapter / ladder / evidence reporting (`src/verify.rs`, `src/reference_adapter.rs`, `src/evidence.rs`, `src/install_safety.rs`) | Original Rust, inspection tooling only, in the shared library but exposed only via `rustytree-inspect` | Ship as separate inspection tooling, or behind a Cargo feature split (planned, `docs/ARCHITECTURE.md` §3 — not yet implemented; the separation today is binary-level only, stated plainly). Verification reports are evidence summaries, not licences. |
| External validation script (`tools/Collect-RustyTreeReference.ps1`, untracked at inspection) | User-run, read-only, sanitized-report collection on an authorized Windows PC; not executed by the authors | Review before any release use. It must stay optional, user-run, and free of keys/credentials/binaries/uploads. Its licence-status output is weak evidence only. |

### 2.2 What a public release must document before distribution

1. Which components are independently implemented, with
   provenance per component (`PROVENANCE.md` must gain a row
   before any new dependency or implementation basis lands).
2. Which external components are required for which feature,
   and that each is user-supplied, never bundled.
3. What evidence or permissions are needed for redistribution
   of anything that is not original RustyTree code — and, for
   Windows components, the standing answer: none is claimed in
   this document. Any future claim that a specific component
   may be redistributed needs a written constraints note and an
   explicit flag *before* implementation
   (`docs/ARCHITECTURE.md` §5, flag-uncertain rule), not an
   assumption from private use, ownership of an ISO, or a
   matching API.
4. That signature/catalog verification is UNAVAILABLE in this
   environment (no tooling, no trusted root; certificate-table
   presence is recorded only, never treated as a verified
   signature), so integrity claims rest on hashes against
   stated-provenance references only — and an empty provenance
   can never yield VERIFIED.

### 2.3 Eligible reuse: investigation categories, no conclusions

"Reuse eligible components where technically and legally
appropriate" is an investigation, not a permission already
granted. Categories to investigate, each flagged uncertain until
evidence exists:

- (a) Factual metadata from inspection: version strings, export
  names, import lists, hashes, PE header facts. Used today for
  reporting and spoofed identity data. No implementation code is
  copied.
- (b) Runtime loading of user-supplied DLLs in the private
  development build: technically blocked (see §3 — DLL code
  expects NT services that do not exist on Linux); legally
  unexamined beyond "user-authorized, local, read-only, no
  redistribution, no bypass". No conclusion is recorded here.
- (c) Any extraction, copying, or redistribution of Windows
  files, fonts, or data into RustyTree or a release: NOT
  authorized by this document. Requires the §2.2 note first.
- (d) Clean-room reimplementation from public documentation and
  interoperability analysis: the standing approach for all
  compatibility services RustyTree itself provides.

Do not assume files being present on a user's Windows
installation automatically makes them redistributable. Do not
assume a user-owned ISO, private use, or a matching API makes
every form of copying or reverse engineering lawful.

## 3. Technical investigation: why loading DLLs is not execution

### 3.1 What inspection does today (verified in code)

- `src/pe_loader.rs`: parse PE headers, sections, export and
  import directories; apply base relocations; resolve an export
  name/ordinal to an RVA. `map_image` copies headers/sections
  into an anonymous mapping with `PROT_READ | PROT_WRITE` only.
  There is no `PROT_EXEC` constant in `src/sys.rs`, no entry
  point is ever called, and no import address table (IAT) is
  ever bound to a callable address. Verdict, enforced by
  `src/nt_services.rs`: "mapped, not functional".
- `src/registry.rs`: parse `regf` hives read-only; read version
  values from `Microsoft\Windows NT\CurrentVersion`. No hive is
  written, and no hive is used as a live registry.
- `src/spoof_nt.rs`: fill emulated KUSER_SHARED_DATA (version
  fields only; fields past 0x280 zeroed, no live clock), a
  minimal 64-bit PEB (version fields only; no TEB exists), and
  emulated `RtlGetVersion` / `GetVersionEx` / `uname` views.
  These are data structures in RustyTree's own process, not
  kernel state. Major/minor are boot-fixed at 10.0 and
  registry-independent; the build number's boot source nuance
  (`EditionBuildNumber` / BuildLayers vs `CurrentBuildNumber`)
  is recorded as an open low–medium item.
- `src/nt_services.rs` + `src/deps_report.rs`: walk an import
  closure, classify each API, and report missing NT syscalls.
  Forwarder exports are *detected* (`is_forwarder`, target
  string returned); forwarder chains are NOT resolved.
- `src/winapi_compat.rs`: a 7-entry shim table (MessageBoxA/W,
  ExitProcess, GetLastError/SetLastError, GetModuleHandleA,
  GetProcAddress) consulted only when no real DLL file exists,
  plus explicit stubs that return `NotImplemented` and never
  fake success. Nothing in this table is a Win32 implementation.
- `src/gui.rs` / `src/graphics.rs`: backend traits and stubs
  only. No window backend, no message loop, no frame presenter
  exists. The build VM has no Wayland compositor, no X server
  running, and no `/dev/dri`.

### 3.2 What a real Windows DLL expects (to verify, NOT TESTED)

Each dependency below is a hypothesis to confirm against a
genuine import closure once a reference exists. None has been
verified against real DLL bytes in this VM.

| DLL / component | Depends on (NT side) | Linux-side consequence |
|---|---|---|
| `ntdll.dll` | NT syscall dispatch (`Nt*`/`Zw*`), KUSER_SHARED_DATA maintained by the kernel, PEB/TEB and loader structures, heap, exception dispatch (`.pdata`/unwind), TLS callbacks | Needs an NT syscall-emulation layer and a loader that builds PEB/TEB/heap; parsing its exports gives none of this. |
| `kernel32.dll` | `ntdll.dll` syscalls, CSRSS / subsystem services, console and process/thread management, virtual memory via `NtAllocateVirtualMemory` et al., file I/O via NT object manager semantics | Needs the syscall layer plus RustyTree implementations or Linux delegations for process, memory, file, and console semantics — including Win32 path translation, DLL search order, and error-code mapping, none of which exist. |
| `user32.dll` / `gdi32.dll` | `win32k.sys` (`NtUser*`/`NtGdi*` window syscalls), window stations/desktops, message queues, GDI objects | Needs a GUI backend (Wayland/X11) *and* the NT service layer. A message box is therefore not a small first target; it is stage 6 of the ladder, blocked. |
| `advapi32.dll`, security / registry services | Registry and security services, LSA, `sppsvc` for licensing state | No live registry, no security-service implementation; hive parsing is offline inspection, not registry semantics. |
| `.sys` drivers (storage, network, GPU, `win32k`, anti-cheat) | The NT kernel itself; load into kernel space | No code path loads `.sys` files, and none may load them into the Linux kernel. Driver-dependent behaviour is a fundamental blocker for any target that needs it. Recorded as NOT TESTED; no `.sys` file was found in the audit. |
| Side-by-side assemblies, manifests, SxS / WinSxS, MUI resources, fonts | Loader manifest resolution, resource loading, font rendering | No manifest, resource, or font loading exists. Fonts are listed as a spoof-data source only; none are loaded or rendered. |

Additional loader gaps, all present today: no IAT binding, no
TLS directory parsing, no `.pdata` / exception-unwind handling,
PE32 (32-bit) unsupported with no WoW64, no DLL search-order
implementation, no `C:\` path translation, no Win32
filesystem/registry semantics, no machine/arch cross-check
beyond the PE machine field.

### 3.3 Inspection vs execution, per operation

| Operation | Today | Execution would require |
|---|---|---|
| Parse PE / hive | Yes, tested | — (prerequisite only) |
| Map image RW, relocate | Yes, tested | Executable mapping, per-section protections, entry-point transfer |
| Resolve export to RVA | Yes, tested | IAT binding to a callable implementation or mapped DLL address, forwarder-chain resolution |
| Read version from hive, fill KUSER/PEB | Yes, tested | Kernel-maintained KUSER, real PEB/TEB per thread, live clock/counters |
| Walk import closure, list missing syscalls | Yes, tested | An implementation or delegation for every syscall/API in the closure |
| Call `MessageBoxA`, create a window, run a message loop | No — stub returns `NotImplemented` | GUI backend + win32k-equivalent services |
| Run any PE entry point | No — never attempted | Execution harness (§4) + syscall layer + isolation enforcement |

## 4. Smallest viable end-to-end path

The smallest slice that would prove *real execution* — not the
smallest slice that looks like Windows — is a console-only,
PE32+ x64 program whose import closure contains no GUI, no
driver, and no unimplemented NT syscall. `MessageBoxA` is
explicitly NOT the first target: it pulls in `user32.dll` →
`win32k`, the largest missing subsystem.

Proposed order. Each step is independently testable; a step
that fails stops the path honestly at that stage of the ladder.

1. **Choose and measure the target.** Run `rustytree-inspect
   deps` / the import-closure walk against a trivial target
   (first a hand-built synthetic PE with a minimal import set,
   then a real `hello32`-equivalent once a reference exists).
   Record the full closure, including forwarder targets and
   `Nt*`/`Zw*` names. Do not proceed on a target whose closure
   has not been measured. BLOCKER if the closure includes any
   GUI/driver syscall: pick a smaller target.
2. **IAT binding + forwarder chains.** Bind each import to
   either a RustyTree implementation, a Linux delegation, or a
   mapped real-DLL address; resolve forwarder chains to their
   final targets. Today (2026-10-28, synthetic fixtures only):
   data-only binding is implemented in `src/iat.rs` — imports
   resolve to export RVAs in parsed images and forwarder chains
   resolve to final targets, with cycle/depth handling. Binding
   to mapped addresses or implementations remains blocked
   (audit B1/B2/B3): no harness, no syscall layer, no IAT slot
   is ever written.
3. **Loader completeness for the target.** TLS callbacks,
   static initializers, `.pdata` handling only as far as the
   target actually exercises them; PEB completion and a minimal
   TEB per thread; PE32/WoW64 explicitly out of scope for the
   first slice. Today: TLS and `.pdata` unimplemented, no TEB,
   64-bit PEB minimal. (Audit B4/B5/B6.)
4. **Execution harness.** Executable mapping with correct
   per-section protections, a stack, entry-point transfer, and
   a defined failure mode (a fault in guest code must be
   reported, not crash the host or be mistaken for success).
   Today: no harness, RW-only mapping, no entry call. This is
   the single highest-priority blocker (audit B1).
5. **Minimal NT syscall layer, scoped to the measured closure.**
   Implement or delegate only the syscalls the target actually
   calls (expected: memory allocation, heap, file/console
   output, process exit, time/version queries). Every other
   syscall returns a recorded, explicit failure — never fake
   success. Today: the entire `Nt*`/`Zw*` family is
   unsupported. (Audit B2.)
6. **Win32 semantics for the target's calls.** Path translation,
   DLL search order, handle/error semantics, and console output
   via a Linux facility, for the APIs in the closure only.
   Today: none exist. (Audit B13.)
7. **Isolation, enforced and tested.** Run the harness under
   the sandbox/isolation model with the winroot bound
   read-only, and verify enforcement (not simulation) on the
   target OS (Zorin OS; Ubuntu-only checks are marked pending).
   Today: sandbox is a `bwrap` command string; `bwrap` is
   absent in the build VM and no isolation is enforced.
   (Audit B16.) No guest code runs before this step is at
   least planned for the exact harness used; untrusted PE code
   must never run unsandboxed on the strength of a report.
8. **Observable result.** The target prints to the console (via
   the delegated path) and exits with a verifiable exit code,
   observed from Linux. That — not a version string, not a
   resolved export — is the first Behaviour-level evidence.
   GUI, graphics, audio, networking, and any game/anti-cheat/
   DRM investigation come after, in ladder stages 8–9, and
   only for targets whose closures require them.

Reference-independent work continues in parallel and does not
wait for this path: synthetic tests, loader/closure measurement
on fixtures, the shim/implementation inventory, and the
evidence ladder (A–C) all advance without a genuine reference.
Genuine-reference access is an optional interoperability
capability (evidence D/E) that upgrades specific claims; it is
never a prerequisite for building or testing RustyTree.

## 5. Concrete blockers

Ordered by what blocks §4 first. Statuses use the project's
vocabulary. "NOT TESTED" means no genuine reference or no
execution attempt exists to test against — it is not a pass.

| # | Blocker | Status | What unblocks it |
|---|---|---|---|
| B1 | No execution harness; no entry-point transfer; mappings are RW-only, never executable | BLOCKED | §4 step 4: harness with executable mapping, stack, fault reporting |
| B2 | No NT syscall-emulation layer; entire `Nt*`/`Zw*` family unsupported | BLOCKED | §4 step 5: minimal layer scoped to a measured closure |
| B3 | Data-only IAT binding implemented (`src/iat.rs`, synthetic fixtures); binding to mapped addresses/implementations still blocked — no IAT slot written, no address returned | BLOCKED (partial) | §4 step 2 remainder: harness + implementations (B1/B2) |
| B4 | No TLS directory parsing / TLS callbacks | BLOCKED | §4 step 3, if the target uses TLS |
| B5 | No `.pdata` / exception-unwind handling | BLOCKED | §4 step 3, if the target uses exceptions |
| B6 | PEB 64-bit-only and minimal; no TEB | BLOCKED (partial) | §4 step 3: complete PEB fields the target reads; minimal TEB |
| B7 | KUSER page is per-process spoof data; fields past 0x280 zeroed, no live clock | PARTIALLY VERIFIED (identity only) | Live-clock/counter fields only if a target reads them; otherwise document as identity-only |
| B8 | No GUI backend (no compositor/X in VM); `MessageBoxA`/window/message-loop stubs | BLOCKED | GUI backend + win32k-equivalent services; not on the smallest path |
| B9 | Forwarder exports detected and chains resolved over parsed images (`src/iat.rs`, synthetic fixtures only, depth limit 8, cycle detection); genuine-reference chain resolution not tested | BLOCKED (partial) | §4 step 2: genuine-reference verification (D/E) when a reference exists |
| B10 | Hive parser: no transaction-log replay, no `db` records | PARTIALLY VERIFIED | Only if a target/reference needs log replay; otherwise document the limit |
| B11 | Build-number source nuance (`CurrentBuildNumber` vs `EditionBuildNumber`/BuildLayers) | UNVERIFIED | Check against a genuine hive; low–medium priority |
| B12 | Data-source labelling hazard: `resolve`/`deps` output must always state its source; fixtures under a winroot must never be labelled authentic | PARTIALLY VERIFIED | Keep the existing labels; audit every new output path for a source label |
| B13 | No Win32 FS/registry semantics, no `C:\` translation, no DLL search order | BLOCKED | §4 step 6, scoped to the target's closure |
| B14 | PE32 / 32-bit unsupported, no WoW64 | BLOCKED (out of scope for first slice) | Explicitly excluded from §4; revisit only for a 32-bit target |
| B15 | No graphics/audio/networking beyond design traits | BLOCKED | Backends per subsystem; after §4 |
| B16 | No security isolation enforced; `bwrap` absent in VM; Zorin verification pending | BLOCKED | Enforced-isolation tests on Zorin OS; no host changes without approval |
| B17 | No machine/arch cross-check beyond PE machine field | UNVERIFIED | Add cross-checks when a multi-arch reference exists |
| B18 | No genuine Windows reference in the build VM; ISO download pending (browser task, Microsoft 715-123130 block and ~5-day estimate reported 2026-10-28); user upload pending — the upload received was not an ISO | NOT TESTED (D/E) | Genuine Japanese Win10 Pro reference (ISO or authorized install), read-only; or the user-run external-validation report. Must not block A–C work |
| B19 | No signature/catalog verification tooling or trusted root; signature status always UNVERIFIED | UNVERIFIED (unavailable) | Tooling + trusted root, or record as permanently unavailable for this environment |
| B20 | No WIM/ESD extraction tooling in the VM | NOT TESTED | Tooling only if an ISO/WIM reference arrives; ISO handling stays read-only, never installed |
| B21 | Mount path picks the first NTFS partition without confirmation (`src/mount.rs`, audit B20) | UNVERIFIED | Confirmation/selection step before mounting on a multi-partition machine; read-only preserved |
| B22 | Public-release licence file missing (`MIT` declared, no `LICENSE` file); Cargo feature split for inspection-only code not implemented | BLOCKED (release only) | §2.2 items 1 and 4; does not block private development |

## 6. What was NOT changed by this document

- No code was rewritten. No verification gate was added to, or
  removed from, any runtime path. No licence-checking system was
  designed or implemented. No Windows file was copied, executed,
  mounted read-write, or modified.
- The running master-spec subagent's Stage 5/6 work (security,
  master report) was in progress at inspection time and is not
  described here beyond the blockers above; its results should
  be reconciled with this document when they land, not assumed.
- Scope control stands: finish the current build/test cycle
  before disruptive changes; do not jump ahead to game support.
  The YouTube Short about skateboarding modding in Call of Duty
  received in chat is not a RustyTree target, reference, or
  requirement, and changes nothing in this architecture.

## References (inspected)

`src/main.rs`, `src/pe_loader.rs`, `src/registry.rs`,
`src/spoof_nt.rs`, `src/nt_services.rs`, `src/winapi_compat.rs`,
`src/verify.rs` (gate at `verify_mandatory`), `src/mount.rs`,
`src/install_safety.rs`, `src/reference_adapter.rs`,
`src/evidence.rs`, `src/gui.rs`, `src/graphics.rs`,
`src/sandbox.rs`, `src/sys.rs`, `Cargo.toml`;
`docs/ARCHITECTURE.md`, `docs/EXECUTION_BOUNDARY.md`,
`docs/VERIFICATION.md`, `docs/REFERENCE_ADAPTER.md`,
`docs/INSTALL_SAFETY.md`, `docs/DEPENDENCY_MAP.md`,
`docs/EVIDENCE_LADDER.md`, `docs/MASTER_SPEC_PROGRESS.md`,
`PROVENANCE.md`.
