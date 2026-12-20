#!/usr/bin/env python3
"""Host bridge: serve NK guest NKVC response frames on unix
datagram socket. Frames: 0x104a monitors (required, first),
optional 0x1074 create + 0x109a destroy. Validates magic/
channel/service/session; destroy request arg must match guest
HWND in destroy frame. Anything else: no reply, fail closed."""
import os, socket, struct, sys

def load(path):
    frame = open(path, "rb").read()
    if frame[:4] != b"NKVC" or frame[6] != 5:
        print(f"bridge: guest frame invalid {path}, refusing", flush=True); sys.exit(1)
    service = struct.unpack_from("<I", frame, 24)[0]
    return service, frame

def main() -> int:
    sock_path, frame_paths = sys.argv[1], sys.argv[2:]
    frames = {}
    for p in frame_paths:
        svc, frame = load(p); frames[svc] = frame
        print(f"bridge: guest frame service=0x{svc:x} len={len(frame)}", flush=True)
    if 0x104a in frames:
        count = struct.unpack_from("<Q", frames[0x104a], 36)[0]
        print(f"bridge: guest frame monitors={count}", flush=True)
    if 0x1006 in frames: frames[0x100f] = frames[0x1006]  # post alias
    destroy_hwnd = None
    if 0x109a in frames:
        destroy_hwnd = struct.unpack_from("<Q", frames[0x109a], 36)[0]
    s = socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM)
    try: os.unlink(sock_path)
    except FileNotFoundError: pass
    s.bind(sock_path)
    served = 0
    while True:
        data, addr = s.recvfrom(4096)
        ok = (len(data) >= 36 and data[:4] == b"NKVC" and data[6] == 5
              and data[8:10] == b"\x00\x01" and data[28] != 0)
        service = struct.unpack_from("<I", data, 24)[0] if len(data) >= 28 else 0
        if ok and service == 0x109a:
            # args=[token_id, generation] host-side, or [guest_hwnd]
            # from probe: if one arg, must match guest HWND.
            argc = struct.unpack_from("<I", data, 32)[0]
            if argc == 1:
                arg = struct.unpack_from("<Q", data, 36)[0]
                ok = destroy_hwnd is not None and arg == destroy_hwnd
        if not ok or service not in frames:
            print(f"bridge: rejected request len={len(data)} service=0x{service:x}", flush=True)
            continue
        s.sendto(frames[service], addr)
        served += 1
        print(f"bridge: served={served} service=0x{service:x} session={data[28]}", flush=True)

if __name__ == "__main__":
    raise SystemExit(main())
