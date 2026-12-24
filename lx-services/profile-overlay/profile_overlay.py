#!/usr/bin/env python3
"""Overlay watcher / profile swap-back (svc90, membrane).

Relevance: seat ring owns shared truth both sides paint into; one
root/session/shell/profile means the same profile/saves both sides,
so a change made on one side must swap back to the other without
clobbering. That moves RustyTree toward Windows apps running
natively on Linux with one profile.

Model (existing code, glued not rewritten): catalog svc88 carries
profile_ref/save_ref per app; uev-bridge models the profile as
<profile>/AppData/Roaming/... files plus registry state, capture/
apply at app start/stop, last-write-wins refusal. This watcher is
the missing middle between captures: it snapshots both profile
trees (host dir, guest overlay dir), diffs each against the last
agreed baseline manifest, and plans swap-back per file:

  one side changed        -> copy that side over the other
  one side deleted, other
    unchanged             -> propagate the deletion
  both changed identical  -> adopt, no copy
  both changed different  -> CONFLICT, refuse whole, copy nothing
  deleted vs modified     -> CONFLICT, refuse whole
  both new, different     -> CONFLICT (no baseline to arbitrate)

Newer mtime NEVER wins a both-changed conflict: timestamps across
host/guest clocks are not truth, and a registry hive (NTUSER.DAT /
UsrClass.dat / *.hiv, opaque) changed on both sides is a conflict
even if one is newer. Fail closed, never clobber the newer side
because we cannot prove which side is newer in meaning.

Per-side bookkeeping dirs (.uev-bridge/, .profile-overlay/) are
excluded so apply-state never ping-pongs. Symlinks and non-regular
files refuse the snapshot whole (a link out of the profile is not
profile data we may copy).

Intent record (rides seat as svc90, next free after svc89):
  svc90 sync|<id>|<profile-ref>|<save-ref>|<session-id|unbound>|
      <host-to-guest>|<guest-to-host>|<deletes> established=false
established=false always: membrane, container dirs only, no
PC/VM/guest run, no real guest overlay mounted.
"""
import hashlib, json, os, shutil, sys, tempfile
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)),
                                '..', 'app-catalog'))
import catalog

SVC_PROFILE = 90
MAX_FILES = 4096
_EXCLUDE_DIRS = {'.uev-bridge', '.profile-overlay'}
_HIVE_NAMES = {'ntuser.dat', 'usrclass.dat'}

def _kind(rel):
    base = rel.rsplit('/', 1)[-1].lower()
    return 'hive' if base in _HIVE_NAMES or base.endswith('.hiv') \
        else 'file'

def snapshot(root):
    """rel -> {'sha256','size','kind'} for every regular file under
    root. Refuses whole: missing root, symlink, non-regular file,
    bad rel path, too many files."""
    if not os.path.isdir(root):
        raise ValueError('refused profile-root-missing %s' % root)
    out = {}
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = sorted(d for d in dirnames
                             if d not in _EXCLUDE_DIRS)
        for d in dirnames:
            if os.path.islink(os.path.join(dirpath, d)):
                raise ValueError('refused profile-symlink %s'
                                 % os.path.relpath(
                                     os.path.join(dirpath, d), root))
        for name in sorted(filenames):
            path = os.path.join(dirpath, name)
            rel = os.path.relpath(path, root).replace(os.sep, '/')
            if ('|' in rel or rel.startswith('../') or rel == '..'
                    or any(ord(c) < 32 for c in rel)):
                raise ValueError('refused bad-profile-path %r' % rel)
            if os.path.islink(path) or not os.path.isfile(path):
                raise ValueError('refused profile-symlink %s' % rel)
            h = hashlib.sha256()
            with open(path, 'rb') as f:
                for chunk in iter(lambda: f.read(65536), b''):
                    h.update(chunk)
            out[rel] = {'sha256': h.hexdigest(),
                        'size': os.path.getsize(path),
                        'kind': _kind(rel)}
            if len(out) > MAX_FILES:
                raise ValueError('refused too-many-profile-files')
    return out

def manifest_lines(snap):
    return ['file|%s|%s|%d|%s' % (rel, e['sha256'], e['size'],
                                   e['kind'])
            for rel, e in sorted(snap.items())]

def parse_manifest(lines):
    out = {}
    for line in lines:
        line = line.strip()
        if not line:
            continue
        p = line.split('|')
        if (len(p) != 5 or p[0] != 'file' or len(p[2]) != 64
                or p[4] not in ('file', 'hive')
                or p[1] in out or p[1].startswith('../')):
            raise ValueError('refused bad-manifest %r' % line)
        try:
            size = int(p[3])
        except ValueError:
            raise ValueError('refused bad-manifest %r' % line)
        out[p[1]] = {'sha256': p[2], 'size': size, 'kind': p[4]}
    return out

