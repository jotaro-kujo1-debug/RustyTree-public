# lx-services/nested-wsl-bridge — nested WSL socket bridge

Membrane only, container-tested, established=false. No PC/guest touch.

Relevance plain: host Fedora owns nested WSL Ubuntu kernel; interop
calls become host calls. RustyTree stays pattern archive; this is
starting point (Mikal 2026-12-24).

Chain: WSL Ubuntu (L2, paravirtualized, NAT + sockets already
offered) --AF_VSOCK CID 2 port 40001--> guest Windows forwarder
(AF_HYPERV, service GUID 00009c41-facb-11e6-bd58-64006a7986d3,
registry GuestCommunicationServices entry needed guest-side)
--IVSHMEM ring record--> host Fedora ring reader. Socket is
doorbell/control; payload record rides shared ring pages guest
grants once. No direct WSL->Fedora kernel call exists; search
2026-12-24 found pieces only (virtio-fs, Kata vsock+virtio-fs,
WSL interop vsock 50000s, SMC ivshmem, DVH research, KVM relay
RFC), no shipped nested-kernel-to-outer-host project.

Built: `nested_wsl_bridge.py` — bounded record codec (magic RTNW,
kind interop-call/result/seat, session, seq, FNV checksum,
64KiB cap, torn/drift/checksum refuse whole), `WslVsockClient`
(real AF_VSOCK when present, injected stub in tests),
`GuestForwarder` shape model (validate, ring write, result),
`HostRingReader` (established=false).
Test: `test_nested_wsl_bridge.py` loopback socketpair stub e2e.

Interop cache (2026-12-24): kinds 10 push / 11 pull / 12 served.
WSL pushes changed state (`epoch=<n> lsn=<n>` header, `key\tvalue`
rows), guest `GuestInteropCache` serves, Fedora pulls since-LSN
(served header `epoch=<e> head=<h> established=false`, rows
`lsn\tkey\tvalue`). Same envelope semantics as svc86 seat: strictly
increasing LSN per epoch, duplicate/stale refuse whole atomically,
newer epoch resets, gap labelled by head jump. Forwarder routes
cache kinds only when a cache is wired; refused record writes no
ring bytes and consumes no LSN. Stream split/coalesce covered.
Test: `test_interop_cache.py` PASS=22.

Fedora puller (2026-12-24): `FedoraCachePuller` consumes kind-12
served rows into host/seat truth. Epoch adopted explicitly
(adopt resets; served epoch other than adopted refuses whole,
stale or newer -- resync is a decision, never silent), head
regression / replay LSN / LSN beyond head / head beyond rows
(push ack is not truth) / unsorted / dup key / established=true
all refuse whole atomically, truth untouched. applied advances
to head only after rows land; LSN gaps accepted. Stream intake
buffers split frames, applies coalesced frames in order, served
seq strictly increasing; `pull_once(sock)` exact-read form.
Test: `test_fedora_puller.py` PASS=31 (unit + split/coalesce +
e2e WSL push -> guest cache -> Fedora pull through forwarder).

Cache tombstones (2026-12-24): empty value = delete (grammar
previously refused, so no collision with real data). Guest
retains the tombstone at its LSN so pull-since serves the
delete to a puller already holding the key; puller removes it
from host truth atomically, unknown-key delete is a no-op with
applied still advancing, later set resurrects, epoch reset
clears tombstones, dup set+delete in one batch refuses whole.
`WslVsockClient.cache_push` takes None as the delete value.
Test: `test_cache_tombstone.py` PASS=16 (guest + puller + e2e
WSL set -> pull -> delete -> host truth key gone).

Cache full resync (2026-12-24): guest pull `epoch=0 since=0`
is discovery/snapshot, serving full retained state with a
`snapshot=1` header marker (since != 0 or empty cache refuses).
Puller marks truth stale on a newer-epoch served frame, head
regression at the adopted epoch (guest restart, same epoch
numbering), or head beyond served rows (uncovered LSN gap),
refusing that frame whole; while stale, delta frames and
`pull_request()` refuse, so no delta lands on stale state.
`begin_resync()` marks stale explicitly (transport drop: the
guest refuses a foreign-epoch pull with no reply, the drop is
the signal), `resync_request()`/`resync_once(sock)` pull the
snapshot. Only a snapshot frame is accepted while stale,
validated whole (epoch not older than adopted, rows in
[1, head], last row covers head, tombstones excluded) and
swapped atomically -- keys absent from the snapshot drop, a
refused snapshot leaves stale truth untouched and stale set,
unsolicited snapshot refuses. Bootstrap with no epoch adopted
is a resync; `adopt_epoch` stays the operator resync and
clears stale. Test: `test_cache_resync.py` PASS=24 (guest +
puller + e2e epoch bump through forwarder).

Seat envelope over vsock (2026-12-24): KIND_SEAT (3, reserved
since the codec landed, previously produced/consumed by nothing
-- forwarder refused it) now carries one svc86 seat record
verbatim, `env|guest|epoch|lsn|<record>`, guest-originated via
`GuestSeatOriginator`; `HostSeatConsumer` consumes it into host
seat truth (window/focus/taskbar) and acks KIND_SEAT_ACK (13)
`epoch=<e> lsn=<l> established=false`. Envelope rules mirror
svc86 exact: origin must be guest, canonical nonzero epoch/lsn,
stale epoch / duplicate-or-older lsn refuse whole atomically,
newer epoch resets window truth (guest restart), lsn commits
only on inner accept so a refused record retries same lsn.
Inner verbs are the window/focus/taskbar subset (win
6/8/10/12/13/14-field + trailing tooltip:, win-remove,
minimize, restore) plus pinned taskbar truth
(pin-add/pin-update/pin-remove, seat_core.c pin arm exact:
catalog id, markers never, order canonical 0..63 unique,
cap 64; host pin|/unpin| intents refuse unknown-record on
this guest-truth direction) with svc86 field rules/refusal
names; any other verb refuses unknown-record whole, never
dropped. `taskbar()` groups top windows, `focused_id()` is
the single focused window or None. `guest_records()` emits
consumer truth as presenter guest records (win 15-field
presenter grammar, icon '-' -- no icon ref on this wire,
none invented; pin-add order-sorted; sideless window id
refuses emission whole) and the test feeds them through
plasma-shell `shell_bridge.build_state` into
`pinned_buttons` paint + sink unpin route back, markers/
catalog as existing presenter inputs. Forwarder routes
kind 3 only when a seat consumer is wired; refused record
writes no ring bytes, gets no ack, consumes no lsn. Stream
split/coalesce + seq replay covered. Test:
`test_seat_vsock.py` PASS=91.

Launch-route truth over vsock (2026-12-24 weave): the svc89
launch intent (`launch_split.decide`, right-click explicit
side host-local vs guest-native) now crosses KIND_SEAT as
an inner record and both sides agree on it byte-exact.
`HostSeatConsumer(launch_apps=<svc88 merged catalog>,
launch_session_id=<bound one-user session>)` validates the
intent grammar exact, then agreement: unknown app, side
the catalog does not offer, profile/save ref drift, and
session mismatch (unbound included) refuse whole, routes
and lsn untouched; catalog or session unwired refuses
launch-unbound. Accepted routes land in `routes` (latest
decision per app, re-route wins, epoch restart clears),
`launch_routes()` re-emits the agreed svc89 lines.
Agreement truth only -- nothing launches, no executor
runs. Test: same `test_seat_vsock.py` (+20: decide ->
intent -> originator -> forwarder -> consumer agreement
guest + host-local + re-route, ring kinds, 10 refusal
shapes atomic, unbound/catalog-only consumers, retry lsn,
epoch clear, bad catalog at wire time).

