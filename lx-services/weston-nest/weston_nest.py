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
        title = clean(w.get('caption') or group, 128) or group
        focused = 1 if w.get('active') and not w.get('minimized') else 0
        # surface=none: Linux windows are host surfaces, no RAIL id.
        records.append(f"win|{wid}|{group}|{title}|{focused}|none")
    return records

def merge_records(guest_records, linux_records):
    """Guest svc86 records + Linux records, duplicate id refused whole."""
    ids = set()
    for r in guest_records + linux_records:
        parts = r.split('|')
        if len(parts) < 2 or parts[0] not in ('win', 'win-remove',
                'tray-add', 'tray-update', 'tray-remove'):
            raise ValueError('unknown-record')
        if parts[0] == 'win':
            if parts[1] in ids:
                raise ValueError('duplicate-window ' + parts[1])
            ids.add(parts[1])
    return guest_records + linux_records

def click_route(record_id, merged_records):
    """Bar click -> owning side. linux:* raises via KWin scripting
    (workspace.activeWindow = w, host permission, no urgency flash);
    hwnd:* activates in guest via svc86 focus intent."""
    known = {r.split('|')[1] for r in merged_records
             if r.startswith('win|')}
    if record_id not in known:
        return f"refused stale-window {record_id}"
    if record_id.startswith('linux:'):
        return f"click {record_id} route=kwin-raise"
    return f"click {record_id} route=guest-focus"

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

KWIN_RAISE_SCRIPT = """// Raise one Linux window by internalId (host-side permission).
for (const w of workspace.windowList()) {
  if (String(w.internalId) === '%s') {
    if (w.minimized) w.minimized = false;
    workspace.activeWindow = w;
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

def host_retrobar_argv(exe='RetroBar.exe', prefix=None):
    """Host twin: patched RetroBar EXE under Wine (Wine already
    Linux-aware, reverse-WSL routing). Plasma uses no EXEs; the
    EXE twin is the bar. Guest RetroBar patched VM-aware; seat
    records between twins; one shell, no layered half menus."""
    argv = ['wine', exe]
    return argv
