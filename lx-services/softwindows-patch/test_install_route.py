#!/usr/bin/env python3
import struct, os, tempfile
from install_route import parse_elf, parse_pe, install_plan, ABI_ANSWERERS

def elf32(machine, interp):
    # minimal ELF32 BE/LE with PT_INTERP + PT_LOAD
    e = ">" if machine in (8, 2) else "<"
    ident = b"\x7fELF" + bytes([1, 2 if e == ">" else 1, 1]) + b"\0" * 9
    phoff = 52
    interp_b = interp.encode() + b"\0"
    ph = struct.pack(e + "IIIIIIII", 3, phoff + 64, 0x1000, 0x1000, len(interp_b), len(interp_b), 4, 1)
    ph += struct.pack(e + "IIIIIIII", 1, 0, 0, 0, 200, 200, 5, 0x1000)
    hdr = ident + struct.pack(e + "HHIIIIIHHHHHH", 2, machine, 1, 0x1000, phoff, 0, 0, 52, 32, 2, 0, 0, 0)
    return hdr + ph + interp_b

passed = 0
for machine, interp, abi in [(8, "/usr/lib/libc.so.1", "IRIX"), (2, "/usr/lib/ld.so.1", "Solaris")]:
    with tempfile.NamedTemporaryFile(delete=False) as f:
        f.write(elf32(machine, interp)); p = f.name
    plan = install_plan(p); os.unlink(p)
    assert plan["abi"] == abi and plan["installable"] and "no QEMU" in plan["route"], plan
    assert plan["parsed"]["interp"] == interp
    passed += 1
assert set(ABI_ANSWERERS) == {"IRIX", "Solaris", "NT"}; passed += 1
assert parse_elf(b"nope") is None and parse_pe(b"nope") is None; passed += 1
print(f"install_route PASS={passed} FAIL=0")
