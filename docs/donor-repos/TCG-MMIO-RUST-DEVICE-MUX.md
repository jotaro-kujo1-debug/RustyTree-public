# TCG MemoryRegionOps write MMIO Rust device plugin mux (2026-12-14)

Relevance: NK Tiny10 under QEMU TCG (container: q35, Nehalem,
thread=multi MTTCG, 4 vCPU/2560MiB, virtio-blk ESP, IDE overlay,
std VGA/BasicDisplay, COM1 serial trace, COM2 isa-serial NKVC
socket, QMP screendump; boot_nk.py, -L qemu-extract ROMs).
Mux channels = paravirt dispatch card (control/display/audio/
input/clipboard/strings). Pattern only, no code copied.
ALPC untouched, Calculator ignored, heart backing never written.

## Mechanism, exact
Guest store to MMIO GPA -> TCG translated code slow path
helper_st*_mmu -> iotlb miss -> AddressSpaceDispatch ->
MemoryRegionOps.write(opaque, offset, value, size) inline in
vCPU thread context; read symmetric. memory_region_init_io(mr,
owner, ops, opaque, name, size) creates callback region;
ops = {read, write, read_with_attrs/write_with_attrs ->
MemTxResult, endianness, valid{min,max access size, unaligned},
impl{min,max}, accepts(opaque,addr,size,is_write)}.
PCI device: BAR = MemoryRegion, config space separate;
SysBus: sysbus_init_mmio + sysbus_init_irq. Chardev backend for
host socket/file/pty; VMState for migration/snapshot; QOM
TypeInfo lifecycle instance_init/realize/reset.

## Three "plugin" shapes — only two can make a device
1. qemu-plugin (TCG instrumentation): CANNOT create device,
   MMIO region, IRQ, or guest-visible state. Observes
   translation/execution/memory accesses only. Useful: trace
   NK MMIO/PIO writes, count PdcPort-class exits, profile
   retry loops (epmapper/level94 spin evidence) without guest
   changes. Never the mux itself.
2. In-tree Rust device (QEMU rust/ crates): MemoryRegionOps<T>
   + MemoryRegionOpsBuilder read/write FnCall(&T,hwaddr,u32)->u64
   / (&T,hwaddr,u64,u32), Sync bound on T, little/big/native
   endian builder, qom/qdev/chardev/irq bindings; devices
   landing pl011, hpet (2025 patches). Requires building QEMU
   from source (GPL, invoked separately, our device code in
   QEMU tree = derivative obligations to decide before writing).
   Container QEMU is extracted 8.2.2 binary, no source build
   yet; version predates usable Rust device bindings.
3. vhost-user Rust backend (RECOMMENDED first): external Rust
   process, QEMU virtio front-end device, shared guest memory
   via fd passing, virtqueues = channel rings, eventfd kick/
   call notify. No QEMU fork, crash-isolated (channel rescind,
   shell stays up), same mux code later reusable in-tree or
   membrane-side. ivshmem-doorbell is the degenerate form:
   shared RAM BAR + doorbell MMIO write + MSI-X, host peer via
   ivshmem server socket; simplest MMIO-write mux proof with
   stock QEMU devices only.

## Mux device register map (BAR0, LE, valid 4/8 only)
- 0x00 ID/version RO, 0x08 epoch RO (host-bumped on rescind)
- 0x10 channel_offer_mask RO, 0x18 channel_enable RW (guest
  ack per offered channel; enable unknown bit = ignored+log)
- 0x20..0x20+8*N doorbell[channel] WO: write value =
  seq<<8 | op; offset selects channel (dispatch decode is
  offset, not guest-supplied channel field — cannot spoof
  another channel by payload). Read = last ack seq.
- 0x100 irq_status RO / irq_ack WO (write-1-clear, per-channel
  bits), MSI-X vector per channel class: control/input own
  vector, display/audio/clipboard shared.
- BAR1 (or ivshmem region): per-channel rings in shared RAM,
  header page + in/out rings, GPA descriptors validated as
  offset+len inside BAR1 only (paravirt card GPA rule),
  aggregate cap, indices modulo ring size, hostile guest.
- write_with_attrs returns MEMTX_DECODE_ERROR for bad offset/
  size/unaligned (guest sees bus error, not fake success);
  accepts() false outside register map. Reads of WO doorbell
  return ack state, never uninitialized host memory.

## TCG/MTTCG rules for the write callback
- Callback runs inline on vCPU thread, may hold BQL: NEVER
  block, sleep, do socket/file IO, or take contended locks in
  write(). Enqueue {channel,op,seq} to lock-free/bounded queue,
  kick host worker (eventfd), return. Full queue = drop policy
  per channel (display latest-wins; control/input never drop,
  apply backpressure via irq_status busy bit guest polls).
- MTTCG thread=multi: multiple vCPUs write concurrently.
  Rust state Sync: atomics for doorbell/ack/irq bits, Mutex
  only around ring indices, no RefCell. Seq per channel
  monotonic, duplicate seq = dedup ack, stale epoch = ignore
  + anomaly receipt.
- Coalesced MMIO / iotlb: doorbell writes are exits by design;
  batch in guest driver (one write per ring batch, not per
  message) or TCG exit cost eats the 5x-slow guest budget
  (PDC watchdog lesson: guest clock wall/TSC, work crawls).
- Tracing sampled + anomaly receipts always (tracing bound
  card); per-channel write counts/latency = Norn observations,
  Norns never in callback path.

## Guest side (NK)
- NK driver/selftest writes doorbell via MMIO mapping
  (MmMapIoSpace-class), rings in BAR1, MSI/IRQ ack in ISR ->
  DPC -> channel handlers. No genuine Windows driver needed
  for mux proof; genuine apps see strings/exec channel answers
  through nanokrnl stub, not raw device. Device PnP id must
  not collide with genuine hardware ids; INF/driver signing
  is heart-image work, not membrane.
- Fallback if device absent: NKVC COM2 serial path already
  proven (received=3 seq[1,2,3]); mux is acceleration +
  channel isolation, never a boot dependency (MSBDD stub
  lesson: shell/logon never blocks on optional device).

## What NOT to do
- No qemu-plugin as device; no QEMU fork before vhost-user/
  ivshmem proof; no blocking IO in MemoryRegionOps.write.
- No guest-controlled channel/opcode beyond doorbell offset +
  validated ring payload; no raw GPA/HANDLE in payloads.
- No display pixels through doorbell registers; display ring
  carries paint-node tokens/damage (avgpu composite card),
  bulk via shared RAM descriptors only.
- GPL boundary: QEMU invoked separately; in-tree Rust device
  code decision (license/derivative) is Mikal's before any
  QEMU-tree commit. vhost-user backend is our own process.

## Next exact steps (container)
1. ivshmem-doorbell + shared RAM with stock QEMU extract:
   host Rust mux peer (unix socket), NK selftest MMIO write
   doorbell ch=control op=hello seq=1, host ack + IRQ,
   serial/NKVC evidence, exact counts. No QEMU build.
2. Channel isolation test: display doorbell flood vs input
   ack latency, bounded queues, drop counters.
3. vhost-user virtio mux backend reusing same ring/dispatch
   code; feature negotiation, rescind/epoch test.
4. Only then decide in-tree Rust device + QEMU source build
   (benchmark TCG exit cost ivshmem vs vhost-user vs serial).
