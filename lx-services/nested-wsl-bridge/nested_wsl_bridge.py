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
# Interop cache kinds (2026-12-24 inverted-WSLg direction): WSL
# pushes changed state, guest cache serves, Fedora pulls since-LSN.
KIND_CACHE_PUSH, KIND_CACHE_PULL, KIND_CACHE_SERVED = 10, 11, 12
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
    if kind not in (1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12): raise ValueError("bad kind")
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
    def cache_push(self, epoch, lsn, rows):
        self.seq += 1
        body = f"epoch={epoch} lsn={lsn}\n" + "".join(
            f"{k}\t{v}\n" for k, v in rows)
        self.sock.sendall(encode(KIND_CACHE_PUSH, self.session,
                                 self.seq, body.encode()))
        return self._recv(KIND_CACHE_SERVED)
    def cache_pull(self, epoch, since):
        self.seq += 1
        body = f"epoch={epoch} since={since}\n"
        self.sock.sendall(encode(KIND_CACHE_PULL, self.session,
                                 self.seq, body.encode()))
        return self._recv(KIND_CACHE_SERVED)
    def _recv(self, want=KIND_INTEROP_RESULT):
        head = self._exact(HDR.size)
        plen = HDR.unpack(head)[5]
        rest = self._exact(plen + 4)
        kind, session, seq, payload = decode(head + rest)
        if session != self.session: raise ValueError("session drift")
        if kind != want: raise ValueError("bad result kind")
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
    def __init__(self, session, ring: bytearray, cache=None):
        self.session, self.ring, self.offset, self.refused = session, ring, 0, 0
        self.cache = cache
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
            if kind in (KIND_CACHE_PUSH, KIND_CACHE_PULL):
                if self.cache is None: raise ValueError("no cache")
                # Ring space first, then apply/serve: a refused
                # cache record writes no ring bytes, gets no
                # reply, and consumes no LSN (fail closed).
                if self.offset + len(raw) > len(self.ring):
                    raise ValueError("ring full")
                served = (self.cache.push(payload)
                          if kind == KIND_CACHE_PUSH
                          else self.cache.pull(payload))
                self.ring[self.offset:self.offset+len(raw)] = raw
                self.offset += len(raw)
                sock.sendall(encode(KIND_CACHE_SERVED, session,
                                    seq, served))
                return payload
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

import re as _re
_CACHE_KEY = _re.compile(r"^[A-Za-z0-9_./:\\-]{1,128}$")
CACHE_MAX_KEYS = 4096

class GuestInteropCache:
    """Guest-side interop cache (membrane, established=false).

    WSL pushes changed state (kind 10), guest cache serves it,
    Fedora pulls since-LSN (kind 11 -> kind 12). Envelope
    semantics match the svc86 seat envelope: per-epoch strictly
    increasing LSN, duplicate/older LSN and stale epoch refuse
    whole with state untouched, newer epoch resets, LSN gap
    accepted and labelled by the head jump. Grammar (text):
      push:   "epoch=<n> lsn=<n>\n" rows "key\tvalue\n"
      pull:   "epoch=<n> since=<n>\n"
      served: "epoch=<e> head=<h> established=false\n"
              rows "lsn\tkey\tvalue\n" (lsn > since, sorted)
    Push ack is the served header alone. Pull against an empty
    cache, a foreign epoch, or since > head refuses (drift).
    """
    established = False
    def __init__(self):
        self.epoch, self.head, self.rows = 0, 0, {}
    def _head_line(self):
        return f"epoch={self.epoch} head={self.head} established=false\n"
    def push(self, payload: bytes) -> bytes:
        try: text = payload.decode("ascii")
        except UnicodeDecodeError: raise ValueError("cache push not ascii")
        lines = text.split("\n")
        m = _re.fullmatch(r"epoch=([0-9]+) lsn=([0-9]+)", lines[0])
        if not m: raise ValueError("cache push header")
        epoch, lsn = int(m.group(1)), int(m.group(2))
        if epoch == 0 or lsn == 0: raise ValueError("cache epoch/lsn zero")
        rows = []
        for line in lines[1:]:
            if line == "": continue
            parts = line.split("\t")
            if len(parts) != 2 or not _CACHE_KEY.match(parts[0]) \
                    or not parts[1] or len(parts[1]) > 4096 \
                    or not all(32 <= ord(c) < 127 for c in parts[1]):
                raise ValueError("cache push row")
            rows.append((parts[0], parts[1]))
        if not rows: raise ValueError("cache push empty")
        if len({k for k, _ in rows}) != len(rows):
            raise ValueError("cache push dup key")
        if epoch < self.epoch: raise ValueError("cache stale epoch")
        if epoch == self.epoch and lsn <= self.head:
            raise ValueError("cache duplicate lsn")
        base = {} if epoch > self.epoch else self.rows
        if len(set(base) | {k for k, _ in rows}) > CACHE_MAX_KEYS:
            raise ValueError("cache full")
        # All validation done; apply atomically.
        self.rows = dict(base)
        for k, v in rows: self.rows[k] = (lsn, v)
        self.epoch, self.head = epoch, lsn
        return self._head_line().encode()
    def pull(self, payload: bytes) -> bytes:
        try: text = payload.decode("ascii")
        except UnicodeDecodeError: raise ValueError("cache pull not ascii")
        m = _re.fullmatch(r"epoch=([0-9]+) since=([0-9]+)\n?", text)
        if not m: raise ValueError("cache pull header")
        epoch, since = int(m.group(1)), int(m.group(2))
        if self.epoch == 0: raise ValueError("cache empty")
        if epoch != self.epoch: raise ValueError("cache epoch drift")
        if since > self.head: raise ValueError("cache since beyond head")
        out = [self._head_line()]
        for k in sorted(self.rows, key=lambda k: (self.rows[k][0], k)):
            lsn, v = self.rows[k]
            if lsn > since: out.append(f"{lsn}\t{k}\t{v}\n")
        return "".join(out).encode()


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
