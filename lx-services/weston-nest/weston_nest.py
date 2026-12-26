#!/usr/bin/env python3
"""Nested-Weston shell seam (membrane, established=false).

Relevance: Windows apps natively on Linux as one shell. RetroBar/RAIL
surface presented by Weston nested in KWin (wayland backend, as-is,
no donor code changed); KWin window list fed into the same svc86-shaped
merged taskbar records guest records use, so Linux windows appear in
the bar beside guest windows and clicks route to the owning side.
No PC/VM/guest run. Guest run only Mikal exact yes.
"""
import json, re, sys

MAX_WINS = 128
ID_RE = re.compile(r'[^A-Za-z0-9_.:-]')

def clean(s, limit):
    s = ''.join(c if 32 <= ord(c) < 127 and c != '|' else ' ' for c in str(s))
    return ' '.join(s.split())[:limit].strip()

def linux_id(internal_id):
    return 'linux:' + ID_RE.sub('-', str(internal_id))[:57]

def kwin_to_records(windows):
    """KWin scripting windowList JSON -> svc86-shaped win records.
    Each: {internalId, caption, resourceClass, active, minimized,
    skipTaskbar, dock, desktopWindow}. Fail closed whole poll."""
    if not isinstance(windows, list) or len(windows) > MAX_WINS:
        raise ValueError('bad-window-list')
    records, seen = [], set()
    for w in windows:
        if not isinstance(w, dict):
            raise ValueError('bad-window')
        if w.get('skipTaskbar') or w.get('dock') or w.get('desktopWindow'):
            continue
        wid = linux_id(w.get('internalId', ''))
        if wid == 'linux:' or wid in seen:
            raise ValueError('duplicate-or-empty-id')
        seen.add(wid)
        group = clean(w.get('resourceClass') or 'linux', 32) or 'linux'
        caption = clean(w.get('caption') or '', 128)
        title = caption or group
        focused = 1 if w.get('active') and not w.get('minimized') else 0
        # surface=none: Linux windows are host surfaces, no RAIL id.
        # Task-button tooltip (2026-12-24): real caption
        # hover truth, tooltip:- when no caption known,
        # never the group label dressed as hover truth.
        records.append(f"win|{wid}|{group}|{title}|{focused}|none"
                       f"|tooltip:{caption or '-'}")
    return records

def merge_records(guest_records, linux_records):
    """Guest svc86 records + Linux records, duplicate id refused whole."""
    ids = set()
    for r in guest_records + linux_records:
        parts = r.split('|')
        if len(parts) < 2 or parts[0] not in ('win', 'win-remove',
                'tray-add', 'tray-update', 'tray-remove',
                'pin-add', 'pin-update', 'pin-remove',
                'toast-add', 'toast-remove',
                'jump-add', 'jump-remove'):
            raise ValueError('unknown-record')
        if parts[0] == 'win':
            if parts[1] in ids:
                raise ValueError('duplicate-window ' + parts[1])
            ids.add(parts[1])
    return guest_records + linux_records

def click_route(record_id, merged_records):
    """Bar click -> owning side. linux:* raises via KWin scripting
    (workspace.activeWindow = w, host permission, no urgency flash);
    hwnd:* activates in guest via svc86 focus intent. Modal owner
    cannot take focus (2026-12-24): 10-field modal=1 owned child
    redirects route=guest-focus-modal, cycle refused whole.
    Minimized chain (12-field min=1) appends restore=[...]
    (2026-12-24 grab/dismiss + minimize coupling).
    Task-button toggle (2026-12-24): clicking the
    already-focused top window minimizes it (guest
    task-minimize kind 5 / linux KWin minimize), same
    record plasma_shell.click_route emits; minimized
    restores, modal child takes the click, no toggle."""
    by0 = {}
    for r in merged_records:
        p = r.split('|')
        # Trailing task-button tooltip strips for the
        # field-count shape (plasma validated text).
        if p[0] == 'win' and p[-1].startswith('tooltip:'):
            p = p[:-1]
        if p[0] == 'win' and len(p) in (6, 8, 10, 12, 13, 14):
            by0[p[1]] = p
    if record_id not in by0:
        return f"refused stale-window {record_id}"
    if record_id.startswith('linux:'):
        if by0[record_id][4] == '1':
            return (f"task minimize {record_id} "
                    f"route=kwin-minimize toggle=1")
        return f"click {record_id} route=kwin-raise"
    modal_child = {}
    for r in merged_records:
        p = r.split('|')
        if len(p) >= 10 and p[0] == 'win' and p[8] == '1' \
                and p[7] == 'owned':
            modal_child.setdefault(p[6], []).append(p[1])
    cur, seen = record_id, {record_id}
    while cur in modal_child:
        cur = sorted(modal_child[cur])[0]
        if cur in seen:
            return "refused modal-cycle"
        seen.add(cur)
    by = by0
    restore, seen2, walk = [], set(), cur
    while walk not in seen2:
        seen2.add(walk)
        p = by.get(walk)
        if not p:
            break
        if len(p) >= 12 and p[11] == '1':
            restore.append(walk)
        if len(p) < 8 or p[7] == 'top':
            break
        walk = p[6]
    suffix = (f" restore=[{','.join(reversed(restore))}]"
              if restore else "")
    p0 = by0[record_id]
    if (cur == record_id and p0[4] == '1'
            and (len(p0) < 8 or p0[7] == 'top')
            and not (len(p0) >= 12 and p0[11] == '1')):
        return (f"task minimize {record_id} "
                f"route=guest-minimize toggle=1")
    if cur != record_id:
        return (f"click {record_id} route=guest-focus-modal "
                f"modal={cur}{suffix}")
    return f"click {record_id} route=guest-focus{suffix}"

