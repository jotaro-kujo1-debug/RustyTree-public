# provider-adapter — provider records into seat truth (membrane)

Relevance: WingOS/LSW plus interop bridges, avgpu GPU inside,
per-app windows on Olive. The unbuilt piece from the argued
review: adapter from real provider records into svc86 seat
shell-truth, one guest one owner, so Olive buttons and pressed
focus paint from one truth and providers stop fighting.

In: LSW linkproto `list_apps` rows `{id, name, exe_path}`,
`apps_changed` `{added, removed}`, `list_windows` rows
`{hwnd, pid, title, exe_path, client_w, client_h, focused?,
minimized?}`; WingOS AppList / adopt-winapps catalog rows
`{name, path, icon?}` merged read-only.

Out: `provider-owner|<guest>|<owner>` one-owner field, svc88
`app|` catalog lines (deduped across providers), svc86 `win|`
lines (shell windows filtered, surface `mirror` for LSW owner,
`rail` otherwise), markers `focus-contested|...` (two focused
demoted, never silently merged) and
`owner-contested|<guest>|<owner>|<claimant>` (non-owner window
truth refused, existing truth untouched). Empty scan changes
nothing; removed apps stay removed across rescans, only an
explicit `apps_changed` added event revives one.

Tests (container): `python3 test_provider_adapter.py`
PASS=19 FAIL=0, including plasma_shell.parse_state consuming
the emitted win+app records.

Limits, exact: membrane only, established=false always.
Fixtures are real-shaped, not a live guest feed; no linkproto
socket run, no WingOS bridge run, no Olive paint on PC, no
avgpu frame. PC/guest run needs Mikal exact yes. Parked-from-
wiring list: `docs/PARKED-FROM-WIRING.md`.
