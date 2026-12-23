#!/usr/bin/env python3
"""Light tests: python3 test_window_service.py -> PASS=n FAIL=m"""
import struct
import sys

from window_service import *  # noqa: F401,F403
import window_service as ws

passed = failed = 0


def check(name, cond):
    global passed, failed
    if cond:
        passed += 1
        print(f"PASS {name}")
    else:
        failed += 1
        print(f"FAIL {name}")


seat = ws.WindowSeat()
name = "RustyTreeWnd".encode("utf-16-le")
st, rep = seat.dispatch(ws.SVC_WIN_REGISTER_CLASS,
                        ws.REG.pack(4242, 0x3, 0x140001000) + name)
atom = struct.unpack("<H", rep)[0] if rep else 0
check("register-class atom 0xC001", st == 0 and atom == 0xC001)

title = "Notepad".encode("utf-16-le")
create = ws.CREATE.pack(4242, 777, atom, 0, ws.WS_VISIBLE, 0, 0,
                        10, 10, 810, 610) + title
check("create payload fits ring slot", len(create) <= ws.DATA_MAX)
st, rep = seat.dispatch(ws.SVC_WIN_CREATE, create)
hwnd = struct.unpack("<Q", rep)[0] if rep else 0
check("create hwnd 0x10002", st == 0 and hwnd == 0x00010002)

st, rep = seat.dispatch(ws.SVC_WIN_GET_MESSAGE, ws.GETMSG.pack(777, 1))
msg = ws.MSG.unpack(rep) if rep else (0, 0)
check("WM_CREATE queued", st == 0 and msg[0] == hwnd and msg[1] == ws.WM_CREATE)

st, rep = seat.dispatch(ws.SVC_WIN_SHOW, ws.SHOW.pack(hwnd, 1))
check("show was_visible=1 (WS_VISIBLE)", st == 0 and rep == b"\x01")
st, rep = seat.dispatch(ws.SVC_WIN_GET_MESSAGE, ws.GETMSG.pack(777, 1))
check("WM_PAINT on show", st == 0 and ws.MSG.unpack(rep)[1] == ws.WM_PAINT)

st, frame = seat.inject_input(hwnd, ws.WM_LBUTTONDOWN, w=1, x=100, y=50)
check("input frame REV shape", st == 0 and len(frame) == ws.INPUT.size)
st, rep = seat.dispatch(ws.SVC_WIN_GET_MESSAGE, ws.GETMSG.pack(777, 1))
m = ws.MSG.unpack(rep)
check("input queued WM_LBUTTONDOWN pt", m[1] == ws.WM_LBUTTONDOWN and m[6:8] == (100, 50))

st, _ = seat.dispatch(ws.SVC_WIN_POST, ws.pack_msg(hwnd, ws.WM_CLOSE))
st2, rep = seat.dispatch(ws.SVC_WIN_GET_MESSAGE, ws.GETMSG.pack(777, 0))
check("post+peek WM_CLOSE", st == 0 and ws.MSG.unpack(rep)[1] == ws.WM_CLOSE)
seat.dispatch(ws.SVC_WIN_GET_MESSAGE, ws.GETMSG.pack(777, 1))

st, _ = seat.dispatch(ws.SVC_WIN_DESTROY, struct.pack("<Q", hwnd))
st2, rep = seat.dispatch(ws.SVC_WIN_GET_MESSAGE, ws.GETMSG.pack(777, 1))
check("destroy WM_DESTROY", st == 0 and ws.MSG.unpack(rep)[1] == ws.WM_DESTROY)
st, _ = seat.dispatch(ws.SVC_WIN_SHOW, ws.SHOW.pack(hwnd, 1))
check("show dead hwnd INVALID_HANDLE", st == ws.STATUS_INVALID_HANDLE)
st, _ = seat.inject_input(hwnd, ws.WM_KEYDOWN, w=0x41)
check("input dead hwnd INVALID_HANDLE", st == ws.STATUS_INVALID_HANDLE)

bad = ws.CREATE.pack(1, 2, 0x9999, 0, 0, 0, 0, 0, 0, 1, 1)
st, _ = seat.dispatch(ws.SVC_WIN_CREATE, bad)
check("unregistered atom INVALID_PARAMETER", st == ws.STATUS_INVALID_PARAMETER)
st, _ = seat.dispatch(9999, b"x")
check("unknown service NOT_IMPLEMENTED", st == ws.STATUS_NOT_IMPLEMENTED)
st, _ = seat.dispatch(ws.SVC_WIN_CREATE, b"\x00" * (ws.DATA_MAX + 1))
check("oversize INVALID_PARAMETER", st == ws.STATUS_INVALID_PARAMETER)
st, _ = seat.dispatch(ws.SVC_WIN_CREATE, b"\x00" * 10)
check("truncated INVALID_PARAMETER", st == ws.STATUS_INVALID_PARAMETER)
st, _ = seat.dispatch(ws.SVC_WIN_GET_MESSAGE, ws.GETMSG.pack(31337, 1))
check("empty queue NOT_FOUND", st == ws.STATUS_NOT_FOUND)
long_name = ws.REG.pack(1, 0, 0) + ("X" * 33).encode("utf-16-le")
st, _ = seat.dispatch(ws.SVC_WIN_REGISTER_CLASS, long_name)
check("class name too long OBJECT_NAME_INVALID",
      st == ws.STATUS_OBJECT_NAME_INVALID)

# second window gets next HWND step 2, parent validation
st, rep = seat.dispatch(ws.SVC_WIN_CREATE,
                        ws.CREATE.pack(4242, 777, atom, 0, 0, 0, 0, 0, 0, 5, 5))
hwnd2 = struct.unpack("<Q", rep)[0]
check("second hwnd step 2", st == 0 and hwnd2 == 0x00010004)
st, _ = seat.dispatch(ws.SVC_WIN_CREATE,
                      ws.CREATE.pack(1, 2, atom, 0, 0, 0, 0xDEAD, 0, 0, 1, 1))
check("bad parent INVALID_HANDLE", st == ws.STATUS_INVALID_HANDLE)

print(f"PASS={passed} FAIL={failed}")
sys.exit(1 if failed else 0)
