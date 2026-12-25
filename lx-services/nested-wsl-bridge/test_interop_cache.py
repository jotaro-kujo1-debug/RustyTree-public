#!/usr/bin/env python3
"""Guest interop cache: push/serve/pull-since-LSN over the vsock
stream framing. Split and coalesced stream delivery included:
records may split or coalesce on a stream transport."""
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

# unit: grammar + envelope semantics
c = GuestInteropCache()
check("empty pull refuses", refused(lambda: c.pull(b"epoch=1 since=0\n")))
check("push ack", c.push(b"epoch=1 lsn=1\nwin/title\tNotepad\nclip/text\thello\n")
      == b"epoch=1 head=1 established=false\n")
check("dup lsn refuses", refused(lambda: c.push(b"epoch=1 lsn=1\nwin/title\tX\n")))
check("older lsn refuses", refused(lambda: c.push(b"epoch=1 lsn=0\nwin/title\tX\n")))
check("bad row atomic", refused(lambda: c.push(b"epoch=1 lsn=2\nwin/title\tNew\nbad key\tv\n"))
      and c.head == 1 and c.rows["win/title"] == (1, "Notepad"))
check("retry same lsn after refusal",
      c.push(b"epoch=1 lsn=2\nwin/title\tNew\n") == b"epoch=1 head=2 established=false\n")
check("pull since 0 sorted", c.pull(b"epoch=1 since=0\n") ==
      b"epoch=1 head=2 established=false\n1\tclip/text\thello\n2\twin/title\tNew\n")
check("pull since head empty", c.pull(b"epoch=1 since=2\n")
      == b"epoch=1 head=2 established=false\n")
check("since beyond head refuses", refused(lambda: c.pull(b"epoch=1 since=3\n")))
check("epoch drift pull refuses", refused(lambda: c.pull(b"epoch=2 since=0\n")))
check("gap lsn accepted", c.push(b"epoch=1 lsn=10\nfocus/id\t42\n")
      == b"epoch=1 head=10 established=false\n")
check("newer epoch resets", c.push(b"epoch=2 lsn=1\nwin/title\tFresh\n")
      == b"epoch=2 head=1 established=false\n"
      and c.pull(b"epoch=2 since=0\n")
      == b"epoch=2 head=1 established=false\n1\twin/title\tFresh\n")
check("stale epoch refuses", refused(lambda: c.push(b"epoch=1 lsn=99\nwin/title\tOld\n")))
check("established false", c.established is False)

# stream e2e: client push/pull through forwarder+cache, ring copy
ring = bytearray(65536); cache = GuestInteropCache()
fwd = GuestForwarder(session=7, ring=ring, cache=cache)
a, b = socket.socketpair()
def serve(n):
    for _ in range(n): fwd.forward_one(b, lambda p: p)
t = threading.Thread(target=serve, args=(3,)); t.start()
client = WslVsockClient(session=7, sock=a).connect()
check("e2e push", client.cache_push(1, 1, [("win/title", "Notepad")])
      == b"epoch=1 head=1 established=false\n")
check("e2e push2", client.cache_push(1, 2, [("focus/id", "42")])
      == b"epoch=1 head=2 established=false\n")
check("e2e pull since1", client.cache_pull(1, 1)
      == b"epoch=1 head=2 established=false\n2\tfocus/id\t42\n")
t.join(5); check("forwarder done", not t.is_alive())
reader = HostRingReader(session=7, ring=bytes(ring))
kinds = [reader.read_next()[0] for _ in range(3)]
check("ring kinds push push pull", kinds == [10, 10, 11])

# split delivery: one frame dribbled byte by byte
ring2 = bytearray(65536); cache2 = GuestInteropCache()
fwd2 = GuestForwarder(session=7, ring=ring2, cache=cache2)
a2, b2 = socket.socketpair()
t2 = threading.Thread(target=lambda: fwd2.forward_one(b2, lambda p: p)); t2.start()
raw = encode(KIND_CACHE_PUSH, 7, 1, b"epoch=1 lsn=1\nk\tv\n")
for i in range(len(raw)): a2.sendall(raw[i:i+1])
head = b""
while len(head) < HDR.size: head += a2.recv(HDR.size - len(head))
plen = HDR.unpack(head)[5]; rest = b""
while len(rest) < plen + 4: rest += a2.recv(plen + 4 - len(rest))
check("split frame served", decode(head + rest)[0] == KIND_CACHE_SERVED
      and cache2.rows == {"k": (1, "v")})
t2.join(5)

# coalesced delivery: two frames in one sendall, two replies
ring3 = bytearray(65536); cache3 = GuestInteropCache()
fwd3 = GuestForwarder(session=7, ring=ring3, cache=cache3)
a3, b3 = socket.socketpair()
t3 = threading.Thread(target=lambda: [fwd3.forward_one(b3, lambda p: p)
                                      for _ in range(2)]); t3.start()
a3.sendall(encode(KIND_CACHE_PUSH, 7, 1, b"epoch=1 lsn=1\nk\tv1\n")
           + encode(KIND_CACHE_PUSH, 7, 2, b"epoch=1 lsn=2\nk\tv2\n"))
got = b""
a3.settimeout(5)
while got.count(b"established=false") < 2: got += a3.recv(4096)
check("coalesced frames served", cache3.head == 2
      and cache3.rows == {"k": (2, "v2")})
t3.join(5)

# no cache wired: cache kind refuses whole, no ring write
ring4 = bytearray(4096); fwd4 = GuestForwarder(session=7, ring=ring4)
a4, b4 = socket.socketpair()
a4.sendall(encode(KIND_CACHE_PUSH, 7, 1, b"epoch=1 lsn=1\nk\tv\n"))
check("no-cache refuses", refused(lambda: fwd4.forward_one(b4, lambda p: p))
      and fwd4.offset == 0 and fwd4.refused == 1)

print(f"PASS={passes} FAIL={fails}")
raise SystemExit(1 if fails else 0)
