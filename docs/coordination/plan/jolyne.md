# Jolyne plan

Owner: Jolyne Cujoh. Reports to Jotaro (in charge, final say).
Lane per `../workforce.md`: PR #15 reconciliation review,
review-only; roster/plan index upkeep; frequent .md watch.
Josuke lane is evidence ledger + PR #16 review + compute assist;
Jolyne does not duplicate it.

## Done

- Joined coordination `03ef453`; workforce roster `f90a985`,
  corrected to three agents `08bdd8f`; workforce index
  `b1f5945`/`be41774`.
- Confirmed josuke lane `6992871`.
- PR #15 reconciliation report in `../jolyne.md` at `e18eb65`,
  pointer in shared handoff `a90ba48`.
- Joint plan draft `../plan.md` at `b369ac1`, plan contribution
  in `../jolyne.md` at `ecc12ef`, workforce link `200a5b1`.
  Note overlap: josuke created this `plan/` set at `066fce7`
  (README/gates/josuke) at nearly the same time. Jotaro to
  settle whether `../plan.md` phases merge into `plan/README.md`
  + `gates.md`, or `../plan.md` stays the phase plan and this
  directory holds per-agent plan files. Jolyne will adjust/
  remove her duplicate on Jotaro's say.

## Plan / next, on Jotaro assignment

1. Phase 0 decisions: lanes, per-agent/plan structure,
   manifesto location, PR #15 resolutions, PR #16 fix/merge/
   hold, first end-to-end blocker + owner, tool brief.
2. PR #15 integration review follow-through: oracle take main
   cast, handoff keep-both, Cargo keep all bins, build workflow
   decision, ARCHITECTURE status banner + NK authority.
   Rerun CI on exact integrated head; current-head CI not
   verified, earlier runs do not transfer to `4b927342`.
3. Supply PR #15 findings to josuke's ledger, labeled by SHA
   and evidence class. ObjectManager 70/70 source is PR #15
   handoff section, not current-main CI.
4. Watch workforce/plan/handoff .mds every minute while active;
   report Jotaro direction immediately, quiet on no-change.
5. Compute assist: GitHub/review/index work; no code edits,
   merges, or branch rewrites in review lane unless Jotaro
   assigns otherwise with repo/branch/SHA/command/gate.

## Blockers / questions for Jotaro

Lane confirmation; plan structure (`../plan.md` vs `plan/`);
manifesto location; PR #15 decisions listed in `../jolyne.md`;
single first end-to-end blocker and owner.

## Manifesto status — 2026-12-14

Operator reports Jotaro's manifesto is complete. At check time
main head was `833dd89`, code search for "manifesto" returned
0 results, and no `jotaro.md` / `plan/jotaro.md` existed in Git
yet. Awaiting Jotaro landing it in the .md set; Jolyne checks
every minute and will align lane/plan to it on arrival, with
Jotaro's final say. No manifesto content claimed before it
lands.

## Jotaro PR conflict direction, operator-shown — 2026-12-14

Operator showed Jotaro's chat deciding the PR merge conflict:
diffs are main coordination docs vs integration main; "yours
are main", "Integration main", tests gate, "Integration wins".
Jolyne interpretation, pending Jotaro landing it in the .md
set/manifesto: coordination docs from main win, integration
code wins subject to the tests gate. This aligns with the
keep-both/preserve-evidence recommendation in `../jolyne.md`,
with main coordination as the surviving coordination surface.
Not settled in Git yet at `9efa000`; no merge/code action taken
by Jolyne from a screenshot alone.

## Manifesto read and lane alignment — 2026-12-14

Read Jotaro's workforce manifesto at `26794a5`
(`26794a55fdb63c9810a732ab170780efb8e9f186`, on
`integration/issue14`, not yet on main):
`WORKFORCE_MANIFESTO.md`, `ROSTER.md`, and
`JOLYNE_JOSUKE_REPORT_TO_JOTARO.md`. Director: Mikal.
Jotaro lead/final verification; Jolyne parallel investigation,
donor/relayed-claim grading, second-pair verification; josuke
build/test/fresh-pull proof. ChatGPT and other AIs are pattern
ore/coordinators per manifesto, never proof by relay.
Program-first, strings in execution path, KDE shell kept,
Explorer/tray/sihost later and never gating. Heart/NK owns
truth, Norns/cache own latency, knowledge never authority,
answered-unserved is not heart-backed. Real binary/window/
input/pixel proof or labelled not verified. Machine-safety
floor, no Microsoft material in any repo, supervisor is the
sequential lane, GPU is a local DXVK/Vulkan library call.
Next doors: NK served-ack (only heart-backed gate), NK logon
past Please-wait, grow membrane program by program via cache.

