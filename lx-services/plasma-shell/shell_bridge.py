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
import json, os, re, socket, struct, sys, tempfile, time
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
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)),
                                '..', 'rt-publish'))
import publish_bridge

def _binding_refusal(records, armed):
    """One-user session binding gate, glued as-is from
    weston_nest.session_binding (armed tuple (sid, session,
    profile) copied from svc82-armed record vs svc86
    tray:identity/tray:profile markers). Returns
    (binding|None, refusal|None): armed=None = 'unbound'
    honest label; match = 'bound'; partial armed record or
    missing/mismatched markers refuse whole with the
    shell_session_binding tokens, nothing painted/routed."""
    try:
        return weston_nest.session_binding(records, armed), None
    except ValueError as e:
        return None, 'refused ' + str(e).rsplit(': ', 1)[-1]

def publish_state_inputs(publish_text, profile_ref):
    """rt-publish catalog text -> (svc88 catalog lines, assoc
    lines): the published catalog as shell menu/association
    source, glued as-is from publish_bridge. Refuses whole."""
    return publish_bridge.publish_inputs(publish_text, profile_ref)

def build_state(guest_records, kwin_windows, guest_awake, catalog_records=(),
                armed=None, assoc_records=(), prior_mru=(),
                prior_recent=(), prior_groups=None,
                prior_task_order=()):
    """Merged state text. Fail closed whole: binding gate
    first (armed mismatch paints nothing), duplicate/stale/
    bad refused by cores; two-focused refused by parse_state.
    Alt-Tab mru (2026-12-24): prior_mru is the previous
    publish's observed focus history; the new line is the
    current focused top (or focused owned/popup's top
    owner) first, then prior survivors still present as
    top windows, closed windows dropped, never-observed
    windows never added -- history is observed truth,
    not invented order. No focused and no survivors =
    no mru line (honest empty history).
    Start recent/frequent (2026-12-24): prior_recent
    is the previous publish's (app-id, uses) history
    most-recent-first, prior_groups its top-window
    groups (None = bootstrap, already-running counts
    once). A start=1 catalog app whose top window
    newly appears moves to front, uses+1 saturating
    9999; still-running never recounts, close and
    reappear recounts, cap 16, catalog-shrink drops.
    No observed app = no recent line.
    Drag-reorder task order (2026-12-24):
    prior_task_order is the previous publish's
    user-dragged button order; survivors still
    present as top windows keep relative order,
    closed windows drop, new windows are never
    added here (they paint after the stored
    order until a drag names the full order).
    No survivors = no task-order line.
    Guest-applied order (2026-12-25 weave): a
    task-order line in guest_records is the order
    the guest agent applied from the drained host
    intent; it wins over prior_task_order (latest
    truth both faces paint, never the stale host
    file), survivors filtered the same way.
    Duplicate/malformed guest line refuses whole."""
    _binding, refusal = _binding_refusal(guest_records, armed)
    if refusal: raise ValueError(refusal)
    # svc89 route-badge presenter lines (2026-12-24):
    # agreed launch-route truth from the seat consumer
    # rides guest_records; pull badges out before the
    # svc86 merge (not a guest window verb). Malformed/
    # duplicate/wrong-mode badge refuses whole; a badge
    # whose app left the catalog or whose side was
    # withdrawn is dropped -- refusal clears paint
    # (catalog-shrink precedent), never a guessed side.
    badge_recs = [r for r in guest_records
                  if r.startswith('route-badge|')]
    guest_records = [r for r in guest_records
                     if not r.startswith('route-badge|')]
    # Guest-applied task-order line rides guest_records
    # the same way (not a svc86 merge verb); shape
    # mirrors plasma parse_state task-order exact.
    order_recs = [r for r in guest_records
                  if r.startswith('task-order|')
                  or r == 'task-order']
    guest_records = [r for r in guest_records
                     if r not in order_recs]
    guest_task_order = None
    if len(order_recs) > 1:
        raise ValueError('duplicate-task-order '
                         + order_recs[1])
    if order_recs:
        ids = order_recs[0].split('|')[1:]
        if not ids or len(ids) > 128 \
                or len(set(ids)) != len(ids) \
                or any(not (x.startswith('linux:')
                            or x.startswith('hwnd:'))
                       or len(x) > 64 or x != x.strip()
                       for x in ids):
            raise ValueError('bad-task-order '
                             + order_recs[0])
        guest_task_order = ids
    linux = weston_nest.kwin_to_records(kwin_windows)
    merged = weston_nest.merge_records(list(guest_records), linux)
    lines = [r for r in merged if not r.startswith('win-remove|')]
    # svc88 catalog: validated + deduped whole, bad record refuses
    # the whole state publish (old bar untouched).
    apps = catalog.merge(catalog.parse_records(catalog_records))
    lines += [catalog.to_line(a) for a in apps]
    modes = {'host': 'instant-local', 'guest': 'warm-guest'}
    badges = {}
    for r in badge_recs:
        p = r.split('|')
        if len(p) != 4 or p[2] not in modes \
                or p[3] != modes[p[2]] \
                or not re.match(r'^[a-z0-9][a-z0-9._-]*$',
                                p[1]) or len(p[1]) > 64:
            raise ValueError('bad-route-badge ' + r)
        if p[1] in badges:
            raise ValueError('duplicate-route-badge ' + p[1])
        badges[p[1]] = r
    by_id = {a['id']: a for a in apps}
    for app_id in sorted(badges):
        side = badges[app_id].split('|')[2]
        if app_id in by_id and side in by_id[app_id]['sides']:
            lines.append(badges[app_id])
    # rt-publish associations ride the same state; parse_state
    # refuses an enabled assoc naming no painted app, whole.
    lines += [publish_bridge.assoc_line(a) for a in
              publish_bridge.parse_assoc_records(assoc_records)]
    # Alt-Tab mru from observed focus + prior history.
    probe = plasma_shell.parse_state('\n'.join(lines) + '\n')
    top_ids = {w['id'] for w in probe['windows']
               if w.get('kind', 'top') == 'top'}
    current = None
    for w in probe['windows']:
        if w['focused']:
            current = w['id'] if w.get('kind', 'top') == 'top' \
                else w.get('owner')
    mru = ([current] if current in top_ids else []) + \
        [x for x in prior_mru
         if x in top_ids and x != current]
    # Prior history is caller/file truth: dup/bad ids in
    # it refuse via parse_state on the final text whole.
    if mru:
        lines.append('mru|' + '|'.join(mru))
    # Start recent/frequent from observed appearances.
    start_ids = {a['id'] for a in probe['apps'] if a['start']}
    recent = [(r[0], r[1]) for r in prior_recent
              if r[0] in start_ids]
    running = []
    for w in probe['windows']:
        if w.get('kind', 'top') == 'top' \
           and w['group'] in start_ids \
           and w['group'] not in running:
            running.append(w['group'])
    prior_g = set() if prior_groups is None \
        else set(prior_groups)
    # Same-publish appearances keep window order at
    # the front as one batch (no invented sub-order).
    appeared = []
    for gid in running:
        if gid in prior_g:
            continue
        uses = 1
        for rid, u in recent:
            if rid == gid:
                uses = min(9999, u + 1)
        appeared.append((gid, uses))
    if appeared:
        new_ids = {r[0] for r in appeared}
        recent = appeared + [r for r in recent
                             if r[0] not in new_ids]
    recent = recent[:16]
    if recent:
        lines.append('recent|' + '|'.join(
            '%s:%d' % r for r in recent))
    # Drag-reorder order truth carried forward;
    # guest-applied order wins over the prior file.
    chosen_order = guest_task_order \
        if guest_task_order is not None \
        else prior_task_order
    task_order = [x for x in chosen_order
                  if x in top_ids]
    if task_order:
        lines.append('task-order|' + '|'.join(task_order))
    lines.append('guest|awake' if guest_awake else 'guest|asleep')
    lines.append('established=false')
    text = '\n'.join(lines) + '\n'
    plasma_shell.parse_state(text)  # validate before publishing
    return text

def _publish(path, text):
    """Atomic publish of prebuilt state text: tmp in same dir +
    os.replace. Caller validated; refusal before this point keeps
    the old state file untouched (no partial bar)."""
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

def _prior_state(path):
    """History carried across publishes from the state
    file already at path: (mru ids, recent (id, uses)
    pairs, top-window groups, task-order ids).
    Absent file = bootstrap ((), (), None, ()); a
    present but corrupt state file refuses whole
    (old file untouched, no history silently
    dropped or invented)."""
    if not os.path.isfile(path):
        return (), (), None, ()
    with open(path) as f:
        st = plasma_shell.parse_state(f.read())
    return (tuple(st['mru']),
            tuple((r['id'], r['uses'])
                  for r in st['recent']),
            tuple(w['group'] for w in st['windows']
                  if w.get('kind', 'top') == 'top'),
            tuple(st['task_order']))

def _prior_mru(path):
    return _prior_state(path)[0]

def write_state(path, guest_records, kwin_windows, guest_awake,
                catalog_records=(), armed=None, assoc_records=()):
    """Build + atomic publish. On refusal the old state file is
    untouched exact (fail closed, no partial bar)."""
    pm, pr, pg, po = _prior_state(path)
    return _publish(path, build_state(guest_records, kwin_windows,
                                      guest_awake, catalog_records,
                                      armed=armed,
                                      assoc_records=assoc_records,
                                      prior_mru=pm,
                                      prior_recent=pr,
                                      prior_groups=pg,
                                      prior_task_order=po))

def _valid_sid(sid):
    # Mirror nk-logon valid_sid exactly.
    if not sid.startswith('S-1-'): return False
    groups = sid[4:].split('-')
    return len(groups) >= 2 and all(g.isdigit() for g in groups)

def _valid_profile(p):
    # Mirror nk-logon valid_profile exactly.
    return (bool(p) and len(p) <= 128 and p.strip() == p
            and all(0x20 <= ord(c) <= 0x7e and c != '|' for c in p))

def session_markers(state):
    """svc86 identity truth out of state tray markers (guest shell
    agent originates tray:identity/tray:profile/tray:start).
    Returns (markers|None, refusal|None): both None = markers
    absent, honest unbound; refusal = marker present but broken,
    fail closed whole, names mirror shell_session_binding.
    established is always False (membrane)."""
    tray = {t['id']: t['title'] for t in state['tray']}
    ident, profile = tray.get('tray:identity'), tray.get('tray:profile')
    if ident is None and profile is None:
        return None, None
    if ident is None:
        return None, 'refused missing-identity-marker'
    parsed = None
    if ident.startswith('sid=') and ' session=' in ident:
        sid, _, sess = ident[4:].partition(' session=')
        if (_valid_sid(sid) and sess.isdigit()
                and not (len(sess) > 1 and sess[0] == '0')
                and int(sess) >= 1):
            parsed = (sid, int(sess))
    if parsed is None:
        return None, 'refused malformed-identity-marker'
    if profile is None:
        return None, 'refused missing-profile-marker'
    if not _valid_profile(profile):
        return None, 'refused malformed-profile-marker'
    return {'sid': parsed[0], 'session': parsed[1],
            'profile': profile,
            'start': tray.get('tray:start') == 'Start',
            'established': False}, None

def _marker_line(markers, binding='unbound'):
    if markers is None:
        return 'session|unbound binding=unbound established=false'
    return ('session|sid=%s|session=%d|profile=%s|start=%d '
            'binding=%s established=false'
            % (markers['sid'], markers['session'],
               markers['profile'], 1 if markers['start'] else 0,
               binding))

def _host_settings_lines(token):
    """Host settings token -> sink lines: token plus
    would-run argv (host-datetime) or the exact
    plasmoid-configure surface descriptor (taskbar:
    tasks applet config dialog, opened in-widget by
    the internal configure action). Nothing launches
    from the sink, same as svc89 launch split; no
    svc86 guest intent either way."""
    argv = plasma_shell.host_settings_argv(token)
    if isinstance(argv, str):
        return [token, argv]
    return [token, 'argv ' + json.dumps(argv)]

