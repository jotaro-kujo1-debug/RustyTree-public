#!/usr/bin/env python3
"""Plasma-shell tests (membrane). Run: python3 test_plasma_shell.py"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from plasma_shell import parse_state, task_buttons, click_route, start_route, start_button, tray_click, tray_buttons, tray_hidden_count, tray_overflow, tray_overflow_click, tray_context, tray_overflow_context, tray_dblclick, tray_overflow_dblclick, tray_middleclick, tray_overflow_middleclick, tray_tooltip, task_tooltip, hidden, dismiss_route, start_menu, start_search, start_search_route, start_search_nav, menu_click_route, start_menu_context, menu_context_route, task_menu, task_menu_route, task_new_instance_route, task_click_kind, clock_route, clock_button, calendar_model, clock_menu, clock_context_route, clock_menu_route, taskbar_menu, taskbar_context_route, taskbar_menu_route, show_desktop_targets, host_settings_argv, paint_px, valid_px, pinned_buttons, pinned_click_route, pin_route, unpin_route, pin_markers_ok, alt_tab, alt_tab_route, start_recent, start_frequent, start_pinned, start_all_programs, task_reorder_route, toast_buttons, toast_click_route, toast_dismiss_route, jump_list, jump_route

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
      'Seat.menuAllPrograms(root.seatState,' in start_qml
      and 'model: root.searchEntries' in start_qml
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
      all(set(t) == {'id', 'title', 'icon', 'icon_ref',
                     'px', 'icon_px', 'tooltip'}
          for t in tray_buttons(s7)))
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
                              'icon': '-', 'icon_ref': '-',
                              'px': '-', 'icon_px': '-',
                              'tooltip': '-'},
                             {'id': 'tray:hid2', 'title': 'Hid2',
                              'icon': '-', 'icon_ref': '-',
                              'px': '-', 'icon_px': '-',
                              'tooltip': '-'}]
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
                             'icon_ref': 'win-explorer',
                             'px': '-', 'icon_px': '-',
                             'tooltip': '-'}]
      and tray_overflow(s7g) == [{'id': 'tray:hid',
                                  'title': 'Hid', 'icon': '-',
                                  'icon_ref': 'win-simplewall',
                                  'px': '-', 'icon_px': '-',
                                  'tooltip': '-'}]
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

# Tray tooltip (2026-12-24): trailing tooltip:<text|->
# after icon, real szTip hover text in main+overflow
# models, absent re-add keeps, tooltip:- clears, old
# records '-', bad/marker/misplaced refuse whole,
# marker/stale tooltip lookup refuses exact.
s7t = parse_state(
    'tray-add|tray:net|Network|icon:win-explorer'
    '|tooltip:Network connected\n'
    'tray-add|tray:hid|Hid|hidden:1|tooltip:Hid tip 40%\n'
    'tray-add|tray:old|Old\n'
    'tray-add|tray:start|Start\n'
    'established=false\n')
check('tray-tooltip-main-overflow-model',
      tray_buttons(s7t)[0]['tooltip']
          == 'Network connected'
      and tray_overflow(s7t)[0]['tooltip'] == 'Hid tip 40%'
      and tray_buttons(s7t)[1]['tooltip'] == '-'
      and tray_tooltip(s7t, 'tray:net')
          == 'Network connected'
      and tray_tooltip(s7t, 'tray:old') == '-')
s7u = parse_state(
    'tray-add|tray:net|Network|tooltip:Net tip\n'
    'tray-add|tray:net|Network 2\n'
    'established=false\n')
s7v = parse_state(
    'tray-add|tray:net|Network|tooltip:Net tip\n'
    'tray-add|tray:net|Network|tooltip:-\n'
    'established=false\n')
check('tray-tooltip-keep-and-clear',
      tray_buttons(s7u)[0]['tooltip'] == 'Net tip'
      and tray_buttons(s7v)[0]['tooltip'] == '-')
check('tray-tooltip-marker-stale-refused',
      tray_tooltip(s7t, 'tray:start')
          == 'refused marker-tray tray:start'
      and tray_tooltip(s7t, 'tray:identity')
          == 'refused marker-tray tray:identity'
      and tray_tooltip(s7t, 'tray:gone')
          == 'refused stale-tray tray:gone')
_bad_tooltip = 0
for _bad in ('tray-add|tray:bad|Bad|tooltip:\n',
             'tray-add|tray:bad|Bad|tooltip: x\n',
             'tray-add|tray:start|Start|tooltip:Start\n',
             'tray-add|tray:bad|Bad|tooltip:X|hidden:1\n',
             'tray-add|tray:bad|Bad|tooltip:' + 'x' * 129
                 + '\n'):
    try:
        parse_state(_bad)
    except ValueError as e:
        _bad_tooltip += 'bad-tray-tooltip' in str(e)
check('tray-tooltip-malformed-refused', _bad_tooltip == 5)
check('tray-js-tooltip-mirror',
      'tooltip:' in tray_js
      and 'function trayTooltip(state, trayId)' in tray_js
      and 'found.tooltip' in tray_js
      and 'tooltip: t.tooltip' in tray_js)
check('tray-qml-tooltip-hover',
      'ToolTip.text: modelData.tooltip' in tray_qml
      and 'ToolTip.visible: hovered' in tray_qml
      and 'trayMouse.containsMouse' in tray_qml
      and 'modelData.tooltip !== "-"' in tray_qml)

# Tray px pixels (2026-12-24): trailing
# px:<-|16:<2048 lower hex>> after icon, real guest
# 16x16 BGRA in main+overflow models as PNG data
# URI ahead of catalog icon-ref, absent re-add
# keeps, px:- clears, old records '-', bad/marker/
# misplaced refuse whole, malformed never paints.
_px = '16:' + '00112233' * 256
s7p = parse_state(
    'tray-add|tray:net|Network|icon:win-explorer'
    '|px:' + _px + '|tooltip:Network connected\n'
    'tray-add|tray:hid|Hid|hidden:1|px:' + _px + '\n'
    'tray-add|tray:old|Old\n'
    'tray-add|tray:start|Start\n'
    'established=false\n')
check('tray-px-main-overflow-model',
      tray_buttons(s7p)[0]['px'] == _px
      and tray_buttons(s7p)[0]['icon_px']
          == paint_px(_px)
      and tray_buttons(s7p)[0]['icon_px'].startswith(
          'data:image/png;base64,iVBORw0KGgo')
      and tray_overflow(s7p)[0]['icon_px']
          == paint_px(_px)
      and tray_buttons(s7p)[1]['px'] == '-'
      and tray_buttons(s7p)[1]['icon_px'] == '-'
      and tray_click(s7p, 'tray:net')
          == 'tray-click|tray:net route=guest-focus')
import base64 as _b64, struct as _struct, zlib as _zlib
_png = _b64.b64decode(paint_px(_px).split(',', 1)[1])
_idat = _png[41:41 + 1051]
check('tray-px-png-bgra-to-rgba-exact',
      _png[:8] == b'\x89PNG\r\n\x1a\n'
      and _struct.unpack('>II', _png[16:24]) == (16, 16)
      and _zlib.decompress(_idat)[:9]
          == bytes((0, 0x22, 0x11, 0x00, 0x33,
                    0x22, 0x11, 0x00, 0x33))
      and len(_zlib.decompress(_idat)) == 1040)
s7q = parse_state(
    'tray-add|tray:net|Network|px:' + _px + '\n'
    'tray-add|tray:net|Network 2\n'
    'established=false\n')
s7r = parse_state(
    'tray-add|tray:net|Network|px:' + _px + '\n'
    'tray-add|tray:net|Network|px:-\n'
    'established=false\n')
check('tray-px-keep-and-clear',
      tray_buttons(s7q)[0]['px'] == _px
      and tray_buttons(s7r)[0]['px'] == '-'
      and tray_buttons(s7r)[0]['icon_px'] == '-')
_bad_px = 0
for _bad in ('tray-add|tray:bad|Bad|px:\n',
             'tray-add|tray:bad|Bad|px:16:' + 'ab' * 100
                 + '\n',
             'tray-add|tray:bad|Bad|px:16:' + 'AB' * 1024
                 + '\n',
             'tray-add|tray:bad|Bad|px:32:' + 'ab' * 1024
                 + '\n',
             'tray-add|tray:start|Start|px:' + _px + '\n',
             'tray-add|tray:bad|Bad|px:' + _px
                 + '|hidden:1\n',
             'tray-add|tray:bad|Bad|px:16:' + 'ab' * 1025
                 + '\n'):
    try:
        parse_state(_bad)
    except ValueError as e:
        _bad_px += 'bad-tray-px' in str(e)
check('tray-px-malformed-refused', _bad_px == 7)
check('tray-px-paint-fail-closed',
      paint_px('-') == '-' and paint_px(None) == '-'
      and paint_px('16:zz') == '-'
      and valid_px(_px) and not valid_px('-'))
check('tray-js-px-mirror',
      'function trayPxDataUri(px)' in tray_js
      and 'found.px' in tray_js
      and 'icon_px: trayPxDataUri' in tray_js)
check('tray-qml-px-paints-ahead-of-icon',
      'modelData.icon_px' in tray_qml
      and 'icon.source: modelData.icon_px' in tray_qml)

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
win|hwnd:504|wordpad|max|0|504|-|top|0|-|0|0|-|max:1
established=false
""")
check('task-menu-guest-visible',
      task_menu(s8, 'hwnd:503') == [
          {'action': 'restore', 'label': 'Restore',
           'enabled': True},
          {'action': 'minimize', 'label': 'Minimize',
           'enabled': False},
          {'action': 'maximize', 'label': 'Maximize',
           'enabled': False},
          {'action': 'pin', 'label': 'Pin to taskbar',
           'enabled': False},
          {'action': 'close', 'label': 'Close',
           'enabled': True}])
