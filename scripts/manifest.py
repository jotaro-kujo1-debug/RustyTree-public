#!/usr/bin/env python3
"""Emit probe manifest.json: topology/identity/router context per run.
Usage: manifest.py <out.json> <cycles> <fails> [leg=status ...]"""
import json, subprocess, sys, tomllib, pathlib
out, cycles, fails = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
legs = dict(a.split("=", 1) for a in sys.argv[4:])
t = tomllib.loads(pathlib.Path("topology.toml").read_text())
commit = subprocess.run(["git", "rev-parse", "--short", "HEAD"],
                        capture_output=True, text=True).stdout.strip() or "unknown"
m = {"commit": commit,
     "topology": t["topology"],
     "lun": {k: t["lun"][k] for k in ("host_bind", "guest_portal", "target_iqn")},
     "guest_kernel": t["topology"]["guest_kernel"],
     "guest_net": t["guest"]["net"], "nic": t["guest"]["nic_model"],
     "share": {k: t["share"][k] for k in
               ("protocol", "sid_acl_parity", "authoritative_deny", "mount_user")},
     "registry": t["registry"],
     "router": {"fallback": "wineserver"},
     "legs": legs, "cycles": cycles, "fails": fails}
pathlib.Path(out).write_text(json.dumps(m, indent=2) + "\n")
print(f"manifest {out} commit={commit} cycles={cycles} fails={fails} legs={legs}")
