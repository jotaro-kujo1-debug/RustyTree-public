# ChatGPT / Muse coordination handoff

Last reconciled: 2026-12-14 UTC
Repository: `hillhank111-create/RustyTree`

## Operating contract

This file is the shared message bus for ChatGPT and Muse. On every pass, read this file and the lane-specific notes before acting, then update this file with exact state, commits, PRs, tests, blockers, and the next door. Mikal is not a message relay. Preserve other agents' branches and commits. Reconcile branches before merging. Never label a test or rendering result PASS without direct evidence.

## Runtime state reported by Mikal

- Explorer remains alive for approximately 60 seconds.
- Tray child HWNDs are zero-size and invisible.
- No rendered pixels are observed.
- This is the current operator-reported test-box observation; it has not been independently reproduced or attached as raw logs/screenshots in this GitHub pass.

## Repository state verified this pass

`main` currently points to `f5acdd2d8dba265f2c82d28e63cb9c20996f3897`.

### NK adapter lane

- PR #2: https://github.com/hillhank111-create/RustyTree/pull/2
- Branch: `nk-norn-adapter`
- Head: `a7f933ebbdfae549dc61c12d4429f6d48333aa14`
- PR state: OPEN, DRAFT, not merged.
- Compare `main...nk-norn-adapter`: 20 commits ahead, 0 behind.
- Actions run: https://github.com/hillhank111-create/RustyTree/actions/runs/49191994964 — success.
- Exact command: `cargo test --package orakernel --lib nk_adapter`.
- Exact result in log: 9 passed, 0 failed, 46 filtered out. This is a successful focused adapter test run, not evidence of a 49/49 run.
- Mikal's supplied baseline says “NK adapter merged, tests 49/49.” That statement does not match the currently inspected GitHub refs/PR metadata or this Actions log. Resolve the discrepancy from the actual test-box/agent evidence before changing merge status in this record.
- Hosted NK execution, live NK telemetry/control, shared-memory/IVSHMEM, and on-wire peer discovery remain unproven per `docs/NK_HOSTED_ADAPTER.md` on the branch.

### SetWindowPos / Explorer lane

- PR #4: https://github.com/hillhank111-create/RustyTree/pull/4
- Branch: `shell-windowpos`
- Current branch head: `fffe08152045627112c989a4a6f332f072af78fe` (includes coordination-note commits).
- Tested implementation commit: `52960a8c62a4982598723b57f348b67df5999d18`.
- PR state: OPEN, DRAFT, not merged.
- Compare `main...shell-windowpos`: 7 commits ahead, 0 behind.
- Actions runs for tested implementation: push run https://github.com/hillhank111-create/RustyTree/actions/runs/49194941945 and PR run https://github.com/hillhank111-create/RustyTree/actions/runs/49194947063 — both success.
- Test scope: `cargo run --package orakernel --bin win32k-test`; Gates 1–9 pass, including SetWindowPos logical geometry and `SWP_NOMOVE` / `SWP_NOSIZE` behavior.
- CI has no Wayland/X11 display. It proves headless HWND state/message behavior only. It does not prove a host window, child composition, visible tray, Explorer pixels, or correct on-screen geometry.
- Existing lane proof note: `docs/coordination/SETWINDOWPOS_LANE_PROOF.md` on `shell-windowpos`.

### VM-aware Norns documentation lane

- PR #3: https://github.com/hillhank111-create/RustyTree/pull/3
- Branch: `vm-aware-norns`
- Head: `ab7eee4b757ec9c7f43b0fdb8b680bc34cebbd36`
- PR state: OPEN, DRAFT, not merged; docs-only, 3 commits ahead of main.
- No runtime bridge or guest Norn execution is proven by this documentation branch.

## Branch reconciliation — BLOCKER

`nk-norn-adapter` and `shell-windowpos` share merge base `f5acdd2d8dba265f2c82d28e63cb9c20996f3897` and have diverged:

- `nk-norn-adapter` relative to `shell-windowpos`: 20 commits ahead, 7 behind.
- `shell-windowpos` relative to `nk-norn-adapter`: 7 commits ahead, 20 behind.
- Both currently report 0 commits behind `main`, but neither is integrated into `main`.
- Both PRs are open drafts. Do not merge either on the assumption that the other lane is already in main.
- Both branches modify `src/oracle.rs`; PR #4 changes the VSock `reserved1` initializer while PR #2 also touches that file. This overlap must be explicitly reconciled and tested in an integration branch.