check('task-menu-modal-close-disabled',
      [e['enabled'] for e in task_menu(s8, 'hwnd:500')]
      == [False, True, True, False, False])
check('task-menu-linux-no-invented-min',
      [e['enabled'] for e in task_menu(s8, 'linux:d1')]
      == [True, True, True, False, True])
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
          == 'refused not-restorable hwnd:500'
      and task_menu_route(s8, 'hwnd:503', 'minimize')
          == 'refused already-minimized hwnd:503'
      and task_menu_route(s8, 'hwnd:501', 'close')
          == 'refused not-task-window hwnd:501'
      and task_menu_route(s8, 'hwnd:999', 'close')
          == 'refused stale-window hwnd:999'
      and task_menu_route(s8, 'hwnd:503', 'maximize')
          == 'refused already-minimized hwnd:503'
      and task_menu_route(s8, 'hwnd:504', 'maximize')
          == 'refused already-maximized hwnd:504'
      and task_menu_route(s8, 'hwnd:500', 'move')
          == 'refused bad-task-action move')
check('task-restore-maximized-menu-route',
      [e['enabled'] for e in task_menu(s8, 'hwnd:504')]
          == [True, True, False, False, True]
      and task_menu_route(s8, 'hwnd:504', 'restore')
          == 'task restore hwnd:504 route=guest-restore'
      and task_menu_route(s8, 'hwnd:501', 'restore')
          == 'refused not-task-window hwnd:501'
      and task_menu_route(s8, 'hwnd:999', 'restore')
          == 'refused stale-window hwnd:999')
check('task-maximize-menu-route',
      [e['enabled'] for e in task_menu(s8, 'hwnd:504')]
          == [True, True, False, False, True]
      and task_menu_route(s8, 'hwnd:500', 'maximize')
          == 'task maximize hwnd:500 '
             'route=guest-maximize modal=hwnd:501'
      and task_menu_route(s8, 'linux:d1', 'maximize')
          == 'task maximize linux:d1 route=kwin-maximize')
_maxbad = 0
for _rec in ('win|hwnd:1|a|t|0|1|-|top|0|-|0|0|-|max:2',
             'win|hwnd:1|a|t|0|1|hwnd:2|owned|0|-|0|0|-|max:1',
             'win|hwnd:1|a|t|0|1|-|top|0|-|0|0|-|max:1|x'):
    try:
        parse_state(_rec + '\nestablished=false\n')
    except ValueError:
        _maxbad += 1
check('task-maximized-parse-refusals', _maxbad == 3)
check('task-route-linux-kwin',
      task_menu_route(s8, 'linux:d1', 'minimize')
          == 'task minimize linux:d1 route=kwin-minimize'
      and task_menu_route(s8, 'linux:d1', 'restore')
          == 'task restore linux:d1 route=kwin-restore'
      and task_menu_route(s8, 'linux:d1', 'close')
          == 'task close linux:d1 route=kwin-close')
# Pin/Unpin from the task button (2026-12-24): group is
# the app id, guest pin row is truth, enabled iff the
# existing pin/unpin route succeeds; linux window of a
# dual-side app pins the guest row, never kwin.
s8p = parse_state('''guest|awake
tray-add|tray:identity|sid=S-1-5-21-100-200-300-1001 session=1
tray-add|tray:profile|C:\\Users\\mikal
app|notepad|Notepad|notepad|-|host+guest|guest|profile:mikal|save:notepad|1
app|steam|Steam|steam|-|guest|guest|profile:mikal|save:steam|1
pin-add|steam|0
win|hwnd:500|notepad|notes|1|500|-|top|0|-|0|0|-
win|hwnd:510|steam|Steam|0|510|-|top|0|-|0|0|-
win|linux:d1|notepad|notes|0|none
win|linux:d2|dolphin|Home|0|none
established=false
''')
check('task-menu-pin-unpin-entries',
      task_menu(s8p, 'hwnd:500')[3]
          == {'action': 'pin', 'label': 'Pin to taskbar',
              'enabled': True}
      and task_menu(s8p, 'hwnd:510')[3]
          == {'action': 'unpin',
              'label': 'Unpin from taskbar',
              'enabled': True}
      and task_menu(s8p, 'linux:d2')[3]['enabled'] is False)
check('task-pin-unpin-routes',
      task_menu_route(s8p, 'hwnd:500', 'pin')
          == 'task pin hwnd:500 route=guest-pin app=notepad'
      and task_menu_route(s8p, 'hwnd:510', 'unpin')
          == 'task unpin hwnd:510 route=guest-unpin app=steam'
      and task_menu_route(s8p, 'linux:d1', 'pin')
          == 'task pin linux:d1 route=guest-pin app=notepad')
check('task-pin-unpin-refusals',
      task_menu_route(s8p, 'hwnd:510', 'pin')
          == 'refused already-pinned steam'
      and task_menu_route(s8p, 'hwnd:500', 'unpin')
          == 'refused not-pinned notepad'
      and task_menu_route(s8p, 'linux:d2', 'pin')
          == 'refused stale-app dolphin'
      and task_menu_route(s8, 'hwnd:500', 'pin')
          == 'refused missing-identity-marker'
      and task_menu_route(s8p, 'hwnd:999', 'pin')
          == 'refused stale-window hwnd:999')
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
      and 'route=kwin-' in tasks_js
      and 'Pin to taskbar' in tasks_js
      and 'route=guest-' in tasks_js)
check('tasks-qml-right-click-menu',
      'Qt.RightButton' in tasks_qml
      and 'Seat.taskMenu(' in tasks_qml
      and 'Seat.taskMenuRoute(' in tasks_qml
      and 'modelData.enabled' in tasks_qml
      and 'root.menuFor' in tasks_qml)

# Task-button middle-click / Shift-click new instance
# (2026-12-24): app id = win group exact, guest rides
# kind-11 launch, linux rides svc89 host; modal child
# and minimized truth do not block; stale/owned/popup/
# bad group refuse whole. JS+QML mirror exact.
check('task-new-instance-routes',
      task_new_instance_route(s8, 'hwnd:500')
          == 'task-new-instance hwnd:500 '
             'route=guest-launch app=notepad'
      and task_new_instance_route(s8, 'hwnd:503')
          == 'task-new-instance hwnd:503 '
             'route=guest-launch app=wordpad'
      and task_new_instance_route(s8, 'linux:d1')
          == 'task-new-instance linux:d1 '
             'route=host-launch app=dolphin')
check('task-new-instance-refusals',
      task_new_instance_route(s8, 'hwnd:999')
          == 'refused stale-window hwnd:999'
      and task_new_instance_route(s8, 'hwnd:501')
          == 'refused not-task-window hwnd:501'
      and task_new_instance_route(s8, 'hwnd:502')
          == 'refused not-task-window hwnd:502'
      and task_new_instance_route(
              parse_state('win|hwnd:700|Bad Group|t|0|700\n'
                          'established=false\n'),
              'hwnd:700')
          == 'refused bad-app-group Bad Group')
check('tasks-js-new-instance-mirror',
      'function taskNewInstanceRoute(state, recordId)'
          in tasks_js
      and 'refused bad-app-group' in tasks_js
      and 'route=" + side + "-launch app="' in tasks_js)
check('tasks-qml-middle-shift-new-instance',
      'Qt.MiddleButton' in tasks_qml
      and 'Qt.ShiftModifier' in tasks_qml
      and 'Seat.taskNewInstanceRoute(' in tasks_qml)

# Taskbar click-kind classification (2026-12-24 later
# beat): middle / Shift+left = new-instance on task
# AND pinned buttons (pinned middle-click was dead --
# MouseArea accepted left/right only), Shift+right =
# classic window menu never new-instance (inline QML
# condition routed it to new-instance), plain left =
# click, unknown/non-bool refuses whole. JS+QML mirror.
check('task-click-kind-matrix',
      task_click_kind('middle', False) == 'new-instance'
      and task_click_kind('middle', True) == 'new-instance'
      and task_click_kind('left', True) == 'new-instance'
      and task_click_kind('left', False) == 'click'
      and task_click_kind('right', False) == 'menu'
      and task_click_kind('right', True) == 'menu')
check('task-click-kind-refusals',
      task_click_kind('back', False)
          == 'refused bad-click-kind back'
      and task_click_kind('left', 1)
          == 'refused bad-click-kind left'
      and task_click_kind(None, False)
          == 'refused bad-click-kind None')