Route-badge paint (2026-12-24 weave): agreed routes now
paint instead of dead-ending in launch_routes() --
guest_records() emits route-badge|<app>|<side>|<mode>
presenter lines app-sorted, plasma-shell build_state/
parse_state validate them against the catalog (shrink/
side-withdrawn clears that badge, malformed refuses
whole), Start/pinned faces paint route_badge +
route_pressed, plain click honours the badge, sink
dispatch would-run argv only. Epoch restart clears
routes so badge paint clears. Test: test_seat_vsock.py
PASS=102 FAIL=0 (+11 badge paint/refusal/epoch legs),
plasma 320/0, shell_bridge 391/0. Membrane,
established=false, nothing launches, no PC/VM run.

Tray/markers over vsock (2026-12-24 weave): tray-add/
tray-update/tray-remove inner verbs land in HostSeatConsumer
(grammar + refusal order/names mirror vmci-seat parse_tray_*
exact: owner suffix hwnd/uid/cb/ver, hidden/icon/px/tooltip
suffixes, markers refuse icon/px/tooltip, duplicate/stale,
cap 64; update absent suffix keeps, '-' clears). Markers
tray:identity (sid/session) + tray:profile + tray:start now
originate guest-side over KIND_SEAT; guest_records() emits
tray presenter lines (owner suffix stays seat-side, presenter
grammar has none) so build_state binds the armed one-user
tuple from vsock markers with no presenter-side injection,
Olive tray paints, sink tray-click carries the session
identity, armed mismatch refuses whole, epoch restart clears
tray+markers. Test: test_seat_vsock.py PASS=124 FAIL=0
(102+22 tray legs), plasma 320/0, shell_bridge 391/0,
weston-nest 32/0, launch-split 29/0, profile-overlay 33/0,
app-catalog 28/1 known pre-existing. Membrane,
established=false, nothing launched, no PC/VM run.

Toast truth over vsock (2026-12-24 weave): toast-add/
toast-remove inner verbs land in HostSeatConsumer
(grammar + refusal order/names mirror vmci-seat toast
arm exact: slug id, linux:/hwnd: owner, title 1..128,
cap 8, re-add updates in place keeping stack position,
owner must be a current top window in seat truth or
bad-toast-owner refuses whole, stale remove refuses,
win-remove cascades owned toasts). guest_records()
emits toast-add presenter lines stack-ordered so the
Olive toast stack paints vsock truth and click/dismiss
routes consume it; epoch restart clears. Test:
test_seat_vsock.py PASS=146 FAIL=0 (124+22 toast legs),
plasma 320/0, shell_bridge 391/0. Membrane,
established=false, nothing launched, no PC/VM run.

Jump List truth over vsock (2026-12-25 weave): jump-add/
jump-remove inner verbs land in HostSeatConsumer
(grammar + refusal order/names mirror vmci-seat jump
arm exact: catalog app id, markers never, section
pinned/recent/task, order canonical 0..15, label
1..128, target 1..256, cap 64, re-add updates in
place keeping paint position, stale remove refuses;
host jump| intent refuses unknown-record on this
guest-truth direction, target never crosses back).
guest_records() emits jump-add presenter lines
insertion-ordered so the Olive Jump List paints
vsock truth and the click route stays key-only;
epoch restart clears. Test: test_seat_vsock.py
PASS=166 FAIL=0 (146+20 jump legs), plasma 320/0,
shell_bridge 391/0. Membrane, established=false,
nothing launched, no PC/VM run.

Click inner verbs over vsock (2026-12-25 weave): host
click/tray-click/tray-context/tray-dblclick/
tray-middleclick intents now cross KIND_SEAT in the
reverse direction, `env|host|epoch|lsn|<record>` via
`HostSeatIntentOriginator` into `GuestSeatIntentConsumer`
pending queue (previously vmci-seat grammar + presenter
sink lines only, refused unknown-record guest-truth
direction). Arms mirror vmci-seat click/tray exact:
stale-window/stale-tray, modal redirect/modal-cycle,
focused-top toggle queues minimize, minimized chain
restore-then-focus capacity-checked whole, marker-tray,
distinct pending kinds, dedupe, cap 16
intent-queue-full; focus/min truth never flipped here,
guest applies and re-originates. Bound one-user tuple
(sid,session,profile) wired at consumer and matched
against tray:identity/tray:profile markers at apply
(click-unbound/sid/session/profile mismatch refuse
whole), established=true refuses, host epoch restart
clears pending, drain() FIFO purges stale ids. Sink
svc86-click line feeds the originator e2e in test.
Test: test_seat_vsock.py PASS=198 FAIL=0 (166+32 click
legs), plasma 320/0, shell_bridge 391/0. Membrane,
established=false, no PC/VM run.

Task-button menu verbs over vsock (2026-12-25 weave): host
task-restore/task-minimize/task-maximize/task-close
intents now cross KIND_SEAT env|host into
GuestSeatIntentConsumer pending queue (previously sink
emitted svc86 task-* lines and sink_to_seat forwarded
env|host task-* records, but the vsock consumer refused
them unknown-record, so host taskbar Close/Minimize/
Maximize/Restore dead-ended at the seat). Arms mirror
vmci-seat task arm exact: stale-window, not-task-window,
already-minimized (minimize + maximize-from-minimized),
already-maximized, not-restorable, close under modal
child refuses modal-open modal=<id> (modal does not
block minimize/maximize/restore), queue kinds
task-restore/minimize/maximize/close, dedupe + cap 16,
bound tuple gate, min/max truth never flipped host-side.
Sink svc86 task-close line feeds originator e2e in test.
Test: test_seat_vsock.py PASS=217 FAIL=0 (198+19 task
legs). Membrane, established=false, no PC/VM run.

Remaining host app intents over vsock (2026-12-25 weave):
launch|id|guest, pin|id, unpin|id, jump|app|section|order,
dismiss|id now cross KIND_SEAT env|host into
GuestSeatIntentConsumer pending queue (previously sink
emitted svc86 launch|/pin|/unpin|/jump|/dismiss| lines and
sink_to_seat forwarded them env|host, but the vsock consumer
refused them unknown-record, so host launch/pin/Jump List/
dismiss choices dead-ended at the seat; with click/tray/task
already wired, no sink-emitted host intent verb remains
unwired on this direction). Arms mirror vmci-seat
launch/pin/jump/dismiss exact: catalog app-id grammar,
marker-app, bad-app-id, launch side guest only
(bad-launch-side), already-pinned/not-pinned against pin
truth, jump key current in jump truth or stale-jump
(target never crosses back), dismiss popup+grabbed only
(bad-dismiss/not-grabbed), queue kinds launch/pin/unpin/
jump/dismiss, dedupe + cap 16, bound tuple gate, drain
purges pin/unpin/jump/dismiss intents whose truth
landed/left (launch kept, no purge source in seat truth,
vmci-seat exact). Nothing launches/pins host-side; guest
applies and re-originates truth. Sink svc86 unpin line
feeds originator e2e in test. Test: test_seat_vsock.py
PASS=246 FAIL=0 (217+29 app-intent legs), plasma 320/0,
shell_bridge 391/0. Membrane, established=false, no
PC/VM run.

Grab truth over vsock (2026-12-25 weave): grab|id|0/1
guest truth lands in HostSeatConsumer (previously win
carried initial grab only and grab refused
unknown-record, so a popup grabbing/releasing after
creation never crossed vsock: presenter paint stayed
stale and host dismiss gating used the stale flag).
Arm mirrors vmci-seat grab exact: stale-window before
bad-grab, popup only, refusals atomic/lsn unconsumed;
guest_records()/build_state paint the flipped flag,
dismiss queues only while grabbed truth holds.
Test: test_seat_vsock.py PASS=261 FAIL=0 (246+15 grab
legs), plasma 320/0, shell_bridge 391/0. Membrane,
established=false, no PC/VM run.

