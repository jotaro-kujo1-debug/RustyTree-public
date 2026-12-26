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

2026-12-24 rt-publish catalog as shell menu/association
source (membrane): relevance plain -- seat ring owns
shared truth both sides paint into, one root/session/
shell/profile; Start menu + double-click associations
paint/resolve from the ONE published catalog. Candidates
svc89 launch-split consuming svc88 and svc86 session
markers into the sink were verified already landed, so
this was the next open seam (rt-publish README Next).
publish_bridge (rt-publish/) parses the rt-publish catalog
text as-is (enabled exe guest-root rules mirrored),
enabled entries become svc88 app records (placement
local=host, guest=guest, demand=host+guest preferred
guest), all extensions become assoc|<id>|<ext>|<priority>|
<enabled>|<mime> state records (disabled kept for
disabled-only refusal; enabled assoc naming no painted
app refuses state whole). build_state/write_state/seat
writer/watcher thread assoc_records; CLI --write/
--write-seat/--watch-seat take --publish-catalog FILE
--profile-ref REF (plus existing --catalog merge). Sink
open-file <path> [side=...] resolves association
(priority/disabled/unknown rules as Rust resolver) then
svc89 launch split decides side; intent + file line +
would-run argv only, nothing launches. Proof container:
rt-publish/test_publish_bridge.py PASS=43 FAIL=0;
neighbours plasma-shell 67, app-catalog 29, launch-split
29, openshell-wine 31, rt-publish Rust PASS=13, all
FAIL=0; shell_bridge/profile-overlay suites need temp
writes this exec sandbox denies python (EPERM at
mkdtemp, pre-existing): in-memory-FS harness run
shell_bridge PASS=192 FAIL=3 (3 subprocess CLI legs read
state file the harness cannot share), profile-overlay
PASS=33 FAIL=0 -- disk atomicity not proven by harness.
Limits exact: membrane, established=false always; no
seat transport for assoc records, svc89 intent has no
file field yet (file rides its own sink line), icon hash
'-' unhashed, no real launcher/guest agent executing,
no PC/VM/guest run, not driver-ready, not fully built.
Next seam: same resolver over seat to real guest agent
(Mikal exact yes), placement into rt-slice fragment
policy, guest agent originates catalog/frames live.

2026-12-24 svc91 association/launch resolver over the
seat (membrane): relevance plain -- seat ring owns shared
truth both sides paint into; one root/session/shell/
profile, file associations / launch decisions resolve
over the seat to the guest arm under the bound one-user
session, not a second local list, so host double-click
and guest Start menu agree. Verified open first: sink
open-file resolved locally from state assoc records and
sink_to_seat sent nothing for it (seat|none). svc91
(next free after svc90) request/response in shell_bridge:
sink_to_seat open-file first resolves the armed tuple
from the svc86 snapshot (drift/incomplete/torn/state-
marker mismatch refuse, zero svc91 traffic; seat unarmed
refuses unarmed-session, a decision never rides unbound),
then sends bound sid/session/profile + file + side
choice; seat-side AssocResolveStub (container only, owns
published catalog apps + assoc records + guest-awake
truth) resolves assoc (publish_bridge rules as-is) then
side (launch_split svc89 as-is) and answers assoc + svc89
intent + file + would-run argv under the bound line.
Host consumes ONLY that answer (bound line/file echo/
intent id+session/explicit side/argv shape validated
exact, lying/torn refuse whole; local state assocs/apps/
guest-awake never consulted -- test state carries a
conflicting txt->steam assoc, seat txt->notepad wins).
Nothing launches. Proof container: shell_bridge
in-memory-FS harness PASS=207 FAIL=5, the 5 being the
pre-existing subprocess CLI legs whose state file the
harness cannot share (sandbox denies python writes;
disk atomicity not proven by harness), 17 new svc91 legs
all pass incl. real loopback svc86+svc91 e2e; neighbours
rt-publish 43, plasma-shell 67, launch-split 29,
app-catalog 29, all FAIL=0. Limits exact: membrane,
established=false always; stub answerer is not a guest,
real guest agent origination of catalog/associations
stays staged/unproven (Mikal exact yes), svc89 intent
still has no file field (file rides its own line), no
real launcher, no PC/VM/guest/KWin run, not
driver-ready, not fully built. Next seam: rt-slice
placement consuming svc88 catalog + svc89 side decision
under bound session, then guest agent originates
catalog/frames live (Mikal exact yes).

2026-12-24 svc92 rt-slice placement over the seat
(membrane): relevance plain -- seat ring owns shared truth
both sides paint into; one root/session/shell/profile, which
side/root a published app's slices/files live on is decided
from the one published catalog + launch-split under the
bound one-user session, not a second local list, so host
Start, guest Start, and double-click agree. Verified open
first: rt-slice placement was a synthetic per-section
policy inside rt-slice alone, no catalog/svc89/session.
svc92 (next free after svc91) request/response in
shell_bridge, svc91 shape as-is: sink_to_seat place first
resolves the armed tuple from the svc86 snapshot (drift/
incomplete/torn/state-marker mismatch refuse, zero svc92
traffic; seat unarmed refuses unarmed-session), then sends
bound sid/session/profile + app id + side choice; seat-side
SlicePlaceStub (container only, owns svc88 catalog apps +
slice-source identities + guest-awake truth) decides side
(launch_split svc89 as-is) and answers svc89 intent + svc92
placement record (host-local host-only, guest-warm
guest-only, managed both-sides demand; one-copy root =
catalog profile-ref/save-ref, host symlink / guest junction
both name that root, slice source from catalog; app with
no slice source refuses). Host consumes ONLY that answer
(bound line/intent/placement-side/root/link/slice validated
exact, lying/torn refuse whole; local state apps never
consulted -- test state carries notepad host-only under a
different profile, seat guest-warm wins). Local sink place
refuses unknown-click: no local placement path. Nothing
launches, copies, or touches a real profile. Proof
container: shell_bridge in-memory-FS harness PASS=228
FAIL=5, the 5 being the pre-existing subprocess CLI legs
whose state file the harness cannot share (sandbox denies
python writes; disk atomicity not proven by harness), 21
new svc92 legs all pass incl. real loopback svc86+svc92
e2e; neighbours rt-publish 43, plasma-shell 67,
launch-split 29, app-catalog 29, all FAIL=0. Limits exact:
membrane, established=false always; stub answerer is not a
guest, rt-slice fragment fetch/policy still synthetic and
not driven by svc92 yet, real guest agent origination of
catalog/slices stays staged/unproven (Mikal exact yes), no
real launcher/profile copy, no PC/VM/guest/KWin run, not
driver-ready, not fully built. Next seam: overlay watcher/
profile swap-back consuming bound session, or guest agent
originates svc87 frames live staged code-only; guest agent
originates catalog/frames live (Mikal exact yes).

2026-12-24 icon reference in seat/task records (membrane):
win record optional field 13 icon-ref ('-' = none), seat
snapshot suffix icon=<ref> carries through shell_bridge
with full prefix padding; task_buttons/taskButtons expose
icon = explicit ref, else catalog app icon_ref by group,
else '-'; tasks QML paints Kirigami.Icon from it (fallback
'window'). Bad icon refuses state/snapshot whole. Proof
container: plasma-shell PASS=72, shell_bridge PASS=234
(private) FAIL=0. Limits exact: membrane, established=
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
PASS=244 FAIL=0 (was 234), tasks seat.js under bun
menu JSON + routes match Python exactly (35 lines),
vmci-seat cargo test 39+12+3 PASS, shell-merge
PASS=24 FAIL=0, guest C harness 382 PASS RESULT PASS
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
shell_bridge PASS=253 FAIL=0, vmci-seat cargo 41+12 PASS,
shell-merge PASS=28 FAIL=0, guest C harness 435 PASS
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

