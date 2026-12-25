#!/usr/bin/env python3
"""Fedora puller: kind-12 cache-served rows into host truth.
Happy path, stale/drift refusal whole+atomic, split/coalesced
stream delivery, e2e through guest forwarder+cache."""
import socket, threading
from nested_wsl_bridge import *

fails = passes = 0
def check(name, cond):
    global fails, passes
    if cond: passes += 1
    else: fails += 1; print(f"FAIL {name}")

def refused(fn):
    try: fn(); return False
    except ValueError: return True

# unit: adopt, pull request shape, apply, advance
p = FedoraCachePuller(session=7)
check("pull before adopt refuses", refused(p.pull_request))
check("apply before adopt refuses", refused(
    lambda: p.apply_served(b"epoch=1 head=0 established=false\n")))
p.adopt_epoch(1)
kind, sess, seq, body = decode(p.pull_request())
check("pull request kind11 since0", (kind, sess, body)
      == (KIND_CACHE_PULL, 7, b"epoch=1 since=0\n"))
check("apply rows", p.apply_served(
    b"epoch=1 head=2 established=false\n1\tclip/text\thello\n2\twin/title\tNew\n") == 2
    and p.truth == {"clip/text": (1, "hello"), "win/title": (2, "New")}
    and p.applied == 2)
check("header-only at applied ok", p.apply_served(
    b"epoch=1 head=2 established=false\n") == 0 and p.applied == 2)
check("gap head accepted", p.apply_served(
    b"epoch=1 head=10 established=false\n10\tfocus/id\t42\n") == 1
    and p.applied == 10)

# drift/stale refusals: truth + applied untouched each time
snap = (dict(p.truth), p.applied)
for name, payload in [
    ("stale epoch", b"epoch=0 head=11 established=false\n11\tk\tv\n"),
    ("newer epoch silent", b"epoch=2 head=1 established=false\n1\tk\tv\n"),
    ("head regression", b"epoch=1 head=9 established=false\n"),
    ("replay lsn", b"epoch=1 head=11 established=false\n10\tfocus/id\t43\n11\tk\tv\n"),
    ("lsn beyond head", b"epoch=1 head=11 established=false\n12\tk\tv\n"),
    ("head beyond rows ack", b"epoch=1 head=11 established=false\n"),
    ("head beyond last row", b"epoch=1 head=12 established=false\n11\tk\tv\n"),
    ("unsorted", b"epoch=1 head=12 established=false\n12\tb\tv\n11\ta\tv\n"),
    ("dup key", b"epoch=1 head=12 established=false\n11\tk\tv1\n12\tk\tv2\n"),
    ("bad key", b"epoch=1 head=11 established=false\n11\tbad key\tv\n"),
    ("established true", b"epoch=1 head=11 established=true\n11\tk\tv\n"),
    ("garbage header", b"hello\n"),
]:
    check(f"refuse {name}", refused(lambda pl=payload: p.apply_served(pl))
          and (p.truth, p.applied) == snap)
check("refused counted", p.refused >= 12)
check("established false", p.established is False)

# explicit resync: adopt newer epoch resets, stale adopt refuses
p.adopt_epoch(2)
check("adopt resets", p.truth == {} and p.applied == 0)
check("stale adopt refuses", refused(lambda: p.adopt_epoch(1)))
check("resync apply", p.apply_served(
    b"epoch=2 head=1 established=false\n1\twin/title\tFresh\n") == 1)

# stream: split frame dribbled, then coalesced pair in one chunk
p2 = FedoraCachePuller(session=7); p2.adopt_epoch(1)
frame1 = encode(KIND_CACHE_SERVED, 7, 1,
                b"epoch=1 head=1 established=false\n1\tk\tv1\n")
out = []
for i in range(len(frame1)): out += p2.feed_bytes(frame1[i:i+1])
check("split frame applied once", out == [1] and p2.truth == {"k": (1, "v1")})
check("coalesced pair applied in order", p2.feed_bytes(
    encode(KIND_CACHE_SERVED, 7, 2,
           b"epoch=1 head=2 established=false\n2\tk\tv2\n")
    + encode(KIND_CACHE_SERVED, 7, 3,
             b"epoch=1 head=3 established=false\n3\tfocus/id\t9\n")) == [1, 1]
    and p2.applied == 3 and p2.truth["k"] == (2, "v2"))
check("seq replay refuses", refused(lambda: p2.feed_bytes(
    encode(KIND_CACHE_SERVED, 7, 3,
           b"epoch=1 head=3 established=false\n"))))
check("session drift refuses", refused(lambda: p2.feed_bytes(
    encode(KIND_CACHE_SERVED, 8, 4,
           b"epoch=1 head=3 established=false\n"))))
check("wrong kind refuses", refused(lambda: p2.feed_bytes(
    encode(KIND_CACHE_PULL, 7, 4, b"epoch=1 since=3\n"))))

# e2e: WSL pushes, Fedora puller pulls through forwarder+cache
ring = bytearray(65536); cache = GuestInteropCache()
fwd = GuestForwarder(session=7, ring=ring, cache=cache)
wa, wb = socket.socketpair(); fa, fb = socket.socketpair()
t = threading.Thread(target=lambda: [fwd.forward_one(s, lambda q: q)
                                     for s in (wb, wb, fb, fb)])
t.start()
wsl = WslVsockClient(session=7, sock=wa).connect()
wsl.cache_push(1, 1, [("win/title", "Notepad"), ("clip/text", "hi")])
wsl.cache_push(1, 2, [("win/title", "New")])
puller = FedoraCachePuller(session=7); puller.adopt_epoch(1)
check("e2e pull applies latest per key", puller.pull_once(fa) == 2
      and puller.truth == {"clip/text": (1, "hi"), "win/title": (2, "New")}
      and puller.applied == 2)
check("e2e pull at head empty", puller.pull_once(fa) == 0
      and puller.applied == 2)
t.join(5); check("forwarder done", not t.is_alive())

print(f"PASS={passes} FAIL={fails}")
raise SystemExit(1 if fails else 0)
