#!/usr/bin/env python3
import sys
sys.path.insert(0, '.')
import weston_nest
from weston_nest import (kwin_to_records, merge_records, click_route,
                         nested_weston_argv, KWIN_LIST_SCRIPT,
                         KWIN_RAISE_SCRIPT, session_binding,
                         merge_records_bound, click_route_bound,
                         start_route_bound, dismiss_route,
                         clock_route, clock_context_route,
                         clock_menu_route,
                         taskbar_context_route,
                         taskbar_menu_route)
passed = failed = 0
def check(name, cond):
    global passed, failed
    if cond: passed += 1; print('PASS', name)
    else: failed += 1; print('FAIL', name)

wins = [
  {'internalId': '{aaa-1}', 'caption': 'Home - Dolphin',
   'resourceClass': 'org.kde.dolphin', 'active': True},
  {'internalId': 'bbb', 'caption': 'Konsole | shell',
   'resourceClass': 'konsole', 'active': False, 'minimized': True},
  {'internalId': 'panel', 'caption': 'Panel', 'resourceClass': 'plasmashell',
   'dock': True},
  {'internalId': 'desk', 'caption': 'Desktop', 'desktopWindow': True},
]
recs = kwin_to_records(wins)
check('linux_records', recs == [
  'win|linux:-aaa-1-|org.kde.dolphin|Home - Dolphin|1|none'
  '|tooltip:Home - Dolphin',
  'win|linux:bbb|konsole|Konsole shell|0|none'
  '|tooltip:Konsole shell'])
# Task-button tooltip (2026-12-24): no caption known
# originates tooltip:- explicit none, group label is
# the button title only, never hover truth; click
# route strips trailing tooltip exact.
check('linux_tooltip_none_no_caption',
      kwin_to_records([{'internalId': 'x1', 'caption': '',
                        'resourceClass': 'konsole'}])
      == ['win|linux:x1|konsole|konsole|0|none|tooltip:-']
      and click_route('linux:bbb', recs)
          == 'click linux:bbb route=kwin-raise')
guest = ['win|hwnd:1001|notepad|Untitled - Notepad|0|7',
         'tray-add|tray:volume|Volume']
merged = merge_records(guest, recs)
check('merged_both_sides', len(merged) == 4)
check('click_linux_kwin_raise',
      click_route('linux:bbb', merged) ==
      'click linux:bbb route=kwin-raise')
check('click_focused_linux_toggles_minimize',
      click_route('linux:-aaa-1-', merged) ==
      'task minimize linux:-aaa-1- route=kwin-minimize toggle=1')
check('click_focused_guest_toggles_minimize',
      click_route('hwnd:1001', merge_records(
          ['win|hwnd:1001|notepad|Untitled|1|7'], [])) ==
      'task minimize hwnd:1001 route=guest-minimize toggle=1')
check('click_minimized_focused_restores',
      click_route('hwnd:1001', merge_records(
          ['win|hwnd:1001|notepad|Untitled|1|7|-|top|0|-|0|1'],
          [])) ==
      'click hwnd:1001 route=guest-focus restore=[hwnd:1001]')
check('click_guest_focus',
      click_route('hwnd:1001', merged) ==
      'click hwnd:1001 route=guest-focus')
modal_merged = merge_records(
    guest + ['win|hwnd:1002|notepad|Save As|1|8|hwnd:1001|owned|1|300,200,400,300'],
    recs)
check('click_modal_redirect',
      click_route('hwnd:1001', modal_merged) ==
      'click hwnd:1001 route=guest-focus-modal modal=hwnd:1002')
cyc = ['win|hwnd:1|g|A|0|1|hwnd:2|owned|1|-',
       'win|hwnd:2|g|B|0|2|hwnd:1|owned|1|-']
check('click_modal_cycle_refused',
      click_route('hwnd:1', cyc) == 'refused modal-cycle')
check('click_stale_refused',
      click_route('linux:ghost', merged) ==
      'refused stale-window linux:ghost')
try:
    kwin_to_records(wins + [wins[0]]); check('dup_refused', False)
except ValueError: check('dup_refused', True)
try:
    merge_records(guest, ['win|hwnd:1001|x|y|0|7'])
    check('merge_dup_refused', False)
except ValueError: check('merge_dup_refused', True)
try:
    kwin_to_records('nope'); check('bad_list_refused', False)
