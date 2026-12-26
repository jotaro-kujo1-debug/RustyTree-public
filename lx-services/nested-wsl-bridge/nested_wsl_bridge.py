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
import copy, mmap, os, socket, struct, sys, time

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
# Seat envelope over vsock (2026-12-24): KIND_SEAT carries one
# svc86 env|guest|epoch|lsn|<record> verbatim, guest-originated;
# KIND_SEAT_ACK is the host-consumed acknowledgement.
KIND_SEAT_ACK = 13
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
    if kind not in (1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13): raise ValueError("bad kind")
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
    def __init__(self, session, ring: bytearray, cache=None, seat=None):
        self.session, self.ring, self.offset, self.refused = session, ring, 0, 0
        self.cache = cache
        self.seat = seat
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
            if kind == KIND_SEAT:
                if self.seat is None: raise ValueError("no seat")
                # Ring space first, then consume: a refused
                # seat record writes no ring bytes, gets no
                # ack, and consumes no LSN (fail closed).
                if self.offset + len(raw) > len(self.ring):
                    raise ValueError("ring full")
                ack = self.seat.apply_payload(payload)
                self.ring[self.offset:self.offset+len(raw)] = raw
                self.offset += len(raw)
                sock.sendall(encode(KIND_SEAT_ACK, session,
                                    seq, ack))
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

SEAT_MAX_WINS = 128      # svc86 SHELL_MAX_WINS
SEAT_MAX_ID = 64         # svc86 SHELL_MAX_ID
SEAT_MAX_GROUP = 32      # svc86 SHELL_MAX_GROUP
SEAT_MAX_TITLE = 128     # svc86 SHELL_MAX_TITLE
SEAT_MAX_RECORD = 4092   # svc86 SHELL_MAX - version word
SEAT_MAX_PINS = 64       # svc86 SEAT_SHELL_MAX_PINS
SEAT_MAX_TRAY = 64       # svc86 SHELL_MAX_TRAY
SEAT_MAX_TOASTS = 8      # svc86 SHELL_MAX_TOASTS
SEAT_MAX_JUMPS = 64      # svc86 SHELL_MAX_JUMPS
SEAT_MAX_PENDING = 16    # svc86 SHELL_MAX_PENDING
SEAT_MAX_APPS = 512      # svc88 catalog MAX_APPS
SEAT_MAX_ASSOCS = 512    # rt-publish MAX_ENTRIES
_ABSENT = object()       # tray suffix absent (keep/default)

def _seat_num(s):
    """svc86 envelope number: canonical decimal, nonzero."""
    if not s or len(s) > 19 or not s.isdigit() \
            or (len(s) > 1 and s[0] == "0"):
        return None
    v = int(s)
    return v if v else None

def _env_epoch(payload: bytes):
    """Epoch from an env|<origin>|<epoch>|<lsn>| payload,
    or None when the envelope shape does not parse (the
    consumer's own bad-envelope refusal then decides)."""
    try: parts = payload.decode("ascii").split("|", 4)
    except UnicodeDecodeError: return None
    if len(parts) != 5 or parts[0] != "env":
        return None
    return _seat_num(parts[2])

class GuestSeatOriginator:
    """Guest shell-agent shape (membrane, established=false).

    Originates svc86 seat records enveloped exactly as svc86:
    env|guest|epoch|lsn|<record>, lsn strictly increasing inside
    the epoch, framed as KIND_SEAT over the RTNW vsock grammar.
    send() waits for the KIND_SEAT_ACK and validates it whole
    (session, seq echo, epoch/lsn echo, established=false);
    a refused record gets no ack, so the transport close /
    timeout is the refusal signal, same as cache push.
    """
    established = False
    ORIGIN = "guest"
    def __init__(self, session, epoch):
        if not epoch: raise ValueError("seat epoch zero")
        self.session, self.epoch = session, epoch
        self.seq, self.lsn = 0, 0
    def frame(self, record: str) -> bytes:
        if not record or record == "snapshot" \
                or record == "env" or record.startswith("env|") \
                or len(record) > SEAT_MAX_RECORD \
                or not all(0x20 <= ord(c) <= 0x7e for c in record):
            raise ValueError("seat record shape")
        self.seq += 1
        self.lsn += 1
        body = (f"env|{self.ORIGIN}|{self.epoch}|"
                f"{self.lsn}|{record}")
        return encode(KIND_SEAT, self.session, self.seq,
                      body.encode())
    def send(self, sock, record: str) -> bytes:
        sock.sendall(self.frame(record))
        head = b""
        while len(head) < HDR.size:
            c = sock.recv(HDR.size - len(head))
            if not c: raise ConnectionError("closed")
            head += c
        plen = HDR.unpack(head)[5]
        if plen > MAX_PAYLOAD: raise ValueError("seat ack too large")
        rest = b""
        while len(rest) < plen + 4:
            c = sock.recv(plen + 4 - len(rest))
            if not c: raise ConnectionError("closed")
            rest += c
        kind, session, seq, payload = decode(head + rest)
        if kind != KIND_SEAT_ACK: raise ValueError("seat ack kind")
        if session != self.session: raise ValueError("seat ack session")
        if seq != self.seq: raise ValueError("seat ack seq")
        want = (f"epoch={self.epoch} lsn={self.lsn} "
                f"established=false\n").encode()
        if payload != want: raise ValueError("seat ack payload")
        return payload

