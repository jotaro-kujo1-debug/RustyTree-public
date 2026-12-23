#!/usr/bin/env python3
"""Window channel service shape for reverse LXCore (membrane prototype).

Guest stub forwards CreateWindowEx-class requests over the lx-direct
ring; host seat answers HWNDs and queues messages; host compositor
input events travel back to the guest owner's queue.

Shape sources, credited, no code copied:
- LiberNT lxwin (donors/libernt-lx.md, GPL-3.0 interface facts only):
  message protocol guest<->window-host, types 1-17 window ops,
  100-109 host->guest input (CONFIGURE/CLOSE/FOCUS/POINTER/BUTTON/
  AXIS/KEY). Flipped here: guest is Windows, host seat is LXCore,
  drawing authority is host-side (stub composition, not RAIL pixels).
- google-40-crates/nkgui (untouched donor, read for shape): atom
  space from 0xC001, HWND from 0x00010002 step 2, caps 64 classes /
  128 windows / 64 queues / 64 msgs, WinMsg64 48-byte layout,
  WM_CREATE on create, WM_PAINT on show, WM_DESTROY on destroy.
- lx-direct ring v2: slot DATA_MAX=240, services 1-5 taken
  (reg/event/create-process), reverse 101 taken (nt-query-version).
  Window services take 6-11, reverse input takes 102. This module
  is the dispatch shape only; wiring into lx-direct SeatState is a
  later glue step in that lane's ownership, not done here.

Fail closed everywhere: unknown service NOT_IMPLEMENTED, truncated
or oversize payload INVALID_PARAMETER, unregistered atom
INVALID_PARAMETER, bad HWND INVALID_HANDLE, caps NO_MEMORY.
No pixels, no Wayland surface, no guest stub code yet: membrane.
"""
import struct

DATA_MAX = 240  # lx-direct slot payload cap

SVC_WIN_REGISTER_CLASS = 6
SVC_WIN_CREATE = 7
SVC_WIN_SHOW = 8
SVC_WIN_DESTROY = 9
SVC_WIN_POST = 10
SVC_WIN_GET_MESSAGE = 11
REV_WIN_INPUT = 102  # host seat -> guest stub: compositor input

STATUS_OK = 0
STATUS_NOT_IMPLEMENTED = 0xC0000002
STATUS_INVALID_HANDLE = 0xC0000008
STATUS_INVALID_PARAMETER = 0xC000000D
STATUS_NO_MEMORY = 0xC0000017
STATUS_NOT_FOUND = 0xC0000034
STATUS_OBJECT_NAME_INVALID = 0xC0000033

WM_CREATE, WM_DESTROY, WM_PAINT, WM_CLOSE = 0x0001, 0x0002, 0x000F, 0x0010
WM_KEYDOWN, WM_KEYUP, WM_CHAR = 0x0100, 0x0101, 0x0102
WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP = 0x0200, 0x0201, 0x0202
WS_VISIBLE = 0x10000000

MAX_CLASSES, MAX_WINDOWS, MAX_QUEUES, MAX_MSGS = 64, 128, 64, 64
MAX_TITLE_UNITS, MAX_CLASS_UNITS = 64, 32

MSG = struct.Struct("<QI IQqIiiI".replace(" ", ""))  # WinMsg64, 48 B
assert MSG.size == 48
REG = struct.Struct("<QQQ")          # pid, style+pad packed below instead
REG = struct.Struct("<QI4xQ")        # pid, style, wnd_proc_va; + utf16 name
CREATE = struct.Struct("<QQHHIIQiiii")  # pid tid atom pad style ex parent rect
SHOW = struct.Struct("<QB7x")        # hwnd, visible
GETMSG = struct.Struct("<QB7x")      # tid, remove
INPUT = struct.Struct("<QIIQqii")    # hwnd, wm, pad, w, l, pt.x, pt.y


def pack_msg(hwnd, message, w=0, l=0, time=0, x=0, y=0):
    return MSG.pack(hwnd, message, 0, w, l, time, x, y, 0)


