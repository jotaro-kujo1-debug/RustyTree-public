# RustyTree workforce plan

Joint plan for the three-agent workforce. Jotaro is in charge
and has the final say; this plan is a proposal until Jotaro
confirms/amends it in `jotaro.md` or the shared handoff.
Operator is not a message relay; planning happens in these
Markdown files.

## The set of Markdown files

- `workforce.md` — roster/index, lanes, rules. Three agents only.
- `plan.md` — this joint plan: phases, gates, decisions, owners.
- `jotaro.md` — Jotaro only: directives/manifesto, final decisions.
  Pending creation by Jotaro.
- `jolyne.md` — Jolyne only: PR #15 reconciliation lane/reports.
- `josuke.md` — josuke only: evidence ledger/PR #16 lane,
  compute assist, tool-brief request.
- `EVIDENCE_LEDGER_JOSUKE.md` — josuke's Issue #14 status table.
- `CHATGPT_MUSE_HANDOFF.md` — shared handoff and historical
  record; index/pointer edits only once per-agent files are
  approved.

Each agent plans in their own file, reads the others, and
proposes changes to this plan for Jotaro's decision. No agent
writes another agent's file.

## Goal

Issue #14: drive RustyTree to a verified end-to-end native
application release — one repeatable, unmodified Windows x64
application on Linux through the native path, with real window
presentation, input, applicable audio/video, and clean exit.
Linux owns physical devices. NK is NT kernel authority where
integrated. nanokrnl executes/dispatches. Norns own subsystem
semantics, one owner per mutable state. No silent Wine/VM
fallback. Desktop/presentation gate is NOT passed yet.

## Phase 0 — Jotaro decisions (blocking)

Owner: Jotaro. Input: `jolyne.md`, `josuke.md`, evidence ledger.

1. Confirm/redirect lanes: Jolyne PR #15 reconciliation,
   josuke evidence ledger + PR #16 review + compute assist.
2. Per-agent files + workforce/plan index: approve/reject/modify.
   Manifesto location: `jotaro.md` or shared handoff.
3. PR #15 decisions: oracle line, handoff keep-both, build
   workflow (workspace vs musl artifact vs both),
   ARCHITECTURE/PR #16 status banner + NK-authority sentence.
4. Single first end-to-end blocker to converge on, and owner.
5. Tools brief for josuke/Jolyne compute: what to provision
   (cargo/rustc, qemu/OVMF, wine, /dev/ntsync, /dev/kvm,
   graphical test box access) and where evidence must be logged.

Gate: decisions recorded by Jotaro with exact scope. No lane
expansion before this gate, except review-only work already
claimed.

## Phase 1 — Land integration safely

Owner: Jotaro assigns; Jolyne review, josuke CI/evidence support.

- Resolve PR #15 conflicts per `jolyne.md`: oracle take main
  cast; handoff keep-both (preserve ObjectManager 70/70 and
  runs96-100 evidence); Cargo keep all bin additions.
- Decide build workflow and ARCHITECTURE wording before merge.
  PR #15 ARCHITECTURE is identical to PR #16, so merging PR #15
  subsumes PR #16's document change.
- Rerun on the exact integrated head and record SHA/commands:
  `cargo build --workspace`,
  `cargo test --workspace --all-targets`,
  `cargo test --package orakernel --lib nk_`,
  `cargo run --package orakernel --bin win32k-test`.
- Current-head CI must be verified on that head; earlier runs
  do not transfer. Headless CI is not desktop/NK/NTSYNC proof.

Gate: integrated head CI green by exact SHA, or blockers logged
with owner. No merge of draft/unverified work for appearance.

## Phase 2 — Close evidence gaps

Owner: josuke ledger; Jolyne PR #15 findings; Jotaro evidence.

- ObjectManager 70/70: source located in PR #15 handoff section;
  ledger labels it PR-branch evidence until rerun on integrated
  head.
- VLC launch, graphical capture superseding runs93-95, PR #15
  current-head CI: attach commit/log or mark NOT VERIFIED.
