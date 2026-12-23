#!/usr/bin/env python3
"""Headless fake-compositor tests for window_host. Membrane."""
import os
import struct
import sys
import tempfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)),
                                "..", "window"))
from window_host import (  # noqa: E402
    APP_ID, INPUT, STATUS_INVALID_HANDLE, STATUS_INVALID_PARAMETER,
    STATUS_NOT_IMPLEMENTED, STATUS_NO_MEMORY, STATUS_OBJECT_NAME_COLLISION,
    STATUS_OK, WL_MAX, WM_CLOSE, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE,
    WM_SETFOCUS, WM_SIZE, WS_CAPTION, WS_CHILD, WS_DISABLED, WS_EX_TOOLWINDOW,
    WS_POPUP, WS_VISIBLE, FakeCompositor, HostWindowRegistry, classify)

PASS = FAIL = 0


def check(name, cond):
    global PASS, FAIL
    if cond:
        PASS += 1
        print("PASS", name)
    else:
        FAIL += 1
        print("FAIL", name)


def frame(w, h, colors):
    px = bytearray()
    for i in range(w * h):
        px += colors[i % len(colors)]
    return bytes(px)


# classify shape (ntview-wl is_toplevel)
check("captioned unowned toplevel",
      classify(WS_CAPTION, 0, 0) == "toplevel")
check("plain unowned toplevel", classify(0, 0, 0) == "toplevel")
check("popup owned popup", classify(WS_POPUP, 0, 0x10002) == "popup")
check("tool window popup", classify(0, WS_EX_TOOLWINDOW, 0) == "popup")
check("child no surface", classify(WS_CHILD, 0, 0x10002) == "child")

sink_calls = []
reg = HostWindowRegistry(
    input_sink=lambda h, wm, w, l, x, y: sink_calls.append((h, wm, x, y))
    or STATUS_OK)

st, rec = reg.create(0x10002, title="Notepad",
                     rect=(100, 50, 740, 530))
check("create toplevel ok", st == STATUS_OK and rec.role == "toplevel")
ops = [o[0] for o in reg.comp.ops]
check("create op order",
      ops[:4] == ["wl_compositor.create_surface",
                  "xdg_wm_base.get_toplevel",
                  "xdg_toplevel.set_title",
                  "xdg_toplevel.set_app_id"])
check("app_id rustytree no wine",
      reg.comp.surfaces[rec.sid]["app_id"] == APP_ID == "rustytree")
check("server-side decoration",
      reg.comp.surfaces[rec.sid]["decoration"] == "server_side")
check("configure acked", rec.configured
      and "xdg_surface.ack_configure" in ops)

st, _ = reg.create(0x10002)
check("duplicate hwnd collision", st == STATUS_OBJECT_NAME_COLLISION)
st, _ = reg.create(0x10004, style=WS_CHILD | WS_VISIBLE, owner=0x10002)
check("child refused", st == STATUS_NOT_IMPLEMENTED)
st, _ = reg.create(0x10006, rect=(0, 0, 0, 10))
check("empty rect refused", st == STATUS_INVALID_PARAMETER)
st, _ = reg.create(0)
check("null hwnd refused", st == STATUS_INVALID_HANDLE)

# popup needs a live owner surface
st, pop = reg.create(0x10008, style=WS_POPUP | WS_VISIBLE,
                      owner=0x10002, rect=(120, 80, 320, 280),
                      title="menu")
check("popup created under owner", st == STATUS_OK
      and pop.role == "popup" and pop.parent_sid == rec.sid)
st, _ = reg.create(0x1000A, style=WS_POPUP | WS_VISIBLE, owner=0x99999)
check("orphan popup refused", st == STATUS_INVALID_HANDLE)

# owned toplevel gets set_parent (stays above owner)
st, dlg = reg.create(0x1000C, style=WS_CAPTION | WS_VISIBLE,
                      owner=0x10002, rect=(200, 150, 520, 350),
                      title="dialog")