Catalog truth over vsock (2026-12-25 weave): svc88
app/app-remove inner verbs land in HostSeatConsumer
(previously catalog records were presenter-side
injection only and app| refused unknown-record, so
the guest Start Menu app id+name table the guest
agent enumerates never crossed vsock; named next
seam in guest/vmci-answerer README). Grammar/refusal
order mirror app-catalog catalog.py parse_line/make
exact (id slug capped at seat id bound 64 so a
catalog app can always pin/jump, clean name/icon-ref/
profile-ref/save-ref, icon sha '-' or 64 lower hex,
cap 512); sides exactly guest + preferred guest --
guest is authority for its own apps only, host-side
claim refuses bad-sides whole, host catalog merge
unions sides presenter-side. Re-add updates in
place keeping paint position, app-remove mirrors
pin-remove (stale-app refuses). catalog_records()
emits app lines insertion-ordered so build_state
paints Olive Start from vsock truth with no injected
catalog; epoch restart clears. Test:
test_seat_vsock.py PASS=282 FAIL=0 (261+21 catalog
legs), plasma 320/0, shell_bridge 391/0, app-catalog
28/1 known pre-existing. Membrane,
established=false, no PC/VM run.

Profile-sync truth over vsock (2026-12-25 weave): svc90
sync inner record lands in HostSeatConsumer (previously
svc90 refused unknown-record here, so UE-V capture /
overlay-watcher swap-back counts never crossed vsock and
host watch_loop only ever saw capture-events-file
intents; profile-overlay README named no seat transport
for svc90). Grammar/refusal order mirror profile_overlay
parse_intent exact (8 fields, clean fields, digit counts,
established=true refuses established-claim); agreement
against the svc88 catalog truth already in this consumer
(app current guest catalog truth or stale-app,
profile/save refs byte-exact or profile/save-mismatch)
plus bound one-user session id (unbound consumer refuses
sync-unbound, session mismatch incl. literal unbound
refuses whole, truth/lsn untouched). Latest capture per
app wins, epoch restart clears, sync_records() re-emits
agreed svc90 lines app-id sorted for the host watcher.
Nothing copies from the record alone. Producer e2e in
test: real profile_overlay decide() over real temp dirs
-> intent_line crosses env|guest -> sync_records()
byte-exact, parse_intent round-trips. Test:
test_seat_vsock.py PASS=299 FAIL=0 (282+17 sync legs),
plasma 320/0, shell_bridge 391/0, profile-overlay 33/0.
Membrane, established=false, no PC/VM run.


Assoc truth over vsock (2026-12-25 weave): rt-publish
assoc/assoc-remove inner verbs land in HostSeatConsumer
(previously assoc records were presenter-side injection
only, rt-publish README: no seat transport for assoc
records, assoc| refused unknown-record here, so host
double-click resolved from a local list the guest never
originated). Grammar mirrors publish_bridge
parse_assoc_line exact (id svc88 shape capped at seat id
bound, ext/mime shapes, priority canonical seat form,
enabled 0/1, cap 512); an enabled assoc must name
current svc88 catalog truth in this consumer or
stale-app refuses whole (paint refuses enabled
assoc-unknown-app, never land unpaintable truth), a
disabled assoc may name no catalog app (disabled-only
refusal truth). Re-add updates in place keeping paint
position, assoc-remove mirrors app-remove (stale-assoc
refuses), app-remove cascades assocs naming it (toast
precedent), epoch restart clears. assoc_records() emits
assoc lines insertion-ordered so build_state/sink
open-file resolves vsock truth with no injected list;
nothing launches. Producer e2e in test: real
publish_bridge publish_inputs catalog+assoc lines cross
env|guest, both tables re-emit byte-exact. Test:
test_seat_vsock.py PASS=322 FAIL=0 (299+23 assoc legs),
plasma 320/0, shell_bridge 391/0, rt-publish 43/0.
Membrane, established=false, no PC/VM run.

Guest liveness truth over vsock (2026-12-25 weave):
guest|awake / guest|asleep inner verbs land in
HostSeatConsumer (previously guest_awake was
presenter-side injection only -- shell_bridge
--awake flag / build_state argument -- and guest|
refused unknown-record here, so Olive Start/launch
gating painted a host-injected awake claim the
guest never originated, though plasma-shell
documents guest_awake as seat truth). Grammar exact
two fields awake|asleep only, anything else refuses
bad-guest-state whole (presenter parse_state laxity
never lands as seat truth), refusals atomic/lsn
unconsumed, host direction refuses. Default asleep
(no record = no honest awake claim), latest wins,
epoch restart clears to asleep until re-originated,
other verbs leave it untouched. E2E in test:
consumer guest_awake feeds build_state with no
injected flag -- awake paints guest|awake and Start
queues svc86 tray-click|tray:start, asleep paints
guest|asleep and Start is power-on-available with
no guest intent. Test: test_seat_vsock.py PASS=338
FAIL=0 (322+16 liveness legs), plasma 320/0,
shell_bridge 393/0 (rebased on 05ae398). Membrane, established=false,
no PC/VM run.

Drag-reorder task-order host intent over vsock
(2026-12-25 weave): task-order|top-id[|top-id...]
full painted order crosses env|host into
GuestSeatIntentConsumer pending queue (previously
order truth lived only in the host shell-state file
-- sink expansion + persist_task_order -- guest
taskbar face never consumed it, task-order| refused
unknown-record here; plasma-shell README labelled
guest consumption owed). Grammar mirrors plasma
parse_state task-order exact (1..128 ids, no
duplicates, linux:/hwnd: prefixed, clean fields,
else bad-task-order whole); every hwnd: id must be
current top truth (stale-window / not-task-window,
task arm names), linux: ids kept as host paint
positions for relative order only, linux-only order
refuses bad-task-order (no guest no-op queued).
Queue kind task-order joined order, newer drag
replaces pending order in place, drain drops it
whole if a named guest window closed/left top,
epoch restart clears, bound one-user gate and
wrong-direction refusal exact. Guest applies and
re-originates; nothing reordered here. Test:
test_seat_vsock.py PASS=354 FAIL=0 (338+16
task-order legs), plasma 320/0, shell_bridge
393/0, bridge cache/puller/dotnet 13+16+24+22+31+21
FAIL=0. Membrane, established=false, no PC/VM run.

Guest applies task-order (2026-12-25 weave): drained
task-order intent lands in guest taskbar order truth
via apply_task_order() (previously drain() handed the
order to a guest agent that did not exist in the
model -- no order truth, guest_records() emitted
none, build_state refused the line unknown-record and
painted only the host prior file order). Not a wire
verb: env|guest task-order still refuses
unknown-record, order crosses host->guest as intent
only. Apply grammar/refusals mirror the intent arm
exact (bad-task-order / stale-window /
not-task-window, refusal leaves truth untouched);
taskbar() ranks applied order first, unnamed windows
after in id order; win-remove prunes the closed id,
epoch restart clears. guest_records() paints the
applied order back and shell_bridge build_state
consumes it over prior_task_order (guest-applied
truth wins over the stale host file, survivors
filtered, duplicate/malformed guest line refuses
whole), task_buttons paint the applied order exact
incl. linux: positions. Test: test_seat_vsock.py
PASS=372 FAIL=0 (354+18 apply legs), plasma 320/0,
shell_bridge 393/0. Membrane, established=false,
no PC/VM run, guest RetroBar face still does not
consume order on a real guest.

Guest applies pin/unpin (2026-12-25 weave): drained
pin/unpin intents land in guest pinned truth via
apply_pin()/apply_unpin() (previously drain() handed
them to a guest agent that did not exist in the
model -- pins truth only changed on a guest pin-add
wire record, so a host pin click never landed in
the truth both faces paint). Not wire verbs:
env|guest pin still refuses unknown-record, intent
crosses host->guest only. Refusals mirror the
intent arm exact (empty-id / field-too-long /
marker-app / bad-app-id / already-pinned /
not-pinned, refusal leaves truth untouched);
append order is max+1 so a new pin paints after
every current pin, never inserted before one and
never renumbering existing truth -- full order
space (64 pins, or sparse max order already 63)
refuses too-many-pins whole. Unpin keeps surviving
orders sparse exact (pin-remove precedent).
guest_records() paints pin-add back and build_state
paints the applied pins exact; epoch restart
clears. Test: test_seat_vsock.py PASS=387 FAIL=0
(372+15 pin-apply legs), plasma 320/0,
shell_bridge 393/0. Membrane, established=false,
no PC/VM run, guest RetroBar face still does not
apply pins on a real guest.

