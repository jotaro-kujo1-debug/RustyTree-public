#!/usr/bin/env python3
"""Provider adapter: LSW linkproto + WingOS catalog -> seat truth.

Relevance: WingOS/LSW plus interop bridges, avgpu inside,
per-app windows on Olive. Real-shaped provider records in,
svc86 seat shell-truth records out, so Olive paints buttons and
pressed focus from one truth instead of providers fighting.
One guest, one owner: catalog records merge read-only from any
provider (WingOS adopt pattern), window truth only from the
owner provider; a second provider claiming windows for the same
guest is marked owner-contested, never merged. Contested focus
(two focused windows) is marked and both demoted, never silently
merged. Shell windows filtered. Empty scan changes nothing.
Removed apps stay removed across rescans; only an explicit
apps_changed added event clears a tombstone.
Membrane only, established=false. No PC/VM/guest run.
"""
import os, re, sys
sys.path.insert(0, os.path.join(os.path.dirname(
    os.path.abspath(__file__)), '..', 'app-catalog'))
import catalog

MAX_APPS = 512
MAX_WINS = 128
SHELL_EXES = {
    'explorer.exe', 'dwm.exe', 'csrss.exe', 'winlogon.exe',
    'shellexperiencehost.exe', 'startmenuexperiencehost.exe',
    'searchhost.exe', 'searchui.exe', 'textinputhost.exe',
    'retrobar.exe', 'open-shell.exe', 'classicstartmenu.exe',
    'applicationframehost.exe', 'systemsettings.exe',
    'lockapp.exe', 'logonui.exe', 'fontdrvhost.exe',
    'ctfmon.exe', 'taskhostw.exe', 'sihost.exe',
}

def _slug(exe_path):
    base = re.split(r'[\\/]', str(exe_path))[-1].lower()
    base = re.sub(r'\.(exe|lnk|bat|cmd|msi)$', '', base)
    slug = re.sub(r'[^a-z0-9._-]+', '-', base).strip('-._')
    return slug[:128]

def _clean(s, limit):
    s = ''.join(c if 32 <= ord(c) < 127 and c != '|' else ' '
                for c in str(s))
    return ' '.join(s.split())[:limit].strip()

