#!/usr/bin/env python3
"""Seat envelope over vsock: guest-originated svc86
env|guest|epoch|lsn|<record> framed KIND_SEAT over RTNW,
host consumer into seat truth (window/focus/taskbar),
KIND_SEAT_ACK back. Envelope + win field rules mirror
svc86; refusals whole/atomic, lsn commits only on accept."""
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

def env(epoch, lsn, rec, origin="guest"):
    return f"env|{origin}|{epoch}|{lsn}|{rec}".encode()

# consumer: win/focus/taskbar truth lands
c = HostSeatConsumer(session=7)
check("win ack exact", c.apply_payload(
    env(1, 1, "win|w1|notepad|Untitled|1|42"))
    == b"epoch=1 lsn=1 established=false\n"
    and c.wins["w1"]["focused"] and c.focused_id() == "w1"
    and c.taskbar() == {"notepad": ["w1"]})
c.apply_payload(env(1, 2, "win|w2|notepad|Second|0|43"))
c.apply_payload(env(1, 3, "win|d1|notepad|Dialog|0|44|w1|owned|1|-"))
check("owned not on taskbar, group order",
      c.taskbar() == {"notepad": ["w1", "w2"]}
      and c.wins["d1"]["modal"] and c.focused_id() == "w1")
c.apply_payload(env(1, 5, "minimize|w2"))  # lsn gap accepted
check("minimize truth + gap", c.wins["w2"]["minimized"]
      and c.lsn == 5)
c.apply_payload(env(1, 6, "restore|w2"))
check("restore truth", not c.wins["w2"]["minimized"])
c.apply_payload(env(1, 7, "win|w3|calc|Calculator|0|45|-|top|0|"
                          "10,20,800,600|0|0|max:1|flash:0|"
                          "tooltip:Calculator full title"))
check("14-field + tooltip", c.wins["w3"]["maximized"]
      and c.wins["w3"]["geom"] == (10, 20, 800, 600)
      and c.wins["w3"]["tooltip"] == "Calculator full title")
c.apply_payload(env(1, 8, "win-remove|w1"))
check("win-remove + focus gone", "w1" not in c.wins
      and c.focused_id() is None)

# refusals whole/atomic, lsn not consumed by refused inner
snap = (dict(c.wins), c.epoch, c.lsn)
for name, payload in [
    ("duplicate lsn replay", env(1, 8, "win-remove|w2")),
    ("older lsn", env(1, 3, "win-remove|w2")),
    ("host origin wrong direction",
     env(1, 9, "win-remove|w2", origin="host")),
    ("bare record no envelope", b"win-remove|w2"),
    ("nested env", env(1, 9, "env|guest|1|9|win-remove|w2")),
    ("snapshot inner", env(1, 9, "snapshot")),
    ("epoch zero", env(0, 9, "win-remove|w2")),
    ("lsn leading zero", b"env|guest|1|09|win-remove|w2"),
    ("unknown verb", env(1, 9, "bogus-verb|t1|tip")),
    ("duplicate window", env(1, 9, "win|w2|notepad|X|0|46")),
    ("stale window remove", env(1, 9, "win-remove|ghost")),
    ("bad focused", env(1, 9, "win|w9|g|T|2|46")),
    ("rail surface zero", env(1, 9, "win|w9|g|T|0|0")),
    ("bad surface", env(1, 9, "win|w9|g|T|0|+46")),
    ("empty group", env(1, 9, "win|w9||T|0|46")),
    ("bad kind", env(1, 9, "win|w9|g|T|0|46|-|child")),
    ("bad owner top", env(1, 9, "win|w9|g|T|0|46|w2|top")),
    ("modal on top", env(1, 9, "win|w9|g|T|0|46|-|top|1|-")),
    ("bad geometry", env(1, 9, "win|w9|g|T|0|46|-|top|0|0,0,0,10")),
    ("grab on top", env(1, 9, "win|w9|g|T|0|46|-|top|0|-|1|0")),
    ("max on owned", env(1, 9, "win|w9|g|T|0|46|w2|owned|0|-|0|0|max:1")),
    ("flash focused", env(1, 9, "win|w9|g|T|1|46|-|top|0|-|0|0|max:0|flash:1")),
    ("tooltip on owned", env(1, 9, "win|w9|g|T|0|46|w2|owned|tooltip:X")),
    ("non-ascii", b"env|guest|1|9|win|w9|g|T\xff|0|46"),
]:
    check(f"refuse {name}", refused(lambda p=payload:
          c.apply_payload(p)) and (c.wins, c.epoch, c.lsn) == snap)
check("refused count", c.refused == 24)
check("retry same lsn after refusal lands",
      c.apply_payload(env(1, 9, "win-remove|w2"))
      == b"epoch=1 lsn=9 established=false\n"
      and "w2" not in c.wins)

# newer epoch = guest restart resets truth; stale epoch refuses
c.apply_payload(env(2, 1, "win|n1|term|Terminal|1|50"))
check("epoch reset clears old wins",
      set(c.wins) == {"n1"} and c.focused_id() == "n1")
check("stale epoch refuses", refused(lambda: c.apply_payload(
    env(1, 99, "win-remove|n1"))) and set(c.wins) == {"n1"})
check("established false", c.established is False
      and GuestSeatOriginator.established is False)

# originator frame shape + record shape refusals
o = GuestSeatOriginator(session=7, epoch=3)
kind, sess, seq, payload = decode(o.frame("win|a|g|T|1|9"))
check("originator frame", (kind, sess, seq) == (KIND_SEAT, 7, 1)
      and payload == b"env|guest|3|1|win|a|g|T|1|9")
for name, rec in [("empty", ""), ("snapshot", "snapshot"),
                  ("nested env", "env|guest|3|2|win|a|g|T|1|9"),
                  ("non-printable", "win|a|g|T\t|1|9")]:
    check(f"originator refuses {name}",
          refused(lambda r=rec: o.frame(r)))

# stream intake: split + coalesced, seq replay refuses
c2 = HostSeatConsumer(session=7)
o2 = GuestSeatOriginator(session=7, epoch=1)
f1 = o2.frame("win|a|g|Alpha|1|9")
f2 = o2.frame("win|b|g|Beta|0|10")
check("split frame buffered", c2.feed_bytes(f1[:5]) == [])
acks = c2.feed_bytes(f1[5:] + f2)
check("coalesced frames apply in order", len(acks) == 2
      and set(c2.wins) == {"a", "b"} and c2.focused_id() == "a")
check("seq replay refuses", refused(lambda: c2.feed_bytes(f2)))
check("wrong kind refuses", refused(lambda: c2.feed_bytes(
    encode(KIND_CACHE_PUSH, 7, 99, b"epoch=1 lsn=1\nk\tv\n"))))
check("session drift refuses", refused(lambda: c2.feed_bytes(
    encode(KIND_SEAT, 8, 100, env(1, 3, "win-remove|a")))))

# e2e: guest originator -> forwarder (ring + seat) -> ack;
# refused seat record: no ring bytes, no ack, no lsn consumed
ring = bytearray(65536)
seat = HostSeatConsumer(session=7)
fwd = GuestForwarder(session=7, ring=ring, seat=seat)
ga, gb = socket.socketpair()
results = []
def serve():
    for _ in range(3):
        try:
            results.append(fwd.forward_one(gb, lambda q: q))
        except ValueError as e:
            results.append(str(e))
t = threading.Thread(target=serve); t.start()
guest = GuestSeatOriginator(session=7, epoch=1)
check("e2e ack + truth", guest.send(ga, "win|w1|notepad|Doc|1|42")
      == b"epoch=1 lsn=1 established=false\n"
      and seat.focused_id() == "w1"
      and seat.taskbar() == {"notepad": ["w1"]})
off = fwd.offset
# duplicate window at lsn 2: forwarder refuses, sends no ack;
# read with timeout proves no ack bytes arrive
ga.settimeout(0.3)
ga.sendall(guest.frame("win|w1|notepad|Dup|0|43"))
try:
    got = ga.recv(4096)
except socket.timeout:
    got = b""
check("e2e refused: no ack, no ring bytes, truth intact",
      got == b"" and fwd.offset == off
      and seat.wins["w1"]["title"] == "Doc" and seat.lsn == 1)
ga.settimeout(5)
# retry corrected record reuses lsn 2 on the wire by hand
raw = encode(KIND_SEAT, 7, 3, env(1, 2, "win|w2|calc|Calc|0|44"))
ga.sendall(raw)
head = ga.recv(HDR.size)
plen = HDR.unpack(head)[5]
rest = b""
while len(rest) < plen + 4:
    rest += ga.recv(plen + 4 - len(rest))
kind, sess, seq, payload = decode(head + rest)
check("e2e retry same lsn acked", kind == KIND_SEAT_ACK
      and payload == b"epoch=1 lsn=2 established=false\n"
      and set(seat.wins) == {"w1", "w2"})
t.join(5); check("forwarder done", not t.is_alive()
                 and fwd.refused == 1)
# ring holds exactly the two accepted seat frames
reader = HostRingReader(session=7, ring=bytes(ring[:fwd.offset]))
k1 = reader.read_next(); k2 = reader.read_next()
check("ring seat records", k1[0] == KIND_SEAT and k2[0] == KIND_SEAT
      and reader.read_next() is None)
# seat kind refused when no seat wired
fwd2 = GuestForwarder(session=7, ring=bytearray(4096))
sa, sb = socket.socketpair()
sa.sendall(encode(KIND_SEAT, 7, 1, env(1, 1, "win|a|g|T|1|9")))
check("no seat wired refuses", refused(
    lambda: fwd2.forward_one(sb, lambda q: q))
    and fwd2.offset == 0 and fwd2.refused == 1)

# pin truth over vsock (2026-12-24 weave): pin-add/update/
# remove land in consumer pins, refusals svc86 exact and
# atomic (pins+lsn untouched), epoch restart clears pins,
# host pin|/unpin| intents refuse unknown-record (guest
# truth only on this direction).
pc = HostSeatConsumer(session=7)
pc.apply_payload(env(1, 1, "win|hwnd:201|notepad|notes|1|201"))
pc.apply_payload(env(1, 2, "pin-add|steam|1"))
pc.apply_payload(env(1, 3, "pin-add|notepad|0"))
check("pin-add truth", pc.pins == {"steam": 1, "notepad": 0})
pc.apply_payload(env(1, 4, "pin-update|steam|2"))
check("pin-update truth", pc.pins == {"steam": 2, "notepad": 0})
psnap = (dict(pc.pins), pc.lsn)
for name, payload in [
    ("duplicate pin", env(1, 5, "pin-add|steam|3")),
    ("duplicate pin order", env(1, 5, "pin-add|calc|0")),
    ("stale pin update", env(1, 5, "pin-update|calc|3")),
    ("stale pin remove", env(1, 5, "pin-remove|calc")),
    ("bad pin order 64", env(1, 5, "pin-add|calc|64")),
    ("bad pin order leading zero",
     env(1, 5, "pin-add|calc|03")),
    ("marker pin", env(1, 5, "pin-add|tray:start|3")),
    ("bad app id", env(1, 5, "pin-add|Calc|3")),
    ("empty pin id", env(1, 5, "pin-add||3")),
    ("host pin intent wrong direction",
     env(1, 5, "pin|calc")),
    ("host unpin intent wrong direction",
     env(1, 5, "unpin|steam")),
    ("pin-add wrong fields", env(1, 5, "pin-add|calc")),
]:
    check(f"refuse {name}", refused(lambda p=payload:
          pc.apply_payload(p))
          and (pc.pins, pc.lsn) == psnap)
pc.apply_payload(env(1, 5, "pin-remove|steam"))
check("pin-remove truth + retry lsn",
      pc.pins == {"notepad": 0} and pc.lsn == 5)
pc.apply_payload(env(1, 6, "pin-add|steam|1"))

# guest_records -> plasma Olive paint: consumer truth
# crosses into shell_bridge.build_state; markers/catalog
# are existing presenter inputs (tray verb seam next),
# pin order + pressed running state from vsock truth.
import os, sys
sys.path.insert(0, os.path.join(
    os.path.dirname(os.path.abspath(__file__)),
    "..", "plasma-shell"))
import shell_bridge as sb
recs = pc.guest_records()
check("guest_records exact", recs == [
    "win|hwnd:201|notepad|notes|1|201|-|top|0|-|0|0|-|"
    "max:0|flash:0|fs:0",
    "pin-add|notepad|0", "pin-add|steam|1"])
SID = "S-1-5-21-111-222-333-1001"
markers = [
    f"tray-add|tray:identity|sid={SID} session=1",
    "tray-add|tray:profile|C:\\Users\\mikal",
    "tray-add|tray:start|Start"]
CAT = ["app|notepad|Notepad|notepad|-|host+guest|guest|"
       "profile:mikal|save:notepad|1",
       "app|steam|Steam|steam|-|guest|guest|"
       "profile:mikal|save:steam|1"]
state_text = sb.build_state(recs + markers, [], True,
                            catalog_records=CAT)
painted = sb.plasma_shell.pinned_buttons(
    sb.plasma_shell.parse_state(state_text))
check("vsock pins paint Olive pinned row",
      [e["id"] for e in painted] == ["notepad", "steam"]
      and painted[0]["pressed"] and painted[0]["running"]
      and not painted[1]["running"]
      and "established=false" in state_text)
check("sink unpin route back svc86 intent",
      sb.sink(state_text, "unpin steam")[-1]
      == "svc86 unpin|steam")
# emission refuses sideless window whole, paints nothing
pc.apply_payload(env(1, 7, "win|w9|calc|Calc|0|99"))
check("guest_records sideless refuses",
      refused(lambda: pc.guest_records()))
pc.apply_payload(env(2, 1, "win|hwnd:300|term|Term|1|300"))
check("epoch restart clears pins",
      pc.pins == {} and set(pc.wins) == {"hwnd:300"})

# svc89 launch-route truth over vsock (2026-12-24 weave):
# launch_split decide (right-click explicit side) -> intent
# line -> guest originator KIND_SEAT -> forwarder -> host
# consumer agrees byte-exact against catalog + bound
# session, or refuses whole (unknown app/session/side,
# profile/save drift, unbound consumer). Nothing launches.
sys.path.insert(0, os.path.join(
    os.path.dirname(os.path.abspath(__file__)),
    "..", "app-catalog"))
sys.path.insert(0, os.path.join(
    os.path.dirname(os.path.abspath(__file__)),
    "..", "launch-split"))
import catalog, launch_split
LCAT = CAT + ["app|dolphin|Dolphin|dolphin|-|host|host|"
              "profile:mikal|save:dolphin|1"]
lapps = catalog.merge(catalog.parse_records(LCAT))
lsess = {"session_id": "1", "profile_ref": "profile:mikal"}
lc = HostSeatConsumer(session=7, launch_apps=lapps,
                      launch_session_id="1")
lring = bytearray(65536)
lfwd = GuestForwarder(session=7, ring=lring, seat=lc)
la, lb = socket.socketpair()
lres = []
def lserve():
    for _ in range(3):
        try:
            lres.append(lfwd.forward_one(lb, lambda q: q))
        except ValueError as e:
            lres.append(str(e))
lt = threading.Thread(target=lserve); lt.start()
lguest = GuestSeatOriginator(session=7, epoch=1)
guest_intent = launch_split.intent_line(launch_split.decide(
    lapps, "notepad", "guest", session=lsess))
check("launch route guest ack + agreement exact",
      lguest.send(la, guest_intent)
      == b"epoch=1 lsn=1 established=false\n"
      and lc.routes["notepad"]["side"] == "guest"
      and lc.routes["notepad"]["mode"] == "warm-guest"
      and lc.launch_routes() == [guest_intent]
      and launch_split.parse_intent(
          lc.launch_routes()[0])["id"] == "notepad")
host_intent = launch_split.intent_line(launch_split.decide(
    lapps, "dolphin", "local", session=lsess))
check("launch route host-local ack + agreement exact",
      lguest.send(la, host_intent)
      == b"epoch=1 lsn=2 established=false\n"
      and lc.launch_routes() == [host_intent, guest_intent])
# right-click re-route same app: latest decision is truth
reroute = launch_split.intent_line(launch_split.decide(
    lapps, "notepad", "local", session=lsess))
check("launch re-route latest wins",
      lguest.send(la, reroute)
      == b"epoch=1 lsn=3 established=false\n"
      and lc.launch_routes() == [host_intent, reroute])
lt.join(5)
check("launch forwarder done, ring holds 3 seat frames",
      not lt.is_alive() and lfwd.refused == 0)
lreader = HostRingReader(session=7,
                         ring=bytes(lring[:lfwd.offset]))
check("launch ring kinds",
      [lreader.read_next()[0] for _ in range(3)]
      == [KIND_SEAT] * 3 and lreader.read_next() is None)
lsnap = (dict(lc.routes), lc.lsn)
for name, rec in [
    ("unknown app",
     "svc89 launch|nope|guest|warm-guest|profile:mikal|"
     "save:nope|1|explicit-choice established=false"),
    ("session mismatch",
     "svc89 launch|steam|guest|warm-guest|profile:mikal|"
     "save:steam|2|explicit-choice established=false"),
    ("session unbound",
     "svc89 launch|steam|guest|warm-guest|profile:mikal|"
     "save:steam|unbound|explicit-choice established=false"),
    ("side unavailable",
     "svc89 launch|dolphin|guest|warm-guest|profile:mikal|"
     "save:dolphin|1|explicit-choice established=false"),
    ("profile drift",
     "svc89 launch|steam|guest|warm-guest|profile:other|"
     "save:steam|1|explicit-choice established=false"),
    ("save drift",
     "svc89 launch|steam|guest|warm-guest|profile:mikal|"
     "save:other|1|explicit-choice established=false"),
    ("mode mismatch",
     "svc89 launch|steam|guest|instant-local|profile:mikal|"
     "save:steam|1|explicit-choice established=false"),
    ("bad reason",
     "svc89 launch|steam|guest|warm-guest|profile:mikal|"
     "save:steam|1|because established=false"),
    ("established claim",
     "svc89 launch|steam|guest|warm-guest|profile:mikal|"
     "save:steam|1|explicit-choice established=true"),
    ("no established label",
     "svc89 launch|steam|guest|warm-guest|profile:mikal|"
     "save:steam|1|explicit-choice"),
]:
    check(f"refuse launch {name}",
          refused(lambda r=rec: lc.apply_payload(env(1, 4, r)))
          and (lc.routes, lc.lsn) == lsnap)
# unbound consumer (no catalog/session wired) refuses whole
uc = HostSeatConsumer(session=7)
check("refuse launch unbound consumer",
      refused(lambda: uc.apply_payload(env(1, 1, guest_intent)))
      and uc.routes == {} and uc.lsn == 0)
check("refuse launch catalog-only consumer",
      refused(lambda: HostSeatConsumer(
          session=7, launch_apps=lapps).apply_payload(
          env(1, 1, guest_intent))))
# refused lsn retries: steam route lands at lsn 4
steam_intent = launch_split.intent_line(launch_split.decide(
    lapps, "steam", "guest", session=lsess))
check("launch retry same lsn lands",
      lc.apply_payload(env(1, 4, steam_intent))
      == b"epoch=1 lsn=4 established=false\n"
      and lc.routes["steam"]["side"] == "guest")
lc.apply_payload(env(2, 1, "win|hwnd:400|term|Term|1|400"))
check("epoch restart clears routes",
      lc.routes == {} and lc.launch_routes() == [])
check("bad launch catalog refused at wire time",
      refused(lambda: HostSeatConsumer(
          session=7, launch_apps=[{"id": "x"}],
          launch_session_id="1")))


# route-badge paint (2026-12-24 weave): agreed svc89
# route -> guest_records presenter line -> build_state
# -> Olive Start/pinned badge+route_pressed, plain
# click honours badge, sink dispatch would-run only.
# Refusal (catalog shrink/side withdrawn) clears paint,
# epoch restart clears, malformed badge refuses whole.
bc = HostSeatConsumer(session=7, launch_apps=lapps,
                      launch_session_id="1")
bc.apply_payload(env(1, 1, "win|hwnd:201|notepad|notes|1|201"))
bc.apply_payload(env(1, 2, "pin-add|notepad|0"))
bc.apply_payload(env(1, 3, guest_intent))
bc.apply_payload(env(1, 4, host_intent))
check("guest_records route-badge lines",
      bc.guest_records()[-2:] == [
          "route-badge|dolphin|host|instant-local",
          "route-badge|notepad|guest|warm-guest"])
bstate = sb.build_state(bc.guest_records() + markers, [],
                        True, catalog_records=LCAT)
bparsed = sb.plasma_shell.parse_state(bstate)
bmenu = {e["id"]: e
         for e in sb.plasma_shell.start_menu(bparsed)}
bpin = sb.plasma_shell.pinned_buttons(bparsed)
check("badge paints Start + pinned pressed state",
      bmenu["notepad"]["route_badge"] == "guest"
      and bmenu["notepad"]["route_mode"] == "warm-guest"
      and bmenu["notepad"]["route_pressed"]
      and bmenu["dolphin"]["route_badge"] == "host"
      and bmenu["steam"]["route_badge"] is None
      and not bmenu["steam"]["route_pressed"]
      and bpin[0]["route_badge"] == "guest"
      and bpin[0]["route_pressed"]
      and "route-badge|notepad|guest|warm-guest" in bstate
      and "established=false" in bstate)
check("plain click honours badge, explicit wins",
      sb.plasma_shell.menu_click_route(bparsed, "notepad")
      == "launch notepad side=guest"
      and sb.plasma_shell.menu_click_route(
          bparsed, "notepad", "host")
      == "launch notepad side=host"
      and sb.plasma_shell.pinned_click_route(
          bparsed, "notepad") == "launch notepad side=guest")
bdisp = sb.sink(bstate, "launch notepad side=guest")
check("executor dispatch would-run record only",
      bdisp[0].startswith("svc89 launch|notepad|guest|")
      and bdisp[2].startswith('argv ["rt-seat-send", "svc89"')
      and bdisp[-1] == "svc86 launch|notepad|guest")
# catalog shrink: dolphin leaves catalog -> badge paint
# clears, notepad badge survives, publish not wedged
shrunk = sb.build_state(bc.guest_records() + markers, [],
                        True, catalog_records=CAT)
check("refusal catalog-shrink clears badge paint",
      "route-badge|dolphin" not in shrunk
      and "route-badge|notepad|guest|warm-guest" in shrunk)
# side withdrawn: notepad guest-only catalog, host badge
# for dolphin still paints, guest badge still offered;
# flip: badge side not offered drops that badge only
withdrawn = sb.build_state(
    bc.guest_records() + markers, [], True,
    catalog_records=[
        "app|notepad|Notepad|notepad|-|host|host|"
        "profile:mikal|save:notepad|1",
        "app|dolphin|Dolphin|dolphin|-|host|host|"
        "profile:mikal|save:dolphin|1"])
check("refusal side-withdrawn clears badge paint",
      "route-badge|notepad" not in withdrawn
      and "route-badge|dolphin|host|instant-local"
      in withdrawn)
for name, bad in [
        ("malformed", "route-badge|notepad|guest"),
        ("wrong mode", "route-badge|notepad|guest|instant-local"),
        ("bad side", "route-badge|notepad|moon|warm-guest"),
        ("duplicate", None)]:
    recs_bad = bc.guest_records() + markers + (
        ["route-badge|notepad|host|instant-local"]
        if bad is None else [bad])
    check(f"refuse badge {name} whole",
          refused(lambda r=recs_bad: sb.build_state(
              r, [], True, catalog_records=LCAT)))
bc.apply_payload(env(2, 1, "win|hwnd:300|term|Term|1|300"))
check("epoch restart clears badge paint",
      bc.routes == {}
      and not any(r.startswith("route-badge|")
                  for r in bc.guest_records()))


# tray truth over vsock (2026-12-24 weave): tray-add/
# update/remove inner verbs incl. identity/profile/start
# markers originate guest-side over KIND_SEAT, consumer
# holds tray truth, guest_records paints Olive tray +
# markers feed the one-user binding gate -- no presenter-
# side marker injection. Grammar/refusals mirror vmci-seat.
tc = HostSeatConsumer(session=7)
tc.apply_payload(env(1, 1, "win|hwnd:201|notepad|notes|1|201"))
tc.apply_payload(env(1, 2,
    f"tray-add|tray:identity|sid={SID} session=1"))
tc.apply_payload(env(1, 3,
    "tray-add|tray:profile|C:\\Users\\mikal"))
tc.apply_payload(env(1, 4, "tray-add|tray:start|Start"))
tc.apply_payload(env(1, 5,
    "tray-add|tray:vol|Volume|hwnd:9301|uid:7|cb:32769|"
    "ver:4|hidden:1|icon:win-explorer|tooltip:Volume 40%"))
check("tray + markers land over vsock",
      tc.tray["tray:vol"]["owner"] == (9301, 7, 32769, 4)
      and tc.tray["tray:vol"]["hidden"]
      and tc.tray["tray:identity"]["tip"]
      == f"sid={SID} session=1" and tc.lsn == 5)
# update: absent suffixes keep, explicit clear clears
tc.apply_payload(env(1, 6, "tray-update|tray:vol|Volume 50%"))
check("tray-update keeps suffix truth",
      tc.tray["tray:vol"]["tip"] == "Volume 50%"
      and tc.tray["tray:vol"]["hidden"]
      and tc.tray["tray:vol"]["icon"] == "win-explorer")
tc.apply_payload(env(1, 7,
    "tray-update|tray:vol|Volume|hidden:0|icon:-|tooltip:-"))
check("tray-update explicit clear",
      not tc.tray["tray:vol"]["hidden"]
      and tc.tray["tray:vol"]["icon"] is None
      and tc.tray["tray:vol"]["tooltip"] is None
      and tc.tray["tray:vol"]["owner"] == (9301, 7, 32769, 4))
# guest_records -> build_state with NO injected markers:
# binding gate binds armed tuple from vsock markers,
# tray paints, sink session line carries the identity.
trecs = tc.guest_records()
check("guest_records tray presenter lines exact",
      [r for r in trecs if r.startswith("tray-add|")] == [
          f"tray-add|tray:identity|sid={SID} session=1",
          "tray-add|tray:profile|C:\\Users\\mikal",
          "tray-add|tray:start|Start",
          "tray-add|tray:vol|Volume"])
tstate = sb.build_state(trecs, [], True, catalog_records=CAT,
                        armed=(SID, 1, "C:\\Users\\mikal"))
tparsed = sb.plasma_shell.parse_state(tstate)
check("vsock markers bind + tray paints Olive",
      [b["id"] for b in sb.plasma_shell.tray_buttons(tparsed)]
      == ["tray:vol"]
      and sb.session_markers(tparsed)[0]["sid"] == SID
      and sb.session_markers(tparsed)[0]["start"]
      and "established=false" in tstate)
check("armed mismatch vs vsock markers refuses whole",
      refused(lambda: sb.build_state(
          trecs, [], True, catalog_records=CAT,
          armed=(SID, 2, "C:\\Users\\mikal"))))
tsink = sb.sink(tstate, "tray-click|tray:vol")
check("sink tray route carries vsock session identity",
      any(f"session|sid={SID}|session=1" in line
          for line in tsink)
      and tsink[-1] == "svc86 tray-click|tray:vol")