Guest applies dismiss (2026-12-25 weave): drained
dismiss intent lands in guest popup grab truth via
apply_dismiss() (previously drain() handed it to a
guest agent that did not exist in the model -- grab
truth only changed on a guest grab wire record, so a
host dismiss click never landed in the truth both
faces paint and host dismiss gating kept seeing
grabbed). Not a wire verb: env|guest dismiss still
refuses unknown-record, intent crosses host->guest
only. Refusals mirror the intent arm exact (empty-id
/ field-too-long / stale-window / bad-dismiss /
not-grabbed, refusal leaves truth untouched); the
popup stays in truth, closing it is a guest
win-remove record never invented here.
guest_records() paints grab=0 back and build_state
paints it exact; drain drops a pending dismiss whole
once grab truth left guest-side (pin purge precedent).
Test: test_seat_vsock.py PASS=398 FAIL=0 (387+11
dismiss-apply legs), plasma 320/0, shell_bridge
393/0. Membrane, established=false, no PC/VM run,
guest face still does not apply dismiss on a real
guest.

Guest applies focus (2026-12-25 weave): drained focus
intent lands in guest focused truth via apply_focus()
(previously drain() handed it to a guest agent that
did not exist in the model -- focused truth only
changed on a guest win record, so a host task-button
click never landed in the truth both faces paint).
Not a wire verb: env|guest focus still refuses
unknown-record, intent crosses host->guest only.
Real guest kind 1 exact: restore if iconic
(maximized kept), target sole focused, other
focused flags clear whole; owned/popup (modal)
targets allowed. Refusals empty-id / field-too-long
/ stale-window / already-focused, truth untouched.
guest_records() paints focused=1 back and
build_state paints it exact; drain drops a pending
focus whole once sole-focused truth landed guest-
side (restore purge precedent). Test:
test_seat_vsock.py PASS=447 FAIL=0 (436+11
focus-apply legs), plasma 320/0, shell_bridge
393/0. Membrane, established=false, no PC/VM run,
guest face still does not apply focus on a real
guest. Remaining drained kinds without guest apply:
close, tray/start, launch, jump.

Guest applies jump (2026-12-25 weave): drained jump
intent resolves against guest Jump List truth via
apply_jump() (previously drain() handed the
app:section:order key to a guest agent that did not
exist in the model -- the kind-16 lookup of the
originated target never happened here, so a host
Jump List click dead-ended at drain). Not a wire
verb: env|guest jump still refuses unknown-record,
target never crosses back from the host, never a
host-named path. Grammar/refusals mirror the intent
arm exact (bad-jump / stale-jump, catalog app
grammar, markers never, section pinned/recent/task,
order canonical 0..15, truth untouched); returns a
copy of the originated label/target entry for the
guest to execute, entry stays clickable until
jump-remove/epoch. Drain drops a pending jump whole
once its key left guest truth. Test:
test_seat_vsock.py PASS=461 FAIL=0 (447+14
jump-apply legs), plasma 320/0, shell_bridge
393/0. Membrane, established=false, no PC/VM run,
guest face still does not execute jumps on a real
guest. Remaining drained kinds without guest apply:
close (WM_CLOSE post-only, app may refuse -- truth
removal would fake it), tray/start, launch.

Guest applies launch (2026-12-25 weave): drained
launch intent resolves against guest svc88 catalog
truth via apply_launch() (previously drain() handed
the app id to a guest agent that did not exist in
the model -- the intent arm does no catalog check,
vmci-seat exact, and its promised fail-closed guest
apply never happened here, so a host Start/pinned
launch click dead-ended at drain). Not a wire verb:
env|guest launch still refuses unknown-record, no
host-named path crosses. Grammar/refusals mirror
the intent arm exact (empty-id / field-too-long /
marker-app / bad-app-id) plus stale-app for an id
not in catalog truth, truth untouched; returns a
copy of the originated catalog entry with its id
for the guest to execute, entry stays launchable
until app-remove/epoch. Drain still keeps launch
unconditionally (vmci-seat exact) so a stale launch
refuses at apply honestly instead of vanishing.
Test: test_seat_vsock.py PASS=471 FAIL=0 (461+10
launch-apply legs), plasma 320/0, shell_bridge
393/0. Membrane, established=false, no PC/VM run,
guest face still does not launch on a real guest.
Remaining drained kinds without guest apply: close
(WM_CLOSE post-only, app may refuse -- truth
removal would fake it), tray/start.

Guest applies tray/start (2026-12-25 weave): drained
tray/tray-context/tray-dblclick/tray-middleclick
intent resolves against guest tray truth via
apply_tray() and drained start via apply_start()
(previously drain() handed kind+id to a guest agent
that did not exist in the model -- the kind 7/8/9/10
originated-owner callback resolution and kind 2
Start resolution never happened here, so a host tray
or Start click dead-ended at drain). Not wire verbs:
env|guest tray-click still refuses unknown-record,
owner fields never cross back from the host.
Refusals mirror the real guest exact (bad-tray-kind
/ empty-id / field-too-long / marker-tray /
bad-tray-id / stale-tray / no-tray-owner -- an icon
originated without owner truth has nothing honest
to post to, no fake callback; bad-start for any id
but tray:start, stale-tray when the Start marker is
absent), truth untouched; apply_tray returns a copy
dict(id,kind,owner) of the originated owner tuple
for the guest to post to, apply_start returns the
id, truth stays clickable/pressable until
tray-remove/epoch. Drain already dropped pending
tray/start whole once the id left tray truth. Test:
test_seat_vsock.py PASS=490 FAIL=0 (471+19
tray/start-apply legs), plasma 320/0, shell_bridge
393/0. Membrane, established=false, no PC/VM run,
guest face still does not post tray callbacks or
press Start on a real guest. Remaining drained kind
without guest apply: close (WM_CLOSE post-only, app
may refuse -- truth removal would fake it).


Guest applies close (2026-12-25 weave): drained
close intent resolves against guest window truth
via apply_close() (previously drain() handed the
window id to a guest agent that did not exist in
the model -- the WM_CLOSE post to the originated
window never happened here, so a host task-button
Close click dead-ended at drain). Not a wire verb:
env|guest task-close still refuses unknown-record,
no host-named target crosses. Refusals mirror the
task arm exact (empty-id / field-too-long /
stale-window -- tray markers are not windows /
not-task-window / modal-open modal=<id>,
modal-cycle), rechecked against current truth,
truth untouched; returns a copy of the originated
window entry with its id for the guest to post
WM_CLOSE to. Truth is not consumed or removed --
WM_CLOSE is post-only, the app may refuse or
prompt, only a later guest win-remove record
closes it; removing truth here would fake it.
Drain already dropped a pending close whole once
its id left window (and tray) truth (generic
purge). Test: test_seat_vsock.py PASS=502 FAIL=0
(490+12 close-apply legs), plasma 320/0,
shell_bridge 393/0. Membrane, established=false,
no PC/VM run, guest face still does not post
WM_CLOSE on a real guest. Remaining drained kinds
without guest apply: none.

Host ring reader live poll (2026-12-25 weave):
HostRingReader now polls a live ring -- an all-zero
header at the read offset (zero-filled IVSHMEM BAR
past the last record) returns None with offset
untouched instead of raising bad-magic, so the host
can poll for the next guest record; partial/nonzero
headers still refuse whole. ring may be bytearray or
mmap, so records written after construction are
visible (a bytes snapshot never saw them);
HostRingReader.open(session, path) mmaps a device/
file read-only (BAR2 node on a real host, regular
file in container tests). Test:
test_nested_wsl_bridge.py PASS=22 FAIL=0 (13+9
live-ring legs), seat_vsock 502/0, interop_cache
22/0, fedora_puller 31/0. Membrane, established=
false, no real IVSHMEM device run, no PC/VM run,
not driver-ready, not fully built.

