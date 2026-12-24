# Stub WSL2 kernel profile — thin forwarding seat

Membrane/wiring only, container-tested, established=false.
No PC/VM/guest/.wslconfig touch, no bzImage built or booted.

Relevance plain (Mikal 2026-12-24): point .wslconfig kernel= at
what looks like a normal WSL2 kernel to Windows, but stripped to
stubs whose only job is forwarding to the real Fedora host
kernel. Guest Linux kernel becomes thin writer/bridge seat
instead of a second full system. One root, Linux boss underneath,
no Tailscale leg host-to-guest.

Shape: Microsoft/config-wsl base (never standalone — missing
HYPERV/VSOCK hangs WSL) + ../rustytree-wsl.config +
stub-kernel.config merged in that order. Keep list is exactly
what WSL2 needs to boot and talk: Hyper-V/VMBus core, heartbeat/
balloon, storvsc/netvsc, hv_sock/vsock, virtio-fs + 9p/DrvFs,
dxgkrnl GPU paravirt, binfmt interop, ext4 rootfs, minimal
/proc/sys/dev/tmpfs + systemd cgroups/namespaces. NTSYNC
keep-if-present (absent on older WSL branches, build warns).
Cut list removes the second-full-system weight: sound, DRM
display, USB, Bluetooth/WLAN, media, input, ATA/NVMe/SCSI,
extra filesystems, NFS/CIFS, TUN/WireGuard (tunnel leg deleted
by design), bridge/VLAN, KVM/virtualization (stub forwards, it
does not host; nested virt reopens that line). Every keep/cut
justified in one line in the fragment.

Files:
- stub-kernel.config — keep/cut fragment, built-in =y only.
- build-stub-kernel.sh — merge base+both fragments, verify
  required-y and cut-absent, stage bzImage-stub only.
  --dry-run prints plan, builds nothing.
- stub-init-bridge.py — tiny init bridge, distro boot command:
  AF_VSOCK CID 2:40001 to guest forwarder, local AF_UNIX socket
  for distro-side callers, forwards bounded nested-bridge
  records kinds 1-9 (incl. .NET sandwich registry/UE-V/callback
  4-9). Torn/checksum/oversize/session-drift refuse whole,
  nothing forwarded, no reply. Clean exit if no forwarder so
  boot never wedges.
- stub-boot.conf.snippet — /etc/wsl.conf [boot] command shape.
  Not applied by this lane.
- test_stub_profile.py — config completeness (keep present,
  cut absent, every line justified) + init bridge loopback.

Limits: config unproven against real olddefconfig (symbols may
be force-selected by dependencies — KVM/VIRTUALIZATION cuts are
the risky ones, INPUT may be pulled by systemd/udev config);
no kernel compiled, no boot, vsock peer is socketpair stub,
guest forwarder still the Python model in ../../. Next seam:
build in container/Actions and read resulting .config for cut
violations, then guest+WSL test only per 2026-12-24 rule with
exact yes; Fedora host tests still no.