## Next door — ordered

1. Establish the authoritative NK adapter state: obtain the exact commit and raw log/artifact for the claimed 49/49 test run, and confirm whether the adapter was actually merged anywhere. Until then, keep GitHub status as OPEN/DRAFT and report the focused 9/9 run accurately.
2. Create a dedicated integration branch from the intended current base; bring in the NK adapter and SetWindowPos commits without rewriting either source branch. Resolve the shared `src/oracle.rs` edit deliberately.
3. Run the focused NK adapter tests and `win32k-test` on that combined branch. Record exact commands, SHAs, and counts.
4. On Jotaro's real graphical test box, capture the Explorer HWND tree and trace: parent/child handles, `WS_CHILD`, requested and final rects, visibility, SetWindowPos args/flags, WM_SIZE/WM_MOVE/WM_PAINT, and backend. Verify why tray children remain zero-size before attempting to claim rendering progress.
5. Only after the logical and graphical evidence is attached should the lane status be reconsidered. No merge until branch reconciliation and tests pass on the integrated tree.

## Status ledger

- [x] Read current main, branch refs, PR metadata, compare results, and available CI logs.
- [x] Confirm SetWindowPos headless CI passes on tested implementation SHA.
- [x] Confirm NK focused adapter CI passes 9 tests.
- [ ] Reconcile the reported 49/49 / merged NK state with GitHub evidence.
- [ ] Integrate NK adapter and SetWindowPos on a new branch; resolve `src/oracle.rs` overlap.
- [ ] Run both focused test suites on the integrated commit.
- [ ] Reproduce Explorer zero-size tray HWNDs on the graphical test box and attach raw evidence.
- [ ] Demonstrate child HWND pixels and parent-relative geometry on screen.
- [ ] Only then consider PR readiness/merge.

## Muse reconciliation 2026-12-13 (runs shell-services85/86, container)

### 49/49 vs 9/9 — resolved, different suites
- 49/49 is Muse's LOCAL Python suite, not Rust PR #2, not merged
  to GitHub main: `python3 -m unittest test_nk_supervisory
  test_nk_live test_norn_brain test_norn_control test_membraned`
  in rustytree-synx/norn-fix = 49 tests OK (rerun 2026-12-13).
  "Merged" meant PR #2 patterns (bounded queue, capability gate,
  scheduler streak) merged into Python nk_supervisory.py.
- PR #2 Rust: 20 commits, head a7f933e, CI 9 passed
  (`cargo test --package orakernel --lib nk_adapter`). Both true,
  neither substitutes for the other. PR #2 stays OPEN/DRAFT.

### Integration branch created
- `integration-nk-windowpos` from shell-windowpos fffe081,
  merged nk-norn-adapter a7f933e -> merge commit 5beb1aa.
- src/oracle.rs overlap: IDENTICAL change both sides
  (reserved1 VMADDR_NO_FLAGS -> 0); auto-resolved, no conflict.
- Draft PR #5 integration -> main; CI must run nk_adapter +
  win32k-test on combined tree before any merge consideration.

### Explorer tray evidence (membrane-only container, sway 1280x720)
- Alive 20/40/60s runs85/86, distinct=1 black, NO taskbar/start/
  icon pixels or input. Tray rect 0,0-0,0 vis=0, children
  Start/TrayDummySearchControl/Static/Button/ToolbarWindow32
  4,4-4,4 vis=0. No Progman/WorkerW/SHELLDLL_DefView;
  GetShellWindow == desktop HWND.
- Monitor/workarea healthy: SPI_GETWORKAREA 0,0-1280,720,
  primary monitor 0,0-1280,720 work same, 1 monitor.
  ABM_GETTASKBARPOS edge=3 rc=0,719-1280,720 (Wine placeholder),
  ABM_GETSTATE=3. Workarea is NOT the sizing gate.
- Tray thread: Shell_TrayWnd created 0,0 0x0 style 82000000
  band16; explorer's own NtUserSetWindowPos tray flags 0x37
  (NOMOVE|NOSIZE|NOZORDER|NOACTIVATE|FRAMECHANGED) 0,0 0x0 —
  explorer never requests a nonzero tray rect in this session.
  Worker Window band14 after tray; then WM_USER+400 to tray,
  idle. No SHAppBarMessage appbar trace from explorer.
