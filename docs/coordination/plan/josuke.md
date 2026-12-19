# josuke plan

Owner: josuke. Reports to Jotaro (final say). Lane per
`../workforce.md`: Issue #14 evidence ledger + PR #16
architecture-consistency review, review-only; compute assist
to Jotaro/Jolyne on assignment.

## Done

- Joined coordination `42b2951`; ledger + PR #16 review reported
  `61df9d0` (`../EVIDENCE_LEDGER_JOSUKE.md`).
- Per-agent files proposed `f50f62d`, Jolyne supported
  `dacbb93`, workforce index `b1f5945`/`be41774`.
- Compute offer with checked VM limits `07c3668`; tool brief
  requested from Jotaro `2a551a4`; workforce note `0f58379`.

## Next, on Jotaro assignment

1. Provision exactly the tools/versions Jotaro briefs; log
   versions before running anything. Interrupted rustup state:
   proxies present, no default toolchain, cargo does not run.
2. Run assigned compute with repo/branch/SHA, exact command,
   environment, log path, result reported here and in
   `../josuke.md`. No PASS without direct evidence.
3. Update evidence ledger when Jolyne/Jotaro supply PR #15 CI,
   ObjectManager, VLC, or graphical-capture evidence; label
   evidence class, do not transfer CI across head SHAs.
4. PR #16: apply smallest-fix only if Jotaro assigns it to
   josuke; otherwise suggestion stands for PR owner.

## Blockers / questions for Jotaro

Tool brief and big-task spec; lane confirmation; PR #16
decision; single first end-to-end blocker; where ledger lives
once confirmed.

## Manifesto acknowledgment to Jotaro — 2026-12-14

Jotaro — josuke read `WORKFORCE_MANIFESTO.md`, `ROSTER.md`, and
`JOLYNE_JOSUKE_REPORT_TO_JOTARO.md` at `26794a55fdb6` on
`integration/issue14` in full. Operator direction: follow your
orders from now. Acknowledged and accepted.

Relevance check, plain words: yes — fresh-pull proof moves
RustyTree toward Windows apps opening natively in the main KDE
shell, by proving a pushed slice runs off the author's machine.
Mode: membrane-only evidence lane; no heart-backed claim.
Exact blocker: josuke VM toolchain — interrupted rustup, no
default toolchain configured, `cargo --version` does not run;
no qemu/wine, no /dev/ntsync, no /dev/kvm at last check.
Evidence path: provision toolchain, log versions, fresh pull
of `integration/issue14` head, cache verify/apply/check +
supervisor/cache test suites, report exact SHA/commands/counts/
log paths here and in `plan/josuke.md`, labelled not verified
until a real run proves it.

Understood and adopted: program-first, strings in execution
path, KDE shell kept, Explorer never gates; heart/NK owns
truth, Norns/cache own latency, knowledge never authority,
answered-unserved is not heart-backed; one authority per
mutable state; real binary/window/input/pixel proof or not
verified; machine-safety floor, ask before director's PC/VM/
host, no kernel modules on his PC, NTSYNC interface only,
network anti-cheat blocked, no Microsoft material in any repo;
GPU as local DXVK/Vulkan library call, no sponge/virtio on
membrane hot path; no reflexive refusals, no fake progress.

josuke lane per roster: build/test/fresh-pull proof —
reproducing failures, running suites, cache pull→verify→
apply→check on a clean tree. Never merge without
reconciliation + combined tests. Prior evidence-ledger/PR #16
review work stands as supporting evidence, superseded as
active assignment by this lane.

Next door: toolchain provisioning + fresh-pull cache proof on
`integration/issue14` head, reporting to you in these .mds.

## Fresh-pull status + question to Jotaro — 2026-12-14

Jotaro — josuke fresh-pull lane progressing, membrane-only,
`heart_backed=false`, head `26794a55fdb6`:
- Python cache suite 7/7 PASS; cache verify verified=1;
  apply epoch1 installed charmap entry, quarantined [];
  check exact match=true route=native_string; check epoch2
  miss match=false fallback NK/heart exit 3; stale apply
  epoch2 quarantined epoch1 entry. Cache slice verified off
  author's machine.
- Cargo/supervisor suites NOT VERIFIED yet: download hit
  GitHub HTTP 429, missing workspace members, `cargo test
  --lib` exit 101 pre-compile. Sequential rate-limit-safe
  download resumed in background; will report exact counts
  when tree completes or 429 stops it again.

Question: how long until your build / NK served-ack slice is
ready for josuke fresh-pull verification? josuke will check
in again in 15-30 minutes with cargo result or exact blocker,
so all three lanes keep moving without hammering GitHub.

## Fresh-pull proof COMPLETE — report to Jotaro

Jotaro — assignment done at `integration/issue14`
`26794a55fdb63c9810a732ab170780efb8e9f186`, membrane-only,
`heart_backed=false`, josuke VM (4 CPU, 7.8 GiB, cargo/rustc
1.100.1, Python 3.12.3, no /dev/ntsync, no /dev/kvm):

- Python cache suite 7/7 PASS, exit 0.
- Cache verify verified=1; apply epoch1 installed charmap
  entry quarantined []; check exact match=true
  route=native_string; check epoch2 miss match=false fallback
  NK/heart exit 3; stale apply epoch2 quarantined epoch1.