# refusals whole/atomic, lsn untouched, retry lands
tsnap = ({k: dict(v) for k, v in tc.tray.items()}, tc.lsn)
for name, rec in [
    ("duplicate tray", "tray-add|tray:vol|Dup"),
    ("stale update", "tray-update|tray:ghost|X"),
    ("stale remove", "tray-remove|tray:ghost"),
    ("marker icon",
     "tray-update|tray:profile|C:\\Users\\mikal|icon:-"),
    ("marker tooltip",
     "tray-update|tray:start|Start|tooltip:Start"),
    ("bad hidden", "tray-add|tray:x|X|hidden:2"),
    ("bad owner ver",
     "tray-add|tray:x|X|hwnd:1|uid:1|cb:1|ver:5"),
    ("bad owner hwnd zero",
     "tray-add|tray:x|X|hwnd:0|uid:1|cb:1|ver:0"),
    ("ver4 uid wide",
     "tray-add|tray:x|X|hwnd:1|uid:65536|cb:1|ver:4"),
    ("bad px", "tray-add|tray:x|X|px:16:abcd"),
    ("misplaced icon",
     "tray-add|tray:x|X|icon:win-x|hidden:1"),
    ("tip too long", "tray-add|tray:x|" + "y" * 129),
    ("too many fields",
     "tray-add|tray:x|X|a|b|c|d|e|f|g|h"),
]:
    check(f"refuse tray {name}",
          refused(lambda r=rec: tc.apply_payload(env(1, 8, r)))
          and ({k: dict(v) for k, v in tc.tray.items()},
               tc.lsn) == tsnap)
check("tray refused lsn retries + remove lands",
      tc.apply_payload(env(1, 8, "tray-remove|tray:vol"))
      == b"epoch=1 lsn=8 established=false\n"
      and "tray:vol" not in tc.tray)
tc.apply_payload(env(2, 1, "win|hwnd:300|term|Term|1|300"))
check("epoch restart clears tray + markers",
      tc.tray == {}
      and not any(r.startswith("tray-add|")
                  for r in tc.guest_records()))

# toast truth over vsock (2026-12-24 weave): toast-add/
# toast-remove inner verbs originate guest-side over
# KIND_SEAT, consumer holds stack truth (vmci-seat
# grammar/refusal order exact, owner must be a current
# top window), guest_records paints the Olive toast
# stack, click/dismiss routes consume vsock truth,
# win-remove cascades, epoch restart clears.
nc = HostSeatConsumer(session=7)
nc.apply_payload(env(1, 1, "win|hwnd:201|notepad|notes|1|201"))
nc.apply_payload(env(1, 2, "win|hwnd:202|steam|Steam|0|202"))
nc.apply_payload(env(1, 3,
    f"tray-add|tray:identity|sid={SID} session=1"))
nc.apply_payload(env(1, 4,
    "tray-add|tray:profile|C:\\Users\\mikal"))
nc.apply_payload(env(1, 5, "tray-add|tray:start|Start"))
check("toast-add ack + stack truth",
      nc.apply_payload(env(1, 6,
          "toast-add|toast:steam-msg|hwnd:202|"
          "Friend is online"))
      == b"epoch=1 lsn=6 established=false\n"
      and nc.toasts == {"toast:steam-msg": {
          "owner": "hwnd:202", "title": "Friend is online"}})
nc.apply_payload(env(1, 7,
    "toast-add|toast:note-saved|hwnd:201|Saved"))
# re-add updates in place, stack position kept
nc.apply_payload(env(1, 8,
    "toast-add|toast:steam-msg|hwnd:202|Friend in game"))
check("toast re-add in place",
      list(nc.toasts) == ["toast:steam-msg", "toast:note-saved"]
      and nc.toasts["toast:steam-msg"]["title"]
      == "Friend in game")
nrecs = nc.guest_records()
check("guest_records toast presenter lines exact",
      [r for r in nrecs if r.startswith("toast-add|")] == [
          "toast-add|toast:steam-msg|hwnd:202|Friend in game",
          "toast-add|toast:note-saved|hwnd:201|Saved"])
nstate = sb.build_state(nrecs, [], True, catalog_records=CAT,
                        armed=(SID, 1, "C:\\Users\\mikal"))
nparsed = sb.plasma_shell.parse_state(nstate)
nbtns = sb.plasma_shell.toast_buttons(nparsed)
check("vsock toasts paint Olive stack + click/dismiss",
      [(b["id"], b["side"], b["owner_title"]) for b in nbtns]
      == [("toast:steam-msg", "guest", "Steam"),
          ("toast:note-saved", "guest", "notes")]
      and sb.plasma_shell.toast_click_route(
          nparsed, "toast:steam-msg")
      == "toast-click|toast:steam-msg owner=hwnd:202 "
         "route=guest-focus"
      and sb.plasma_shell.toast_dismiss_route(
          nparsed, "toast:note-saved")
      == "toast-dismiss|toast:note-saved route=seat-toast"
      and "established=false" in nstate)
# refusals whole/atomic, lsn untouched, retry lands
nsnap = ({k: dict(v) for k, v in nc.toasts.items()}, nc.lsn)
for name, rec in [
    ("bad slug upper",
     "toast-add|toast:Steam|hwnd:202|X"),
    ("missing toast prefix",
     "toast-add|steam-msg|hwnd:202|X"),
    ("empty slug", "toast-add|toast:|hwnd:202|X"),
    ("owner no side", "toast-add|toast:x|w202|X"),
    ("owner empty side", "toast-add|toast:x|hwnd:|X"),
    ("title empty", "toast-add|toast:x|hwnd:202|"),
    ("title lead space", "toast-add|toast:x|hwnd:202| X"),
    ("title too long",
     "toast-add|toast:x|hwnd:202|" + "y" * 129),
    ("owner stale window",
     "toast-add|toast:x|hwnd:999|X"),
    ("stale remove", "toast-remove|toast:ghost"),
    ("bad remove slug", "toast-remove|toast:Bad"),
    ("wrong fields", "toast-add|toast:x|hwnd:202"),
    ("host toast-click wrong direction",
     "toast-click|toast:steam-msg"),
]:
    check(f"refuse toast {name}",
          refused(lambda r=rec: nc.apply_payload(env(1, 9, r)))
          and ({k: dict(v) for k, v in nc.toasts.items()},
               nc.lsn) == nsnap)
# owner owned (non-top) refuses bad-toast-owner
nc.apply_payload(env(1, 9,
    "win|hwnd:203|steam|Dialog|0|203|hwnd:202|owned|1|-"))
check("refuse toast owner not top",
      refused(lambda: nc.apply_payload(env(1, 10,
          "toast-add|toast:x|hwnd:203|X")))
      and nc.lsn == 9)
check("toast refused lsn retries + remove lands",
      nc.apply_payload(env(1, 10, "toast-remove|toast:note-saved"))
      == b"epoch=1 lsn=10 established=false\n"
      and list(nc.toasts) == ["toast:steam-msg"])
# cap 8: fill, ninth new refuses, re-add at cap lands
for i in range(7):
    nc.apply_payload(env(1, 11 + i,
        f"toast-add|toast:t{i}|hwnd:201|T{i}"))
check("toast cap 8 refuses ninth, re-add lands",
      len(nc.toasts) == 8
      and refused(lambda: nc.apply_payload(env(1, 18,
          "toast-add|toast:ninth|hwnd:201|X")))
      and nc.apply_payload(env(1, 18,
          "toast-add|toast:t0|hwnd:201|T0 again"))
      == b"epoch=1 lsn=18 established=false\n"
      and len(nc.toasts) == 8)
# win-remove cascades owned toasts, others stay
nc.apply_payload(env(1, 19, "win-remove|hwnd:201"))
check("win-remove cascades owned toasts",
      list(nc.toasts) == ["toast:steam-msg"])
nc.apply_payload(env(2, 1, "win|hwnd:300|term|Term|1|300"))
check("epoch restart clears toasts",
      nc.toasts == {}
      and not any(r.startswith("toast-add|")
                  for r in nc.guest_records()))



# Jump List truth over vsock (2026-12-25 weave):
# jump-add/jump-remove inner verbs originate guest-side
# over KIND_SEAT, consumer holds profile truth
# (vmci-seat grammar/refusal order exact), guest_records
# paints the Olive Jump List, click stays key-only,
# host jump| intent refuses, epoch restart clears.
jc = HostSeatConsumer(session=7)
jc.apply_payload(env(1, 1, "win|hwnd:201|notepad|notes|1|201"))
jc.apply_payload(env(1, 2,
    f"tray-add|tray:identity|sid={SID} session=1"))
jc.apply_payload(env(1, 3,
    "tray-add|tray:profile|C:\\Users\\mikal"))
jc.apply_payload(env(1, 4, "tray-add|tray:start|Start"))
check("jump-add ack + truth",
      jc.apply_payload(env(1, 5,
          "jump-add|notepad|recent|1|notes.txt|"
          "C:\\Users\\mikal\\notes.txt"))
      == b"epoch=1 lsn=5 established=false\n"
      and jc.jumps == {("notepad", "recent", 1): {
          "label": "notes.txt",
          "target": "C:\\Users\\mikal\\notes.txt"}})
jc.apply_payload(env(1, 6,
    "jump-add|notepad|pinned|0|todo.txt|C:\\todo.txt"))
jc.apply_payload(env(1, 7,
    "jump-add|notepad|task|0|New document|/new"))
# re-add updates in place, paint position kept
jc.apply_payload(env(1, 8,
    "jump-add|notepad|recent|1|notes v2.txt|C:\\n2.txt"))
check("jump re-add in place",
      list(jc.jumps) == [("notepad", "recent", 1),
                         ("notepad", "pinned", 0),
                         ("notepad", "task", 0)]
      and jc.jumps[("notepad", "recent", 1)]["label"]
      == "notes v2.txt")
jrecs = jc.guest_records()
check("guest_records jump presenter lines exact",
      [r for r in jrecs if r.startswith("jump-add|")] == [
          "jump-add|notepad|recent|1|notes v2.txt|C:\\n2.txt",
          "jump-add|notepad|pinned|0|todo.txt|C:\\todo.txt",
          "jump-add|notepad|task|0|New document|/new"])
jstate = sb.build_state(jrecs, [], True, catalog_records=CAT,
                        armed=(SID, 1, "C:\\Users\\mikal"))
jparsed = sb.plasma_shell.parse_state(jstate)
check("vsock jumps paint Olive Jump List + key-only route",
      [(e["section"], e["order"], e["label"], e["enabled"])
       for e in sb.plasma_shell.jump_list(jparsed, "notepad")]
      == [("pinned", 0, "todo.txt", True),
          ("recent", 1, "notes v2.txt", True),
          ("task", 0, "New document", True)]
      and "target" not in sb.plasma_shell.jump_list(
          jparsed, "notepad")[0]
      and sb.plasma_shell.jump_route(
          jparsed, "notepad", "recent", 1)
      == "jump notepad recent 1 route=guest-jump"
      and "established=false" in jstate)
# refusals whole/atomic, lsn untouched, retry lands
jsnap = ({k: dict(v) for k, v in jc.jumps.items()}, jc.lsn)
for name, rec in [
    ("bad section", "jump-add|notepad|frequent|0|X|C:\\x"),
    ("order 16", "jump-add|notepad|recent|16|X|C:\\x"),
    ("order leading zero",
     "jump-add|notepad|recent|01|X|C:\\x"),
    ("app upper", "jump-add|Notepad|recent|2|X|C:\\x"),
    ("marker app", "jump-add|tray:start|recent|0|X|C:\\x"),
    ("label lead space",
     "jump-add|notepad|recent|2| lead|C:\\x"),
    ("label too long",
     "jump-add|notepad|recent|2|" + "y" * 129 + "|C:\\x"),
    ("target empty", "jump-add|notepad|recent|2|X|"),
    ("target too long",
     "jump-add|notepad|recent|2|X|" + "y" * 257),
    ("stale remove", "jump-remove|notepad|recent|9"),
    ("bad remove section",
     "jump-remove|notepad|frequent|0"),
    ("wrong fields", "jump-add|notepad|recent|2|X"),
    ("host jump intent wrong direction",
     "jump|notepad|recent|1"),
]:
    check(f"refuse jump {name}",
          refused(lambda r=rec: jc.apply_payload(env(1, 9, r)))
          and ({k: dict(v) for k, v in jc.jumps.items()},
               jc.lsn) == jsnap)
check("jump refused lsn retries + remove lands",
      jc.apply_payload(env(1, 9, "jump-remove|notepad|task|0"))
      == b"epoch=1 lsn=9 established=false\n"
      and ("notepad", "task", 0) not in jc.jumps)
# cap 64: fill distinct keys, 65th new refuses,
# re-add at cap lands
lsn = 9
for app_i in range(4):
    for sec in ("pinned", "recent", "task"):
        for order in range(16):
            if len(jc.jumps) >= 64:
                break
            key = (f"app{app_i}", sec, order)
            if key in jc.jumps:
                continue
            lsn += 1
            jc.apply_payload(env(1, lsn,
                f"jump-add|app{app_i}|{sec}|{order}|L|C:\\x"))
check("jump cap 64 refuses 65th, re-add lands",
      len(jc.jumps) == 64
      and refused(lambda: jc.apply_payload(env(1, lsn + 1,
          "jump-add|overflow|recent|0|X|C:\\x")))
      and jc.apply_payload(env(1, lsn + 1,
          "jump-add|notepad|recent|1|again|C:\\a.txt"))
      == f"epoch=1 lsn={lsn + 1} established=false\n".encode()
      and len(jc.jumps) == 64)
jc.apply_payload(env(2, 1, "win|hwnd:300|term|Term|1|300"))
check("epoch restart clears jumps",
      jc.jumps == {}
      and not any(r.startswith("jump-add|")
                  for r in jc.guest_records()))


# click inner verbs over vsock (2026-12-25 weave): host
# click/tray-click intents cross KIND_SEAT env|host into
# GuestSeatIntentConsumer pending queue, vmci-seat click/
# tray arms exact, bound one-user tuple vs tray markers,
# epoch clears pending, refusals atomic. Guest-truth
# direction still refuses click unknown-record.
kc = HostSeatConsumer(session=7)
for lsn, rec in enumerate([
        f"tray-add|tray:identity|sid={SID} session=1",
        "tray-add|tray:profile|C:\\Users\\mikal",
        "tray-add|tray:start|Start",
        "tray-add|tray:vol|Volume",
        "win|hwnd:201|notepad|notes|1|201",
        "win|hwnd:202|steam|Steam|0|202",
        "win|hwnd:203|notepad|Dialog|0|203|hwnd:201|owned|1|-",
        "win|hwnd:204|calc|Calc|0|204|-|top|0|-|0|1",
        "win|hwnd:205|calc|Sheet|0|205|hwnd:204|owned|0|-|0|1",
        ], 1):
    kc.apply_payload(env(1, lsn, rec))
BOUND = (SID, 1, "C:\\Users\\mikal")
def host_env(epoch, lsn, rec):
    return env(epoch, lsn, rec, origin="host")
check("click wrong direction refuses guest truth",
      refused(lambda: kc.apply_payload(
          env(1, 99, "click|hwnd:202"))))
ic = GuestSeatIntentConsumer(session=7, truth=kc, bound=BOUND)
check("click modal redirect queues focus modal",
      ic.apply_payload(host_env(1, 1, "click|hwnd:201"))
      == b"epoch=1 lsn=1 established=false\n"
      and ic.pending == [("focus", "hwnd:203")]
      and kc.wins["hwnd:201"]["focused"])
check("click unfocused queues focus, dedupe",
      ic.apply_payload(host_env(1, 2, "click|hwnd:202"))
      and ic.apply_payload(host_env(1, 3, "click|hwnd:202"))
      and ic.pending == [("focus", "hwnd:203"),
                         ("focus", "hwnd:202")])
check("click minimized chain restore then focus",
      ic.apply_payload(host_env(1, 4, "click|hwnd:205"))
      and ic.pending[-3:] == [("restore", "hwnd:204"),
                              ("restore", "hwnd:205"),
                              ("focus", "hwnd:205")])
# focused top toggle: remove modal first via guest truth
kc.apply_payload(env(1, 10, "win-remove|hwnd:203"))
check("click focused top toggles minimize intent",
      ic.apply_payload(host_env(1, 5, "click|hwnd:201"))
      and ic.pending[-1] == ("minimize", "hwnd:201")
      and not kc.wins["hwnd:201"]["minimized"])
check("tray click family distinct kinds + start",
      ic.apply_payload(host_env(1, 6, "tray-click|tray:vol"))
      and ic.apply_payload(host_env(1, 7,
                                    "tray-context|tray:vol"))
      and ic.apply_payload(host_env(1, 8,
                                    "tray-dblclick|tray:vol"))
      and ic.apply_payload(host_env(1, 9,
                                    "tray-middleclick|tray:vol"))
      and ic.apply_payload(host_env(1, 10,
                                    "tray-click|tray:start"))
      and ic.pending[-5:] == [("tray", "tray:vol"),
                              ("tray-context", "tray:vol"),
                              ("tray-dblclick", "tray:vol"),
                              ("tray-middleclick", "tray:vol"),
                              ("start", "tray:start")])
isnap = (list(ic.pending), ic.lsn)
for name, payload in [
    ("guest origin wrong direction",
     env(1, 11, "click|hwnd:202")),
    ("stale window", host_env(1, 11, "click|hwnd:999")),
    ("stale tray", host_env(1, 11, "tray-click|tray:no")),
    ("marker identity", host_env(1, 11,
                                 "tray-click|tray:identity")),
    ("marker profile", host_env(1, 11,
                                "tray-context|tray:profile")),
    ("start context marker", host_env(1, 11,
                                      "tray-context|tray:start")),
    ("unknown verb", host_env(1, 11, "task-bogus|hwnd:202")),
    ("click wrong fields", host_env(1, 11,
                                    "click|hwnd:202|x")),
    ("empty id", host_env(1, 11, "click|")),
    ("established claim", host_env(
        1, 11, "click|hwnd:202 established=true")),
    ("duplicate lsn", host_env(1, 10, "click|hwnd:202")),
    ("nested env", host_env(1, 11,
                            "env|host|1|11|click|hwnd:202")),
]:
    check(f"refuse intent {name}",
          refused(lambda p=payload: ic.apply_payload(p))
          and (ic.pending, ic.lsn) == isnap)
# bound gate: unbound / sid / session / profile mismatch
for name, bound in [
        ("unbound", None),
        ("sid mismatch", ("S-1-5-21-9-9-9-1002", 1,
                          "C:\\Users\\mikal")),
        ("session mismatch", (SID, 2, "C:\\Users\\mikal")),
        ("profile mismatch", (SID, 1, "C:\\Users\\other"))]:
    bc2 = GuestSeatIntentConsumer(session=7, truth=kc,
                                  bound=bound)
    check(f"refuse intent bound {name}",
          refused(lambda b=bc2: b.apply_payload(
              host_env(1, 1, "click|hwnd:202")))
          and bc2.pending == [] and bc2.lsn == 0)
check("bad bound tuple at wire time", refused(
    lambda: GuestSeatIntentConsumer(
        session=7, truth=kc, bound=("nope", 1, "C:\\x"))))
# drain FIFO, stale id purged never applied
kc.apply_payload(env(1, 11, "win-remove|hwnd:202"))
drained = ic.drain()
check("drain fifo stale purged",
      ("focus", "hwnd:202") not in drained
      and ("focus", "hwnd:203") not in drained
      and drained[0] == ("restore", "hwnd:204")
      and ic.pending == [])
# cap 16: fill, 17th new refuses whole, dedupe at cap lands
for i in range(16):
    kc.apply_payload(env(1, 20 + i,
                         f"tray-add|tray:i{i}|Tip{i}"))
    ic.apply_payload(host_env(1, 20 + i, f"tray-click|tray:i{i}"))
kc.apply_payload(env(1, 40, "tray-add|tray:overflow|Tip"))
check("pending cap 16 refuses 17th, dedupe lands",
      len(ic.pending) == 16
      and refused(lambda: ic.apply_payload(
          host_env(1, 40, "tray-click|tray:overflow")))
      and ic.apply_payload(host_env(1, 40, "tray-click|tray:i0"))
      == b"epoch=1 lsn=40 established=false\n"
      and len(ic.pending) == 16)
# e2e: presenter sink click -> svc86-click line -> host
# originator frame -> guest consumer serve_one -> ack;
# refused intent gets no ack. Epoch restart clears pending.
kstate = sb.build_state(kc.guest_records(), [], True,
                        catalog_records=CAT)
sink_lines = sb.sink(kstate, "click hwnd:204 route=guest-focus")
check("sink click line shape",
      sink_lines[-1].startswith("svc86-click|"))
intent_rec = "click|" + sink_lines[-1][len("svc86-click|"):]
ic2 = GuestSeatIntentConsumer(session=7, truth=kc, bound=BOUND)
ha, hb = socket.socketpair()
served = []
def serve_intents():
    for _ in range(2):
        try:
            served.append(ic2.serve_one(hb))
        except ValueError as e:
            served.append(str(e))
t2 = threading.Thread(target=serve_intents); t2.start()
host_o = HostSeatIntentOriginator(session=7, epoch=1)
check("e2e host click ack + pending",
      host_o.send(ha, intent_rec)
      == b"epoch=1 lsn=1 established=false\n"
      and ic2.pending[-1][0] in ("focus", "restore"))
ha.settimeout(0.3)
ha.sendall(host_o.frame("click|hwnd:999"))
try:
    got = ha.recv(4096)
except socket.timeout:
    got = b""
check("e2e refused intent no ack, lsn kept",
      got == b"" and ic2.lsn == 1)
t2.join(5)
check("intent serve done", not t2.is_alive()
      and ic2.refused == 1)
ic2.apply_payload(host_env(2, 1, "tray-click|tray:vol"))
check("host epoch restart clears pending",
      ic2.pending == [("tray", "tray:vol")])
check("stale host epoch refuses",
      refused(lambda: ic2.apply_payload(
          host_env(1, 99, "tray-click|tray:vol")))
      and ic2.pending == [("tray", "tray:vol")])
check("intent established false",
      ic2.established is False
      and HostSeatIntentOriginator.established is False)

# task-button menu verbs over vsock (2026-12-25 weave):
# host task-restore/task-minimize/task-maximize/task-close
# intents cross KIND_SEAT env|host into the guest pending
# queue, vmci-seat task arm exact. Previously the sink
# emitted svc86 task-* lines and sink_to_seat forwarded
# env|host task-* records, but this consumer refused them
# unknown-record, so a host taskbar Close/Minimize/
# Maximize/Restore never crossed the vsock seat.
for lsn, rec in enumerate([
        "win|hwnd:206|wordpad|max|0|206|-|top|0|-|0|0|max:1",
        "win|hwnd:207|notepad|doc|0|207|-|top|0|-|0|0",
        "win|hwnd:208|notepad|Save|0|208|hwnd:207|owned|1|-",
        "win|hwnd:209|calc|Calc2|0|209|-|top|0|-|0|0",
        ], 60):
    kc.apply_payload(env(1, lsn, rec))
tc = GuestSeatIntentConsumer(session=7, truth=kc, bound=BOUND)
check("task-close queues close, truth untouched",
      tc.apply_payload(host_env(1, 1, "task-close|hwnd:209"))
      == b"epoch=1 lsn=1 established=false\n"
      and tc.pending == [("close", "hwnd:209")]
      and "hwnd:209" in kc.wins)
check("task-minimize/maximize queue distinct kinds",
      tc.apply_payload(host_env(1, 2, "task-minimize|hwnd:209"))
      and tc.apply_payload(
          host_env(1, 3, "task-maximize|hwnd:209"))
      and tc.pending[-2:] == [("minimize", "hwnd:209"),
                              ("maximize", "hwnd:209")]
      and not kc.wins["hwnd:209"]["minimized"]
      and not kc.wins["hwnd:209"]["maximized"])
check("task-restore minimized + maximized queue",
      tc.apply_payload(host_env(1, 4, "task-restore|hwnd:204"))
      and tc.apply_payload(
          host_env(1, 5, "task-restore|hwnd:206"))
      and tc.pending[-2:] == [("task-restore", "hwnd:204"),
                              ("task-restore", "hwnd:206")])
check("task-close dedupe lands, no dup pending",
      tc.apply_payload(host_env(1, 6, "task-close|hwnd:209"))
      and len(tc.pending) == 5)
tsnap = (list(tc.pending), tc.lsn)
for name, payload in [
    ("stale window", host_env(1, 7, "task-close|hwnd:999")),
    ("not task window owned",
     host_env(1, 7, "task-close|hwnd:205")),
    ("already minimized",
     host_env(1, 7, "task-minimize|hwnd:204")),
    ("maximize minimized",
     host_env(1, 7, "task-maximize|hwnd:204")),
    ("already maximized",
     host_env(1, 7, "task-maximize|hwnd:206")),
    ("not restorable", host_env(1, 7, "task-restore|hwnd:209")),
    ("modal open close", host_env(1, 7, "task-close|hwnd:207")),
    ("wrong fields", host_env(1, 7, "task-close|hwnd:209|x")),
    ("empty id", host_env(1, 7, "task-close|")),
    ("established claim", host_env(
        1, 7, "task-close|hwnd:209 established=true")),
    ("guest direction truth",
     env(1, 99, "task-close|hwnd:209")),
]:
    if name == "guest direction truth":
        check(f"refuse task {name}",
              refused(lambda p=payload: kc.apply_payload(p))
              and (tc.pending, tc.lsn) == tsnap)
    else:
        check(f"refuse task {name}",
              refused(lambda p=payload: tc.apply_payload(p))
              and (tc.pending, tc.lsn) == tsnap)
# modal does not block minimize (vmci-seat exact), and the
# refused lsn retries: same lsn 7 lands now.
check("task-minimize under modal queues, lsn retry",
      tc.apply_payload(host_env(1, 7, "task-minimize|hwnd:207"))
      == b"epoch=1 lsn=7 established=false\n"
      and tc.pending[-1] == ("minimize", "hwnd:207"))
# e2e: presenter sink task close -> svc86 task-close line
# -> host originator frame -> guest consumer serve_one.
tstate = sb.build_state(kc.guest_records(), [], True,
                        catalog_records=CAT)
tsink = sb.sink(tstate, "task close hwnd:209 route=guest-close")
check("sink task-close line shape",
      tsink[-1] == "svc86 task-close|hwnd:209")
trec = "task-close|" + tsink[-1][len("svc86 task-close|"):]
tc2 = GuestSeatIntentConsumer(session=7, truth=kc, bound=BOUND)
ta, tb = socket.socketpair()
tserved = []
def serve_task():
    try:
        tserved.append(tc2.serve_one(tb))
    except ValueError as e:
        tserved.append(str(e))
t3 = threading.Thread(target=serve_task); t3.start()
check("e2e host task-close ack + pending close",
      HostSeatIntentOriginator(session=7, epoch=1).send(ta, trec)
      == b"epoch=1 lsn=1 established=false\n"
      and tc2.pending == [("close", "hwnd:209")])
t3.join(5)
check("task serve done, established false",
      not t3.is_alive() and tc2.established is False)

# remaining host app intents over vsock (2026-12-25 weave):
# launch|id|guest, pin|id, unpin|id, jump|app|section|order,
# dismiss|id cross KIND_SEAT env|host into the guest pending
# queue, vmci-seat launch/pin/jump/dismiss arms exact.
# Previously the sink emitted svc86 launch|/pin|/unpin|/
# jump|/dismiss| lines and sink_to_seat forwarded them
# env|host, but this consumer refused them unknown-record,
# so a host launch/pin/Jump List/dismiss choice never
# crossed the vsock seat. Nothing launches/pins host-side.
for lsn, rec in enumerate([
        "pin-add|steam|0",
        "jump-add|notepad|recent|0|a.txt|C:\\a.txt",
        "win|hwnd:210|calc|Menu|0|210|hwnd:209|popup|0|-|1|0",
        "win|hwnd:211|calc|Tip|0|211|hwnd:209|popup|0|-|0|0",
        ], 64):
    kc.apply_payload(env(1, lsn, rec))
