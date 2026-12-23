#!/usr/bin/env python3
import os
import tempfile
import unittest
import xml.etree.ElementTree as ET

import venus_setup as vs

Q = vs.Q

# Shaped like Mikal's win11 dumpxml 2026-12-22: single quotes, TPM,
# secboot loader/nvram, SPICE gl yes, no qemu namespace.
FIXTURE = """<domain type='kvm'>
  <name>win11</name>
  <uuid>5a4d2815-e29b-4e33-beb9-aade7a54f14d</uuid>
  <memory unit='KiB'>8388608</memory>
  <currentMemory unit='KiB'>8388608</currentMemory>
  <vcpu placement='static'>4</vcpu>
  <os firmware='efi'>
    <type arch='x86_64' machine='pc-q35-11.1'>hvm</type>
    <firmware>
      <feature enabled='yes' name='enrolled-keys'/>
      <feature enabled='yes' name='secure-boot'/>
    </firmware>
    <loader readonly='yes' secure='yes' type='pflash' format='qcow2'>/usr/share/edk2/ovmf/OVMF_CODE_4M.secboot.qcow2</loader>
    <nvram template='/usr/share/edk2/ovmf/OVMF_VARS_4M.secboot.qcow2' templateFormat='qcow2' format='qcow2'>/var/lib/libvirt/qemu/nvram/win11_VARS.qcow2</nvram>
    <boot dev='hd'/>
  </os>
  <devices>
    <emulator>/usr/bin/qemu-system-x86_64</emulator>
    <disk type='file' device='disk'>
      <driver name='qemu' type='vmdk'/>
      <source file='/home/mikal/vmware/Mikals/Mikals.vmdk'/>
      <target dev='sda' bus='sata'/>
    </disk>
    <interface type='network'>
      <mac address='52:54:00:c6:22:6e'/>
      <source network='default'/>
      <model type='e1000e'/>
    </interface>
    <tpm model='tpm-crb'>
      <backend type='emulator' version='2.0'/>
    </tpm>
    <graphics type='spice' autoport='yes'>
      <listen type='address'/>
      <gl enable='yes' rendernode='/dev/dri/by-path/pci-0000:01:00.0-render'/>
    </graphics>
    <sound model='ich9'/>
    <video>
      <model type='virtio' heads='1' primary='yes' device='virtio-vga-gl'>
        <acceleration accel3d='yes'/>
      </model>
    </video>
  </devices>
</domain>
"""


def parse(text):
    return ET.fromstring(text)


