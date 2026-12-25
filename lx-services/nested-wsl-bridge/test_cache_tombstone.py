#!/usr/bin/env python3
"""Cache tombstone/delete propagation guest -> Fedora host truth.
Empty value = delete (previously refused grammar, no collision).
Guest retains tombstone at its LSN so pull-since serves it;
puller removes the key atomically; resurrect, unknown-key
delete, dup set+delete refusal, epoch reset, e2e through
forwarder+cache+puller."""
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

# guest: set, delete retained as tombstone, served since earlier LSN
c = GuestInteropCache()
c.push(b"epoch=1 lsn=1\nwin/title\tNotepad\nclip/text\thi\n")
check("delete push ack", c.push(b"epoch=1 lsn=2\nwin/title\t\n")
      == b"epoch=1 head=2 established=false\n"
      and c.rows["win/title"] == (2, None))
check("pull since0 serves tombstone", c.pull(b"epoch=1 since=0\n") ==
      b"epoch=1 head=2 established=false\n1\tclip/text\thi\n2\twin/title\t\n")
check("pull since1 serves only delete", c.pull(b"epoch=1 since=1\n") ==
      b"epoch=1 head=2 established=false\n2\twin/title\t\n")
check("delete unknown key accepted", c.push(b"epoch=1 lsn=3\nghost/key\t\n")
      == b"epoch=1 head=3 established=false\n")
check("resurrect after delete", c.push(b"epoch=1 lsn=4\nwin/title\tBack\n")
      == b"epoch=1 head=4 established=false\n"
      and c.rows["win/title"] == (4, "Back"))
snap = (dict(c.rows), c.head)
check("dup set+delete same batch refuses atomic",
      refused(lambda: c.push(b"epoch=1 lsn=5\nwin/title\tX\nwin/title\t\n"))
      and (c.rows, c.head) == snap)
check("stale delete replay refuses",
      refused(lambda: c.push(b"epoch=1 lsn=4\nwin/title\t\n"))
      and (c.rows, c.head) == snap)
check("epoch reset clears tombstones",
      c.push(b"epoch=2 lsn=1\nfocus/id\t9\n")
      == b"epoch=2 head=1 established=false\n"
      and c.pull(b"epoch=2 since=0\n")
      == b"epoch=2 head=1 established=false\n1\tfocus/id\t9\n")

# puller: tombstone removes truth, unknown no-op, applied advances
p = FedoraCachePuller(session=7); p.adopt_epoch(1)
p.apply_served(b"epoch=1 head=1 established=false\n"
               b"1\tclip/text\thi\n1\twin/title\tNotepad\n")
check("puller delete removes key", p.apply_served(
    b"epoch=1 head=2 established=false\n2\twin/title\t\n") == 1
    and p.truth == {"clip/text": (1, "hi")} and p.applied == 2)
check("puller unknown delete no-op advances", p.apply_served(
    b"epoch=1 head=3 established=false\n3\tghost/key\t\n") == 1
    and p.truth == {"clip/text": (1, "hi")} and p.applied == 3)
check("puller resurrect", p.apply_served(
    b"epoch=1 head=4 established=false\n4\twin/title\tBack\n") == 1
    and p.truth["win/title"] == (4, "Back"))
snap = (dict(p.truth), p.applied)
check("puller replayed tombstone refuses atomic",
      refused(lambda: p.apply_served(
          b"epoch=1 head=5 established=false\n4\twin/title\t\n5\tk\tv\n"))
      and (p.truth, p.applied) == snap)
check("puller established false", p.established is False)

# e2e: WSL set -> Fedora pull -> WSL delete (None) -> pull removes
ring = bytearray(65536); cache = GuestInteropCache()
fwd = GuestForwarder(session=7, ring=ring, cache=cache)
wa, wb = socket.socketpair(); fa, fb = socket.socketpair()
t = threading.Thread(target=lambda: [fwd.forward_one(s, lambda q: q)
                                     for s in (wb, fb, wb, fb)])
t.start()
wsl = WslVsockClient(session=7, sock=wa).connect()
wsl.cache_push(1, 1, [("win/title", "Notepad"), ("clip/text", "hi")])
puller = FedoraCachePuller(session=7); puller.adopt_epoch(1)
check("e2e pull before delete", puller.pull_once(fa) == 2
      and "win/title" in puller.truth)
wsl.cache_push(1, 2, [("win/title", None)])
check("e2e delete propagates to host truth", puller.pull_once(fa) == 1
      and puller.truth == {"clip/text": (1, "hi")}
      and puller.applied == 2)
t.join(5); check("forwarder done", not t.is_alive())

print(f"PASS={passes} FAIL={fails}")
raise SystemExit(1 if fails else 0)
