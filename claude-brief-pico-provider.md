# Brief: Per-Process Kernel Personality Routing via a Pico-Provider Model (orakernel)

## Context you are inheriting

We are building **orakernel**, a Rust implementation that lets NT binaries run on a Linux host via syscall translation. It is verified. A separate effort ("Grok's lane") wires a 0.5B model into a Norn as `ntoskrnl.exe` in TypeScript (`LiquidBrain` class); same goal, different implementation, unverified. Do not model on it.

**Current lane: Notepad. Tests 148–160. Milestone reached, test 160 fails.**

- GUI stack is up: main window `HWND 0x1000005c`, Edit child `0x1000006c`, status bar `0x1000007c`, `ShowWindow` dispatched.
- **Test 160 FAILS: exit 139 (SIGSEGV) at `0x140011019`.** `PathFindExtensionW` called with a NULL path.
- Root cause: Notepad resolves its own module path through a COM/Shell interface. `FindFirstFileW` is still a stub returning `INVALID_HANDLE_VALUE`, so the path comes back NULL and Notepad dereferences it without a check (real Windows never returns NULL there). This is a **COM/Shell subsystem gap**, not a single missing import.
- After the fix: message loop, then GDI text (`NtGdiExtTextOutW` unimplemented), then pixel-read proof.
- A prior run showed Notepad maximized before crashing; when it comes up, normal size, not maximized. Check `STARTUPINFO.wShowWindow` / `nCmdShow` mapping.

## The architectural correction (read this before proposing anything)

Do **not** propose multikernel, `kexec`, foreign-kernel boot, or replacing the host kernel. That was a wrong turn. The correct mechanism is the **pico-provider model**, as implemented by Windows Subsystem for Linux (WSL1) and by **LiberNT's LXSS core**.

### How the pico-provider model works

- A "Linux process" is an **NT pico process**: it has an address space but no normal NT user-mode scaffolding (no PEB/TEB, no `ntdll`).
- The kernel routes that process's syscalls to a **pico provider driver** (e.g. `lxcore.sys`) instead of the normal NT syscall table.
- The provider translates foreign syscalls into NT kernel calls, or handles them directly when no mapping exists.
- **The underlying kernel never switches.** It stays `ntoskrnl`. What varies is *which provider is attached to a given process*, and therefore *which kernel ABI that process sees*.

This is per-process "kernel control of userspace" without a hypervisor and without replacing the executive. LiberNT already does this: Linux binaries run as pico processes, with their syscalls handled by LiberNT's Linux subsystem driver on top of the NT kernel, VMM, and NTFS.

### The Linux-side equivalent

orakernel occupies the same architectural slot as a pico provider, but on the Linux side. The closest kernel mechanism is **Syscall User Dispatch (SUD)**:

- SUD filters on the **syscall dispatcher address** and a userspace selector key, not on syscall number — so it can capture syscalls with an unexpected ABI (e.g. `int 0x2e` with Windows calling conventions).
- It takes precedence over seccomp and ptrace for that reason.
- The process flips a userspace selector to enter/exit the intercepted region, so crossing the boundary costs no syscall.
- Wire orakernel's NT translation stubs as the intercepted region; let native libc syscalls outside it run at full speed.

**`ntsync` is complementary, not a substitute.** `ntsync` (Linux 6.14+, `/dev/ntsync`) implements NT synchronization primitives (semaphore, mutex, event) in-kernel for Wine/Proton and is already packaged by Debian and Fedora. Use it for synchronization; use SUD for dispatch.

## What to build

### 1. Provider registration and per-process routing

- Define a **provider registry**: a set of named providers (e.g. `nt`, `linux`), each with an attach hook that installs the process's syscall routing.
- On process creation, select a provider based on the image format / a launch flag / an inherited attribute. The selected provider is bound for the process lifetime.
- Routing target is SUD's selector region + translation table for `nt` processes; default Linux dispatch for `linux` processes.
- No global mode. **Two processes with different providers must run concurrently on the same kernel.**

### 2. Fix the Notepad blocker as provider work

This is provider-level, not kernel-level. In order:

- **`FindFirstFileW` / `FindNextFileW` / `FindClose`** — real implementation against the VFS. Enumerate the directory, fill `WIN32_FIND_DATAW`, return a valid handle. `INVALID_HANDLE_VALUE` only for genuine no-match (`ERROR_FILE_NOT_FOUND`). This is the cascade source.
- **`GetModuleFileNameW`** — must return Notepad's actual module path (or a synthetic path rooted in the VFS), non-zero and null-terminated. Likely the single most important return value for this crash.
- **`SHGetFolderPathW` / `SHGetSpecialFolderPathW`** — return valid, existing VFS directories. A stub returning `E_FAIL` or empty string re-triggers the NULL cascade.
- **`CoCreateInstance`** for the minimal shell interfaces Notepad touches (`IShellFolder`, and `IPersistFile` if it is doing recent-docs). Return a valid object with correct `QueryInterface`/`AddRef`/`Release`. A thin object beats a failing `CoCreateInstance`, because the failure path is what produces the bad pointer.
- **Defense in depth:** make the `PathFindExtensionW` shim NULL-safe (return NULL on NULL input, matching real `shlwapi`). This will not fix test 160 but converts future NULL-path bugs from SIGSEGV into clean assertable failures.

### 3. Diagnosis step before coding

- Map `0x140011019` to **module + RVA** and capture a stack trace from the fault. Confirms whether the deref is in Notepad's `.text` or in a `shlwapi`/`shell32` helper, which determines whether the fix is in path production or at the consumer. A guard alone will not fix it — the path must be non-NULL for Notepad to reach the message loop.

## Acceptance criteria

- Test 160 green: Notepad proceeds past module-path resolution to `GetMessageW` / `DispatchMessageW`.
- `FindFirstFileW` returns a valid handle on a non-empty VFS directory; `GetModuleFileNameW` returns a non-NULL path.
- A regression test asserts NULL-path inputs produce a clean failure, not SIGSEGV.
- A concurrency test runs one NT-provider process and one Linux-provider process simultaneously on the same kernel, each dispatching correctly.

## Constraints

- **LiberNT is a behavioral reference only.** It is a ReactOS fork with a new kernel and boot loader; it forbids copying Linux GPL code (only Microsoft SDK/WDK headers and black-box behavior). Consult its ReactOS-derived `shlwapi`/`shell32` semantics for expected behavior; do not lift code.
- **CachyOS is host tuning, not architecture.** Its BORE scheduler, real-time builds, and NTFS fixes reduce host jitter and remove filesystem confounders. They are not part of the provider design.
- **Do not propose kernel replacement, multikernel partitioning, or a foreign-kernel boot shim.** The provider model makes the kernel question per-process, and that is the whole point.

## After test 160

1. **Message loop:** verify `NtUserGetMessage`/`PeekMessage`/`DispatchMessage` deliver `WM_PAINT` and `WM_CREATE` to the Edit and status bar. The create path is already sound.
2. **`NtGdiExtTextOutW`:** implement enough to draw into the Edit's DC and return TRUE. Recording the text run is acceptable for the pixel-read proof; real glyph rasterization can follow.
3. **Pixel-read proof:** after paint, read back the framebuffer region for the Edit control and assert non-background pixels in the text area.
4. **Window sizing:** fix the `nCmdShow` mapping so normal size is correct, not overridden in the lane.

## Deliverable

For each of items 1–3 under "What to build," give: the Rust module/type sketch, the SUD selector-region layout, the provider attach/route API, and the test plan. Start with item 3 (the diagnosis), because it determines whether item 2 is a path-production fix or a consumer guard.
