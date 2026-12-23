# venus-setup — drop-in Venus for libvirt domains

One command turns a libvirt Windows domain into the proven Venus shape:
memfd shared memory, `virtio-vga-gl` blob on, SPICE GL off +
egl-headless on the render node, and `qemu:commandline -global`
blob/hostmem/venus (fastchain/vgpu3d template shape — libvirt does
not translate `blob='on'` into the QEMU device JSON, `-global` does).
XML is parsed properly, never sed. Idempotent. Input backed up to
`.bak-venus`. Host checks are read-only; host config is never edited.

## Mikal's one command (Fedora terminal)

```bash
cd ~/RustyTree && git pull && python3 tools/venus-setup/venus_setup.py --domain win11 --secure-boot-off --seclabel-none --drop-tpm --check-host --define --start --reset-nvram
```

`--seclabel-none` works around the SELinux AVC (`vkr-ring` denied
execute `nvidia-modprobe`, svirt_t, 2026-12-22); `--drop-tpm` pairs
with it because the label change breaks swtpm (`CMD_INIT 0x101`).
Windows is already installed, TPM is not needed to boot.

## Options

- `XML` positional or `--domain NAME` (virsh dumpxml, system conn)
- `--hostmem 2G` (bytes or K/M/G), `--rendernode PATH`
- `--secure-boot-off` enrolled-keys/secure-boot no, loader/nvram removed
  (plain OVMF autoselect; test-signed guest driver needs it)
- `--seclabel-none`, `--drop-tpm`
- `--out FILE` (default `<domain>-venus.xml` / `<xml>.venus.xml`)
- `--check-host` read-only: virgl_render_server, `seccomp_sandbox=0`
  (sandbox spawn=deny kills the render server), cgroup_device_acl
  NVIDIA/render lines, getenforce. PASS/FAIL each.
- `--define`, `--start`, `--reset-nvram`

Fail closed: XML parse error, no video device, multiple video devices.

## Proof status

Container/membrane only: unit tests on a fixture shaped like the real
win11 dumpxml. PC proof pending Mikal's run above — success is the
guest desktop painting with Venera/vgpu3d bound, not exit 0.

```bash
cd tools/venus-setup && python3 -m unittest test_venus_setup -v
```
