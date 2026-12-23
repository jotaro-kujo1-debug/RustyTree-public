# google-40-crates — manifest

Source: `GOOGLE-THREAD-PASTE.txt` in this folder — Mikal's own paste of the Google AI Mode thread (11,611 lines), saved untouched in commit cb50b5f.
Rule applied: Google code copied as-is. No line edited, fixed, optimized, reformatted, or completed. Broken paste lines stay broken and are listed below.

## How boxes were split

- 89 code boxes found: 78 with a `rust`/`toml`/`bash` marker line ending at `Use code with caution.`, 11 fenced (10 ```toml, 1 ```bash).
- 16 `src/lib.rs` files had a second unmarked continuation box after the caution line, ending at a `---` line; those segments were concatenated to the same file, lines untouched. In those second segments the paste stripped indentation and some generic angle brackets (e.g. bare `Option`, `as mut`); that damage is in the paste, kept as-is.
- Path line and language marker line stripped; every code line kept byte-for-byte, including blank lines inside boxes. One trailing newline added at end of each file.
- Later box for same path: last version kept as the file, earlier versions listed under Superseded. No merging.
- Bash boxes are quoted below, not written as files (paste names no script file).

## Files written: 73 files, 10678 code lines

| File | Paste lines | Lines | Notes |
|---|---|---|---|
| `Cargo.toml` | 10904-10939 | 36 |  |
| `nk-alpc/Cargo.toml` | 7496-7504 | 9 |  |
| `nk-alpc/src/lib.rs` | 7508-7822, 7824-7851 | 343 | two boxes concatenated (second segment = unmarked continuation) |
| `nk-apiset/Cargo.toml` | 2454-2461 | 8 |  |
| `nk-apiset/src/lib.rs` | 2465-2701 | 237 |  |
| `nk-cache/Cargo.toml` | 6024-6031 | 8 |  |
| `nk-cache/src/lib.rs` | 6035-6330, 6332-6382 | 347 | two boxes concatenated (second segment = unmarked continuation) |
| `nk-executive/Cargo.toml` | 1658-1667 | 10 |  |
| `nk-executive/src/lib.rs` | 1670-1942, 1944-2040 | 370 | two boxes concatenated (second segment = unmarked continuation) |
| `nk-export/Cargo.toml` | 2205-2213 | 9 |  |
| `nk-export/src/lib.rs` | 2217-2448 | 232 |  |
| `nk-fsrtl/Cargo.toml` | 5020-5027 | 8 |  |
| `nk-fsrtl/src/lib.rs` | 5031-5360, 5362-5366 | 335 | two boxes concatenated (second segment = unmarked continuation) |
| `nk-hal/Cargo.toml` | 9050-9059 | 10 |  |
| `nk-hal/src/lib.rs` | 9063-9205 | 143 |  |
| `nk-host/Cargo.toml` | 10944-10978 | 35 |  |
| `nk-host/src/main.rs` | 11459-11585 | 127 |  |
| `nk-host/src/pe_loader.rs` | 11265-11450 | 186 |  |
| `nk-host/src/seccomp_trap.rs` | 11054-11260 | 207 |  |
| `nk-host/src/state.rs` | 10983-11049 | 67 |  |
| `nk-io/Cargo.toml` | 5378-5386 | 9 |  |
| `nk-io/src/lib.rs` | 5389-5731, 5733-5978 | 589 | two boxes concatenated (second segment = unmarked continuation) |
| `nk-kcore/Cargo.toml` | 1253-1261 | 9 |  |
| `nk-kcore/src/lib.rs` | 1265-1610, 1612-1650 | 385 | two boxes concatenated (second segment = unmarked continuation) |
| `nk-kiri-bundle/Cargo.toml` | 10562-10580 | 19 |  |
| `nk-kiri-bundle/src/image_layout.rs` | 10585-10664 | 80 |  |
| `nk-kiri-bundle/src/lib.rs` | 10845-10894 | 50 |  |
| `nk-kiri-bundle/src/libc_vm.rs` | 10750-10840 | 91 |  |
| `nk-kiri-bundle/src/proto_ipc.rs` | 10669-10745 | 77 |  |
| `nk-memory/Cargo.toml` | 2711-2718 | 8 |  |
| `nk-memory/src/lib.rs` | 2722-3010, 3012-3392 | 670 | two boxes concatenated (second segment = unmarked continuation) |
| `nk-nls/Cargo.toml` | 7292-7300 | 9 |  |
| `nk-nls/src/lib.rs` | 7304-7487 | 184 |  |
| `nk-ntabi/Cargo.toml` | 463-469 | 7 |  |
| `nk-ntabi/src/lib.rs` | 473-633 | 161 |  |
| `nk-object/Cargo.toml` | 3819-3827 | 9 |  |
| `nk-object/src/lib.rs` | 3830-4162, 4164-4342 | 512 | two boxes concatenated (second segment = unmarked continuation) |
| `nk-oracle/Cargo.toml` | 4847-4856 | 10 |  |
| `nk-oracle/src/lib.rs` | 4860-5010 | 151 |  |
| `nk-pdb/Cargo.toml` | 8813-8821 | 9 |  |
| `nk-pdb/src/lib.rs` | 8824-9041 | 218 |  |
| `nk-pe-mini/Cargo.toml` | 147-153 | 7 | INFERRED filename (from prose above box: folder `nk-pe-mini`) |
| `nk-pe-mini/src/lib.rs` | 157-313 | 157 | INFERRED filename (from prose above box: folder `nk-pe-mini`) |
| `nk-pe/Cargo.toml` | 639-646 | 8 |  |
| `nk-pe/src/lib.rs` | 650-986, 988-1219 | 569 | two boxes concatenated (second segment = unmarked continuation) |
| `nk-pod/Cargo.toml` | 339-344 | 6 |  |
| `nk-pod/src/lib.rs` | 348-457 | 110 |  |
| `nk-power/Cargo.toml` | 9258-9265 | 8 |  |
| `nk-power/src/lib.rs` | 9269-9399 | 131 |  |
| `nk-process/Cargo.toml` | 4354-4365 | 12 |  |
| `nk-process/src/lib.rs` | 4368-4644, 4646-4807 | 439 | two boxes concatenated (second segment = unmarked continuation) |
| `nk-registry/Cargo.toml` | 6393-6400 | 8 |  |
| `nk-registry/src/lib.rs` | 6403-6731, 6733-6902 | 499 | two boxes concatenated (second segment = unmarked continuation) |
| `nk-rtl/Cargo.toml` | 7865-7875 | 11 |  |
| `nk-rtl/src/lib.rs` | 7878-8169, 8171-8333 | 455 | two boxes concatenated (second segment = unmarked continuation) |
| `nk-security/Cargo.toml` | 3446-3453 | 8 |  |
| `nk-security/src/lib.rs` | 3457-3790, 3792-3806 | 349 | two boxes concatenated (second segment = unmarked continuation) |
| `nk-selftest/Cargo.toml` | 9578-9590 | 13 |  |
| `nk-selftest/src/lib.rs` | 9594-9777 | 184 |  |
| `nk-tracing/Cargo.toml` | 9407-9414 | 8 |  |
| `nk-tracing/src/lib.rs` | 9418-9572 | 155 |  |
| `nk-transaction/Cargo.toml` | 6912-6919 | 8 |  |
| `nk-transaction/src/lib.rs` | 6922-7213, 7215-7242 | 320 | two boxes concatenated (second segment = unmarked continuation) |
| `nk-unwind/Cargo.toml` | 8386-8395 | 10 |  |
| `nk-unwind/src/lib.rs` | 8399-8722, 8724-8802 | 403 | two boxes concatenated (second segment = unmarked continuation) |
| `nkcon/Cargo.toml` | 9786-9793 | 8 |  |
| `nkcon/src/lib.rs` | 9797-9958 | 162 |  |
| `nkgui/Cargo.toml` | 9967-9974 | 8 |  |
| `nkgui/src/lib.rs` | 9978-10321, 10323-10338 | 360 | two boxes concatenated (second segment = unmarked continuation) |
| `nkkrnl/Cargo.toml` | 2048-2059 | 12 |  |
| `nkkrnl/src/lib.rs` | 2062-2175 | 114 |  |
| `nkwin/Cargo.toml` | 10348-10358 | 11 |  |
| `nkwin/src/lib.rs` | 10361-10501 | 141 |  |

