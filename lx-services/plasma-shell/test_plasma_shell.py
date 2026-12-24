#!/usr/bin/env python3
"""Plasma-shell tests (membrane). Run: python3 test_plasma_shell.py"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from plasma_shell import parse_state, task_buttons, click_route, start_route, tray_click, hidden, dismiss_route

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

# Popup/owned parenting (2026-12-24): no taskbar button
# for owned/popup; focused dialog presses owner button.
s2 = parse_state("""win|hwnd:100|notepad|notes - Notepad|0|100
win|hwnd:101|notepad|Save As|1|101|hwnd:100|owned
win|hwnd:102|notepad|File menu|0|102|hwnd:100|popup
established=false
""")
b2 = task_buttons(s2)
check('owned-popup-no-button', [x['id'] for x in b2] == ['hwnd:100'])
check('focused-dialog-presses-owner', b2[0]['pressed'] is True)
check('owner-kind-parsed', s2['windows'][1]['owner'] == 'hwnd:100'
      and s2['windows'][1]['kind'] == 'owned'
      and s2['windows'][0]['kind'] == 'top')
for bad in ('win|hwnd:1|g|T|0|1|-|owned\n',
            'win|hwnd:1|g|T|0|1|hwnd:1|popup\n',
            'win|hwnd:1|g|T|0|1|hwnd:2|child\n'):
    try:
        parse_state(bad); check('bad-owner-kind refused', False)
    except ValueError:
        check('bad-owner-kind refused', True)

# Modal + geometry (2026-12-24): owner click redirects
# to modal, geom parsed exact, bad modal/geom refused.
s3 = parse_state("""win|hwnd:100|notepad|notes|0|100|-|top|0|100,50,800,600
win|hwnd:101|notepad|Save As|1|101|hwnd:100|owned|1|300,200,400,300
win|hwnd:102|notepad|File menu|0|102|hwnd:100|popup|0|120,80,220,300
established=false
""")
check('modal-geom-parsed', s3['windows'][1]['modal'] is True
      and s3['windows'][1]['geom'] == (300, 200, 400, 300)
      and s3['windows'][0]['geom'] == (100, 50, 800, 600)
      and s3['windows'][2]['modal'] is False)
check('modal-click-redirect',
      click_route(s3, 'hwnd:100') ==
      'click hwnd:100 route=guest-focus-modal modal=hwnd:101')
check('modal-click-direct',
      click_route(s3, 'hwnd:101') ==
      'click hwnd:101 route=guest-focus')
b3 = task_buttons(s3)
check('modal-presses-owner-no-button',
      [x['id'] for x in b3] == ['hwnd:100']
      and b3[0]['pressed'] is True)
for bad in ('win|hwnd:1|g|T|0|1|hwnd:2|popup|1|-\n',
            'win|hwnd:1|g|T|0|1|-|top|1|-\n',
            'win|hwnd:1|g|T|0|1|hwnd:2|popup|0|1,2,0,4\n',
            'win|hwnd:1|g|T|0|1|hwnd:2|popup|0|01,2,3,4\n',
            'win|hwnd:1|g|T|0|1|hwnd:2|popup|2|-\n'):
    try:
        parse_state(bad); check('bad-modal-geom refused', False)
    except ValueError:
        check('bad-modal-geom refused', True)
scyc = parse_state('win|hwnd:1|g|A|0|1|hwnd:2|owned|1|-\n'
                   'win|hwnd:2|g|B|0|2|hwnd:1|owned|1|-\n')
check('modal-cycle-refused',
      click_route(scyc, 'hwnd:1') == 'refused modal-cycle')

# Popup grab/dismiss + owned minimize/restore
# (2026-12-24): 12-field grab/min, hidden under
# minimized owner, button unpressed, click restore
# suffix, dismiss route, bad grab/min refused.
s4 = parse_state("""win|hwnd:100|notepad|notes|0|100|-|top|0|-|0|1
win|hwnd:101|notepad|Save As|1|101|hwnd:100|owned|1|-|0|0
win|hwnd:102|notepad|File menu|0|102|hwnd:100|popup|0|-|1|0
established=false
""")
check('grab-min-parsed', s4['windows'][0]['minimized'] is True
      and s4['windows'][2]['grab'] is True)
check('hidden-under-min-owner', hidden(s4, 'hwnd:101')
      and hidden(s4, 'hwnd:102')
      and not hidden(s4, 'hwnd:100'))
b4 = task_buttons(s4)
check('min-owner-button-unpressed',
      [x['id'] for x in b4] == ['hwnd:100']
      and b4[0]['pressed'] is False)
check('click-min-modal-restore',
      click_route(s4, 'hwnd:100') ==
      'click hwnd:100 route=guest-focus-modal '
      'modal=hwnd:101 restore=[hwnd:100]')
check('dismiss-grabbed-popup',
      dismiss_route(s4, 'hwnd:102') ==
      'dismiss hwnd:102 route=guest-dismiss grab=1'
      and dismiss_route(s4, 'hwnd:101') ==
      'refused bad-dismiss'
      and dismiss_route(s4, 'hwnd:999') ==
      'refused stale-window hwnd:999')
for bad in ('win|hwnd:1|g|T|0|1|-|top|0|-|1|0\n',
            'win|hwnd:1|g|T|0|1|hwnd:2|owned|0|-|1|0\n',
            'win|hwnd:1|g|T|0|1|-|top|0|-|0|2\n'):
    try:
        parse_state(bad); check('bad-grab-min refused', False)
    except ValueError:
        check('bad-grab-min refused', True)

# icon reference in seat/task records (2026-12-24): explicit
# win field 13 wins, '-' / absent falls back to catalog app
# icon by group, no app = '-'; bad icon refuses whole.
s5 = parse_state("""app|notepad|Notepad|accessories-text-editor|-|guest|guest|profile|save|1
win|hwnd:200|notepad|notes|1|200|-|top|0|-|0|0|win-notepad
win|hwnd:201|notepad|other|0|201|-|top|0|-|0|0|-
win|linux:d1|dolphin|Home|0|none
established=false
""")
b5 = {x['id']: x for x in task_buttons(s5)}
check('icon-explicit-wins', b5['hwnd:200']['icon'] == 'win-notepad'
      and b5['hwnd:200']['pressed'] is True)
check('icon-catalog-fallback',
      b5['hwnd:201']['icon'] == 'accessories-text-editor')
check('icon-none-dash', b5['linux:d1']['icon'] == '-')
for bad in ('win|hwnd:1|g|T|0|1|-|top|0|-|0|0|\n',
            'win|hwnd:1|g|T|0|1|-|top|0|-|0|0| padded\n'):
    try:
        parse_state(bad); check('bad-icon refused', False)
    except ValueError:
        check('bad-icon refused', True)

print(f'plasma-shell PASS={PASS} FAIL={FAIL}')
sys.exit(1 if FAIL else 0)