def dismiss_route(record_id, merged_records):
    """Host outside-click on grabbed popup (12-field
    grab=1) routes dismiss intent to guest; bad tokens
    refuse whole (svc86 dismiss mirror)."""
    for r in merged_records:
        p = r.split('|')
        if p[0] == 'win' and p[-1].startswith('tooltip:'):
            p = p[:-1]
        if p[0] == 'win' and len(p) in (6, 8, 10, 12) \
                and p[1] == record_id:
            if len(p) < 8 or p[7] != 'popup':
                return "refused bad-dismiss"
            if len(p) != 12 or p[10] != '1':
                return "refused not-grabbed"
            return (f"dismiss {record_id} "
                    f"route=guest-dismiss grab=1")
    return f"refused stale-window {record_id}"

def nested_weston_argv(socket='rustytree-weston', width=1920, height=1040):
    """Launch shape only (membrane, not run here): Weston as a Wayland
    client nested in KWin; RAIL/FreeRDP + RetroBar surface clients
    connect to its socket. Windowed, never fullscreen trap."""
    return ['weston', '--backend=wayland', f'--socket={socket}',
            f'--width={width}', f'--height={height}', '--xwayland']

KWIN_LIST_SCRIPT = """// KWin 6 scripting: enumerate windows, report via callDBus.
// workspace.windowList(), caption, resourceClass, internalId,
// activeWindow -- see README sources.
const rows = [];
for (const w of workspace.windowList()) {
  rows.push({internalId: String(w.internalId), caption: w.caption,
    resourceClass: w.resourceClass, active: w === workspace.activeWindow,
    minimized: !!w.minimized, skipTaskbar: !!w.skipTaskbar,
    dock: !!w.dock, desktopWindow: !!w.desktopWindow});
}
callDBus('org.rustytree.ShellSeat', '/', 'org.rustytree.ShellSeat',
  'WindowList', JSON.stringify(rows));
"""

# Painted linux: ids are linux_id()-sanitized (raw KWin
# internalId is a braced uuid, '{...}', which never equals
# the sanitized '-...-' the state file carries), so every
# script below sanitizes String(w.internalId) the exact
# linux_id way (same char class, same 57 slice) before
# comparing -- previously the raw compare matched nothing
# and a linux task-button click was a silent no-op even
# where a script executor existed. kwin_to_records refuses
# duplicate sanitized ids whole, so the match is unique
# within painted truth. (2026-12-25 weave)
KWIN_RAISE_SCRIPT = """// Raise one Linux window by internalId (host-side permission).
for (const w of workspace.windowList()) {
  if (String(w.internalId).replace(/[^A-Za-z0-9_.:-]/g, '-').slice(0, 57) === '%s') {
    if (w.minimized) w.minimized = false;
    workspace.activeWindow = w;
  }
}
"""

# Classic task-menu KWin scripts (2026-12-24): linux:*
# Restore/Minimize/Close stay host-side, same internalId
# match as RAISE. minimized is read/write in KWin 6
# scripting; closeWindow() is the Window close call.
# Idempotent: linux records carry no minimized field, so
# Restore on a visible window just raises it. Membrane,
# not run on PC here.
KWIN_MINIMIZE_SCRIPT = """// Minimize one Linux window by internalId.
for (const w of workspace.windowList()) {
  if (String(w.internalId).replace(/[^A-Za-z0-9_.:-]/g, '-').slice(0, 57) === '%s') {
    w.minimized = true;
  }
}
"""

KWIN_RESTORE_SCRIPT = """// Restore one Linux window by internalId.
for (const w of workspace.windowList()) {
  if (String(w.internalId).replace(/[^A-Za-z0-9_.:-]/g, '-').slice(0, 57) === '%s') {
    if (w.minimized) w.minimized = false;
    workspace.activeWindow = w;
  }
}
"""

