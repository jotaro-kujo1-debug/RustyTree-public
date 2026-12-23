#!/usr/bin/env python3
"""Disable ATLASSERT dialog in seeded LiberNT explorer.exe.

Proven 2026-12-21: explorer asserts atlwin.h:1210
::IsWindow(hWnd) in CWindowImplRoot::SubclassWindow
(toolbar/tooltip subclass; ReactOS CORE-18016 shape), and
the CRT assertion dialog thread then crashes in win32k
paint (SEH loop win32k.sys+0x7b9f5), so Ignore can never
be clicked - probe PostMessage WM_COMMAND/BM_CLICK/
LBUTTON all land, dialog never pumps. ReactOS fixed this
class in source by disabling the ATLASSERTs. Same weave
on the seeded copy only (seed sysroot never mutated,
atomic replace breaks hardlink): rename msvcrt import
"_wassert" -> "rand" (harmless return; x64 caller cleans
args) so asserts return like Ignore. Loud, idempotent,
only on the known LiberNT explorer seed hash family:
refuses if "_wassert" import string absent and "rand"
patch not already present.
Usage: libernt-explorer-assert.py <explorer.exe>
"""
import os, sys, tempfile

p = sys.argv[1]
d = open(p, "rb").read()
# ATLASSERT -> _CrtDbgReportW (proven: _wassert rename alone
# still asserted). Rename both assert imports to rand.
pairs = [(b"_wassert\x00", b"rand\x00sert"),
         (b"_CrtDbgReportW\x00", b"rand\x00bgReportW\x00")]
for old, new in pairs:
    assert len(old) == len(new), (old, new)
    if old in d:
        assert d.count(old) == 1, f"{old} occurrences={d.count(old)}"
        d = d.replace(old, new)
    elif new not in d:
        print(f"explorer-assert: no {old!r} import, refusing")
        sys.exit(1)
fd, tmp = tempfile.mkstemp(dir=os.path.dirname(p), suffix=".tmp")
with os.fdopen(fd, "wb") as f:
    f.write(d)
os.replace(tmp, p)
print("explorer-assert: wove _wassert -> rand "
      "(ATLASSERT dialog disabled, CORE-18016 shape)")