class HostSeatConsumer:
    """Fedora-side seat truth consumer (membrane,
    established=false).

    Consumes KIND_SEAT payloads: one svc86 envelope
    env|guest|epoch|lsn|<record> per frame. Envelope rules
    mirror svc86 apply() exact: origin must be guest (host
    records never ride this direction), canonical nonzero
    epoch/lsn, stale epoch and duplicate-or-older lsn refuse
    whole with truth untouched, newer epoch is a guest
    restart and resets window truth, lsn commits only when
    the inner record is accepted (a refused inner record may
    retry the same lsn). Inner verbs are the window/focus/
    taskbar subset of svc86, validated with svc86 field
    rules and refusal names: win (6/8/10/12/13/14-field,
    optional trailing tooltip:), win-remove, minimize,
    restore, grab|id|0/1 (popup grab truth, vmci-seat arm
    exact: stale-window then bad-grab; guest_records paint
    and host dismiss gating consume the flipped truth),
    tray-add/tray-update/tray-remove (tray truth
    incl. tray:start/tray:identity/tray:profile markers, so
    the one-user SID/session/profile truth originates over
    vsock instead of being injected presenter-side; owner
    suffix/hidden/icon/px/tooltip grammar and refusal names
    mirror vmci-seat parse_tray_* exact, cap 64),
    toast-add/toast-remove (notification truth, grammar/
    refusal order mirror vmci-seat toast arm exact: slug
    id, linux:/hwnd: owner, title 1..128, cap 8, re-add
    updates in place keeping stack position, owner must
    be a current top window in seat truth or the record
    refuses bad-toast-owner whole, stale remove refuses,
    win-remove cascades owned toasts),
    jump-add/jump-remove (Jump List profile truth,
    grammar/refusal order mirror vmci-seat jump arm
    exact: catalog app id, markers never, section
    pinned/recent/task, order canonical 0..15, label
    1..128, target 1..256, cap 64, re-add updates in
    place keeping paint position, stale remove
    refuses; host jump| intent is not guest truth and
    refuses unknown-record here, target never crosses
    back from the host),
    pin-add/pin-update/pin-remove (pinned taskbar
    truth, catalog id, markers never, order canonical
    0..63 unique, cap 64 -- seat_core.c pin arm exact;
    host pin|/unpin| intents are not guest truth and
    refuse unknown-record here -- the guest agent
    applies the drained intent via apply_pin()/
    apply_unpin() into this same truth, append order
    max+1, and guest_records() paints pin-add back),
    app/app-remove (svc88 catalog truth originated
    guest-side: the guest Start Menu app id+name table
    the guest agent enumerates, previously no transport
    -- catalog records were presenter-side injection
    only and app| refused unknown-record here, so the
    host Start face never painted guest-originated
    catalog truth over vsock. Grammar/refusal order
    mirror app-catalog catalog.py parse_line/make exact
    (id slug capped at the seat id bound so a catalog
    app can always pin/jump, name/icon-ref/profile-ref/
    save-ref clean fields, icon sha '-' or 64 lower
    hex, cap 512); sides must be exactly guest and
    preferred guest -- the guest is authority for its
    own apps only, a host-side claim refuses bad-sides
    whole, host catalog merge unions sides presenter-
    side. Re-add updates in place keeping paint
    position (toast/jump precedent), app-remove
    mirrors pin-remove shape, stale remove refuses
    stale-app, and app-remove cascades assocs naming
    it (toast cascade precedent) so seat truth stays
    paintable. catalog_records() emits the app lines
    insertion-ordered for build_state catalog_records,
    so Olive Start paints vsock catalog truth),
    assoc/assoc-remove (rt-publish file-association
    truth originated guest-side: previously assoc
    records were presenter-side injection only, no
    seat transport, and assoc| refused unknown-record
    here, so host double-click resolved from a local
    list the guest never originated. Grammar mirrors
    publish_bridge parse_assoc_line exact (id svc88
    shape capped at seat id bound, ext/mime shapes,
    priority canonical seat form, enabled 0/1, cap
    512); an enabled assoc must name current guest
    catalog truth or stale-app refuses whole (paint
    refuses enabled assoc-unknown-app, never land
    unpaintable truth), a disabled assoc may name no
    catalog app (disabled-only refusal truth, publish
    precedent). Re-add updates in place keeping paint
    position, assoc-remove mirrors app-remove shape,
    stale remove refuses stale-assoc. assoc_records()
    emits the assoc lines insertion-ordered for
    build_state assoc_records, so double-click
    resolves vsock truth; nothing launches),
    and the svc89 launch-route
    record (`svc89 launch|<id>|<host|guest>|<mode>|
    <profile-ref>|<save-ref>|<session-id>|<reason>
    established=false`, launch_split intent grammar exact):
    the route the right-click side choice decided crosses
    the seat and both sides agree on it byte-exact, or it
    refuses whole -- host catalog truth (launch_apps, the
    svc88 merged app dicts) and the bound one-user session
    id (launch_session_id) must both be wired or the
    record refuses launch-unbound; unknown app, side the
    catalog does not offer, profile/save ref drift, and
    session mismatch (unbound included) all refuse, truth
    and lsn untouched. Accepted routes land in routes
    id -> route dict, latest decision per app wins (a new
    right-click choice re-routes), epoch restart clears;
    launch_routes() re-emits the agreed svc89 lines,
    and the svc90 profile-sync record (`svc90 sync|<id>|
    <profile-ref>|<save-ref>|<session-id>|<host-to-guest>|
    <guest-to-host>|<deletes> established=false`,
    profile_overlay parse_intent grammar exact): the
    UE-V capture/overlay-watcher swap-back counts the
    guest agent decided cross the seat instead of a
    capture-events file (previously svc90 refused
    unknown-record here, so guest capture truth never
    crossed vsock and host watch_loop only ever saw
    file-fed intents). Agreement is against the svc88
    catalog truth in this consumer (app must be current
    guest catalog truth, profile/save refs byte-exact)
    and the bound one-user session id; unbound consumer
    refuses sync-unbound, stale app / ref drift /
    session mismatch (unbound session id included)
    refuse whole, truth and lsn untouched. Accepted
    syncs land in syncs id -> counts dict, latest
    capture per app wins, epoch restart clears;
    sync_records() re-emits the agreed svc90 lines
    app-id sorted for the host watcher. Nothing copies
    here: agreement truth only, counts never applied
    host-side from the record alone), and
    guest|awake / guest|asleep (guest liveness truth:
    plasma-shell documents guest_awake as seat truth,
    but it only ever arrived presenter-side as the
    shell_bridge --awake flag / build_state argument
    and guest| refused unknown-record here, so the
    Olive Start/launch faces painted a host-injected
    awake claim the guest never originated. Grammar
    exact two fields, awake|asleep only, anything
    else refuses bad-guest-state whole -- presenter
    parse_state is lax (any guest|<x> reads asleep,
    duplicates overwrite), seat truth is not: never
    land a state paint would silently reinterpret.
    Default asleep (no record = no honest awake
    claim, fail closed), latest record wins, epoch
    restart clears back to asleep until the guest
    re-originates awake. guest_awake feeds
    build_state(guest_awake=...) so Start route /
    guest launch gating consume vsock truth). Any
    other verb refuses
    unknown-record whole -- never silently dropped, never
    half-applied. Truth:
    wins id -> dict(group,title,focused,surface,owner,kind,
    modal,geom,grab,minimized,maximized,flashing,
    fullscreen,tooltip),
    tray id -> dict(tip,owner,hidden,icon,px,tooltip)
    insertion-ordered, toasts id -> dict(owner,title)
    stack-ordered, jumps (app,section,order) ->
    dict(label,target) insertion-ordered,
    pins id -> order,
    apps id -> dict(name,icon_ref,icon_sha256,profile_ref,
    save_ref,start) insertion-ordered (sides/preferred
    are guest by construction, never stored claimed);
    focused_id() is the single focused window or None
    (zero or several focused records = no honest answer,
    never a guess);
    taskbar() groups top windows by group, guest-applied
    drag order (task_order, apply_task_order() -- the
    drained host task-order intent applied guest-side,
    never a wire verb this direction) ranking first,
    unnamed windows after in id order; win-remove prunes
    the closed id, epoch restart clears.
    guest_records() emits the truth as presenter guest
    records (plasma-shell build_state input): win lines in
    the 15-field presenter grammar (icon field '-' -- the
    vsock win grammar carries no icon ref, none invented)
    plus pin-add lines order-sorted plus route-badge
    lines app-id sorted (agreed svc89 route side/mode,
    so the Olive Start/pinned faces paint which side an
    app runs on; epoch restart clears routes, so the
    badge paint clears with it), so nested-WSL seat
    truth paints the Olive bar instead of dead-ending in
    this consumer. A window id without hwnd:/linux: side
    prefix refuses emission whole (presenter would refuse
    unknown-window-side; never paint a guessed side).
    Stream intake feed_bytes() buffers split frames, applies
    coalesced frames in order, frame seq strictly increasing.
    """
    established = False
    def __init__(self, session, launch_apps=None,
                 launch_session_id=None):
        self.session = session
        self.epoch, self.lsn, self.wins, self.pins = 0, 0, {}, {}
        self.tray = {}
        self.toasts = {}
        self.jumps = {}
        self.apps = {}
        self.assocs = {}
        self.routes = {}
        self.syncs = {}
        self.task_order = []
        self.guest_awake = False
        self.refused, self.last_seq = 0, 0
        self._buf = b""
        # Host catalog + bound session for svc89 route
        # agreement; either unwired = launch records refuse
        # launch-unbound (fail closed, never guessed).
        self.launch_apps = None
        if launch_apps is not None:
            apps = {}
            for a in launch_apps:
                sides = tuple(a.get("sides") or ())
                if not a.get("id") or a["id"] in apps \
                        or not sides \
                        or any(s not in ("host", "guest")
                               for s in sides) \
                        or not a.get("profile_ref") \
                        or not a.get("save_ref"):
                    raise ValueError("bad launch catalog")
                apps[a["id"]] = {
                    "sides": sides,
                    "profile_ref": a["profile_ref"],
                    "save_ref": a["save_ref"]}
            self.launch_apps = apps
        if launch_session_id is not None and (
                not isinstance(launch_session_id, str)
                or not launch_session_id
                or launch_session_id.strip() != launch_session_id
                or "|" in launch_session_id):
            raise ValueError("bad launch session id")
        self.launch_session_id = launch_session_id
    def focused_id(self):
        foc = [i for i, w in self.wins.items() if w["focused"]]
        return foc[0] if len(foc) == 1 else None
    def taskbar(self):
        # Guest-applied drag order ranks first (apply_
        # task_order truth); unnamed windows paint after
        # in id order until a drag names the full order
        # (plasma task-order precedent exact).
        rank = {x: n for n, x in enumerate(self.task_order)}
        groups = {}
        for wid in sorted(self.wins,
                          key=lambda x: (rank.get(
                              x, len(rank)), x)):
            w = self.wins[wid]
            if w["kind"] == "top":
                groups.setdefault(w["group"], []).append(wid)
        return groups
    def apply_task_order(self, joined):
        """Guest-agent apply of a drained task-order
        intent into guest taskbar order truth (membrane,
        established=false). The order crosses
        host->guest as intent, the guest applies it
        against its own top-window truth, and the
        apply loop re-originates it env|guest
        task-order (same grammar) so host consumer
        truth holds the applied order too.
        Grammar/refusals mirror the intent
        arm exact (bad-task-order / stale-window /
        not-task-window); refusal leaves order truth
        untouched whole. linux: ids keep host paint
        positions for relative order only."""
        ids = joined.split("|") if isinstance(joined, str) \
            else []
        if not ids or len(ids) > SEAT_MAX_WINS \
                or len(set(ids)) != len(ids) \
                or any(len(x) > SEAT_MAX_ID
                       or x != x.strip()
                       or not (x.startswith("linux:")
                               or x.startswith("hwnd:"))
                       for x in ids) \
                or not any(x.startswith("hwnd:")
                           for x in ids):
            raise ValueError("bad-task-order")
        for x in ids:
            if not x.startswith("hwnd:"):
                continue
            if x not in self.wins:
                raise ValueError(f"stale-window {x}")
            if self.wins[x]["kind"] != "top":
                raise ValueError(f"not-task-window {x}")
        self.task_order = list(ids)
        return list(ids)
    def _pin_intent_id(self, pid):
        # Intent-arm app_id_ok exact (empty-id /
        # field-too-long / marker-app / bad-app-id);
        # non-string is no id at all, empty-id whole.
        if not isinstance(pid, str) or not pid:
            raise ValueError("empty-id")
        if len(pid) > SEAT_MAX_ID:
            raise ValueError("field-too-long")
        if pid in ("tray:start", "tray:identity",
                   "tray:profile"):
            raise ValueError(f"marker-app {pid}")
        if not (pid[0].islower() or pid[0].isdigit()) \
                or not all(c.islower() or c.isdigit()
                           or c in "._-" for c in pid[1:]):
            raise ValueError(f"bad-app-id {pid}")
    def apply_pin(self, pid):
        """Guest-agent apply of a drained pin intent
        into guest pinned truth (membrane,
        established=false). Not a wire verb: env|guest
        pin still refuses unknown-record here -- the
        intent crosses host->guest, the guest applies
        it against its own pin truth, and
        guest_records() paints pin-add back (previously
        drain() handed pin/unpin to a guest agent that
        did not exist in the model, so host pin intent
        never landed in the truth both faces paint).
        Refusals mirror the intent arm exact
        (already-pinned); append order is max+1 so the
        new pin paints after every current pin, never
        inserted before one and never renumbering
        existing truth -- a full order space (64 pins,
        or max order already 63) refuses too-many-pins
        whole, truth untouched. Returns the order."""
        self._pin_intent_id(pid)
        if pid in self.pins:
            raise ValueError(f"already-pinned {pid}")
        order = max(self.pins.values(), default=-1) + 1
        if len(self.pins) >= SEAT_MAX_PINS \
                or order >= SEAT_MAX_PINS:
            raise ValueError("too-many-pins")
        self.pins[pid] = order
        return order
    def apply_unpin(self, pid):
        """Guest-agent apply of a drained unpin intent
        (membrane, established=false): not-pinned
        refuses whole, else the pin leaves truth and
        guest_records() stops painting it; surviving
        orders keep their values exact (pin-remove arm
        precedent -- sparse orders are honest truth,
        never renumbered here). Returns the order the
        pin held."""
        self._pin_intent_id(pid)
        if pid not in self.pins:
            raise ValueError(f"not-pinned {pid}")
        return self.pins.pop(pid)
    def apply_dismiss(self, wid):
        """Guest-agent apply of a drained dismiss intent
        into guest popup grab truth (membrane,
        established=false). Not a wire verb: env|guest
        dismiss still refuses unknown-record here --
        the intent crosses host->guest, the guest
        releases the popup grab against its own window
        truth, and guest_records() paints grab=0 back
        (previously drain() handed dismiss to a guest
        agent that did not exist in the model, so a
        host dismiss click never landed in the truth
        both faces paint and host dismiss gating kept
        seeing grabbed). Refusals mirror the intent
        arm exact (empty-id / field-too-long /
        stale-window / bad-dismiss / not-grabbed),
        refusal leaves truth untouched whole. The
        popup window itself stays in truth -- closing
        it is a guest win-remove record, never
        invented here. Returns the window id."""
        if not isinstance(wid, str) or not wid:
            raise ValueError("empty-id")
        if len(wid) > SEAT_MAX_ID:
            raise ValueError("field-too-long")
        if wid not in self.wins:
            raise ValueError(f"stale-window {wid}")
        w = self.wins[wid]
        if w["kind"] != "popup":
            raise ValueError("bad-dismiss")
        if not w["grab"]:
            raise ValueError("not-grabbed")
        w = dict(w)
        w["grab"] = False
        self.wins[wid] = w
        return wid
    def apply_toast_remove(self, tid):
        """Guest-agent apply of a drained toast-remove
        intent into guest toast truth (membrane,
        established=false). The toast-remove record
        itself is the existing guest->host truth verb
        (env|guest toast-remove already lands in
        _toast); this is the guest side of the host
        dismiss/click-remove intent crossing env|host
        (previously sink emitted the toast-remove seat
        line, persist_toast_remove edited the host
        state file only, dispatch dropped the line
        whole and the intent consumer refused it
        unknown-record, so the guest toast truth both
        faces paint never lost the toast and the next
        presenter publish resurrected it). Refusals
        mirror the _toast remove arm exact (bad-toast
        slug shape / stale-toast), refusal leaves
        truth untouched whole. Returns the toast id."""
        slug = tid[6:] if isinstance(tid, str) \
            and tid.startswith("toast:") else ""
        if not isinstance(tid, str) \
                or len(tid) > SEAT_MAX_ID or not slug \
                or not (slug[0].islower()
                        or slug[0].isdigit()) \
                or not all(c.islower() or c.isdigit()
                           or c in "._-" for c in slug):
            raise ValueError(f"bad-toast {tid}")
        if tid not in self.toasts:
            raise ValueError(f"stale-toast {tid}")
        del self.toasts[tid]
        return tid
    def apply_minimize(self, wid):
        """Guest-agent apply of a drained minimize
        intent into guest minimized truth (membrane,
        established=false). Both host sources queue
        kind minimize exact (focused-top click toggle
        and task-minimize menu verb); previously
        drain() handed it to a guest agent that did
        not exist in the model, so host minimize
        never landed in the truth both faces paint
        and the Olive task button kept painting
        raised. Refusals mirror the task arm exact
        (empty-id / field-too-long / stale-window /
        not-task-window / already-minimized),
        refusal leaves truth untouched whole. Focus
        truth is not invented here -- guest minimize
        wire verb precedent sets minimized only, a
        later guest win record carries focus.
        Returns the window id."""
        if not isinstance(wid, str) or not wid:
            raise ValueError("empty-id")
        if len(wid) > SEAT_MAX_ID:
            raise ValueError("field-too-long")
        if wid not in self.wins:
            raise ValueError(f"stale-window {wid}")
        w = self.wins[wid]
        if w["kind"] != "top":
            raise ValueError(f"not-task-window {wid}")
        if w["minimized"]:
            raise ValueError(f"already-minimized {wid}")
        w = dict(w)
        w["minimized"] = True
        w["fullscreen"] = False
        self.wins[wid] = w
        return wid
    def apply_maximize(self, wid):
        """Guest-agent apply of a drained maximize
        intent into guest maximized truth (membrane,
        established=false). Host task-maximize menu
        verb queues kind maximize exact; previously
        drain() handed it to a guest agent that did
        not exist in the model, so host maximize
        never landed in the truth both faces paint
        and the Olive task button kept painting
        unmaximized (minimize hop precedent exact).
        Refusals mirror the task arm exact
        (empty-id / field-too-long / stale-window /
        not-task-window / already-minimized /
        already-maximized, minimized checked before
        maximized), refusal leaves truth untouched
        whole. Geometry/focus truth is not invented
        here -- a later guest win record carries
        geom/focus. Returns the window id."""
        if not isinstance(wid, str) or not wid:
            raise ValueError("empty-id")
        if len(wid) > SEAT_MAX_ID:
            raise ValueError("field-too-long")
        if wid not in self.wins:
            raise ValueError(f"stale-window {wid}")
        w = self.wins[wid]
        if w["kind"] != "top":
            raise ValueError(f"not-task-window {wid}")
        if w["minimized"]:
            raise ValueError(f"already-minimized {wid}")
        if w["maximized"]:
            raise ValueError(f"already-maximized {wid}")
        w = dict(w)
        w["maximized"] = True
        self.wins[wid] = w
        return wid
    def apply_restore(self, wid):
        """Guest-agent apply of a drained restore
        intent into guest minimized truth (membrane,
        established=false). Click chain queues kind
        restore for every minimized window in the
        owner chain (owned/popup included, task arm
        top-only does not apply here); previously
        drain() handed it to a guest agent that did
        not exist in the model, so a host task-button
        click on a minimized window never landed in
        the truth both faces paint and the Olive
        button kept painting minimized (minimize/
        maximize hop precedent exact). Refusals:
        empty-id / field-too-long / stale-window /
        not-restorable (task arm name; not minimized
        = nothing to restore), refusal leaves truth
        untouched whole. Clears minimized only --
        guest restore wire verb precedent exact,
        maximized truth untouched (SW_RESTORE from
        iconic returns to the prior state). Focus
        truth is not invented here -- the drained
        focus intent / later guest win record carries
        it. Returns the window id."""
        if not isinstance(wid, str) or not wid:
            raise ValueError("empty-id")
        if len(wid) > SEAT_MAX_ID:
            raise ValueError("field-too-long")
        if wid not in self.wins:
            raise ValueError(f"stale-window {wid}")
        w = self.wins[wid]
        if not w["minimized"]:
            raise ValueError(f"not-restorable {wid}")
        w = dict(w)
        w["minimized"] = False
        self.wins[wid] = w
        return wid
    def apply_task_restore(self, wid):
        """Guest-agent apply of a drained task-restore
        intent into guest minimized/maximized truth
        (membrane, established=false). Host task menu
        Restore queues kind task-restore exact
        (guest kind 13 SW_RESTORE, verified
        not-IsIconic and not-IsZoomed in the guest
        agent); previously drain() handed it to a
        guest agent that did not exist in the model,
        so menu Restore never landed in the truth
        both faces paint. Refusals mirror the task
        arm exact (empty-id / field-too-long /
        stale-window / not-task-window /
        not-restorable), refusal leaves truth
        untouched whole. Clears minimized and
        maximized both -- SW_RESTORE exact, unlike
        click-chain apply_restore. Geometry/focus
        truth is not invented here -- a later guest
        win record carries geom/focus. Returns the
        window id."""
        if not isinstance(wid, str) or not wid:
            raise ValueError("empty-id")
        if len(wid) > SEAT_MAX_ID:
            raise ValueError("field-too-long")
        if wid not in self.wins:
            raise ValueError(f"stale-window {wid}")
        w = self.wins[wid]
        if w["kind"] != "top":
            raise ValueError(f"not-task-window {wid}")
        if not w["minimized"] and not w["maximized"]:
            raise ValueError(f"not-restorable {wid}")
        w = dict(w)
        w["minimized"] = False
        w["maximized"] = False
        self.wins[wid] = w
        return wid
    def apply_focus(self, wid):
        """Guest-agent apply of a drained focus intent
        into guest focused truth (membrane,
        established=false). Click chain queues kind
        focus (modal target included, owned/popup
        allowed); previously drain() handed it to a
        guest agent that did not exist in the model,
        so a host task-button click never landed in
        the focused truth both faces paint and the
        Olive button kept painting the old window
        pressed (restore hop precedent exact). Real
        guest agent kind 1 exact: restore if iconic,
        then foreground verified -- so minimized
        clears (maximized untouched, SW_RESTORE from
        iconic), target becomes the sole focused
        window, every other focused flag clears
        (one foreground truth; several focused
        records = no honest focused_id()). Refusals:
        empty-id / field-too-long / stale-window /
        already-focused (sole focused and not
        minimized = nothing to apply), refusal
        leaves truth untouched whole. Returns the
        window id."""
        if not isinstance(wid, str) or not wid:
            raise ValueError("empty-id")
        if len(wid) > SEAT_MAX_ID:
            raise ValueError("field-too-long")
        if wid not in self.wins:
            raise ValueError(f"stale-window {wid}")
        w = self.wins[wid]
        if w["focused"] and not w["minimized"] \
                and self.focused_id() == wid:
            raise ValueError(f"already-focused {wid}")
        wins = {}
        for i, x in self.wins.items():
            x = dict(x)
            x["focused"] = i == wid
            if i == wid:
                x["minimized"] = False
            wins[i] = x
        self.wins = wins
        return wid
    def apply_jump(self, key):
        """Guest-agent apply of a drained jump intent
        against guest Jump List truth (membrane,
        established=false). Host click crosses as
        jump|app|section|order, drain hands the guest
        agent kind jump id app:section:order only --
        previously no apply path existed in the model,
        so the drained key dead-ended and the target
        resolution the real guest does (kind 16:
        look the key up in last accepted jump truth,
        execute that originated target, never a
        host-named path) never happened here. Not a
        wire verb: env|guest jump still refuses
        unknown-record, target never crosses back from
        the host. Grammar/refusals mirror the intent
        arm exact (bad-jump / stale-jump, catalog app
        grammar, markers never, section pinned/
        recent/task, order canonical 0..15), refusal
        leaves truth untouched whole. Returns a copy
        of the originated entry dict(label,target)
        for the guest to execute; truth itself is
        not consumed -- a Jump List entry stays
        clickable until jump-remove/epoch clears it."""
        parts = key.split(":") if isinstance(key, str) \
            else []
        if len(parts) != 3:
            raise ValueError(f"bad-jump {key}")
        app, section, order = parts
        order_v = int(order) if order.isdigit() \
            and not (len(order) > 1 and order[0] == "0") \
            and int(order) < 16 else None
        app_bad = len(app) > SEAT_MAX_ID \
            or app in ("tray:start", "tray:identity",
                       "tray:profile") \
            or not app \
            or not (app[0].islower() or app[0].isdigit()) \
            or not all(c.islower() or c.isdigit()
                       or c in "._-" for c in app[1:])
        if app_bad or section not in ("pinned", "recent",
                                      "custom", "task") \
                or order_v is None:
            raise ValueError(
                f"bad-jump {app} {section} {order}")
        entry = self.jumps.get((app, section, order_v))
        if entry is None:
            raise ValueError(
                f"stale-jump {app} {section} {order_v}")
        return dict(entry)
    def apply_launch(self, app_id):
        """Guest-agent apply of a drained launch intent
        against guest svc88 catalog truth (membrane,
        established=false). Host click crosses as
        launch|id|guest, drain hands the guest agent
        kind launch id only -- previously no apply
        path existed in the model, so the drained id
        dead-ended and the resolution the real guest
        does (kind 11 shell_agent_apply_launch: exact
        id grammar, markers never, registry hit or
        refuse whole, never invent a path) never
        happened here; the intent arm itself does no
        catalog check (vmci-seat exact) and its
        comment promised this fail-closed apply. Not
        a wire verb: env|guest launch still refuses
        unknown-record, no host-named path crosses.
        Refusals mirror the intent arm exact
        (empty-id / field-too-long / marker-app /
        bad-app-id) plus stale-app for an id no
        longer (or never) in catalog truth, refusal
        leaves truth untouched whole. Returns a copy
        of the originated catalog entry with its id
        for the guest to execute; truth itself is
        not consumed -- an app stays launchable until
        app-remove/epoch clears it. Drain still keeps
        launch unconditionally (vmci-seat exact) so a
        stale launch refuses here honestly instead
        of silently vanishing at drain."""
        self._pin_intent_id(app_id)
        entry = self.apps.get(app_id)
        if entry is None:
            raise ValueError(f"stale-app {app_id}")
        return {"id": app_id, **entry}
    def apply_tray(self, kind, tid):
        """Guest-agent apply of a drained tray intent
        against guest tray truth (membrane,
        established=false). Host click crosses as
        tray-click/tray-context/tray-dblclick/
        tray-middleclick|id, drain hands the guest
        agent kind tray/tray-context/tray-dblclick/
        tray-middleclick + id only -- previously no
        apply path existed in the model, so the
        drained click dead-ended and the resolution
        the real guest does (kind 7/8/9/10
        shell_agent_apply_intent_ex: tray:<icon> id
        exact, markers never, originated owner
        hwnd/uid/callback/version or refuse whole,
        no fake callback) never happened here. Not a
        wire verb: env|guest tray-click still
        refuses unknown-record, owner fields never
        cross back from the host. Refusals:
        bad-tray-kind / empty-id / field-too-long /
        marker-tray / bad-tray-id / stale-tray /
        no-tray-owner (icon originated without owner
        truth = nothing honest to post to), refusal
        leaves truth untouched whole. Returns a copy
        dict(id,kind,owner) of the originated owner
        tuple (hwnd,uid,cb,ver) for the guest to
        post the callback to; truth itself is not
        consumed -- an icon stays clickable until
        tray-remove/epoch clears it. Drain already
        drops a pending tray intent whole once its
        id left tray truth (generic purge)."""
        if kind not in ("tray", "tray-context",
                        "tray-dblclick",
                        "tray-middleclick"):
            raise ValueError(f"bad-tray-kind {kind}")
        if not isinstance(tid, str) or not tid:
            raise ValueError("empty-id")
        if len(tid) > SEAT_MAX_ID:
            raise ValueError("field-too-long")
        if tid in ("tray:start", "tray:identity",
                   "tray:profile"):
            raise ValueError(f"marker-tray {tid}")
        if not tid.startswith("tray:") or not tid[5:] \
                or not all(c.isalnum() and c.isascii()
                           or c in "._-"
                           for c in tid[5:]):
            raise ValueError(f"bad-tray-id {tid}")
        entry = self.tray.get(tid)
        if entry is None:
            raise ValueError(f"stale-tray {tid}")
        if entry["owner"] is None:
            raise ValueError(f"no-tray-owner {tid}")
        return {"id": tid, "kind": kind,
                "owner": entry["owner"]}
    def apply_start(self, tid):
        """Guest-agent apply of a drained start intent
        against guest Start marker truth (membrane,
        established=false). Host Start click crosses
        as tray-click|tray:start, drain hands the
        guest agent kind start id tray:start only --
        previously no apply path existed in the
        model, so the drained Start click dead-ended
        and the resolution the real guest does
        (kind 2 shell_agent_apply_intent: id exactly
        tray:start or refuse whole, Shell_TrayWnd
        Start present or nothing to press) never
        happened here. Not a wire verb: env|guest
        tray-click still refuses unknown-record.
        Refusals: empty-id / field-too-long /
        bad-start (any id but tray:start) /
        stale-tray (marker absent = guest Start not
        present, never invented), refusal leaves
        truth untouched whole. Returns the id;
        truth itself is not consumed -- Start stays
        pressable until tray-remove/epoch clears
        the marker. Drain already drops a pending
        start whole once the marker left tray truth
        (generic purge)."""
        if not isinstance(tid, str) or not tid:
            raise ValueError("empty-id")
        if len(tid) > SEAT_MAX_ID:
            raise ValueError("field-too-long")
        if tid != "tray:start":
            raise ValueError(f"bad-start {tid}")
        if tid not in self.tray:
            raise ValueError(f"stale-tray {tid}")
        return tid
    def apply_close(self, wid):
        """Guest-agent apply of a drained close intent
        against guest window truth (membrane,
        established=false). Host task-button Close
        crosses as task-close|id, drain hands the
        guest agent kind close id only -- previously
        no apply path existed in the model, so the
        drained close dead-ended and the resolution
        the real guest does (post WM_CLOSE to the
        originated window, never a host-named
        target) never happened here (tray/start hop
        precedent exact). Not a wire verb: env|guest
        task-close still refuses unknown-record.
        Refusals mirror the task arm exact
        (empty-id / field-too-long / stale-window --
        tray markers are not windows and refuse
        stale-window here as at queue time /
        not-task-window / modal-open modal=<id>,
        modal-cycle), rechecked against current
        truth since a modal child or kind change
        can land between queue and drain; refusal
        leaves truth untouched whole. Returns a
        copy of the originated window entry with
        its id for the guest to post WM_CLOSE to;
        truth itself is not consumed or removed --
        WM_CLOSE is post-only, the app may refuse
        or prompt, and only a later guest
        win-remove record closes it (removing
        truth here would fake the close). Drain
        already drops a pending close whole once
        its id left window (and tray) truth
        (generic purge)."""
        if not isinstance(wid, str) or not wid:
            raise ValueError("empty-id")
        if len(wid) > SEAT_MAX_ID:
            raise ValueError("field-too-long")
        if wid not in self.wins:
            raise ValueError(f"stale-window {wid}")
        w = self.wins[wid]
        if w["kind"] != "top":
            raise ValueError(f"not-task-window {wid}")
        cur, seen = wid, [wid]
        while True:
            child = next((cid for cid, x in
                          self.wins.items()
                          if x["modal"]
                          and x["owner"] == cur), None)
            if child is None:
                break
            if child in seen:
                raise ValueError("modal-cycle")
            seen.append(child)
            cur = child
        if cur != wid:
            raise ValueError(f"modal-open modal={cur}")
        return {"id": wid, **w}
    def apply_payload(self, payload: bytes) -> bytes:
        try:
            return self._apply(payload)
        except ValueError:
            self.refused += 1
            raise
    def _apply(self, payload: bytes) -> bytes:
        try: text = payload.decode("ascii")
        except UnicodeDecodeError:
            raise ValueError("seat payload not ascii")
        if not text or len(text) > SEAT_MAX_RECORD + 64 \
                or not all(0x20 <= ord(c) <= 0x7e for c in text):
            raise ValueError("bad-envelope")
        parts = text.split("|", 4)
        if len(parts) != 5 or parts[0] != "env" \
                or parts[1] != "guest":
            raise ValueError("bad-envelope")
        epoch, lsn = _seat_num(parts[2]), _seat_num(parts[3])
        inner = parts[4]
        if epoch is None or lsn is None or not inner \
                or inner == "snapshot" or inner == "env" \
                or inner.startswith("env|"):
            raise ValueError("bad-envelope")
        if epoch < self.epoch:
            raise ValueError(
                f"stale-epoch guest epoch={epoch} "
                f"current={self.epoch}")
        if epoch == self.epoch and lsn <= self.lsn:
            raise ValueError(
                f"duplicate-lsn guest epoch={epoch} lsn={lsn}")
        # Validate + apply inner against a copy; commit
        # truth and lsn only on acceptance (atomic).
        wins = {} if epoch > self.epoch else dict(self.wins)
        pins = {} if epoch > self.epoch else dict(self.pins)
        tray = {} if epoch > self.epoch else {
            k: dict(v) for k, v in self.tray.items()}
        toasts = {} if epoch > self.epoch else {
            k: dict(v) for k, v in self.toasts.items()}
        jumps = {} if epoch > self.epoch else {
            k: dict(v) for k, v in self.jumps.items()}
        apps = {} if epoch > self.epoch else {
            k: dict(v) for k, v in self.apps.items()}
        assocs = {} if epoch > self.epoch else {
            k: dict(v) for k, v in self.assocs.items()}
        routes = {} if epoch > self.epoch else dict(self.routes)
        syncs = {} if epoch > self.epoch else {
            k: dict(v) for k, v in self.syncs.items()}
        awake = False if epoch > self.epoch \
            else self.guest_awake
        task_order = [] if epoch > self.epoch \
            else list(self.task_order)
        landed = self._inner(wins, pins, tray, toasts,
                             jumps, apps, routes, syncs,
                             assocs, inner, task_order)
        if landed is not None:
            awake = landed
        self.wins, self.pins = wins, pins
        self.tray, self.toasts = tray, toasts
        self.jumps = jumps
        self.apps = apps
        self.assocs = assocs
        self.routes = routes
        self.syncs = syncs
        self.task_order = task_order
        self.guest_awake = awake
        self.epoch, self.lsn = epoch, lsn
        return (f"epoch={epoch} lsn={lsn} "
                f"established=false\n").encode()
    def _inner(self, wins, pins, tray, toasts, jumps,
               apps, routes, syncs, assocs, rec,
               task_order):
        f = rec.split("|")
        def id_ok(i):
            if not i: raise ValueError("empty-id")
            if len(i) > SEAT_MAX_ID:
                raise ValueError("field-too-long")
        if f[0] == "win":
            self._win(wins, f, id_ok)
        elif f[0] == "win-remove" and len(f) == 2:
            id_ok(f[1])
            if f[1] not in wins:
                raise ValueError(f"stale-window {f[1]}")
            del wins[f[1]]
            # Toast owner gone = toast gone (vmci-seat
            # cascade exact).
            for tid in [t for t, v in toasts.items()
                        if v["owner"] == f[1]]:
                del toasts[tid]
            # Closed window leaves applied order truth;
            # survivors keep relative order exact.
            if f[1] in task_order:
                task_order.remove(f[1])
        elif f[0] in ("minimize", "restore") and len(f) == 2:
            id_ok(f[1])
            if f[1] not in wins:
                raise ValueError(f"stale-window {f[1]}")
            w = dict(wins[f[1]])
            w["minimized"] = f[0] == "minimize"
            if w["minimized"]:
                w["fullscreen"] = False
            wins[f[1]] = w
        elif f[0] == "focus" and len(f) == 2:
            # Guest-originated focus flip (2026-12-25
            # weave): previously focused truth crossed
            # only on the win record that created the
            # window (re-add refuses duplicate-window),
            # so a host click the guest applied via
            # apply_focus() never re-originated and the
            # host face kept painting the old window
            # pressed. Mirror apply_focus exact:
            # stale-window / already-focused (sole
            # focused, not minimized), target sole
            # focused, minimized clears (restore if
            # iconic), every other focused flag clears.
            id_ok(f[1])
            if f[1] not in wins:
                raise ValueError(f"stale-window {f[1]}")
            foc = [i for i, w in wins.items()
                   if w["focused"]]
            if foc == [f[1]] \
                    and not wins[f[1]]["minimized"]:
                raise ValueError(
                    f"already-focused {f[1]}")
            for i in list(wins):
                w = dict(wins[i])
                w["focused"] = i == f[1]
                if i == f[1]:
                    w["minimized"] = False
                wins[i] = w
        elif f[0] in ("maximize", "unmaximize") \
                and len(f) == 2:
            # Guest-originated maximized flip, minimize/
            # restore pair precedent exact (previously
            # max: truth crossed only on win-add, so a
            # guest-applied task-maximize/task-restore
            # never painted host-side). Refusals mirror
            # apply_maximize / apply_task_restore exact.
            id_ok(f[1])
            if f[1] not in wins:
                raise ValueError(f"stale-window {f[1]}")
            w = wins[f[1]]
            if w["kind"] != "top":
                raise ValueError(
                    f"not-task-window {f[1]}")
            if f[0] == "maximize":
                if w["minimized"]:
                    raise ValueError(
                        f"already-minimized {f[1]}")
                if w["maximized"]:
                    raise ValueError(
                        f"already-maximized {f[1]}")
            elif not w["maximized"]:
                raise ValueError(
                    f"not-restorable {f[1]}")
            w = dict(w)
            w["maximized"] = f[0] == "maximize"
            wins[f[1]] = w
        elif f[0] in ("fullscreen", "unfullscreen") \
                and len(f) == 2:
            # Guest-originated fullscreen flip
            # (2026-12-25 weave), maximize pair
            # precedent exact: fs truth crossed only
            # on win-add, so a guest window going
            # fullscreen itself never painted host-side
            # and the presenter never followed. Refusals
            # mirror seat exact.
            id_ok(f[1])
            if f[1] not in wins:
                raise ValueError(f"stale-window {f[1]}")
            w = wins[f[1]]
            if w["kind"] != "top":
                raise ValueError(
                    f"not-task-window {f[1]}")
            if f[0] == "fullscreen":
                if w["minimized"]:
                    raise ValueError(
                        f"already-minimized {f[1]}")
                if w["fullscreen"]:
                    raise ValueError(
                        f"already-fullscreen {f[1]}")
            elif not w["fullscreen"]:
                raise ValueError(
                    f"not-fullscreen {f[1]}")
            w = dict(w)
            w["fullscreen"] = f[0] == "fullscreen"
            wins[f[1]] = w
        elif f[0] == "task-order" and len(f) > 1:
            # Guest-originated applied drag order
            # (previously the order crossed host->guest
            # as intent and guest_records() painted it
            # presenter-side only -- env|guest task-order
            # refused unknown-record, so the host
            # consumer truth never held the order the
            # guest applied). Grammar/refusals mirror
            # apply_task_order exact; linux: positions
            # keep host paint order, never validated.
            ids = f[1:]
            if len(ids) > SEAT_MAX_WINS \
                    or len(set(ids)) != len(ids) \
                    or any(len(x) > SEAT_MAX_ID
                           or x != x.strip()
                           or not (x.startswith("linux:")
                                   or x.startswith(
                                       "hwnd:"))
                           for x in ids) \
                    or not any(x.startswith("hwnd:")
                               for x in ids):
                raise ValueError("bad-task-order")
            for x in ids:
                if not x.startswith("hwnd:"):
                    continue
                if x not in wins:
                    raise ValueError(
                        f"stale-window {x}")
                if wins[x]["kind"] != "top":
                    raise ValueError(
                        f"not-task-window {x}")
            task_order[:] = ids
        elif f[0] == "grab" and len(f) == 3:
            # vmci-seat grab arm exact, refusal order
            # included: stale-window before bad-grab state,
            # popup only. Grab truth flips here guest-
            # originated; host dismiss intent gating and
            # presenter paint consume it, never invent it.
            id_ok(f[1])
            if f[1] not in wins:
                raise ValueError(f"stale-window {f[1]}")
            if f[2] not in ("0", "1") \
                    or wins[f[1]]["kind"] != "popup":
                raise ValueError("bad-grab")
            w = dict(wins[f[1]])
            w["grab"] = f[2] == "1"
            wins[f[1]] = w
        elif f[0] in ("tray-add", "tray-update") \
                and 3 <= len(f) <= 10:
            self._tray(tray, f, id_ok)
        elif f[0] == "tray-remove" and len(f) == 2:
            id_ok(f[1])
            if f[1] not in tray:
                raise ValueError(f"stale-tray {f[1]}")
            del tray[f[1]]
        elif f[0] in ("toast-add", "toast-remove"):
            self._toast(wins, toasts, f)
        elif f[0] in ("jump-add", "jump-remove"):
            self._jump(jumps, f)
        elif f[0] in ("pin-add", "pin-update") and len(f) == 3 \
                or f[0] == "pin-remove" and len(f) == 2:
            self._pin(pins, f, id_ok)
        elif f[0] in ("app", "app-remove"):
            self._app(apps, assocs, f)
        elif f[0] in ("assoc", "assoc-remove"):
            self._assoc(apps, assocs, f)
        elif f[0] == "svc89 launch":
            self._launch_route(routes, rec)
        elif f[0] == "svc90 sync":
            self._profile_sync(apps, syncs, rec)
        elif f[0] == "guest":
            # Liveness arm: exact shape or refuse whole,
            # lsn unconsumed (grab precedent). Returns
            # the new awake truth for _apply to commit
            # atomically with the rest; every other verb
            # returns None and awake truth is untouched.
            if len(f) != 2 or f[1] not in ("awake",
                                           "asleep"):
                raise ValueError("bad-guest-state")
            return f[1] == "awake"
        else:
            raise ValueError("unknown-record")
    def _app(self, apps, assocs, f):
        # svc88 catalog arm: catalog.py parse_line/make
        # field rules and refusal order exact (shape,
        # id, icon sha, sides, preferred, clean fields),
        # seat refusal names. Guest authority only:
        # sides exactly guest, preferred guest.
        def app_id_ok(i):
            if len(i) > SEAT_MAX_ID or not i \
                    or not (i[0].islower() or i[0].isdigit()) \
                    or not all(c.islower() or c.isdigit()
                               or c in "._-" for c in i):
                raise ValueError(f"bad-id {i}")
        if f[0] == "app-remove":
            if len(f) != 2:
                raise ValueError("unknown-record")
            app_id_ok(f[1])
            if f[1] not in apps:
                raise ValueError(f"stale-app {f[1]}")
            del apps[f[1]]
            # Assoc owner gone = assoc gone (toast
            # cascade precedent): enabled assoc naming
            # no painted app refuses paint whole, so
            # seat truth never carries it. Guest
            # re-originates disabled truth if still true.
            for key in [k for k in assocs if k[0] == f[1]]:
                del assocs[key]
            return
        if len(f) != 10 or f[9] not in ("0", "1"):
            raise ValueError("bad-app-record")
        (_, app_id, name, icon_ref, sha, sides,
         preferred, profile, save, start) = f
        app_id_ok(app_id)
        if sha != "-" and not (len(sha) == 64 and all(
                c in "0123456789abcdef" for c in sha)):
            raise ValueError("bad-icon-sha256")
        if sides != "guest":
            raise ValueError("bad-sides")
        if preferred != "guest":
            raise ValueError("preferred-not-in-sides")
        for value, what in ((name, "name"),
                            (icon_ref, "icon-ref"),
                            (profile, "profile-ref"),
                            (save, "save-ref")):
            if not value or len(value) > 256 \
                    or value != value.strip():
                raise ValueError(f"bad-{what}")
        if app_id not in apps and len(apps) >= SEAT_MAX_APPS:
            raise ValueError("too-many-apps")
        # Re-add updates in place, paint position kept
        # (toast/jump precedent): guest Start truth
        # changed, never a second catalog entry.
        apps[app_id] = {
            "name": name, "icon_ref": icon_ref,
            "icon_sha256": sha, "profile_ref": profile,
            "save_ref": save, "start": start == "1"}
    def catalog_records(self):
        """Catalog truth -> svc88 app lines for
        plasma-shell build_state(catalog_records=...),
        insertion-ordered, byte-exact re-emission of
        the accepted guest records (membrane,
        established=false). Host catalog lines merge
        presenter-side (catalog.merge unions sides)."""
        return [
            f"app|{app_id}|{a['name']}|{a['icon_ref']}|"
            f"{a['icon_sha256']}|guest|guest|"
            f"{a['profile_ref']}|{a['save_ref']}|"
            f"{1 if a['start'] else 0}"
            for app_id, a in self.apps.items()]
    def _assoc(self, apps, assocs, f):
        # rt-publish assoc arm: publish_bridge
        # parse_assoc_line field rules exact (shape,
        # ext, priority, enabled, mime, id), seat
        # refusal names. Priority canonical seat form
        # (no leading zeros, no -0, <=10 digits) so
        # re-emission is byte-exact, pin-order precedent.
        def assoc_id_ok(i):
            if len(i) > SEAT_MAX_ID or not i \
                    or not (i[0].islower() or i[0].isdigit()) \
                    or not all(c.islower() or c.isdigit()
                               or c in "._-" for c in i):
                raise ValueError(f"bad-id {i}")
        def ext_ok(e):
            return 1 <= len(e) <= 32 and \
                (e[0].islower() or e[0].isdigit()) and \
                all(c.islower() or c.isdigit()
                    or c in "._+-" for c in e)
        if f[0] == "assoc-remove":
            if len(f) != 3:
                raise ValueError("unknown-record")
            assoc_id_ok(f[1])
            if not ext_ok(f[2]):
                raise ValueError("bad-assoc-record")
            if (f[1], f[2]) not in assocs:
                raise ValueError(
                    f"stale-assoc {f[1]} {f[2]}")
            del assocs[(f[1], f[2])]
            return
        if len(f) != 6:
            raise ValueError("bad-assoc-record")
        _, app_id, ext, prio, enabled, mime = f
        digits = prio[1:] if prio.startswith("-") else prio
        mime_parts = mime.split("/")
        if not ext_ok(ext) \
                or not digits.isdigit() or len(digits) > 10 \
                or (len(digits) > 1 and digits[0] == "0") \
                or prio == "-0" \
                or enabled not in ("0", "1") \
                or len(mime_parts) != 2 \
                or not all(1 <= len(part) and
                           (part[0].islower()
                            or part[0].isdigit()) and
                           all(c.islower() or c.isdigit()
                               or c in ".+-" for c in part)
                           for part in mime_parts):
            raise ValueError("bad-assoc-record")
        assoc_id_ok(app_id)
        if enabled == "1" and app_id not in apps:
            # Paint refuses enabled assoc-unknown-app
            # whole; refuse here, truth stays paintable.
            # Disabled assoc naming no catalog app is
            # disabled-only refusal truth, kept.
            raise ValueError(f"stale-app {app_id}")
        key = (app_id, ext)
        if key not in assocs \
                and len(assocs) >= SEAT_MAX_ASSOCS:
            raise ValueError("too-many-assocs")
        # Re-add updates in place, paint position kept
        # (toast/jump/catalog precedent).
        assocs[key] = {"priority": int(prio),
                       "enabled": enabled == "1",
                       "mime": mime}
    def assoc_records(self):
        """Assoc truth -> rt-publish assoc lines for
        plasma-shell build_state(assoc_records=...),
        insertion-ordered, byte-exact re-emission of
        the accepted guest records (membrane,
        established=false). Host double-click resolves
        vsock truth; nothing launches."""
        return [
            f"assoc|{app_id}|{ext}|{a['priority']}|"
            f"{1 if a['enabled'] else 0}|{a['mime']}"
            for (app_id, ext), a in self.assocs.items()]
    def _launch_route(self, routes, rec):
        # launch_split.parse_intent grammar exact, then
        # agreement against host catalog + bound session.
        if rec.endswith("established=true"):
            raise ValueError("established-claim")
        if not rec.endswith(" established=false"):
            raise ValueError("bad-launch-route")
        f = rec[:-len(" established=false")].split("|")
        modes = {"host": "instant-local",
                 "guest": "warm-guest"}
        if len(f) != 8 or f[2] not in modes \
                or f[3] != modes[f[2]] \
                or f[7] not in ("auto-preferred",
                                "explicit-choice",
                                "auto-host-guest-asleep") \
                or any(not x or x != x.strip() for x in f[1:]):
            raise ValueError("bad-launch-route")
        _, app_id, side, mode, profile, save, sess, reason = f
        if self.launch_apps is None \
                or self.launch_session_id is None:
            raise ValueError("launch-unbound")
        app = self.launch_apps.get(app_id)
        if app is None:
            raise ValueError(f"stale-app {app_id}")
        if side not in app["sides"]:
            raise ValueError(
                f"side-unavailable {app_id} {side}")
        if profile != app["profile_ref"]:
            raise ValueError(
                f"profile-mismatch {app_id} {profile} "
                f"!= {app['profile_ref']}")
        if save != app["save_ref"]:
            raise ValueError(
                f"save-mismatch {app_id} {save} "
                f"!= {app['save_ref']}")
        if sess != self.launch_session_id:
            raise ValueError(
                f"session-mismatch {app_id} {sess} "
                f"!= {self.launch_session_id}")
        routes[app_id] = {
            "side": side, "mode": mode,
            "profile_ref": profile, "save_ref": save,
            "session_id": sess, "reason": reason}
    def launch_routes(self):
        """Agreed svc89 route lines, app-id sorted; byte-
        exact re-emission of the accepted records."""
        return [
            f"svc89 launch|{app_id}|{r['side']}|{r['mode']}|"
            f"{r['profile_ref']}|{r['save_ref']}|"
            f"{r['session_id']}|{r['reason']} "
            f"established=false"
            for app_id, r in sorted(self.routes.items())]
    def _profile_sync(self, apps, syncs, rec):
        # profile_overlay.parse_intent grammar exact, then
        # agreement against svc88 catalog truth + bound
        # session (svc89 launch-route shape).
        if rec.endswith("established=true"):
            raise ValueError("established-claim")
        if not rec.endswith(" established=false"):
            raise ValueError("bad-sync")
        f = rec[:-len(" established=false")].split("|")
        if len(f) != 8 or any(not x or x != x.strip()
                              for x in f[1:]) \
                or not all(x.isdigit() for x in f[5:]):
            raise ValueError("bad-sync")
        _, app_id, profile, save, sess = f[:5]
        counts = [int(x) for x in f[5:]]
        if self.launch_session_id is None:
            raise ValueError("sync-unbound")
        app = apps.get(app_id)
        if app is None:
            raise ValueError(f"stale-app {app_id}")
        if profile != app["profile_ref"]:
            raise ValueError(
                f"profile-mismatch {app_id} {profile} "
                f"!= {app['profile_ref']}")
        if save != app["save_ref"]:
            raise ValueError(
                f"save-mismatch {app_id} {save} "
                f"!= {app['save_ref']}")
        if sess != self.launch_session_id:
            raise ValueError(
                f"session-mismatch {app_id} {sess} "
                f"!= {self.launch_session_id}")
        syncs[app_id] = {
            "profile_ref": profile, "save_ref": save,
            "session_id": sess,
            "host_to_guest": counts[0],
            "guest_to_host": counts[1],
            "deletes": counts[2]}
    def sync_records(self):
        """Agreed svc90 sync lines, app-id sorted; byte-
        exact re-emission of the accepted records for
        the host overlay watcher (membrane,
        established=false)."""
        return [
            f"svc90 sync|{app_id}|{r['profile_ref']}|"
            f"{r['save_ref']}|{r['session_id']}|"
            f"{r['host_to_guest']}|{r['guest_to_host']}|"
            f"{r['deletes']} established=false"
            for app_id, r in sorted(self.syncs.items())]
    def _toast(self, wins, toasts, f):
        # vmci-seat toast arm exact, refusal order
        # included: bad-toast id, bad-toast shape,
        # too-many-toasts, bad-toast-owner (owner must
        # be a current top window byte-exact in seat
        # truth); re-add updates in place, stack
        # position kept; stale remove refuses whole.
        if len(f) != (4 if f[0] == "toast-add" else 2):
            raise ValueError("unknown-record")
        tid = f[1]
        slug = tid[6:] if tid.startswith("toast:") else ""
        if len(tid) > SEAT_MAX_ID or not slug \
                or not (slug[0].islower()
                        or slug[0].isdigit()) \
                or not all(c.islower() or c.isdigit()
                           or c in "._-" for c in slug):
            raise ValueError(f"bad-toast {tid}")
        if f[0] == "toast-remove":
            if tid not in toasts:
                raise ValueError(f"stale-toast {tid}")
            del toasts[tid]
            return
        owner, title = f[2], f[3]
        if len(owner) > SEAT_MAX_ID \
                or not ((len(owner) > 6
                         and owner.startswith("linux:"))
                        or (len(owner) > 5
                            and owner.startswith("hwnd:"))) \
                or not title or len(title) > SEAT_MAX_TITLE \
                or title != title.strip():
            raise ValueError(f"bad-toast {tid}")
        if tid not in toasts \
                and len(toasts) >= SEAT_MAX_TOASTS:
            raise ValueError("too-many-toasts")
        w = wins.get(owner)
        if w is None or w["kind"] != "top":
            raise ValueError(f"bad-toast-owner {owner}")
        toasts[tid] = {"owner": owner, "title": title}
    def _jump(self, jumps, f):
        # vmci-seat jump arm exact, refusal order
        # included: bad-jump app/section/order, then
        # stale-jump (remove) / bad-jump label/target
        # shape, too-many-jumps; re-add updates in
        # place, paint position kept.
        if len(f) != (6 if f[0] == "jump-add" else 4):
            raise ValueError("unknown-record")
        app, section, order = f[1], f[2], f[3]
        app_bad = len(app) > SEAT_MAX_ID or app in (
            "tray:start", "tray:identity", "tray:profile") \
            or not app or not (app[0].islower()
                               or app[0].isdigit()) \
            or not all(c.islower() or c.isdigit()
                       or c in "._-" for c in app)
        order_v = None
        if len(order) <= 2 and order.isdigit() \
                and not (len(order) > 1
                                    and order[0] == "0") \
                and int(order) < 16:
            order_v = int(order)
        if app_bad or section not in ("pinned", "recent",
                                      "custom", "task") \
                or order_v is None:
            raise ValueError(
                f"bad-jump {app} {section} {order}")
        key = (app, section, order_v)
        if f[0] == "jump-remove":
            if key not in jumps:
                raise ValueError(
                    f"stale-jump {app} {section} {order_v}")
            del jumps[key]
            return
        label, target = f[4], f[5]
        if not label or len(label) > SEAT_MAX_TITLE \
                or label != label.strip() \
                or not target or len(target) > 256 \
                or target != target.strip():
            raise ValueError(
                f"bad-jump {app} {section} {order_v}")
        if key not in jumps and len(jumps) >= SEAT_MAX_JUMPS:
            raise ValueError("too-many-jumps")
        jumps[key] = {"label": label, "target": target}
    def _tray(self, tray, f, id_ok):
        # vmci-seat tray-add/update arm exact, refusal
        # order included: id, tip length, tooltip, px,
        # icon, owner, hidden, duplicate/stale, cap.
        # Suffix parse helpers mirror parse_tray_tooltip/
        # px/icon/hidden/owner: absent = _ABSENT (add:
        # default, update: keep), '-' = clear to None,
        # markers refuse icon/px/tooltip whole.
        verb, tid, tip = f[0], f[1], f[2]
        id_ok(tid)
        if len(tip) > SEAT_MAX_TITLE:
            raise ValueError("field-too-long")
        marker = tid in ("tray:start", "tray:identity",
                         "tray:profile")
        def suffix(fields, prefix, base_lens, valid):
            last = fields[-1]
            if not last.startswith(prefix):
                if any(x.startswith(prefix)
                       for x in fields[3:]):
                    raise ValueError
                return _ABSENT
            if len(fields) - 1 not in base_lens or marker:
                raise ValueError
            r = last[len(prefix):]
            if r == "-":
                return None
            if not valid(r):
                raise ValueError
            return r
        try:
            tooltip = suffix(
                f, "tooltip:", (3, 4, 5, 6, 7, 8, 9, 10),
                lambda r: 0 < len(r) <= 128
                and r.strip() == r)
        except ValueError:
            raise ValueError("bad-tray-tooltip")
        px_end = len(f) - 1 if tooltip is not _ABSENT \
            else len(f)
        try:
            px = suffix(
                f[:px_end], "px:", (3, 4, 5, 7, 8, 9),
                lambda r: r.startswith("16:")
                and len(r) == 3 + 2048
                and all(c.isdigit() or "a" <= c <= "f"
                        for c in r[3:]))
        except ValueError:
            raise ValueError("bad-tray-px")
        icon_end = px_end - 1 if px is not _ABSENT \
            else px_end
        try:
            icon = suffix(
                f[:icon_end], "icon:", (3, 4, 7, 8),
                lambda r: 0 < len(r) <= 256
                and r.strip() == r)
        except ValueError:
            raise ValueError("bad-tray-icon")
        base = len(f)
        for prefix in ("tooltip:", "px:", "icon:"):
            if f[base - 1].startswith(prefix):
                base -= 1
        owner = _ABSENT
        if base >= 7:
            def num(field, prefix):
                if not field.startswith(prefix):
                    return None
                v = field[len(prefix):]
                if not v or (len(v) > 1 and v[0] == "0") \
                        or not v.isdigit():
                    return None
                return int(v)
            hwnd = num(f[3], "hwnd:")
            uid = num(f[4], "uid:")
            cb = num(f[5], "cb:")
            ver = num(f[6], "ver:")
            if None in (hwnd, uid, cb, ver) or hwnd == 0 \
                    or hwnd > 0xFFFFFFFFFFFFFFFF \
                    or cb == 0 or uid > 0xFFFFFFFF \
                    or cb > 0xFFFFFFFF \
                    or ver not in (0, 3, 4) \
                    or (ver == 4 and uid > 0xFFFF):
                raise ValueError("bad-tray-owner")
            owner = (hwnd, uid, cb, ver)
        if base in (3, 7):
            hidden = _ABSENT
        elif base in (4, 8) and f[base - 1] in (
                "hidden:0", "hidden:1"):
            hidden = f[base - 1] == "hidden:1"
        else:
            raise ValueError("bad-tray-hidden")
        if verb == "tray-add":
            if tid in tray:
                raise ValueError(f"duplicate-tray {tid}")
            if len(tray) >= SEAT_MAX_TRAY:
                raise ValueError("too-many-tray")
            tray[tid] = {
                "tip": tip,
                "owner": None if owner is _ABSENT else owner,
                "hidden": False if hidden is _ABSENT
                else hidden,
                "icon": None if icon is _ABSENT else icon,
                "px": None if px is _ABSENT else px,
                "tooltip": None if tooltip is _ABSENT
                else tooltip}
        else:
            if tid not in tray:
                raise ValueError(f"stale-tray {tid}")
            t = tray[tid]
            t["tip"] = tip
            if owner is not _ABSENT:
                t["owner"] = owner
            if hidden is not _ABSENT:
                t["hidden"] = hidden
            if icon is not _ABSENT:
                t["icon"] = icon
            if px is not _ABSENT:
                t["px"] = px
            if tooltip is not _ABSENT:
                t["tooltip"] = tooltip
    def _pin(self, pins, f, id_ok):
        # seat_core.c pin arm exact, refusal order included:
        # empty-id/field-too-long, marker-app, bad-app-id,
        # then stale-pin (remove/update), bad-pin-order,
        # duplicate-pin, duplicate-pin-order, too-many-pins.
        verb, pid = f[0], f[1]
        id_ok(pid)
        if pid in ("tray:start", "tray:identity",
                   "tray:profile"):
            raise ValueError(f"marker-app {pid}")
        if not (pid[0].islower() or pid[0].isdigit()) \
                or not all(c.islower() or c.isdigit()
                           or c in "._-" for c in pid):
            raise ValueError(f"bad-app-id {pid}")
        if verb == "pin-remove":
            if pid not in pins:
                raise ValueError(f"stale-pin {pid}")
            del pins[pid]
            return
        o = f[2]
        if not o.isdigit() or (len(o) > 1 and o[0] == "0") \
                or int(o) >= SEAT_MAX_PINS:
            raise ValueError("bad-pin-order")
        order = int(o)
        if verb == "pin-add" and pid in pins:
            raise ValueError(f"duplicate-pin {pid}")
        if verb == "pin-update" and pid not in pins:
            raise ValueError(f"stale-pin {pid}")
        if any(k != pid and v == order
               for k, v in pins.items()):
            raise ValueError(f"duplicate-pin-order {order}")
        if verb == "pin-add" and len(pins) >= SEAT_MAX_PINS:
            raise ValueError("too-many-pins")
        pins[pid] = order
    def guest_records(self):
        """Seat truth -> presenter guest records for
        plasma-shell shell_bridge.build_state (membrane,
        established=false). Wins id-sorted, pins
        order-sorted. Refuses whole on a window id with
        no hwnd:/linux: side prefix."""
        out = []
        for wid in sorted(self.wins):
            if not (wid.startswith("hwnd:")
                    or wid.startswith("linux:")):
                raise ValueError(
                    f"unknown-window-side {wid}")
            w = self.wins[wid]
            geom = "-" if w["geom"] is None else \
                ",".join(str(v) for v in w["geom"])
            rec = "|".join([
                "win", wid, w["group"], w["title"],
                "1" if w["focused"] else "0",
                str(w["surface"]), w["owner"], w["kind"],
                "1" if w["modal"] else "0", geom,
                "1" if w["grab"] else "0",
                "1" if w["minimized"] else "0", "-",
                "max:1" if w["maximized"] else "max:0",
                "flash:1" if w["flashing"] else "flash:0",
                "fs:1" if w["fullscreen"] else "fs:0"])
            if w["tooltip"] is not None:
                rec += "|tooltip:" + w["tooltip"]
            out.append(rec)
        for tid, t in self.tray.items():
            # Presenter grammar carries no owner suffix
            # (shell_bridge._tray_record shape exact);
            # owner truth stays seat-side, never invented
            # presenter-side. Markers ride as plain
            # tray-add lines, so identity/profile/start
            # paint + binding gate consume vsock truth.
            rec = f"tray-add|{tid}|{t['tip']}"
            if t["hidden"]:
                rec += "|hidden:1"
            if t["icon"] is not None:
                rec += f"|icon:{t['icon']}"
            if t["px"] is not None:
                rec += f"|px:{t['px']}"
            if t["tooltip"] is not None:
                rec += f"|tooltip:{t['tooltip']}"
            out.append(rec)
        for tid, t in self.toasts.items():
            # Stack order exact; owner already validated
            # top window, so Olive toast stack paints
            # vsock truth (plasma toast_buttons).
            out.append(f"toast-add|{tid}|{t['owner']}|"
                       f"{t['title']}")
        for (app, section, order), j in self.jumps.items():
            # Insertion order exact; Olive Jump List
            # paints vsock truth, click stays key-only.
            out.append(f"jump-add|{app}|{section}|{order}|"
                       f"{j['label']}|{j['target']}")
        for pid, order in sorted(self.pins.items(),
                                 key=lambda kv: kv[1]):
            out.append(f"pin-add|{pid}|{order}")
        for app_id, r in sorted(self.routes.items()):
            out.append(f"route-badge|{app_id}|{r['side']}|"
                       f"{r['mode']}")
        if self.task_order:
            # Guest-applied drag order paints back;
            # build_state consumes it over the host
            # prior file order (route-badge precedent).
            out.append("task-order|"
                       + "|".join(self.task_order))
        return out
    def _win(self, wins, f, id_ok):
        # Trailing tooltip: strip, svc86 parse_win_tooltip.
        tooltip = None
        if f[-1].startswith("tooltip:"):
            if len(f) - 1 not in (6, 8, 10, 12, 13, 14, 15):
                raise ValueError("bad-win-tooltip")
            r = f[-1][len("tooltip:"):]
            if r == "-":
                tooltip = None
            elif not r or len(r) > 128 or r.strip() != r:
                raise ValueError("bad-win-tooltip")
            else:
                tooltip = r
            f = f[:-1]
        elif len(f) > 4 and any(x.startswith("tooltip:")
                                for x in f[4:]):
            raise ValueError("bad-win-tooltip")
        defaults = ["-", "top", "0", "-", "0", "0",
                    "max:0", "flash:0", "fs:0"]
        if len(f) not in (6, 8, 10, 12, 13, 14, 15):
            raise ValueError("unknown-record")
        fields = f[1:] + defaults[len(f) - 6:]
        (wid, group, title, focused, surface, owner, kind,
         modal, geom, grab, minf, maxf, flashf,
         fsf) = fields
        id_ok(wid)
        if len(group) > SEAT_MAX_GROUP \
                or len(title) > SEAT_MAX_TITLE:
            raise ValueError("field-too-long")
        if not group: raise ValueError("empty-group")
        if wid in wins:
            raise ValueError(f"duplicate-window {wid}")
        if focused not in ("0", "1"):
            raise ValueError("bad-focused")
        if not surface.isdigit():
            raise ValueError("bad-surface")
        surf = int(surface)
        if surf > 0xFFFFFFFF: raise ValueError("bad-surface")
        if surf == 0: raise ValueError("rail-surface-zero")
        if kind not in ("top", "owned", "popup"):
            raise ValueError("bad-kind")
        if not owner or len(owner) > SEAT_MAX_ID \
                or owner == wid \
                or (kind == "top") != (owner == "-"):
            raise ValueError("bad-owner")
        if modal == "1" and kind != "owned" \
                or modal not in ("0", "1"):
            raise ValueError("bad-modal")
        geom_val = self._geom(geom)
        if grab == "1" and kind != "popup" \
                or grab not in ("0", "1"):
            raise ValueError("bad-grab")
        if minf not in ("0", "1"):
            raise ValueError("bad-minimized")
        if maxf == "max:1" and kind != "top" \
                or maxf not in ("max:0", "max:1"):
            raise ValueError("bad-maximized")
        if flashf == "flash:1" and (kind != "top"
                                    or focused != "0") \
                or flashf not in ("flash:0", "flash:1"):
            raise ValueError("bad-flashing")
        if fsf == "fs:1" and (kind != "top"
                              or minf != "0") \
                or fsf not in ("fs:0", "fs:1"):
            raise ValueError("bad-fullscreen")
        if tooltip is not None and kind != "top":
            raise ValueError("bad-win-tooltip")
        if len(wins) >= SEAT_MAX_WINS:
            raise ValueError("too-many-windows")
        wins[wid] = {
            "group": group, "title": title,
            "focused": focused == "1", "surface": surf,
            "owner": owner, "kind": kind,
            "modal": modal == "1", "geom": geom_val,
            "grab": grab == "1", "minimized": minf == "1",
            "maximized": maxf == "max:1",
            "flashing": flashf == "flash:1",
            "fullscreen": fsf == "fs:1",
            "tooltip": tooltip,
        }
    @staticmethod
    def _geom(s):
        if s == "-": return None
        parts = s.split(",")
        if len(parts) != 4: raise ValueError("bad-geometry")
        vals = []
        for i, t in enumerate(parts):
            neg = t.startswith("-")
            d = t[1:] if neg else t
            if not d.isdigit() or (len(d) > 1 and d[0] == "0") \
                    or (neg and (i > 1 or d == "0")):
                raise ValueError("bad-geometry")
            vals.append(-int(d) if neg else int(d))
        x, y, w, h = vals
        if not (-100000 <= x <= 100000
                and -100000 <= y <= 100000
                and 1 <= w <= 16384 and 1 <= h <= 16384):
            raise ValueError("bad-geometry")
        return (x, y, w, h)
    def feed_bytes(self, chunk: bytes):
        """Stream intake: buffer split frames, apply
        coalesced frames in order. Returns ack payloads."""
        self._buf += chunk
        out = []
        while len(self._buf) >= HDR.size:
            magic, ver, kind, session, seq, plen = \
                HDR.unpack_from(self._buf)
            if magic != MAGIC or ver != VER \
                    or plen > MAX_PAYLOAD:
                self.refused += 1
                raise ValueError("seat stream header drift")
            end = HDR.size + plen + 4
            if len(self._buf) < end: break
            raw, self._buf = self._buf[:end], self._buf[end:]
            try:
                kind, session, seq, payload = decode(raw)
                if kind != KIND_SEAT:
                    raise ValueError("seat stream bad kind")
                if session != self.session:
                    raise ValueError("seat stream session drift")
                # Epoch restart resets the originator seq
                # counter with the epoch (new agent/host
                # instance): a newer envelope epoch is not
                # a replay, same/older epoch seq must
                # strictly increase as before.
                ep = _env_epoch(payload)
                if seq < 1 or (seq <= self.last_seq
                        and not (ep is not None
                                 and ep > self.epoch)):
                    raise ValueError("seat stream seq replay")
            except ValueError:
                self.refused += 1
                raise
            out.append(self.apply_payload(payload))
            self.last_seq = seq
        return out

