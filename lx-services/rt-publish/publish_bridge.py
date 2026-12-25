#!/usr/bin/env python3
"""rt-publish catalog -> shell menu/association source (membrane).

Relevance: seat ring owns shared truth both sides paint into; one
root/session/shell/profile means the Start menu and double-click
file associations paint/resolve from the ONE published catalog,
not a second invented list. This glues the rt-publish catalog
(src/main.rs, RAS-pattern, own code) as-is into the svc88
app-catalog + shell state: enabled entries become svc88 app
records (menu source, launch-split svc89 consumes them), every
entry's extensions become assoc records in shell state, and the
host sink resolves a double-clicked file through them with the
same priority/disabled/unknown rules as the Rust resolver.

Placement mapping (launch split shape): local -> host side only,
guest -> guest side only, demand -> host+guest preferred guest
(auto falls to instant host while guest asleep, svc89 rule).
Icon hash '-' until a real icon file is hashed; save-ref is
save:<id>, profile-ref is the caller's one profile.
established=false always; no PC/VM/guest run, nothing launched.
"""
import os, re, sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)),
                                '..', 'app-catalog'))
import catalog

_PLACEMENT_SIDES = {'local': (('host',), 'host'),
                    'guest': (('guest',), 'guest'),
                    'demand': (('host', 'guest'), 'guest')}
_EXT = re.compile(r'^[a-z0-9][a-z0-9._+-]{0,31}$')
_MIME = re.compile(r'^[a-z0-9][a-z0-9.+-]*/[a-z0-9][a-z0-9.+-]*$')
MAX_ENTRIES = 512

def _slug(name):
    return re.sub(r'[^a-z0-9._-]+', '-', name.lower()).strip('-')

def _clean(v, what):
    if (not v or len(v) > 256 or v != v.strip()
            or any(ord(c) < 32 or ord(c) == 127 for c in v)):
        raise ValueError('refused bad-publish-%s %r' % (what, v))
    return v

def _validate_guest_exe(path):
    """Mirror rt-publish validate_guest_exe root rules (allowlist
    is the enabled catalog itself, checked by construction)."""
    if any(ord(c) < 32 or ord(c) == 127 for c in path):
        raise ValueError('refused publish-exe-control %r' % path)
    if path.startswith('\\\\'):
        raise ValueError('refused publish-exe-unc %r' % path)
    if not (len(path) >= 3 and path[0].isalpha() and path[1] == ':'
            and path[2] in '\\/'):
        raise ValueError('refused publish-exe-relative %r' % path)
    if path[:2].lower() != 'c:':
        raise ValueError('refused publish-exe-outside-root %r' % path)
    for seg in re.split(r'[\\/]', path[3:]):
        if seg in ('', '.', '..'):
            raise ValueError('refused publish-exe-traversal %r' % path)
    if not path.lower().endswith('.exe'):
        raise ValueError('refused publish-exe-not-exe %r' % path)

def parse_publish_catalog(text):
    """rt-publish catalog text (11 pipe fields/line, same shape
    src/main.rs parse_catalog eats) -> entries, fail closed
    whole: bad field count/enum/priority/enabled/ext/mime,
    duplicate name or slug id, or an enabled exe failing the
    guest-agent root rules refuses everything. Disabled entries
    keep their associations so disabled-only extensions refuse
    as disabled, exactly like the Rust resolver."""
    entries, seen_names, seen_ids = [], set(), set()
    for line in text.splitlines():
        if not line.strip():
            continue
        f = line.split('|')
        if len(f) != 11:
            raise ValueError('refused bad-publish-record %r' % line)
        name, exe, args, workdir, icon = f[0], f[1], f[2], f[3], f[4]
        exts_raw, mime, placement, window = f[5], f[6], f[7], f[8]
        _clean(name, 'name'); _clean(exe, 'exe')
        _clean(workdir, 'workdir'); _clean(icon, 'icon')
        if args and args != args.strip():
            raise ValueError('refused bad-publish-args %r' % args)
        if placement not in _PLACEMENT_SIDES:
            raise ValueError('refused bad-publish-placement %r'
                             % placement)
        if window not in ('rail', 'mono'):
            raise ValueError('refused bad-publish-window %r' % window)
        if not re.fullmatch(r'-?[0-9]+', f[9]):
            raise ValueError('refused bad-publish-priority %r' % f[9])
        if f[10] not in ('0', '1'):
            raise ValueError('refused bad-publish-enabled %r' % f[10])
        exts = [e.lower() for e in exts_raw.split(',') if e]
        if not exts or len(set(exts)) != len(exts) \
                or any(not _EXT.match(e) for e in exts):
            raise ValueError('refused bad-publish-exts %r' % exts_raw)
        if not _MIME.match(mime):
            raise ValueError('refused bad-publish-mime %r' % mime)
        app_id = _slug(name)
        if not app_id or name.lower() in seen_names \
                or app_id in seen_ids:
            raise ValueError('refused duplicate-publish-app %r' % name)
        seen_names.add(name.lower()); seen_ids.add(app_id)
        enabled = f[10] == '1'
        if enabled:
            _validate_guest_exe(exe)
        entries.append({'id': app_id, 'name': name, 'exe': exe,
                        'args': args.split() if args else [],
                        'workdir': workdir, 'icon': icon,
                        'exts': exts, 'mime': mime,
                        'placement': placement, 'window': window,
                        'priority': int(f[9]), 'enabled': enabled})
    if len(entries) > MAX_ENTRIES:
        raise ValueError('refused too-many-publish-apps')
    return entries