ac = GuestSeatIntentConsumer(session=7, truth=kc, bound=BOUND)
check("launch guest queues, nothing launched",
      ac.apply_payload(host_env(1, 1, "launch|notepad|guest"))
      == b"epoch=1 lsn=1 established=false\n"
      and ac.pending == [("launch", "notepad")])
check("pin/unpin queue distinct, pin truth untouched",
      ac.apply_payload(host_env(1, 2, "pin|notepad"))
      and ac.apply_payload(host_env(1, 3, "unpin|steam"))
      and ac.pending[-2:] == [("pin", "notepad"),
                              ("unpin", "steam")]
      and kc.pins == {"steam": 0})
check("jump queues key only, target stays guest-side",
      ac.apply_payload(
          host_env(1, 4, "jump|notepad|recent|0"))
      and ac.pending[-1] == ("jump", "notepad:recent:0"))
check("dismiss grabbed popup queues, truth untouched",
      ac.apply_payload(host_env(1, 5, "dismiss|hwnd:210"))
      and ac.pending[-1] == ("dismiss", "hwnd:210")
      and kc.wins["hwnd:210"]["grab"])
check("launch dedupe lands, no dup pending",
      ac.apply_payload(host_env(1, 6, "launch|notepad|guest"))
      and len(ac.pending) == 5)
asnap = (list(ac.pending), ac.lsn)
for name, payload in [
    ("launch host side", host_env(1, 7, "launch|notepad|host")),
    ("launch marker", host_env(1, 7, "launch|tray:start|guest")),
    ("launch bad app id", host_env(1, 7, "launch|Notepad|guest")),
    ("launch empty id", host_env(1, 7, "launch||guest")),
    ("launch wrong fields", host_env(1, 7, "launch|notepad")),
    ("pin already pinned", host_env(1, 7, "pin|steam")),
    ("unpin not pinned", host_env(1, 7, "unpin|notepad")),
    ("pin marker", host_env(1, 7, "pin|tray:profile")),
    ("pin wrong fields", host_env(1, 7, "pin|calc|0")),
    ("jump stale key", host_env(1, 7, "jump|notepad|recent|1")),
    ("jump bad section", host_env(1, 7, "jump|notepad|bogus|0")),
    ("jump order 16", host_env(1, 7, "jump|notepad|recent|16")),
    ("jump order leading zero",
     host_env(1, 7, "jump|notepad|recent|01")),
    ("jump marker app", host_env(1, 7, "jump|tray:start|recent|0")),
    ("jump wrong fields", host_env(1, 7, "jump|notepad|recent")),
    ("dismiss stale window", host_env(1, 7, "dismiss|hwnd:999")),
    ("dismiss top window", host_env(1, 7, "dismiss|hwnd:209")),
    ("dismiss not grabbed", host_env(1, 7, "dismiss|hwnd:211")),
    ("established claim", host_env(
        1, 7, "launch|notepad|guest established=true")),
    ("guest direction truth", env(1, 99, "launch|notepad|guest")),
]:
    if name == "guest direction truth":
        check(f"refuse app intent {name}",
              refused(lambda p=payload: kc.apply_payload(p))
              and (ac.pending, ac.lsn) == asnap)
    else:
        check(f"refuse app intent {name}",
              refused(lambda p=payload: ac.apply_payload(p))
              and (ac.pending, ac.lsn) == asnap)
# e2e: presenter sink unpin -> svc86 unpin line -> host
# originator frame -> guest consumer serve_one -> ack.
astate = sb.build_state(kc.guest_records(), [], True,
                        catalog_records=CAT)
asink = sb.sink(astate, "unpin steam")
check("sink unpin line shape",
      asink[-1] == "svc86 unpin|steam")
arec = "unpin|" + asink[-1][len("svc86 unpin|"):]
ac2 = GuestSeatIntentConsumer(session=7, truth=kc, bound=BOUND)
aa, ab = socket.socketpair()
aserved = []
def serve_app():
    try:
        aserved.append(ac2.serve_one(ab))
    except ValueError as e:
        aserved.append(str(e))
t4 = threading.Thread(target=serve_app); t4.start()
check("e2e host unpin ack + pending unpin",
      HostSeatIntentOriginator(session=7, epoch=1).send(aa, arec)
      == b"epoch=1 lsn=1 established=false\n"
      and ac2.pending == [("unpin", "steam")])
t4.join(5)
check("app serve done, established false",
      not t4.is_alive() and ac2.established is False)
# drain purge: pin/unpin/jump/dismiss intents whose truth
# landed/left guest-side drop, launch has no purge source
# in seat truth (vmci-seat exact) and is kept.
for lsn, rec in enumerate([
        "launch|calc|guest", "pin|calc",
        "jump|notepad|recent|0", "dismiss|hwnd:210"], 2):
    ac2.apply_payload(host_env(1, lsn, rec))
for lsn, rec in enumerate([
        "pin-add|calc|1", "pin-remove|steam",
        "jump-remove|notepad|recent|0",
        "win-remove|hwnd:210"], 68):
    kc.apply_payload(env(1, lsn, rec))
check("drain purges landed/left app intents, launch kept",
      ac2.drain() == [("launch", "calc")]
      and ac2.pending == [])

# grab truth over vsock (2026-12-25 weave): grab|id|0/1
# guest truth lands in HostSeatConsumer (previously win
# carried initial grab only and grab refused
# unknown-record, so a popup grabbing/releasing after
# creation never crossed vsock: presenter paint stayed
# stale and host dismiss gating used the stale flag).
# Arm mirrors vmci-seat grab exact. hwnd:211 is the
# ungrabbed popup, hwnd:209 the top window, from above.
glsn = kc.lsn + 1
check("grab on lands, ack exact",
      kc.apply_payload(env(1, glsn, "grab|hwnd:211|1"))
      == f"epoch=1 lsn={glsn} established=false\n".encode()
      and kc.wins["hwnd:211"]["grab"])
check("grab paints guest_records win grab field",
      [r for r in kc.guest_records()
       if r.startswith("win|hwnd:211|")][0]
      .split("|")[10] == "1")
gstate = sb.build_state(kc.guest_records(), [], True,
                        catalog_records=CAT)
check("grab paints presenter state",
      "win|hwnd:211|calc|Tip|0|211|hwnd:209|popup|0|-|1|0|"
      in gstate and "established=false" in gstate)
gc = GuestSeatIntentConsumer(session=7, truth=kc, bound=BOUND)
check("dismiss queues after grab truth lands",
      gc.apply_payload(host_env(1, 1, "dismiss|hwnd:211"))
      and gc.pending == [("dismiss", "hwnd:211")])
kc.apply_payload(env(1, glsn + 1, "grab|hwnd:211|0"))
check("grab off lands + paint clears",
      not kc.wins["hwnd:211"]["grab"]
      and [r for r in kc.guest_records()
           if r.startswith("win|hwnd:211|")][0]
      .split("|")[10] == "0")
check("dismiss refuses not-grabbed after release",
      refused(lambda: gc.apply_payload(
          host_env(1, 2, "dismiss|hwnd:211")))
      and gc.pending == [("dismiss", "hwnd:211")]
      and gc.lsn == 1)
gsnap = (kc.lsn, kc.wins["hwnd:211"]["grab"])
for name, payload in [
    ("stale window", env(1, glsn + 2, "grab|hwnd:999|1")),
    ("stale before bad state",
     env(1, glsn + 2, "grab|hwnd:999|2")),
    ("bad state", env(1, glsn + 2, "grab|hwnd:211|2")),
    ("top window", env(1, glsn + 2, "grab|hwnd:209|1")),
    ("empty id", env(1, glsn + 2, "grab||1")),
    ("wrong fields", env(1, glsn + 2, "grab|hwnd:211")),
    ("extra field", env(1, glsn + 2, "grab|hwnd:211|1|x")),
    ("host direction", host_env(1, 99, "grab|hwnd:211|1")),
]:
    if name == "host direction":
        check(f"refuse grab {name}",
              refused(lambda p=payload:
                      gc.apply_payload(p))
              and (kc.lsn, kc.wins["hwnd:211"]["grab"])
              == gsnap)
    else:
        check(f"refuse grab {name}",
              refused(lambda p=payload:
                      kc.apply_payload(p))
              and (kc.lsn, kc.wins["hwnd:211"]["grab"])
              == gsnap)
check("grab retry same lsn after refusal lands",
      kc.apply_payload(env(1, glsn + 2, "grab|hwnd:211|1"))
      and kc.wins["hwnd:211"]["grab"])

# svc88 catalog truth over vsock (2026-12-25 weave):
# app/app-remove guest truth lands in HostSeatConsumer
# (previously catalog records were presenter-side
# injection only and app| refused unknown-record, so
# the guest Start Menu app table never crossed vsock
# and host Start painted no guest-originated catalog).
# Grammar mirrors catalog.py parse_line/make exact,
# sides/preferred guest only (guest authority).
cc = HostSeatConsumer(session=7)
check("app ack exact + truth lands",
      cc.apply_payload(env(1, 1,
          "app|notepad|Notepad|notepad|-|guest|guest|"
          "profile:mikal|save:notepad|1"))
      == b"epoch=1 lsn=1 established=false\n"
      and cc.apps["notepad"]["name"] == "Notepad"
      and cc.apps["notepad"]["start"])
cc.apply_payload(env(1, 2,
    "app|steam|Steam|steam|" + "a" * 64 +
    "|guest|guest|profile:mikal|save:steam|1"))
cc.apply_payload(env(1, 3,
    "app|hidden-tool|Hidden Tool|hidden-tool|-|guest|"
    "guest|profile:mikal|save:hidden-tool|0"))
check("catalog_records byte-exact re-emission",
      cc.catalog_records() == [
          "app|notepad|Notepad|notepad|-|guest|guest|"
          "profile:mikal|save:notepad|1",
          "app|steam|Steam|steam|" + "a" * 64 +
          "|guest|guest|profile:mikal|save:steam|1",
          "app|hidden-tool|Hidden Tool|hidden-tool|-|"
          "guest|guest|profile:mikal|save:hidden-tool|0"])
# vsock catalog paints Olive Start with NO injected
# catalog: build_state consumes catalog_records() and
# start_menu shows start=1 apps only, name order.
cstate = sb.build_state(markers, [], True,
                        catalog_records=cc.catalog_records())
cmenu = sb.plasma_shell.start_menu(
    sb.plasma_shell.parse_state(cstate))
check("vsock catalog paints Olive Start menu",
      [e["id"] for e in cmenu] == ["notepad", "steam"]
      and [e["label"] for e in cmenu]
      == ["Notepad", "Steam"]
      and "established=false" in cstate)
# host catalog merge unions sides presenter-side: same
# app host+guest from host lines, guest truth intact.
mstate = sb.build_state(markers, [], True,
    catalog_records=cc.catalog_records() + [
        "app|notepad|Notepad|notepad|-|host|host|"
        "profile:mikal|save:notepad|1"])
mapps = {a["id"]: a for a in
         sb.plasma_shell.parse_state(mstate)["apps"]}
check("host merge unions sides, guest truth kept",
      tuple(mapps["notepad"]["sides"]) == ("host", "guest")
      and cc.apps["notepad"]["name"] == "Notepad")
# re-add updates in place, paint position kept
cc.apply_payload(env(1, 4,
    "app|steam|Steam Client|steam|-|guest|guest|"
    "profile:mikal|save:steam|1"))
check("app re-add updates in place",
      list(cc.apps) == ["notepad", "steam", "hidden-tool"]
      and cc.apps["steam"]["name"] == "Steam Client"
      and cc.apps["steam"]["icon_sha256"] == "-")
cc.apply_payload(env(1, 5, "app-remove|hidden-tool"))
check("app-remove truth + catalog shrinks",
      list(cc.apps) == ["notepad", "steam"]
      and len(cc.catalog_records()) == 2)
csnap = (dict(cc.apps), cc.lsn)
for name, payload in [
    ("host side claim", env(1, 6,
        "app|calc|Calc|calc|-|host+guest|guest|"
        "profile:mikal|save:calc|1")),
    ("host only claim", env(1, 6,
        "app|calc|Calc|calc|-|host|host|"
        "profile:mikal|save:calc|1")),
    ("preferred host", env(1, 6,
        "app|calc|Calc|calc|-|guest|host|"
        "profile:mikal|save:calc|1")),
    ("bad id caps", env(1, 6,
        "app|Calc|Calc|calc|-|guest|guest|"
        "profile:mikal|save:calc|1")),
    ("marker id", env(1, 6,
        "app|tray:start|Start|start|-|guest|guest|"
        "profile:mikal|save:start|1")),
    ("bad sha", env(1, 6,
        "app|calc|Calc|calc|xyz|guest|guest|"
        "profile:mikal|save:calc|1")),
    ("empty name", env(1, 6,
        "app|calc||calc|-|guest|guest|"
        "profile:mikal|save:calc|1")),
    ("name spaces", env(1, 6,
        "app|calc| Calc|calc|-|guest|guest|"
        "profile:mikal|save:calc|1")),
    ("bad start flag", env(1, 6,
        "app|calc|Calc|calc|-|guest|guest|"
        "profile:mikal|save:calc|2")),
    ("wrong fields", env(1, 6, "app|calc|Calc")),
    ("stale remove", env(1, 6, "app-remove|calc")),
    ("remove wrong fields", env(1, 6,
        "app-remove|steam|x")),
    ("host direction", host_env(1, 99,
        "app|calc|Calc|calc|-|guest|guest|"
        "profile:mikal|save:calc|1")),
]:
    if name == "host direction":
        check(f"refuse app {name}",
              refused(lambda p=payload:
                      gc.apply_payload(p))
              and (cc.apps, cc.lsn) == csnap)
    else:
        check(f"refuse app {name}",
              refused(lambda p=payload:
                      cc.apply_payload(p))
              and (cc.apps, cc.lsn) == csnap)
check("app retry same lsn after refusal lands",
      cc.apply_payload(env(1, 6,
          "app|calc|Calculator|calc|-|guest|guest|"
          "profile:mikal|save:calc|1"))
      and list(cc.apps) == ["notepad", "steam", "calc"])
cc.apply_payload(env(2, 1, "win|hwnd:400|term|Term|1|400"))
check("epoch restart clears catalog",
      cc.apps == {} and cc.catalog_records() == [])

# svc90 profile-sync truth over vsock (2026-12-25 weave):
# svc90 sync guest capture counts land in HostSeatConsumer
# (previously svc90 refused unknown-record here, so UE-V
# capture/overlay swap-back truth never crossed vsock and
# host watch_loop only saw capture-events-file intents).
# Grammar mirrors profile_overlay parse_intent exact;
# agreement against svc88 catalog truth in this consumer
# + bound one-user session, svc89 shape.
import os, sys, tempfile
sys.path.insert(0, os.path.join(os.path.dirname(
    os.path.abspath(__file__)), "..", "profile-overlay"))
import profile_overlay as po
sc = HostSeatConsumer(session=7, launch_session_id="1")
sc.apply_payload(env(1, 1,
    "app|steam|Steam|steam|-|guest|guest|"
    "profile:mikal|save:steam|1"))
check("sync ack exact + truth lands",
      sc.apply_payload(env(1, 2,
          "svc90 sync|steam|profile:mikal|save:steam|"
          "1|0|1|0 established=false"))
      == b"epoch=1 lsn=2 established=false\n"
      and sc.syncs["steam"]["guest_to_host"] == 1
      and sc.sync_records() == [
          "svc90 sync|steam|profile:mikal|save:steam|"
          "1|0|1|0 established=false"])
# producer e2e: real decide() over real temp dirs ->
# intent_line crosses env|guest, re-emission byte-exact
# and parse_intent round-trips the agreed line.
with tempfile.TemporaryDirectory() as td:
    hostd, guestd = (os.path.join(td, "host"),
                     os.path.join(td, "guest"))
    os.makedirs(hostd); os.makedirs(guestd)
    open(os.path.join(guestd, "save.dat"), "w").write("g")
    open(os.path.join(hostd, "cfg.dat"), "w").write("h")
    d = po.decide(
        [{"id": "steam", "name": "Steam",
          "icon_ref": "steam", "icon_sha256": "-",
          "sides": ("guest",), "preferred": "guest",
          "profile_ref": "profile:mikal",
          "save_ref": "save:steam", "start": True}],
        "steam", {}, po.snapshot(hostd),
        po.snapshot(guestd),
        session={"session_id": 1,
                 "profile_ref": "profile:mikal"})
    line = po.intent_line(d)
check("decide intent crosses vsock byte-exact",
      line == "svc90 sync|steam|profile:mikal|"
              "save:steam|1|1|1|0 established=false"
      and sc.apply_payload(env(1, 3, line))
      and sc.sync_records() == [line]
      and po.parse_intent(sc.sync_records()[0])["counts"]
          == {"host-to-guest": 1, "guest-to-host": 1,
              "deletes": 0})
ssnap = (dict(sc.syncs), sc.lsn)
for name, payload in [
    ("stale app", env(1, 4,
        "svc90 sync|calc|profile:mikal|save:calc|"
        "1|0|1|0 established=false")),
    ("profile drift", env(1, 4,
        "svc90 sync|steam|profile:other|save:steam|"
        "1|0|1|0 established=false")),
    ("save drift", env(1, 4,
        "svc90 sync|steam|profile:mikal|save:other|"
        "1|0|1|0 established=false")),
    ("session mismatch", env(1, 4,
        "svc90 sync|steam|profile:mikal|save:steam|"
        "2|0|1|0 established=false")),
    ("unbound session id", env(1, 4,
        "svc90 sync|steam|profile:mikal|save:steam|"
        "unbound|0|1|0 established=false")),
    ("established claim", env(1, 4,
        "svc90 sync|steam|profile:mikal|save:steam|"
        "1|0|1|0 established=true")),
    ("missing established", env(1, 4,
        "svc90 sync|steam|profile:mikal|save:steam|"
        "1|0|1|0")),
    ("bad count", env(1, 4,
        "svc90 sync|steam|profile:mikal|save:steam|"
        "1|0|x|0 established=false")),
    ("negative count", env(1, 4,
        "svc90 sync|steam|profile:mikal|save:steam|"
        "1|0|-1|0 established=false")),
    ("wrong fields", env(1, 4,
        "svc90 sync|steam|profile:mikal|save:steam|"
        "1|0|1 established=false")),
    ("empty field", env(1, 4,
        "svc90 sync|steam||save:steam|"
        "1|0|1|0 established=false")),
    ("host direction", host_env(1, 99,
        "svc90 sync|steam|profile:mikal|save:steam|"
        "1|0|1|0 established=false")),
]:
    if name == "host direction":
        check(f"refuse sync {name}",
              refused(lambda p=payload:
                      gc.apply_payload(p))
              and (sc.syncs, sc.lsn) == ssnap)
    else:
        check(f"refuse sync {name}",
              refused(lambda p=payload:
                      sc.apply_payload(p))
              and (sc.syncs, sc.lsn) == ssnap)
# unbound consumer refuses sync-unbound whole
uc = HostSeatConsumer(session=7)
uc.apply_payload(env(1, 1,
    "app|steam|Steam|steam|-|guest|guest|"
    "profile:mikal|save:steam|1"))
check("refuse sync unbound consumer",
      refused(lambda: uc.apply_payload(env(1, 2,
          "svc90 sync|steam|profile:mikal|save:steam|"
          "1|0|1|0 established=false")))
      and uc.syncs == {} and uc.lsn == 1)
check("sync retry same lsn after refusal lands",
      sc.apply_payload(env(1, 4,
          "svc90 sync|steam|profile:mikal|save:steam|"
          "1|2|0|1 established=false"))
      and sc.syncs["steam"]["host_to_guest"] == 2
      and sc.syncs["steam"]["deletes"] == 1)
sc.apply_payload(env(2, 1, "win|hwnd:401|term|Term|1|401"))
check("epoch restart clears syncs",
      sc.syncs == {} and sc.sync_records() == [])


# rt-publish assoc truth over vsock (2026-12-25 weave):
# assoc/assoc-remove guest truth lands in
# HostSeatConsumer (previously assoc records were
# presenter-side injection only, no seat transport,
# assoc| refused unknown-record, so host double-click
# resolved from a local list the guest never
# originated). Grammar mirrors publish_bridge
# parse_assoc_line exact; enabled assoc must name
# current guest catalog truth, disabled may name none.
sys.path.insert(0, os.path.join(os.path.dirname(
    os.path.abspath(__file__)), "..", "rt-publish"))
import publish_bridge as pb
ac = HostSeatConsumer(session=7)
# producer e2e: real publish_bridge catalog text ->
# svc88 + assoc lines cross env|guest in order,
# re-emission byte-exact both tables.
pub_cat, pub_assoc = pb.publish_inputs(
    "Notepad|C:\\Windows\\notepad.exe||C:\\Windows|"
    "notepad|txt,log|text/plain|guest|rail|10|1\n"
    "OldTool|C:\\Old\\old.exe||C:\\Old|old|xyz|"
    "application/x-old|guest|rail|5|0\n",
    "profile:mikal")
lsn = 0
for rec in pub_cat + pub_assoc:
    lsn += 1
    ac.apply_payload(env(1, lsn, rec))
check("publish catalog+assoc cross vsock byte-exact",
      ac.catalog_records() == pub_cat
      and ac.assoc_records() == pub_assoc
      and ac.lsn == lsn)
# vsock assoc resolves double-click with NO injected
# assoc list: build_state consumes assoc_records(),
# sink open-file resolves guest truth, disabled-only
# and unknown extensions refuse exact.
astate = sb.build_state(markers, [], True,
                        catalog_records=ac.catalog_records(),
                        assoc_records=ac.assoc_records())
check("vsock assoc resolves open-file guest truth",
      sb.sink(astate, "open-file notes.txt")[0]
      == "assoc|txt|notepad|text/plain established=false"
      and "established=false" in astate)
check("vsock assoc disabled-only refuses exact",
      sb.sink(astate, "open-file thing.xyz")
      == ["refused disabled-extension xyz"])
check("vsock assoc unknown ext refuses exact",
      sb.sink(astate, "open-file thing.zzz")
      == ["refused unknown-extension zzz"])
# re-add updates in place, paint position kept;
# priority flip is guest truth, never host-invented.
lsn += 1
ac.apply_payload(env(1, lsn,
    "assoc|notepad|log|99|1|text/plain"))
check("assoc re-add updates in place",
      list(ac.assocs) == [("notepad", "log"),
                          ("notepad", "txt"),
                          ("oldtool", "xyz")]
      and ac.assocs[("notepad", "log")]["priority"] == 99)
lsn += 1
ac.apply_payload(env(1, lsn, "assoc-remove|notepad|log"))
check("assoc-remove truth + records shrink",
      list(ac.assocs) == [("notepad", "txt"),
                          ("oldtool", "xyz")])
asnap = (dict(ac.assocs), ac.lsn)
for name, payload in [
    ("enabled unknown app", env(1, lsn + 1,
        "assoc|calc|txt|1|1|text/plain")),
    ("bad ext caps", env(1, lsn + 1,
        "assoc|notepad|TXT|1|1|text/plain")),
    ("bad priority alpha", env(1, lsn + 1,
        "assoc|notepad|md|x|1|text/markdown")),
    ("priority leading zero", env(1, lsn + 1,
        "assoc|notepad|md|007|1|text/markdown")),
    ("priority neg zero", env(1, lsn + 1,
        "assoc|notepad|md|-0|1|text/markdown")),
    ("bad enabled", env(1, lsn + 1,
        "assoc|notepad|md|1|2|text/markdown")),
    ("bad mime no slash", env(1, lsn + 1,
        "assoc|notepad|md|1|1|textmarkdown")),
    ("bad mime caps", env(1, lsn + 1,
        "assoc|notepad|md|1|1|Text/Markdown")),
    ("bad id caps", env(1, lsn + 1,
        "assoc|Notepad|md|1|1|text/markdown")),
    ("marker id", env(1, lsn + 1,
        "assoc|tray:start|md|1|1|text/markdown")),
    ("wrong fields", env(1, lsn + 1,
        "assoc|notepad|md|1|1")),
    ("stale remove", env(1, lsn + 1,
        "assoc-remove|notepad|md")),
    ("remove wrong fields", env(1, lsn + 1,
        "assoc-remove|notepad")),
    ("host direction", host_env(1, 99,
        "assoc|notepad|md|1|1|text/markdown")),
]:
    if name == "host direction":
        check(f"refuse assoc {name}",
              refused(lambda p=payload:
                      gc.apply_payload(p))
              and (ac.assocs, ac.lsn) == asnap)
    else:
        check(f"refuse assoc {name}",
              refused(lambda p=payload:
                      ac.apply_payload(p))
              and (ac.assocs, ac.lsn) == asnap)
check("assoc retry same lsn after refusal lands",
      ac.apply_payload(env(1, lsn + 1,
          "assoc|notepad|md|-3|1|text/markdown"))
      and ac.assocs[("notepad", "md")]["priority"] == -3)
# app-remove cascades assocs naming it (toast
# precedent): seat truth stays paintable whole.
ac.apply_payload(env(1, lsn + 2, "app-remove|notepad"))
check("app-remove cascades assocs",
      list(ac.assocs) == [("oldtool", "xyz")]
      and ac.assoc_records()
      == ["assoc|oldtool|xyz|5|0|application/x-old"])
ac.apply_payload(env(2, 1, "win|hwnd:402|term|Term|1|402"))
check("epoch restart clears assocs",
      ac.assocs == {} and ac.assoc_records() == [])

# guest liveness truth over vsock (2026-12-25 weave):
# guest|awake / guest|asleep guest truth lands in
# HostSeatConsumer (previously guest_awake was
# presenter-side injection only -- shell_bridge
# --awake flag / build_state argument -- and guest|
# refused unknown-record here, so Olive Start/launch
# gating painted a host-injected awake claim the
# guest never originated, though plasma-shell
# documents guest_awake as seat truth). Strict
# two-field grammar, bad-guest-state whole; default
# asleep, epoch restart clears to asleep.
wc = HostSeatConsumer(session=7)
check("liveness default asleep, no invented awake",
      wc.guest_awake is False)
check("guest awake ack exact + truth lands",
      wc.apply_payload(env(1, 1, "guest|awake"))
      == b"epoch=1 lsn=1 established=false\n"
      and wc.guest_awake is True)
# vsock awake paints + gates with NO injected flag:
# build_state consumes consumer truth, Start queues
# the guest Start intent.
wstate = sb.build_state(markers, [], wc.guest_awake)
check("vsock awake paints guest|awake exact",
      "guest|awake\n" in wstate
      and "established=false" in wstate)
check("vsock awake Start queues guest intent",
      "svc86 tray-click|tray:start" in sb.sink(
          wstate,
          "start route=host-menu+guest-intent "
          "tray-click|tray:start"))
wc.apply_payload(env(1, 2, "guest|asleep"))
wstate = sb.build_state(markers, [], wc.guest_awake)
check("guest asleep flips truth + paint exact",
      wc.guest_awake is False
      and "guest|asleep\n" in wstate)
check("vsock asleep Start power-on, no guest intent",
      "power-on-available" in sb.sink(
          wstate,
          "start route=host-menu guest-asleep "
          "power-on-available")
      and "svc86 tray-click|tray:start" not in sb.sink(
          wstate,
          "start route=host-menu guest-asleep "
          "power-on-available"))
wsnap = (wc.guest_awake, wc.lsn)
for name, payload in [
    ("bad state", env(1, 3, "guest|maybe")),
    ("bare guest", env(1, 3, "guest")),
    ("extra field", env(1, 3, "guest|awake|extra")),
    ("caps state", env(1, 3, "guest|Awake")),
    ("empty state", env(1, 3, "guest|")),
    ("host direction", host_env(1, 99, "guest|awake")),
]:
    if name == "host direction":
        check(f"refuse liveness {name}",
              refused(lambda p=payload:
                      gc.apply_payload(p))
              and (wc.guest_awake, wc.lsn) == wsnap)
    else:
        check(f"refuse liveness {name}",
              refused(lambda p=payload:
                      wc.apply_payload(p))
              and (wc.guest_awake, wc.lsn) == wsnap)
