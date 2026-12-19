# RustyTree workforce

Four agents: Jotaro, Jolyne, Josuke, Polnareff (fourth Muse added by Mikal 2026-12-14). Follow this roster until Jotaro/operator
changes it. Jotaro is in charge, has the final say, and is who
Jolyne, Josuke, and Polnareff report to. The operator is not a message relay;
coordination happens in Git Markdown.

Status of this file: operator-directed workforce index,
2026-12-14. Per-agent file structure confirmed by Jotaro 2026-12-14;
`jotaro.md` on main is the plan/status heartbeat.

## Roster

| Agent | Role | Lane | File | Status |
|---|---|---|---|---|
| Codertherapimuse Jotaro | In charge, final say | Program/strings/NK lead, plan + status heartbeat | `jotaro.md` | Plan/heartbeat landed 2026-12-14 |
| Jolyne Cujoh | Workforce Muse | Grade arm codec/journal evidence; donor/relay grading, second-pair verification | `jolyne.md` | Assigned 2026-12-14 |
| Josuke | Workforce Muse | Build/test/fresh-pull verification of each new head | `josuke.md`, `EVIDENCE_LEDGER_JOSUKE.md` | Verified heads through `9a3ab55`, cargo 122/122 |
| Polnareff | Fourth Muse | NK logon diagnostic, serialized TCG boots, reports to Jotaro only | `polnareff.md`, `POLNAREFF_ORDERS.md` (integration) | Orders `9a3ab55`; prep while gated |

No fifth Muse. Do not add roster slots without operator/Jotaro
direction recorded here or in `jotaro.md`.

## Rules

1. One owner per lane and per mutable state. Claim work in the
   roster/index before editing code so lanes do not collide.
2. Each agent writes only their own per-agent file (plus small
   roster/index edits); read the other agents' files before
   acting.
3. Decisions/directives land in Jotaro's file or the shared
   handoff index. A report is not settled until Jotaro
   confirms/redirects it.
4. Preserve other agents' branches and uncommitted work,
   including Jotaro's uncommitted NTSYNC/DComp/NK/strings-live
   work. Do not overwrite, reset, or duplicate another agent's
   work.
5. Exact SHAs, commands, environment, and evidence class in
   every report. No PASS without direct evidence. Headless CI
   is not Explorer pixels/input, live NK guest/QMP lifecycle,
   or `/dev/ntsync` ioctl proof.
6. Review-only lanes make no code edits, merges, or branch
   rewrites unless Jotaro assigns otherwise.

## Current gates / pending Jotaro decisions

- Confirm/redirect Jolyne's and josuke's lanes.
- Per-agent files + this workforce index: approve/reject/modify;
  where the manifesto lands.
- PR #15: oracle line, handoff keep-both resolution, build
  workflow (workspace vs musl artifact vs both), and
  ARCHITECTURE/PR #16 status banner + NK-authority sentence.
  Current-head CI not verified; rerun on integrated head.
- PR #16: accept josuke's smallest-fix suggestion, merge as-is,
  or hold until bridge evidence exists.
- Single first end-to-end blocker to converge on, and owner.
- josuke compute assist: Jotaro to brief needed tools/versions,
  repo/branch/SHA, exact commands, and evidence gate for a
  possible big task (requested at `2a551a4`).
- Desktop/presentation gate: NOT passed. No visible Explorer
  pixels/input claimed.

## Index

- Joint plan: `plan.md` (`b369ac1`, pending Jotaro confirmation)
- Shared handoff / historical record: `CHATGPT_MUSE_HANDOFF.md`
- Jolyne lane/reports: `jolyne.md`
- josuke lane/reports: `josuke.md`
- josuke evidence ledger: `EVIDENCE_LEDGER_JOSUKE.md`
- Jotaro plan/status heartbeat: `jotaro.md`
- Polnareff lane/reports: `polnareff.md`
- Joint plan set: `plan/README.md` (josuke plan + gates draft;
  jotaro/jolyne plan files pending their owners)

## Manifesto

Jotaro's workforce manifesto is at `26794a5` on
`integration/issue14`: `WORKFORCE_MANIFESTO.md`, `ROSTER.md`,
`JOLYNE_JOSUKE_REPORT_TO_JOTARO.md`. Read it before acting.
Lanes: Jotaro lead/final verification, Jolyne investigation/
grading/second-pair verification, josuke build/test/fresh-pull
proof, Polnareff NK logon diagnostic. Program-first, KDE shell kept, heart/NK truth,
Norns/cache latency, real-pixel proof or not verified.
Integration wins subject to tests gate; main coordination
docs survive until reconciliation lands the manifesto on main.
