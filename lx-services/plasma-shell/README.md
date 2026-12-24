# plasma-shell — Plasma widget shell pieces (membrane)

Relevance: Windows apps natively on Linux as one shell. End goal
Mikal 2026-12-23 ~20:17 PST: no KDE task manager; existing bar
becomes widgets; Start menu button paged into a KDE/Plasma
widget. KDE panel stays, task manager goes, thin widgets page
seat state in. RetroBar/Open-Shell become state/behavior behind
the widgets, not a foreign bar layered on the desktop.

`established=false`. Container only, no PC/VM/guest run, no
plasmoid loaded in Plasma, not driver-ready, not fully built.
PC install/run only with Mikal exact yes that message.

## Pieces

- `plasma_shell.py` — testable core. Parses merged svc86/
  weston-nest state file, task-button model (pressed = focused),
  click routing mirroring `weston_nest.click_route` /
  `start_route` exactly: `linux:*` → `route=kwin-raise`,
  `hwnd:*` → `route=guest-focus`, stale refused, Start awake →
  host menu + `tray-click|tray:start`, asleep → power-on-available.
  Fail closed: duplicate id, unknown side/record, two focused,
  >128 windows refused whole.
- `org.rustytree.start/` — Start button plasmoid, Olive green,
  click emits start routing record, popup shows guest awake /
  "Power on Windows".
- `org.rustytree.tasks/` — merged Linux + guest task buttons,
  replaces KDE task manager, pressed state from seat focus.
- `org.rustytree.trayclock/` — guest tray paged from seat state
  beside host clock.
- Each plasmoid: `metadata.json` + `contents/ui/main.qml`
  (PlasmoidItem, compact representation) + `contents/code/seat.js`
  (JS mirror of core parse/routing). QML polls state file
  `~/.local/share/rustytree/shell-state.txt` via plasma5support
  executable DataSource, clicks go to `rustytree-shell-click`
  sink (seat side, not built here). Olive Luna palette,
  black-safe, no white flash, windowed panel widgets.

State file shape: svc86 grammar lines `win|...`, `tray-add|...`,
`tray-remove|...`, `guest|awake|asleep`, `established=false`.
Writer side is seat/weston-nest merge; not in this lane.

Install shape (not run): copy each `org.rustytree.*` dir to
`~/.local/share/plasma/plasmoids/`, add widgets to panel,
remove KDE task manager widget.

## Sources (Plasma 6 plasmoid structure, searched 2026-12-23)

- https://medium.com/@dhruv8sh_34505/write-an-applet-for-plasma-6-0b8fd3a0334f
  (medium confidence, tutorial: metadata.json + contents/ui/main.qml,
  PlasmoidItem root, compact/full representation, install path)
- https://sonicde.org/docs/developer/plasma/widget/setup
  (medium: package layout, Id = install folder name)
- https://ithy.com/article/kde-plasma-6-gemini-widget-hof1c4wz
  (low-medium, secondary)

Unresolved: plasma5support DataSource availability in Plasma 6.4+
on Fedora 45 (deprecated path), click-sink seat wiring, state
file writer, thumbnail previews, grouping. Verify on PC only
with exact yes.

## Tests

`python3 test_plasma_shell.py` — core parse/routing/refusals,
metadata/QML/JS shape, routing-string parity with weston-nest
source text. Note: container python stdlib `json` module is
missing, so weston_nest cannot be imported here for live parity;
parity checked against its source strings, labelled exact.
No node/qmllint/plasmawindowed in container; QML not compiled
or rendered.

## shell_bridge.py — state writer + click sink (membrane)
Writer merges guest svc86 records + KWin window-list JSON into
`shell-state.txt` atomically (tmp+fsync+rename, refusal keeps old
file, duplicate/two-focused/unknown fail closed). Sink consumes
widget click records, re-validates against current state (widget
route claim never trusted, stale refused): `linux:*` → KWin raise
script shape, `hwnd:*` → `svc86-click`, `tray:start` → host menu +
guest intent awake / power-on-available asleep, tray → svc86
tray-click. Tests: test_shell_bridge.py PASS=18 FAIL=0.
Limits: no seat transport run, no KWin script loaded, no widget
loaded in Plasma, established=false. PC install exact yes only.

2026-12-23 svc86 session markers into sink (membrane): relevance
plain -- seat ring owns shared truth both sides paint into, one
root/session/shell/profile; host shell actions now carry the
guest identity truth instead of anonymous clicks. Sink parses
svc86 tray:identity (sid=<SID> session=<n>, grammar mirrors
nk-logon valid_sid/valid_profile + shell_session_binding refusal
names) / tray:profile / tray:start markers out of state; every
accepted click/start/tray/launch/profile-sync record carries
`session|sid=..|session=..|profile=..|start=0/1
established=false`, or `session|unbound established=false` when
the guest agent has not originated markers -- never fake
established. Broken markers (malformed/missing identity or
profile, session 0) refuse whole; caller armed session (svc82
shape) with absent markers or session-number mismatch refuses
whole. Bound svc89/svc90 sink cases now require markers in
state. test_shell_bridge.py PASS=41 FAIL=0 (neighbours:
plasma-shell 43, launch-split 29, profile-overlay 33,
app-catalog 29, openshell-wine 31, weston-nest 10, all FAIL=0).
Limits: markers are state-file records, no live guest agent
originating them into this sink yet, no seat transport run,
established=false always, no PC/VM/guest run, not driver-ready,
not fully built. Direction note (Mikal 2026-12-23 ~21:17 PST):
unified shell via headless VM, one for the Windows side too
unless pain -- this sink is the host half of that shape; guest
half not started here. Next seam: watcher tick driven by
seat/UE-V capture events; guest agent originates markers into
the live state writer (Mikal exact yes).

