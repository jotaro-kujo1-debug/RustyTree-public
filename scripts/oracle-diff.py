#!/usr/bin/env python3
"""Oracle diff: same probe binary, real Windows vs RustyTree/Wine.

Mikal test means: cargo tester true to Windows semantics, builds for
Windows target, same probe against real Windows oracle vs translator,
diff statuses/values.

Usage:
  oracle-diff.py <translator.log> <oracle.log>   # diff two runs
  oracle-diff.py --self-test                     # harness proof

Build/run legs (same om_probe.exe both sides):
  x86_64-w64-mingw32-gcc -o om_probe.exe nk-om/om_probe.c -lntdll
  # translator: WINEPREFIX=... wine om_probe.exe > translator.log
  # oracle:     run om_probe.exe on real Windows > oracle.log
  # cargo:      cargo test -p rustytree-authority -p rustytree-nk-om
  #             cargo check --target x86_64-pc-windows-gnu \
  #               -p rustytree-authority -p rustytree-nk-om

Exit: 0 identical semantics, 1 mismatch, 3 BLOCKED (oracle log absent).
Volatile tokens (handles, pointers, grant ids, trace seq) are dropped;
statuses and values are compared exactly. Private RustyTree IOCTL
lines (donor/slice) are translator-only and excluded from oracle diff
-- real Windows has no such codes; NT-semantics lines must match.
"""
import re
import sys
from pathlib import Path

VOLATILE = {"handle", "ptr", "seq", "grant", "w", "h", "ev"}
TRANSLATOR_ONLY = ("donor ", "slice ", "combined ")
KV = re.compile(r"(\w+)=(-?0x[0-9a-fA-F]+|-?\d+)")


def normalize(text: str) -> list[tuple[str, tuple]]:
    rows = []
    for line in text.splitlines():
        line = line.strip()
        if not line or line.startswith(TRANSLATOR_ONLY):
            continue
        pairs = tuple((k, v.lower()) for k, v in KV.findall(line)
                      if k not in VOLATILE)
        if pairs:
            rows.append((line.split()[0], pairs))
    return rows


def diff(translator: str, oracle: str) -> list[str]:
    a, b = normalize(translator), normalize(oracle)
    out = []
    for i in range(max(len(a), len(b))):
        x = a[i] if i < len(a) else None
        y = b[i] if i < len(b) else None
        if x != y:
            out.append(f"line {i}: translator={x} oracle={y}")
    return out


def self_test() -> int:
    wine = ("basic status=0x00000000 len=56 handlecount=1\n"
            "dirquery cycles=5 dirquery_fails=0\n"
            "donor cycle=0 seq=1 grant=1 dfails=0\n"
            "om_probe fails=0\n")
    same = wine.replace("seq=1 grant=1", "seq=9 grant=9")
    bad = wine.replace("len=56", "len=48")
    assert diff(wine, same) == [], diff(wine, same)
    assert len(diff(wine, bad)) == 1
    print("oracle-diff self-test: pass (identical=0 diffs, mutated=1 diff)")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--self-test"]:
        return self_test()
    if len(argv) != 2:
        print(__doc__)
        return 2
    t, o = Path(argv[0]), Path(argv[1])
    if not o.exists():
        print(f"oracle_diff=BLOCKED oracle log absent: {o}")
        return 3
    if not t.exists():
        print(f"oracle_diff=BLOCKED translator log absent: {t}")
        return 3
    d = diff(t.read_text(errors="replace"), o.read_text(errors="replace"))
    for row in d:
        print("MISMATCH", row)
    print(f"oracle_diff mismatches={len(d)} "
          f"translator_rows={len(normalize(t.read_text(errors='replace')))} "
          f"oracle_rows={len(normalize(o.read_text(errors='replace')))}")
    return 1 if d else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