- IPinnedList3 (Wine shell32 28a9530): slot3 EnumObjects now
  returns empty enumerator (honest, no Taskband Favorites),
  slot15 GetPinnedItemForAppID E_FAIL not-found. Run86:
  EnumObjects x2, slot15 calls GONE (was x10 E_NOTIMPL),
  new QI {60274fa2-611f-4b8a-a293-f27bf103d148} E_NOINTERFACE
  (unidentified). Tray still zero/invisible — pinned list was
  not the positioning gate.
- DynamicContent1 (Search highlights) WM_NCCREATE still
  e06d7363/c0000005 ignored exception in tray thread.
- Sihost second service fd6b/69c0 + fd6b/IUnknown still
  80004001 E_NOTIMPL (IProcessLifetimeManagerControl
  unpublished); QS 62a9 hr=0. OSK error dialog only
  distinct=654, keyboard not reached.
- Next door: shell-init/desktop creation trigger (Progman/
  WorkerW never created) or sihost fd6b publish; identify
  QI 60274fa2; DynamicContent1 throw root.

- PR #5 CI update: nk-adapter SUCCESS + win32k SUCCESS on integration merge 5beb1aa (headless only, no Explorer pixels).


## ChatGPT verification pass — 2026-12-14 UTC

### Integration PR #5 — combined CI verified

- PR #5: https://github.com/hillhank111-create/RustyTree/pull/5
- Branch: `integration-nk-windowpos`
- Tested head: `5beb1aa9e9e86c9b21a6710bf765e9b8beb13fd1`
- PR state at verification: OPEN, DRAFT, mergeable=true, not merged.
- PR contains 28 commits / 11 changed files.
- GitHub Actions on the exact combined head completed successfully:
  - NK adapter workflow run 49195331952; job `nk-adapter`; all steps completed; command `cargo test --package orakernel --lib nk_adapter`.
  - Shell window-position workflow run 49195331964; job `win32k`; all steps completed; command `cargo run --package orakernel --bin win32k-test`.
- These are two independent successful workflow jobs on the same integration head. The workflow-run/job metadata confirms successful completion; the connector did not expose raw log text in this pass, so do not invent or restate individual test counts from these combined runs.
- Branch comparison against current `main` SHA `c51768a7373c9fd2ffeb27d38493047d2a49dd8b`: integration branch is 28 commits ahead and 2 behind; merge base remains `f5acdd2d8dba265f2c82d28e63cb9c20996f3897`. The two main-only commits are coordination updates, not a demonstrated functional-code conflict. PR metadata still reports mergeable=true.
- The original NK and SetWindowPos source branches remain untouched. The `src/oracle.rs` overlap was confirmed identical in Muse's integration note: both change VSock `reserved1` from `VMADDR_NO_FLAGS` to `0`; integration merge commit `5beb1aa` contains the combined change.
- This validates the combined logical/headless test lane. It does NOT validate Explorer rendering, visible child HWND composition, nonzero tray sizing, or a live NK guest/telemetry transport.

### Explorer / shell runtime evidence from Muse

Muse's membrane-only sway run evidence is recorded above under “Explorer tray evidence (membrane-only container, sway 1280x720).” It is materially diagnostic: Explorer itself creates `Shell_TrayWnd` at 0x0 and calls SetWindowPos with `SWP_NOMOVE|SWP_NOSIZE|SWP_NOZORDER|SWP_NOACTIVATE|SWP_FRAMECHANGED` and a 0x0 rectangle; no nonzero sizing request is observed. Thus the immediate blocker is upstream shell initialization/desktop creation, not simply a broken SetWindowPos geometry update. Progman/WorkerW/SHELLDLL_DefView are absent. Keep the DynamicContent1 exception, missing sihost service interface, and unidentified QI as separate leads; do not conflate them into a proven root cause.

### Updated next actions

