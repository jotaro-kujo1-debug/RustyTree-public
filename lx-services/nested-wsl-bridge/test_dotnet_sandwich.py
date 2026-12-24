#!/usr/bin/env python3
"""Sandwich channel tests. Golden frames are byte-exact: the C# twin
(lx-services/mono-split/SandwichChannel.cs) must produce these bytes.
Membrane only, established=false, guest side is a labelled stub."""
from nested_wsl_bridge import (
    KIND_CALLBACK, KIND_CALLBACK_RESULT, KIND_REG_ANSWER, KIND_REG_ASK,
    KIND_UEV_APPLY, KIND_UEV_CAPTURE, MAX_PAYLOAD, decode, encode,
)
from dotnet_sandwich import (
    OP_DELETE, OP_QUERY, OP_SET, ST_NOT_FOUND, ST_OK, ST_REFUSED,
    GuestAuthorityStub, HostCallbackStub, callback_payload,
    registry_ask_payload, unpack_fields,
)

fails = passes = 0
def check(name, cond):
    global fails, passes
    if cond: passes += 1
    else: fails += 1; print(f"FAIL {name}")

PKG = (b"pkgx-version|dword|1\napp-name|sz|oldgame.exe\n"
       b"window-width|dword|1920\nblob|binary|deadbeef0102\n")
KEY = r"Software\RustyTree\UevTalkTest"

# golden frames (session 7): C# must match byte-exact
GOLD_REG_ASK = bytes.fromhex(
    "52544e570104070001000000000000003c000000021e00536f6674776172655c"
    "5275737479547265655c55657654616c6b546573740c0077696e646f772d7769"
    "647468050064776f726404003139323041fce83a")
GOLD_UEV_APPLY = bytes.fromhex(
    "52544e570106070002000000000000005e000000706b67782d76657273696f6e"
    "7c64776f72647c310a6170702d6e616d657c737a7c6f6c6467616d652e657865"
    "0a77696e646f772d77696474687c64776f72647c313932300a626c6f627c6269"
    "6e6172797c6465616462656566303130320a4f9dbe76")
GOLD_CALLBACK = bytes.fromhex(
    "52544e5701080700030000000000000020000000040063622d310d004f6e5769"
    "6e646f774d6f7665640900313932307831303830050b75b0")
check("golden reg ask", encode(KIND_REG_ASK, 7, 1, registry_ask_payload(
    OP_SET, KEY, "window-width", "dword", "1920")) == GOLD_REG_ASK)
check("golden uev apply", encode(KIND_UEV_APPLY, 7, 2, PKG) == GOLD_UEV_APPLY)
check("golden callback", encode(KIND_CALLBACK, 7, 3, callback_payload(
    "cb-1", "OnWindowMoved", "1920x1080")) == GOLD_CALLBACK)

# registry ask/answer through guest stub: host asks, guest answers
guest = GuestAuthorityStub(session=7)
kind, sess, seq, payload = decode(guest.handle(GOLD_REG_ASK))
check("reg set answer", (kind, sess, seq) == (KIND_REG_ANSWER, 7, 1)
      and payload[0] == ST_OK
      and unpack_fields(payload, 1) == ["dword", "1920"])
q = encode(KIND_REG_ASK, 7, 2, registry_ask_payload(OP_QUERY, KEY, "window-width"))
kind, _, _, payload = decode(guest.handle(q))
check("reg query answer", payload[0] == ST_OK
      and unpack_fields(payload, 1) == ["dword", "1920"])
q = encode(KIND_REG_ASK, 7, 3, registry_ask_payload(OP_QUERY, KEY, "nope"))
_, _, _, payload = decode(guest.handle(q))
check("reg query notfound", payload[0] == ST_NOT_FOUND)
d = encode(KIND_REG_ASK, 7, 4, registry_ask_payload(OP_DELETE, KEY, "window-width"))
_, _, _, payload = decode(guest.handle(d))
check("reg delete ok", payload[0] == ST_OK
      and (KEY, "window-width") not in guest.registry)

# UE-V apply -> capture byte-identical; capture ask repeats it
guest2 = GuestAuthorityStub(session=7)
# seq must advance; golden apply is seq 2, so burn seq 1 with a query
guest2.handle(encode(KIND_REG_ASK, 7, 1,
                     registry_ask_payload(OP_QUERY, KEY, "x")))
kind, _, seq, payload = decode(guest2.handle(GOLD_UEV_APPLY))
check("uev apply capture identical", kind == KIND_UEV_CAPTURE
      and seq == 2 and payload == PKG)
kind, _, _, payload = decode(guest2.handle(encode(KIND_UEV_CAPTURE, 7, 3, b"")))
check("uev capture ask", kind == KIND_UEV_CAPTURE and payload == PKG)
check("uev mirrored to registry",
      guest2.registry[(KEY, "app-name")] == ("sz", "oldgame.exe"))

# malformed UE-V refuses whole, nothing written
before = dict(guest2.registry)
bad_pkg = b"good|sz|v\nbad|dword|notanint\n"
try:
    guest2.handle(encode(KIND_UEV_APPLY, 7, 4, bad_pkg)); check("uev malformed refused", False)
except ValueError: check("uev malformed refused", True)
check("uev malformed no write", guest2.registry == before
      and guest2.last_seq == 3)

# callback invocation record -> host delegate stub
host = HostCallbackStub(session=7,
                        handlers={"OnWindowMoved": lambda a: "moved:" + a})
# golden callback is seq 3; fresh host last_seq=0 accepts it
kind, _, seq, payload = decode(host.handle(GOLD_CALLBACK))
check("callback result", kind == KIND_CALLBACK_RESULT and seq == 3
      and payload[0] == ST_OK
      and unpack_fields(payload, 1) == ["moved:1920x1080"])
unk = encode(KIND_CALLBACK, 7, 4, callback_payload("cb-2", "NoSuch", "x"))
_, _, _, payload = decode(host.handle(unk))
check("callback unknown refused", payload[0] == ST_REFUSED)

# drift / torn / checksum / oversize / replay refuse whole, no write
guest3 = GuestAuthorityStub(session=7)
for name, raw in [
    ("drift", encode(KIND_REG_ASK, 999, 1,
                     registry_ask_payload(OP_SET, KEY, "a", "sz", "v"))),
    ("torn", GOLD_REG_ASK[:-3]),
    ("checksum", GOLD_REG_ASK[:-5] + b"Z" + GOLD_REG_ASK[-4:]),
]:
    try:
        guest3.handle(raw); check(name + " refused", False)
    except ValueError: check(name + " refused", True)
check("refusals no write", guest3.registry == {} and guest3.refused == 3)
try:
    encode(KIND_UEV_APPLY, 7, 1, b"x" * (MAX_PAYLOAD + 1))
    check("oversize refused", False)
except ValueError: check("oversize refused", True)
guest3.handle(GOLD_REG_ASK)
try:
    guest3.handle(GOLD_REG_ASK); check("replay refused", False)
except ValueError: check("replay refused", True)
check("established false", guest3.established is False
      and "stub" in guest3.label)

print(f"PASS={passes} FAIL={fails}")
raise SystemExit(1 if fails else 0)