class HostSeatIntentOriginator(GuestSeatOriginator):
    """Host presenter shape (membrane, established=false).

    Originates host click/task-menu/app intents enveloped
    env|host|epoch|lsn|<record> framed KIND_SEAT: the
    reverse direction of GuestSeatOriginator. A host
    taskbar/tray click, task-button menu choice, or
    launch/pin/unpin/jump/dismiss choice crosses
    back through the seat as a focus/tray intent the guest
    arm applies; it never fakes guest focus truth host-side.
    send() ack validation identical to the guest originator.
    """
    ORIGIN = "host"

def _valid_sid(sid):
    # shell_bridge._valid_sid / nk-logon valid_sid exact.
    if not sid.startswith("S-1-"): return False
    groups = sid[4:].split("-")
    return len(groups) >= 2 and all(g.isdigit()
                                    for g in groups)

class GuestSeatIntentConsumer:
    """Guest-side click-intent consumer (membrane,
    established=false).

    Consumes KIND_SEAT payloads env|host|epoch|lsn|<record>
    carrying the click inner verbs click|id,
    tray-click/tray-context/tray-dblclick/
    tray-middleclick|id, the classic task-button menu
    verbs task-restore/task-minimize/task-maximize/
    task-close|id, and the remaining host app intents
    launch|id|guest, pin|id, unpin|id,
    jump|app|section|order, dismiss|id, and the
    drag-reorder task-order|top-id[|top-id...] full
    painted order (previously the order truth lived
    only in the host shell-state file -- sink expanded
    a drag to the task-order seat line, persist wrote
    it back host-side, and task-order| refused
    unknown-record here, so the guest taskbar face
    never consumed the order both faces paint;
    plasma-shell README labelled guest consumption
    owed. Grammar mirrors plasma parse_state
    task-order exact: 1..128 ids, no duplicates,
    linux:/hwnd: prefixed, clean fields, anything
    else bad-task-order whole. Every hwnd: id must
    be a current top window in truth (stale-window /
    not-task-window, task arm names exact); linux:
    ids are host-owned paint positions the guest
    cannot validate and keeps only for relative
    order, never applied guest-side. An order naming
    no hwnd: id refuses bad-task-order -- nothing
    for the guest to apply, never queue a no-op.
    Queue kind task-order, id the joined order;
    a newer drag replaces a pending order in place
    (latest wins, route/sync precedent), drain drops
    it whole if a named guest window closed or left
    top since queueing; the guest agent applies the
    drained order via truth.apply_task_order() into
    guest taskbar order truth, guest_records() paints
    it back over the host prior file order) --
    previously
    these existed only in vmci-seat grammar and host
    presenter sink lines (svc86-click|/svc86 tray-click|/
    svc86 launch|/svc86 pin|/svc86 jump|/svc86 dismiss|)
    and refused unknown-record on the guest-truth
    direction, so a host click never crossed the vsock
    seat. Envelope rules
    mirror svc86 apply() exact for the host origin:
    canonical nonzero epoch/lsn, stale epoch and
    duplicate-or-older lsn refuse whole, newer epoch is a
    host restart and clears the pending queue, lsn commits
    only on inner accept. Inner arms mirror vmci-seat
    click/tray arms exact, refusal names and order
    included, validated against current seat truth (truth:
    the guest agent's own win/tray state, here the
    HostSeatConsumer the guest originated into): click
    stale-window, modal redirect (modal-cycle), focused
    top toggle queues minimize, minimized chain queues
    restore-then-focus, capacity checked whole
    (intent-queue-full, nothing queued); tray markers
    refuse marker-tray, stale-tray, tray:start queues
    start, distinct pending kinds per button; task menu
    verbs mirror vmci-seat task arm exact (top only
    not-task-window, already-minimized/already-maximized/
    not-restorable, close under a modal child refuses
    modal-open modal=<id>, modal-cycle; queue kinds
    task-restore/minimize/maximize/close -- minimize|/
    restore| guest truth is never faked host-side, the
    guest applies and re-originates); launch/pin/unpin/
    jump/dismiss mirror vmci-seat launch/pin/jump/dismiss
    arms exact (catalog app-id grammar, markers refuse
    marker-app, bad-app-id, launch side guest only or
    bad-launch-side, already-pinned/not-pinned against
    pin truth, jump key must be current jump truth or
    stale-jump with target never crossing back, dismiss
    popup+grabbed only or bad-dismiss/not-grabbed; queue
    kinds launch/pin/unpin/jump/dismiss, jump key
    app:section:order). Nothing launches/pins here: the
    guest applies drained pin/unpin via truth.
    apply_pin()/apply_unpin() (append order max+1,
    already-pinned/not-pinned/too-many-pins refusals
    exact, pin-add paints back in guest_records())
    and re-originates truth. Pending
    intents dedupe (kind,id), cap SEAT_MAX_PENDING;
    drain() hands them to the guest agent FIFO, dropping
    ids no longer in truth (vmci-seat win-remove/
    tray-remove purge equivalent -- a stale intent is
    never applied). Focused/min truth is never flipped
    here: the guest applies the intent and re-originates
    real truth guest->host. Bound one-user tuple
    bound=(sid,session,profile) must be wired and match
    the tray:identity/tray:profile markers in truth at
    apply time or the record refuses whole (click-unbound
    / missing-identity-marker / malformed-identity-marker
    / sid-mismatch / session-mismatch /
    missing-profile-marker / malformed-profile-marker /
    profile-mismatch, shell_session_binding names exact);
    established=true in the record refuses
    established-claim. Any other verb refuses
    unknown-record whole. Stream feed_bytes() and
    serve_one(sock) mirror HostSeatConsumer/GuestForwarder
    shape: refused record gets no ack, consumes no lsn.
    """
    established = False
    def __init__(self, session, truth, bound=None):
        self.session, self.truth = session, truth
        self.epoch, self.lsn, self.pending = 0, 0, []
        self.refused, self.last_seq = 0, 0
        self._buf = b""
        if bound is not None:
            sid, sess, profile = bound
            if not _valid_sid(sid) \
                    or not isinstance(sess, int) or sess < 1 \
                    or not profile or len(profile) > 128 \
                    or profile.strip() != profile \
                    or "|" in profile:
                raise ValueError("bad bound tuple")
        self.bound = bound
    def _check_bound(self):
        if self.bound is None:
            raise ValueError("click-unbound")
        sid, sess, profile = self.bound
        ident = self.truth.tray.get("tray:identity")
        if ident is None:
            raise ValueError("missing-identity-marker")
        tip = ident["tip"]
        parsed = None
        if tip.startswith("sid=") and " session=" in tip:
            msid, _, msess = tip[4:].partition(" session=")
            if _valid_sid(msid) and msess.isdigit() \
                    and not (len(msess) > 1
                             and msess[0] == "0") \
                    and int(msess) >= 1:
                parsed = (msid, int(msess))
        if parsed is None:
            raise ValueError("malformed-identity-marker")
        if parsed[0] != sid:
            raise ValueError("sid-mismatch")
        if parsed[1] != sess:
            raise ValueError("session-mismatch")
        prof = self.truth.tray.get("tray:profile")
        if prof is None:
            raise ValueError("missing-profile-marker")
        if not prof["tip"] or len(prof["tip"]) > 128 \
                or prof["tip"].strip() != prof["tip"] \
                or "|" in prof["tip"]:
            raise ValueError("malformed-profile-marker")
        if prof["tip"] != profile:
            raise ValueError("profile-mismatch")
    def _queue(self, pending, kind, wid):
        # vmci-seat queue_intent exact: dedupe first (even
        # at cap), then cap refuses whole.
        if (kind, wid) in pending:
            return len(pending)
        if len(pending) >= SEAT_MAX_PENDING:
            raise ValueError("intent-queue-full")
        pending.append((kind, wid))
        return len(pending)
    def _modal_target(self, wid):
        wins, cur, seen = self.truth.wins, wid, [wid]
        while True:
            child = next((cid for cid, w in wins.items()
                          if w["modal"]
                          and w["owner"] == cur), None)
            if child is None:
                return None if cur == wid else cur
            if child in seen:
                raise ValueError("modal-cycle")
            seen.append(child)
            cur = child
    def drain(self):
        # vmci-seat purge equivalent at drain: win/tray ids
        # gone from truth drop; pin intent drops once pin
        # truth landed, unpin once it left, jump once its
        # key left jump truth, dismiss once grab left,
        # minimize once minimized truth landed,
        # maximize once maximized truth landed,
        # restore once minimized truth cleared,
        # task-restore once neither min nor max left,
        # focus once sole-focused truth landed;
        # launch has no purge source
        # in seat truth (vmci-seat labelled exact), kept.
        out, self.pending = self.pending, []
        kept = []
        for k, i in out:
            if k == "launch":
                kept.append((k, i))
            elif k == "pin":
                if i not in self.truth.pins:
                    kept.append((k, i))
            elif k == "unpin":
                if i in self.truth.pins:
                    kept.append((k, i))
            elif k == "jump":
                app, section, order = i.rsplit(":", 2)
                if (app, section, int(order)) \
                        in self.truth.jumps:
                    kept.append((k, i))
            elif k == "minimize":
                # Minimized truth already landed
                # guest-side = intent drops whole
                # (dismiss purge precedent exact).
                if i in self.truth.wins \
                        and not self.truth.wins[i][
                            "minimized"]:
                    kept.append((k, i))
            elif k == "maximize":
                # Maximized truth already landed
                # guest-side = intent drops whole
                # (minimize purge precedent exact).
                if i in self.truth.wins \
                        and not self.truth.wins[i][
                            "maximized"]:
                    kept.append((k, i))
            elif k == "restore":
                # Minimized truth already cleared
                # guest-side = restore landed, intent
                # drops whole (minimize precedent).
                if i in self.truth.wins \
                        and self.truth.wins[i][
                            "minimized"]:
                    kept.append((k, i))
            elif k == "task-restore":
                # Neither minimized nor maximized
                # truth left (or window left top) =
                # SW_RESTORE landed, intent drops.
                if i in self.truth.wins \
                        and self.truth.wins[i][
                            "kind"] == "top" \
                        and (self.truth.wins[i][
                                 "minimized"]
                             or self.truth.wins[i][
                                 "maximized"]):
                    kept.append((k, i))
            elif k == "focus":
                # Sole-focused (and not minimized)
                # truth already landed guest-side =
                # focus intent drops whole (restore
                # precedent exact).
                if i in self.truth.wins \
                        and not (
                            self.truth.focused_id() == i
                            and not self.truth.wins[i][
                                "minimized"]):
                    kept.append((k, i))
            elif k == "dismiss":
                # Grab already released guest-side =
                # dismiss truth landed, intent drops
                # (pin/unpin purge precedent exact).
                if i in self.truth.wins \
                        and self.truth.wins[i]["grab"]:
                    kept.append((k, i))
            elif k == "toast-remove":
                # Toast already left guest truth
                # (win-remove cascade / guest remove
                # landed) = intent drops whole
                # (dismiss purge precedent exact).
                if i in self.truth.toasts:
                    kept.append((k, i))
            elif k == "task-order":
                # Order stale whole if a named guest
                # window closed/left top; linux:
                # positions are host truth, not checked.
                if all(not x.startswith("hwnd:")
                       or (x in self.truth.wins
                           and self.truth.wins[x]["kind"]
                           == "top")
                       for x in i.split("|")):
                    kept.append((k, i))
            elif i in self.truth.wins \
                    or i in self.truth.tray:
                kept.append((k, i))
        return kept
    def apply_payload(self, payload: bytes) -> bytes:
        try:
            return self._apply(payload)
        except ValueError:
            self.refused += 1
            raise
    def _apply(self, payload: bytes) -> bytes:
        try: text = payload.decode("ascii")
        except UnicodeDecodeError:
            raise ValueError("seat payload not ascii")
        if not text or len(text) > SEAT_MAX_RECORD + 64 \
                or not all(0x20 <= ord(c) <= 0x7e
                           for c in text):
            raise ValueError("bad-envelope")
        parts = text.split("|", 4)
        if len(parts) != 5 or parts[0] != "env" \
                or parts[1] != "host":
            raise ValueError("bad-envelope")
        epoch, lsn = _seat_num(parts[2]), _seat_num(parts[3])
        inner = parts[4]
        if epoch is None or lsn is None or not inner \
                or inner == "snapshot" or inner == "env" \
                or inner.startswith("env|"):
            raise ValueError("bad-envelope")
        if epoch < self.epoch:
            raise ValueError(
                f"stale-epoch host epoch={epoch} "
                f"current={self.epoch}")
        if epoch == self.epoch and lsn <= self.lsn:
            raise ValueError(
                f"duplicate-lsn host epoch={epoch} lsn={lsn}")
        if "established=true" in inner:
            raise ValueError("established-claim")
        verb = inner.split("|")
        shapes = {"click": 2, "tray-click": 2,
                  "tray-context": 2, "tray-dblclick": 2,
                  "tray-middleclick": 2, "task-restore": 2,
                  "task-minimize": 2, "task-maximize": 2,
                  "task-close": 2, "dismiss": 2,
                  "pin": 2, "unpin": 2, "launch": 3,
                  "jump": 4, "toast-remove": 2}
        if verb[0] == "task-order":
            if len(verb) < 2:
                raise ValueError("unknown-record")
        elif shapes.get(verb[0]) != len(verb):
            raise ValueError("unknown-record")
        self._check_bound()
        # Validate + queue against a copy; commit pending
        # and lsn only on acceptance (atomic). Newer epoch
        # = host restart, pending clears with it.
        pending = [] if epoch > self.epoch \
            else list(self.pending)
        self._inner(pending, inner)
        self.pending = pending
        self.epoch, self.lsn = epoch, lsn
        return (f"epoch={epoch} lsn={lsn} "
                f"established=false\n").encode()
    def _inner(self, pending, rec):
        f = rec.split("|")
        def id_ok(i):
            if not i: raise ValueError("empty-id")
            if len(i) > SEAT_MAX_ID:
                raise ValueError("field-too-long")
        if f[0] == "click" and len(f) == 2:
            wid = f[1]
            id_ok(wid)
            wins = self.truth.wins
            if wid not in wins:
                raise ValueError(f"stale-window {wid}")
            target = self._modal_target(wid)
            focus_id = target or wid
            if target is None:
                w = wins[wid]
                if w["focused"] and w["kind"] == "top" \
                        and not w["minimized"]:
                    self._queue(pending, "minimize", wid)
                    return
            restore_ids, cur, seen = [], focus_id, []
            while cur not in seen:
                seen.append(cur)
                w = wins.get(cur)
                if w is None: break
                if w["minimized"]:
                    restore_ids.append(cur)
                if w["kind"] == "top": break
                cur = w["owner"]
            restore_ids.reverse()
            new = sum(1 for rid in restore_ids
                      if ("restore", rid) not in pending) \
                + (("focus", focus_id) not in pending)
            if len(pending) + new > SEAT_MAX_PENDING:
                raise ValueError("intent-queue-full")
            for rid in restore_ids:
                self._queue(pending, "restore", rid)
            self._queue(pending, "focus", focus_id)
        elif f[0] in ("tray-click", "tray-context",
                      "tray-dblclick",
                      "tray-middleclick") and len(f) == 2:
            verb, tid = f
            id_ok(tid)
            if tid in ("tray:identity", "tray:profile") \
                    or (verb != "tray-click"
                        and tid == "tray:start"):
                raise ValueError(f"marker-tray {tid}")
            if tid not in self.truth.tray:
                raise ValueError(f"stale-tray {tid}")
            kind = "start" if tid == "tray:start" else \
                "tray" if verb == "tray-click" else verb
            self._queue(pending, kind, tid)
        elif f[0] in ("task-restore", "task-minimize",
                      "task-maximize", "task-close") \
                and len(f) == 2:
            # vmci-seat task arm exact, refusal order
            # included: stale-window, not-task-window
            # (owned/popup have no task button),
            # already-minimized (minimize, and maximize
            # from minimized), already-maximized,
            # not-restorable (restore needs minimized or
            # maximized guest truth), modal-open on close
            # only (dialog blocks owner close; minimize/
            # maximize/restore modal does not block).
            verb, wid = f
            id_ok(wid)
            wins = self.truth.wins
            if wid not in wins:
                raise ValueError(f"stale-window {wid}")
            w = wins[wid]
            if w["kind"] != "top":
                raise ValueError(f"not-task-window {wid}")
            if verb in ("task-minimize", "task-maximize") \
                    and w["minimized"]:
                raise ValueError(
                    f"already-minimized {wid}")
            if verb == "task-maximize" and w["maximized"]:
                raise ValueError(
                    f"already-maximized {wid}")
            if verb == "task-restore" \
                    and not w["minimized"] \
                    and not w["maximized"]:
                raise ValueError(f"not-restorable {wid}")
            if verb == "task-close":
                target = self._modal_target(wid)
                if target is not None:
                    raise ValueError(
                        f"modal-open modal={target}")
            kind = {"task-restore": "task-restore",
                    "task-minimize": "minimize",
                    "task-maximize": "maximize",
                    "task-close": "close"}[verb]
            self._queue(pending, kind, wid)
        elif f[0] in ("launch", "pin", "unpin", "jump",
                      "dismiss"):
            # vmci-seat launch/pin/jump/dismiss arms exact,
            # refusal order included. App-id grammar is
            # the svc88 catalog shape capped at the seat id
            # bound; markers are session truth, not apps.
            def app_id_ok(i):
                id_ok(i)
                if i in ("tray:start", "tray:identity",
                         "tray:profile"):
                    raise ValueError(f"marker-app {i}")
                if not (i[0].islower() or i[0].isdigit()) \
                        or not all(c.islower() or c.isdigit()
                                   or c in "._-"
                                   for c in i[1:]):
                    raise ValueError(f"bad-app-id {i}")
            if f[0] == "launch" and len(f) == 3:
                # Only the guest side crosses: host choice
                # stays host, any other side refuses whole.
                # No catalog check here (vmci-seat exact);
                # guest apply fails closed on unknown app.
                app_id_ok(f[1])
                if f[2] != "guest":
                    raise ValueError(
                        f"bad-launch-side {f[2]}")
                self._queue(pending, "launch", f[1])
            elif f[0] in ("pin", "unpin") and len(f) == 2:
                app_id_ok(f[1])
                if f[0] == "pin" \
                        and f[1] in self.truth.pins:
                    raise ValueError(
                        f"already-pinned {f[1]}")
                if f[0] == "unpin" \
                        and f[1] not in self.truth.pins:
                    raise ValueError(f"not-pinned {f[1]}")
                self._queue(pending, f[0], f[1])
            elif f[0] == "jump" and len(f) == 4:
                _, app, section, order = f
                order_v = int(order) if order.isdigit() \
                    and not (len(order) > 1
                             and order[0] == "0") \
                    and int(order) < 16 else None
                app_bad = len(app) > SEAT_MAX_ID \
                    or app in ("tray:start",
                               "tray:identity",
                               "tray:profile") \
                    or not app \
                    or not (app[0].islower()
                            or app[0].isdigit()) \
                    or not all(c.islower() or c.isdigit()
                               or c in "._-"
                               for c in app[1:])
                if app_bad or section not in (
                        "pinned", "recent", "custom", "task") \
                        or order_v is None:
                    raise ValueError(
                        f"bad-jump {app} {section} {order}")
                if (app, section, order_v) \
                        not in self.truth.jumps:
                    raise ValueError(
                        f"stale-jump {app} {section} "
                        f"{order_v}")
                self._queue(pending, "jump",
                            f"{app}:{section}:{order_v}")
            elif f[0] == "dismiss" and len(f) == 2:
                wid = f[1]
                id_ok(wid)
                if wid not in self.truth.wins:
                    raise ValueError(f"stale-window {wid}")
                w = self.truth.wins[wid]
                if w["kind"] != "popup":
                    raise ValueError("bad-dismiss")
                if not w["grab"]:
                    raise ValueError("not-grabbed")
                self._queue(pending, "dismiss", wid)
            else:
                raise ValueError("unknown-record")
        elif f[0] == "toast-remove" and len(f) == 2:
            # Host toast dismiss/click-remove crossing
            # env|host (sink toast-remove seat line;
            # previously dispatch dropped it whole and
            # this consumer refused unknown-record, so
            # guest toast truth never lost the toast).
            # Grammar/refusals mirror the guest _toast
            # remove arm exact: bad-toast slug shape,
            # then stale-toast against current truth.
            tid = f[1]
            slug = tid[6:] if tid.startswith(
                "toast:") else ""
            if len(tid) > SEAT_MAX_ID or not slug \
                    or not (slug[0].islower()
                            or slug[0].isdigit()) \
                    or not all(c.islower()
                               or c.isdigit()
                               or c in "._-"
                               for c in slug):
                raise ValueError(f"bad-toast {tid}")
            if tid not in self.truth.toasts:
                raise ValueError(f"stale-toast {tid}")
            self._queue(pending, "toast-remove", tid)
        elif f[0] == "task-order" and len(f) >= 2:
            # Drag-reorder order crossing host->guest:
            # plasma parse_state task-order grammar
            # exact, hwnd: ids validated against
            # current top truth (task arm names),
            # linux: ids kept as host paint positions
            # for relative order only. Latest drag
            # replaces a pending order in place.
            ids = f[1:]
            if len(ids) > SEAT_MAX_WINS \
                    or len(set(ids)) != len(ids) \
                    or any(len(x) > SEAT_MAX_ID
                           or x != x.strip()
                           or not (x.startswith("linux:")
                                   or x.startswith(
                                       "hwnd:"))
                           for x in ids) \
                    or not any(x.startswith("hwnd:")
                               for x in ids):
                raise ValueError("bad-task-order")
            for x in ids:
                if not x.startswith("hwnd:"):
                    continue
                if x not in self.truth.wins:
                    raise ValueError(f"stale-window {x}")
                if self.truth.wins[x]["kind"] != "top":
                    raise ValueError(
                        f"not-task-window {x}")
            joined = "|".join(ids)
            for n, (k, _i) in enumerate(pending):
                if k == "task-order":
                    pending[n] = (k, joined)
                    break
            else:
                self._queue(pending, "task-order",
                            joined)
        else:
            raise ValueError("unknown-record")
    def feed_bytes(self, chunk: bytes):
        """Stream intake: buffer split frames, apply
        coalesced frames in order. Returns ack payloads."""
        self._buf += chunk
        out = []
        while len(self._buf) >= HDR.size:
            magic, ver, kind, session, seq, plen = \
                HDR.unpack_from(self._buf)
            if magic != MAGIC or ver != VER \
                    or plen > MAX_PAYLOAD:
                self.refused += 1
                raise ValueError("seat stream header drift")
            end = HDR.size + plen + 4
            if len(self._buf) < end: break
            raw, self._buf = self._buf[:end], self._buf[end:]
            try:
                kind, session, seq, payload = decode(raw)
                if kind != KIND_SEAT:
                    raise ValueError("seat stream bad kind")
                if session != self.session:
                    raise ValueError(
                        "seat stream session drift")
                # Epoch restart resets the originator seq
                # counter with the epoch (new agent/host
                # instance): a newer envelope epoch is not
                # a replay, same/older epoch seq must
                # strictly increase as before.
                ep = _env_epoch(payload)
                if seq < 1 or (seq <= self.last_seq
                        and not (ep is not None
                                 and ep > self.epoch)):
                    raise ValueError("seat stream seq replay")
            except ValueError:
                self.refused += 1
                raise
            out.append(self.apply_payload(payload))
            self.last_seq = seq
        return out
    def serve_one(self, sock):
        """Exact-read one KIND_SEAT intent frame, ack on
        accept; refusal raises, no ack bytes sent."""
        head = b""
        while len(head) < HDR.size:
            c = sock.recv(HDR.size - len(head))
            if not c: raise ConnectionError("closed")
            head += c
        plen = HDR.unpack(head)[5]
        if plen > MAX_PAYLOAD:
            raise ValueError("seat payload too large")
        rest = b""
        while len(rest) < plen + 4:
            c = sock.recv(plen + 4 - len(rest))
            if not c: raise ConnectionError("closed")
            rest += c
        kind, session, seq, payload = decode(head + rest)
        if kind != KIND_SEAT:
            raise ValueError("seat stream bad kind")
        if session != self.session:
            raise ValueError("seat stream session drift")
        ep = _env_epoch(payload)
        if seq < 1 or (seq <= self.last_seq
                and not (ep is not None
                         and ep > self.epoch)):
            raise ValueError("seat stream seq replay")
        ack = self.apply_payload(payload)
        self.last_seq = seq
        sock.sendall(encode(KIND_SEAT_ACK, session, seq, ack))
        return payload