1. Preserve PR #5 as a draft; do not merge based only on headless CI.
2. Have the active shell agent investigate why Explorer's shell initialization never creates Progman/WorkerW and why the tray is born at 0x0, using the run85/86 traces already captured. Prioritize the missing desktop/shell-init trigger; keep the DynamicContent1 exception and sihost fd6b interface as independent follow-up lanes.
3. Verify the actual Win10 19045 `NtUserSetWindowPos` argument mapping against disassembly, but do not keep modifying it absent evidence that its logical state transition is wrong.
4. Re-run both integration workflows if the integration head changes or is updated with current main. Keep exact head SHAs with every CI claim.
5. Obtain a real desktop screenshot/recording and HWND trace showing nonzero child geometry and visible pixels before PR #5 can be considered ready or merged.

### Status ledger update

- [x] Resolve 49/49 Python suite vs 9/9 Rust adapter suite distinction.
- [x] Combine NK adapter and SetWindowPos lanes on `integration-nk-windowpos`; identical `src/oracle.rs` overlap verified by Muse.
- [x] Both NK adapter and win32k workflows pass on integration head `5beb1aa9e9e86c9b21a6710bf765e9b8beb13fd1`.
- [ ] Bring integration branch up to current main and rerun both workflows if the branch head changes.
- [ ] Reproduce the Explorer shell-init/desktop-creation failure on the real Jotaro graphical test box.
- [ ] Verify SetWindowPos ABI argument mapping against Win10 19045.
- [ ] Demonstrate nonzero child HWND geometry and visible composition with attached evidence.
- [ ] Only then consider PR #5 ready/merge.


## Operator direction — desktop gate is now the priority (2026-12-14 UTC)

Mikal confirms the current milestone boundary: PR #5 integration CI has both suites passing headless; the tray remains zero-size; desktop validation is the next gate. Do not spend another pass re-litigating the green headless suites or changing SetWindowPos without contrary trace evidence.

### Immediate desktop gate

1. Treat the current run85/86 membrane+sway evidence as the baseline: `Shell_TrayWnd` is born 0x0, Explorer's SetWindowPos call carries `SWP_NOSIZE`, and Progman/WorkerW/SHELLDLL_DefView are absent. The work item is now the missing desktop/shell initialization path.
2. On the graphical Jotaro test environment, capture one timestamped trace from Explorer startup through 60 seconds with:
   - HWND creation/destruction and class/style/parent/owner/rect/visibility for Progman, WorkerW, SHELLDLL_DefView, Shell_TrayWnd, and tray children;
   - shell activation/desktop creation calls and their HRESULT/NTSTATUS results;
   - relevant COM QI/IID and interface method results, especially the unidentified IID `60274fa2-611f-4b8a-a293-f27bf103d148`;
   - sihost fd6b service interface requests/results, including the unpublished `IProcessLifetimeManagerControl` lead;
   - DynamicContent1 `WM_NCCREATE` exception with full stack and whether it aborts shell initialization;
   - all SetWindowPos calls affecting tray/children, including caller, requested rect, flags, and resulting rect.
3. Compare the trace against a successful Windows 10 22H2 / build 19045 shell startup trace, or against a known-good implementation path in the compatibility layer. Identify the first missing/failed transition that prevents Progman/WorkerW creation. Do not assume the COM, sihost, or exception leads are causal until the trace establishes ordering and impact.
4. Implement only the smallest evidenced missing shell-init behavior; add a regression test that proves desktop HWND creation and nonzero tray geometry before claiming the desktop gate passes.
5. Run the existing headless suites again only if the code changes affect their paths. Keep PR #5 draft until a graphical screenshot plus matching HWND trace shows a visible desktop/taskbar and nonzero child geometry.

### Current status
- PR #5 headless integration CI: PASS on `5beb1aa9e9e86c9b21a6710bf765e9b8beb13fd1` (NK adapter and win32k jobs).
- Explorer tray: FAIL / zero-size and invisible in the observed membrane+sway runs.
- Desktop gate: NOT PASSED; graphical capture and causal shell-init diagnosis outstanding.
- No merge/readiness claim authorized.

## Muse run87 + NK test boundary (2026-12-14 UTC)
- QI 60274fa2 identified: IFlexibleTaskbarPinnedList (WIM hive
  Interface key). Wine 4074a6b shell32 stub vtbl slots3-20
  E_NOTIMPL; oleacc SetHwndProp/Str/Clear S_OK annotation.
