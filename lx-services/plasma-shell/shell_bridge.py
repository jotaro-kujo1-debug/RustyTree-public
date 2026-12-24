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

def build_state(guest_records, kwin_windows, guest_awake, catalog_records=(),
                armed=None):
    """Merged state text. Fail closed whole: binding gate
    first (armed mismatch paints nothing), duplicate/stale/
    bad refused by cores; two-focused refused by parse_state."""
    _binding, refusal = _binding_refusal(guest_records, armed)
    if refusal: raise ValueError(refusal)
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

def write_state(path, guest_records, kwin_windows, guest_awake,
                catalog_records=(), armed=None):
    """Build + atomic publish. On refusal the old state file is
    untouched exact (fail closed, no partial bar)."""
    return _publish(path, build_state(guest_records, kwin_windows,
                                      guest_awake, catalog_records,
                                      armed=armed))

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

def sink(state_text, click_record, session=None, armed=None):
    """Widget click record -> action lines for owning side.
    Shapes widgets emit: 'click <id> route=...', 'start route=...',
    'tray-click|<id>', 'task <restore|minimize|close> <id> route=...'. Re-validated against current state: stale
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
        # Close): route recomputed from state exact,
        # widget claim never trusted. Linux actions emit
        # the KWin script for the owning side; guest
        # Restore rides svc86 click (restore chain +
        # focus to modal target, seat re-derives);
        # guest Minimize/Close emit host-originated
        # svc86 intent verbs task-minimize/task-close
        # (seat queues minimize/close intents, guest
        # truth min state never faked host-side).
        parts = rec.split()
        action = parts[1] if len(parts) > 1 else ''
        rid = parts[2] if len(parts) > 2 else ''
        route = plasma_shell.task_menu_route(state, rid,
                                             action)
        if route.startswith('refused'): return [route]
        if rid.startswith('linux:'):
            internal = rid[len('linux:'):]
            script = {'minimize':
                          weston_nest.KWIN_MINIMIZE_SCRIPT,
                      'restore':
                          weston_nest.KWIN_RESTORE_SCRIPT,
                      'close':
                          weston_nest.KWIN_CLOSE_SCRIPT}[action]
            return [route, mline,
                    'kwin-%s-script' % action,
                    script % internal]
        if action == 'restore':
            target = plasma_shell.modal_target(state, rid)
            if target is None: return ['refused modal-cycle']
            return [route, mline, f'svc86-click|{target}']
        return [route, mline,
                f'svc86 task-{action}|{rid}']
    if rec.startswith('dismiss '):
        rid = rec.split()[1] if len(rec.split()) > 1 else ''
        route = plasma_shell.dismiss_route(state, rid)
        if route.startswith('refused'): return [route]
        return [route, mline, f'svc86 dismiss|{rid}']
    if rec.startswith('start'):
        route = plasma_shell.start_route(state)
        out = [route, mline, 'host-menu']
        if state['guest_awake']: out.append('svc86 tray-click|tray:start')
        else: out.append('power-on-available')
        return out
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
    r'( grab=1)?( min=1)?( hidden=1)?'
    r'(?: icon=(\S+))?$')
# Snapshot tray line: tip may carry spaces; hidden=1 /
# icon=<ref> are seat suffixes only as exact trailing
# tokens in that order (2026-12-24 tray hidden/overflow
# + icon-ref). A tip literally ending ' hidden=1' or
# ' icon=x' reads as suffix -- same shape as win
# hidden=1/icon=, labelled exact.
_TRAY_SNAP = re.compile(
    r'^tray (\S+) tip=(.*?)( hidden=1)?(?: icon=(\S+))?$')

def _tray_record(t):
    """State tray entry -> svc86-shaped record, hidden
    + icon truth carried trailing when set (markers
    never: parse_state refuses marker icon whole)."""
    rec = 'tray-add|%s|%s' % (t['id'], t['title'])
    if t.get('hidden'): rec += '|hidden:1'
    if t.get('icon') and t['icon'] != '-':
        rec += '|icon:%s' % t['icon']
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
    hidden_claims = {}
    counts = None
    seen_pending = seen_binding = False
    for line in lines[1:]:
        if line.startswith('taskbar groups='):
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
             kind, modal, geom, grab, minf, hiddenf,
             icon) = \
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
                    or (hiddenf is not None and owner is None)
                    or (icon is not None and (len(icon) > 256
                        or '|' in icon))):
                raise ValueError('refused seat-bad-snapshot')
            win_ids.add(wid)
            rec = ('win|%s|%s|%s|%s|%s'
                   % (wid, group, title, focused, surface))
            if owner is not None or modal or geom \
                    or grab or minf:
                rec += '|%s|%s' % (owner or '-',
                                   kind or 'top')
            if modal or geom or grab or minf:
                rec += '|%s|%s' % ('1' if modal else '0',
                                   geom or '-')
            if grab or minf:
                rec += '|%s|%s' % ('1' if grab else '0',
                                   '1' if minf else '0')
            if icon:
                # full prefix so icon lands in field 13 exact
                if not (owner is not None or modal or geom
                        or grab or minf):
                    rec += '|-|top|0|-|0|0'
                elif not (modal or geom or grab or minf):
                    rec += '|0|-|0|0'
                elif not (grab or minf):
                    rec += '|0|0'
                rec += '|%s' % icon
            hidden_claims[wid] = hiddenf is not None
            records.append(rec)
            continue
        m = _TRAY_SNAP.match(line)
        if m:
            tid, tip, hiddenf, icon = m.groups()
            if ('|' in tip or tid in tray_ids
                    or (icon is not None and (
                        tid in ('tray:start',
                                'tray:identity',
                                'tray:profile')
                        or len(icon) > 256
                        or icon == '-'
                        or '|' in icon))):
                raise ValueError('refused seat-bad-snapshot')
            tray_ids.add(tid)
            records.append('tray-add|%s|%s%s%s'
                           % (tid, tip,
                              '|hidden:1' if hiddenf else '',
                              '|icon:%s' % icon if icon
                              else ''))
            continue
        raise ValueError('refused seat-bad-snapshot')
    if counts != (len(win_ids), len(tray_ids)):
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
                     catalog_records=(), session=None, armed=None):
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
                       catalog_records, armed=armed)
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
                          armed=None, binding_out=None):
    """Live writer: svc86 snapshot off the seat -> merged state
    publish. Refused snapshot, torn snapshot, broken identity
    markers, or armed-session mismatch/absent markers refuse
    whole and the old state file stays untouched. Absent
    markers with no armed session publish honest unbound.
    established=false always."""
    text, _markers, binding = _seat_state_text(
        sock, kwin_windows, guest_awake, catalog_records, session,
        armed=armed)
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
               armed=None):
    """One watcher tick: validate capture events first (bad
    capture = zero seat traffic), snapshot the seat, refuse
    whole on any mismatch, publish atomically only on change.
    Returns {'changed','capture','markers','established','line'}."""
    captures = validate_capture_events(capture_events,
                                       catalog_records, session)
    text, markers, binding = _seat_state_text(
        sock, kwin_windows, guest_awake, catalog_records, session,
        armed=armed)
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
               on_tick=None, armed=None):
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
                          armed=armed)
        tick['tick'] = n
        tick['line'] = tick['line'].replace(
            'svc90 watch-tick|', 'svc90 watch-tick|tick=%d|' % n, 1)
        out.append(tick)
        if on_tick is not None:
            on_tick(tick)
        if n < ticks and interval:
            sleep(interval)
    return out

def _resolve_sink_binding(sock, armed):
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
            return None, 'seat-unarmed'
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
    return armed, source

def sink_to_seat(state_text, click_record, sock, session=None,
                 armed=None):
    """Sink + seat: fetch the armed record from the seat
    first (_resolve_sink_binding; drift/unarmed+env/
    incomplete/malformed/marker mismatch refuse whole, no
    click sent), route via sink() under that tuple (stale/
    broken/state-marker mismatch refuse, no click sent),
    then send the svc86 intent it emitted (click|<id> /
    tray-click|<id> / task-minimize|<id> / task-close|<id> /
    dismiss|<id> / launch|<app-id>|guest for a guest-side
    Start choice, right-click or preferred)
    over the seat. Accepted output carries
    a binding-source line (seat|seat-unarmed|env-fallback|
    legacy-unbound) before the seat line. Seat refusal/
    transport failure on the click returns refusal + marker
    line only, never a partial success claim; snapshot
    fetch failure returns the single refusal line. No svc86
    intent (linux click, asleep start, host launch,
    profile-sync)
    sends no click and says seat|none exact. No-seat sink()
    path unchanged (env copy gate, same rc/shape)."""
    try:
        armed, source = _resolve_sink_binding(sock, armed)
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
        elif line.startswith('svc86 task-minimize|'):
            records.append(
                'task-minimize|'
                + line[len('svc86 task-minimize|'):])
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
    sline = 'binding-source|%s established=false' % source
    if not records:
        return out + [sline, 'seat|none established=false']
    try:
        for record in records:
            result = seat_shell(sock, record)
            if not result['accepted']:
                return ['refused seat-%s'
                        % _seat_refusal_reason(result['text']),
                        mline]
    except SeatRefused as e:
        return [str(e), mline]
    return out + [sline,
                  'seat|svc86|accepted=1|wins=%d|tray=%d '
                  'established=false'
                  % (result['wins'], result['tray'])]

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

def presenter_loop(sock, hwnd, out_path, ticks=1,
                   interval=0.0, armed=None, sleep=time.sleep,
                   on_tick=None, pointer_file=None):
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
        if pointer_file is not None:
            try:
                with open(pointer_file) as fh:
                    plines = [l.strip() for l in fh
                              if l.strip()]
            except OSError:
                plines = None
                input_refused += 1
                if reason == 'none':
                    reason = 'refused pointer-file-missing'
            for pline in plines or []:
                if pline in seen_pointer:
                    continue
                seen_pointer.add(pline)
                m = _POINTER_LINE.match(pline)
                if not m or int(m.group(1)) != hwnd:
                    input_refused += 1
                    if reason == 'none':
                        reason = 'refused bad-pointer-record'
                    continue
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
            write_state(_arg('--write'), guest, kwin,
                        '--awake' in args, armed=armed)
            print('wrote %s binding=%s established=false'
                  % (_arg('--write'),
                     'bound' if armed else 'unbound'))
        elif '--write-seat' in args:
            # live writer: svc86 snapshot off seat -> state file
            kwin = json.load(open(_arg('--kwin')))
            binding_out = []
            with connect_seat(_arg('--seat')) as sock:
                armed = _armed()
                write_state_from_seat(
                    _arg('--write-seat'), sock, kwin,
                    '--awake' in args, session=_session(),
                    armed=armed, binding_out=binding_out)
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
            catalog_records = ()
            if '--catalog' in args:
                catalog_records = [l.strip() for l in
                                   open(_arg('--catalog'))
                                   if l.strip()]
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
                           on_tick=lambda t: print(t['line'],
                                                   flush=True))
        elif '--click' in args:
            state = open(_arg('--state')).read()
            out = sink(state, _arg('--click'),
                       session=_session(), armed=_armed())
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
            # --pointer-file dwm_top scripted pointer records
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
