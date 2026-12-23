# lx-doorbell — interrupt wakeup for the ivshmem LX ring (prototype)

Lane B prototype, 2026-12-21. **Membrane honest:** nothing here has run
in a guest, no QEMU boot, no MSI delivered. This dir is research +
shapes only. It does not edit `pod/rustytree-pod/` compose/entrypoint
or the existing driver in `lx-direct/guest-stub/driver/`. No commit
was made by this lane; parent integrates or discards.

## Problem

Today: `ivshmem-plain,memdev=lxring`, 1M backing file, ring v2
69,632 bytes at BAR2 offset 0. `ivshmem-plain` has no host peer, so
no interrupt either way. Guest driver writes BAR0 doorbell register
as a named stub and polls `reply_head` bounded; host seat picks up
`req_head` on a bounded futex timeout. Hot host-side ring round trip
measured 1,362 ns (2026-12-21) — polling only hurts the cold/idle
wakeup, where latency = poll interval and CPU = spin or timer wakes.

## Options compared

### 1. ivshmem-doorbell + ivshmem-server (target shape)

QEMU device `-device ivshmem-doorbell,chardev=CHR,vectors=N` with a
chardev Unix socket to a running ivshmem server. Interrupts are
MSI-X; BAR0 = 256B registers (IntrMask 0, IntrStatus 4, IVPosition 8,
Doorbell 12), BAR1 = MSI-X table/PBA (doorbell only), BAR2 = shared
memory. Vendor/device stays 1af4:1110 rev 1, so existing BAR2 ring
mapping code carries over. Doorbell write value:
`(peer_id << 16) | vector`. Peer IDs 0–65535 assigned by server,
first client gets ID 0. Server creates one eventfd per vector per
peer and passes fds via SCM_RIGHTS; QEMU turns eventfd writes into
guest MSI-X. Server max vectors 64; we need 2 (below).

Costs/blockers, named plain:

- **Server owns the shared memory.** Today the host seat owns the
  ring file and pod extends it to 1M. With doorbell, shm comes from
  the server (`ivshmem-server -S <sock> -m <shm> -l <size> -n <vectors>`),
  and the seat must become an ivshmem *client*: connect to the Unix
  socket, receive protocol version + own ID + shm fd + peer
  connect/disconnect notifications + eventfds (8-byte LE messages,
  SCM_RIGHTS). Seat then rings guest by writing the guest's eventfd,
  and wakes by polling its own receive eventfds. That client
  protocol is new seat code, not a flag flip.
- **Example server is contrib, "not to be used in production"** per
  QEMU spec, assumes all clients same vector count. Acceptable for
  our pod (2 peers, fixed vectors), but we own its failure modes:
  server death = doorbell death; ring polling fallback must stay.
- **Windows MSI needs PnP.** `IoConnectInterruptEx`
  CONNECT_MESSAGE_BASED needs the PhysicalDeviceObject and
  PnP-assigned message resources, registered in
  IRP_MN_START_DEVICE. Current RustyTreeLX is a legacy non-PnP
  service driver (DriverEntry + IoCreateDevice, PCI scan by hand,
  no AddDevice, no INF). It cannot connect an MSI ISR as-is.
  Doorbell therefore also means converting the guest driver to PnP
  (AddDevice, START_DEVICE resource parse for BAR0/1/2, INF with
  MSI enabled in registry Interrupt Management, MessageNumberLimit).
  Guest stub shape in `guest/lxdoorbell_stub.c` shows the ISR/DPC/
  event half and names the PDO requirement instead of faking it.
- Ordering: server first, then seat client, then QEMU. Peer IDs are
  assigned in connect order, so guest driver must read IVPosition
  for its own ID and learn host peer ID out-of-band (ring header
  field or fixed connect order: seat first = ID 0, guest = ID 1).
  Fixed order is fragile; ring-header peer-ID publish is the honest
  shape. Not implemented here.

### 2. virtio-vsock doorbell (rejected as doorbell, fine as transport)

`-device vhost-vsock-pci,guest-cid=3` (CID unique, >2; host CID 2).
Socket semantics guest<->host, no NIC needed. But: host needs
`vhost_vsock` module + `/dev/vhost-vsock` passed into the pod
container (new device passthrough, host kernel dependency), guest
needs virtio-win viosock driver, and vsock is a copying stream
transport — it replaces the ring rather than ringing it. As a
1-byte wakeup beside the ring it works but drags in the most new
moving parts for the least benefit. Host Unix-socket round trip
measured 11,662 ns same night; vsock latency here unmeasured, do
not quote a number.

### 3. virtio-serial doorbell (interim wakeup candidate)

`-device virtio-serial` + `-chardev socket,path=<unix>,server=on,wait=off`
+ `-device virtserialport,chardev=...,name=org.rustytree.lxdoorbell.0`.
Host side is a plain Unix socket in the seat dir — loopback/no
network, seat `poll()` wakes on 1 byte. Guest side needs virtio-win
vioser driver; a user-mode stub can open the named port easily, a
kernel driver consuming it is awkward (open by name from kernel,
stream framing, reconnect semantics). No MSI, no PnP conversion of
our driver if the wakeup consumer stays user-mode, but then the
kernel dispatch path still polls or waits on an event the stub sets
via IOCTL. Extra guest driver dependency either way.

### 4. Polling (current, keep as fallback)

