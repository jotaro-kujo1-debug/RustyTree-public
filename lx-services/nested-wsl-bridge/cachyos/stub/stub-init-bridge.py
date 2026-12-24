#!/usr/bin/env python3
"""Tiny stub init bridge: distro boot command face of stub kernel.

Runs inside WSL distro at boot (wsl.conf [boot] command=, see
stub-boot.conf.snippet). Opens AF_VSOCK CID 2 (guest Windows
forwarder, port 40001) and forwards bounded nested-bridge records
(kinds 1-9 incl. .NET sandwich 4-9) from a local AF_UNIX socket.
Refuse-whole: torn/checksum/oversize/session-drift/bad-kind records
forward nothing and get no reply. established=false until real
guest+WSL run proves it. No deps beyond stdlib + sibling codec.
"""
import os, socket, sys, time
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
from nested_wsl_bridge import (HDR, MAX_PAYLOAD, VSOCK_CID_HOST,
                               VSOCK_PORT, decode)

LOCAL_SOCK = "/run/rustytree-stub.sock"
KINDS = (1, 2, 3, 4, 5, 6, 7, 8, 9)

def _exact(sock, n):
    buf = b""
    while len(buf) < n:
        chunk = sock.recv(n - len(buf))
        if not chunk: raise ConnectionError("closed")
        buf += chunk
    return buf

def read_frame(sock):
    """One whole RTNW frame or raise. Oversize refused from header
    alone, before reading/forwarding any payload bytes."""
    head = _exact(sock, HDR.size)
    plen = HDR.unpack(head)[5]
    if plen > MAX_PAYLOAD: raise ValueError("payload too large")
    return head + _exact(sock, plen + 4)

class StubInitBridge:
    """vsock_sock injected in tests (socketpair); real AF_VSOCK in main."""
    def __init__(self, session, vsock_sock):
        self.session, self.vsock = session, vsock_sock
        self.forwarded = self.refused = 0
    def forward_one(self, local_sock):
        raw = read_frame(local_sock)
        try:
            kind, session, seq, _ = decode(raw)
            if session != self.session: raise ValueError("session drift")
            if kind not in KINDS: raise ValueError("bad kind")
        except ValueError:
            self.refused += 1
            raise
        self.vsock.sendall(raw)
        reply = read_frame(self.vsock)
        try:
            rkind, rsession, rseq, _ = decode(reply)
            if rsession != self.session: raise ValueError("reply session drift")
            if rseq != seq: raise ValueError("reply seq drift")
        except ValueError:
            self.refused += 1
            raise
        local_sock.sendall(reply)
        self.forwarded += 1
        return kind, rkind

def connect_vsock(retries=3, delay=2.0):
    for i in range(retries):
        try:
            if not hasattr(socket, "AF_VSOCK"):
                raise RuntimeError("no AF_VSOCK here")
            s = socket.socket(socket.AF_VSOCK, socket.SOCK_STREAM)
            s.connect((VSOCK_CID_HOST, VSOCK_PORT))
            return s
        except Exception as e:
            print(f"stub-init vsock attempt {i+1}/{retries} failed: {e} established=false")
            if i + 1 < retries: time.sleep(delay)
    return None

def main(retries=3, delay=2.0):
    vsock = connect_vsock(retries, delay)
    if vsock is None:
        print("stub-init: no guest forwarder, exiting clean established=false")
        return 0  # boot command must not wedge distro boot
    bridge = StubInitBridge(session=1, vsock_sock=vsock)
    if os.path.exists(LOCAL_SOCK): os.unlink(LOCAL_SOCK)
    srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    srv.bind(LOCAL_SOCK); srv.listen(4)
    print(f"stub-init: {LOCAL_SOCK} -> vsock CID{VSOCK_CID_HOST}:{VSOCK_PORT} established=false")
    while True:
        conn, _ = srv.accept()
        try:
            while True: bridge.forward_one(conn)
        except (ConnectionError, ValueError) as e:
            print(f"stub-init: conn closed/refused: {e} established=false")
        finally:
            conn.close()

if __name__ == "__main__":
    sys.exit(main())