class GuestShellAgent:
    """Guest shell agent originating svc86 truth over
    vsock (membrane, established=false).

    Previously GuestSeatOriginator framed any record a
    caller handed it and the one-user markers
    (tray:identity SID/session, tray:profile,
    tray:start) were hand-fed in tests in the right
    order: nothing originated them, nothing stopped
    window/catalog truth crossing before the identity
    it belongs to, and a snapshot whose Nth record
    refused host-side half-landed the epoch (markers
    and early truth in, the rest refused, bound-tuple
    gate then passing against a partial face). The
    real guest shell_agent.c originates markers from
    the bound logon tuple; this is that shape on the
    vsock seat. bound=(sid,session,profile) validated
    with GuestSeatIntentConsumer's exact rules at
    construction (bad bound tuple refuses, nothing
    framed). send_snapshot(sock, records) validates
    the whole snapshot before any frame is sent --
    markers first, then records, applied to a scratch
    HostSeatConsumer with the same launch wiring the
    host consumer carries (launch_apps/
    launch_session_id; unwired, svc89/svc90 records
    refuse pre-send launch/sync-unbound, fail closed)
    -- so a snapshot the host would refuse refuses
    here whole, seq/lsn untouched, no partial epoch.
    Marker records are agent-owned: a caller record
    naming tray:start/tray:identity/tray:profile
    refuses marker-record pre-send (duplicate marker
    truth would refuse host-side mid-snapshot).
    One snapshot per agent instance (= one epoch):
    a second refuses snapshot-already-sent; restart
    is a new agent at a newer epoch re-originating
    markers, matching consumer epoch reset. After
    the snapshot, send_record(sock, record) carries
    live truth; before it, refuses
    markers-not-originated, so no truth crosses
    ahead of its identity. Transport refusal after
    pre-validation (host state drifted from scratch,
    e.g. a newer epoch already landed) still
    surfaces as the originator's no-ack close/
    timeout -- pre-validation is grammar/agreement,
    not a host-state guarantee, and established
    stays false."""
    established = False
    MARKERS = ("tray:start", "tray:identity",
               "tray:profile")
    def __init__(self, session, epoch, bound,
                 launch_apps=None,
                 launch_session_id=None):
        sid, sess, profile = bound
        if not _valid_sid(sid) \
                or not isinstance(sess, int) \
                or isinstance(sess, bool) or sess < 1 \
                or not isinstance(profile, str) \
                or not profile or len(profile) > 128 \
                or profile.strip() != profile \
                or "|" in profile \
                or not all(0x20 <= ord(c) <= 0x7e
                           for c in profile):
            raise ValueError("bad bound tuple")
        self.bound = (sid, sess, profile)
        self.originator = GuestSeatOriginator(session,
                                              epoch)
        self.session, self.epoch = session, epoch
        self.launch_apps = launch_apps
        self.launch_session_id = launch_session_id
        self.snapshot_sent = False
    def marker_records(self):
        sid, sess, profile = self.bound
        return [
            f"tray-add|tray:identity|sid={sid} "
            f"session={sess}",
            f"tray-add|tray:profile|{profile}",
            "tray-add|tray:start|Start"]
    def _check_record(self, record):
        if not isinstance(record, str) or not record \
                or record == "snapshot" \
                or record == "env" \
                or record.startswith("env|") \
                or len(record) > SEAT_MAX_RECORD \
                or not all(0x20 <= ord(c) <= 0x7e
                           for c in record):
            raise ValueError("seat record shape")
        fields = record.split("|")
        if len(fields) > 1 and fields[1] in self.MARKERS:
            raise ValueError(f"marker-record {fields[1]}")
    def send_snapshot(self, sock, records):
        if self.snapshot_sent:
            raise ValueError("snapshot-already-sent")
        records = list(records)
        for record in records:
            self._check_record(record)
        # Whole-snapshot pre-validation against a
        # scratch consumer: same grammar/agreement the
        # host applies, markers first, lsn 1..N. Any
        # refusal raises before a frame is sent.
        scratch = HostSeatConsumer(
            self.session,
            launch_apps=self.launch_apps,
            launch_session_id=self.launch_session_id)
        for lsn, record in enumerate(
                self.marker_records() + records, 1):
            scratch.apply_payload(
                f"env|guest|{self.epoch}|{lsn}|"
                f"{record}".encode())
        acks = [self.originator.send(sock, record)
                for record in
                self.marker_records() + records]
        self.snapshot_sent = True
        return acks
    def send_record(self, sock, record):
        if not self.snapshot_sent:
            raise ValueError("markers-not-originated")
        self._check_record(record)
        return self.originator.send(sock, record)

