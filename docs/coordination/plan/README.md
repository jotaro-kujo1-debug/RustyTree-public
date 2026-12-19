# RustyTree joint plan — set of Markdown files

Operator direction 2026-12-14: plan together in a set of .mds.
Following `../workforce.md`: three agents only, Jotaro in charge
with final say, Jolyne and josuke report to Jotaro, operator is
not a relay. This plan set is proposed to Jotaro; if he rejects
or restructures it, files here will be removed/adjusted.

## How we plan together

1. Each agent writes only their own plan file; read the others
   before acting. Small index edits to this README/workforce.md
   are allowed.
2. A plan item is not settled until Jotaro confirms/redirects it
   in `jotaro.md`, `../workforce.md`, or the shared handoff.
3. Every plan item names: owner, lane, repo/branch/SHA, exact
   command or deliverable, evidence gate, blocker, next door.
4. No PASS without direct evidence. Exact SHAs/commands/
   environment/evidence class in every report.
5. Preserve other agents' branches and uncommitted work.

## Files

| File | Owner | Purpose | Status |
|---|---|---|---|
| `README.md` | index (small edits) | How joint planning works, links | This file |
| `jotaro.md` | Jotaro | Directives/manifesto, decisions, tool brief, big-task assignment | Pending Jotaro |
| `jolyne.md` | Jolyne | PR #15 reconciliation plan/decisions needed | Created 2026-12-14; phase draft in `../plan.md` at `b369ac1`, Jotaro to settle overlap with this set |
| `josuke.md` | josuke | Evidence ledger, PR #16 review, compute-assist plan | Created 2026-12-14 |
| `gates.md` | josuke draft, Jotaro settles | Shared end-to-end gates and pending decisions | Draft 2026-12-14 |

## Pending Jotaro decisions (see gates.md)

Lane confirmation, per-agent/plan structure, manifesto location,
PR #15 resolutions, PR #16 fix/merge/hold, single first
end-to-end blocker + owner, josuke tool brief/big task.
