#!/usr/bin/env python3
"""Own wrapper/shim/overlay layer for a closed SoftWindows install.
Original binary untouched. No binary patching. Public repo is
the Actions space; binaries are not put here. Fail closed on missing/mismatched binary."""
import hashlib, json, os, sys
def sha256(p):
    h=hashlib.sha256()
    with open(p,'rb') as f:
        for b in iter(lambda:f.read(65536),b''): h.update(b)
    return h.hexdigest()
def plan(cfg):
    root=cfg.get("install_root","/opt/SoftWindows2")
    binary=os.path.join(root,cfg.get("binary","bin/softwindows"))
    if not os.path.isfile(binary): return {"ok":False,"reason":"binary-missing","binary":binary}
    want=cfg.get("binary_sha256")
    got=sha256(binary)
    if want and want!=got: return {"ok":False,"reason":"hash-mismatch","binary":binary,"sha256":got}
    overlay=cfg.get("overlay",{})
    env=dict(cfg.get("env",{})); env["RT_SOFTWINDOWS_ROOT"]=root
    # overlay is our layer only: config values passed via env/file, original untouched
    return {"ok":True,"binary":binary,"sha256":got,"argv":[binary]+cfg.get("args",[]),"env":env,"overlay":overlay,"binary_patched":False}
if __name__=="__main__":
    cfg=json.load(open(sys.argv[1])) if len(sys.argv)>1 else {}
    print(json.dumps(plan(cfg),sort_keys=True))