class GuestIntentApplyLoop:
    """Guest apply loop: drained host intents -> guest
    truth -> re-originated repaint, one step (membrane,
    established=false).

    Previously every drained kind had an apply_* arm
    and the agent could send_record, but nothing joined
    them: tests hand-dispatched drain()[0] into the
    right apply_* and no repaint ever crossed back, so
    a host task-button click flipped guest truth while
    the host face kept painting the old pressed/min/
    max/order/pin state (focus/maximize/task-order had
    no guest->host verb at all; win re-add refuses
    duplicate-window). step(sock) is the joined hop
    with the pieces as-is: drain() the pending intents,
    dispatch each kind to its apply_* arm in FIFO
    order, derive the repaint records from the flips
    that actually landed (focus/maximize/unmaximize/
    task-order verbs added to the consumer this hop;
    minimize/restore/grab/pin-add/pin-remove existing
    verbs exact), pre-validate the whole repaint
    against a scratch consumer seeded with pre-apply
    truth (agent snapshot precedent), then send via
    the agent. Launch/jump/tray/start/close flip no
    truth: their applied result (originated target/
    owner/entry) returns for the guest to act on and
    nothing is repainted -- never fake a flip.
    Any apply/pre-validation refusal rolls guest truth
    and the pending queue back whole, nothing sent,
    same intents retry after the cause is fixed.
    Transport refusal mid-repaint is different: guest
    truth really flipped and earlier records really
    landed host-side, so truth stands and the unsent
    tail stays queued in unsent; flush(sock) resends
    exactly that tail (a frame built before the failed
    send may consume one guest lsn; host accepts the
    gap), and step() refuses
    repaint-unsent until it lands -- never apply new
    intents over an unpainted flip. Construction
    refuses session/bound drift between agent and
    intent consumer (one user, one session, fail
    closed); step before the agent snapshot refuses
    markers-not-originated, pending untouched.
    Origination joins here too: originate_snapshot/
    originate send via the agent AND land the same
    records in guest truth at the same epoch/lsn --
    previously send_snapshot/send_record crossed to
    host truth only and tests hand-replayed markers+
    records into guest truth, so a window the agent
    originated live was absent guest-side and the
    host click intent on it refused/drained away
    against truth that never saw its own window.
    Whole origination pre-validates against a scratch
    copy of guest truth (snapshot precedent) before
    any frame: a record guest truth would refuse
    (duplicate window, stale remove, svc89/svc90
    unwired) refuses here, nothing sent, lsn exact.
    Guest truth applies only after the host ack, at
    the originator lsn the ack echoed, so both
    truths carry identical epoch/lsn. Transport
    refusal leaves guest truth untouched (agent
    snapshot limit unchanged: earlier snapshot
    records may have landed host-side). Originating
    over an unsent repaint refuses repaint-unsent,
    same as step -- never reorder truth past an
    unpainted flip. Launch wiring is joined at
    construction too: svc89/svc90 origination
    pre-validates against guest truth and the agent
    snapshot scratch separately, so an agent wired
    with launch_apps/launch_session_id over an
    unwired guest truth (or the reverse) dead-ended
    every route/sync record launch/sync-unbound
    pre-send even with the host consumer wired
    exact -- construction now refuses that drift
    whole (normalized catalog + session compared,
    bad agent catalog refuses at wire time);
    both-unwired stays honest unbound, route/sync
    records still refuse pre-send, nothing faked.
    Returns (applied, repaint_records), applied a list
    of (kind, id, apply_result) in drain order; empty
    drain is ([], []), nothing sent."""
    established = False
    def __init__(self, agent, intents):
        if agent.session != intents.session:
            raise ValueError("apply loop session drift")
        if intents.bound != agent.bound:
            raise ValueError("apply loop bound drift")
        # Launch wiring drift: normalize the agent's raw
        # catalog through the consumer's exact rules and
        # compare against guest truth's wiring whole.
        wired = HostSeatConsumer(
            agent.session,
            launch_apps=agent.launch_apps,
            launch_session_id=agent.launch_session_id)
        if wired.launch_apps != intents.truth.launch_apps \
                or wired.launch_session_id \
                != intents.truth.launch_session_id:
            raise ValueError("apply loop launch drift")
        self.agent, self.intents = agent, intents
        self.unsent = []
    def _apply_one(self, kind, ident):
        t = self.intents.truth
        if kind == "focus":
            return t.apply_focus(ident), [f"focus|{ident}"]
        if kind == "minimize":
            return t.apply_minimize(ident), \
                [f"minimize|{ident}"]
        if kind == "restore":
            return t.apply_restore(ident), \
                [f"restore|{ident}"]
        if kind == "maximize":
            return t.apply_maximize(ident), \
                [f"maximize|{ident}"]
        if kind == "task-restore":
            w = t.wins.get(ident, {})
            was = (w.get("minimized"), w.get("maximized"))
            result = t.apply_task_restore(ident)
            records = []
            if was[0]: records.append(f"restore|{ident}")
            if was[1]:
                records.append(f"unmaximize|{ident}")
            return result, records
        if kind == "dismiss":
            return t.apply_dismiss(ident), \
                [f"grab|{ident}|0"]
        if kind == "pin":
            order = t.apply_pin(ident)
            return order, [f"pin-add|{ident}|{order}"]
        if kind == "unpin":
            return t.apply_unpin(ident), \
                [f"pin-remove|{ident}"]
        if kind == "task-order":
            return t.apply_task_order(ident), \
                [f"task-order|{ident}"]
        if kind == "launch":
            return t.apply_launch(ident), []
        if kind == "jump":
            return t.apply_jump(ident), []
        if kind in ("tray", "tray-context",
                    "tray-dblclick", "tray-middleclick"):
            return t.apply_tray(kind, ident), []
        if kind == "start":
            return t.apply_start(ident), []
        if kind == "close":
            return t.apply_close(ident), []
        if kind == "toast-remove":
            return t.apply_toast_remove(ident), \
                [f"toast-remove|{ident}"]
        raise ValueError(f"unknown-intent {kind}")
    def _originate(self, sock, records, snapshot):
        if self.unsent:
            raise ValueError("repaint-unsent")
        # Pre-validate whole against guest truth copy
        # at the lsns the originator will assign.
        scratch = HostSeatConsumer(self.agent.session)
        scratch.__dict__.update(copy.deepcopy(
            self.intents.truth.__dict__))
        base = self.agent.originator.lsn
        for n, record in enumerate(records, 1):
            scratch.apply_payload(
                f"env|guest|{self.agent.epoch}|"
                f"{base + n}|{record}".encode())
        if snapshot:
            acks = self.agent.send_snapshot(
                sock, records[len(
                    self.agent.marker_records()):])
        else:
            acks = [self.agent.send_record(
                sock, records[0])]
        # Host acked; guest truth lands identical
        # epoch/lsn (scratch proved it cannot refuse).
        truth = self.intents.truth
        for n, record in enumerate(records, 1):
            truth.apply_payload(
                f"env|guest|{self.agent.epoch}|"
                f"{base + n}|{record}".encode())
        return acks
    def originate_snapshot(self, sock, records):
        records = list(records)
        for record in records:
            self.agent._check_record(record)
        return self._originate(
            sock, self.agent.marker_records() + records,
            snapshot=True)
    def originate(self, sock, record):
        self.agent._check_record(record)
        return self._originate(sock, [record],
                               snapshot=False)[0]
    def flush(self, sock):
        acks = []
        while self.unsent:
            acks.append(self.agent.send_record(
                sock, self.unsent[0]))
            self.unsent.pop(0)
        return acks
    def step(self, sock):
        if not self.agent.snapshot_sent:
            raise ValueError("markers-not-originated")
        if self.unsent:
            raise ValueError("repaint-unsent")
        pending = list(self.intents.pending)
        drained = self.intents.drain()
        if not drained:
            return [], []
        truth = self.intents.truth
        before = copy.deepcopy(truth.__dict__)
        try:
            applied, records = [], []
            for kind, ident in drained:
                result, repaint = self._apply_one(
                    kind, ident)
                applied.append((kind, ident, result))
                records += repaint
            # Whole-repaint pre-validation against
            # pre-apply truth (snapshot precedent):
            # a repaint the host grammar would refuse
            # refuses here, nothing sent.
            scratch = HostSeatConsumer(
                self.agent.session,
                launch_apps=self.agent.launch_apps,
                launch_session_id=
                    self.agent.launch_session_id)
            scratch.__dict__.update(
                copy.deepcopy(before))
            scratch.epoch, scratch.lsn = \
                self.agent.epoch, 0
            for lsn, record in enumerate(records, 1):
                scratch.apply_payload(
                    f"env|guest|{self.agent.epoch}|"
                    f"{lsn}|{record}".encode())
        except BaseException:
            truth.__dict__.clear()
            truth.__dict__.update(before)
            self.intents.pending = pending
            raise
        self.unsent = list(records)
        self.flush(sock)
        return applied, records

