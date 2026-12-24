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

## Limits

- No crop/present implementation: no Wine desktop frame capture,
  no KWin piece windows created, no input injection into
  Explorer. Geometry, paging, refusal, and routing membrane only.
- Genuine explorer.exe under Wine unproven here; win4wine needed
  151 Wine patches for XP shell — which patches the split needs
  is unknown until PC test together.
- Tearing: single-crop-source present is the design intent, not
  proven; no frame has been presented.
- Icons-as-KDE means Explorer desktop icons are not shown; shared
  Desktop folder shortcuts are the icon truth (separate seam).
