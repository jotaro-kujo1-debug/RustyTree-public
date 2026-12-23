#!/usr/bin/env python3
"""SoftWindows seam answerers wired to Wine DLL donor records.

Own code only. Wine user32/kernel32/gdi32 are donor records: this
layer parses their PE export tables at runtime (nothing committed,
no donor binary in repo) and routes seam calls through the record
to the semantics owner. Guest call stops, host answers, guest
resumes eax. Unknown DLL/function fail closed, guest not resumed,
no zero placeholder, original binary never patched.
"""
import os, struct
from seam import PAIRS, _ans

WINE_DLL_DIR = os.environ.get(
    "RT_WINE_DLL_DIR", "/usr/lib/x86_64-linux-gnu/wine/x86_64-windows")
# seam dll -> Wine donor file + probe export proving the record live
DONORS = {
    "user32":   {"file": "user32.dll",   "probe": "CreateWindowExW"},
    "kernel32": {"file": "kernel32.dll", "probe": "CreateFileW"},
    "gdi32":    {"file": "gdi32.dll",    "probe": "BitBlt"},
}

def pe_exports(path):
    """Own PE32+ export-directory parser. Returns (machine, [names])."""
    data = open(path, "rb").read()
    if data[:2] != b"MZ":
        raise ValueError("not-pe")
    pe = struct.unpack_from("<I", data, 0x3c)[0]
    if data[pe:pe+4] != b"PE\0\0":
        raise ValueError("not-pe")
    machine, nsec = struct.unpack_from("<HH", data, pe + 4)
    opt_size = struct.unpack_from("<H", data, pe + 20)[0]
    opt = pe + 24
    magic = struct.unpack_from("<H", data, opt)[0]
    if magic != 0x20b:  # PE32+ only, fail closed otherwise
        raise ValueError("not-pe32plus")
    exp_rva, exp_size = struct.unpack_from("<II", data, opt + 112)
    secs = []
    for i in range(nsec):
        off = opt + opt_size + i * 40
        vsize, vaddr, rsize, rptr = struct.unpack_from("<IIII", data, off + 8)
        secs.append((vaddr, max(vsize, rsize), rptr))
    def rva2off(rva):
        for vaddr, span, rptr in secs:
            if vaddr <= rva < vaddr + span:
                return rptr + (rva - vaddr)
        raise ValueError("bad-rva")
    if not exp_rva:
        return machine, []
    base = rva2off(exp_rva)
    n_names = struct.unpack_from("<I", data, base + 24)[0]
    names_rva = struct.unpack_from("<I", data, base + 32)[0]
    names = []
    for i in range(n_names):
        nrva = struct.unpack_from("<I", data, rva2off(names_rva) + i * 4)[0]
        off = rva2off(nrva)
        end = data.index(b"\0", off)
        names.append(data[off:end].decode("ascii", "strict"))
    return machine, names

def donor_records(dll_dir=None):
    """Wine donor records for user/kernel/gdi, exact from disk."""
    dll_dir = dll_dir or WINE_DLL_DIR
    records = {}
    for dll, spec in DONORS.items():
        path = os.path.join(dll_dir, spec["file"])
        if not os.path.isfile(path):
            records[dll] = {"dll": dll, "ok": False, "reason": "donor-missing"}
            continue
        machine, exports = pe_exports(path)
        records[dll] = {
            "dll": dll, "ok": spec["probe"] in exports,
            "donor": "wine-" + dll, "file": spec["file"],
            "machine": hex(machine), "exports": len(exports),
            "probe": spec["probe"], "probe_present": spec["probe"] in exports,
            "guest": PAIRS[dll]["guest"], "host": PAIRS[dll]["host"],
            "owner": PAIRS[dll]["owner"], "_export_set": set(exports),
        }
    return records

class WineSeam:
    """Seam answerers backed by Wine donor records user/kernel/gdi."""
    def __init__(self, dll_dir=None):
        self.donors = donor_records(dll_dir)
        self.records = []
        self.refused = 0

    def call(self, dll, fn, a, b):
        dll = dll.lower()
        donor = self.donors.get(dll)
        if donor is None:
            self.refused += 1
            return {"ok": False, "reason": "no-wine-donor", "dll": dll,
                    "resumed": False}
        if not donor["ok"]:
            self.refused += 1
            return {"ok": False, "reason": donor.get("reason", "probe-missing"),
                    "dll": dll, "resumed": False}
        # RtAnswer is the seam probe name; it routes to the donor probe export
        real_fn = donor["probe"] if fn == "RtAnswer" else fn
        if real_fn not in donor["_export_set"]:
            self.refused += 1
            return {"ok": False, "reason": "unknown-export", "dll": dll,
                    "fn": fn, "resumed": False}
        if not isinstance(a, int) or not isinstance(b, int):
            self.refused += 1
            return {"ok": False, "reason": "bad-call", "dll": dll,
                    "resumed": False}
        result = _ans(donor["owner"], a, b)
        rec = {"dll": dll, "fn": real_fn, "donor": donor["donor"],
               "guest": donor["guest"], "host": donor["host"],
               "owner": donor["owner"], "eax": result, "resumed": True,
               "binary_patched": False}
        self.records.append(rec)
        return {"ok": True, **rec}

    def summary(self):
        return {"calls": len(self.records), "refused": self.refused,
                "donors": {d: r["exports"] for d, r in self.donors.items()
                           if r["ok"]}}

if __name__ == "__main__":
    s = WineSeam()
    for dll, a, b in [("user32", 19, 23), ("kernel32", 6, 7),
                      ("gdi32", 52, 15)]:
        print(s.call(dll, "RtAnswer", a, b))
    print(s.call("ntdll", "NtAnswer", 1, 2))
    print(s.summary())