2026-12-23 shell_bridge seat-wired writer+sink (membrane):
relevance plain -- seat ring owns shared truth both sides paint
into, one root/session/shell/profile; guest identity/window
truth now reaches the live bar and bar clicks reach the guest
over the existing svc86 seat wire instead of stdin/print-only
intents. Writer: `--write-seat <state> --seat <host:port>
--kwin <json> [--awake] [--session <n>]` sends svc86
`snapshot`, converts render to guest records exact
(win/tray-add, identity/profile/start markers ride through),
merges KWin + catalog as before, publishes atomically only
after marker validation; broken markers or armed-session
mismatch/absent refuse whole, old state untouched, absent
markers unarmed = honest unbound. Sink: `--click-seat <rec>
--state <state> --seat <host:port> [--session <n>]` routes
via sink() first (stale/broken/armed mismatch = zero seat
traffic), sends emitted `click|<id>`/`tray-click|<id>` over
svc86, appends `seat|svc86|accepted=1|wins=..|tray=..
established=false` only on seat accept; seat refusal/
transport failure returns refusal + marker line only, no
partial success; linux click/asleep start/launch/profile-sync
send nothing, `seat|none` exact. Wire glued as-is from
vmci-seat (frame service+len u32LE, reply status i32LE +
24-byte header + render, established field pinned 0;
encode/parse mirror encode_shell_request/parse_shell_result,
lying header/counts/established=true refuse). Exit codes
mirror seat-session: 2 refusal, 6 unreachable/eof.
Proof container: test_shell_bridge.py PASS=73 FAIL=0 (41+32:
snapshot conversion/refusals, writer keeps-old on every
refusal class, sink sends/no-traffic classes, loopback TCP);
cross-impl vs prebuilt Rust seat-session serve-stub loopback:
seeded win+identity/profile/start records, python
--write-seat published merged state with markers,
--click-seat guest click + start accepted=1, --session 2
write refused session-mismatch exit 2. Neighbours FAIL=0:
plasma-shell 43, weston-nest 10, app-catalog 29,
launch-split 29, profile-overlay 33, openshell-wine 31.
Limits exact: membrane, established=false always; stub seat
is not a guest, no live guest agent originating markers, no
continuous poll loop (one snapshot per call), no KWin script
loaded, no widget loaded in Plasma, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: svc90 watcher tick
driven by seat/UE-V capture events; dwm-top/weston-nest
presenters calling the one-user session binding gate still
owed; guest agent originates markers (Mikal exact yes).

2026-12-23 svc90 watcher tick (membrane): relevance plain --
seat ring owns shared truth both sides paint into, one
root/session/shell/profile; the host bar stays live from seat
truth without a human re-running the one-shot --write-seat
writer. `watch_loop`/`watch_tick` in shell_bridge.py glue the
existing writer as-is (shared `_seat_state_text` validation, no
internals rewritten): bounded poll `--watch-seat <state>
--seat <host:port> --kwin <json> [--awake] [--session <n>]
[--ticks N] [--interval S] [--capture-events <file>]
[--catalog <file>]`, KWin JSON + capture file re-read per tick,
new UE-V capture records (svc90 sync intents, validated via
profile_overlay.parse_intent + catalog app/profile/save +
armed/marker session match, deduped within the loop) counted
per tick, state republished atomically only when merged text
changed (unchanged tick keeps inode), any refusal (bad capture
= zero seat traffic, torn/lying snapshot, broken markers,
armed/capture session mismatch, bad ticks/interval) keeps old
state and stops the loop whole, absent markers honest unbound,
tick line `svc90 watch-tick|tick=N|changed=0/1|capture=N|
session|... established=false`. Proof container:
test_shell_bridge.py PASS=93 FAIL=0 (73+20 watcher checks);
loopback TCP CLI smoke ticks=3 changed 1/0/1 capture 1/0/0,
bad-ticks exit 2. Neighbours FAIL=0: plasma-shell 43,
weston-nest 10, app-catalog 29, launch-split 29,
profile-overlay 33, openshell-wine 31. Limits exact:
membrane, established=false always; stub seat is not a guest,
capture events are file records not a live UE-V agent, no
inotify, bounded poll only, no KWin script/widget loaded, no
PC/VM/guest run, not driver-ready, not fully built. Next seam:
dwm-top/weston-nest presenters calling the one-user session
binding gate; guest agent originates markers/captures live
(Mikal exact yes).