Task menu Maximize (2026-12-24 weave): relevance plain
-- one Olive taskbar both sides paint; classic menu had
Restore/Minimize/Close only because seat carried no
maximized truth to paint Maximize from. Now guest
maximized truth end to end: svc86 win 13-field trailing
max:0|1 (max:1 top only, bad-maximized whole), snapshot
max=1, host state field 14 max:0|1, plasma_shell +
tasks seat.js menu Restore/Minimize/Maximize/Close
(Maximize disabled minimized/maximized guest truth,
linux all enabled kwin setMaximize(true,true) --
KWin 6 scripting API develop.kde.org/docs/plasma/kwin/
api, maximizeMode 3 full), route task maximize
route=guest-maximize, shell_bridge sink + sink_to_seat
forwards task-maximize under bound-session gate,
vmci-seat + shell-merge + guest C seat_core queue
pending kind maximize (guest kind 12, dedup, win-remove
purges, snapshot ids maximize:...), guest agent
originates IsZoomed max truth and drains/applies kind
12 ShowWindow SW_MAXIMIZE verified IsZoomed, next poll
re-originates max:1, never faked seat-side.
Restore-from-maximized still rides minimized click
coupling only, labelled next seam; no Move/Size (no
truth). Proof container: plasma PASS=148 FAIL=0 (was
146), shell_bridge PASS=277 FAIL=0 (was 274), vmci-seat
cargo 44+12+3 PASS, shell-merge PASS=35 FAIL=0 (was
34), guest C harness 488 PASS RESULT PASS all,
cross_e2e Rust<->C PASS, mingw guest exe compiles,
tasks seat.js under bun matches Python exact, weston-
nest PASS=24, window-host build ok. Membrane,
established=false, QML unrendered, no PC/VM/guest run,
not driver-ready, not fully built.

Task menu Restore-from-maximized (2026-12-24 weave):
relevance plain -- one Olive taskbar both sides paint;
Restore was enabled only minimized and rode click
coupling, so a maximized guest window could not be
restored from the classic menu. Now Restore enabled
minimized or maximized guest truth (linux all enabled
kwin restore), route task restore route=guest-restore,
neither refuses not-restorable whole (stale/owned/
marker/bad-action likewise), shell_bridge sink +
sink_to_seat forwards task-restore under bound-session
gate, vmci-seat + shell-merge + guest C seat_core queue
pending kind task-restore (guest kind 13, dedup,
win-remove purges, snapshot ids task-restore:...),
guest agent drains/applies kind 13 ShowWindow
SW_RESTORE verified not-IsZoomed and not-IsIconic,
next poll re-originates clearing max/min truth, never
faked seat-side; click coupling kind 4 stays the
task-button click path. Proof container: plasma
PASS=149 FAIL=0 (was 148), shell_bridge PASS=279
FAIL=0 (was 277), vmci-seat cargo 45+12+3 PASS,
shell-merge PASS=36 FAIL=0 (was 35), guest C harness
507 PASS RESULT PASS all, cross_e2e Rust<->C PASS,
mingw guest exe compiles, tasks seat.js under bun
matches Python exact (36 lines, 0 diffs). Membrane,
established=false, QML unrendered, no PC/VM/guest run,
not driver-ready, not fully built.

Task-button new instance (2026-12-24 weave): relevance
plain -- one Olive taskbar both sides paint into;
middle-click / Shift-click on a running app's button
now opens a new instance on the owning side (classic
Windows taskbar), same icon/profile. App id is the win
group exact (guest sanitize_group exe basename = kind
11 launch registry id shape, linux resourceClass =
catalog id); guest route task-new-instance
route=guest-launch app=<group> emits the existing svc86
launch|<app>|guest intent in the sink (guest .lnk
registry is authority for the exe path, unknown id
refuses guest-side whole, no path invented host-side),
linux route=host-launch rides svc89 launch split
explicit host (catalog decides, stale app refuses
whole, intent + would-run argv only). Modal child and
minimized/maximized truth do not block; stale/owned/
popup/bad-group refuse whole, route recomputed in sink,
widget claim never trusted. tasks QML accepts
MiddleButton + ShiftModifier, seat.js mirror exact.
Proof container: plasma PASS=153 FAIL=0 (was 149),
shell_bridge PASS=283 FAIL=0 (was 279), tasks seat.js
under bun matches Python exact on guest/linux/owned/
stale/bad-group. Membrane, established=false, QML
unrendered, no PC/VM/guest run, not driver-ready, not
fully built.

Tray tooltip (2026-12-24 weave): relevance plain --
one Olive taskbar both sides paint into; guest tray
hover text (real szTip) now crosses the seat as
trailing |tooltip:<text|-> after icon and paints as
QML ToolTip on main-row + overflow delegates, visible
only on hover with real text ('-' = none known, no
ToolTip, label never faked as hover truth).
plasma_shell parse_state/tray_buttons/tray_overflow
carry tooltip, tray_tooltip refuses marker/stale
exact; shell_bridge snapshot tooltip= last (spaces
exact) -> record, _tray_record carries it back;
trayclock/tasks/start seat.js mirror parse (bad/
marker/misplaced skipped whole). Proof container:
plasma PASS=159 FAIL=0 (was 153), shell_bridge
PASS=286 FAIL=0 (was 283), seat.js x3 under bun
matches Python exact. Membrane, established=false,
QML unrendered, no PC/VM/guest run, not driver-ready,
not fully built.

Window attention/flashing (2026-12-24 weave):
relevance plain -- one Olive taskbar both sides paint
into; guest flashing truth now crosses the seat as
win field 15 |flash:0|1 after max and the host task
button paints the classic blinking orange attention
state while not pressed (widget-local blink phase,
flashing truth seat/guest-owned). plasma_shell
parse_state/task_buttons carry flashing, focused/
owned/malformed flash refuses whole bad-win-flashing;
shell_bridge snapshot flash=1 -> field-15 record
exact (max:0 carried), focused/owned snapshot flash
refuses whole; tasks/start/trayclock seat.js mirror
parse, tasks QML Timer blink. Proof container:
plasma PASS=162 FAIL=0 (was 159), shell_bridge
PASS=288 FAIL=0 (was 286), seat.js x3 under bun
matches Python exact. Membrane, established=false,
QML unrendered, no PC/VM/guest run, not driver-ready,
not fully built.

Task-button tooltip (2026-12-24 weave): relevance
plain -- one Olive taskbar both sides paint into;
hovering a guest window's host task button shows that
window's real full title from guest seat truth, never
stale/marker/exe-label. plasma_shell parse_state
strips trailing |tooltip:<text|-> after any win form
(top only text, tooltip:-/absent = '-' none,
malformed/misplaced/non-top bad-win-tooltip whole),
task_buttons carry tooltip, task_tooltip refuses
marker/stale/non-top exact; shell_bridge snapshot
tooltip= last -> state trailing |tooltip: exact,
owned/malformed snapshot tooltip refuses whole;
tasks/start/trayclock seat.js mirror parse, tasks
taskButtons/taskTooltip + QML ToolTip hover (delay
400, "-" shows nothing). Linux windows originate
caption tooltip via weston-nest kwin_to_records
(tooltip:- when no caption, never group label).
Proof container: plasma PASS=166 FAIL=0 (was 162),
shell_bridge PASS=290 FAIL=0 (was 288), weston-nest
PASS=25 FAIL=0, seat.js x3 under bun matches Python
exact. Membrane, established=false, QML unrendered,
no PC/VM/guest run, not driver-ready, not fully built.

Clock/calendar click (2026-12-24 weave): relevance
plain -- one Olive taskbar/tray both sides paint into;
the tray clock was a dead label, now clicking it does
the classic thing: toggles the host Olive calendar
flyout (Sunday-first 6x7 grid, adjacent-month days
dimmed, today oliveDark/white, prev/next month nav),
pressed paint while open, hover tooltip is the full
host date. Host clock truth only: sink record
'clock-click route=host-calendar open=0|1'
(plasma_shell clock_route/clock_button/calendar_model,
trayclock seat.js clockClick/clockButton/calendarModel
mirror, weston-nest clock_route mirror); shell_bridge
validates exact shape (bad-clock-record whole),
recomputes route, emits host-calendar, no svc86 guest
intent faked, works guest awake or asleep,
sink_to_seat sends snapshot only seat|none. Bad
calendar date refuses whole bad-calendar-date, never
a clamped/zero grid. Open/nav widget-local paint
truth like Start expanded / tray overflow, never
seat-claimed. Proof container: plasma PASS=172
FAIL=0 (was 166), shell_bridge PASS=294 FAIL=0 (was
290), weston-nest PASS=26 FAIL=0 (was 25), trayclock
seat.js under bun matches Python exact (route/button/
Dec-2026+leap-Feb grids/refusals). Membrane,
established=false, QML unrendered (no qmllint in
container), no PC/VM/guest run, not driver-ready,
not fully built. Next seam: clock right-click taskbar
menu (Adjust date/time, Taskbar settings) host route,
or tray icon pixel extraction.