check('tasks-js-qml-click-kind-mirror',
      'function taskClickKind(button, shift)' in tasks_js
      and 'refused bad-click-kind' in tasks_js
      and tasks_qml.count('Seat.taskClickKind(') == 2
      and tasks_qml.count('Qt.MiddleButton') >= 4)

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
           'enabled': True},
          {'action': 'pin', 'label': 'Pin to taskbar',
           'enabled': False}])
check('menu-context-guest-only',
      start_menu_context(s6, 'notepad') == [
          {'action': 'host', 'label': 'Open here',
           'enabled': False},
          {'action': 'guest', 'label': 'Open in guest',
           'enabled': True},
          {'action': 'pin', 'label': 'Pin to taskbar',
           'enabled': False}])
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

# Window attention/flashing (2026-12-24): field 15
# flash:0|1 after max, guest truth in task button
# model, old records not flashing, focused/owned/
# malformed flash refuses whole bad-win-flashing,
# tasks seat.js + QML blink mirror.
sf = parse_state(
    'win|hwnd:600|chat|ping|0|600|-|top|0|-|0|0|-|max:0|flash:1\n'
    'win|hwnd:601|wordpad|max|0|601|-|top|0|-|0|0|-|max:1|flash:1\n'
    'win|hwnd:602|notepad|notes|1|602\n'
    'established=false\n')
check('task-flashing-model',
      [b['flashing'] for b in task_buttons(sf)]
          == [True, True, False]
      and [b['pressed'] for b in task_buttons(sf)]
          == [False, False, True])
_bad_flash = 0
for _bad in (
        'win|hwnd:603|a|t|1|603|-|top|0|-|0|0|-|max:0|flash:1\n',
        'win|hwnd:603|a|t|0|603|hwnd:600|owned|0|-|0|0|-|max:0|flash:1\n',
        'win|hwnd:603|a|t|0|603|-|top|0|-|0|0|-|max:0|flash:2\n',
        'win|hwnd:603|a|t|0|603|-|top|0|-|0|0|-|flash:1\n'):
    try:
        parse_state(_bad)
    except ValueError as e:
        _bad_flash += ('bad-win-flashing' in str(e)
                       or 'bad-win-maximized' in str(e))
check('task-flashing-malformed-refused', _bad_flash == 4)
check('task-flashing-js-qml-mirror',
      'flashing: p.length >= 15' in tasks_js
      and 'flashing: !!w.flashing' in tasks_js
      and 'modelData.flashing' in tasks_qml
      and 'flashOrange' in tasks_qml)
# Guest fullscreen truth (2026-12-25 weave): state
# field 16 |fs:0|1 after flash, task button carries
# fullscreen + pressed follows focus exact,
# owned/minimized/malformed fs refuses whole
# bad-win-fullscreen, tasks seat.js mirror.
sfs = parse_state(
    'win|hwnd:620|game|Game|1|620|-|top|0|0,0,1920,1080'
    '|0|0|-|max:0|flash:0|fs:1\n'
    'win|hwnd:621|notepad|notes|0|621\n'
    'established=false\n')
check('task-fullscreen-model',
      [(b['id'], b['fullscreen'], b['pressed'])
       for b in task_buttons(sfs)]
          == [('hwnd:620', True, True),
              ('hwnd:621', False, False)])
_bad_fs = 0
for _bad in (
    'win|hwnd:622|g|T|0|622|hwnd:620|owned|0|-|0|0|-|max:0|flash:0|fs:1\n',
    'win|hwnd:622|g|T|0|622|-|top|0|-|0|1|-|max:0|flash:0|fs:1\n',
    'win|hwnd:622|g|T|0|622|-|top|0|-|0|0|-|max:0|flash:0|fs:2\n'):
    try:
        parse_state(_bad)
    except ValueError as e:
        _bad_fs += 'bad-win-fullscreen' in str(e)
check('task-fullscreen-malformed-refused', _bad_fs == 3)
check('task-fullscreen-js-mirror',
      'fullscreen: p.length === 16' in tasks_js
      and 'fullscreen: !!w.fullscreen' in tasks_js)
# Task-button tooltip (2026-12-24): trailing
# tooltip:<text|-> after any win form, real full-title
# hover truth in task button model, tooltip:-/absent
# old record = '-' none, marker/stale/non-top lookup
# refuses, malformed/misplaced/non-top refuses whole
# bad-win-tooltip, tasks seat.js + QML ToolTip mirror.
stt = parse_state(
    'win|hwnd:610|notepad|agent notes - Notepad|0|610'
    '|tooltip:agent notes - Notepad\n'
    'win|linux:d9|dolphin|Home|0|none|tooltip:Home - Dolphin\n'
    'win|hwnd:611|chat|ping|0|611|-|top|0|-|0|0|-|max:0'
    '|flash:1|tooltip:ping\n'
    'win|hwnd:612|wordpad|doc|0|612|tooltip:-\n'
    'win|hwnd:613|wordpad|old|0|613\n'
    'win|hwnd:614|notepad|Save As|0|614|hwnd:610|owned'
    '|tooltip:-\n'
    'established=false\n')
check('task-tooltip-model',
      [b['tooltip'] for b in task_buttons(stt)]
          == ['agent notes - Notepad', 'Home - Dolphin',
              'ping', '-', '-']
      and task_tooltip(stt, 'hwnd:610')
          == 'agent notes - Notepad'
      and task_tooltip(stt, 'hwnd:612') == '-'
      and task_tooltip(stt, 'hwnd:613') == '-')
check('task-tooltip-marker-stale-nontop-refused',
      task_tooltip(stt, 'tray:start')
          == 'refused marker-tray tray:start'
      and task_tooltip(stt, 'hwnd:999')
          == 'refused stale-window hwnd:999'
      and task_tooltip(stt, 'hwnd:614')
          == 'refused not-task-window hwnd:614')
_bad_wtt = 0
for _bad in (
        'win|hwnd:615|a|t|0|615|tooltip:\n',
        'win|hwnd:615|a|t|0|615|tooltip: x\n',
        'win|hwnd:615|a|t|0|615|tooltip:X|hidden:1\n',
        'win|hwnd:615|a|t|0|615|hwnd:610|owned|tooltip:X\n',
        'win|hwnd:615|a|t|0|615|tooltip:' + 'x' * 129 + '\n'):
    try:
        parse_state(_bad)
    except ValueError as e:
        _bad_wtt += ('bad-win-tooltip' in str(e)
                     or 'bad-win' in str(e))
check('task-tooltip-malformed-refused', _bad_wtt == 5)
check('task-tooltip-js-qml-mirror',
      'tooltip: wtt' in tasks_js
      and 'tooltip: w.tooltip || "-"' in tasks_js
      and 'function taskTooltip(state, recordId)' in tasks_js
      and 'modelData.tooltip' in tasks_qml
      and 'ToolTip.visible: hoverArea.containsMouse'
          in tasks_qml)
# Clock/calendar click (2026-12-24): host calendar
# flyout toggle record exact awake/asleep, pressed
# model, Sunday-first 42-cell grid (Dec 2026 starts
# Tue: Nov 29/30 dimmed, today Dec 24 exact, Jan
# tail dimmed), leap Feb, bad dates refuse whole,
# trayclock seat.js/QML mirror.
check('clock-route-open-close',
      clock_route(s, True)
          == 'clock-click route=host-calendar open=1'
      and clock_route(s2, False)
          == 'clock-click route=host-calendar open=0'
      and clock_route(s2, True)
          == 'clock-click route=host-calendar open=1')
check('clock-button-model',
      clock_button(s, True) == {
          'label': 'clock', 'pressed': True,
          'guest_awake': True,
          'route': 'clock-click route=host-calendar open=1'}
      and clock_button(s2)['pressed'] is False
      and clock_button(s2)['guest_awake'] is False)
_cal = calendar_model(2026, 12, (2026, 12, 24))
check('calendar-dec-2026-grid',
      _cal['month_name'] == 'December'
      and _cal['weekdays']
          == ['Su', 'Mo', 'Tu', 'We', 'Th', 'Fr', 'Sa']
      and len(_cal['cells']) == 42
      and [(c['day'], c['in_month'])
           for c in _cal['cells'][:4]]
          == [(29, False), (30, False),
              (1, True), (2, True)]
      and [i for i, c in enumerate(_cal['cells'])
           if c['today']] == [25]
      and _cal['cells'][25]['day'] == 24
      and [(c['day'], c['in_month'])
           for c in _cal['cells'][-3:]]
          == [(7, False), (8, False), (9, False)])
_cal2 = calendar_model(2024, 2)
check('calendar-leap-feb-no-today',
      sum(1 for c in _cal2['cells'] if c['in_month'])
          == 29
      and not any(c['today'] for c in _cal2['cells']))
check('calendar-bad-dates-refused',
      all(calendar_model(*a)
          == 'refused bad-calendar-date'
          for a in [(2026, 13), (2026, 0), (1899, 1),
                    (2101, 1), (True, 1), ('2026', 1),
                    (2026, 2, (2026, 2, 30)),
                    (2026, 2, (2026, 2)),
                    (2026, 2, 'today')]))
