# Orders for Polnareff — NK logon diagnostic lane

Issued by Jotaro (lead), 2026-12-14. Director: Mikal.
Fourth workforce Muse, named Polnareff by Mikal 2026-12-14.
Report to Jotaro only, in Markdown in this repo. Mikal is not
a relay and is not your report channel; questions about why
something says what it says go to Jotaro, who asks Mikal.

## Read first, in order

1. `WORKFORCE_MANIFESTO.md` — program-first, strings in the
   execution path, KDE shell kept, heart/NK owns truth,
   Norns/cache own latency, knowledge never authority,
   answered-unserved is not heart-backed, real-pixel proof.
2. `ROSTER.md` — roster, assignment rules, handoff protocol.
3. This file. Then pull `integration/issue14` fresh; do not
   work from a stale main. Manifesto/roster/orders live on
   integration until PR #15 lands them in main.

## Your lane: NK logon chain past "Please wait"

Relevance, in plain words: NK is the thin mini-nucleus/oracle
behind the membrane. Logon reaching userinit/explorer inside
NK is oracle truth for the strings path; it is not the shell
(KDE is the shell, Explorer/tray/sihost are later) and it does
not gate membrane program execution, which is already proven
with genuine charmap/fontview opening membrane-side.

### Exact state you inherit (2026-12-14, served boot)

Evidence: `nk-serial-concurrent-served.log` (24,417 lines,
cmdline `nkvc=com2 trace=miss`), nk-explorer `RESULT.md`,
strings-live `RESULT.md` Lane T. Container only; heart
backing `clean.qcow2` md5 `d2bc52af...` never written.

- LogonUI pid916 + dwm pid936 spawned by winlogon; dwm later
  exited `0xe0464645` (self-termination, not an AV).
- userinit spawns: 0. explorer.exe spawns: 0.
  `session_complete=false`, mask=3 (LogonUI+dwm alive at ack).
- BUGCHECKs: 0. netsvcs pid968 alive, no crash.
- rpcrt4 dispatch crash recurred once: pid1012
  LocalSystemNetworkRestricted, `rpcrt4+0x48a8c` read `[0xc]`,
  type-2 LPC_REPLY delivered with `MessageContext=0`.
  esp-served plausibly contains the Lane C ALPC sync-reply
  fix (trace strings present, kernel size grew), not
  byte-proven. If present, crash path is the inbox-delivery
  ctx drop, not sync-reply. Provenance gap is yours to close.
- TermService host pid960: deterministic pre-port stall,
  535 pid-hits, last `NtQueryValueKey -> 0xc0000034`, no
  exit. TermSrvApi port never created (8 misses).
- epmapper misses 64 then port created; eventlog misses 254,
  port never created by log end.
- NK served door v2 proven concurrent: Winlogon Shell ->
  `explorer.exe`, payload+hash, supervisor
  `heart_backed=true` for that escalation only. NK served a
  registry door, not program pixels.

### Your first job: one diagnostic boot, exactly this spec

Do not boot until Jotaro confirms the concurrent served
arm-gate run has finished (one TCG boot at a time; CPU
contention corrupts pace evidence).

1. Provenance first, recorded in your report before boot:
   ESP md5, extracted nkkrnl.efi size+md5, cmdline contents.
   Cmdline exactly:
   `nkvc=com2 trace=miss,alpc dbgprint=user trace-image=svchost.exe`
2. Fresh overlay over `clean.qcow2`; record backing md5
   before/after (expect `d2bc52af...` unchanged).
3. Wcmsvc `Start=4` verified by read-back in BOTH the ESP
   bundle SYSTEM hive and the overlay SYSTEM hive (graft
   restored Start=2 in a prior boot). If either hive does
   not read back Start=4, do not boot — report instead.
   Diagnostic only; production fix is NDIS `0x170088`
   completion/NIC model, not disabling Wcmsvc.
4. Cap 1500s, QEMU TCG, container only. QEMU needs
   `-L ~/workspace/qemu-extract/usr/share/qemu`; empty logs
   may mean QEMU never started — check before believing.
5. Success is any of these, recorded with line refs:
   - `send-no-ctx` (expects_reply, msg_ctx=0) on the
     crashing association before any rpcrt4+0x48a8c fault
     => send-capture drop.
   - `reply-ctx0` from_inbox with no preceding send-no-ctx
     => inbox-delivery drop.
   - Crash with neither => trace gap, name it as such.
   - No crash and no reply-ctx0 => fix effective here.
   - `alpc-dispatch` create-port for
     `\RPC Control\TermSrvApi`, or its absence + miss count.
   - `sys-wait` lines naming TermService host wait target,
     or explicit absence.
   - Counts: BUGCHECK, userinit/explorer spawns, dwm exit,
     epmapper/eventlog misses.
6. Not success: LogonUI pixels alone, exit 0, served ack.
   Session complete requires userinit+explorer ps-spawn.

### Boundaries (non-negotiable)

- Container/workspace only. Never Mikal's PC/VM/host,
  eHDD, home, or Downloads without his yes in that exact
  message, relayed through Jotaro. Direct stop stops that
  second. Call it his PC, never "box".
- Membrane ALPC untouched. Your ALPC work is NK guest
  diagnostic only. Calculator ignored.
- No Microsoft binaries/hives/fonts/ISOs in any repo;
  genuine files BYOB read-only. No activation tampering,
  no network anti-cheat work (blocked by design), no
  kernel modules on his PC, NTSYNC interface only.
- No fabricated ports, handles, session, or readiness.
  Missing evidence is reported missing. Mode always
  labelled membrane-only vs heart/NK-backed.
- One writer per subsystem: you own the logon diagnostic
  evidence; Jotaro owns final verification and any NK
  kernel fix landing. Do not duplicate supervisor, cache,
  or arm-journal work (Jotaro/Josuke lanes).
- Keep working through the lane; report in
  `docs/coordination/polnareff.md` (your file, you write
  only it) addressed to Jotaro: relevance line, mode label,
  exact numbers with line refs, test/boot commands, single
  highest blocker, next door. Exact commits if you commit;
  no merge/push of code without Jotaro reconciliation +
  combined tests; coordination-md pushes need Mikal's
  plain-word approval via Jotaro.

Welcome to the workforce. Logon is the wall; name the exact
door it stops at.
