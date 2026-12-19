# RustyTree

RustyTree is an experimental Linux-hosted runtime for running selected
Windows x64 applications. `nanokrnl` loads PE images, sets up core Windows
process structures, and uses Linux syscall-user-dispatch (SUD) to route a
partial NT syscall surface into the userspace runtime. This is not a full
Windows implementation and does not support WoW64. Its default native
backend is not Wine or a VM; an optional Wine backend is available for
applications the native backend cannot yet run.

## Project map

- The root `orakernel` package contains `nanokrnl`, the PE/TEB/PEB loader,
  the SUD dispatcher, and the hosted object, registry, I/O, window, and
  graphics components.
- `nornnt`, `nornnt-sync`, and `nornnt-mem` provide the Norn core and the
  synchronization and memory adapters used by the runtime. Their dispatch
  integration is in `src/norn.rs`.
- `ourdlls/{ntdll,kernelbase,kernel32}` are Rust-built compatibility
  libraries sharing `ourdlls/common`; they are not Microsoft binaries.
- `dxgkrnl-elf` and `dxgkrnl-stub` are separate graphics components.
- `qt-shell/` is an optional CMake/Qt companion and is outside the Cargo
  workspace.
- `nornnt-llm` is an optional helper/test package, not part of the syscall
  dispatch path.

The package and module map is in [docs/MODULES.md](docs/MODULES.md); the
Cargo dependency graph is in [docs/DEPENDENCY_MAP.md](docs/DEPENDENCY_MAP.md).
These are the current structural references. Some older report documents
still mention the former `rustytree-inspect` CLI; those command references
are not current targets.

## Build and test

The root manifest is the workspace root. From the repository root:

```sh
cargo build --workspace
cargo test --workspace --all-targets
```

### Windows oracle VM

RustyTree can use an existing Windows VM as a read-only registry oracle. The
guest agent must be started inside Windows without changing the VM's disk,
partitions, or host configuration:

```powershell
powershell -ExecutionPolicy Bypass -File tools\oracle-agent.ps1 -Transport vsock -Port 1024
```

For a live VSock round trip, the host session must expose `/dev/vsock` and the
guest must listen on port `1024`. Run:

```sh
tools/oracle-vm.sh vsock <guest-cid> 1024
```

When VSock is unavailable, the same protocol can be proved through an existing
TCP listener:

```sh
tools/oracle-vm.sh tcp <guest-host>:1024
```

The oracle is currently for the `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion`
`ProductName` query. `/dev/vsock` absence means only Unix/TCP transport can be
proven in a Flatpak or other host-device-restricted session.

Run an image with:

```sh
cargo run -p orakernel --bin nanokrnl -- --image /path/to/app.exe \
  [--system32 /path/to/Windows/System32]
```

To launch through the installed Wine runtime instead (Wine manages its own
`wineserver`), select the Wine backend:

```sh
cargo run -p orakernel --bin nanokrnl -- --backend wine \
  --image /path/to/app.exe -- [application arguments]
```

The native backend remains the default. The Wine backend delegates execution
to Wine; it does not yet replace or enhance Wine's server protocol.

## Host windows and runtime learning

Visible Windows HWNDs are presented as host desktop windows. Wayland is
preferred when reachable; X11/Xwayland is used as a fallback. Override
selection with `NANOKRNL_WINDOW_BACKEND=wayland`, `x11` (including Xwayland),
or `auto`.

Each native launch records a per-EXE JSONL profile under
`$XDG_STATE_HOME/orakernel/learned/` (or
`~/.local/state/orakernel/learned/`). Set `NANOKRNL_LEARN_DIR` to choose another
directory. the profile includes trapped syscall observations (including decoded
ProcessMitigationPolicy queries), DllMain entry/results and the NT syscalls
observed during each DllMain, HWND metadata, and which host-window backend
successfully presented content.
Sync and memory Norn state is restored for that same EXE on later launches.
Raw HWNDs and pointers are diagnostic observations only; they are not replayed.
These profiles are readable inputs for later compatibility work, not generated
Rust source or an automatic substitute for implementing missing NT behavior.

Individual subsystem tests are also available as Cargo targets, for example:

```sh
cargo test -p nornnt
cargo test -p nornnt-sync
cargo test -p nornnt-mem
```

## Current limits

The runtime implements a partial, evolving API surface. Source code or a
passing synthetic test does not establish compatibility with a Windows
generation or arbitrary application. The per-generation evidence policy is
described in [docs/COMPATIBILITY_MATRIX.md](docs/COMPATIBILITY_MATRIX.md).

Norn learning hooks still run synchronously in syscall dispatch. This does not
establish that every dispatch path is async-signal-safe.