2026-12-23 plasma-shell bridge one-user session binding gate
(membrane): relevance plain -- seat ring owns shared truth both
sides paint into, one root/session/shell/profile; the bridge
must not paint/route another user/session's svc86 truth. Prior
gate checked session number only; now the full armed tuple
(sid, session, profile) copied from the svc82-armed record
(env RT_ARMED_SID/RT_ARMED_SESSION/RT_ARMED_PROFILE, same copy
shape as dwm-top menu-launch) is checked against svc86
tray:identity/tray:profile markers via weston_nest.
session_binding glued as-is, in writer (build_state/write_state,
seat writer, svc90 watcher tick) and sink/sink_to_seat paths.
Match labels `binding=bound` on the session marker line, no
armed record labels `binding=unbound`, established=false
always. Partial armed record (armed-record-incomplete),
missing-identity-marker, sid-mismatch, session-mismatch,
missing-profile-marker, profile-mismatch refuse whole: sink
routes nothing (zero seat traffic), writer/watcher keep old
state file exact. CLI --click refusal now exits 2. Proof
container: test_shell_bridge.py PASS=122 FAIL=0 (93+29 binding
legs: bound/unbound/mismatch/missing/partial across sink,
writer, seat writer, watcher, sink-to-seat, CLI env rc);
neighbours FAIL=0: plasma-shell 43, weston-nest 17,
launch-split 29, profile-overlay 33, app-catalog 29,
openshell-wine 31. Limits exact: membrane, established=false
always; armed record is an env copy that can drift, stub seat
is not a guest, no KWin script/widget loaded, no PC/VM/guest
run, not driver-ready, not fully built. Next seam: seat-side
armed-record fetch (or snapshot binding line) so env copy
cannot drift, then frame/input ring live presenter; guest
agent originates markers live (Mikal exact yes).

2026-12-23 seat-side armed-record fetch (membrane):
relevance plain -- seat ring owns shared truth both sides
paint into, one root/session/shell/profile; the armed
record the bridge checks svc86 markers against must come
from seat truth, not a driftable env copy. svc86 snapshot
carries a `shell binding state=...` line from the seat's
own svc82 state (vmci-seat SnapshotBinding, guest C
mirror byte-exact). shell_bridge snapshot_binding parses
it exact (duplicate/malformed/lying established refuses
seat-bad-snapshot whole); seat writer + svc90 watcher
resolve armed truth from it: seat armed binds with no env
(binding=bound), env/armed copy mismatch refuses
armed-record-drift, seat unarmed + env copy refuses
armed-record-drift, armed-record-incomplete refuses
whole, old state kept exact on every refusal. No binding
line (recorded/legacy snapshot) = env copy labelled
fallback as before. CLI --write-seat prints the resolved
binding. Proof container: test_shell_bridge.py PASS=131
FAIL=0 (122 + 9 seat-fetch legs); menu-launch 659 legs,
vmci-seat cargo 35+12+3, guest C harness 336, cross_e2e
portable, neighbours FAIL=0 (dwm-top README exact).
Limits exact: membrane, established=false always;
sink/click paths still gate on env copy (no snapshot
fetch there yet), stub seat is not a guest, no KWin
script/widget loaded, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: frame/input
ring live presenter under the seat-fetched binding,
sink-side seat fetch; guest agent originates markers
live (Mikal exact yes).

2026-12-23 svc87 frame/input bridge consumer under the
seat-fetched binding (membrane): relevance plain -- seat
ring owns shared truth both sides paint into, one
root/session/shell/profile; guest native windows paint and
take input only for the bound one-user session. svc87
answerer + seat presenter already landed in vmci-seat, but
no host presenter/bridge consumed it (dwm-top/plasma-shell/
explorer-split/weston-nest had zero svc87 code). shell_bridge
now glues the existing wire as-is (mirror of vmci-seat
encode_frame_poll_request/encode_frame_input_request/
parse_frame_input_result, svc74 InputEvent validation):
frame_surfaces_from_seat and route_frame_input_to_seat first
take an svc86 snapshot and resolve the armed tuple from seat
truth (snapshot_binding; armed-record-drift / unarmed-session
/ armed-record-incomplete refuse whole before any svc87
traffic, env copy only as labelled env-fallback on a legacy
no-binding-line snapshot, unbound never paints/routes),
svc86 identity/profile markers must match that tuple exact,
then svc87 snapshot/input rides with that sid/session and
the reply bound line must equal the tuple exact or the whole
result refuses (armed-record-drift); torn/duplicate/count-
lying surface records refuse seat-bad-frame-snapshot whole,
seat refusals surface exact (seat-frame-<reason>), bad input
event refuses before any seat traffic. CLI --frame-surfaces
and --frame-input hwnd,seq,kind,x,y,code,flags with --seat.
Proof container: test_shell_bridge.py PASS=151 FAIL=0
(131 + 20 frame legs); real loopback stub seat e2e (svc82
arm + svc86 markers/focus + svc87 frame deposit 64x48
nonzero=3072, bridge --frame-surfaces bound source=seat,
--frame-input queued=1, env drift rc=2 armed-record-drift);
neighbours FAIL=0: plasma-shell 43, weston-nest 17,
launch-split 29, profile-overlay 33, app-catalog 29.
Limits exact: membrane, established=false always; surface
records are presenter metadata (geometry/nonzero/checksum),
pixels stay in the seat presenter -- no pixel pull verb, no
Wayland/KWin/dwm_top pixel paint yet; sink/click paths still
gate on env copy (no snapshot fetch there yet), stub seat is
not a guest, no PC/VM/guest run, not driver-ready, not fully
built. Next seam: sink-side seat fetch, dwm_top pixel paint
of svc87 surfaces (needs pixel pull/IVSHMEM-shaped path);
guest agent originates markers/frames live (Mikal exact yes).