check("liveness retry same lsn after refusal lands",
      wc.apply_payload(env(1, 3, "guest|awake"))
      and wc.guest_awake is True)
wc.apply_payload(env(1, 4, "win|hwnd:403|term|Term|1|403"))
check("other verb leaves awake truth untouched",
      wc.guest_awake is True and "hwnd:403" in wc.wins)
wc.apply_payload(env(2, 1, "win|hwnd:404|term|Term|1|404"))
check("epoch restart clears awake to asleep",
      wc.guest_awake is False
      and set(wc.wins) == {"hwnd:404"})
wc.apply_payload(env(2, 2, "guest|awake"))
check("guest re-originates awake after restart",
      wc.guest_awake is True)

# drag-reorder task-order host intent over vsock
# (2026-12-25 weave): order truth previously lived
# only in the host shell-state file (sink expansion +
# persist_task_order), guest face never consumed it,
# task-order| refused unknown-record env|host.
oc = HostSeatConsumer(session=7)
for lsn, rec in enumerate([
        f"tray-add|tray:identity|sid={SID} session=1",
        "tray-add|tray:profile|C:\\Users\\mikal",
        "win|hwnd:501|notepad|notes|1|501",
        "win|hwnd:502|steam|Steam|0|502",
        "win|hwnd:503|notepad|Dialog|0|503|hwnd:501|owned|1|-",
        ], 1):
    oc.apply_payload(env(1, lsn, rec))
oi = GuestSeatIntentConsumer(session=7, truth=oc, bound=BOUND)
# env|guest task-order is now the re-origination verb
# (apply-loop hop): applied order lands in consumer
# truth, same grammar as the host intent.
check("task-order guest re-origination lands truth",
      oc.apply_payload(
          env(1, 6, "task-order|hwnd:502|hwnd:501"))
      == b"epoch=1 lsn=6 established=false\n"
      and oc.task_order == ["hwnd:502", "hwnd:501"])
check("task-order ack exact + queues joined order",
      oi.apply_payload(host_env(
          1, 1, "task-order|hwnd:502|hwnd:501"))
      == b"epoch=1 lsn=1 established=false\n"
      and oi.pending == [("task-order",
                          "hwnd:502|hwnd:501")])
check("task-order mixed linux position kept, replaces",
      oi.apply_payload(host_env(
          1, 2, "task-order|linux:9|hwnd:501|hwnd:502"))
      and oi.pending == [("task-order",
                          "linux:9|hwnd:501|hwnd:502")])
osnap = (list(oi.pending), oi.lsn)
for name, rec in [
    ("bare", "task-order"),
    ("duplicate id", "task-order|hwnd:501|hwnd:501"),
    ("no side prefix", "task-order|w1|hwnd:501"),
    ("linux only no-op", "task-order|linux:9|linux:10"),
    ("stale guest window", "task-order|hwnd:999|hwnd:501"),
    ("owned not task window",
     "task-order|hwnd:503|hwnd:501"),
    ("empty id", "task-order||hwnd:501"),
    ("established claim",
     "task-order|hwnd:501 established=true"),
]:
    check(f"refuse task-order {name}",
          refused(lambda r=rec: oi.apply_payload(
              host_env(1, 3, r)))
          and (oi.pending, oi.lsn) == osnap)
check("task-order retry same lsn after refusal lands",
      oi.apply_payload(host_env(
          1, 3, "task-order|hwnd:502|linux:9|hwnd:501"))
      and oi.pending == [("task-order",
                          "hwnd:502|linux:9|hwnd:501")])
check("task-order drain keeps live order exact",
      oi.drain() == [("task-order",
                      "hwnd:502|linux:9|hwnd:501")]
      and oi.pending == [])
oi.apply_payload(host_env(1, 4, "task-order|hwnd:501|hwnd:502"))
oc.apply_payload(env(1, 7, "win-remove|hwnd:502"))
check("task-order drain drops order naming closed win",
      oi.drain() == [])
ou = GuestSeatIntentConsumer(session=7, truth=oc)
check("task-order unbound refuses click-unbound",
      refused(lambda: ou.apply_payload(host_env(
          1, 1, "task-order|hwnd:501")))
      and ou.pending == [] and ou.lsn == 0)
oi.apply_payload(host_env(1, 5, "task-order|hwnd:501"))
oi.apply_payload(host_env(2, 1, "click|hwnd:501"))
check("task-order epoch restart clears pending order",
      oi.pending == [("focus", "hwnd:503")])

# guest applies drained task-order into guest taskbar
# order truth (2026-12-25 weave): previously drain()
# handed the order to a guest agent that did not exist
# in the model -- no order truth, guest_records()
# emitted none, build_state refused the line
# unknown-record and painted only the host prior file
# order, so the guest face never held the order both
# faces paint.
ac3 = HostSeatConsumer(session=7)
for lsn, rec in enumerate([
        f"tray-add|tray:identity|sid={SID} session=1",
        "tray-add|tray:profile|C:\\Users\\mikal",
        "tray-add|tray:start|Start",
        "win|hwnd:601|notepad|notes|1|601",
        "win|hwnd:602|notepad|second|0|602",
        "win|hwnd:603|steam|Steam|0|603",
        "win|hwnd:604|notepad|Dialog|0|604|hwnd:601|owned|1|-",
        ], 1):
    ac3.apply_payload(env(1, lsn, rec))
ai = GuestSeatIntentConsumer(session=7, truth=ac3,
                             bound=BOUND)
ai.apply_payload(host_env(
    1, 1, "task-order|hwnd:603|linux:9|hwnd:602|hwnd:601"))
drained = ai.drain()
check("guest apply drained order exact",
      drained == [("task-order",
                   "hwnd:603|linux:9|hwnd:602|hwnd:601")]
      and ac3.apply_task_order(drained[0][1])
      == ["hwnd:603", "linux:9", "hwnd:602", "hwnd:601"]
      and ac3.task_order
      == ["hwnd:603", "linux:9", "hwnd:602", "hwnd:601"])
check("guest taskbar ranks applied order",
      ac3.taskbar() == {"steam": ["hwnd:603"],
                        "notepad": ["hwnd:602",
                                    "hwnd:601"]})
check("guest_records paints applied order back",
      ac3.guest_records()[-1]
      == "task-order|hwnd:603|linux:9|hwnd:602|hwnd:601")
astate3 = sb.build_state(
    ac3.guest_records(),
    [{"internalId": 9, "caption": "Files",
      "resourceClass": "dolphin", "active": False,
      "minimized": False}],
    True, prior_task_order=("hwnd:601", "hwnd:602",
                            "hwnd:603"))
aparsed = sb.plasma_shell.parse_state(astate3)
check("build_state guest order wins over prior file",
      aparsed["task_order"]
      == ["hwnd:603", "linux:9", "hwnd:602", "hwnd:601"]
      and [b["id"] for b in
           sb.plasma_shell.task_buttons(aparsed)]
      == ["hwnd:603", "linux:9", "hwnd:602", "hwnd:601"]
      and "established=false" in astate3)
asnap3 = list(ac3.task_order)
for name, joined in [
    ("bare", ""),
    ("duplicate id", "hwnd:601|hwnd:601"),
    ("no side prefix", "w1|hwnd:601"),
    ("linux only no-op", "linux:9|linux:10"),
    ("stale guest window", "hwnd:999|hwnd:601"),
    ("owned not task window", "hwnd:604|hwnd:601"),
    ("empty id", "|hwnd:601"),
    ("non-string", None),
]:
    check(f"refuse apply task-order {name}",
          refused(lambda j=joined:
                  ac3.apply_task_order(j))
          and ac3.task_order == asnap3)
for name, recs_bad in [
    ("duplicate guest line",
     ac3.guest_records()
     + ["task-order|hwnd:601|hwnd:602"]),
    ("malformed guest line",
     [r for r in ac3.guest_records()
      if not r.startswith("task-order|")]
     + ["task-order|tray:start|hwnd:601"]),
    ("bare guest line",
     [r for r in ac3.guest_records()
      if not r.startswith("task-order|")]
     + ["task-order"]),
]:
    check(f"refuse build_state {name}",
          refused(lambda r=recs_bad:
                  sb.build_state(r, [], True)))
ac3.apply_payload(env(1, 8, "win-remove|hwnd:602"))
check("win-remove prunes applied order survivors exact",
      ac3.task_order == ["hwnd:603", "linux:9",
                         "hwnd:601"]
      and ac3.guest_records()[-1]
      == "task-order|hwnd:603|linux:9|hwnd:601")
ac3.apply_payload(env(1, 9, "win|hwnd:605|calc|Calc|0|605"))
check("new window paints after applied order",
      ac3.taskbar()["calc"] == ["hwnd:605"]
      and ac3.task_order == ["hwnd:603", "linux:9",
                             "hwnd:601"])
ac3.apply_payload(env(2, 1, "win|hwnd:606|term|Term|1|606"))
check("epoch restart clears applied order",
      ac3.task_order == []
      and not any(r.startswith("task-order|")
                  for r in ac3.guest_records()))

# guest applies drained pin/unpin into guest pinned
# truth (2026-12-25 weave): previously drain() handed
# pin/unpin to a guest agent that did not exist in the
# model -- no apply path, pins truth only ever changed
# on a guest pin-add wire record, so a host pin click
# never landed in the truth both faces paint.
pc3 = HostSeatConsumer(session=7)
for lsn, rec in enumerate([
        f"tray-add|tray:identity|sid={SID} session=1",
        "tray-add|tray:profile|C:\\Users\\mikal",
        "tray-add|tray:start|Start",
        "win|hwnd:701|notepad|notes|1|701",
        "pin-add|steam|0",
        ], 1):
    pc3.apply_payload(env(1, lsn, rec))
pi = GuestSeatIntentConsumer(session=7, truth=pc3,
                             bound=BOUND)
pi.apply_payload(host_env(1, 1, "pin|notepad"))
pdrained = pi.drain()
check("guest apply drained pin appends order exact",
      pdrained == [("pin", "notepad")]
      and pc3.apply_pin(pdrained[0][1]) == 1
      and pc3.pins == {"steam": 0, "notepad": 1}
      and [r for r in pc3.guest_records()
           if r.startswith("pin-add|")]
      == ["pin-add|steam|0", "pin-add|notepad|1"])
pstate = sb.build_state(pc3.guest_records(), [], True)
check("build_state paints guest-applied pin exact",
      sb.plasma_shell.parse_state(pstate)["pins"]
      == [{"id": "steam", "order": 0},
          {"id": "notepad", "order": 1}]
      and "established=false" in pstate)
pi.apply_payload(host_env(1, 2, "unpin|steam"))
pdrained = pi.drain()
check("guest apply drained unpin sparse order kept",
      pdrained == [("unpin", "steam")]
      and pc3.apply_unpin(pdrained[0][1]) == 0
      and pc3.pins == {"notepad": 1}
      and [r for r in pc3.guest_records()
           if r.startswith("pin-add|")]
      == ["pin-add|notepad|1"])
pi.apply_payload(host_env(1, 3, "pin|steam"))
check("re-pin appends after survivors, no order reuse",
      pc3.apply_pin(pi.drain()[0][1]) == 2
      and pc3.pins == {"notepad": 1, "steam": 2})
psnap = dict(pc3.pins)
for name, fn in [
    ("already pinned", lambda: pc3.apply_pin("steam")),
    ("not pinned", lambda: pc3.apply_unpin("calc")),
    ("marker app", lambda: pc3.apply_pin("tray:start")),
    ("bad app id", lambda: pc3.apply_pin("Calc!")),
    ("empty id", lambda: pc3.apply_unpin("")),
    ("non-string", lambda: pc3.apply_pin(None)),
    ("field too long",
     lambda: pc3.apply_pin("a" * (SEAT_MAX_ID + 1))),
]:
    check(f"refuse apply pin {name}",
          refused(fn) and pc3.pins == psnap)
check("env guest pin intent is not guest truth",
      refused(lambda: pc3.apply_payload(
          env(1, 6, "pin|calc")))
      and pc3.pins == psnap and pc3.lsn == 5)
pcap = HostSeatConsumer(session=7)
for n in range(SEAT_MAX_PINS):
    pcap.apply_pin(f"app{n}")
check("pin cap 64 append orders exact, 65th refuses",
      pcap.pins["app63"] == 63
      and refused(lambda: pcap.apply_pin("app64"))
      and len(pcap.pins) == SEAT_MAX_PINS)
psparse = HostSeatConsumer(session=7)
psparse.apply_payload(env(1, 1, "pin-add|steam|63"))
check("sparse max order refuses append whole",
      refused(lambda: psparse.apply_pin("calc"))
      and psparse.pins == {"steam": 63})
pc3.apply_payload(env(2, 1, "win|hwnd:702|term|Term|1|702"))
check("epoch restart clears applied pins",
      pc3.pins == {}
      and not any(r.startswith("pin-add|")
                  for r in pc3.guest_records()))

# guest applies drained dismiss into guest popup grab
# truth (2026-12-25 weave): previously drain() handed
# dismiss to a guest agent that did not exist in the
# model -- no apply path, grab truth only ever changed
# on a guest grab wire record, so a host dismiss click
# never landed in the truth both faces paint.
dc3 = HostSeatConsumer(session=7)
for lsn, rec in enumerate([
        f"tray-add|tray:identity|sid={SID} session=1",
        "tray-add|tray:profile|C:\\Users\\mikal",
        "tray-add|tray:start|Start",
        "win|hwnd:801|calc|Calc|1|801",
        "win|hwnd:802|calc|Menu|0|802|hwnd:801|popup|0|-|1|0",
        "win|hwnd:803|calc|Tip|0|803|hwnd:801|popup|0|-|0|0",
        ], 1):
    dc3.apply_payload(env(1, lsn, rec))
di = GuestSeatIntentConsumer(session=7, truth=dc3,
                             bound=BOUND)
di.apply_payload(host_env(1, 1, "dismiss|hwnd:802"))
ddrained = di.drain()
check("guest apply drained dismiss releases grab exact",
      ddrained == [("dismiss", "hwnd:802")]
      and dc3.apply_dismiss(ddrained[0][1]) == "hwnd:802"
      and not dc3.wins["hwnd:802"]["grab"]
      and "hwnd:802" in dc3.wins
      and [r for r in dc3.guest_records()
           if r.startswith("win|hwnd:802|")][0]
          .split("|")[10] == "0")
check("build_state paints guest-applied dismiss exact",
      "win|hwnd:802|calc|Menu|0|802|hwnd:801|popup|0|-|0|0"
      in sb.build_state(dc3.guest_records(), [], True))
dsnap = {k: dict(v) for k, v in dc3.wins.items()}
for name, fn in [
    ("not grabbed", lambda: dc3.apply_dismiss("hwnd:802")),
    ("ungrabbed popup", lambda: dc3.apply_dismiss("hwnd:803")),
    ("top window", lambda: dc3.apply_dismiss("hwnd:801")),
    ("stale window", lambda: dc3.apply_dismiss("hwnd:899")),
    ("empty id", lambda: dc3.apply_dismiss("")),
    ("non-string", lambda: dc3.apply_dismiss(None)),
    ("field too long",
     lambda: dc3.apply_dismiss("a" * (SEAT_MAX_ID + 1))),
]:
    check(f"refuse apply dismiss {name}",
          refused(fn) and dc3.wins == dsnap)
check("env guest dismiss intent is not guest truth",
      refused(lambda: dc3.apply_payload(
          env(1, 7, "dismiss|hwnd:802")))
      and dc3.wins == dsnap and dc3.lsn == 6)
# drain purge: grab released guest-side before drain
# drops the pending dismiss whole (pin precedent).
dc3.apply_payload(env(1, 7, "grab|hwnd:802|1"))
di.apply_payload(host_env(1, 2, "dismiss|hwnd:802"))
dc3.apply_payload(env(1, 8, "grab|hwnd:802|0"))
check("drain drops dismiss once grab truth left",
      di.drain() == [] and not dc3.wins["hwnd:802"]["grab"])

# guest applies drained minimize into guest minimized
# truth (2026-12-25 weave): click-toggle and
# task-minimize both queue kind minimize, but drain()
# handed it to a guest agent that did not exist in
# the model -- no apply path, minimized truth only
# ever changed on a guest minimize wire record, so a
# host minimize never landed in the truth both faces
# paint.
mc3 = HostSeatConsumer(session=7)
for lsn, rec in enumerate([
        f"tray-add|tray:identity|sid={SID} session=1",
        "tray-add|tray:profile|C:\\Users\\mikal",
        "tray-add|tray:start|Start",
        "win|hwnd:901|calc|Calc|1|901",
        "win|hwnd:902|calc|Menu|0|902|hwnd:901|popup|0|-|1|0",
        "win|hwnd:903|note|Note|0|903|-|top|0|-|0|1",
        ], 1):
    mc3.apply_payload(env(1, lsn, rec))
mi = GuestSeatIntentConsumer(session=7, truth=mc3,
                             bound=BOUND)
mi.apply_payload(host_env(1, 1, "task-minimize|hwnd:901"))
mdrained = mi.drain()
check("guest apply drained minimize exact",
      mdrained == [("minimize", "hwnd:901")]
      and mc3.apply_minimize(mdrained[0][1]) == "hwnd:901"
      and mc3.wins["hwnd:901"]["minimized"]
      and [r for r in mc3.guest_records()
           if r.startswith("win|hwnd:901|")][0]
          .split("|")[11] == "1")
check("build_state paints guest-applied minimize exact",
      "win|hwnd:901|calc|Calc|1|901|-|top|0|-|0|1"
      in sb.build_state(mc3.guest_records(), [], True))
msnap = {k: dict(v) for k, v in mc3.wins.items()}
for name, fn in [
    ("already minimized",
     lambda: mc3.apply_minimize("hwnd:901")),
    ("minimized top", lambda: mc3.apply_minimize("hwnd:903")),
    ("popup window", lambda: mc3.apply_minimize("hwnd:902")),
    ("stale window", lambda: mc3.apply_minimize("hwnd:999")),
    ("empty id", lambda: mc3.apply_minimize("")),
    ("non-string", lambda: mc3.apply_minimize(None)),
    ("field too long",
     lambda: mc3.apply_minimize("a" * (SEAT_MAX_ID + 1))),
]:
    check(f"refuse apply minimize {name}",
          refused(fn) and mc3.wins == msnap)
# drain purge: minimized truth landed guest-side
# before drain drops the pending minimize whole
# (dismiss precedent).
mc3.apply_payload(env(1, 7, "restore|hwnd:901"))
mi.apply_payload(host_env(1, 2, "task-minimize|hwnd:901"))
mc3.apply_payload(env(1, 8, "minimize|hwnd:901"))
check("drain drops minimize once truth landed",
      mi.drain() == [] and mc3.wins["hwnd:901"]["minimized"])

# guest applies drained maximize into guest maximized
# truth (2026-12-25 weave): task-maximize queues kind
# maximize, but drain() handed it to a guest agent that
# did not exist in the model -- no apply path, maximized
# truth only ever changed on a guest win record, so a
# host maximize never landed in the truth both faces
# paint (minimize hop precedent exact).
xc3 = HostSeatConsumer(session=7)
for lsn, rec in enumerate([
        f"tray-add|tray:identity|sid={SID} session=1",
        "tray-add|tray:profile|C:\\Users\\mikal",
        "tray-add|tray:start|Start",
        "win|hwnd:911|calc|Calc|1|911",
        "win|hwnd:912|calc|Menu|0|912|hwnd:911|popup|0|-|1|0",
        "win|hwnd:913|note|Note|0|913|-|top|0|-|0|1",
        "win|hwnd:914|wordpad|max|0|914|-|top|0|-|0|0|max:1",
        ], 1):
    xc3.apply_payload(env(1, lsn, rec))
xi = GuestSeatIntentConsumer(session=7, truth=xc3,
                             bound=BOUND)
xi.apply_payload(host_env(1, 1, "task-maximize|hwnd:911"))
xdrained = xi.drain()
check("guest apply drained maximize exact",
      xdrained == [("maximize", "hwnd:911")]
      and xc3.apply_maximize(xdrained[0][1]) == "hwnd:911"
      and xc3.wins["hwnd:911"]["maximized"]
      and [r for r in xc3.guest_records()
           if r.startswith("win|hwnd:911|")][0]
          .split("|")[13] == "max:1")
check("build_state paints guest-applied maximize exact",
      "win|hwnd:911|calc|Calc|1|911|-|top|0|-|0|0|-|max:1"
      in sb.build_state(xc3.guest_records(), [], True))
xsnap = {k: dict(v) for k, v in xc3.wins.items()}
for name, fn in [
    ("already maximized",
     lambda: xc3.apply_maximize("hwnd:911")),
    ("maximized top", lambda: xc3.apply_maximize("hwnd:914")),
    ("minimized top", lambda: xc3.apply_maximize("hwnd:913")),
    ("popup window", lambda: xc3.apply_maximize("hwnd:912")),
    ("stale window", lambda: xc3.apply_maximize("hwnd:999")),
    ("empty id", lambda: xc3.apply_maximize("")),
    ("non-string", lambda: xc3.apply_maximize(None)),
    ("field too long",
     lambda: xc3.apply_maximize("a" * (SEAT_MAX_ID + 1))),
]:
    check(f"refuse apply maximize {name}",
          refused(fn) and xc3.wins == xsnap)
# drain purge: maximized truth landed guest-side
# before drain drops the pending maximize whole
# (minimize precedent). No maximize wire verb exists,
# so truth lands via the guest apply itself racing
# the drain: restore hwnd:913 first so it can queue.
xc3.apply_payload(env(1, 8, "restore|hwnd:913"))
xi.apply_payload(host_env(1, 2, "task-maximize|hwnd:913"))
xc3.apply_maximize("hwnd:913")
check("drain drops maximize once truth landed",
      xi.drain() == [] and xc3.wins["hwnd:913"]["maximized"])

# guest applies drained restore/task-restore into guest
# minimized/maximized truth (2026-12-25 weave): click
# chain queues kind restore, task menu queues kind
# task-restore, but drain() handed both to a guest
# agent that did not exist in the model -- no apply
# path, min/max truth only ever changed on a guest
# win/restore record, so a host restore click never
# landed in the truth both faces paint (minimize/
# maximize hop precedent exact).
rc3 = HostSeatConsumer(session=7)
for lsn, rec in enumerate([
        f"tray-add|tray:identity|sid={SID} session=1",
        "tray-add|tray:profile|C:\\Users\\mikal",
        "tray-add|tray:start|Start",
        "win|hwnd:921|calc|Calc|0|921|-|top|0|-|0|1",
        "win|hwnd:922|calc|Menu|0|922|hwnd:921|popup|0|-|1|1",
        "win|hwnd:923|note|Note|1|923|-|top|0|-|0|0|max:1",
        "win|hwnd:924|wordpad|Doc|0|924|-|top|0|-|0|1|max:1",
        "win|hwnd:925|wordpad|Plain|0|925",
        ], 1):
    rc3.apply_payload(env(1, lsn, rec))
ri = GuestSeatIntentConsumer(session=7, truth=rc3,
                             bound=BOUND)
ri.apply_payload(host_env(1, 1, "click|hwnd:921"))
rdrained = ri.drain()
check("guest apply drained restore exact",
      rdrained == [("restore", "hwnd:921"),
                   ("focus", "hwnd:921")]
      and rc3.apply_restore(rdrained[0][1]) == "hwnd:921"
      and not rc3.wins["hwnd:921"]["minimized"]
      and [r for r in rc3.guest_records()
           if r.startswith("win|hwnd:921|")][0]
          .split("|")[11] == "0")
check("build_state paints guest-applied restore exact",
      "win|hwnd:921|calc|Calc|0|921|-|top|0|-|0|0|-|max:0"
      in sb.build_state(rc3.guest_records(), [], True))
# click-chain restore clears minimized only: minimized
# + maximized keeps maximized (restore wire precedent);
# owned/popup chain windows restore too (not top-only).
check("apply restore keeps maximized, popup allowed",
      rc3.apply_restore("hwnd:924") == "hwnd:924"
      and not rc3.wins["hwnd:924"]["minimized"]
      and rc3.wins["hwnd:924"]["maximized"]
      and rc3.apply_restore("hwnd:922") == "hwnd:922"
      and not rc3.wins["hwnd:922"]["minimized"])
ri.apply_payload(host_env(1, 2, "task-restore|hwnd:923"))
ri.apply_payload(host_env(1, 3, "task-restore|hwnd:924"))
rdrained = ri.drain()
check("guest apply drained task-restore exact",
      rdrained == [("task-restore", "hwnd:923"),
                   ("task-restore", "hwnd:924")]
      and rc3.apply_task_restore(rdrained[0][1])
          == "hwnd:923"
      and not rc3.wins["hwnd:923"]["maximized"]
      and rc3.apply_task_restore(rdrained[1][1])
          == "hwnd:924"
      and not rc3.wins["hwnd:924"]["minimized"]
      and not rc3.wins["hwnd:924"]["maximized"]
      and [r for r in rc3.guest_records()
           if r.startswith("win|hwnd:923|")][0]
          .split("|")[13] == "max:0")
rsnap = {k: dict(v) for k, v in rc3.wins.items()}
for name, fn in [
    ("restore not minimized",
     lambda: rc3.apply_restore("hwnd:921")),
    ("restore maximized only",
     lambda: rc3.apply_restore("hwnd:925")),
    ("restore stale window",
     lambda: rc3.apply_restore("hwnd:999")),
    ("restore empty id", lambda: rc3.apply_restore("")),
    ("restore non-string",
     lambda: rc3.apply_restore(None)),
    ("restore field too long",
     lambda: rc3.apply_restore("a" * (SEAT_MAX_ID + 1))),
    ("task-restore neither min nor max",
     lambda: rc3.apply_task_restore("hwnd:925")),
    ("task-restore popup window",
     lambda: rc3.apply_task_restore("hwnd:922")),
    ("task-restore stale window",
     lambda: rc3.apply_task_restore("hwnd:999")),
    ("task-restore empty id",
     lambda: rc3.apply_task_restore("")),
    ("task-restore non-string",
     lambda: rc3.apply_task_restore(None)),
    ("task-restore field too long",
     lambda: rc3.apply_task_restore(
         "a" * (SEAT_MAX_ID + 1))),
]:
    check(f"refuse apply {name}",
          refused(fn) and rc3.wins == rsnap)
# drain purge: restore/task-restore truth landed
# guest-side before drain drops both whole
# (minimize precedent). Re-minimize/re-maximize via
# guest truth first so both can queue.
rc3.apply_payload(env(1, 9, "minimize|hwnd:921"))
rc3.apply_maximize("hwnd:925")
ri.apply_payload(host_env(1, 4, "click|hwnd:921"))
ri.apply_payload(host_env(1, 5, "task-restore|hwnd:925"))
rc3.apply_restore("hwnd:921")
rc3.apply_task_restore("hwnd:925")
check("drain drops restore/task-restore once landed",
      ri.drain() == [("focus", "hwnd:921")]
      and not rc3.wins["hwnd:921"]["minimized"]
      and not rc3.wins["hwnd:925"]["maximized"])