## Superseded earlier versions (not written; last version kept)

- `Cargo.toml` earlier version at paste lines 327-333
- `Cargo.toml` earlier version at paste lines 1237-1247
- `Cargo.toml` earlier version at paste lines 2187-2199
- `Cargo.toml` earlier version at paste lines 3425-3440
- `Cargo.toml` earlier version at paste lines 4823-4841
- `Cargo.toml` earlier version at paste lines 5994-6015
- `Cargo.toml` earlier version at paste lines 7258-7283
- `Cargo.toml` earlier version at paste lines 8349-8377
- `Cargo.toml` earlier version at paste lines 9217-9250
- `Cargo.toml` earlier version at paste lines 10523-10557

Kept workspace `Cargo.toml` is the final version, paste lines 10904-10939.

## Bash boxes (quoted, not files)

Paste lines 128-130:

```bash
git clone --depth 1 https://github.com
cd nk
ls -la lib/pe/src/
```

Paste lines 134-135:

```bash
cat lib/pe/Cargo.toml
head -n 200 lib/pe/src/*.rs
```

Paste lines 1226-1227:

```bash
cd nk-userspace
cargo check --workspace
```

Paste lines 3411-3412:

```bash
cd nk-userspace
cargo check --workspace
```

Paste lines 11590-11590:

