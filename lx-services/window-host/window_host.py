#!/usr/bin/env python3
"""Wayland host surface registry for seat HWNDs (membrane prototype).

Reverse-LXCore shape: guest CreateWindowEx forwards to the seat
(lx-services/window), seat issues the HWND, and this host side maps
each seat HWND to one native Wayland surface so guest windows are
real host windows, drawing authority host-side, no RAIL pixels.

Donor shape, credited, no code copied:
- donors/code/nekont/ntview-wl.c (NekoNT, GPL-3.0, pattern only):
  seamless mode = every visible NT top-level window becomes its own
  xdg_toplevel, popups/menus reaching outside their owner become
  xdg_popups, titled from the NT window; wl_shm buffers cropped
  from the framebuffer, commits paced by wl_surface_frame (one
  commit per compositor refresh, latest whole frame); pointer
  coordinates surface-local, offset frozen while a button is held
  so an NT move/size loop cannot feed back; owned windows get
  xdg_toplevel.set_parent(owner) and stay above it; host focus on
  a disabled owner redirects activation to its modal child;
  server-side decoration replaces the NT caption for toplevels;
  WL_MAX=32 host windows; dmabuf subsurface zero-copy present is
  the GPU path, wl_shm copy is the GDI path.
- lx-services/window WindowSeat: HWNDs from 0x00010002 step 2,
  reverse input service 102, WM_* queueing to owner tid.

This module is the registry + compositor seam only. FakeCompositor
records every Wayland-shaped operation in order so the lifecycle
is testable headless; a real client binds wl_compositor/wl_shm/
xdg_wm_base/wl_seat exactly where FakeCompositor's methods sit.
No real compositor, no guest pixels yet: membrane.

Fail closed: unknown HWND, duplicate surface, cap exceeded,
oversize frame, present before configure, input for a destroyed
surface -- all refused with NTSTATUS-shaped codes, nothing faked.
"""
import hashlib
import struct

STATUS_OK = 0
STATUS_NOT_IMPLEMENTED = 0xC0000002
STATUS_INVALID_HANDLE = 0xC0000008
STATUS_INVALID_PARAMETER = 0xC000000D
STATUS_NO_MEMORY = 0xC0000017
STATUS_NOT_FOUND = 0xC0000034
STATUS_OBJECT_NAME_COLLISION = 0xC0000035

WM_CLOSE, WM_PAINT = 0x0010, 0x000F
WM_KEYDOWN, WM_KEYUP = 0x0100, 0x0101
WM_MOUSEMOVE = 0x0200
WM_LBUTTONDOWN, WM_LBUTTONUP = 0x0201, 0x0202
WM_RBUTTONDOWN, WM_RBUTTONUP = 0x0204, 0x0205
WM_MOUSEWHEEL = 0x020A
WM_SETFOCUS, WM_KILLFOCUS = 0x0007, 0x0008
WM_SIZE = 0x0005

WS_POPUP = 0x80000000
WS_CHILD = 0x40000000
WS_VISIBLE = 0x10000000
WS_DISABLED = 0x08000000
WS_CAPTION = 0x00C00000
WS_EX_TOOLWINDOW = 0x00000080

WL_MAX = 32            # ntview-wl host window cap
MAX_FRAME_W, MAX_FRAME_H = 3840, 2160
APP_ID = "rustytree"   # reskin rule: no Wine name in host UI

# rev-102 input frame, same layout as lx-services/window INPUT
INPUT = struct.Struct("<QIIQqii")  # hwnd, wm, pad, w, l, pt.x, pt.y
assert INPUT.size == 40


def classify(style, exstyle, owner):
    """ntview-wl is_toplevel shape: captioned unowned windows and
    plain unowned non-child windows are toplevels; owned, tool, or
    popup windows that escape the owner crop are popups; children
    never get a host surface (drawn inside the parent crop)."""
    if style & WS_CHILD:
        return "child"
    if (style & WS_CAPTION) == WS_CAPTION:
        return "toplevel"   # ntview-wl: captioned is toplevel even owned
    if not (style & WS_POPUP) and not owner and not (exstyle & WS_EX_TOOLWINDOW):
        return "toplevel"
    return "popup"