# guest applies drained focus into guest focused truth
# (2026-12-25 weave): click chain queues kind focus,
# but drain() handed it to a guest agent that did not
# exist in the model -- no apply path, focused truth
# only ever changed on a guest win record, so a host
# task-button click never landed in the truth both
# faces paint (restore hop precedent exact). Real
# guest kind 1: restore if iconic, foreground sole.
fc3 = HostSeatConsumer(session=7)
for lsn, rec in enumerate([
        f"tray-add|tray:identity|sid={SID} session=1",
        "tray-add|tray:profile|C:\\Users\\mikal",
        "tray-add|tray:start|Start",
        "win|hwnd:931|calc|Calc|0|931|-|top|0|-|0|1|max:1",
        "win|hwnd:932|calc|Menu|0|932|hwnd:931|popup|0|-|1|0",
        "win|hwnd:933|note|Note|1|933|-|top|0|-|0|0",
        "win|hwnd:934|wordpad|Doc|0|934|-|top|0|-|0|1|max:1",
        ], 1):
    fc3.apply_payload(env(1, lsn, rec))
fi = GuestSeatIntentConsumer(session=7, truth=fc3,
                             bound=BOUND)
fi.apply_payload(host_env(1, 1, "click|hwnd:931"))
fdrained = fi.drain()
check("guest apply drained focus exact",
      fdrained == [("restore", "hwnd:931"),
                   ("focus", "hwnd:931")]
      and fc3.apply_restore(fdrained[0][1]) == "hwnd:931"
      and fc3.apply_focus(fdrained[1][1]) == "hwnd:931"
      and fc3.focused_id() == "hwnd:931"
      and not fc3.wins["hwnd:933"]["focused"]
      and fc3.wins["hwnd:931"]["maximized"]
      and [r for r in fc3.guest_records()
           if r.startswith("win|hwnd:931|")][0]
          .split("|")[4] == "1")
check("build_state paints guest-applied focus exact",
      "win|hwnd:931|calc|Calc|1|931|-|top|0|-|0|0|-|max:1"
      in sb.build_state(fc3.guest_records(), [], True))
# focus apply restores iconic target itself (kind 1
# exact), maximized kept, other focused clears whole.
check("apply focus restores minimized, clears other",
      fc3.apply_focus("hwnd:934") == "hwnd:934"
      and fc3.focused_id() == "hwnd:934"
      and not fc3.wins["hwnd:934"]["minimized"]
      and fc3.wins["hwnd:934"]["maximized"]
      and not fc3.wins["hwnd:931"]["focused"])
check("apply focus popup target allowed",
      fc3.apply_focus("hwnd:932") == "hwnd:932"
      and fc3.focused_id() == "hwnd:932")
fsnap = {k: dict(v) for k, v in fc3.wins.items()}
for name, fn in [
    ("already focused", lambda: fc3.apply_focus("hwnd:932")),
    ("stale window", lambda: fc3.apply_focus("hwnd:999")),
    ("empty id", lambda: fc3.apply_focus("")),
    ("non-string", lambda: fc3.apply_focus(None)),
    ("field too long",
     lambda: fc3.apply_focus("a" * (SEAT_MAX_ID + 1))),
]:
    check(f"refuse apply focus {name}",
          refused(fn) and fc3.wins == fsnap)
# env|guest focus is now the re-origination verb
# (apply-loop hop): already-focused refuses whole,
# a real flip lands sole-focused + minimized clears.
check("env guest focus already-focused refuses whole",
      refused(lambda: fc3.apply_payload(
          env(1, 8, "focus|hwnd:932")))
      and fc3.wins == fsnap and fc3.lsn == 7)
check("env guest focus flip lands sole-focused",
      fc3.apply_payload(env(1, 8, "focus|hwnd:931"))
      == b"epoch=1 lsn=8 established=false\n"
      and fc3.focused_id() == "hwnd:931"
      and not fc3.wins["hwnd:932"]["focused"])
# drain purge: focused truth landed guest-side before
# drain drops the pending focus whole (restore
# precedent).
fi.apply_payload(host_env(1, 2, "click|hwnd:933"))
fc3.apply_focus("hwnd:933")
check("drain drops focus once truth landed",
      fi.drain() == [] and fc3.focused_id() == "hwnd:933")

# guest applies drained jump against guest Jump List
# truth (2026-12-25 weave): host click queues kind jump
# key only, but drain() handed it to a guest agent that
# did not exist in the model -- no apply path, so the
# kind-16 key lookup / originated-target resolution
# never happened here (focus hop precedent exact).
jc3 = HostSeatConsumer(session=7)
for lsn, rec in enumerate([
        f"tray-add|tray:identity|sid={SID} session=1",
        "tray-add|tray:profile|C:\\Users\\mikal",
        "tray-add|tray:start|Start",
        "jump-add|notepad|recent|0|a.txt|C:\\a.txt",
        "jump-add|notepad|pinned|1|b.txt|C:\\b.txt",
        ], 1):
    jc3.apply_payload(env(1, lsn, rec))
ji = GuestSeatIntentConsumer(session=7, truth=jc3,
                             bound=BOUND)
ji.apply_payload(host_env(1, 1, "jump|notepad|recent|0"))
jdrained = ji.drain()
jentry = jc3.apply_jump(jdrained[0][1]) \
    if jdrained else {}
jentry["target"] = "mutated"
check("guest apply drained jump exact, copy isolated",
      jdrained == [("jump", "notepad:recent:0")]
      and jentry == {"label": "a.txt",
                     "target": "mutated"}
      and jc3.jumps[("notepad", "recent", 0)] ==
          {"label": "a.txt", "target": "C:\\a.txt"})
check("apply jump pinned entry exact, truth kept",
      jc3.apply_jump("notepad:pinned:1") ==
          {"label": "b.txt", "target": "C:\\b.txt"}
      and len(jc3.jumps) == 2)
jsnap3 = {k: dict(v) for k, v in jc3.jumps.items()}
for name, fn in [
    ("stale key", lambda: jc3.apply_jump(
        "notepad:recent:9")),
    ("bad section", lambda: jc3.apply_jump(
        "notepad:frequent:0")),
    ("order 16", lambda: jc3.apply_jump(
        "notepad:recent:16")),
    ("order leading zero", lambda: jc3.apply_jump(
        "notepad:recent:01")),
    ("marker app", lambda: jc3.apply_jump(
        "tray:start:recent:0")),
    ("app upper", lambda: jc3.apply_jump(
        "Notepad:recent:0")),
    ("empty key", lambda: jc3.apply_jump("")),
    ("non-string", lambda: jc3.apply_jump(None)),
    ("extra field", lambda: jc3.apply_jump(
        "notepad:recent:0:extra")),
    ("app too long", lambda: jc3.apply_jump(
        "a" * (SEAT_MAX_ID + 1) + ":recent:0")),
]:
    check(f"refuse apply jump {name}",
          refused(fn) and jc3.jumps == jsnap3)
check("env guest jump wire verb refuses whole",
      refused(lambda: jc3.apply_payload(
          env(1, 6, "jump|notepad|recent|0")))
      and jc3.jumps == jsnap3 and jc3.lsn == 5)
# drain purge: jump key left guest truth before drain
# drops the pending jump whole (pin precedent).
ji.apply_payload(host_env(1, 2, "jump|notepad|pinned|1"))
jc3.apply_payload(env(1, 6, "jump-remove|notepad|pinned|1"))
check("drain drops jump once key left truth",
      ji.drain() == []
      and refused(lambda: jc3.apply_jump(
          "notepad:pinned:1")))

# guest applies drained launch against guest svc88
# catalog truth (2026-12-25 weave): host click queues
# kind launch id only, intent arm does no catalog
# check, but drain() handed it to a guest agent that
# did not exist in the model -- no apply path, so the
# kind-11 registry resolution / fail-closed unknown
# app never happened here (jump hop precedent exact).
lc3 = HostSeatConsumer(session=7)
for lsn, rec in enumerate([
        f"tray-add|tray:identity|sid={SID} session=1",
        "tray-add|tray:profile|C:\\Users\\mikal",
        "tray-add|tray:start|Start",
        "app|notepad|Notepad|notepad|-|guest|guest|"
        "profile:mikal|save:notepad|1",
        "app|steam|Steam|steam|-|guest|guest|"
        "profile:mikal|save:steam|1",
        ], 1):
    lc3.apply_payload(env(1, lsn, rec))
li = GuestSeatIntentConsumer(session=7, truth=lc3,
                             bound=BOUND)
li.apply_payload(host_env(1, 1, "launch|notepad|guest"))
ldrained = li.drain()
lentry = lc3.apply_launch(ldrained[0][1]) \
    if ldrained else {}
lentry["name"] = "mutated"
check("guest apply drained launch exact, copy isolated",
      ldrained == [("launch", "notepad")]
      and lentry == {"id": "notepad", "name": "mutated",
                     "icon_ref": "notepad",
                     "icon_sha256": "-",
                     "profile_ref": "profile:mikal",
                     "save_ref": "save:notepad",
                     "start": True}
      and lc3.apps["notepad"]["name"] == "Notepad")
check("apply launch second app exact, truth kept",
      lc3.apply_launch("steam")["save_ref"] == "save:steam"
      and len(lc3.apps) == 2)
lsnap3 = {k: dict(v) for k, v in lc3.apps.items()}
for name, fn in [
    ("stale app", lambda: lc3.apply_launch("calc")),
    ("marker app", lambda: lc3.apply_launch("tray:start")),
    ("app upper", lambda: lc3.apply_launch("Notepad")),
    ("empty id", lambda: lc3.apply_launch("")),
    ("non-string", lambda: lc3.apply_launch(None)),
    ("app too long",
     lambda: lc3.apply_launch("a" * (SEAT_MAX_ID + 1))),
]:
    check(f"refuse apply launch {name}",
          refused(fn) and lc3.apps == lsnap3)
check("env guest launch wire verb refuses whole",
      refused(lambda: lc3.apply_payload(
          env(1, 6, "launch|notepad|guest")))
      and lc3.apps == lsnap3 and lc3.lsn == 5)
# app left catalog truth before apply: drain keeps the
# launch (vmci-seat exact) and apply refuses stale-app
# whole instead of inventing a path or vanishing.
li.apply_payload(host_env(1, 2, "launch|steam|guest"))
lc3.apply_payload(env(1, 6, "app-remove|steam"))
check("drain keeps launch, apply refuses once app left",
      li.drain() == [("launch", "steam")]
      and refused(lambda: lc3.apply_launch("steam"))
      and "steam" not in lc3.apps)

# guest applies drained tray/start against guest tray
# truth (2026-12-25 weave): host click queues kind
# tray/tray-context/tray-dblclick/tray-middleclick/
# start + id only, but drain() handed it to a guest
# agent that did not exist in the model -- no apply
# path, so the kind 7/8/9/10 originated-owner callback
# resolution and kind 2 Start resolution never
# happened here (launch hop precedent exact).
tc3 = HostSeatConsumer(session=7)
for lsn, rec in enumerate([
        f"tray-add|tray:identity|sid={SID} session=1",
        "tray-add|tray:profile|C:\\Users\\mikal",
        "tray-add|tray:start|Start",
        "tray-add|tray:vol|Volume|hwnd:9301|uid:7|"
        "cb:32769|ver:4",
        "tray-add|tray:net|Network",
        ], 1):
    tc3.apply_payload(env(1, lsn, rec))
ti = GuestSeatIntentConsumer(session=7, truth=tc3,
                             bound=BOUND)
ti.apply_payload(host_env(1, 1, "tray-click|tray:vol"))
ti.apply_payload(host_env(1, 2, "tray-context|tray:vol"))
ti.apply_payload(host_env(1, 3, "tray-click|tray:start"))
tdrained = ti.drain()
tentry = tc3.apply_tray(*tdrained[0]) if tdrained else {}
tentry["owner"] = (1, 2, 3, 4)
check("guest apply drained tray exact, copy isolated",
      tdrained == [("tray", "tray:vol"),
                   ("tray-context", "tray:vol"),
                   ("start", "tray:start")]
      and tentry == {"id": "tray:vol", "kind": "tray",
                     "owner": (1, 2, 3, 4)}
      and tc3.tray["tray:vol"]["owner"]
          == (9301, 7, 32769, 4))
check("apply tray context/dbl/middle kinds exact",
      tc3.apply_tray("tray-context", "tray:vol")["kind"]
          == "tray-context"
      and tc3.apply_tray("tray-dblclick", "tray:vol")
          ["owner"] == (9301, 7, 32769, 4)
      and tc3.apply_tray("tray-middleclick", "tray:vol")
          ["id"] == "tray:vol"
      and len(tc3.tray) == 5)
check("guest apply drained start exact, truth kept",
      tc3.apply_start(tdrained[2][1]) == "tray:start"
      and "tray:start" in tc3.tray)
tsnap3 = {k: dict(v) for k, v in tc3.tray.items()}
for name, fn in [
    ("bad kind", lambda: tc3.apply_tray(
        "tray-hover", "tray:vol")),
    ("start as tray kind", lambda: tc3.apply_tray(
        "start", "tray:vol")),
    ("marker tray", lambda: tc3.apply_tray(
        "tray", "tray:identity")),
    ("start marker as tray", lambda: tc3.apply_tray(
        "tray-context", "tray:start")),
    ("bad id shape", lambda: tc3.apply_tray(
        "tray", "vol")),
    ("bad id char", lambda: tc3.apply_tray(
        "tray", "tray:vo l")),
    ("stale tray", lambda: tc3.apply_tray(
        "tray", "tray:ghost")),
    ("no owner", lambda: tc3.apply_tray(
        "tray", "tray:net")),
    ("empty id", lambda: tc3.apply_tray("tray", "")),
    ("non-string", lambda: tc3.apply_tray("tray", None)),
    ("id too long", lambda: tc3.apply_tray(
        "tray", "tray:" + "a" * SEAT_MAX_ID)),
    ("start wrong id", lambda: tc3.apply_start(
        "tray:vol")),
    ("start empty", lambda: tc3.apply_start("")),
    ("start non-string", lambda: tc3.apply_start(None)),
]:
    check(f"refuse apply tray/start {name}",
          refused(fn) and tc3.tray == tsnap3)
check("env guest tray-click wire verb refuses whole",
      refused(lambda: tc3.apply_payload(
          env(1, 6, "tray-click|tray:vol")))
      and tc3.tray == tsnap3 and tc3.lsn == 5)
# icon/marker left tray truth before drain drops the
# pending tray/start whole; apply then refuses stale.
ti.apply_payload(host_env(1, 4, "tray-click|tray:vol"))
ti.apply_payload(host_env(1, 5, "tray-click|tray:start"))
tc3.apply_payload(env(1, 6, "tray-remove|tray:vol"))
tc3.apply_payload(env(1, 7, "tray-remove|tray:start"))
check("drain drops tray/start once truth left, apply stale",
      ti.drain() == []
      and refused(lambda: tc3.apply_tray(
          "tray", "tray:vol"))
      and refused(lambda: tc3.apply_start("tray:start")))

# guest applies drained close against guest window
# truth (2026-12-25 weave): host task-button Close
# queues kind close id only, but drain() handed it
# to a guest agent that did not exist in the model
# -- no apply path, so the WM_CLOSE post to the
# originated window never happened here (tray/start
# hop precedent exact). Post-only: truth stays
# until a guest win-remove record, app may refuse.
cc3 = HostSeatConsumer(session=7)
for lsn, rec in enumerate([
        f"tray-add|tray:identity|sid={SID} session=1",
        "tray-add|tray:profile|C:\\Users\\mikal",
        "tray-add|tray:start|Start",
        "win|hwnd:941|calc|Calc|1|941|-|top|0|-|0|0",
        "win|hwnd:942|notepad|doc|0|942|-|top|0|-|0|0",
        "win|hwnd:943|notepad|Save|0|943|hwnd:942|"
        "owned|1|-",
        ], 1):
    cc3.apply_payload(env(1, lsn, rec))
ci = GuestSeatIntentConsumer(session=7, truth=cc3,
                             bound=BOUND)
ci.apply_payload(host_env(1, 1, "task-close|hwnd:941"))
cdrained = ci.drain()
centry = cc3.apply_close(cdrained[0][1]) \
    if cdrained else {}
centry["title"] = "mutated"
check("guest apply drained close exact, copy isolated",
      cdrained == [("close", "hwnd:941")]
      and centry == {"id": "hwnd:941", "group": "calc",
                     "title": "mutated",
                     "focused": True, "surface": 941,
                     "owner": "-", "kind": "top",
                     "modal": False, "geom": None,
                     "grab": False,
                     "minimized": False,
                     "maximized": False,
                     "flashing": False,
                     "fullscreen": False,
                     "tooltip": None}
      and cc3.wins["hwnd:941"]["title"] == "Calc")
check("apply close post-only, window still paintable",
      cc3.apply_close("hwnd:941")["id"] == "hwnd:941"
      and "hwnd:941" in cc3.wins
      and cc3.taskbar().get("calc") == ["hwnd:941"]
      and any(r.startswith("win|hwnd:941|")
              for r in cc3.guest_records()))
csnap3 = {k: dict(v) for k, v in cc3.wins.items()}
for name, fn in [
    ("stale window", lambda: cc3.apply_close(
        "hwnd:999")),
    ("marker start", lambda: cc3.apply_close(
        "tray:start")),
    ("marker identity", lambda: cc3.apply_close(
        "tray:identity")),
    ("not task window owned", lambda: cc3.apply_close(
        "hwnd:943")),
    ("modal open", lambda: cc3.apply_close(
        "hwnd:942")),
    ("empty id", lambda: cc3.apply_close("")),
    ("non-string", lambda: cc3.apply_close(None)),
    ("id too long", lambda: cc3.apply_close(
        "hwnd:" + "9" * SEAT_MAX_ID)),
]:
    check(f"refuse apply close {name}",
          refused(fn) and cc3.wins == csnap3)
check("env guest task-close wire verb refuses whole",
      refused(lambda: cc3.apply_payload(
          env(1, 7, "task-close|hwnd:941")))
      and cc3.wins == csnap3 and cc3.lsn == 6)
# window left truth before drain drops the pending
# close whole (generic purge); apply then refuses
# stale instead of posting to a gone window.
ci.apply_payload(host_env(1, 2, "task-close|hwnd:941"))
cc3.apply_payload(env(1, 7, "win-remove|hwnd:941"))
check("drain drops close once truth left, apply stale",
      ci.drain() == []
      and refused(lambda: cc3.apply_close("hwnd:941"))
      and "hwnd:941" not in cc3.wins)

# guest shell agent originates markers + snapshot whole:
# identity/profile/start first, pre-validated, one epoch
agent = GuestShellAgent(session=7, epoch=1, bound=BOUND)
check("agent markers exact + established false",
      agent.marker_records() == [
          f"tray-add|tray:identity|sid={SID} session=1",
          "tray-add|tray:profile|C:\\Users\\mikal",
          "tray-add|tray:start|Start"]
      and agent.established is False
      and not agent.snapshot_sent)
for name, bad in [("bad sid", ("X-1-5", 1, "C:\\Users\\mikal")),
                  ("session zero", (SID, 0, "C:\\Users\\mikal")),
                  ("session bool", (SID, True, "C:\\Users\\mikal")),
                  ("profile pipe", (SID, 1, "C:\\a|b")),
                  ("profile blank", (SID, 1, "  ")),
                  ("profile long", (SID, 1, "C" * 129))]:
    check(f"agent refuses bound {name}", refused(
        lambda b=bad: GuestShellAgent(7, 1, b)))
# live record before snapshot refuses, nothing framed
ga2, gb2 = socket.socketpair()
check("agent record before snapshot refuses",
      refused(lambda: agent.send_record(
          ga2, "win|hwnd:1|calc|Calc|1|1"))
      and agent.originator.lsn == 0
      and agent.originator.seq == 0)
# snapshot with a refusing record: whole refuses
# pre-send, seq/lsn untouched, no bytes on the wire
ga2.settimeout(0.3)
check("agent bad snapshot refuses whole pre-send",
      refused(lambda: agent.send_snapshot(ga2, [
          "win|hwnd:1|calc|Calc|1|1",
          "win|hwnd:1|calc|Dup|0|2"]))
      and agent.originator.lsn == 0
      and not agent.snapshot_sent)
try:
    wire = ga2.recv(4096)
except socket.timeout:
    wire = b""
check("agent bad snapshot sent no bytes", wire == b"")
ga2.settimeout(5)
# caller-owned marker record refuses pre-send
check("agent marker record refuses",
      refused(lambda: agent.send_snapshot(ga2, [
          "tray-add|tray:start|Start"]))
      and agent.originator.lsn == 0)
# unwired svc89 in snapshot refuses pre-send fail closed
check("agent unwired svc89 snapshot refuses",
      refused(lambda: agent.send_snapshot(ga2, [
          "svc89 launch|calc|guest|native|prof|save|"
          "sess-1|explicit established=false"]))
      and agent.originator.lsn == 0)
ga2.close(); gb2.close()
# e2e: agent -> forwarder (ring + seat) -> host truth;
# markers land first so bound intent gate passes after
aring = bytearray(65536)
aseat = HostSeatConsumer(session=7)
afwd = GuestForwarder(session=7, ring=aring, seat=aseat)
aa2, ab2 = socket.socketpair()
aresults = []
def aserve():
    for _ in range(6):
        try:
            aresults.append(
                afwd.forward_one(ab2, lambda q: q))
        except ValueError as e:
            aresults.append(str(e))
at = threading.Thread(target=aserve); at.start()
aacks = agent.send_snapshot(aa2, [
    "guest|awake",
    "win|hwnd:941|calc|Calc|1|941"])
check("agent snapshot acks markers first",
      aacks == [f"epoch=1 lsn={n} established=false\n"
                .encode() for n in range(1, 6)]
      and agent.snapshot_sent
      and aseat.tray["tray:identity"]["tip"]
          == f"sid={SID} session=1"
      and aseat.tray["tray:profile"]["tip"]
          == "C:\\Users\\mikal"
      and "tray:start" in aseat.tray
      and aseat.guest_awake
      and aseat.focused_id() == "hwnd:941")
check("agent second snapshot refuses",
      refused(lambda: agent.send_snapshot(aa2, [])))
check("agent live record after snapshot acked",
      agent.send_record(aa2, "minimize|hwnd:941")
      == b"epoch=1 lsn=6 established=false\n"
      and aseat.wins["hwnd:941"]["minimized"])
check("agent live marker record refuses",
      refused(lambda: agent.send_record(
          aa2, "tray-remove|tray:start")))
at.join(5)
check("agent forwarder done, ring holds snapshot",
      not at.is_alive() and afwd.refused == 0
      and len(aresults) == 6)
areader = HostRingReader(
    session=7, ring=bytes(aring[:afwd.offset]))
areplay = HostSeatConsumer(session=7)
aacks2 = areader.poll_seat(areplay)
check("agent ring replay rebuilds bound truth",
      len(aacks2) == 6
      and areplay.tray["tray:identity"]["tip"]
          == f"sid={SID} session=1"
      and areplay.wins["hwnd:941"]["minimized"])
# bound intent consumer accepts against agent truth
aintent = GuestSeatIntentConsumer(
    session=7, truth=aseat, bound=BOUND)
aintent.apply_payload(
    b"env|host|1|1|tray-click|tray:start")
check("agent truth passes bound start intent",
      aintent.drain() == [("start", "tray:start")])
# epoch restart: new agent re-originates markers,
# consumer reset clears old truth first
agent2 = GuestShellAgent(session=7, epoch=2, bound=BOUND)
aa3, ab3 = socket.socketpair()
def aserve2():
    for _ in range(3):
        afwd.forward_one(ab3, lambda q: q)
at2 = threading.Thread(target=aserve2); at2.start()
agent2.send_snapshot(aa3, [])
at2.join(5)
check("agent epoch restart re-originates markers",
      not at2.is_alive() and aseat.epoch == 2
      and aseat.wins == {} and not aseat.guest_awake
      and "tray:identity" in aseat.tray
      and "tray:start" in aseat.tray)

# host presenter publish from seat truth: every
# build_state input derived from the consumer the
# agent fed -- awake/catalog/armed never hand-fed.
import tempfile
pdir = tempfile.mkdtemp()
ppath = os.path.join(pdir, "shell-state.txt")
pseat = HostSeatConsumer(session=7)
pagent = GuestShellAgent(session=7, epoch=1, bound=BOUND)
pfwd = GuestForwarder(session=7, ring=bytearray(65536),
                      seat=pseat)
pa, pb_ = socket.socketpair()
presults = []
def pserve():
    for _ in range(8):
        presults.append(pfwd.forward_one(pb_, lambda q: q))
pt = threading.Thread(target=pserve); pt.start()
pagent.send_snapshot(pa, [
    "guest|awake",
    "app|calc|Calculator|calc|-|guest|guest|"
    "profile:mikal|save:calc|1",
    "win|hwnd:941|calc|Calculator|1|941",
    "win|hwnd:942|notepad|notes|0|942",
    "pin-add|calc|0"])
pt.join(5)
presenter = HostSeatPresenter(pseat, armed=BOUND)
ptext = presenter.publish(ppath, host_catalog_records=[
    "app|dolphin|Dolphin|dolphin|-|host|host|"
    "profile:mikal|save:dolphin|1"])
pparsed = sb.plasma_shell.parse_state(ptext)
pbuttons = sb.plasma_shell.task_buttons(pparsed)
check("presenter paints agent focus/taskbar truth",
      not pt.is_alive() and pfwd.refused == 0
      and [b["id"] for b in pbuttons]
          == ["hwnd:941", "hwnd:942"]
      and [b["pressed"] for b in pbuttons] == [True, False]
      and open(ppath).read() == ptext
      and "established=false" in ptext)
check("presenter paints guest catalog + host union",
      {e["id"] for e in sb.plasma_shell.start_menu(pparsed)}
          >= {"calc", "dolphin"}
      and [e["id"] for e in
           sb.plasma_shell.pinned_buttons(pparsed)] == ["calc"]
      and sb.plasma_shell.pinned_buttons(pparsed)[0]["pressed"]
      and sb.plasma_shell.start_route(pparsed)
          == "start route=host-menu+guest-intent "
             "tray-click|tray:start"
      and sb.session_markers(pparsed)[0]["sid"] == SID)
# guest applies drained focus intent; republish paints
# pressed state moved, both faces same truth
pseat.apply_focus("hwnd:942")
ptext2 = presenter.publish(ppath)
check("presenter focus sync paints back after apply",
      [b["pressed"] for b in sb.plasma_shell.task_buttons(
          sb.plasma_shell.parse_state(ptext2))]
          == [False, True]
      and open(ppath).read() == ptext2)
# armed mismatch refuses whole, old state untouched exact
check("presenter armed mismatch refuses, file untouched",
      refused(lambda: HostSeatPresenter(
          pseat, armed=(SID, 2, "C:\\Users\\mikal")
          ).publish(ppath))
      and open(ppath).read() == ptext2)
# host catalog conflict vs guest truth refuses whole
check("presenter catalog conflict refuses, file untouched",
      refused(lambda: presenter.publish(
          ppath, host_catalog_records=[
              "app|calc|Other|calc|-|host|host|"
              "profile:mikal|save:calc|1"]))
      and open(ppath).read() == ptext2)
# no epoch landed: refuse, never paint empty guest face
check("presenter no seat truth refuses",
      refused(lambda: HostSeatPresenter(
          HostSeatConsumer(session=7)).publish(
              os.path.join(pdir, "never.txt")))
      and not os.path.exists(os.path.join(pdir, "never.txt")))
check("presenter bad armed tuple refuses",
      refused(lambda: HostSeatPresenter(
          pseat, armed=("X-1-5", 1, "C:\\Users\\mikal"))))
# epoch-2 restart truth (aseat above): markers bound,
# asleep until re-originated -- presenter paints the
# honest asleep, Start route gated, no windows faked
apath = os.path.join(pdir, "restart-state.txt")
atext = HostSeatPresenter(aseat, armed=BOUND).publish(apath)
aparsed = sb.plasma_shell.parse_state(atext)
check("presenter restart paints asleep bound truth",
      sb.plasma_shell.task_buttons(aparsed) == []
      and sb.plasma_shell.start_route(aparsed)
          == "start route=host-menu guest-asleep "
             "power-on-available"
      and sb.session_markers(aparsed)[0]["sid"] == SID
      and "established=false" in atext)
