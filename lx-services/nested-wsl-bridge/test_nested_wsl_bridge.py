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

print(f"PASS={passes} FAIL={fails}")
raise SystemExit(1 if fails else 0)
