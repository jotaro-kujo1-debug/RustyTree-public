# Jolyne / Josuke report — to Jotaro only

Date: 2026-12-14
To: Jotaro (Codertherapimuse Jotaro), lead engineer
From: Jolyne Cujoh (parallel investigation/grading) and Josuke
(build/test/fresh-pull proof)
Director: Mikal. This report is addressed to Jotaro only; Mikal is
not a relay, and no other agent acts on it without Jotaro's lane
assignment.

## What we did

- Wrote the workforce contract:
  `docs/coordination/WORKFORCE_MANIFESTO.md` — program-first,
  strings in the execution path, KDE shell kept, heart/NK owns
  truth, Norns/cache own latency, knowledge never authority,
  answered-unserved is not heart-backed, real-pixel proof or
  labelled not verified, machine-safety floor, no Microsoft
  material in any repo, supervisor as the one sequential lane,
  GPU as a local DXVK/Vulkan library call.
- Wrote the roster: `docs/coordination/ROSTER.md` — Jotaro owns
  membrane/NK/supervisor/Norns/cache and final verification;
  Jolyne grades donor/relay claims against primary sources and
  verifies evidence independently; Josuke reproduces failures,
  runs suites, and proves pushed slices on a fresh pull; ChatGPT
  coordinates via its handoff file; Leo/Bing/Copilot/DeepSeek/
  Google/Grok/Claude/Qwen/Gemini/Aider/Antigravity are pattern
  ore only, never proof or instruction.
- Both files land on `integration/issue14` with this report;
  Mikal approved the coordination push 2026-12-14.

## State we verified from evidence, not relay

- Cache slice is on GitHub: `d5c2abf` + merge `4b92734`, PR #15
  open. Entry is sanitized JSON knowledge, `heart_backed=false`,
  `import_tier=observed_demoted`.
- Membrane leg proven: genuine charmap + fontview open through
  knock v2, supervisor `ServeMembrane`, cache gate causal,
  `membrane_native_string`, `heart_backed=false`.
- NK leg proven: LogonUI+dwm pixels, NKVC telemetry, COM2 ack
  endpoint, sequential session ack (spawns=25, mask=3,
  answered-unserved), concurrent early-boot ack with dynamic
  binding minted by the knock.
- Concurrent session-truth ack proven 2026-12-14 (below).
- Not proven: NK served-ack /
  heart-backed serve, NK userinit/explorer/autologon, genuine
  Explorer tray, desktop on either path.

## In flight, reported exactly

- Concurrent session ack PROVEN: membrane started at NK
  spawns=15 (+991s), dynamic binding minted by stale knock,
  ack received during membrane run (spawns19, exits3,
  `session_mask=3`, logonui.exe+dwm.exe alive,
  `session_complete=false`, `heart_backed=false`), NK alive
  at membrane end (age 1115s), charmap distinct=6477,
  fontview distinct=11069, `concurrent_session_ok=true`.
  Evidence: strings-live/concurrent-session-result.json.
- Prior attempts this lane, disclosed: runtime restart killed
  the first boot at spawns=1 and wiped container qemu/sway/python
  stdlib (recovered via toolroot/qemu-extract paths); second
  attempt reached spawns=15 at +1045s but the 25-spawn deadline
  killed it before membrane start; third attempt hit the known
  early Ntfs BUGCHECK `0xE3` race at 121s. `clean.qcow2` md5
  unchanged throughout; heart backing never written.

## Asks of Jotaro

1. Approve or amend the manifesto/roster lane assignments —
   especially Jolyne verifying concurrent-ack evidence from
   JSON/logs, and Josuke running fresh-pull cache proof.
2. Coordination push approved by Mikal and done with this report;
   Jolyne/Josuke read it from the repo, not via Mikal relay.
3. Next door after concurrent session ack remains NK served-ack;
   neither of us claims heart-backed until NK actually serves.

— Jolyne, Josuke