pa.close(); pb_.close()

# live publish loop: ring -> consumer -> presenter ->
# state file in one step; refusals roll offset/truth
# back whole, file untouched, same records retry.
lring = bytearray(65536)
lguest = HostSeatConsumer(session=7)
lfwd = GuestForwarder(session=7, ring=lring, seat=lguest)
lagent = GuestShellAgent(session=7, epoch=1, bound=BOUND)
la, lb = socket.socketpair()
def lserve(n):
    for _ in range(n):
        lfwd.forward_one(lb, lambda q: q)
lt = threading.Thread(target=lserve, args=(5,)); lt.start()
lagent.send_snapshot(la, [
    "guest|awake",
    "win|hwnd:941|calc|Calculator|1|941"])
lt.join(5)
lhost = HostSeatConsumer(session=7)
lreader = HostRingReader(session=7, ring=lring)
lloop = HostSeatLiveLoop(
    lreader, HostSeatPresenter(lhost, armed=BOUND))
lpath = os.path.join(pdir, "live-state.txt")
lacks, ltext = lloop.step(lpath)
lbuttons = sb.plasma_shell.task_buttons(
    sb.plasma_shell.parse_state(ltext))
check("live loop ring to state file one step",
      not lt.is_alive() and len(lacks) == 5
      and [b["id"] for b in lbuttons] == ["hwnd:941"]
      and [b["pressed"] for b in lbuttons] == [True]
      and open(lpath).read() == ltext
      and "established=false" in ltext
      and lhost.focused_id() == "hwnd:941")
# idle zero-tail step: no acks, no rewrite
check("live loop idle step leaves file exact",
      lloop.step(lpath) == ([], None)
      and open(lpath).read() == ltext)
# live record crosses ring, next step paints it
lt = threading.Thread(target=lserve, args=(1,)); lt.start()
lagent.send_record(la, "win|hwnd:942|notepad|notes|0|942")
lt.join(5)
lacks, ltext2 = lloop.step(lpath)
check("live loop paints live window record",
      len(lacks) == 1
      and [b["pressed"] for b in sb.plasma_shell.task_buttons(
          sb.plasma_shell.parse_state(ltext2))]
          == [True, False]
      and open(lpath).read() == ltext2)
# publish refusal (armed mismatch) after poll: offset
# and truth roll back, file untouched, retry paints
lt = threading.Thread(target=lserve, args=(1,)); lt.start()
lagent.send_record(la, "minimize|hwnd:942")
lt.join(5)
loffset = lreader.offset
lbad = HostSeatLiveLoop(lreader, HostSeatPresenter(
    lhost, armed=(SID, 2, "C:\\Users\\mikal")))
check("live loop publish refusal rolls back whole",
      refused(lambda: lbad.step(lpath))
      and lreader.offset == loffset
      and not lhost.wins["hwnd:942"]["minimized"]
      and open(lpath).read() == ltext2)
lacks, ltext3 = lloop.step(lpath)
check("live loop retry after refusal paints same record",
      len(lacks) == 1
      and lhost.wins["hwnd:942"]["minimized"]
      and open(lpath).read() == ltext3)
# refused inner mid-drain: earlier record in same step
# rolls back too, offset/truth/file untouched exact
bad_ring = bytearray(lring)
bad_at = lfwd.offset
raw = encode(KIND_SEAT, 7, 99,
             b"env|guest|1|8|win|hwnd:943|calc|C|0|943")
bad_ring[bad_at:bad_at + len(raw)] = raw
raw2 = encode(KIND_SEAT, 7, 100,
              b"env|guest|1|9|bogus-verb|x")
bad_ring[bad_at + len(raw):
         bad_at + len(raw) + len(raw2)] = raw2
breader = HostRingReader(session=7, ring=bad_ring)
breader.offset, breader.last_seat_seq = loffset, 6
bloop = HostSeatLiveLoop(
    breader, HostSeatPresenter(lhost, armed=BOUND))
check("live loop refused inner rolls step back whole",
      refused(lambda: bloop.step(lpath))
      and breader.offset == loffset
      and "hwnd:943" not in lhost.wins
      and open(lpath).read() == ltext3)
# session drift refuses at construction; run() bounded
# idle steps publish nothing new
check("live loop session drift refuses",
      refused(lambda: HostSeatLiveLoop(
          HostRingReader(session=9, ring=bytearray(1024)),
          HostSeatPresenter(lhost, armed=BOUND))))
check("live loop run bounded idle publishes none",
      lloop.run(lpath, 3) == []
      and open(lpath).read() == ltext3
      and refused(lambda: lloop.run(lpath, 0)))
# catch-up: truth pre-polled, first step publishes once
chost = HostSeatConsumer(session=7)
creader = HostRingReader(session=7, ring=bytes(lring))
creader.poll_seat(chost)
cpath = os.path.join(pdir, "catchup-state.txt")
cloop = HostSeatLiveLoop(
    creader, HostSeatPresenter(chost, armed=BOUND))
cacks, ctext = cloop.step(cpath)
check("live loop catch-up publishes pre-polled truth",
      cacks == [] and ctext is not None
      and open(cpath).read() == ctext
      and cloop.step(cpath) == ([], None))
# no epoch yet: idle, never paint empty guest face
npath = os.path.join(pdir, "never-live.txt")
nloop = HostSeatLiveLoop(
    HostRingReader(session=7, ring=bytearray(65536)),
    HostSeatPresenter(HostSeatConsumer(session=7),
                      armed=BOUND))
check("live loop no truth idles, no file",
      nloop.step(npath) == ([], None)
      and not os.path.exists(npath))
la.close(); lb.close()

# guest apply loop: drained host intents -> guest truth
# -> re-originated repaint -> host truth, one step.
# Previously drain() hand-dispatched in tests and no
# repaint crossed back (focus/maximize/task-order had
# no guest->host verb), so host face painted stale.
gagent = GuestShellAgent(session=7, epoch=1, bound=BOUND)
gtruth = HostSeatConsumer(session=7)
grecs = [
    "app|calc|Calculator|calc|-|guest|guest|"
    "profile:mikal|save:calc|1",
    "win|hwnd:951|calc|Calculator|1|951",
    "win|hwnd:952|notepad|notes|0|952",
    "win|hwnd:953|calc|Menu|0|953|hwnd:951|popup|0|-|1|0"]
for lsn, rec in enumerate(
        gagent.marker_records() + grecs, 1):
    gtruth.apply_payload(env(1, lsn, rec))
gintents = GuestSeatIntentConsumer(
    session=7, truth=gtruth, bound=BOUND)
gloop = GuestIntentApplyLoop(gagent, gintents)
check("apply loop construction drift refuses",
      refused(lambda: GuestIntentApplyLoop(
          GuestShellAgent(8, 1, BOUND), gintents))
      and refused(lambda: GuestIntentApplyLoop(
          gagent, GuestSeatIntentConsumer(
              session=7, truth=gtruth)))
      and refused(lambda: GuestIntentApplyLoop(
          gagent, GuestSeatIntentConsumer(
              session=7, truth=gtruth,
              bound=(SID, 2, "C:\\Users\\mikal"))))
      and gloop.established is False)
gintents.apply_payload(host_env(1, 1, "click|hwnd:952"))
check("apply loop step before snapshot refuses",
      refused(lambda: gloop.step(None))
      and gintents.pending == [("focus", "hwnd:952")])
ghost = HostSeatConsumer(session=7)
gfwd = GuestForwarder(session=7, ring=bytearray(65536),
                      seat=ghost)
ga3, gb3 = socket.socketpair()
def gserve():
    for _ in range(16):
        gfwd.forward_one(gb3, lambda q: q)
gt = threading.Thread(target=gserve); gt.start()
gagent.send_snapshot(ga3, ["guest|awake"] + grecs)
for lsn, rec in enumerate([
        "task-maximize|hwnd:952", "pin|calc",
        "task-order|hwnd:952|linux:firefox|hwnd:951",
        "dismiss|hwnd:953", "tray-click|tray:start",
        "launch|calc|guest"], 2):
    gintents.apply_payload(host_env(1, lsn, rec))
gapplied, grepaint = gloop.step(ga3)
check("apply loop applied + repaint exact",
      [(k, i) for k, i, r in gapplied] == [
          ("focus", "hwnd:952"),
          ("maximize", "hwnd:952"), ("pin", "calc"),
          ("task-order",
           "hwnd:952|linux:firefox|hwnd:951"),
          ("dismiss", "hwnd:953"),
          ("start", "tray:start"), ("launch", "calc")]
      and grepaint == [
          "focus|hwnd:952", "maximize|hwnd:952",
          "pin-add|calc|0",
          "task-order|hwnd:952|linux:firefox|hwnd:951",
          "grab|hwnd:953|0"]
      and gapplied[5][2] == "tray:start"
      and gapplied[6][2]["id"] == "calc"
      and gloop.unsent == [])
check("apply loop host truth flips landed",
      ghost.focused_id() == "hwnd:952"
      and ghost.wins["hwnd:952"]["maximized"]
      and ghost.pins == {"calc": 0}
      and ghost.task_order == [
          "hwnd:952", "linux:firefox", "hwnd:951"]
      and not ghost.wins["hwnd:953"]["grab"]
      and gtruth.focused_id() == "hwnd:952")
gpath = os.path.join(pdir, "apply-loop-state.txt")
gtext = HostSeatPresenter(ghost, armed=BOUND).publish(
    gpath)
gbuttons = sb.plasma_shell.task_buttons(
    sb.plasma_shell.parse_state(gtext))
check("apply loop presenter pressed both sides",
      {b["id"]: b["pressed"] for b in gbuttons}
          == {"hwnd:951": False, "hwnd:952": True}
      and [b["id"] for b in gbuttons]
          == ["hwnd:952", "hwnd:951"])
check("apply loop empty drain idles",
      gloop.step(ga3) == ([], []))
# rollback: minimize lands, maximize then refuses
# already-minimized at apply time -- whole step rolls
# back, pending restored, nothing sent.
gintents.apply_payload(host_env(1, 8, "click|hwnd:951"))
check("apply loop focus repaint step",
      gloop.step(ga3)[1] == ["focus|hwnd:951"]
      and ghost.focused_id() == "hwnd:951")
gintents.apply_payload(host_env(1, 9, "click|hwnd:951"))
gintents.apply_payload(
    host_env(1, 10, "task-maximize|hwnd:951"))
glsn = gagent.originator.lsn
check("apply loop refusal rolls back whole",
      refused(lambda: gloop.step(ga3))
      and not gtruth.wins["hwnd:951"]["minimized"]
      and gintents.pending == [("minimize", "hwnd:951"),
                               ("maximize", "hwnd:951")]
      and gagent.originator.lsn == glsn
      and not ghost.wins["hwnd:951"]["minimized"])
gintents.pending.pop()  # cause fixed: drop maximize
check("apply loop retry after fix paints minimize",
      gloop.step(ga3)[1] == ["minimize|hwnd:951"]
      and ghost.wins["hwnd:951"]["minimized"]
      and gtruth.wins["hwnd:951"]["minimized"])
# transport refusal mid-repaint: guest flip stands,
# unsent tail queued, step refuses until flush lands.
gintents.apply_payload(host_env(1, 11, "click|hwnd:952"))
class Boom:
    def sendall(self, data):
        raise ConnectionError("closed")
try:
    gloop.step(Boom()); gboom = False
except ConnectionError:
    gboom = True
check("apply loop transport refusal queues unsent",
      gboom and gloop.unsent == ["focus|hwnd:952"]
      and gtruth.focused_id() == "hwnd:952"
      and ghost.focused_id() == "hwnd:951"
      and refused(lambda: gloop.step(ga3)))
check("apply loop flush lands unsent exact",
      len(gloop.flush(ga3)) == 1 and gloop.unsent == []
      and ghost.focused_id() == "hwnd:952")
gt.join(5)
check("apply loop forwarder done exact",
      not gt.is_alive() and gfwd.refused == 0
      and ghost.lsn == 17)  # Boom frame consumed lsn 16, gap accepted
ga3.close(); gb3.close()
# new flip verbs refuse whole, truth/lsn untouched
gsnap = {k: dict(v) for k, v in ghost.wins.items()}
check("flip verbs refuse whole exact",
      all(refused(lambda r=r: ghost.apply_payload(
              env(1, 18, r))) for r in [
          "maximize|hwnd:952", "maximize|hwnd:951",
          "unmaximize|hwnd:951", "focus|hwnd:999",
          "task-order|hwnd:999", "task-order|linux:x",
          "task-order|hwnd:953"])
      and ghost.wins == gsnap and ghost.lsn == 17
      and ghost.task_order == [
          "hwnd:952", "linux:firefox", "hwnd:951"])

# host intent dispatch: sink lines -> vsock originator
# -> guest consumer -> apply loop repaint -> host paint.
# Previously sink svc86 lines were hand-fed env|host in
# tests and sink_to_seat dropped task-order whole.
dagent = GuestShellAgent(session=7, epoch=1, bound=BOUND)
drecs = ["guest|awake",
         "win|hwnd:961|calc|Calculator|1|961",
         "win|hwnd:962|notepad|notes|0|962"]
dtruth = HostSeatConsumer(session=7)
for lsn, rec in enumerate(
        dagent.marker_records() + drecs, 1):
    dtruth.apply_payload(env(1, lsn, rec))
dintents = GuestSeatIntentConsumer(
    session=7, truth=dtruth, bound=BOUND)
dloop = GuestIntentApplyLoop(dagent, dintents)
dhost = HostSeatConsumer(session=7)
dfwd = GuestForwarder(session=7, ring=bytearray(65536),
                      seat=dhost)
da, db = socket.socketpair()
def dserve():
    for _ in range(8):
        dfwd.forward_one(db, lambda q: q)
dt = threading.Thread(target=dserve); dt.start()
dagent.send_snapshot(da, drecs)
dpresenter = HostSeatPresenter(dhost, armed=BOUND)
dpath = os.path.join(pdir, "dispatch-state.txt")
dstate = dpresenter.publish(dpath)
ddispatch = HostSeatIntentDispatch(
    HostSeatIntentOriginator(session=7, epoch=1))
check("dispatch construction origin refuses",
      refused(lambda: HostSeatIntentDispatch(
          GuestSeatOriginator(session=7, epoch=1)))
      and ddispatch.established is False
      and refused(lambda: HostSeatIntentDispatch.records(
          ["svc86 bogus-verb|x"]))
      and HostSeatIntentDispatch.records(
          ["route=linux", "task-order|hwnd:961"]) == [
              "task-order|hwnd:961"])
ha2, hb2 = socket.socketpair()
def intent_serve(n=1):
    t = threading.Thread(
        target=lambda: [dintents.serve_one(hb2)
                        for _ in range(n)])
    t.start(); return t
it = intent_serve()
dlines, dsent = ddispatch.dispatch(
    ha2, dstate, "click hwnd:962 route=guest-focus",
    armed=BOUND)
it.join(5)
check("dispatch click crosses exact",
      dsent == ["click|hwnd:962"]
      and dintents.pending == [("focus", "hwnd:962")]
      and not it.is_alive())
check("dispatch apply repaint paints pressed",
      dloop.step(da)[1] == ["focus|hwnd:962"]
      and dhost.focused_id() == "hwnd:962")
dstate = dpresenter.publish(dpath)
dbuttons = sb.plasma_shell.task_buttons(
    sb.plasma_shell.parse_state(dstate))
check("dispatch presenter pressed both sides",
      {b["id"]: b["pressed"] for b in dbuttons}
          == {"hwnd:961": False, "hwnd:962": True})
it = intent_serve()
dlines, dsent = ddispatch.dispatch(
    ha2, dstate,
    "task-reorder hwnd:962 index=0 "
    "route=seat-task-order order=[hwnd:962,hwnd:961]",
    armed=BOUND)
it.join(5)
check("dispatch task-order crosses (sink_to_seat drops)",
      dsent == ["task-order|hwnd:962|hwnd:961"]
      and dintents.pending == [
          ("task-order", "hwnd:962|hwnd:961")]
      and not it.is_alive())
check("dispatch order repaint paints order",
      dloop.step(da)[1] == ["task-order|hwnd:962|hwnd:961"]
      and dhost.task_order == ["hwnd:962", "hwnd:961"]
      and [b["id"] for b in sb.plasma_shell.task_buttons(
          sb.plasma_shell.parse_state(
              dpresenter.publish(dpath)))]
          == ["hwnd:962", "hwnd:961"])
dlsn = ddispatch.originator.lsn
check("dispatch refused sink sends nothing",
      ddispatch.dispatch(
          ha2, dstate, "click hwnd:999 route=guest-focus",
          armed=BOUND)[0][0].startswith("refused")
      and ddispatch.dispatch(
          ha2, dstate, "click hwnd:961 route=guest-focus",
          armed=(SID, 2, "C:\\Users\\mikal"))[1] == []
      and ddispatch.originator.lsn == dlsn
      and dintents.pending == [])
dt.join(5)
check("dispatch forwarder done exact",
      not dt.is_alive() and dfwd.refused == 0
      and dhost.lsn == 8 and dintents.lsn == 2)
da.close(); db.close(); ha2.close(); hb2.close()

# host toast dismiss/click-remove crosses env|host:
# sink toast-remove seat line -> dispatch -> guest
# pending -> apply loop -> toast-remove repaint ->
# host truth + presenter paint lose the toast.
# Previously dispatch dropped the line whole ([]),
# the intent consumer refused unknown-record, and
# persist_toast_remove edited the host state file
# only, so the next publish resurrected the toast.
tagent = GuestShellAgent(session=7, epoch=1, bound=BOUND)
trecs = ["guest|awake",
         "win|hwnd:971|calc|Calculator|1|971",
         "win|hwnd:972|notepad|notes|0|972",
         "toast-add|toast:save|hwnd:971|Saved",
         "toast-add|toast:msg|hwnd:972|Friend in game"]
ttruth = HostSeatConsumer(session=7)
for lsn, rec in enumerate(
        tagent.marker_records() + trecs, 1):
    ttruth.apply_payload(env(1, lsn, rec))
tintents = GuestSeatIntentConsumer(
    session=7, truth=ttruth, bound=BOUND)
tloop = GuestIntentApplyLoop(tagent, tintents)
thost = HostSeatConsumer(session=7)
tfwd = GuestForwarder(session=7, ring=bytearray(65536),
                      seat=thost)
ta, tb = socket.socketpair()
def tserve():
    for _ in range(11):
        tfwd.forward_one(tb, lambda q: q)
tt = threading.Thread(target=tserve); tt.start()
tagent.send_snapshot(ta, trecs)
tpresenter = HostSeatPresenter(thost, armed=BOUND)
tpath = os.path.join(pdir, "toast-state.txt")
tstate = tpresenter.publish(tpath)
check("toast state paints both exact",
      [b["id"] for b in sb.plasma_shell.toast_buttons(
          sb.plasma_shell.parse_state(tstate))]
      == ["toast:save", "toast:msg"]
      and HostSeatIntentDispatch.records(
          ["route=seat-toast",
           "toast-remove|toast:save"])
      == ["toast-remove|toast:save"])
tdispatch = HostSeatIntentDispatch(
    HostSeatIntentOriginator(session=7, epoch=1))
tha, thb = socket.socketpair()
def tintent_serve(n=1):
    t = threading.Thread(
        target=lambda: [tintents.serve_one(thb)
                        for _ in range(n)])
    t.start(); return t
it = tintent_serve()
tlines, tsent = tdispatch.dispatch(
    tha, tstate, "toast-dismiss|toast:save", armed=BOUND)
it.join(5)
check("dispatch toast-dismiss crosses exact",
      tsent == ["toast-remove|toast:save"]
      and tintents.pending
      == [("toast-remove", "toast:save")]
      and not it.is_alive())
check("toast apply repaint loses toast both sides",
      tloop.step(ta)[1] == ["toast-remove|toast:save"]
      and "toast:save" not in ttruth.toasts
      and "toast:save" not in thost.toasts)
tstate = tpresenter.publish(tpath)
check("toast publish does not resurrect",
      [b["id"] for b in sb.plasma_shell.toast_buttons(
          sb.plasma_shell.parse_state(tstate))]
      == ["toast:msg"])
# toast-click: click focus + remove cross together,
# repaint focus then toast-remove, owner pressed.
it = tintent_serve(2)
tlines, tsent = tdispatch.dispatch(
    tha, tstate, "toast-click|toast:msg", armed=BOUND)
it.join(5)
check("dispatch toast-click crosses click+remove",
      tsent == ["click|hwnd:972",
                "toast-remove|toast:msg"]
      and tintents.pending
      == [("focus", "hwnd:972"),
          ("toast-remove", "toast:msg")]
      and not it.is_alive())
check("toast-click apply repaints focus+remove exact",
      tloop.step(ta)[1] == ["focus|hwnd:972",
                            "toast-remove|toast:msg"]
      and thost.focused_id() == "hwnd:972"
      and thost.toasts == {} and ttruth.toasts == {})
# refusals whole: bad slug, stale, shape, drain purge
tlsn = tintents.lsn
check("toast intent refusals whole exact",
      all(refused(lambda r=r: tintents.apply_payload(
              env(1, tlsn + 1, r, origin="host")))
          for r in ["toast-remove|toast:Save",
                    "toast-remove|save",
                    "toast-remove|toast:save",
                    "toast-remove|toast:save|extra",
                    "toast-add|toast:x|hwnd:971|X"])
      and tintents.lsn == tlsn
      and tintents.pending == []
      and refused(lambda: ttruth.apply_toast_remove(
          "toast:save"))
      and refused(lambda: ttruth.apply_toast_remove(
          "bogus")))
ttruth.apply_payload(env(1, 99,
    "toast-add|toast:gone|hwnd:971|Gone"))
tintents.apply_payload(env(1, tlsn + 1,
    "toast-remove|toast:gone", origin="host"))
ttruth.apply_payload(env(1, 100, "win-remove|hwnd:971"))
check("toast drain purge on cascade exact",
      tintents.drain() == []
      and "toast:gone" not in ttruth.toasts)
tt.join(5)
check("toast forwarder done exact",
      not tt.is_alive() and tfwd.refused == 0)
ta.close(); tb.close(); tha.close(); thb.close()

# origination lands guest truth too: agent snapshot/
# live records previously crossed host-side only and
# tests hand-replayed them into guest truth, so a
# live-originated window was absent guest-side and
# the host click intent on it dead-ended.
oagent = GuestShellAgent(session=7, epoch=1, bound=BOUND)
otruth = HostSeatConsumer(session=7)
ointents = GuestSeatIntentConsumer(
    session=7, truth=otruth, bound=BOUND)
oloop = GuestIntentApplyLoop(oagent, ointents)
ohost = HostSeatConsumer(session=7)
ofwd = GuestForwarder(session=7, ring=bytearray(65536),
                      seat=ohost)
oa, ob = socket.socketpair()
def oserve():
    for _ in range(9):
        ofwd.forward_one(ob, lambda q: q)
ot = threading.Thread(target=oserve); ot.start()
check("originate before snapshot refuses exact",
      refused(lambda: oloop.originate(
          oa, "win|hwnd:981|calc|Calculator|1|981"))
      and otruth.wins == {} and otruth.epoch == 0
      and oagent.originator.lsn == 0
      and ohost.epoch == 0)
oacks = oloop.originate_snapshot(oa, [
    "guest|awake",
    "win|hwnd:981|calc|Calculator|1|981"])
check("originate snapshot lands both truths exact",
      len(oacks) == 5
      and otruth.epoch == ohost.epoch == 1
      and otruth.lsn == ohost.lsn == 5
      and otruth.wins == ohost.wins
      and otruth.tray == ohost.tray
      and otruth.focused_id() == "hwnd:981"
      and otruth.guest_awake and ohost.guest_awake)
oloop.originate(
    oa, "win|hwnd:982|notepad|notes|0|982")
check("originate live win lands both exact",
      otruth.lsn == ohost.lsn == 6
      and "hwnd:982" in otruth.wins
      and "hwnd:982" in ohost.wins)
ointents.apply_payload(host_env(1, 1, "click|hwnd:982"))
check("click on live-originated win crosses back",
      ointents.pending == [("focus", "hwnd:982")]
      and oloop.step(oa)[1] == ["focus|hwnd:982"]
      and ohost.focused_id() == "hwnd:982"
      and otruth.focused_id() == "hwnd:982")
olsn = oagent.originator.lsn
check("originate duplicate/stale/marker refuse whole",
      all(refused(lambda r=r: oloop.originate(oa, r))
          for r in [
              "win|hwnd:982|notepad|again|0|982",
              "win-remove|hwnd:999",
              "tray-add|tray:start|Start",
              "bogus-verb|x"])
      and oagent.originator.lsn == olsn
      and ohost.lsn == olsn
      and set(otruth.wins) == {"hwnd:981", "hwnd:982"}
      and set(ohost.wins) == {"hwnd:981", "hwnd:982"})
ointents.apply_payload(host_env(1, 2, "click|hwnd:981"))
try:
    oloop.step(Boom()); oboom = False
except ConnectionError:
    oboom = True
check("originate over unsent repaint refuses exact",
      oboom and oloop.unsent == ["focus|hwnd:981"]
      and refused(lambda: oloop.originate(
          oa, "win-remove|hwnd:982"))
      and "hwnd:982" in otruth.wins
      and len(oloop.flush(oa)) == 1
      and ohost.focused_id() == "hwnd:981")
oloop.originate(oa, "win-remove|hwnd:982")
check("originate after flush lands both exact",
      "hwnd:982" not in otruth.wins
      and "hwnd:982" not in ohost.wins
      and otruth.lsn == ohost.lsn
      == oagent.originator.lsn)
ot.join(5)
check("originate forwarder done exact",
      not ot.is_alive() and ofwd.refused == 0)
oa.close(); ob.close()

# svc89/svc90 origination through the apply loop:
# launch wiring previously had to be hand-matched on
# agent + guest truth separately, one-sided wiring
# dead-ending every route/sync record pre-send.
def mkloop(agent_kw, truth_kw):
    ag = GuestShellAgent(session=7, epoch=1,
                         bound=BOUND, **agent_kw)
    tr = HostSeatConsumer(session=7, **truth_kw)
    ic = GuestSeatIntentConsumer(session=7, truth=tr,
                                 bound=BOUND)
    return ag, tr, GuestIntentApplyLoop(ag, ic)
wired_kw = dict(launch_apps=lapps, launch_session_id="1")
check("apply loop launch drift refuses whole",
      all(refused(lambda a=a, t=t: mkloop(a, t))
          for a, t in [
              (wired_kw, {}), ({}, wired_kw),
              (wired_kw, dict(launch_apps=lapps,
                              launch_session_id="2")),
              (dict(launch_apps=[{"id": "x"}],
                    launch_session_id="1"),
               dict(launch_apps=[{"id": "x"}],
                    launch_session_id="1"))]))
lagent, ltruth, lloop = mkloop(wired_kw, wired_kw)
lhost2 = HostSeatConsumer(session=7, **wired_kw)
lfwd2 = GuestForwarder(session=7, ring=bytearray(65536),
                       seat=lhost2)
la2, lb2 = socket.socketpair()
def lserve2():
    for _ in range(7):
        lfwd2.forward_one(lb2, lambda q: q)
lt2 = threading.Thread(target=lserve2); lt2.start()
sync_line = ("svc90 sync|steam|profile:mikal|save:steam|"
             "1|0|1|0 established=false")
lacks = lloop.originate_snapshot(
    la2, [CAT[1], guest_intent, sync_line])
