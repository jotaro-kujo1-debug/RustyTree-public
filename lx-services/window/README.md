# lx-services/window — window channel for reverse LXCore

Membrane prototype. Guest stub forwards CreateWindowEx-class
requests over the lx-direct ring; host seat answers HWNDs from
nkgui-shaped state; host compositor input events queue back to the
guest owner's thread. Drawing authority stays host-side (stub
composition), no RAIL pixels.

## Shape sources (credited, no code copied)
- LiberNT lxwin interface facts (`donors/libernt-lx.md`, GPL-3.0):
  window-op messages one way, host input messages (CONFIGURE /
  CLOSE / FOCUS / POINTER / BUTTON / AXIS / KEY) back. Flipped:
  guest is Windows, seat is LXCore.
- `google-40-crates/nkgui` read for shape only, untouched: atoms
  from 0xC001, HWND from 0x00010002 step 2, caps 64/128/64/64,
  WinMsg64 48 B, WM_CREATE/WM_PAINT/WM_DESTROY queueing.
- lx-direct ring v2 slot cap DATA_MAX=240; services 1–5 and
  reverse 101 already taken there.

## Protocol (proposed service numbers)
| svc | name | payload -> reply |
|---|---|---|
| 6 | WIN_REGISTER_CLASS | pid,style,wnd_proc_va,utf16 name -> atom u16 |
| 7 | WIN_CREATE | pid,tid,atom,style,ex,parent,rect,utf16 title -> hwnd u64 |
| 8 | WIN_SHOW | hwnd,visible -> was_visible u8 |
| 9 | WIN_DESTROY | hwnd -> — |
| 10 | WIN_POST | WinMsg64 48 B -> — |
| 11 | WIN_GET_MESSAGE | tid,remove -> WinMsg64 / NOT_FOUND |
| rev 102 | WIN_INPUT | hwnd,wm,w,l,pt — host seat -> guest stub |

Fail closed: unknown NOT_IMPLEMENTED, truncated/oversize
INVALID_PARAMETER, unregistered atom INVALID_PARAMETER, bad
HWND/parent INVALID_HANDLE, caps NO_MEMORY, long class name
OBJECT_NAME_INVALID.

## Files
- `window_service.py` — seat dispatch shape, stdlib only.
- `test_window_service.py` — 20 checks, `python3 test_window_service.py`.

## Blockers / not built
- Not wired into lx-direct `SeatState` (that lane's ownership;
  glue = add services 6–11 + rev 102 there, port this state to
  the vendored nkgui crate instead of the Python mirror).
- No guest stub win32k forwarding, no Wayland surface, no pixels,
  no focus/configure/clipboard/cursor (lxwin types beyond input).
- HWND authority split vs guest win32k unresolved: seat-issued
  HWND must be the one guest apps see, or a translation table is
  needed in the stub. Named, not faked.
- PC proof pending: real guest CreateWindowEx -> seat HWND ->
  host window + input back.
