# cl91/NeptuneOS

- URL: https://github.com/cl91/NeptuneOS
- License: GPL-3.0 (repo LICENSE, verified 2026-12-21); bundled drivers keep own licenses (Microsoft open-source storage drivers, ReactOS parts)
- Status: donor_candidate_driver_tenant_pattern (registered 2026-12-21, Mikal order); upstream v0.4, 1,099 commits, alive
- Mapping: NT Executive reimplemented as a userspace process on seL4; Windows and Linux kernel drivers run as isolated unprivileged userspace processes over IPC; driver crash stays local. RustyTree takes the pattern, not the host: Executive-as-process + driver-as-process re-housed in the Linux kernel pod, DLLs/apps outside, ntsync fast lane. No seL4 host swap (restart pivot, loses Wayland/Mesa/ntsync).
- Evidence upstream: keyboard stack kbdclass.sys + i8042prt.sys, storage stack classpnp/disk/storport/storahci/stornvme/partmgr/mountmgr/fatfs, ACPI/PCI from ReactOS, Linux DRM (i915/radeon/amdgpu modesetting) and e1000e/r8169 as userspace processes, smss + ntcmd; amd64 floor is Ivy Bridge (Mikal's 3770K)
- Blocker: no Win32 subsystem/shell/win32k upstream — LiberNT supplies that heart, Neptune supplies the driver room; drivers calling each other directly with pointers instead of IRPs cannot cross process boundary; GPL-3.0 code pattern-only until licence grading for any copied piece
- Pieces: NT Executive userspace process shape, WDM driver-as-process isolation, IRP-over-IPC seam, storage driver stack composition, capability/IPC session boundary
- Jobs: driver tenant pattern for kernel pod; narrow .sys execution path (music drivers first, anti-cheat drivers stay blocked); Executive RPC seam reference beside Drawbridge PAL
- Weave (2026-12-21, Mikal: "put neptune and neptune together. use NK too."): cl91 Neptune = Executive/driver-room pattern; ostrich/neptune-win11 = pod packaging + GPU Venus/Zink shape (pattern only, no licence, KVM not imported); NK = tenant occupant holding both in the Linux kernel pod; LiberNT win32k heart; DLLs/apps outside; ntsync fast lane. First slice: nk-driver-pod/ + scripts/nk-driver-pod-proof.sh.
