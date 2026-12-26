# shell-merge

Ship pattern, Mikal order 2026-12-23: pressure on strong bulkhead, weak
part carries no load, nothing snipped. Strong: guest-side .NET truth
(ManagedShell-shaped GroupedWindows + NotificationArea records, own code,
pattern credit ManagedShell Apache-2.0 Cairo team/dremin, no donor code
lifted) + host-side merge with Linux window records + FreeRDP RAIL frame
records as window surface source. Weak: dwm-top presenter paint boxes,
kept wired, carry no window/tray truth here. RetroBar/Open-Shell remain
guest-visible Olive shell shape; host Olive bar consumes merged records.

Membrane: loopback TCP rt-remote-shaped frames (RTR1), recorded guest
records, synthetic Linux records, RAIL surface records labelled. Not PC,
not guest run, not Wayland/KWin, no driver ready, not fully built.
Guest run only Mikal exact yes.

2026-12-23 svc86 seat leg (membrane): the same recorded records now
also cross the real seat channel as svc86 (rt-vmci-seat StubNkSeat
stub/recorded agent, established=false) beside the RTR1 path, which
stays wired -- nothing snipped. One Olive taskbar both sides use:
guest window/tray truth over the same seat as fence/logon/clipboard
so the host merge consumes guest records, not recorded stand-ins.
Host checks seat_records_match (svc86 accept/refuse pattern identical
to RTR1 for all 14 records), seat_snapshot (grouped taskbar
notepad:[hwnd:1001,hwnd:1002] tray=[tray:volume] wins=2 read back
over the seat), seat_click_routes (guest-focus rail_surface=7,
guest-tray, stale refused). PASS=11 FAIL=0 (original PASS=8 proof
unchanged + 3 seat checks). Guest C answerer speaks svc86
byte-exact (harness + cross_e2e). Recorded records are the stub
agent payload, labelled exact; established=false always, no real
ManagedShell agent or guest window touched. Next seam: real
ManagedShell agent in guest originates the records over svc86;
host snapshot/click then cross to the guest. Guest run only Mikal
exact yes.

2026-12-23 presenter leg (membrane): the dwm-top Olive
taskbar presenter now consumes this svc86 truth --
menu-launch.sh --list-shell-taskbar reads the snapshot
verb over the seat, validates + reconstruction-checks it
exact, and dwm_top RT_SHELL_TASKBAR=1 renders grouped
window buttons + tray tiles from it (after pinned
buttons, overflow/clip/blocked counted exact, pixel-
checked vs shell-suppressed compose, restored exact,
torn=0); grouped/tray clicks route back over svc86
(guest-focus rail_surface / guest-tray, stale refused).
test-menu-launch.sh 640 legs. Stub/recorded records
labelled exact, established=false always, no real
ManagedShell agent or guest window touched, not PC, not
fully built, no driver-ready claim. Next seam unchanged:
real ManagedShell agent in guest originates the records
over svc86; presenter/snapshot/click then cross to the
guest. Guest run only Mikal exact yes.

2026-12-23 guest shell agent leg (membrane): the guest
answerer now originates the records itself --
guest/vmci-answerer/shell_agent.c diff core +
shell_agent_win.c real Win32 source (EnumWindows,
foreground focus, process-image group, token
SID/session/profile identity, Shell_TrayWnd Start
marker), opt-in RT_SHELL_AGENT=1, feeding the same
svc86 state via seat_shell_apply. Grammar unchanged;
identity/Start/profile ride as reserved tray markers
(tray:identity/tray:profile/tray:start) so taskbar
reconstruction stays byte-exact; presenter renders
them as tray tiles until it lifts them (next seam).
Harness 317 legs, test_shell_agent.sh 16 legs
(probe origination -> Rust stub -> presenter
validation exact; Wine leg SKIP, system wine absent
this run, labelled exact). established=false always,
no guest/PC run, not driver-ready, not fully built.
Next seam: presenter lifts identity/start markers out
of the tray + focus/taskbar sync both sides; guest
run only Mikal exact yes.

