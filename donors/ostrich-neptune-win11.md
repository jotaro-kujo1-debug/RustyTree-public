# ostrich/neptune-win11

- URL: https://github.com/ostrich/neptune-win11
- License: NONE in repo (verified 2026-12-13) @ca0de6d9 - pattern only
- Status: pattern_only
- Mapping: pattern only; avgpu membrane canonical, Tiny10 Win10 heart, no KVM container
- Blocker: no license, KVM required, Win11-only, NVIDIA-verified only upstream
- Pieces: rootless Podman KVM QEMU Win11 GPU without PCI passthrough, virtio-gpu virglrenderer Neptune protocol2 guest Mesa Venus/Zink DXVK/VKD3D directx-native, unattended Win11 install user ISO Wayland viewer
- Jobs: secondary heart GPU pattern, container packaging shape
- Weave (2026-12-21, Mikal: "put neptune and neptune together. use NK too."): ostrich Neptune = pod packaging + virtio-gpu/Venus/Zink GPU shape, pattern only (no licence, no code copied, KVM packaging not imported into main shape); cl91/NeptuneOS = Executive/driver-room pattern; NK = tenant occupant in the Linux kernel pod. GPU/Venus mapped-not-built in nk-driver-pod slice.