2026-12-23 sink-side seat fetch (membrane): relevance plain --
seat ring owns shared truth both sides paint into, one
root/session/shell/profile; a click must not route for
another user/session, and the armed record the sink checks
must come from seat truth, not a driftable env copy.
sink_to_seat now fetches the svc86 snapshot first and
resolves the armed tuple via the same snapshot_binding
helper as the seat writer/watcher and svc87 frame consumer
(_resolve_sink_binding): seat armed binds exact with no env
needed (binding=bound, binding-source|seat), env copy set
must equal the seat tuple exact or refuse whole
armed-record-drift (no click sent, linux/KWin route refused
too), seat unarmed + env copy = armed-record-drift, seat
unarmed alone = honest unbound (binding-source|seat-unarmed),
armed-record-incomplete / malformed binding line / torn
snapshot / snapshot-or-state marker mismatch refuse whole
with no click sent (snapshot fetch only on the wire), legacy
no-binding-line snapshot = env copy labelled
binding-source|env-fallback (no env = legacy-unbound) with
prior sink() checks exact. Snapshot fetch failure returns
the single refusal line; click-send seat refusal keeps
refusal + marker line; no-seat sink()/--click unchanged
(env gate, same rc/shape). Proof container:
test_shell_bridge.py PASS=167 FAIL=0 (151 + 1 snapshot-eof
leg + 15 sink seat-fetch legs incl. CLI --click-seat real
loopback: seat-armed no-env rc0 bound source=seat, env
drift rc2 snapshot-only on wire); neighbours FAIL=0:
plasma-shell 43, weston-nest 17, launch-split 29,
profile-overlay 33, app-catalog 29. Limits exact: membrane,
established=false always; unbound/legacy still routes
labelled, stub seat is not a guest, no KWin script/widget
loaded, no PC/VM/guest run, not driver-ready, not fully
built. Next seam: dwm_top pixel paint of svc87 surfaces
(needs pixel pull/IVSHMEM-shaped path, no fake pixels);
guest agent originates markers/frames live (Mikal exact
yes).

2026-12-23 dwm_top pixel paint of svc87 surfaces
(membrane): relevance plain -- seat ring owns shared
truth both sides paint into, one root/session/shell/
profile; guest native window frames must actually paint
host-side for the bound one-user session, not just
surface metadata. svc87 verb 5 pull-pixels (vmci-seat):
hwnd+seq+expected-checksum named from the snapshot
record, reply header+render+deposited pixel bytes exact
(bounded 61440), drift/unknown-surface refuse whole, no
fake/zero pixels. shell_bridge frame_pixels_from_seat
glues it under the same seat-fetched binding gate as the
svc87 consumer (svc86 snapshot armed tuple, markers
exact; armed-record-drift/unarmed/incomplete refuse
before any svc87 traffic, env copy labelled env-fallback
only on legacy snapshot, unbound never paints), then
snapshot record + pull bound line + every record field +
length/FNV-checksum/nonzero must match exact or refuse
whole (pixel-drift / seat-bad-frame-pixels / seat-frame-
<reason>). CLI --frame-pixels <hwnd> --seat --out writes
an atomic header+raw pixel file; dwm_top RT_FRAME_PIXELS
paints it (dwm-top README exact). Proof container:
test_shell_bridge.py PASS=179 FAIL=0 (167 + 12 pull
legs); real loopback stub seat e2e in dwm-top
test-menu-launch.sh (svc82 arm + svc86 markers/focus +
svc87 deposit 64x48 nonzero=3072, bridge pull bound
source=seat, dwm_top painted_px=exact_px=3072, PPM
pixel-read exact, env drift rc=2 no file); vmci-seat
cargo 35+12+3; neighbours FAIL=0: plasma-shell 43,
weston-nest 17, launch-split 29, profile-overlay 33,
app-catalog 29. Limits exact: membrane, established=
false always; one surface per pull, pixel file is the
presenter handoff (no live IVSHMEM/Wayland/KWin paint),
stub seat is not a guest, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: live presenter
loop pulling/painting on frame seq change + input route
from dwm_top pointer into svc87 queue under same binding;
guest agent originates markers/frames live (Mikal exact
yes).

