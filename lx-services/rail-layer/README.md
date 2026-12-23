# rail-layer — layered render membrane

Mikal idea 2026-12-23 10:01 PST: can RAIL do half the rendering and .NET
finish the rest, window placement with Mono/KDE, .NET doing the parts
RAIL sucks at, RAIL text/other on top.

Shape: three pieces balanced — RAIL + guest-side .NET + host-side .NET.

Layer stack per window, bottom to top:

1. **RAIL surface pixels** — guest client area. Real form: MS-RDPEGFX
   `MAP_SURFACE_TO_WINDOW`, per-window surface tagged `windowId`, RAIL
   orders position the layer, client compositor stacks locally.
   Membrane: synthetic labelled pattern, exact checksum.
2. **Host .NET/Mono chrome** — frame/title/buttons drawn Linux-side.
   KDE/KWin compositor owns placement, client requests (grant may
   clamp). FreeRDP SDL RAIL on Wayland is reduced (no client
   placement/always-top/restack); XWayland recommended, KDE/KWin
   tested some. Membrane: own code standing in for Mono, labelled.
3. **Semantic text/control overlay** — guest .NET agent sends control
   tree (text + rect), host renders placeholder bars at exact rects.
   Labelled: not font rendering.

Input routing by layer: chrome click local, client click guest RAIL,
overlay control click guest .NET agent channel record.

## Boundary exact

RAIL pixels already contain guest text, so a semantic overlay only
works where the guest suppresses/redraws that region. Semantic overlay
needs a guest agent UI tree (UIA) — unproven. Membrane pixels/records
only: no real RAIL session, no FreeRDP, no KWin, no Mono frame. Not
PC, not fully built, no driver ready.

## Run

`./build.sh` — composite pixel-read exact (chrome/client/overlay/
corner transparency), z-order top pixel, placement clamp, layer input
routing counters, fail-closed unknown windowId / overlay outside
client / stale surface after destroy.

## Next piece

Real RAILGFX surface from guest (FreeRDP vs Mikals guest, XWayland)
into this layer stack with host Mono chrome frame pixel-read; guest
.NET agent UIA control tree over seat for the overlay.