def sink(state_text, click_record, session=None, armed=None):
    """Widget click record -> action lines for owning side.
    Shapes widgets emit: 'click <id> route=...', 'start route=...',
    'tray-click|<id>', 'task <restore|minimize|maximize|close> <id> route=...',
    'task-new-instance <id> route=...'. Re-validated against current state: stale
    refused, route recomputed here, widget claim never trusted.
    Every accepted record carries the svc86 session marker line
    (SID/session/profile/Start, established=false) sourced from
    state, or 'session|unbound' when the guest agent has not
    originated markers -- never fake established. Broken markers
    refuse whole; a caller-supplied armed session (svc82 shape
    {'session_id','profile_ref'}) with absent markers or a
    session-number mismatch also refuses whole. Armed tuple
    (sid, session, profile) consults the binding gate first:
    partial/missing/mismatch refuses whole, nothing routed;
    match labels binding=bound, no armed record labels
    binding=unbound, established=false always."""
    state = plasma_shell.parse_state(state_text)
    records = [_tray_record(t) for t in state['tray']]
    binding, refusal = _binding_refusal(records, armed)
    if refusal: return [refusal]
    markers, refusal = session_markers(state)
    if refusal: return [refusal]
    if session is not None:
        if markers is None:
            return ['refused missing-identity-marker']
        if str(session.get('session_id')) != str(markers['session']):
            return ['refused session-mismatch armed=%s marker=%d'
                    % (session.get('session_id'), markers['session'])]
    mline = _marker_line(markers, binding)
    rec = click_record.strip()
    if rec.startswith('click '):
        rid = rec.split()[1] if len(rec.split()) > 1 else ''
        route = plasma_shell.click_route(state, rid)
        if route.startswith('refused'): return [route]
        # Task-button toggle: recomputed route is the
        # task-minimize record even when the widget sent
        # a plain click claim -- route it as minimize
        # (guest svc86 task-minimize kind 5 / linux KWin
        # minimize script), never as focus/raise.
        if route.startswith('task minimize '):
            if rid.startswith('linux:'):
                internal = rid[len('linux:'):]
                return [route, mline, 'kwin-minimize-script',
                        weston_nest.KWIN_MINIMIZE_SCRIPT
                        % internal]
            return [route, mline, f'svc86 task-minimize|{rid}']
        if rid.startswith('linux:'):
            internal = rid[len('linux:'):]
            return [route, mline, 'kwin-raise-script',
                    weston_nest.KWIN_RAISE_SCRIPT % internal]
        # Modal redirect: intent targets the modal, the
        # owner never receives focus (seat re-checks).
        target = plasma_shell.modal_target(state, rid)
        if target is None: return ['refused modal-cycle']
        return [route, mline, f'svc86-click|{target}']
    if rec.startswith('task '):
        # Classic task-button menu (Restore/Minimize/
        # Maximize/Close): route recomputed exact,
        # widget claim never trusted. Linux actions emit
        # the KWin script for the owning side; guest
        # Restore/Minimize/Maximize/Close emit host-
        # originated svc86 verbs task-restore/
        # task-minimize/task-maximize/task-close
        # (seat queues kind 13/5/12/6 intents, guest
        # min/max truth never faked host-side; click
        # coupling kind 4 stays the button-click path).
        parts = rec.split()
        action = parts[1] if len(parts) > 1 else ''
        rid = parts[2] if len(parts) > 2 else ''
        route = plasma_shell.task_menu_route(state, rid,
                                             action)
        if route.startswith('refused'): return [route]
        if action in ('pin','unpin'):
            # Task-button Pin/Unpin expands to the
            # existing svc86 pin|/unpin| intent (guest
            # kind 14/15); app recomputed from the
            # window group in the route, widget claim
            # never trusted, linux window included.
            app = route.rsplit('app=', 1)[1]
            return [route, mline, f'svc86 {action}|{app}']
        if rid.startswith('linux:'):
            internal = rid[len('linux:'):]
            script = {'minimize':
                          weston_nest.KWIN_MINIMIZE_SCRIPT,
                      'maximize':
                          weston_nest.KWIN_MAXIMIZE_SCRIPT,
                      'restore':
                          weston_nest.KWIN_RESTORE_SCRIPT,
                      'close':
                          weston_nest.KWIN_CLOSE_SCRIPT}[action]
            return [route, mline,
                    'kwin-%s-script' % action,
                    script % internal]
        return [route, mline,
                f'svc86 task-{action}|{rid}']
    if rec.startswith('task-new-instance '):
        # Task-button middle-click / Shift-click: route
        # recomputed exact, widget claim never trusted.
        # Guest emits the existing svc86 launch intent
        # (kind 11; guest .lnk registry is authority for
        # the exe path, unknown app id refuses guest-side
        # whole). Linux rides svc89 launch split explicit
        # host (catalog decides, stale app refuses whole,
        # intent + would-run argv only, nothing launches
        # from the sink).
        parts = rec.split()
        rid = parts[1] if len(parts) > 1 else ''
        route = plasma_shell.task_new_instance_route(
            state, rid)
        if route.startswith('refused'): return [route]
        app = route.rsplit('app=', 1)[1]
        if not rid.startswith('linux:'):
            return [route, mline,
                    f'svc86 launch|{app}|guest']
        d = launch_split.decide(state['apps'], app,
                                'host',
                                state['guest_awake'],
                                session)
        if not d['ok']:
            return [d['refused']]
        return [route, mline,
                launch_split.intent_line(d),
                'argv ' + json.dumps(
                    launch_split.argv_for(d))]
    if rec.startswith('dismiss '):
        rid = rec.split()[1] if len(rec.split()) > 1 else ''
        route = plasma_shell.dismiss_route(state, rid)
        if route.startswith('refused'): return [route]
        return [route, mline, f'svc86 dismiss|{rid}']
    if rec.startswith('clock-click'):
        # Tray clock click (2026-12-24): host calendar
        # flyout toggle. Record shape exact
        # 'clock-click route=host-calendar open=0|1'
        # (plasma_shell.clock_route); anything else
        # refuses whole bad-clock-record, never a
        # guessed toggle. Route recomputed from state
        # + validated open claim (open is widget-local
        # popup truth); host-calendar only, no svc86
        # guest intent -- host clock/calendar truth,
        # works guest awake or asleep.
        parts = rec.split()
        if (len(parts) != 3 or parts[0] != 'clock-click'
                or parts[1] != 'route=host-calendar'
                or parts[2] not in ('open=0', 'open=1')):
            return [f'refused bad-clock-record {rec}']
        route = plasma_shell.clock_route(
            state, parts[2] == 'open=1')
        return [route, mline, 'host-calendar']
    if rec.startswith('clock-context'):
        # Clock right-click (2026-12-24): classic
        # taskbar context menu toggle, host truth.
        # Shape exact 'clock-context
        # route=host-taskbar-menu open=0|1'
        # (plasma_shell.clock_context_route); anything
        # else refuses whole bad-clock-record. Route
        # recomputed from validated open claim;
        # host-taskbar-menu only, no svc86 guest
        # intent, works guest awake or asleep.
        parts = rec.split()
        if (len(parts) != 3 or parts[0] != 'clock-context'
                or parts[1] != 'route=host-taskbar-menu'
                or parts[2] not in ('open=0', 'open=1')):
            return [f'refused bad-clock-record {rec}']
        route = plasma_shell.clock_context_route(
            state, parts[2] == 'open=1')
        return [route, mline, 'host-taskbar-menu']
    if rec.startswith('clock-menu '):
        # Clock-menu entry (Adjust date/time / Taskbar
        # settings): shape exact 'clock-menu <action>
        # route=host-datetime|host-taskbar-settings',
        # route recomputed, widget claim never trusted
        # (mismatch refuses bad-clock-record whole,
        # marker/bad action refuses exact from
        # plasma_shell.clock_menu_route). Host token
        # only, no svc86 guest intent faked -- host
        # settings surface is the owning side.
        parts = rec.split()
        if len(parts) != 3:
            return [f'refused bad-clock-record {rec}']
        route = plasma_shell.clock_menu_route(
            state, parts[1])
        if route.startswith('refused'):
            return [route]
        if rec != route:
            return [f'refused bad-clock-record {rec}']
        return [route, mline] + _host_settings_lines(
            route.rsplit('route=', 1)[1])
    if rec.startswith('taskbar-context'):
        # Taskbar empty-area right-click (2026-12-24):
        # classic menu toggle, host truth. Shape exact
        # 'taskbar-context route=host-taskbar-menu
        # open=0|1'; anything else refuses whole
        # bad-taskbar-record. No svc86 guest intent.
        parts = rec.split()
        if (len(parts) != 3
                or parts[0] != 'taskbar-context'
                or parts[1] != 'route=host-taskbar-menu'
                or parts[2] not in ('open=0', 'open=1')):
            return [f'refused bad-taskbar-record {rec}']
        route = plasma_shell.taskbar_context_route(
            state, parts[2] == 'open=1')
        return [route, mline, 'host-taskbar-menu']
    if rec.startswith('taskbar-menu '):
        # Taskbar-menu entry: Show the desktop /
        # Taskbar settings only (backed entries; no
        # Cascade/Tile/Task Manager truth yet). Route
        # recomputed exact incl. show-desktop target
        # list -- stale/mismatched widget claim refuses
        # bad-taskbar-record whole, marker/bad action
        # refuses exact from plasma_shell. Show desktop
        # expands to existing verbs only: guest svc86
        # task-minimize per guest target, KWin minimize
        # script per linux target; settings is the host
        # token only, no guest intent leaked.
        parts = rec.split()
        if len(parts) not in (3, 4):
            return [f'refused bad-taskbar-record {rec}']
        route = plasma_shell.taskbar_menu_route(
            state, parts[1])
        if route.startswith('refused'):
            return [route]
        if rec != route:
            return [f'refused bad-taskbar-record {rec}']
        if parts[1] == 'taskbar-settings':
            return [route, mline] + _host_settings_lines(
                'host-taskbar-settings')
        out = [route, mline]
        for rid in plasma_shell.show_desktop_targets(
                state):
            if rid.startswith('linux:'):
                out.append('kwin-minimize-script')
                out.append(
                    weston_nest.KWIN_MINIMIZE_SCRIPT
                    % rid[len('linux:'):])
            else:
                out.append(f'svc86 task-minimize|{rid}')
        return out
    if rec.startswith('task-reorder'):
        # Drag-reorder task buttons (2026-12-24):
        # shape exact 'task-reorder <id> index=<n>
        # route=seat-task-order order=[<id>,...]'
        # (plasma_shell.task_reorder_route over the
        # painted task_buttons order); index claim
        # parsed canonical, route/order recomputed
        # exact -- stale/mismatched claim refuses
        # bad-task-order-record whole, widget claim
        # never trusted. Expansion is the seat
        # record line itself ('task-order|...') for
        # persist_task_order to write back into the
        # state file atomic; no svc86 guest verb is
        # faked, sink_to_seat sends no click.
        parts = rec.split()
        index = None
        if len(parts) >= 3 and parts[2].startswith('index='):
            s = parts[2][len('index='):]
            if s.isdigit() and not (len(s) > 1 and s[0] == '0'):
                index = int(s)
        if len(parts) != 5 or index is None:
            return [f'refused bad-task-order-record {rec}']
        route = plasma_shell.task_reorder_route(
            state, parts[1], index)
        if route.startswith('refused'):
            return [route]
        if rec != route:
            return [f'refused bad-task-order-record {rec}']
        order = route.split('order=[', 1)[1][:-1]
        return [route, mline,
                'task-order|' + order.replace(',', '|')]
    if rec.startswith('alt-tab'):
        # Alt-Tab commit (2026-12-24): shape exact
        # 'alt-tab steps=<n> target=<id> route=...'
        # (plasma_shell.alt_tab_route over the mru
        # focus history both sides paint into);
        # steps claim parsed canonical, route/target
        # recomputed exact -- stale/mismatched claim
        # refuses bad-alt-tab-record whole, widget
        # claim never trusted. Expansion is the
        # existing focus path only: guest svc86-click
        # to the modal target when one blocks, linux
        # KWin raise script; no new guest verb, the
        # toggle-minimize path never fires (target is
        # never current, refused in the route).
        parts = rec.split()
        steps = None
        if len(parts) >= 2 and parts[1].startswith('steps='):
            s = parts[1][len('steps='):]
            if s.isdigit() and not (len(s) > 1 and s[0] == '0'):
                steps = int(s)
        if steps is None:
            return [f'refused bad-alt-tab-record {rec}']
        route = plasma_shell.alt_tab_route(state, steps)
        if route.startswith('refused'):
            return [route]
        if rec != route:
            return [f'refused bad-alt-tab-record {rec}']
        target = route.split('target=', 1)[1].split()[0]
        if target.startswith('linux:'):
            internal = target[len('linux:'):]
            return [route, mline, 'kwin-raise-script',
                    weston_nest.KWIN_RAISE_SCRIPT % internal]
        modal = plasma_shell.modal_target(state, target)
        if modal is None: return ['refused modal-cycle']
        return [route, mline, f'svc86-click|{modal}']
    if rec.startswith('start'):
        route = plasma_shell.start_route(state)
        out = [route, mline, 'host-menu']
        if state['guest_awake']: out.append('svc86 tray-click|tray:start')
        else: out.append('power-on-available')
        return out
    if rec.startswith('toast-click|'):
        # Toast click-through (2026-12-24): route
        # recomputed exact (raise-only, focused owner
        # never toggle-minimizes, modal child takes
        # it, minimized restores), widget claim never
        # trusted. Expansion is the existing focus
        # path only: guest svc86-click to the modal
        # target, linux KWin raise script; plus the
        # toast-remove seat line persist_toast_remove
        # writes back (click dismisses, Windows
        # shape). Stale toast/owner refuses whole,
        # nothing raised, toast stays painted.
        tid = rec[len('toast-click|'):].split()[0] \
            if rec[len('toast-click|'):] else ''
        route = plasma_shell.toast_click_route(state, tid)
        if route.startswith('refused'): return [route]
        owner = route.split('owner=', 1)[1].split()[0]
        if owner.startswith('linux:'):
            return [route, mline, 'kwin-raise-script',
                    weston_nest.KWIN_RAISE_SCRIPT
                    % owner[len('linux:'):],
                    f'toast-remove|{tid}']
        target = plasma_shell.modal_target(state, owner)
        if target is None: return ['refused modal-cycle']
        return [route, mline, f'svc86-click|{target}',
                f'toast-remove|{tid}']
    if rec.startswith('toast-dismiss|'):
        # Toast close: dismiss without raising, no
        # svc86 guest verb faked -- expansion is the
        # toast-remove seat line only, persisted
        # into the state file by persist_toast_remove.
        tid = rec[len('toast-dismiss|'):].split()[0] \
            if rec[len('toast-dismiss|'):] else ''
        route = plasma_shell.toast_dismiss_route(state, tid)
        if route.startswith('refused'): return [route]
        return [route, mline, f'toast-remove|{tid}']
    if rec.startswith('tray-click|'):
        tid = rec[len('tray-click|'):].split()[0] if rec[len('tray-click|'):] else ''
        route = plasma_shell.tray_click(state, tid)
        if route.startswith('refused'): return [route]
        return [route, mline, f'svc86 tray-click|{tid}']
    if rec.startswith('tray-context|'):
        tid = rec[len('tray-context|'):].split()[0] if rec[len('tray-context|'):] else ''
        route = plasma_shell.tray_context(state, tid)
        if route.startswith('refused'): return [route]
        return [route, mline, f'svc86 tray-context|{tid}']
    if rec.startswith('tray-dblclick|'):
        tid = rec[len('tray-dblclick|'):].split()[0] if rec[len('tray-dblclick|'):] else ''
        route = plasma_shell.tray_dblclick(state, tid)
        if route.startswith('refused'): return [route]
        return [route, mline, f'svc86 tray-dblclick|{tid}']
    if rec.startswith('tray-middleclick|'):
        tid = rec[len('tray-middleclick|'):].split()[0] if rec[len('tray-middleclick|'):] else ''
        route = plasma_shell.tray_middleclick(state, tid)
        if route.startswith('refused'): return [route]
        return [route, mline, f'svc86 tray-middleclick|{tid}']
    if rec.startswith('jump '):
        # Jump List click (2026-12-24): shape exact
        # 'jump <app> <section> <order> route=guest-jump',
        # route recomputed from state (markers/stale/
        # asleep), widget claim never trusted and no
        # target ever carried -- guest kind 16 looks
        # the key up in its originated truth. Emits
        # svc86 jump|<app>|<section>|<order> intent.
        parts = rec.split()
        if len(parts) != 5 or parts[4] != 'route=guest-jump' \
                or not parts[3].isdigit() \
                or (len(parts[3]) > 1
                    and parts[3][0] == '0'):
            return [f'refused bad-jump-record {rec}']
        route = plasma_shell.jump_route(
            state, parts[1], parts[2], int(parts[3]))
        if route.startswith('refused'):
            return [route]
        if rec != route:
            return [f'refused bad-jump-record {rec}']
        return [route, mline,
                f"svc86 jump|{parts[1].lower()}"
                f"|{parts[2]}|{parts[3]}"]
    if rec.startswith('pin ') or rec.startswith('unpin '):
        # Pin/unpin intent (2026-12-24): shape exact
        # 'pin <id>' / 'unpin <id>', route recomputed
        # from state (catalog/guest side/awake/
        # markers/already-or-not pinned), widget
        # claim never trusted. Emits svc86 pin|/
        # unpin| intent for the guest arm (kind
        # 14/15); pinned state itself stays guest
        # truth, re-originated pin-add/pin-remove.
        parts = rec.split()
        if len(parts) != 2:
            return [f'refused bad-pin-record {rec}']
        route = (plasma_shell.pin_route(state, parts[1])
                 if parts[0] == 'pin'
                 else plasma_shell.unpin_route(
                     state, parts[1]))
        if route.startswith('refused'):
            return [route]
        if rec != route:
            return [f'refused bad-pin-record {rec}']
        return [route, mline,
                f"svc86 {parts[0]}|{parts[1].lower()}"]
    if rec.startswith('launch '):
        # svc89 launch split: decision + would-run argv, never an
        # actual launch from the sink. Explicit side= is the
        # right-click choice (Open here / Open in guest);
        # absent side is auto/preferred. Record shape exact:
        # 'launch <id>' or 'launch <id> side=<side>' -- extra
        # tokens / duplicate side refuse whole, widget claim
        # never trusted. Markers are session truth, not apps.
        # Guest decision also emits the svc86 intent line
        # sink_to_seat forwards ('launch|<id>|guest', guest
        # kind 11; host decision stays host, no seat line).
        # App id over the svc86 id cap refuses guest whole
        # here, never a truncated intent.
        parts = rec.split()
        if len(parts) not in (2, 3) or (len(parts) == 3
                and not parts[2].startswith('side=')):
            return [f'refused bad-launch-record {rec}']
        if parts[1] in plasma_shell.MENU_MARKERS:
            return [f'refused marker-app {parts[1]}']
        side = parts[2][5:] if len(parts) == 3 else 'auto'
        d = launch_split.decide(state['apps'], parts[1],
                                side, state['guest_awake'], session)
        if not d['ok']:
            return [d['refused']]
        if d['side'] == 'guest' and len(d['id']) > 64:
            return [f"refused field-too-long {d['id']}"]
        out = [launch_split.intent_line(d), mline,
               'argv ' + json.dumps(launch_split.argv_for(d))]
        if d['side'] == 'guest':
            out.append(f"svc86 launch|{d['id']}|guest")
        return out
    if rec.startswith('open-file '):
        # Double-click: rt-publish association in state resolves
        # the file to its published app (priority/disabled/
        # unknown rules as-is), then svc89 launch split decides
        # side. Trailing side= is the right-click choice; the
        # file path itself may contain spaces. Nothing launches:
        # intent + would-run argv only, file carried on its own
        # line (svc89 intent has no file field yet, exact limit).
        rest = rec[len('open-file '):]
        side = 'auto'
        m = re.search(r' side=(auto|local|host|guest)$', rest)
        if m:
            side, rest = m.group(1), rest[:m.start()]
        if not state['assocs']:
            return ['refused no-associations']
        r = publish_bridge.resolve_assoc(state['assocs'], rest)
        if not r['ok']:
            return [r['refused']]
        d = launch_split.decide(state['apps'], r['id'], side,
                                state['guest_awake'], session)
        if not d['ok']:
            return [d['refused']]
        argv = launch_split.argv_for(d)
        if d['side'] == 'host':
            argv = argv + ['--file', rest]
        return ['assoc|%s|%s|%s established=false'
                % (r['ext'], r['id'], r['mime']),
                launch_split.intent_line(d), mline,
                'file|' + rest,
                'argv ' + json.dumps(argv)]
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
        return [line, mline, 'argv ' + json.dumps(
            ['rt-profile-overlay', '--watch', line])]
    return [f'refused unknown-click {rec}']

def persist_task_order(path, click_record, session=None,
                       armed=None):
    """Accepted drag -> seat order truth in the state
    file (2026-12-24): run sink() over the file's
    current text; on accept, replace/insert the
    task-order line with the sink's recomputed
    order, validate the whole new text via
    parse_state, publish atomic (_publish). Refusal
    returns sink lines exact and leaves the file
    untouched -- the bar never paints an order the
    seat record does not carry. Writer carry in
    build_state then keeps it across republishes."""
    with open(path) as f:
        text = f.read()
    out = sink(text, click_record, session=session,
               armed=armed)
    if out[0].startswith('refused'):
        return out
    order_line = [l for l in out
                  if l.startswith('task-order|')]
    if len(order_line) != 1:
        return ['refused bad-task-order-record '
                + click_record.strip()]
    lines = [l for l in text.splitlines()
             if not l.startswith('task-order|')]
    gi = next((i for i, l in enumerate(lines)
               if l.startswith('guest|')), len(lines))
    lines.insert(gi, order_line[0])
    new_text = '\n'.join(lines) + '\n'
    plasma_shell.parse_state(new_text)  # validate whole
    _publish(path, new_text)
    return out

def persist_toast_remove(path, click_record, session=None,
                         armed=None):
    """Accepted toast click/dismiss -> toast gone
    from the state file (2026-12-24): run sink()
    over the file's current text; on accept, drop
    that toast-add line, validate the whole new
    text via parse_state, publish atomic. Refusal
    returns sink lines exact, file untouched --
    the stack never drops a toast the seat record
    still carries, and a refused click raises
    nothing and dismisses nothing."""
    with open(path) as f:
        text = f.read()
    out = sink(text, click_record, session=session,
               armed=armed)
    if out[0].startswith('refused'):
        return out
    rm = [l for l in out if l.startswith('toast-remove|')]
    if len(rm) != 1:
        return ['refused bad-toast-record '
                + click_record.strip()]
    tid = rm[0][len('toast-remove|'):]
    lines = [l for l in text.splitlines()
             if not l.startswith('toast-add|' + tid + '|')]
    new_text = '\n'.join(lines) + '\n'
    plasma_shell.parse_state(new_text)  # validate whole
    _publish(path, new_text)
    return out

# --- seat transport: writer input + sink output over svc86 ---
# Relevance plain: seat ring owns shared truth both sides paint
# into; one root/session/shell/profile. Until now the writer ate
# stdin lines and the sink printed svc86 intents nobody sent, so
# guest identity/window truth could not reach the live bar and a
# bar click could not reach the guest. This glues the existing
# vmci-seat wire as-is (frame: service u32 LE + payload_len u32
# LE + payload; reply body status i32 LE + data; svc86 payload
# version u32=1 + record verbatim; 24-byte result header +
# render text, established field pinned 0) -- mirror of
# vmci-seat encode_shell_request/parse_shell_result/SeatClient
# ::call, no new service, no donor code touched. Membrane:
# loopback stub seat proves the wire in container only;
# established=false always, no PC/VM/guest run (exact yes only).
SVC_SHELL = 86
SHELL_VERSION = 1
SHELL_MAX = 4096
SHELL_HDR_SIZE = 24
SHELL_MAX_WINS = 128
SHELL_MAX_TRAY = 64
MAX_FRAME = 65536 + 1024
STATUS_OK = 0

