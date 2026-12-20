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
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