Ring records into seat truth (2026-12-25 weave):
HostRingReader.poll_seat(consumer) drains available
KIND_SEAT ring records into HostSeatConsumer truth
(previously read_next returned a tuple nobody applied,
so guest seat truth the forwarder wrote to the ring
never painted host-side). Offset commits only after
the consumer accepts -- refused inner, non-seat kind
(never silently dropped, still readable via
read_next), seq replay, and session mismatch all
leave offset/truth untouched; zero tail polls [].
Acks return host-side only, ring is one-way; vsock
ack path unchanged. Test: test_nested_wsl_bridge.py
PASS=34 FAIL=0 (22+12 ring-seat legs), seat_vsock
502/0. Membrane, established=false, no real IVSHMEM
device run, no PC/VM run, not driver-ready, not
fully built.

Guest shell agent snapshot origination (2026-12-25 weave):
GuestShellAgent originates svc86 truth over vsock from the
bound one-user tuple (previously GuestSeatOriginator framed
any record handed it and tray:identity/tray:profile/
tray:start markers were hand-fed in tests in the right
order -- nothing originated them, nothing stopped truth
crossing ahead of its identity, and a snapshot whose Nth
record refused host-side half-landed the epoch).
bound=(sid,session,profile) validated at construction with
GuestSeatIntentConsumer's exact rules; send_snapshot()
pre-validates markers-first + records whole against a
scratch HostSeatConsumer with the host's launch wiring
(unwired svc89/svc90 refuse pre-send, fail closed) before
any frame is sent, so a refusing snapshot sends no bytes
and consumes no seq/lsn. Caller marker records refuse
marker-record; one snapshot per agent (= one epoch),
restart is a new agent at a newer epoch re-originating
markers over consumer reset; send_record() before the
snapshot refuses markers-not-originated. E2E in test:
agent -> forwarder ring+seat -> markers/awake/win truth,
bound tray:start intent passes against agent truth, ring
replay rebuilds it, epoch-2 agent clears and re-originates.
Test: test_seat_vsock.py PASS=522 FAIL=0 (502+20 agent
legs), plasma 320/0, shell_bridge 393/0, bridge suite
24+16+21+31+22+34 FAIL=0. Membrane, established=false,
python agent model not the guest shell_agent.c service,
no PC/VM run, not driver-ready, not fully built.

Host presenter publish from seat truth (2026-12-25 weave):
HostSeatPresenter publishes the consumer truth the guest
shell agent fed to the shell state file (previously every
paint hand-assembled build_state arguments in tests --
awake hardcoded True, catalog injected presenter-side,
armed tuple hand-copied -- so the Olive face could paint
claims the guest never originated, and nothing published
consumer truth to the file the shell reads). publish()
derives guest_records/catalog_records (unioned with host
catalog lines, conflict refuses whole)/assoc_records/
guest_awake from the consumer; armed bound tuple
validated with the agent's exact rules, binding gate
refuses marker mismatch whole; no epoch landed refuses
no-seat-truth (never paint an empty guest face).
shell_bridge.write_state atomic publish: refusal leaves
old state untouched exact. E2E in test: agent snapshot
-> forwarder -> presenter publish -> task_buttons pressed
= agent focused window, guest+host catalog union in
Start, pinned pressed, awake Start route, session
markers bound; guest apply_focus + republish moves
pressed paint; epoch-restart truth paints asleep bound.
Test: test_seat_vsock.py PASS=530 FAIL=0 (522+8 presenter
legs), plasma 320/0, shell_bridge 393/0, bridge suite
34+22+31+24+16+21 FAIL=0. Membrane, established=false,
no PC/VM run, presenter publish is the python state
file, not KWin/XPlasma live paint, not driver-ready,
not fully built.

Live publish loop (2026-12-25 weave):
HostSeatLiveLoop joins ring -> consumer -> presenter ->
shell state file in one step (previously poll_seat and
publish were separate pieces nobody joined; hand-joining
them advanced ring offset and consumer truth, then a
publish refusal -- armed mismatch, catalog conflict --
left the state file untouched with the records already
consumed, retry poll [] and guest truth never painted).
step() polls KIND_SEAT ring records into the presenter's
consumer and publishes derived truth; any refusal in the
step (refused inner/non-seat kind mid-drain, seq replay,
session drift, publish gate) rolls consumer truth and
ring offset/seq back whole, state file untouched exact,
same records retry after the cause is fixed. Zero tail
after a publish idles ([], None) without rewriting the
file; first step over pre-polled truth publishes
catch-up once; no epoch yet idles, never paints an
empty guest face. run(max_steps, interval) is the
bounded poll loop; unbounded hosting is the real host
daemon's, not claimed. E2E in test: agent snapshot ->
forwarder ring -> step paints focused task button;
live window record paints next step; armed-mismatch
publish refusal rolls back and retry paints the same
minimize record; refused inner mid-drain rolls the
whole step back. Test: test_seat_vsock.py PASS=540
FAIL=0 (530+10 live-loop legs), plasma 320/0,
shell_bridge 393/0, bridge suite 34+22+31+24+16+21
FAIL=0. Membrane, established=false, python loop over
bytearray ring + state file, not IVSHMEM/KWin live
paint, no PC/VM run, not driver-ready, not fully built.

Guest intent apply loop + repaint verbs (2026-12-25
weave): GuestIntentApplyLoop joins drain() ->
apply_* dispatch -> re-originated repaint in one
step (previously tests hand-dispatched drain()[0]
and no repaint crossed back; focus/maximize/
task-order had no guest->host verb at all -- win
re-add refuses duplicate-window -- so a host click
flipped guest truth while the host face kept
painting the old pressed/min/max/order/pin state).
New consumer verbs focus|id, maximize|id,
unmaximize|id, task-order|ids (supersedes the
focus/task-order "not a wire verb" notes above),
refusals mirror apply_focus/apply_maximize/
apply_task_restore/apply_task_order exact;
minimize/restore/grab/pin-add/pin-remove repaint
over existing verbs. Launch/jump/tray/start/close
flip no truth: applied result returns for the guest
to act, nothing repainted. Apply or repaint
pre-validation refusal (scratch consumer seeded
with pre-apply truth, snapshot precedent) rolls
guest truth + pending queue back whole, nothing
sent; transport refusal mid-repaint leaves the
real flip standing with the unsent tail queued,
flush() resends exactly it, step() refuses
repaint-unsent until it lands. Construction
refuses agent/intent session or bound drift; step
before snapshot refuses markers-not-originated.
E2E in test: host click/maximize/pin/drag/dismiss/
Start/launch -> step -> host truth flips +
presenter pressed/order paint both sides;
minimize-then-maximize refusal rolls back whole
and retry paints; Boom-sock unsent flush lands.
Test: test_seat_vsock.py PASS=554 FAIL=0 (540+14
apply-loop/flip-verb legs), plasma 320/0,
shell_bridge 393/0, bridge suite 34+22+31+24+16+21
FAIL=0. Membrane, established=false, python loop
over socketpair + forwarder model, not the guest
shell_agent.c service, no PC/VM run, not
driver-ready, not fully built.

