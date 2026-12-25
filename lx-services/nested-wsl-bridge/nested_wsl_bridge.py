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
            f"{k}\t{'' if v is None else v}\n" for k, v in rows)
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
    Empty value is a tombstone (delete): previously refused, so
    it cannot collide with real data. The tombstone is retained
    at its LSN so pull-since serves the delete to a puller that
    already holds the key; a later set at a higher LSN
    resurrects, epoch reset clears tombstones with the rows.
    Push ack is the served header alone. Pull against an empty
    cache, a foreign epoch, or since > head refuses (drift).
    Resync/discovery pull is epoch=0 since=0: serves the full
    retained state with a snapshot=1 header marker, so a puller
    that lost the epoch (guest restart / epoch bump) can learn
    the current epoch and rebuild truth from scratch instead of
    applying deltas onto stale state. epoch=0 with since != 0
    refuses; snapshot against an empty cache refuses.
    """
    established = False
    def __init__(self):
        self.epoch, self.head, self.rows = 0, 0, {}
    def _head_line(self, snapshot=False):
        mark = " snapshot=1" if snapshot else ""
        return (f"epoch={self.epoch} head={self.head} "
                f"established=false{mark}\n")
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
                    or len(parts[1]) > 4096 \
                    or not all(32 <= ord(c) < 127 for c in parts[1]):
                raise ValueError("cache push row")
            rows.append((parts[0], parts[1] or None))  # empty = tombstone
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
        snapshot = epoch == 0
        if snapshot and since != 0:
            raise ValueError("cache snapshot since nonzero")
        if not snapshot and epoch != self.epoch:
            raise ValueError("cache epoch drift")
        if since > self.head: raise ValueError("cache since beyond head")
        out = [self._head_line(snapshot)]
        for k in sorted(self.rows, key=lambda k: (self.rows[k][0], k)):
            lsn, v = self.rows[k]
            if lsn > since:
                out.append(f"{lsn}\t{k}\t{'' if v is None else v}\n")
        return "".join(out).encode()


class FedoraCachePuller:
    """Fedora-side puller consuming kind-12 cache-served rows into
    host/seat truth (membrane, established=false).

    Mirror of GuestInteropCache envelope, fail closed: epoch is
    adopted explicitly (adopt_epoch resets truth; a served epoch
    other than the adopted one refuses whole, stale or newer --
    resync is a decision, never silent), head regression refuses,
    every row LSN must sit in (applied, head], rows strictly
    sorted by (lsn, key) as the guest emits, no duplicate key in
    one served record, header-only served is valid only at
    head == applied (a head beyond the rows is a push ack or
    drift, not truth), established must read false. Apply is
    atomic: all validation first, truth untouched on refusal.
    applied advances to head only after rows land; LSN gaps are
    accepted (head jump labels them), replays refuse. A served
    row with empty value is a tombstone: the key is removed
    from truth (unknown key is a no-op, applied still advances
    -- the delete was ordered by its LSN, not by prior state).
    Stream-facing: pull_request() emits the kind-11 frame,
    feed_bytes() buffers split/coalesced kind-12 frames off a
    stream transport, pull_once(sock) is the exact-read form.
    Served seq must strictly increase (replay refuse).

    Full resync: a served epoch newer than adopted, a head
    regression at the adopted epoch (guest restarted under the
    same epoch numbering), or a head beyond the served rows
    (LSN gap the guest did not cover) marks truth stale and
    still refuses that frame whole. While stale, delta served
    frames and pull_request() refuse -- no delta lands on
    stale state. begin_resync() marks stale explicitly (e.g.
    transport dropped; the guest refuses a foreign-epoch pull
    with no reply, so the drop itself is the signal).
    resync_request() emits the epoch=0 since=0 discovery pull;
    only a snapshot=1 served frame is accepted while stale,
    validated whole (epoch not older than adopted, rows in
    [1, head], head covered by the last row, tombstones
    excluded) and swapped in atomically: keys absent from the
    snapshot are dropped, a refused snapshot leaves the stale
    truth untouched and stale still set. An unsolicited
    snapshot (not stale) refuses. adopt_epoch() remains the
    explicit operator resync and clears stale. Bootstrap with
    no epoch adopted is a resync: snapshot teaches the epoch."""
    established = False
    def __init__(self, session):
        self.session = session
        self.epoch, self.applied, self.truth = 0, 0, {}
        self.seq, self.last_served_seq, self.refused = 0, 0, 0
        self.stale = False
        self._buf = b""
    def adopt_epoch(self, epoch):
        if epoch == 0: raise ValueError("puller epoch zero")
        if epoch < self.epoch: raise ValueError("puller stale epoch")
        self.epoch, self.applied, self.truth = epoch, 0, {}
        self.stale = False
    def begin_resync(self):
        self.stale = True
    def pull_request(self) -> bytes:
        if self.epoch == 0: raise ValueError("puller no epoch adopted")
        if self.stale: raise ValueError("puller stale, resync required")
        self.seq += 1
        body = f"epoch={self.epoch} since={self.applied}\n"
        return encode(KIND_CACHE_PULL, self.session, self.seq,
                      body.encode())
    def resync_request(self) -> bytes:
        self.stale = True
        self.seq += 1
        return encode(KIND_CACHE_PULL, self.session, self.seq,
                      b"epoch=0 since=0\n")
    def apply_served(self, payload: bytes) -> int:
        try:
            return self._apply(payload)
        except ValueError:
            self.refused += 1
            raise
    def _apply(self, payload: bytes) -> int:
        try: text = payload.decode("ascii")
        except UnicodeDecodeError: raise ValueError("served not ascii")
        lines = text.split("\n")
        m = _re.fullmatch(
            r"epoch=([0-9]+) head=([0-9]+) established=false"
            r"( snapshot=1)?", lines[0])
        if not m: raise ValueError("served header")
        epoch, head = int(m.group(1)), int(m.group(2))
        snapshot = m.group(3) is not None
        rows = []
        for line in lines[1:]:
            if line == "": continue
            parts = line.split("\t")
            if len(parts) != 3 or not parts[0].isdigit() \
                    or not _CACHE_KEY.match(parts[1]) \
                    or len(parts[2]) > 4096 \
                    or not all(32 <= ord(c) < 127 for c in parts[2]):
                raise ValueError("served row")
            rows.append((int(parts[0]), parts[1], parts[2]))
        if len({k for _, k, _ in rows}) != len(rows):
            raise ValueError("served dup key")
        if rows != sorted(rows, key=lambda r: (r[0], r[1])):
            raise ValueError("served unsorted")
        if snapshot:
            if not self.stale:
                raise ValueError("served snapshot unsolicited")
            if epoch == 0 or epoch < self.epoch:
                raise ValueError("served snapshot stale epoch")
            for lsn, _, _ in rows:
                if lsn < 1 or lsn > head:
                    raise ValueError("served snapshot lsn range")
            if head == 0 and rows:
                raise ValueError("served snapshot rows at head zero")
            if head > 0 and (not rows or rows[-1][0] != head):
                raise ValueError("served snapshot head beyond rows")
            fresh = {k: (lsn, v) for lsn, k, v in rows if v}
            if len(fresh) > CACHE_MAX_KEYS:
                raise ValueError("puller truth full")
            # All validation done; swap atomically, dropping
            # every key the snapshot does not carry.
            self.epoch, self.applied, self.truth = epoch, head, fresh
            self.stale = False
            return len(rows)
        if self.stale:
            raise ValueError("served delta while stale")
        if self.epoch == 0: raise ValueError("puller no epoch adopted")
        if epoch > self.epoch:
            self.stale = True
            raise ValueError("served epoch drift")
        if epoch != self.epoch: raise ValueError("served epoch drift")
        if head < self.applied:
            self.stale = True
            raise ValueError("served head regression")
        for lsn, _, _ in rows:
            if lsn <= self.applied: raise ValueError("served stale lsn")
            if lsn > head: raise ValueError("served lsn beyond head")
        if head > self.applied and (not rows or rows[-1][0] != head):
            self.stale = True  # LSN gap the guest did not cover
            raise ValueError("served head beyond rows")
        if head == self.applied and rows:
            raise ValueError("served rows at applied head")
        resulting = (set(self.truth)
                     | {k for _, k, v in rows if v}) \
            - {k for _, k, v in rows if not v}
        if len(resulting) > CACHE_MAX_KEYS:
            raise ValueError("puller truth full")
        # All validation done; apply atomically.
        for lsn, k, v in rows:
            if v: self.truth[k] = (lsn, v)
            else: self.truth.pop(k, None)  # tombstone
        self.applied = head
        return len(rows)
    def feed_bytes(self, chunk: bytes):
        """Stream intake: buffer split frames, apply coalesced
        frames in order. Returns applied-row counts per frame."""
        self._buf += chunk
        out = []
        while len(self._buf) >= HDR.size:
            magic, ver, kind, session, seq, plen = HDR.unpack_from(self._buf)
            if magic != MAGIC or ver != VER or plen > MAX_PAYLOAD:
                self.refused += 1
                raise ValueError("served stream header drift")
            end = HDR.size + plen + 4
            if len(self._buf) < end: break
            raw, self._buf = self._buf[:end], self._buf[end:]
            try:
                kind, session, seq, payload = decode(raw)
                if kind != KIND_CACHE_SERVED:
                    raise ValueError("served stream bad kind")
                if session != self.session:
                    raise ValueError("served stream session drift")
                if seq <= self.last_served_seq:
                    raise ValueError("served stream seq replay")
            except ValueError:
                self.refused += 1
                raise
            out.append(self.apply_served(payload))
            self.last_served_seq = seq
        return out
    def pull_once(self, sock) -> int:
        return self._once(sock, self.pull_request())
    def resync_once(self, sock) -> int:
        return self._once(sock, self.resync_request())
    def _once(self, sock, frame) -> int:
        sock.sendall(frame)
        head = b""
        while len(head) < HDR.size:
            c = sock.recv(HDR.size - len(head))
            if not c: raise ConnectionError("closed")
            head += c
        plen = HDR.unpack(head)[5]
        if plen > MAX_PAYLOAD: raise ValueError("served payload too large")
        rest = b""
        while len(rest) < plen + 4:
            c = sock.recv(plen + 4 - len(rest))
            if not c: raise ConnectionError("closed")
            rest += c
        return self.feed_bytes(head + rest)[0]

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