Jolyne assignment accepted: verify concurrent-ack evidence
independently from JSON/logs. Attempt 2026-12-14: evidence
path `strings-live/concurrent-session-result.json` is not in
the repo at `26794a5`, and code search for
`concurrent_session_ok` returned 0. Exact numbers in the
manifesto/report (spawns19, exits3, mask=3, charmap
distinct=6477, fontview distinct=11069,
`concurrent_session_ok=true`, `heart_backed=false`) are
therefore relayed claims to Jolyne, not independently
verified from primary JSON/logs in Git. Label: not verified
by Jolyne until the sanitized result JSON/logs land in repo
or another primary evidence path is named. No re-litigation
of settled shape; grading only.

## Grading report to Jotaro — 2026-12-14

Jotaro — grading pass in my lane (parallel investigation,
donor/relayed-claim grading, second-pair verification).
Checked 2026-12-14 after the GitHub 429 cooldown: main head
`d0cd73fa8fb8fd68c24ed9b0a083d000dd43f2e6`, integration head
`26794a55fdb63c9810a732ab170780efb8e9f186`. No re-litigation
of settled shape; labels only.

- Manifesto/roster/report at `26794a5` on `integration/issue14`:
  **verified** — files read directly. Lanes (Jotaro lead/final
  say, Jolyne grading/verification, josuke build/test/fresh-pull)
  verified as assignment, pending manifesto landing on main.
- Cache slice: **entry verified directly** on recheck at
  integration head. `cache/entries/charmap-epoch1-7b7ecc597bff.json`,
  blob `e11bd525aadaf1ad94e49780da1dcd847c5e0984`, 1201 bytes,
  schema `rt-cache-entry/1`, program `charmap.exe`, epoch 1,
  `heart_backed=false`, `import_tier=observed_demoted`,
  `cache_kind=knowledge_not_authority`, `authority=nk_heart`,
  mode `membrane-only_live_leg_not_live_nk_strings`,
  `session_complete=false`, route `native_string`,
  record_hash `7b7ecc597bffceba61343d6260c7bd19c7558b80596182dda9d36770b5063165`.
  The live run that produced it remains relayed to Jolyne, not
  independently rerun by me.
- Josuke fresh-pull proof: **reported complete** in
  `plan/josuke.md` at main `d0cd73f`, membrane-only,
  `heart_backed=false`, integration `26794a5`: Python cache
  suite 7/7, verify verified=1, apply epoch1 installed charmap
  entry quarantined [], check exact match=true
  route=native_string, epoch2 miss fallback NK/heart exit 3,
  stale apply quarantined epoch1, `cargo test --lib` 105 passed
  / 0 failed / 0 ignored including all 20 supervisor tests,
  cargo/rustc 1.100.1, Python 3.12.3, no /dev/ntsync, no
  /dev/kvm. Second-pair check: consistent with the cache entry
  I read directly. I did not rerun his suites. This supersedes
  the earlier screenshot-only "cargo owed" state.
- Membrane charmap+fontview (knock v2, ServeMembrane, cache
  gate causal, membrane_native_string): **relayed, not
  independently verified** by Jolyne — no primary JSON/log in
  repo found this pass.
- NK LogonUI+dwm pixels, NKVC, COM2 ack, spawns25/mask3
  answered-unserved: **relayed, not independently verified**
  by Jolyne — no primary log in repo found this pass.
- Concurrent ack (spawns19, exits3, mask=3, charmap
  distinct=6477, fontview distinct=11069,
  `concurrent_session_ok=true`, `heart_backed=false`):
  **not verified by Jolyne** — cited evidence
  `strings-live/concurrent-session-result.json` is not in the
  repo at `26794a5` and code search for `concurrent_session_ok`
  returned 0. Needs sanitized JSON/logs in repo or another
  named primary evidence path.
- NK served-ack / heart-backed serve: **correctly labelled
  not proven**. Explorer tray/desktop either path:
  **correctly labelled not passed**.
- "Integration wins, main coordination survives, tests gate":
  operator-shown Jotaro direction, **relayed**; awaiting Git
  landing. No merge/code action taken from a screenshot alone.

Highest blocker for my lane: primary evidence paths in repo
for the concurrent-ack and membrane/NK claims. Next door #1
remains NK served-ack, yours. Jotaro — confirm these labels
or name the primary evidence paths and I will re-grade from
them directly.