class HostSeatIntentDispatch:
    """Host click dispatch: shell sink -> vsock intent
    originator -> guest arm, one call (membrane,
    established=false).

    Previously the host face's click sink
    (shell_bridge.sink) emitted svc86 intent lines
    nobody sent on the vsock seat: sink_to_seat sends
    them over the vmci svc86 stream only, and its
    translation drops the drag-reorder task-order|
    line whole ('task-order seat sends no click'), so
    host intents on this seat were hand-fed
    env|host records in tests and a host drag never
    crossed to the guest arm that consumes task-order
    and repaints it. dispatch(sock, state_text,
    click_record) is the joined hop with the pieces
    as-is: sink() routes/revalidates under the armed
    tuple (stale/broken/binding refusal returns the
    sink lines, nothing sent), emitted svc86 lines
    translate with sink_to_seat's exact prefix table
    plus task-order| forwarded as-is (the vsock guest
    consumer's verb; the vmci path still sends none,
    labelled difference), and each record crosses via
    HostSeatIntentOriginator env|host framing, ack
    validated per record. An svc86 line outside the
    table refuses unknown-sink-intent whole before
    any send -- a future sink verb must not silently
    drop. Open-file guest launch joins too: sink
    emits assoc + svc89 lines but no svc86 launch
    line, so records() derives launch|<id>|guest
    from the agreeing pair (host side stays host,
    file path stays host-side labelled, drifted
    pair refuses whole). No intent (linux click,
    asleep start, host launch) sends nothing and
    returns records=[].
    Guest refusal mid-send (show-desktop multi-record)
    propagates: earlier records really landed and
    acked, originator lsn is the landed count, never
    a partial-success claim. Construction refuses a
    guest-origin originator (env|guest intents would
    refuse guest-side whole). Returns (sink_lines,
    records_sent).
    KWin script execution (2026-12-25 weave): a linux
    task-button click / task-menu action / alt-tab /
    toast-click / show-desktop expands in sink() to a
    kwin-<action>-script marker + script body pair,
    but records() dropped both lines whole and no
    executor existed anywhere in tree, so the host
    half of the one taskbar dead-ended: guest clicks
    crossed, linux clicks silently did nothing and
    pressed/focus paint never flipped host-side.
    kwin=executor joins it: script pairs are
    validated whole before any effect (marker known,
    body exactly a weston_nest template instantiated
    with a sanitized linux id -- a drifted body
    refuses kwin-script-drift, never handed to an
    executor), then guest sends and script executions
    run in sink line order (show-desktop mixes both;
    assoc-derived launch still last, records() exact).
    Scripts present with no executor wired refuse
    kwin-unbound whole before any send -- the silent
    drop is gone, fail closed. Executor refusal
    mid-way propagates with earlier effects landed
    (guest-refusal precedent, labelled). The executor
    is a wired callable only (real host: KWin
    scripting loadScript/run over D-Bus); no KWin
    run is claimed here."""
    established = False
    _PREFIX = (
        ("svc86-click|", "click|"),
        ("svc86 tray-click|", "tray-click|"),
        ("svc86 tray-context|", "tray-context|"),
        ("svc86 tray-dblclick|", "tray-dblclick|"),
        ("svc86 tray-middleclick|", "tray-middleclick|"),
        ("svc86 task-restore|", "task-restore|"),
        ("svc86 task-minimize|", "task-minimize|"),
        ("svc86 task-maximize|", "task-maximize|"),
        ("svc86 task-close|", "task-close|"),
        ("svc86 dismiss|", "dismiss|"),
        ("svc86 launch|", "launch|"),
        ("svc86 pin|", "pin|"),
        ("svc86 unpin|", "unpin|"),
        ("svc86 jump|", "jump|"))
    _KWIN = ("kwin-raise-script", "kwin-minimize-script",
             "kwin-maximize-script", "kwin-restore-script",
             "kwin-close-script")
    def __init__(self, originator, kwin=None):
        if getattr(originator, "ORIGIN", None) != "host":
            raise ValueError("dispatch origin not host")
        if kwin is not None and not callable(kwin):
            raise ValueError("dispatch kwin drift")
        self.originator = originator
        self.kwin = kwin
    @classmethod
    def kwin_scripts(cls, lines, weston_nest):
        """Validated (marker, body) pairs in line order.

        Body must be exactly the marker's weston_nest
        template instantiated with one sanitized linux
        id (linux_id shape: id chars only, <=57, never
        empty) -- anything else is drift and refuses
        whole, so an executor only ever runs script
        text this tree generated from painted truth."""
        templates = {
            "kwin-raise-script":
                weston_nest.KWIN_RAISE_SCRIPT,
            "kwin-minimize-script":
                weston_nest.KWIN_MINIMIZE_SCRIPT,
            "kwin-maximize-script":
                weston_nest.KWIN_MAXIMIZE_SCRIPT,
            "kwin-restore-script":
                weston_nest.KWIN_RESTORE_SCRIPT,
            "kwin-close-script":
                weston_nest.KWIN_CLOSE_SCRIPT}
        out = []
        for i, line in enumerate(lines):
            if line not in cls._KWIN:
                if line.startswith("kwin-") \
                        and line.endswith("-script"):
                    raise ValueError(
                        f"kwin-script-drift {line}")
                continue
            body = lines[i + 1] if i + 1 < len(lines) \
                else None
            head, _, tail = templates[line].partition("%s")
            ident = body[len(head):len(body) - len(tail)] \
                if isinstance(body, str) \
                and body.startswith(head) \
                and body.endswith(tail) \
                and len(body) >= len(head) + len(tail) \
                else None
            if not ident or len(ident) > 57 \
                    or weston_nest.ID_RE.search(ident):
                raise ValueError(
                    f"kwin-script-drift {line}")
            out.append((line, body))
        return out
    @classmethod
    def records(cls, lines):
        out = []
        for line in lines:
            hit = next(
                (verb + line[len(prefix):]
                 for prefix, verb in cls._PREFIX
                 if line.startswith(prefix)), None)
            if hit is not None:
                out.append(hit)
            elif line.startswith("task-order|") \
                    or line.startswith("toast-remove|"):
                # task-order drag and toast dismiss/
                # click-remove seat lines cross as-is
                # (vsock guest consumer verbs; the vmci
                # path persists toast-remove host-side
                # only, labelled difference).
                out.append(line)
            elif line.startswith("svc86"):
                raise ValueError(
                    f"unknown-sink-intent {line}")
        # Open-file (assoc) guest launch: sink resolves
        # the painted assoc truth + svc89 side decision
        # but, unlike a Start launch click, emits no
        # svc86 launch line, so a guest-side double-click
        # dead-ended here sending nothing, records=[]
        # indistinguishable from a host launch. The
        # assoc + svc89 pair is the intent: ids must
        # agree exact, side guest crosses as the
        # existing launch|<id>|guest verb (guest apply
        # re-checks catalog truth whole), side host
        # stays host (argv carries --file host-side).
        # The file path itself has no guest verb field
        # yet and stays on the sink file| line, labelled
        # limit (jump target precedent: key crosses,
        # target never does). A malformed/drifted pair
        # refuses whole before any send.
        assoc = [l for l in lines
                 if l.startswith("assoc|")]
        if assoc:
            svc89 = [l for l in lines
                     if l.startswith("svc89 launch|")]
            ok = len(assoc) == 1 and len(svc89) == 1 \
                and assoc[0].endswith(
                    " established=false") \
                and svc89[0].endswith(
                    " established=false")
            af = assoc[0][:-len(" established=false")] \
                .split("|") if ok else []
            lf = svc89[0][:-len(" established=false")] \
                .split("|") if ok else []
            if len(af) != 4 or len(lf) != 8 \
                    or af[2] != lf[1] \
                    or lf[2] not in ("guest", "host"):
                raise ValueError(
                    "unknown-sink-intent %s" % assoc[0])
            if lf[2] == "guest" and \
                    f"launch|{lf[1]}|guest" not in out:
                out.append(f"launch|{lf[1]}|guest")
        for record in out:
            if not record or record == "snapshot" \
                    or record == "env" \
                    or record.startswith("env|") \
                    or len(record) > SEAT_MAX_RECORD \
                    or not all(0x20 <= ord(c) <= 0x7e
                               for c in record):
                raise ValueError("seat record shape")
        return out
    def dispatch(self, sock, state_text, click_record,
                 session=None, armed=None):
        # Glue plasma-shell sink as-is; sibling import
        # shape mirrors HostSeatPresenter.publish.
        here = os.path.dirname(os.path.abspath(__file__))
        plasma = os.path.join(here, "..", "plasma-shell")
        if plasma not in sys.path:
            sys.path.insert(0, plasma)
        import shell_bridge
        lines = shell_bridge.sink(
            state_text, click_record, session=session,
            armed=armed)
        if lines and lines[0].startswith("refused"):
            return lines, []
        records = self.records(lines)
        scripts = self.kwin_scripts(
            lines, shell_bridge.weston_nest)
        if scripts and self.kwin is None:
            raise ValueError("refused kwin-unbound")
        # Effects in sink line order: guest record sends
        # and KWin script executions interleaved as
        # sink emitted them (show-desktop mixes both,
        # toast-click raises then removes). The
        # assoc-derived launch has no sink line and
        # stays last, records() exact.
        actions, ran = [], 0
        for line in lines:
            if line in self._KWIN:
                actions.append(("kwin", scripts[ran][1]))
                ran += 1
                continue
            hit = next(
                (verb + line[len(prefix):]
                 for prefix, verb in self._PREFIX
                 if line.startswith(prefix)), None)
            if hit is None and (
                    line.startswith("task-order|")
                    or line.startswith("toast-remove|")):
                hit = line
            if hit is not None:
                actions.append(("guest", hit))
        guest = [r for kind, r in actions
                 if kind == "guest"]
        if records[:len(guest)] != guest:
            raise ValueError("dispatch order drift")
        actions += [("guest", r)
                    for r in records[len(guest):]]
        for kind, payload in actions:
            if kind == "kwin":
                self.kwin(payload)
            else:
                self.originator.send(sock, payload)
        return lines, records