2026-12-24 live presenter loop + dwm_top pointer route
(membrane): relevance plain -- seat ring owns shared
truth both sides paint into, one root/session/shell/
profile; guest native frames must paint host-side live
and host pointer input must reach the guest window, only
for the bound one-user session, or it is two shells not
one. shell_bridge presenter_loop / CLI --frame-presenter
<hwnd> --seat --out --ticks N --interval S
[--pointer-file f]: bounded ticks, each tick re-resolves
seat-fetched binding + svc87 snapshot, pulls pixels and
atomically repaints the pixel file only on seq change
(first paint counts), unchanged seq pulls no pixels;
drift/unarmed/incomplete/torn/unknown/stale refuse that
tick whole, old pixel file kept exact, never fake/zero
pixels, never paint unbound, exact per-tick + done lines
(seq/painted/unchanged/refused/input-queued/input-
refused), any refusal exits 2. dwm_top scripted pointer
records (RT_FRAME_POINTER, labelled scripted=1, no real
Wayland pointer claim) in pointer_file route once each
via route_frame_input_to_seat under the same seat-fetched
binding gate; bad record/hwnd mismatch/drift queue
nothing, count input-refused. dwm_top bounded reload
(RT_FRAME_RELOAD_TICKS/INTERVAL_MS) polls the repainted
pixel file pre-present, seq change revalidates+paints,
torn/drift reload keeps old frame exact. Proof container:
test_shell_bridge.py PASS=183 FAIL=0 (179 + 4 presenter
legs); real loopback stub seat e2e in dwm-top
test-menu-launch.sh PASS=679 FAIL=0 (seq3 painted once,
unchanged no pull, seq4 deposit+repaint while dwm_top
reload-polls, reload_checked=60 changed=1 refused=0,
painted_px=exact_px=3072, PPM pixel-read seq4 bar exact
old bar gone, torn=0, pointer x=32 y=24 recorded,
queued-input=1, env drift rc=2 queues nothing still 1,
outside pointer records nothing); neighbours FAIL=0:
plasma-shell 43, weston-nest 17, launch-split 29,
profile-overlay 33, app-catalog 29. Limits exact:
membrane, established=false always; bounded loop only
(no infinite daemon), one surface, pixel file is the
presenter handoff (dwm_top reload is pre-present poll,
no in-process live Wayland/KWin surface), scripted
pointer only, stub seat is not a guest, no PC/VM/guest
run, not driver-ready, not fully built. Next seam:
in-process presenter repaint on Wayland/KWin surface +
real pointer capture under same binding; guest agent
originates markers/frames live (Mikal exact yes).

Popup grab/dismiss + owned minimize/restore
(2026-12-24, membrane): 12-field win records
|grab|min parsed exact (grab popup-only, bad
grab/min refuse whole), hidden derived under
minimized owner, minimized top button unpressed,
focused hidden dialog does not press owner, click
route appends restore=[...] for minimized chain
(modal target respected), dismiss_route routes
grabbed popup to guest intent. shell_bridge
snapshot grab/min/hidden suffixes carry through
exact, lying hidden refuses whole, sink dismiss
emits svc86 dismiss|id. seat.js mirrors plasma.
Proof: plasma PASS=67, shell_bridge PASS=195.
established=false, no PC/VM/guest/KWin run, not
driver-ready, not fully built.

2026-12-24 icon reference in seat/task records (membrane):
win record optional field 13 icon-ref ('-' = none), seat
snapshot suffix icon=<ref> carries through shell_bridge
with full prefix padding; task_buttons/taskButtons expose
icon = explicit ref, else catalog app icon_ref by group,
else '-'; tasks QML paints Kirigami.Icon from it (fallback
'window'). Bad icon refuses state/snapshot whole. Proof
container: plasma-shell PASS=72, shell_bridge PASS=196
(public) FAIL=0. Limits exact: membrane, established=
false; no guest agent originating icon= live yet, no icon
file/hash transport, no PC/VM/guest run, not driver-ready,
not fully built.

2026-12-24 Start-menu consumption of catalog/icon/task
records (membrane): relevance plain -- Start is where Windows
apps launch from the Linux shell; menu and task buttons must
paint one icon/pressed truth from the seat, not two lists.
plasma_shell.start_menu = catalog.menu_entries (start apps,
name order, same icon-ref task buttons fall back to) +
running (top win group = app id) + pressed (that group's
task button pressed, focused modal presses owner, minimized
unpressed); menu_click_route emits the 'launch <id>
[side=host|guest]' record shell_bridge.sink already consumes
(svc89 launch split decides there, widget claim never
trusted), unknown/non-Start app and unavailable side refuse
fail-closed. Start seat.js mirrors parse (app + extended
win) / menuEntries / menuClickRoute, taskButtons/hidden
glued from tasks seat.js as-is; Start QML fullRepresentation
paints entries (Kirigami.Icon, pressed highlight, running
marker), click = launch, right-click = other side. Proof
container: plasma-shell PASS=82 FAIL=0 (was 72); seat.js run
under bun on the test state, menu JSON + routes match Python
exactly. Limits exact: membrane, established=false; QML not
compiled/rendered (no qmllint/plasmawindowed), sink not run
here (container python has no json module), no guest agent
originating catalog live, no PC/VM/guest run, not
driver-ready, not fully built.

2026-12-24 Start-button pressed-state sync (membrane):
relevance plain -- one shell paints one pressed truth;
task buttons and menu entries already pressed from seat
focus, Start button alone always painted unpressed green
even with its menu open. plasma_shell.start_button(state,
expanded) = label start + pressed=expanded (widget-local
menu truth, never seat-claimed) + guest_awake seat truth +
route=start_route(state); CLI --start-button [expanded].
Start seat.js startButton mirrors it; Start QML compact
button paints oliveDark when pressed, startGreen otherwise
(same pressed paint as task buttons). Proof container:
plasma-shell PASS=87 FAIL=0 (was 82); startButton under bun
matches Python awake/asleep x expanded/unpressed; sink CLI
now runs here (container python 3.12.3 has json again):
shell_bridge --click guest-focus -> svc86-click, exit 0;
test_shell_bridge PASS=234 FAIL=0. Limits exact: membrane,
established=false; QML not compiled/rendered, expanded is
local not seat-synced across sides, no PC/VM/guest run,
not driver-ready, not fully built.

