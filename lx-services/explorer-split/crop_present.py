#!/usr/bin/env python3
"""Crop/present membrane over explorer-split (established=false).

Relevance: Windows apps native on Linux, one shell. Next seam
after explorer_split geometry/paging: hidden Wine virtual-desktop
frame source records -> per-piece crop present (taskbar first) as
KWin-bossed window pieces, input injection records mapped back
into Explorer. Single crop source, single frame seq per present
batch: every piece in a batch presents the SAME hidden-desktop
frame, atomically, so pieces can never tear against each other
or against a second source. Toggle off by default; fullscreen /
black-screen takeover refused whole, never a setting. Stale
frame seq or stale layout generation refused whole, nothing
presented, nothing injected. No PC/Wine/KWin run here: records
and refusals only, PC test together with Mikal, taskbar first.
"""
import os, sys
_HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, _HERE)
import explorer_split as _es      # glued as-is

# Present priority: taskbar strip first, then tray, then popup.
PRIORITY = ('taskbar', 'tray', 'start-popup')
BUTTONS = ('left', 'right', 'middle')
INPUT_KINDS = ('click', 'down', 'up')
MAX_DIRTY = 16


def _rect_ok(r, surf):
    return (r and len(r) == 4 and all(isinstance(v, int) for v in r)
            and r[2] > 0 and r[3] > 0 and r[0] >= 0 and r[1] >= 0
            and r[0] + r[2] <= surf[0] and r[1] + r[3] <= surf[1])


def _inter(a, b):
    x, y = max(a[0], b[0]), max(a[1], b[1])
    w = min(a[0] + a[2], b[0] + b[2]) - x
    h = min(a[1] + a[3], b[1] + b[3]) - y
    return (x, y, w, h) if w > 0 and h > 0 else None


def frame_record(seq, generation, dirty, desktop=(1600, 900),
                 screen=(1920, 1080), source='wine-desktop'):
    """Hidden-desktop frame source record. One source only: a
    second source is a tearing source, refused. Dirty rects must
    lie inside the hidden desktop; a desktop at/above screen size
    is the black takeover, refused before any frame exists."""
    if desktop[0] >= screen[0] or desktop[1] >= screen[1]:
        raise ValueError('refused fullscreen-takeover')
    if source != 'wine-desktop':
        raise ValueError('refused second-crop-source ' + str(source))
    if not isinstance(seq, int) or seq <= 0:
        raise ValueError('bad-frame-seq')
    if not isinstance(generation, int) or generation <= 0:
        raise ValueError('bad-generation')
    if not dirty or len(dirty) > MAX_DIRTY:
        raise ValueError('bad-dirty-count')
    for r in dirty:
        if not _rect_ok(tuple(r), desktop):
            raise ValueError('dirty-out-of-bounds ' + str(r))
    d = ';'.join(','.join(str(v) for v in r) for r in dirty)
    return f"frame|{seq}|gen={generation}|source=wine-desktop|dirty={d}"


def kwin_piece_shape(piece, screen=(1920, 1080)):
    """KWin piece-window shape (argv + record, not run). Windowed
    strip/popup only; a screen-covering piece is the takeover and
    is refused. Icons have no KWin crop window: KDE owns them."""
    if piece.get('kind') == 'icons':
        raise ValueError('refused icons-are-kde drag=kde')
    place, crop = piece.get('place'), piece.get('crop')
    if not _rect_ok(place, screen) or not crop:
        raise ValueError('piece-out-of-bounds ' + str(piece.get('id')))
    if place[2] >= screen[0] and place[3] >= screen[1]:
        raise ValueError('refused fullscreen-takeover')
    argv = ['rustytree-kwin-piece', '--id', piece['id'],
            '--kind', piece['kind'], '--windowed',
            '--place', ','.join(str(v) for v in place),
            '--crop', ','.join(str(v) for v in crop),
            '--boss', 'kwin', '--source', 'wine-desktop']
    rec = (f"kwin-piece|{piece['id']}|{piece['kind']}|"
           f"place={','.join(str(v) for v in place)}|"
           f"crop={','.join(str(v) for v in crop)}|boss=kwin|windowed")
    return {'argv': argv, 'record': rec}