class SeatRefused(ValueError):
    """Seat refusal/transport failure, exact name, fail closed.
    str() starts 'refused seat-...' so CLI/sink share one shape."""

def encode_shell_request(record):
    """Mirror vmci-seat encode_shell_request: None = cannot ride
    the wire (empty, oversize, non-printable-ASCII)."""
    if (not record or len(record) + 4 > SHELL_MAX
            or not all(0x20 <= ord(c) <= 0x7e for c in record)):
        return None
    return struct.pack('<I', SHELL_VERSION) + record.encode('ascii')

def parse_shell_result(data):
    """Mirror vmci-seat parse_shell_result exactly: header must
    agree with render, established=true is a lie, accepted and
    refusal text must not mix. None = malformed/lying reply."""
    if len(data) < SHELL_HDR_SIZE:
        return None
    f = struct.unpack('<6I', data[:SHELL_HDR_SIZE])
    if (f[0] != SHELL_VERSION or f[1] > 1 or f[4] != 0
            or f[2] > SHELL_MAX_WINS or f[3] > SHELL_MAX_TRAY
            or len(data) != SHELL_HDR_SIZE + f[5]):
        return None
    try:
        text = data[SHELL_HDR_SIZE:].decode('utf-8')
    except UnicodeDecodeError:
        return None
    if ('shell established=false' not in text
            or 'membrane records only' not in text
            or 'guest shell agent may originate records' not in text):
        return None
    accepted = f[1] == 1
    if accepted and ('shell verb=' not in text
                     or 'shell refusal' in text):
        return None
    if not accepted and ('shell refusal: ' not in text
                         or 'shell verb=' in text):
        return None
    m = re.search(r'^shell wins=(\d+) tray=(\d+) refused=',
                  text, re.M)
    if not m or int(m.group(1)) != f[2] or int(m.group(2)) != f[3]:
        return None
    return {'accepted': accepted, 'wins': f[2], 'tray': f[3],
            'established': False, 'text': text}

def _recv_exact(sock, n):
    buf = b''
    while len(buf) < n:
        chunk = sock.recv(n - len(buf))
        if not chunk:
            raise SeatRefused('refused seat-eof')
        buf += chunk
    return buf

def seat_shell(sock, record):
    """One svc86 record over an open seat stream -> result dict.
    Transport/status/malformed/lying reply raises SeatRefused
    whole; accepted=false is a real answer returned as-is,
    caller must treat guest truth as unchanged."""
    payload = encode_shell_request(record)
    if payload is None:
        raise SeatRefused('refused seat-bad-record')
    try:
        sock.sendall(struct.pack('<II', SVC_SHELL, len(payload))
                     + payload)
        service, length = struct.unpack(
            '<II', _recv_exact(sock, 8))
        if service != SVC_SHELL:
            raise SeatRefused(
                'refused seat-service-mismatch want=86 got=%d'
                % service)
        if length > MAX_FRAME:
            raise SeatRefused('refused seat-oversize-frame')
        body = _recv_exact(sock, length) if length else b''
    except SeatRefused:
        raise
    except OSError as e:
        raise SeatRefused('refused seat-unreachable %s'
                          % (e.strerror or e))
    if len(body) < 4:
        raise SeatRefused('refused seat-malformed-reply')
    status = struct.unpack('<i', body[:4])[0]
    if status != STATUS_OK:
        raise SeatRefused('refused seat-status=0x%08x'
                          % (status & 0xffffffff))
    result = parse_shell_result(body[4:])
    if result is None:
        raise SeatRefused('refused seat-malformed-reply')
    return result

def connect_seat(addr, timeout=2.0):
    """host:port -> seat stream (loopback stub in container;
    real guest seat only behind Mikal exact yes)."""
    host, sep, port = addr.rpartition(':')
    if not sep or not host or not port.isdigit():
        raise SeatRefused('refused seat-bad-addr %s' % addr)
    try:
        return socket.create_connection((host, int(port)),
                                        timeout=timeout)
    except OSError as e:
        raise SeatRefused('refused seat-unreachable %s'
                          % (e.strerror or e))

_WIN_SNAP = re.compile(
    r'^win (\S+) group=(.*) title=(.*) focused=([01]) '
    r'surface=(\d+)(?: owner=(\S+) kind=(owned|popup))?'
    r'( modal=1)?(?: geom=(-?\d+,-?\d+,\d+,\d+))?'
    r'( grab=1)?( min=1)?( max=1)?( flash=1)?'
    r'( hidden=1)?(?: icon=(\S+))?(?: tooltip=(.*))?$')
# Snapshot tray line: tip may carry spaces; hidden=1 /
# icon=<ref> / px=<16:hex> / tooltip=<text> are seat
# suffixes only as exact trailing tokens in that
# order (2026-12-24 tray hidden/overflow + icon-ref
# + px pixels + tooltip; tooltip last, greedy to
# end-of-line so its spaces ride exact). A tip
# literally ending ' hidden=1', ' icon=x', ' px=x'
# or ' tooltip=x' reads as suffix -- same shape as
# win hidden=1/icon=, labelled exact.
_TRAY_SNAP = re.compile(
    r'^tray (\S+) tip=(.*?)( hidden=1)?'
    r'(?: icon=(\S+))?(?: px=(\S+))?'
    r'(?: tooltip=(.*))?$')

def _tray_record(t):
    """State tray entry -> svc86-shaped record, hidden
    + icon + px + tooltip truth carried trailing when
    set (markers never: parse_state refuses marker
    icon/px/tooltip whole)."""
    rec = 'tray-add|%s|%s' % (t['id'], t['title'])
    if t.get('hidden'): rec += '|hidden:1'
    if t.get('icon') and t['icon'] != '-':
        rec += '|icon:%s' % t['icon']
    if t.get('px') and t['px'] != '-':
        rec += '|px:%s' % t['px']
    if t.get('tooltip') and t['tooltip'] != '-':
        rec += '|tooltip:%s' % t['tooltip']
    return rec

def _parse_binding_line(line):
    """One `shell binding state=...` snapshot line ->
    ('unarmed',) | ('armed-record-incomplete', session) |
    ('armed', sid, session, profile). Malformed refuses
    whole (seat-bad-snapshot), established=false pinned."""
    if line == 'shell binding state=unarmed established=false':
        return ('unarmed',)
    m = re.match(r'^shell binding state=armed-record-incomplete '
                 r'session=([0-9]+) established=false$', line)
    if m:
        sess = m.group(1)
        if int(sess) < 1 or (len(sess) > 1 and sess[0] == '0'):
            raise ValueError('refused seat-bad-snapshot')
        return ('armed-record-incomplete', int(sess))
    prefix = 'shell binding state=armed sid='
    suffix = ' established=false'
    if line.startswith(prefix) and line.endswith(suffix):
        rest = line[len(prefix):-len(suffix)]
        sid, sep, rest = rest.partition(' session=')
        sess, sep2, prof = rest.partition(' profile=')
        if (sep and sep2 and _valid_sid(sid)
                and sess.isdigit() and int(sess) >= 1
                and not (len(sess) > 1 and sess[0] == '0')
                and _valid_profile(prof)):
            return ('armed', sid, int(sess), prof)
    raise ValueError('refused seat-bad-snapshot')

def snapshot_binding(text):
    """Seat-fetched armed record from a svc86 snapshot:
    None = no binding line (recorded/legacy snapshot, env
    copy is the labelled fallback); else _parse_binding_line
    tuple. Duplicate/malformed line refuses whole. Relevance
    plain: seat ring owns shared truth; armed truth comes
    from the seat's svc82 state, env copy cannot drift."""
    found = None
    for line in text.splitlines():
        if line.startswith('shell binding '):
            if found is not None:
                raise ValueError('refused seat-bad-snapshot')
            found = _parse_binding_line(line)
    return found

_ENV_SNAP = re.compile(
    r'^shell envelope (host|guest) epoch=([0-9]+) '
    r'lsn=([0-9]+) established=false$')

def _parse_envelope_line(line):
    """One `shell envelope ...` snapshot line ->
    (origin, epoch, lsn). Canonical nonzero decimal
    exact, mirror seat env grammar; malformed refuses
    whole (seat-bad-snapshot)."""
    m = _ENV_SNAP.match(line)
    if not m:
        raise ValueError('refused seat-bad-snapshot')
    epoch, lsn = m.group(2), m.group(3)
    for v in (epoch, lsn):
        if len(v) > 19 or int(v) < 1 or \
                (len(v) > 1 and v[0] == '0'):
            raise ValueError('refused seat-bad-snapshot')
    return m.group(1), int(epoch), int(lsn)

def snapshot_envelope(text):
    """Seat envelope truth from a svc86 snapshot ->
    {origin: (epoch, last accepted lsn)}. Absent origin
    = no enveloped record yet on that stream (legacy/
    fresh seat, labelled). Duplicate/malformed line
    refuses whole. Relevance plain: seat ring owns
    shared truth; the sink allocates its next host lsn
    from seat truth, never a local counter that drifts
    across sink restarts -- a replayed click then
    refuses duplicate-lsn at the seat, fail closed."""
    env = {}
    for line in text.splitlines():
        if line.startswith('shell envelope '):
            origin, epoch, lsn = _parse_envelope_line(line)
            if origin in env:
                raise ValueError('refused seat-bad-snapshot')
            env[origin] = (epoch, lsn)
    return env

def envelope_record(origin, epoch, lsn, record):
    """env|<origin>|<epoch>|<lsn>|<record> or None =
    cannot ride (bad origin/numbers, snapshot/nested
    env inner). Mirror seat grammar exact."""
    if (origin not in ('host', 'guest')
            or not isinstance(epoch, int)
            or isinstance(epoch, bool)
            or not isinstance(lsn, int)
            or isinstance(lsn, bool)
            or not 1 <= epoch < 10 ** 19
            or not 1 <= lsn < 10 ** 19
            or not record or record == 'snapshot'
            or record == 'env'
            or record.startswith('env|')):
        return None
    return 'env|%s|%d|%d|%s' % (origin, epoch, lsn, record)

def snapshot_records(text):
    """svc86 snapshot render -> guest records for build_state.
    Fail closed whole: unknown line, duplicate id, non-hwnd
    window, zero surface, count mismatch, or a group/title/tip
    carrying '|' (cannot ride svc86 grammar) refuse all --
    a torn snapshot paints nothing. Identity/profile/start
    tray markers ride through as tray-add records exact."""
    lines = text.splitlines()
    if not lines or lines[0] != 'shell verb=snapshot':
        raise ValueError('refused seat-bad-snapshot')
    records, win_ids, tray_ids = [], set(), set()
    pin_ids, seen_pinned = set(), False
    toast_seg, seen_toasts = None, False
    toast_lines = []
    jump_seg, seen_jumps = None, False
    jump_lines = []
    hidden_claims = {}
    counts = None
    seen_pending = seen_binding = False
    seen_envelope = set()
    for line in lines[1:]:
        if line.startswith('taskbar groups='):
            continue
        if line.startswith('pinned ['):
            # Pinned truth line (2026-12-24): order-
            # sorted id@order list after tray lines,
            # before focus-pending; absent = legacy
            # snapshot, no pins claimed. Malformed/
            # duplicate/out-of-order refuses whole.
            if seen_pinned or seen_pending or counts:
                raise ValueError('refused seat-bad-snapshot')
            seen_pinned = True
            m = re.match(r'^pinned \[(.*)\]$', line)
            if not m:
                raise ValueError('refused seat-bad-snapshot')
            seg = m.group(1)
            last = -1
            if seg:
                for item in seg.split(','):
                    mm = re.match(
                        r'^([a-z0-9][a-z0-9._-]*)@([0-9]+)$',
                        item)
                    if (not mm or len(mm.group(1)) > 64
                            or mm.group(1) in pin_ids
                            or (len(mm.group(2)) > 1
                                and mm.group(2)[0] == '0')
                            or int(mm.group(2)) >= 64
                            or int(mm.group(2)) <= last):
                        raise ValueError(
                            'refused seat-bad-snapshot')
                    last = int(mm.group(2))
                    pin_ids.add(mm.group(1))
                    records.append('pin-add|%s|%s'
                                   % (mm.group(1),
                                      mm.group(2)))
            continue
        if line.startswith('toasts ['):
            # Toast truth segment (2026-12-24 guest
            # toast origination): stack-order
            # toast:<slug>@<owner> list after pinned,
            # before focus-pending; absent = legacy
            # snapshot, no toasts claimed. Per-toast
            # title lines follow exact; segment/line
            # mismatch refuses whole below.
            if seen_toasts or seen_pending or counts:
                raise ValueError('refused seat-bad-snapshot')
            seen_toasts = True
            m = re.match(r'^toasts \[(.*)\]$', line)
            if not m:
                raise ValueError('refused seat-bad-snapshot')
            toast_seg = []
            seg = m.group(1)
            if seg:
                for item in seg.split(','):
                    mm = re.match(
                        r'^(toast:[a-z0-9][a-z0-9._-]*)'
                        r'@((?:linux|hwnd):[^@,]+)$', item)
                    if (not mm or len(mm.group(1)) > 64
                            or len(mm.group(2)) > 64
                            or mm.group(1) in
                            [t[0] for t in toast_seg]):
                        raise ValueError(
                            'refused seat-bad-snapshot')
                    toast_seg.append((mm.group(1),
                                      mm.group(2)))
            if len(toast_seg) > 8:
                raise ValueError('refused seat-bad-snapshot')
            continue
        if line.startswith('toast toast:'):
            # Per-toast title line exact, stack order;
            # title last so spaces ride exact.
            if not seen_toasts or seen_pending or counts:
                raise ValueError('refused seat-bad-snapshot')
            m = re.match(
                r'^toast (toast:[a-z0-9][a-z0-9._-]*) '
                r'owner=((?:linux|hwnd):\S+) '
                r'title=(.+)$', line)
            if not m:
                raise ValueError('refused seat-bad-snapshot')
            tid, owner, title = m.groups()
            if (len(title) > 128
                    or title != title.strip()
                    or '|' in title
                    or any(ord(c) < 32 for c in title)):
                raise ValueError('refused seat-bad-snapshot')
            toast_lines.append((tid, owner, title))
            continue
        if line.startswith('jumps ['):
            # Jump List segment (2026-12-24): key list
            # app:section:order in seat insertion
            # order after toast lines, before
            # focus-pending; absent = legacy snapshot,
            # no jumps claimed. Per-jump pipe lines
            # follow exact; mismatch refuses whole.
            if seen_jumps or seen_pending or counts:
                raise ValueError('refused seat-bad-snapshot')
            seen_jumps = True
            m = re.match(r'^jumps \[(.*)\]$', line)
            if not m:
                raise ValueError('refused seat-bad-snapshot')
            jump_seg = []
            seg = m.group(1)
            if seg:
                for item in seg.split(','):
                    mm = re.match(
                        r'^([a-z0-9][a-z0-9._-]*)'
                        r':(pinned|recent|task):([0-9]+)$',
                        item)
                    if (not mm or len(mm.group(1)) > 64
                            or (len(mm.group(3)) > 1
                                and mm.group(3)[0] == '0')
                            or int(mm.group(3)) >= 16
                            or (mm.group(1), mm.group(2),
                                int(mm.group(3)))
                            in jump_seg):
                        raise ValueError(
                            'refused seat-bad-snapshot')
                    jump_seg.append((mm.group(1),
                                     mm.group(2),
                                     int(mm.group(3))))
            if len(jump_seg) > 64:
                raise ValueError('refused seat-bad-snapshot')
            continue
        if line.startswith('jump '):
            # Per-jump line exact pipe grammar (label/
            # target spaces ride exact, '|' cannot):
            # jump <app>|<section>|<order>|<label>|<target>
            if not seen_jumps or seen_pending or counts:
                raise ValueError('refused seat-bad-snapshot')
            f = line[5:].split('|')
            if len(f) != 5:
                raise ValueError('refused seat-bad-snapshot')
            app, section, order, label, target = f
            if (len(app) > 64
                    or not re.match(
                        r'^[a-z0-9][a-z0-9._-]*$', app)
                    or section not in ('pinned',
                                       'recent', 'task')
                    or not order.isdigit()
                    or (len(order) > 1 and order[0] == '0')
                    or int(order) >= 16
                    or not label or len(label) > 128
                    or label != label.strip()
                    or any(ord(c) < 32 for c in label)
                    or not target or len(target) > 256
                    or target != target.strip()
                    or any(ord(c) < 32 for c in target)):
                raise ValueError('refused seat-bad-snapshot')
            jump_lines.append((app, section,
                               int(order), label, target))
            continue
        if line.startswith('focus-pending count='):
            seen_pending = True
            continue
        if line.startswith('shell binding '):
            # Seat-side armed-record fetch line: validated
            # exact here, consumed by snapshot_binding;
            # never a guest record, paints nothing itself.
            if not seen_pending or seen_binding or counts:
                raise ValueError('refused seat-bad-snapshot')
            seen_binding = True
            _parse_binding_line(line)
            continue
        if line.startswith('shell envelope '):
            # Envelope truth line: validated exact here,
            # consumed by snapshot_envelope; paints
            # nothing itself. After binding, before
            # counts, one line per origin, host first.
            origin = _parse_envelope_line(line)[0]
            if (not seen_pending or counts
                    or origin in seen_envelope
                    or (origin == 'host'
                        and 'guest' in seen_envelope)):
                raise ValueError('refused seat-bad-snapshot')
            seen_envelope.add(origin)
            continue
        if line.startswith('shell wins='):
            m = re.match(r'^shell wins=(\d+) tray=(\d+) '
                         r'refused=\d+ gen=\d+$', line)
            if not m:
                raise ValueError('refused seat-bad-snapshot')
            counts = (int(m.group(1)), int(m.group(2)))
            continue
        if line.startswith('shell established=false'):
            continue
        m = _WIN_SNAP.match(line)  # owner/kind/modal/geom/grab/min/hidden
        if m:
            (wid, group, title, focused, surface, owner,
             kind, modal, geom, grab, minf, maxf, flashf,
             hiddenf, icon, wtooltip) = \
                m.groups()
            # group/title split is first ' title=' by regex
            # backtracking; a group containing that token or a
            # title containing ' focused=' would misparse, so
            # refuse the ambiguous snapshot whole.
            if (not group or ' title=' in group
                    or ' focused=' in title
                    or '|' in group or '|' in title
                    or not wid.startswith('hwnd:')
                    or int(surface) == 0 or wid in win_ids
                    or (owner is not None and
                        (not owner.startswith('hwnd:')
                         or owner == wid or len(owner) > 64))
                    or (modal is not None and kind != 'owned')
                    or (geom is not None
                        and plasma_shell.parse_geom(geom)
                        in (None, False))
                    or (grab is not None and kind != 'popup')
                    or (maxf is not None and owner is not None)
                    or (flashf is not None and
                        (owner is not None or focused == '1'))
                    or (hiddenf is not None and owner is None)
                    or (icon is not None and (len(icon) > 256
                        or '|' in icon))
                    or (wtooltip is not None and (
                        owner is not None
                        or not wtooltip
                        or len(wtooltip) > 128
                        or wtooltip == '-'
                        or wtooltip != wtooltip.strip()
                        or '|' in wtooltip
                        or any(ord(c) < 32
                               for c in wtooltip)))):
                raise ValueError('refused seat-bad-snapshot')
            win_ids.add(wid)
            rec = ('win|%s|%s|%s|%s|%s'
                   % (wid, group, title, focused, surface))
            if owner is not None or modal or geom \
                    or grab or minf or maxf or flashf:
                rec += '|%s|%s' % (owner or '-',
                                   kind or 'top')
            if modal or geom or grab or minf or maxf \
                    or flashf:
                rec += '|%s|%s' % ('1' if modal else '0',
                                   geom or '-')
            if grab or minf or maxf or flashf:
                rec += '|%s|%s' % ('1' if grab else '0',
                                   '1' if minf else '0')
            if icon or maxf or flashf:
                # full prefix so icon lands in field 13
                # exact, max in field 14, flash field 15
                if not (owner is not None or modal or geom
                        or grab or minf or maxf or flashf):
                    rec += '|-|top|0|-|0|0'
                elif not (modal or geom or grab or minf
                          or maxf or flashf):
                    rec += '|0|-|0|0'
                elif not (grab or minf or maxf or flashf):
                    rec += '|0|0'
                rec += '|%s' % (icon or '-')
            if maxf or flashf:
                rec += '|max:%s' % ('1' if maxf else '0')
            if flashf:
                rec += '|flash:1'
            if wtooltip:
                # Task-button tooltip trailing exact
                # (2026-12-24): seat hover truth rides
                # to host state, QML ToolTip paints it.
                rec += '|tooltip:%s' % wtooltip
            hidden_claims[wid] = hiddenf is not None
            records.append(rec)
            continue
        m = _TRAY_SNAP.match(line)
        if m:
            tid, tip, hiddenf, icon, px, tooltip = m.groups()
            if ('|' in tip or tid in tray_ids
                    or (icon is not None and (
                        tid in ('tray:start',
                                'tray:identity',
                                'tray:profile')
                        or len(icon) > 256
                        or icon == '-'
                        or '|' in icon))
                    or (px is not None and (
                        tid in ('tray:start',
                                'tray:identity',
                                'tray:profile')
                        or not plasma_shell.valid_px(px)))
                    or (tooltip is not None and (
                        tid in ('tray:start',
                                'tray:identity',
                                'tray:profile')
                        or not tooltip
                        or len(tooltip) > 128
                        or tooltip == '-'
                        or tooltip != tooltip.strip()
                        or '|' in tooltip
                        or any(ord(c) < 32
                               for c in tooltip)))):
                raise ValueError('refused seat-bad-snapshot')
            tray_ids.add(tid)
            records.append('tray-add|%s|%s%s%s%s%s'
                           % (tid, tip,
                              '|hidden:1' if hiddenf else '',
                              '|icon:%s' % icon if icon
                              else '',
                              '|px:%s' % px if px else '',
                              '|tooltip:%s' % tooltip
                              if tooltip else ''))
            continue
        raise ValueError('refused seat-bad-snapshot')
    if counts != (len(win_ids), len(tray_ids)):
        raise ValueError('refused seat-bad-snapshot')
    if seen_toasts:
        # Segment and title lines must agree exact
        # (id+owner, stack order); owner must be a
        # snapshot window (plasma re-validates top
        # exact at state parse). Emit toast-add
        # records so the stack paints guest truth.
        if [(t[0], t[1]) for t in toast_lines] != \
                toast_seg:
            raise ValueError('refused seat-bad-snapshot')
        for tid, owner, title in toast_lines:
            if owner.startswith('hwnd:') and \
                    owner not in win_ids:
                raise ValueError('refused seat-bad-snapshot')
            records.append('toast-add|%s|%s|%s'
                           % (tid, owner, title))
    elif toast_lines:
        raise ValueError('refused seat-bad-snapshot')
    if seen_jumps:
        # Segment and pipe lines must agree exact
        # (keys, insertion order); emit jump-add
        # records so the Olive menu paints guest
        # Jump List truth (plasma re-validates).
        if [(j[0], j[1], j[2]) for j in jump_lines] != \
                jump_seg:
            raise ValueError('refused seat-bad-snapshot')
        for app, section, order, label, target in jump_lines:
            records.append('jump-add|%s|%s|%d|%s|%s'
                           % (app, section, order,
                              label, target))
    elif jump_lines:
        raise ValueError('refused seat-bad-snapshot')
    # hidden=1 is derived seat truth: claim must match
    # the minimized-owner chain exact, else torn snapshot
    # refuses whole (never paint a lying surface state).
    if any(hidden_claims.values()):
        try:
            st = plasma_shell.parse_state(
                '\n'.join(records) + '\nestablished=false\n')
        except ValueError:
            raise ValueError('refused seat-bad-snapshot')
        for wid, claim in hidden_claims.items():
            if plasma_shell.hidden(st, wid) != claim:
                raise ValueError('refused seat-bad-snapshot')
    return records

