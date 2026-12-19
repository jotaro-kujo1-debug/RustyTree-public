# Paravirt dispatch mux: display/audio/input/clipboard, GPA/MSR/PIO (2026-12-14)

Relevance: RustyTree binucleate cell — Linux owns devices/shell,
membrane native apps, NK thin mini-nucleus when needed, nanokrnl
Rust strings stub hides VM entry/exit, Norns learn/cache knowledge
not authority. This mux is the strings boundary's dispatch table.
Pattern only, no code copied. Container only; no KVM/vsock/ntsync
device in container, Ivy Bridge host has no VT-d (no passthrough).

## Donor shapes (researched 2026-12-14)
- Hyper-V enlightenments, 4 mechanisms in order of cost:
  (1) implicit traps (PIO/MMIO/MSR access traps, emulated,
  invisible to guest), (2) explicit hypercalls (registers or
  shared-memory params, hypercall code page via
  HV_X64_MSR_HYPERCALL, guest OS id via HV_X64_MSR_GUEST_OS_ID,
  fast hypercall8/16 register-only), (3) synthetic MSRs
  (register-shaped state, no call), (4) VMBus (software bus on
  top: control path offers/rescinds synthetic devices by GUID,
  per-device bidirectional channels, in/out ring buffers in
  guest-allocated shared memory described to host as GPADL =
  list of guest physical addresses, 4K header page with
  read/write indices + flags, aggregate GPADL limit enforced
  ~1280MB Win2019+, signaling via synthetic interrupt/event).
  VSP = host provider, VSC = guest client. Multi-channel only
  where parallelism pays (SCSI/NIC).
- SPICE: independent channels per job (main/control+agent,
  display per device, inputs, cursor separate, playback, record,
  usbredir, port/webdav), each own handshake/caps; a display
  transfer cannot delay keystrokes. QXL paravirt GPU: PCI device,
  VRAM + command ring + cursor ring in shared memory, guest
  driver emits draw commands, server reads without copy;
  maintenance-only, full-frame update pathology >~1280px.
  virtio-gpu preferred: virtqueue dirty rects, clean small
  updates. vdagent over virtio-serial: clipboard, resize,
  monitor layout, absolute pointer; absent agent = no clipboard,
  fixed resolution (honest degradation, not fake success).
- virtio generally: feature negotiation, virtqueues (descriptor
  rings in guest memory, GPA descriptors), MSI-X/eventfd notify,
  device-specific queues (gpu ctrl/cursor, snd tx/rx, input
  event/status, vsock, serial ports).

## Dispatch layers mapped to RustyTree (cheapest first)
1. Implicit trap = SUD/seccomp-user-notif + NK syscall shadow
   table. Guest/app does the normal thing (Nt*/win32k syscall,
   D3DKMT ioctl shape), trap answers or escalates. No app-visible
   paravirt API. This is the default; PIO/MMIO emulation sprawl
   is the anti-pattern (QEMU device zoo) — only BasicDisplay/
   GOP-class stub devices inside NK, nothing new emulated.
2. Explicit hypercall = nanokrnl strings stub call. One entry,
   register/small-struct fast path for pure queries, shared-
   region params for bulk. Stub point hides VM exit/entry for
   process execution (Mikal 2026-12-14); timing leak accepted
   first-call, Norn-learned after, timing-bail apps classified
   projection. Defer-complete flag (Binder TF_DEFER_COMPLETE
   analog): sender finishes without extra wakeup roundtrip.
3. Synthetic register = KUSER_SHARED_DATA / NKVC telemetry /
   Norn door state page. Read-mostly state (epoch, boot id,
   tick, feature bits, output mode/scale) published in sealed
   shared region, no call per read. Never authority: handles,
   tokens, identity, permission, consent never in this page.
4. Channel mux = VMBus/SPICE analog below. Control channel
   offers/rescinds channels by GUID+version (capability
   negotiation, epoch-bound), data channels are independent
   rings so display bulk cannot starve input/clipboard.

## GPA rule (the security core)
Guest-supplied GPA/descriptor lists are hostile input, always.
- Region registered once: {channel, epoch, base, len, rights}
  sealed (native-ipc NativeRegion/memfd exact-rights analog,
  door_shm pattern 18/18 already), descriptor = offset+len
  inside registered region only, checked arithmetic, no raw
  GPA/HANDLE crosses, aggregate bytes per channel capped
  (GPADL-limit analog), revocation = epoch bump + unmap.