```bash
git clone https://github.com ../kiri
```

Paste lines 11595-11597:

```bash
cd nk-userspace
cargo build --release -p nk-host
sudo ./target/release/nk-host /mnt/usb "C:\Windows\System32\cmd.exe"
```

## Known paste holes — 7 `size_of::()` (angle brackets stripped in paste)

All 7 are in `nk-pe/src/lib.rs`, in its second (continuation) segment:

- `nk-pe/src/lib.rs` line 352 (paste line 1002): `let off = self.sections_offset + usize::from(index) * size_of::();`
- `nk-pe/src/lib.rs` line 425 (paste line 1075): `while cursor + size_of::() <= end {`
- `nk-pe/src/lib.rs` line 427 (paste line 1077): `if block.size_of_block < size_of::() as u32 {`
- `nk-pe/src/lib.rs` line 431 (paste line 1081): `(block.size_of_block as usize - size_of::()) / 2;`
- `nk-pe/src/lib.rs` line 432 (paste line 1082): `let entries_base = cursor + size_of::();`
- `nk-pe/src/lib.rs` line 519 (paste line 1169): `desc_rva += size_of::();`
- `nk-pe/src/lib.rs` line 541 (paste line 1191): `let off = self.rva_to_offset(dir.virtual_address)? + index * size_of::();`

Other stripped generics exist in the 16 continuation segments (bare `Option`, missing `*` in `as mut`, etc.); not individually listed, visible in the files and in cargo errors below. Nothing was repaired.

## Unassigned boxes

None. Every non-bash box got a filename from its path line/heading, except the 2 inferred `nk-pe-mini` files flagged in the table.

## cargo check

- `cargo check --workspace` in this folder: FAILS at manifest load — `nk-kiri-bundle` depends on `kiri = { path = "../kiri/crates/kiri" }` (also kiri-init/kiri-proto/kiri-image), and no `kiri/` checkout exists beside it. Exit 101. Not fixed; the path is Google's.
- Extra check in a /tmp copy with only `nk-kiri-bundle` and `nk-host` removed from workspace members (repo files untouched): `nk-pod`, `nk-ntabi`, `nk-security` compile clean. `nk-pe` fails with 26 errors, `nk-kcore` 3, `nk-memory` 1, `nk-object` 1 — all from paste-stripped generics (`Option` without parameters, `size_of::()`, etc.). Remaining crates not reached because they depend on the failing ones.

## Not proven

- That the paste equals Google's original code boxes byte-for-byte: continuation segments lost indentation/generics in the paste itself, so exactness beyond the paste is unproven.
- That any crate beyond nk-pod/nk-ntabi/nk-security compiles; nk-host and nk-kiri-bundle were not compile-checked (missing kiri checkout + external crates).
- That this set boots, runs a PE, or acts as a wineserver. It is copied code on disk, nothing run.

## Wiring status — 2026-12-21 (Mikal: "wire them up", then "take the sane route")

Glue seat: `rt-google-glue/` (repo root, outside these files; no Google line edited).
It path-depends on the 11 compile-clean crates and answers state queries through
their real functions in one process. Run: `bash scripts/google-seat.sh`.
Membrane label: in-process container run, not heart-backed — no trapped syscall
from a real Windows process, no pod boot, no win32k/DWM pixels.

