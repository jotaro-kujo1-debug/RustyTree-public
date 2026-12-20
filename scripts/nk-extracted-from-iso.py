#!/usr/bin/env python3
"""Populate ~/.cache/nk/extracted from the pinned Windows eval ISO.

NK gui scenarios need non-symbol-server data files (.mui/.nls/
fonts/manifests) that extract_winvm_data.py normally takes from a
local reference VM. On a runner there is no reference VM, so take
the same files, same SHA-256 pins, from install.wim inside the
evaluation ISO whose URL+hash NK pins in tools/oracle.py.
ISO/WIM downloaded on the runner only; nothing Microsoft is
committed. Fails closed on any hash mismatch or missing file.
"""
import ast
import hashlib
import os
import subprocess
import sys
import urllib.request
from pathlib import Path

NK = Path(sys.argv[1] if len(sys.argv) > 1 else "/tmp/nk")
CACHE = Path.home() / ".cache" / "nk"
OUT = CACHE / "extracted"
WORK = CACHE / "iso-work"


def parse_assignments(path: Path, names: set[str]) -> dict:
    tree = ast.parse(path.read_text())
    found = {}
    for node in tree.body:
        if isinstance(node, ast.Assign) and len(node.targets) == 1:
            t = node.targets[0]
            if isinstance(t, ast.Name) and t.id in names:
                found[t.id] = ast.literal_eval(node.value)
        if isinstance(node, ast.AnnAssign) and isinstance(node.target, ast.Name):
            if node.target.id in names:
                found[node.target.id] = ast.literal_eval(node.value)
    missing = names - found.keys()
    if missing:
        sys.exit(f"nk-extract: {path} missing {sorted(missing)}")
    return found


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def main() -> int:
    oracle = parse_assignments(NK / "tools/oracle.py", {"ISO_URL", "ISO_SHA256"})
    files = parse_assignments(NK / "tools/extract_winvm_data.py", {"FILES"})["FILES"]
    print(f"nk-extract: {len(files)} pinned files", flush=True)
    WORK.mkdir(parents=True, exist_ok=True)
    iso = WORK / "win10-22h2-eval-x64.iso"
    if not iso.exists() or sha256(iso) != oracle["ISO_SHA256"]:
        print("nk-extract: downloading eval ISO (5.5 GB)", flush=True)
        req = urllib.request.Request(oracle["ISO_URL"],
                                     headers={"User-Agent": "nk-fixture-fetch"})
        part = iso.with_suffix(".part")
        with urllib.request.urlopen(req) as r, open(part, "wb") as f:
            while chunk := r.read(1 << 20):
                f.write(chunk)
        if sha256(part) != oracle["ISO_SHA256"]:
            sys.exit("nk-extract: ISO SHA-256 mismatch, refusing")
        part.rename(iso)
    print("nk-extract: ISO hash ok", flush=True)
    wim = WORK / "install.wim"
    if not wim.exists():
        subprocess.run(["7z", "e", "-y", f"-o{WORK}", str(iso),
                        "sources/install.wim"], check=True,
                       capture_output=True)
    if not wim.exists():
        sys.exit("nk-extract: sources/install.wim not in ISO")
    # WIM image 1 root holds Windows/...; extract each pinned path.
    dest = WORK / "wim-out"
    dest.mkdir(exist_ok=True)
    paths = ["/" + ntfs for _, ntfs, _ in files]
    subprocess.run(["wimlib-imagex", "extract", str(wim), "1",
                    "--dest-dir", str(dest), "--no-acls", *paths],
                   check=True)
    ok = 0
    for rel, ntfs, pin in files:
        src = dest / ntfs
        if not src.exists():
            # wimlib extract flattens to basenames in dest-dir;
            # SHA-256 pin below disambiguates identity.
            hits = [h for h in dest.rglob(Path(ntfs).name)]
            src = hits[0] if hits else src
        if not src.exists():
            tree = sorted(str(h.relative_to(dest)) for h in dest.rglob("*"))[:40]
            sys.exit(f"nk-extract: missing in WIM: {ntfs} dest-tree={tree}")
        if pin and sha256(src) != pin:
            sys.exit(f"nk-extract: hash mismatch {rel}")
        target = OUT / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(src.read_bytes())
        ok += 1
    print(f"nk-extract: extracted={ok}/{len(files)} -> {OUT}", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
