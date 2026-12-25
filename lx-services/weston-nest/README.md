# weston-nest

Relevance plain: Windows apps natively on Linux as one shell.
Mikal decision 2026-12-23 ~19:57 PST: nested Weston route, readily
usable pieces as-is, do not fight KWin, do not rewrite donor code.

Shape (membrane, established=false, no PC/VM/guest run):
- Weston nested in KWin via its wayland backend hosts the
  RAIL/FreeRDP + RetroBar surface as one window KWin can focus,
  giving Linux a handle on the bar (ends click-marker-first).
- KWin scripting enumerates Linux windows; core converts them to
  svc86-shaped `win|linux:<id>|<group>|<title>|<focused>|none`
  records merged beside guest `win|hwnd:*` records, so RetroBar's
  list knows Linux windows (the only real issue in his videos).
- Bar click routes: `linux:*` -> KWin raise
  (`workspace.activeWindow = w`, host permission, no urgency
  flash); `hwnd:*` -> guest-focus svc86 intent; stale refused.
- Launch shape in code only, windowed, never fullscreen trap.
  Not run on his PC; guest/PC run only Mikal exact yes.

Sources (searched 2026-12-23, confidence high on backend/scripting
shapes, medium on WSLg internals via secondary writeups):
- Weston wayland backend nested in another compositor:
  https://wayland.pages.freedesktop.org/weston/toc/running-weston.html
- WSLg: Weston + FreeRDP RAIL/VAIL remoting individual windows,
  open source microsoft/wslg:
  https://danielcosenza.com/posts/wsl-gui-apps-wslg/
  https://deepwiki.com/microsoft/wslg/3.3-freerdp-integration
- KWin scripting windowList/caption/resourceClass/raiseWindow,
  activeWindow assignment bypasses focus-stealing prevention:
  https://slicker.me/kde/kwin-scripting.html
  https://rudd-o.com/linux-and-free-software/how-to-raise-a-window-under-wayland-or-x11-when-using-kde-kwin-plasma

Proof: test_weston_nest.py container core only. Not driver-ready,
not fully built, established=false always.

Priority update 2026-12-23 ~20:01 PST (his words): difficult piece
is focus on Start menu working; bar owns both calls (Linux and
guest). Pieces already exist: WinPodX, Microsoft-built WSLg Weston
RAIL layer inverted/plugged in. SoftWindows/translator backup
only, not focus. Usable ASAP from his videos: already-open window
buttons do not reliably raise, Start does not focus, click-Notepad
marker workaround, KWin red urgency flash. Goal: one compositor-
owned thing (nested Weston surface / merged bar). Current setup
works except Looking Glass; do not invent issues, do not fix
Looking Glass. Start route: host menu instant + guest intent
queued when awake, never marker-dependent.

Correction 2026-12-23 ~20:04 PST: remotewin reads windows out to
Linux, displayed window Windows side, does not solve focus. Change
RetroBar itself (RetroBarVmAware.cs patch shape, not compiled in
container): ManagedShell TasksService collection gains Linux
entries, click routing bar-owns-both, Start focus first. Patching
a Windows program, not changing Windows.

Route 2026-12-23 ~20:09 PST exact: host piece runs under Wine,
EXE won't work any other way, Wine already Linux-aware, routing
through Wine / reverse WSL easiest, take literally. Plasma uses
no EXEs; patched RetroBar EXE twin under Wine on host, guest
RetroBar patched aware of VM outside, seat records between,
nested Weston surface compositor-owned, bar owns both calls,
Start focus + already-open raise first. One shell, VM-positive
shell for KDE, no two half-functional Start menus layered.

Presenter binding gate wired 2026-12-23 (membrane):
relevance plain — seat ring owns shared truth both
sides paint into; this presenter must not merge/raise/
route another user/session's guest windows.
session_binding(guest_records, armed) takes the
shell-merge taskbar_bound armed tuple (sid, session,
profile) copied from the svc82-armed record and checks
svc86 tray:identity/tray:profile markers exact:
armed=None = unbound honest label, established=false,
merge/route as before; match = bound;
merge_records_bound / click_route_bound /
start_route_bound gate first, mismatch/missing/
malformed/partial refuses whole with vmci-seat
shell_session_binding reason tokens, nothing merged
or routed, Start queues no guest intent on refusal
(host menu still instant). test_weston_nest.py
PASS=17 FAIL=0 (10 + 7 binding). Limits: core only,
no KWin/Weston run, armed record supplied by caller
(no seat fetch yet), unbound still merges labelled,
established=false always, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: caller wires
armed record from seat svc82 state + KWin raise/Start
focus on his PC only with Mikal exact yes.

Task-button toggle (2026-12-24): click_route mirrors
plasma_shell exact -- focused top click emits 'task
minimize <id> route=guest-minimize|kwin-minimize
toggle=1', minimized focused restores with restore=[..],
modal child takes the click. test_weston_nest.py
PASS=24 FAIL=0. Membrane, established=false, no
KWin/Weston run, no PC/VM/guest run, not driver-ready,
not fully built.

Clock/calendar click (2026-12-24): clock_route
mirrors plasma_shell exact -- 'clock-click
route=host-calendar open=0|1', host calendar flyout
toggle, no guest intent. test_weston_nest.py PASS=26
FAIL=0. Membrane, established=false, no KWin/Weston
run, no PC/VM/guest run, not driver-ready, not fully
built.

Clock right-click (2026-12-24): clock_context_route/
clock_menu_route mirror plasma_shell exact --
'clock-context route=host-taskbar-menu open=0|1',
'clock-menu adjust-date-time route=host-datetime',
'clock-menu taskbar-settings
route=host-taskbar-settings', marker/bad action
refuse whole, no guest intent. test_weston_nest.py
PASS=27 FAIL=0. Membrane, established=false, no
KWin/Weston run, no PC/VM/guest run, not
driver-ready, not fully built.

Taskbar empty-area right-click (2026-12-24):
taskbar_context_route/taskbar_menu_route mirror
plasma_shell exact -- 'taskbar-context
route=host-taskbar-menu open=0|1', Show the desktop
targets (top only, guest minimized excluded, linux
included, modal cycle refuses), Taskbar settings
host token, marker/unbacked cascade/tile/
task-manager refuse whole. test_weston_nest.py
PASS=28 FAIL=0. Membrane, established=false, no
KWin/Weston run, no PC/VM/guest run, not
driver-ready, not fully built.

Host settings surface mirror (2026-12-24):
host_settings_argv('host-taskbar-settings') mirrors
plasma_shell exact -- 'surface plasmoid-configure
org.rustytree.tasks' (tasks applet config dialog,
opened in-widget; no guessed argv). test_weston_nest.py
PASS=29 FAIL=0. Membrane, established=false, no
KWin/Weston run, no PC/VM/guest run, not
driver-ready, not fully built.