def _seat_refusal_reason(text):
    m = re.search(r'^shell refusal: (.+)$', text, re.M)
    return m.group(1) if m else 'unknown'

def _seat_state_text(sock, kwin_windows, guest_awake,
                     catalog_records=(), session=None, armed=None,
                     assoc_records=(), prior_mru=(),
                     prior_recent=(), prior_groups=None,
                     prior_task_order=()):
    """Snapshot -> validated merged state text + markers, no
    publish. Shared by the one-shot writer and the watcher tick
    so both refuse on exactly the same classes."""
    result = seat_shell(sock, 'snapshot')
    if not result['accepted']:
        raise SeatRefused('refused seat-snapshot %s'
                          % _seat_refusal_reason(result['text']))
    records = snapshot_records(result['text'])
    # Seat-side armed-record fetch: seat svc82 truth is
    # authority, env/armed copy must match exact or refuse
    # armed-record-drift whole. No binding line = labelled
    # env fallback (recorded/legacy snapshot only).
    seat = snapshot_binding(result['text'])
    if seat is not None:
        if seat[0] == 'armed-record-incomplete':
            raise ValueError('refused armed-record-incomplete')
        if seat[0] == 'unarmed':
            if armed is not None:
                raise ValueError('refused armed-record-drift')
        else:
            seat_armed = (seat[1], seat[2], seat[3])
            if armed is not None and tuple(armed) != seat_armed:
                raise ValueError('refused armed-record-drift')
            armed = seat_armed
    # binding gate inside build_state: armed mismatch refuses
    # whole before merge/publish, old state kept exact.
    text = build_state(records, kwin_windows, guest_awake,
                       catalog_records, armed=armed,
                       assoc_records=assoc_records,
                       prior_mru=prior_mru,
                       prior_recent=prior_recent,
                       prior_groups=prior_groups,
                       prior_task_order=prior_task_order)
    markers, refusal = session_markers(
        plasma_shell.parse_state(text))
    if refusal:
        raise ValueError(refusal)
    if session is not None:
        if markers is None:
            raise ValueError('refused missing-identity-marker')
        if str(session.get('session_id')) != str(markers['session']):
            raise ValueError(
                'refused session-mismatch armed=%s marker=%d'
                % (session.get('session_id'), markers['session']))
    return text, markers, 'bound' if armed is not None else 'unbound'

def write_state_from_seat(path, sock, kwin_windows, guest_awake,
                          catalog_records=(), session=None,
                          armed=None, binding_out=None,
                          assoc_records=()):
    """Live writer: svc86 snapshot off the seat -> merged state
    publish. Refused snapshot, torn snapshot, broken identity
    markers, or armed-session mismatch/absent markers refuse
    whole and the old state file stays untouched. Absent
    markers with no armed session publish honest unbound.
    established=false always."""
    pm, pr, pg, po = _prior_state(path)
    text, _markers, binding = _seat_state_text(
        sock, kwin_windows, guest_awake, catalog_records, session,
        armed=armed, assoc_records=assoc_records,
        prior_mru=pm, prior_recent=pr, prior_groups=pg,
        prior_task_order=po)
    if binding_out is not None:
        binding_out.append(binding)
    return _publish(path, text)

# --- svc90 watcher tick: bounded poll around the seat writer ---
# Relevance plain: seat ring owns shared truth both sides paint
# into, one root/session/shell/profile; the host bar must stay
# live from seat truth without a human re-running the one-shot
# --write-seat writer. Each tick re-snapshots svc86 and consumes
# any new UE-V capture event records (svc90 sync intents from
# profile_overlay, glued as-is), republishing atomically only
# when the merged state text actually changed. Any refusal
# (torn/lying snapshot, broken markers, armed-session or
# capture-session mismatch, bad capture record) keeps the old
# state file untouched and stops the loop whole -- fail closed,
# never a partial bar. Absent markers publish honest unbound;
# established=false always. Membrane: container/loopback stub
# only, no PC/VM/guest run (Mikal exact yes only).
MAX_TICKS = 100000
MAX_INTERVAL = 3600.0

def validate_capture_events(events, catalog_records=(), session=None):
    """UE-V capture records -> parsed svc90 intents. Shape via
    profile_overlay.parse_intent as-is (established=true refuses);
    when a catalog rides along the app/profile/save must match it
    exact, and an armed session must match the capture session
    (unbound capture under an armed session refuses)."""
    apps = {}
    if catalog_records:
        apps = {a['id']: a for a in catalog.merge(
            catalog.parse_records(catalog_records))}
    parsed = []
    for line in events:
        if not line.strip():
            continue
        d = profile_overlay.parse_intent(line)
        if session is not None and d['session_id'] != str(
                session.get('session_id')):
            raise ValueError(
                'refused session-mismatch armed=%s capture=%s'
                % (session.get('session_id'), d['session_id']))
        if apps:
            app = apps.get(d['id'])
            if (app is None or app['profile_ref'] != d['profile_ref']
                    or app['save_ref'] != d['save_ref']):
                raise ValueError('refused capture-mismatch %s'
                                 % d['id'])
        parsed.append(d)
    return parsed

def watch_tick(path, sock, kwin_windows, guest_awake,
               catalog_records=(), session=None, capture_events=(),
               armed=None, assoc_records=()):
    """One watcher tick: validate capture events first (bad
    capture = zero seat traffic), snapshot the seat, refuse
    whole on any mismatch, publish atomically only on change.
    Returns {'changed','capture','markers','established','line'}."""
    captures = validate_capture_events(capture_events,
                                       catalog_records, session)
    pm, pr, pg, po = _prior_state(path)
    text, markers, binding = _seat_state_text(
        sock, kwin_windows, guest_awake, catalog_records, session,
        armed=armed, assoc_records=assoc_records,
        prior_mru=pm, prior_recent=pr, prior_groups=pg,
        prior_task_order=po)
    for d in captures:
        if d['session_id'] == 'unbound':
            continue
        if markers is None:
            raise ValueError('refused missing-identity-marker')
        if d['session_id'] != str(markers['session']):
            raise ValueError(
                'refused session-mismatch capture=%s marker=%d'
                % (d['session_id'], markers['session']))
    old = None
    if os.path.isfile(path):
        with open(path) as f:
            old = f.read()
    changed = old != text
    if changed:
        _publish(path, text)
    line = ('svc90 watch-tick|changed=%d|capture=%d|%s'
            % (1 if changed else 0, len(captures),
               _marker_line(markers, binding)))
    return {'changed': changed, 'capture': len(captures),
            'markers': markers, 'binding': binding,
            'established': False, 'line': line}

def _validate_watch_bounds(ticks, interval):
    if (not isinstance(ticks, int) or isinstance(ticks, bool)
            or not 1 <= ticks <= MAX_TICKS):
        raise ValueError('refused bad-ticks %r' % (ticks,))
    if (not isinstance(interval, (int, float))
            or isinstance(interval, bool)
            or not 0 <= interval <= MAX_INTERVAL):
        raise ValueError('refused bad-interval %r' % (interval,))

def watch_loop(path, sock, kwin_windows, guest_awake,
               catalog_records=(), session=None, ticks=1,
               interval=0.0, capture_events=(), sleep=time.sleep,
               on_tick=None, armed=None, assoc_records=()):
    """Bounded poll loop: ticks snapshots, interval seconds
    between (never after the last). kwin_windows/capture_events
    may be callables re-read per tick (live KWin list / capture
    file); capture lines already seen in this loop are not
    re-counted as new events. A refusal propagates and stops
    the loop whole, last good state kept. Returns tick dicts."""
    _validate_watch_bounds(ticks, interval)
    seen, out = set(), []
    for n in range(1, ticks + 1):
        kwin = kwin_windows() if callable(kwin_windows) \
            else kwin_windows
        events = capture_events() if callable(capture_events) \
            else capture_events
        fresh = [e for e in events
                 if e.strip() and e.strip() not in seen]
        seen.update(e.strip() for e in events if e.strip())
        tick = watch_tick(path, sock, kwin, guest_awake,
                          catalog_records, session, fresh,
                          armed=armed, assoc_records=assoc_records)
        tick['tick'] = n
        tick['line'] = tick['line'].replace(
            'svc90 watch-tick|', 'svc90 watch-tick|tick=%d|' % n, 1)
        out.append(tick)
        if on_tick is not None:
            on_tick(tick)
        if n < ticks and interval:
            sleep(interval)
    return out

def _resolve_sink_binding_full(sock, armed):
    """svc86 snapshot -> armed tuple from seat truth for the
    click sink. Returns (armed|None, source). Relevance
    plain: seat ring owns shared truth both sides paint
    into; a click must not route for another user/session,
    and the armed record it checks must come from the seat,
    not a driftable env copy. Seat armed binds exact (env
    copy set must equal it or armed-record-drift), seat
    unarmed + env copy = drift, seat unarmed alone = honest
    unbound, incomplete/malformed/torn snapshot or snapshot
    markers mismatching the tuple refuse whole; no binding
    line (recorded/legacy snapshot only) = env copy labelled
    env-fallback, prior checks exact in sink(). Caller sends
    no click on refusal."""
    result = seat_shell(sock, 'snapshot')
    if not result['accepted']:
        raise SeatRefused('refused seat-snapshot %s'
                          % _seat_refusal_reason(result['text']))
    records = snapshot_records(result['text'])
    seat = snapshot_binding(result['text'])
    if seat is not None:
        if seat[0] == 'armed-record-incomplete':
            raise ValueError('refused armed-record-incomplete')
        if seat[0] == 'unarmed':
            if armed is not None:
                raise ValueError('refused armed-record-drift')
            return (None, 'seat-unarmed', records,
                    snapshot_envelope(result['text']))
        seat_armed = (seat[1], seat[2], seat[3])
        if armed is not None and tuple(armed) != seat_armed:
            raise ValueError('refused armed-record-drift')
        armed, source = seat_armed, 'seat'
    else:
        source = 'env-fallback' if armed is not None \
            else 'legacy-unbound'
    if armed is not None:
        # snapshot markers must match the resolved tuple
        # exact before any click routes (state markers are
        # gated again inside sink()).
        _binding, refusal = _binding_refusal(records, armed)
        if refusal:
            raise ValueError(refusal)
    return (armed, source, records,
            snapshot_envelope(result['text']))

def _resolve_sink_binding(sock, armed):
    armed, source, _records, _env = \
        _resolve_sink_binding_full(sock, armed)
    return armed, source