Host intent dispatch (2026-12-25 weave):
HostSeatIntentDispatch joins shell_bridge.sink() to
HostSeatIntentOriginator over the vsock seat
(previously sink svc86 intent lines were hand-fed
env|host in tests; sink_to_seat sends them over the
vmci svc86 stream only and drops the drag-reorder
task-order| line whole -- 'task-order seat sends no
click' -- so a host drag never crossed to the guest
arm that consumes task-order and repaints it).
dispatch() routes/revalidates via sink() under the
armed tuple (refusal returns sink lines, nothing
sent), translates with sink_to_seat's exact prefix
table plus task-order| forwarded as-is (vmci path
still sends none, labelled difference), ack validated
per record; unknown svc86 line refuses
unknown-sink-intent whole before any send; no-intent
clicks send nothing; guest refusal mid-send
propagates with originator lsn as landed count.
Construction refuses a guest-origin originator. E2E
in test: agent snapshot -> presenter state -> dispatch
click -> guest pending focus -> apply loop repaint ->
presenter pressed both sides; dispatch task-reorder
-> guest task-order -> repaint order paints; stale/
armed-mismatch dispatch sends nothing, lsn exact.
Test: test_seat_vsock.py PASS=562 FAIL=0 (554+8
dispatch legs), plasma 320/0, shell_bridge 393/0,
bridge suite 34+22+31+24+16+21 FAIL=0. Membrane,
established=false, python dispatch over socketpair,
not the XPlasma widget/sink service, no PC/VM run,
not driver-ready, not fully built.

Host toast dismiss/click-remove crosses (2026-12-25
weave): toast-remove|id now crosses env|host into
GuestSeatIntentConsumer pending queue and guest
apply_toast_remove() lands it in guest toast truth,
repainting the existing env|guest toast-remove verb
(previously sink emitted the toast-remove seat line,
persist_toast_remove edited the host state file
only, HostSeatIntentDispatch.records dropped the
line whole and the intent consumer refused it
unknown-record, so guest toast truth both faces
paint never lost the toast and the next presenter
publish resurrected it). Dispatch forwards the
toast-remove seat line as-is (task-order precedent;
vmci path still persists host-side only, labelled
difference). Grammar/refusals mirror the guest
_toast remove arm exact (bad-toast slug shape,
stale-toast), bound one-user gate, dedupe + cap 16,
drain drops it whole once the toast left guest
truth (win-remove cascade). E2E in test: dispatch
toast-dismiss -> pending -> apply loop repaint ->
host truth + presenter paint lose it, publish does
not resurrect; toast-click crosses click+remove
together and repaints focus+toast-remove. Test:
test_seat_vsock.py PASS=571 FAIL=0 (562+9 toast
legs), plasma 320/0, shell_bridge 393/0, bridge
suite 34+22+31+16+24+21 FAIL=0. Membrane,
established=false, python dispatch/apply over
socketpair, no PC/VM run, not driver-ready, not
fully built.

Guest origination lands guest truth too (2026-12-25
weave): GuestIntentApplyLoop.originate_snapshot/
originate send via the agent and land the same
records in guest truth at the same epoch/lsn
(previously send_snapshot/send_record crossed to
host truth only and tests hand-replayed markers+
records into guest truth, so a live-originated
window was absent guest-side and the host click
intent on it dead-ended against truth that never
saw its own window). Whole origination
pre-validates against a scratch copy of guest truth
before any frame (duplicate/stale/marker/unwired
refuse, nothing sent, lsn exact); guest truth
applies only after the host ack. Originating over
an unsent repaint refuses repaint-unsent. E2E in
test: originate snapshot+live win with no hand
seeding, host click on the live win repaints focus
both sides. Test: test_seat_vsock.py PASS=579
FAIL=0 (571+8 originate legs), plasma 320/0,
shell_bridge 393/0, bridge suite
34+24+16+31+22+21 FAIL=0. Membrane,
established=false, python agent/apply over
socketpair, no PC/VM run, not driver-ready, not
fully built.

Route/sync origination launch wiring joined
(2026-12-25 weave): GuestIntentApplyLoop construction
refuses launch-wiring drift between agent and guest
truth whole (previously svc89/svc90 origination
pre-validated against guest truth and the agent
snapshot scratch separately, so one-sided
launch_apps/launch_session_id wiring dead-ended
every route/sync record launch/sync-unbound
pre-send even with the host consumer wired exact;
nothing checked the two wirings agreed). Agent
catalog normalized through the consumer's exact
rules and compared with guest truth wiring +
session; bad agent catalog refuses at wire time;
both-unwired stays honest unbound and route/sync
origination still refuses pre-send exact. E2E in
test: wired snapshot originates catalog + svc89
route + svc90 sync landing both truths same
epoch/lsn, route-badge paints both guest_records,
sync_records byte-exact both sides; live re-route
crosses and badge flips host-side. Test:
test_seat_vsock.py PASS=584 FAIL=0 (579+5
launch-wiring legs), plasma 320/0, shell_bridge
393/0, bridge suite 34+24+16+31+22+21 FAIL=0,
profile-overlay 33/0. Membrane, established=false,
python agent/apply over socketpair, no PC/VM run,
not driver-ready, not fully built.

svc90 sync truth reaches host watcher (2026-12-25
weave): HostSeatPresenter.sync_intents() runs the
consumer's agreed sync_records() through
shell_bridge.validate_capture_events exact
(profile_overlay parse + merged host/guest catalog
profile/save agreement + bound launch session),
returning parsed watcher intents; publish()
validates sync whole before write_state
(previously sync truth dead-ended in the consumer
-- sync_records re-emitted 'for the host watcher',
watch_tick only validated file-fed capture events,
publish never looked -- so app-remove or a
profile/save re-add after the capture left stale
sync counts the next publish painted over whole).
Stale/drifted sync refuses publish, old state file
untouched exact, live-loop rollback keeps records
retryable; empty merged catalog refuses
capture-mismatch (validator's file-fed skip never
blesses seat sync naming no painted app). Nothing
copies: counts stay agreement truth for the
watcher. E2E in test: originated route+sync host
truth publishes + watcher-shaped intents exact;
app-remove and ref-drift publishes refuse whole,
file exact; agreement restored publishes again.
Test: test_seat_vsock.py PASS=589 FAIL=0 (584+5
sync-watcher legs), plasma 320/0, shell_bridge
393/0, bridge suite 34+24+16+31+22+21 FAIL=0,
profile-overlay 33/0. Membrane, established=false,
python presenter over socketpair-originated truth,
no PC/VM run, not driver-ready, not fully built.

svc90 counts gate the swap-back (2026-12-25 weave):
HostSeatPresenter.sync_watch(host_root, guest_root,
baseline_path) revalidates sync_intents whole, dry-
plans profile_overlay.watch_once as-is, and copies
only when plan counts equal the summed intent counts
exact (previously validated counts never ran the
watcher, so a guest save change never swapped back
and counts were agreement nobody acted on). Conflict
or count mismatch (files moved since capture, or
already swapped with no fresh capture) refuses whole,
copies nothing, baseline untouched; no sync truth
refuses sync-watch-unbound. Exact counts apply
watch_once real (preflight rehash, atomic copies,
baseline persist). E2E in test: extra host file
mismatch and both-moved conflict copy nothing exact,
guest-to-host=1 swaps save back and baseline agrees
both sides, stale rerun and unbound refuse. Test:
test_seat_vsock.py PASS=594 FAIL=0 (589+5 sync-watch
legs), plasma 320/0, shell_bridge 393/0, bridge suite
34+24+16+31+22+21 FAIL=0, profile-overlay 33/0.
Membrane, established=false, container dirs only, no
PC/VM run, not driver-ready, not fully built.


Live loop runs the swap-back (2026-12-25 weave):
HostSeatLiveLoop.step/run take sync_roots=(host,
guest, baseline); a svc90 signature not yet swapped
dry-plans whole via presenter.sync_plan (extracted
dry half of sync_watch, copies nothing) before
paint, publish paints, then sync_watch copies under
the same counts (previously sync_watch was
manual-only, so the live loop painted validated
sync counts forever and the guest save never
swapped back). Conflict/count mismatch refuses the
step whole -- truth/offset/state-file rollback
exact, nothing copied, retryable; apply refusal
after paint restores the prior state file exact.
Swapped signature idles exact, never re-copies or
stale-refuses; fresh capture swaps again; no
sync_roots keeps paint-only loop exact. E2E in
test: extra-file mismatch refuses whole no state
file, retry paints + guest-to-host=1 swaps back
baseline agrees, idle/run/bad-roots/paint-only
exact. Test: test_seat_vsock.py PASS=599 FAIL=0
(594+5 live-sync legs), plasma 320/0,
shell_bridge 393/0, bridge suite
34+24+16+31+22+21 FAIL=0, profile-overlay 33/0.
Membrane, established=false, container dirs +
socketpair-originated truth, no PC/VM run, not
driver-ready, not fully built.