Clock right-click taskbar menu (2026-12-24 weave):
relevance plain -- one Olive taskbar/tray both sides
paint into; right-clicking the tray clock now opens
the classic taskbar context menu host-side instead of
nothing: Adjust date/time... / Taskbar settings, both
host truth (host clock paints the label, Olive bar is
the host bar), enabled guest awake or asleep, pressed
paint while open, closes calendar/overflow and vice
versa. Sink records exact: 'clock-context
route=host-taskbar-menu open=0|1' on toggle,
'clock-menu adjust-date-time route=host-datetime' /
'clock-menu taskbar-settings
route=host-taskbar-settings' on entry (plasma_shell
clock_menu/clock_context_route/clock_menu_route,
trayclock seat.js clockMenu/clockContext/
clockMenuRoute mirror, weston-nest mirror);
shell_bridge validates exact shape (bad-clock-record
whole on malformed/mismatched claim), recomputes
route, emits host-taskbar-menu/host-datetime/
host-taskbar-settings token, marker action refuses
marker-clock, unknown bad-clock-action, no svc86
guest intent faked (guest settings never opened),
sink_to_seat sends snapshot only seat|none. No
Lock/Toolbars/Task Manager entries invented: seat
carries no such host truth yet. Proof container:
plasma PASS=177 FAIL=0 (was 172), shell_bridge
PASS=301 FAIL=0 (was 294), weston-nest PASS=27
FAIL=0 (was 26), trayclock seat.js under bun matches
Python exact (menu/context/routes/refusals). Host
settings surface itself not launched by sink (token
only, membrane). Membrane, established=false, QML
unrendered (no qmllint in container), no PC/VM/guest
run, not driver-ready, not fully built. Next seam:
tray icon pixel extraction, or host settings surface
launch behind host-datetime/host-taskbar-settings
tokens.

Taskbar empty-area right-click menu (2026-12-24
weave): relevance plain -- seat ring owns shared
truth both sides paint into; right-clicking empty
Olive taskbar area (tasks widget fill area past the
buttons) now opens the classic menu host-side
instead of nothing. Backed entries only: Show the
desktop (existing per-window minimize verbs --
guest svc86 task-minimize per guest target, KWin
minimize script per linux target; targets recomputed
exact in the record, guest already-minimized
excluded, owned/popup ride owner, modal cycle
refuses whole, no windows = disabled +
no-windows-to-minimize) and Taskbar settings (host
token, same as clock menu, no guest intent). No
Cascade/Tile/Task Manager entries: seat carries no
such truth yet, absent and refused
bad-taskbar-action, never dead items. Sink records
exact: 'taskbar-context route=host-taskbar-menu
open=0|1', 'taskbar-menu show-desktop
route=seat-show-desktop targets=[...]',
'taskbar-menu taskbar-settings
route=host-taskbar-settings' (plasma_shell
taskbar_menu/taskbar_context_route/
taskbar_menu_route/show_desktop_targets, tasks
seat.js taskbarMenu/taskbarContext/taskbarMenuRoute
mirror, weston-nest mirror); shell_bridge validates
exact (bad-taskbar-record whole on malformed/stale
target claim), marker refuses marker-taskbar,
sink_to_seat forwards each guest task-minimize in
target order, host-only entry seat|none. Proof
container: plasma PASS=182 FAIL=0 (was 177),
shell_bridge PASS=308 FAIL=0 (was 301), weston-nest
PASS=28 FAIL=0 (was 27), tasks seat.js under bun
matches Python exact (menu/context/routes/
refusals). Membrane, established=false, QML
unrendered (no qmllint in container), no PC/VM/guest
run, not driver-ready, not fully built. Next seam:
host settings launch behind host-datetime/
host-taskbar-settings tokens, or tray icon pixel
extraction.

Seat envelope (2026-12-24): sink_to_seat wraps each
svc86 intent env|host|epoch|lsn|<record>, allocating
epoch/LSN from the seat snapshot envelope truth
(snapshot_envelope; fresh/legacy seat = epoch 1
lsn 1), sequential per record, accepted line carries
env=host:<epoch>:<lsn>. Replay/concurrent sink refuses
duplicate-lsn at the seat, honest refusal, no double
click. Snapshot envelope lines validated exact
(dup origin / guest-before-host / non-canonical /
established lie refuse whole); wl_client presenter
accepts the same lines. Proof container:
shell_bridge PASS=318 FAIL=0, plasma PASS=182,
weston PASS=28, wl parse_snapshot extract probe
envelope ok/bad exact (full wl build blocked in
container: wayland-protocols missing, pre-existing).
Membrane, established=false, QML unrendered, no
PC/VM/guest run, not driver-ready, not fully built.
Next seam: host settings launch behind
host-datetime/host-taskbar-settings tokens.

Host settings launch (2026-12-24 weave): relevance
plain -- one Olive taskbar/tray both sides paint
into; Adjust date/time was a token to nowhere, now
the sink emits the real would-run argv behind it:
plasma_shell.host_settings_argv('host-datetime') =
['systemsettings','kcm_clock'] (kcm_clock verified
as KDE Date and Time module in kcmshell6 module
list; systemsettings <module> opens it), sink line
'argv ["systemsettings", "kcm_clock"]' after the
host-datetime token, nothing launches from the sink
(same would-run pattern as svc89 launch split), no
svc86 guest intent, seat|none. Taskbar settings
stays honest: no verified standalone surface exists
(Plasma panel/applet config lives inside
plasmashell, no CLI/KCM opens the applet configure
dialog, tasks applet ships no config page yet), so
both clock-menu and taskbar-menu taskbar-settings
emit token + 'refused no-host-settings-surface
host-taskbar-settings', never a guessed command
dressed as settings. Marker/unknown token refuses
bad-host-settings-token whole. weston-nest
host_settings_argv mirror exact. Proof container:
plasma PASS=184 FAIL=0 (was 182), shell_bridge
PASS=318 FAIL=0 (exact-shape checks updated),
weston-nest PASS=29 FAIL=0 (was 28). Membrane,
established=false, QML unrendered, argv not
executed, no PC/VM/guest run, not driver-ready,
not fully built. Next seam: tray icon pixel
extraction, or tasks applet config page so
host-taskbar-settings gets a real surface.
Tray icon pixels (2026-12-24 weave): relevance plain
-- seat ring owns shared truth both sides paint
into; guest tray icons painted from win-<exe>
catalog icon-ref show wrong art when the real tray
icon differs, so real guest pixels cross the seat
and host Olive tray paints them. plasma_shell
parse_state trailing |px:<-|16:<2048 lower hex>>
after icon, before tooltip (bad/marker/misplaced
bad-tray-px whole, absent re-add keeps, px:- clears);
tray_buttons/tray_overflow carry px + icon_px PNG
data URI (paint_px: BGRA->RGBA, stored zlib,
deterministic), catalog icon-ref fallback when '-',
malformed/marker pixels never paint. shell_bridge
snapshot px= before tooltip= -> record |px: exact,
marker/malformed snapshot refuses whole. trayclock
seat.js mirror exact (trayPxDataUri byte-exact
paint_px, bun parity), tasks/start seat.js parse px
so records never skip there; trayclock QML paints
icon_px ahead of catalog icon in main row + overflow
popup, QML unrendered. Proof container: plasma
PASS=191 FAIL=0, shell_bridge PASS=321 FAIL=0,
bun trayclock JS==Python URI byte-exact + tasks/
start parse exact. Membrane, established=false,
QML unrendered, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: real
guest HICON extraction helper (Explorer-process
handle blocks enumeration-only extraction), or
tasks applet config page for host-taskbar-settings.

