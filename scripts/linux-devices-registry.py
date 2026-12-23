#!/usr/bin/env python3
"""Linux sysfs/procfs -> Windows PnP Enum registry (glue).

Mikal 2026-12-21: LiberNT Device Manager / Control Panel in
Linux userspace honoring real Linux devices. devmgmt.exe
enumerates HKLM\\SYSTEM\\ControlSet001\\Enum\\ROOT\\* (proven
2026-12-21: only BASICDISPLAY/MEDIA in seed, tree shows
Display adapters only). This writes registry.d format
(regcm.inc: "key\\t-\\t1\\t" / "key\\t=name\\ttype\\thexdata",
registry.d overrides hives) with one ROOT device per real
Linux device: net/block/drm/input/usb/cpu from sysfs/procfs
of THIS host. Container run = membrane devices, labelled;
PC run = his real GTX 1060/drives/controllers. Dummy
BASICDISPLAY stays honest when no drm card exists.
Usage: linux-devices-registry.py <root>  (writes
<root>/registry.d/06-linux-devices.db and
<root>/drive_c/RustyTree/linux-devices.txt)
"""
import os, sys

ROOT = sys.argv[1]
ENUM = r"\Registry\Machine\SYSTEM\ControlSet001\Enum\ROOT"
CLASSES = {  # class name -> (ClassGuid, label)
    "Net": ("{4d36e972-e325-11ce-bfc1-08002be10318}", "Network adapters"),
    "DiskDrive": ("{4d36e967-e325-11ce-bfc1-08002be10318}", "Disk drives"),
    "Display": ("{4d36e968-e325-11ce-bfc1-08002be10318}", "Display adapters"),
    "HIDClass": ("{745a17a0-74d3-11d0-b6fe-00a0c90f57da}",
                 "Human Interface Devices"),
    "USB": ("{36fc9e60-c465-11cf-8056-444553540000}",
            "Universal Serial Bus controllers"),
    "Processor": ("{50127dca-812a-11d0-bec7-08002be2092f}", "Processors"),
    "Media": ("{4d36e96c-e325-11ce-bfc1-08002be10318}",
              "Sound, video and game controllers"),
}

def ls(p):
    try: return sorted(os.listdir(p))
    except OSError: return []

def read(p):
    try:
        with open(p) as f: return f.read().strip()
    except OSError: return ""

devices = []  # (instance_id, class, desc)
for n in ls("/sys/class/net"):
    if n == "lo": continue
    devices.append((f"LINUXNET{n.upper()}", "Net",
                    f"Linux network adapter {n}"))
for n in ls("/sys/class/block"):
    if n.startswith(("loop", "ram")): continue
    size = read(f"/sys/class/block/{n}/size")
    gb = f" ({int(size)*512//10**9} GB)" if size.isdigit() else ""
    devices.append((f"LINUXDISK{n.upper()}", "DiskDrive",
                    f"Linux disk {n}{gb}"))
cards = [n for n in ls("/sys/class/drm") if n.startswith("card")
         and "-" not in n]
for n in cards:
    ue = read(f"/sys/class/drm/{n}/device/uevent")
    pci = next((l.split("=",1)[1] for l in ue.splitlines()
                if l.startswith("PCI_ID=")), "")
    devices.append((f"LINUXDRM{n.upper()}", "Display",
                    f"Linux display adapter {n}" + (f" PCI {pci}" if pci else "")))
for n in ls("/sys/class/input"):
    if not n.startswith("input"): continue
    name = read(f"/sys/class/input/{n}/name") or n
    devices.append((f"LINUXINPUT{n.upper()}", "HIDClass",
                    f"Linux input {name}"))
for n in ls("/sys/bus/usb/devices"):
    if ":" in n or n.startswith("usb"): continue
    prod = read(f"/sys/bus/usb/devices/{n}/product")
    vid = read(f"/sys/bus/usb/devices/{n}/idVendor")
    pid = read(f"/sys/bus/usb/devices/{n}/idProduct")
    if not vid: continue
    devices.append((f"LINUXUSB{vid.upper()}{pid.upper()}", "USB",
                    f"Linux USB {prod or n} ({vid}:{pid})"))
cpu = ""
for line in read("/proc/cpuinfo").splitlines():
    if line.startswith("model name"):
        cpu = line.split(":",1)[1].strip(); break
if cpu:
    devices.append(("LINUXCPU0", "Processor", f"Linux processor {cpu}"))
for n in ls("/sys/class/sound"):
    if n.startswith("card"):
        devices.append((f"LINUXSND{n.upper()}", "Media",
                        f"Linux sound {n}"))

def hexsz(s):
    return (s + "\0").encode("utf-16-le").hex()

lines = []
for inst, cls, desc in devices:
    guid, _ = CLASSES[cls]
    key = f"{ENUM}\\{inst}\\0000"
    lines.append(f"{ENUM}\\{inst}\t-\t1\t")
    lines.append(f"{key}\t-\t1\t")
    for name, val in (("Class", cls), ("ClassGuid", guid),
                      ("DeviceDesc", desc), ("FriendlyName", desc),
                      ("Mfg", "Linux (RustyTree sysfs)"),
                      ("Driver", f"{{00000000-0000-0000-0000-000000000000}}\\0000")):
        lines.append(f"{key}\t={name}\t1\t{hexsz(val)}")
    # ConfigFlags=0 dword: device present/enabled in tree
    lines.append(f"{key}\t=ConfigFlags\t4\t00000000")
if not cards:
    # Honest dummy: no Linux drm card in this container.
    key = f"{ENUM}\\BASICDISPLAY\\0000"
    desc = "Microsoft Basic Display Adapter (dummy, membrane - no Linux drm card)"
    lines.append(f"{key}\t=DeviceDesc\t1\t{hexsz(desc)}")
    lines.append(f"{key}\t=FriendlyName\t1\t{hexsz(desc)}")

os.makedirs(f"{ROOT}/registry.d", exist_ok=True)
with open(f"{ROOT}/registry.d/06-linux-devices.db", "w") as f:
    f.write("\n".join(lines) + "\n")
os.makedirs(f"{ROOT}/drive_c/RustyTree", exist_ok=True)
with open(f"{ROOT}/drive_c/RustyTree/linux-devices.txt", "w") as f:
    f.write("RustyTree Linux devices (host sysfs/procfs snapshot)\n")
    f.write("membrane/container devices unless run on PC\n\n")
    for inst, cls, desc in devices:
        f.write(f"[{CLASSES[cls][1]}] {desc}  (ROOT\\{inst}\\0000)\n")
    if not cards:
        f.write("[Display adapters] dummy BASICDISPLAY only "
                "(no Linux drm card here)\n")
print(f"linux-devices: {len(devices)} devices -> "
      f"{ROOT}/registry.d/06-linux-devices.db")
for inst, cls, desc in devices:
    print(f"  {cls}: {desc}")
