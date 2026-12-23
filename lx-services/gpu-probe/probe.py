#!/usr/bin/env python3
"""Read-only PC GPU probe for the LX seat. Membrane until run on Mikal's PC.

Reads only: /sys/bus/pci/devices/* (vendor/device/subsystem/revision/class),
optional `lspci -nn`, optional `vulkaninfo --summary`, optional
`nvidia-smi --query-gpu=name,memory.total --format=csv,noheader`.
Writes nothing. Prints shell env lines for the seat plus identity JSON.

Seat contract (lx-services/gpu/gpu_service.py): RT_GPU_DEVICE_ID hex,
RT_GPU_VRAM_MB, RT_GPU_NAME. No display GPU found -> prints dummy note,
exit 3, seat keeps Lavapipe dummy identity. Never guesses a device id.

Fixture mode for tests: --fixture DIR reads DIR/sysfs/<bdf>/* files,
DIR/lspci.txt, DIR/vulkaninfo.txt, DIR/nvidia-smi.txt instead of live system.
"""
import argparse, json, os, re, subprocess, sys

DISPLAY_CLASS = 0x03  # PCI base class 03 = display controller


def read_file(path):
    try:
        with open(path) as f:
            return f.read().strip()
    except OSError:
        return None


def parse_sysfs(root):
    gpus = []
    if not os.path.isdir(root):
        return gpus
    for bdf in sorted(os.listdir(root)):
        d = os.path.join(root, bdf)
        cls = read_file(os.path.join(d, "class"))
        vendor = read_file(os.path.join(d, "vendor"))
        device = read_file(os.path.join(d, "device"))
        if not cls or not vendor or not device:
            continue
        try:
            cls_i, ven_i, dev_i = int(cls, 16), int(vendor, 16), int(device, 16)
        except ValueError:
            continue
        if (cls_i >> 16) != DISPLAY_CLASS:
            continue
        def opt(name):
            v = read_file(os.path.join(d, name))
            try:
                return int(v, 16) if v else 0
            except ValueError:
                return 0
        gpus.append(dict(bdf=bdf, vendor=ven_i, device=dev_i,
                         subsys_vendor=opt("subsystem_vendor"),
                         subsys_device=opt("subsystem_device"),
                         revision=opt("revision"), pci_class=cls_i))
    return gpus


def parse_lspci(text):
    """bdf -> human name from `lspci -nn` lines."""
    names = {}
    for line in (text or "").splitlines():
        m = re.match(r"^((?:[0-9a-f]{4}:)?[0-9a-f]{2}:[0-9a-f]{2}\.[0-9a-f])\s+.*?:\s+(.*?)\s*\[[0-9a-f]{4}:[0-9a-f]{4}\]", line, re.I)
        if m:
            bdf = m.group(1).lower()
            if len(bdf) == 7:  # short form 01:00.0 -> 0000:01:00.0
                bdf = "0000:" + bdf
            names[bdf] = m.group(2).strip()
    return names


def parse_vulkaninfo(text):
    """First discrete GPU block from `vulkaninfo --summary`."""
    info = {}
    if not text:
        return info
    m = re.search(r"deviceName\s*=\s*(.+)", text)
    if m:
        info["vulkan_device_name"] = m.group(1).strip()
    m = re.search(r"vendorID\s*=\s*(0x[0-9a-fA-F]+|\d+)", text)
    if m:
        info["vulkan_vendor_id"] = int(m.group(1), 0)
    m = re.search(r"deviceID\s*=\s*(0x[0-9a-fA-F]+|\d+)", text)
    if m:
        info["vulkan_device_id"] = int(m.group(1), 0)
    m = re.search(r"driverName\s*=\s*(.+)", text)
    if m:
        info["vulkan_driver"] = m.group(1).strip()
    m = re.search(r"apiVersion\s*=\s*([0-9.]+)", text)
    if m:
        info["vulkan_api"] = m.group(1).strip()
    return info


def parse_nvidia_smi(text):
    """'NVIDIA GeForce GTX 1060 3GB, 3072 MiB' -> (name, vram_mb)."""
    if not text:
        return None, None
    line = text.strip().splitlines()[0] if text.strip() else ""
    m = re.match(r"(.+?),\s*(\d+)\s*MiB", line)
    if m:
        return m.group(1).strip(), int(m.group(2))
    return None, None


def run_readonly(cmd):
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=20)
        return r.stdout if r.returncode == 0 else ""
    except (OSError, subprocess.TimeoutExpired):
        return ""


def probe(fixture=None):
    if fixture:
        gpus = parse_sysfs(os.path.join(fixture, "sysfs"))
        lspci = read_file(os.path.join(fixture, "lspci.txt")) or ""
        vk = read_file(os.path.join(fixture, "vulkaninfo.txt")) or ""
        smi = read_file(os.path.join(fixture, "nvidia-smi.txt")) or ""
    else:
        gpus = parse_sysfs("/sys/bus/pci/devices")
        lspci = run_readonly(["lspci", "-nn"])
        vk = run_readonly(["vulkaninfo", "--summary"])
        smi = run_readonly(["nvidia-smi", "--query-gpu=name,memory.total",
                            "--format=csv,noheader"])
    if not gpus:
        return None
    # Prefer NVIDIA discrete (GTX 1060 shape), else first display device.
    gpu = next((g for g in gpus if g["vendor"] == 0x10DE), gpus[0])
    names = parse_lspci(lspci)
    name = names.get(gpu["bdf"].lower())
    smi_name, vram_mb = parse_nvidia_smi(smi)
    vk_info = parse_vulkaninfo(vk)
    # Cross-check: vulkan device id, when present, must agree or be noted.
    vk_agrees = None
    if "vulkan_device_id" in vk_info:
        vk_agrees = vk_info["vulkan_device_id"] == gpu["device"]
    identity = dict(
        bdf=gpu["bdf"], vendor=f"{gpu['vendor']:04x}",
        device=f"{gpu['device']:04x}",
        subsys_vendor=f"{gpu['subsys_vendor']:04x}",
        subsys_device=f"{gpu['subsys_device']:04x}",
        revision=f"{gpu['revision']:02x}",
        name=smi_name or vk_info.get("vulkan_device_name") or name or "unknown GPU",
        vram_mb=vram_mb, vulkan=vk_info, vulkan_device_id_agrees=vk_agrees,
        source="fixture" if fixture else "live-readonly")
    return identity


def main(argv=None):
    ap = argparse.ArgumentParser(description="Read-only GPU probe for LX seat")
    ap.add_argument("--fixture", help="fixture dir instead of live system")
    ap.add_argument("--json-only", action="store_true")
    args = ap.parse_args(argv)
    identity = probe(args.fixture)
    if identity is None:
        print("# no display GPU found; seat keeps Lavapipe dummy identity")
        print(json.dumps({"gpu": None, "dummy": True}))
        return 3
    if not args.json_only:
        print(f"RT_GPU_DEVICE_ID={identity['device']}")
        if identity["vram_mb"]:
            print(f"RT_GPU_VRAM_MB={identity['vram_mb']}")
        print(f"RT_GPU_NAME='{identity['name']}'")
    print(json.dumps({"gpu": identity}, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