def sink_to_seat(state_text, click_record, sock, session=None,
                 armed=None):
    """Sink + seat: fetch the armed record from the seat
    first (_resolve_sink_binding; drift/unarmed+env/
    incomplete/malformed/marker mismatch refuse whole, no
    click sent), route via sink() under that tuple (stale/
    broken/state-marker mismatch refuse, no click sent),
    then send the svc86 intent it emitted (click|<id> /
    tray-click|<id> / task-restore|<id> /
    task-minimize|<id> / task-maximize|<id> /
    task-close|<id> /
    dismiss|<id> / launch|<app-id>|guest / pin|<app-id> /
    unpin|<app-id> / jump|<app>|<section>|<order>
    for a guest-side
    Start choice, right-click or preferred)
    over the seat. Accepted output carries
    a binding-source line (seat|seat-unarmed|env-fallback|
    legacy-unbound) before the seat line. Seat refusal/
    transport failure on the click returns refusal + marker
    line only, never a partial success claim; snapshot
    fetch failure returns the single refusal line. No svc86
    intent (linux click, asleep start, host launch,
    clock-click host-calendar, clock-context/
    clock-menu host-taskbar-menu, taskbar-context/
    taskbar-settings host-taskbar-menu, profile-sync;
    taskbar show-desktop forwards each guest
    task-minimize intent in target order)
    sends no click and says seat|none exact. No-seat sink()
    path unchanged (env copy gate, same rc/shape).
    open-file rides svc91 instead (see below): host asks
    the seat, seat answer is the only association/side
    truth consumed, local assocs/apps never consulted.
    place rides svc92 the same way for rt-slice placement:
    seat answer is the only placement truth consumed."""
    if click_record.strip().startswith('open-file '):
        return _open_file_to_seat(state_text, click_record,
                                  sock, session=session,
                                  armed=armed)
    if click_record.strip().startswith('place '):
        return _place_to_seat(state_text, click_record, sock,
                              session=session, armed=armed)
    try:
        armed, source, _recs, env = \
            _resolve_sink_binding_full(sock, armed)
    except ValueError as e:
        return [str(e)]
    out = sink(state_text, click_record, session=session,
               armed=armed)
    if out[0].startswith('refused'):
        return out
    mline = out[1]
    records = []
    for line in out:
        if line.startswith('svc86-click|'):
            records.append('click|' + line[len('svc86-click|'):])
        elif line.startswith('svc86 tray-click|'):
            records.append('tray-click|'
                           + line[len('svc86 tray-click|'):])
        elif line.startswith('svc86 tray-context|'):
            records.append('tray-context|'
                           + line[len('svc86 tray-context|'):])
        elif line.startswith('svc86 tray-dblclick|'):
            records.append('tray-dblclick|'
                           + line[len('svc86 tray-dblclick|'):])
        elif line.startswith('svc86 tray-middleclick|'):
            records.append('tray-middleclick|'
                           + line[len('svc86 tray-middleclick|'):])
        elif line.startswith('svc86 task-restore|'):
            records.append(
                'task-restore|'
                + line[len('svc86 task-restore|'):])
        elif line.startswith('svc86 task-minimize|'):
            records.append(
                'task-minimize|'
                + line[len('svc86 task-minimize|'):])
        elif line.startswith('svc86 task-maximize|'):
            records.append(
                'task-maximize|'
                + line[len('svc86 task-maximize|'):])
        elif line.startswith('svc86 task-close|'):
            records.append(
                'task-close|'
                + line[len('svc86 task-close|'):])
        elif line.startswith('svc86 dismiss|'):
            records.append(
                'dismiss|'
                + line[len('svc86 dismiss|'):])
        elif line.startswith('svc86 launch|'):
            records.append(
                'launch|'
                + line[len('svc86 launch|'):])
        elif line.startswith('svc86 pin|'):
            records.append(
                'pin|' + line[len('svc86 pin|'):])
        elif line.startswith('svc86 unpin|'):
            records.append(
                'unpin|' + line[len('svc86 unpin|'):])
        elif line.startswith('svc86 jump|'):
            records.append(
                'jump|' + line[len('svc86 jump|'):])
    sline = 'binding-source|%s established=false' % source
    if not records:
        return out + [sline, 'seat|none established=false']
    # Host envelope stream allocated from seat snapshot
    # truth: same epoch, lsn+1 per record in order.
    # No host line yet = epoch 1 lsn 1 (fresh/legacy
    # seat). A concurrent sink that already consumed
    # the lsn refuses duplicate-lsn whole at the seat;
    # no click is applied twice.
    epoch, lsn = env.get('host', (1, 0))
    try:
        for record in records:
            lsn += 1
            wrapped = envelope_record('host', epoch, lsn,
                                      record)
            if wrapped is None:
                return ['refused seat-bad-envelope', mline]
            result = seat_shell(sock, wrapped)
            if not result['accepted']:
                return ['refused seat-%s'
                        % _seat_refusal_reason(result['text']),
                        mline]
    except SeatRefused as e:
        return [str(e), mline]
    return out + [sline,
                  'seat|svc86|accepted=1|wins=%d|tray=%d '
                  'env=host:%d:%d established=false'
                  % (result['wins'], result['tray'],
                     epoch, lsn)]

# --- svc91 association/launch resolver over the seat ---
# Relevance plain: seat ring owns shared truth both sides paint
# into; one root/session/shell/profile -- file associations and
# launch decisions must resolve over the seat to the guest arm
# under the bound one-user session, not a second local list, so
# host double-click and guest Start menu agree. Until now sink
# open-file resolved locally from publish_bridge assoc records
# in state and sink_to_seat sent nothing for it (seat|none).
# svc91 (next free after svc90) is the request/response pair:
# host sends bound sid/session/profile + file + side choice;
# the seat-side answerer (AssocResolveStub here, container
# only; real guest agent origination stays staged/unproven,
# no guest run) owns the published catalog/associations and
# guest-awake truth, resolves assoc (publish_bridge rules
# as-is) then side (launch_split svc89 as-is), and answers
# assoc + svc89 intent + file + would-run argv. Host consumes
# ONLY that answer (validates bound line/file echo/intent/argv
# shape exact, never consults local assocs/apps) and launches
# nothing. Unarmed/drift/incomplete/torn/lying refuse whole
# before or at the answer; established=false always.
SVC_ASSOC_RESOLVE = 91
ASSOC_VERSION = 1
ASSOC_VERB_RESOLVE = 1
ASSOC_MAX = 4096
_ASSOC_FOOTER = ('assoc-resolve established=false (membrane '
                 'seat answer only; guest agent may originate '
                 'catalog, no established guest session, '
                 'nothing launched, no PC/VM)')
_ASSOC_SIDES = ('auto', 'local', 'host', 'guest')

def _assoc_text_ok(v):
    return (bool(v) and '|' not in v
            and all(0x20 <= ord(c) <= 0x7e for c in v))

def encode_assoc_request(armed, filename, side='auto'):
    """svc91 request payload: version/verb/session/sid_len +
    sid (svc87 common shape as-is) + resolve|<side>|<profile>|
    <file>. None = cannot ride the wire, fail closed."""
    if (not armed or len(armed) != 3
            or not _valid_sid(armed[0])
            or not isinstance(armed[1], int)
            or isinstance(armed[1], bool) or armed[1] < 1
            or not _valid_profile(armed[2])
            or side not in _ASSOC_SIDES
            or not _assoc_text_ok(filename)):
        return None
    record = 'resolve|%s|%s|%s' % (side, armed[2], filename)
    payload = (struct.pack('<4I', ASSOC_VERSION,
                           ASSOC_VERB_RESOLVE, armed[1],
                           len(armed[0]))
               + armed[0].encode('ascii')
               + record.encode('ascii'))
    return payload if len(payload) <= ASSOC_MAX else None

def _assoc_result_data(accepted, lines):
    text = '\n'.join(lines + [_ASSOC_FOOTER]) + '\n'
    return (struct.pack('<6I', ASSOC_VERSION,
                        1 if accepted else 0,
                        ASSOC_VERB_RESOLVE, 0, 0, len(text))
            + text.encode('ascii'))

def parse_assoc_result(data, armed, filename, side='auto'):
    """svc91 reply -> dict, strict mirror of the svc86/svc87
    result parsers: header agrees with render, established
    field pinned 0, accepted/refusal never mix, bound line
    equals the armed tuple exact, file echo exact, assoc id
    equals svc89 intent id/session, explicit side honoured,
    argv equals the would-run shape for that intent (+file
    on host). None = malformed/lying/torn reply."""
    if len(data) < SHELL_HDR_SIZE:
        return None
    f = struct.unpack('<6I', data[:SHELL_HDR_SIZE])
    if (f[0] != ASSOC_VERSION or f[1] > 1
            or f[2] != ASSOC_VERB_RESOLVE or f[3] != 0
            or f[4] != 0
            or len(data) != SHELL_HDR_SIZE + f[5]):
        return None
    try:
        text = data[SHELL_HDR_SIZE:].decode('ascii')
    except UnicodeDecodeError:
        return None
    lines = text.splitlines()
    if not lines or lines[-1] != _ASSOC_FOOTER:
        return None
    accepted = f[1] == 1
    if not accepted:
        if (len(lines) != 2
                or not lines[0].startswith(
                    'assoc-resolve refusal: ')
                or not lines[0][len(
                    'assoc-resolve refusal: '):]):
            return None
        return {'accepted': False, 'established': False,
                'reason': lines[0][len(
                    'assoc-resolve refusal: '):],
                'text': text}
    if len(lines) != 7 or lines[0] != 'assoc-resolve verb=resolve':
        return None
    bound = ('snapshot bound sid=%s session=%d profile=%s '
             'established=false' % tuple(armed))
    if lines[1] != bound:
        return None
    m = re.match(r'^assoc\|([a-z0-9][a-z0-9._+-]{0,31})\|'
                 r'([a-z0-9][a-z0-9._-]{0,127})\|'
                 r'([a-z0-9][a-z0-9.+-]*/[a-z0-9][a-z0-9.+-]*) '
                 r'established=false$', lines[2])
    if not m or lines[4] != 'file|' + filename:
        return None
    try:
        intent = launch_split.parse_intent(lines[3])
    except ValueError:
        return None
    if (intent['id'] != m.group(2)
            or intent['session_id'] != str(armed[1])
            or (side in ('local', 'host')
                and intent['side'] != 'host')
            or (side == 'guest' and intent['side'] != 'guest')):
        return None
    argv = launch_split.argv_for(intent)
    if intent['side'] == 'host':
        argv = argv + ['--file', filename]
    if lines[5] != 'argv ' + json.dumps(argv):
        return None
    return {'accepted': True, 'established': False,
            'assoc_line': lines[2], 'intent_line': lines[3],
            'intent': intent, 'file': filename, 'argv': argv,
            'text': text}

def seat_assoc_resolve(sock, armed, filename, side='auto'):
    """One svc91 record over an open seat stream -> result
    dict. Transport/status/malformed/lying reply raises
    SeatRefused whole; accepted=false is a real answer
    returned as-is, caller surfaces the exact reason."""
    payload = encode_assoc_request(armed, filename, side)
    if payload is None:
        raise SeatRefused('refused seat-bad-assoc-record')
    try:
        sock.sendall(struct.pack('<II', SVC_ASSOC_RESOLVE,
                                 len(payload)) + payload)
        service, length = struct.unpack(
            '<II', _recv_exact(sock, 8))
        if service != SVC_ASSOC_RESOLVE:
            raise SeatRefused(
                'refused seat-service-mismatch want=91 got=%d'
                % service)
        if length > MAX_FRAME:
            raise SeatRefused('refused seat-oversize-frame')
        body = _recv_exact(sock, length) if length else b''
    except SeatRefused:
        raise
    except OSError as e:
        raise SeatRefused('refused seat-unreachable %s'
                          % (e.strerror or e))
    if len(body) < 4:
        raise SeatRefused('refused seat-malformed-reply')
    status = struct.unpack('<i', body[:4])[0]
    if status != STATUS_OK:
        raise SeatRefused('refused seat-status=0x%08x'
                          % (status & 0xffffffff))
    result = parse_assoc_result(body[4:], armed, filename, side)
    if result is None:
        raise SeatRefused('refused seat-malformed-reply')
    return result

class AssocResolveStub:
    """Seat-side svc91 answerer, container stub only. Owns the
    published catalog apps + assoc records + guest-awake
    truth seat-side (guest arm shape); bound armed tuple
    (sid, session, profile) + catalog profile_ref gate every
    answer fail closed. Real guest agent origination is
    staged/unproven: nothing here runs in a guest, launches
    nothing, established=false always."""
    def __init__(self, armed, apps, assocs, guest_awake,
                 profile_ref):
        if armed is not None and (
                len(armed) != 3 or not _valid_sid(armed[0])
                or not isinstance(armed[1], int)
                or isinstance(armed[1], bool) or armed[1] < 1
                or not _valid_profile(armed[2])):
            raise ValueError('refused armed-record-incomplete')
        self.armed = tuple(armed) if armed else None
        self.apps = catalog.merge(list(apps))
        self.assocs = publish_bridge.parse_assoc_records(
            [publish_bridge.assoc_line(a) for a in assocs])
        app_ids = {a['id'] for a in self.apps}
        for a in self.assocs:
            if a['enabled'] and a['id'] not in app_ids:
                raise ValueError(
                    'refused assoc-unknown-app %s' % a['id'])
        self.guest_awake = bool(guest_awake)
        self.profile_ref = profile_ref

    def _refuse(self, reason):
        return _assoc_result_data(
            False, ['assoc-resolve refusal: ' + reason])

    def handle(self, payload):
        """Request payload -> reply data (header+render).
        Every bad/drift/unarmed/unknown/disabled/asleep case
        is an accepted=false answer with the exact reason,
        never a fake decision."""
        if len(payload) < 16:
            return self._refuse('bad-assoc-record')
        version, verb, session, sid_len = struct.unpack(
            '<4I', payload[:16])
        if (version != ASSOC_VERSION
                or verb != ASSOC_VERB_RESOLVE
                or session < 1 or sid_len < 1
                or len(payload) > ASSOC_MAX
                or 16 + sid_len >= len(payload)):
            return self._refuse('bad-assoc-record')
        try:
            sid = payload[16:16 + sid_len].decode('ascii')
            record = payload[16 + sid_len:].decode('ascii')
        except UnicodeDecodeError:
            return self._refuse('bad-assoc-record')
        parts = record.split('|', 3)
        if (len(parts) != 4 or parts[0] != 'resolve'
                or parts[1] not in _ASSOC_SIDES
                or not _valid_sid(sid)
                or not _valid_profile(parts[2])
                or not _assoc_text_ok(parts[3])):
            return self._refuse('bad-assoc-record')
        side, profile, filename = parts[1], parts[2], parts[3]
        if self.armed is None:
            return self._refuse('unarmed-session')
        if (sid, session, profile) != self.armed:
            return self._refuse('armed-record-drift')
        r = publish_bridge.resolve_assoc(self.assocs, filename)
        if not r['ok']:
            return self._refuse(
                r['refused'].replace('refused ', '', 1))
        d = launch_split.decide(
            self.apps, r['id'], side, self.guest_awake,
            session={'session_id': session,
                     'profile_ref': self.profile_ref})
        if not d['ok']:
            return self._refuse(
                d['refused'].replace('refused ', '', 1))
        argv = launch_split.argv_for(d)
        if d['side'] == 'host':
            argv = argv + ['--file', filename]
        return _assoc_result_data(True, [
            'assoc-resolve verb=resolve',
            'snapshot bound sid=%s session=%d profile=%s '
            'established=false' % self.armed,
            'assoc|%s|%s|%s established=false'
            % (r['ext'], r['id'], r['mime']),
            launch_split.intent_line(d),
            'file|' + filename,
            'argv ' + json.dumps(argv)])

    def handle_frame(self, service, payload):
        """Seat frame in -> seat frame out (loopback stub
        server shape, same framing as svc86/svc87)."""
        if service != SVC_ASSOC_RESOLVE:
            body = struct.pack('<i', -1073741811)
        else:
            body = struct.pack('<i', STATUS_OK) \
                + self.handle(payload)
        return struct.pack('<II', SVC_ASSOC_RESOLVE,
                           len(body)) + body

def _open_file_to_seat(state_text, click_record, sock,
                       session=None, armed=None):
    """Double-click over the seat: svc86 snapshot resolves
    the armed tuple from seat truth first (drift/incomplete/
    torn/marker mismatch refuse, zero svc91 traffic; seat
    unarmed refuses unarmed-session -- an association
    decision never rides unbound), state markers when
    present must match that tuple exact, then svc91 asks
    the seat and ONLY its answer is consumed. Local state
    assocs/apps/guest-awake are never consulted, so a stale
    local list cannot outvote the guest arm. Nothing
    launches: assoc + svc89 intent + file + would-run argv
    + binding-source + seat line, established=false."""
    rest = click_record.strip()[len('open-file '):]
    side = 'auto'
    m = re.search(r' side=(auto|local|host|guest)$', rest)
    if m:
        side, rest = m.group(1), rest[:m.start()]
    if not _assoc_text_ok(rest):
        return ['refused bad-file %r' % rest]
    try:
        armed, source, records, _env = _resolve_sink_binding_full(
            sock, armed)
    except ValueError as e:
        return [str(e)]
    if armed is None:
        return ['refused unarmed-session']
    state = plasma_shell.parse_state(state_text)
    markers, refusal = session_markers(state)
    if refusal:
        return [refusal]
    if markers is not None:
        state_records = [_tray_record(t) for t in state['tray']]
        _binding, refusal = _binding_refusal(state_records,
                                             armed)
        if refusal:
            return [refusal]
    if session is not None and str(
            session.get('session_id')) != str(armed[1]):
        return ['refused session-mismatch armed=%s marker=%d'
                % (session.get('session_id'), armed[1])]
    start = 'tray-add|tray:start|Start' in records
    mline = _marker_line(
        {'sid': armed[0], 'session': armed[1],
         'profile': armed[2], 'start': start,
         'established': False}, 'bound')
    try:
        result = seat_assoc_resolve(sock, armed, rest, side)
    except SeatRefused as e:
        return [str(e), mline]
    if not result['accepted']:
        return ['refused ' + result['reason'], mline]
    return [result['assoc_line'], result['intent_line'], mline,
            'file|' + rest,
            'argv ' + json.dumps(result['argv']),
            'binding-source|%s established=false' % source,
            'seat|svc91|accepted=1 established=false']

# --- svc92 rt-slice placement over the seat ---
# Relevance plain: seat ring owns shared truth both sides paint
# into; one root/session/shell/profile -- which side/root a
# published app's slices/files live on must be decided from the
# one published catalog + launch-split under the bound one-user
# session, not a second local list, so host Start, guest Start,
# and double-click agree. Until now rt-slice placement was a
# synthetic per-section policy inside rt-slice alone (headers
# host-local, .rdata guest-hosted, .text/.data demand) with no
# catalog, no svc89 side decision, and no session binding.
# svc92 (next free after svc91) is the request/response pair,
# svc91 shape as-is: host sends bound sid/session/profile +
# app id + side choice; the seat-side answerer
# (SlicePlaceStub here, container only; real guest agent
# origination stays staged/unproven, no guest run) owns the
# svc88 catalog apps + slice-source identities + guest-awake
# truth, decides side (launch_split svc89 as-is), and answers
# the svc89 intent + a placement record naming the placement
# (host-local = host-only catalog sides, guest-warm =
# guest-only, managed = both sides, slices demand-fetched),
# the one-copy root identity (profile-ref/save-ref from the
# catalog entry; host symlink / guest junction both name that
# same root, never a second copy), and the slice source
# identity from the catalog. Host consumes ONLY that answer
# (bound line/intent/placement/root/link/slice validated
# exact against each other and the armed tuple; local state
# apps/placement never consulted) and launches, copies, and
# touches no real profile: placement intent only.
# Unarmed/drift/incomplete/torn/lying refuse whole before or
# at the answer; established=false always.
SVC_SLICE_PLACE = 92
PLACE_VERSION = 1
PLACE_VERB_PLACE = 1
PLACE_MAX = 4096
_PLACE_FOOTER = ('slice-place established=false (membrane '
                 'seat answer only; guest agent may originate '
                 'catalog, no established guest session, '
                 'nothing launched or copied, no PC/VM)')