check("originate route+sync snapshot lands both exact",
      len(lacks) == 6
      and ltruth.lsn == lhost2.lsn == 6
      and ltruth.routes == lhost2.routes
      and ltruth.syncs == lhost2.syncs
      and ltruth.sync_records() == [sync_line]
      and lhost2.sync_records() == [sync_line]
      and "route-badge|notepad|guest|warm-guest"
      in ltruth.guest_records()
      and "route-badge|notepad|guest|warm-guest"
      in lhost2.guest_records())
lloop.originate(la2, reroute)
check("originate live re-route lands both exact",
      ltruth.lsn == lhost2.lsn
      == lagent.originator.lsn == 7
      and ltruth.launch_routes() == [reroute]
      and lhost2.launch_routes() == [reroute]
      and "route-badge|notepad|host|instant-local"
      in lhost2.guest_records())
lt2.join(5)
check("route/sync forwarder done exact",
      not lt2.is_alive() and lfwd2.refused == 0)
la2.close(); lb2.close()
uagent, utruth, uloop = mkloop({}, {})
ua, ub = socket.socketpair()
check("unwired route origination refuses pre-send exact",
      refused(lambda: uloop.originate_snapshot(
          ua, [guest_intent]))
      and uagent.originator.lsn == 0
      and utruth.epoch == 0 and utruth.routes == {})
ua.close(); ub.close()

# svc90 sync truth reaches the host watcher: presenter
# validates consumer sync_records through
# validate_capture_events and publish refuses stale
# sync whole (previously sync dead-ended in the
# consumer and publish painted over app-remove /
# profile-save drift).
spresenter = HostSeatPresenter(lhost2, armed=BOUND)
spath = os.path.join(tempfile.mkdtemp(), "state.txt")
sstate = spresenter.publish(spath)
check("presenter sync intents watcher-shaped exact",
      spresenter.sync_intents() == [{
          "ok": True, "id": "steam",
          "profile_ref": "profile:mikal",
          "save_ref": "save:steam", "session_id": "1",
          "counts": {"host-to-guest": 0,
                     "guest-to-host": 1, "deletes": 0},
          "established": False}]
      and "app|steam|" in sstate)
lhost2.apply_payload(env(1, 8, "app-remove|steam"))
check("publish refuses stale sync whole exact",
      refused(lambda: spresenter.publish(spath))
      and refused(lambda: spresenter.sync_intents())
      and open(spath).read() == sstate)
lhost2.apply_payload(env(1, 9,
    "app|steam|Steam|steam|-|guest|guest|"
    "profile:other|save:steam|1"))
check("publish refuses sync ref drift whole exact",
      refused(lambda: spresenter.publish(spath))
      and open(spath).read() == sstate)
lhost2.apply_payload(env(1, 10,
    "app|steam|Steam|steam|-|guest|guest|"
    "profile:mikal|save:steam|1"))
check("publish recovers when sync truth agrees exact",
      "app|steam|" in spresenter.publish(spath)
      and len(spresenter.sync_intents()) == 1)
check("presenter no sync intents empty exact",
      HostSeatPresenter(ohost, armed=BOUND)
      .sync_intents() == [])

# svc90 counts gate the real swap-back: sync_watch
# dry-plans the profile_overlay watcher under seat
# truth and copies only on exact count agreement
# (previously validated counts never ran the watcher,
# so a guest save change never swapped back).
wroot = tempfile.mkdtemp()
whost = os.path.join(wroot, "host")
wguest = os.path.join(wroot, "guest")
wbase = os.path.join(wroot, "baseline.txt")
os.makedirs(whost); os.makedirs(wguest)
with open(os.path.join(whost, "save.dat"), "w") as f:
    f.write("old-save")
with open(os.path.join(wguest, "save.dat"), "w") as f:
    f.write("new-save")
with open(wbase, "w") as f:
    f.write("\n".join(po.manifest_lines(
        po.snapshot(whost))) + "\n")
wbase_text = open(wbase).read()
with open(os.path.join(whost, "extra.dat"), "w") as f:
    f.write("host-only")
check("sync watch count mismatch copies nothing exact",
      refused(lambda: spresenter.sync_watch(
          whost, wguest, wbase))
      and not os.path.exists(
          os.path.join(wguest, "extra.dat"))
      and open(os.path.join(whost, "save.dat")).read()
          == "old-save"
      and open(wbase).read() == wbase_text)
os.unlink(os.path.join(whost, "extra.dat"))
with open(os.path.join(whost, "save.dat"), "w") as f:
    f.write("host-edit")
check("sync watch conflict copies nothing exact",
      refused(lambda: spresenter.sync_watch(
          whost, wguest, wbase))
      and open(os.path.join(whost, "save.dat")).read()
          == "host-edit"
      and open(os.path.join(wguest, "save.dat")).read()
          == "new-save"
      and open(wbase).read() == wbase_text)
with open(os.path.join(whost, "save.dat"), "w") as f:
    f.write("old-save")
wintents, wplan = spresenter.sync_watch(
    whost, wguest, wbase)
check("sync watch exact counts swap back exact",
      wintents == spresenter.sync_intents()
      and [a["op"] for a in wplan["actions"]]
          == ["guest-to-host"]
      and wplan["conflicts"] == []
      and open(os.path.join(whost, "save.dat")).read()
          == "new-save"
      and po.parse_manifest(
          open(wbase).read().splitlines())
          == po.snapshot(whost) == po.snapshot(wguest))
check("sync watch stale rerun refuses exact",
      refused(lambda: spresenter.sync_watch(
          whost, wguest, wbase))
      and open(os.path.join(whost, "save.dat")).read()
          == "new-save")
check("sync watch unbound refuses exact",
      refused(lambda: HostSeatPresenter(
          ohost, armed=BOUND).sync_watch(
              whost, wguest, wbase))
      and open(os.path.join(wguest, "save.dat")).read()
          == "new-save")


# live loop joins the swap-back: sync_roots step
# dry-plans whole before paint, publishes, copies
# under svc90 counts; swapped signature idles exact
# (previously sync_watch was manual-only, so the
# live loop painted validated counts and the guest
# save never swapped back).
yroot = tempfile.mkdtemp()
yhost = os.path.join(yroot, "host")
yguest = os.path.join(yroot, "guest")
ybase = os.path.join(yroot, "baseline.txt")
os.makedirs(yhost); os.makedirs(yguest)
with open(os.path.join(yhost, "save.dat"), "w") as f:
    f.write("old-save")
with open(os.path.join(yguest, "save.dat"), "w") as f:
    f.write("new-save")
with open(ybase, "w") as f:
    f.write("\n".join(po.manifest_lines(
        po.snapshot(yhost))) + "\n")
ybase_text = open(ybase).read()
with open(os.path.join(yhost, "extra.dat"), "w") as f:
    f.write("host-only")
ypath = os.path.join(yroot, "state.txt")
yloop = HostSeatLiveLoop(
    HostRingReader(session=7, ring=bytearray(65536)),
    spresenter)
check("live sync mismatch refuses whole exact",
      refused(lambda: yloop.step(
          ypath, sync_roots=(yhost, yguest, ybase)))
      and not os.path.exists(ypath)
      and not os.path.exists(
          os.path.join(yguest, "extra.dat"))
      and open(os.path.join(yhost, "save.dat")).read()
          == "old-save"
      and open(ybase).read() == ybase_text
      and yloop.synced is None and not yloop.published)
os.unlink(os.path.join(yhost, "extra.dat"))
yacks, ytext = yloop.step(
    ypath, sync_roots=(yhost, yguest, ybase))
check("live sync step paints and swaps back exact",
      yacks == [] and "app|steam|" in ytext
      and open(ypath).read() == ytext
      and open(os.path.join(yhost, "save.dat")).read()
          == "new-save"
      and po.parse_manifest(
          open(ybase).read().splitlines())
          == po.snapshot(yhost) == po.snapshot(yguest)
      and yloop.synced == tuple(lhost2.sync_records()))
check("live sync idle never recopies or refuses exact",
      yloop.step(ypath, sync_roots=(yhost, yguest, ybase))
          == ([], None)
      and yloop.run(ypath, 2,
                    sync_roots=(yhost, yguest, ybase))
          == []
      and open(ypath).read() == ytext
      and open(os.path.join(yhost, "save.dat")).read()
          == "new-save")
check("live sync bad roots refuse exact",
      refused(lambda: yloop.step(
          ypath, sync_roots=(yhost, yguest)))
      and refused(lambda: yloop.step(
          ypath, sync_roots=(yhost, "", ybase)))
      and open(ypath).read() == ytext)
check("live paint-only loop unchanged exact",
      yloop.step(ypath) == ([], None)
      and open(ypath).read() == ytext)

# live loop host inputs: KWin focus / host catalog /
# path changes repaint on an idle step (previously
# idle returned before looking, so host truth painted
# stale until the next guest record landed).
zhost = HostSeatConsumer(session=7)
zagent = GuestShellAgent(session=7, epoch=1, bound=BOUND)
for lsn, rec in enumerate(
        zagent.marker_records() + [
            "guest|awake",
            "app|calc|Calculator|calc|-|guest|guest|"
            "profile:mikal|save:calc|1",
            "win|hwnd:971|calc|Calculator|0|971"], 1):
    zhost.apply_payload(env(1, lsn, rec))
zloop = HostSeatLiveLoop(
    HostRingReader(session=7, ring=bytearray(65536)),
    HostSeatPresenter(zhost, armed=BOUND))
zpath = os.path.join(yroot, "z-state.txt")
zkwin = [{"internalId": "d1", "caption": "Home",
          "resourceClass": "org.kde.dolphin",
          "active": False}]
zacks, ztext = zloop.step(zpath, kwin_windows=zkwin)
zbuttons = sb.plasma_shell.task_buttons(
    sb.plasma_shell.parse_state(ztext))
check("live host kwin paints beside guest truth exact",
      zacks == []
      and [b["id"] for b in zbuttons]
          == ["hwnd:971", "linux:d1"]
      and [b["pressed"] for b in zbuttons]
          == [False, False]
      and zloop.step(zpath, kwin_windows=[
          dict(zkwin[0])]) == ([], None)
      and open(zpath).read() == ztext)
zkwin[0]["active"] = True
zacks, ztext = zloop.step(zpath, kwin_windows=zkwin)
check("live host focus change repaints idle exact",
      zacks == []
      and [b["pressed"] for b in sb.plasma_shell.task_buttons(
          sb.plasma_shell.parse_state(ztext))]
          == [False, True]
      and open(zpath).read() == ztext
      and zloop.step(zpath, kwin_windows=zkwin)
          == ([], None))
zcat = ["app|dolphin|Dolphin|dolphin|-|host|host|"
        "profile:mikal|save:dolphin|1"]
zacks, ztext = zloop.step(
    zpath, kwin_windows=zkwin, host_catalog_records=zcat)
check("live host catalog change repaints idle exact",
      zacks == []
      and {e["id"] for e in sb.plasma_shell.start_menu(
          sb.plasma_shell.parse_state(ztext))}
          >= {"calc", "dolphin"}
      and open(zpath).read() == ztext)
zpath2 = os.path.join(yroot, "z-state2.txt")
zacks, ztext2 = zloop.step(
    zpath2, kwin_windows=zkwin, host_catalog_records=zcat)
check("live path change publishes new file exact",
      zacks == [] and open(zpath2).read() == ztext2
      and open(zpath).read() == ztext
      and zloop.step(zpath2, kwin_windows=zkwin,
                     host_catalog_records=zcat)
          == ([], None))
check("live refused input change rolls back exact",
      refused(lambda: zloop.step(
          zpath2, kwin_windows=zkwin,
          host_catalog_records=[
              "app|calc|Other|calc|-|host|host|"
              "profile:mikal|save:calc|1"]))
      and open(zpath2).read() == ztext2
      and zloop.step(zpath2, kwin_windows=zkwin,
                     host_catalog_records=zcat)
          == ([], None))
# sync roots change re-runs swap-back under the same
# svc90 signature (previously signature alone idled,
# so a new profile tree never swapped).
y2host = os.path.join(yroot, "host2")
y2guest = os.path.join(yroot, "guest2")
y2base = os.path.join(yroot, "baseline2.txt")
os.makedirs(y2host); os.makedirs(y2guest)
with open(os.path.join(y2host, "save.dat"), "w") as f:
    f.write("old-save")
with open(os.path.join(y2guest, "save.dat"), "w") as f:
    f.write("new-save")
with open(y2base, "w") as f:
    f.write("\n".join(po.manifest_lines(
        po.snapshot(y2host))) + "\n")
yacks, ytext2 = yloop.step(
    ypath, sync_roots=(y2host, y2guest, y2base))
check("live sync roots change swaps again exact",
      yacks == []
      and open(os.path.join(y2host, "save.dat")).read()
          == "new-save"
      and yloop.step(ypath, sync_roots=(
          y2host, y2guest, y2base)) == ([], None))

# puller truth into seat paint: stale/unbound puller
# gates publish whole, pulled change repaints idle
# (previously puller truth had no consumer at all).
phost = HostSeatConsumer(session=7)
phost.apply_payload(env(1, 1, "guest|awake"))
ppuller = FedoraCachePuller(session=7)
ppath = os.path.join(yroot, "p-state.txt")
check("puller session drift refuses exact",
      refused(lambda: HostSeatPresenter(
          phost, puller=FedoraCachePuller(session=8))))
check("puller unbound refuses paint exact",
      refused(lambda: HostSeatPresenter(
          phost, puller=ppuller).publish(ppath))
      and not os.path.exists(ppath))
ppuller.adopt_epoch(1)
ppuller.apply_served(
    b"epoch=1 head=1 established=false\n"
    b"1\tclip/text\thi\n")
ploop = HostSeatLiveLoop(
    HostRingReader(session=7, ring=bytearray(65536)),
    HostSeatPresenter(phost, puller=ppuller))
packs, ptext = ploop.step(ppath)
check("puller truth paints and idles exact",
      packs == [] and "guest|awake" in ptext
      and "established=false" in ptext
      and open(ppath).read() == ptext
      and ploop.step(ppath) == ([], None))
ppuller.apply_served(
    b"epoch=1 head=2 established=false\n"
    b"2\tclip/text\tbye\n")
packs, ptext = ploop.step(ppath)
check("pulled delta repaints idle exact",
      packs == [] and ptext is not None
      and open(ppath).read() == ptext
      and ploop.step(ppath) == ([], None))
ppuller.apply_served(
    b"epoch=1 head=3 established=false\n"
    b"3\tclip/text\t\n")
check("pulled tombstone repaints idle exact",
      ppuller.truth == {}
      and ploop.step(ppath)[1] is not None
      and ploop.step(ppath) == ([], None))
ppuller.begin_resync()
check("stale puller refuses step whole exact",
      refused(lambda: ploop.step(ppath))
      and open(ppath).read() == ptext
      and refused(lambda: ploop.presenter.publish(ppath))
      and open(ppath).read() == ptext)
ppuller.apply_served(
    b"epoch=2 head=1 established=false snapshot=1\n"
    b"1\tfocus/id\t9\n")
check("resynced puller repaints then idles exact",
      not ppuller.stale
      and ploop.step(ppath)[1] is not None
      and ploop.step(ppath) == ([], None))

# live loop click joins dispatch to painted truth:
# state_text/armed no longer hand-fed, unpainted /
# session-drift / stale-puller clicks send nothing.
kagent = GuestShellAgent(session=7, epoch=1, bound=BOUND)
krecs = ["guest|awake",
         "win|hwnd:981|calc|Calculator|1|981",
         "win|hwnd:982|notepad|notes|0|982"]
ktruth = HostSeatConsumer(session=7)
for lsn, rec in enumerate(
        kagent.marker_records() + krecs, 1):
    ktruth.apply_payload(env(1, lsn, rec))
kintents = GuestSeatIntentConsumer(
    session=7, truth=ktruth, bound=BOUND)
kgloop = GuestIntentApplyLoop(kagent, kintents)
khost = HostSeatConsumer(session=7)
kring = bytearray(65536)
kfwd = GuestForwarder(session=7, ring=kring,
                      seat=HostSeatConsumer(session=7))
ka, kb = socket.socketpair()
def kserve():
    for _ in range(8):
        kfwd.forward_one(kb, lambda q: q)
kt = threading.Thread(target=kserve); kt.start()
kpuller = FedoraCachePuller(session=7)
kpuller.adopt_epoch(1)
kloop = HostSeatLiveLoop(
    HostRingReader(session=7, ring=kring),
    HostSeatPresenter(khost, armed=BOUND,
                      puller=kpuller))
kdispatch = HostSeatIntentDispatch(
    HostSeatIntentOriginator(session=7, epoch=1))
kha, khb = socket.socketpair()
check("live click unpainted/drift refuses exact",
      refused(lambda: kloop.click(
          kdispatch, kha,
          "click hwnd:982 route=guest-focus"))
      and kdispatch.originator.lsn == 0)
kagent.send_snapshot(ka, krecs)
kpath = os.path.join(yroot, "k-state.txt")
kacks, ktext = kloop.step(kpath)
check("live click session drift refuses exact",
      len(kacks) == 6 and kloop.text == ktext
      and refused(lambda: kloop.click(
          HostSeatIntentDispatch(
              HostSeatIntentOriginator(session=8,
                                       epoch=1)),
          kha, "click hwnd:982 route=guest-focus"))
      and kdispatch.originator.lsn == 0
      and kintents.pending == [])
def kintent_serve(n=1):
    t = threading.Thread(
        target=lambda: [kintents.serve_one(khb)
                        for _ in range(n)])
    t.start(); return t
it = kintent_serve()
klines, ksent = kloop.click(
    kdispatch, kha, "click hwnd:982 route=guest-focus")
it.join(5)
check("live click crosses painted truth exact",
      ksent == ["click|hwnd:982"]
      and kintents.pending == [("focus", "hwnd:982")]
      and not it.is_alive())
check("live click apply repaint paints pressed exact",
      kgloop.step(ka)[1] == ["focus|hwnd:982"]
      and kloop.step(kpath)[1] is not None
      and khost.focused_id() == "hwnd:982"
      and {b["id"]: b["pressed"] for b in
           sb.plasma_shell.task_buttons(
               sb.plasma_shell.parse_state(kloop.text))}
          == {"hwnd:981": False, "hwnd:982": True}
      and open(kpath).read() == kloop.text)
kpuller.begin_resync()
check("live click stale puller refuses exact",
      refused(lambda: kloop.click(
          kdispatch, kha,
          "click hwnd:981 route=guest-focus"))
      and kdispatch.originator.lsn == 1
      and kintents.pending == [])
kpuller.apply_served(
    b"epoch=1 head=1 established=false snapshot=1\n"
    b"1\tfocus/id\t982\n")
it = kintent_serve()
klines, ksent = kloop.click(
    kdispatch, kha, "click hwnd:981 route=guest-focus")
it.join(5)
check("live click resynced crosses exact",
      ksent == ["click|hwnd:981"]
      and kintents.pending == [("focus", "hwnd:981")]
      and kgloop.step(ka)[1] == ["focus|hwnd:981"]
      and kloop.step(kpath)[1] is not None
      and khost.focused_id() == "hwnd:981")
kt.join(5)
check("live click forwarder done exact",
      not kt.is_alive() and kfwd.refused == 0
      and khost.lsn == 8 and kintents.lsn == 2)
ka.close(); kb.close(); kha.close(); khb.close()

# open-file guest launch crosses dispatch (2026-12-25
# weave): sink resolved assoc+svc89 guest truth but
# emitted no svc86 launch line, so dispatch sent
# nothing and the guest arm never saw the double-click.
ocat, oassoc = pb.publish_inputs(
    "Notepad|C:\\Windows\\notepad.exe||C:\\Windows|"
    "notepad|txt|text/plain|guest|rail|10|1\n",
    "profile:mikal")
oagent = GuestShellAgent(session=7, epoch=1, bound=BOUND)
orecs = oagent.marker_records() + ["guest|awake"] \
    + ocat + oassoc
otruth = HostSeatConsumer(session=7)
for lsn, rec in enumerate(orecs, 1):
    otruth.apply_payload(env(1, lsn, rec))
ointents = GuestSeatIntentConsumer(
    session=7, truth=otruth, bound=BOUND)
ogloop = GuestIntentApplyLoop(oagent, ointents)
ohost = HostSeatConsumer(session=7)
oring = bytearray(65536)
ofwd = GuestForwarder(session=7, ring=oring,
                      seat=HostSeatConsumer(session=7))
oa, ob = socket.socketpair()
def oserve():
    for _ in range(len(orecs)):
        ofwd.forward_one(ob, lambda q: q)
ot = threading.Thread(target=oserve); ot.start()
oagent.send_snapshot(oa, orecs[len(
    oagent.marker_records()):])
ot.join(5)
oloop = HostSeatLiveLoop(
    HostRingReader(session=7, ring=oring),
    HostSeatPresenter(ohost, armed=BOUND))
odispatch = HostSeatIntentDispatch(
    HostSeatIntentOriginator(session=7, epoch=1))
opath = os.path.join(yroot, "o-state.txt")
oacks, otext = oloop.step(opath)
oha, ohb = socket.socketpair()
oit = threading.Thread(
    target=lambda: ointents.serve_one(ohb))
oit.start()
olines, osent = oloop.click(
    odispatch, oha, "open-file notes.txt")
oit.join(5)
check("open-file guest launch crosses painted truth",
      len(oacks) == len(orecs) and not ot.is_alive()
      and olines[0].startswith("assoc|txt|notepad|")
      and osent == ["launch|notepad|guest"]
      and ointents.pending == [("launch", "notepad")]
      and not oit.is_alive())
oapplied, orepaint = ogloop.step(oa)
check("open-file launch applies guest catalog exact",
      [(k, i) for k, i, _ in oapplied]
      == [("launch", "notepad")]
      and oapplied[0][2]["id"] == "notepad"
      and orepaint == [] and ointents.pending == [])
check("open-file host side sends nothing exact",
      HostSeatIntentDispatch.records([
          "assoc|txt|notepad|text/plain "
          "established=false",
          "svc89 launch|notepad|host|instant-local|"
          "profile:mikal|save:mikal|1|explicit-choice "
          "established=false",
          "file|notes.txt"]) == [])
check("open-file drifted pair refuses whole exact",
      refused(lambda: HostSeatIntentDispatch.records([
          "assoc|txt|notepad|text/plain "
          "established=false",
          "svc89 launch|calc|guest|warm-guest|"
          "profile:mikal|save:mikal|1|explicit-choice "
          "established=false"]))
      and refused(
          lambda: HostSeatIntentDispatch.records([
              "assoc|txt|notepad established=false"])))
check("launch click still sends exactly once exact",
      HostSeatIntentDispatch.records(
          sb.sink(otext, "launch notepad"))
      == ["launch|notepad|guest"])
oa.close(); ob.close(); oha.close(); ohb.close()

# frame presenter joins painted seat truth (2026-12-25
# weave): presenter_loop hwnd/armed were hand-fed and
# nothing joined it to the live loop, so a frame could
# paint/input a surface no painted window named.
import struct as fstruct
class FFakeSock:
    def __init__(self, replies):
        self.replies, self.sent, self.buf = \
            list(replies), [], b""
    def sendall(self, data): self.sent.append(data)
    def recv(self, n):
        if not self.buf:
            if not self.replies: return b""
            self.buf = self.replies.pop(0)
        out, self.buf = self.buf[:n], self.buf[n:]
        return out
def freply(service, accepted, fields, text, tail=b""):
    hdr = fstruct.pack("<6I", 1, accepted, *fields,
                       len(text))
    body = fstruct.pack("<i", 0) + hdr + text.encode() \
        + tail
    return fstruct.pack("<II", service, len(body)) + body
def frender(head, detail, kind):
    if kind == "shell":
        return ("%s\n%s\nshell wins=1 tray=3 refused=0 "
                "gen=3\nshell established=false "
                "(membrane records only; guest shell "
                "agent may originate records, no "
                "established guest session, no PC/VM)\n"
                % (head, detail))
    return ("%s\n%s\nframe-input surfaces=1 "
            "queued-input=0 refused=0 gen=5\n"
            "frame-input established=false (membrane "
            "pattern/container payload only; no real "
            "Windows window, no real IVSHMEM/GPU, no "
            "Wayland/KWin surface, no PC/VM)\n"
            % (head, detail))
fdetail = (
    "taskbar groups=notepad:[hwnd:7001] "
    "tray=[tray:identity,tray:profile,tray:start] "
    "wins=1\n"
    "win hwnd:7001 group=notepad title=notes "
    "focused=1 surface=7001\n"
    f"tray tray:identity tip=sid={SID} session=1\n"
    "tray tray:profile tip=C:\\Users\\mikal\n"
    "tray tray:start tip=Start\n"
    "focus-pending count=0 ids=[]\n"
    f"shell binding state=armed sid={SID} session=1 "
    "profile=C:\\Users\\mikal established=false")
fsnap = frender("shell verb=snapshot", fdetail, "shell")
fpx = bytes((i * 7 + 3) % 256 or 1
            for i in range(64 * 48 * 4))
fsum = "%08x" % sb.frame_checksum(fpx)
fsurf = ("surface hwnd=7001 rail_surface=7001 seq=3 "
         "geometry=10,20 64x48 format=1 "
         "nonzero-pixels=3072 checksum=" + fsum
         + " frames=3 duplicates=1")
fframe = frender(
    "frame-input verb=snapshot",
    f"snapshot bound sid={SID} session=1 "
    "profile=C:\\Users\\mikal established=false\n"
    + fsurf, "frame")
fpull = frender(
    "frame-input verb=pull-pixels",
    f"pull bound sid={SID} session=1 "
    "profile=C:\\Users\\mikal established=false\n"
    "pixels hwnd=7001 rail_surface=7001 seq=3 "
    "geometry=10,20 64x48 format=1 nonzero-pixels=3072 "
    f"checksum={fsum} pixel-bytes=12288", "frame")
def floop(records, armed=BOUND, puller=None):
    host = HostSeatConsumer(session=7)
    for lsn, rec in enumerate(records, 1):
        host.apply_payload(env(1, lsn, rec))
    return HostSeatLiveLoop(
        HostRingReader(session=7,
                       ring=bytearray(65536)),
        HostSeatPresenter(host, armed=armed,
                          puller=puller))
fmarkers = [f"tray-add|tray:identity|sid={SID} session=1",
            "tray-add|tray:profile|C:\\Users\\mikal",
            "tray-add|tray:start|Start"]
fwin = "win|hwnd:7001|notepad|notes|1|7001"
fpuller = FedoraCachePuller(session=7)
fpuller.adopt_epoch(1)
floop1 = floop(fmarkers + ["guest|awake", fwin],
               puller=fpuller)
fpath = os.path.join(yroot, "f-state.txt")
fout = os.path.join(yroot, "f-frame.pixels")
check("frame unpainted refuses exact",
      refused(lambda: floop1.present_frame(
          FFakeSock([]), fout))
      and not os.path.exists(fout))
floop1.step(fpath)
fsock = FFakeSock([
    freply(86, 1, (1, 3, 0), fsnap),
    freply(87, 1, (4, 0, 1), fframe),
    freply(86, 1, (1, 3, 0), fsnap),
    freply(87, 1, (4, 0, 1), fframe),
    freply(86, 1, (1, 3, 0), fsnap),
    freply(87, 1, (4, 0, 1), fframe),
    freply(87, 1, (5, 0, 1), fpull, fpx)])
fres = floop1.present_frame(fsock, fout)
fraw = open(fout, "rb").read()
check("frame focused painted hwnd paints exact",
      fres["hwnd"] == 7001 and fres["painted"] == 1
      and fres["refused"] == 0 and fres["seq"] == 3
      and fres["established"] is False
      and fraw.split(b"\n", 1)[1] == fpx
      and b"hwnd=7001" in fraw.split(b"\n")[0]
      and fsock.replies == [])
