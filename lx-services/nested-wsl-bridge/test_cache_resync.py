#!/usr/bin/env python3
"""Cache full resync: epoch-change / head-regression / LSN-gap.
Guest epoch=0 since=0 snapshot pull; puller marks truth stale
on drift, refuses deltas onto stale state, swaps a validated
snapshot atomically dropping absent keys. Bootstrap, same-
epoch restart, unsolicited/stale snapshot refusal, e2e epoch
bump through forwarder+cache."""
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

# guest: snapshot pull serves full state with marker
c = GuestInteropCache()
check("snapshot empty cache refuses",
      refused(lambda: c.pull(b"epoch=0 since=0\n")))
c.push(b"epoch=1 lsn=1\nwin/title\tNotepad\nclip/text\thi\n")
c.push(b"epoch=1 lsn=2\nwin/title\t\n")
check("snapshot serves full + marker", c.pull(b"epoch=0 since=0\n") ==
      b"epoch=1 head=2 established=false snapshot=1\n"
      b"1\tclip/text\thi\n2\twin/title\t\n")
check("snapshot since nonzero refuses",
      refused(lambda: c.pull(b"epoch=0 since=1\n")))
check("delta pull has no marker", b"snapshot" not in
      c.pull(b"epoch=1 since=0\n"))

# puller bootstrap: no epoch adopted, snapshot teaches it
p = FedoraCachePuller(session=7)
kind, sess, seq, body = decode(p.resync_request())
check("resync request shape", (kind, sess, body)
      == (KIND_CACHE_PULL, 7, b"epoch=0 since=0\n") and p.stale)
check("bootstrap snapshot swap", p.apply_served(
    b"epoch=3 head=2 established=false snapshot=1\n"
    b"1\tclip/text\thi\n2\twin/title\t\n") == 2
    and p.epoch == 3 and p.applied == 2 and not p.stale
    and p.truth == {"clip/text": (1, "hi")})  # tombstone excluded
check("unsolicited snapshot refuses atomic", refused(lambda: p.apply_served(
    b"epoch=3 head=2 established=false snapshot=1\n2\tk\tv\n"))
    and p.truth == {"clip/text": (1, "hi")} and not p.stale)

# epoch bump: delta frame marks stale, no delta lands, snapshot swaps
check("newer epoch delta refuses + stale", refused(lambda: p.apply_served(
    b"epoch=4 head=1 established=false\n1\tfocus/id\t9\n"))
    and p.stale and p.truth == {"clip/text": (1, "hi")})
check("pull_request while stale refuses", refused(p.pull_request))
check("delta while stale refuses", refused(lambda: p.apply_served(
    b"epoch=4 head=1 established=false\n1\tfocus/id\t9\n"))
    and p.truth == {"clip/text": (1, "hi")})
check("snapshot drops absent stale keys", p.apply_served(
    b"epoch=4 head=1 established=false snapshot=1\n1\tfocus/id\t9\n") == 1
    and p.epoch == 4 and p.applied == 1 and not p.stale
    and p.truth == {"focus/id": (1, "9")})

# head regression same epoch (guest restart): stale, snapshot recovers
p.apply_served(b"epoch=4 head=5 established=false\n5\twin/title\tOld\n")
check("head regression marks stale", refused(lambda: p.apply_served(
    b"epoch=4 head=2 established=false\n2\twin/title\tNew\n")) and p.stale)
check("same-epoch snapshot recovers lower head", p.apply_served(
    b"epoch=4 head=2 established=false snapshot=1\n"
    b"1\tfocus/id\t7\n2\twin/title\tNew\n") == 2
    and p.applied == 2 and not p.stale
    and p.truth == {"focus/id": (1, "7"), "win/title": (2, "New")})

# LSN gap head beyond rows marks stale; bad snapshot stays stale atomic
check("gap head beyond rows marks stale", refused(lambda: p.apply_served(
    b"epoch=4 head=9 established=false\n")) and p.stale)
snap = (dict(p.truth), p.applied, p.epoch)
check("snapshot head beyond rows refuses atomic",
      refused(lambda: p.apply_served(
          b"epoch=4 head=9 established=false snapshot=1\n3\tk\tv\n"))
      and (p.truth, p.applied, p.epoch) == snap and p.stale)
check("snapshot older epoch refuses atomic",
      refused(lambda: p.apply_served(
          b"epoch=3 head=1 established=false snapshot=1\n1\tk\tv\n"))
      and (p.truth, p.applied, p.epoch) == snap and p.stale)
check("valid snapshot after refusals recovers", p.apply_served(
    b"epoch=4 head=9 established=false snapshot=1\n"
    b"2\twin/title\tNew\n9\tfocus/id\t7\n") == 2
    and p.applied == 9 and not p.stale)
check("older epoch delta does not mark stale",
      refused(lambda: p.apply_served(
          b"epoch=3 head=10 established=false\n10\tk\tv\n"))
      and not p.stale)
check("adopt clears stale", (p.begin_resync(), p.adopt_epoch(5),
      not p.stale and p.truth == {} and p.applied == 0)[2])
check("established false", p.established is False)

# e2e: WSL epoch1 -> pull -> WSL epoch2 reset -> resync_once swaps
ring = bytearray(65536); cache = GuestInteropCache()
fwd = GuestForwarder(session=7, ring=ring, cache=cache)
wa, wb = socket.socketpair(); fa, fb = socket.socketpair()
t = threading.Thread(target=lambda: [fwd.forward_one(s, lambda q: q)
                                     for s in (wb, fb, wb, fb, fb)])
t.start()
wsl = WslVsockClient(session=7, sock=wa).connect()
wsl.cache_push(1, 1, [("win/title", "Notepad"), ("clip/text", "hi")])
puller = FedoraCachePuller(session=7); puller.adopt_epoch(1)
check("e2e pull epoch1", puller.pull_once(fa) == 2
      and puller.truth == {"clip/text": (1, "hi"),
                           "win/title": (1, "Notepad")})
wsl.cache_push(2, 1, [("focus/id", "9")])  # guest restart, epoch bump
check("e2e resync swaps to epoch2 snapshot",
      puller.resync_once(fa) == 1 and puller.epoch == 2
      and puller.applied == 1 and not puller.stale
      and puller.truth == {"focus/id": (1, "9")})
check("e2e delta pull after resync at head",
      puller.pull_once(fa) == 0 and puller.applied == 1)
t.join(5); check("forwarder done", not t.is_alive())

print(f"PASS={passes} FAIL={fails}")
raise SystemExit(1 if fails else 0)
