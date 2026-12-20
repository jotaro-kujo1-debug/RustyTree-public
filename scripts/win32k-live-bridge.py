#!/usr/bin/env python3
"""Live TCP bridge: length-prefixed NKVC frames over TCP,
serving guest response frames (0x104a/0x1074/0x1006/0x109a).
This is the live host channel Wine probe consumes in the same
run the guest frames were extracted. Guest leg itself is still
file-witness: NK guest has no virtio-serial/net device in the
gui scenario (COM1 is kernel tracing), checked in NK source
slice 2. TCP replaces unix-datagram file serving host-side so
probe/bridge can be separate processes/hosts; frames identical.
Usage: win32k-live-bridge.py <port> <frame.bin>...
Wire: u32 LE length + NKVC frame, both directions.
"""
import socket, struct, sys, threading

def load(path):
    frame = open(path, "rb").read()
    if frame[:4] != b"NKVC" or frame[6] != 5:
        print(f"live-bridge: invalid guest frame {path}", flush=True); sys.exit(1)
    return struct.unpack_from("<I", frame, 24)[0], frame

def main():
    port, paths = int(sys.argv[1]), sys.argv[2:]
    frames = {}
    for p in paths:
        svc, frame = load(p); frames[svc] = frame
        print(f"live-bridge: guest frame service=0x{svc:x} len={len(frame)}", flush=True)
    if 0x1006 in frames: frames[0x100f] = frames[0x1006]  # post alias
    destroy_hwnd = struct.unpack_from("<Q", frames[0x109a], 36)[0] if 0x109a in frames else None
    srv = socket.socket(); srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("127.0.0.1", port)); srv.listen(8)
    print(f"live-bridge: listening tcp=127.0.0.1:{port}", flush=True)
    served = [0]
    def handle(conn):
        buf = b""
        while True:
            while len(buf) < 4:
                chunk = conn.recv(4096)
                if not chunk: return
                buf += chunk
            n = struct.unpack_from("<I", buf, 0)[0]
            while len(buf) < 4 + n:
                chunk = conn.recv(4096)
                if not chunk: return
                buf += chunk
            data, buf = buf[4:4+n], buf[4+n:]
            ok = (len(data) >= 36 and data[:4] == b"NKVC" and data[6] == 5
                  and data[8:10] == b"\x00\x01" and data[28] != 0)
            service = struct.unpack_from("<I", data, 24)[0] if len(data) >= 28 else 0
            if ok and service == 0x109a:
                argc = struct.unpack_from("<I", data, 32)[0]
                if argc == 1:
                    ok = destroy_hwnd is not None and struct.unpack_from("<Q", data, 36)[0] == destroy_hwnd
            if not ok or service not in frames:
                print(f"live-bridge: rejected service=0x{service:x}", flush=True); continue
            conn.sendall(struct.pack("<I", len(frames[service])) + frames[service])
            served[0] += 1
            print(f"live-bridge: served={served[0]} service=0x{service:x} session={data[28]}", flush=True)
    while True:
        conn, _ = srv.accept()
        threading.Thread(target=handle, args=(conn,), daemon=True).start()

if __name__ == "__main__":
    main()