check('clock-js-qml-mirror',
      'function clockClick(state, expanded)' in tray_js
      and 'function calendarModel(year, month,' in tray_js
      and 'Seat.clockClick(' in tray_qml
      and 'Seat.calendarModel(' in tray_qml
      and 'root.calendarOpen' in tray_qml
      and 'root.shiftMonth(-1)' in tray_qml
      and 'root.shiftMonth(1)' in tray_qml
      and 'modelData.today' in tray_qml
      and 'root.dateText' in tray_qml)
# Clock right-click (2026-12-24): classic taskbar
# context menu host truth, entries enabled awake/
# asleep, context toggle + entry routes exact,
# marker/bad action refuse whole, seat.js/QML mirror.
check('clock-menu-model',
      clock_menu(s) == [
          {'action': 'adjust-date-time',
           'label': 'Adjust date/time...',
           'enabled': True},
          {'action': 'taskbar-settings',
           'label': 'Taskbar settings',
           'enabled': True}]
      and clock_menu(s2) == clock_menu(s))
check('clock-context-route',
      clock_context_route(s, True)
          == 'clock-context route=host-taskbar-menu open=1'
      and clock_context_route(s2, False)
          == 'clock-context route=host-taskbar-menu open=0')
check('clock-menu-routes',
      clock_menu_route(s, 'adjust-date-time')
          == 'clock-menu adjust-date-time route=host-datetime'
      and clock_menu_route(s2, 'taskbar-settings')
          == 'clock-menu taskbar-settings route=host-taskbar-settings')
check('clock-menu-refusals',
      clock_menu_route(s, 'tray:start')
          == 'refused marker-clock tray:start'
      and clock_menu_route(s, 'tray:identity')
          == 'refused marker-clock tray:identity'
      and clock_menu_route(s, 'lock-taskbar')
          == 'refused bad-clock-action lock-taskbar'
      and clock_menu_route(s, '')
          == 'refused bad-clock-action ')
check('host-settings-argv-datetime',
      host_settings_argv('host-datetime')
          == ['systemsettings', 'kcm_clock'])
check('host-settings-argv-refusals',
      host_settings_argv('host-taskbar-settings')
          == 'surface plasmoid-configure '
             'org.rustytree.tasks'
      and host_settings_argv('tray:start')
          == 'refused bad-host-settings-token tray:start'
      and host_settings_argv('host-calendar')
          == 'refused bad-host-settings-token '
             'host-calendar'
      and host_settings_argv('')
          == 'refused bad-host-settings-token ')
check('clock-menu-js-qml-mirror',
      'function clockMenu(state)' in tray_js
      and 'function clockContext(state, expanded)' in tray_js
      and 'function clockMenuRoute(state, action)' in tray_js
      and 'Seat.clockMenu(' in tray_qml
      and 'Seat.clockContext(' in tray_qml
      and 'Seat.clockMenuRoute(' in tray_qml
      and 'root.clockMenuOpen' in tray_qml
      and 'Qt.RightButton' in tray_qml)
# Taskbar empty-area right-click (2026-12-24):
# backed entries only (Show the desktop targets
# exact, guest minimized excluded; Taskbar settings
# host), no Cascade/Tile/Task Manager items, those
# actions + marker refuse whole, empty state
# disables/refuses show-desktop, JS/QML mirror.
sbar0 = parse_state('guest|asleep\nestablished=false\n')
check('taskbar-menu-model',
      taskbar_menu(parse_state(STATE)) == [
          {'action': 'show-desktop',
           'label': 'Show the desktop',
           'enabled': True},
          {'action': 'taskbar-settings',
           'label': 'Taskbar settings',
           'enabled': True}]
      and taskbar_menu(sbar0)[0]['enabled'] is False
      and taskbar_menu(sbar0)[1]['enabled'] is True)
sbar = parse_state(
    'win|linux:a|dolphin|Home|0|none\n'
    'win|hwnd:400|notepad|notes|1|400\n'
    'win|hwnd:401|notepad|min|0|401|-|top|0|-|0|1\n'
    'win|hwnd:402|notepad|dlg|0|402|hwnd:400|owned|1|-\n'
    'guest|awake\nestablished=false\n')
check('taskbar-show-desktop-targets',
      show_desktop_targets(sbar)
          == ['linux:a', 'hwnd:400']
      and taskbar_menu_route(sbar, 'show-desktop')
          == 'taskbar-menu show-desktop '
             'route=seat-show-desktop '
             'targets=[linux:a,hwnd:400]')
check('taskbar-context-route',
      taskbar_context_route(s, True)
          == 'taskbar-context route=host-taskbar-menu open=1'
      and taskbar_context_route(s2, False)
          == 'taskbar-context route=host-taskbar-menu open=0')
check('taskbar-menu-routes-refusals',
      taskbar_menu_route(s, 'taskbar-settings')
          == 'taskbar-menu taskbar-settings '
             'route=host-taskbar-settings'
      and taskbar_menu_route(sbar0, 'show-desktop')
          == 'refused no-windows-to-minimize'
      and taskbar_menu_route(s, 'tray:start')
          == 'refused marker-taskbar tray:start'
      and all(taskbar_menu_route(s, a)
              == 'refused bad-taskbar-action ' + a
              for a in ('cascade-windows',
                        'tile-windows',
                        'task-manager', '')))
check('taskbar-menu-js-qml-mirror',
      'function taskbarMenu(state)' in tasks_js
      and 'function taskbarContext(state, expanded)'
          in tasks_js
      and 'function taskbarMenuRoute(state, action)'
          in tasks_js
      and 'Seat.taskbarMenu(' in tasks_qml
      and 'Seat.taskbarContext(' in tasks_qml
      and 'Seat.taskbarMenuRoute(' in tasks_qml
      and 'root.barMenuOpen' in tasks_qml
      and 'Layout.fillWidth: true' in tasks_qml)
# Start search (2026-12-24): filters the same svc88
# start=1 catalog start_menu paints; ranking exact /
# prefix / word-prefix / substring, every token must
# match, non-Start never surfaces, bad query refuses
# whole, Enter launches top match only.
ssearch = parse_state("""guest|awake
app|keynote|Keynote|keynote|-|host|host|profile|save|1
app|notepad|Notepad|win-notepad|-|guest|guest|profile|save|1
app|take-notes|Take Notes|notes|-|host+guest|host|profile|save|1
app|wordpad|WordPad|accessories-text-editor|-|host+guest|guest|profile|save|1
app|note-hidden|Note Hidden|tool|-|host|host|profile|save|0
win|hwnd:300|notepad|notes|1|300|-|top|0|-|0|0|-
established=false
""")
check('search-empty-is-menu',
      [e['id'] for e in start_search(ssearch, '')]
      == [e['id'] for e in start_menu(ssearch)]
      and [e['id'] for e in start_search(ssearch, '  ')]
      == [e['id'] for e in start_menu(ssearch)])
check('search-ranking',
      [e['id'] for e in start_search(ssearch, 'note')]
      == ['notepad', 'take-notes', 'keynote'])
check('search-exact-first',
      [e['id'] for e in start_search(ssearch, 'NOTEPAD')]
      == ['notepad'])
check('search-multi-token',
      [e['id'] for e in start_search(ssearch, 'take note')]
      == ['take-notes']
      and [e['id'] for e in start_search(ssearch, 'word pad')]
      == ['wordpad'])
check('search-nonstart-never',
      start_search(ssearch, 'hidden') == []
      and all(e['id'] != 'note-hidden'
              for e in start_search(ssearch, 'note')))
check('search-no-match-empty',
      start_search(ssearch, 'zzz') == [])
check('search-running-pressed-carried',
      start_search(ssearch, 'note')[0]['running'] is True
      and start_search(ssearch, 'note')[0]['pressed'] is True)
check('search-bad-query-refused',
      all(start_search(ssearch, q)
          == 'refused bad-search-query'
          for q in ('a|b', 'a\tb', 'x' * 65, None, 7)))
check('search-route-top-match',
      start_search_route(ssearch, 'note') == 'launch notepad'
      and start_search_route(ssearch, 'word')
      == 'launch wordpad')
check('search-route-refusals',
      start_search_route(ssearch, '')
      == 'refused no-search-match'
      and start_search_route(ssearch, 'zzz')
      == 'refused no-search-match'
      and start_search_route(ssearch, 'a|b')
      == 'refused bad-search-query')
# Start search keyboard nav (2026-12-24): Up/Down
# wrap over the same hits, Enter launches selected,
# stale index recovers in nav but refuses in route.
check('search-nav-wrap',
      start_search_nav(ssearch, 'note', 0, 1) == 1
      and start_search_nav(ssearch, 'note', 2, 1) == 0
      and start_search_nav(ssearch, 'note', 0, -1) == 2
      and start_search_nav(ssearch, 'note', 1, -1) == 0)
check('search-nav-stale-recovers',
      start_search_nav(ssearch, 'note', 9, 1) == 0
      and start_search_nav(ssearch, 'note', -3, -1) == 2)
