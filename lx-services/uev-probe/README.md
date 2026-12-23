# uev-probe — UE-V genuine-binary import probe (membrane)

Lane 4 of 4, SDD-NK-UEV-WINE-001. Intended home: `lx-services/uev-probe`
(detached `[workspace]`, std-only, no deps — same shape as `nk-uev`).

Relevance, plain words: knowing exactly which NK exports UE-V needs
before the genuine binaries are in hand turns an unknown into a
checklist, so profile semantics can be carried over the fence piece by
piece instead of failing at first load.

## Honest state: membrane, container only

Proven in container (`cargo test --offline`, 10 tests): PE32/PE32+
import + delay-load parsing (named and ordinal), NK ledger
cross-reference with per-DLL resolved/unresolved output, exit codes,
fail-closed malformed PE/ledger handling. Cross-checked on a real PE
of ours: `guest/vmci-answerer/vmci-answerer.exe` (MinGW-built) —
109 imports across ADVAPI32/KERNEL32/msvcrt/USER32/WS2_32, import set
byte-identical to `x86_64-w64-mingw32-objdump -p` output.

NOT proven: any genuine UE-V binary (none in container, none
downloaded), NK loading `uevagentdriver.sys`, runtime behaviour of any
import. Static import closure is not functional completion: dynamic
resolution (`MmGetSystemRoutineAddress`, `GetProcAddress`), private
ABI layouts, and call semantics are invisible here. Mikal is the
bare-metal tester. Nothing here binds a socket or executes the probed
file — it reads bytes only.

## How Mikal drops the genuine binaries in

Copy (do not commit — Microsoft binaries stay out of the repo) from a
Windows install where UE-V is present, e.g.
`C:\Windows\System32\drivers\uevagentdriver.sys` and the agent
`C:\Windows\System32\agentservice.exe`, into any scratch dir, then:

```sh
cd lx-services/uev-probe
cargo run --offline -- \
  --ledger ../../donors/code/jgarzik-nk/ledger \
  /path/to/uevagentdriver.sys
echo $?   # 0 = every import resolved, 1 = unresolved checklist, 2 = malformed
```

For the user-mode agent, the NK kernel ledger does not cover
kernel32/advapi32/etc. (genuine Windows userland provides those), so
allowlist them explicitly — allowed means "not checked", never
"resolved":

```sh
cargo run --offline -- --ledger ../../donors/code/jgarzik-nk/ledger \
  --allow-module kernel32.dll,advapi32.dll,ntdll.dll,msvcrt.dll \
  /path/to/agentservice.exe
```

`--strict` also fails on `partial`/`library` states. `--json` for
machine-readable output. Multiple PE files per run are fine.

## Where UE-V binaries legitimately come from

No account-free official download exists. Microsoft Learn (MDOP
information experience, https://learn.microsoft.com/en-us/microsoft-desktop-optimization-pack/):
MDOP is a Software Assurance subscription; subscribers download via
the Microsoft 365 admin center, some Visual Studio subscription
levels via the VS downloads portal. Since Windows 10 1607 UE-V is
in-box in Windows 10 Enterprise and no longer part of MDOP — so the
practical source is copying the two files off an existing Windows
install. This lane downloaded no Microsoft binary from anywhere.

## How resolution works (and its exact limits)

- Ledger source: `donors/code/jgarzik-nk/ledger/x86_64.json`,
  `fixtures[].imports[]` — the only place NK export states
  (`implemented`/`partial`/`traps`/`missing`/`library`) are recorded.
  Real ledger at probe time: 92 fixtures, 4546 module/symbol states,
  reference Windows 10 22H2 / NT 10.0.19045.2006.
- `unknown (no NK ledger entry)` means no fixture ever imported that
  name, so the ledger records no state. It is **not** proof NK lacks
  the export — it is a checklist item to verify against NK source or
  by a load trap. It still counts unresolved (fail closed).
- `unknown (MS ntoskrnl exports it; ...)` additionally checked
  `ledger/ntoskrnl.x86_64.txt` (3087 ordinals): Microsoft exports the
  name, NK state unrecorded. Presence in that file is never treated
  as NK implementation. `corpus.x86_64.txt` is not used for
  resolution at all (it lists imports, not exports).
- Ordinal imports from `ntoskrnl.exe` are named via that table, then
  looked up. Ordinal-only exports (`-` in the table) and ordinals
  from any other module (no export table in the ledger, e.g.
  `FLTMGR.SYS` by ordinal) are unresolved unknowns.
- `partial` = works for the subset proof drivers use; `library` =
  another fixture/export driver provides it (e.g.
  `FLTMGR.SYS!FltRegisterFilter`), conditional on that module loading.
  Both resolve by default with `[WARN]`, fail under `--strict`.
  `traps` (bound, bugchecks if called) and `missing` always fail.
- Module names match case-insensitively; symbol names are exact
  (PE exports are case-sensitive).
- User-mode DLLs have no ledger surface at all: without
  `--allow-module` every kernel32 import is `unknown`. That is a
  coverage limit of the ledger, not a finding about NK userland.
- PE parsing is fail-closed: bad MZ/PE signature, bad optional magic,
  unmapped RVA, virtual-only-tail RVA, unterminated/non-printable
  names, section raw data past EOF, descriptor/thunk counts over cap
  (1024 / 65536) all exit 2 with no partial report. Packed/obfuscated
  PEs that violate section extents will be refused, not guessed at.
- Delay-load imports are parsed and labelled `(delay-load)`; bound
  imports and the export directory of the probed file are not read.

## Tests

`cargo test --offline` — 10 passed, 0 failed (9 in `tests/probe.rs`,
1 CLI exit-code test in `tests/cli.rs`): synthetic PE32+ and PE32
constructed in code (`tests/common/mod.rs`) with one implemented, one
unknown-MS-export, one ordinal-to-implemented, one ordinal-only, and
one library import; partial/traps/missing/strict; delay-load +
allow-module; no-imports; 9 malformed-PE cases; unterminated DLL
name; ledger fail-closed cases (bad JSON, no fixtures, empty surface,
bogus state, conflicting states, bad txt line).
