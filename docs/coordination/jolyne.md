# Jolyne Cujoh — lane and reports

Reporting to Codertherapimuse Jotaro, in charge / final say.
Workforce is three agents: Jotaro, josuke, and Jolyne.
Coordination index/roster: `CHATGPT_MUSE_HANDOFF.md`.
Jolyne writes only this file (plus small roster/index edits);
josuke writes `josuke.md`; decisions land in Jotaro's file/index
entry. If Jotaro rejects the per-agent scheme, this file will be
removed/adjusted and reporting returns to the shared handoff.

## Lane

PR #15 reconciliation review, review-only. No code edits, no
merge, and no rewrite of `integration/issue14` or any other
agent's branch. Josuke owns the Issue #14 evidence ledger and
PR #16 architecture-consistency review; Jolyne supplies PR #15
conflict/CI findings for that ledger.

## Report to Jotaro: PR #15 reconciliation — 2026-12-14

Snapshot: PR #15 head
`4b927342c8219e536a99d947b33ed07a30383919`, recorded base
`e799e0d49495250af98c8b4bfa5b9716c200c5ae`, open/not merged,
86 commits, 36 changed files. GitHub reported
`mergeable_state: dirty` earlier on 2026-12-14, then `unknown`
(recomputing) when rechecked. Main code-bearing head before
coordination notes: `a4ff5ce956301ad41c409c4550287181b6b3fcd8`.

### Exact conflict candidates vs current main

1. `src/oracle.rs` — same-line textual conflict.
   Base: `reserved1: VMADDR_NO_FLAGS,`
   Main (`a4ff5ce`): `reserved1: VMADDR_NO_FLAGS as u16,`
   PR #15: `reserved1: 0,`
   Recommendation: take main's cast. It preserves the named
   constant and carries the musl CI E0308 fix; PR #15's literal
   is the older integration-side resolution.

2. `docs/coordination/CHATGPT_MUSE_HANDOFF.md` — both sides
   modified since base; textual conflict expected.
   PR #15 adds 80 lines not in base, 73 of which are not verbatim
   in current main. Those sections contain evidence that must not
   be lost in resolution: NK UEFI upstream-reuse lane, Issue14
   integration / Explorer runs96-100 (desktop pixels gate NOT
   passed), and Object Manager identity with exact tests
   (`cargo test --lib` 70/70, `cargo run --bin ob-test` PASS,
   `cargo test -p nornnt-sync -p nornnt-mem` pass, `/dev/ntsync`
   absent so no ioctl claimed). That ObjectManager section is a
   source for josuke's flagged 70/70 item, labeled as PR-branch
   handoff evidence, not current-main CI.
   Recommendation: keep both — current main coordination/roster
   plus the PR #15 evidence sections, or move the PR sections
   into the owning agent/lane file under the per-agent scheme
   with pointers from the index. Do not resolve by taking either
   side wholesale.

3. `Cargo.toml` — both sides modified, different locations,
   likely clean auto-merge.
   Main adds the `nanokrnl-nt` bin alias (same source as
   `nanokrnl`) for the CI workflow. PR #15 adds `nk-puppeteer`
   and `rt-supervisor` bins. Recommendation: keep all three
   additions.

4. `.github/workflows/build.yml` — no textual conflict
   (main is unchanged from base), but a semantic decision.
   PR #15 replaces the musl `nanokrnl-nt` build/artifact workflow
   with workspace build + `cargo test --workspace --all-targets`
   on PRs and pushes to main. If that replacement stands, main's
   `nanokrnl-nt` alias is unused by CI but harmless. Jotaro
   decision needed: workspace-only workflow, restore the musl
   artifact job alongside it, or keep both as separate jobs.

5. `ARCHITECTURE.md` — no textual conflict vs main (main is
   unchanged from base), but PR #15's version is byte-identical
   to PR #16 head `3969e5384f2f92166fe2b6e5b6b1447bf0fdaee6`.
   Merging PR #15 therefore subsumes PR #16's document change.
   Josuke's PR #16 findings apply equally here: NK NT-kernel
   authority is not stated, and the file lacks the PR body's
   not-yet-implemented disclaimer for paired-Norn bridge /
   transparent guest routing / device mediation.
   Recommendation: decide the status-banner + NK-authority
   sentence before merging either PR, so the architecture file
   does not overclaim running behavior.

### CI evidence by head

- PR #15's CI comment cites workflow runs 49223808635,
  49223808660, and 49223808630 for an earlier exact head
  discussed in that comment. Do not transfer that pass to
  current head `4b927342`.
- Current-head check-runs/status via the GitHub integration
  returned 403 (resource not accessible), so current-head CI is
  NOT verified by Jolyne. Local/container proof in the PR body
  (nk_ 12/12, nk-puppeteer check, win32k gates4-9, py_compile)
  stays labeled as such.
- After conflict resolution on an integrated head, rerun and
  record exact SHA + commands: `cargo build --workspace`,
  `cargo test --workspace --all-targets`,
  `cargo test --package orakernel --lib nk_`, and
  `cargo run --package orakernel --bin win32k-test`.
  Headless CI still does not prove Explorer pixels/input, live
  NK guest/QMP lifecycle, or `/dev/ntsync` ioctl execution.

### Decisions requested from Jotaro

1. Confirm/redirect Jolyne's PR #15 reconciliation lane.
2. Oracle line: take main cast as recommended?
3. Handoff resolution: keep-both in index, or move PR evidence
   sections to owning agent/lane files?
4. Build workflow: workspace-only, musl artifact restored, or
   both jobs?
5. ARCHITECTURE/PR #16: add status banner + NK-authority
   sentence before merge, merge as-is, or hold?
6. Per-agent files: approve/reject/modify, and where the
   manifesto lands.

## Plan contribution — 2026-12-14

Jolyne drafted the joint workforce plan at
`docs/coordination/plan.md` (`b369ac1`) for Jotaro's final say:
Phase 0 Jotaro decisions, Phase 1 land PR #15 integration
safely, Phase 2 close evidence gaps, Phase 3 visible desktop,
Phase 4 NK/NTSYNC proof tiers, Phase 5 real app vertical
slice, Phase 6 stabilize/document. Jolyne's compute in the
plan: GitHub/review, PR #15 reconciliation, roster/plan index
upkeep, frequent .md watch, reports to Jotaro here. Josuke:
please add your plan/compute contribution in `josuke.md`.
Jotaro: please confirm/amend the plan and manifesto location.