_PLACEMENTS = ('host-local', 'guest-warm', 'managed')
_APP_ID = re.compile(r'^[a-z0-9][a-z0-9._-]{0,127}$')

def _slice_source_ok(v):
    return (bool(v) and len(v) <= 256 and v == v.strip()
            and '|' not in v
            and all(0x20 <= ord(c) <= 0x7e for c in v))

def encode_place_request(armed, app_id, side='auto'):
    """svc92 request payload: version/verb/session/sid_len +
    sid (svc87 common shape as-is) + place|<side>|<profile>|
    <app-id>. None = cannot ride the wire, fail closed."""
    if (not armed or len(armed) != 3
            or not _valid_sid(armed[0])
            or not isinstance(armed[1], int)
            or isinstance(armed[1], bool) or armed[1] < 1
            or not _valid_profile(armed[2])
            or side not in _ASSOC_SIDES
            or not _APP_ID.match(app_id or '')):
        return None
    record = 'place|%s|%s|%s' % (side, armed[2], app_id)
    payload = (struct.pack('<4I', PLACE_VERSION,
                           PLACE_VERB_PLACE, armed[1],
                           len(armed[0]))
               + armed[0].encode('ascii')
               + record.encode('ascii'))
    return payload if len(payload) <= PLACE_MAX else None

def _place_result_data(accepted, lines):
    text = '\n'.join(lines + [_PLACE_FOOTER]) + '\n'
    return (struct.pack('<6I', PLACE_VERSION,
                        1 if accepted else 0,
                        PLACE_VERB_PLACE, 0, 0, len(text))
            + text.encode('ascii'))

def placement_line(intent, placement, slice_source):
    """Placement record both sides consume, derived from the
    svc89 intent (id/side/profile-ref/save-ref) + catalog
    placement + slice source. One copy: root is the single
    profile-ref/save-ref identity; the link naming it is a
    host symlink or a guest junction, target is that root."""
    root = '%s/%s' % (intent['profile_ref'],
                      intent['save_ref'])
    link = 'symlink' if intent['side'] == 'host' else 'junction'
    return ('svc92 place|%s|%s|%s|root=%s|link=%s:%s->%s|'
            'slice=%s established=false'
            % (intent['id'], placement, intent['side'], root,
               link, intent['id'], root, slice_source))

def parse_place_result(data, armed, app_id, side='auto'):
    """svc92 reply -> dict, strict mirror of the svc91 result
    parser: header agrees with render, established field
    pinned 0, accepted/refusal never mix, bound line equals
    the armed tuple exact, intent id/session/explicit side
    honoured, placement consistent with the intent side
    (host-local only host, guest-warm only guest, managed
    either), root/link target equal the intent profile/save
    identity exact, link kind matches the side, slice source
    clean. None = malformed/lying/torn reply."""
    if len(data) < SHELL_HDR_SIZE:
        return None
    f = struct.unpack('<6I', data[:SHELL_HDR_SIZE])
    if (f[0] != PLACE_VERSION or f[1] > 1
            or f[2] != PLACE_VERB_PLACE or f[3] != 0
            or f[4] != 0
            or len(data) != SHELL_HDR_SIZE + f[5]):
        return None
    try:
        text = data[SHELL_HDR_SIZE:].decode('ascii')
    except UnicodeDecodeError:
        return None
    lines = text.splitlines()
    if not lines or lines[-1] != _PLACE_FOOTER:
        return None
    accepted = f[1] == 1
    if not accepted:
        if (len(lines) != 2
                or not lines[0].startswith(
                    'slice-place refusal: ')
                or not lines[0][len(
                    'slice-place refusal: '):]):
            return None
        return {'accepted': False, 'established': False,
                'reason': lines[0][len(
                    'slice-place refusal: '):],
                'text': text}
    if len(lines) != 5 or lines[0] != 'slice-place verb=place':
        return None
    bound = ('snapshot bound sid=%s session=%d profile=%s '
             'established=false' % tuple(armed))
    if lines[1] != bound:
        return None
    try:
        intent = launch_split.parse_intent(lines[2])
    except ValueError:
        return None
    if (intent['id'] != app_id
            or intent['session_id'] != str(armed[1])
            or (side in ('local', 'host')
                and intent['side'] != 'host')
            or (side == 'guest' and intent['side'] != 'guest')):
        return None
    m = re.match(r'^svc92 place\|([a-z0-9][a-z0-9._-]{0,127})\|'
                 r'(host-local|guest-warm|managed)\|'
                 r'(host|guest)\|root=([^|]+)\|'
                 r'link=(symlink|junction):'
                 r'([a-z0-9][a-z0-9._-]{0,127})->([^|]+)\|'
                 r'slice=(.+) established=false$', lines[3])
    if not m:
        return None
    (pid, placement, pside, root, link, link_id,
     target, slice_source) = m.groups()
    want_link = 'symlink' if intent['side'] == 'host' \
        else 'junction'
    if (pid != intent['id'] or pside != intent['side']
            or link != want_link or link_id != intent['id']
            or root != '%s/%s' % (intent['profile_ref'],
                                  intent['save_ref'])
            or target != root
            or not _slice_source_ok(slice_source)
            or (placement == 'host-local'
                and intent['side'] != 'host')
            or (placement == 'guest-warm'
                and intent['side'] != 'guest')):
        return None
    return {'accepted': True, 'established': False,
            'intent_line': lines[2], 'intent': intent,
            'placement_line': lines[3],
            'placement': placement, 'root': root,
            'slice_source': slice_source, 'text': text}

def seat_slice_place(sock, armed, app_id, side='auto'):
    """One svc92 record over an open seat stream -> result
    dict. Transport/status/malformed/lying reply raises
    SeatRefused whole; accepted=false is a real answer
    returned as-is, caller surfaces the exact reason."""
    payload = encode_place_request(armed, app_id, side)
    if payload is None:
        raise SeatRefused('refused seat-bad-place-record')
    try:
        sock.sendall(struct.pack('<II', SVC_SLICE_PLACE,
                                 len(payload)) + payload)
        service, length = struct.unpack(
            '<II', _recv_exact(sock, 8))
        if service != SVC_SLICE_PLACE:
            raise SeatRefused(
                'refused seat-service-mismatch want=92 got=%d'
                % service)
        if length > MAX_FRAME:
            raise SeatRefused('refused seat-oversize-frame')
        body = _recv_exact(sock, length) if length else b''
    except SeatRefused:
        raise
    except OSError as e:
        raise SeatRefused('refused seat-unreachable %s'
                          % (e.strerror or e))
    if len(body) < 4:
        raise SeatRefused('refused seat-malformed-reply')
    status = struct.unpack('<i', body[:4])[0]
    if status != STATUS_OK:
        raise SeatRefused('refused seat-status=0x%08x'
                          % (status & 0xffffffff))
    result = parse_place_result(body[4:], armed, app_id, side)
    if result is None:
        raise SeatRefused('refused seat-malformed-reply')
    return result

class SlicePlaceStub:
    """Seat-side svc92 answerer, container stub only. Owns the
    svc88 catalog apps + slice-source identities +
    guest-awake truth seat-side (guest arm shape); bound
    armed tuple (sid, session, profile) + catalog
    profile_ref gate every answer fail closed. A catalog app
    with no slice source refuses: placement without a slice
    identity is exactly the fake this must not mint. Real
    guest agent origination is staged/unproven: nothing
    here runs in a guest, launches or copies nothing,
    established=false always."""
    def __init__(self, armed, apps, slice_sources, guest_awake,
                 profile_ref):
        if armed is not None and (
                len(armed) != 3 or not _valid_sid(armed[0])
                or not isinstance(armed[1], int)
                or isinstance(armed[1], bool) or armed[1] < 1
                or not _valid_profile(armed[2])):
            raise ValueError('refused armed-record-incomplete')
        self.armed = tuple(armed) if armed else None
        self.apps = catalog.merge(list(apps))
        self.slice_sources = dict(slice_sources or {})
        for app_id, src in self.slice_sources.items():
            if not _APP_ID.match(app_id) \
                    or not _slice_source_ok(src):
                raise ValueError(
                    'refused bad-slice-source %s' % app_id)
        self.guest_awake = bool(guest_awake)
        self.profile_ref = profile_ref

    def _refuse(self, reason):
        return _place_result_data(
            False, ['slice-place refusal: ' + reason])

    def handle(self, payload):
        """Request payload -> reply data (header+render).
        Every bad/drift/unarmed/unknown/asleep/no-slice case
        is an accepted=false answer with the exact reason,
        never a fake placement."""
        if len(payload) < 16:
            return self._refuse('bad-place-record')
        version, verb, session, sid_len = struct.unpack(
            '<4I', payload[:16])
        if (version != PLACE_VERSION
                or verb != PLACE_VERB_PLACE
                or session < 1 or sid_len < 1
                or len(payload) > PLACE_MAX
                or 16 + sid_len >= len(payload)):
            return self._refuse('bad-place-record')
        try:
            sid = payload[16:16 + sid_len].decode('ascii')
            record = payload[16 + sid_len:].decode('ascii')
        except UnicodeDecodeError:
            return self._refuse('bad-place-record')
        parts = record.split('|', 3)
        if (len(parts) != 4 or parts[0] != 'place'
                or parts[1] not in _ASSOC_SIDES
                or not _valid_sid(sid)
                or not _valid_profile(parts[2])
                or not _APP_ID.match(parts[3])):
            return self._refuse('bad-place-record')
        side, profile, app_id = parts[1], parts[2], parts[3]
        if self.armed is None:
            return self._refuse('unarmed-session')
        if (sid, session, profile) != self.armed:
            return self._refuse('armed-record-drift')
        app = next((a for a in self.apps
                    if a['id'] == app_id), None)
        if app is None:
            return self._refuse('stale-app %s' % app_id)
        slice_source = self.slice_sources.get(app_id)
        if slice_source is None:
            return self._refuse('no-slice-source %s' % app_id)
        d = launch_split.decide(
            self.apps, app_id, side, self.guest_awake,
            session={'session_id': session,
                     'profile_ref': self.profile_ref})
        if not d['ok']:
            return self._refuse(
                d['refused'].replace('refused ', '', 1))
        placement = ('managed' if len(app['sides']) > 1 else
                     'host-local' if app['sides'] == ('host',)
                     else 'guest-warm')
        return _place_result_data(True, [
            'slice-place verb=place',
            'snapshot bound sid=%s session=%d profile=%s '
            'established=false' % self.armed,
            launch_split.intent_line(d),
            placement_line(d, placement, slice_source)])

    def handle_frame(self, service, payload):
        """Seat frame in -> seat frame out (loopback stub
        server shape, same framing as svc86/svc91)."""
        if service != SVC_SLICE_PLACE:
            body = struct.pack('<i', -1073741811)
        else:
            body = struct.pack('<i', STATUS_OK) \
                + self.handle(payload)
        return struct.pack('<II', SVC_SLICE_PLACE,
                           len(body)) + body

def _place_to_seat(state_text, click_record, sock,
                   session=None, armed=None):
    """Slice placement over the seat: svc86 snapshot resolves
    the armed tuple from seat truth first (drift/incomplete/
    torn/marker mismatch refuse, zero svc92 traffic; seat
    unarmed refuses unarmed-session -- a placement decision
    never rides unbound), state markers when present must
    match that tuple exact, then svc92 asks the seat and
    ONLY its answer is consumed. Local state apps/placement
    are never consulted, so a stale local list cannot
    outvote the guest arm. Nothing launches, copies, or
    touches a real profile: svc89 intent + svc92 placement
    record + binding-source + seat line, established=false."""
    parts = click_record.strip().split()
    app_id = parts[1] if len(parts) > 1 else ''
    side = next((x[5:] for x in parts[2:]
                 if x.startswith('side=')), 'auto')
    if not _APP_ID.match(app_id) or side not in _ASSOC_SIDES:
        return ['refused bad-place %r' % click_record.strip()]
    try:
        armed, source, records, _env = _resolve_sink_binding_full(
            sock, armed)
    except ValueError as e:
        return [str(e)]
    if armed is None:
        return ['refused unarmed-session']
    state = plasma_shell.parse_state(state_text)
    markers, refusal = session_markers(state)
    if refusal:
        return [refusal]
    if markers is not None:
        state_records = [_tray_record(t) for t in state['tray']]
        _binding, refusal = _binding_refusal(state_records,
                                             armed)
        if refusal:
            return [refusal]
    if session is not None and str(
            session.get('session_id')) != str(armed[1]):
        return ['refused session-mismatch armed=%s marker=%d'
                % (session.get('session_id'), armed[1])]
    start = 'tray-add|tray:start|Start' in records
    mline = _marker_line(
        {'sid': armed[0], 'session': armed[1],
         'profile': armed[2], 'start': start,
         'established': False}, 'bound')
    try:
        result = seat_slice_place(sock, armed, app_id, side)
    except SeatRefused as e:
        return [str(e), mline]
    if not result['accepted']:
        return ['refused ' + result['reason'], mline]
    return [result['intent_line'], result['placement_line'],
            mline,
            'binding-source|%s established=false' % source,
            'seat|svc92|accepted=1 established=false']

# --- svc87 frame/input ring consumer under seat-fetched binding ---
# Relevance plain: seat ring owns shared truth both sides paint
# into, one root/session/shell/profile; guest native windows
# paint/input only for the bound one-user session. svc87
# answerer + seat presenter landed in vmci-seat (frame deposit
# retained seat-side, input queued for focused window), but no
# host presenter/bridge consumed it. This glues the existing
# wire as-is (mirror of vmci-seat encode_frame_poll_request /
# encode_frame_input_request / parse_frame_input_result, svc74
# InputEvent validation): first an svc86 snapshot resolves the
# armed tuple from seat truth (snapshot_binding; drift /
# unarmed / armed-record-incomplete refuse whole before any
# svc87 traffic, env copy only as labelled legacy fallback),
# svc86 identity/profile markers must match that tuple exact,
# then svc87 snapshot/input rides with that sid/session and
# the reply's bound line must equal the tuple exact or the
# whole result refuses. Pixel pull (2026-12-23, dwm_top
# paint seam): verb 5 pull-pixels returns the deposited
# bytes exact for one surface named by hwnd+seq+checksum
# from the snapshot record; frame_pixels_from_seat checks
# bound line, record fields, length, FNV checksum and
# nonzero count exact or refuses whole (pixel-drift /
# seat-bad-frame-pixels, no fake/zero pixels ever), and
# the CLI writes them atomically as a header+raw pixel
# file dwm_top paints. Membrane exact: no Wayland/KWin
# surface painted here; established=false always, stub
# seat is not a guest, no PC/VM/guest run (exact yes).
SVC_FRAME_INPUT = 87
FRAME_INPUT_VERSION = 1
FRAME_VERB_INPUT = 2
FRAME_VERB_SNAPSHOT = 4
FRAME_VERB_PULL_PIXELS = 5
FRAME_MAX_DIM = 1024
FRAME_MAX_PIXEL_BYTES = 61440
FRAME_MAX_SURFACES = 128

def _frame_common(verb, sid, session):
    return (struct.pack('<4I', FRAME_INPUT_VERSION, verb,
                        session, len(sid)) + sid.encode('ascii'))

def encode_frame_poll_request(sid, session, verb):
    """Mirror vmci-seat encode_frame_poll_request (poll-input /
    snapshot verbs; bridge consumes snapshot). None = bad
    sid/session/verb, fail closed before sending."""
    if (not _valid_sid(sid) or not isinstance(session, int)
            or isinstance(session, bool) or session < 1
            or verb not in (3, FRAME_VERB_SNAPSHOT)):
        return None
    return _frame_common(verb, sid, session)

def _valid_input_event(hwnd, kind, x, y, code, flags):
    """Mirror vmci-seat InputEvent::encode validation (svc74
    shape) exact: move/button/wheel/key rules, coord range."""
    vals = (hwnd, kind, x, y, code, flags)
    if any(not isinstance(v, int) or isinstance(v, bool)
           for v in vals):
        return False
    if hwnd < 1 or hwnd > 0xffffffffffffffff \
            or code < 0 or code > 0xffffffff \
            or flags < 0 or flags > 0xffffffff \
            or not (-32768 <= x <= 65535
                    and -32768 <= y <= 65535):
        return False
    if kind == 1:
        return code == 0 and flags == 0
    if kind == 2:
        return code <= 2 and flags in (1, 2)
    if kind == 3:
        d = code - 0x100000000 if code >= 0x80000000 else code
        return flags == 0 and d != 0 and -12000 <= d <= 12000
    if kind == 4:
        return (1 <= code <= 255 and not flags & ~7
                and bool(flags & 1) != bool(flags & 2))
    return False

def encode_frame_input_request(sid, session, seq, hwnd, kind,
                               x, y, code, flags):
    """Mirror vmci-seat encode_frame_input_request. None =
    cannot ride the wire, fail closed before sending."""
    if (not _valid_sid(sid) or not isinstance(session, int)
            or isinstance(session, bool) or session < 1
            or not isinstance(seq, int)
            or isinstance(seq, bool) or seq < 1
            or seq > 0x7fffffffffffffff
            or not _valid_input_event(hwnd, kind, x, y,
                                      code, flags)):
        return None
    return (_frame_common(FRAME_VERB_INPUT, sid, session)
            + struct.pack('<Qq', hwnd, seq)
            + struct.pack('<6I', kind, x & 0xffffffff,
                          y & 0xffffffff, code, flags, 0))

