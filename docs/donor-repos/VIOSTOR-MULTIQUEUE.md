# VioStor multi-queue pattern (2026-12-14)

Pattern only, no code copied. Source: virtio-win
kvm-guest-drivers-windows (BSD-3-Clause), VioStor = Windows
StorPort miniport for virtio-blk. Fix PR #1608 (RHEL-212375,
queue-depth throttling), shipped virtio-win 1.9.62 /
driver 100.104.104.30300+, Red Hat writeup 2026-12-14:
https://developers.redhat.com/articles/2026/12/14/windows-virtio-blk-performance-improvements-in-openshift-virtualization
https://github.com/virtio-win/kvm-guest-drivers-windows/pull/1608

## The bug shape (three stacked throttles)

Device already multi-queue (QEMU default: queues = vCPUs,
256 deep each; 4 vCPU = 1024 capacity), guest used ~20:

1. Capacity never advertised: StorPort not told device I/O
   capacity -> default ~20 in flight. Fix: MaxIOsPerLun,
   InitialLunQueueDepth, MaxNumberOfIO =
   queue_depth * num_queues.
2. Later override clobbers it: INQUIRY-time
   StorPortSetDeviceQueueDepth(queue_depth) reset aggregate
   back to single-queue 256. Fix: same aggregate value at
   every set site. One capacity number, one owner, every
   writer agrees.
3. Affinity miss -> queue 0: StorPortGetStartIoPerfParams
   CPU hint absent (MessageNumber == 0) landed everything
   on first virtqueue. Fix: round-robin fallback.
4. Full preferred queue -> pause/busy while siblings idle.
   Fix: overflow iteration across remaining queues before
   StorPortBusy. Busy only when aggregate is full.

Result (their numbers, KVM, remote/high-latency storage):
double-digit gains, up to ~90% throughput at highest
concurrency; single-queue/local NVMe little benefit.
Cache mode matters: writethrough/none/directsync hold the
slot until backend ACK; writeback frees on page cache.

MSI-X side (PR #1503/#1517/#1520 pattern): queue<->message
mapping explicit helpers, config vector shared with a queue
when vectors < queues+1 (ISR bits checked independently:
queue bit and config bit can combine), vector shortage
degrades queue count explicitly, never silently single-
queue while advertising many.

## Transferable rules (any RustyTree queue/door)

- Advertise aggregate capacity to the scheduler above you
  (StorPort / supervisor / membraned), not per-queue depth.
  Unadvertised capacity = default throttle (~20) no matter
  how wide the device is.
- Audit every later setter: one INQUIRY-time override
  silently re-throttled the whole device. Capacity has one
  owner; all writers write the same aggregate.
- Affinity hint when present (CPU/message), round-robin
  when absent. Never default-to-queue-0: that is a hidden
  single-queue device with extra idle rings.
- Overflow before busy: preferred full != device full.
  Iterate siblings, busy/refuse only at aggregate full.
  Same shape for strings doors: preferred NK/membrane lane
  full -> next lane, refuse only when all lanes full or
  gate says no (never-guess still refuses, not overflows).
- Completion vector shortage: share config vector, check
  ISR bits independently; degrade queue count in the open,
  mode-labelled, never advertise queues that cannot signal.
- Measure occupancy per queue, not just throughput: ~2%
  aggregate use with queue0 hot was the tell.

## RustyTree mapping / honest limits

- NK Tiny10 today: Windows overlay is ide-hd, only ESP is
  virtio-blk-pci readonly (boot_nk.py). VioStor MQ does NOT
  speed current NK boot; TCG + pid4 retry/registry pace is
  the blocker, not queue depth. No boot claim from this.
- Future: overlay on virtio-blk only if NK/guest storage
  stack negotiates VIRTIO_BLK_F_MQ + MSI-X per queue and
  advertises aggregate to StorPort; then A/B occupancy +
  boot wall vs IDE, fresh overlay, heart backing untouched.
- Membrane/strings queues (membraned knock, supervisor
  latch, Norn door cache): apply aggregate-advertise +
  round-robin-on-no-hint + overflow-before-busy when a
  second lane exists; today single membraned handler is
  the honest single queue, do not fake MQ numbers.
- Reject: copying driver code (pattern suffices, BSD
  notice would be required), WHQL/signed-driver claims,
  kernel-driver loading into Linux host (never), treating
  Red Hat KVM numbers as TCG/container expectations.