class ProviderAdapter:
    """Stateful adapter for one guest with one owner provider."""

    def __init__(self, guest_id, owner, profile_ref, save_ref):
        if not guest_id or '|' in guest_id:
            raise ValueError('refused bad-guest-id')
        if owner not in ('lsw', 'wingos', 'winapps'):
            raise ValueError('refused bad-owner %r' % (owner,))
        self.guest_id = guest_id
        self.owner = owner
        self.profile_ref = profile_ref
        self.save_ref = save_ref
        self.apps = {}          # app_id -> catalog record dict
        self.tombstones = set() # removed app_ids, stay removed
        self.windows = []       # svc86 win record lines (owner)
        self.markers = []       # contested/owner marker lines

    # -- catalog in -------------------------------------------------
    def _ingest_app_rows(self, rows, provider):
        """rows: [{name, exe_path|path|id, icon?}]. Returns count
        accepted. Dedup by app slug: same exe from LSW and WingOS
        merges to one catalog record; conflicting name refuses
        whole via catalog.merge semantics on the merged set."""
        if not isinstance(rows, list) or len(rows) > MAX_APPS:
            raise ValueError('refused bad-app-list')
        if not rows:
            return 0  # empty-scan guard: changes nothing
        incoming = []
        for row in rows:
            if not isinstance(row, dict):
                raise ValueError('refused bad-app-row')
            exe = row.get('exe_path') or row.get('path') \
                or row.get('id') or ''
            name = _clean(row.get('name') or '', 128)
            app_id = _slug(exe) or _slug(name)
            if not app_id or not name:
                raise ValueError('refused bad-app-row %r' % (row,))
            if app_id in self.tombstones:
                continue  # removed stays removed across rescans
            icon = _clean(row.get('icon') or ('win-' + app_id), 128)
            incoming.append(catalog.make(
                app_id, name, icon, '-', ('guest',), 'guest',
                self.profile_ref, self.save_ref))
        merged = catalog.merge(list(self.apps.values()), incoming)
        self.apps = {a['id']: a for a in merged}
        return len(incoming)

    def ingest_lsw_list_apps(self, rows):
        """LSW linkproto list_apps: [{id, name, exe_path}]."""
        return self._ingest_app_rows(rows, 'lsw')

    def ingest_wingos_catalog(self, rows):
        """WingOS AppList / adopt-winapps rows, read-only merge:
        [{name, path|exe_path, icon?}]."""
        return self._ingest_app_rows(rows, 'wingos')

    def ingest_apps_changed(self, event):
        """LSW apps_changed topic: {added:[rows], removed:[ids]}.
        Explicit added clears a tombstone; removed tombstones and
        drops the app. Unknown removed id still tombstones."""
        if not isinstance(event, dict):
            raise ValueError('refused bad-apps-changed')
        removed = event.get('removed') or []
        added = event.get('added') or []
        if not isinstance(removed, list) \
                or not isinstance(added, list):
            raise ValueError('refused bad-apps-changed')
        for rid in removed:
            app_id = _slug(rid) or str(rid).lower()
            if app_id:
                self.tombstones.add(app_id)
                self.apps.pop(app_id, None)
        for row in added:
            if isinstance(row, dict):
                exe = row.get('exe_path') or row.get('path') \
                    or row.get('id') or ''
                self.tombstones.discard(
                    _slug(exe) or _slug(row.get('name') or ''))
        return self._ingest_app_rows(added, 'lsw') if added else 0

    # -- windows in -------------------------------------------------
    def ingest_windows(self, provider, rows):
        """Owner provider window rows -> svc86 win records.
        LSW list_windows shape: [{hwnd, pid, title, exe_path,
        client_w, client_h, focused?, minimized?}].
        Non-owner provider: marked owner-contested, not merged,
        existing truth untouched. Shell windows filtered.
        Two focused: both demoted, focus-contested marker."""
        if provider != self.owner:
            marker = 'owner-contested|%s|%s|%s' % (
                self.guest_id, self.owner, provider)
            if marker not in self.markers:
                self.markers.append(marker)
            return 0
        if not isinstance(rows, list) or len(rows) > MAX_WINS:
            raise ValueError('refused bad-window-list')
        records, seen, focused_ids = [], set(), []
        for row in rows:
            if not isinstance(row, dict):
                raise ValueError('refused bad-window-row')
            exe = re.split(r'[\\/]',
                           str(row.get('exe_path') or ''))[-1].lower()
            if exe in SHELL_EXES:
                continue  # shell window, never a task button
            hwnd = row.get('hwnd')
            if not isinstance(hwnd, int) or hwnd <= 0:
                raise ValueError('refused bad-hwnd %r' % (row,))
            wid = 'hwnd:%d' % hwnd
            if wid in seen:
                raise ValueError('refused duplicate-window ' + wid)
            seen.add(wid)
            group = _slug(exe) or 'guest'
            title = _clean(row.get('title') or '', 128) or group
            focused = 1 if (row.get('focused') or row.get('active')) \
                and not row.get('minimized') else 0
            if focused:
                focused_ids.append(wid)
            surface = 'mirror' if self.owner == 'lsw' else 'rail'
            records.append([wid, group, title, focused, surface])
        if len(focused_ids) > 1:
            for r in records:
                r[3] = 0
            marker = 'focus-contested|' + '|'.join(
                sorted(focused_ids))
            if marker not in self.markers:
                self.markers.append(marker)
        self.windows = [
            'win|%s|%s|%s|%d|%s|tooltip:%s' % (
                wid, group, title, focused, surface,
                title if title != group else '-')
            for wid, group, title, focused, surface in records]
        return len(self.windows)

    # -- seat truth out ---------------------------------------------
    def snapshot(self):
        """Seat shell-truth bundle. owner_line carries the one
        guest / one owner field; app_records are svc88 catalog
        lines; win_records are svc86 win lines; markers carry
        contested focus / contested owner, never merged away."""
        return {
            'owner_line': 'provider-owner|%s|%s' % (
                self.guest_id, self.owner),
            'app_records': [catalog.to_line(self.apps[k])
                            for k in sorted(self.apps)],
            'win_records': list(self.windows),
            'markers': list(self.markers),
            'established': False,
        }

    def seat_lines(self):
        snap = self.snapshot()
        return ([snap['owner_line']] + snap['app_records']
                + snap['win_records'] + snap['markers']
                + ['established=false'])