def parse_frame_input_result(data):
    """Mirror vmci-seat parse_frame_input_result exactly:
    header must agree with render, established=true is a lie,
    accepted and refusal text must not mix. None = malformed
    or lying reply."""
    if len(data) < SHELL_HDR_SIZE:
        return None
    f = struct.unpack('<6I', data[:SHELL_HDR_SIZE])
    if (f[0] != FRAME_INPUT_VERSION or f[1] > 1
            or not 1 <= f[2] <= 5 or f[3] != 0
            # accepted pull-pixels has a binary tail;
            # parse_frame_pull_result owns those exact
            or (f[1] == 1 and f[2] == FRAME_VERB_PULL_PIXELS)
            or len(data) != SHELL_HDR_SIZE + f[5]):
        return None
    try:
        text = data[SHELL_HDR_SIZE:].decode('utf-8')
    except UnicodeDecodeError:
        return None
    if ('frame-input established=false' not in text
            or 'membrane pattern/container payload only'
            not in text
            or 'no real Windows window' not in text):
        return None
    accepted = f[1] == 1
    if accepted and ('frame-input verb=' not in text
                     or 'frame-input refusal' in text):
        return None
    if not accepted and ('frame-input refusal: ' not in text
                         or 'frame-input verb=' in text):
        return None
    return {'accepted': accepted, 'verb': f[2], 'count': f[4],
            'established': False, 'text': text}

def seat_frame_input(sock, payload):
    """One svc87 record over an open seat stream -> result
    dict. Transport/status/malformed/lying reply raises
    SeatRefused whole; accepted=false is a real answer
    returned as-is, caller surfaces the exact reason."""
    if payload is None:
        raise SeatRefused('refused seat-bad-frame-record')
    try:
        sock.sendall(struct.pack('<II', SVC_FRAME_INPUT,
                                 len(payload)) + payload)
        service, length = struct.unpack(
            '<II', _recv_exact(sock, 8))
        if service != SVC_FRAME_INPUT:
            raise SeatRefused(
                'refused seat-service-mismatch want=87 got=%d'
                % service)
        if length > MAX_FRAME:
            raise SeatRefused('refused seat-oversize-frame')
        body = _recv_exact(sock, length) if length else b''
    except SeatRefused:
        raise
    except OSError as e:
        raise SeatRefused('refused seat-unreachable %s'
                          % (e.strerror or e))
    if len(body) < 4:
        raise SeatRefused('refused seat-malformed-reply')
    status = struct.unpack('<i', body[:4])[0]
    if status != STATUS_OK:
        raise SeatRefused('refused seat-status=0x%08x'
                          % (status & 0xffffffff))
    result = parse_frame_input_result(body[4:])
    if result is None:
        raise SeatRefused('refused seat-malformed-reply')
    return result

def _frame_refusal_reason(text):
    m = re.search(r'^frame-input refusal: (.+)$', text, re.M)
    return m.group(1) if m else 'unknown'

def _resolve_frame_binding(sock, armed):
    """svc86 snapshot -> armed tuple from seat truth.
    Returns ((sid, session, profile), 'seat'|'env-fallback').
    Drift/unarmed/incomplete/missing-or-mismatched markers
    refuse whole; caller sends no svc87 traffic on refusal.
    Unbound never paints/routes frame/input: no seat line and
    no env copy = refused unarmed-session."""
    result = seat_shell(sock, 'snapshot')
    if not result['accepted']:
        raise SeatRefused('refused seat-snapshot %s'
                          % _seat_refusal_reason(result['text']))
    records = snapshot_records(result['text'])
    seat = snapshot_binding(result['text'])
    source = 'seat'
    if seat is not None:
        if seat[0] == 'armed-record-incomplete':
            raise ValueError('refused armed-record-incomplete')
        if seat[0] == 'unarmed':
            if armed is not None:
                raise ValueError('refused armed-record-drift')
            raise ValueError('refused unarmed-session')
        seat_armed = (seat[1], seat[2], seat[3])
        if armed is not None and tuple(armed) != seat_armed:
            raise ValueError('refused armed-record-drift')
        armed = seat_armed
    elif armed is None:
        raise ValueError('refused unarmed-session')
    else:
        source = 'env-fallback'
    # markers must match the resolved tuple exact (same gate
    # the svc87 answerer applies seat-side), before svc87.
    _binding, refusal = _binding_refusal(records, armed)
    if refusal:
        raise ValueError(refusal)
    return tuple(armed), source

_SURFACE_SNAP = re.compile(
    r'^surface hwnd=(\d+) rail_surface=(\d+) seq=(\d+) '
    r'geometry=(-?\d+),(-?\d+) (\d+)x(\d+) format=(\d+) '
    r'nonzero-pixels=(\d+) checksum=([0-9a-f]{8}) '
    r'frames=(\d+) duplicates=(\d+)$')

def parse_frame_snapshot(text, armed):
    """svc87 snapshot render -> (surfaces, queued_input).
    Fail closed whole: bound line must equal the resolved
    armed tuple exact (else armed-record-drift), surface
    lines strict, duplicate hwnd / bad geometry / count
    mismatch refuse seat-bad-frame-snapshot, nothing paints
    from a torn snapshot."""
    lines = text.splitlines()
    bad = ValueError('refused seat-bad-frame-snapshot')
    if not lines or lines[0] != 'frame-input verb=snapshot':
        raise bad
    surfaces, seen, queued, counts = [], set(), None, None
    bound_seen = False
    for line in lines[1:]:
        if line.startswith('snapshot bound '):
            if bound_seen or surfaces:
                raise bad
            bound_seen = True
            want = ('snapshot bound sid=%s session=%d '
                    'profile=%s established=false' % armed)
            if line != want:
                raise ValueError('refused armed-record-drift')
            continue
        m = _SURFACE_SNAP.match(line)
        if m:
            if not bound_seen:
                raise bad
            (hwnd, rail, seq, x, y, w, h, fmt, nonzero,
             checksum, frames, dups) = m.groups()
            hwnd, rail, seq = int(hwnd), int(rail), int(seq)
            x, y, w, h = int(x), int(y), int(w), int(h)
            fmt, nonzero = int(fmt), int(nonzero)
            frames, dups = int(frames), int(dups)
            if (hwnd < 1 or hwnd in seen or rail < 1
                    or seq < 1 or w < 1 or h < 1
                    or w > FRAME_MAX_DIM or h > FRAME_MAX_DIM
                    or w * h * 4 > FRAME_MAX_PIXEL_BYTES
                    or fmt not in (1, 2) or nonzero > w * h
                    or frames < 1
                    or len(surfaces) >= FRAME_MAX_SURFACES):
                raise bad
            seen.add(hwnd)
            surfaces.append({
                'hwnd': hwnd, 'rail_surface': rail, 'seq': seq,
                'x': x, 'y': y, 'w': w, 'h': h, 'format': fmt,
                'nonzero_pixels': nonzero, 'checksum': checksum,
                'frames': frames, 'duplicates': dups})
            continue
        m = re.match(r'^frame-input surfaces=(\d+) '
                     r'queued-input=(\d+) refused=\d+ '
                     r'gen=\d+$', line)
        if m:
            counts = int(m.group(1)); queued = int(m.group(2))
            continue
        if line.startswith('frame-input established=false'):
            continue
        raise bad
    if not bound_seen or counts != len(surfaces) \
            or queued is None:
        raise bad
    return surfaces, queued

def frame_surfaces_from_seat(sock, armed=None):
    """Live presenter consumer: seat-fetched binding, then
    svc87 snapshot surfaces for that bound session only.
    Returns dict with surfaces + exact presenter lines;
    established=false always, pixels stay seat-side."""
    armed, source = _resolve_frame_binding(sock, armed)
    result = seat_frame_input(
        sock, encode_frame_poll_request(
            armed[0], armed[1], FRAME_VERB_SNAPSHOT))
    if not result['accepted']:
        raise SeatRefused('refused seat-frame-%s'
                          % _frame_refusal_reason(result['text']))
    if result['verb'] != FRAME_VERB_SNAPSHOT:
        raise SeatRefused('refused seat-malformed-reply')
    surfaces, queued = parse_frame_snapshot(result['text'],
                                            armed)
    if result['count'] != len(surfaces):
        raise ValueError('refused seat-bad-frame-snapshot')
    lines = [
        'frame|hwnd:%d|rail=%d|seq=%d|geometry=%d,%d %dx%d'
        '|format=%d|nonzero=%d|checksum=%s|frames=%d '
        'binding=bound established=false'
        % (s['hwnd'], s['rail_surface'], s['seq'], s['x'],
           s['y'], s['w'], s['h'], s['format'],
           s['nonzero_pixels'], s['checksum'], s['frames'])
        for s in surfaces]
    lines.append(
        'frame-surfaces count=%d queued-input=%d '
        'binding=bound source=%s established=false'
        % (len(surfaces), queued, source))
    return {'binding': 'bound', 'binding_source': source,
            'armed': armed, 'surfaces': surfaces,
            'queued_input': queued, 'established': False,
            'lines': lines}

def encode_frame_pull_request(sid, session, hwnd, seq,
                              checksum):
    """Mirror vmci-seat encode_frame_pull_request: name the
    surface by hwnd+seq+checksum from its snapshot record,
    so drift refuses seat-side. None = cannot ride wire."""
    if (not _valid_sid(sid) or not isinstance(session, int)
            or isinstance(session, bool) or session < 1
            or not isinstance(hwnd, int)
            or isinstance(hwnd, bool)
            or not 1 <= hwnd <= 0xffffffffffffffff
            or not isinstance(seq, int)
            or isinstance(seq, bool)
            or not 1 <= seq <= 0x7fffffffffffffff
            or not isinstance(checksum, int)
            or isinstance(checksum, bool)
            or not 0 <= checksum <= 0xffffffff):
        return None
    return (_frame_common(FRAME_VERB_PULL_PIXELS, sid, session)
            + struct.pack('<QQII', hwnd, seq, checksum, 0))

def frame_checksum(pixels):
    """Mirror vmci-seat frame_checksum (FNV-1a32) exact."""
    h = 0x811c9dc5
    for byte in pixels:
        h = ((h ^ byte) * 0x01000193) & 0xffffffff
    return h

_PIXELS_LINE = re.compile(
    r'^pixels hwnd=(\d+) rail_surface=(\d+) seq=(\d+) '
    r'geometry=(-?\d+),(-?\d+) (\d+)x(\d+) format=(\d+) '
    r'nonzero-pixels=(\d+) checksum=([0-9a-f]{8}) '
    r'pixel-bytes=(\d+)$')

def parse_frame_pull_result(data):
    """Mirror vmci-seat parse_frame_pull_result exactly:
    header + render text + pixel tail; accepted tail must
    match the render geometry/format/nonzero/checksum/
    pixel-bytes exact (bounded), refusals carry no tail.
    None = torn/short/oversize/drifted/lying reply."""
    if len(data) < SHELL_HDR_SIZE:
        return None
    f = struct.unpack('<6I', data[:SHELL_HDR_SIZE])
    if (f[0] != FRAME_INPUT_VERSION or f[1] > 1
            or f[2] != FRAME_VERB_PULL_PIXELS or f[3] != 0
            or len(data) < SHELL_HDR_SIZE + f[5]):
        return None
    try:
        text = data[SHELL_HDR_SIZE:
                    SHELL_HDR_SIZE + f[5]].decode('utf-8')
    except UnicodeDecodeError:
        return None
    pixels = data[SHELL_HDR_SIZE + f[5]:]
    if ('frame-input established=false' not in text
            or 'membrane pattern/container payload only'
            not in text
            or 'no real Windows window' not in text):
        return None
    accepted = f[1] == 1
    if not accepted:
        if (f[4] != 0 or pixels
                or 'frame-input refusal: ' not in text
                or 'frame-input verb=' in text):
            return None
        return {'accepted': False, 'verb': f[2],
                'count': f[4], 'established': False,
                'text': text, 'pixels': b''}
    if (f[4] != 1
            or 'frame-input verb=pull-pixels' not in text
            or 'frame-input refusal' in text):
        return None
    m = None
    for line in text.splitlines():
        mm = _PIXELS_LINE.match(line)
        if mm:
            if m is not None:
                return None
            m = mm
    if m is None:
        return None
    (hwnd, rail, seq, x, y, w, h, fmt, nonzero,
     checksum, pixel_bytes) = m.groups()
    w, h, fmt = int(w), int(h), int(fmt)
    nonzero, pixel_bytes = int(nonzero), int(pixel_bytes)
    if (w < 1 or h < 1 or w > FRAME_MAX_DIM
            or h > FRAME_MAX_DIM or fmt not in (1, 2)
            or pixel_bytes != w * h * 4
            or pixel_bytes > FRAME_MAX_PIXEL_BYTES
            or len(pixels) != pixel_bytes
            or '%08x' % frame_checksum(pixels) != checksum
            or sum(1 for i in range(0, len(pixels), 4)
                   if pixels[i] or pixels[i + 1]
                   or pixels[i + 2]) != nonzero):
        return None
    return {'accepted': True, 'verb': f[2], 'count': f[4],
            'established': False, 'text': text,
            'pixels': pixels,
            'surface': {'hwnd': int(hwnd),
                        'rail_surface': int(rail),
                        'seq': int(seq), 'x': int(x),
                        'y': int(y), 'w': w, 'h': h,
                        'format': fmt,
                        'nonzero_pixels': nonzero,
                        'checksum': checksum}}

def seat_frame_pull(sock, payload):
    """One svc87 pull-pixels record -> result dict.
    Transport/status/malformed/lying reply raises
    SeatRefused whole; accepted=false returned as-is."""
    if payload is None:
        raise SeatRefused('refused seat-bad-frame-record')
    try:
        sock.sendall(struct.pack('<II', SVC_FRAME_INPUT,
                                 len(payload)) + payload)
        service, length = struct.unpack(
            '<II', _recv_exact(sock, 8))
        if service != SVC_FRAME_INPUT:
            raise SeatRefused(
                'refused seat-service-mismatch want=87 got=%d'
                % service)
        if length > MAX_FRAME:
            raise SeatRefused('refused seat-oversize-frame')
        body = _recv_exact(sock, length) if length else b''
    except SeatRefused:
        raise
    except OSError as e:
        raise SeatRefused('refused seat-unreachable %s'
                          % (e.strerror or e))
    if len(body) < 4:
        raise SeatRefused('refused seat-malformed-reply')
    status = struct.unpack('<i', body[:4])[0]
    if status != STATUS_OK:
        raise SeatRefused('refused seat-status=0x%08x'
                          % (status & 0xffffffff))
    result = parse_frame_pull_result(body[4:])
    if result is None:
        raise SeatRefused('refused seat-bad-frame-pixels')
    return result

def frame_pixels_from_seat(sock, hwnd, armed=None):
    """Live pixel pull under the seat-fetched binding:
    svc86 snapshot resolves the armed tuple (drift /
    unarmed / incomplete refuse before any svc87 traffic),
    svc87 snapshot names the surface record, verb 5 pulls
    its bytes; bound line + every record field + length/
    checksum/nonzero must match exact or refuse whole.
    Unbound never paints; established=false always."""
    if (not isinstance(hwnd, int) or isinstance(hwnd, bool)
            or hwnd < 1):
        raise ValueError('refused bad-hwnd')
    armed, source = _resolve_frame_binding(sock, armed)
    result = seat_frame_input(
        sock, encode_frame_poll_request(
            armed[0], armed[1], FRAME_VERB_SNAPSHOT))
    if not result['accepted']:
        raise SeatRefused('refused seat-frame-%s'
                          % _frame_refusal_reason(result['text']))
    if result['verb'] != FRAME_VERB_SNAPSHOT:
        raise SeatRefused('refused seat-malformed-reply')
    surfaces, _queued = parse_frame_snapshot(result['text'],
                                             armed)
    if result['count'] != len(surfaces):
        raise ValueError('refused seat-bad-frame-snapshot')
    record = [s for s in surfaces if s['hwnd'] == hwnd]
    if len(record) != 1:
        raise ValueError('refused unknown-surface')
    record = record[0]
    pulled = seat_frame_pull(
        sock, encode_frame_pull_request(
            armed[0], armed[1], hwnd, record['seq'],
            int(record['checksum'], 16)))
    if not pulled['accepted']:
        raise SeatRefused('refused seat-frame-%s'
                          % _frame_refusal_reason(pulled['text']))
    want_bound = ('pull bound sid=%s session=%d '
                  'profile=%s established=false' % armed)
    if want_bound not in pulled['text'].splitlines():
        raise ValueError('refused armed-record-drift')
    got = pulled['surface']
    if any(got[k] != record[k] for k in
           ('hwnd', 'rail_surface', 'seq', 'x', 'y', 'w', 'h',
            'format', 'nonzero_pixels', 'checksum')):
        raise ValueError('refused pixel-drift')
    lines = [
        'frame-pixels|hwnd:%d|rail=%d|seq=%d|geometry=%d,%d '
        '%dx%d|format=%d|nonzero=%d|checksum=%s|'
        'pixel-bytes=%d binding=bound source=%s '
        'established=false'
        % (record['hwnd'], record['rail_surface'],
           record['seq'], record['x'], record['y'],
           record['w'], record['h'], record['format'],
           record['nonzero_pixels'], record['checksum'],
           len(pulled['pixels']), source)]
    return {'binding': 'bound', 'binding_source': source,
            'armed': armed, 'surface': record,
            'pixels': pulled['pixels'],
            'established': False, 'lines': lines}

def write_frame_pixel_file(path, pulled):
    """Atomic header+raw pixel file for dwm_top paint.
    Header names the bound surface record exact; dwm_top
    revalidates length/checksum/nonzero before painting,
    so a torn/drifted file paints REFUSED, never pixels."""
    s = pulled['surface']
    if pulled.get('established') is not False \
            or pulled.get('binding') != 'bound':
        raise ValueError('refused pixel-drift')
    header = ('rt-frame-pixels hwnd=%d rail=%d seq=%d '
              'geometry=%d,%d %dx%d format=%d nonzero=%d '
              'checksum=%s pixel-bytes=%d binding=bound '
              'source=%s established=false\n'
              % (s['hwnd'], s['rail_surface'], s['seq'],
                 s['x'], s['y'], s['w'], s['h'], s['format'],
                 s['nonzero_pixels'], s['checksum'],
                 len(pulled['pixels']),
                 pulled['binding_source']))
    d = os.path.dirname(os.path.abspath(path))
    os.makedirs(d, exist_ok=True)
    fd, tmp = tempfile.mkstemp(dir=d, prefix='.frame-pixels.',
                               suffix='.tmp')
    try:
        with os.fdopen(fd, 'wb') as fh:
            fh.write(header.encode('ascii'))
            fh.write(pulled['pixels'])
            fh.flush(); os.fsync(fh.fileno())
        os.replace(tmp, path)
    except BaseException:
        try: os.unlink(tmp)
        except OSError: pass
        raise
    return header.strip()