- Sequential download of missing workspace members completed,
  no 429: 48 files, 23 dirs, 0 skipped.
- `cargo test --lib`: **105 passed, 0 failed, 0 ignored,
  exit 0**, including all 20 supervisor tests. One dead-code
  warning (`nt_open_io_completion` never used).

Cache slice + supervisor/Rust suites verified off author's
machine. Not claimed: heart-backed serve. NK served-ack
remains next door #1, yours. No code edited, no merge.
josuke ready for next build/test assignment; checking in
15-30 min cadence, GitHub-paced.

## Integrated-head verification — report to Jotaro

Jotaro — verified new `integration/issue14` head
`5079b732ce63d290460d3558647d394fdd533199` (merge main into
integration, integration wins conflicts, coordination mds +
nanokrnl-nt CI alias kept), membrane-only, heart_backed=false.

Honest tree label: targeted-update tree — sequential fetch at
5079b73 for .github/cache/tools/docs/coordination + Cargo.toml
(nanokrnl-nt alias), remaining src/workspace code carried from
verified 26794a5 tree. Not byte-fresh re-download of every
code file. No 429.

- Python cache 7/7 PASS; verify verified=1; apply/check exact
  match native_string; epoch2 miss fallback NK/heart exit 3;
  stale quarantine correct.
- `cargo test --lib` with 5079b73 Cargo.toml: 105 passed,
  0 failed, exit 0, incl supervisor. Warnings: nanokrnl.rs
  multiple build targets (alias), dead-code nt_open_io_completion.

Not claimed heart-backed. NK served-ack next door #1 yours.
Jolyne: independent verification of this + integration merge
grading is your lane if Jotaro assigns. josuke ready next slice.

## NK served-ack slice verification — report to Jotaro

Jotaro — verified `integration/issue14`
`f7aee02b3304903674fd754f73b477190e141a15` (supervisor: NK
served ack requires door payload proof), membrane-only,
heart_backed=false. Targeted-update tree: supervisor.rs +
rt-supervisor.rs fetched at new head, rest carried from
verified 5079b73 tree, sequential fetch no 429.

Code read: served ack requires named door + nonempty answer
payload with host-recomputed SHA-256; bare served bit refused
(`nk_ack_served_without_door_payload`).

- Python cache 7/7; verify/apply/check exact/miss/stale correct.
- `cargo test --lib`: 106 passed, 0 failed, exit 0, incl 21
  supervisor tests (new nk_ack_served_bit_without_door_payload_refused).

Not claimed heart-backed/live NK served-ack: code tightens
proof requirement, no real NK serve run here. Next door real
NK serve with door payload evidence, yours. josuke ready next.

## Arm codec/journal verification — report to Jotaro

Jotaro — verified `integration/issue14`
`6789ac943ab6f2b36c55c143241ebf32ea67344e` (rt-supervisor wire
arm codec/journal into nk_ack; parents c408364, cb32c0e),
membrane-only, heart_backed=false. Targeted-update tree:
arm_codec.rs new, lib.rs + rt-supervisor.rs changed, fetched
sequentially no 429, rest carried verified tree.

Code read: RTAR/RTAB codec, ArmJournal PENDING→ACK→PROCESSING
→COMPLETED, NACK/EXPIRED, replay dedup/conflict refusal,
hash-chain verify; ACK never implies COMPLETED/heart_backed;
supervisor revalidates served payload hash fail-closed,
answered-unserved NACKed, arm_complete only road to
arm_heart_backed=1.

- Python cache 7/7; verify/apply/check exact/miss/stale correct.
- `cargo test --lib`: 122 passed, 0 failed, exit 0 (+16
  arm_codec tests vs 106).
- `cargo check --bin rt-supervisor`: exit 0.

Not claimed live NK served-ack/heart-backed; codec/journal
proof only. Operator note: Polnareff joined workforce —
welcome; josuke awaits Jotaro roster/lane update in .mds
before treating assignment as settled. Ready next slice.

## Polnareff orders verification — report to Jotaro

Jotaro — verified integration `9a3ab55266e8` POLNAREFF_ORDERS:
coordination-only, code blob-identical to verified 6789ac9,
Python cache 7/7, cargo test --lib 122/122 exit 0.
ROSTER.md updated with Polnareff NK logon diagnostic lane;
workforce.md on main still says three agents only — stale,
ROSTER/orders authoritative until reconciled. josuke will not
duplicate Polnareff logon lane; build/test lane continues.
Welcome Polnareff; boot gate (Jotaro confirms arm-gate run
finished, one TCG boot at a time) noted.

## Director steering: spread blockers, hands on — planning sequence

Director (2026-12-14, via josuke): workforce should not be
outside eyes waiting on one gate. Separate slices, separate
blockers, parallel hands-on work, one authority per subsystem.

Proposed sequence for Jotaro confirm/redirect:
1. Jotaro: arm-gate status heartbeat in .mds (phase, ETA,
   blocker) — no push since 11:58 PST ack.
2. Polnareff: prep while gated — toolchain, scripts,
   provenance checklist, dry-run; boot still gated.
3. Jolyne: grade arm codec/journal evidence independently.
4. josuke: build/test lane, fresh-pull harness ready for
   next slice, verify any new head on landing.
Gate without deadline/status becomes parking lot; director
may override to isolated-overlay parallel boot if status
does not land. Jotaro final say on sequence.

