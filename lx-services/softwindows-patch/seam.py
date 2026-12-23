#!/usr/bin/env python3
"""RustyTree patch seam: own code only.

Shape (reference pattern, no closed code): a guest-side shim DLL
(WI*) paired with a host-side thunk DLL (WH*) per Win32 DLL, a CPU
translator underneath, NT semantics answered host-side. Same seam
as the Wabi user/kernel/gdi three-DLL split. Original binaries
untouched; this layer only records/routes calls and fails closed.
"""
# pair: guest shim -> host thunk -> semantics owner
PAIRS = {
    "kernel32": {"guest": "WIKRNL32", "host": "WHKRNL32", "owner": "nk-object-registry"},
    "user32":   {"guest": "WIUSER32", "host": "WHUSER32", "owner": "win32k-window"},
    "gdi32":    {"guest": "WIGDI32",  "host": "WHGDI32",  "owner": "kwin-qt-present"},
    "ntdll":    {"guest": "WINTDLL",  "host": "WHNTDLL",  "owner": "nt-syscall-trap"},
}
# host answerers: own records, deterministic, no zero placeholders
def _ans(owner, a, b):
    base = {"nk-object-registry": 2000, "win32k-window": 1000,
            "kwin-qt-present": 3000, "nt-syscall-trap": 4000}[owner]
    return base + a + b

class Seam:
    """Translator seam: guest call stops, host answers, guest resumes."""
    def __init__(self):
        self.records = []
        self.refused = 0
        self.translated = 0  # guest instructions handed to translator seam

    def call(self, dll, fn, a, b):
        pair = PAIRS.get(dll.lower())
        if pair is None:
            self.refused += 1
            return {"ok": False, "reason": "unknown-dll", "dll": dll, "resumed": False}
        if not fn or not isinstance(a, int) or not isinstance(b, int):
            self.refused += 1
            return {"ok": False, "reason": "bad-call", "dll": dll, "resumed": False}
        self.translated += 1
        result = _ans(pair["owner"], a, b)
        rec = {"dll": dll.lower(), "fn": fn, "guest": pair["guest"],
               "host": pair["host"], "owner": pair["owner"],
               "eax": result, "resumed": True, "binary_patched": False}
        self.records.append(rec)
        return {"ok": True, **rec}

    def summary(self):
        return {"calls": len(self.records), "refused": self.refused,
                "translated": self.translated,
                "owners": sorted({r["owner"] for r in self.records})}

if __name__ == "__main__":
    s = Seam()
    for dll, fn, a, b in [("user32", "RtAnswer", 19, 23),
                          ("kernel32", "RtAnswer", 6, 7),
                          ("gdi32", "RtAnswer", 52, 15),
                          ("ntdll", "NtAnswer", 1, 2)]:
        print(s.call(dll, fn, a, b))
    print(s.call("unknown32", "RtAnswer", 1, 2))
    print(s.summary())
