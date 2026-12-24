#!/usr/bin/env python3
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)),
                                '..', 'app-catalog'))
import catalog as c, launch_split as ls
P = F = 0
def ck(name, cond):
    global P, F
    if cond: P += 1
    else: F += 1; print('FAIL', name)

host = c.make('notepad', 'Notepad', 'notepad', '-', ('host',), 'host',
              'profile:mikal', 'save:notepad')
guest = c.make('notepad', 'Notepad', 'notepad', '-', ('guest',),
               'guest', 'profile:mikal', 'save:notepad')
steam = c.make('steam', 'Steam', 'steam', '-', ('guest',), 'guest',
               'profile:mikal', 'save:steam')
dolphin = c.make('dolphin', 'Dolphin', 'dolphin', '-', ('host',),
                 'host', 'profile:mikal', 'save:dolphin')
both = c.merge([host, steam, dolphin], [guest],
               choices={'notepad': 'guest'})
sess = {'session_id': 1, 'profile_ref': 'profile:mikal'}

d = ls.decide(both, 'notepad', session=sess)
ck('auto preferred guest warm', d['ok'] and d['side'] == 'guest'
   and d['mode'] == 'warm-guest' and d['reason'] == 'auto-preferred')
ck('intent shape', ls.intent_line(d) ==
   'svc89 launch|notepad|guest|warm-guest|profile:mikal|'
   'save:notepad|1|auto-preferred established=false')
ck('intent roundtrip', ls.parse_intent(ls.intent_line(d)) == d)
ck('guest argv seat-send', ls.argv_for(d)[:2] == ['rt-seat-send', 'svc89']
   and ls.argv_for(d)[2] == ls.intent_line(d))

d = ls.decide(both, 'notepad', 'local', session=sess)
ck('explicit local instant', d['ok'] and d['side'] == 'host'
   and d['mode'] == 'instant-local' and d['reason'] == 'explicit-choice')
ck('host argv', ls.argv_for(d) == ['rt-host-launch', 'notepad',
   '--profile-ref', 'profile:mikal', '--save-ref', 'save:notepad'])
ck('explicit host alias', ls.decide(both, 'notepad', 'host')['side'] == 'host')

d = ls.decide(both, 'notepad', guest_awake=False)
ck('auto guest asleep falls to instant host', d['ok']
   and d['side'] == 'host' and d['reason'] == 'auto-host-guest-asleep')
ck('explicit guest asleep refused, no fallback',
   ls.decide(both, 'notepad', 'guest', guest_awake=False)['refused']
   .startswith('refused guest-asleep'))
ck('guest-only asleep refused power-on',
   'power-on-available' in
   ls.decide(both, 'steam', guest_awake=False)['refused'])
ck('guest-only auto warm', ls.decide(both, 'steam')['mode'] == 'warm-guest')
ck('host-only auto instant despite asleep',
   ls.decide(both, 'dolphin', guest_awake=False)['mode'] == 'instant-local')
ck('side unavailable refused',
   ls.decide(both, 'dolphin', 'guest')['refused']
   .startswith('refused side-unavailable'))
ck('unknown app refused',
   ls.decide(both, 'nope')['refused'].startswith('refused stale-app'))
ck('bad side refused',
   ls.decide(both, 'notepad', 'moon')['refused']
   .startswith('refused bad-side'))
conflict = [host, c.make('notepad', 'Other', 'notepad', '-', ('guest',),
                         'guest', 'profile:mikal', 'save:notepad')]
ck('catalog conflict refused whole',
   'catalog-conflict' in ls.decide(conflict, 'notepad')['refused'])
ck('session mismatch refused',
   ls.decide(both, 'notepad', session={'session_id': 1,
             'profile_ref': 'profile:other'})['refused']
   .startswith('refused session-mismatch'))
ck('bound session no id refused',
   ls.decide(both, 'notepad', session={'session_id': 0,
             'profile_ref': 'profile:mikal'})['refused']
   .startswith('refused session-unbound'))
ck('no session honest unbound',
   ls.decide(both, 'dolphin')['session_id'] == 'unbound')
ck('established always false',
   ls.decide(both, 'steam', session=sess)['established'] is False)
for bad in ('svc89 launch|steam|guest|warm-guest|profile:mikal|'
            'save:steam|1|auto-preferred established=true',
            'svc89 launch|steam|host|warm-guest|p|s|1|auto-preferred'
            ' established=false',
            'svc89 launch|steam|guest|warm-guest|p|s|1|whatever'
            ' established=false', 'bogus'):
    try: ls.parse_intent(bad); ck('bad intent refused %r' % bad[:24], False)
    except ValueError: ck('bad intent refused %r' % bad[:24], True)

seen = []
def fake(argv):
    seen.append(argv); return 0
d = ls.decide(both, 'dolphin', session=sess)
ck('dispatch fake executor', ls.dispatch(d, {'host': fake})
   == 'svc89 dispatched|dolphin|host established=false'
   and seen == [ls.argv_for(d)])
ck('dispatch no executor refused',
   ls.dispatch(d, {}).startswith('refused no-executor'))
ck('dispatch nonzero rc refused',
   ls.dispatch(d, {'host': lambda a: 3}).startswith('refused executor-rc'))
def boom(argv): raise OSError('down')
ck('dispatch executor error refused',
   ls.dispatch(d, {'host': boom}).startswith('refused executor-failed'))
ck('dispatch refused decision passes through',
   ls.dispatch(ls.decide(both, 'nope'), {'host': fake})
   .startswith('refused stale-app') and len(seen) == 1)
print('PASS=%d FAIL=%d' % (P, F))
sys.exit(1 if F else 0)