2026-12-23 Focus/taskbar sync both sides done 2026-12-23
(membrane): relevance plain -- the seat ring owns
shared shell truth both sides paint into; guest
taskbar/focus truth shows as pressed/focused state on
the host Olive taskbar and host click/focus crosses
back through the seat to the guest, no KDE
flash/marker fallback, one root/session/shell in the
ring-between-rings plan. svc86 click|id queues a
pending focus intent and tray-click|tray:start a start
intent in seat state (deduped, cap 16,
intent-queue-full refused whole, snapshot
focus-pending line exact, win/tray-remove purge
pending; focused flags stay guest-originated, a queued
intent never fakes focus). Guest agent drains
in-process (seat_shell_drain_intent), portable
shell_agent_apply_intent parses exact, Win32 apply
(shell_agent_win_apply: restore/raise/
SetForegroundWindow verified vs GetForegroundWindow,
VK_LWIN tap for Start) labelled unproven in a real
guest; next poll originates the real new focus.
Presenter lifts identity/session/profile/Start markers
out of the tray (identity strip above taskbar, guest
Start pressed inset on host Start button, never tray
tiles), group click flips pressed paint + queues
intent, menu open queues guest Start intent once.
Proof: harness 333 legs (317 + 16 sync: drain FIFO,
bad intent never calls, closed-loop click->apply->
poll originates focus diff, start intent, queue-full),
vmci-seat 47 tests (33 roundtrip + 11 tcp + 3 bin),
shell-merge PASS=15 FAIL=0, test_shell_agent.sh
PASS=23 FAIL=1 (Wine notepad-window leg fails in this
container on clean HEAD too, pre-existing, labelled
exact; markers/pending/click legs pass, mingw clean),
test-menu-launch.sh 644 legs (640 + 4 sync). established=false always, no PC/VM/guest
run, driver not ready, not fully built. Next seam:
established one-user session binding these records to
the svc82-armed session, then frame/input ring; guest
run only Mikal exact yes.

2026-12-23 One-user session binding done (membrane):
relevance plain -- the seat ring owns shared truth both
sides paint into; one root/session/shell/profile means
guest shell records must belong to the one svc82-armed
user session or be refused whole, no session-0 fallback,
no second user painting into the bar. svc82 arm record
now carries the expected identity binding (optional
sid=/profile= wire pair in nk-logon, legacy payloads
byte-exact, guest C answerer mirrors decode/record;
half-supplied = malformed, bad shape = semantic refusal).
vmci-seat shell_session_binding / StubNkSeat::shell_binding
binds svc86 tray:identity (sid+session) and tray:profile
markers to that armed record; shell-merge Host::
taskbar_bound is the only bound bar render. Refusals
whole, exact: unarmed-session, armed-record-incomplete
(legacy arm without SID/profile), missing/malformed
identity or profile marker, sid/session/profile-mismatch;
Err carries no taskbar text, no partial render. Logoff/
shutdown disarm clears the binding. Proof: nk-logon
19 unit + 5 CLI tests, vmci-seat 34 roundtrip (33+1
binding: matched, SID/session/profile mismatch, unarmed,
incomplete, missing/malformed, logoff-disarm) + 11 tcp
+ 3 bin, shell-merge PASS=17 FAIL=0 (15+2 binding legs),
guest harness 335 PASS (333+2 identity legs), rope-launch
6 tests. established=false always -- binding proven in
container is not an established real guest session, no
PC/VM/guest run, not driver-ready, not fully built.
Limit: dwm-top/weston-nest presenter scripts do not yet
call the binding gate (they consume snapshot text);
wiring the armed record into them is owed. Next seam:
frame/input ring; guest run only Mikal exact yes.