check('search-nav-refusals',
      start_search_nav(ssearch, '', 0, 1)
      == 'refused no-search-match'
      and start_search_nav(ssearch, 'zzz', 0, 1)
      == 'refused no-search-match'
      and start_search_nav(ssearch, 'a|b', 0, 1)
      == 'refused bad-search-query'
      and all(start_search_nav(ssearch, 'note', i, d)
              == 'refused bad-search-nav'
              for i, d in ((0, 0), (0, 2), (True, 1),
                           (0, True), ('1', 1), (1.5, 1))))
check('search-route-selected',
      start_search_route(ssearch, 'note', 1)
      == 'launch take-notes'
      and start_search_route(ssearch, 'note', 2)
      == 'launch keynote'
      and start_search_route(ssearch, 'note', 0)
      == start_search_route(ssearch, 'note'))
check('search-route-bad-index',
      all(start_search_route(ssearch, 'note', i)
          == 'refused bad-search-index'
          for i in (3, -1, True, '1', 1.5, None)))
check('search-js-qml-mirror',
      'function menuSearch(state, query)' in start_js
      and 'function menuSearchRoute(state, query, index)'
          in start_js
      and 'function menuSearchNav(state, query, index, delta)'
          in start_js
      and 'refused bad-search-nav' in start_js
      and 'refused bad-search-index' in start_js
      and 'Keys.onDownPressed' in start_qml
      and 'Keys.onUpPressed' in start_qml
      and 'Seat.menuSearchNav(' in start_qml
      and 'root.searchIndex' in start_qml
      and 'index === root.searchIndex' in start_qml
      and 'refused bad-search-query' in start_js
      and 'refused no-search-match' in start_js
      and 'PlasmaComponents.TextField' in start_qml
      and 'placeholderText: "Search programs"' in start_qml
      and 'Seat.menuSearchRoute(' in start_qml
      and 'root.searchQuery = ""' in start_qml
      and '"No matches"' in start_qml)
# Tasks applet config surface (2026-12-24): the real
# host surface behind host-taskbar-settings. Schema
# entries/defaults, config tab source, cfg_ aliases
# on a SimpleKCM page, main.qml consumes both values
# with pre-config defaults and opens the dialog via
# the internal configure action on the menu click.
_tasks = f'{base}/org.rustytree.tasks/contents'
_cfg_xml = open(f'{_tasks}/config/main.xml').read()
_cfg_qml = open(f'{_tasks}/config/config.qml').read()
_cfg_page = open(f'{_tasks}/ui/configGeneral.qml').read()
check('taskbar-config-schema',
      '<entry name="showLabels" type="Bool">' in _cfg_xml
      and '<entry name="buttonWidth" type="Int">'
          in _cfg_xml
      and '<default>true</default>' in _cfg_xml
      and '<default>160</default>' in _cfg_xml)
check('taskbar-config-tab-page',
      'ConfigModel' in _cfg_qml
      and 'source: "configGeneral.qml"' in _cfg_qml
      and 'KCM.SimpleKCM' in _cfg_page
      and 'property alias cfg_showLabels: '
          'showLabels.checked' in _cfg_page
      and 'property alias cfg_buttonWidth: '
          'buttonWidth.value' in _cfg_page
      and 'from: 48' in _cfg_page
      and 'to: 320' in _cfg_page)
check('taskbar-config-consumed-opened',
      'Plasmoid.configuration.showLabels' in tasks_qml
      and 'Plasmoid.configuration.buttonWidth'
          in tasks_qml
      and 'root.showLabels' in tasks_qml
      and 'root.buttonWidth' in tasks_qml
      and 'Plasmoid.internalAction("configure")'
          in tasks_qml
      and 'root.openTaskbarSettings()' in tasks_qml
      and host_settings_argv('host-taskbar-settings')
          == 'surface plasmoid-configure '
             'org.rustytree.tasks')

# Pinned / quick-launch truth (2026-12-24): guest pin
# records + SID/session/profile markers paint the host
# row joined to svc88 catalog in guest order, click =
# launch record, pin/unpin intent records, markers
# absent/bad paint+route nothing, unknown-catalog pin
# paints nothing, dup/stale/bad-order refuse whole.
PIN_STATE = (
    'guest|awake\n'
    'tray-add|tray:identity|sid=S-1-5-21-1-2-3-1000 session=1\n'
    'tray-add|tray:profile|C:\\Users\\mikal\n'
    'tray-add|tray:start|Start\n'
    'win|hwnd:100|notepad|notes|1|100\n'
    'app|notepad|Notepad|accessories-text-editor|-|host+guest|guest|profile|save|1\n'
    'app|wordpad|WordPad|accessories-text-editor|-|guest|guest|profile|save|1\n'
    'app|hiddenapp|Hidden|window|-|guest|guest|profile|save|0\n'
    'pin-add|wordpad|1\n'
    'pin-add|notepad|0\n'
    'pin-add|hiddenapp|2\n'
    'pin-add|ghostapp|3\n'
    'established=false\n')
sp = parse_state(PIN_STATE)
check('pinned-order-catalog-join',
      [e['id'] for e in pinned_buttons(sp)]
          == ['notepad', 'wordpad', 'hiddenapp']
      and pinned_buttons(sp)[0]['label'] == 'Notepad'
      and pinned_buttons(sp)[0]['running'] is True
      and pinned_buttons(sp)[0]['pressed'] is True
      and pinned_buttons(sp)[1]['running'] is False)
check('pinned-start-menu-flag',
      {e['id']: e['pinned'] for e in start_menu(sp)}
          == {'notepad': True, 'wordpad': True})
check('pinned-click-launch-split-record',
      pinned_click_route(sp, 'notepad') == 'launch notepad'
      and pinned_click_route(sp, 'notepad', 'host')
          == 'launch notepad side=host'
      and pinned_click_route(sp, 'wordpad', 'host')
          == 'refused side-unavailable wordpad host'
      and pinned_click_route(sp, 'ghostapp')
          == 'refused stale-app ghostapp')
sp2 = parse_state(PIN_STATE + 'pin-update|wordpad|5\n'
                  'pin-remove|hiddenapp\n')
check('pinned-update-remove',
      [e['id'] for e in pinned_buttons(sp2)]
          == ['notepad', 'wordpad']
      and pinned_buttons(sp2)[1]['order'] == 5)
check('pin-unpin-routes',
      pin_route(sp, 'notepad')
          == 'refused already-pinned notepad'
      and unpin_route(sp, 'notepad') == 'unpin notepad'
      and unpin_route(sp, 'ghostapp') == 'unpin ghostapp'
      and menu_context_route(sp, 'notepad', 'unpin')
          == 'unpin notepad'
      and start_menu_context(sp, 'notepad')[2]
          == {'action': 'unpin',
              'label': 'Unpin from taskbar',
              'enabled': True})
sp3 = parse_state(PIN_STATE.replace('pin-add|notepad|0\n', ''))
check('pin-route-new',
      pin_route(sp3, 'notepad') == 'pin notepad'
      and menu_context_route(sp3, 'notepad', 'pin')
          == 'pin notepad'
      and unpin_route(sp3, 'notepad')
          == 'refused not-pinned notepad'
      and pinned_click_route(sp3, 'notepad')
          == 'refused not-pinned notepad')
sp_nomark = parse_state(PIN_STATE.replace(
    'tray-add|tray:identity|sid=S-1-5-21-1-2-3-1000 session=1\n', ''))
check('pinned-no-markers-fail-closed',
      pinned_buttons(sp_nomark) == []
      and pin_markers_ok(sp_nomark) is False
      and pin_route(sp_nomark, 'wordpad')
          == 'refused missing-identity-marker'
      and pinned_click_route(sp_nomark, 'notepad')
          == 'refused missing-identity-marker'
      and all(not e['pinned']
              for e in start_menu(sp_nomark)))
sp_asleep = parse_state(PIN_STATE.replace(
    'guest|awake', 'guest|asleep'))
check('pin-unpin-asleep-refused',
      unpin_route(sp_asleep, 'notepad')
          == 'refused guest-asleep notepad '
             'power-on-available'
      and pin_route(parse_state(PIN_STATE.replace(
              'guest|awake', 'guest|asleep').replace(
              'pin-add|notepad|0\n', '')), 'notepad')
          == 'refused guest-asleep notepad '
             'power-on-available')
for _name, _bad in [
    ('pin-dup-refused', 'pin-add|notepad|0\npin-add|notepad|1\n'),
    ('pin-dup-order-refused',
     'pin-add|notepad|0\npin-add|wordpad|0\n'),
    ('pin-stale-remove-refused', 'pin-remove|notepad\n'),
    ('pin-stale-update-refused', 'pin-update|notepad|1\n'),
    ('pin-bad-order-refused', 'pin-add|notepad|64\n'),
    ('pin-leading-zero-order-refused',
     'pin-add|notepad|01\n'),
    ('pin-marker-refused', 'pin-add|tray:start|0\n'),
    ('pin-bad-id-refused', 'pin-add|Bad Id|0\n'),
]:
    try:
        parse_state(_bad + 'established=false\n')
        check(_name, False)
    except ValueError:
        check(_name, True)
