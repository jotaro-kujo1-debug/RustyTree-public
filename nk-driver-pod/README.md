# NK driver pod

NeptuneOS pattern (cl91, GPL-3.0, pattern only, no code copied) re-housed
on Linux with NK (jgarzik/nk, MIT, vendored nk-object) as tenant:

- **NK Executive process** — object namespace (`\Device\RustyEcho0`,
  `\Driver\RustyEcho` in nk-object tree), I/O-manager role: packages
  client requests as IRP descriptors {id, major, ioctl, payload},
  queues to driver, completes pending IRPs with
  `STATUS_DEVICE_NOT_READY` if the driver dies, respawns it.
- **Driver process** — isolated address space + network namespace
  (Podman absent in container; boundary labelled, never faked).
  DriverEntry + dispatch for CREATE/READ/WRITE/DEVICE_CONTROL with
  real IRP major codes.
- **Client outside** — sends requests, survives driver death.

Weave (Mikal 2026-12-21): cl91 Neptune = Executive/driver room;
ostrich/neptune-win11 = pod packaging + virtio-gpu/Venus/Zink GPU shape
(pattern only, no licence, KVM not imported; GPU/Venus
mapped-not-built in this slice); NK holds both in the Linux kernel
pod; LiberNT win32k heart; DLLs/apps outside.

Sync: /dev/ntsync is the intended fast lane. Absent in this container;
labelled fallback is socket-readiness wakeups. Descriptors, not
pointers, cross the seam.

Anti-cheat kernel drivers are deliberately blocked by name policy.

Proof: `bash scripts/nk-driver-pod-proof.sh`

## Remaining gap to a real music .sys

1. PE loader for the .sys image (sections, relocations, DriverEntry
   calling convention) in the driver process.
2. Import resolution: ntoskrnl/hal exports the driver calls
   (IoCreateDevice, IoCompleteRequest, Ke* sync, Ex* pool, Mm* MDLs),
   answered by NK Executive over the seam or a driver-side shim DLL.
3. IRP dispatch table from DriverObject.MajorFunction, device stack,
   PnP/power IRPs, registry service key (Services\<name>) creation.
4. Interrupt/DPC: hardware interrupt delivery into the driver process
   (VFIO/UIO or host audio bridge for music devices), DPC queueing,
   IRQL emulation.
5. DMA/MDL buffer mapping without pointer sharing (descriptor +
   shared-memory windows, Neptune large-buffer mapping pattern).
6. Podman packaging with /dev/ntsync device passthrough on Mikal's PC
   (Kiri evaluated: no --device in feature list, USB beta only;
   Podman wins the deciding check today).
