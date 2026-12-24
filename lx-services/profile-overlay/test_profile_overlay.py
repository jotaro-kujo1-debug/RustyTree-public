#!/usr/bin/env python3
import os, sys, tempfile
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)),
                                '..', 'app-catalog'))
import catalog as c, profile_overlay as po
P = F = 0
def ck(name, cond):
    global P, F
    if cond: P += 1
    else: F += 1; print('FAIL', name)

def write(root, rel, data):
    p = os.path.join(root, rel)
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, 'wb') as f: f.write(data)

def read(root, rel):
    with open(os.path.join(root, rel), 'rb') as f: return f.read()

tmp = tempfile.mkdtemp(prefix='profile-overlay-test.')
host, guest = os.path.join(tmp, 'host'), os.path.join(tmp, 'guest')
base = os.path.join(tmp, 'baseline.txt')
for r in (host, guest):
    write(r, 'AppData/Roaming/Game/save.dat', b'v1')
    write(r, 'NTUSER.DAT', b'hive-v1')
# per-side bookkeeping must not ping-pong
write(host, '.uev-bridge/game.applied', b'111')
write(guest, '.uev-bridge/game.applied', b'222')

p, applied = po.watch_once(host, guest, base)
ck('first tick adopts agreement, no actions',
   applied and p['actions'] == [] and p['conflicts'] == [])
ck('baseline written', os.path.isfile(base))
ck('bookkeeping excluded',
   '.uev-bridge/game.applied' not in po.snapshot(host))

# guest-side change swaps back to host
write(guest, 'AppData/Roaming/Game/save.dat', b'v2-guest')
p, applied = po.watch_once(host, guest, base)
ck('guest change applied guest-to-host',
   applied and [a['op'] for a in p['actions']] == ['guest-to-host'])
ck('host save swapped back',
   read(host, 'AppData/Roaming/Game/save.dat') == b'v2-guest')

# host-side new file + guest-side delete of unchanged file
write(host, 'AppData/Roaming/Game/settings.ini', b'host-new')
os.unlink(os.path.join(guest, 'NTUSER.DAT'))
p, applied = po.watch_once(host, guest, base)
ops = {a['rel']: a['op'] for a in p['actions']}
ck('host new file host-to-guest',
   ops.get('AppData/Roaming/Game/settings.ini') == 'host-to-guest')
ck('guest delete propagates to host',
   ops.get('NTUSER.DAT') == 'delete-host'
   and not os.path.exists(os.path.join(host, 'NTUSER.DAT')))
ck('guest got settings',
   read(guest, 'AppData/Roaming/Game/settings.ini') == b'host-new')

# both changed different = conflict, nothing copied, baseline kept
write(host, 'AppData/Roaming/Game/save.dat', b'host-v3')
write(guest, 'AppData/Roaming/Game/save.dat', b'guest-v3')
before = open(base).read()
p, applied = po.watch_once(host, guest, base)
ck('both-changed conflict refused whole',
   not applied and len(p['conflicts']) == 1)
ck('conflict clobbers neither side',
   read(host, 'AppData/Roaming/Game/save.dat') == b'host-v3'
   and read(guest, 'AppData/Roaming/Game/save.dat') == b'guest-v3')
ck('baseline untouched on conflict', open(base).read() == before)

# identical both-changed adopts
write(guest, 'AppData/Roaming/Game/save.dat', b'host-v3')
p, applied = po.watch_once(host, guest, base)
ck('identical both-changed adopts, no copy',
   applied and p['actions'] == [] and p['conflicts'] == [])

# hive both-changed conflicts even with newer guest mtime
for r, data in ((host, b'hive-host'), (guest, b'hive-guest')):
    write(r, 'NTUSER.DAT', data)
os.utime(os.path.join(guest, 'NTUSER.DAT'),
         (2000000000, 2000000000))
p, applied = po.watch_once(host, guest, base)
ck('hive both-changed conflict, mtime never wins',
   not applied and p['conflicts'][0]['kind'] == 'hive'
   and read(host, 'NTUSER.DAT') == b'hive-host')
os.unlink(os.path.join(host, 'NTUSER.DAT'))
os.unlink(os.path.join(guest, 'NTUSER.DAT'))
po.watch_once(host, guest, base)

# delete vs modify conflicts
write(guest, 'AppData/Roaming/Game/settings.ini', b'guest-edit')
os.unlink(os.path.join(host, 'AppData/Roaming/Game/settings.ini'))
p, applied = po.watch_once(host, guest, base)
ck('delete-vs-modify conflict',
   not applied and len(p['conflicts']) == 1
   and read(guest, 'AppData/Roaming/Game/settings.ini')
   == b'guest-edit')
