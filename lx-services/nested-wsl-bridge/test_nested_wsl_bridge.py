#!/usr/bin/env python3
import socket, threading
from nested_wsl_bridge import *

fails = passes = 0
def check(name, cond):
    global fails, passes
    if cond: passes += 1
    else: fails += 1; print(f"FAIL {name}")

# codec roundtrip + refusals
raw = encode(KIND_INTEROP_CALL, 7, 1, b"launch:notepad.exe")
check("roundtrip", decode(raw) == (1, 7, 1, b"launch:notepad.exe"))
for name, bad in [("torn", raw[:-2]), ("magic", b"XXXX"+raw[4:]),
                  ("checksum", raw[:-5]+b"Z"+raw[-4:])]:
    try: decode(bad); check(name, False)
    except ValueError: check(name, True)
try: encode(1, 7, 1, b"x"*(MAX_PAYLOAD+1)); check("oversize", False)
except ValueError: check("oversize", True)
try: encode(99, 7, 1, b"x"); check("badkind", False)
except ValueError: check("badkind", True)

# loopback stub e2e: WSL client -> guest forwarder -> ring -> host reader
ring = bytearray(65536)
fwd = GuestForwarder(session=7, ring=ring)
check("hv guid", fwd.service_guid == "00009c41-facb-11e6-bd58-64006a7986d3")
a, b = socket.socketpair()
t = threading.Thread(target=lambda: fwd.forward_one(b, lambda p: b"ok:"+p))
t.start()
client = WslVsockClient(session=7, sock=a).connect()
check("e2e result", client.interop_call(b"registry:HKCU\\Software") == b"ok:registry:HKCU\\Software")
t.join(5); check("forwarder done", not t.is_alive())
reader = HostRingReader(session=7, ring=bytes(ring))
check("host ring record", reader.read_next() == (1, 1, b"registry:HKCU\\Software"))
check("established false", reader.established is False)

# drift refused whole, nothing written
ring2 = bytearray(4096); fwd2 = GuestForwarder(session=7, ring=ring2)
a2, b2 = socket.socketpair()
a2.sendall(encode(KIND_INTEROP_CALL, 999, 1, b"evil"))
try: fwd2.forward_one(b2, lambda p: p); check("drift refused", False)
except ValueError: check("drift refused", True)
check("drift no ring write", fwd2.offset == 0 and fwd2.refused == 1)

# live ring reader: zero tail polls None, later guest writes visible
live = bytearray(4096)
lr = HostRingReader(session=7, ring=live)
check("zero ring polls none", lr.read_next() is None and lr.offset == 0)
raw1 = encode(KIND_INTEROP_CALL, 7, 1, b"one")
live[:len(raw1)] = raw1
check("live write visible", lr.read_next() == (1, 1, b"one"))
check("zero tail polls none", lr.read_next() is None
      and lr.offset == len(raw1))
raw2 = encode(KIND_SEAT, 7, 2, b"env|guest|1|1|win|x")
live[len(raw1):len(raw1) + len(raw2)] = raw2
check("second live write visible",
      lr.read_next() == (3, 2, b"env|guest|1|1|win|x"))
# partial nonzero header refuses whole, offset untouched
live[lr.offset] = 0x52
try: lr.read_next(); check("partial header refused", False)
except ValueError: check("partial header refused", True)
check("partial offset untouched",
      lr.offset == len(raw1) + len(raw2))
# mmap open: writer appends after reader construction (BAR-shaped)
import os, tempfile
fd, path = tempfile.mkstemp()
try:
    os.write(fd, bytes(4096)); os.lseek(fd, 0, 0)
    with HostRingReader.open(session=7, path=path) as mr:
        check("mmap zero polls none", mr.read_next() is None)
        os.write(fd, raw1)
        check("mmap live write visible",
              mr.read_next() == (1, 1, b"one"))
        check("mmap zero tail none", mr.read_next() is None)
finally:
    os.close(fd); os.unlink(path)

# ring -> seat truth: poll_seat applies KIND_SEAT ring
# records into HostSeatConsumer (previously read_next
# returned a tuple nobody applied, so guest seat truth
# written to the ring never painted host-side)
ring3 = bytearray(4096)
s1 = encode(KIND_SEAT, 7, 1,
            b"env|guest|1|1|win|hwnd:201|notepad|notes|1|201")
s2 = encode(KIND_SEAT, 7, 2, b"env|guest|1|2|guest|awake")
ring3[:len(s1) + len(s2)] = s1 + s2
sr = HostRingReader(session=7, ring=ring3)
sc = HostSeatConsumer(session=7)
check("ring seat poll acks exact",
      sr.poll_seat(sc) == [b"epoch=1 lsn=1 established=false\n",
                           b"epoch=1 lsn=2 established=false\n"])
check("ring seat truth lands",
      sc.focused_id() == "hwnd:201"
      and sc.taskbar() == {"notepad": ["hwnd:201"]}
      and sc.guest_awake and sr.offset == len(s1) + len(s2))
check("ring seat zero tail polls empty", sr.poll_seat(sc) == [])
s3 = encode(KIND_SEAT, 7, 3, b"env|guest|1|3|minimize|hwnd:201")
ring3[sr.offset:sr.offset + len(s3)] = s3
check("ring seat live write applied",
      len(sr.poll_seat(sc)) == 1
      and sc.wins["hwnd:201"]["minimized"])
# refused inner: offset + truth untouched, never dropped
s4 = encode(KIND_SEAT, 7, 4, b"env|guest|1|4|bogus-verb|x")
ring3[sr.offset:sr.offset + len(s4)] = s4
off = sr.offset
try: sr.poll_seat(sc); check("ring seat refused inner", False)
except ValueError: check("ring seat refused inner", True)
check("ring seat refusal offset/truth untouched",
      sr.offset == off and sc.lsn == 3)
# non-seat kind refuses whole, record still readable after
ring4 = bytearray(4096)
i1 = encode(KIND_INTEROP_CALL, 7, 1, b"launch:x")
ring4[:len(i1)] = i1
ir = HostRingReader(session=7, ring=ring4)
try: ir.poll_seat(HostSeatConsumer(session=7))
except ValueError: check("ring non-seat refused", True)
else: check("ring non-seat refused", False)
check("ring non-seat not dropped",
      ir.offset == 0 and ir.read_next() == (1, 1, b"launch:x"))
# seq replay refuses, first record stays committed
ring5 = bytearray(4096)
ring5[:len(s1) * 2] = s1 + encode(
    KIND_SEAT, 7, 1, b"env|guest|1|2|guest|awake")
rr = HostRingReader(session=7, ring=ring5)
rc = HostSeatConsumer(session=7)
try: rr.poll_seat(rc); check("ring seat seq replay", False)
except ValueError: check("ring seat seq replay", True)
check("ring seat replay keeps first only",
      rr.offset == len(s1) and rc.lsn == 1
      and not rc.guest_awake)
# session mismatch refuses before consuming
ring6 = bytearray(4096); ring6[:len(s1)] = s1
mr2 = HostRingReader(session=7, ring=ring6)
try: mr2.poll_seat(HostSeatConsumer(session=999))
except ValueError: check("ring seat session drift", True)
else: check("ring seat session drift", False)
check("ring seat drift offset untouched", mr2.offset == 0)

print(f"PASS={passes} FAIL={fails}")
raise SystemExit(1 if fails else 0)