def to_catalog_records(entries, profile_ref):
    """Enabled entries -> svc88 app record lines (the shell menu
    source). Disabled entries paint nothing, like Rust menu()."""
    out = []
    for e in entries:
        if not e['enabled']:
            continue
        sides, preferred = _PLACEMENT_SIDES[e['placement']]
        out.append(catalog.to_line(catalog.make(
            e['id'], e['name'], e['icon'], '-', sides, preferred,
            profile_ref, 'save:' + e['id'], True)))
    return out

def assoc_line(a):
    return 'assoc|%s|%s|%d|%d|%s' % (
        a['id'], a['ext'], a['priority'],
        1 if a['enabled'] else 0, a['mime'])

def parse_assoc_line(line):
    p = line.strip().split('|')
    if (len(p) != 6 or p[0] != 'assoc' or not _EXT.match(p[2])
            or not re.fullmatch(r'-?[0-9]+', p[3])
            or p[4] not in ('0', '1') or not _MIME.match(p[5])):
        raise ValueError('refused bad-assoc-record %r' % line)
    # id shape is the svc88 id shape; catalog.make enforces it
    # for enabled apps, enforce here too for disabled ones.
    if not re.fullmatch(r'[a-z0-9][a-z0-9._-]{0,127}', p[1]):
        raise ValueError('refused bad-assoc-record %r' % line)
    return {'id': p[1], 'ext': p[2], 'priority': int(p[3]),
            'enabled': p[4] == '1', 'mime': p[5]}

def parse_assoc_records(lines):
    out, seen = [], set()
    for line in lines:
        if not line.strip():
            continue
        a = parse_assoc_line(line)
        key = (a['id'], a['ext'])
        if key in seen:
            raise ValueError('refused duplicate-assoc %s %s' % key)
        seen.add(key); out.append(a)
    return out

def to_assoc_records(entries):
    """Every entry's extensions -> assoc record lines for shell
    state, disabled included (disabled-only refusal truth)."""
    assocs = [{'id': e['id'], 'ext': ext,
               'priority': e['priority'],
               'enabled': e['enabled'], 'mime': e['mime']}
              for e in entries for ext in e['exts']]
    assocs.sort(key=lambda a: (a['ext'], -a['priority'], a['id']))
    return [assoc_line(a) for a in assocs]

def publish_inputs(text, profile_ref):
    """Catalog text -> (svc88 catalog lines, assoc lines), the
    pair shell_bridge.build_state consumes. Refuses whole."""
    entries = parse_publish_catalog(text)
    return (to_catalog_records(entries, profile_ref),
            to_assoc_records(entries))

def resolve_assoc(assocs, filename):
    """Double-click resolve, Rust resolve_file rules as-is:
    extension is after the last dot, highest priority enabled
    claim wins, id breaks ties (slug of the Rust name tiebreak),
    unknown / disabled-only / control / pipe in the file name
    refuse fail closed. Intent only; nothing launches here."""
    name = filename or ''
    if (not name or '|' in name
            or any(ord(c) < 32 or ord(c) == 127 for c in name)):
        return {'ok': False, 'established': False,
                'refused': 'refused bad-file %r' % name}
    ext = name.rsplit('.', 1)[-1].lower() if '.' in name else ''
    if not ext or ext == name.lower():
        return {'ok': False, 'established': False,
                'refused': 'refused unknown-extension %s' % ext}
    claiming = [a for a in assocs if a['ext'] == ext]
    if not claiming:
        return {'ok': False, 'established': False,
                'refused': 'refused unknown-extension %s' % ext}
    enabled = [a for a in claiming if a['enabled']]
    if not enabled:
        return {'ok': False, 'established': False,
                'refused': 'refused disabled-extension %s' % ext}
    enabled.sort(key=lambda a: (-a['priority'], a['id']))
    win = enabled[0]
    return {'ok': True, 'id': win['id'], 'ext': ext,
            'mime': win['mime'], 'priority': win['priority'],
            'established': False}

if __name__ == '__main__':
    args = sys.argv[1:]
    if '--profile-ref' not in args:
        print('refused missing-profile-ref'); sys.exit(2)
    try:
        cat_lines, assoc_lines = publish_inputs(
            sys.stdin.read(),
            args[args.index('--profile-ref') + 1])
    except ValueError as e:
        print(str(e)); sys.exit(2)
    for line in cat_lines + assoc_lines:
        print(line)
    print('established=false', file=sys.stderr)