# Maximize (2026-12-24 weave): KWin 6 Window.setMaximize
# (true,true) full maximize, maximizeMode 3 = full
# (KDE KWin scripting API, develop.kde.org/docs/plasma/
# kwin/api). Membrane, not run on PC here.
KWIN_MAXIMIZE_SCRIPT = """// Maximize one Linux window by internalId.
for (const w of workspace.windowList()) {
  if (String(w.internalId).replace(/[^A-Za-z0-9_.:-]/g, '-').slice(0, 57) === '%s') {
    if (w.minimized) w.minimized = false;
    w.setMaximize(true, true);
    workspace.activeWindow = w;
  }
}
"""

KWIN_CLOSE_SCRIPT = """// Close one Linux window by internalId.
for (const w of workspace.windowList()) {
  if (String(w.internalId).replace(/[^A-Za-z0-9_.:-]/g, '-').slice(0, 57) === '%s') {
    w.closeWindow();
  }
}
"""

if __name__ == '__main__':
    data = json.load(sys.stdin)
    for r in kwin_to_records(data):
        print(r)
    print('established=false', file=sys.stderr)

def start_route(guest_awake):
    """Start button: bar owns both calls. Host menu opens instantly
    on Linux side (compositor-owned, focusable); guest Open-Shell
    menu intent queued over svc86 tray-click|tray:start when awake.
    Never depends on marker-window focus."""
    if guest_awake:
        return 'start route=host-menu+guest-intent tray-click|tray:start'
    return 'start route=host-menu guest-asleep power-on-available'

def clock_route(expanded=False):
    """Tray clock click (2026-12-24): host calendar
    flyout toggle, plasma_shell.clock_route mirror
    exact. Host clock truth, guest awake/asleep
    changes nothing, no svc86 guest intent queued."""
    return ('clock-click route=host-calendar open=%d'
            % (1 if expanded else 0))

def clock_context_route(expanded=False):
    """Clock right-click (2026-12-24): host taskbar
    context menu toggle, plasma_shell mirror exact.
    Host truth, no svc86 guest intent queued."""
    return ('clock-context route=host-taskbar-menu '
            'open=%d' % (1 if expanded else 0))

def clock_menu_route(action):
    """Clock-menu entry route, plasma_shell mirror
    exact: Adjust date/time / Taskbar settings host
    routes only, marker/bad action refuse whole."""
    if action in ('tray:start', 'tray:identity',
                  'tray:profile'):
        return f'refused marker-clock {action}'
    if action == 'adjust-date-time':
        return ('clock-menu adjust-date-time '
                'route=host-datetime')
    if action == 'taskbar-settings':
        return ('clock-menu taskbar-settings '
                'route=host-taskbar-settings')
    return f'refused bad-clock-action {action}'

def host_settings_argv(token):
    """Host settings argv, plasma_shell mirror exact:
    host-datetime -> systemsettings kcm_clock
    (would-run only); host-taskbar-settings ->
    surface descriptor for the tasks applet Plasma
    configure dialog (opened in-widget, no CLI);
    marker/unknown refuses bad-host-settings-token."""
    if token=='host-datetime':
        return ['systemsettings','kcm_clock']
    if token=='host-taskbar-settings':
        return ('surface plasmoid-configure '
                'org.rustytree.tasks')
    return f'refused bad-host-settings-token {token}'

def taskbar_context_route(expanded=False):
    """Taskbar empty-area right-click toggle,
    plasma_shell mirror exact. Host menu truth,
    no guest intent queued."""
    return ('taskbar-context route=host-taskbar-menu '
            'open=%d' % (1 if expanded else 0))

def taskbar_menu_route(action, merged_records):
    """Taskbar-menu entry route, plasma_shell mirror
    exact: Show the desktop targets = top windows in
    record order, guest already-minimized (12-field
    min=1) excluded, linux included (no minimized
    field, KWin script idempotent), guest modal cycle
    refuses whole; Taskbar settings host token only;
    marker/bad/unbacked (cascade/tile/task-manager)
    refuse whole, never dead items."""
    if action in ('tray:start', 'tray:identity',
                  'tray:profile'):
        return f'refused marker-taskbar {action}'
    if action == 'taskbar-settings':
        return ('taskbar-menu taskbar-settings '
                'route=host-taskbar-settings')
    if action != 'show-desktop':
        return f'refused bad-taskbar-action {action}'
    modal_child = {}
    wins = []
    for r in merged_records:
        p = r.split('|')
        if p[0] == 'win' and p[-1].startswith('tooltip:'):
            p = p[:-1]
        if p[0] != 'win' or len(p) not in (6, 8, 10, 12,
                                           13, 14, 15):
            continue
        wins.append(p)
        if len(p) >= 10 and p[8] == '1' and p[7] == 'owned':
            modal_child.setdefault(p[6], []).append(p[1])
    out = []
    for p in wins:
        if len(p) >= 8 and p[7] != 'top':
            continue
        if p[1].startswith('linux:'):
            out.append(p[1]); continue
        if len(p) >= 12 and p[11] == '1':
            continue
        cur, seen = p[1], {p[1]}
        while cur in modal_child:
            cur = sorted(modal_child[cur])[0]
            if cur in seen:
                return 'refused modal-cycle'
            seen.add(cur)
        out.append(p[1])
    if not out:
        return 'refused no-windows-to-minimize'
    return ('taskbar-menu show-desktop '
            'route=seat-show-desktop targets=[%s]'
            % ','.join(out))