2026-12-23 frame/input ring done (membrane): relevance
plain -- the seat ring owns shared truth both sides
paint into; guest native window frames now copy to the
host presenter and host input routes back to the focused
guest window over svc87 (next free seat id), bound to
the one svc82-armed session + svc86 identity/focus
truth, or guest windows cannot paint/input in the host
Olive shell. Glue as-is, nothing snipped/rewritten:
svc72 hwnd/rail-surface identity, svc73 monotonic-seq
shape, svc74 InputEvent validation, svc78 BGRA8 frame
shape, shell_session_binding gate reused whole. Frame
record: hwnd, seq, geometry, format BGRA8/RGBA8, stride,
dirty rects, FNV-1a32 checksum, inline pixels or
IVSHMEM-shaped descriptor (buffer id/offset/len, pixel
bytes ride the container payload -- no real IVSHMEM, no
GPU, labelled exact). Input record: svc74 event + seq,
queued only for the focused bound window, guest poll
drains exact. Refusals whole exact: unarmed-session,
armed-record-incomplete, sid/session-mismatch,
unknown-window, unfocused-input-target, torn-frame
(pixel length/checksum, surface unchanged), stale-seq,
duplicate-seq-conflict, stale/duplicate-input-seq;
duplicate seq identical is idempotent (repainted=0 /
requeued=0), never double-applied. Host presenter
(FramePresenter in vmci-seat) retains per-hwnd surface,
pixel-read exact: container pattern frame 64x48
nonzero-pixels=3072 checksum=aec6b1a1 corner BGRA
[32,128,64,255] center [127,127,200,255] -- membrane
pattern, NOT a real Windows window. Proof: vmci-seat
50 tests (35 roundtrip incl. svc87 binding/torn/stale/
duplicate/input/poll/snapshot, 12 tcp incl. svc87 over
TCP one seat, 3 bin), shell-merge PASS=19 FAIL=0
(17+2 frame/input legs). established=false always, no
PC/VM/guest run, not driver-ready, not fully built.
Limits: guest C answerer does not speak svc87 yet;
dwm-top/weston-nest presenters do not yet consume
svc87 surfaces or call the binding gate; frame cap
61440 pixel bytes (seat frame cap), no real IVSHMEM/
Wayland/KWin surface. Next seam: guest shell agent
originates real window frames + applies drained input
in guest, host presenter paints svc87 surface in the
Olive shell; guest run only Mikal exact yes. Then
unified icons/catalog, launch split, overlay watcher/
profile swap-back per approved plan.

Tray hidden/overflow (2026-12-24): tray-add/update
trailing hidden:0|1 mirrored exact vmci-seat/guest C
(old records visible, malformed bad-tray-hidden whole);
taskbar tray list is visible icons only, hidden stays
in state and tray_click still routes. PASS=26 FAIL=0
(was 25). Membrane, established=false, no PC/VM/guest
run, not driver-ready, not fully built.

Task-button toggle (2026-12-24): click_route on the
focused top window queues guest minimize intent
(route=guest-minimize-toggle) or linux-minimize-toggle
paint, pressed clears, modal/minimized paths unchanged.
PASS=29 FAIL=0. Membrane, established=false, no
PC/VM/guest run, not driver-ready, not fully built.

Tray double-click (2026-12-24): tray_dblclick mirror of
vmci-seat tray-dblclick, distinct pending kind (guest
kind 9), markers incl. tray:start/stale refuse, owner
exact, tray-remove purges. PASS=31 FAIL=0 (was 29).
Membrane, established=false, no PC/VM/guest run, not
driver-ready, not fully built.

Tray middle-click (2026-12-24): tray_middleclick mirror
of vmci-seat tray-middleclick, distinct pending kind
(guest kind 10), markers incl. tray:start/stale refuse,
owner exact, tray-remove purges. PASS=33 FAIL=0 (was
31). Membrane, established=false, no PC/VM/guest run,
not driver-ready, not fully built.

Start choose-side launch (2026-12-24): launch_guest
mirror of vmci-seat launch|id|guest, pending kind
launch (guest kind 11), dedup exact, host side/
marker/bad id refuse whole. PASS=34 FAIL=0 (was 33).
Membrane, established=false, no PC/VM/guest run, not
driver-ready, not fully built.

Tray tooltip (2026-12-24): tray-add/update trailing
|tooltip:<text|-> after icon mirror exact vmci-seat
(real szTip hover text, bad/marker refuse whole
bad-tray-tooltip, absent update keeps, tooltip:-
clears). PASS=37 FAIL=0. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built.

Window attention/flashing (2026-12-24): win 14-field
|flash:0|1 after max mirror exact vmci-seat (flash:1
top+unfocused only, bad-flashing whole, stored
flashing truth, clear re-originates without it).
PASS=38 FAIL=0 (was 37). Membrane, established=false,
no PC/VM/guest run, not driver-ready, not fully built.