except ValueError: check('bad_list_refused', True)
argv = nested_weston_argv()
check('weston_nested_argv', argv[:2] == ['weston', '--backend=wayland']
      and '--fullscreen' not in argv)
check('kwin_scripts_shape', 'workspace.windowList()' in KWIN_LIST_SCRIPT
      and 'workspace.activeWindow = w' in KWIN_RAISE_SCRIPT)
# Painted linux: ids are sanitized ('{aaa-1}' -> '-aaa-1-');
# every action script must sanitize the raw internalId
# the exact linux_id way before comparing, else it
# matches no window (2026-12-25 weave).
check('kwin_scripts_sanitized_id_match', all(
    ".replace(/[^A-Za-z0-9_.:-]/g, '-').slice(0, 57)"
    " === '-aaa-1-'" in script % '-aaa-1-'
    and "=== '{aaa-1}'" not in script % '-aaa-1-'
    for script in (weston_nest.KWIN_RAISE_SCRIPT,
                   weston_nest.KWIN_MINIMIZE_SCRIPT,
                   weston_nest.KWIN_RESTORE_SCRIPT,
                   weston_nest.KWIN_MAXIMIZE_SCRIPT,
                   weston_nest.KWIN_CLOSE_SCRIPT)))
# One-user session binding gate: armed tuple = svc82
# record shape; markers ride svc86 tray records.
SID = 'S-1-5-21-111-222-333-1001'
PROF = 'C:\\Users\\mikal'
bound_guest = guest + [
  f'tray-add|tray:identity|sid={SID} session=1',
  f'tray-add|tray:profile|{PROF}']
armed = (SID, 1, PROF)
check('binding_unbound_label',
      session_binding(guest, None) == 'unbound'
      and merge_records_bound(guest, recs, None)[1] == 'unbound')
merged_b, binding_b = merge_records_bound(bound_guest, recs, armed)
check('binding_bound_merge',
      binding_b == 'bound' and len(merged_b) == 6)
check('binding_bound_click',
      click_route_bound('hwnd:1001', bound_guest, merged_b, armed)
      == 'click hwnd:1001 route=guest-focus binding=bound established=false')
check('binding_mismatch_click_refused',
      click_route_bound('hwnd:1001', bound_guest, merged_b,
                        ('S-1-5-21-111-222-333-1002', 1, PROF))
      == 'refused session-binding refused: sid-mismatch established=false')
refusals = []
for bad_armed, bg in [
    (('', 1, ''), bound_guest),
    ((SID, 2, PROF), bound_guest),
    ((SID, 1, 'C:\\Users\\other'), bound_guest),
    (armed, guest),
    (armed, [f'tray-add|tray:identity|sid={SID} session=1']),
    (armed, ['tray-add|tray:identity|bogus',
             f'tray-add|tray:profile|{PROF}'])]:
    try:
        session_binding(bg, bad_armed); refusals.append('no-refusal')
    except ValueError as e:
        refusals.append(str(e))
check('binding_refusals_exact', refusals == [
  'session-binding refused: armed-record-incomplete',
  'session-binding refused: session-mismatch',
  'session-binding refused: profile-mismatch',
  'session-binding refused: missing-identity-marker',
  'session-binding refused: missing-profile-marker',
  'session-binding refused: malformed-identity-marker'])
try:
    merge_records_bound(bound_guest, recs, (SID, 2, PROF))
    check('binding_mismatch_merge_refused', False)
except ValueError:
    check('binding_mismatch_merge_refused', True)
check('binding_start_bound_and_refused',
      start_route_bound(True, bound_guest, armed)
      == 'start route=host-menu+guest-intent tray-click|tray:start binding=bound established=false'
      and start_route_bound(True, bound_guest, (SID, 2, PROF))
      == 'start route=host-menu refused session-binding refused: session-mismatch established=false')
# Popup grab/dismiss + minimize coupling (2026-12-24).
gm = merge_records([
  'win|hwnd:100|notepad|notes|0|100|-|top|0|-|0|1',
  'win|hwnd:101|notepad|Save|1|101|hwnd:100|owned|1|-|0|0',
  'win|hwnd:102|notepad|File|0|102|hwnd:100|popup|0|-|1|0'], [])
check('click_min_modal_restore',
      click_route('hwnd:100', gm) ==
      'click hwnd:100 route=guest-focus-modal '
      'modal=hwnd:101 restore=[hwnd:100]')