Zero new devices/drivers. Cold wakeup latency = poll interval;
bounded futex timeout on host, bounded sleep-poll in guest. Correct
and fail-closed today. Any doorbell above must degrade to this when
server/peer/driver is absent — doorbell is an optimization, never a
correctness dependency. Ring head/tail in shared memory stays truth;
interrupt is only a hint (MSI has edge semantics, no ack, can be
spurious — ISR must re-check ring state).

## Recommendation

1. **Target: ivshmem-doorbell, vectors=2.** Vector 0 = dispatch
   request/reply ready, vector 1 = reverse-channel ready. Same
   1af4:1110 device, BAR2 ring unchanged, true MSI-X into guest,
   eventfd into seat. This is the only option that rings the actual
   ring both ways with no copying and no extra guest driver stack.
2. **Prerequisites in order:** (a) seat ivshmem-client protocol +
   eventfd wakeup, polling fallback retained; (b) guest driver PnP
   conversion + INF/MSI registry, ISR shape from
   `guest/lxdoorbell_stub.c`; (c) pod entrypoint switch
   plain->doorbell behind env gate, server sidecar from
   `compose.fragment.yaml`. Each step separately testable; (a) alone
   already removes host polling if guest could ring — it can't until
   (c), so land (a)+(c) together behind the gate, default off.
3. **Skip vsock** for this. **Virtio-serial only if** PnP conversion
   stalls and cold latency actually bites in PC proof; it is a
   detour with its own guest driver.
4. Keep polling fallback permanently. Fail closed, bounded waits.

Numbers that are real: ring 69,632 B in 1M BAR; BAR0 256 B; doorbell
reg offset 0x0c; peer IDs 0–65535; server max 64 vectors, we use 2;
MSI-X architectural max 2,048 messages/device; host ring hot round
trip 1,362 ns, Unix socket 11,662 ns (both 2026-12-21, host-side,
no VM crossing). Guest MSI latency: unmeasured, PC proof only.

## Files

- `compose.fragment.yaml` — prototype fragment only, NOT merged:
  ivshmem-server sidecar + env gate for the windows service.
  Entrypoint does not read these env vars yet; fragment alone
  changes nothing. Unix socket in seat dir, no ports, no 0.0.0.0.
- `guest/lxdoorbell_stub.c` — ISR/DPC/event + doorbell-write shape,
  mingw compile-checked by `test.sh`. Not a loadable driver package,
  no INF, never loaded.
- `test.sh` — YAML parse, loopback/no-0.0.0.0 grep, mingw compile.

## Sources

- QEMU ivshmem spec (doorbell device, BARs, registers, server,
  client protocol, contrib not-production note):
  https://qemu-67aa4a.gitlab.io/specs/ivshmem-spec.html
- QEMU ivshmem spec text mirror:
  https://git.zx2c4.com/qemu/tree/docs/specs/ivshmem-spec.txt?id=4a4a74bf439910e957db42405a3abefdf867516a
- ivshmem-server header (eventfd/SCM_RIGHTS, max 64 vectors):
  https://qemu-project.gitlab.io/qemu/src/S/432.html
- virtio-win vsock guide (vhost-vsock-pci guest-cid, viosock):
  https://virtio-win.github.io/Knowledge-Base/SSH-over-VSock.html
- virtio-serial device/chardev shape:
  https://fedoraproject.org/w/index.php?title=Features/VirtioSerial&oldid=271351
- QEMU guest agent virtio-serial channel on Windows:
  https://virtio-win.github.io/Knowledge-Base/Qemu-ga-win.html
- Microsoft KMESSAGE_SERVICE_ROUTINE (MSI ISR, MessageID, DIRQL):
  https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/nc-wdm-kmessage_service_routine
- Microsoft registering an ISR (IoConnectInterruptEx modes):
  https://learn.microsoft.com/th-th/windows-hardware/drivers/kernel/registering-an-isr
- Microsoft IO_CONNECT_INTERRUPT_PARAMETERS:
  https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/ns-wdm-_io_connect_interrupt_parameters

## Host ivshmem client prototype (integration lane, 2026-12-21)

`host/ivshmem_client.py` — seat-side client for the server protocol:
8-byte LE signed messages, SCM_RIGHTS fds, handshake version/own-ID/
-1+shm-fd, existing-peer eventfd groups, own receive group, later
connect/disconnect, `ring(peer, vector)` writing native u64 1,
`wait_wake()` doorbell-or-poll bounded wait (polling fallback
permanent, absent peer rings return False, never raise).

Peer publish: `publish_peer_ids()` writes host/guest peer IDs into
ring header offsets 40/44, flags 48, generation 52 (after lxring v2
fields ending at 36). Guest reads host ID from header instead of
fixed connect order. Integration must reserve offsets 40-55 in
lx-direct before anything reads them; this lane did not edit lx-direct.

Tests: `host/test_ivshmem_client.py`, fake server over socketpair +
real eventfds/memfd, PASS=20 FAIL=0 in container (handshake, 1M shm
fd, ring observed on peer eventfd, absent/bad ring False, bounded
timeout, publish/generation, disconnect/connect, bad version fail
closed, no-peer polling). Wired into `test.sh`.

Blockers unchanged: no real ivshmem-server/QEMU/guest run, seat not
wired to this client, guest driver PnP conversion still required for
MSI, contrib server not-production, server owns shm (seat ring-file
ownership changes), peer IDs only known after connect.
