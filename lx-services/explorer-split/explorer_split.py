#!/usr/bin/env python3
"""Explorer window split via local paging (membrane, established=false).

Relevance: Windows apps native on Linux, one shell. Mikal order
2026-12-23 ~21:46-21:47 PST: split the Explorer window with local
paging, quick; NEVER take over the whole desktop / black screen;
virtual desktop is a toggle, off by default; KWin bosses the
pieces; desktop icons stay KDE so drag works. RetroBar alone spins
CPU not knowing what to do; Explorer needs Progman/Shell_TrayWnd,
which only exist inside a Wine virtual desktop (win4wine donor
shape: real explorer.exe shell on patched Wine, bridge proxy
windows for Linux apps). So: Explorer lives in a hidden, windowed
Wine virtual desktop, toggled on explicitly, and only cropped
pieces page out as separate KWin windows -- taskbar strip bottom,
Start popup, tray. Icons are NOT a crop: KDE owns them.
Demand-page: only the clicked piece becomes resident; untouched
pieces are never drawn. Click coordinates map back into Explorer.
Glue: plasma-shell state records + weston-nest click/start routing
used as-is, not rewritten. No PC/VM/Wine run here; PC test only
with Mikal, one piece at a time, real click proof each time.
"""
import os, sys
_HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(_HERE, '..', 'plasma-shell'))
sys.path.insert(0, os.path.join(_HERE, '..', 'weston-nest'))
import plasma_shell as _plasma      # glued as-is
import weston_nest as _weston        # glued as-is

PIECE_KINDS = ('taskbar', 'start-popup', 'tray', 'icons')
MAX_PIECES = 8


def config(virtual_desktop=False, virtual_desktop_default=False,
           fullscreen=False):
    """Toggle contract. Default-on and fullscreen takeover are
    refused whole -- that is the black-screen failure Mikal named.
    The virtual desktop exists only while explicitly toggled on."""
    if virtual_desktop_default:
        raise ValueError('refused virtual-desktop-default-on')
    if fullscreen:
        raise ValueError('refused fullscreen-takeover')
    return {'virtual_desktop': bool(virtual_desktop),
            'virtual_desktop_default': False,
            'fullscreen': False,
            'boss': 'kwin', 'icons_owner': 'kde',
            'established': False}


def explorer_argv(cfg, width=1600, height=900, screen=(1920, 1080),
                  exe='explorer.exe'):
    """Hidden Explorer desktop launch shape (membrane, not run).
    Refused while toggle is off; refused at/above screen size --
    a desktop-sized Wine window IS the takeover. Windowed only,
    KWin bosses it like any app; pieces page out of it."""
    if not cfg.get('virtual_desktop'):
        raise ValueError('refused virtual-desktop-off')
    if cfg.get('fullscreen') or cfg.get('virtual_desktop_default'):
        raise ValueError('refused fullscreen-takeover')
    if width <= 0 or height <= 0:
        raise ValueError('bad-desktop-size')
    if width >= screen[0] or height >= screen[1]:
        raise ValueError('refused fullscreen-takeover')
    if os.path.basename(str(exe)).lower() != 'explorer.exe':
        raise ValueError('wrong-exe ' + str(exe))
    return ['wine', 'explorer',
            f'/desktop=rustytree-shell,{width}x{height}', exe]


def layout(desktop=(1600, 900), taskbar_h=40, tray_w=220,
           menu=(420, 560), screen=(1920, 1080)):
    """Region model: crop rects in hidden-Explorer coordinates plus
    KWin screen placement per piece. Taskbar strip partitions into
    taskbar-main + tray (no overlap); Start popup sits above the
    strip; icons piece is KDE-owned, no crop rect at all."""
    dw, dh = desktop
    sw, sh = screen
    mw, mh = menu
    if dw <= 0 or dh <= 0 or sw <= 0 or sh <= 0:
        raise ValueError('bad-geometry')
    if dw >= sw or dh >= sh:
        raise ValueError('refused fullscreen-takeover')
    if not (0 < taskbar_h < dh) or not (0 < tray_w < dw):
        raise ValueError('bad-taskbar-geometry')
    if mw <= 0 or mh <= 0 or mh > dh - taskbar_h or mw > dw:
        raise ValueError('bad-menu-geometry')
    if taskbar_h >= sh or mh + taskbar_h > sh:
        raise ValueError('refused fullscreen-takeover')
    pieces = [
        {'id': 'taskbar', 'kind': 'taskbar',
         'crop': (0, dh - taskbar_h, dw - tray_w, taskbar_h),
         'place': (0, sh - taskbar_h, sw - tray_w, taskbar_h),
         'boss': 'kwin'},
        {'id': 'tray', 'kind': 'tray',
         'crop': (dw - tray_w, dh - taskbar_h, tray_w, taskbar_h),
         'place': (sw - tray_w, sh - taskbar_h, tray_w, taskbar_h),
         'boss': 'kwin'},
        {'id': 'start-popup', 'kind': 'start-popup',
         'crop': (0, dh - taskbar_h - mh, mw, mh),
         'place': (0, sh - taskbar_h - mh, mw, mh),
         'boss': 'kwin'},
        {'id': 'icons', 'kind': 'icons', 'crop': None,
         'place': None, 'boss': 'kde', 'drag': 'kde'},
    ]
    validate_pieces(pieces, desktop, screen)
    return pieces


def _overlap(a, b):
    return (a[0] < b[0] + b[2] and b[0] < a[0] + a[2]
            and a[1] < b[1] + b[3] and b[1] < a[1] + a[3])