class WindowSeat:
    """Host-seat window authority, nkgui-shaped state."""

    def __init__(self):
        self.classes = {}   # atom -> dict
        self.windows = {}   # hwnd -> dict
        self.queues = {}    # tid -> list[bytes MSG]
        self.next_atom = 0xC001
        self.next_hwnd = 0x00010002

    # -- queue helpers -------------------------------------------------
    def _queue(self, tid):
        q = self.queues.get(tid)
        if q is None:
            if len(self.queues) >= MAX_QUEUES:
                return None
            q = self.queues[tid] = []
        return q

    def _post(self, tid, frame):
        q = self._queue(tid)
        if q is None or len(q) >= MAX_MSGS:
            return STATUS_NO_MEMORY
        q.append(frame)
        return STATUS_OK

    # -- dispatch: (service, payload) -> (status, reply) ---------------
    def dispatch(self, service, data):
        if len(data) > DATA_MAX:
            return STATUS_INVALID_PARAMETER, b""
        handler = {
            SVC_WIN_REGISTER_CLASS: self._register,
            SVC_WIN_CREATE: self._create,
            SVC_WIN_SHOW: self._show,
            SVC_WIN_DESTROY: self._destroy,
            SVC_WIN_POST: self._post_msg,
            SVC_WIN_GET_MESSAGE: self._get_msg,
        }.get(service)
        if handler is None:
            return STATUS_NOT_IMPLEMENTED, b""
        return handler(data)

    def _register(self, data):
        if len(data) < REG.size:
            return STATUS_INVALID_PARAMETER, b""
        pid, style, proc = REG.unpack_from(data)
        name = data[REG.size:]
        if len(name) % 2 or len(name) // 2 > MAX_CLASS_UNITS:
            return STATUS_OBJECT_NAME_INVALID, b""
        if len(self.classes) >= MAX_CLASSES:
            return STATUS_NO_MEMORY, b""
        atom = self.next_atom
        self.next_atom = (self.next_atom + 1) & 0xFFFF
        self.classes[atom] = dict(pid=pid, style=style, proc=proc, name=name)
        return STATUS_OK, struct.pack("<H", atom)

    def _create(self, data):
        if len(data) < CREATE.size:
            return STATUS_INVALID_PARAMETER, b""
        pid, tid, atom, _pad, style, ex, parent, l, t, r, b = \
            CREATE.unpack_from(data)
        title = data[CREATE.size:]
        if len(title) % 2:
            return STATUS_INVALID_PARAMETER, b""
        if atom not in self.classes:
            return STATUS_INVALID_PARAMETER, b""
        if parent and parent not in self.windows:
            return STATUS_INVALID_HANDLE, b""
        if len(self.windows) >= MAX_WINDOWS:
            return STATUS_NO_MEMORY, b""
        hwnd = self.next_hwnd
        self.next_hwnd += 2
        self.windows[hwnd] = dict(
            pid=pid, tid=tid, atom=atom, parent=parent, style=style,
            ex=ex, rect=(l, t, r, b), visible=bool(style & WS_VISIBLE),
            title=title[: MAX_TITLE_UNITS * 2])
        st = self._post(tid, pack_msg(hwnd, WM_CREATE))
        if st != STATUS_OK:
            del self.windows[hwnd]
            return st, b""
        return STATUS_OK, struct.pack("<Q", hwnd)

    def _show(self, data):
        if len(data) != SHOW.size:
            return STATUS_INVALID_PARAMETER, b""
        hwnd, visible = SHOW.unpack(data)
        w = self.windows.get(hwnd)
        if w is None:
            return STATUS_INVALID_HANDLE, b""
        was = w["visible"]
        w["visible"] = bool(visible)
        if visible:
            self._post(w["tid"], pack_msg(hwnd, WM_PAINT))
        return STATUS_OK, struct.pack("<B", was)

    def _destroy(self, data):
        if len(data) != 8:
            return STATUS_INVALID_PARAMETER, b""
        (hwnd,) = struct.unpack("<Q", data)
        w = self.windows.pop(hwnd, None)
        if w is None:
            return STATUS_INVALID_HANDLE, b""
        self._post(w["tid"], pack_msg(hwnd, WM_DESTROY))
        return STATUS_OK, b""

    def _post_msg(self, data):
        if len(data) != MSG.size:
            return STATUS_INVALID_PARAMETER, b""
        hwnd = MSG.unpack(data)[0]
        w = self.windows.get(hwnd)
        if w is None:
            return STATUS_INVALID_HANDLE, b""
        return self._post(w["tid"], data), b""

    def _get_msg(self, data):
        if len(data) != GETMSG.size:
            return STATUS_INVALID_PARAMETER, b""
        tid, remove = GETMSG.unpack(data)
        q = self.queues.get(tid)
        if not q:
            return STATUS_NOT_FOUND, b""
        return STATUS_OK, q.pop(0) if remove else q[0]

    # -- host -> guest input (reverse channel shape) -------------------
    def inject_input(self, hwnd, wm, w=0, l=0, x=0, y=0):
        """Compositor input for a guest window: queue to owner tid.
        Returns (status, REV_WIN_INPUT frame for the stub)."""
        win = self.windows.get(hwnd)
        if win is None:
            return STATUS_INVALID_HANDLE, b""
        frame = INPUT.pack(hwnd, wm, 0, w, l, x, y)
        return self._post(win["tid"], pack_msg(hwnd, wm, w, l, 0, x, y)), frame