Live loop paints host input changes (2026-12-25
weave): HostSeatLiveLoop remembers the exact step
inputs it last painted (state path + KWin windows +
host catalog, deep-copied) and the sync roots it
last swapped under. Previously an idle step (no
guest records) returned before looking at those
inputs, so a host window gaining focus, a host
catalog change, a new state path, or new sync
roots dead-ended until the next guest record
landed -- taskbar pressed/catalog painted stale
host truth, new profile tree never swapped.
Changed inputs repaint on the idle step, changed
sync roots re-run the swap-back under the same
svc90 signature, identical inputs idle exact with
no rewrite, and any refusal rolls the remembered
inputs/roots back with truth/offset/file so the
change retries whole. No epoch yet still idles:
host inputs alone never paint a guest face. E2E
in test: KWin focus flip and host catalog add
repaint with no guest record, path change
publishes the new file, catalog conflict refusal
rolls back to idle-exact, sync-roots change swaps
the new tree. Test: test_seat_vsock.py PASS=605
FAIL=0 (599+6 host-input legs), plasma 320/0,
shell_bridge 393/0, bridge suite
34+31+16+24+22+21 FAIL=0, profile-overlay 33/0.
Membrane, established=false, container dirs +
socketpair-originated truth, no PC/VM run, not
driver-ready, not fully built.

Puller truth into seat paint (2026-12-25 weave):
HostSeatPresenter takes puller=FedoraCachePuller, joining
cache truth to the paint path the way svc90 sync joined
it. Previously puller truth had no consumer anywhere: a
stale interop cache painted over whole and a pulled
change never repainted until an unrelated guest record
landed. Now session drift refuses at construction, no
epoch adopted refuses puller-unbound, stale refuses
puller-stale whole before write_state (old state file
untouched exact), and puller_signature() (epoch, applied,
sorted truth items) rides the live loop's remembered
painted inputs -- a pulled delta, tombstone, or resync
snapshot repaints on the idle step, identical truth idles
exact, stale refuses the step whole retryable after
resync. Cache values themselves are not painted: no
cache-key paint grammar exists in tree, so none is
invented; gate + repaint trigger is the honest join.
Test: test_seat_vsock.py PASS=612 FAIL=0 (605+7 puller
legs), plasma 320/0, shell_bridge 393/0, bridge suite
34+31+16+24+22+21 FAIL=0, profile-overlay 33/0.
Membrane, established=false, no PC/VM run, not
driver-ready, not fully built.

Live loop click on painted truth (2026-12-25 weave):
HostSeatLiveLoop remembers the exact text it last
published (rolled back with the step on refusal) and
click(dispatch, sock, click_record) routes host
clicks only against that text, under presenter.armed.
Previously dispatch took state_text and armed
hand-fed by the caller, so a focus/taskbar intent
could cross on a stale snapshot or a binding tuple
the presenter never painted under. No paint yet
refuses click-unpainted, dispatch originator session
drift refuses click-session-drift, stale/unbound
puller refuses whole -- all before any send, lsn
untouched. Sink refusal/no-intent pass through
exact; guest apply + next-step repaint unchanged.
E2E in test: unpainted/drift/stale refuse exact,
click crosses to guest pending, apply repaint paints
pressed exact, resynced click crosses back. Test:
test_seat_vsock.py PASS=619 FAIL=0 (612+7 live-click
legs), plasma 320/0, shell_bridge 393/0, bridge suite
34+22+31+16+24+21 FAIL=0, profile-overlay 33/0.
Membrane, established=false, socketpair-originated
truth, no PC/VM run, not driver-ready, not fully
built.

Open-file guest launch crosses dispatch (2026-12-25
weave): sink open-file resolved painted assoc truth +
svc89 guest decision but emitted no svc86 launch line
(unlike a Start launch click), so HostSeatIntentDispatch
sent nothing, records=[] indistinguishable from a host
launch, and the guest arm never saw the double-click.
records() now derives launch|<id>|guest from the
agreeing assoc + svc89 pair exact (ids must match,
side guest/host only, malformed/drifted pair refuses
unknown-sink-intent whole before any send); host side
stays host (argv carries --file), launch click still
sends exactly once. File path itself has no guest verb
field yet and stays on the sink file| line, labelled
limit (jump target precedent). E2E in test: painted
assoc/catalog truth, live-loop open-file crosses to
guest pending launch, apply returns catalog entry, no
repaint faked. Test: test_seat_vsock.py PASS=624
FAIL=0 (619+5 open-file legs). Membrane,
established=false, socketpair-originated truth, no
PC/VM run, not driver-ready, not fully built.