check('pinned-js-qml-mirror',
      'function pinnedButtons(state)' in tasks_js
      and 'function pinnedClickRoute(state, appId, side)'
          in tasks_js
      and 'function pinRoute(state, appId)' in start_js
      and 'function unpinRoute(state, appId)' in start_js
      and 'Seat.pinnedButtons(' in tasks_qml
      and 'Seat.pinnedClickRoute(' in tasks_qml
      and 'Seat.unpinRoute(' in tasks_qml
      and '"Unpin from taskbar"' in tasks_qml)

# Alt-Tab mru focus history (2026-12-24): current first,
# observed history next, never-observed last labelled;
# route steps wrap, refusals exact, bad mru whole.
AT = ('win|linux:a|dolphin|Home|0|none\n'
      'win|hwnd:100|notepad|notes|1|100\n'
      'win|hwnd:200|steam|Steam|0|200|-|top|0|-|0|1\n'
      'win|linux:b|brave|Web|0|none\n'
      'mru|hwnd:100|linux:a|hwnd:200\n'
      'guest|awake\nestablished=false\n')
sat = parse_state(AT)
check('alt-tab-order-observed',
      [e['id'] for e in alt_tab(sat)]
      == ['hwnd:100', 'linux:a', 'hwnd:200', 'linux:b']
      and [e['observed'] for e in alt_tab(sat)]
      == [True, True, True, False]
      and alt_tab(sat)[0]['current']
      and alt_tab(sat)[2]['minimized'])
check('alt-tab-route-steps',
      alt_tab_route(sat) ==
      'alt-tab steps=1 target=linux:a route=kwin-raise'
      and alt_tab_route(sat, 2) ==
      'alt-tab steps=2 target=hwnd:200 '
      'route=guest-focus restore=[hwnd:200]'
      and alt_tab_route(sat, 3) ==
      'alt-tab steps=3 target=linux:b route=kwin-raise')
check('alt-tab-wrap-current-refused',
      alt_tab_route(sat, 4) ==
      'refused alt-tab-current hwnd:100'
      and alt_tab_route(sat, 5) ==
      'alt-tab steps=5 target=linux:a route=kwin-raise')
check('alt-tab-bad-steps-refused',
      all(alt_tab_route(sat, x).startswith(
          'refused bad-alt-tab-steps')
          for x in (0, -1, 129, True, '1', 1.5)))
check('alt-tab-single-refused',
      alt_tab_route(parse_state(
          'win|hwnd:1|a|A|1|1\nestablished=false\n'))
      == 'refused no-alt-tab-target'
      and alt_tab(parse_state('established=false\n')) == [])
sat_nc = parse_state(AT.replace('|1|100', '|0|100'))
check('alt-tab-no-current-first-is-mru-head',
      alt_tab_route(sat_nc) ==
      'alt-tab steps=1 target=hwnd:100 route=guest-focus'
      and not any(e['current'] for e in alt_tab(sat_nc)))
sat_modal = parse_state(
    'win|hwnd:100|notepad|notes|0|100\n'
    'win|hwnd:101|notepad|Save|1|101|hwnd:100|owned|1|-'
    '|0|0\n'
    'win|linux:a|dolphin|Home|0|none\n'
    'mru|linux:a\nestablished=false\n')
check('alt-tab-modal-owner-current',
      [e['id'] for e in alt_tab(sat_modal)]
      == ['hwnd:100', 'linux:a']
      and alt_tab(sat_modal)[0]['current']
      and alt_tab_route(sat_modal, 2) ==
      'refused alt-tab-current hwnd:100')
for _name, _bad in [
    ('mru-dup-id-refused', 'mru|hwnd:100|hwnd:100\n'),
    ('mru-unknown-refused', 'mru|hwnd:999\n'),
    ('mru-non-top-refused', None),
    ('mru-second-line-refused',
     'mru|hwnd:100\nmru|linux:a\n'),
    ('mru-bad-id-refused', 'mru|tray:start\n'),
]:
    _txt = (sat_modal and
            'win|hwnd:100|notepad|notes|0|100\n'
            'win|hwnd:101|notepad|Save|0|101|hwnd:100'
            '|owned|0|-|0|0\nmru|hwnd:101\n'
            'established=false\n') if _bad is None \
        else AT.replace(
            'mru|hwnd:100|linux:a|hwnd:200\n', _bad)
    try:
        parse_state(_txt)
        check(_name, False)
    except ValueError:
        check(_name, True)
check('alt-tab-js-mirror',
      'function altTab(state)' in tasks_js
      and 'function altTabRoute(state, steps)' in tasks_js)

# Start recent/frequent (2026-12-24): writer-observed
# appearance history, recent stored order, frequent
# uses-desc tie recent, never-observed absent, bad
# whole. Click rides existing launch record.
SR = ("guest|awake\n"
 "app|wordpad|WordPad|accessories-text-editor|-|host+guest|guest|profile|save|1\n"
 "app|notepad|Notepad|win-notepad|-|guest|guest|profile|save|1\n"
 "app|steam|Steam|steam|-|guest|guest|profile|save|1\n"
 "app|hidden-tool|Hidden Tool|tool|-|host|host|profile|save|0\n"
 "win|hwnd:300|notepad|notes|1|300\n"
 "recent|steam:2|notepad:5|wordpad:5\n"
 "established=false\n")
sr = parse_state(SR)
check('recent-stored-order-uses',
      [(e['id'], e['uses'], e['recent_rank'])
       for e in start_recent(sr)]
      == [('steam', 2, 0), ('notepad', 5, 1),
          ('wordpad', 5, 2)])
check('frequent-uses-desc-tie-recent',
      [e['id'] for e in start_frequent(sr)]
      == ['notepad', 'wordpad', 'steam'])
check('recent-menu-uses-rank-running',
      {e['id']: (e['uses'], e['recent_rank'],
                 e['running'])
       for e in start_menu(sr)}['notepad']
      == (5, 1, True)
      and start_recent(parse_state(
          SR.replace('recent|steam:2|notepad:5|wordpad:5\n', ''))) == [])
check('recent-click-launch-record',
      menu_click_route(sr, start_recent(sr)[0]['id'])
      == 'launch steam')
for _name, _bad in [
    ('recent-dup-refused', 'recent|steam:1|steam:2\n'),
    ('recent-unknown-refused', 'recent|nope:1\n'),
    ('recent-non-start-refused', 'recent|hidden-tool:1\n'),
    ('recent-second-line-refused',
     'recent|steam:1\nrecent|notepad:1\n'),
    ('recent-zero-uses-refused', 'recent|steam:0\n'),
    ('recent-leading-zero-refused', 'recent|steam:01\n'),
    ('recent-over-cap-uses-refused', 'recent|steam:10000\n'),
    ('recent-marker-refused', 'recent|tray:start:1\n'),
    ('recent-empty-refused', 'recent\n'),
]:
    try:
        parse_state(SR.replace(
            'recent|steam:2|notepad:5|wordpad:5\n', _bad))
        check(_name, False)
    except ValueError:
        check(_name, True)
check('recent-js-mirror',
      'function menuRecent(state)' in start_js
      and 'function menuFrequent(state)' in start_js
      and 'Seat.menuRecent(root.seatState)' in start_qml)
# Frequent paint path (2026-12-24): QML paints the
# existing menuFrequent/start_frequent truth -- label
# + Repeater after Recent, hidden during search same
# as Recent, same menuClickRoute launch record, no
# dedupe/second counter invented.
check('frequent-qml-paint',
      'text: "Frequent"' in start_qml
      and '? Seat.menuFrequent(root.seatState) : []'
          in start_qml
      and start_qml.index('text: "Recent"')
          < start_qml.index('text: "Frequent"')
          < start_qml.index('text: "No matches"')
      and start_qml.count('Seat.menuClickRoute(') >= 3)
# Start Pinned paint (2026-12-24): guest pin truth in
# guest pin order paints as its own Start section
# (Seat.menuPinned mirror of start_pinned) before
# Recent, hidden during search, marker-gated whole,
# non-Start/unknown pins taskbar-row only, click =
# existing launch record.
check('start-pinned-guest-order-start-only',
      [e['id'] for e in start_pinned(sp)]
          == ['notepad', 'wordpad']
      and start_pinned(sp)[0]['pinned'] is True
      and start_pinned(sp)[0]['running'] is True
      and start_pinned(sp_nomark) == []
      and start_pinned(sr) == [])
check('start-pinned-click-launch-record',
      menu_click_route(sp, start_pinned(sp)[0]['id'])
      == 'launch notepad')
check('start-pinned-qml-paint',
      'function menuPinned(state)' in start_js
      and 'text: "Pinned"' in start_qml
      and '? Seat.menuPinned(root.seatState) : []'
          in start_qml
      and start_qml.index('text: "Pinned"')
          < start_qml.index('text: "Recent"')
          < start_qml.index('text: "Frequent"'))
