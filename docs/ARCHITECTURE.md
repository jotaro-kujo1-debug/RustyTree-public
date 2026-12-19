# Architecture — Ship of Harkinian model

> **Status:** This describes an earlier parser/inspection-oriented design,
> not the current runtime implementation. For the checked-in package and
> module map, see [README.md](../README.md) and [MODULES.md](MODULES.md).

RustyTree recreates Windows functionality **without bundling an
unauthorized copy of Windows**: an independently implemented,
Windows-compatible environment, modelled on Ship of Harkinian — a
native, original implementation kept separate from copyrighted assets
the user supplies locally.

## 1. Original implementation

Windows-compatible behavior is implemented in original Rust code
wherever practical, from public documentation, legitimate
interoperability analysis, and appropriately licensed open-source code
only. The current design already fits: **zero external crates** (std
only; see PROVENANCE.md), hand-rolled parsers written from public
format descriptions, and no copied Microsoft implementation code
anywhere in the tree.

## 2. User-supplied Windows install = optional local reference source

The runtime may read/inspect a user-supplied Windows install at
runtime, **read-only**, where present. It is:

- never copied wholesale into RustyTree, the repository, or the
  tarball;
- never required: the runtime degrades gracefully without it (the
  synthetic-fixture path stays, clearly labelled as synthetic);
- never modified: mounts are `ro`, files are opened `O_RDONLY`, ISOs
  are handled read-only.

## 3. Separation: inspection tooling vs distributable runtime

Local binary-inspection tooling is kept separate from the
distributable runtime at the binary level:

- `rustytree` (runtime): `mount`, `version`, `resolve`, `demo`, `box`
  — the spoof/lookup paths a runtime needs.
- `rustytree-inspect` (inspection): `deps`, `run`, `ladder`, `diag` —
  analysis of executables, the execution ladder, and diagnostics.

Both binaries share one library crate (`rustytree` lib) because the
runtime's own `resolve` path needs the same PE/hive parsing the
inspection tools use. **Planned work:** split the library behind
Cargo features so inspection-only analysis code (dependency closure
reporting, ladder orchestration, diagnostics) can be excluded from a
minimal runtime build. Until then, the separation is binary-level, and
this document states that plainly rather than overclaiming it.

**Tarball contents:** the `/tmp/rustytree.tar.gz` archive contains the
RustyTree source tree (both binaries, the library, tests, fixtures
builders, docs) and excludes `target/` build output. It contains **no**
Windows files, no Windows binaries, no registry hives, and no
extracted ISO contents. The synthetic fixtures are generated at
test/demo time by Rust code in `src/fixtures.rs`; no fixture files are
shipped as data.

## 4. Provenance

See PROVENANCE.md: every dependency (none beyond std) and, per
module, its origin basis (original code / public docs with references
/ interoperability analysis). Never copy proprietary Windows
implementation code into RustyTree; never remove identifying
information to disguise origin.

## 5. Flag-uncertain rule

**Before implementing ANY workflow that extracts, reuses, or
redistributes proprietary Windows components, document the legal and
technical constraints and FLAG uncertain cases instead of assuming
permission.** The current parse/map/resolve-only inspection paths are
the permitted baseline: reading a user-supplied install read-only to
inspect its headers, export tables, and registry values, without
copying, redistributing, or executing its code. Anything beyond that
baseline (extracting files from an ISO into the repo, redistributing
DLLs, executing Microsoft code, transplanting code) requires a
written constraints note and an explicit flag in the final report
before implementation. Do not assume private use, a user-owned ISO, or
a matching API makes every form of copying or reverse engineering
lawful.

## 6. Security boundaries

Linux stays the host. Compatible replacements are implemented for
Windows-specific kernel services in RustyTree's own code; no global
host security changes, no privileged components, and no permission
changes without asking first. No claims of host protection until
enforcement is tested. (Security-architecture work — permission model,
isolation verification — is tracked separately and is not part of the
current build; see the final report's open items.)

## 7. Priority

Actual Windows application execution, verified by real tests (the
ladder), remains the priority — unchanged by this model. The
Ship-of-Theseus four-level classification (Identity / Contract /
Behavior / Integration) still governs how results are reported.