Frame presenter on painted truth (2026-12-25
weave): HostSeatLiveLoop.present_frame(sock,
out_path) derives the frame hwnd from the
consumer's sole focused window and armed from
presenter.armed, joining shell_bridge.
presenter_loop as-is (previously hwnd/armed were
hand-fed and nothing joined the frame/input
presenter to seat truth, so a frame could paint/
input a surface no painted window named while the
focused guest window's frame dead-ended).
Unpainted/unbound/stale-puller/asleep/unfocused/
minimized/non-canonical-hwnd refuse whole before
any svc87 traffic; a svc87 snapshot pre-check must
name that hwnd with rail_surface equal to the
focused window's surface truth or
frame-surface-drift refuses before any pull.
hwnd fixed at call time, rail drift between
pre-check and tick is presenter_loop's own gate,
labelled limits. E2E in test: focused hwnd:7001
paints exact pixels, stale puller and rail drift
refuse exact, unbound/asleep/unfocused/bad-hwnd
send nothing. Test: test_seat_vsock.py PASS=632
FAIL=0 (624+8 frame legs), plasma 320/0,
shell_bridge 393/0, bridge suite
34+22+24+16+31+21 FAIL=0, profile-overlay 33/0.
Membrane, established=false, stub seat replies,
no PC/VM run, not driver-ready, not fully built.

Ring demux cache/seat (2026-12-25 weave): the
forwarder writes every forwarded frame to the one
ring (cache push/pull beside seat, kinds [10,10,11]
pinned), but poll_seat refused any non-seat kind
whole, so one WSL cache push in the ring blocked
seat paint forever and puller truth only synced
over a separate vsock pull nobody joined to the
loop. poll_seat(consumer, cache=, puller=) routes
each kind to its truth: seat as before, cache-push
into a host mirror (push grammar exact, seq replay
per kind family) then puller sync from the mirror
delta, cache-pull grammar-validated routed with no
truth (own request echoed). No mirror wired or any
other kind (interop handler routing later, labelled)
refuses ring-kind-unrouted whole, offset untouched;
puller unbound/stale refuses before the mirror push;
mirror epoch drift marks puller stale and refuses
with mirror/offset/file rolled back, same push
retries after the operator resync decision.
HostSeatLiveLoop(cache=) joins it into the step,
post-poll puller signature remembered so a
push-only step repaints once then idles exact.
E2E in test: interleaved push+snapshot paints with
puller synced, push-only repaint/idle, pull echo
routed idle, unrouted push/interop refuse exact,
epoch drift stale + adopt retry paints. Test:
test_seat_vsock.py PASS=640 FAIL=0 (632+8 demux
legs), plasma 320/0, shell_bridge 393/0, bridge
suite 34+22+31+16+24 FAIL=0, profile-overlay 33/0.
Membrane, established=false, socketpair-originated
truth, ring bytearray not IVSHMEM, no PC/VM run,
not driver-ready, not fully built.

Ring interop routing (2026-12-25 weave): the
forwarder also writes KIND_INTEROP_CALL to the one
ring (WSL interop calls become host calls), but
poll_seat refused it ring-kind-unrouted whole, so
one WSL interop call blocked seat paint forever and
no host handler ever executed it.
poll_seat(..., interop=handler) routes it: seq
replay refuses per kind family before the handler
runs, handler(payload) executes the host call, its
bytes result (<=64KiB else result drift) joins the
returned reply payloads in ring order beside seat
acks, offset commits only after the handler
returns. No handler wired refuses unrouted exact;
non-callable handler refuses before any consume.
Handler refusal propagates offset-untouched, same
call retries (at-least-once labelled, handlers
idempotent). Result stays host-side: ring one-way,
WSL reply remains the forwarder vsock result, no
return ring claimed. HostSeatLiveLoop(interop=)
joins it into the step; interop-only step before
any seat epoch returns (results, None), host call
ran, no guest face painted; interop seq rolls back
with offset on step refusal. E2E in test: interop
before snapshot runs/paints none, interleaved
interop+snapshot paints result in acks, replay/
handler-refusal-retry/result-drift/handler-drift
refuse exact. Test: test_seat_vsock.py PASS=647
FAIL=0 (640+7 interop legs), plasma 320/0,
shell_bridge 393/0, bridge suite
34+22+24+16+31+21 FAIL=0, profile-overlay 33/0.
Membrane, established=false, socketpair-originated
truth, ring bytearray not IVSHMEM, no PC/VM run,
not driver-ready, not fully built.

Epoch-restart seq (2026-12-25 weave): a guest restart
is a new shell agent at a newer epoch with its seq
counter reset (agent epoch restart re-originates
markers, consumer epoch reset clears truth), and a
cache epoch bump from a restarted WSL client resets
that seq too -- but ring poll_seat compared seq
against the dead epoch's high-water mark whole, so
the restarted snapshot refused ring seat seq replay
at its first marker, every later record blocked
behind it, and the host painted the dead epoch
forever; the cache resync-adopted retry refused seq
replay the same way. Seq replay is now per epoch
for seat and cache-push in poll_seat and in stream
feed_bytes/serve_one: newer envelope/header epoch
routes with its reset seq, same epoch seq must
strictly increase, older seat epoch refuses stale
exact, epoch marks advance only on commit and roll
back with offset/seq on live-loop step refusal, so
drift/publish refusals retry under the same bypass.
Interop payloads name no epoch, so a restarted
interop client must rotate session, labelled limit.
E2E in test: epoch1 paints, epoch2 restart under a
drifted bound refuses publish with rollback exact
(retry refuses publish gate, never seq replay),
re-armed bound paints epoch2 with dead-epoch window
gone, same-epoch replay/older-epoch/feed_bytes
restart/cache drift-adopt-retry/replay refuse or
land exact. Test: test_seat_vsock.py PASS=656
FAIL=0 (647+9 epoch legs), plasma 320/0,
shell_bridge 393/0, bridge suite
34+22+31+16+24+21 FAIL=0, profile-overlay 33/0.
Membrane, established=false, socketpair-originated
truth, ring bytearray not IVSHMEM, no PC/VM run,
not driver-ready, not fully built.

KWin script execution joins dispatch (2026-12-25
weave): a linux task-button click / task-menu
action / alt-tab / toast-click / show-desktop
expands in sink() to a kwin-<action>-script marker
+ script body pair, but dispatch records() dropped
both lines whole and no executor existed anywhere
in tree, so the host half of the one taskbar
dead-ended -- guest clicks crossed env|host, linux
clicks silently did nothing. The script also
compared raw KWin internalId ('{uuid}') against
the sanitized painted linux: id ('-uuid-'),
matching no window even where an executor might
run it. weston_nest templates now sanitize
String(w.internalId) the exact linux_id way (same
char class, same 57 slice; duplicate sanitized ids
refuse whole at paint, so the match is unique).
HostSeatIntentDispatch(kwin=executor) validates
each pair whole before any effect (known marker,
body exactly the marker's template with a
sanitized id, else kwin-script-drift), then guest
sends and script executions run in sink line order
(show-desktop mixes both arms, assoc launch last);
scripts with no executor wired refuse kwin-unbound
whole before any send, executor refusal propagates
with earlier effects landed. E2E in test: painted
linux window beside guest truth, unwired refuses,
raise/toggle-minimize/close scripts exact,
show-desktop lands guest minimize + linux script.
Test: test_seat_vsock.py PASS=663 FAIL=0 (656+7
kwin legs), weston-nest 33/0, plasma 320/0,
shell_bridge 393/0, bridge suite
34+22+31+16+24+21 FAIL=0, profile-overlay 33/0.
Membrane, established=false, executor is a wired
callable only (real host KWin loadScript/run over
D-Bus not run), vmci sink_to_seat still drops linux
scripts host-side, no PC/VM run, not driver-ready,
not fully built.

Real KWin executor joins live loop click (2026-12-25
weave): relevance plain -- seat ring owns shared truth
both sides paint into, one taskbar; linux clicks on
painted truth must act on the host arm (KDE/XPlasma
Olive shell), not refuse kwin-unbound because the
caller hand-built a bare dispatch (the vmci CLI
--click-seat path wires shell_bridge.
make_kwin_executor, this live-loop path had no such
construction anywhere). HostSeatLiveLoop(kwin=):
default None lazily builds that same real executor
(loadScript/run/unloadScript over the session bus,
fail closed) and lends it to a dispatch with no
executor of its own for the one click, dispatch.kwin
restored exact after even on refusal; explicit
dispatch kwin= wins exact, kwin=callable used as-is,
kwin=False is explicit unbound (linux click refuses
kwin-unbound before any send, as before), other
values refuse construction drift. Executor
RuntimeError (no session bus / D-Bus failure /
unload not true) refuses kwin-executor with the
plain reason; ValueError refusal passes through
exact. E2E in test: loop callable joins bare
dispatch (minimize script exact, restored None),
explicit dispatch wins, real executor construction
load/run/unload argv + script body exact via fake
D-Bus runner, default real executor with no session
bus refuses kwin-executor kwin-no-session-bus whole
nothing sent, drift refuses. Test:
test_seat_vsock.py PASS=668 FAIL=0 (663+5 kwin-loop
legs), shell_bridge 414/0, plasma 320/0,
weston-nest 33/0, bridge suite
34+24+16+31+22+21 FAIL=0, profile-overlay 33/0.
Membrane, established=false, not run against live
KWin (no session bus in container; host Plasma run
is Mikal PC proof), no PC/VM run, not driver-ready,
not fully built.

Limits: stub transport, python forwarder model not guest service,
ring is bytearray/mmap-file not IVSHMEM BAR2, no custom WSL
kernel, interop handler is a wired callable only (no host
interop service, no return ring), cache/puller/seat truth are
in-memory python models (no guest service, no persistence,
puller values gate/trigger paint but are not themselves
painted -- no cache-key paint grammar), no live
guest/WSL/Fedora run.
Next: guest forwarder service + WSL client run between guest and
WSL (allowed 2026-12-24), then host ring reader on a real
IVSHMEM device node.

## dotnet_sandwich.py — .NET sandwich channel (membrane)

Kinds 4-9 added to the RTNW record: registry ask/answer (4/5),
UE-V apply/capture (6/7), managed callback invocation/result (8/9).
Host Mono asks, guest genuine .NET answers (labelled in-memory stub
here); callback is guest event -> host Mono delegate, the mono-split
reverse-callback shape. Session/seq/checksum/torn/oversize/malformed
refuse whole, nothing written. C# twin:
`lx-services/mono-split/SandwichChannel.cs`, golden frames byte-exact
in `test_dotnet_sandwich.py`. Membrane only, established=false.

Guest fullscreen truth fs= (2026-12-25 weave):
vsock consumer accepts win |fs:0|1 field 15 and
fullscreen|id / unfullscreen|id flips exact
maximize precedent (bad-fullscreen /
already-fullscreen / not-fullscreen whole),
guest_records paints presenter field 16 fs:0|1.
Proof: seat_vsock PASS=674 FAIL=0. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built.