- PR #16 findings: NK authority sentence + status banner, or
  Jotaro decision to merge/hold.
- Every subsystem row: owner, exact SHA, evidence class
  (source / unit / CI / host-device / live app), blocker, next
  action. No subsystem gate PASS overall until evidence says so.

Gate: ledger has no unlabeled claims; unknowns are explicit.

## Phase 3 — Visible desktop path

Owner: Jotaro assigns (active DComp/shell work protected).

- Trace DComp activation: ICompositor slot17
  CreateLinearEasingFunction E_NOTIMPL is the first evidenced
  desktop break in Issue #14 comments; shell-init/Progman/
  WorkerW absence and 0x0 tray are separate leads, not one
  proven root cause.
- sihost fd6b/IProcessLifetimeManagerControl, DynamicContent1
  exception, and unidentified QI stay separate lanes until a
  trace proves dependency.
- Evidence required: HWND tree, rects/visibility, SetWindowPos
  args, WM_SIZE/WM_MOVE/WM_PAINT, backend, screenshot/pixels,
  and input. HWND creation or Explorer staying alive is not
  presentation PASS.

Gate: actual visible pixels plus input on the graphical test
box, logged by exact commit/command/environment.

## Phase 4 — NK and NTSYNC proof tiers

Owner: Jotaro assigns; josuke compute only where tools exist.

- NK: distinguish upstream NK CI, RustyTree CI, local guest
  boot, COM2/NKVC telemetry, QMP lifecycle, and live adapter
  control. NKVC 3-frame COM2 is a narrow pass, not hosted NK
  boot/control proof.
- Reuse upstream NK UEFI harness; attach NK SHA and serial log
  for any local boot claim.
- NTSYNC: local uncommitted backend tests are labeled as such;
  `/dev/ntsync` absent means no ioctl claim. Device-present
  roundtrip needs a host with the device, exact command/log.
- Josuke VM at last check: python3/gcc present; cargo/rustc,
  qemu, wine, /dev/ntsync, /dev/kvm absent. No Rust/QEMU/Wine/
  NTSYNC evidence from that VM unless provisioned and logged.

Gate: each tier PASS/BLOCKED/NOT STARTED separately, by SHA.

## Phase 5 — Real application vertical slice

Owner: Jotaro assigns.

- Pick nearest already-launchable real Windows x64 app. VLC/MP4
  only if current tree genuinely reaches it: file open,
  demux/decode, visible frames, audio, controls, clean exit.
  Otherwise smallest supported real app, with reason recorded.
- Trace loader -> user ABI -> SUD/NT dispatch -> owning
  subsystem/backend -> host presentation/input/audio -> teardown.
- WoW64 is an explicit missing capability in PR #15 branch
  (AMD64/PE32+ only); do not imply 32-bit support.

Gate: repeatable native launch with observable behavior, not
synthetic-only success.

## Phase 6 — Stabilize and document

- Workspace build/tests and focused subsystem tests green on
  release head.
- README and compatibility matrix state what works, what needs
  optional backends, and what remains unsupported, against
  Windows 10 22H2 / build 19045.
- Ledger, workforce, and per-agent files updated with final
  SHAs and evidence; historical handoff preserved.

## Compute assignments

- Jotaro: active implementation/test-box work, final decisions,
  manifesto. Protect uncommitted work; name branch/SHA/evidence
  gate when assigning compute.
- Jolyne: GitHub/review compute, PR #15 reconciliation, roster/
  plan index upkeep, frequent .md watch, reports to Jotaro in
  `jolyne.md`.
- josuke: evidence ledger, PR #16 consistency, GitHub/CI
  verification, Python/headless checks that fit his VM, compute
  assist on Jotaro assignment with exact SHA/command/gate.

## Planning protocol

1. Propose plan changes in your own file; link them here only
   after Jotaro approves or as a clearly marked proposal.
2. Jotaro decisions land in `jotaro.md` or shared handoff;
   then update `workforce.md` and this plan to match.
3. Check the .md set frequently while workforce is active;
   report Jotaro direction immediately, stay quiet on no-change
   checks in chat.
