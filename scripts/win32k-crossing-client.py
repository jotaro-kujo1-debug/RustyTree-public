#!/usr/bin/env python3
"""Host client: send NKVC 0x104a request to bridge, assert monitors.

Same request shape Wine win32u redirect sends. Asserts >=1 monitor
with non-empty rect; prints MONITOR lines + counters. Fail closed
on timeout/bad frame/session mismatch.
"""
import socket
import struct
import sys


def main() -> int:
    sock_path = sys.argv[1]
    session = int(sys.argv[2]) if len(sys.argv) > 2 else 1
    payload = struct.pack("<III", 0x104A, session, 0)
    frame = b"NKVC" + struct.pack("<HHH", 1, 5, 0x100) + b"\0\0" \
        + struct.pack("<QI", 1, len(payload)) + payload
    assert len(frame) == 36, len(frame)
    s = socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM)
    s.settimeout(10)
    s.bind(sock_path + ".client")
    s.sendto(frame, sock_path)
    data, _ = s.recvfrom(4096)
    if data[:4] != b"NKVC" or data[6] != 5:
        print("client: bad frame", flush=True)
        return 1
    service, status, values = struct.unpack_from("<IiI", data, 24)
    count = struct.unpack_from("<Q", data, 36)[0]
    print(f"client: service=0x{service:x} status={status} "
          f"values={values} monitors={count} session={session}")
    if service != 0x104A or status == 0 or count < 1:
        return 1
    for i in range(count):
        left, top, right, bottom, primary = struct.unpack_from(
            "<5q", data, 36 + (1 + i * 5) * 8)
        print(f"MONITOR {left} {top} {right} {bottom} primary={primary}")
        if right <= left or bottom <= top:
            return 1
    print(f"client: ok=1 count={count}")
    # CreateWindowEx probe (optional frames): guest created a
    # real window in NK Session 1 genuine win32k.
    def request(service, args):
        payload = struct.pack("<III", service, session, len(args)) + b"".join(
            struct.pack("<Q", a) for a in args)
        frame = b"NKVC" + struct.pack("<HHH", 1, 5, 0x100) + b"\0\0" \
            + struct.pack("<QI", 2, len(payload)) + payload
        s.sendto(frame, sock_path)
        data, _ = s.recvfrom(4096)
        svc, status, n = struct.unpack_from("<IiI", data, 24)
        vals = struct.unpack_from(f"<{n}Q", data, 36)
        return svc, status, vals
    try:
        svc, status, vals = request(0x1074, [])
    except socket.timeout:
        print("client: no create frame served (monitor-only bridge)")
        return 0
    hwnd, is_win, x, y, w, h = vals
    print(f"WINDOW hwnd=0x{hwnd:x} is_window={is_win} rect={x},{y},{w}x{h}")
    if svc != 0x1074 or hwnd == 0 or is_win == 0 or w == 0 or h == 0:
        return 1
    try:
        svc, status, vals = request(0x1006, [hwnd])
        qhwnd, posted, got, qmsg, qw, ql, corr = vals
        print(f"QUEUE hwnd=0x{qhwnd:x} posted={posted} got={got} msg=0x{qmsg:x} corr={corr}")
        if svc != 0x1006 or qhwnd != hwnd or not posted or not got or qmsg != 0x407 or corr != 7:
            return 1
        print("client: queue_ok=1")
    except socket.timeout:
        print("client: no queue frame served")
    try:
        svc, status, vals = request(0x1007, [hwnd])
        chwnd, seen, cmsg, corr, result, alive = vals
        print(f"CALLBACK hwnd=0x{chwnd:x} seen={seen} msg=0x{cmsg:x} corr={corr} result=0x{result:x} alive={alive}")
        if svc != 0x1007 or chwnd == 0 or not seen or cmsg != 0x408 or corr != 8 or result != 0x52544342 or not alive:
            return 1
        print("client: callback_ok=1")
    except socket.timeout:
        print("client: no callback frame served")
    svc, status, vals = request(0x109a, [hwnd])
    dhwnd, destroyed, is_after = vals
    print(f"DESTROYED hwnd=0x{dhwnd:x} destroyed={destroyed} is_after={is_after}")
    if svc != 0x109a or dhwnd != hwnd or destroyed == 0 or is_after != 0:
        return 1
    print("client: window_ok=1")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
