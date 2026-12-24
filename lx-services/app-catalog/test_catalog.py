#!/usr/bin/env python3
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)),
                                '..', 'plasma-shell'))
import catalog as c, shell_bridge as b, plasma_shell
P = F = 0
def ck(name, cond):
    global P, F
    if cond: P += 1
    else: F += 1; print('FAIL', name)
def refused(fn):
    try: fn(); return False
    except ValueError: return True

PROF, SAVE = 'profile:mikal', 'saves:mikal'
sha = c.icon_hash(b'fake-icon-bytes')
host = [c.from_desktop('[Desktop Entry]\nType=Application\n'
        'Name=Notepad\nIcon=notepad\nExec=notepad\n', PROF, SAVE),
        c.make('dolphin', 'Dolphin', 'dolphin', '-', ('host',),
               'host', PROF, SAVE)]
guest = c.from_guest_start(
    ['tray-add|tray:start|Start',
     'tray-add|tray:profile|C:\\Users\\mikal',
     'tray-add|app:notepad|Notepad',
     'tray-add|icon:notepad|notepad',
     'tray-add|app:steam|Steam'], PROF, SAVE)
ck('guest markers parsed, tray skipped', [a['id'] for a in guest]
   == ['notepad', 'steam'])
apps = c.merge(host, guest)
by = {a['id']: a for a in apps}
ck('dedupe same app both sides', len(apps) == 3
   and by['notepad']['sides'] == ('host', 'guest'))
ck('preferred kept first', by['notepad']['preferred'] == 'host')
apps2 = c.merge(host, guest, choices={'notepad': 'guest'})
ck('right-click choice preserved',
   {a['id']: a for a in apps2}['notepad']['preferred'] == 'guest')
ck('choice unknown refused', refused(
   lambda: c.merge(host, choices={'nope': 'host'})))
ck('choice side unavailable refused', refused(
   lambda: c.merge(host, choices={'dolphin': 'guest'})))
ck('icon conflict refused', refused(lambda: c.merge(
   [c.make('x', 'X', 'x', sha, ('host',), 'host', PROF, SAVE)],
   [c.make('x', 'X', 'x', c.icon_hash(b'other'), ('guest',),
           'guest', PROF, SAVE)])))
ck('profile conflict refused', refused(lambda: c.merge(
   host, [c.make('dolphin', 'Dolphin', 'dolphin', '-', ('guest',),
                 'guest', 'profile:other', SAVE)])))
ck('dash hash yields to real', c.merge(
   [c.make('x', 'X', 'x', '-', ('host',), 'host', PROF, SAVE)],
   [c.make('x', 'X', 'x', sha, ('guest',), 'guest', PROF, SAVE)]
   )[0]['icon_sha256'] == sha)
lines = [c.to_line(a) for a in apps2]
ck('record roundtrip', c.parse_records(lines) == apps2)
ck('malformed refused', refused(lambda: c.parse_line('app|x|X')))
ck('bad id refused', refused(lambda: c.make(
   '../x', 'X', 'x', '-', ('host',), 'host', PROF, SAVE)))
ck('pipe name refused', refused(lambda: c.make(
   'x', 'X|Y', 'x', '-', ('host',), 'host', PROF, SAVE)))
ck('dup guest refused', refused(lambda: c.from_guest_start(
   ['tray-add|app:x|X', 'tray-add|app:x|X'], PROF, SAVE)))
ck('nodisplay refused', refused(lambda: c.from_desktop(
   'Name=X\nIcon=x\nExec=x\nNoDisplay=true\n', PROF, SAVE)))
ck('menu sorted + sides carried',
   [e['id'] for e in c.menu_entries(apps2)]
   == ['dolphin', 'notepad', 'steam'])
ck('launch preferred', c.launch_route(apps2, 'notepad')
   .startswith('svc88 launch|notepad|guest|'))
ck('launch explicit host', '|host|' in
   c.launch_route(apps2, 'notepad', 'host'))
ck('launch stale refused', c.launch_route(apps2, 'nope')
   .startswith('refused stale-app'))
ck('launch side refused', c.launch_route(apps2, 'dolphin', 'guest')
   .startswith('refused side-unavailable'))
ck('launch guest asleep refused', c.launch_route(
   apps2, 'steam', guest_awake=False).startswith('refused guest-asleep'))

# Glue: catalog rides shell-state.txt, Plasma core parses it,
# bridge sink routes launch clicks against current state.
KW = [{'internalId': '{a1}', 'caption': 'Dolphin',
       'resourceClass': 'dolphin', 'active': True}]
G = ['win|hwnd:100|explorer|Home|0|rail:1']
state = b.build_state(G, KW, True, catalog_records=lines)
ck('state carries catalog', 'app|notepad|' in state
   and 'established=false' in state)
ck('plasma parses apps', len(plasma_shell.parse_state(state)['apps']) == 3)
ck('bridge launch guest svc89', b.sink(state, 'launch notepad')[0]
   .startswith('svc89 launch|notepad|guest|warm-guest|'))
ck('bridge launch argv would-run', b.sink(state, 'launch notepad')[-1]
   .startswith('argv ["rt-seat-send", "svc89"'))
ck('bridge launch side choice', '|host|instant-local|' in
   b.sink(state, 'launch notepad side=host')[0])
ck('bridge stale launch refused',
   b.sink(state, 'launch nope')[0].startswith('refused stale-app'))
asleep = b.build_state(G, KW, False, catalog_records=lines)
ck('bridge guest asleep refused',
   b.sink(asleep, 'launch steam')[0].startswith('refused guest-asleep'))
ck('bad catalog refuses whole state', refused(
   lambda: b.build_state(G, KW, True, catalog_records=['app|x|X'])))
print(f'PASS={P} FAIL={F}')
sys.exit(1 if F else 0)
