#!/usr/bin/env python3
import json, os, subprocess, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import probe

HERE = os.path.dirname(os.path.abspath(__file__))
fails = []
def check(name, cond):
    print(("PASS " if cond else "FAIL ") + name)
    if not cond:
        fails.append(name)

# GTX 1060 3GB fixture
ident = probe.probe(os.path.join(HERE, "fixtures/gtx1060-3gb"))
check("fixture gpu found", ident is not None)
check("vendor 10de", ident["vendor"] == "10de")
check("device 1c02", ident["device"] == "1c02")
check("subsys read", ident["subsys_device"] == "11b9")
check("revision a1", ident["revision"] == "a1")
check("name from nvidia-smi", ident["name"] == "NVIDIA GeForce GTX 1060 3GB")
check("vram 3072", ident["vram_mb"] == 3072)
check("vulkan agrees", ident["vulkan_device_id_agrees"] is True)
check("vulkan api", ident["vulkan"]["vulkan_api"] == "1.4.309")

# No-GPU fixture fails closed
check("no-gpu none", probe.probe(os.path.join(HERE, "fixtures/no-gpu")) is None)

# Parsers
check("lspci short bdf", probe.parse_lspci(
    "01:00.0 VGA compatible controller [0300]: NVIDIA GP106 [10de:1c02] (rev a1)")
    == {"0000:01:00.0": "NVIDIA GP106"})
check("smi parse", probe.parse_nvidia_smi("GeForce GTX 1060 6GB, 6144 MiB")
      == ("GeForce GTX 1060 6GB", 6144))
check("smi empty", probe.parse_nvidia_smi("") == (None, None))
check("vk empty", probe.parse_vulkaninfo("") == {})

# CLI env output feeds seat contract
r = subprocess.run([sys.executable, os.path.join(HERE, "probe.py"),
                    "--fixture", os.path.join(HERE, "fixtures/gtx1060-3gb")],
                   capture_output=True, text=True)
check("cli rc0", r.returncode == 0)
check("cli env device", "RT_GPU_DEVICE_ID=1c02" in r.stdout)
check("cli env vram", "RT_GPU_VRAM_MB=3072" in r.stdout)
check("cli json", json.loads(r.stdout[r.stdout.index("{"):])["gpu"]["device"] == "1c02")

r = subprocess.run([sys.executable, os.path.join(HERE, "probe.py"),
                    "--fixture", os.path.join(HERE, "fixtures/no-gpu")],
                   capture_output=True, text=True)
check("cli no-gpu rc3 dummy", r.returncode == 3 and "dummy" in r.stdout)

# Read-only: no write calls in source
src = open(os.path.join(HERE, "probe.py")).read()
check("no writes in source", "open(" not in src.replace('open(path)', '')
      and "os.remove" not in src and "shutil" not in src)

print(f"PASS={20-len(fails)} FAIL={len(fails)}")
sys.exit(1 if fails else 0)
