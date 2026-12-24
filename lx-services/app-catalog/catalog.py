#!/usr/bin/env python3
"""Unified icons/catalog, svc88 record shape (membrane).

Relevance: seat ring owns shared truth both sides paint into; same
icon/profile/saves both sides is core to one root/session/shell/
profile. Host RetroBar-Wine twin (PC-proven running 2026-12-23),
guest native apps and Plasma Start/tasks widgets must paint ONE
app list, not three invented ones.

Record (one per line, rides seat as svc88, next free after svc87):
  app|<id>|<name>|<icon-ref>|<icon-sha256|->|<sides>|<preferred>|
      <profile-ref>|<save-ref>|<start 0/1>
sides = host, guest, or host+guest. preferred = host|guest and must
be in sides; it is the right-click side choice, preserved on merge.
established=false always; no PC/VM/guest run here.
"""
import hashlib, re
SVC_CATALOG = 88
MAX_APPS = 512
_ID = re.compile(r'^[a-z0-9][a-z0-9._-]{0,127}$')
_SHA = re.compile(r'^[0-9a-f]{64}$')

def _clean(v, what):
    if (not v or len(v) > 256 or v != v.strip() or '|' in v
            or any(ord(c) < 32 for c in v)):
        raise ValueError('refused bad-%s %r' % (what, v))
    return v

def make(app_id, name, icon_ref, icon_sha256, sides, preferred,
         profile_ref, save_ref, start=True):
    app_id = _clean(app_id, 'id').lower()
    if not _ID.match(app_id):
        raise ValueError('refused bad-id %r' % app_id)
    if icon_sha256 != '-' and not _SHA.match(icon_sha256 or ''):
        raise ValueError('refused bad-icon-sha256 %r' % icon_sha256)
    sides = tuple(sides)
    if (not sides or len(set(sides)) != len(sides)
            or any(s not in ('host', 'guest') for s in sides)):
        raise ValueError('refused bad-sides %r' % (sides,))
    if preferred not in sides:
        raise ValueError('refused preferred-not-in-sides %s %r'
                         % (preferred, sides))
    return {'id': app_id, 'name': _clean(name, 'name'),
            'icon_ref': _clean(icon_ref, 'icon-ref'),
            'icon_sha256': icon_sha256, 'sides': sides,
            'preferred': preferred,
            'profile_ref': _clean(profile_ref, 'profile-ref'),
            'save_ref': _clean(save_ref, 'save-ref'),
            'start': bool(start)}

def to_line(a):
    return 'app|%s|%s|%s|%s|%s|%s|%s|%s|%d' % (
        a['id'], a['name'], a['icon_ref'], a['icon_sha256'],
        '+'.join(a['sides']), a['preferred'], a['profile_ref'],
        a['save_ref'], 1 if a['start'] else 0)

def parse_line(line):
    p = line.strip().split('|')
    if len(p) != 10 or p[0] != 'app' or p[9] not in ('0', '1'):
        raise ValueError('refused bad-app-record %r' % line)
    return make(p[1], p[2], p[3], p[4], p[5].split('+'), p[6],
                p[7], p[8], p[9] == '1')

def parse_records(lines):
    apps = [parse_line(l) for l in lines if l.strip()]
    if len(apps) > MAX_APPS:
        raise ValueError('refused too-many-apps')
    return apps

def merge(*groups, choices=None):
    """Merge host+guest lists. Same id = same app both sides: sides
    union, explicit choices[id] wins, else first preferred kept.
    Conflicting name/icon/profile/save for one id refuses whole:
    two truths for one app is exactly what the seat must not paint.
    A '-' icon hash yields to a real hash; two real hashes differ
    = refuse."""
    choices = choices or {}
    out = {}
    for group in groups:
        for a in group:
            old = out.get(a['id'])
            if old is None:
                out[a['id']] = dict(a)
                continue
            for k in ('name', 'icon_ref', 'profile_ref', 'save_ref'):
                if old[k] != a[k]:
                    raise ValueError('refused catalog-conflict %s %s'
                                     % (a['id'], k))
            if ('-' not in (old['icon_sha256'], a['icon_sha256'])
                    and old['icon_sha256'] != a['icon_sha256']):
                raise ValueError('refused catalog-conflict %s icon-sha256'
                                 % a['id'])
            sides = tuple(s for s in ('host', 'guest')
                          if s in old['sides'] or s in a['sides'])
            sha = (a['icon_sha256'] if old['icon_sha256'] == '-'
                   else old['icon_sha256'])
            pref = choices.get(a['id'], old['preferred'])
            out[a['id']] = make(a['id'], a['name'], a['icon_ref'], sha,
                                sides, pref, a['profile_ref'],
                                a['save_ref'],
                                old['start'] or a['start'])
    for app_id, side in choices.items():
        if app_id not in out:
            raise ValueError('refused choice-unknown-app %s' % app_id)
        a = out[app_id]
        out[app_id] = make(a['id'], a['name'], a['icon_ref'],
                           a['icon_sha256'], a['sides'], side,
                           a['profile_ref'], a['save_ref'], a['start'])
    if len(out) > MAX_APPS:
        raise ValueError('refused too-many-apps')
    return [out[k] for k in sorted(out)]

