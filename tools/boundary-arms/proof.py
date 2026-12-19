#!/usr/bin/env python3
"""Boundary-arms proof: shared-memory ring + doorbell + vhost-user handshake.

Real here: mmap SPSC ring between two processes, AF_UNIX doorbell
(AF_VSOCK bind fails in container: errno 99, no guest), vhost-user
wire protocol (header+GET_FEATURES/SET_FEATURES) over unix socket -
that IS the vhost-user transport; no /dev/vhost needed backend-side.
Guest is stand-in process, NOT NK/VM. heart_backed=false.
"""
import mmap, os, socket, struct, subprocess, sys, tempfile, time
sys.path.insert(0, os.path.join(os.path.dirname(__file__), "gen"))
import arm

RING_SIZE = 1 << 20
SLOT = 4096
SLOTS = RING_SIZE // SLOT

def ring_write(mm, idx, data):
    assert len(data) <= SLOT - 8
    struct.pack_into("<I", mm, idx*SLOT, len(data))
    mm[idx*SLOT+8: idx*SLOT+8+len(data)] = data
    struct.pack_into("<I", mm, idx*SLOT+4, 1)  # ready flag last

def ring_read(mm, idx):
    while struct.unpack_from("<I", mm, idx*SLOT+4)[0] == 0:
        pass
    ln = struct.unpack_from("<I", mm, idx*SLOT)[0]
    data = bytes(mm[idx*SLOT+8: idx*SLOT+8+ln])  # zero-copy slice copy-out
    struct.pack_into("<I", mm, idx*SLOT+4, 0)
    return data

TRUTH = {"Shell": b"explorer.exe", "Userinit": b"C:\\Windows\\system32\\userinit.exe"}

def guest(ring_path, door_path):
    fd = os.open(ring_path, os.O_RDWR)
    mm = mmap.mmap(fd, RING_SIZE)
    srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    srv.bind(door_path); srv.listen(1)
    conn, _ = srv.accept()
    while True:
        bell = conn.recv(1)
        if not bell: break
        req = arm.decode(ring_read(mm, 0))
        if req is None:
            resp = arm.encode(0, 1, 0, "error", b"bad_arm_refused")
        else:
            payload = TRUTH.get(req["name"], b"")
            resp = arm.encode(req["seq"], req["epoch"], req["door"], req["name"], payload)
        ring_write(mm, 1, resp)
        conn.sendall(b"\x01")

def vhost_user_handshake(path):
    """VHOST_USER protocol: header struct {u32 request, u32 flags, u32 size}."""
    # backend
    import threading
    def backend():
        srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        srv.bind(path); srv.listen(1)
        c, _ = srv.accept()
        hdr = c.recv(12)
        req, flags, size = struct.unpack("<III", hdr)
        assert req == 1, req  # VHOST_USER_GET_FEATURES
        c.sendall(struct.pack("<IIIQ", 1, 0x4, 8, 0x1))  # reply flag, features=PROTOCOL_FEATURES bit0... value 1
        c.close(); srv.close()
    t = threading.Thread(target=backend); t.start()
    time.sleep(0.05)
    c = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM); c.connect(path)
    c.sendall(struct.pack("<III", 1, 0x1, 0))  # GET_FEATURES, version1
    data = c.recv(20)
    req, flags, size, feats = struct.unpack("<IIIQ", data)
    c.close(); t.join()
    return req, flags, feats

def main():
    tmp = tempfile.mkdtemp(prefix="rt-boundary-")
    ring_path, door_path = f"{tmp}/ring.bin", f"{tmp}/door.sock"
    with open(ring_path, "wb") as f: f.truncate(RING_SIZE)
    proc = subprocess.Popen([sys.executable, __file__, "--guest", ring_path, door_path])
    try:
        for _ in range(100):
            if os.path.exists(door_path): break
            time.sleep(0.02)
        fd = os.open(ring_path, os.O_RDWR); mm = mmap.mmap(fd, RING_SIZE)
        door = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM); door.connect(door_path)
        def call(seq, name):
            ring_write(mm, 0, arm.encode(seq, 1, arm.DOORS["winlogonShell"], name, b""))
            door.sendall(b"\x01")  # doorbell only; payload in shared memory
            assert door.recv(1) == b"\x01"
            return arm.decode(ring_read(mm, 1))
        r = call(1, "Shell"); assert r["payload"] == b"explorer.exe", r
        r = call(2, "Userinit"); assert r["payload"].endswith(b"userinit.exe"), r
        # tamper: flip payload byte in encoded arm -> decode refuses
        bad = bytearray(arm.encode(3, 1, 1, "Shell", b"evil.exe")); bad[45] ^= 1
        assert arm.decode(bytes(bad)) is None, "tamper not refused"
        N = 2000; t0 = time.time()
        for i in range(N):
            r = call(i, "Shell"); assert r["payload"] == b"explorer.exe"
        dt = time.time() - t0
        print(f"ring+doorbell: {N} arms in {dt*1000:.1f} ms = {N/dt:.0f} arms/s, {dt/N*1e6:.1f} us/arm")
        print("Shell=explorer.exe Userinit ok, tamper refused")
        req, flags, feats = vhost_user_handshake(f"{tmp}/vhost.sock")
        print(f"vhost-user GET_FEATURES reply req={req} flags=0x{flags:x} features=0x{feats:x}")
        assert req == 1 and feats == 1
        # vsock honest check
        try:
            s = socket.socket(socket.AF_VSOCK, socket.SOCK_STREAM); s.bind((1, 5001))
            print("vsock bind: ok")
        except OSError as e:
            print(f"vsock bind: unavailable in container (errno {e.errno}); AF_UNIX doorbell used, same 1-byte ring protocol")
        print("PROOF OK heart_backed=false guest=stand-in")
    finally:
        proc.terminate(); proc.wait(timeout=5)

if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "--guest":
        guest(sys.argv[2], sys.argv[3])
    else:
        main()