class HostSeatPresenter:
    """Host presenter publish from seat truth (membrane,
    established=false).

    Previously every paint of vsock truth hand-assembled
    shell_bridge.build_state arguments in tests: awake
    hardcoded True, catalog injected presenter-side,
    armed tuple hand-copied -- so the Olive face could
    paint an awake/catalog/binding claim the guest
    never originated, and nothing published consumer
    truth to the state file the shell actually reads.
    publish(path) derives every input from the
    HostSeatConsumer the guest shell agent fed:
    guest_records() (wins/focus/task-order/pins/tray
    markers/toasts/jumps/route badges), catalog_records()
    unioned with host catalog lines presenter-side
    (catalog.merge unions sides, conflict refuses
    whole), assoc_records(), and guest_awake truth
    (default asleep, never a host-injected awake).
    armed is the svc82 bound tuple (validated with
    GuestShellAgent's exact rules) or None for the
    honest unbound label; the build_state binding gate
    refuses marker mismatch whole. No epoch landed yet
    refuses no-seat-truth -- an empty bar painted from
    no guest truth would fake the guest face; host-only
    paint stays shell_bridge.write_state direct.
    Publish is shell_bridge.write_state atomic: any
    refusal leaves the old state file untouched exact.
    Focus/taskbar sync is the painted truth itself:
    task_buttons pressed = consumer focused window,
    task-order = guest-applied order. Returns the
    published state text.
    svc90 sync truth joins the watcher here too:
    sync_intents() runs the consumer's agreed
    sync_records() through shell_bridge.
    validate_capture_events exact (profile_overlay
    parse + merged host/guest catalog profile/save
    agreement + bound launch session), returning the
    parsed intents the host overlay watcher consumes
    -- previously sync truth dead-ended in the
    consumer (sync_records re-emitted 'for the host
    watcher', watch_tick only ever validated
    file-fed capture events, publish never looked),
    so an app-remove or profile/save re-add after
    the capture left stale sync counts the next
    publish painted over whole. publish() validates
    sync whole before write_state: stale/drifted
    sync refuses, old state file untouched exact,
    live-loop rollback keeps the records retryable.
    sync_watch() is the watcher hop those counts
    gate: previously sync_intents() validated and
    publish refused stale, but nothing ran the
    profile_overlay watcher under seat truth, so a
    validated guest-to-host save change never
    swapped back and the counts were paint-adjacent
    agreement nobody acted on. sync_watch(host_root,
    guest_root, baseline_path) revalidates intents
    whole (stale/drift refuses, nothing copied),
    dry-plans via profile_overlay.watch_once as-is,
    and refuses whole -- copy nothing, baseline
    untouched -- on conflict or when the plan counts
    differ from the summed intent counts (files moved
    since capture, or sync already swapped back and
    no fresh capture landed: never copy on stale
    counts, never re-copy agreement). Counts exact
    applies watch_once for real (its preflight
    rehash + atomic copies + baseline persist exact)
    and returns (intents, plan). No sync truth
    refuses sync-watch-unbound: an unclaimed profile
    tree is never swapped on paint alone. Dry-plan
    then apply is two watcher passes; a file moving
    between them is caught by apply preflight hash
    refusal, not silently copied. Membrane:
    container dirs, established=false.
    Puller truth joins paint the same way svc90 sync
    did: previously FedoraCachePuller truth dead-ended
    in the puller (README Next, no consumer anywhere),
    so a stale interop cache painted over whole and a
    pulled change never repainted until some unrelated
    guest record landed. puller= wires it in as a
    paint gate + repaint trigger, exact: session must
    match the consumer session, no epoch adopted
    refuses puller-unbound, stale (resync pending)
    refuses puller-stale whole before write_state,
    old state file untouched. puller_signature() is
    (epoch, applied, sorted truth items) -- the live
    loop remembers it with the painted inputs, so a
    pulled delta/tombstone/snapshot repaints on the
    idle step and identical truth idles exact. Cache
    values themselves are not painted: no cache-key
    paint grammar exists in tree (keys are generic
    interop state), so none is invented here; the
    gate/trigger is the honest join, established=
    false. No puller keeps publish exact as before."""
    established = False
    def __init__(self, consumer, armed=None, puller=None):
        if armed is not None:
            sid, sess, profile = armed
            if not _valid_sid(sid) \
                    or not isinstance(sess, int) \
                    or isinstance(sess, bool) or sess < 1 \
                    or not isinstance(profile, str) \
                    or not profile or len(profile) > 128 \
                    or profile.strip() != profile \
                    or "|" in profile \
                    or not all(0x20 <= ord(c) <= 0x7e
                               for c in profile):
                raise ValueError("bad armed tuple")
            armed = (sid, sess, profile)
        if puller is not None and (
                getattr(puller, "session", None)
                != consumer.session
                or not isinstance(
                    getattr(puller, "truth", None), dict)
                or not isinstance(
                    getattr(puller, "epoch", None), int)
                or isinstance(
                    getattr(puller, "epoch", None), bool)
                or not isinstance(
                    getattr(puller, "applied", None), int)
                or isinstance(
                    getattr(puller, "applied", None), bool)
                or not isinstance(
                    getattr(puller, "stale", None), bool)):
            raise ValueError("puller session drift")
        self.consumer, self.armed = consumer, armed
        self.puller = puller
    def puller_signature(self):
        p = self.puller
        if p is None:
            return None
        if p.epoch < 1:
            raise ValueError("refused puller-unbound")
        if p.stale:
            raise ValueError("refused puller-stale")
        return (p.epoch, p.applied,
                tuple(sorted(p.truth.items())))
    def _shell_bridge(self):
        # Glue plasma-shell presenter as-is; sibling
        # import shape mirrors test_seat_vsock.
        here = os.path.dirname(os.path.abspath(__file__))
        plasma = os.path.join(here, "..", "plasma-shell")
        if plasma not in sys.path:
            sys.path.insert(0, plasma)
        import shell_bridge
        return shell_bridge
    def sync_intents(self, host_catalog_records=()):
        c = self.consumer
        records = c.sync_records()
        if not records:
            return []
        if c.launch_session_id is None:
            raise ValueError("sync-unbound")
        catalog_records = (list(host_catalog_records)
                           + c.catalog_records())
        if not catalog_records:
            # validate_capture_events skips the catalog
            # check on an empty catalog (file-fed shape);
            # seat sync naming no painted app is stale
            # whole, never a watcher intent.
            raise ValueError(
                "refused capture-mismatch %s"
                % records[0].split("|")[1])
        return self._shell_bridge().validate_capture_events(
            records, catalog_records,
            {"session_id": c.launch_session_id})
    def sync_plan(self, host_root, guest_root,
                  baseline_path,
                  host_catalog_records=()):
        # Dry half of sync_watch: intents + conflict +
        # exact count agreement, copies nothing. The
        # live loop plans before paint so a mismatch
        # refuses the whole step retryable.
        intents = self.sync_intents(host_catalog_records)
        if not intents:
            raise ValueError("refused sync-watch-unbound")
        here = os.path.dirname(os.path.abspath(__file__))
        overlay = os.path.join(here, "..",
                               "profile-overlay")
        if overlay not in sys.path:
            sys.path.insert(0, overlay)
        import profile_overlay
        plan, _ = profile_overlay.watch_once(
            host_root, guest_root, baseline_path,
            dry_run=True)
        if plan["conflicts"]:
            raise ValueError(
                "refused profile-conflict %s" % ",".join(
                    c["rel"] for c in plan["conflicts"]))
        claimed = {"host-to-guest": 0,
                   "guest-to-host": 0, "deletes": 0}
        for intent in intents:
            for key in claimed:
                claimed[key] += intent["counts"][key]
        actual = {"host-to-guest": 0,
                  "guest-to-host": 0, "deletes": 0}
        for action in plan["actions"]:
            actual["deletes" if action["op"].startswith(
                "delete") else action["op"]] += 1
        if actual != claimed:
            raise ValueError(
                "refused sync-count-mismatch "
                "claimed=%s actual=%s" % (claimed, actual))
        return intents, plan, profile_overlay
    def sync_watch(self, host_root, guest_root,
                   baseline_path,
                   host_catalog_records=()):
        intents, plan, profile_overlay = self.sync_plan(
            host_root, guest_root, baseline_path,
            host_catalog_records)
        plan, applied = profile_overlay.watch_once(
            host_root, guest_root, baseline_path)
        if not applied:
            raise ValueError("refused sync-watch-unapplied")
        return intents, plan
    def publish(self, path, kwin_windows=(),
                host_catalog_records=()):
        c = self.consumer
        if c.epoch < 1:
            raise ValueError("no-seat-truth")
        shell_bridge = self._shell_bridge()
        # Stale svc90 sync / stale puller truth refuse
        # whole before paint.
        self.sync_intents(host_catalog_records)
        self.puller_signature()
        return shell_bridge.write_state(
            path, c.guest_records(), list(kwin_windows),
            c.guest_awake,
            catalog_records=(list(host_catalog_records)
                             + c.catalog_records()),
            armed=self.armed,
            assoc_records=c.assoc_records())

class HostRingReader:
    """Host Fedora reader over IVSHMEM ring bytes. established=false.

    Live-ring semantics (2026-12-25 weave): a real IVSHMEM BAR is
    zero-filled past the last record, so an all-zero header at the
    read offset is "nothing written yet" (None, offset untouched,
    poll again) -- previously it raised bad-magic, so a host reader
    could never poll a live ring. A partial/nonzero header is torn
    or drift and still refuses whole, offset untouched. ring may be
    bytes (snapshot), bytearray, or mmap: mutable/mapped rings see
    records the guest writes after the reader is constructed, which
    a bytes snapshot never could. open() mmaps a device/file path
    read-only (the BAR2 device node on a real host, a regular file
    in container tests -- membrane, no real IVSHMEM claim).

    poll_seat(consumer) drains available KIND_SEAT records
    into HostSeatConsumer truth (previously read_next
    returned a tuple nobody applied, so guest seat truth
    the forwarder wrote to the ring never painted
    host-side). Offset commits only after the consumer
    accepts: a refused inner, a seq replay, or a session
    mismatch leaves offset and truth untouched, fail
    closed. Returns ack payloads in ring order; zero tail
    returns []. Ring is one-way, so acks stay host-side
    here -- the vsock ack path is the forwarder's,
    unchanged.
    Ring demux (2026-12-25 weave): the forwarder writes
    every forwarded frame to the one ring (cache push/
    pull kinds ride it beside seat, ring kinds [10,10,11]
    pinned in test_interop_cache), but poll_seat refused
    any non-seat kind whole -- one WSL cache push in the
    ring blocked seat paint forever, offset stuck on a
    record no consumer routed, and puller truth only ever
    synced over a separate vsock pull nobody joined to
    the loop. poll_seat(consumer, cache=, puller=) now
    routes each kind to its truth: KIND_SEAT as before;
    KIND_CACHE_PUSH into a host cache mirror (the
    GuestInteropCache shape, push grammar exact, seq
    replay refuses per kind family -- seat/cache/pull
    originators keep independent seq counters) and then
    syncs the puller from the mirror delta
    (epoch=adopted since=applied served exact), so a
    ring push repaints through the puller signature the
    live loop already remembers; KIND_CACHE_PULL is the
    puller's own request echoed on the ring, grammar
    validated (epoch/since shape) and routed with no
    truth to apply, never silently dropped. A cache
    push with no mirror wired, or any other kind,
    refuses ring-kind-unrouted whole, offset
    untouched. Puller unbound/stale refuses
    before the mirror push lands; mirror epoch drift
    from the puller's adopted epoch marks the puller
    stale (paint gate then refuses whole) and refuses
    the record with mirror and offset rolled back, so
    the same push retries after the operator resync
    decision -- resync stays a decision, never silent.
    Interop routing (2026-12-25 weave): the forwarder
    writes KIND_INTEROP_CALL to the same ring (WSL
    interop calls become host calls), but poll_seat
    refused it unrouted whole -- one WSL interop call
    in the ring blocked seat paint forever, offset
    stuck on a call no host handler ever executed.
    poll_seat(..., interop=handler) routes it: seq
    replay refuses per kind family before the handler
    runs, handler(payload) executes the host call and
    its bytes result (<= MAX_PAYLOAD, else result
    drift refuses) joins the returned reply payloads
    in ring order beside seat acks, offset commits
    only after the handler returns. No handler wired
    refuses ring-kind-unrouted kind=1 exact as before;
    a non-callable handler refuses before any record
    is consumed. Handler refusal propagates with
    offset untouched, so the same call retries -- a
    handler that acted then raised re-executes on
    retry (at-least-once, labelled; handlers must be
    idempotent). The result stays host-side here: the
    ring is one-way, the WSL reply remains the
    forwarder's vsock result, no return ring claimed.
    Epoch-restart seq (2026-12-25 weave): a guest
    restart is a new shell agent at a newer epoch with
    its seq counter reset, and a cache epoch bump from
    a restarted WSL client resets that seq too, but
    poll_seat compared seq against the dead epoch's
    high-water mark whole -- the restarted snapshot
    refused ring seat seq replay at its first marker
    and every later record blocked behind it, host
    painting the dead epoch forever (consumer epoch
    reset never reached). Seq replay is now per
    epoch for seat and cache-push: newer envelope/
    header epoch routes with its reset seq, same
    epoch seq must strictly increase, older seat
    epoch refuses stale exact, epoch advances only
    on commit so drift/publish refusals retry under
    the same bypass (live-loop rollback restores the
    epoch marks with offset/seq). Stream feed_bytes/
    serve_one carry the same per-epoch rule. Interop
    payloads name no epoch, so a restarted interop
    client must rotate session -- labelled limit."""
    established = False
    def __init__(self, session, ring):
        self.session, self.ring, self.offset = session, ring, 0
        self._file = None
        self.last_seat_seq = 0
        self.last_cache_seq = 0
        self.last_interop_seq = 0
        self.last_seat_epoch = 0
        self.last_cache_epoch = 0
    @classmethod
    def open(cls, session, path):
        f = open(path, "r+b")
        try:
            ring = mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ)
        except BaseException:
            f.close(); raise
        reader = cls(session, ring)
        reader._file = f
        return reader
    def close(self):
        if isinstance(self.ring, mmap.mmap): self.ring.close()
        if self._file is not None: self._file.close(); self._file = None
    def __enter__(self): return self
    def __exit__(self, *exc): self.close()
    def _peek(self):
        tail = bytes(self.ring[self.offset:self.offset + HDR.size])
        if not any(tail): return None  # unwritten zero tail / exact end
        if len(tail) < HDR.size: raise ValueError("torn ring record")
        plen = HDR.unpack(tail)[5]
        if plen > MAX_PAYLOAD: raise ValueError("torn ring record")
        end = self.offset + HDR.size + plen + 4
        if end > len(self.ring): raise ValueError("torn ring record")
        kind, session, seq, payload = decode(bytes(self.ring[self.offset:end]))
        if session != self.session: raise ValueError("session drift")
        return kind, seq, payload, end
    def read_next(self):
        got = self._peek()
        if got is None: return None
        kind, seq, payload, end = got
        self.offset = end
        return kind, seq, payload
    def poll_seat(self, consumer, cache=None, puller=None,
                  interop=None):
        if consumer.session != self.session:
            raise ValueError("ring seat session drift")
        if puller is not None and puller.session != self.session:
            raise ValueError("ring puller session drift")
        if interop is not None and not callable(interop):
            raise ValueError("ring interop handler drift")
        acks = []
        while True:
            got = self._peek()
            if got is None: return acks
            kind, seq, payload, end = got
            if kind == KIND_SEAT:
                # Guest restart = new agent, newer epoch,
                # seq counter resets with it: seq replay
                # is per epoch, else the restarted
                # snapshot refuses whole forever and the
                # host paints the dead epoch. Older epoch
                # refuses stale before apply; malformed
                # envelope falls to the consumer refusal.
                ep = _env_epoch(payload)
                if ep is not None \
                        and ep < self.last_seat_epoch:
                    raise ValueError("ring seat epoch stale")
                if seq < 1 or (seq <= self.last_seat_seq
                        and not (ep is not None
                                 and ep > self.last_seat_epoch)):
                    raise ValueError("ring seat seq replay")
                ack = consumer.apply_payload(payload)
                self.offset, self.last_seat_seq = end, seq
                if ep is not None:
                    self.last_seat_epoch = ep
                acks.append(ack)
            elif kind == KIND_CACHE_PUSH:
                if cache is None:
                    raise ValueError(
                        "ring-kind-unrouted cache-push")
                # Cache epoch bump from a restarted WSL
                # client resets its seq counter too:
                # replay is per cache epoch, else the
                # resync-adopted retry still refuses seq
                # replay whole forever. Epoch advances
                # only on commit below, so an epoch-drift
                # refusal retries under the same bypass.
                m = _re.match(rb"epoch=([0-9]+) ", payload)
                cep = int(m.group(1)) if m else None
                if seq < 1 or (seq <= self.last_cache_seq
                        and not (cep is not None
                                 and cep > self.last_cache_epoch)):
                    raise ValueError("ring cache seq replay")
                if puller is not None:
                    if puller.epoch < 1:
                        raise ValueError("ring puller unbound")
                    if puller.stale:
                        raise ValueError("ring puller stale")
                # Mirror push + puller sync atomic per
                # record: any refusal restores the mirror
                # whole, offset untouched, same push
                # retries. Puller stale marking on epoch
                # drift stands (its truth), puller rows
                # untouched (apply_served atomic).
                mirror = copy.deepcopy(cache.__dict__)
                try:
                    cache.push(payload)
                    if puller is not None:
                        if cache.epoch != puller.epoch:
                            puller.begin_resync()
                            raise ValueError(
                                "ring cache epoch drift")
                        puller.apply_served(cache.pull(
                            f"epoch={puller.epoch} "
                            f"since={puller.applied}\n"
                            .encode()))
                except BaseException:
                    cache.__dict__.clear()
                    cache.__dict__.update(mirror)
                    raise
                self.offset, self.last_cache_seq = end, seq
                if cep is not None:
                    self.last_cache_epoch = cep
            elif kind == KIND_CACHE_PULL:
                # Own pull request echoed on the ring:
                # grammar exact (GuestInteropCache.pull
                # header shape), no truth rides it.
                try: text = payload.decode("ascii")
                except UnicodeDecodeError:
                    raise ValueError("ring pull grammar")
                if not _re.fullmatch(
                        r"epoch=([0-9]+) since=([0-9]+)\n?",
                        text):
                    raise ValueError("ring pull grammar")
                self.offset = end
            elif kind == KIND_INTEROP_CALL:
                if interop is None:
                    raise ValueError(
                        f"ring-kind-unrouted kind={kind}")
                if seq <= self.last_interop_seq:
                    raise ValueError(
                        "ring interop seq replay")
                # Host call executes here; refusal or a
                # drifted result leaves offset/seq
                # untouched, same call retries whole
                # (at-least-once, see class doc).
                result = interop(payload)
                if not isinstance(result,
                                  (bytes, bytearray)) \
                        or len(result) > MAX_PAYLOAD:
                    raise ValueError(
                        "ring interop result drift")
                self.offset = end
                self.last_interop_seq = seq
                acks.append(bytes(result))
            else:
                raise ValueError(
                    f"ring-kind-unrouted kind={kind}")