def validate_pieces(pieces, desktop=(1600, 900), screen=(1920, 1080)):
    """Fail closed whole: duplicate id/kind, unknown kind, crop or
    placement outside its surface, overlapping crops, any piece
    covering the whole screen, icons given a crop."""
    if not pieces or len(pieces) > MAX_PIECES:
        raise ValueError('bad-piece-count')
    ids, kinds, crops = set(), set(), []
    for p in pieces:
        if p.get('kind') not in PIECE_KINDS:
            raise ValueError('unknown-piece-kind ' + str(p.get('kind')))
        if p.get('id') in ids or p['kind'] in kinds:
            raise ValueError('duplicate-piece ' + str(p.get('id')))
        ids.add(p.get('id')); kinds.add(p['kind'])
        if p['kind'] == 'icons':
            if p.get('crop') is not None or p.get('boss') != 'kde':
                raise ValueError('icons-must-be-kde')
            continue
        for rect, surf in ((p.get('crop'), desktop),
                           (p.get('place'), screen)):
            if (not rect or len(rect) != 4 or rect[2] <= 0
                    or rect[3] <= 0 or rect[0] < 0 or rect[1] < 0
                    or rect[0] + rect[2] > surf[0]
                    or rect[1] + rect[3] > surf[1]):
                raise ValueError('piece-out-of-bounds ' + str(p.get('id')))
        if p['place'][2] >= screen[0] and p['place'][3] >= screen[1]:
            raise ValueError('refused fullscreen-takeover')
        for other in crops:
            if _overlap(p['crop'], other):
                raise ValueError('overlapping-crops ' + str(p.get('id')))
        crops.append(p['crop'])
    return True


class Pager:
    """Local demand paging over the split. Only a clicked piece
    pages in (resident); untouched pieces are never drawn. A new
    layout bumps generation; clicks carrying a stale generation
    are refused whole, never mapped into moved geometry."""

    def __init__(self, pieces, generation=1):
        validate_pieces(pieces)
        self.pieces = {p['id']: p for p in pieces}
        self.generation = generation
        self.resident = set()

    def relayout(self, pieces):
        validate_pieces(pieces)
        self.pieces = {p['id']: p for p in pieces}
        self.generation += 1
        self.resident = set()
        return self.generation

    def page_in(self, piece_id):
        if piece_id not in self.pieces:
            raise ValueError('unknown-piece ' + str(piece_id))
        if self.pieces[piece_id]['kind'] == 'icons':
            return 'icons route=kde-icons drag=kde resident=always'
        self.resident.add(piece_id)
        p = self.pieces[piece_id]
        return (f"page-in {piece_id} crop={p['crop']} "
                f"place={p['place']} boss=kwin "
                f"gen={self.generation}")

    def page_out(self, piece_id):
        if piece_id not in self.pieces:
            raise ValueError('unknown-piece ' + str(piece_id))
        self.resident.discard(piece_id)
        return f"page-out {piece_id}"

    def click(self, piece_id, x, y, generation):
        """Piece-local click -> Explorer coordinates. Pages the
        piece in first (demand), maps through its crop rect.
        Stale generation, unknown piece, icons piece, and
        out-of-piece coordinates are refused, nothing mapped."""
        if generation != self.generation:
            return (f"refused stale-generation {generation} "
                    f"current={self.generation}")
        if piece_id not in self.pieces:
            return f"refused unknown-piece {piece_id}"
        p = self.pieces[piece_id]
        if p['kind'] == 'icons':
            return 'refused icons-are-kde drag=kde'
        cx, cy, cw, ch = p['crop']
        # local coords are in placed-piece space; scale to crop
        pw, ph = p['place'][2], p['place'][3]
        if not (0 <= x < pw and 0 <= y < ph):
            return f"refused click-out-of-piece {piece_id} {x},{y}"
        ex = cx + (x * cw // pw)
        ey = cy + (y * ch // ph)
        self.resident.add(piece_id)
        return (f"click {piece_id} explorer={ex},{ey} "
                f"route=explorer-input gen={self.generation}")


def piece_records(pager):
    """svc86-shaped piece records for the shell state file, beside
    plasma-shell win/tray records. Icons record carries no crop."""
    out = []
    for pid in sorted(pager.pieces):
        p = pager.pieces[pid]
        res = 1 if pid in pager.resident else 0
        if p['kind'] == 'icons':
            out.append(f"piece|{pid}|icons|none|kde|{res}")
        else:
            c = ','.join(str(v) for v in p['crop'])
            out.append(f"piece|{pid}|{p['kind']}|{c}|kwin|{res}")
    out.append('established=false')
    return out


def shell_click(state_text, record_id):
    """Window-button click through glued plasma-shell/weston-nest
    routing as-is: state parsed by plasma_shell, route decided by
    weston_nest over the same records. Stale refused there."""
    state = _plasma.parse_state(state_text)
    records = [ln.strip() for ln in state_text.splitlines()
               if ln.strip().startswith('win|')]
    if record_id == 'start':
        return _weston.start_route(state['guest_awake'])
    return _weston.click_route(record_id, records)


if __name__ == '__main__':
    cfg = config(virtual_desktop='--toggle-on' in sys.argv)
    pager = Pager(layout())
    for r in piece_records(pager):
        print(r)
    print('virtual-desktop', 'on' if cfg['virtual_desktop'] else 'off',
          'default=off fullscreen=refused', file=sys.stderr)