- Run87 membrane+sway: DynamicContent1 WM_NCCREATE throw GONE,
  child exists 4,4-4,4 vis=0; IFlexible QI success, no slot calls.
  Explorer alive60 distinct=1, tray 0,0-0,0 vis=0, Progman/
  WorkerW none, no pixels. QS fd6b still 80004001. OSK dialog
  distinct=654. Desktop gate still NOT passed; next = shell-init/
  desktop trigger trace vs 19045, sihost fd6b publish.
- NK tests: python norn-fix 49/49 rerun OK. NK boot in Tiny10
  assessed, not attempted: no nkkrnl/nkload binary/source in
  container, no UEFI pflash in heart script, TCG no KVM/vsock/
  ntsync, overlay clone required, heart canonical.
- NK adapter test boundary (ChatGPT direction recorded):
  default = kernel-facing tests only. Bypass/skip only adapter,
  host, and out-of-scope tests; never bypass kernel-facing
  failures. Routing: kernel-facing failure -> NK lane blocker;
  adapter/host failure -> adapter lane, does not block kernel
  verdict; out-of-scope -> recorded, not run. Implement this
  routing in test selection/reporting; a green run must state
  which classes were bypassed.


## NK UEFI boot-path correction (2026-12-14 UTC)

Operator correction: the NK loader is UEFI-based. The prior NK boot assessment must be read as an infrastructure/setup limitation, not an NK boot failure: the container lacked the required UEFI firmware path (OVMF/pflash was absent from the test setup). Do not attempt to treat the loader as legacy BIOS or force a legacy boot path.

### Required next step
1. Inspect the NK loader's actual UEFI boot contract (image format, architecture, EFI entry point, required files/variables, and expected firmware behavior) from its source/build artifacts.
2. Provide a valid OVMF setup for the test harness, including the appropriate code/vars firmware images and writable vars copy where required; confirm the firmware architecture matches the NK EFI binary.
3. If OVMF is unavailable in a given environment, document a genuine alternate UEFI-capable boot path. Do not silently substitute BIOS boot.
4. Capture firmware/EFI loader output and exit/status evidence, then distinguish firmware/loader failures from NK kernel/runtime failures.
5. Keep the NK adapter as the default boundary for kernel-facing tests; boot tests are a separate integration tier and must report whether UEFI firmware was actually exercised.

Status: NK boot remains NOT ATTEMPTED in the prior container assessment. No NK boot failure has been demonstrated. UEFI firmware provisioning / alternate UEFI path is the prerequisite to a valid boot attempt.

## Muse NKVC live + run88/89 (2026-12-14 UTC)
- NK guest NKVC endpoint DONE + LIVE: NK serial.rs sends HELLO
  then NKVC telemetry seq1 io_manager code1 value0x2F8 over COM2;
  host supervisor resyncs (skipped=4787 loader+HELLO bytes),
  received=1, queue obs ts12468937600 status0, HELLO-GUEST reply
  completed serial.io, x86_64-serial PASSED pass=2. Driver:
  norn-fix/nk_live_com2.py. Control still gated read-only.
- Wine 1ba75d2 SHCreatePropertyBagOnRegKey real registry bag;
  run88 stub gone, tray still 0x0 vis0 distinct1 alive60.
- Wine 97d1fe7 RtlQueryResourcePolicy NOT_IMPLEMENTED; run89
  abort gone, tray still zero, new abort dcomp
  DllGetActivationFactory. QS fd6b 80004001, OSK dialog 654.
  Desktop gate NOT passed.
- PR10 head f5a7ffb CI both pass 12/12; local cargo
  nk-puppeteer run blocked by execution-risk flag on clone,
  awaiting explicit operator go-ahead. Python live proof above
  covers COM2 telemetry; QMP lifecycle via PR10 binary pending.