2026-12-24 classic task-button right-click menu
(membrane): relevance plain -- Mikal confirmed classic
right-click; the one Olive taskbar both sides paint into
needs the classic Restore/Minimize/Close menu routed
through the seat ring, linux windows kwin-side, guest
windows as intents the guest arm applies, no second
KDE menu. plasma_shell.task_menu/task_menu_route:
Restore/Minimize/Close only (no Move/Size/Maximize --
seat carries no max truth to paint them from); guest
minimized truth decides Restore vs Minimize enabled, a
modal child disables Close (dialog blocks owner close)
and route refuses modal-open modal=<id>; owned/popup
(not-task-window), stale, bad action, not-minimized,
already-minimized, modal-cycle refuse fail-closed.
Linux records carry no minimized field (6-field kwin
record), so Restore/Minimize both stay enabled and the
KWin scripts (weston_nest KWIN_MINIMIZE/RESTORE/CLOSE_
SCRIPT, internalId match as RAISE) are idempotent --
no invented truth. Guest Restore rides the click
coupling (svc86 click| to modal target, restore chain
+ focus); guest Minimize/Close are new host-originated
svc86 intent verbs task-minimize|id / task-close|id
(vmci-seat Rust + shell-merge + guest C seat_core
byte-exact, queue minimize/close intents, seat
re-checks top/min/modal, win-remove purges) --
minimize|/restore| stay guest-originated truth, host
never fakes min state. shell_bridge sink consumes
'task <action> <id> route=...' recomputed from state
under the same bound-session gate as click;
sink_to_seat forwards task-minimize/task-close over
svc86, linux actions emit kwin-<action>-script and
send nothing to the seat. Tasks seat.js mirrors
taskMenu/taskMenuRoute exact; tasks QML right-click
paints the menu (disabled greyed from seat truth),
entry click emits the route record. Proof container:
plasma-shell PASS=107 FAIL=0 (was 94), shell_bridge
PASS=206 FAIL=0 (was 196 public), tasks seat.js under bun
menu JSON + routes match Python exactly (35 lines),
vmci-seat cargo test 39+12+3 PASS, shell-merge
PASS=24 FAIL=0, guest C harness 418 PASS RESULT PASS
all. Limits exact: membrane, established=false; QML
not compiled/rendered, KWin scripts not run on KWin,
guest agent does not yet apply minimize/close intents
live (drain kinds staged in seat only), dismiss svc86
line still not forwarded by sink_to_seat (pre-existing
gap, next seam candidate), no PC/VM/guest run, not
driver-ready, not fully built.

Dismiss forwarding (2026-12-24 weave): sink_to_seat now
forwards the svc86 dismiss|id line sink() emits for a
grabbed popup, same bound-session gate and honest seat
refusal shape as click/tray/task intents; guest agent
already drains/applies kind 3. test_shell_bridge
PASS=246 FAIL=0 (was 244), plasma-shell PASS=107.
Membrane, established=false, no PC/VM/guest run.

Tray icon click intent (2026-12-24 weave): relevance plain --
one Olive tray both sides paint; a host click on a guest tray
icon was accepted route=guest-tray by the seat and silently
dropped (no intent queued), so the guest never saw it. Now
tray-click|<icon> queues a kind-7 tray intent in seat state
(vmci-seat Rust + shell-merge + guest C seat_core byte-exact,
deduped, tray-remove purges, snapshot ids=[...,tray:<id>]),
guest agent drains it (shell_agent_apply_intent kind 7,
markers/bad ids never reach apply); identity/profile marker
clicks refuse marker-tray at plasma_shell/trayclock seat.js/
seat/sink whole. Win32 tray apply fails closed -1 exact:
tray origination carries no owner hwnd/uID/callback yet, so
delivery is not faked -- next seam is tray origination
carrying owner. Proof container: plasma-shell PASS=108
(was 107), shell_bridge PASS=247 (was 246), vmci-seat cargo
39+12+3, shell-merge PASS=24, guest C harness 393 PASS
(was 392) RESULT PASS all, mingw guest exe compiles.
Membrane, established=false, QML unrendered, no PC/VM/guest
run, not driver-ready, not fully built.

Tray hidden/overflow (2026-12-24 weave): state tray-add
may carry trailing hidden:0|1 (absent visible/keep,
malformed bad-tray-hidden refuses whole in
plasma_shell.parse_state; shell_bridge snapshot parser
carries seat ' hidden=1' suffix into the record and
back). tray_buttons + trayclock seat.js trayButtons
exclude hidden/overflow from the main row, markers
still excluded, order preserved, tray_hidden_count /
trayHiddenCount count only, no invented overflow UI;
hidden click still routes guest-tray. Proof container:
plasma PASS=113 (was 108), shell_bridge PASS=248 (was
247), seat.js (trayclock/tasks/start) under bun exact.
Membrane, established=false, QML unrendered, no PC/VM/
guest run, not driver-ready, not fully built.

