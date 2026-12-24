# profile-overlay — overlay watcher / profile swap-back (svc90, membrane)

Relevance: seat ring owns shared truth both sides paint into; one
root/session/shell/profile means the same profile/saves both sides,
so a change made on one side must swap back to the other without
clobbering. Windows apps on Linux with one profile.

- Model glued as-is: svc88 catalog `profile_ref`/`save_ref` per app;
  uev-bridge profile shape (`<profile>/AppData/Roaming/...` files +
  registry state, capture/apply, last-write-wins refusal). This is
  the watcher between captures: snapshot both trees (host dir, guest
  overlay dir), diff each against the last agreed baseline manifest
  (`file|<rel>|<sha256>|<size>|<file|hive>`), plan swap-back.
- Rules, fail closed: one side changed → copy that side over; one
  side deleted + other unchanged → propagate deletion; both changed
  identical → adopt; both changed different, deleted-vs-modified,
  or both-new-different → conflict, refuse whole, copy nothing,
  baseline untouched. Newer mtime never wins a conflict (host/guest
  clocks are not truth); registry hives (`NTUSER.DAT`,
  `UsrClass.dat`, `*.hiv`) are opaque and conflict the same way.
  Per-side bookkeeping (`.uev-bridge/`, `.profile-overlay/`)
  excluded so apply-state never ping-pongs. Symlinks/non-regular
  files refuse the snapshot whole.
- Apply on real container dirs: preflight re-hashes every source
  (moved since snapshot → refuse before writing a byte), atomic
  tmp+replace copies, post-check both sides agree, baseline
  persisted atomically. No journal: crash mid-apply leaves old
  baseline, next tick re-plans from disk truth (identical copies
  adopt, never clobber).
- Intent (svc90, next free after svc89 launch-split):
  `svc90 sync|<id>|<profile-ref>|<save-ref>|<session-id|unbound>|<host-to-guest>|<guest-to-host>|<deletes> established=false`;
  `parse_intent` refuses claimed `established=true`. Session binding
  like svc89: mismatch/unbound-id refuses, no session = honest
  `unbound`.
- Glue: `shell_bridge.sink(..., session=None)` routes
  `profile-sync <id>` to a validated `svc90 watch|...` request +
  would-run argv (`rt-profile-overlay --watch ...`, plan shape, not
  claimed to exist). Sink copies nothing; counts-bearing sync intent
  comes only from `decide()` over real snapshots.
- CLI: `profile_overlay.py --host DIR --guest DIR --baseline FILE
  [--dry-run]` — one watcher tick on container dirs, conflict exits
  2 having copied nothing.

Tests (container): `python3 test_profile_overlay.py` PASS=33
FAIL=0 (real temp dirs: swap-back both ways, delete propagation,
both-changed/hive/delete-vs-modify conflicts clobber neither side,
dry-run, moved-source preflight, symlink/missing-root refusal,
manifest + intent roundtrips, catalog/session decide); shell_bridge
suite re-run with it (exact counts in commit/report).

Limits, exact: membrane only, established=false always. No seat
transport run for svc90, no real guest overlay/profile mounted, no
UE-V capture/apply invoked, no hive merge (opaque conflict only),
no continuous inotify watcher loop (one tick per call), no PC/VM/
guest touched.

Next seam: session markers from svc86 state into the sink; watcher
tick driven by seat/UE-V capture events; real guest overlay only
behind Mikal exact yes for any PC/guest run.

2026-12-23 update: watcher tick driven by seat/UE-V capture
events landed host-side in plasma-shell/shell_bridge.py
(`watch_loop`, `--watch-seat`): svc90 sync intents from a
capture-events file are validated (parse_intent + catalog +
session) and counted per bounded tick while the seat snapshot
republishes shell state only on change, refusal keeps old
state. Still membrane, established=false, no live UE-V agent
or guest overlay; see plasma-shell README latest entry.
