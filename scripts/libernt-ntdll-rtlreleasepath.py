#!/usr/bin/env python3
"""Weave ntdll!RtlReleasePath into a seeded LiberNT ntdll.dll copy.

LiberNT/ReactOS ntdll lacks RtlReleasePath (the one static missing
export blocking kernel32_test snap, ready-gate attempt 3). Wine
semantics (dlls/ntdll/loader.c): RtlReleasePath(path) ==
RtlFreeHeap(GetProcessHeap(), 0, path). RtlFreeSid has identical
1-arg process-heap-free semantics and is already exported.

Export names must stay sorted for Ldr binary search. The unused
RtlReleaseMemoryStream slot sits exactly where RtlReleasePath
sorts (RtlReleaseActivationContext < RtlReleasePath <
RtlReleasePebLock) and nothing in system32/tests imports it
(verified 2026-12-20). Rename that slot in place and repoint its
function RVA at RtlFreeSid. Applied only to the one-root seeded
copy; hardlink to seed sysroot is broken via atomic replace, the
seed itself is never mutated. Idempotent.
"""
import os
import struct
import sys
import tempfile

NEW = b"RtlReleasePath"
DONOR = b"RtlReleaseMemoryStream"
TARGET = b"RtlFreeSid"


def main(path):
    data = bytearray(open(path, "rb").read())
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    nsec = struct.unpack_from("<H", data, pe + 6)[0]
    optsz = struct.unpack_from("<H", data, pe + 20)[0]
    opt = pe + 24
    erva, _esz = struct.unpack_from("<II", data, opt + 112)
    secs = []
    for i in range(nsec):
        o = opt + optsz + 40 * i
        vs, va, rs, rp = struct.unpack_from("<IIII", data, o + 8)
        secs.append((va, vs, rp, rs))

    def off(rva):
        for va, vs, rp, rs in secs:
            if va <= rva < va + max(vs, rs):
                return rp + (rva - va)
        raise ValueError("rva %#x not in any section" % rva)

    eo = off(erva)
    nn = struct.unpack_from("<I", data, eo + 24)[0]
    af, an, ao = struct.unpack_from("<III", data, eo + 28)
    entries = []  # (name, name_off, ordinal)
    for i in range(nn):
        nr = struct.unpack_from("<I", data, off(an) + 4 * i)[0]
        no = off(nr)
        name = bytes(data[no:data.index(b"\0", no)])
        ordinal = struct.unpack_from("<H", data, off(ao) + 2 * i)[0]
        entries.append((name, no, ordinal))
    names = [e[0] for e in entries]
    if NEW in names:
        print("rtlreleasepath: already present, no-op")
        return 0
    if names != sorted(names):
        print("rtlreleasepath: export names unsorted, refusing")
        return 1
    idx = names.index(DONOR)
    if not (names[idx - 1] < NEW < names[idx + 1]):
        print("rtlreleasepath: donor slot does not sort for new name")
        return 1
    if len(DONOR) < len(NEW):
        print("rtlreleasepath: donor name too short")
        return 1
    tidx = names.index(TARGET)
    target_rva = struct.unpack_from(
        "<I", data, off(af) + 4 * entries[tidx][2])[0]
    _name, name_off, ordinal = entries[idx]
    data[name_off:name_off + len(DONOR) + 1] = \
        NEW + b"\0" * (len(DONOR) + 1 - len(NEW))
    struct.pack_into("<I", data, off(af) + 4 * ordinal, target_rva)
    fd, tmp = tempfile.mkstemp(dir=os.path.dirname(path),
                               prefix=".ntdll-rtp-")
    with os.fdopen(fd, "wb") as f:
        f.write(data)
    os.replace(tmp, path)  # breaks hardlink to seed, atomic
    print("rtlreleasepath: wove %s -> %s rva %#x (donor slot %s)"
          % (NEW.decode(), TARGET.decode(), target_rva,
             DONOR.decode()))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))