class CropPresenter:
    """Frame seq + crop present + input injection over a Pager.

    Contract: toggle must be explicitly on (off by default in
    explorer_split.config); frames arrive with strictly increasing
    seq at the current layout generation; present batches are
    atomic and single-source (one seq for every piece, taskbar
    first, only dirty-intersecting pieces, demand-paged in);
    untouched pieces are never drawn. Any refusal presents and
    injects nothing."""

    def __init__(self, cfg, pager, desktop=(1600, 900),
                 screen=(1920, 1080)):
        if cfg.get('fullscreen') or cfg.get('virtual_desktop_default'):
            raise ValueError('refused fullscreen-takeover')
        if desktop[0] >= screen[0] or desktop[1] >= screen[1]:
            raise ValueError('refused fullscreen-takeover')
        _es.validate_pieces(list(pager.pieces.values()), desktop, screen)
        self.cfg, self.pager = cfg, pager
        self.desktop, self.screen = desktop, screen
        self.last_seq = 0
        self.frame = None        # (seq, generation, dirty tuple)
        self.presented = {}      # piece_id -> seq last presented

    def _require_on(self):
        if not self.cfg.get('virtual_desktop'):
            raise ValueError('refused virtual-desktop-off')

    def submit_frame(self, seq, dirty, generation=None,
                     source='wine-desktop'):
        self._require_on()
        gen = self.pager.generation if generation is None else generation
        rec = frame_record(seq, gen, dirty, self.desktop,
                           self.screen, source)
        if gen != self.pager.generation:
            raise ValueError(
                f'refused stale-generation {gen} '
                f'current={self.pager.generation}')
        if seq <= self.last_seq:
            raise ValueError(
                f'refused stale-frame-seq {seq} last={self.last_seq}')
        self.last_seq = seq
        self.frame = (seq, gen, tuple(tuple(r) for r in dirty))
        return rec

    def present(self, piece_ids=None):
        """Atomic single-source crop present, taskbar first.
        Only pieces intersecting the frame dirty rects present;
        requested-but-clean pieces stay undrawn this frame.
        Unknown/icons/screen-covering piece refuses whole batch
        before anything presents."""
        self._require_on()
        if self.frame is None:
            raise ValueError('refused no-frame')
        seq, gen, dirty = self.frame
        if gen != self.pager.generation:
            raise ValueError(
                f'refused stale-generation {gen} '
                f'current={self.pager.generation}')
        want = list(PRIORITY) if piece_ids is None else list(piece_ids)
        for pid in want:                     # validate whole first
            if pid not in self.pager.pieces:
                raise ValueError('unknown-piece ' + str(pid))
            kwin_piece_shape(self.pager.pieces[pid], self.screen)
        out = []
        for pid in PRIORITY:                 # taskbar first
            if pid not in want:
                continue
            p = self.pager.pieces[pid]
            hits = [h for h in (_inter(p['crop'], d) for d in dirty)
                    if h]
            if not hits:
                continue                     # clean: never drawn
            self.pager.page_in(pid)          # demand-page in
            sub = hits[0]
            for h in hits[1:]:               # union dirty subrect
                x, y = min(sub[0], h[0]), min(sub[1], h[1])
                sub = (x, y, max(sub[0] + sub[2], h[0] + h[2]) - x,
                       max(sub[1] + sub[3], h[1] + h[3]) - y)
            self.presented[pid] = seq
            out.append(
                f"present|{pid}|seq={seq}|gen={gen}|"
                f"crop={','.join(str(v) for v in p['crop'])}|"
                f"dirty={','.join(str(v) for v in sub)}|"
                f"place={','.join(str(v) for v in p['place'])}|"
                f"source=wine-desktop|tear=single-source|boss=kwin")
        return out

    def inject(self, piece_id, x, y, generation, seq=None,
               button='left', kind='click'):
        """Input injection record: piece-local coords mapped into
        Explorer through explorer_split Pager.click as-is.
        Stale generation/seq, bad button/kind, unknown/icons/
        out-of-piece all refused; nothing injected."""
        self._require_on()
        if button not in BUTTONS or kind not in INPUT_KINDS:
            return f"refused bad-input {kind}/{button}"
        if seq is not None and seq != self.last_seq:
            return (f"refused stale-frame-seq {seq} "
                    f"last={self.last_seq}")
        r = self.pager.click(piece_id, x, y, generation)
        if r.startswith('refused'):
            return r
        coords = r.split('explorer=')[1].split(' ')[0]
        return (f"inject|{piece_id}|{kind}|{button}|"
                f"explorer={coords}|gen={generation}|"
                f"seq={self.last_seq}|route=explorer-input")

    def records(self):
        out = []
        if self.frame:
            out.append(frame_record(self.frame[0], self.frame[1],
                                    list(self.frame[2]),
                                    self.desktop, self.screen))
        for pid in PRIORITY:
            if pid in self.presented:
                out.append(f"presented|{pid}|seq={self.presented[pid]}"
                           f"|source=wine-desktop")
        out.append('established=false')
        return out


if __name__ == '__main__':
    cfg = _es.config(virtual_desktop='--toggle-on' in sys.argv)
    pres = CropPresenter(cfg, _es.Pager(_es.layout()))
    if cfg['virtual_desktop']:
        print(pres.submit_frame(1, [(0, 860, 1600, 40)]))
        for r in pres.present():
            print(r)
    for r in pres.records():
        print(r)
    print('virtual-desktop', 'on' if cfg['virtual_desktop'] else 'off',
          'default=off fullscreen=refused', file=sys.stderr)
