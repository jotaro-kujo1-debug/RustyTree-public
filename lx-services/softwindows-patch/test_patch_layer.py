#!/usr/bin/env python3
import hashlib,json,os,subprocess,sys,tempfile
root=tempfile.mkdtemp(); os.makedirs(os.path.join(root,"bin"))
b=os.path.join(root,"bin/softwindows"); open(b,"wb").write(b"closed-binary-untouched")
h=hashlib.sha256(b"closed-binary-untouched").hexdigest()
def run(cfg):
    p=os.path.join(root,"cfg.json"); json.dump(cfg,open(p,"w"))
    return json.loads(subprocess.check_output([sys.executable,"patch_layer.py",p],text=True))
r=run({"install_root":root,"binary_sha256":h,"args":["-x"],"overlay":{"display":"olive"},"env":{"A":"1"}})
assert r["ok"] and r["binary_patched"] is False and r["overlay"]["display"]=="olive" and r["env"]["RT_SOFTWINDOWS_ROOT"]==root
assert open(b,"rb").read()==b"closed-binary-untouched"
r=run({"install_root":root,"binary_sha256":"0"*64}); assert not r["ok"] and r["reason"]=="hash-mismatch"
r=run({"install_root":os.path.join(root,"nope")}); assert not r["ok"] and r["reason"]=="binary-missing"
print("softwindows-patch PASS=3 FAIL=0")
