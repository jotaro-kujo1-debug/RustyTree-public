# Compatibility and evidence status

The checkout contains a partial x64 Windows-compatible runtime, but source
code and unit tests do not establish compatibility with a specific Windows
release or arbitrary application. No generation-specific reference evidence
is recorded here. Windows 10 Pro remains the first validation target; other
generations are not assumed compatible.

## What exists in this checkout

| Area | Implementation status | Limit |
|---|---|---|
| PE loading | x64 PE loader and `nanokrnl` entry path exist | Does not establish broad application compatibility |
| NT services | SUD dispatch and selected syscall handlers exist | Partial syscall surface; unsupported calls can return `STATUS_NOT_IMPLEMENTED` |
| Norn adapters | Sync and selected Memory syscalls route through `src/norn.rs` | Adaptation is limited to the wired API set; learning does not prove Windows-equivalent behavior |
| Registry | In-memory keys, hive reading, and an overlay path exist | Per-release hive and application behavior are not established |
| Desktop | Win32k/message and Wayland paths exist | Limited implementation; not evidence of general GUI compatibility |
| Graphics | GDI and graphics adapter components exist | Partial coverage; no general graphics compatibility claim |
| Rust-built compatibility libraries | `ourdlls` builds project-owned library implementations | These are not Microsoft binaries and are not a complete Windows DLL set |
| 32-bit applications | No WoW64 implementation | Unsupported |
| Kernel drivers | Selected userspace driver/adapter stubs exist | Not a general NT kernel or arbitrary `.sys` driver environment |
| Audio and networking | No complete compatibility stack established | Unsupported or application-specific |

These are source-level statements, not test results. Run the root workspace
tests to check the current code:

```sh
cargo test --workspace --all-targets
```

## Windows-generation evidence

| Generation | Reference evidence |
|---|---|
| Windows 98 | NOT TESTED |
| Windows XP | NOT TESTED |
| Windows 7 | NOT TESTED |
| Windows 10 Pro | NOT TESTED |
| Windows 11 | NOT TESTED |

No cell should be upgraded based only on synthetic fixtures, a matching
version number, or successful PE parsing. Record a generation-specific
result only after a reproducible run against authorized reference material;
see [EXTERNAL_VALIDATION.md](EXTERNAL_VALIDATION.md) and
[EVIDENCE_LADDER.md](EVIDENCE_LADDER.md).