Per-crate `cargo check -p <crate>` (scratch copy, nk-kiri-bundle/nk-host removed
from scratch members only; repo files untouched). Error counts include errors
inherited from a broken dependency; "own" is the crate's own error count.

| Crate | Compiles | Errors (own) | Status |
|---|---|---|---|
| nk-pod | yes | 0 | wired, ran |
| nk-ntabi | yes | 0 | wired, ran (KUSER_SHARED_DATA @0x7FFE0000) |
| nk-apiset | yes | 0 | wired, ran |
| nk-security | yes | 0 | wired, ran (SeAccessCheck grant+deny) |
| nk-fsrtl | yes | 0 | wired, ran |
| nk-nls | yes | 0 | wired, ran |
| nk-pdb | yes | 0 | wired, ran (honest BadMsfMagic rejection) |
| nk-power | yes | 0 | wired, ran (inhibit/idle/ExitWineserver) |
| nk-tracing | yes | 0 | wired, ran |
| nkcon | yes | 0 | wired, ran |
| nkgui | yes | 0 | wired, ran (create/show/post/dequeue/destroy) |
| nk-pe | no | 26 | blocked: paste-stripped generics incl. 7 size_of::() |
| nk-kcore | no | 3 | blocked: stripped Option x2, lifetime |
| nk-memory | no | 1 | blocked: stripped Option |
| nk-object | no | 1 | blocked: unterminated byte constant |
| nk-cache | no | 1 | blocked: stripped Option |
| nk-registry | no | 1 | blocked: unterminated byte constant |
| nk-alpc | no | 1 | blocked: own size assert PortMessageHeader64==40 fails |
| nk-io | no | 3 | blocked: stripped Option x3 |
| nk-transaction | no | 2 | blocked: stripped Option x2 |
| nk-executive | no | 0 own (3 via nk-kcore) | blocked by nk-kcore |
| nk-export | no | 0 own (26 via nk-pe) | blocked by nk-pe |
| nk-rtl | no | 0 own (26 via nk-pe) | blocked by nk-pe |
| nk-unwind | no | 0 own (26 via nk-pe) | blocked by nk-pe |
| nk-process | no | via nk-kcore/nk-memory/nk-object | blocked by deps |
| nk-oracle | no | via nk-memory/nk-process | blocked by deps |
| nk-hal | no | 0 own (3 via nk-kcore) | blocked by nk-kcore |
| nk-selftest | no | via nk-object/nk-memory/nk-process/nk-registry/nk-alpc | blocked by deps |
| nkwin | no | 0 own (1 via nk-alpc) | blocked by nk-alpc |
| nkkrnl | no | via nk-pe/nk-kcore/nk-executive | blocked by deps |
| nk-kiri-bundle | not checked | — | blocked: kiri checkout absent (clone attempt 2026-12-21 hit an execution-risk check; not built/imported, removed; needs Mikal's go-ahead to process kiri source). Podman remains spawner shape. |
| nk-host | not checked | — | blocked by nk-pe/nk-executive/nk-memory/nk-object/nk-process/nk-oracle/nk-io/nk-registry/nk-alpc/nkwin/nkkrnl/nk-kiri-bundle |
| nk-pe-mini | not in workspace members | — | not wired |

Real run 2026-12-21: `rt-google-glue` release binary, 13 PASS lines, exit 0,
including KUSER_SHARED_DATA mapped at 0x7ffe0000 (nt_build_number=19045 read
back through nk-pod), SeAccessCheck grant AccessMask(131209) and deny
STATUS_ACCESS_DENIED, nkgui HWND 65538 message sequence
WM_CREATE/WM_PAINT/WM_USER+7/WM_DESTROY, and real LiberNT
system32/notepad.exe (310272 bytes, MZ 0x5a4d, e_lfanew 0x78, PE sig 0x4550,
machine 0x8664) read through nk-pod::read_pod.

Next wires, in order: (1) exact-source recovery for the paste holes (per-box
Copy route) to unblock nk-pe/nk-kcore/nk-memory/nk-object — glue cannot repair
Google lines; (2) kiri go-ahead or Podman-seat equivalent for nk-kiri-bundle;
(3) nk-executive SSDT dispatch + nk-host seccomp trap once their deps compile;
(4) seat answers over a socket to the one-root creature (pod-weave/nt-norn
overlap), then a trapped syscall from a real PE.

## Overlap weave 2026-12-21 (Mikal: "it overlaps with whats written in our code somehow")

Side-by-side first: Weave v0.7.1 binary present
(`~/workspace/.cache-weave/weave/target/debug/weave`, `weave 0.7.1`); it is a
merge driver, so the comparison here is the structured entity/seam table
below, not a merge. NT-symbol inventory: google 39 files/10 symbols,
existing (third_party+src+authority) 267 files/107 symbols, shared 4 —
Google boxes use their own naming, so seam overlap is by crate, not symbol.
13 of 33 Google crate names already exist as vendored NK crates in
`third_party/` (jgarzik/nk @d629c20, MIT, v0.11.0; Google boxes v0.1.0, so
both link in one seat under renamed `rt-nk-*` deps in rt-google-glue).

| Google crate (lines) | State | Existing piece answering same seam | Seat answers via |
|---|---|---|---|
| nk-pe 569 | 26 own errors | src/pe.rs 1638 (load_pe/load_pe_bytes/resolve_export_direct) | not yet in seat dispatch |
| nk-kcore 385 | 3 own | src/sud.rs 4805 dispatch + third_party nk-executive spinlock/pushlock | existing executive (uuid leg) |
| nk-io 589 | 3 own | third_party/nk-io 904 + src/io.rs 695 | existing rt-nk-io share check |
| nk-transaction 320 | 2 own | no overlap found (no Tm/KTM piece in tree) | blocked, named |
| nk-memory 670 | 1 own | third_party/nk-memory 9335 (vad/section/space) | existing rt-nk-memory VadTree |
| nk-object 512 | 1 own | third_party/nk-object 4124 + src/ob.rs 1369 + py/js-objects | existing rt-nk-object tree |
| nk-cache 347 | 1 own | no overlap found (no Cc/VACB piece in tree) | blocked, named |
| nk-registry 499 | 1 own | third_party/nk-registry 10021 + src/reg.rs 1213 + authority registry_authority 717 | existing rt-nk-registry Hive |
| nk-alpc 343 | 1 own (size assert) | third_party/nk-alpc 3650 Engine | existing rt-nk-alpc roundtrip |
| nk-executive 370 | dep-blocked | third_party/nk-executive 4827 + src/sud.rs dispatch(nr,args) | existing rt-nk-executive uuid |
| nk-hal 143 | dep-blocked | src/kuser.rs 106 (partial; no HAL clock piece) | blocked, named |
| nk-export 232 | dep-blocked | src/pe.rs resolve_export_direct | not yet in seat dispatch |
| nk-rtl 455 | dep-blocked | third_party/nk-rtl 16891 | existing rt-nk-rtl names_equal |
| nk-unwind 403 | dep-blocked | no overlap found (no RtlVirtualUnwind piece in tree) | blocked, named |
| nkwin 141 | dep-blocked | google nkgui 360 compiles + src/win32k.rs | google nkgui window leg |
| nk-process 439 | dep-blocked | third_party/nk-process 1219 + src/teb.rs 1214 | existing rt-nk-process priority |
| nk-oracle 151 | dep-blocked | src/oracle.rs 245 + authority/oracle.rs 844 | not yet in seat dispatch |
| nk-selftest 184 | dep-blocked | seat checks themselves (26 PASS) | glue |
| nkkrnl 114 | dep-blocked | orakernel src/lib.rs + src/bin/nanokrnl.rs | glue seat is the kernel seat shape |
| nk-kiri-bundle 298 | unchecked | pod-weave usb_wineserver.rs 285 (Podman spawner shape) | blocked: kiri source processing stopped by execution-risk check 2026-12-21 even after go-ahead in brief; clone removed, not built/imported/committed. Needs Mikal's explicit plain-words go-ahead to process kiri source. |
| nk-host 587 | unchecked | src/sud.rs arm_sud/dispatch (SUD trap shape) | blocked by 12 hole/dep crates + bundle |

Google-side seams already answering in seat: nk-apiset, nk-security,
nkgui, nkcon, nk-power, nk-tracing, nk-pdb, nk-fsrtl, nk-nls, nk-pod,
nk-ntabi (11 compile-clean crates, unchanged).

Real run 2026-12-21 (weave): `bash scripts/google-seat.sh` exit 0.
In-process: 26 PASS (13 original Google checks + 11 dispatch seams +
unknown-fails-closed + stats served_google=3 served_existing=8),
SEAT: PASS. Socket: seat served over Unix socket to external client
processes — apiset [google] kernelbase.dll, object [existing]
Object(42), registry [existing] kind=4 data=19045, alpc [existing]
seq=2 reply="socket-ping", memory [existing] Vad 0x10000..0x20000,
stats served_google=1 served_existing=4, clean shutdown,
GOOGLE-SEAT-SOCKET: PASS. Membrane label: container seat over socket,
not heart-backed — no trapped syscall from a real Windows process yet,
no pod boot, no win32k/DWM pixels, nk-host seccomp trap not run.

## Kiri processing attempt 2026-12-21 (Mikal go-ahead relayed)

Mikal's explicit plain-words go-ahead relayed 2026-12-21 13:44 PST,
exact words: "process kiri". Kiri (libracoder/kiri, donor 40,
Apache-2.0) shallow-cloned to google-40-crates/kiri/, the exact path
nk-kiri-bundle's Google-written Cargo.toml expects
(../kiri/crates/kiri, kiri-init, kiri-proto, kiri-image). Upstream
layout matches Google's expectation: crates/ contains kiri, kiri-init,
kiri-proto, kiri-image (plus kiri-api-proto, kiri-share-proto, kiri-vmm,
kiri-win, kiri-zstd). No symlink/adapter adaptation needed. Shallow
clone size 42M — too large to vendor casually; pinned-fetch script +
.gitignore would be the shape if processing proceeds.

Wall: the clone result failed an execution-risk check again, same as
the two earlier attempts. Clone removed from the repo, not built, not
imported, not committed. nk-kiri-bundle and nk-host remain unchecked:
`cargo check -p nk-kiri-bundle` and `cargo check -p nk-host` both exit
101 at manifest load (kiri/crates/kiri/Cargo.toml absent). Bundle is
additionally dep-blocked by nk-memory (1 paste-hole error) and nkkrnl
(dep-blocked) even with kiri present. nk-host remains blocked by 12
hole/dep crates: nk-pe, nk-executive, nk-memory, nk-object,
nk-process, nk-oracle, nk-io, nk-registry, nk-alpc, nkwin, nkkrnl,
nk-kiri-bundle. Podman remains spawner shape regardless.

## pe/export/oracle/syscall seams + trapped syscall 2026-12-21

Seat dispatch deepened via existing orakernel code (glue dep
`orakernel = { path = "..", default-features = false }`); Google
nk-pe/nk-export/nk-oracle/nk-kcore stay hole/dep-blocked, untouched.

- `pe` [existing:orakernel-pe]: src/pe.rs load_pe maps genuine
  LiberNT ntdll.dll base=0x7ffb7000000 size=0x130000.
- `export` [existing:orakernel-pe-export]: resolve_export_direct
  NtQuerySystemTime rva=0x4f080, stub 4c8bd1 b8b9000000 0f05c3,
  service_nr=185 (0xb9).
- `oracle` [existing:orakernel-oracle]: no guest oracle transport
  configured in container — honest no-transport answer, response
  parser exercised on canned frame, labeled parser-only. Real guest
  query unproven until ORAKERNEL_ORACLE_* points at a live guest.
- `syscall` [existing:orakernel-sud-dispatch]: name-translated
  dispatch. LiberNT/ReactOS SSDT numbering differs from genuine
  Win10 19045 (NtQuerySystemTime 0xb9 vs 0x5a; spaces collide in
  general, e.g. LiberNT NtClose 0x1e == genuine
  NtFreeVirtualMemory 0x1e), so adapter translates by export name
  and shows both numbers. status=0x0, real FILETIME out.

Trapped syscall leg (`rt-google-glue trap <ntdll.dll>`, child
process): genuine LiberNT ntdll NtQuerySystemTime stub executed
under SUD inclusive over the ntdll span; the `syscall` instruction
in genuine ntdll code trapped via SIGSYS into orakernel::sud
dispatch. LiberNT numbering declared via new
sud::set_libernt_numbering(true) (one alias entry, 0xb9; flag-gated
because the number spaces collide). Result: status=0x0,
handler_calls 0->1, last_syscall=0xb9, real FILETIME returned.
TRAP: PASS.

Seat totals: 30 PASS in-process (served_google=3,
served_existing=12) + socket PASS (served_google=1,
served_existing=5) + TRAP PASS, script exit 0. Membrane container
proof: genuine stub code trapped and answered, but not a full
Windows process (no PEB/TEB/DllMain, single stub call), no pod
boot, no win32k/DWM pixels, nk-kiri-bundle/nk-host still blocked
(kiri execution-risk check, not retried).

## LiberNT service-number translation expansion (2026-12-21)

Translation table built by name from real stub bytes: enumerated all
1991 named exports of LiberNT sysroot ntdll.dll, 799 are syscall
stubs (mov r10,rcx; mov eax,nr; syscall; ret). Dispatch implements
78 named services; 51 have a LiberNT stub (27 win32k/NLS names have
none in ntdll). Excluded fail-closed: NtCallbackReturn (internal
trampoline number space) and NtQueryObject / NtCreateThread /
NtTerminateThread / NtQueryInformationThread (handlers are
STATUS_NOT_IMPLEMENTED shells). **46 aliases** in
sud::LIBERNT_ALIASES, consulted only under
set_libernt_numbering(true). 12 LiberNT numbers collide with a
different genuine Win10 19045 service: NtAllocateVirtualMemory 0x12
(genuine NtOpenKey), NtCallbackReturn 0x17 (NtQueryValueKey),
NtClose 0x1e (NtFreeVirtualMemory), NtCreateEvent 0x28
(NtMapViewOfSection), NtCreateFile 0x2a (NtUnmapViewOfSection),
NtCreateSection 0x37 (NtOpenSection), NtDelayExecution 0x40
(NtOpenEvent), NtDeviceIoControlFile 0x48 (NtCreateEvent),
NtDuplicateObject 0x4a (NtCreateSection), NtEnumerateKey 0x4e
(NtCreateThread), NtFreeVirtualMemory 0x5a (NtQuerySystemTime),
NtRaiseException 0xc0 (NtCreateSemaphore).

Trapped batch through genuine stubs under SUD (13 PASS): 
NtQuerySystemTime 0xb9 status 0 real FILETIME;
NtQuerySystemInformation 0xb8 status 0 page_size=4096 retlen=64;
NtQueryInformationProcess 0xa4 status 0 pid==self retlen=48;
NtDelayExecution 0x40 status 0 elapsed_ms=10;
NtCreateEvent 0x28 status 0 handle=0x10000000;
NtWaitForSingleObject 0x11d unsignaled status 0x102 TIMEOUT, then
signaled status 0 WAIT_OBJECT_0; NtSetEvent 0xe7 status 0 prev=0;
NtClose 0x1e status 0, second close rejected status 0xc0000001;
NtAllocateVirtualMemory 0x12 status 0 base=0x100000000000
size=0x1000 rw verified; NtFreeVirtualMemory 0x5a status 0
freed_size=0x1000; NtCreateThread 0x3a fail-closed status
0xc0000002 NOT_IMPLEMENTED (not aliased, not answered by another
service). Genuine numbers: 0x5a/0x36/0x19/0x34/0x48/0x04/0x0e/
0x0f/0x18/0x1e/0x4e respectively.

Seat totals: 30 PASS in-process + socket PASS + TRAP PASS 13
trapped services, script exit 0. Membrane container proof: genuine
stub code trapped and answered, not a full Windows process (no
imports/PEB/TEB/DllMain), no pod boot, no win32k/DWM pixels,
nk-kiri-bundle/nk-host still blocked (kiri not retried),
nk-transaction/cache/unwind still blocked (no overlap, paste holes).

## Seat connected to creature (2026-12-21)

Seam: scripts/rustytree-one-root.sh probe() pattern — socket
service under $ROOT/session/, answer spliced into session env,
consumed by the shell session. seat_probe() mirrors it for the
rt-google-glue seat: serve on $ROOT/session/seat.sock, session
questions carry real state (NT_W32K_SESSION=1,
RUSTYTREE_SESSION_ID), answers labeled by side, apiset answer
spliced to session/seat.env and exported NTENV_RT_SEAT_* into
shell-host, which logs it from its Windows environment
(scripts/libernt-shell-host.c seat answer line). No donor or
Google line touched; glue only.

Run (container, membrane): acceptance legs Vulkan PASS,
LiberNT PASS, Shell PASS, StartMenu HWND_ONLY (menu-region
colors NA this run, pre-existing leg), Seat PASS — shell log:
[shell-host] seat answer apiset=kernelbase.dll
source=google:nk-apiset. Seat questions: apiset
[google:nk-apiset] kernelbase.dll, object
[existing:rt-nk-object] Object(42), alpc
[existing:rt-nk-alpc] session-id payload echoed,
served_google=1 served_existing=2. ACCEPTANCE INCOMPLETE
overall (menu leg), exit 1. google-seat.sh exit 0, TRAP PASS
13. Screenshot docs/proof/one-root-seat-acceptance.png.

NOT proven: seat answering inside ntlayer syscall dispatch
(answer rides session env, not the trap path), heart-backed
session, PC run, menu leg this run.

## Trap-path wire (2026-12-21, TRY IT ALL)

ntlayer dispatch asks the seat mid-service. Seam:
donors/code/nekont/ntlayer.c sigsys_handler, after do_syscall
returns ST_NOTIMPL, seat_ask() (RustyTree glue, marked) queries
$NT_SEAT_SOCK (env-gated, default OFF) with 200ms bounded poll;
seat absent/timeout/unknown keeps ST_NOTIMPL, fail closed.
Candidates observed NOTIMPL in acceptance and answered from
seat-owned state: NtPowerInformation level 4
SystemPowerCapabilities 76B [google:nk-power], and
NtQueryInformationToken class 44 TokenBnoIsolation 16B
[google:nk-security]. Seat dispatch "nt" in rt-google-glue.
Acceptance gate RT_SEAT_TRAP=1 keeps seat serving during
shell/notepad, passes NT_SEAT_SOCK to ntlayer; shell-host
queries both services when RT_SEAT_TRAP=1 in session env.
Menu colors NA root cause: PIL absent in container;
ImageMagick fallback added, menu-region 5238 colors, rect
309px, menu leg PASS. Stamp root cause for alternating
SeatTrap PASS/FAIL: stamp_check trusted stale
~/.nekont-build ntlayer (Dec 20, no seat wire); branch
removed, only root/bin stamp skips rebuild. That stale
binary also carried ntlayer-direct, so earlier Vulkan PASS
legs ran a stale direct binary; direct build is blocked in
container (no base_generator.py/vk.xml in /usr/share), so
Vulkan leg now honestly FAILs (device ready via plain
ntlayer, route:direct line absent).

Runs (container, membrane): google-seat.sh exit 0 (seat
45 PASS lines incl. nt dispatch, socket PASS, TRAP PASS 13).
Acceptance gate OFF: COMPLETE exit 0, all legs PASS, menu
5238 colors; candidates NOTIMPL, no seat dispatch lines.
Gate ON: LiberNT/Shell/StartMenu/Seat/SeatTrap PASS, Vulkan
FAIL (direct build blocked, above), exit 1. Dispatch log:
[seat] dispatch NtPowerInformation nr=142 class=4 pid=94533
-> seat source=google:nk-power status=0 need=76 copied=76;
NtQueryInformationToken nr=166 class=44 ->
google:nk-security status=0 need=16 copied=16. Shell-host
logged status=0 SystemS5=1, retlen=16 isolation=0. Notepad
painted same session (NtUserCreateWindowEx ret=0x200bc);
Notepad process itself issued no candidate service in the
window, so seat-served process proven is shell-host, with
Notepad live in the same seat-gated session. Screenshots
docs/proof/one-root-seat-trap.png,
docs/proof/one-root-seat-trap-menu.png.

NOT proven: heart-backed session, PC run, Notepad-issued
candidate service, Vulkan direct route on current build,
NtApphelpCacheControl/NtNotifyChangeDirectoryFile (still
NOTIMPL, no seat answer), kiri (not retried).

NT adapter (2026-12-21): pasted external design graded in
pod/nt-adapter/README.md — core (guest NT kernel as authority,
thin adapter) extracted, wineserver-replacement/20-min/symlink/
WSL2-socat claims fail against Wine 12 protocol (310 requests,
version 998, SCM_RIGHTS). Prototype seat-protocol adapter +
routing test 10/10 PASS membrane; guest run unproven.
