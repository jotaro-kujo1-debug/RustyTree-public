#!/usr/bin/env python3
"""Plasma-shell tests (membrane). Run: python3 test_plasma_shell.py"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from plasma_shell import parse_state, task_buttons, click_route, start_route, tray_click

PASS = FAIL = 0
def check(name, cond):
    global PASS, FAIL
    if cond: PASS += 1
    else: FAIL += 1; print('FAIL', name)

STATE = """guest|awake
win|linux:abc|dolphin|Home - Dolphin|0|none
win|hwnd:1234|notepad|Untitled - Notepad|1|rail-7
tray-add|tray:net|Network
tray-add|tray:start|Start
established=false
"""
s = parse_state(STATE)
check('parse-windows', len(s['windows']) == 2)
check('parse-guest-awake', s['guest_awake'] is True)
check('parse-established-false', s['established'] is False)
b = task_buttons(s)
check('buttons-merged-order', [x['id'] for x in b] == ['linux:abc', 'hwnd:1234'])
check('buttons-pressed-focused', b[1]['pressed'] and not b[0]['pressed'])
check('buttons-sides', b[0]['side'] == 'linux' and b[1]['side'] == 'guest')
check('click-linux-kwin-raise',
      click_route(s, 'linux:abc') == 'click linux:abc route=kwin-raise')
check('click-guest-focus',
      click_route(s, 'hwnd:1234') == 'click hwnd:1234 route=guest-focus')
check('click-stale-refused',
      click_route(s, 'hwnd:9999') == 'refused stale-window hwnd:9999')
check('start-awake', start_route(s) ==
      'start route=host-menu+guest-intent tray-click|tray:start')
s2 = parse_state('guest|asleep\nestablished=false\n')
check('start-asleep-power-on', start_route(s2) ==
      'start route=host-menu guest-asleep power-on-available')
check('tray-click', tray_click(s, 'tray:net') ==
      'tray-click|tray:net route=guest-focus')
check('tray-stale-refused', tray_click(s, 'tray:no') ==
      'refused stale-tray tray:no')
s3 = parse_state(STATE + 'tray-remove|tray:net\n')
check('tray-remove', [t['id'] for t in s3['tray']] == ['tray:start'])
for name, bad in [
    ('dup-refused', 'win|linux:a|g|t|0|none\nwin|linux:a|g|t|0|none\n'),
    ('unknown-side-refused', 'win|foo:a|g|t|0|none\n'),
    ('two-focused-refused',
     'win|linux:a|g|t|1|none\nwin|hwnd:1|g|t|1|none\n'),
    ('unknown-record-refused', 'bogus|x\n'),
    ('bad-win-refused', 'win|linux:a|g\n'),
]:
    try:
        parse_state(bad); check(name, False)
    except ValueError:
        check(name, True)

base = os.path.dirname(os.path.abspath(__file__))
for pid in ('org.rustytree.start', 'org.rustytree.tasks',
            'org.rustytree.trayclock'):
    meta = open(f'{base}/{pid}/metadata.json').read()
    qml = open(f'{base}/{pid}/contents/ui/main.qml').read()
    js = open(f'{base}/{pid}/contents/code/seat.js').read()
    check(f'{pid}-meta-id', f'"Id":"{pid}"' in meta)
    check(f'{pid}-meta-plasma6',
          '"X-Plasma-API-Minimum-Version":"6.0"' in meta
          and '"KPackageStructure":"Plasma/Applet"' in meta
          and '"X-Plasma-MainScript":"ui/main.qml"' in meta)
    check(f'{pid}-qml-plasmoiditem', 'PlasmoidItem {' in qml
          and 'import org.kde.plasma.plasmoid' in qml)
    check(f'{pid}-qml-olive-blacksafe', '#5e7c3a' in qml
          and '#7a8b4f' in qml and 'established=false' in qml)
    check(f'{pid}-click-fallback-log',
          'function emitClick(record)' in qml
          and 'clicks.log' in qml and '2>/dev/null ||' in qml
          and 'root.emitClick(' in qml)
    if pid == 'org.rustytree.start':
        check('start-click-toggles-expanded',
              'root.expanded = !root.expanded' in qml
              and 'fullRepresentation' in qml)
    check(f'{pid}-js-routing-parity',
          'route=kwin-raise' in js and 'route=guest-focus' in js
          and 'tray-click|tray:start' in js
          and 'power-on-available' in js)

# Routing strings parity with weston-nest source (cannot import:
# container python stdlib json module missing, noted in README).
weston = open(os.path.join(base, '..', 'weston-nest',
                           'weston_nest.py')).read()
for frag in ('route=kwin-raise', 'route=guest-focus',
             'tray-click|tray:start', 'power-on-available',
             'refused stale-window'):
    check(f'weston-parity-{frag}', frag in weston)

print(f'plasma-shell PASS={PASS} FAIL={FAIL}')
sys.exit(1 if FAIL else 0)