- Ring header (read/write idx, flags) in its own page, indices
  validated modulo ring size, producer cannot move consumer idx,
  full = backpressure/drop policy per channel, never overwrite
  unread control/input messages.
- Peer identity: side-locked door Norns (Mikal order), grant
  TTL+pid, SO_PEERPIDFD inode identity, pidfd_info layout assert
  (supported_mask offset 80); wrong side / stale epoch = deny,
  no PEERCRED-only fallback.

## Channel table (one mux, isolated queues)
- control: offer/rescind, feature/caps, epoch, heartbeat/
  watchdog feed (PDC/NQM lesson: client must answer within
  deadline or channel rescinded, not whole cell bugchecked),
  session logon/lock state. Small, never dropped, highest prio.
- display: paint-node attach/damage/present tokens (avgpu
  composite card), IDD-projection frames only for classified
  windows. Bulk, droppable stale frames, latest-wins per node.
- audio: WASAPI/DirectSound bridge gap (six-gaps list). PCM
  ring + format/clock state; Linux owns device (PipeWire/ALSA),
  guest sees endpoint; underrun = silence + counter, never
  block display/input. VLC mmdevice->winealsa->null proven
  container; audible proof still owed on real device.
- input: keyboard/mouse/touch absolute+relative, focus/origin
  label per window, cursor shape/pos separate sub-channel
  (SPICE cursor lesson; cursor never baked into display).
  Lowest latency, never queued behind display/audio.
- clipboard: vdagent analog, text first, formats negotiated,
  size cap, explicit consent/origin, no file/HTML auto-transfer,
  guest<->Linux both directions with epoch+seq dedup. Absent
  agent = clipboard honestly unavailable.
- strings/exec: process launch/exit, NEED_DLL fetch, registry/
  COM truth queries. State-changing = synchronous heart/NK
  answer, never act-then-repair; learned pure answers cached
  knowledge-not-authority, mismatch = hard miss -> NK/heart.

## Mux dispatch contract
Single decode entry: {channel_id, op, epoch, seq, len, flags}
-> per-channel handler table (no channel can call another
channel's ops), bounded queue per channel, exactly-once via
seq+ack journal (SQLite WAL inbox/outbox analog for control/
strings; ring seq for bulk), tracing sampled with anomaly
receipts always kept (userspace-ntos tracing bound), per-channel
metrics (depth, drops, latency) as Norn observations.
Unknown channel/op/version = honest NOT_SUPPORTED + rescind
offer, never fake S_OK. Handler crash = channel rescind +
restart, cell/shell stays up (IDD session-0 / VMBus rescind
lesson).

## What NOT to do
- No WinPodX daemon shape (guest HTTP agent / reverse listener);
  podman packaging shape only, per Mikal correction.
- No new PIO/MMIO device emulation in membrane; NK stub devices
  only where genuine drivers demand (BasicDisplay class).
- No raw GPA/HANDLE/token trust, no shared writable control
  structures beyond ring header, no clipboard/file auto-sync.
- No single FIFO for all channels (SPICE anti-lesson: display
  bulk starving input is a design bug, not tuning).
- MSR-shaped state only for read-mostly published state; anything
  needing consent/identity goes through control channel grant.

## Next exact steps (container-provable)
1. Mux core over existing door_shm/NKVC/membraned socket:
   control+input+clipboard(text) channels, epoch/seq, per-
   channel bounded queues; test channel isolation (display
   flood does not delay input ack), stale-epoch deny, duplicate
   seq dedup, unknown op NOT_SUPPORTED. Exact counts.
2. Display channel = avgpu paint-node damage/present tokens
   (composite card step 1-2), journal lineage preserved.
3. Audio channel PCM ring against ALSA null in container
   (format/clock/underrun counters), audible proof deferred
   to Mikal PC ask-first.
4. NK side: control channel heartbeat answering PDC-class
   deadlines in guest (Wcmsvc/UMPDC lane evidence feeds this);
   no ALPC edits, observation only there.