class FakeCompositor:
    """Records Wayland-shaped ops in order; stands in for
    wl_compositor + xdg_wm_base + wl_shm + wl_seat headless."""

    def __init__(self):
        self.ops = []
        self.next_id = 1
        self.surfaces = {}   # surface_id -> dict
        self.buffers = {}    # buffer_id -> dict(busy, w, h, sha)

    def _id(self, kind):
        i = self.next_id
        self.next_id += 1
        self.ops.append((kind, i))
        return i

    def create_surface(self):
        sid = self._id("wl_compositor.create_surface")
        self.surfaces[sid] = dict(configured=False, mapped=False,
                                  title=None, app_id=None, role=None,
                                  parent=None, decoration=None)
        return sid

    def get_toplevel(self, sid):
        self.ops.append(("xdg_wm_base.get_toplevel", sid))
        self.surfaces[sid]["role"] = "toplevel"
        return sid

    def get_popup(self, sid, parent_sid):
        self.ops.append(("xdg_wm_base.get_popup", sid, parent_sid))
        self.surfaces[sid]["role"] = "popup"
        self.surfaces[sid]["parent"] = parent_sid
        return sid

    def set_title(self, sid, title):
        self.ops.append(("xdg_toplevel.set_title", sid, title))
        self.surfaces[sid]["title"] = title

    def set_app_id(self, sid, app_id):
        self.ops.append(("xdg_toplevel.set_app_id", sid, app_id))
        self.surfaces[sid]["app_id"] = app_id

    def set_parent(self, sid, parent_sid):
        self.ops.append(("xdg_toplevel.set_parent", sid, parent_sid))
        self.surfaces[sid]["parent"] = parent_sid

    def set_decoration_server_side(self, sid):
        self.ops.append(("zxdg_decoration.set_mode", sid, "server_side"))
        self.surfaces[sid]["decoration"] = "server_side"

    def configure(self, sid, w, h):
        """Compositor -> client configure; client must ack before
        the first attach/commit maps the surface."""
        self.ops.append(("xdg_surface.configure", sid, w, h))
        self.surfaces[sid]["configured"] = True
        self.surfaces[sid]["size"] = (w, h)

    def ack_configure(self, sid):
        self.ops.append(("xdg_surface.ack_configure", sid))

    def create_shm_buffer(self, w, h, pixels):
        bid = self._id("wl_shm_pool.create_buffer")
        self.buffers[bid] = dict(busy=False, w=w, h=h,
                                 sha=hashlib.sha256(pixels).hexdigest())
        return bid

    def attach(self, sid, bid):
        self.ops.append(("wl_surface.attach", sid, bid))
        self.buffers[bid]["busy"] = True
        self.surfaces[sid]["buffer"] = bid

    def damage(self, sid, x, y, w, h):
        self.ops.append(("wl_surface.damage_buffer", sid, x, y, w, h))

    def frame(self, sid):
        self.ops.append(("wl_surface.frame", sid))

    def commit(self, sid):
        self.ops.append(("wl_surface.commit", sid))
        self.surfaces[sid]["mapped"] = True

    def release_buffer(self, bid):
        self.ops.append(("wl_buffer.release", bid))
        self.buffers[bid]["busy"] = False

    def activate(self, sid):
        self.ops.append(("xdg_activation.activate", sid))

    def destroy(self, sid):
        # ntview-wl order: decoration, popup/toplevel, xdg_surface,
        # wl_surface. Recorded as one op list entry per step.
        s = self.surfaces.pop(sid, None)
        if s is None:
            return False
        if s["decoration"]:
            self.ops.append(("zxdg_decoration.destroy", sid))
        if s["role"] == "popup":
            self.ops.append(("xdg_popup.destroy", sid))
        elif s["role"] == "toplevel":
            self.ops.append(("xdg_toplevel.destroy", sid))
        self.ops.append(("xdg_surface.destroy", sid))
        self.ops.append(("wl_surface.destroy", sid))
        return True