write(host, 'AppData/Roaming/Game/settings.ini', b'guest-edit')
po.watch_once(host, guest, base)

# dry run plans but writes nothing
write(guest, 'AppData/Roaming/Game/save.dat', b'v4')
p, applied = po.watch_once(host, guest, base, dry_run=True)
ck('dry run no apply',
   not applied and len(p['actions']) == 1
   and read(host, 'AppData/Roaming/Game/save.dat') == b'host-v3')

# moved-since-snapshot preflight refuses before any write
snap_h, snap_g = po.snapshot(host), po.snapshot(guest)
bl = po.parse_manifest(open(base).read().splitlines())
plan = po.plan(bl, snap_h, snap_g)
write(guest, 'AppData/Roaming/Game/save.dat', b'v5-sneaky')
try:
    po.apply_plan(host, guest, plan); ck('moved source refused', False)
except ValueError as e:
    ck('moved source refused', 'profile-moved' in str(e))
ck('moved refusal wrote nothing',
   read(host, 'AppData/Roaming/Game/save.dat') == b'host-v3')
write(guest, 'AppData/Roaming/Game/save.dat', b'v4')
po.watch_once(host, guest, base)

# symlink refuses snapshot whole
os.symlink('/etc/hostname', os.path.join(host, 'link.txt'))
try:
    po.snapshot(host); ck('symlink refused', False)
except ValueError as e:
    ck('symlink refused', 'profile-symlink' in str(e))
os.unlink(os.path.join(host, 'link.txt'))
try:
    po.snapshot(os.path.join(tmp, 'nope')); ck('missing root', False)
except ValueError as e:
    ck('missing root refused', 'profile-root-missing' in str(e))

# manifest roundtrip + hostile manifest refused
snap = po.snapshot(host)
ck('manifest roundtrip',
   po.parse_manifest(po.manifest_lines(snap)) == snap)
for bad in ('file|../escape|' + 'a' * 64 + '|1|file',
            'file|x|short|1|file', 'junk'):
    try:
        po.parse_manifest([bad]); ck('bad manifest %r' % bad, False)
    except ValueError:
        ck('bad manifest refused', True)

# catalog/session decide + svc90 intent
app = c.make('game', 'Game', 'game', '-', ('host', 'guest'), 'guest',
             'profile:mikal', 'save:game')
sess = {'session_id': 1, 'profile_ref': 'profile:mikal'}
write(guest, 'AppData/Roaming/Game/save.dat', b'v6')
bl = po.parse_manifest(open(base).read().splitlines())
d = po.decide([app], 'game', bl, po.snapshot(host),
              po.snapshot(guest), session=sess)
ck('decide guest-to-host counted',
   d['ok'] and d['counts'] == {'host-to-guest': 0,
                               'guest-to-host': 1, 'deletes': 0})
ck('intent shape', po.intent_line(d) ==
   'svc90 sync|game|profile:mikal|save:game|1|0|1|0 '
   'established=false')
pi = po.parse_intent(po.intent_line(d))
ck('intent roundtrip counts/session',
   pi['counts'] == d['counts'] and pi['session_id'] == '1'
   and pi['established'] is False)
ck('session mismatch refused',
   'session-mismatch' in po.decide(
       [app], 'game', bl, po.snapshot(host), po.snapshot(guest),
       session={'session_id': 1,
                'profile_ref': 'profile:other'})['refused'])
ck('unknown app refused',
   'stale-app' in po.decide([app], 'nope', bl, {}, {})['refused'])
write(host, 'AppData/Roaming/Game/save.dat', b'host-v6')
d = po.decide([app], 'game', bl, po.snapshot(host),
              po.snapshot(guest), session=sess)
ck('decide conflict refuses, actions withheld',
   not d['ok'] and 'profile-conflict' in d['refused']
   and 'save.dat' in d['refused'] and 'actions' not in d)
ck('no session honest unbound',
   po.decide([app], 'game', bl, po.snapshot(host),
             po.snapshot(host))['session_id'] == 'unbound')
for bad in ('svc90 sync|game|p|s|1|0|0|0 established=true',
            'svc90 sync|game|p|s|1|x|0|0 established=false',
            'svc90 sync|game|p|s|1|0|0 established=false'):
    try:
        po.parse_intent(bad); ck('bad intent %r' % bad, False)
    except ValueError:
        ck('bad intent refused', True)

print('PASS=%d FAIL=%d' % (P, F))
sys.exit(1 if F else 0)
