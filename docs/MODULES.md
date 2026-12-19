# RustyTree package and module map

The root `Cargo.toml` is the workspace manifest. `cargo test --workspace
--all-targets` covers every Cargo package and target in the workspace.

## Runtime package: `orakernel`

The root package builds `nanokrnl` plus focused test binaries. Its library
modules are declared in `src/lib.rs`.

| Area | Modules | Role |
|---|---|---|
| Process loading | `pe`, `ldr`, `dllmain`, `teb`, `kuser`, `heap` | Map PE images and initialize the Windows process environment |
| Syscall/runtime | `sud`, `ntshim`, `ntshim_impl`, `ntshim_gen` | SUD dispatch and NT-facing shims |
| NT services | `ob`, `reg`, `reg_hive`, `hive`, `io`, `ksecdd` | Objects, registry, IRPs, and selected device services |
| Desktop | `win32k`, `wayland`, `gdi` | Window/message, Wayland surface, and drawing paths |
| Graphics | `dxgkrnl`, `own_wddm`, `elf_adapter`, `dpc`, `cr8` | Graphics adapter integration and related scheduling |
| Norn glue | `norn`, `norn_trace` | Route selected syscall outcomes to Norn packages and record traces |

`nanokrnl` is the runtime entry point. The other binaries in `src/bin/` are
focused integration or subsystem tests, not separate runtime packages.

## Workspace libraries

| Package | Depends on | Runtime role |
|---|---|---|
| `nornnt` | — | Norn event, brain, registry, and verifier core |
| `nornnt-sync` | `nornnt` | Synchronization syscall adaptation |
| `nornnt-mem` | `nornnt` | Memory syscall adaptation |
| `nornnt-llm` | `nornnt`, `nornnt-mem` | Optional cognitive helper and experiment binaries; not on the syscall path |
| `dxgkrnl-elf` | — | Userspace graphics adapter component |
| `dxgkrnl-stub` | — | Graphics driver stub library |
| `ourdlls-common` | — | Shared support for the Rust-built compatibility libraries |
| `ourdlls-ntdll` | `ourdlls-common` | Rust-built `ntdll` compatibility library |
| `ourdlls-kernelbase` | `ourdlls-common` | Rust-built `kernelbase` compatibility library |
| `ourdlls-kernel32` | `ourdlls-common` | Rust-built `kernel32` compatibility library |

The DLL-shaped libraries above are project code, not Microsoft DLLs.

## Dispatch boundary

`src/sud.rs` owns the SUD handler and syscall dispatch. `src/norn.rs` maps a
small set of implemented syscalls to Sync or Memory Norns, validates proposed
syntheses against runtime state, and records outcomes. The current live
mapping is `NtCreateMutant`/`NtCreateEvent`/`NtCreateSemaphore` to Sync and
`NtAllocateVirtualMemory`/`NtFreeVirtualMemory`/`NtQueryVirtualMemory` to
Memory. Other APIs in a Norn library are not necessarily wired to live
dispatch.

See the root [README](../README.md) for build and runtime limitations.