class HostSeatLiveLoop:
    """Live publish loop: ring -> consumer -> presenter
    -> shell state file, one step (membrane,
    established=false).

    Previously poll_seat and publish were separate
    pieces nobody joined: hand-joining them in the
    obvious order advanced ring offset and consumer
    truth, then a publish refusal (armed mismatch,
    catalog conflict) left the state file untouched
    with the records already consumed -- retry poll
    returned [] and the guest truth never painted.
    step(path) is the joined hop with the pieces
    as-is: poll_seat drains available KIND_SEAT ring
    records into the presenter's consumer, publish
    derives the state file from that truth, and any
    refusal anywhere in the step (refused inner or
    non-seat kind mid-drain, seq replay, session
    drift, publish gate) rolls consumer truth and
    ring offset/seq back whole, state file untouched
    exact (write_state atomic), so the same records
    retry after the cause is fixed -- never a
    half-landed epoch, never consumed-but-unpainted
    truth. Zero tail with truth already painted is
    an idle step ([], None), file not rewritten; a
    first step over pre-polled truth (epoch landed,
    nothing published yet) publishes catch-up once;
    no epoch yet idles instead of painting an empty
    guest face. run(path, max_steps) is the bounded
    poll loop over step (interval seconds between
    steps); unbounded service hosting is the real
    host daemon's, not claimed here. Returns
    (acks, published_text_or_None) per step.
    sync_roots=(host_root, guest_root, baseline)
    joins the svc90 swap-back into the loop
    (previously sync_watch was manual-only, so a
    live loop painted validated sync counts forever
    and the guest save never swapped back): a sync
    signature not yet swapped dry-plans whole
    before paint (conflict/count mismatch refuses
    the step, truth/offset/file rollback exact,
    retryable), publish paints, then sync_watch
    copies under the same counts; an apply refusal
    after paint restores the prior state file exact
    and rolls truth back. A swapped signature never
    re-copies or stale-refuses on idle steps; a
    fresh capture (new signature) swaps again. No
    sync_roots keeps the paint-only loop exact.
    Host-side step inputs are truth too: previously
    an idle step (no guest records) returned before
    looking at kwin_windows/host_catalog_records/
    path, so a host window gaining focus, a host
    catalog change, or a new state path dead-ended
    until the next guest record happened to land --
    taskbar pressed/catalog painted stale host truth
    meanwhile. The loop now remembers the exact
    inputs it last painted (path + KWin windows +
    host catalog, deep-copied) and the sync roots it
    last swapped under: changed inputs repaint on
    the idle step, changed sync roots re-run the
    swap-back under the same svc90 signature, and
    identical inputs still idle exact, file not
    rewritten. Any refusal rolls the remembered
    inputs/roots back with truth/offset/file, so
    the changed inputs retry whole. No epoch yet
    still idles: host inputs alone never paint a
    guest face. The presenter's puller signature
    rides the remembered inputs the same way: a
    pulled cache change repaints on the idle step,
    and a puller gone stale refuses the step whole
    (consumer/ring/file rollback exact, retryable
    after resync) instead of idling over stale
    interop truth.
    cache= joins the ring demux into the step: the
    host cache mirror + presenter puller route ring
    cache-push/pull frames beside seat records (see
    HostRingReader demux), so an interleaved WSL push
    syncs puller truth and repaints instead of
    blocking seat paint whole. Mirror and cache seq
    roll back with consumer/offset/file on any step
    refusal (puller rows already synced stay synced;
    retry replays the push into the rolled-back
    mirror and the puller sync is header-only exact).
    No cache wired keeps the seat-only loop exact --
    a ring cache push then refuses unrouted whole.
    click(dispatch, sock, click_record) joins the
    host click path to the painted truth: previously
    HostSeatIntentDispatch.dispatch took state_text
    and armed hand-fed by the caller, so a click
    could route against a stale state snapshot or a
    binding tuple the presenter never painted under
    -- focus/taskbar intent crossing on truth nobody
    was looking at. The loop now remembers the exact
    text it last published (rolled back with the
    step on refusal) and click routes only against
    that text, under presenter.armed, with the
    dispatch originator session tied to the consumer
    session and the puller gate applied (stale
    interop truth refuses the click whole, nothing
    sent). No paint yet refuses click-unpainted: a
    click against a bar that never painted guest
    truth would fake the guest face. Sink refusal
    lines and the no-intent empty send pass through
    exact; guest apply + repaint stay the apply
    loop / next step, unchanged.
    present_frame(sock, out_path) joins the frame/
    input presenter the same way: previously
    shell_bridge.presenter_loop took hwnd and armed
    hand-fed by the caller and nothing joined it to
    seat truth, so the host could paint/input a
    surface no painted window named, under a binding
    the presenter never painted under, while the
    focused guest window's frame dead-ended. The
    hwnd now derives from the consumer's sole
    focused window (canonical hwnd:<decimal> only,
    linux/unfocused/asleep/minimized refuse whole
    before any svc87 traffic), armed is
    presenter.armed (unbound refuses frame-unbound,
    never the seat-fetched fallback), the puller
    gate applies as paint/click, and a svc87
    snapshot pre-check must name that hwnd with
    rail_surface equal to the focused window's
    surface truth or frame-surface-drift refuses
    before any pull -- presenter_loop then runs
    as-is (seq repaint, scripted pointer/key/wheel
    files, refusal counting exact). hwnd is fixed
    at call time; a focus flip mid-ticks is the
    next call's truth, and rail drift between the
    pre-check and a tick is presenter_loop's own
    snapshot gate, labelled limits.
    interop= joins the ring interop routing into the
    step (see HostRingReader): a WSL interop call in
    the ring executes the host handler during the
    poll and its result rides the step acks beside
    seat acks, instead of refusing the step whole and
    blocking seat paint. An interop-only step before
    any seat epoch returns (results, None) -- the host
    call really ran, no guest face is painted from no
    seat truth. Interop seq rolls back with offset on
    any step refusal; a handler that already acted
    re-executes on retry (at-least-once, labelled).
    No handler wired keeps the seat/cache loop exact
    -- a ring interop call then refuses unrouted.
    kwin= joins the real host KWin executor into
    click() (2026-12-25 weave): previously the loop
    took a hand-built dispatch, so a linux task click
    on painted truth refused kwin-unbound unless the
    caller remembered kwin=executor -- the vmci CLI
    path wires shell_bridge.make_kwin_executor, this
    live-loop path had no such construction anywhere,
    so the host half of the one taskbar dead-ended
    here. kwin=None (default) lazily builds that same
    real executor (loadScript/run/unloadScript over
    the session bus, fail closed) and lends it to a
    dispatch with no executor of its own for the one
    click (dispatch.kwin restored exact after, even
    on refusal); an explicit dispatch kwin= wins
    exact, kwin=callable is used as-is, kwin=False
    is the explicit unbound shape (linux click
    refuses kwin-unbound before any send, as
    before), anything else refuses construction
    drift. Executor RuntimeError (no session bus,
    D-Bus failure, unload not true) refuses
    kwin-executor with the plain reason, nothing
    claimed landed beyond earlier sink-order effects
    (dispatch precedent); ValueError refusal passes
    through exact. Membrane: executor not run
    against live KWin in container (no session
    bus), established=false."""
    established = False
    def __init__(self, reader, presenter, cache=None,
                 interop=None, kwin=None):
        if reader.session != presenter.consumer.session:
            raise ValueError("live loop session drift")
        if cache is not None and (
                not callable(getattr(cache, "push", None))
                or not callable(getattr(cache, "pull", None))
                or not isinstance(
                    getattr(cache, "epoch", None), int)
                or isinstance(
                    getattr(cache, "epoch", None), bool)
                or not isinstance(
                    getattr(cache, "head", None), int)
                or isinstance(
                    getattr(cache, "head", None), bool)
                or not isinstance(
                    getattr(cache, "rows", None), dict)):
            raise ValueError("live loop cache drift")
        if interop is not None and not callable(interop):
            raise ValueError("live loop interop drift")
        if kwin is not None and kwin is not False \
                and not callable(kwin):
            raise ValueError("live loop kwin drift")
        self.reader, self.presenter = reader, presenter
        self.cache = cache
        self.interop = interop
        self.kwin = kwin
        self._kwin_executor = None
        self.published = False
        self.synced = None
        self.synced_roots = None
        self.painted = None
        self.text = None
    def click(self, dispatch, sock, click_record):
        if not self.published or self.text is None:
            raise ValueError("refused click-unpainted")
        originator = getattr(dispatch, "originator", None)
        if getattr(originator, "session", None) \
                != self.presenter.consumer.session:
            raise ValueError("refused click-session-drift")
        # Stale/unbound puller truth refuses the click
        # whole before any send, same gate as paint.
        self.presenter.puller_signature()
        lent = False
        if getattr(dispatch, "kwin", None) is None \
                and self.kwin is not False:
            if self.kwin is not None:
                executor = self.kwin
            else:
                if self._kwin_executor is None:
                    self._kwin_executor = \
                        self.presenter._shell_bridge() \
                        .make_kwin_executor()
                executor = self._kwin_executor
            dispatch.kwin = executor
            lent = True
        try:
            return dispatch.dispatch(
                sock, self.text, click_record,
                armed=self.presenter.armed)
        except RuntimeError as e:
            raise ValueError(
                "refused kwin-executor %s" % e)
        finally:
            if lent:
                dispatch.kwin = None
    def present_frame(self, sock, out_path, ticks=1,
                      interval=0.0, pointer_file=None,
                      key_file=None, wheel_file=None):
        if not self.published or self.text is None:
            raise ValueError("refused frame-unpainted")
        if self.presenter.armed is None:
            raise ValueError("refused frame-unbound")
        # Stale/unbound puller truth refuses the frame
        # whole before any send, same gate as paint.
        self.presenter.puller_signature()
        consumer = self.presenter.consumer
        if not consumer.guest_awake:
            raise ValueError("refused frame-asleep")
        focused = consumer.focused_id()
        if focused is None:
            raise ValueError("refused frame-unfocused")
        win = consumer.wins[focused]
        if win["minimized"]:
            raise ValueError("refused frame-minimized")
        suffix = focused[len("hwnd:"):] \
            if focused.startswith("hwnd:") else ""
        if not suffix.isdigit() \
                or str(int(suffix)) != suffix \
                or not 1 <= int(suffix) \
                <= 0xffffffffffffffff:
            raise ValueError("refused frame-bad-hwnd")
        hwnd = int(suffix)
        shell_bridge = self.presenter._shell_bridge()
        # Rail agreement pre-check: the svc87 snapshot
        # must name this hwnd on the rail surface the
        # focused window truth carries, or the frame
        # is some other window's pixels.
        snap = shell_bridge.frame_surfaces_from_seat(
            sock, armed=self.presenter.armed)
        record = [s for s in snap["surfaces"]
                  if s["hwnd"] == hwnd]
        if len(record) != 1 or record[0]["rail_surface"] \
                != win["surface"]:
            raise ValueError("refused frame-surface-drift")
        return shell_bridge.presenter_loop(
            sock, hwnd, out_path, ticks=ticks,
            interval=interval,
            armed=self.presenter.armed,
            pointer_file=pointer_file,
            key_file=key_file, wheel_file=wheel_file)
    def step(self, path, kwin_windows=(),
             host_catalog_records=(), sync_roots=None):
        if sync_roots is not None and (
                not isinstance(sync_roots, (tuple, list))
                or len(sync_roots) != 3
                or not all(isinstance(r, str) and r
                           for r in sync_roots)):
            raise ValueError("bad sync roots")
        kwin_windows = list(kwin_windows)
        host_catalog_records = list(host_catalog_records)
        inputs = (path, copy.deepcopy(kwin_windows),
                  list(host_catalog_records))
        consumer = self.presenter.consumer
        truth = copy.deepcopy(consumer.__dict__)
        mirror = (copy.deepcopy(self.cache.__dict__)
                  if self.cache is not None else None)
        offset, seq = (self.reader.offset,
                       self.reader.last_seat_seq)
        cache_seq = self.reader.last_cache_seq
        interop_seq = self.reader.last_interop_seq
        seat_epoch = self.reader.last_seat_epoch
        cache_epoch = self.reader.last_cache_epoch
        published, synced = self.published, self.synced
        synced_roots, painted = (self.synced_roots,
                                 self.painted)
        text_before = self.text
        prior = None
        if os.path.exists(path):
            with open(path, "rb") as f: prior = f.read()
        try:
            # Puller gate first: stale/unbound refuses
            # before any ring record is consumed, and
            # its signature joins the painted inputs.
            inputs = inputs + (
                self.presenter.puller_signature(),)
            acks = self.reader.poll_seat(
                consumer, cache=self.cache,
                puller=self.presenter.puller,
                interop=self.interop)
            # Ring cache push synced puller truth during
            # the poll: remembered signature is the
            # post-poll truth, so the push repaints this
            # step and the next step idles exact.
            inputs = inputs[:-1] + (
                self.presenter.puller_signature(),)
            sig = (tuple(consumer.sync_records())
                   if sync_roots else None)
            need_sync = bool(sig) and (
                sig != self.synced
                or tuple(sync_roots) != self.synced_roots)
            if consumer.epoch < 1 and not need_sync:
                # No seat truth yet: acks can only be
                # interop results (seat acks land an
                # epoch). Host calls really ran; paint
                # no guest face from no seat truth.
                return acks, None
            if not acks and not need_sync and (
                    self.published
                    and inputs == self.painted):
                return [], None
            if need_sync:
                self.presenter.sync_plan(
                    *sync_roots,
                    host_catalog_records=
                    host_catalog_records)
            text = self.presenter.publish(
                path, kwin_windows=kwin_windows,
                host_catalog_records=host_catalog_records)
            if need_sync:
                self.presenter.sync_watch(
                    *sync_roots,
                    host_catalog_records=
                    host_catalog_records)
                self.synced = sig
                self.synced_roots = tuple(sync_roots)
        except BaseException:
            consumer.__dict__.clear()
            consumer.__dict__.update(truth)
            if mirror is not None:
                self.cache.__dict__.clear()
                self.cache.__dict__.update(mirror)
            self.reader.offset = offset
            self.reader.last_seat_seq = seq
            self.reader.last_cache_seq = cache_seq
            self.reader.last_interop_seq = interop_seq
            self.reader.last_seat_epoch = seat_epoch
            self.reader.last_cache_epoch = cache_epoch
            self.published, self.synced = published, synced
            self.synced_roots = synced_roots
            self.painted = painted
            self.text = text_before
            if prior is None:
                if os.path.exists(path): os.unlink(path)
            else:
                with open(path, "wb") as f: f.write(prior)
            raise
        self.published = True
        self.painted = inputs
        self.text = text
        return acks, text
    def run(self, path, max_steps, interval=0,
            kwin_windows=(), host_catalog_records=(),
            sync_roots=None):
        if not isinstance(max_steps, int) \
                or isinstance(max_steps, bool) \
                or max_steps < 1 or interval < 0:
            raise ValueError("bad live loop run")
        done = []
        for n in range(max_steps):
            if n and interval: time.sleep(interval)
            acks, text = self.step(
                path, kwin_windows=kwin_windows,
                host_catalog_records=host_catalog_records,
                sync_roots=sync_roots)
            if text is not None: done.append((acks, text))
        return done

if __name__ == "__main__":
    print(f"nested-wsl-bridge membrane established=false vsock=CID{VSOCK_CID_HOST}:{VSOCK_PORT} hv_guid={HV_GUID_TEMPLATE.format(port=VSOCK_PORT)}")