Tray right-click context (2026-12-24 weave): relevance
plain -- one Olive tray both sides paint; left click
reached the guest (kind 7) but right-click had no verb
at all, so a guest app's tray menu (the classic way to
quit/settings) was unreachable from the host bar. Now
tray-context|id end to end: plasma_shell.tray_context /
tray_overflow_context + trayclock seat.js/QML right
button (main row + overflow popup), shell_bridge sink +
sink_to_seat forwards under the same bound-session gate,
vmci-seat + shell-merge + guest C seat_core queue a
distinct pending kind (guest kind 8, left+right both
queue, dedup per kind, tray-remove purges both,
snapshot ids=[tray:...,tray-context:...]), guest agent
drains/applies kind 8 posting the real originated-owner
callback: WM_RBUTTONUP classic, VERSION_4
WM_CONTEXTMENU (Microsoft NOTIFYICONDATA: shell sends
WM_CONTEXTMENU not RBUTTONUP under VERSION_4; source
learn.microsoft.com NOTIFYICONDATAA). Markers incl.
tray:start refuse marker-tray whole everywhere (Start
right-click is host taskbar menu, not a guest callback);
stale/visible-overflow refuse exact; no owner originated
= apply fails closed -1, menu-open never faked (posted
only). Proof container: plasma PASS=121 FAIL=0,
shell_bridge PASS=215 FAIL=0 (public subset; private 253), vmci-seat cargo 41+12 PASS,
shell-merge PASS=28 FAIL=0, guest C harness 471 PASS (public; private 435)
RESULT PASS all, mingw guest exe compiles, seat.js
trayContext under bun matches Python exact. Membrane,
established=false, QML unrendered, no PC/VM/guest run,
not driver-ready, not fully built.

Tray icon-ref (2026-12-24 weave): relevance plain --
seat ring owns shared tray truth both sides paint, but
tray records carried titles only, so the host Olive
tray painted text where the guest paints icons. Now
trailing |icon:<ref|-> on tray-add/update after
owner/hidden, ref format/validation exact win
field-13 icon-ref ('-' none, 1..256, no lead/trail
space, no control), bad/misplaced/marker icon refuses
bad-tray-icon whole, absent update keeps, icon:-
clears, hidden/overflow + click/context unchanged.
Guest agent originates icon:win-<exe group> when the
Explorer TrayItem hIcon is present (hIcon itself is
Explorer-process-local and never crosses; identity
ref, not pixels -- pixel extraction later seam,
Microsoft GetIconInfo/About Icons:
learn.microsoft.com/windows/win32/api/winuser/nf-winuser-geticoninfo).
Wired guest agent -> guest C seat_core -> vmci-seat ->
shell-merge -> shell_bridge snapshot icon= -> plasma
tray_buttons/tray_overflow -> trayclock seat.js/QML
Kirigami icon, plus dwm-top presenter tray|id|tip|icon
+ tile glyph. Proof container: plasma PASS=126 (was
121), shell_bridge PASS=256 (was 253), vmci-seat cargo
42+12+3, shell-merge PASS=29 (was 28), guest C harness
446 PASS (was 435), cross_e2e Rust<->C PASS (4 stale
pending counts in its script fixed: tray intent was
uncounted), shell-agent PASS=38 incl Wine, mingw guest
exe compiles, seat.js tray icon under bun matches
Python exact. Membrane, established=false, QML
unrendered, no PC/VM/guest run, not driver-ready,
not fully built.

Tray/task/menu icon paint resolution (2026-12-24 weave):
relevance plain -- seat ring owns shared tray/task truth
both sides paint, but host models painted raw win-<group>
identity refs as Kirigami icon names; win-* is not a
freedesktop name, so guest tray/task icons painted
missing-icon on the Olive bar. Now paint_icon resolves
win-<group> through the svc88 catalog app id=<group>
when its icon-ref is paintable (not win-*, not '-'),
else '-' (QML 'window' fallback, never a fake app
icon); non-win refs pass exact; raw ref stays icon_ref
in tray_buttons/tray_overflow/task_buttons/start_menu.
seat.js mirrors exact in trayclock (app records now
parsed there), tasks, and start (catalog fallback by
group + paint). QML unchanged, already paints
modelData.icon with '-' fallback. Proof container:
plasma PASS=130 FAIL=0 (was 126), shell_bridge
PASS=256 FAIL=0, seat.js tray/task/menu paint under
bun matches Python exact. Membrane, established=false,
QML unrendered, icon pixels still later seam (identity
ref only), no PC/VM/guest run, not driver-ready, not
fully built.

Task-button toggle (2026-12-24): clicking the already
focused top window's Olive task button minimizes it
(classic Windows taskbar), clicking minimized restores.
click_route/clickRoute emit 'task minimize <id>
route=guest-minimize|kwin-minimize toggle=1'; sink
recomputes from seat state (plain click claim included)
and routes svc86 task-minimize (guest kind 5) or the
KWin minimize script, never focus/raise. Modal child
takes the click, owned/popup direct click focuses,
pressed clears only from guest min/focused truth.
Proof container: plasma PASS=134 FAIL=0, shell_bridge
PASS=258 FAIL=0. Membrane, established=false, QML
unrendered, no PC/VM/guest run, not driver-ready, not
fully built.

