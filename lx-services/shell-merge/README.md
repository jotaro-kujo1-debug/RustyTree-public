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