Start menu search (2026-12-24 weave): relevance plain
-- one catalog crosses the seat (svc88) and both Start
faces paint it, so search filters that same start=1
list, never a second invented app list.
plasma_shell.start_search(state, query): every token
must substring-match label or id (case-insensitive),
ranking exact label/id, then prefix, then word
prefix, then substring, ties keep start_menu name
order; empty query = start_menu exact, non-Start
apps never surface even on exact name, no match =
empty list, bad query (not str, over 64, '|' or
control) refuses bad-search-query whole.
start_search_route = Enter: top match menu_click_route
launch record exact (sink/svc89 decide side, claim
never trusted), empty/no match refuses
no-search-match. Query is widget-local paint input,
never crosses the seat, so no new guest verb.
Start seat.js menuSearch/menuSearchRoute mirror exact
(bun parity, 10 queries byte-identical ids/routes);
Start QML search TextField (Search programs, max
64) filters the repeater via root.searchEntries,
No matches label, Enter launches top match and
clears/closes, Escape clears, opening Start clears
a stale query. Proof container: plasma PASS=202
FAIL=0 (was 191), shell_bridge PASS=321 FAIL=0.
Membrane, established=false, QML unrendered, no
PC/VM/guest run, not driver-ready, not fully built.
Next seam: pinned/quick-launch catalog truth, or
Alt-Tab order from seat focus history.

Tasks applet config surface (2026-12-24 weave):
relevance plain -- the host Olive taskbar is one
face of the seat ring; Taskbar settings was a token
to a refusal, now it opens a real host surface.
org.rustytree.tasks ships contents/config/main.xml
(showLabels Bool default true, buttonWidth Int
default 160), contents/config/config.qml (Taskbar
tab), contents/ui/configGeneral.qml (KCM.SimpleKCM
page, cfg_showLabels/cfg_buttonWidth aliases,
width 48-320). Tasks main.qml reads
Plasmoid.configuration live (labels off = 42px
icon-only buttons, out-of-range width falls back
160, defaults = pre-config paint exact) and the
taskbar-menu Taskbar settings click emits the sink
record exact plus triggers the internal configure
action, opening that dialog in-widget.
host_settings_argv('host-taskbar-settings') now
returns 'surface plasmoid-configure
org.rustytree.tasks' (sink token + descriptor, no
guessed argv, no svc86 guest intent); weston-nest
mirror exact. Honest limit: the clock-menu entry
(trayclock applet) emits the same token/descriptor
but cannot open another applet's dialog -- no
verified cross-applet API, not guessed; opening
works from the taskbar menu / applet Configure.
Sources: KDE widget Configuration + KF6 porting
docs (contents/config layout, SimpleKCM root,
cfg_ aliases, internal configure action).
Proof container: plasma PASS=205 FAIL=0 (was 202),
shell_bridge PASS=321 FAIL=0, weston-nest PASS=29
FAIL=0, main.xml well-formed, no qmllint in
container. Membrane, established=false, QML
unrendered, no PC/VM/guest run, not driver-ready,
not fully built. Next seam: real guest HICON
extraction helper, or pinned/quick-launch catalog.

Pinned / quick-launch catalog truth (2026-12-24 weave):
relevance plain -- seat ring owns shared truth both
sides paint into, guest taskbar pinned row and host
Olive quick-launch row are one list under one
root/session/shell/profile. Guest agent enumerates
the real per-user pinned folder (%AppData%\Microsoft\
Internet Explorer\Quick Launch\User Pinned\TaskBar,
one .lnk per pin; order = name-sorted shortcut order,
Taskband registry order not parsed yet, labelled)
beside Start Programs, originates pin-add|id|order /
pin-update / pin-remove svc86 truth after
tray:identity/tray:profile markers; seat (Rust +
guest C + shell-merge mirrors) stores pins, snapshot
`pinned [id@order,...]`, host pin|/unpin| queue
guest kind 14/15 intents only (already-pinned /
not-pinned refuse, pin-add/remove purge stale
intents), guest creates/deletes the real pinned
shortcut and re-originates. Host: plasma_shell
pinned_buttons joins pins to svc88 catalog in guest
order (unknown-catalog pin paints nothing, markers
absent/bad paint+route nothing), tasks QML pinned
row before task buttons, click = launch record for
svc89/kind-11, right-click Unpin, Start context
Pin/Unpin entry; shell_bridge snapshot pinned line,
sink pin/unpin recomputed, sink_to_seat enveloped
forward. Presenter menu-launch validates pinned
line + pin/unpin pending and the shell envelope
line (missing envelope validation was the wine
presenter FAIL at 46bc71a, fixed here).
Proof container: plasma PASS=222 FAIL=0 (was 205),
shell_bridge PASS=334 FAIL=0 (was 321), weston-nest
PASS=30 FAIL=0, vmci-seat cargo 66 passed,
shell-merge PASS=41 FAIL=0, guest harness RESULT
PASS all (574 PASS lines), shell-agent script
PASS=56 FAIL=0 (was 50/1), mingw guest exe compiles.
Membrane, established=false, QML unrendered, no
PC/VM/guest run, not driver-ready, not fully built.
Next seam: real guest HICON extraction helper, or
Taskband pinned-order parsing.

Pin/Unpin from the task button (2026-12-24 weave):
relevance plain -- one pinned row under one
root/session/shell/profile, reachable from the
running window itself, not only Start/pinned row.
task_menu gains Pin to taskbar / Unpin from taskbar
between Maximize and Close; app id is the window
group, enabled iff the existing pin_route/
unpin_route succeeds exact (catalog guest side,
guest awake, SID/session/profile markers valid,
already/not pinned), so a linux window of a
dual-side app pins the guest profile row and a
host-only/unknown group paints disabled, never a
kwin pin invented host-side. Route
'task pin|unpin <id> route=guest-pin|guest-unpin
app=<id>', sink recomputes from the window and
expands to the existing svc86 pin|/unpin| intent
(guest kind 14/15, real pinned shortcut created/
deleted guest-side, pin-add/pin-remove re-originates;
host never flips pinned state). Tasks seat.js mirror
exact (bun-executed), QML generic menu repeater
paints the fifth entry. Proof container: plasma
PASS=225 FAIL=0 (was 222), shell_bridge PASS=337
FAIL=0 (was 334). Membrane, established=false, QML
unrendered, no PC/VM/guest run, not driver-ready,
not fully built. Next seam: drag reorder task
buttons, or Start recent/frequent from seat truth.