check("owned toplevel parented", st == STATUS_OK
      and dlg.parent_sid == rec.sid
      and ("xdg_toplevel.set_parent", dlg.sid, rec.sid) in reg.comp.ops)

# present: pixel proof shape, not exit-0
px = frame(64, 48, [b"\x00\x00\x00\xff", b"\xff\xff\xff\xff",
                    b"\x00\x80\x00\xff", b"\x40\x40\xc0\xff"])
st, proof = reg.present(0x10002, px, 64, 48)
check("present ok distinct colors", st == STATUS_OK
      and proof["distinct"] == 4 and proof["non_black"]
      and len(proof["sha256"]) == 64 and proof["commits"] == 1)
ops = [o[0] for o in reg.comp.ops]
check("present op order attach damage frame commit",
      ops[-5:] == ["wl_shm_pool.create_buffer", "wl_surface.attach",
                   "wl_surface.damage_buffer", "wl_surface.frame",
                   "wl_surface.commit"] or
      ops[-6:-1] == ["wl_shm_pool.create_buffer", "wl_surface.attach",
                     "wl_surface.damage_buffer", "wl_surface.frame",
                     "wl_surface.commit"])
check("buffer released after commit",
      reg.comp.ops[-1][0] == "wl_buffer.release")
st, proof = reg.present(0x10002, b"\0" * 64 * 48 * 4, 64, 48)
check("black frame named black", st == STATUS_OK
      and proof["distinct"] == 1 and not proof["non_black"])
st, _ = reg.present(0x10002, px, 64, 47)
check("short frame refused", st == STATUS_INVALID_PARAMETER)
st, _ = reg.present(0x77777, px, 64, 48)
check("present bad hwnd refused", st == STATUS_INVALID_HANDLE)

with tempfile.TemporaryDirectory() as td:
    path = os.path.join(td, "proof.ppm")
    st = reg.write_ppm(0x10002, px, 64, 48, path)
    data = open(path, "rb").read()
    check("ppm screenshot written", st == STATUS_OK
          and data.startswith(b"P6\n64 48\n255\n")
          and len(data) == len(b"P6\n64 48\n255\n") + 64 * 48 * 3)

# input back-channel: offset, drag freeze, rev-102 frames, seat sink
reg.input_frames.clear(); sink_calls.clear()
st = reg.pointer_enter(rec.sid, 10, 20)
check("pointer enter offset to window pos", st == STATUS_OK
      and sink_calls[-1] == (0x10002, WM_MOUSEMOVE, 110, 70))
st = reg.pointer_button(rec.sid, 1, True, 10, 20)
check("button down emitted", sink_calls[-1][1] == WM_LBUTTONDOWN)
# entering another surface mid-drag must not move the offset
reg.pointer_enter(pop.sid, 0, 0)
reg.pointer_motion(rec.sid, 30, 40)
check("offset frozen while button held",
      sink_calls[-1] == (0x10002, WM_MOUSEMOVE, 130, 90))
reg.pointer_button(rec.sid, 1, False, 30, 40)
hwnd, wm, _pad, w, l, x, y = INPUT.unpack(reg.input_frames[-1])
check("rev102 frame layout", hwnd == 0x10002 and x == 130 and y == 90)
st = reg.pointer_motion(99999, 0, 0)
check("input bad surface refused", st == STATUS_INVALID_HANDLE)
st = reg.pointer_button(rec.sid, 9, True, 0, 0)
check("unknown button refused", st == STATUS_INVALID_PARAMETER)
reg.keyboard_key(rec.sid, 0x41, True)
check("key down emitted", sink_calls[-1][1] == WM_KEYDOWN)
reg.toplevel_close(rec.sid)
check("host close is WM_CLOSE not destroy",
      sink_calls[-1][1] == WM_CLOSE and 0x10002 in reg.by_hwnd)