def from_desktop(text, profile_ref, save_ref):
    """Host .desktop entry -> host-side catalog record. Icon name is
    the shared icon-ref; hash '-' until an icon file is hashed."""
    fields = {}
    for line in text.splitlines():
        if '=' in line and not line.startswith('['):
            k, v = line.split('=', 1)
            fields.setdefault(k.strip(), v.strip())
    if fields.get('Type', 'Application') != 'Application':
        raise ValueError('refused desktop-not-application')
    if fields.get('NoDisplay', '').lower() == 'true':
        raise ValueError('refused desktop-nodisplay')
    name, icon = fields.get('Name'), fields.get('Icon')
    exe = (fields.get('Exec') or '').split()
    if not name or not icon or not exe:
        raise ValueError('refused desktop-missing-fields')
    app_id = re.sub(r'[^a-z0-9._-]+', '-',
                    exe[0].rsplit('/', 1)[-1].lower()).strip('-')
    return make(app_id, name, icon, '-', ('host',), 'host',
                profile_ref, save_ref)

def from_guest_start(records, profile_ref, save_ref):
    """Guest svc86 Start markers -> guest-side records. Marker shape:
    tray-add|app:<id>|<name> plus optional tray-add|icon:<id>|<ref>.
    Identity/profile/Start tray markers are not apps, skipped.
    Same id twice refuses whole."""
    icons, apps, seen = {}, [], set()
    for line in records:
        p = line.strip().split('|')
        if len(p) == 3 and p[0] == 'tray-add' and p[1].startswith('icon:'):
            icons[p[1][5:]] = p[2]
    for line in records:
        p = line.strip().split('|')
        if len(p) != 3 or p[0] != 'tray-add' \
                or not p[1].startswith('app:'):
            continue
        app_id = p[1][4:].lower()
        if app_id in seen:
            raise ValueError('refused duplicate-guest-app %s' % app_id)
        seen.add(app_id)
        apps.append(make(app_id, p[2], icons.get(app_id, app_id), '-',
                         ('guest',), 'guest', profile_ref, save_ref))
    return apps

def icon_hash(data):
    return hashlib.sha256(data).hexdigest()

def menu_entries(apps):
    """Start-menu model both faces paint: start apps, name order,
    side choice carried so right-click can offer the other side."""
    return [{'id': a['id'], 'label': a['name'],
             'icon_ref': a['icon_ref'],
             'icon_sha256': a['icon_sha256'],
             'sides': list(a['sides']),
             'preferred': a['preferred'],
             'profile_ref': a['profile_ref'],
             'save_ref': a['save_ref']}
            for a in sorted(apps, key=lambda a: a['name'].lower())
            if a['start']]

def launch_route(apps, app_id, side=None, guest_awake=True):
    """Launch intent only (launch split is next seam). Unknown app,
    unavailable side, guest side while asleep: refused, fail closed."""
    by_id = {a['id']: a for a in apps}
    a = by_id.get((app_id or '').lower())
    if a is None:
        return 'refused stale-app %s' % app_id
    side = side or a['preferred']
    if side not in a['sides']:
        return 'refused side-unavailable %s %s' % (a['id'], side)
    if side == 'guest' and not guest_awake:
        return 'refused guest-asleep %s power-on-available' % a['id']
    return 'svc88 launch|%s|%s|%s|%s established=false' % (
        a['id'], side, a['profile_ref'], a['save_ref'])

if __name__ == '__main__':
    import sys
    apps = parse_records(sys.stdin.read().splitlines())
    for e in menu_entries(apps):
        print('menu|%s|%s|%s|%s|%s' % (e['id'], e['label'],
              e['icon_ref'], '+'.join(e['sides']), e['preferred']))
    print('established=false', file=sys.stderr)