fpuller.begin_resync()
fsock = FFakeSock([])
check("frame stale puller refuses exact",
      refused(lambda: floop1.present_frame(fsock, fout))
      and fsock.sent == []
      and open(fout, "rb").read() == fraw)
fdrift = floop(fmarkers + ["guest|awake",
               "win|hwnd:7001|notepad|notes|1|9999"])
fdrift.step(os.path.join(yroot, "f-drift-state.txt"))
fsock = FFakeSock([freply(86, 1, (1, 3, 0), fsnap),
                   freply(87, 1, (4, 0, 1), fframe)])
fdout = os.path.join(yroot, "f-drift.pixels")
check("frame rail drift refuses before pull exact",
      refused(lambda: fdrift.present_frame(fsock, fdout))
      and len(fsock.sent) == 2
      and not os.path.exists(fdout))
for name, records, armed in [
        ("unbound", fmarkers + ["guest|awake", fwin],
         None),
        ("asleep", fmarkers + [fwin], BOUND),
        ("unfocused", fmarkers + ["guest|awake",
         "win|hwnd:7001|notepad|notes|0|7001"], BOUND),
        ("bad-hwnd", fmarkers + ["guest|awake",
         "win|hwnd:07001|notepad|notes|1|7001"], BOUND)]:
    fl = floop(records, armed=armed)
    fl.step(os.path.join(yroot, f"f-{name}-state.txt"))
    fsock = FFakeSock([])
    check(f"frame {name} refuses exact",
          refused(lambda fl=fl, fsock=fsock:
                  fl.present_frame(fsock, fdout))
          and fsock.sent == []
          and not os.path.exists(fdout))

# ring demux: cache push/pull frames ride the one ring
# beside seat records (forwarder writes every frame);
# previously poll_seat refused any non-seat kind whole,
# so one WSL push blocked seat paint forever and puller
# truth never synced from ring pushes.
qcache = GuestInteropCache()
qring = bytearray(65536)
qfwd = GuestForwarder(session=7, ring=qring, cache=qcache,
                      seat=HostSeatConsumer(session=7))
qa, qb = socket.socketpair()
def qserve(n):
    t = threading.Thread(target=lambda: [
        qfwd.forward_one(qb, lambda q: q)
        for _ in range(n)])
    t.start(); return t
qwsl = WslVsockClient(session=7, sock=qa).connect()
qt = qserve(1)
qwsl.cache_push(1, 1, [("clip/text", "hi")])
qt.join(5)
qagent = GuestShellAgent(session=7, epoch=1, bound=BOUND)
qrecs = ["guest|awake",
         "win|hwnd:991|calc|Calculator|1|991"]
qt = qserve(5)
qagent.send_snapshot(qa, qrecs)
qt.join(5)
qpuller = FedoraCachePuller(session=7)
qpuller.adopt_epoch(1)
qhost = HostSeatConsumer(session=7)
qmirror = GuestInteropCache()
qreader = HostRingReader(session=7, ring=qring)
qloop = HostSeatLiveLoop(
    qreader,
    HostSeatPresenter(qhost, armed=BOUND, puller=qpuller),
    cache=qmirror)
qpath = os.path.join(yroot, "q-state.txt")
qacks, qtext = qloop.step(qpath)
check("ring demux push+seat paints, puller synced exact",
      len(qacks) == 5 and "guest|awake" in qtext
      and qpuller.truth == {"clip/text": (1, "hi")}
      and qpuller.applied == 1
      and qmirror.rows == {"clip/text": (1, "hi")}
      and qreader.offset == qfwd.offset
      and qloop.step(qpath) == ([], None))
qt = qserve(1)
qwsl.cache_push(1, 2, [("clip/text", "bye")])
qt.join(5)
qacks, qtext2 = qloop.step(qpath)
check("ring push-only step repaints then idles exact",
      qacks == [] and qtext2 is not None
      and qpuller.truth == {"clip/text": (2, "bye")}
      and qloop.step(qpath) == ([], None))
# Puller's own vsock pull echoes a pull frame on the
# ring; next step routes it grammar-exact, idles.
qfa, qfb = socket.socketpair()
qt = threading.Thread(
    target=lambda: qfwd.forward_one(qfb, lambda q: q))
qt.start()
check("puller vsock pull at head exact",
      qpuller.pull_once(qfa) == 0 and qpuller.applied == 2)
qt.join(5)
check("ring pull echo routed, step idles exact",
      qloop.step(qpath) == ([], None)
      and qreader.offset == qfwd.offset)
# Unrouted kinds refuse whole, offset untouched: cache
# push with no mirror wired, interop call with no
# handler wired (routed form below).
uring = bytearray(65536)
uraw = encode(KIND_CACHE_PUSH, 7, 1,
              b"epoch=1 lsn=1\nk\tv\n")
uring[:len(uraw)] = uraw
ureader = HostRingReader(session=7, ring=uring)
check("ring cache push unrouted refuses exact",
      refused(lambda: ureader.poll_seat(
          HostSeatConsumer(session=7)))
      and ureader.offset == 0)
iraw = encode(KIND_INTEROP_CALL, 7, 1, b"launch:x")
uring[:len(iraw)] = iraw
check("ring interop unrouted refuses exact",
      refused(lambda: ureader.poll_seat(
          HostSeatConsumer(session=7),
          cache=GuestInteropCache()))
      and ureader.offset == 0)
# Epoch drift push: puller marks stale, mirror/offset/
# file roll back whole; operator adopt resyncs, same
# ring push retries and repaints.
qt = qserve(1)
qwsl.cache_push(2, 1, [("focus/id", "9")])
qt.join(5)
qoff = qreader.offset
check("ring epoch drift refuses whole exact",
      refused(lambda: qloop.step(qpath))
      and qpuller.stale and qmirror.epoch == 1
      and qreader.offset == qoff
      and open(qpath).read() == qtext2)
qpuller.adopt_epoch(2)
qacks, qtext3 = qloop.step(qpath)
check("ring drift resync retry paints exact",
      qacks == [] and qtext3 is not None
      and qpuller.truth == {"focus/id": (1, "9")}
      and qmirror.epoch == 2
      and qreader.offset == qfwd.offset
      and qloop.step(qpath) == ([], None))

# ring interop routing: WSL interop call rides the one
# ring beside seat records; previously poll_seat
# refused it unrouted whole, so one interop call
# blocked seat paint forever and no host handler ran.
nring = bytearray(65536)
nfwd = GuestForwarder(session=7, ring=nring,
                      seat=HostSeatConsumer(session=7))
na, nb = socket.socketpair()
def nserve(n):
    t = threading.Thread(target=lambda: [
        nfwd.forward_one(nb, lambda p: b"ok:" + p)
        for _ in range(n)])
    t.start(); return t
nwsl = WslVsockClient(session=7, sock=na).connect()
nt = nserve(1)
check("interop vsock reply exact",
      nwsl.interop_call(b"launch:notepad.exe")
      == b"ok:launch:notepad.exe")
nt.join(5)
ncalls = []
def nhandler(payload):
    ncalls.append(payload)
    return b"host:" + payload
nhost = HostSeatConsumer(session=7)
nreader = HostRingReader(session=7, ring=nring)
nloop = HostSeatLiveLoop(
    nreader, HostSeatPresenter(nhost, armed=BOUND),
    interop=nhandler)
npath = os.path.join(yroot, "n-state.txt")
# Interop-only step before any seat epoch: host call
# runs, result returns, no guest face painted.
check("ring interop-only step runs, paints none exact",
      nloop.step(npath) == ([b"host:launch:notepad.exe"],
                            None)
      and ncalls == [b"launch:notepad.exe"]
      and not os.path.exists(npath)
      and nloop.step(npath) == ([], None)
      and ncalls == [b"launch:notepad.exe"])
# Interleaved interop + seat snapshot paints both.
nt = nserve(1)
nwsl.interop_call(b"registry:HKCU")
nt.join(5)
nagent = GuestShellAgent(session=7, epoch=1, bound=BOUND)
nt = nserve(5)
nagent.send_snapshot(na, ["guest|awake",
    "win|hwnd:992|calc|Calculator|1|992"])
nt.join(5)
nacks, ntext = nloop.step(npath)
check("ring interop+seat paints, result in acks exact",
      nacks[0] == b"host:registry:HKCU"
      and len(nacks) == 6 and "guest|awake" in ntext
      and ncalls == [b"launch:notepad.exe",
                     b"registry:HKCU"]
      and nreader.offset == nfwd.offset
      and nloop.step(npath) == ([], None)
      and len(ncalls) == 2)
# Seq replay refuses before handler runs again.
rraw = encode(KIND_INTEROP_CALL, 7, 2, b"launch:x")
rring = bytearray(65536)
rring[:len(rraw) * 2] = rraw + rraw
rreader = HostRingReader(session=7, ring=rring)
rcalls = []
check("ring interop seq replay refuses exact",
      refused(lambda: rreader.poll_seat(
          HostSeatConsumer(session=7),
          interop=lambda p: rcalls.append(p) or b"r"))
      and rcalls == [b"launch:x"]
      and rreader.offset == len(rraw))
# Handler refusal: offset untouched, retry re-executes
# (at-least-once labelled), then commits exact.
hring = bytearray(65536)
hraw = encode(KIND_INTEROP_CALL, 7, 1, b"launch:y")
hring[:len(hraw)] = hraw
hreader = HostRingReader(session=7, ring=hring)
hcalls = []
def hflaky(payload):
    hcalls.append(payload)
    if len(hcalls) == 1:
        raise ValueError("host call refused")
    return b"done"
check("ring interop handler refusal retries exact",
      refused(lambda: hreader.poll_seat(
          HostSeatConsumer(session=7), interop=hflaky))
      and hreader.offset == 0
      and hreader.poll_seat(
          HostSeatConsumer(session=7),
          interop=hflaky) == [b"done"]
      and hcalls == [b"launch:y", b"launch:y"]
      and hreader.offset == len(hraw))
# Drifted result / non-callable handler refuse whole,
# offset untouched, nothing consumed.
dring = bytearray(65536)
dring[:len(hraw)] = hraw
dreader = HostRingReader(session=7, ring=dring)
check("ring interop result drift refuses exact",
      refused(lambda: dreader.poll_seat(
          HostSeatConsumer(session=7),
          interop=lambda p: "not-bytes"))
      and refused(lambda: dreader.poll_seat(
          HostSeatConsumer(session=7),
          interop=lambda p: b"x" * (MAX_PAYLOAD + 1)))
      and dreader.offset == 0)
check("ring interop handler drift refuses exact",
      refused(lambda: dreader.poll_seat(
          HostSeatConsumer(session=7), interop=42))
      and dreader.offset == 0
      and refused(lambda: HostSeatLiveLoop(
          HostRingReader(session=7, ring=bytearray(64)),
          HostSeatPresenter(HostSeatConsumer(session=7)),
          interop=42)))


# epoch-restart seq: guest restart = new agent, newer
# epoch, seq counter reset; previously ring poll refused
# the restarted snapshot seq replay whole at its first
# marker and host painted the dead epoch forever.
xring = bytearray(65536)
xfwd = GuestForwarder(session=7, ring=xring,
                      seat=HostSeatConsumer(session=7))
xa, xb = socket.socketpair()
def xserve(n):
    t = threading.Thread(target=lambda: [
        xfwd.forward_one(xb, lambda q: q)
        for _ in range(n)])
    t.start(); return t
xt = xserve(5)
GuestShellAgent(session=7, epoch=1, bound=BOUND) \
    .send_snapshot(xa, ["guest|awake",
        "win|hwnd:941|calc|Calculator|1|941"])
xt.join(5)
xhost = HostSeatConsumer(session=7)
xreader = HostRingReader(session=7, ring=xring)
xloop = HostSeatLiveLoop(
    xreader, HostSeatPresenter(xhost, armed=BOUND))
xpath = os.path.join(yroot, "x-state.txt")
xacks, xtext = xloop.step(xpath)
check("epoch1 snapshot paints exact",
      len(xacks) == 5 and "hwnd:941" in xtext
      and xloop.step(xpath) == ([], None))
# Restart under a drifted profile bound: poll consumes
# epoch2 markers, publish binding gate refuses, step
# rolls offset/seq/epoch back whole; retry refuses the
# same publish gate, never seq replay.
BOUND2 = (SID, 1, "C:\\Users\\other")
xt = xserve(5)
GuestShellAgent(session=7, epoch=2, bound=BOUND2) \
    .send_snapshot(xa, ["guest|awake",
        "win|hwnd:942|calc|Calculator|1|942"])
xt.join(5)
xoff = xreader.offset
check("epoch2 drifted bound refuses, rollback exact",
      refused(lambda: xloop.step(xpath))
      and xreader.offset == xoff
      and xreader.last_seat_epoch == 1
      and xhost.epoch == 1
      and open(xpath).read() == xtext
      and refused(lambda: xloop.step(xpath))
      and xreader.offset == xoff)
# Operator re-arms the new bound: same ring records
# paint the restarted epoch, dead-epoch window gone.
xloop.presenter.armed = BOUND2
xacks, xtext2 = xloop.step(xpath)
check("epoch2 restart paints, dead epoch gone exact",
      len(xacks) == 5 and "hwnd:942" in xtext2
      and "hwnd:941" not in xtext2
      and xhost.epoch == 2
      and xreader.offset == xfwd.offset
      and xloop.step(xpath) == ([], None))
# Same-epoch replay and older-epoch frames still refuse
# whole, offset untouched.
xraw = encode(KIND_SEAT, 7, 5, env(2, 5, "guest|awake"))
xring2 = bytearray(65536); xring2[:len(xraw)] = xraw
xreader2 = HostRingReader(session=7, ring=xring2)
xreader2.last_seat_seq, xreader2.last_seat_epoch = 5, 2
check("same-epoch seq replay refuses exact",
      refused(lambda: xreader2.poll_seat(
          HostSeatConsumer(session=7)))
      and xreader2.offset == 0)
xraw = encode(KIND_SEAT, 7, 99, env(1, 9, "guest|awake"))
xring2[:len(xraw)] = xraw
check("older-epoch seat frame refuses stale exact",
      refused(lambda: xreader2.poll_seat(
          HostSeatConsumer(session=7)))
      and xreader2.offset == 0)
# Stream intake carries the same per-epoch rule.
xc = HostSeatConsumer(session=7)
xc.feed_bytes(encode(KIND_SEAT, 7, 5,
                     env(1, 1, "guest|awake")))
check("feed_bytes epoch restart seq reset exact",
      len(xc.feed_bytes(encode(
          KIND_SEAT, 7, 1, env(2, 1, "guest|awake")))) == 1
      and xc.epoch == 2
      and refused(lambda: xc.feed_bytes(encode(
          KIND_SEAT, 7, 1, env(2, 2, "guest|asleep")))))
# Cache epoch bump from a restarted WSL client (seq
# reset): drift refuses + puller stale, operator adopt
# resyncs, same push retries past the seq gate exact;
# same-epoch replay still refuses.
cring = bytearray(65536)
craw1 = encode(KIND_CACHE_PUSH, 7, 5,
               b"epoch=1 lsn=1\nk\tv1\n")
craw2 = encode(KIND_CACHE_PUSH, 7, 1,
               b"epoch=2 lsn=1\nk\tv2\n")
cring[:len(craw1) + len(craw2)] = craw1 + craw2
creader = HostRingReader(session=7, ring=cring)
cmirror = GuestInteropCache()
cpuller = FedoraCachePuller(session=7)
cpuller.adopt_epoch(1)
check("cache epoch bump drift refuses, stale exact",
      refused(lambda: creader.poll_seat(
          HostSeatConsumer(session=7), cache=cmirror,
          puller=cpuller))
      and cpuller.stale and cmirror.epoch == 1
      and creader.offset == len(craw1))
cpuller.adopt_epoch(2)
creader.poll_seat(HostSeatConsumer(session=7),
                  cache=cmirror, puller=cpuller)
check("cache resync retry paints truth exact",
      cmirror.epoch == 2
      and cpuller.truth == {"k": (1, "v2")}
      and creader.offset == len(craw1) + len(craw2))
cring[creader.offset:creader.offset + len(craw2)] = craw2
check("cache same-epoch seq replay refuses exact",
      refused(lambda: creader.poll_seat(
          HostSeatConsumer(session=7), cache=cmirror,
          puller=cpuller))
      and creader.offset == len(craw1) + len(craw2))


# KWin script execution joins dispatch (2026-12-25
# weave): linux task clicks expanded to kwin-*-script
# pairs records() dropped whole, no executor existed,
# and the script compared raw internalId ('{w1}')
# against the sanitized painted id ('-w1-'), matching
# nothing. Now dispatch(kwin=executor) validates the
# pair whole and runs it in sink order; unwired
# refuses kwin-unbound before any send.
wagent = GuestShellAgent(session=7, epoch=1, bound=BOUND)
wrecs = ["guest|awake",
         "win|hwnd:992|calc|Calculator|0|992"]
wtruth = HostSeatConsumer(session=7)
for lsn, rec in enumerate(
        wagent.marker_records() + wrecs, 1):
    wtruth.apply_payload(env(1, lsn, rec))
wintents = GuestSeatIntentConsumer(
    session=7, truth=wtruth, bound=BOUND)
whost = HostSeatConsumer(session=7)
wring = bytearray(65536)
wfwd = GuestForwarder(session=7, ring=wring,
                      seat=HostSeatConsumer(session=7))
wa, wb = socket.socketpair()
wt = threading.Thread(target=lambda: [
    wfwd.forward_one(wb, lambda q: q)
    for _ in range(5)])
wt.start()
wagent.send_snapshot(wa, wrecs)
wt.join(5)
wloop = HostSeatLiveLoop(
    HostRingReader(session=7, ring=wring),
    HostSeatPresenter(whost, armed=BOUND), kwin=False)
wkwin = [{"internalId": "{w1}", "caption": "Dolphin",
          "resourceClass": "dolphin", "active": False}]
wpath = os.path.join(yroot, "w-state.txt")
wacks, wtext = wloop.step(wpath, kwin_windows=wkwin)
wha, whb = socket.socketpair()
wbare = HostSeatIntentDispatch(
    HostSeatIntentOriginator(session=7, epoch=1))
check("linux click paints beside guest, unwired refuses",
      len(wacks) == 5 and "linux:-w1-" in wtext
      and refused(lambda: wloop.click(
          wbare, wha, "click linux:-w1- route=kwin-raise"))
      and wbare.originator.lsn == 0
      and wintents.pending == [])
wran = []
wdispatch = HostSeatIntentDispatch(
    HostSeatIntentOriginator(session=7, epoch=1),
    kwin=wran.append)
wlines, wsent = wloop.click(
    wdispatch, wha, "click linux:-w1- route=kwin-raise")
check("linux click runs raise script exact",
      wsent == [] and len(wran) == 1
      and wran[0] == sb.weston_nest.KWIN_RAISE_SCRIPT
          % "-w1-"
      and ".replace(/[^A-Za-z0-9_.:-]/g, '-')"
          ".slice(0, 57) === '-w1-'" in wran[0]
      and "=== '{w1}'" not in wran[0]
      and wdispatch.originator.lsn == 0)
# Host focus flip repaints; focused linux click now
# toggle-minimizes through the same executor.
wkwin[0]["active"] = True
check("linux focus flip repaints, click minimizes exact",
      wloop.step(wpath, kwin_windows=wkwin)[1]
          is not None
      and wloop.click(
          wdispatch, wha,
          "click linux:-w1- route=kwin-raise")[1] == []
      and len(wran) == 2
      and wran[1] == sb.weston_nest.KWIN_MINIMIZE_SCRIPT
          % "-w1-")
wlines, wsent = wloop.click(
    wdispatch, wha, "task close linux:-w1- route=kwin-close")
check("linux task close runs close script exact",
      wsent == [] and len(wran) == 3
      and wran[2] == sb.weston_nest.KWIN_CLOSE_SCRIPT
          % "-w1-"
      and "w.closeWindow()" in wran[2])
# Show-desktop mixes both arms in one dispatch: guest
# task-minimize crosses env|host, linux minimize
# script runs host-side, neither half dropped.
wroute = sb.plasma_shell.taskbar_menu_route(
    sb.plasma_shell.parse_state(wloop.text),
    "show-desktop")
wit = threading.Thread(
    target=lambda: wintents.serve_one(whb))
wit.start()
wlines, wsent = wloop.click(wdispatch, wha, wroute)
wit.join(5)
check("show-desktop both arms land exact",
      wsent == ["task-minimize|hwnd:992"]
      and wintents.pending
          == [("minimize", "hwnd:992")]
      and len(wran) == 4
      and wran[3] == sb.weston_nest.KWIN_MINIMIZE_SCRIPT
          % "-w1-"
      and not wit.is_alive())
check("kwin script drift refuses whole exact",
      refused(lambda: HostSeatIntentDispatch.kwin_scripts(
          ["kwin-raise-script", "evil()"],
          sb.weston_nest))
      and refused(lambda:
          HostSeatIntentDispatch.kwin_scripts(
              ["kwin-raise-script",
               sb.weston_nest.KWIN_RAISE_SCRIPT % "{w1}"],
              sb.weston_nest))
      and refused(lambda:
          HostSeatIntentDispatch.kwin_scripts(
              ["kwin-frobnicate-script", "x"],
              sb.weston_nest))
      and refused(lambda:
          HostSeatIntentDispatch.kwin_scripts(
              ["kwin-raise-script"], sb.weston_nest))
      and refused(lambda: HostSeatIntentDispatch(
          HostSeatIntentOriginator(session=7, epoch=1),
          kwin="not-callable")))
def wboom(script):
    raise ValueError("kwin executor refused")
check("kwin executor refusal propagates exact",
      refused(lambda: wloop.click(
          HostSeatIntentDispatch(
              HostSeatIntentOriginator(session=7,
                                       epoch=1),
              kwin=wboom),
          wha, "click linux:-w1- route=kwin-raise")))
# Real KWin executor joins live loop click (2026-12-25
# weave): loop kwin= lends to a bare dispatch for the
# one click (restored exact), explicit dispatch kwin=
# wins, the real make_kwin_executor construction runs
# load/run/unload through it, default real executor
# with no session bus refuses kwin-executor whole,
# drift refuses construction. wkwin active=True here,
# so the raise route toggle-minimizes exact.
xran = []
xloop = HostSeatLiveLoop(wloop.reader, wloop.presenter,
                         kwin=xran.append)
xloop.step(wpath, kwin_windows=wkwin)
xbare = HostSeatIntentDispatch(
    HostSeatIntentOriginator(session=7, epoch=1))
xlines, xsent = xloop.click(
    xbare, wha, "click linux:-w1- route=kwin-raise")
check("live loop kwin joins bare dispatch exact",
      xsent == [] and xran == [
          sb.weston_nest.KWIN_MINIMIZE_SCRIPT % "-w1-"]
      and xbare.kwin is None
      and xbare.originator.lsn == 0)
yran, zran = [], []
yloop = HostSeatLiveLoop(wloop.reader, wloop.presenter,
                         kwin=yran.append)
yloop.step(wpath, kwin_windows=wkwin)
ylines, ysent = yloop.click(
    HostSeatIntentDispatch(
        HostSeatIntentOriginator(session=7, epoch=1),
        kwin=zran.append),
    wha, "click linux:-w1- route=kwin-raise")
check("explicit dispatch kwin wins over loop exact",
      ysent == [] and yran == [] and zran == [
          sb.weston_nest.KWIN_MINIMIZE_SCRIPT % "-w1-"])
kcalls, kbody = [], []
def krunner(argv):
    kcalls.append(argv)
    if argv[6] == "loadScript":
        kbody.append(open(argv[8]).read())
        return 0, "i 7", ""
    if argv[6] == "unloadScript":
        return 0, "b true", ""
    return 0, "", ""
kloop = HostSeatLiveLoop(
    wloop.reader, wloop.presenter,
    kwin=sb.make_kwin_executor(
        runner=krunner,
        environ={"DBUS_SESSION_BUS_ADDRESS":
                 "unix:path=/tmp/rt-test"},
        which=lambda n: "/usr/bin/busctl"
        if n == "busctl" else None))
kloop.step(wpath, kwin_windows=wkwin)
klines, ksent = kloop.click(
    HostSeatIntentDispatch(
        HostSeatIntentOriginator(session=7, epoch=1)),
    wha, "click linux:-w1- route=kwin-raise")
check("real kwin executor load run unload via loop",
      ksent == []
      and [c[6] for c in kcalls]
          == ["loadScript", "run", "unloadScript"]
      and kcalls[1][4] == "/Scripting/Script7"
      and kbody == [
          sb.weston_nest.KWIN_MINIMIZE_SCRIPT % "-w1-"])
_saved_bus = os.environ.pop(
    "DBUS_SESSION_BUS_ADDRESS", None)
try:
    dloop = HostSeatLiveLoop(wloop.reader,
                             wloop.presenter)
    dloop.step(wpath, kwin_windows=wkwin)
    dbare = HostSeatIntentDispatch(
        HostSeatIntentOriginator(session=7, epoch=1))
    try:
        dloop.click(dbare, wha,
                    "click linux:-w1- route=kwin-raise")
        derr = ""
    except ValueError as e:
        derr = str(e)
finally:
    if _saved_bus is not None:
        os.environ["DBUS_SESSION_BUS_ADDRESS"] = _saved_bus
check("default real executor no bus refuses whole",
      derr.startswith(
          "refused kwin-executor kwin-no-session-bus")
      and dbare.kwin is None
      and dbare.originator.lsn == 0
      and dloop._kwin_executor.last_error.startswith(
          "kwin-no-session-bus"))
check("live loop kwin drift refuses construction",
      refused(lambda: HostSeatLiveLoop(
          wloop.reader, wloop.presenter, kwin="x"))
      and refused(lambda: HostSeatLiveLoop(
          wloop.reader, wloop.presenter, kwin=True)))
wa.close(); wb.close(); wha.close(); whb.close()

# Guest fullscreen flip (2026-12-25 weave):
# fullscreen|id / unfullscreen|id + win |fs:0|1
# cross vsock truth exact maximize precedent,
# guest_records paints fs:1 presenter field 16,
# malformed/owned/minimized fs refuses whole.
fc = HostSeatConsumer(session=7)
fc.apply_payload(env(1, 1,
    "win|hwnd:960|game|Game|1|960|-|top|0|"
    "0,0,1920,1080|0|0"))
fc.apply_payload(env(1, 2, "fullscreen|hwnd:960"))
check("guest fullscreen flip truth",
      fc.wins["hwnd:960"]["fullscreen"]
      and any(r.endswith("|max:0|flash:0|fs:1")
              for r in fc.guest_records()))
check("guest fullscreen already refused",
      refused(lambda: fc.apply_payload(
          env(1, 3, "fullscreen|hwnd:960"))))
fc.apply_payload(env(1, 3, "unfullscreen|hwnd:960"))
check("guest unfullscreen flip truth",
      not fc.wins["hwnd:960"]["fullscreen"])
check("guest unfullscreen plain refused",
      refused(lambda: fc.apply_payload(
          env(1, 4, "unfullscreen|hwnd:960"))))
check("guest malformed fs refused whole",
      refused(lambda: fc.apply_payload(env(1, 4,
          "win|hwnd:961|g|T|0|961|-|top|0|-|0|0|"
          "max:0|flash:0|fs:2")))
      and "hwnd:961" not in fc.wins)
fc.apply_payload(env(1, 4,
    "win|hwnd:961|game|Game2|0|961|-|top|0|"
    "0,0,1920,1080|0|0|max:0|flash:0|fs:1"))
check("guest fs win-add truth",
      fc.wins["hwnd:961"]["fullscreen"])

print(f"PASS={passes} FAIL={fails}")
raise SystemExit(1 if fails else 0)
