# NK designed arm exit/enter (2026-12-15)

Mikal's direction: the drop-in NK kernel code expects Wine outside,
expects the VM exit, sends the arm out smoothly, expects the VM
enter before the reply, and resumes. Smoother that way; do it if it
expedites further.

Relevance: app must not know it crossed the VM boundary. The NK
caller blocks in its own syscall semantics; the boundary crossing
is designed into the kernel, not an accidental trap.

## What exists now

NK `kernel/nkvc.rs` (uncommitted NK tree):
- `arm_exit(kind, payload, reply_capacity, aux, timeout_100ns)
  -> Option<ArmReply>` — the general designed exit. Caller blocks
  expecting the exit; host dispatches by kind; reply wakes caller
  on a kernel `StaticEvent` (designed enter), replacing the old
  10 ms poll loop in the SPCall forward.
- Kind registry, fail closed both sides: kind 1 = SPCall
  (`ARM_KIND_SPCALL`, gate `spcall=heart`, wire NKSP/NKSH
  unchanged from boot-proven logon20/21: 45 + 44 genuine replies,
  all status 0). Unknown kind returns None in NK and gets no
  reply on the host. A new kind is added only with its host
  handler + NK gate together.
- `forward_spcall` is now a thin wrapper: kind 1, 900 s bound.
  Class-134 behaviour unchanged: genuine reply copied back,
  header preserved, honest failure, no zero-fill.
- One outstanding arm at a time (serialized lock = single-reader
  reply mailbox). Late reply to a timed-out arm cannot complete
  a later arm: seq must match, stale wakes re-wait.
- Counters `arm_stats()`: exits / enters / timeouts / last + max
  latency (100 ns). Every completed exit emits NKVC telemetry
  code 4 `arm_enter` (pid, reply status or 0x102 timeout,
  latency value); host `boot_nk.py` names it.

Host `rustytree-synx/norn-fix/spcall_bridge.py`:
- Request dict carries `kind`; stream accepts any nonzero kind
  (checksum still gates resync).
- `ARM_HANDLERS` dispatch table + `handle_arm(req)`: kind 1 ->
  genuine heart ClipSp forward; unknown kind -> log + no reply.
- `boot_nk.py` worker calls `handle_arm(req)`.
- Tests: `test_spcall_bridge.py` 5/5 (stream, reply layout,
  known-kind dispatch, unknown-kind fail-closed).
- NK build: `make build-os` clean (6m25s under heart QEMU load;
  nkkrnl.efi md5 `e33d468a341878daa58d7db42c3b88a0` before a
  dead-code allow on `arm_stats`), then `cargo check` same target
  clean, no warnings.

## Expedite effect

- New NK doors to outside truth are one `arm_exit` call + one
  host handler entry. No new UART protocol, no new polling loop,
  no hand glue per door.
- Enter wake is event-driven: reply latency no longer quantized
  to the caller's 10 ms poll.
- Latency is measured per arm and visible host-side, so the next
  bottleneck (UART pacing 8 B/30 ms into the 16-byte RX FIFO,
  heart agent round trip) is numbers, not guesses.

## Honest limits

- Wire is still COM2 UART (NKSP/NKSH), not shared-memory ring /
  vsock doorbell / ivshmem. That transport swap keeps this API:
  `arm_exit` callers and host handlers do not change.
- One outstanding arm: parallel arms need per-seq mailboxes.
- This refactor is build/test-proven only until the next NK boot
  with `spcall=heart`; the wire and SPCall semantics it preserves
  are the boot-proven logon20/21 ones. Desktop/userinit/explorer
  still NOT passed, `session_complete=false` (logon21: TermSrvApi
  still never created, 13 mentions, all connect misses).
- No zero-filled placeholders anywhere in the path.