def host_retrobar_argv(exe='RetroBar.exe', prefix=None):
    """Host twin: patched RetroBar EXE under Wine (Wine already
    Linux-aware, reverse-WSL routing). Plasma uses no EXEs; the
    EXE twin is the bar. Guest RetroBar patched VM-aware; seat
    records between twins; one shell, no layered half menus."""
    argv = ['wine', exe]
    return argv


# One-user session binding gate (2026-12-23): relevance
# plain -- seat ring owns shared truth both sides paint
# into; this presenter must not merge/raise/route another
# user/session's guest windows. Armed record shape is the
# shell-merge taskbar_bound tuple (sid, session, profile)
# copied from the svc82-armed record; guest markers are
# the svc86 tray:identity / tray:profile records.
# armed=None = unbound honest label, established=false,
# merge/route as before (not bound truth, never faked).
# Armed set: markers must match exact or refuse whole
# with vmci-seat shell_session_binding reason tokens,
# nothing merged/routed, caller keeps old state.
SID_RE = re.compile(r'^S-1-[0-9]+(-[0-9]+)+$')

def _markers(guest_records):
    ident = profile = None
    for r in guest_records:
        parts = r.split('|', 2)
        if len(parts) == 3 and parts[0] in ('tray-add', 'tray-update'):
            if parts[1] == 'tray:identity':
                ident = parts[2]
            elif parts[1] == 'tray:profile':
                profile = parts[2]
    return ident, profile

def session_binding(guest_records, armed):
    """-> 'unbound' | 'bound'; ValueError exact refusal."""
    if armed is None:
        return 'unbound'
    refuse = lambda r: ValueError(f'session-binding refused: {r}')
    try:
        armed_sid, armed_session, armed_profile = armed
    except (TypeError, ValueError):
        raise refuse('armed-record-incomplete')
    if (not isinstance(armed_sid, str) or not SID_RE.match(armed_sid)
            or not isinstance(armed_session, int)
            or isinstance(armed_session, bool) or armed_session < 1
            or not isinstance(armed_profile, str)
            or not armed_profile or len(armed_profile) > 128
            or '|' in armed_profile
            or armed_profile.strip() != armed_profile
            or any(not 32 <= ord(c) < 127 for c in armed_profile)):
        raise refuse('armed-record-incomplete')
    ident, profile = _markers(guest_records)
    if ident is None:
        raise refuse('missing-identity-marker')
    m = re.match(r'^sid=(\S+) session=([0-9]+)$', ident)
    if not m or not SID_RE.match(m.group(1)) \
            or (len(m.group(2)) > 1 and m.group(2).startswith('0')):
        raise refuse('malformed-identity-marker')
    if m.group(1) != armed_sid:
        raise refuse('sid-mismatch')
    if int(m.group(2)) != armed_session:
        raise refuse('session-mismatch')
    if profile is None:
        raise refuse('missing-profile-marker')
    if (not profile or len(profile) > 128 or '|' in profile
            or profile.strip() != profile
            or any(not 32 <= ord(c) < 127 for c in profile)):
        raise refuse('malformed-profile-marker')
    if profile != armed_profile:
        raise refuse('profile-mismatch')
    return 'bound'

def merge_records_bound(guest_records, linux_records, armed):
    """Gate first, then merge as before. Returns
    (merged, binding); refusal raises, nothing merged."""
    binding = session_binding(guest_records, armed)
    return merge_records(guest_records, linux_records), binding

def click_route_bound(record_id, guest_records, merged_records, armed):
    """Gate first: mismatched guest truth routes nothing,
    exact refusal record; linux raise also held so the
    bar never acts on a wrong-session merged list."""
    try:
        binding = session_binding(guest_records, armed)
    except ValueError as e:
        return f'refused {e} established=false'
    return f"{click_route(record_id, merged_records)} binding={binding} established=false"

def start_route_bound(guest_awake, guest_records, armed):
    """Start: gate first; refused guest truth queues no
    guest Start intent, host menu still opens instant."""
    try:
        binding = session_binding(guest_records, armed)
    except ValueError as e:
        return f'start route=host-menu refused {e} established=false'
    return f'{start_route(guest_awake)} binding={binding} established=false'
