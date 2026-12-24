#!/usr/bin/env python3
"""Plasma-shell tests (membrane). Run: python3 test_plasma_shell.py"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from plasma_shell import parse_state, task_buttons, click_route, start_route, start_button, tray_click, tray_buttons, tray_hidden_count, tray_overflow, tray_overflow_click, tray_context, tray_overflow_context, tray_dblclick, tray_overflow_dblclick, tray_middleclick, tray_overflow_middleclick, hidden, dismiss_route, start_menu, menu_click_route, start_menu_context, menu_context_route, task_menu, task_menu_route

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
check('click-focused-guest-toggles-minimize',
      click_route(s, 'hwnd:1234') ==
      'task minimize hwnd:1234 route=guest-minimize toggle=1')
# Task-button toggle (2026-12-24): unfocused focuses,
# focused linux toggles kwin-minimize, minimized focused
# truth restores (not pressed), modal child takes click.
stog = parse_state('win|linux:a|dolphin|Home|1|none\n'
                   'win|hwnd:200|notepad|notes|0|200\n'
                   'established=false\n')
check('toggle-linux-focused',
      click_route(stog, 'linux:a') ==
      'task minimize linux:a route=kwin-minimize toggle=1'
      and click_route(stog, 'hwnd:200') ==
      'click hwnd:200 route=guest-focus')
smin = parse_state(
    'win|hwnd:300|notepad|notes|1|300|-|top|0|-|0|1\n'
    'established=false\n')
check('toggle-minimized-restores',
      click_route(smin, 'hwnd:300') ==
      'click hwnd:300 route=guest-focus restore=[hwnd:300]'
      and not task_buttons(smin)[0]['pressed'])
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
          and 'toggle=1' in js
          and 'tray-click|tray:start' in js
          and 'power-on-available' in js)

# Routing strings parity with weston-nest source (cannot import:
# container python stdlib json module missing, noted in README).
weston = open(os.path.join(base, '..', 'weston-nest',
                           'weston_nest.py')).read()
for frag in ('route=kwin-raise', 'route=guest-focus',
             'route=guest-minimize toggle=1',
             'route=kwin-minimize toggle=1',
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
# Paint resolution (2026-12-24 weave): win-<group> identity
# ref never paints raw (not a freedesktop name); catalog
# paintable icon by group paints, raw stays icon_ref.
check('icon-explicit-wins', b5['hwnd:200']['icon_ref'] == 'win-notepad'
      and b5['hwnd:200']['icon'] == 'accessories-text-editor'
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

# Start menu consumption (2026-12-24): catalog start entries
# paint with same icon-ref task buttons fall back to, plus
# running/pressed from win groups; click emits the sink
# 'launch <id> [side=]' record (svc89 decides in sink).
s6 = parse_state("""guest|awake
app|wordpad|WordPad|accessories-text-editor|-|host+guest|guest|profile|save|1
app|notepad|Notepad|win-notepad|-|guest|guest|profile|save|1
app|hidden-tool|Hidden Tool|tool|-|host|host|profile|save|0
win|hwnd:300|notepad|notes|0|300|-|top|0|-|0|0|-
win|hwnd:301|notepad|Save As|1|301|hwnd:300|owned|1|-|0|0|-
win|linux:w1|wordpad|doc|0|none|-|top|0|-|0|1|-
established=false
""")
m6 = start_menu(s6)
check('menu-start-only-name-order',
      [e['id'] for e in m6] == ['notepad', 'wordpad'])
check('menu-icon-same-ref',
      m6[0]['icon_ref'] == 'win-notepad'
      and m6[0]['icon'] == '-'
      and m6[1]['icon'] == 'accessories-text-editor'
      and {x['id']: x for x in task_buttons(s6)}['hwnd:300']['icon']
          == m6[0]['icon'])
check('menu-running-pressed-modal-owner',
      m6[0]['running'] is True and m6[0]['pressed'] is True)
check('menu-running-minimized-unpressed',
      m6[1]['running'] is True and m6[1]['pressed'] is False)
check('menu-sides-preferred-carried',
      m6[1]['sides'] == ['host', 'guest']
      and m6[1]['preferred'] == 'guest')
check('menu-click-launch-record',
      menu_click_route(s6, 'notepad') == 'launch notepad'
      and menu_click_route(s6, 'wordpad', 'host')
          == 'launch wordpad side=host')
check('menu-click-refusals',
      menu_click_route(s6, 'nope') == 'refused stale-app nope'
      and menu_click_route(s6, 'hidden-tool')
          == 'refused stale-app hidden-tool'
      and menu_click_route(s6, 'notepad', 'host')
          == 'refused side-unavailable notepad host')
check('menu-empty-no-apps', start_menu(s) == [])
start_js = open(f'{base}/org.rustytree.start/contents/code/seat.js').read()
start_qml = open(f'{base}/org.rustytree.start/contents/ui/main.qml').read()
check('start-js-menu-mirror',
      'function menuEntries(state)' in start_js
      and 'function menuClickRoute(state, appId, side)' in start_js
      and '"launch " + e.id' in start_js
      and 'refused stale-app' in start_js
      and 'refused side-unavailable' in start_js)
check('start-qml-menu-paints',
      'Seat.menuEntries(root.seatState)' in start_qml
      and 'Seat.menuClickRoute(' in start_qml
      and 'Kirigami.Icon' in start_qml
      and 'modelData.pressed' in start_qml
      and 'Qt.RightButton' in start_qml)

# Start-button pressed-state sync (2026-12-24): pressed =
# menu expanded (same paint as task buttons), guest_awake
# seat truth, route = start_route; JS/QML mirror.
check('start-button-unpressed-awake',
      start_button(s) == {'label': 'start', 'pressed': False,
          'guest_awake': True, 'route': start_route(s)})
check('start-button-pressed-expanded',
      start_button(s, True)['pressed'] is True
      and start_button(s, True)['route'] == start_route(s))
s_asleep = parse_state('guest|asleep\nestablished=false\n')
check('start-button-asleep-route',
      start_button(s_asleep, True)['guest_awake'] is False
      and start_button(s_asleep, True)['pressed'] is True
      and 'power-on-available'
          in start_button(s_asleep)['route'])
check('start-js-button-mirror',
      'function startButton(state, expanded)' in start_js
      and 'pressed: !!expanded' in start_js
      and 'route: startRoute(state)' in start_js)
check('start-qml-button-pressed-paint',
      'Seat.startButton(root.seatState, root.expanded).pressed'
          in start_qml
      and '? root.oliveDark : root.startGreen' in start_qml)

# Trayclock seat format (2026-12-24): tray-add update keeps
# first position, tray-remove drops, re-add appends; paint
# model excludes session markers (identity/profile/start
# stay in state tray for shell_bridge) and invents no
# pressed truth; removed icon click refuses stale.
s7 = parse_state("""guest|awake
win|hwnd:400|notepad|notes|1|400|-|top|0|-|0|0|win-notepad
tray-add|tray:net|Network
tray-add|tray:identity|sid=S-1-5-21-1 session=1
tray-add|tray:vol|Volume
tray-add|tray:profile|C:\\Users\\mikal
tray-add|tray:start|Start
tray-add|tray:net|Network 2
tray-remove|tray:vol
tray-remove|tray:absent
tray-add|tray:vol|Volume 2
established=false
""")
check('tray-update-remove-readd-order',
      [(t['id'], t['title']) for t in tray_buttons(s7)]
      == [('tray:net', 'Network 2'), ('tray:vol', 'Volume 2')])
check('tray-markers-kept-in-state-not-painted',
      {t['id'] for t in s7['tray']} >= {'tray:identity',
          'tray:profile', 'tray:start'}
      and not ({t['id'] for t in tray_buttons(s7)}
               & {'tray:identity', 'tray:profile', 'tray:start'}))
check('tray-buttons-no-invented-pressed',
      all(set(t) == {'id', 'title', 'icon', 'icon_ref'} for t in tray_buttons(s7)))
s7b = parse_state('tray-add|tray:net|Network\n'
                  'tray-remove|tray:net\nestablished=false\n')
check('tray-marker-click-refused',
      tray_click(s7, 'tray:identity')
          == 'refused marker-tray tray:identity'
      and tray_click(s7, 'tray:profile')
          == 'refused marker-tray tray:profile'
      and tray_click(s7, 'tray:net')
          == 'tray-click|tray:net route=guest-focus')
check('tray-removed-click-stale',
      tray_buttons(s7b) == []
      and tray_click(s7b, 'tray:net')
          == 'refused stale-tray tray:net')
check('tray-win13-icon-parsed',
      s7['windows'][0]['icon_ref'] == 'win-notepad'
      and task_buttons(s7)[0]['pressed'] is True)
tray_js = open(f'{base}/org.rustytree.trayclock/contents/code/seat.js').read()
tray_qml = open(f'{base}/org.rustytree.trayclock/contents/ui/main.qml').read()
check('tray-js-current-format-mirror',
      'p.length === 13' in tray_js
      and 'p[0] === "tray-remove"' in tray_js
      and 'function trayButtons(state)' in tray_js
      and 'function trayClick(state, trayId)' in tray_js
      and 'refused stale-tray' in tray_js
      and 'refused marker-tray' in tray_js
      and 'tray:identity' in tray_js)
# Tray hidden/overflow (2026-12-24): hidden:1 icon stays
# in state, excluded from main-row buttons, count exact,
# click still routes; old 3-field visible; re-add without
# field keeps hidden, hidden:0 clears; malformed refuses.
s7c = parse_state('tray-add|tray:net|Network\n'
                  'tray-add|tray:hid|Hid|hidden:1\n'
                  'tray-add|tray:vol|Volume|hidden:0\n'
                  'tray-add|tray:start|Start\n'
                  'established=false\n')
check('tray-hidden-excluded-main-row',
      [t['id'] for t in tray_buttons(s7c)]
      == ['tray:net', 'tray:vol']
      and tray_hidden_count(s7c) == 1
      and {t['id']: t['hidden'] for t in s7c['tray']}
          == {'tray:net': False, 'tray:hid': True,
              'tray:vol': False, 'tray:start': False})
check('tray-hidden-click-still-routes',
      tray_click(s7c, 'tray:hid')
      == 'tray-click|tray:hid route=guest-focus')
s7d = parse_state('tray-add|tray:hid|Hid|hidden:1\n'
                  'tray-add|tray:hid|Hid2\n'
                  'established=false\n')
s7e = parse_state('tray-add|tray:hid|Hid|hidden:1\n'
                  'tray-add|tray:hid|Hid|hidden:0\n'
                  'established=false\n')
check('tray-hidden-keep-and-clear',
      tray_buttons(s7d) == []
      and [t['id'] for t in tray_buttons(s7e)] == ['tray:hid'])
try:
    parse_state('tray-add|tray:bad|Bad|hidden:2\n')
    _bad_hidden = False
except ValueError as e:
    _bad_hidden = 'bad-tray-hidden' in str(e)
check('tray-hidden-malformed-refused', _bad_hidden)
check('tray-js-hidden-mirror',
      'hidden:1' in tray_js and 'trayHiddenCount' in tray_js
      and '!t.hidden' in tray_js)
check('tray-qml-paints-buttons-route',
      'Seat.trayButtons(root.seatState)' in tray_qml
      and 'Seat.trayClick(' in tray_qml
      and 'root.seatState.tray' not in tray_qml)

# Overflow ^ popup (2026-12-24): hidden list in seat
# order, markers excluded even hidden:1, empty = no ^,
# popup click routes the same tray-click record, visible
# /stale/marker refuse whole; JS+QML mirror exact.
s7f = parse_state('tray-add|tray:net|Network\n'
                  'tray-add|tray:hid|Hid|hidden:1\n'
                  'tray-add|tray:identity|SID|hidden:1\n'
                  'tray-add|tray:hid2|Hid2|hidden:1\n'
                  'tray-add|tray:start|Start|hidden:1\n'
                  'established=false\n')
check('tray-overflow-list-order-markers',
      tray_overflow(s7f) == [{'id': 'tray:hid', 'title': 'Hid',
                              'icon': '-', 'icon_ref': '-'},
                             {'id': 'tray:hid2', 'title': 'Hid2',
                              'icon': '-', 'icon_ref': '-'}]
      and tray_hidden_count(s7f) == len(tray_overflow(s7f)) == 2
      and tray_overflow(s) == [])
check('tray-overflow-click-routes',
      tray_overflow_click(s7f, 'tray:hid2')
      == 'tray-click|tray:hid2 route=guest-focus')
check('tray-overflow-click-refusals',
      tray_overflow_click(s7f, 'tray:net')
      == 'refused not-hidden-tray tray:net'
      and tray_overflow_click(s7f, 'tray:gone')
      == 'refused stale-tray tray:gone'
      and tray_overflow_click(s7f, 'tray:identity')
      == 'refused marker-tray tray:identity'
      and tray_overflow_click(s7f, 'tray:start')
      == 'refused stale-tray tray:start')
check('tray-js-overflow-mirror',
      'function trayOverflow(state)' in tray_js
      and 'function trayOverflowClick(state, trayId)' in tray_js
      and 'refused not-hidden-tray' in tray_js
      and 'return trayOverflow(state).length' in tray_js)
check('tray-qml-overflow-popup',
      'Seat.trayOverflow(root.seatState)' in tray_qml
      and 'text: "^"' in tray_qml
      and 'Seat.trayOverflowClick(' in tray_qml
      and 'root.overflowOpen = false' in tray_qml
      and 'root.seatState.tray' not in tray_qml)

# Tray icon-ref (2026-12-24): trailing icon:<ref|-> exact
# svc86/win field-13, main+overflow paint icon, absent
# re-add keeps, icon:- clears, bad/marker/misplaced
# refuse whole, click/context unchanged.
s7g = parse_state('tray-add|tray:net|Network|icon:win-explorer\n'
                  'tray-add|tray:hid|Hid|hidden:1|icon:win-simplewall\n'
                  'tray-add|tray:start|Start\n'
                  'established=false\n')
check('tray-icon-main-overflow-paint',
      tray_buttons(s7g) == [{'id': 'tray:net',
                             'title': 'Network', 'icon': '-',
                             'icon_ref': 'win-explorer'}]
      and tray_overflow(s7g) == [{'id': 'tray:hid',
                                  'title': 'Hid', 'icon': '-',
                                  'icon_ref': 'win-simplewall'}]
      and tray_click(s7g, 'tray:net')
          == 'tray-click|tray:net route=guest-focus'
      and tray_context(s7g, 'tray:net')
          == 'tray-context|tray:net route=guest-tray')
s7h = parse_state('tray-add|tray:net|Network|icon:win-explorer\n'
                  'tray-add|tray:net|Network 2\n'
                  'established=false\n')
s7i = parse_state('tray-add|tray:net|Network|icon:win-explorer\n'
                  'tray-add|tray:net|Network|icon:-\n'
                  'established=false\n')
check('tray-icon-keep-and-clear',
      tray_buttons(s7h)[0]['icon_ref'] == 'win-explorer'
      and tray_buttons(s7i)[0]['icon'] == '-'
      and tray_buttons(s7i)[0]['icon_ref'] == '-')
_bad_icon = 0
for _bad in ('tray-add|tray:bad|Bad|icon:\n',
             'tray-add|tray:bad|Bad|icon: x\n',
             'tray-add|tray:start|Start|icon:win-explorer\n',
             'tray-add|tray:bad|Bad|icon:win-x|hidden:1\n',
             'tray-add|tray:bad|Bad|icon:' + 'x' * 257 + '\n'):
    try:
        parse_state(_bad)
    except ValueError as e:
        _bad_icon += 'bad-tray-icon' in str(e)
check('tray-icon-malformed-refused', _bad_icon == 5)
check('tray-js-icon-mirror',
      'icon:' in tray_js and 'found.icon' in tray_js
      and 'paintIcon(state, t.icon' in tray_js)
check('tray-qml-paints-icon',
      'Kirigami.Icon' in tray_qml
      and 'modelData.icon' in tray_qml)

# Classic task-button right-click menu (2026-12-24):
# Restore/Minimize/Close model + route, guest minimized
# truth decides enabled, modal disables/refuses Close,
# owned/popup/stale/bad-action refuse, linux kwin-side
# with no invented minimized truth.
s8 = parse_state("""guest|awake
win|linux:d1|dolphin|Home|0|none
win|hwnd:500|notepad|notes|1|500|-|top|0|-|0|0|-
win|hwnd:501|notepad|Save As|0|501|hwnd:500|owned|1|-|0|0|-
win|hwnd:502|notepad|File menu|0|502|hwnd:500|popup|0|-|1|0|-
win|hwnd:503|wordpad|doc|0|503|-|top|0|-|0|1|-
established=false
""")
check('task-menu-guest-visible',
      task_menu(s8, 'hwnd:503') == [
          {'action': 'restore', 'label': 'Restore',
           'enabled': True},
          {'action': 'minimize', 'label': 'Minimize',
           'enabled': False},
          {'action': 'close', 'label': 'Close',
           'enabled': True}])
check('task-menu-modal-close-disabled',
      [e['enabled'] for e in task_menu(s8, 'hwnd:500')]
      == [False, True, False])
check('task-menu-linux-no-invented-min',
      [e['enabled'] for e in task_menu(s8, 'linux:d1')]
      == [True, True, True])
check('task-menu-refusals',
      task_menu(s8, 'hwnd:999')
          == 'refused stale-window hwnd:999'
      and task_menu(s8, 'hwnd:501')
          == 'refused not-task-window hwnd:501'
      and task_menu(s8, 'hwnd:502')
          == 'refused not-task-window hwnd:502')
check('task-route-guest-minimize-modal',
      task_menu_route(s8, 'hwnd:500', 'minimize')
      == 'task minimize hwnd:500 route=guest-minimize '
         'modal=hwnd:501')
check('task-route-guest-close',
      task_menu_route(s8, 'hwnd:503', 'close')
      == 'task close hwnd:503 route=guest-close')
check('task-route-guest-restore-min',
      task_menu_route(s8, 'hwnd:503', 'restore')
      == 'task restore hwnd:503 route=guest-restore '
         'restore=[hwnd:503]')
check('task-route-refusals',
      task_menu_route(s8, 'hwnd:500', 'close')
          == 'refused modal-open modal=hwnd:501'
      and task_menu_route(s8, 'hwnd:500', 'restore')
          == 'refused not-minimized hwnd:500'
      and task_menu_route(s8, 'hwnd:503', 'minimize')
          == 'refused already-minimized hwnd:503'
      and task_menu_route(s8, 'hwnd:501', 'close')
          == 'refused not-task-window hwnd:501'
      and task_menu_route(s8, 'hwnd:999', 'close')
          == 'refused stale-window hwnd:999'
      and task_menu_route(s8, 'hwnd:500', 'maximize')
          == 'refused bad-task-action maximize')
check('task-route-linux-kwin',
      task_menu_route(s8, 'linux:d1', 'minimize')
          == 'task minimize linux:d1 route=kwin-minimize'
      and task_menu_route(s8, 'linux:d1', 'restore')
          == 'task restore linux:d1 route=kwin-restore'
      and task_menu_route(s8, 'linux:d1', 'close')
          == 'task close linux:d1 route=kwin-close')
s8b = parse_state("""win|hwnd:600|notepad|notes|0|600|-|top|0|-|0|1|-
win|hwnd:601|notepad|Save As|1|601|hwnd:600|owned|1|-|0|0|-
established=false
""")
check('task-route-restore-min-modal',
      task_menu_route(s8b, 'hwnd:600', 'restore')
      == 'task restore hwnd:600 route=guest-restore '
         'modal=hwnd:601 restore=[hwnd:600]')
check('task-route-modal-cycle',
      task_menu_route(scyc, 'hwnd:1', 'close')
          == 'refused not-task-window hwnd:1')
tasks_js = open(f'{base}/org.rustytree.tasks/contents/code/seat.js').read()
tasks_qml = open(f'{base}/org.rustytree.tasks/contents/ui/main.qml').read()
check('tasks-js-menu-mirror',
      'function taskMenu(state, recordId)' in tasks_js
      and 'function taskMenuRoute(state, recordId, action)'
          in tasks_js
      and 'refused modal-open modal=' in tasks_js
      and 'refused not-task-window' in tasks_js
      and 'route=guest-minimize' in tasks_js
      and 'route=kwin-' in tasks_js)
check('tasks-qml-right-click-menu',
      'Qt.RightButton' in tasks_qml
      and 'Seat.taskMenu(' in tasks_qml
      and 'Seat.taskMenuRoute(' in tasks_qml
      and 'modelData.enabled' in tasks_qml
      and 'root.menuFor' in tasks_qml)

# Tray right-click context (2026-12-24): main + overflow
# route tray-context, markers incl. start/stale/visible
# refuse; JS+QML mirror exact.
check('tray-context-routes',
      tray_context(s7f, 'tray:net')
      == 'tray-context|tray:net route=guest-tray'
      and tray_overflow_context(s7f, 'tray:hid')
      == 'tray-context|tray:hid route=guest-tray')
check('tray-context-refusals',
      tray_context(s7f, 'tray:start')
      == 'refused marker-tray tray:start'
      and tray_context(s7f, 'tray:identity')
      == 'refused marker-tray tray:identity'
      and tray_context(s7f, 'tray:gone')
      == 'refused stale-tray tray:gone'
      and tray_overflow_context(s7f, 'tray:net')
      == 'refused not-hidden-tray tray:net')
check('tray-js-qml-context-mirror',
      'function trayContext(state, trayId)' in tray_js
      and 'function trayOverflowContext(state, trayId)' in tray_js
      and 'Seat.trayContext(' in tray_qml
      and 'Seat.trayOverflowContext(' in tray_qml
      and 'Qt.RightButton' in tray_qml)
# Tray double-click (2026-12-24): main + overflow
# route tray-dblclick, markers incl. start/stale/
# visible refuse; JS+QML mirror exact.
check('tray-dblclick-routes',
      tray_dblclick(s7f, 'tray:net')
      == 'tray-dblclick|tray:net route=guest-tray'
      and tray_overflow_dblclick(s7f, 'tray:hid')
      == 'tray-dblclick|tray:hid route=guest-tray')
check('tray-dblclick-refusals',
      tray_dblclick(s7f, 'tray:start')
      == 'refused marker-tray tray:start'
      and tray_dblclick(s7f, 'tray:profile')
      == 'refused marker-tray tray:profile'
      and tray_dblclick(s7f, 'tray:gone')
      == 'refused stale-tray tray:gone'
      and tray_overflow_dblclick(s7f, 'tray:net')
      == 'refused not-hidden-tray tray:net')
check('tray-js-qml-dblclick-mirror',
      'function trayDblclick(state, trayId)' in tray_js
      and 'function trayOverflowDblclick(state, trayId)'
          in tray_js
      and 'Seat.trayDblclick(' in tray_qml
      and 'Seat.trayOverflowDblclick(' in tray_qml
      and 'onDoubleClicked' in tray_qml)
# Tray middle-click (2026-12-24): main + overflow
# route tray-middleclick, markers incl. start/stale/
# visible refuse; JS+QML mirror exact.
check('tray-middleclick-routes',
      tray_middleclick(s7f, 'tray:net')
      == 'tray-middleclick|tray:net route=guest-tray'
      and tray_overflow_middleclick(s7f, 'tray:hid')
      == 'tray-middleclick|tray:hid route=guest-tray')
check('tray-middleclick-refusals',
      tray_middleclick(s7f, 'tray:start')
      == 'refused marker-tray tray:start'
      and tray_middleclick(s7f, 'tray:profile')
      == 'refused marker-tray tray:profile'
      and tray_middleclick(s7f, 'tray:gone')
      == 'refused stale-tray tray:gone'
      and tray_overflow_middleclick(s7f, 'tray:net')
      == 'refused not-hidden-tray tray:net')
check('tray-js-qml-middleclick-mirror',
      'function trayMiddleclick(state, trayId)' in tray_js
      and 'function trayOverflowMiddleclick(state, trayId)'
          in tray_js
      and 'Seat.trayMiddleclick(' in tray_qml
      and 'Seat.trayOverflowMiddleclick(' in tray_qml
      and 'Qt.MiddleButton' in tray_qml)
# Tray paint resolution end to end: catalog paintable icon
# paints for win-<group>, identity-only catalog icon and
# unknown group paint '-', non-win ref passes exact.
s7j = parse_state(
    'app|explorer|Explorer|system-file-manager|-|guest|guest|profile|save|1\n'
    'app|simplewall|SimpleWall|win-simplewall|-|guest|guest|profile|save|1\n'
    'tray-add|tray:net|Network|icon:win-explorer\n'
    'tray-add|tray:fw|Firewall|hidden:1|icon:win-simplewall\n'
    'tray-add|tray:unk|Unknown|icon:win-nosuchapp\n'
    'tray-add|tray:vol|Volume|icon:audio-volume-high\n'
    'established=false\n')
check('tray-paint-resolves-catalog',
      tray_buttons(s7j)[0]['icon'] == 'system-file-manager'
      and tray_buttons(s7j)[0]['icon_ref'] == 'win-explorer')
check('tray-paint-identity-only-dash',
      tray_overflow(s7j)[0]['icon'] == '-'
      and tray_overflow(s7j)[0]['icon_ref'] == 'win-simplewall'
      and tray_buttons(s7j)[1]['icon'] == '-'
      and tray_buttons(s7j)[1]['icon_ref'] == 'win-nosuchapp')
check('tray-paint-nonwin-exact',
      tray_buttons(s7j)[2]['icon'] == 'audio-volume-high')
check('paint-js-mirrors',
      all('function paintIcon(state, ref)' in open(
          'lx-services/plasma-shell/%s/contents/code/seat.js' % d).read()
          for d in ('org.rustytree.trayclock',
                    'org.rustytree.tasks',
                    'org.rustytree.start')))
# Start right-click choose-side (2026-12-24): plain
# Open here / Open in guest menu, enabled = catalog
# sides + guest awake, explicit side route, marker/
# stale/bad-action/unavailable/asleep refuse exact;
# JS+QML mirror, no silent side flip in QML.
check('menu-context-both-sides',
      start_menu_context(s6, 'wordpad') == [
          {'action': 'host', 'label': 'Open here',
           'enabled': True},
          {'action': 'guest', 'label': 'Open in guest',
           'enabled': True}])
check('menu-context-guest-only',
      start_menu_context(s6, 'notepad') == [
          {'action': 'host', 'label': 'Open here',
           'enabled': False},
          {'action': 'guest', 'label': 'Open in guest',
           'enabled': True}])
check('menu-context-routes-explicit-side',
      menu_context_route(s6, 'wordpad', 'host')
          == 'launch wordpad side=host'
      and menu_context_route(s6, 'wordpad', 'guest')
          == 'launch wordpad side=guest')
check('menu-context-refusals',
      start_menu_context(s6, 'tray:identity')
          == 'refused marker-app tray:identity'
      and start_menu_context(s6, 'nope')
          == 'refused stale-app nope'
      and menu_context_route(s6, 'wordpad', 'local')
          == 'refused bad-launch-side local'
      and menu_context_route(s6, 'notepad', 'host')
          == 'refused side-unavailable notepad host'
      and menu_click_route(s6, 'tray:start')
          == 'refused marker-app tray:start')
s6a = parse_state(
    'guest|asleep\n'
    'app|wordpad|WordPad|accessories-text-editor|-|host+guest|guest|profile|save|1\n'
    'established=false\n')
check('menu-context-asleep-guest-disabled',
      start_menu_context(s6a, 'wordpad')[1]['enabled']
          is False
      and start_menu_context(s6a, 'wordpad')[0]['enabled']
          is True
      and menu_context_route(s6a, 'wordpad', 'guest')
          == 'refused guest-asleep wordpad '
             'power-on-available')
check('menu-context-js-qml-mirror',
      'function menuContext(state, appId)' in start_js
      and 'function menuContextRoute(state, appId, action)'
          in start_js
      and '"Open here"' in start_js
      and '"Open in guest"' in start_js
      and 'Seat.menuContext(' in start_qml
      and 'Seat.menuContextRoute(' in start_qml
      and 'modelData.enabled' in start_qml
      and 'sides.length > 1' not in start_qml)
print(f'plasma-shell PASS={PASS} FAIL={FAIL}')
sys.exit(1 if FAIL else 0)
