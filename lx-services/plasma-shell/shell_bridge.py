#!/usr/bin/env python3
"""State writer + click sink: the missing middle (membrane).

Relevance: centimeter end goal -- Plasma widgets replace KDE task
manager, guest RetroBar is truth source not visible bar, RAIL app
windows only. Writer merges guest svc86 records + KWin window-list
JSON into shell-state.txt atomically; sink consumes widget click
records and routes to owning side. Cores glued as-is
(weston_nest, plasma_shell), no rewrite. established=false.
No PC/VM run; PC install only Mikal exact yes.
"""
import json, os, sys, tempfile
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)),
                                '..', 'weston-nest'))
import plasma_shell, weston_nest
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)),
                                '..', 'app-catalog'))
import catalog
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)),
                                '..', 'launch-split'))
import launch_split
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)),
                                '..', 'profile-overlay'))
import profile_overlay

def build_state(guest_records, kwin_windows, guest_awake, catalog_records=()):
    """Merged state text. Fail closed whole: duplicate/stale/bad
    refused by cores; two-focused refused by parse_state."""
    linux = weston_nest.kwin_to_records(kwin_windows)
    merged = weston_nest.merge_records(list(guest_records), linux)
    lines = [r for r in merged if not r.startswith('win-remove|')]
    # svc88 catalog: validated + deduped whole, bad record refuses
    # the whole state publish (old bar untouched).
    lines += [catalog.to_line(a) for a in
              catalog.merge(catalog.parse_records(catalog_records))]
    lines.append('guest|awake' if guest_awake else 'guest|asleep')
    lines.append('established=false')
    text = '\n'.join(lines) + '\n'
    plasma_shell.parse_state(text)  # validate before publishing
    return text

def write_state(path, guest_records, kwin_windows, guest_awake, catalog_records=()):
    """Atomic publish: tmp in same dir + os.replace. On refusal the
    old state file is untouched (fail closed, no partial bar)."""
    text = build_state(guest_records, kwin_windows, guest_awake, catalog_records)
    d = os.path.dirname(os.path.abspath(path))
    os.makedirs(d, exist_ok=True)
    fd, tmp = tempfile.mkstemp(dir=d, prefix='.shell-state.', suffix='.tmp')
    try:
        with os.fdopen(fd, 'w') as f:
            f.write(text); f.flush(); os.fsync(f.fileno())
        os.replace(tmp, path)
    except BaseException:
        try: os.unlink(tmp)
        except OSError: pass
        raise
    return text

def sink(state_text, click_record, session=None):
    """Widget click record -> action lines for owning side.
    Shapes widgets emit: 'click <id> route=...', 'start route=...',
    'tray-click|<id>'. Re-validated against current state: stale
    refused, route recomputed here, widget claim never trusted."""
    state = plasma_shell.parse_state(state_text)
    rec = click_record.strip()
    if rec.startswith('click '):
        rid = rec.split()[1] if len(rec.split()) > 1 else ''
        route = plasma_shell.click_route(state, rid)
        if route.startswith('refused'): return [route]
        if rid.startswith('linux:'):
            internal = rid[len('linux:'):]
            return [route, 'kwin-raise-script',
                    weston_nest.KWIN_RAISE_SCRIPT % internal]
        return [route, f'svc86-click|{rid}']
    if rec.startswith('start'):
        route = plasma_shell.start_route(state)
        out = [route, 'host-menu']
        if state['guest_awake']: out.append('svc86 tray-click|tray:start')
        else: out.append('power-on-available')
        return out
    if rec.startswith('tray-click|'):
        tid = rec[len('tray-click|'):].split()[0] if rec[len('tray-click|'):] else ''
        route = plasma_shell.tray_click(state, tid)
        if route.startswith('refused'): return [route]
        return [route, f'svc86 tray-click|{tid}']
    if rec.startswith('launch '):
        # svc89 launch split: decision + would-run argv, never an
        # actual launch from the sink. Explicit side= is the
        # right-click choice; absent side is auto/preferred.
        parts = rec.split()
        side = next((x[5:] for x in parts[2:] if x.startswith('side=')), 'auto')
        d = launch_split.decide(state['apps'],
                                parts[1] if len(parts) > 1 else '',
                                side, state['guest_awake'], session)
        if not d['ok']:
            return [d['refused']]
        return [launch_split.intent_line(d),
                'argv ' + json.dumps(launch_split.argv_for(d))]
    if rec.startswith('profile-sync '):
        # svc90 overlay watcher: watch request only, validated
        # against catalog + session; the watcher over real profile
        # dirs produces the counts-bearing sync intent. Nothing
        # here copies a file.
        parts = rec.split()
        line = profile_overlay.watch_line(
            state['apps'], parts[1] if len(parts) > 1 else '',
            session=session)
        if line.startswith('refused'):
            return [line]
        return [line, 'argv ' + json.dumps(
            ['rt-profile-overlay', '--watch', line])]
    return [f'refused unknown-click {rec}']

if __name__ == '__main__':
    args = sys.argv[1:]
    if '--write' in args:
        # guest svc86 records stdin lines, kwin JSON file, awake flag
        guest = [l.strip() for l in sys.stdin if l.strip()]
        kwin = json.load(open(args[args.index('--kwin') + 1]))
        path = args[args.index('--write') + 1]
        write_state(path, guest, kwin, '--awake' in args)
        print(f'wrote {path}')
    elif '--click' in args:
        state = open(args[args.index('--state') + 1]).read()
        for line in sink(state, args[args.index('--click') + 1]):
            print(line)
    print('established=false', file=sys.stderr)