check('frequent-click-launch-record',
      menu_click_route(sr, start_frequent(sr)[0]['id'])
      == 'launch notepad'
      and sorted(e['id'] for e in start_frequent(sr))
          == sorted(e['id'] for e in start_recent(sr))
      and len(start_frequent(sr))
          == len({e['id'] for e in start_frequent(sr)}))
# All Programs expand/collapse (2026-12-24): widget-
# local disclosure over the one catalog -- collapsed
# paints no catalog rows, expanded paints start_menu
# exact, search overrides collapse, bad expanded/
# query refuse whole, empty catalog count 0.
check('all-programs-collapsed-paints-none',
      start_all_programs(sr) == {
          'label': 'All Programs', 'expanded': False,
          'count': len(start_menu(sr)), 'entries': []}
      and start_all_programs(sr, False, '  ')['entries']
          == [])
check('all-programs-expanded-catalog-exact',
      [e['id'] for e in
       start_all_programs(sr, True)['entries']]
      == [e['id'] for e in start_menu(sr)]
      and start_all_programs(sr, True)['expanded'] is True
      and {e['id']: e['running'] for e in
           start_all_programs(sr, True)['entries']
           }['notepad'] is True
      and 'hidden-tool' not in
          [e['id'] for e in
           start_all_programs(sr, True)['entries']])
check('all-programs-search-overrides-collapse',
      [e['id'] for e in
       start_all_programs(sr, False, 'note')['entries']]
      == [e['id'] for e in start_search(sr, 'note')]
      == [e['id'] for e in
          start_all_programs(sr, True, 'note')['entries']]
      and start_all_programs(sr, False, 'zzz')['entries']
          == [])
check('all-programs-bad-refused-whole',
      all(start_all_programs(sr, x)
          == 'refused bad-all-programs'
          for x in (1, 0, 'yes', None))
      and start_all_programs(sr, False, 'a|b')
          == 'refused bad-search-query'
      and start_all_programs(sr, True, 'a|b')
          == 'refused bad-search-query')
check('all-programs-empty-catalog',
      start_all_programs(s, True)['count'] == 0
      and start_all_programs(s, True)['entries'] == []
      and start_all_programs(s)['entries'] == [])
check('all-programs-click-launch-record',
      menu_click_route(
          sr, start_all_programs(sr, True)['entries'][0]
          ['id']) == 'launch notepad')
check('all-programs-qml-paint',
      'function menuAllPrograms(state, expanded, query)'
          in start_js
      and 'property bool allPrograms: false' in start_qml
      and 'root.allPrograms = !root.allPrograms'
          in start_qml
      and 'root.allPrograms = false;' in start_qml
      and 'Seat.menuAllPrograms(root.seatState,'
          in start_qml
      and start_qml.index('text: "Frequent"')
          < start_qml.index('"All Programs"')
          < start_qml.index('text: "No matches"'))


# Drag-reorder task buttons (2026-12-24): task-order
# seat truth paints stored order first, unlisted new
# windows after in state order, route names full
# painted order, own-slot/stale/non-top/bad index
# refuse, bad task-order line refuses whole.
TO = ('win|linux:a|dolphin|Home|0|none\n'
      'win|hwnd:100|notepad|notes|1|100\n'
      'win|hwnd:200|steam|Steam|0|200\n'
      'win|linux:b|brave|Web|0|none\n'
      'task-order|hwnd:200|linux:a\n'
      'guest|awake\nestablished=false\n')
sto = parse_state(TO)
check('task-order-paint-stored-first-new-last',
      [(b['id'], b['order']) for b in task_buttons(sto)]
      == [('hwnd:200', 0), ('linux:a', 1),
          ('hwnd:100', 2), ('linux:b', 3)]
      and sto['task_order'] == ['hwnd:200', 'linux:a'])
check('task-order-absent-state-order',
      [b['id'] for b in task_buttons(parse_state(
          TO.replace('task-order|hwnd:200|linux:a\n', '')))]
      == ['linux:a', 'hwnd:100', 'hwnd:200', 'linux:b'])
check('task-reorder-route-full-order',
      task_reorder_route(sto, 'linux:b', 0) ==
      'task-reorder linux:b index=0 '
      'route=seat-task-order '
      'order=[linux:b,hwnd:200,linux:a,hwnd:100]'
      and task_reorder_route(sto, 'hwnd:200', 3) ==
      'task-reorder hwnd:200 index=3 '
      'route=seat-task-order '
      'order=[linux:a,hwnd:100,linux:b,hwnd:200]')
check('task-reorder-refusals',
      task_reorder_route(sto, 'hwnd:200', 0) ==
      'refused task-order-unchanged hwnd:200'
      and task_reorder_route(sto, 'hwnd:999', 0) ==
      'refused stale-window hwnd:999'
      and all(task_reorder_route(sto, 'linux:a', x)
              .startswith('refused bad-task-order-index')
              for x in (-1, 4, True, '1', 1.5)))
sto_owned = parse_state(
    'win|hwnd:100|notepad|notes|0|100\n'
    'win|hwnd:101|notepad|Save|0|101|hwnd:100'
    '|owned|0|-|0|0\nestablished=false\n')
check('task-reorder-non-top-refused',
      task_reorder_route(sto_owned, 'hwnd:101', 0) ==
      'refused not-task-window hwnd:101')
for _name, _bad in [
    ('task-order-dup-refused',
     'task-order|hwnd:200|hwnd:200\n'),
    ('task-order-unknown-refused',
     'task-order|hwnd:999\n'),
    ('task-order-second-line-refused',
     'task-order|hwnd:200\ntask-order|linux:a\n'),
    ('task-order-bad-id-refused',
     'task-order|tray:start\n'),
    ('task-order-empty-refused', 'task-order\n'),
]:
    try:
        parse_state(TO.replace(
            'task-order|hwnd:200|linux:a\n', _bad))
        check(_name, False)
    except ValueError:
        check(_name, True)
try:
    parse_state(
        'win|hwnd:100|notepad|notes|0|100\n'
        'win|hwnd:101|notepad|Save|0|101|hwnd:100'
        '|owned|0|-|0|0\ntask-order|hwnd:101\n'
        'established=false\n')
    check('task-order-non-top-refused', False)
except ValueError:
    check('task-order-non-top-refused', True)
check('task-order-js-mirror',
      'function taskReorderRoute(state, recordId, index)'
      in tasks_js
      and 'taskOrder: taskOrder' in tasks_js)

# Toast click-through (2026-12-24): seat toast truth
# paints stack, click raises owner raise-only (focused
# never toggle-minimizes), modal/minimized coupling,
# dismiss, bad/stale/over-cap refuse whole.
TS = ('win|hwnd:100|notepad|notes|1|100\n'
      'win|linux:a|dolphin|Home|0|none\n'
      'win|hwnd:200|steam|Steam|0|200\n'
      'toast-add|toast:save|hwnd:100|Saved\n'
      'toast-add|toast:dl|linux:a|Download done\n'
      'guest|awake\nestablished=false\n')
sts = parse_state(TS)
check('toast-paint-seat-order',
      [(t['id'], t['owner'], t['side'])
       for t in toast_buttons(sts)]
      == [('toast:save', 'hwnd:100', 'guest'),
          ('toast:dl', 'linux:a', 'linux')]
      and toast_buttons(sts)[0]['owner_title'] == 'notes')
check('toast-click-focused-raise-only',
      toast_click_route(sts, 'toast:save')
      == 'toast-click|toast:save owner=hwnd:100 '
         'route=guest-focus'
      and click_route(sts, 'hwnd:100').startswith(
          'task minimize'))
check('toast-click-linux-kwin-raise',
      toast_click_route(sts, 'toast:dl')
      == 'toast-click|toast:dl owner=linux:a '
         'route=kwin-raise')
check('toast-dismiss-and-stale',
      toast_dismiss_route(sts, 'toast:save')
      == 'toast-dismiss|toast:save route=seat-toast'
      and toast_click_route(sts, 'toast:x')
      == 'refused stale-toast toast:x'
      and toast_dismiss_route(sts, 'toast:x')
      == 'refused stale-toast toast:x')
sts2 = parse_state(TS + 'toast-add|toast:save|hwnd:200|'
                   'Saved again\n')
check('toast-readd-updates-in-place',
      [(t['id'], t['owner'], t['title'])
       for t in toast_buttons(sts2)]
      == [('toast:save', 'hwnd:200', 'Saved again'),
          ('toast:dl', 'linux:a', 'Download done')])
sts3 = parse_state(TS.replace(
    'guest|awake', 'toast-remove|toast:save\nguest|awake'))
check('toast-remove-drops',
      [t['id'] for t in toast_buttons(sts3)]
      == ['toast:dl'])
sts_modal = parse_state(
    'win|hwnd:100|notepad|notes|0|100|-|top|0|-|0|0\n'
    'win|hwnd:101|notepad|Save|0|101|hwnd:100'
    '|owned|1|-|0|0\n'
    'toast-add|toast:save|hwnd:100|Saved\n'
    'established=false\n')