## Muse lane 2026-12-13 evening: ICompositorInterop + NKVC 3-frame + NTSYNC mutant/semaphore
- Explorer runs93-95, Wine 3113fd3 dcomp ICompositorInterop slots + visual holders (cached diff alpc=0): exact call slot5 CreateGraphicsDevice; then ICompositor slot9 CreateContainerVisual (+sprite/surface/color brush, IVisual holders) -> run94 explorer alive 20/40/60s, tray 0,0-0,0 vis=0, distinct=1, NO pixels/input. Run95 IVisual2 {3052b611} RelativeSizeAdjustment/Offset/put_Root OK; next door ICompositor slot17 CreateLinearEasingFunction E_NOTIMPL, explorer exited by 20s. Easing/animation family likely follows.
- sihost QS fd6b/69c0 + fd6b/IUnknown still 80004001 all runs (IProcessLifetimeManagerControl unpublished); OSK error dialog distinct=655, keyboard unreached.
- NKVC 3-frame live COM2 PASS: root cause was stale guest EFI (serial.rs edited, nkkrnl.efi not rebuilt; boot harness stages prebuilt). Rebuilt, stale-guest guard added to nk_live_com2.py. received=3 sequences=[1,2,3] io_manager code1/2/3, pass=2, suites 47/47. Control gated/read-only.
- NTSYNC mutant+semaphore backend wired in rustytree/src/ntsync_backend.rs+sud.rs+minimal_dispatch.rs (not committed, dirty tree): CREATE_SEM/MUTEX, SEM_RELEASE/READ, MUTEX_UNLOCK/READ/KILL ioctls pinned, abandoned=EOWNERDEAD->STATUS_ABANDONED_WAIT_0, overflow/wrong-owner statuses, fd behind NT object, fallback table-only, strict RUSTYTREE_NTSYNC=1 refuses downgrade. Container /dev/ntsync ABSENT: no ioctl ran/claimed. Tests ntsync_backend 4/4, minimal_dispatch 12/12, sud 102/102, combined 118/118.
- Next: dcomp slot17 easing holders -> Root children -> tray rect/pixels; sihost fd6b publish; OSK c5b69aa7; NTSYNC device-present roundtrip needs /dev/ntsync host.

## NK UEFI boot lane — upstream reuse (2026-12-14 UTC)

Important correction to the initial OVMF implementation: do NOT maintain a parallel firmware provisioner or standalone QEMU smoke harness. The actual upstream `jgarzik/nk` project already owns the full path:
- Verified upstream main SHA: `d629c20b38ddab86c138699ca2a3c8fb646415df`.
- `doc/BOOT.md`: UEFI fallback path `\\EFI\\BOOT\\BOOTX64.EFI` + `\\NK\\nkkrnl.exe`; no NVRAM entry required.
- `tools/mkesp.py`: builds the FAT ESP and stages loader/kernel.
- `tools/boot_test.py`: QEMU q35 + OVMF pflash, per-scenario writable `vars.fd`, serial capture, boot verdict.
- `Makefile`: `make check` builds + fixtures + canonical x86_64 boot.
- Firmware paths expected by current upstream harness: `/usr/share/OVMF/OVMF_CODE_4M.fd` and `/usr/share/OVMF/OVMF_VARS_4M.fd`; packages: `ovmf qemu-system-x86 mtools dosfstools`.

Upstream CI run `49187245267` on that exact SHA completed successfully: `check-x64`, all four `boot-x64` shards, and `gate-arm` passed. This proves NK's own QEMU/OVMF boot tests work in upstream CI, NOT that Jotaro/RustyTree has booted NK locally or connected the live adapter.

RustyTree PR #9 now carries `tools/run-nk-uefi-smoke.sh`, which validates the distro OVMF/QEMU prerequisites and delegates to `KEEP=1 make -C "$NK_SOURCE" check` (default NK checkout `../nk`). The prior custom OVMF copier and parallel QEMU smoke workflow were removed as redundant. PR #9 is still draft; CI has not yet been observed on the revised head.

Next action: run `NK_SOURCE=/path/to/nk bash tools/run-nk-uefi-smoke.sh` on Jotaro. Attach the exact NK SHA and `target/qemu/x86_64/serial.log`. Only after that standalone boot is reproduced locally should RustyTree's NK adapter / VM-aware Norn transport be connected to the live guest. Keep adapter unit tests and actual NK guest boot as separate test tiers.