Task-button tooltip (2026-12-24): trailing
|tooltip:<text|-> after any win form mirror exact
vmci-seat (real full-title hover text top only,
tooltip:-/absent none, malformed/misplaced/non-top
bad-win-tooltip whole, stored tooltip truth).
PASS=39 FAIL=0 (was 38). Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built.

Task-order host verb (2026-12-25 weave): relevance
plain -- seat ring owns shared truth both sides paint
into, one taskbar; vmci-seat + guest C seat_core
consumed the host drag order (kind 17) but this mirror
refused task-order| unknown-record, so the merged face
never queued the order both taskbars paint.
apply_guest now mirrors the vmci-seat arm exact:
1..128 ids, no duplicates, linux:/hwnd: prefixed,
clean fields, >=1 hwnd:, else bad-task-order whole;
hwnd ids current top else stale-window/
not-task-window; linux: ids host paint positions,
relative order only. Queues kind task-order joined
order, newer drag replaces pending in place
latest-wins, win-remove drops a pending order naming
the closed window whole. Proof container: shell-merge
PASS=44 FAIL=0 (43+1 task-order leg). Membrane,
established=false, no PC/VM/guest run, guest agent
Explorer reorder apply still fail-closed, not
driver-ready, not fully built. Next seam: guest shell
agent svc86 live origination / Explorer reorder apply
(Mikal exact yes for guest run).

Click/tray record verbs (2026-12-25 weave): relevance
plain -- seat ring owns shared truth both faces paint
into, one taskbar; vmci-seat, guest C seat_core, nested
intent arm and shell_bridge sink_to_seat all consume
click|id / tray-click|id records, but this mirror's
apply_guest refused them unknown-record (methods
click_route/tray_* existed, record dispatch did not),
so a Start click (tray-click|tray:start) or task click
arriving as a seat record never queued its focus/start
intent in the merged face. apply_guest now mirrors the
vmci-seat arms exact: click|id, tray-click|id,
tray-context|id, tray-dblclick|id, tray-middleclick|id
delegate to the existing methods (modal redirect,
toggle-minimize, restore chain, distinct pending kinds
focus/start/tray/tray-context/tray-dblclick/
tray-middleclick, marker incl. tray:start context/
dbl/middle and stale refuse whole), id bounds mirror
vmci-seat id_ok (empty-id / field-too-long >64), bad
shape stays unknown-record. Proof container:
shell-merge PASS=45 FAIL=0 (44+1 click/tray record
leg). Membrane, established=false, no PC/VM/guest run,
not driver-ready, not fully built. Next seam: guest
shell agent svc86 live origination / guest C svc87
frame/input (Mikal exact yes for guest run).

Seat envelope mirror (2026-12-25 weave): relevance
plain -- seat ring owns shared truth both faces paint
into, one taskbar; vmci-seat, guest C seat_core,
nested intent arm and shell_bridge all consume
env|origin|epoch|lsn|<record> with per-origin replay
refusal, but this mirror refused enveloped records
unknown-record, so records in the normal seat wire
form never reached the merged face. apply_guest now
mirrors vmci-seat apply exact: per-origin monotonic
lsn inside an epoch, newer epoch resets lsn, stale
epoch / duplicate-or-older lsn refuses whole state
untouched (no double intent), lsn commits only when
the inner record is accepted (refused inner retries
same lsn), snapshot/nested env/malformed =
bad-envelope, bare legacy records unchanged. Proof
container: shell-merge PASS=46 FAIL=0 (45+1 envelope
leg). Membrane, established=false, no PC/VM/guest
run, not driver-ready, not fully built. Next seam:
guest shell agent svc86 live origination / guest C
svc87 frame/input (Mikal exact yes for guest run).