def plan(baseline, host, guest):
    """Swap-back plan. Returns {'actions': [...], 'conflicts': [...]}
    action = {'rel','op','sha256'} op in host-to-guest,
    guest-to-host, delete-host, delete-guest. Any conflict means
    the caller must copy NOTHING (apply_plan enforces it)."""
    actions, conflicts = [], []
    for rel in sorted(set(baseline) | set(host) | set(guest)):
        b = baseline.get(rel, {}).get('sha256')
        h = host.get(rel, {}).get('sha256')
        g = guest.get(rel, {}).get('sha256')
        if h == g:
            continue                      # agree (incl. both gone)
        if b == h:                        # only guest moved
            actions.append({'rel': rel, 'sha256': g,
                            'op': 'delete-host' if g is None
                            else 'guest-to-host'})
        elif b == g:                      # only host moved
            actions.append({'rel': rel, 'sha256': h,
                            'op': 'delete-guest' if h is None
                            else 'host-to-guest'})
        else:                             # both moved, disagree
            conflicts.append({'rel': rel, 'baseline': b,
                              'host': h, 'guest': g,
                              'kind': _kind(rel)})
    return {'actions': actions, 'conflicts': conflicts}

def _refused(why):
    return {'ok': False, 'refused': 'refused ' + why,
            'established': False}

def decide(apps, app_id, baseline, host, guest, session=None):
    """One sync decision for a catalog app: profile/session binding
    like svc89, then the swap-back plan. Conflict refuses whole
    with every conflicting rel named, actions withheld."""
    try:
        merged = catalog.merge(list(apps))
    except ValueError as e:
        return _refused(str(e).replace('refused ', '', 1))
    app = next((a for a in merged
                if a['id'] == (app_id or '').lower()), None)
    if app is None:
        return _refused('stale-app %s' % app_id)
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
    p = plan(baseline, host, guest)
    if p['conflicts']:
        return _refused('profile-conflict %s %s' % (
            app['id'], ','.join(c['rel'] for c in p['conflicts'])))
    counts = {'host-to-guest': 0, 'guest-to-host': 0, 'deletes': 0}
    for a in p['actions']:
        counts['deletes' if a['op'].startswith('delete')
               else a['op']] += 1
    return {'ok': True, 'id': app['id'],
            'profile_ref': app['profile_ref'],
            'save_ref': app['save_ref'], 'session_id': session_id,
            'actions': p['actions'], 'counts': counts,
            'established': False}

def intent_line(d):
    if not d.get('ok'):
        return d['refused']
    c = d['counts']
    return ('svc90 sync|%s|%s|%s|%s|%d|%d|%d established=false'
            % (d['id'], d['profile_ref'], d['save_ref'],
               d['session_id'], c['host-to-guest'],
               c['guest-to-host'], c['deletes']))

def watch_line(apps, app_id, session=None):
    """Sink-side svc90 watch request: validates app + session
    binding against the catalog (empty snapshots = no sync claimed)
    and names the profile/save the watcher must swap back. The
    counts-bearing sync intent comes only from decide() over real
    snapshots."""
    d = decide(apps, app_id, {}, {}, {}, session=session)
    if not d['ok']:
        return d['refused']
    return ('svc90 watch|%s|%s|%s|%s established=false'
            % (d['id'], d['profile_ref'], d['save_ref'],
               d['session_id']))

def parse_intent(line):
    """Validate an svc90 intent both sides consume. A claimed
    established=true refuses: membrane cannot mint establishment."""
    text = line.strip()
    if text.endswith('established=true'):
        raise ValueError('refused established-claim')
    if not text.endswith(' established=false'):
        raise ValueError('refused bad-intent %r' % line)
    p = text[:-len(' established=false')].split('|')
    if (len(p) != 8 or p[0] != 'svc90 sync'
            or any(not x or x != x.strip() for x in p[1:])
            or not all(x.isdigit() for x in p[5:])):
        raise ValueError('refused bad-intent %r' % line)
    return {'ok': True, 'id': p[1], 'profile_ref': p[2],
            'save_ref': p[3], 'session_id': p[4],
            'counts': {'host-to-guest': int(p[5]),
                       'guest-to-host': int(p[6]),
                       'deletes': int(p[7])},
            'established': False}

