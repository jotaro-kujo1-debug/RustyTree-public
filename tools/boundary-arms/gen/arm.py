# GENERATED from schema/arm.capnp by codegen.py - do not edit

import hashlib, struct
DOORS = {"registryQuery": 0, "winlogonShell": 1, "winlogonUserinit": 2, "helpPaneClsid": 3}
def arm_hash(door, name, payload):
    return hashlib.sha256(struct.pack("<H", door) + name.encode() + b"\0" + payload).digest()
def encode(seq, epoch, door, name, payload):
    sha = arm_hash(door, name, payload)
    seg = b"RTAR" + struct.pack("<HHQQII", 1, door, seq, epoch, len(name), len(payload)) + name.encode() + payload + sha
    words = (len(seg) + 7) // 8
    return struct.pack("<II", 0, words) + seg.ljust(words*8, b"\0")
def decode(b):
    if len(b) < 8: return None
    cnt, words = struct.unpack_from("<II", b)
    if cnt != 0 or len(b) < 8 + words*8: return None
    s = b[8:8+words*8]
    if s[:4] != b"RTAR": return None
    ver, door, seq, epoch, nl, pl = struct.unpack_from("<HHQQII", s, 4)
    if ver != 1 or door not in DOORS.values() or nl > 4096 or pl > 1000000: return None
    if 32 + nl + pl + 32 > len(s): return None
    name = s[32:32+nl].decode(); payload = s[32+nl:32+nl+pl]; sha = s[32+nl+pl:32+nl+pl+32]
    if arm_hash(door, name, payload) != sha: return None  # fail closed
    return dict(seq=seq, epoch=epoch, door=door, name=name, payload=payload)