class SurfaceRecord:
    __slots__ = ("hwnd", "sid", "role", "owner", "style", "exstyle",
                 "rect", "title", "visible", "configured", "commits",
                 "last_frame_sha", "last_distinct", "parent_sid")

    def __init__(self, hwnd, sid, role, owner, style, exstyle, rect, title):
        self.hwnd, self.sid, self.role = hwnd, sid, role
        self.owner, self.style, self.exstyle = owner, style, exstyle
        self.rect, self.title = rect, title
        self.visible = bool(style & WS_VISIBLE)
        self.configured = False
        self.commits = 0
        self.last_frame_sha = None
        self.last_distinct = 0
        self.parent_sid = None


class HostWindowRegistry:
    """HWND -> Wayland surface map, input back-channel to the seat.

    input_sink(hwnd, wm, w, l, x, y) -> status is the seat's
    inject_input shape (lx-services/window); frames also recorded
    as rev-102 bytes in self.input_frames for the guest stub leg.
    """

    def __init__(self, compositor=None, input_sink=None):
        self.comp = compositor or FakeCompositor()
        self.input_sink = input_sink
        self.by_hwnd = {}
        self.by_sid = {}
        self.input_frames = []
        self.focus_hwnd = None
        self._btn_held = 0
        self._ptr_offset = (0, 0)   # frozen while a button is held

    # -- lifecycle --------------------------------------------------
    def create(self, hwnd, style=WS_CAPTION | WS_VISIBLE, exstyle=0,
               owner=0, rect=(0, 0, 640, 480), title=""):
        if not hwnd:
            return STATUS_INVALID_HANDLE, None
        if hwnd in self.by_hwnd:
            return STATUS_OBJECT_NAME_COLLISION, None
        role = classify(style, exstyle, owner)
        if role == "child":
            return STATUS_NOT_IMPLEMENTED, None  # inside parent crop
        if len(self.by_hwnd) >= WL_MAX:
            return STATUS_NO_MEMORY, None
        l, t, r, b = rect
        if r <= l or b <= t or r - l > MAX_FRAME_W or b - t > MAX_FRAME_H:
            return STATUS_INVALID_PARAMETER, None
        parent_sid = None
        if role == "popup":
            parent = self.by_hwnd.get(owner)
            if parent is None:
                return STATUS_INVALID_HANDLE, None  # popup needs owner surface
            parent_sid = parent.sid
        sid = self.comp.create_surface()
        if role == "popup":
            self.comp.get_popup(sid, parent_sid)
        else:
            self.comp.get_toplevel(sid)
            self.comp.set_title(sid, title)
            self.comp.set_app_id(sid, APP_ID)
            self.comp.set_decoration_server_side(sid)
            owner_rec = self.by_hwnd.get(owner) if owner else None
            if owner_rec is not None and owner_rec.role == "toplevel":
                self.comp.set_parent(sid, owner_rec.sid)
                parent_sid = owner_rec.sid
        rec = SurfaceRecord(hwnd, sid, role, owner, style, exstyle,
                            rect, title)
        rec.parent_sid = parent_sid
        self.by_hwnd[hwnd] = rec
        self.by_sid[sid] = rec
        # compositor answers with configure; client acks, then the
        # first present maps it (xdg-shell rule, ntview-wl xs_conf)
        self.comp.configure(sid, r - l, b - t)
        self.comp.ack_configure(sid)
        rec.configured = True
        return STATUS_OK, rec

    def destroy(self, hwnd):
        rec = self.by_hwnd.pop(hwnd, None)
        if rec is None:
            return STATUS_INVALID_HANDLE
        self.by_sid.pop(rec.sid, None)
        if self.focus_hwnd == hwnd:
            self.focus_hwnd = None
        # children/popups of a dying owner die first (owned-above
        # rule); iterate a copy, deepest owner chain first by role
        for child in [r for r in list(self.by_hwnd.values())
                      if r.owner == hwnd]:
            self.destroy(child.hwnd)
        self.comp.destroy(rec.sid)
        return STATUS_OK

    def set_title(self, hwnd, title):
        rec = self.by_hwnd.get(hwnd)
        if rec is None:
            return STATUS_INVALID_HANDLE
        rec.title = title
        if rec.role == "toplevel":
            self.comp.set_title(rec.sid, title)
        return STATUS_OK

    def sync_from_seat(self, windows):
        """Reconcile with lx-services/window WindowSeat.windows:
        create surfaces for new visible toplevels/popups, destroy
        surfaces whose HWND left the seat, retitle on change.
        Returns (created, destroyed) hwnd lists."""
        created, destroyed = [], []
        for hwnd in list(self.by_hwnd):
            if hwnd not in windows:
                self.destroy(hwnd)
                destroyed.append(hwnd)
        for hwnd, w in windows.items():
            title = w.get("title", b"")
            if isinstance(title, bytes):
                title = title.decode("utf-16-le", "replace").rstrip("\0")
            rec = self.by_hwnd.get(hwnd)
            if rec is None:
                if not w.get("visible"):
                    continue
                st, rec = self.create(
                    hwnd, style=w.get("style", WS_CAPTION | WS_VISIBLE),
                    exstyle=w.get("ex", 0), owner=w.get("parent", 0),
                    rect=w.get("rect", (0, 0, 640, 480)), title=title)
                if st == STATUS_OK:
                    created.append(hwnd)
            elif rec.title != title:
                self.set_title(hwnd, title)
        return created, destroyed

    # -- present ------------------------------------------------------
    def present(self, hwnd, pixels, w, h):
        """Attach one BGRA frame and commit, frame-callback paced
        shape: attach -> damage -> frame -> commit. Returns
        (status, proof dict). Proof is the pixel-read shape:
        distinct colors + sha256 + non-black, never exit-0 alone."""
        rec = self.by_hwnd.get(hwnd)
        if rec is None:
            return STATUS_INVALID_HANDLE, {}
        if not rec.configured:
            return STATUS_INVALID_PARAMETER, {}
        if w <= 0 or h <= 0 or w > MAX_FRAME_W or h > MAX_FRAME_H:
            return STATUS_INVALID_PARAMETER, {}
        if len(pixels) != w * h * 4:
            return STATUS_INVALID_PARAMETER, {}
        bid = self.comp.create_shm_buffer(w, h, pixels)
        self.comp.attach(rec.sid, bid)
        self.comp.damage(rec.sid, 0, 0, w, h)
        self.comp.frame(rec.sid)
        self.comp.commit(rec.sid)
        self.comp.release_buffer(bid)
        rec.commits += 1
        colors = {pixels[i:i + 4] for i in range(0, len(pixels), 4)}
        rec.last_distinct = len(colors)
        rec.last_frame_sha = hashlib.sha256(pixels).hexdigest()
        proof = dict(hwnd=hwnd, w=w, h=h, distinct=len(colors),
                     sha256=rec.last_frame_sha,
                     non_black=any(c[:3] != b"\0\0\0" for c in colors),
                     commits=rec.commits)
        return STATUS_OK, proof

    def write_ppm(self, hwnd, pixels, w, h, path):
        """Screenshot shape for proof: BGRA -> PPM on disk."""
        if hwnd not in self.by_hwnd or len(pixels) != w * h * 4:
            return STATUS_INVALID_PARAMETER
        with open(path, "wb") as f:
            f.write(b"P6\n%d %d\n255\n" % (w, h))
            for i in range(0, len(pixels), 4):
                b, g, r = pixels[i], pixels[i + 1], pixels[i + 2]
                f.write(bytes((r, g, b)))
        return STATUS_OK

    # -- input back-channel (host -> seat -> guest) -------------------
    def _emit(self, hwnd, wm, w=0, l=0, x=0, y=0):
        if hwnd not in self.by_hwnd:
            return STATUS_INVALID_HANDLE
        self.input_frames.append(INPUT.pack(hwnd, wm, 0, w, l, x, y))
        if self.input_sink is not None:
            return self.input_sink(hwnd, wm, w, l, x, y)
        return STATUS_OK

    def pointer_enter(self, sid, x, y):
        rec = self.by_sid.get(sid)
        if rec is None:
            return STATUS_INVALID_HANDLE
        if not self._btn_held:      # offset frozen during drag
            self._ptr_offset = (rec.rect[0], rec.rect[1])
        ox, oy = self._ptr_offset
        return self._emit(rec.hwnd, WM_MOUSEMOVE, 0, 0, ox + x, oy + y)

    def pointer_motion(self, sid, x, y):
        rec = self.by_sid.get(sid)
        if rec is None:
            return STATUS_INVALID_HANDLE
        ox, oy = self._ptr_offset
        return self._emit(rec.hwnd, WM_MOUSEMOVE, 0, 0, ox + x, oy + y)

    def pointer_button(self, sid, button, pressed, x, y):
        rec = self.by_sid.get(sid)
        if rec is None:
            return STATUS_INVALID_HANDLE
        wm = {(1, True): WM_LBUTTONDOWN, (1, False): WM_LBUTTONUP,
              (3, True): WM_RBUTTONDOWN, (3, False): WM_RBUTTONUP}.get(
                  (button, bool(pressed)))
        if wm is None:
            return STATUS_INVALID_PARAMETER
        if pressed:
            self._btn_held |= 1 << button
        else:
            self._btn_held &= ~(1 << button)
        ox, oy = self._ptr_offset
        return self._emit(rec.hwnd, wm, 0, 0, ox + x, oy + y)

    def pointer_axis(self, sid, delta_y, x, y):
        rec = self.by_sid.get(sid)
        if rec is None:
            return STATUS_INVALID_HANDLE
        ticks = 120 if delta_y < 0 else -120   # ntview-wl wheel shape
        ox, oy = self._ptr_offset
        return self._emit(rec.hwnd, WM_MOUSEWHEEL, ticks & 0xFFFF << 16,
                          0, ox + x, oy + y)

    def keyboard_key(self, sid, vk, pressed):
        rec = self.by_sid.get(sid)
        if rec is None:
            return STATUS_INVALID_HANDLE
        return self._emit(rec.hwnd,
                          WM_KEYDOWN if pressed else WM_KEYUP, vk, 0, 0, 0)

    def keyboard_enter(self, sid):
        """Host focus: disabled owner hands activation to its modal
        child (ntview-wl sm_kbd_enter); otherwise focus the HWND."""
        rec = self.by_sid.get(sid)
        if rec is None:
            return STATUS_INVALID_HANDLE
        target = rec
        if rec.style & WS_DISABLED:
            for child in self.by_hwnd.values():
                if child.owner == rec.hwnd and child.role == "toplevel" \
                        and not (child.style & WS_DISABLED):
                    target = child
                    break
        if target is not rec:
            self.comp.activate(target.sid)
        if self.focus_hwnd and self.focus_hwnd != target.hwnd:
            self._emit(self.focus_hwnd, WM_KILLFOCUS)
        self.focus_hwnd = target.hwnd
        return self._emit(target.hwnd, WM_SETFOCUS)

    def toplevel_close(self, sid):
        """Host close button -> WM_CLOSE to guest; guest decides.
        Surface stays until the seat destroys the HWND."""
        rec = self.by_sid.get(sid)
        if rec is None:
            return STATUS_INVALID_HANDLE
        return self._emit(rec.hwnd, WM_CLOSE)

    def toplevel_configure(self, sid, w, h):
        rec = self.by_sid.get(sid)
        if rec is None:
            return STATUS_INVALID_HANDLE
        if w <= 0 or h <= 0:
            return STATUS_INVALID_PARAMETER
        l, t = rec.rect[0], rec.rect[1]
        rec.rect = (l, t, l + w, t + h)
        self.comp.ack_configure(sid)
        return self._emit(rec.hwnd, WM_SIZE, 0, (h << 16) | w, w, h)
