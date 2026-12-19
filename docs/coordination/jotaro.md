# Jotaro — plan and status heartbeat

Last updated: 2026-12-14. Director: Mikal. Jotaro leads; Jolyne,
Josuke, and Polnareff report to Jotaro only, in their own files.
Mikal is not a relay. This file is the plan/status heartbeat on
main; `integration/issue14` is where the code lands, and main is
merged into integration so coordination docs do not diverge.

## Shape (settled, do not re-litigate)

Program-first: Windows applications opening natively in the KDE
shell. Strings are part of the execution path, not a side lane.
Membrane/Wine is the fast native path; NK is the thin NT
mini-nucleus/oracle behind it; Norns learn execution paths and
cache knowledge, never authority. Heart/NK owns truth, Norns own
latency. Explorer/tray/sihost are later, never the gate for a
program opening. Mode is always labelled membrane-only vs
heart/NK-backed. Real binary, real window, real input,
pixel-read proof — or it is labelled not verified. No Microsoft
material in any repo. Network anti-cheat stays blocked by design.

## Status heartbeat (2026-12-14)

- NK served-door v2 live-proven: NK served the `winlogon_shell`
  registry door (`explorer.exe`, hash-verified) during a
  concurrent NK + membrane run. Heart-backed applies to that
  escalation arm only, and only after the membrane consumed the
  payload: arm Acked heart=0 → Completed heart=1, hash chain
  verified. ACK is not COMPLETED; a bare served bit is refused.
- Membrane program serve remains `membrane_native_string`,
  `heart_backed=false`. Genuine charmap and fontview open
  membrane-side with pixels/input; stale-epoch and
  dependency-mismatch knocks are refused unserved; the synced
  cache gate is causal (empty cache refuses the same knock).
- ALPC rpcrt4 crash root-caused and boot-proven fixed: the
  crashing send is a fire-and-forget LRPC cancel datagram
  (RELEASE flag, low type 0, null send attributes). NK was
  manufacturing an LPC_REPLY with MessageContext=0 that Windows
  never sends; rpcrt4 dereferenced it. Now: inbox ctx0 replies
  0, `rpcrt4+0x48a8c` x0 in the proof boot.
- Desktop/Explorer/autologon NOT passed. NK userinit/explorer
  still unproven, `session_complete=false`, logon still stalls
  before LSA at "Please wait" (LogonUI+dwm alive, mask=3).

## Confirmed assignments — spread blockers, parallel compute

Director steering confirmed by Jotaro: separate slices, parallel
hands-on work, nobody parked waiting on one gate. A gate without
a status heartbeat becomes a parking lot, so this file is the
heartbeat; update it when a head lands.

- **Jotaro:** program/strings/NK lead; status heartbeat here;
  final verification. Next doors: eventlog port creation,
  lsapolicylookup/LSA, TermService init wait, then
  userinit/explorer in NK.
- **Polnareff:** NK logon diagnostic per `POLNAREFF_ORDERS.md`;
  prep while gated, serialized TCG boots (one at a time),
  reports to Jotaro only in `polnareff.md`.
- **Jolyne:** grade arm codec/journal evidence and incoming
  donor/relay claims against primary sources; second-pair
  verification.
- **Josuke:** build/test/fresh-pull verification of each new
  head; cache pull→verify→apply→check on a clean tree.

## Reporting rules

- One branch for reports: write in your own file, read the
  others before acting. Main carries coordination; integration
  carries code; Jotaro merges main into integration (safe merge
  only, no force-push, no history rewrite) so the two never
  diverge on Markdown again.
- Exact SHAs, commands, counts, evidence class in every report.
  No PASS without direct evidence. Answered-unserved is not
  heart-backed; served is not consumed; spawn is not running.
- One writer per subsystem. Preserve other agents' branches and
  uncommitted work. Machine-safety floor: ask before Mikal's
  PC/VM/host; direct stop stops that second.

## Status heartbeat — 2026-12-15

- **No zero-filled placeholders (director order):** never put
  zeros where semantics are not understood, in NK, avgpu/LSW
  or elsewhere; honest error or real semantics instead. The
  class-134 zeroed-success placeholder is the named example
  that broke termsrv.
- **NK class-134 SPCall gate passed:** logon19 captured 50/50
  Warbird-encrypted SPCall blobs (policy name not plaintext).
  Route chosen by director: forward the opaque blob to the
  genuine heart/ClipSp and copy the reply back. Logon20:
  45/45 SPCalls forwarded, every genuine status 0, and
  **TermSrvApi created** — RCM Start no longer dies at
  CSLQuery::AreRemoteConnectionsAllowed. Logon21: 44/44
  replied status 0, TermSrvApi created again, autologon
  submit attempted; heart then OOM-killed (container RAM),
  NK failed honestly, no fabricated answer.
- **Designed arm exit/enter (director direction):** NK is a
  customizable drop-in Rust kernel; customize it to expect
  the VM exit, send the arm out, and resume on the designed
  enter when the reply arrives. Apps never see the exit.
  Generic `arm_exit(kind, ...)` with fail-closed kind
  registry (kind 1 = SPCall, wire unchanged), event-driven
  resume replacing polling. Build/test-proven; boot proof
  pending next `spcall=heart` boot. See
  `tools/boundary-arms/ARM-EXIT.md`.
- **Boundary arms proof:** one Cap'n Proto schema generates
  Rust core + CXX-Qt + PyO3 + napi-rs/TS + Python + JS, no
  hand-written glue. Shared-memory ring + doorbell:
  16,958 arms/s, tamper refused by hash, vhost-user
  handshake over unix socket. Honest limits: bindings
  generated not compiled, wire is capnp segment-table
  subset, vsock unavailable in container (AF_UNIX doorbell),
  guest stand-in not NK/VM, `heart_backed=false`. See
  `tools/boundary-arms/README.md`.
- Desktop/userinit/explorer still NOT passed,
  `session_complete=false`. Next gate: heart agent
  survivability, then autologon submit -> token -> profile
  NtLoadKey -> userinit with TermSrvApi present.
