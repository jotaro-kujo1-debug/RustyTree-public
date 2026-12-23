#!/usr/bin/env python3
"""Drop-in Venus setup for RustyTree libvirt domains.

Parses domain XML properly (no sed), applies the proven Venus shape:
memfd shared memoryBacking, virtio-vga-gl blob on, SPICE gl off +
egl-headless rendernode, qemu:commandline -global blob/hostmem/venus
(the fastchain/vgpu3d template shape, which sidesteps libvirt not
translating blob='on' into the QEMU device JSON).

Stdlib only. Idempotent. Fail closed on parse error / video shape.
Host checks are read-only; this tool never edits host config files.
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
import xml.etree.ElementTree as ET

QEMU_NS = "http://libvirt.org/schemas/domain/qemu/1.0"
ET.register_namespace("qemu", QEMU_NS)
Q = "{%s}" % QEMU_NS

DEFAULT_RENDERNODE = "/dev/dri/by-path/pci-0000:01:00.0-render"
DEFAULT_HOSTMEM = 2 * 1024 ** 3


class VenusError(Exception):
    pass


def parse_hostmem(text):
    m = re.fullmatch(r"(\d+)([KMGkmg]?)[Bb]?", text.strip())
    if not m:
        raise VenusError("bad --hostmem %r (want bytes or e.g. 2G)" % text)
    mult = {"": 1, "k": 1024, "m": 1024 ** 2, "g": 1024 ** 3}[m.group(2).lower()]
    value = int(m.group(1)) * mult
    if value <= 0:
        raise VenusError("--hostmem must be > 0")
    return value


def _sub(parent, tag, attrib=None):
    el = ET.SubElement(parent, tag)
    if attrib:
        el.attrib.update(attrib)
    return el


def _ensure_memory_backing(root):
    mb = root.find("memoryBacking")
    if mb is None:
        mb = ET.Element("memoryBacking")
        idx = 0
        for i, child in enumerate(root):
            if child.tag in ("memory", "currentMemory"):
                idx = i + 1
        root.insert(idx, mb)
    for child in list(mb):
        mb.remove(child)
    _sub(mb, "source", {"type": "memfd"})
    _sub(mb, "access", {"mode": "shared"})


def _ensure_graphics(devices, rendernode):
    # Drop existing spice/egl-headless, re-add exactly one of each,
    # at the position of the first graphics element (or before video).
    insert_at = None
    for i, child in enumerate(list(devices)):
        if child.tag == "graphics" and child.get("type") in ("spice", "egl-headless"):
            if insert_at is None:
                insert_at = i
            devices.remove(child)
    if insert_at is None:
        insert_at = next((i for i, c in enumerate(devices) if c.tag == "video"),
                         len(devices))
    egl = ET.Element("graphics", {"type": "egl-headless"})
    _sub(egl, "gl", {"rendernode": rendernode})
    spice = ET.Element("graphics", {"type": "spice", "autoport": "yes"})
    _sub(spice, "listen", {"type": "address", "address": "127.0.0.1"})
    _sub(spice, "image", {"compression": "off"})
    _sub(spice, "gl", {"enable": "no"})
    devices.insert(insert_at, spice)
    devices.insert(insert_at, egl)


def _ensure_video(devices):
    videos = devices.findall("video")
    if len(videos) == 0:
        raise VenusError("no <video> device; add a virtio video device first")
    if len(videos) > 1:
        raise VenusError("multiple <video> devices (%d); refusing to guess" % len(videos))
    video = videos[0]
    model = video.find("model")
    if model is None:
        model = ET.Element("model")
        video.insert(0, model)
    model.attrib.clear()
    model.attrib.update({"type": "virtio", "heads": "1", "primary": "yes",
                         "blob": "on", "device": "virtio-vga-gl"})
    accel = model.find("acceleration")
    if accel is None:
        accel = _sub(model, "acceleration")
    accel.set("accel3d", "yes")


def _ensure_qemu_globals(root, hostmem):
    # Remove qemu:override (duplicate-property risk) and any existing
    # -global virtio-vga-gl.* args; preserve unrelated commandline args.
    for override in root.findall(Q + "override"):
        root.remove(override)
    cmdline = root.find(Q + "commandline")
    if cmdline is None:
        cmdline = ET.Element(Q + "commandline")
        root.append(cmdline)
    args = [a.get("value", "") for a in cmdline.findall(Q + "arg")]
    kept, skip_next = [], False
    for i, value in enumerate(args):
        if skip_next:
            skip_next = False
            continue
        if value == "-global" and i + 1 < len(args) and \
                args[i + 1].startswith("virtio-vga-gl."):
            skip_next = True
            continue
        kept.append(value)
    for child in list(cmdline):
        cmdline.remove(child)
    for value in kept:
        _sub(cmdline, Q + "arg", {"value": value})
    for prop in ("blob=true", "hostmem=%d" % hostmem,
                 "max_hostmem=%d" % hostmem, "venus=true"):
        _sub(cmdline, Q + "arg", {"value": "-global"})
        _sub(cmdline, Q + "arg", {"value": "virtio-vga-gl." + prop})


def _secure_boot_off(root):
    os_el = root.find("os")
    if os_el is None:
        raise VenusError("no <os> element; cannot flip Secure Boot")
    firmware = os_el.find("firmware")
    if firmware is None:
        firmware = ET.Element("firmware")
        os_el.insert(0, firmware)
    for name in ("enrolled-keys", "secure-boot"):
        feature = None
        for f in firmware.findall("feature"):
            if f.get("name") == name:
                feature = f
        if feature is None:
            feature = _sub(firmware, "feature", {"name": name})
        feature.set("enabled", "no")
    # Removing loader/nvram forces plain-OVMF firmware autoselection;
    # keeping the secboot loader lines makes define fail.
    for tag in ("loader", "nvram", "varstore"):
        for el in os_el.findall(tag):
            os_el.remove(el)


def _seclabel_none(root):
    for el in root.findall("seclabel"):
        root.remove(el)
    label = ET.Element("seclabel", {"type": "none"})
    idx = next((i for i, c in enumerate(root) if c.tag == "devices"), len(root))
    root.insert(idx, label)


def transform(xml_text, hostmem=DEFAULT_HOSTMEM, rendernode=DEFAULT_RENDERNODE,
              seclabel_none=False, drop_tpm=False, secure_boot_off=False):
    try:
        root = ET.fromstring(xml_text)
    except ET.ParseError as exc:
        raise VenusError("XML parse error: %s" % exc)
    if root.tag != "domain":
        raise VenusError("root element is <%s>, want <domain>" % root.tag)
    devices = root.find("devices")
    if devices is None:
        raise VenusError("no <devices> element")
    _ensure_memory_backing(root)
    _ensure_video(devices)
    _ensure_graphics(devices, rendernode)
    _ensure_qemu_globals(root, hostmem)
    if secure_boot_off:
        _secure_boot_off(root)
    if seclabel_none:
        _seclabel_none(root)
    if drop_tpm:
        for tpm in devices.findall("tpm"):
            devices.remove(tpm)
    ET.indent(root, space="  ")
    return ET.tostring(root, encoding="unicode", xml_declaration=False) + "\n"


def check_host(render_server="/usr/libexec/virgl_render_server",
               qemu_conf="/etc/libvirt/qemu.conf",
               getenforce=None):
    """Read-only host checks. Returns list of (name, ok, detail)."""
    results = []
    ok = os.path.isfile(render_server) and os.access(render_server, os.X_OK)
    results.append(("virgl_render_server", ok,
                    render_server if ok else "missing/not executable: " + render_server))
    conf = ""
    try:
        with open(qemu_conf) as fh:
            conf = fh.read()
    except OSError as exc:
        results.append(("qemu.conf readable", False, str(exc)))
    if conf:
        sandbox = None
        for line in conf.splitlines():
            m = re.match(r"\s*seccomp_sandbox\s*=\s*(\d+)", line)
            if m:
                sandbox = m.group(1)
        results.append(("seccomp_sandbox=0", sandbox == "0",
                        "sandbox spawn=deny kills virgl_render_server"
                        if sandbox != "0" else "render server may spawn"))
        acl = ""
        m = re.search(r"cgroup_device_acl\s*=\s*\[(.*?)\]", conf, re.S)
        if m:
            acl = m.group(1)
        for dev in ("/dev/nvidiactl", "/dev/nvidia0", "/dev/dri/renderD128"):
            results.append(("cgroup_device_acl " + dev, dev in acl,
                            "present" if dev in acl else "missing from ACL"))
    if getenforce is None:
        try:
            getenforce = subprocess.run(["getenforce"], capture_output=True,
                                        text=True, timeout=5).stdout.strip()
        except (OSError, subprocess.SubprocessError):
            getenforce = ""
    enforcing = getenforce.lower() == "enforcing"
    results.append(("SELinux not strangling renderer", not enforcing,
                    "Enforcing: vkr-ring AVC denied execute nvidia-modprobe "
                    "(svirt_t) seen 2026-12-22; use --seclabel-none or an "
                    "audit2allow module" if enforcing
                    else "getenforce=%s" % (getenforce or "unknown")))
    return results


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("xml", nargs="?", help="domain XML file (dumpxml output)")
    p.add_argument("--domain", help="domain name; runs virsh dumpxml")
    p.add_argument("--hostmem", default="2G", help="bytes or e.g. 2G (default 2G)")
    p.add_argument("--rendernode", default=DEFAULT_RENDERNODE)
    p.add_argument("--seclabel-none", action="store_true",
                   help="unconfine QEMU (SELinux AVC workaround; pair --drop-tpm)")
    p.add_argument("--drop-tpm", action="store_true",
                   help="remove TPM device (seclabel change breaks swtpm)")
    p.add_argument("--secure-boot-off", action="store_true",
                   help="enrolled-keys/secure-boot no, drop loader/nvram")
    p.add_argument("--out", help="output XML path")
    p.add_argument("--check-host", action="store_true", help="read-only host checks")
    p.add_argument("--define", action="store_true", help="virsh define the output")
    p.add_argument("--start", action="store_true", help="virsh start the domain")
    p.add_argument("--reset-nvram", action="store_true",
                   help="pass --reset-nvram to virsh start")
    args = p.parse_args(argv)

    if args.check_host:
        failed = 0
        for name, ok, detail in check_host():
            print("%s %s: %s" % ("PASS" if ok else "FAIL", name, detail))
            failed += 0 if ok else 1
        if not args.xml and not args.domain:
            return 1 if failed else 0
    if bool(args.xml) == bool(args.domain):
        p.error("give exactly one of: XML file path, --domain NAME")
    try:
        hostmem = parse_hostmem(args.hostmem)
        if args.domain:
            proc = subprocess.run(
                ["virsh", "-c", "qemu:///system", "dumpxml", args.domain],
                capture_output=True, text=True)
            if proc.returncode != 0:
                raise VenusError("virsh dumpxml failed: " + proc.stderr.strip())
            xml_text = proc.stdout
            out = args.out or (args.domain + "-venus.xml")
            with open(out + ".bak-venus", "w") as fh:
                fh.write(xml_text)
        else:
            with open(args.xml) as fh:
                xml_text = fh.read()
            out = args.out or (args.xml + ".venus.xml")
            shutil.copyfile(args.xml, args.xml + ".bak-venus")
        result = transform(xml_text, hostmem=hostmem, rendernode=args.rendernode,
                           seclabel_none=args.seclabel_none,
                           drop_tpm=args.drop_tpm,
                           secure_boot_off=args.secure_boot_off)
    except (VenusError, OSError) as exc:
        print("venus-setup: %s" % exc, file=sys.stderr)
        return 1
    with open(out, "w") as fh:
        fh.write(result)
    print("wrote %s (backup kept)" % out)
    name = args.domain
    if args.define:
        proc = subprocess.run(["virsh", "-c", "qemu:///system", "define", out])
        if proc.returncode != 0:
            return proc.returncode
    if args.start:
        if not name:
            name = ET.fromstring(result).findtext("name")
        cmd = ["virsh", "-c", "qemu:///system", "start", name]
        if args.reset_nvram:
            cmd.append("--reset-nvram")
        return subprocess.run(cmd).returncode
    return 0


if __name__ == "__main__":
    sys.exit(main())