def apply_plan(host_root, guest_root, p):
    """Execute a conflict-free plan on real dirs (container only).
    Preflight re-hashes every source: if anything moved since the
    snapshot, refuse whole before writing a byte. Copies are atomic
    (tmp in target dir + os.replace); post-check re-snapshots both
    sides and requires agreement on every planned rel. Returns the
    new agreed baseline snapshot. No journal: a crash mid-apply
    leaves the old baseline in place, so the next watch re-plans
    from truth on disk (identical copies adopt, never clobber)."""
    if p['conflicts']:
        raise ValueError('refused profile-conflict %s'
                         % ','.join(c['rel']
                                    for c in p['conflicts']))
    roots = {'host': host_root, 'guest': guest_root}
    for a in p['actions']:                # preflight, write nothing
        if a['op'].startswith('delete'):
            continue
        src_side = a['op'].split('-to-')[0]
        src = os.path.join(roots[src_side], a['rel'])
        h = hashlib.sha256()
        with open(src, 'rb') as f:
            for chunk in iter(lambda: f.read(65536), b''):
                h.update(chunk)
        if h.hexdigest() != a['sha256']:
            raise ValueError('refused profile-moved %s' % a['rel'])
    for a in p['actions']:
        if a['op'].startswith('delete'):
            side = a['op'].split('-', 1)[1]
            target = os.path.join(roots[side], a['rel'])
            if os.path.isfile(target) and not os.path.islink(target):
                os.unlink(target)
            continue
        src_side, dst_side = a['op'].split('-to-')
        src = os.path.join(roots[src_side], a['rel'])
        dst = os.path.join(roots[dst_side], a['rel'])
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        fd, tmp = tempfile.mkstemp(dir=os.path.dirname(dst),
                                   prefix='.profile-overlay.')
        try:
            with os.fdopen(fd, 'wb') as out, open(src, 'rb') as inp:
                shutil.copyfileobj(inp, out)
                out.flush(); os.fsync(out.fileno())
            os.replace(tmp, dst)
        except BaseException:
            try: os.unlink(tmp)
            except OSError: pass
            raise
    host, guest = snapshot(host_root), snapshot(guest_root)
    for a in p['actions']:
        if host.get(a['rel'], {}).get('sha256') != \
                guest.get(a['rel'], {}).get('sha256'):
            raise ValueError('refused profile-verify %s' % a['rel'])
    agreed = {rel: e for rel, e in host.items()
              if guest.get(rel, {}).get('sha256') == e['sha256']}
    return agreed

def watch_once(host_root, guest_root, baseline_path, dry_run=False):
    """One watcher tick: load baseline (absent = empty, first tick
    adopts agreement and conflicts on disagreement), plan, apply
    unless dry_run/conflict, persist new baseline atomically.
    Returns (plan, applied_bool)."""
    baseline = {}
    if os.path.isfile(baseline_path):
        with open(baseline_path) as f:
            baseline = parse_manifest(f.read().splitlines())
    p = plan(baseline, snapshot(host_root), snapshot(guest_root))
    if p['conflicts'] or dry_run:
        return p, False
    agreed = apply_plan(host_root, guest_root, p)
    d = os.path.dirname(os.path.abspath(baseline_path))
    os.makedirs(d, exist_ok=True)
    fd, tmp = tempfile.mkstemp(dir=d, prefix='.baseline.')
    try:
        with os.fdopen(fd, 'w') as f:
            f.write('\n'.join(manifest_lines(agreed)) + '\n')
            f.flush(); os.fsync(f.fileno())
        os.replace(tmp, baseline_path)
    except BaseException:
        try: os.unlink(tmp)
        except OSError: pass
        raise
    return p, True

if __name__ == '__main__':
    # Real container dirs only. Prints planned/applied actions and
    # the svc90 shape; conflict exits 2 having copied nothing.
    args = sys.argv[1:]
    def opt(name):
        return args[args.index(name) + 1] if name in args else None
    host, guest, base = opt('--host'), opt('--guest'), opt('--baseline')
    if not (host and guest and base):
        print('usage: profile_overlay.py --host DIR --guest DIR '
              '--baseline FILE [--dry-run]', file=sys.stderr)
        sys.exit(2)
    try:
        p, applied = watch_once(host, guest, base,
                                dry_run='--dry-run' in args)
    except ValueError as e:
        print(str(e)); print('established=false', file=sys.stderr)
        sys.exit(2)
    for a in p['actions']:
        print('action|%s|%s' % (a['op'], a['rel']))
    for c in p['conflicts']:
        print('conflict|%s|%s' % (c['kind'], c['rel']))
    print('svc90 watch|actions=%d|conflicts=%d|applied=%s '
          'established=false' % (len(p['actions']),
                                 len(p['conflicts']),
                                 str(applied).lower()))
    print('established=false', file=sys.stderr)
    sys.exit(2 if p['conflicts'] else 0)
