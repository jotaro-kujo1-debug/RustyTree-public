#!/usr/bin/env python3
"""Host bridge for stitch slice 2.

Serves the NK guest agent's NKVC Graphics response frame
(crossing-response.bin, written by guest/nkagent inside NK
Session 1 from genuine win32k) on a unix datagram socket.
Wine win32u redirect (RUSTYTREE_WIN32K_CROSSING_SOCK) sends a
0x104a request; bridge validates magic/channel/service/session
and replies with the guest frame. Anything else: no reply,
caller fails closed. Counters printed per request.
"""
import socket
import struct
import sys

def main() -> int:
    sock_path, frame_path = sys.argv[1], sys.argv[2]
    frame = open(frame_path, "rb").read()
    if frame[:4] != b"NKVC" or frame[6] != 5 or frame[24:26] != b"\x4a\x10":
        print("bridge: guest frame invalid, refusing", flush=True)
        return 1
    count = struct.unpack_from("<Q", frame, 36)[0]
    rects = []
    for i in range(count):
        v = struct.unpack_from("<5q", frame, 36 + (1 + i * 5) * 8)
        rects.append(v)
    print(f"bridge: guest frame monitors={count} rects={rects}", flush=True)
    s = socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM)
    try:
        import os
        os.unlink(sock_path)
    except FileNotFoundError:
        pass
    s.bind(sock_path)
    served = 0
    while True:
        data, addr = s.recvfrom(4096)
        ok = (
            len(data) >= 36
            and data[:4] == b"NKVC"
            and data[6] == 5
            and data[8:10] == b"\x00\x01"
            and data[24:26] == b"\x4a\x10"
            and data[28] != 0
        )
        if not ok:
            print(f"bridge: rejected request len={len(data)}", flush=True)
            continue
        s.sendto(frame, addr)
        served += 1
        print(f"bridge: served={served} service=0x104a session={data[28]}", flush=True)

if __name__ == "__main__":
    raise SystemExit(main())