check('dismiss_grabbed_popup',
      dismiss_route('hwnd:102', gm) ==
      'dismiss hwnd:102 route=guest-dismiss grab=1'
      and dismiss_route('hwnd:101', gm) ==
      'refused bad-dismiss'
      and dismiss_route('hwnd:999', gm) ==
      'refused stale-window hwnd:999')
# Clock/calendar click (2026-12-24): host-calendar
# toggle record mirror exact, no guest intent.
check('clock_route_host_calendar',
      clock_route(True)
      == 'clock-click route=host-calendar open=1'
      and clock_route()
      == 'clock-click route=host-calendar open=0')
# Clock right-click (2026-12-24): host taskbar menu
# toggle + entry routes mirror exact, marker/bad
# refuse, no guest intent.
check('clock_context_menu_routes',
      clock_context_route(True)
      == 'clock-context route=host-taskbar-menu open=1'
      and clock_context_route()
      == 'clock-context route=host-taskbar-menu open=0'
      and clock_menu_route('adjust-date-time')
      == 'clock-menu adjust-date-time route=host-datetime'
      and clock_menu_route('taskbar-settings')
      == 'clock-menu taskbar-settings route=host-taskbar-settings'
      and clock_menu_route('tray:start')
      == 'refused marker-clock tray:start'
      and clock_menu_route('lock-taskbar')
      == 'refused bad-clock-action lock-taskbar')
# Taskbar empty-area right-click (2026-12-24):
# toggle + Show the desktop targets (guest minimized
# excluded, linux included) / Taskbar settings host
# mirror exact, marker/unbacked refuse whole.
check('taskbar_context_menu_routes',
      taskbar_context_route(True)
      == 'taskbar-context route=host-taskbar-menu open=1'
      and taskbar_context_route()
      == 'taskbar-context route=host-taskbar-menu open=0'
      and taskbar_menu_route('show-desktop', [
          'win|linux:a|dolphin|Home|0|none',
          'win|hwnd:400|notepad|notes|1|400',
          'win|hwnd:401|notepad|min|0|401|-|top|0|-|0|1',
          'win|hwnd:402|notepad|dlg|0|402|hwnd:400|owned|1|-'])
      == 'taskbar-menu show-desktop '
         'route=seat-show-desktop '
         'targets=[linux:a,hwnd:400]'
      and taskbar_menu_route('taskbar-settings', [])
      == 'taskbar-menu taskbar-settings '
         'route=host-taskbar-settings'
      and taskbar_menu_route('show-desktop', [])
      == 'refused no-windows-to-minimize'
      and taskbar_menu_route('tray:start', [])
      == 'refused marker-taskbar tray:start'
      and taskbar_menu_route('cascade-windows', [])
      == 'refused bad-taskbar-action cascade-windows'
      and taskbar_menu_route('task-manager', [])
      == 'refused bad-taskbar-action task-manager')
check('host_settings_argv_mirror',
      weston_nest.host_settings_argv('host-datetime')
      == ['systemsettings', 'kcm_clock']
      and weston_nest.host_settings_argv(
          'host-taskbar-settings')
      == 'surface plasmoid-configure '
         'org.rustytree.tasks'
      and weston_nest.host_settings_argv('tray:start')
      == 'refused bad-host-settings-token tray:start')
check('merge_pin_records',
      weston_nest.merge_records(
          ['pin-add|notepad|0', 'pin-remove|wordpad'],
          []) == ['pin-add|notepad|0',
                  'pin-remove|wordpad'])
check('merge_toast_records',
      weston_nest.merge_records(
          ['toast-add|toast:save|hwnd:100|Saved',
           'toast-remove|toast:save'],
          []) == ['toast-add|toast:save|hwnd:100|Saved',
                  'toast-remove|toast:save'])
check('merge_jump_records',
      weston_nest.merge_records(
          ['jump-add|wordpad|recent|0|notes.rtf|C:\\notes.rtf',
           'jump-remove|wordpad|recent|0'],
          []) == ['jump-add|wordpad|recent|0|notes.rtf|C:\\notes.rtf',
                  'jump-remove|wordpad|recent|0'])
print(f'weston-nest PASS={passed} FAIL={failed} established=false')
sys.exit(1 if failed else 0)
