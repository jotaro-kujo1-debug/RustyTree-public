# orakernel — Canonical Baseline (Dec 1, 2026)

This is the canonical RustyTree repository (git-controlled, baseline commit
8839e6e, "Canonical baseline: orakernel Dec 1 verified work").
The pre-git working directory is preserved in
`/home/mikal/workspace/orakernel-snapshot-20261201.tar.gz` (Phase 1).

## What this is

RustyTree nanokrnl — Linux-hosted Windows-compatible runtime.
SUD userspace, no VM, no Wine runtime. Genuine Windows DLLs run natively
via the Barrer PE loader; NT syscalls trapped by SUD and answered by the
NanoKernel (ordinary userspace Linux process); HWNDs go straight to
Wayland surfaces.

## Verified (Dec 1, 2026)

- Own WDDM adapter (own_wddm.rs): own-wddm-test 52/52, fdo-registration-test 107/107
- Our DLLs (ourdlls/ ntdll/kernelbase/kernel32): DLL wiring PASS (test_import, test_crt exit 0)
- Present path (dxgi-present-test): 35/35, pixel proof (PRESENT=463344 green)
- Gate 10 (genuine dxgkrnl hosting): L1 PASS, L2 DriverEntry SUCCESS — FROZEN checkpoint
- Regressions 6/6, PE32+ genuine 3/3

## Source (committed to git)

- `src/*.rs` (21 files) + `src/bin/*.rs` (13 files) — nanokrnl + tests.
  Rust, edition 2021, std-only + raw libc externs. No `[dependencies]`.
- `ourdlls/*/src/lib.rs` (4 files) + `ourdlls/*/Cargo.toml` +
  `ourdlls/Cargo.toml` + `ourdlls/Cargo.lock` + `ourdlls/.cargo/config.toml`
  — our DLLs (ntdll/kernelbase/kernel32/common).
- `Cargo.toml` + `Cargo.lock` — orakernel package (0.1.0, no dependencies).
- `qt-shell/main.cpp`, `qt-shell/main.qml`, `qt-shell/CMakeLists.txt`,
  `qt-shell/run-qt-shell-test.sh` — Qt compositor shell source.
- `pdb/*.txt` — PDB analysis outputs (func_26a024.txt, init_dis.txt,
  pdb_dump.txt). Reference data for the gate-10 work.
- `DISPATCH-PLAN-2026-11-29.md`, `README.md`, `hello.S`, `test_*.c`.
- `.gitignore`, `BASELINE.md` (this file).

## Generated (NOT committed; regenerable; preserved in the Phase 1 snapshot)

- `target/` (524 MB) — cargo build output. Regenerate: `cargo build --release`.
- `ourdlls/target/` (1.8 MB) — ourdlls build output. Regenerate:
  `cargo build --release` (in ourdlls/, Windows target + mingw linker).
- `ourdlls/override/*.dll` — built DLLs (ntdll/kernelbase/kernel32).
  Regenerate: ourdlls build, then copy to `override/`. These are the
  runtime's DLL dependency (nanokrnl reads them via NANOKRNL_OURDLLS).
  The specific verified binaries are in the Phase 1 snapshot.
- `qt-shell/build/` — CMake build output. Regenerate: `cmake` + `make`.
- `hello.exe`, `hello.o` — build outputs of `hello.S`.
- `*.log`, `*.out`, `*.err`, `gdb*.out` — log/debug output.

## Environment-specific configuration

There is NO separate config file. Environment values are constants in
the source (a future improvement is to make them env vars):

- Winroot / System32 path: `nanokrnl.rs` `set_system32_path` — points to
  the Win10 winroot (`/run/media/mikal/Mikals Windows Boot/Windows/System32/`).
  This is this box's mount path. A fresh checkout on another machine must
  set it to its own winroot.
- Our-DLLs override path: `NANOKRNL_OURDLLS` env var (read by nanokrnl.rs).
  Points to `/home/mikal/workspace/orakernel/ourdlls/override`.
  Default (if unset) is the genuine winroot DLLs.
- Wayland socket: `wayland.rs` `socket_path` — runtime-derived from
  `XDG_RUNTIME_DIR`. Good.
- Toolchain (ourdlls build): Rust 1.100.0 via rustup + `RUSTUP_HOME=/root/.rustup`
  + `CARGO_HOME=/root/.cargo` (when run as root via AIC) + target
  `x86_64-pc-windows-gnu` + linker `x86_64-w64-mingw32-gcc`.
  Pinned in `ourdlls/.cargo/config.toml`.
- GPU: own_wddm declares GTX 1060 3 GiB VRAM + 1 GiB aperture (constant in
  `own_wddm.rs`, matching this hardware). A different GPU needs it updated.
  It is a declared capability, not a probed one.

No secrets in the repo (scanned before the baseline commit: no api_key,
password, secret, credential, bearer token, .pem, .key, or .env).
The only "token" is the KsecDD fixed validation token (a hardcoded
16-byte "KSEC" magic constant in `ksecdd.rs`, not a credential).

## Known gaps (not fixed in the baseline)

- nanokrnl does NOT initialize the own WDDM driver (only the test
  binaries call own_driver_init/add_device/start_device). A real app
  run under nanokrnl would NOT see the adapter. Wire driver init into
  nanokrnl startup (D3D UMD work).
- NO NtGdi* syscalls in orakernel. The genuine gdi32.dll calls NtGdi* —
  orakernel cannot answer them yet. (DIB engine is a candidate; see the
  reconciliation report.)
- D3D12CreateDevice, DXGI, and the UMD (rustytreed3d11.dll) are MISSING.
  The KMD side (own_wddm IOCTLs) is implemented; the UMD side is not.

## Full reconciliation report

`~/workspace/rustytree/research/RECONCILIATION-REPORT-20261201.md`
(in the container) + the SQLite findings DB
`~/workspace/rustytree/research/rustytree_knowledge.db`.