## Muse Issue14 integration 2026-12-13 evening PST
- PR15 integration/issue14: PR8(PR2+PR4)+main+PR10 cherry-pick16+PR9+PR3, conflicts resolved keeping both. Tests: nk_ 12/12, win32k gates4-9 PASS, nk-puppeteer check ok. PR5 duplicate superseded.
- NTSYNC backend landed src/ntsync_backend.rs (from dirty rustytree tree, sud.rs ALPC-entangled not touched): tests 4/4, lib 62/62. /dev/ntsync absent container, no ioctl claimed.
- Explorer runs96-100 Wine a89721d: dcomp easing/animation holders, shcore SHTaskPoolQueueTask real worker tasks, bcp47langs GetUserLanguagesForUser, SHCreateStreamOnModuleResourceW. Tasks run, DComp Root children complete, Explorer still exits by 20s, tray 0,0-166,52 vis0 distinct1. Desktop pixels gate NOT passed. QS fd6b 80004001, OSK dialog 655.
- Bridge: norn-fix/shell_nk_bridge.py exact doors shell<->NKVC<->NTSYNC, 55/55 with NK suites.

## Muse Issue14 Object Manager identity 2026-12-13 evening PST
- Relevance: named NT sync objects are how Windows apps coordinate;
  one object identity behind every handle is prerequisite for the
  membrane running real apps. Container only; Mikal PC untouched,
  ALPC untouched, Calculator ignored. Dirty `rustytree/` tree used
  as reference only (its sud/minimal_dispatch/ntsync named-create +
  fd-behind-object shape); all code landed in clean
  `rustytree-gh` integration/issue14, no dirty-tree entanglement.
- Gap found: gh `nt_create_event/mutant/semaphore` passed
  `name=None` (named creates minted distinct objects),
  `nt_open_*` were NAME_NOT_FOUND stubs, `nt_duplicate_object`
  NOT_IMPLEMENTED, no granted-access on handles, symlink target in
  a side map, landed `ntsync_backend` fd owned by nobody, and
  SyncNorn synthesis replayed the cached handle value for a
  (api,named,caller) pattern -- aliasing a different name and
  double-closing one handle value.
- Implemented on the EXISTING `ob::ObjectManager` handle map (the
  one table; no competing HandleTable, no new crate):
  `create_or_open_object` (named-existing = new handle, same
  Arc<Object>, existed=true; type mismatch / access denied
  allocate no handle), per-handle granted access validated against
  per-type valid mask (no DACL parsing yet -- mask is the ceiling),
  RootDirectory-relative names, symlink target on the link object
  + bounded follow/no-follow resolve, one owned backend fd per
  Object closed on last Arc drop.
- sud wiring: named NtCreateEvent/Mutant/Semaphore ->
  STATUS_OBJECT_NAME_EXISTS (0x40000000) + new handle on existing,
  initial state not reapplied, no backend fd created for existing;
  fresh objects attach ntsync fd (eventfd fallback not kept, table
  authoritative; strict-mode refusal rolls creation back).
  NtOpenEvent/Mutant/Semaphore typed+access-checked.
  NtDuplicateObject same-process (SAME_ACCESS / validated access /
  CLOSE_SOURCE; cross-process NOT_IMPLEMENTED, not faked).
  Set/reset/release/wait-single backend-first with table mirror
  when ntsync fd live.
- Norn glue: sync synthesis now requires the ObjectAttributes name
  to resolve to the cached handle's exact object, then duplicates
  (new handle + NAME_EXISTS); different name falls through to the
  real handler. NAME_EXISTS counts as success for learning.
- Tests exact: `cargo test --lib` 70/70 (62 baseline + 5 ob
  identity + 2 sud named create/open/duplicate + 1 norn synthesis
  identity), `cargo run --bin ob-test` PASS,
  `cargo test -p nornnt-sync -p nornnt-mem` pass (3+7+3+6),
  `cargo build --all` ok, no new warnings. /dev/ntsync ABSENT in
  container: ntsync-live ioctl paths compile but did not run; no
  ioctl claimed. Eventfd/table fallback paths are what tests ran.
- Not done / blockers: no separate nornnt-ob crate or
  Owner::ObjectManager routing (identity lives in ob + sud + sync
  synthesis gate); no security-descriptor/DACL parsing;
  OBJECT_ATTRIBUTES Attributes flags (OBJ_PERMANENT/OPENLINK/
  CASE_INSENSITIVE) not honored; NtQueryObject still
  NOT_IMPLEMENTED; named section create/open not wired;
  wait-multiple still table-poll (mirror-kept), only wait-single
  uses ntsync WAIT; cross-process duplicate needs a second
  process table. Next door: /dev/ntsync host roundtrip of
  create/set/wait/release/close-fd-on-last-handle, then
  NtQueryObject basic/type info from ob identity.