class TransformTests(unittest.TestCase):
    def test_full_transform(self):
        out = vs.transform(FIXTURE, hostmem=2 * 1024 ** 3,
                           seclabel_none=True, drop_tpm=True,
                           secure_boot_off=True)
        self.assertIn("xmlns:qemu=", out)
        root = parse(out)
        mb = root.find("memoryBacking")
        self.assertEqual(mb.find("source").get("type"), "memfd")
        self.assertEqual(mb.find("access").get("mode"), "shared")
        model = root.find("devices/video/model")
        self.assertEqual(model.get("blob"), "on")
        self.assertEqual(model.get("device"), "virtio-vga-gl")
        self.assertEqual(model.find("acceleration").get("accel3d"), "yes")
        graphics = root.findall("devices/graphics")
        self.assertEqual([g.get("type") for g in graphics],
                         ["egl-headless", "spice"])
        self.assertEqual(graphics[0].find("gl").get("rendernode"),
                         vs.DEFAULT_RENDERNODE)
        self.assertEqual(graphics[1].find("gl").get("enable"), "no")
        self.assertEqual(graphics[1].find("listen").get("address"), "127.0.0.1")
        args = [a.get("value") for a in root.findall(Q + "commandline/" + Q + "arg")]
        self.assertEqual(args, ["-global", "virtio-vga-gl.blob=true",
                                "-global", "virtio-vga-gl.hostmem=2147483648",
                                "-global", "virtio-vga-gl.max_hostmem=2147483648",
                                "-global", "virtio-vga-gl.venus=true"])
        self.assertIsNone(root.find(Q + "override"))
        features = {f.get("name"): f.get("enabled")
                    for f in root.findall("os/firmware/feature")}
        self.assertEqual(features, {"enrolled-keys": "no", "secure-boot": "no"})
        self.assertIsNone(root.find("os/loader"))
        self.assertIsNone(root.find("os/nvram"))
        self.assertEqual(root.find("seclabel").get("type"), "none")
        self.assertIsNone(root.find("devices/tpm"))
        # disk untouched
        self.assertEqual(root.find("devices/disk/source").get("file"),
                         "/home/mikal/vmware/Mikals/Mikals.vmdk")

    def test_idempotent(self):
        kw = dict(seclabel_none=True, drop_tpm=True, secure_boot_off=True)
        once = vs.transform(FIXTURE, **kw)
        self.assertEqual(once, vs.transform(once, **kw))

    def test_drop_tpm_leaves_graphics_intact(self):
        root = parse(vs.transform(FIXTURE, drop_tpm=True))
        self.assertIsNone(root.find("devices/tpm"))
        self.assertEqual(len(root.findall("devices/graphics")), 2)
        self.assertIsNotNone(root.find("devices/sound"))

    def test_defaults_keep_tpm_and_secure_boot(self):
        root = parse(vs.transform(FIXTURE))
        self.assertIsNotNone(root.find("devices/tpm"))
        self.assertIsNotNone(root.find("os/loader"))
        self.assertIsNone(root.find("seclabel"))

    def test_existing_override_removed(self):
        xml = FIXTURE.replace(
            "</domain>",
            "<qemu:override xmlns:qemu='%s'>"
            "<qemu:device alias='video0'/></qemu:override></domain>" % vs.QEMU_NS)
        root = parse(vs.transform(xml))
        self.assertIsNone(root.find(Q + "override"))
        self.assertEqual(len(root.findall(Q + "commandline")), 1)

    def test_fail_closed(self):
        with self.assertRaises(vs.VenusError):
            vs.transform("<domain><devices></domain>")
        with self.assertRaises(vs.VenusError):
            vs.transform("<domain><devices/></domain>")
        two = FIXTURE.replace("</devices>",
                              "<video><model type='qxl'/></video></devices>")
        with self.assertRaises(vs.VenusError):
            vs.transform(two)

    def test_hostmem_parse(self):
        self.assertEqual(vs.parse_hostmem("2G"), 2147483648)
        self.assertEqual(vs.parse_hostmem("2147483648"), 2147483648)
        self.assertEqual(vs.parse_hostmem("512M"), 512 * 1024 ** 2)
        with self.assertRaises(vs.VenusError):
            vs.parse_hostmem("lots")


class CheckHostTests(unittest.TestCase):
    def test_check_host_temp_files(self):
        with tempfile.TemporaryDirectory() as td:
            server = os.path.join(td, "virgl_render_server")
            with open(server, "w") as fh:
                fh.write("#!/bin/sh\n")
            os.chmod(server, 0o755)
            conf = os.path.join(td, "qemu.conf")
            with open(conf, "w") as fh:
                fh.write("#seccomp_sandbox = 1\nseccomp_sandbox = 0\n"
                         "cgroup_device_acl = [\n"
                         "    \"/dev/null\", \"/dev/nvidiactl\", \"/dev/nvidia0\",\n"
                         "    \"/dev/nvidia-modeset\", \"/dev/dri/renderD128\"\n]\n")
            results = dict((n, ok) for n, ok, _ in vs.check_host(
                render_server=server, qemu_conf=conf, getenforce="Permissive"))
            self.assertTrue(all(results.values()), results)
            results = dict((n, ok) for n, ok, _ in vs.check_host(
                render_server=server, qemu_conf=conf, getenforce="Enforcing"))
            self.assertFalse(results["SELinux not strangling renderer"])

    def test_check_host_missing(self):
        results = vs.check_host(render_server="/nonexistent/virgl_render_server",
                                qemu_conf="/nonexistent/qemu.conf",
                                getenforce="Enforcing")
        self.assertFalse(any(ok for _, ok, _ in results))


if __name__ == "__main__":
    unittest.main()
