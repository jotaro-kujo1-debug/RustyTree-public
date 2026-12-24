# explorer-split — Explorer window split by local paging

Relevance: Windows apps native on Linux, one shell. Mikal order
2026-12-23 ~21:46-21:47 PST: split the Explorer window with local
paging instead of cloud paging, quick; first distinction clear —
it must NOT take over the whole desktop or give a black screen.
Virtual desktop is a toggle, off by default. KWin bosses pieces.
Desktop icons stay KDE so drag works.

Why Explorer at all: RetroBar alone spins CPU not knowing what to
do (Mikal PC, 2026-12-23 evening); it works only inside the Wine
virtual desktop because Explorer provides Progman desktop +
Shell_TrayWnd taskbar thread there. win4wine donor shape (search
2026-12-23): real XP explorer.exe as Linux desktop shell on
patched Wine 11, bridge-wm proxy windows so Linux apps get
taskbar buttons. We take the shape, not a fullscreen session:
Explorer hidden in a windowed Wine virtual desktop, only cropped
pieces page out.

`established=false`. Membrane/container only. No Wine, Explorer,
RetroBar, or KWin run here. No PC/VM touched. No donor/Microsoft
binaries in repo. Not driver-ready, not fully built. PC test is
together with Mikal, one piece at a time (taskbar strip first,
Start popup second), real click proof each time, and only with
the toggle explicitly on.

## Pieces (`explorer_split.py`, tests 45 checks)

- Toggle contract `config()`: virtual desktop off by default;
  `virtual_desktop_default=True` refused whole
  (`refused virtual-desktop-default-on`); `fullscreen=True`
  refused whole (`refused fullscreen-takeover`).
- Launch shape `explorer_argv()`: refused while toggle off;
  `wine explorer /desktop=rustytree-shell,1600x900 explorer.exe`
  when on; desktop at/above screen size in either dimension
  refused (that IS the takeover); wrong exe refused.
- Region model `layout()`: hidden Explorer desktop 1600x900,
  taskbar strip bottom partitioned taskbar-main + tray (no
  overlap), Start popup crop above the strip, icons piece with
  NO crop — `boss=kde drag=kde`. Each crop piece carries KWin
  screen placement (strip bottom, popup above it, tray bottom
  right). Duplicate id/kind, unknown kind, out-of-bounds crop or
  placement, overlapping crops, screen-covering piece, and icons
  given a crop all refused whole.
- Demand paging `Pager`: only a clicked/page-in piece becomes
  resident; untouched pieces never drawn; icons page-in routes
  to KDE, never resident as a crop. Relayout bumps generation
  and clears residency.
- Click mapping: piece-local coords scale through placement into
  crop rect -> Explorer coordinates (`route=explorer-input`),
  paging the piece in on demand. Stale generation, unknown
  piece, out-of-piece coords, and icons clicks refused, nothing
  mapped into moved geometry.
- Records `piece_records()`: svc86-shaped `piece|...` lines for
  the shell state file, ending `established=false`.
- Glue as-is, not rewritten: `shell_click()` parses state with
  plasma-shell `parse_state` and routes with weston-nest
  `click_route`/`start_route` (linux:* kwin-raise, hwnd:*
  guest-focus, Start host-menu + tray-click awake /
  power-on-available asleep, stale refused).

## Crop/present (`crop_present.py`, tests 42 checks)

- Frame source records `frame|seq|gen=..|source=wine-desktop|
  dirty=..`: hidden Wine desktop is the ONLY crop source; a
  second source is refused (`refused second-crop-source`) — that
  is the tearing contract. Dirty rects must lie inside the
  hidden desktop; desktop at/above screen size refused as the
  black takeover before any frame exists.
- `CropPresenter` over the existing `Pager` as-is: toggle must
  be explicitly on (off by default; frame/present/inject all
  refused while off); frame seq strictly increasing, stale seq
  or stale layout generation refused whole and consumes nothing.
- Present batches atomic, single-source, taskbar first, then
  tray, then Start popup: every piece in a batch presents the
  same frame seq; only dirty-intersecting pieces present (dirty
  subrect clipped to the piece crop), clean/untouched pieces
  never drawn; presenting demand-pages the piece in. Unknown,
  icons, or screen-covering piece refuses the whole batch
  before anything presents.
- KWin piece shape `kwin_piece_shape()`: windowed argv/record
  (`rustytree-kwin-piece --windowed --place .. --crop ..
  --boss kwin --source wine-desktop`), not run. Icons refused
  (KDE owns them); screen-covering placement refused.
- Input injection records `inject|piece|kind|button|
  explorer=x,y|gen=..|seq=..|route=explorer-input`: coords
  mapped through `Pager.click` as-is; stale generation/seq,
  bad button/kind, unknown/icons/out-of-piece refused, nothing
  injected.

## Limits

- No real crop/present implementation yet: no Wine desktop frame
  capture, no KWin piece windows created, no input actually
  injected into Explorer. Frame/present/inject records, seq and
  generation discipline, and refusals only.
- Genuine explorer.exe under Wine unproven here; win4wine needed
  151 Wine patches for XP shell — which patches the split needs
  is unknown until PC test together.
- Tearing: single-crop-source present is the design intent, not
  proven; no frame has been presented.
- Icons-as-KDE means Explorer desktop icons are not shown; shared
  Desktop folder shortcuts are the icon truth (separate seam).
