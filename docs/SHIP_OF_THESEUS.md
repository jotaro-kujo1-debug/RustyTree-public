# Ship of Theseus — guiding principle

Organizing principle for RustyTree (stated 2026-10-28): reproduce the
observable Windows interfaces and environment that real Windows
applications/DLLs require **first**, then progressively implement the
underlying behavior that makes those interfaces truthful and
functional. Neither identity-spoof alone, nor full reimplementation
before first execution.

## The four levels

For **every** compatibility feature, these levels are classified and
reported separately, never conflated:

| Level | Meaning | Example |
|---|---|---|
| **Identity** | RustyTree reports the expected Windows property. | A version string read from the hive says "10.0.19045". |
| **Contract** | The expected API or data structure exists. | `user32.dll`'s export table contains `MessageBoxA`; the PEB struct has `OSBuildNumber` at 0x120. |
| **Behavior** | The operation actually works correctly. | Calling the API performs its documented effect and returns the documented result. |
| **Integration** | A genuine Windows component or application successfully uses it. | Real `user32.dll` code, or hello32.exe, runs and displays a dialog using it. |

A spoofed version string satisfies **Identity only** — never present
it as Behavior or Integration. A resolved export satisfies **Contract
only**. A shim-table name satisfies **Identity only** (the name is
reported; calling it returns NotImplemented).

## Genuine components

Genuine Windows 10 Pro components from the user's own install may be
**used at runtime** (read-only: parse/map/resolve, as already
implemented) where they can operate correctly in Linux user space.
Where they depend on Windows kernel internals, implement compatible
behavior in RustyTree's own code, or document the blocker. Never
decompile or transplant Microsoft code into the project, and never
send binaries to external services.

## Prioritization

Smallest vertical slice that proves real execution first; expand from
observed dependencies (ladder stages + dependency map). Preserve Linux
as host and its security boundaries: no global host security changes,
no privileged components, and no permission changes without asking
first. No claims of host protection until enforcement is tested.

## Where the levels appear

- **Ladder output** (`rustytree-inspect ladder`): each stage is annotated with
  the level(s) it proves. Stages 1–2 prove Contract; stages 3–4 would
  prove Behavior; stages 5–6 would prove Behavior + Integration.
- **Dependency map** (`rustytree-inspect deps`): each API row carries a LEVEL
  column (Identity / Contract / Behavior / none), derived from its
  classification (see `nt_services::level_for_class`).
- **Implementation matrix** (final report / STATUS.md): columns
  feature | Identity | Contract | Behavior | Integration | data
  source | status. A feature is marked at a level only with evidence
  for that level; everything else is explicitly unmarked.
- **Stubs**: a stub satisfies no level above "none" for Behavior; it
  may still satisfy Identity (the name/property is reported) only
  where the name itself is genuinely reported.
