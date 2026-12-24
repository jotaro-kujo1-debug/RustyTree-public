#!/usr/bin/env python3
"""Launch split consuming svc88 catalog (svc89, membrane).

Relevance: seat ring owns shared truth both sides paint into; same
icon/profile/saves, launch split instant local/managed vs warm
guest native/games, right-click choose side. That moves RustyTree
toward one shell launching Windows apps natively-feeling on Linux.

Decision: catalog app + requested side (auto/local/guest; explicit
side is the right-click choice, never silently falls back) + guest
warm/asleep + session binding -> instant-local host launch, warm
guest launch, or refused fail closed (unknown app, catalog
conflict, unavailable side, guest-only while asleep, session
profile mismatch, bound session with no id). Auto with preferred
guest asleep but host side present picks instant host instead of
waking the guest; guest-only asleep refuses, power-on offered.

Intent record (rides seat as svc89, next free after svc88):
  svc89 launch|<id>|<host|guest>|<instant-local|warm-guest>|
      <profile-ref>|<save-ref>|<session-id|unbound>|<reason>
      established=false
established=false always: membrane, no PC/VM/guest run, dispatch
only ever calls an injected executor with the argv it WOULD run.
"""
import json, os, sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)),
                                '..', 'app-catalog'))
import catalog

SVC_LAUNCH = 89
_SIDES = {'host': 'host', 'local': 'host', 'guest': 'guest'}
_MODES = {'host': 'instant-local', 'guest': 'warm-guest'}
_REASONS = ('auto-preferred', 'explicit-choice',
            'auto-host-guest-asleep')

def _refused(why):
    return {'ok': False, 'refused': 'refused ' + why,
            'established': False}

def decide(apps, app_id, requested='auto', guest_awake=True,
           session=None):
    """One launch decision. session, when supplied, is the bound
    one-user session {'session_id':..., 'profile_ref':...}; a
    profile that is not the app's one profile refuses whole.
    session=None is honest 'unbound' in the intent, never upgraded
    to established."""
    try:
        merged = catalog.merge(list(apps))
    except ValueError as e:
        return _refused(str(e).replace('refused ', '', 1))
    app = next((a for a in merged
                if a['id'] == (app_id or '').lower()), None)
    if app is None:
        return _refused('stale-app %s' % app_id)
    req = (requested or 'auto').lower()
    if req != 'auto' and req not in _SIDES:
        return _refused('bad-side %s' % requested)
    if req == 'auto':
        side, reason = app['preferred'], 'auto-preferred'
        if side == 'guest' and not guest_awake:
            if 'host' in app['sides']:
                side, reason = 'host', 'auto-host-guest-asleep'
            else:
                return _refused('guest-asleep %s power-on-available'
                                % app['id'])
    else:
        side, reason = _SIDES[req], 'explicit-choice'
        if side not in app['sides']:
            return _refused('side-unavailable %s %s'
                            % (app['id'], side))
        if side == 'guest' and not guest_awake:
            return _refused('guest-asleep %s power-on-available'
                            % app['id'])
    session_id = 'unbound'
    if session is not None:
        sid = session.get('session_id')
        if sid in (None, '', 0, '0'):
            return _refused('session-unbound %s' % app['id'])
        if session.get('profile_ref') != app['profile_ref']:
            return _refused('session-mismatch %s %s != %s'
                            % (app['id'], session.get('profile_ref'),
                               app['profile_ref']))
        session_id = str(sid)
        if '|' in session_id or any(ord(c) < 32 for c in session_id):
            return _refused('bad-session-id %r' % session_id)
    return {'ok': True, 'id': app['id'], 'side': side,
            'mode': _MODES[side], 'reason': reason,
            'profile_ref': app['profile_ref'],
            'save_ref': app['save_ref'],
            'session_id': session_id, 'established': False}

def intent_line(d):
    if not d.get('ok'):
        return d['refused']
    return ('svc89 launch|%s|%s|%s|%s|%s|%s|%s established=false'
            % (d['id'], d['side'], d['mode'], d['profile_ref'],
               d['save_ref'], d['session_id'], d['reason']))

def parse_intent(line):
    """Validate an svc89 intent both sides consume. A claimed
    established=true refuses: membrane cannot mint establishment."""
    text = line.strip()
    if text.endswith('established=true'):
        raise ValueError('refused established-claim')
    if not text.endswith(' established=false'):
        raise ValueError('refused bad-intent %r' % line)
    p = text[:-len(' established=false')].split('|')
    if (len(p) != 8 or p[0] != 'svc89 launch'
            or p[2] not in _MODES or p[3] != _MODES[p[2]]
            or p[7] not in _REASONS
            or any(not x or x != x.strip() for x in p[1:])):
        raise ValueError('refused bad-intent %r' % line)
    return {'ok': True, 'id': p[1], 'side': p[2], 'mode': p[3],
            'profile_ref': p[4], 'save_ref': p[5],
            'session_id': p[6], 'reason': p[7],
            'established': False}

def argv_for(d):
    """Argv the host sink WOULD run. Plan shapes only: rt-host-launch
    and rt-seat-send are not claimed to exist yet; nothing here
    executes them."""
    if not d.get('ok'):
        return None
    if d['side'] == 'host':
        return ['rt-host-launch', d['id'],
                '--profile-ref', d['profile_ref'],
                '--save-ref', d['save_ref']]
    return ['rt-seat-send', 'svc89', intent_line(d)]

def dispatch(d, executors):
    """Hand argv to an injected executor (container tests record it;
    a real host/guest executor is a later, gated seam). Missing
    executor, nonzero rc, or executor error refuses, never fake
    success. No default executor exists on purpose."""
    if not d.get('ok'):
        return d['refused']
    fn = (executors or {}).get(d['side'])
    if fn is None:
        return 'refused no-executor %s %s' % (d['id'], d['side'])
    try:
        rc = fn(argv_for(d))
    except Exception as e:
        return 'refused executor-failed %s %s' % (d['id'], e)
    if rc != 0:
        return 'refused executor-rc %s %r' % (d['id'], rc)
    return ('svc89 dispatched|%s|%s established=false'
            % (d['id'], d['side']))

if __name__ == '__main__':
    # catalog records on stdin; decide + print intent and would-run
    # argv. Never executes anything.
    args = sys.argv[1:]
    if not args:
        print('usage: launch_split.py <app-id> [auto|local|guest] '
              '[--asleep] [--session id:profile-ref] < catalog',
              file=sys.stderr)
        sys.exit(2)
    session = None
    if '--session' in args:
        sid, _, prof = args[args.index('--session') + 1].partition(':')
        session = {'session_id': sid, 'profile_ref': prof}
    apps = catalog.parse_records(sys.stdin.read().splitlines())
    d = decide(apps, args[0],
               args[1] if len(args) > 1 and not args[1].startswith('--')
               else 'auto',
               guest_awake='--asleep' not in args, session=session)
    print(intent_line(d))
    if d.get('ok'):
        print('argv ' + json.dumps(argv_for(d)))
    print('established=false', file=sys.stderr)
    sys.exit(0 if d.get('ok') else 2)