Alt-Tab MRU focus history (2026-12-24 weave):
relevance plain -- seat ring owns shared truth both
sides paint into; Alt-Tab order is focus truth, so
the switcher order comes from observed seat focus,
one list for linux + guest windows, never a second
host-only history. Writer (shell_bridge build_state
prior_mru, threaded through write_state / seat
writer / svc90 watcher via _prior_mru on the state
file) emits `mru|<top-id>|...`: current focused top
(or focused owned/popup's top owner) first, prior
survivors next, closed windows drop, never-observed
windows never added; corrupt prior state refuses
whole, old file untouched. plasma_shell parse_state
validates mru whole (dup/unknown/non-top/second
line bad-mru/duplicate-mru); alt_tab model = current,
observed history, then never-observed in state order
labelled observed=0, minimized/flashing included,
owned/popup ride owner; alt_tab_route steps wrap
(no current: first Tab = mru head), tail is existing
click_route exact, bad steps / <2 windows /
wrap-to-current refuse whole. Sink validates exact
record, recomputes, expands to existing svc86-click
(modal target) / KWin raise only -- no new guest
verb, toggle-minimize never fires; sink_to_seat
forwards enveloped, stale claim = zero click sent.
Tasks seat.js altTab/altTabRoute mirror exact (bun
parity: order + routes + refusals byte-identical);
start/trayclock parsers ignore the mru line.
Proof container: plasma PASS=238 FAIL=0 (was 225),
shell_bridge PASS=346 FAIL=0 (was 337), weston-nest
30, launch-split 29, profile-overlay 33,
openshell-wine 31 FAIL=0; app-catalog 28/1 FAIL
pre-existing at 237b3c3 (verified clean-tree),
untouched here. Membrane, established=false, no
global Alt+Tab key grab or switcher QML paint yet
(KWin owns the key; guest windows are not KWin
windows -- key path + paint owed), QML unrendered,
no PC/VM/guest run, not driver-ready, not fully
built. Next seam: drag reorder task buttons, or
Start recent/frequent from seat truth.

Start recent/frequent (2026-12-24 weave):
relevance plain -- seat ring owns shared truth both
sides paint into; Start history is shell truth, so
one writer-observed list paints both Start faces,
never a host-only recent list. Writer (shell_bridge
build_state prior_recent/prior_groups, threaded
through write_state / seat writer / svc90 watcher
via _prior_state on the state file, same carry as
mru) emits `recent|<app-id>:<uses>|...`
most-recent-first cap 16: a start=1 catalog app
whose top window newly appears heads the list
(same-publish batch keeps window order), uses+1
saturating 9999; bootstrap counts already-running
once, still-running never recounts, close+reappear
recounts, catalog-shrink drops, corrupt prior
refuses whole old file untouched, no observed app
= no line. plasma_shell parse_state validates
whole (dup/unknown/non-Start/bad count/second line
bad-recent/duplicate-recent); start_recent paints
stored order, start_frequent uses-desc tie recent
order, start_menu carries uses/recent_rank,
never-observed absent (history never invented),
click = existing launch record (svc89 decides).
Start seat.js parseState/menuRecent/menuFrequent
mirror exact (bun parity: order/uses/rank/running
+ bad-line skips identical); QML paints a Recent
section above the full list when no search query,
click emits menuClickRoute launch. Frequent model
wired, no separate Frequent QML section yet.
Proof container: plasma PASS=252 FAIL=0 (was 238),
shell_bridge PASS=354 FAIL=0 (was 346), weston-nest
30, launch-split 29, profile-overlay 33,
rt-publish 43 FAIL=0; app-catalog PASS=28 FAIL=1
pre-existing at 237b3c3, untouched. Membrane,
established=false, QML unrendered, no PC/VM/guest
run, not driver-ready, not fully built. Next seam:
drag reorder task buttons.

Drag-reorder task buttons (2026-12-24 weave):
relevance plain -- drag-reorder task buttons with
order as seat truth moves RustyTree toward Windows
apps on Linux under one root/session/shell/profile:
one window order both faces paint, never a
host-only widget list. State record
`task-order|<top-id>|...` in shell-state: listed
ids paint first in stored order, unlisted top
windows (new) paint after in state order;
task_buttons carries painted rank `order`.
plasma_shell parse_state validates whole
(dup/unknown/non-top/empty/second line
bad-task-order/duplicate-task-order);
task_reorder_route names the full painted order
after the move, own-slot drop refuses
task-order-unchanged, stale/non-top/bad index
refuse whole. Writer (shell_bridge build_state
prior_task_order, threaded through write_state /
seat writer / svc90 watcher via _prior_state)
carries order across publishes, closed windows
drop, new windows never added to the line until
a drag names the full order. Sink recomputes
exact (stale claim bad-task-order-record),
expands to the task-order seat line only -- no
svc86 guest verb faked, sink_to_seat sends no
click (seat|none); persist_task_order writes an
accepted drag back into the state file atomic
(validated whole, refusal leaves file untouched),
CLI --click task-reorder persists. Tasks seat.js
parseState/taskButtons/taskReorderRoute mirror
exact (bun parity: paint order + routes +
refusals byte-identical, bad line paints state
order); QML left-drag past 8px threshold moves
the button paint, drop emits the route and
suppresses the click toggle, plain click exact.
Proof container: plasma PASS=264 FAIL=0 (was
252), shell_bridge PASS=364 FAIL=0 (was 354),
weston-nest 30, launch-split 29, profile-overlay
33, rt-publish 43 FAIL=0; app-catalog PASS=28
FAIL=1 pre-existing at 237b3c3, untouched.
Membrane, established=false, QML unrendered,
guest RetroBar face does not consume task-order
yet (order truth is the shell-state seat record;
guest consumption owed, no verb invented), no
PC/VM/guest run, not driver-ready, not fully
built. Next seam: Frequent section in Start QML
painting seat truth, or nested-wsl-bridge puller
truth to seat/plasma Olive paint.

All Programs expand/collapse (2026-12-24 weave):
relevance plain -- one catalog crosses the seat
(svc88) and both Start faces paint it under one
root/session/shell/profile; the classic All Programs
disclosure is shell paint over that same truth, never
a second host-only app list. Recent paint was already
landed (b0976c1 truth + QML Recent section, Frequent
1e74a46, Pinned cf670d0), so this beat took the next
genuinely missing Start thread. plasma_shell
start_all_programs(state, expanded, query): collapsed
paints no catalog rows (Pinned/Recent/Frequent
sections still paint), expanded paints start_menu
exact, a search query overrides collapse via
start_search exact, non-bool expanded refuses
bad-all-programs and bad query bad-search-query
whole, count = catalog size (row paints only when
programs exist). Expanded is widget-local paint like
Start expanded / search query, never a seat record;
click on a catalog row = existing menuClickRoute
launch / right-click menuContext exact. Start seat.js
menuAllPrograms mirrors exact (bun parity:
collapsed/expanded/search/refusals/running
byte-identical); QML All Programs row after Frequent,
hidden during search, pressed paint while expanded,
resets collapsed on menu open, searchEntries now
reads menuAllPrograms entries. Proof container:
plasma PASS=281 FAIL=0 (was 274), shell_bridge
PASS=369 FAIL=0 (was 367). Membrane,
established=false, QML unrendered, no PC/VM/guest
run, not driver-ready, not fully built. Next seam:
toast click-through to seat raise, or nested-wsl
puller truth to seat/plasma Olive paint.

Toast click-through (2026-12-24 weave): relevance
plain -- seat ring owns shared truth both sides paint
into; a notification is shell truth, so the toast
stack paints from the same seat record the guest
arm originates, never a host-only notification list,
and clicking it raises the owning window under one
root/session/shell/profile. Grammar
`toast-add|toast:<id>|<linux:id|hwnd:id>|<title>` /
`toast-remove|toast:<id>` rides guest records through
weston_nest merge_records into shell-state;
plasma_shell parse_state validates whole (id slug,
owner top window either side, title 1..128, cap 8,
re-add updates in place, stale remove refuses).
toast_buttons paints seat order with owner side/title;
toast_click_route is raise-only -- focused owner
never toggle-minimizes (task-button click does,
toast click must not), modal child takes it,
minimized owner restores, linux owner kwin-raise,
stale toast/owner/modal-cycle refuse whole.
toast_dismiss_route dismisses without raising.
Sink recomputes exact, expands to the existing focus
path only (guest svc86-click to modal target, linux
KWin raise script; dismiss emits no guest verb) plus
the toast-remove seat line; persist_toast_remove
writes the removal back into the state file atomic
(click dismisses, Windows shape; refusal leaves the
file untouched, nothing raised). Trayclock seat.js
parseState/toastButtons/toastClick/toastDismiss
mirror exact (bun parity: paint + routes + refusals
byte-identical, bad/owner-not-top skipped in paint);
QML toast stack above the tray, click raises, X
dismisses. Proof container: plasma PASS=296 FAIL=0
(was 281), shell_bridge PASS=378 FAIL=0 (was 369),
weston-nest PASS=31 FAIL=0 (was 30), launch-split
29, profile-overlay 33, rt-publish 43 FAIL=0.
Membrane, established=false, QML unrendered, guest
agent does not originate toast-add yet (balloon/
notification origination owed, grammar + host paint/
click/dismiss wired), no PC/VM/guest run, not
driver-ready, not fully built. Next seam: guest
toast origination, or nested-wsl puller truth to
seat/plasma Olive paint.

Guest toast origination (2026-12-24 weave, later
beat): guest shell agent originates toast-add/
toast-remove exact grammar above (slug, owner
current top window, title sanitized, cap 8, re-add
in place, remove before owner win-remove, after
SID/session/profile markers); svc86 seat_core +
Rust vmci-seat/shell-merge accept + snapshot
`toasts [...]` exact, snapshot_records emits
toast-add into shell-state so this stack paints
guest truth, presenter lists toast lines. Win32
notification-listener seam originates zero until
owner truth exists (balloon/toast windows expose
no owner hwnd), labelled exact. Proof container:
harness 592/0, shell-agent script 37/0 SKIP=1
(Wine absent), vmci-seat 52+12+3, shell-merge
42/0, plasma 296/0, shell_bridge 380/0,
weston-nest 31/0. Membrane, established=false,
QML unrendered, no PC proof, not driver-ready,
not fully built. Next seam: nested-wsl puller
truth to seat/plasma Olive paint.

Taskbar click-kind completion (2026-12-24 weave,
later beat): relevance plain -- one Olive taskbar
both sides paint into, classic Windows middle/shift
semantics as seat truth. Task-button middle/Shift
new-instance was already wired end to end
(task_new_instance_route, tasks QML, sink svc86
launch kind 11 / svc89 host); the gaps were pinned
buttons (MouseArea accepted left/right only, middle
dead) and Shift+right-click (inline QML condition
routed it to new-instance; classic is the window
menu). plasma_shell task_click_kind(button, shift)
classifies task + pinned alike: middle (Shift or
not) / Shift+left = new-instance, right (Shift or
not) = menu, plain left = click, unknown button /
non-bool shift refuses bad-click-kind whole.
tasks seat.js taskClickKind mirrors exact (bun
parity matrix byte-identical); QML pinned row now
accepts MiddleButton and both rows classify through
Seat.taskClickKind -- pinned new-instance emits the
existing pinnedClickRoute launch record (pinned
launch is a new instance, svc89/kind-11 decides),
task new-instance/menu/click routes unchanged,
sink recomputes every route, widget claim never
trusted. Proof container: plasma PASS=299 FAIL=0
(was 296), shell_bridge 380/0, weston-nest 31/0,
launch-split 29/0, profile-overlay 33/0. Membrane,
established=false, QML unrendered, no PC/VM/guest
run, not driver-ready, not fully built. Next seam:
nested-wsl puller truth to seat/plasma Olive paint.

Taskbar Jump List (2026-12-24 weave): relevance plain
-- seat ring owns per-app recent/pinned Jump List
truth, host Olive shell paints it, clicks route back
through seat, one root/session/shell/profile.
jump-add|<app>|<pinned|recent|task>|<order 0..15>|
<label>|<target> / jump-remove guest profile truth
(cap 64, re-add updates in place, stale/bad refuse
whole); plasma jump_list paints Pinned/Recent/Tasks
above the classic window menu and pinned Unpin
(markers gate paint whole, asleep disabled), click
jump_route key-only 'jump <app> <section> <order>
route=guest-jump', sink recomputes + queues svc86
jump| intent kind 16, guest executes its originated
target -- host never names a path. seat.js/QML mirror
exact (bun parity byte-identical), snapshot jumps
segment + pipe lines through shell_bridge, menu-
launch presenter lists jump truth + pending. Proof
container: plasma PASS=312 FAIL=0 (was 299),
shell_bridge 383/0 (was 380), weston-nest 32/0,
vmci-seat 53+12+3, shell-merge 43/0, guest harness
605 PASS, shell-agent 69/0 SKIP=0 (Wine leg ran).
Membrane, established=false, QML unrendered, Win32
AutomaticDestinations source honestly zero until
app-id mapping proven, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: nested-wsl
puller truth to seat/plasma Olive paint.

Frame/input keyboard hop (2026-12-24 weave): relevance
plain -- guest native windows paint/input only for the
bound one-user session, one root/session/shell/profile;
pointer input reached the guest window but host keys
never did (svc87 kind 4 valid on the wire, no host record
grammar carried it, presenter routed pointer only).
Now frame-key hwnd/seq kind=4 x=0 y=0 code=<VK 1..255>
flags=<down1/up2 exclusive, +4 mod> established=false
records in presenter key_file (--key-file) route through
route_frame_input_to_seat under the same seat-fetched
binding gate; bad VK/flags/hwnd/marker/missing file queue
nothing, count input-refused exact. dwm_top RT_FRAME_KEY
=code,flags scripted mirror (dwm-top README). Proof
container: shell_bridge PASS=385 FAIL=0 (was 383),
plasma PASS=312 FAIL=0, launch-split 29/0,
profile-overlay 33/0, seat-vsock 51/0. Membrane,
scripted input only, no real Wayland keyboard claim,
established=false, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: nested-wsl
puller truth to seat/plasma Olive paint.

Route-badge paint (2026-12-24 weave): relevance plain --
seat ring owns shared truth both sides paint into; the
agreed svc89 launch route now paints on the host Olive
shell or Mikal cannot see/choose which side an app runs
on, one root/session/shell/profile. Seat consumer
guest_records() emits route-badge|<app>|<side>|<mode>
presenter lines app-sorted; shell_bridge.build_state
pulls them before the svc86 merge, malformed/duplicate/
wrong-mode refuses whole, badge whose app left the
catalog or whose side was withdrawn drops (refusal
clears paint, catalog-shrink precedent); parse_state
refuses a badge naming no catalog app/unoffered side
whole. start_menu + pinned_buttons carry route_badge/
route_mode/route_pressed, Start QML paints [host]/[guest]
suffix, plain click honours the badge side (explicit
right-click side wins), sink dispatch stays svc89 intent
+ would-run argv only, nothing launches. Epoch restart
clears routes at the consumer so badge paint clears.
JS mirrors in start + tasks seat.js (bad badge clears
all badge paint there, python refuses whole). Proof
container: plasma PASS=320 FAIL=0 (was 312),
shell_bridge 391/0 (was 385), seat-vsock 102/0 (was 91),
launch-split 29/0, weston-nest 32/0, app-catalog 28/1
known pre-existing. Membrane, established=false, QML
unrendered in container, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: tray-add/
tray-remove inner verbs over KIND_SEAT vsock with
identity/session/profile markers (markers still cannot
originate over vsock), then guest shell agent svc86.

Tray/markers over vsock (2026-12-24 weave): that seam
landed in nested-wsl-bridge -- tray-add/update/remove
inner verbs (vmci-seat grammar exact) incl.
tray:identity/tray:profile/tray:start originate over
KIND_SEAT, guest_records() tray lines feed build_state
so the armed one-user tuple binds from vsock markers
with no presenter-side injection, Olive tray paints,
sink tray-click carries session identity, epoch
restart clears. Proof: seat-vsock PASS=124 FAIL=0
(was 102), plasma 320/0, shell_bridge 391/0.
Membrane, established=false, QML unrendered, no
PC/VM/guest run, not driver-ready, not fully built.
Next seam: toast/jump inner verbs over KIND_SEAT,
then guest shell agent svc86 live origination.

Toast truth over vsock (2026-12-24 weave): that seam
landed for toast in nested-wsl-bridge -- toast-add/
toast-remove inner verbs (vmci-seat grammar exact,
owner current top window, cap 8, re-add in place,
win-remove cascade) originate over KIND_SEAT,
guest_records() toast lines feed build_state so the
Olive toast stack paints vsock truth and click/
dismiss routes consume it, epoch restart clears.
Proof: seat-vsock PASS=146 FAIL=0 (was 124), plasma
320/0, shell_bridge 391/0. Membrane,
established=false, QML unrendered, no PC/VM/guest
run, not driver-ready, not fully built. Next seam:
jump inner verbs over KIND_SEAT, then guest shell
agent svc86 live origination.

Jump List truth over vsock (2026-12-25 weave): that seam
landed for jump in nested-wsl-bridge -- jump-add/
jump-remove inner verbs (vmci-seat grammar exact,
section pinned/recent/task, order 0..15, cap 64,
re-add in place) originate over KIND_SEAT,
guest_records() jump lines feed build_state so the
Olive Jump List paints vsock truth and the click
route stays key-only, epoch restart clears. Proof:
seat-vsock PASS=166 FAIL=0 (was 146), plasma 320/0,
shell_bridge 391/0. Membrane, established=false,
QML unrendered, no PC/VM/guest run, not driver-ready,
not fully built. Next seam: click inner verbs over
KIND_SEAT, then guest shell agent svc86 live
origination.

Frame/input wheel hop (2026-12-25 weave): relevance
plain -- guest native windows paint/input only for the
bound one-user session, one root/session/shell/profile;
pointer and key input reached the guest window but host
scroll never did (svc87 kind 3 valid on the wire, no
host record grammar carried it, presenter routed
pointer/key only). Now frame-wheel hwnd/seq kind=3
x/y surface-local code=<signed delta nonzero
-12000..12000> flags=0 established=false records in
presenter wheel_file (--wheel-file) route through
route_frame_input_to_seat under the same seat-fetched
binding gate, delta converted to u32 bits never
clamped; zero/oversize delta/hwnd/marker/missing file
queue nothing, count input-refused exact. dwm_top
RT_FRAME_WHEEL=x,y,delta scripted mirror (dwm-top
README). Proof container: shell_bridge PASS=393 FAIL=0
(391+2 wheel legs), dwm-top wheel legs 3/3 PASS in
menu-launch run (full legs 670/21, 21 pre-existing
stale shell-taskbar status-format expectations).
Membrane, scripted input only, no real Wayland wheel
claim, established=false, no PC/VM/guest run, not
driver-ready, not fully built.

KWin executor on sink_to_seat (2026-12-25 weave):
relevance plain -- seat ring owns shared truth both
sides paint into, one taskbar; guest clicks crossed
env|host but linux clicks on the vmci seat path
silently seat|none, script pair dropped whole (nested
dispatch wired last beat, this path named still
dropping). sink_to_seat(kwin=executor) now validates
each kwin-<action>-script pair whole before any effect
(known marker, body exactly the weston_nest template
with a sanitized linux id, else kwin-script-drift),
runs guest sends and script executions in sink line
order (show-desktop mixes both arms), kwin|executed=N
line; no executor wired refuses kwin-unbound whole
before any send, non-callable refuses kwin-drift
before seat traffic, executor refusal labelled
kwin-executor with earlier effects landed. CLI
--click-seat wires no executor yet, so a linux click
there now refuses rc2 instead of silent success.
Proof container: shell_bridge PASS=403 FAIL=0
(393+10 kwin legs), plasma 320/0, weston-nest 33/0,
nested seat_vsock 663/0, bridge suite
34+24+16+31+22 FAIL=0, profile-overlay 33/0.
Membrane, established=false, executor is a wired
callable only (real host KWin loadScript/run over
D-Bus not run), no PC/VM run, not driver-ready, not
fully built.

Real KWin executor wired into CLI --click-seat
(2026-12-25 weave): relevance plain -- seat ring owns
shared truth both sides paint into, one taskbar; linux
clicks must act on the host arm (KDE/XPlasma Olive
shell), not refuse kwin-unbound at the CLI.
make_kwin_executor writes the validated script body to
a temp .js (absolute path), session-bus org.kde.KWin
/Scripting org.kde.kwin.Scripting.loadScript(path,name)
-> id, org.kde.kwin.Script.run on
/Scripting/Script<id> (KDE 6, legacy /<id> fallback),
unloadScript(name) must answer true; busctl --user
call transport, gdbus call fallback (GVariant-quoted
strings). API primary source KDE kwin scripting.h
v6.6.4 raw.githubusercontent.com/KDE/kwin/v6.6.4/src/
scripting/scripting.h (confidence high), KDE5/6 path
split cross-checked kdotool D-Bus notes. Fail closed
rc2 refused kwin-executor + plain
kwin-executor-error|<reason> line: no
DBUS_SESSION_BUS_ADDRESS, no busctl/gdbus, empty body,
D-Bus rc!=0, bad loadScript reply, run failing both
paths, unloadScript not true. No fake success.
Proof container: shell_bridge PASS=414 FAIL=0
(403+11 executor/CLI legs, fake runner + real CLI
no-session-bus leg), plasma 320/0, weston-nest 33/0,
nested seat_vsock 663/0, nested bridge 34/0,
profile-overlay 33/0. Membrane, established=false,
not run against live KWin (no session bus in
container; host Plasma run is Mikal PC proof), no
PC/VM run, not driver-ready, not fully built.

Toast-remove crosses vmci seat (2026-12-25 weave):
relevance plain -- seat ring owns shared truth both
sides paint into, one taskbar/toast stack; a dismissed
toast must leave guest truth or the next snapshot
publish resurrects it on the Olive shell. sink()
emitted toast-remove|<id> on toast click/dismiss but
sink_to_seat dropped the line whole (guest click sent,
remove never; dismiss seat|none; nested dispatch
already forwarded it, this path was the labelled
difference). The vmci svc86 seat accepts toast-remove
as an exact host verb (vmci-seat toast-remove arm,
slug/stale validated whole), so sink_to_seat now
forwards the line env|host in sink order: guest toast
click sends click then remove (lsn+2), dismiss sends
remove only, linux toast click runs the KWin raise
then sends remove, kwin-unbound refuses whole before
any send, seat stale-toast refusal returns refused
seat-stale-toast with no success claim. No-seat
persist_toast_remove path unchanged. Proof container:
shell_bridge PASS=418 FAIL=0 (414+4 toast-seat legs,
1 leg updated click-only -> click+remove), plasma
320/0, nested seat_vsock 668/0. Membrane,
established=false, fake-sock seat replies (real seat
verb pre-existing, not re-run against guest), no
PC/VM/guest run, not driver-ready, not fully built.
Next seam: task-order| host verb on vmci svc86 seat
(drag reorder still seat|none on this path, nested
dispatch forwards it), then guest shell agent svc86
live origination (Mikal exact yes).

Task-order crosses vmci seat (2026-12-25 weave):
relevance plain -- seat ring owns shared truth both
sides paint into, one taskbar; a drag reorder must
reach the guest face or the two taskbars paint
different orders. sink() emitted task-order|<ids> on
drag but sink_to_seat dropped the line whole
(seat|none, persist file only; nested dispatch
already forwarded it, this path was the labelled
difference). vmci-seat now accepts task-order as an
exact host verb (grammar mirrors nested intent arm:
1..128 ids, no duplicates, linux:/hwnd: prefixed,
>=1 hwnd:, hwnd ids current top else stale-window/
not-task-window, bad-task-order whole; queues kind
task-order latest-wins, win-remove drops a pending
order naming the closed window), so sink_to_seat
forwards the line env|host when it names a hwnd:
id; linux-only order is host paint, stays seat|none,
never queue a no-op. Seat refusal returns refused
seat-<reason> with no success claim. Guest C
seat_core mirror not yet wired (Rust seat only).
Proof container: shell_bridge PASS=421 FAIL=0
(418+3 task-order-seat legs, 1 leg updated
seat|none -> sends-order), plasma 320/0, vmci-seat
cargo 69 passed (54+12+3, +1 task-order test),
nested seat_vsock 668/0. Membrane,
established=false, fake-sock seat replies + real
Rust seat verb in cargo test, no PC/VM/guest run,
not driver-ready, not fully built. Guest C seat_core task-order mirror landed
same day (kind 17, harness 619 PASS). Next seam:
guest shell agent svc86 live origination (Mikal
exact yes).

Native chunk pull mirror (2026-12-25 weave): relevance
plain -- seat ring owns shared truth both faces paint
into; vmci-seat/guest/wl presenter carry native frames
verbs 6-10, but this bridge capped snapshot at inline
1024/61440 and pulled verb 5 only, so a native guest
frame refused before the Olive face could paint it.
Snapshot caps now mirror vmci-seat native exact
(8192/33177600), frame_pixels_from_seat keeps verb 5
inline and assembles native surfaces verb 10 pull-chunk
sequential (bound line + surface record + chunk
offset/bytes exact per slice, whole checksum/nonzero
verified, mid-assembly refusal/drift refuses whole,
partial pixels never returned); presenter loop inherits
it unchanged. Proof container: shell_bridge PASS=432
FAIL=0 (427+5 native 256x192 4-chunk assembly, wire
verb10 offset/len, encode-bad, mid refusal, offset
drift), plasma 320/0. Membrane, established=false,
fake-sock seat replies, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: drained
guest run (Mikal exact yes).

Horizontal wheel (2026-12-25 weave): relevance plain
-- seat ring owns shared truth both faces paint into;
host tilt-wheel scroll refused horizontal-axis on the
Wayland face and flags pinned 0 on the record face,
so sideways scroll never reached the guest window.
svc87/svc74 kind=3 now carries flags=8
INPUT_FLAG_HORIZONTAL (vmci-seat InputEvent +
mouse_wheel constructor, guest C seat_core both
validators, this bridge _valid_input_event + frame-
wheel record flags 0|8): delta positive = right
(WM_MOUSEHWHEEL shape; Microsoft Learn WM_MOUSEHWHEEL
positive = rotated right, MOUSEEVENTF_HWHEEL=0x1000;
Wayland horizontal axis positive = scroll right,
value120 same sign -- so no sign flip, unlike
vertical). window-host axis_discrete/axis_value120
axis=1 queues code=+steps*120/+value120 flags=8,
axis>1 refuses bad-axis; dwm_top RT_FRAME_WHEEL
x,y,delta[,h] records flags=8, bad suffix rc=1;
guest input_win SendInput MOUSEEVENTF_HWHEEL when
flags&8. Other flag bits/zero/oversize refuse whole
every face. Proof container: shell_bridge PASS=433
FAIL=0 (432+1 horizontal presenter leg), plasma
320/0, vmci-seat cargo 59+12+3 (roundtrip +1
horizontal encode), guest C harness 772 PASS
(769+3 queue/refuse/drain flags=8), window-host
build clean test PASS=90 FAIL=0 (weston absent,
live leg SKIP -- horizontal queue unrun live),
dwm_top compile clean + direct scripted ,h record
exact flags=8 / bad suffix rc=1 (full menu suite
not re-run; prior PASS=670 FAIL=21 pre-existing
stale expectations), input_win stub-header syntax
clean (mingw absent, guest exe NOT compiled).
Membrane, established=false, no PC/VM/guest run,
not driver-ready, not fully built. Next seam:
drained guest run (Mikal exact yes).

X buttons (2026-12-25 weave): presenter pointer
validation code<=4 (3/4 XBUTTON1/2), frame-pointer
code=4 routes svc87 kind=2 exact, code=5 refuses
queues nothing. Proof: shell_bridge PASS=434
FAIL=0, plasma PASS=320 FAIL=0. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: drained
guest run (Mikal exact yes).

Mouse-leave (2026-12-25 weave): _valid_input_event
kind=5 (WM_MOUSELEAVE shape, code/flags 0) routes
frame-pointer kind=5 records bound exact; code=1
refuses queues nothing. Guest/window-host/dwm mirrors
in guest README. Proof: shell_bridge PASS=435 FAIL=0,
plasma PASS=320 FAIL=0. Membrane, established=false,
no PC/VM/guest run, not driver-ready, not fully
built. Next seam: drained guest run (Mikal exact yes).

Hover move (2026-12-25 weave): presenter routes
kind=1 hover records bound exact; seat input-coalesced
reply (tail move replaced in queue) validated exact
kind=1 code/flags 0, flags=1 record refuses. Proof:
shell_bridge PASS=436 FAIL=0, plasma 320/0. Membrane,
established=false, fake-sock seat replies, no PC/VM/
guest run, not driver-ready, not fully built. Next
seam: drained guest run (Mikal exact yes).

Cursor shape (2026-12-25 weave): svc87 snapshot
cursor lines parse exact (code/name agree, dup/bad
refuse whole), frame-surfaces cursor| lines, pixel
file header cursor=<name>, presenter shape-only
header rewrite without pixel pull, leave + close
(unknown-surface) reset default exact. Proof:
shell_bridge PASS=440 FAIL=0. Membrane,
established=false, fake-sock seat replies, no
PC/VM/guest run, not driver-ready, not fully built.
Next seam: drained guest run (Mikal exact yes).

Key release-all (2026-12-25 weave): _valid_input_event
kind=6 shape exact, frame-key kind=6 records route
bound, snapshot keys-down lines parse exact (sorted
unique codes, count match, dup/bad refuse whole),
frame-surfaces keys-down| lines. Proof: shell_bridge
PASS=445 FAIL=0. Membrane, established=false,
fake-sock seat replies, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: drained
guest run (Mikal exact yes).

Button release-all (2026-12-25 weave):
_valid_input_event kind=7 shape exact, frame-pointer
kind=7 records route bound, snapshot buttons-down
lines parse exact (sorted unique codes 0..4, count
match, dup/bad refuse whole), frame-surfaces
buttons-down| lines. Proof: shell_bridge PASS=450
FAIL=0. Membrane, established=false, fake-sock seat
replies, no PC/VM/guest run, not driver-ready, not
fully built. Next seam: drained guest run (Mikal
exact yes).

Key repeat (2026-12-25 weave): _valid_input_event
kind=4 flags 16 repeat down-only exact (repeat+up
and unknown bits encode None), frame-key flags=17
records route bound, seat repeat-not-pressed
refuses unpressed repeats. Proof: shell_bridge
PASS=451 FAIL=0. Membrane, established=false,
fake-sock seat replies, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: drained
guest run (Mikal exact yes).

Char-text (2026-12-25 weave): _valid_input_event
kind=8 scalar exact (surrogate/control/flags refuse),
frame-key kind=8 records route bound. Proof:
shell_bridge PASS=452 FAIL=0, plasma 320/0.
Membrane, established=false, fake-sock seat replies,
no PC/VM/guest run, not driver-ready, not fully
built. Next seam: drained guest run (Mikal exact
yes) / real xkb + text-input decode.

Focus-request (2026-12-25 weave): _valid_input_event
kind=9 exact (code/flags/hwnd0 refuse), frame-key
kind=9 records route bound seat-exempt. Proof:
shell_bridge PASS=453 FAIL=0. Membrane,
established=false, fake-sock seat replies, no
PC/VM/guest run, not driver-ready, not fully built.

Close-request (2026-12-25 weave): _valid_input_event
kind=10 exact (code/flags/hwnd0 refuse), frame-key
kind=10 records route bound seat-exempt. Proof:
shell_bridge PASS=454 FAIL=0. Membrane,
established=false, fake-sock seat replies, no
PC/VM/guest run, not driver-ready, not fully built.

Resize-request (2026-12-25 weave): _valid_input_event
kind=11 x=w y=h 1..8192 exact (oversize/code/
flags/hwnd0 refuse), frame-key kind=11 record
grammar carries size, presenter routes bound
seat-exempt, coalesced reply kind 11 accepted
exact. Proof: shell_bridge PASS=455 FAIL=0.
Membrane, established=false, fake-sock seat
replies, no PC/VM/guest run, not driver-ready,
not fully built.

Maximize/unmaximize-request (2026-12-25 weave):
_valid_input_event kind=12/13 exact (x/code/
flags/hwnd0 refuse), frame-key kind=12/13 records
route bound seat-exempt. Proof: shell_bridge
PASS=456 FAIL=0. Membrane, established=false,
fake-sock seat replies, no PC/VM/guest run, not
driver-ready, not fully built.

Fullscreen/unfullscreen-request (2026-12-25
weave): _valid_input_event kind=14/15 exact
(y/code/flags/hwnd0 refuse), frame-key
kind=14/15 records route bound seat-exempt.
Proof: shell_bridge PASS=457 FAIL=0. Membrane,
established=false, fake-sock seat replies, no
PC/VM/guest run, not driver-ready, not fully
built.

Guest fullscreen truth fs= (2026-12-25 weave):
snapshot fs=1 after flash= parses exact
(owned/minimized/malformed refuses whole) into
state field 16 |fs:1, plasma_shell + tasks
seat.js task button carries fullscreen with
pressed following focus exact. Proof:
shell_bridge PASS=459 FAIL=0, plasma-shell
PASS=323 FAIL=0. Membrane, established=false,
no PC/VM/guest run, not driver-ready, not
fully built.
