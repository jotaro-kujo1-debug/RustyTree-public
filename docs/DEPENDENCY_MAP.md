# Dependency map

This document describes the Cargo package graph in this checkout. It is not
a map of Windows DLL imports; the earlier `rustytree-inspect deps` tool is
not a target in the current workspace.

## Cargo packages

| Package | Direct Cargo dependencies |
|---|---|
| `orakernel` | `dxgkrnl-elf`, `nornnt`, `nornnt-sync`, `nornnt-mem` |
| `nornnt-sync` | `nornnt` |
| `nornnt-mem` | `nornnt` |
| `nornnt-llm` | `nornnt`, `nornnt-mem` |
| `ourdlls-ntdll` | `ourdlls-common` |
| `ourdlls-kernelbase` | `ourdlls-common` |
| `ourdlls-kernel32` | `ourdlls-common` |
| `dxgkrnl-elf` | None |
| `dxgkrnl-stub` | None |

All declared Cargo dependencies are local path dependencies. The optional
Ollama and Vulkan integrations are accessed at runtime rather than through
Cargo crates.

## Runtime flow

1. `nanokrnl` loads an x64 PE and prepares its process structures.
2. The PE loader resolves imports using the configured Windows directory,
   project-built compatibility libraries, and the runtime's shim paths.
3. SUD routes selected syscalls to `src/sud.rs`.
4. `src/norn.rs` routes the live Sync and Memory syscall subsets to their
   Norn packages; proposed syntheses are checked against runtime state before
   use.
5. Other system services are handled by the corresponding root-library
   modules or return the runtime's explicit unsupported status.

The currently wired Norn syscalls are `NtCreateMutant`, `NtCreateEvent`,
`NtCreateSemaphore`, `NtAllocateVirtualMemory`, `NtFreeVirtualMemory`, and
`NtQueryVirtualMemory`. A syscall listed in a standalone Norn README is not
proof that it is wired into live dispatch.

## Inspecting and testing the graph

```sh
cargo tree --workspace
cargo test --workspace --all-targets
```

These commands describe and test Rust package dependencies. They do not prove
that a Windows application's complete import closure is supported or that its
behavior matches any particular Windows release. The `ourdlls-*` DLL
implementations are Windows-target-only, so Linux host runs do not validate
their Windows ABI or linking.
