# launch-split — launch decision consuming svc88 catalog (svc89, membrane)

Relevance: seat ring owns shared truth both sides paint into; same
icon/profile/saves, launch split instant local/managed vs warm
guest native/games, right-click choose side. One shell launching
Windows apps natively-feeling on Linux.

- `launch_split.decide(apps, app_id, requested, guest_awake,
  session)`: requested `auto` (preferred side; preferred guest
  asleep with a host side present falls to instant host instead of
  waking the guest), `local`/`host`, or `guest` (explicit =
  right-click choice, never silently falls back). Refused fail
  closed: unknown app, catalog conflict (via `catalog.merge`),
  bad/unavailable side, guest-only or explicit-guest while asleep
  (`power-on-available`), session profile mismatch, bound session
  with no id. No session supplied = honest `unbound` in the
  intent, never upgraded.
- Intent (svc89, next free after svc88 catalog; svc87 frame/input):
  `svc89 launch|<id>|<host|guest>|<instant-local|warm-guest>|<profile-ref>|<save-ref>|<session-id|unbound>|<reason> established=false`.
  `parse_intent` validates both-side consumption and refuses a
  claimed `established=true`.
- Host sink shape: `argv_for` returns the argv it WOULD run
  (`rt-host-launch <id> --profile-ref .. --save-ref ..` or
  `rt-seat-send svc89 <intent>`; plan shapes, not claimed to exist).
  `dispatch` only calls an injected executor; no default executor,
  missing/nonzero/error refuses. Container tests use a fake
  executor recording argv. Nothing here launches anything.
- Glue: `shell_bridge.sink(..., session=None)` routes `launch <id>
  [side=local|host|guest]` through `decide` against current state,
  returning intent + would-run argv lines. `catalog.launch_route`
  (svc88) untouched.

Tests (container): `python3 test_launch_split.py` PASS=29 FAIL=0;
app-catalog, plasma-shell, shell_bridge suites re-run with it
(exact counts in commit/report).

Seat transport (2026-12-24 weave): the svc89 intent crosses
the nested-WSL vsock seat (KIND_SEAT inner record) and the
host consumer agrees it byte-exact against catalog + bound
session or refuses whole (unknown app/session/side,
profile/save drift, unbound consumer); see
nested-wsl-bridge README, test_seat_vsock.py PASS=91.

Limits, exact: membrane only, established=false always. No real
host launcher or guest agent
executing the intent, no session markers in shell-state.txt yet
(session passed in by caller), no PC/VM/guest touched, no launch
executed anywhere.

Next seam: overlay watcher/profile swap-back; session markers from
svc86 state into the sink; real executors only behind Mikal exact
yes for any PC/guest run.
