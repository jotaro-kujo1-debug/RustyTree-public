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
    'tray-click|<id>'. Re-validated against current state: stale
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
    records = ['tray-add|%s|%s' % (t['id'], t['title'])
               for t in state['tray']]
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
        if rid.startswith('linux:'):
            internal = rid[len('linux:'):]
            return [route, mline, 'kwin-raise-script',
                    weston_nest.KWIN_RAISE_SCRIPT % internal]
        return [route, mline, f'svc86-click|{rid}']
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
        return [launch_split.intent_line(d), mline,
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
    r'surface=(\d+)$')
_TRAY_SNAP = re.compile(r'^tray (\S+) tip=(.*)$')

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
        m = _WIN_SNAP.match(line)
        if m:
            wid, group, title, focused, surface = m.groups()
            # group/title split is first ' title=' by regex
            # backtracking; a group containing that token or a
            # title containing ' focused=' would misparse, so
            # refuse the ambiguous snapshot whole.
            if (not group or ' title=' in group
                    or ' focused=' in title
                    or '|' in group or '|' in title
                    or not wid.startswith('hwnd:')
                    or int(surface) == 0 or wid in win_ids):
                raise ValueError('refused seat-bad-snapshot')
            win_ids.add(wid)
            records.append('win|%s|%s|%s|%s|%s'
                           % (wid, group, title, focused, surface))
            continue
        m = _TRAY_SNAP.match(line)
        if m:
            tid, tip = m.groups()
            if '|' in tip or tid in tray_ids:
                raise ValueError('refused seat-bad-snapshot')
            tray_ids.add(tid)
            records.append('tray-add|%s|%s' % (tid, tip))
            continue
        raise ValueError('refused seat-bad-snapshot')
    if counts != (len(win_ids), len(tray_ids)):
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

def sink_to_seat(state_text, click_record, sock, session=None,
                 armed=None):
    """Sink + seat: route via sink() first (stale/broken/armed
    mismatch refuse before any seat traffic), then send the
    svc86 intent it emitted (click|<id> / tray-click|<id>) over
    the seat. Seat refusal/transport failure returns refusal +
    marker line only, never a partial success claim. No svc86
    intent (linux click, asleep start, launch, profile-sync)
    sends nothing and says seat|none exact."""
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
    if not records:
        return out + ['seat|none established=false']
    try:
        for record in records:
            result = seat_shell(sock, record)
            if not result['accepted']:
                return ['refused seat-%s'
                        % _seat_refusal_reason(result['text']),
                        mline]
    except SeatRefused as e:
        return [str(e), mline]
    return out + ['seat|svc86|accepted=1|wins=%d|tray=%d '
                  'established=false'
                  % (result['wins'], result['tray'])]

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
    except SeatRefused as e:
        print(str(e))
        sys.exit(6 if 'seat-unreachable' in str(e)
                 or 'seat-eof' in str(e) else 2)
    except ValueError as e:
        print(str(e))
        sys.exit(2)
    print('established=false', file=sys.stderr)
