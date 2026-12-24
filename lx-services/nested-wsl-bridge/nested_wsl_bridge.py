#!/usr/bin/env python3
"""Nested-WSL socket bridge membrane.

Relevance: host Fedora owns nested WSL Ubuntu kernel; interop calls
become host calls. Chain (two hops, socket doorbell, ring payload):
  WSL Ubuntu (L2) --AF_VSOCK CID 2 port--> guest Windows forwarder
  guest Windows --IVSHMEM ring record--> host Fedora ring reader
Guest grants ring pages once; after grant, records ride shared
memory, no per-message guest copy beyond the forwarder write.
Membrane only: loopback stub transport in container tests.
established=false always. No PC/guest touch.
"""
import socket, struct, sys

MAGIC = b"RTNW"; VER = 1; MAX_PAYLOAD = 65536
KIND_INTEROP_CALL, KIND_INTEROP_RESULT, KIND_SEAT = 1, 2, 3
# .NET sandwich kinds (dotnet_sandwich.py / mono-split SandwichChannel.cs):
# host asks, guest answers; callback is guest event -> host Mono delegate.
KIND_REG_ASK, KIND_REG_ANSWER = 4, 5
KIND_UEV_APPLY, KIND_UEV_CAPTURE = 6, 7
KIND_CALLBACK, KIND_CALLBACK_RESULT = 8, 9
VSOCK_CID_HOST = 2          # guest Windows, from WSL side
VSOCK_PORT = 40001          # ours; WSL itself uses 50000s
HDR = struct.Struct("<4sBBHQI")  # magic ver kind session seq payload_len
# AF_HYPERV service GUID shape: port in Data1 of vsock template
HV_GUID_TEMPLATE = "{port:08x}-facb-11e6-bd58-64006a7986d3"

def fnv1a(data: bytes) -> int:
    h = 0x811c9dc5
    for b in data:
        h = ((h ^ b) * 0x01000193) & 0xFFFFFFFF
    return h

def encode(kind, session, seq, payload: bytes) -> bytes:
    if kind not in (1, 2, 3, 4, 5, 6, 7, 8, 9): raise ValueError("bad kind")
    if len(payload) > MAX_PAYLOAD: raise ValueError("payload too large")
    body = HDR.pack(MAGIC, VER, kind, session, seq, len(payload)) + payload
    return body + struct.pack("<I", fnv1a(body))

def decode(buf: bytes):
    if len(buf) < HDR.size + 4: raise ValueError("torn: short")
    magic, ver, kind, session, seq, plen = HDR.unpack_from(buf)
    if magic != MAGIC: raise ValueError("bad magic")
    if ver != VER: raise ValueError("bad version")
    if plen > MAX_PAYLOAD: raise ValueError("payload too large")
    if len(buf) != HDR.size + plen + 4: raise ValueError("torn: length")
    if struct.unpack_from("<I", buf, HDR.size + plen)[0] != fnv1a(buf[:HDR.size+plen]):
        raise ValueError("checksum mismatch")
    return kind, session, seq, buf[HDR.size:HDR.size+plen]

class WslVsockClient:
    """WSL-side client. Real AF_VSOCK when available; stub sock injected in tests."""
    def __init__(self, session, sock=None, cid=VSOCK_CID_HOST, port=VSOCK_PORT):
        self.session, self.seq, self.cid, self.port = session, 0, cid, port
        self.sock = sock
    def connect(self):
        if self.sock is None:
            if not hasattr(socket, "AF_VSOCK"): raise RuntimeError("no AF_VSOCK here")
            self.sock = socket.socket(socket.AF_VSOCK, socket.SOCK_STREAM)
            self.sock.connect((self.cid, self.port))
        return self
    def interop_call(self, payload: bytes) -> bytes:
        self.seq += 1
        self.sock.sendall(encode(KIND_INTEROP_CALL, self.session, self.seq, payload))
        return self._recv()
    def _recv(self):
        head = self._exact(HDR.size)
        plen = HDR.unpack(head)[5]
        rest = self._exact(plen + 4)
        kind, session, seq, payload = decode(head + rest)
        if session != self.session: raise ValueError("session drift")
        if kind != KIND_INTEROP_RESULT: raise ValueError("bad result kind")
        return payload
    def _exact(self, n):
        buf = b""
        while len(buf) < n:
            chunk = self.sock.recv(n - len(buf))
            if not chunk: raise ConnectionError("closed")
            buf += chunk
        return buf

class GuestForwarder:
    """Guest Windows shape: AF_HYPERV listener -> IVSHMEM ring record.
    Python model: sock = accepted vsock/hv socket, ring = bytearray
    standing in for IVSHMEM BAR2 pages. Validates whole, refuses
    drift/torn, writes record at ring offset, returns result record."""
    def __init__(self, session, ring: bytearray):
        self.session, self.ring, self.offset, self.refused = session, ring, 0, 0
        self.service_guid = HV_GUID_TEMPLATE.format(port=VSOCK_PORT)
    def forward_one(self, sock, handler):
        head = b""
        while len(head) < HDR.size:
            c = sock.recv(HDR.size - len(head))
            if not c: raise ConnectionError("closed")
            head += c
        plen = HDR.unpack(head)[5]
        rest = b""
        while len(rest) < plen + 4:
            c = sock.recv(plen + 4 - len(rest))
            if not c: raise ConnectionError("closed")
            rest += c
        raw = head + rest
        try:
            kind, session, seq, payload = decode(raw)
            if session != self.session: raise ValueError("session drift")
            if kind != KIND_INTEROP_CALL: raise ValueError("bad kind")
        except ValueError:
            self.refused += 1
            raise
        if self.offset + len(raw) > len(self.ring): raise ValueError("ring full")
        self.ring[self.offset:self.offset+len(raw)] = raw
        self.offset += len(raw)
        result = handler(payload)
        sock.sendall(encode(KIND_INTEROP_RESULT, session, seq, result))
        return payload

class HostRingReader:
    """Host Fedora reader over IVSHMEM ring bytes. established=false."""
    established = False
    def __init__(self, session, ring: bytes):
        self.session, self.ring, self.offset = session, ring, 0
    def read_next(self):
        if self.offset + HDR.size > len(self.ring): return None
        plen = HDR.unpack_from(self.ring, self.offset)[5]
        end = self.offset + HDR.size + plen + 4
        if end > len(self.ring): raise ValueError("torn ring record")
        kind, session, seq, payload = decode(bytes(self.ring[self.offset:end]))
        if session != self.session: raise ValueError("session drift")
        self.offset = end
        return kind, seq, payload

if __name__ == "__main__":
    print(f"nested-wsl-bridge membrane established=false vsock=CID{VSOCK_CID_HOST}:{VSOCK_PORT} hv_guid={HV_GUID_TEMPLATE.format(port=VSOCK_PORT)}")