st = reg.toplevel_configure(rec.sid, 800, 600)
check("configure resize WM_SIZE", st == STATUS_OK
      and sink_calls[-1][1] == WM_SIZE
      and reg.by_hwnd[0x10002].rect == (100, 50, 900, 650))
st = reg.toplevel_configure(rec.sid, 0, 600)
check("zero configure refused", st == STATUS_INVALID_PARAMETER)

# modal activation: disabled owner focus redirects to dialog
reg2 = HostWindowRegistry()
reg2.create(0x20002, style=WS_CAPTION | WS_VISIBLE | WS_DISABLED,
            title="owner")
reg2.create(0x20004, style=WS_CAPTION | WS_VISIBLE, owner=0x20002,
            title="modal")
owner_sid = reg2.by_hwnd[0x20002].sid
reg2.keyboard_enter(owner_sid)
check("disabled owner focus redirects to modal",
      reg2.focus_hwnd == 0x20004
      and any(o[0] == "xdg_activation.activate" for o in reg2.comp.ops))

# destroy cascades owned first, then owner; input after refused
st = reg.destroy(0x10002)
check("destroy owner cascades popup+dialog", st == STATUS_OK
      and not reg.by_hwnd)
check("destroy op order decoration first",
      [o[0] for o in reg.comp.ops if o[0].endswith(".destroy")][-4:] ==
      ["zxdg_decoration.destroy", "xdg_toplevel.destroy",
       "xdg_surface.destroy", "wl_surface.destroy"])
st = reg.pointer_motion(rec.sid, 0, 0)
check("input after destroy refused", st == STATUS_INVALID_HANDLE)
st = reg.destroy(0x10002)
check("double destroy refused", st == STATUS_INVALID_HANDLE)

# cap WL_MAX
reg3 = HostWindowRegistry()
ok = all(reg3.create(0x30002 + 2 * i)[0] == STATUS_OK
         for i in range(WL_MAX))
st, _ = reg3.create(0x3FFFF)
check("WL_MAX cap enforced", ok and st == STATUS_NO_MEMORY)

# sync_from_seat against the real WindowSeat shape
from window_service import WindowSeat, SVC_WIN_REGISTER_CLASS, \
    SVC_WIN_CREATE, REG, CREATE  # noqa: E402
seat = WindowSeat()
st, atom_b = seat.dispatch(
    SVC_WIN_REGISTER_CLASS,
    REG.pack(4242, 0, 0x140001000) + "Notepad".encode("utf-16-le"))
atom = struct.unpack("<H", atom_b)[0]
st, hwnd_b = seat.dispatch(
    SVC_WIN_CREATE,
    CREATE.pack(4242, 4243, atom, 0, WS_CAPTION | WS_VISIBLE, 0, 0,
                0, 0, 640, 480) + "Untitled".encode("utf-16-le"))
hwnd = struct.unpack("<Q", hwnd_b)[0]
reg4 = HostWindowRegistry(input_sink=seat.inject_input)
created, destroyed = reg4.sync_from_seat(seat.windows)
check("sync creates surface for seat hwnd",
      created == [hwnd] and destroyed == []
      and reg4.by_hwnd[hwnd].title == "Untitled")
sid = reg4.by_hwnd[hwnd].sid
reg4.pointer_button(sid, 1, True, 5, 6)
q = seat.queues[4243]
check("host click queues to guest owner tid",
      any(struct.unpack_from("<I", m, 8)[0] == WM_LBUTTONDOWN
          for m in q))
seat.windows[hwnd]["title"] = "Saved".encode("utf-16-le")
reg4.sync_from_seat(seat.windows)
check("sync retitles", reg4.by_hwnd[hwnd].title == "Saved")
del seat.windows[hwnd]
created, destroyed = reg4.sync_from_seat(seat.windows)
check("sync destroys departed hwnd",
      destroyed == [hwnd] and hwnd not in reg4.by_hwnd)

print(f"PASS={PASS} FAIL={FAIL}")
sys.exit(1 if FAIL else 0)
