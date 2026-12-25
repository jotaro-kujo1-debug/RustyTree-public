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