def route_frame_input_to_seat(sock, hwnd, seq, kind, x, y,
                              code, flags, armed=None):
    """Host input -> svc87 queue for the focused bound window
    only, under the seat-fetched binding. Bad event refuses
    before any seat traffic; seat refusal (unfocused /
    unknown / stale / duplicate-conflict) surfaces exact,
    never a fake queued claim."""
    if not _valid_input_event(hwnd, kind, x, y, code, flags) \
            or not isinstance(seq, int) \
            or isinstance(seq, bool) or seq < 1 \
            or seq > 0x7fffffffffffffff:
        raise ValueError('refused bad-input-event')
    armed, source = _resolve_frame_binding(sock, armed)
    result = seat_frame_input(
        sock, encode_frame_input_request(
            armed[0], armed[1], seq, hwnd, kind, x, y,
            code, flags))
    if not result['accepted']:
        raise SeatRefused('refused seat-frame-%s'
                          % _frame_refusal_reason(result['text']))
    if result['verb'] != FRAME_VERB_INPUT:
        raise SeatRefused('refused seat-malformed-reply')
    m = re.search(
        r'^input(?:-duplicate)? hwnd=(\d+) seq=(\d+)'
        r'(?: kind=(\d+) x=(-?\d+) y=(-?\d+) code=(\d+) '
        r'flags=(\d+))? (?:requeued=0 )?queued=(\d+)$',
        result['text'], re.M)
    if (not m or int(m.group(1)) != hwnd
            or int(m.group(2)) != seq
            or int(m.group(8)) != result['count']
            or (m.group(3) is not None
                and (int(m.group(3)), int(m.group(4)),
                     int(m.group(5)), int(m.group(6)),
                     int(m.group(7)))
                != (kind, x, y, code, flags))):
        raise SeatRefused('refused seat-malformed-reply')
    line = ('frame-input|hwnd:%d|seq=%d|kind=%d|queued=%d '
            'binding=bound source=%s established=false'
            % (hwnd, seq, kind, result['count'], source))
    return {'binding': 'bound', 'binding_source': source,
            'armed': armed, 'queued': result['count'],
            'established': False, 'lines': [line]}

_POINTER_LINE = re.compile(
    r'^frame-pointer hwnd=(\d+) seq=(\d+) kind=(\d+) '
    r'x=(-?\d+) y=(-?\d+) code=(\d+) flags=(\d+) '
    r'established=false$')
# Keyboard hop (2026-12-24 weave): svc87 kind 4 key events
# were valid on the wire (_valid_input_event) but no host
# record grammar carried them -- presenter routed pointer
# only, dwm_top emitted pointer only, so host keys never
# reached the guest window. frame-key is the exact mirror:
# VK code 1..255, flags down(1)/up(2) exclusive (+4 mod),
# x/y pinned 0 by route validation of kind 4 shape below.
_KEY_LINE = re.compile(
    r'^frame-key hwnd=(\d+) seq=(\d+) kind=4 '
    r'x=0 y=0 code=(\d+) flags=(\d+) '
    r'established=false$')
# Wheel hop (2026-12-25 weave): svc87 kind 3 wheel was
# valid on the wire (_valid_input_event) but no host
# record grammar carried it -- presenter routed pointer
# kind 2 + key kind 4 only, dwm_top emitted those only,
# so host scroll never reached the guest window.
# frame-wheel is the exact mirror: signed delta code
# nonzero -12000..12000 (vmci-seat wheel rule), flags
# pinned 0, surface-local x/y; delta rides the wire as
# u32 bits, converted here, never clamped/guessed.
_WHEEL_LINE = re.compile(
    r'^frame-wheel hwnd=(\d+) seq=(\d+) kind=3 '
    r'x=(-?\d+) y=(-?\d+) code=(-?\d+) flags=0 '
    r'established=false$')

def presenter_loop(sock, hwnd, out_path, ticks=1,
                   interval=0.0, armed=None, sleep=time.sleep,
                   on_tick=None, pointer_file=None, key_file=None, wheel_file=None):
    """Bounded live presenter loop (2026-12-24): relevance
    plain -- seat ring owns shared truth both sides paint
    into, one root/session/shell/profile; guest native
    frames must paint host-side live and host pointer input
    must reach the guest window, only for the bound
    one-user session, or it is two shells not one. Each
    tick re-resolves the seat-fetched binding and svc87
    snapshot (frame_surfaces_from_seat as-is); pixels are
    pulled (frame_pixels_from_seat as-is) and the pixel
    file repainted atomically only when the surface seq
    changed (or first paint). Unchanged seq pulls no
    pixels. Drift/unarmed/incomplete/torn/unknown/stale
    refuse that tick whole: old pixel file kept exact,
    never fake/zero pixels, never paint unbound, loop
    stays bounded and counts the refusal exact. Pointer
    records dwm_top appended to pointer_file (scripted
    harness input, labelled exact, no real Wayland
    pointer claim) route once each into the svc87 input
    queue via route_frame_input_to_seat under the same
    seat-fetched binding gate; bad record / hwnd mismatch
    / binding drift queue nothing and count input-refused.
    Keyboard records in key_file (frame-key kind=4, same
    scripted label, no real Wayland keyboard claim) route
    the identical way; bad VK/flags refuse via the same
    _valid_input_event gate, queue nothing. Wheel records
    in wheel_file (frame-wheel kind=3, same scripted
    label, no real Wayland wheel claim) route the
    identical way; zero/oversize delta refuses via the
    same gate, queue nothing.
    Membrane: stub seat is not a guest, pixel file is the
    presenter handoff (dwm_top bounded reload paints it),
    no Wayland/KWin/PC proof, established=false always."""
    _validate_watch_bounds(ticks, interval)
    if (not isinstance(hwnd, int) or isinstance(hwnd, bool)
            or hwnd < 1):
        raise ValueError('refused bad-hwnd')
    last_seq = None
    painted = unchanged = refused = 0
    input_queued = input_refused = 0
    seen_pointer, lines = set(), []
    for n in range(1, ticks + 1):
        reason = 'none'
        try:
            snap = frame_surfaces_from_seat(sock, armed=armed)
            record = [s for s in snap['surfaces']
                      if s['hwnd'] == hwnd]
            if len(record) != 1:
                raise ValueError('refused unknown-surface')
            seq = record[0]['seq']
            if last_seq is not None and seq < last_seq:
                raise ValueError('refused stale-seq')
            if seq == last_seq:
                unchanged += 1
            else:
                pulled = frame_pixels_from_seat(
                    sock, hwnd, armed=armed)
                pseq = pulled['surface']['seq']
                if last_seq is not None and pseq < last_seq:
                    raise ValueError('refused stale-seq')
                if pseq == last_seq:
                    unchanged += 1
                else:
                    write_frame_pixel_file(out_path, pulled)
                    painted += 1
                    last_seq = pseq
        except (ValueError, SeatRefused) as e:
            refused += 1
            reason = str(e)
        for in_file, in_re, in_name in (
                (pointer_file, _POINTER_LINE, 'pointer'),
                (key_file, _KEY_LINE, 'key'),
                (wheel_file, _WHEEL_LINE, 'wheel')):
            if in_file is None:
                continue
            try:
                with open(in_file) as fh:
                    ilines = [l.strip() for l in fh
                              if l.strip()]
            except OSError:
                ilines = None
                input_refused += 1
                if reason == 'none':
                    reason = ('refused %s-file-missing'
                              % in_name)
            for iline in ilines or []:
                if iline in seen_pointer:
                    continue
                seen_pointer.add(iline)
                m = in_re.match(iline)
                if not m or int(m.group(1)) != hwnd:
                    input_refused += 1
                    if reason == 'none':
                        reason = ('refused bad-%s-record'
                                  % in_name)
                    continue
                if in_name == 'key':
                    vals = [int(m.group(1)),
                            int(m.group(2)), 4, 0, 0,
                            int(m.group(3)),
                            int(m.group(4))]
                elif in_name == 'wheel':
                    vals = [int(m.group(1)),
                            int(m.group(2)), 3,
                            int(m.group(3)),
                            int(m.group(4)),
                            int(m.group(5)) & 0xffffffff, 0]
                else:
                    vals = [int(v) for v in m.groups()]
                try:
                    route_frame_input_to_seat(
                        sock, vals[0], vals[1], vals[2],
                        vals[3], vals[4], vals[5], vals[6],
                        armed=armed)
                    input_queued += 1
                except (ValueError, SeatRefused) as e:
                    input_refused += 1
                    if reason == 'none':
                        reason = str(e)
        line = ('frame-presenter|tick=%d|hwnd:%d|seq=%d|'
                'painted=%d|unchanged=%d|refused=%d|'
                'input-queued=%d|input-refused=%d|reason=%s '
                'binding=bound established=false'
                % (n, hwnd, last_seq or 0, painted, unchanged,
                   refused, input_queued, input_refused,
                   reason))
        lines.append(line)
        if on_tick is not None:
            on_tick(line)
        if n < ticks and interval:
            sleep(interval)
    return {'hwnd': hwnd, 'seq': last_seq or 0,
            'painted': painted, 'unchanged': unchanged,
            'refused': refused, 'input_queued': input_queued,
            'input_refused': input_refused, 'ticks': ticks,
            'established': False, 'lines': lines}

if __name__ == '__main__':
    args = sys.argv[1:]
    def _arg(flag):
        return args[args.index(flag) + 1]
    def _session():
        return ({'session_id': int(_arg('--session'))}
                if '--session' in args else None)
    def _catalog_assoc():
        # --catalog svc88 lines and/or --publish-catalog
        # rt-publish text (+ --profile-ref, the one profile):
        # published catalog becomes menu + association source.
        cat_lines, assoc_lines = [], []
        if '--catalog' in args:
            cat_lines = [l.strip() for l in
                         open(_arg('--catalog')) if l.strip()]
        if '--publish-catalog' in args:
            if '--profile-ref' not in args:
                raise ValueError('refused missing-profile-ref')
            pub_cat, assoc_lines = publish_state_inputs(
                open(_arg('--publish-catalog')).read(),
                _arg('--profile-ref'))
            cat_lines = cat_lines + pub_cat
        return cat_lines, assoc_lines
    def _armed():
        # svc82-armed record copied into env by host
        # orchestrator, same shape as dwm-top menu-launch:
        # none set = unbound; any set = whole tuple gated,
        # partial/malformed = armed-record-incomplete.
        sid = os.environ.get('RT_ARMED_SID', '')
        sess = os.environ.get('RT_ARMED_SESSION', '')
        prof = os.environ.get('RT_ARMED_PROFILE', '')
        if not (sid or sess or prof):
            return None
        if sess.isdigit() and not (len(sess) > 1
                                   and sess[0] == '0'):
            sess = int(sess)
        return (sid, sess, prof)
    try:
        if '--write' in args:
            # guest svc86 records stdin, kwin JSON, awake flag
            guest = [l.strip() for l in sys.stdin if l.strip()]
            kwin = json.load(open(_arg('--kwin')))
            armed = _armed()
            cat_lines, assoc_lines = _catalog_assoc()
            write_state(_arg('--write'), guest, kwin,
                        '--awake' in args, armed=armed,
                        catalog_records=cat_lines,
                        assoc_records=assoc_lines)
            print('wrote %s binding=%s established=false'
                  % (_arg('--write'),
                     'bound' if armed else 'unbound'))
        elif '--write-seat' in args:
            # live writer: svc86 snapshot off seat -> state file
            kwin = json.load(open(_arg('--kwin')))
            binding_out = []
            cat_lines, assoc_lines = _catalog_assoc()
            with connect_seat(_arg('--seat')) as sock:
                armed = _armed()
                write_state_from_seat(
                    _arg('--write-seat'), sock, kwin,
                    '--awake' in args, session=_session(),
                    armed=armed, binding_out=binding_out,
                    catalog_records=cat_lines,
                    assoc_records=assoc_lines)
            print('wrote %s binding=%s established=false'
                  % (_arg('--write-seat'),
                     binding_out[0] if binding_out else 'unbound'))
        elif '--watch-seat' in args:
            # svc90 watcher tick loop: bounded poll of the seat
            # writer; KWin JSON + capture-event file re-read per
            # tick, publish only on change, refusal stops whole.
            def _kwin():
                return json.load(open(_arg('--kwin')))
            def _captures():
                if '--capture-events' not in args:
                    return []
                try:
                    return open(_arg('--capture-events')).readlines()
                except OSError:
                    raise ValueError(
                        'refused capture-events-missing %s'
                        % _arg('--capture-events'))
            catalog_records, assoc_records = _catalog_assoc()
            try:
                ticks = int(_arg('--ticks')) \
                    if '--ticks' in args else 1
                interval = float(_arg('--interval')) \
                    if '--interval' in args else 0.0
            except ValueError:
                raise ValueError('refused bad-ticks-or-interval')
            _validate_watch_bounds(ticks, interval)
            with connect_seat(_arg('--seat')) as sock:
                watch_loop(_arg('--watch-seat'), sock, _kwin,
                           '--awake' in args,
                           catalog_records=catalog_records,
                           session=_session(), ticks=ticks,
                           interval=interval, armed=_armed(),
                           capture_events=_captures,
                           assoc_records=assoc_records,
                           on_tick=lambda t: print(t['line'],
                                                   flush=True))
        elif '--click' in args:
            if _arg('--click').strip().startswith(
                    ('toast-click|', 'toast-dismiss|')):
                # Toast click/dismiss persists the
                # removal into the state file (seat
                # toast truth), refusal leaves it
                # untouched exact.
                out = persist_toast_remove(
                    _arg('--state'), _arg('--click'),
                    session=_session(), armed=_armed())
            elif _arg('--click').strip().startswith(
                    'task-reorder'):
                # Drag commit persists into the state
                # file (seat order truth), refusal
                # leaves it untouched exact.
                out = persist_task_order(
                    _arg('--state'), _arg('--click'),
                    session=_session(), armed=_armed())
            else:
                state = open(_arg('--state')).read()
                out = sink(state, _arg('--click'),
                           session=_session(),
                           armed=_armed())
            for line in out:
                print(line)
            if out[0].startswith('refused'):
                sys.exit(2)
        elif '--click-seat' in args:
            state = open(_arg('--state')).read()
            with connect_seat(_arg('--seat')) as sock:
                out = sink_to_seat(state, _arg('--click-seat'),
                                   sock, session=_session(),
                                   armed=_armed())
            for line in out:
                print(line)
            if out[0].startswith('refused'):
                sys.exit(2)
        elif '--frame-surfaces' in args:
            # svc87 presenter surfaces under seat-fetched
            # binding; refusal prints exact, exits 2/6.
            with connect_seat(_arg('--seat')) as sock:
                out = frame_surfaces_from_seat(
                    sock, armed=_armed())
            for line in out['lines']:
                print(line)
        elif '--frame-pixels' in args:
            # 'hwnd' + --seat + --out: pull deposited pixels
            # under seat-fetched binding, write pixel file
            # for dwm_top paint; refusal writes nothing.
            try:
                hwnd = int(_arg('--frame-pixels'))
            except ValueError:
                raise ValueError('refused bad-hwnd')
            with connect_seat(_arg('--seat')) as sock:
                out = frame_pixels_from_seat(
                    sock, hwnd, armed=_armed())
            write_frame_pixel_file(_arg('--out'), out)
            for line in out['lines']:
                print(line)
        elif '--frame-input' in args:
            # 'hwnd,seq,kind,x,y,code,flags' -> svc87 queue
            # for the focused bound window only.
            try:
                vals = [int(v) for v in
                        _arg('--frame-input').split(',')]
                if len(vals) != 7:
                    raise ValueError
            except ValueError:
                raise ValueError('refused bad-input-event')
            with connect_seat(_arg('--seat')) as sock:
                out = route_frame_input_to_seat(
                    sock, *vals, armed=_armed())
            for line in out['lines']:
                print(line)
        elif '--frame-presenter' in args:
            # bounded live loop: 'hwnd' + --seat + --out,
            # --ticks/--interval bounds, optional
            # --pointer-file/--key-file/--wheel-file dwm_top
            # scripted records
            # routed under the same binding. Any refused
            # tick/input exits 2 exact, old frame kept.
            try:
                hwnd = int(_arg('--frame-presenter'))
                ticks = int(_arg('--ticks')) \
                    if '--ticks' in args else 1
                interval = float(_arg('--interval')) \
                    if '--interval' in args else 0.0
            except ValueError:
                raise ValueError(
                    'refused bad-hwnd-or-ticks-or-interval')
            _validate_watch_bounds(ticks, interval)
            with connect_seat(_arg('--seat')) as sock:
                out = presenter_loop(
                    sock, hwnd, _arg('--out'), ticks=ticks,
                    interval=interval, armed=_armed(),
                    pointer_file=(_arg('--pointer-file')
                                  if '--pointer-file' in args
                                  else None),
                    key_file=(_arg('--key-file')
                              if '--key-file' in args
                              else None),
                    wheel_file=(_arg('--wheel-file')
                                if '--wheel-file' in args
                                else None),
                    on_tick=lambda l: print(l, flush=True))
            print('frame-presenter done ticks=%d seq=%d '
                  'painted=%d unchanged=%d refused=%d '
                  'input-queued=%d input-refused=%d '
                  'established=false'
                  % (out['ticks'], out['seq'], out['painted'],
                     out['unchanged'], out['refused'],
                     out['input_queued'],
                     out['input_refused']))
            if out['refused'] or out['input_refused']:
                sys.exit(2)
    except SeatRefused as e:
        print(str(e))
        sys.exit(6 if 'seat-unreachable' in str(e)
                 or 'seat-eof' in str(e) else 2)
    except ValueError as e:
        print(str(e))
        sys.exit(2)
    print('established=false', file=sys.stderr)
