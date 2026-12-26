#!/usr/bin/env python3
"""Fixture tests: provider records in, exact seat records out.
Membrane, established=false."""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(os.path.dirname(
    os.path.abspath(__file__)), '..', 'plasma-shell'))
import provider_adapter, plasma_shell

PASS = FAIL = 0
def check(name, cond):
    global PASS, FAIL
    if cond: PASS += 1
    else:
        FAIL += 1
        print('FAIL', name)

LSW_APPS = [
    {'id': 'C:\\Windows\\System32\\notepad.exe', 'name': 'Notepad',
     'exe_path': 'C:\\Windows\\System32\\notepad.exe'},
    {'id': 'C:\\Program Files\\Steam\\steam.exe', 'name': 'Steam',
     'exe_path': 'C:\\Program Files\\Steam\\steam.exe'},
]
WINGOS_APPS = [
    {'name': 'Notepad', 'path': 'C:\\Windows\\System32\\notepad.exe'},
    {'name': 'Paint', 'path': 'C:\\Windows\\System32\\mspaint.exe'},
]

a = provider_adapter.ProviderAdapter(
    'lsw', 'lsw', 'profile:mikal', 'save:mikal')
check('lsw-apps', a.ingest_lsw_list_apps(LSW_APPS) == 2)
check('wingos-merge', a.ingest_wingos_catalog(WINGOS_APPS) == 2)
snap = a.snapshot()
check('owner-line', snap['owner_line'] == 'provider-owner|lsw|lsw')
check('dedup-one-notepad',
      sum('notepad' in r for r in snap['app_records']) == 1)
check('three-apps', len(snap['app_records']) == 3)
check('established-false', snap['established'] is False)

# Empty scan changes nothing.
before = list(snap['app_records'])
check('empty-scan', a.ingest_lsw_list_apps([]) == 0
      and a.snapshot()['app_records'] == before)

# Removed stays removed across rescan; explicit added revives.
a.ingest_apps_changed({'removed': ['steam.exe']})
check('removed-gone',
      not any('|steam|' in r for r in a.snapshot()['app_records']))
a.ingest_lsw_list_apps(LSW_APPS)
check('removed-stays-removed',
      not any('|steam|' in r for r in a.snapshot()['app_records']))
a.ingest_apps_changed({'added': [LSW_APPS[1]]})
check('explicit-added-revives',
      any('|steam|' in r for r in a.snapshot()['app_records']))

# Windows: shell filtered, focused kept, svc86 shape parses.
n = a.ingest_windows('lsw', [
    {'hwnd': 101, 'pid': 10, 'title': 'Untitled - Notepad',
     'exe_path': 'C:\\Windows\\System32\\notepad.exe',
     'client_w': 800, 'client_h': 600, 'focused': True},
    {'hwnd': 102, 'pid': 11, 'title': '',
     'exe_path': 'C:\\Windows\\explorer.exe'},
    {'hwnd': 103, 'pid': 12, 'title': 'Steam',
     'exe_path': 'C:\\Program Files\\Steam\\steam.exe'},
])
snap = a.snapshot()
check('shell-filtered', n == 2 and len(snap['win_records']) == 2)
check('win-record-exact', snap['win_records'][0] ==
      'win|hwnd:101|notepad|Untitled - Notepad|1|mirror'
      '|tooltip:Untitled - Notepad')
state = plasma_shell.parse_state(
    '\n'.join(snap['win_records'] + snap['app_records'])
    + '\nguest|awake\nestablished=false\n')
check('plasma-parses', len(state['windows']) == 2
      and len(state['apps']) == 3)

# Contested focus marked, both demoted, never merged.
a.ingest_windows('lsw', [
    {'hwnd': 201, 'title': 'A', 'exe_path': 'C:\\a.exe',
     'focused': True},
    {'hwnd': 202, 'title': 'B', 'exe_path': 'C:\\b.exe',
     'focused': True},
])
snap = a.snapshot()
check('focus-contested-marker',
      'focus-contested|hwnd:201|hwnd:202' in snap['markers'])
check('focus-demoted',
      all('|0|mirror' in r for r in snap['win_records']))

# One guest one owner: non-owner windows marked, not merged.
before = list(a.snapshot()['win_records'])
check('non-owner-refused', a.ingest_windows('wingos', [
    {'hwnd': 301, 'title': 'X', 'exe_path': 'C:\\x.exe'}]) == 0)
snap = a.snapshot()
check('owner-contested-marker',
      'owner-contested|lsw|lsw|wingos' in snap['markers'])
check('truth-untouched', snap['win_records'] == before)

# Malformed refuses whole.
try:
    a.ingest_windows('lsw', [{'hwnd': 'nope', 'title': 'X',
                              'exe_path': 'C:\\x.exe'}])
    check('bad-hwnd-refused', False)
except ValueError:
    check('bad-hwnd-refused', True)

print('PASS=%d FAIL=%d' % (PASS, FAIL))
sys.exit(1 if FAIL else 0)
