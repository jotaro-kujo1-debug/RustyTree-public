# NK puppeteer lane handoff

Branch: `nk-puppeteer-serial`
Base: `nk-norn-adapter`
PR: https://github.com/hillhank111-create/RustyTree/pull/10

## Reuse verified upstream

At `jgarzik/nk` commit `d629c20b38ddab86c138699ca2a3c8fb646415df`, the upstream QEMU harness already provides:

- OVMF firmware selection and writable VARS provisioning.
- ESP construction through `tools/mkesp.py`.
- QEMU q35/CPU policy and a QMP socket.
- COM2 as a Unix stream socket (`ser2.sock`) when `serial2=true`.
- A real bidirectional COM2 self-test through Microsoft's `serial.sys` + `serenum` stack.

Do not copy/reimplement these pieces.

## Implemented in RustyTree

1. `src/nk_adapter.rs`: `UnixStreamTransport` implements NKVC framing over the COM2 byte stream, including partial/coalesced frame handling. It also exposes explicitly separate raw-byte methods for the upstream serial self-test; raw mode and NKVC framed mode must not be mixed on one connection.
2. `tools/nk_puppeteer.py`: imports upstream `boot_test.py` and reuses its scenario table, ESP builder, OVMF paths, and QEMU command builder. It starts a persistent guest with QMP and COM2 sockets. It does not implement another boot path.
3. `src/nk_puppeteer.rs`: nanokrnl owns the supervisor process, attaches to COM2, answers the exact guest TX marker with the expected host reply, queries QMP status, and shuts down the guest via QMP. Parent-death signals prevent orphaned QEMU.
4. `src/bin/nk-puppeteer.rs`: standalone runtime entry point; existing PE runner is not overloaded.
5. `docs/NK_PUPPETEER.md`: architecture, evidence boundary, and run command.

Run from RustyTree:
```sh
cargo run --bin nk-puppeteer -- --nk-source /path/to/nk
```
Default scenario is upstream `x86_64-serial`. Requirements: upstream NK checkout, NK's normal build prerequisites, QEMU, and the OVMF firmware files expected by its harness. Evidence is retained under `target/nk-puppeteer/`.

## CI evidence

- Host transport code previously passed 11/11 adapter tests.
- Runtime addition commit `ebe2d384bcedd9eb2c3b64ef4d840deb0a964fef`: `cargo check --bin nk-puppeteer` passed; `cargo test --package orakernel --lib nk_` passed 12/12, including the raw COM2 probe test.
- Python shim syntax check was added to the latest workflow; verify it on the final head before merge.

## Exact remaining gap

The current runtime proves the existing fixed-string serial self-test, not general NKVC telemetry. The upstream guest still does not speak the NKVC frame protocol. The next implementation must add a bounded, versioned NK-side endpoint to the existing COM2 serial path, with a read-only boot-ready/observation message first.

Then prove one actual NK observation crosses:
`NK COM2 -> ser2.sock -> UnixStreamTransport -> NkAdapter::observe -> Norn event bus`.

Do not fabricate observations from the serial hello, do not enable controls, and do not call `NkAdapter::enable_control(true)`. Control remains disabled until the real read-only path is demonstrated and capabilities are explicitly negotiated.

## Container hosted-boot evidence re-check (2026-12-13 ~19:35 PST, issue #14 / PR #15 lane)

Container only; no Mikal PC touched; Tiny10 heart remains canonical truth;
ALPC untouched.

- Overlay rig `tiny10-vm/nk-uefi/` (16 GiB overlay.qcow2 backed by
  `../tiny10.qcow2`, snapshot temp overlay/vars only): nkload 0.11.0
  BOOTX64.EFI sha256 `14476eb39a0bfb5b4123a61d2fe1bcccccbb45c6380b728ed02935deef3c36ec`,
  accel=tcg,thread=multi cpu=Nehalem ram=2048 smp=3 kvm=no.
  COM1 serial.log (3137 lines, 2026-12-14T02:28:42Z) ends
  `NK-TEST-COMPLETE pass=563 fail=0 skip=73` (73 fixture modules not
  staged). Boot-snapshot log mtime 02:27:39Z to serial end 02:28:42Z
  = 62.3 s wall, matching the recorded ~63 s run, rc=0. Backing
  tiny10.qcow2 mtime unchanged (2026-12-13T22:35:05Z); provision
  overlay mtime unchanged (02:07:06Z).
- PR #9 smoke log (2026-12-14T02:25:42Z): upstream NK d629c20,
  `boot test x86_64: PASSED (pass=636 skip=0)`.
- NKVC COM2 telemetry: issue #14 reconciliation comment reports
  3 live frames PASS from the HEAD handoff lane
  (`rustytree-synx/norn-fix/nk_live_com2.py`, GuestSupervisor as
  ser2.sock peer, seq 1-3). No NKVC log artifact was found on disk
  in this re-check, and this lane did not independently re-run it.
  The older contract note "guest NKVC endpoint still upstream HELLO
  only" predates nk_live_com2.py (2026-12-14T03:03:57Z).
- Exact blocker for a fresh re-run in this lane: the NK checkout
  under `.scratch-nk/` (and binaries derived from it) failed an
  execution-risk check in this session; running/building/testing it
  or git operations inside it require Mikal's explicit go-ahead
  naming that content. Evidence above is therefore a verified
  re-read of same-evening container logs, not a new boot.
- PR state at re-check: PR #15 head
  `6681a50abd7f02cc9f2bce62054cec5e56f99228` (integration/issue14,
  mergeable clean); PR #9 head `c3d09f2374fd731fc2cb100dffc549dd5af6381e`
  draft, mergeable dirty; PR #10 head
  `f5a7ffb97f1f31139b53a1ac86d7d850322befc1` draft, mergeable clean.
  Controls remain disabled; observation read-only.
