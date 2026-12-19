# dockur/windows

- URL: https://github.com/dockur/windows
- License: MIT
- Status: pattern_only
- Mapping: Tiny10 heart packaging; heart itself is user-provided Windows, never redistributed
- Blocker: needs /dev/kvm; container has none; Docker layer is packaging, not runtime
- Pieces: QEMU/KVM Windows in a container, unattended ISO install, CPU/RAM/storage/balloon config, NAT/macvlan networking, web viewer/RDP
- Jobs: heart packaging and provisioning shape
