#!/usr/bin/env python3
import os, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__))
PASS = FAIL = 0
def check(name, cond):
    global PASS, FAIL
    if cond: PASS += 1
    else: FAIL += 1; print("FAIL", name)
def read(f): return open(os.path.join(HERE, f)).read()

frag = read("rustytree-wsl.config")
for s in ["HYPERV=y","HYPERV_VSOCKETS=y","VSOCKETS=y","VIRTIO_FS=y","FUSE_FS=y","9P_FS=y","NTSYNC"]:
    check("frag "+s, "CONFIG_"+s in frag)
check("frag not standalone note", "Never standalone" in frag)

out = subprocess.run(["bash", os.path.join(HERE,"build-wsl-kernel.sh"), "--dry-run"],
                     capture_output=True, text=True)
check("dry-run exit0", out.returncode == 0)
check("dry-run established=false", "established=false" in out.stdout)
check("dry-run no wslconfig write", "no .wslconfig write" in out.stdout)
check("dry-run msft base", "Microsoft/config-wsl" in out.stdout)

tpl = read("wslconfig.template")
check("wslconfig kernel doubled", r"kernel=C:\\Users\\" in tpl)
check("wslconfig global note", "GLOBAL" in tpl)
check("wslconfig rollback note", "rollback" in tpl.lower())

rb = read("rollback-wslconfig.ps1")
check("rollback backup", "rustytree-bak" in rb)
check("rollback shutdown", "wsl --shutdown" in rb)
check("rollback strips kernel", "kernel(Modules)?" in rb)

unit = read("rustytree-nested-bridge.service")
check("unit exec client", "bridge-client.py" in unit)
check("unit install target", "multi-user.target" in unit)
check("wsl.conf systemd", "systemd=true" in read("wsl.conf.snippet"))

sys.path.insert(0, HERE)
import importlib.util
spec = importlib.util.spec_from_file_location("bc", os.path.join(HERE,"bridge-client.py"))
bc = importlib.util.module_from_spec(spec); spec.loader.exec_module(bc)
check("client clean exit no server", bc.main(retries=1, delay=0) == 0)
check("readme established=false", "established=false" in read("README.md"))
check("readme cachyos rootfs fact", "rootfs" in read("README.md"))

print(f"cachyos-wiring PASS={PASS} FAIL={FAIL}")
sys.exit(1 if FAIL else 0)