Catalog app records (2026-12-25 weave): relevance
plain -- seat ring owns shared truth both faces paint
into, one Start; vmci-seat, guest C seat_core and
shell_bridge consume app|/app-remove| guest catalog
truth, but this mirror refused them unknown-record,
so the merged face never painted the guest Start list
the seat already accepted. apply_guest now mirrors
the vmci-seat arm exact: 10-field shape + start 0|1
(bad-app-record), id slug capped 64 (bad-id), icon
sha '-' or 64 lower hex (bad-icon-sha256), sides
exactly guest (bad-sides), preferred guest
(preferred-not-in-sides), clean name/icon-ref/
profile-ref/save-ref (bad-<what>), cap 512
(too-many-apps, re-add at cap updates in place
keeping paint position); app-remove shape
unknown-record, bad-id, stale-app. Taskbar paints
apps=[ids] in guest stack order. No assoc state on
this face yet, so no assoc cascade on app-remove,
labelled exact; launch stale check still none,
mirror vmci-seat. Proof container: shell-merge
PASS=47 FAIL=0 (46+1 catalog leg). Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: assoc
mirror in shell-merge (catalog now present, assoc
cascade becomes wireable) or guest shell agent
svc86 live origination (Mikal exact yes).

Assoc records mirror (2026-12-25 weave): relevance
plain -- seat ring owns shared truth both faces paint
into, one catalog; vmci-seat, guest C seat_core and
shell_bridge consume assoc|/assoc-remove| guest
file-association truth, but this mirror refused them
unknown-record, so the merged face never painted the
associations the seat already accepted. apply_guest
now mirrors the vmci-seat arm exact: remove shape
unknown-record, bad-id, ext bad-assoc-record,
stale-assoc; add shape/ext/priority canonical/
enabled/mime bad-assoc-record, bad-id, enabled
naming no guest catalog app stale-app (disabled may
name none), cap 512 too-many-assocs, re-add updates
in place keeping paint position; app-remove now
cascades assocs naming it. Taskbar paints
assocs=[id:ext] after apps=[..] in guest stack order.
Proof container: shell-merge PASS=48 FAIL=0 (47+1
assoc leg), vmci-seat cargo 71 passed (56+12+3).
Membrane, established=false, no PC/VM/guest run,
not driver-ready, not fully built. Next seam: guest
shell agent svc86 live origination of catalog+assoc
(Mikal exact yes for guest run).

Focus flip mirror (2026-12-25 weave): relevance
plain -- seat ring owns shared truth both faces paint
into, one taskbar; nested vsock consumer accepts
guest focus|id (guest-applied host click
re-originates it) but vmci-seat and this mirror
refused it unknown-record, so both host faces kept
painting the old window pressed. apply_guest now
mirrors nested _inner/apply_focus exact: empty-id /
field-too-long / stale-window (linux: ids are host
paint, never guest focus truth) / already-focused
(sole guest focused, not minimized) refuse whole;
target sole guest focused, minimized clears,
flashing stops on foreground. Proof container:
shell-merge PASS=49 FAIL=0 (48+1 focus leg),
vmci-seat cargo 72 passed (57+12+3, +1 focus leg),
nested seat_vsock PASS=668 FAIL=0. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: guest C
seat_core focus| mirror / maximize|unmaximize|
guest flips on vmci+shell-merge (same gap family).

Maximize flip mirror (2026-12-25 weave): relevance
plain -- seat ring owns shared truth both faces paint
into, one taskbar; nested vsock consumer accepts guest
maximize|id / unmaximize|id but vmci-seat and this
mirror refused them unknown-record, so both host faces
kept painting max= truth from win-add only. apply_guest
now mirrors nested _inner exact: empty-id /
field-too-long / stale-window (linux: ids are host
paint, never guest max truth) / not-task-window, then
maximize already-minimized before already-maximized,
unmaximize not-restorable; refusals whole, enveloped
flip applies, replay refuses. Proof container:
shell-merge PASS=50 FAIL=0 (49+1 maximize leg),
vmci-seat cargo 73 passed (58+12+3), nested seat_vsock
PASS=668 FAIL=0. Membrane, established=false, no
PC/VM/guest run, not driver-ready, not fully built.
Next seam: guest C seat_core focus|/maximize|/
unmaximize| mirrors (same gap family).

Guest fullscreen truth fs= (2026-12-25 weave):
apply_guest mirrors vmci-seat/nested exact --
win |fs:0|1 field 15, fullscreen|id /
unfullscreen|id flips, bad-fullscreen /
already-fullscreen / not-fullscreen refusals
whole, linux: paint never guest fs truth,
enveloped flip applies, replay refuses. Proof:
shell-merge PASS=51 FAIL=0. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built.