check('toast-click-modal-takes-it',
      toast_click_route(sts_modal, 'toast:save')
      == 'toast-click|toast:save owner=hwnd:100 '
         'route=guest-focus-modal modal=hwnd:101')
sts_min = parse_state(
    'win|hwnd:100|notepad|notes|0|100|-|top|0|-|0|1\n'
    'toast-add|toast:save|hwnd:100|Saved\n'
    'established=false\n')
check('toast-click-minimized-restores',
      toast_click_route(sts_min, 'toast:save')
      == 'toast-click|toast:save owner=hwnd:100 '
         'route=guest-focus restore=[hwnd:100]')
for _name, _bad in [
    ('toast-bad-id-refused',
     'toast-add|save|hwnd:100|Saved\n'),
    ('toast-unknown-owner-refused',
     'toast-add|toast:x|hwnd:999|Saved\n'),
    ('toast-bad-title-refused',
     'toast-add|toast:x|hwnd:100| Saved\n'),
    ('toast-stale-remove-refused',
     'toast-remove|toast:x\n'),
    ('toast-over-cap-refused',
     ''.join('toast-add|toast:t%d|hwnd:100|T\n' % i
             for i in range(7))),
]:
    try:
        parse_state(TS.replace('guest|awake',
                               _bad + 'guest|awake'))
        check(_name, False)
    except ValueError:
        check(_name, True)
check('toast-js-mirror',
      'function toastButtons(state)' in tray_js
      and 'function toastClick(state, toastId)' in tray_js
      and 'function toastDismiss(state, toastId)'
      in tray_js
      and 'toasts: toasts' in tray_js)
check('toast-qml-stack',
      'Seat.toastButtons(root.seatState)' in tray_qml
      and 'Seat.toastClick(' in tray_qml
      and 'Seat.toastDismiss(' in tray_qml)

# Taskbar Jump List (2026-12-24): guest profile truth
# paints Pinned/Recent/Custom/Tasks above classic menu, click
# key-only route, markers/asleep/stale/bad refuse whole,
# JS+QML mirror exact.
JS_ = ('tray-add|tray:identity|sid=S-1-5-21-1 session=2\n'
  'tray-add|tray:profile|C:\\Users\\mikal\n'
  'win|hwnd:100|wordpad|notes - WordPad|1|100\n'
  'jump-add|wordpad|recent|1|notes.rtf|C:\\Users\\mikal\\notes.rtf\n'
  'jump-add|wordpad|pinned|0|todo.rtf|C:\\Users\\mikal\\todo.rtf\n'
  'jump-add|wordpad|custom|0|Pinned: Doc|C:\\docs\\a.txt\n'
  'jump-add|wordpad|task|0|New document|/new\n'
  'jump-add|notepad|recent|0|a.txt|C:\\a.txt\n'
  'guest|awake\nestablished=false\n')
_jst = parse_state(JS_)
check('jump-list-section-order',
      [(e['section'], e['order'], e['label'], e['enabled'])
       for e in jump_list(_jst, 'wordpad')]
      == [('pinned', 0, 'todo.rtf', True),
          ('recent', 1, 'notes.rtf', True),
          ('custom', 0, 'Pinned: Doc', True),
          ('task', 0, 'New document', True)]
      and 'target' not in jump_list(_jst, 'wordpad')[0])
check('jump-route-key-only',
      jump_route(_jst, 'wordpad', 'recent', 1)
      == 'jump wordpad recent 1 route=guest-jump'
      and jump_route(_jst, 'wordpad', 'recent', 9)
      == 'refused stale-jump wordpad recent 9'
      and jump_route(_jst, 'wordpad', 'bogus', 0)
      == 'refused bad-jump wordpad bogus 0'
      and jump_route(_jst, 'tray:start', 'recent', 0)
      == 'refused marker-app tray:start')
_jasleep = parse_state(JS_.replace('guest|awake',
                                   'guest|asleep'))
check('jump-asleep-disabled-refused',
      all(not e['enabled']
          for e in jump_list(_jasleep, 'wordpad'))
      and jump_route(_jasleep, 'wordpad', 'recent', 1)
      == 'refused guest-asleep wordpad '
         'power-on-available')
_jnomark = parse_state(JS_.replace(
    'tray-add|tray:profile|C:\\Users\\mikal\n', ''))
check('jump-markers-gate-paint-route',
      jump_list(_jnomark, 'wordpad') == []
      and jump_route(_jnomark, 'wordpad', 'recent', 1)
      == 'refused missing-profile-marker')
_jupd = parse_state(JS_.replace(
    'guest|awake',
    'jump-add|wordpad|recent|1|notes v2.rtf|C:\\n2.rtf\n'
    'jump-remove|wordpad|task|0\n'
    'guest|awake'))
check('jump-readd-updates-remove',
      [(e['section'], e['label'])
       for e in jump_list(_jupd, 'wordpad')]
      == [('pinned', 'todo.rtf'),
          ('recent', 'notes v2.rtf'),
          ('custom', 'Pinned: Doc')])
for _name, _bad in [
    ('jump-bad-section-refused',
     'jump-add|wordpad|frequent|0|X|C:\\x\n'),
    ('jump-bad-order-refused',
     'jump-add|wordpad|recent|16|X|C:\\x\n'),
    ('jump-leading-zero-refused',
     'jump-add|wordpad|recent|01|X|C:\\x\n'),
    ('jump-bad-label-refused',
     'jump-add|wordpad|recent|2| lead|C:\\x\n'),
    ('jump-bad-target-refused',
     'jump-add|wordpad|recent|2|X|\n'),
    ('jump-marker-app-refused',
     'jump-add|tray:start|recent|0|X|C:\\x\n'),
    ('jump-stale-remove-refused',
     'jump-remove|wordpad|recent|9\n'),
]:
    try:
        parse_state(JS_.replace('guest|awake',
                                _bad + 'guest|awake'))
        check(_name, False)
    except ValueError:
        check(_name, True)
check('jump-js-qml-mirror',
      'function jumpList(state, appId)' in tasks_js
      and 'function jumpRoute(state, appId, section, order)'
          in tasks_js
      and 'refused stale-jump' in tasks_js
      and tasks_qml.count('Seat.jumpList(') == 2
      and tasks_qml.count('Seat.jumpRoute(') == 2)


# svc89 route-badge paint (2026-12-24): parse truth,
# Start/pinned badge+route_pressed, click honours
# badge, JS/QML mirrors carry the same fields.
RB = ("app|notepad|Notepad|notepad|-|host+guest|guest|"
      "profile:mikal|save:notepad|1\n"
      "app|steam|Steam|steam|-|guest|guest|"
      "profile:mikal|save:steam|1\n"
      "tray-add|tray:identity|sid=S-1-5-21-1-2-3-1001 "
      "session=1\n"
      "tray-add|tray:profile|C:\\Users\\mikal\n"
      "pin-add|notepad|0\n"
      "route-badge|notepad|host|instant-local\n"
      "guest|awake\nestablished=false\n")
rs = parse_state(RB)
rmenu = {e['id']: e for e in start_menu(rs)}
check('route-badge parse+paint',
      rs['route_badges'] == [{'id': 'notepad',
                              'side': 'host',
                              'mode': 'instant-local'}]
      and rmenu['notepad']['route_badge'] == 'host'
      and rmenu['notepad']['route_pressed']
      and rmenu['steam']['route_badge'] is None
      and pinned_buttons(rs)[0]['route_badge'] == 'host'
      and pinned_buttons(rs)[0]['route_pressed'])
check('route-badge click honours, explicit wins',
      menu_click_route(rs, 'notepad')
      == 'launch notepad side=host'
      and menu_click_route(rs, 'notepad', 'guest')
      == 'launch notepad side=guest'
      and pinned_click_route(rs, 'notepad')
      == 'launch notepad side=host'
      and menu_click_route(rs, 'steam') == 'launch steam')
for name, bad in [
        ('unknown-app', 'route-badge|nope|guest|warm-guest\n'),
        ('side-unoffered',
         'route-badge|steam|host|instant-local\n'),
        ('wrong-mode',
         'route-badge|notepad|guest|instant-local\n'),
        ('duplicate',
         'route-badge|notepad|guest|warm-guest\n'),
        ('bad-shape', 'route-badge|notepad|host\n')]:
    try:
        parse_state(RB + bad); check('route-badge-' + name, False)
    except ValueError:
        check('route-badge-' + name, True)
start_js_rb = open(
    f'{base}/org.rustytree.start/contents/code/seat.js').read()
tasks_js_rb = open(
    f'{base}/org.rustytree.tasks/contents/code/seat.js').read()
start_qml_rb = open(
    f'{base}/org.rustytree.start/contents/ui/main.qml').read()
check('route-badge js/qml mirrors',
      'route-badge' in start_js_rb
      and 'routeBadges' in start_js_rb
      and 'route_pressed' in start_js_rb
      and 'route-badge' in tasks_js_rb
      and 'routeBadges' in tasks_js_rb
      and start_qml_rb.count('modelData.route_badge') >= 4)

print(f'plasma-shell PASS={PASS} FAIL={FAIL}')
sys.exit(1 if FAIL else 0)