Tray double-click (2026-12-24 weave): relevance plain --
one Olive tray both sides paint; left click (kind 7) and
right-click context (kind 8) reached the guest, but the
classic double-click default action (open/restore the
app) had no verb at all, so a guest tray app could not
be opened from the host bar the way its own shell opens
it. Now tray-dblclick|id end to end: plasma_shell.
tray_dblclick/tray_overflow_dblclick + trayclock seat.js/
QML onDoubleClicked (main row + overflow popup; first
click already queued kind 7, same sequence the guest
shell sends), shell_bridge sink + sink_to_seat forwards
under the same bound-session gate, vmci-seat +
shell-merge + guest C seat_core queue a distinct
pending kind (guest kind 9, click+context+dblclick all
queue, dedup per kind, tray-remove purges all three,
snapshot ids=[tray:...,tray-context:...,
tray-dblclick:...]), guest agent drains/applies kind 9
posting the real originated-owner callback
WM_LBUTTONDBLCLK classic and VERSION_4 (mouse-message
event in low word; Microsoft NOTIFYICONDATA,
learn.microsoft.com/windows/win32/api/shellapi/
ns-shellapi-notifyicondataa). Markers incl. tray:start
refuse marker-tray whole everywhere; stale/visible-
overflow refuse exact; no owner originated = apply
fails closed -1, app-open never faked (posted only).
Proof container: plasma PASS=137 FAIL=0 (was 134),
shell_bridge PASS=263 FAIL=0 (was 258), vmci-seat cargo
43+12+3 PASS, shell-merge PASS=31 FAIL=0 (was 29),
guest C harness 454 PASS RESULT PASS all, cross_e2e
Rust<->C PASS, mingw guest exe compiles, seat.js
trayDblclick under bun matches Python exact. Membrane,
established=false, QML unrendered, no PC/VM/guest run,
not driver-ready, not fully built.

Tray middle-click (2026-12-24 weave): relevance plain --
one Olive tray both sides paint; left (kind 7), right
context (kind 8) and double-click (kind 9) reached the
guest, but middle-click had no verb at all, so a guest
tray app that answers WM_MBUTTONUP (classic shell sends
it to the NOTIFYICONDATA callback) could not be reached
from the host bar. Now tray-middleclick|id end to end:
plasma_shell.tray_middleclick/tray_overflow_middleclick
+ trayclock seat.js/QML Qt.MiddleButton (main row +
overflow popup), shell_bridge sink + sink_to_seat
forwards under the same bound-session gate, vmci-seat +
shell-merge + guest C seat_core queue a distinct pending
kind (guest kind 10, click+context+dblclick+middleclick
all queue, dedup per kind, tray-remove purges all four,
snapshot ids carry tray-middleclick:...), guest agent
drains/applies kind 10 posting the real originated-owner
callback WM_MBUTTONUP classic and VERSION_4
(mouse-message event in low word; Microsoft
NOTIFYICONDATA, learn.microsoft.com/windows/win32/api/
shellapi/ns-shellapi-notifyicondataa). Markers incl.
tray:start refuse marker-tray whole everywhere;
stale/visible-overflow refuse exact; no owner originated
= apply fails closed -1, app action never faked (posted
only). Proof container: plasma PASS=140 FAIL=0 (was
137), shell_bridge PASS=268 FAIL=0 (was 263), vmci-seat
cargo 43+12+3 PASS, shell-merge PASS=33 FAIL=0 (was
31), guest C harness 462 PASS RESULT PASS all (was
454), cross_e2e Rust<->C PASS, mingw guest exe compiles,
seat.js trayMiddleclick under bun matches Python exact.
Membrane, established=false, QML unrendered, no
PC/VM/guest run, not driver-ready, not fully built.

Start right-click choose-side (2026-12-24 weave):
relevance plain -- approved ring plan launch split is
right-click choose side, same icon/profile/saves, but
the Start item right-click silently flipped to the
other side (single-side items launched with no choice
shown) and a guest choice never crossed the seat
(sink_to_seat seat|none for every launch). Now
plasma_shell.start_menu_context/menu_context_route +
start seat.js menuContext/menuContextRoute (bun parity
exact) paint the plain Open here / Open in guest menu
in Start QML (tasks right-click pattern, disabled =
catalog side missing or guest asleep, no silent flip);
choice emits explicit launch <id> side=host|guest.
shell_bridge sink parses the record exact (extra
tokens/markers/bad side refuse whole), guest decision
emits svc86 launch|<id>|guest and sink_to_seat
forwards it under the bound-session gate (host choice
stays host, seat|none). vmci-seat + shell-merge +
guest C seat_core queue pending kind launch (guest
kind 11, dedup exact, snapshot ids launch:<id>,
host/local side + marker + bad catalog id refuse
whole byte-exact; catalog truth stays host sink-side,
no svc86 purge source, labelled). Guest agent drains
kind 11 into its Start-menu .lnk launch registry
(landed same day, guest/vmci-answerer/README):
exact enumerated target ShellExecuteA, unknown/
stale/marker/bad id refuses, never faked from an
app id. Proof container: plasma PASS=146 FAIL=0
(was 140), shell_bridge PASS=274 FAIL=0 (was 268),
vmci-seat cargo 43+12+3 PASS, shell-merge PASS=34
FAIL=0 (was 33), guest C harness 470 PASS RESULT PASS
all (was 462), cross_e2e Rust<->C PASS, seat.js
menuContext under bun matches Python exact. mingw
absent in container at re-check (was present at beat
start; system dirs wiped mid-beat, python json/shutil
likewise -- bridge re-run used /tmp-only shims, first
274 run needed none), so guest exe compile unproven
this beat. Membrane, established=false, QML
unrendered, no PC/VM/guest run, not driver-ready,
not fully built.
