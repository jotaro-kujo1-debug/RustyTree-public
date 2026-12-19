# gala-os + ivshmem doorbell -> Norns cache (2026-12-14)

Relevance: RustyTree binucleate — Linux shell/membrane (Wine +
genuine DLLs), NK thin mini-nucleus / Tiny10 heart owns truth,
nanokrnl Rust strings stub hides VM entry/exit, Norns learn/cache
knowledge not authority, side-locked door Norns, sealed memfd
NativeRegion. This card is the sparse-hole shared-memory door
between membrane and NK/heart. Pattern only, no code copied.
Container only, no Mikal PC. Builds on PARAVIRT-DISPATCH-MUX.md,
TCG-MMIO-RUST-DEVICE-MUX.md, RUST-VMM-GUESTMEMORY-SECCOMP.md,
INVENTORY.md (native-ipc door_shm).

## Verified facts vs claims

### gala / gala-os.com — exists as a site, license/repo UNVERIFIED
- VERIFIED (fetched 2026-12-14): https://gala-os.com/ is live,
  titled "gala — a Rust kernel that runs Windows programs".
  Self-described: from-scratch x86_64 Rust kernel (aarch64 in
  progress), clean-room system DLLs (kernel32/user32/gdi32/...
  -> own ntdll), NT personality + Linux personality on one core,
  syscall boundary is "the only place where gala imitates
  anything", Limine boot, virtio/NVMe/AHCI, shasha window
  server, kernel handover/snapshot/hot-swap, gala-um = NT layer
  as ordinary Linux process, deterministic sim, fault injection,
  missing-function ledger, oracle tests vs real Windows 11,
  unsafe confined to arch/boot/heap/context-switch, every
  allocation can fail. Nightly ISO downloads offered (~55MB
  x86_64). DLL coverage table dated 2026-11-24, commit c3fad6efb1
  (their numbers, not reproduced here).
- UNVERIFIED: no source repo link and no license statement found
  on the page (searched github/license/ivshmem: no repo, no
  license, no ivshmem mention); web search for a gala-os GitHub
  repo found none (hits were elementary/gala WM, GatOS, GalvyOS,
  jgarzik/nk, justOS, myOS — different projects). Treat all
  capability claims ("Works", Chrome/Word, handover) as THEIR
  claims, not proof. No code copied, none available to copy;
  if a repo surfaces, license must be read before any use.
- NO gala<->ivshmem link exists in evidence. The pairing in this
  card is ours: gala = architecture-pattern donor, ivshmem =
  transport mechanism. Do not cite gala as ivshmem precedent.
- Direction check: gala REPLACES the kernel and reimplements
  DLLs clean-room — opposite of RustyTree canonical (genuine
  DLLs, genuine heart truth, membrane learns). Adoptable
  patterns only: ABI-boundary-only imitation (= strings stub
  surface), missing-door ledger ranked by hits (= Norn gap
  queue), oracle test first vs real Windows (= heart shadow
  verify), versioned handover record that refuses rather than
  half-happens (= epoch/rescind honesty), unsafe confined +
  allocation-failure discipline (= Rust boundary below).
  NOT adopted: clean-room DLLs, own kernel as heart, replacing
  genuine NT truth. Same verdict class as NK/nt61-core in
  INVENTORY.md.

### ivshmem — verified mechanism (QEMU spec + local binary)
- VERIFIED: QEMU ivshmem spec (docs/specs/ivshmem-spec):
  PCI device vendor 1af4 device 1110 rev1; BAR0 256B registers,
  BAR1 MSI-X table/PBA (doorbell variant only), BAR2 shared
  memory object. Registers: 0x0 IntrMask RW, 0x4 IntrStatus,
  0x8 IVPosition RO (peer ID 0..65535, 0 if no interrupts),
  0xC Doorbell WO 32-bit: bits16..31 peer ID, bits0..15 vector.
  ivshmem-plain = shared memory only; ivshmem-doorbell =
  + interrupts via an ivshmem server on a Unix socket that
  assigns peer IDs and passes shm fd + per-vector eventfds via
  SCM_RIGHTS (8-byte LE messages, protocol v0). Ringing =
  write(1) to peer eventfd; guest sees MSI-X vector.
- VERIFIED locally: container qemu-extract 8.2.2 (needs
  LD_LIBRARY_PATH=usr/lib/x86_64-linux-gnu + -L ROMs) lists
  both ivshmem-doorbell and ivshmem-plain. No boot proof yet;
  device presence != working door.
- CORRECTION to "code crossing without socket": the DATA path
  is socket-free (shared pages + doorbell write), but SETUP is
  not — server socket + fd passing creates the region/eventfds,
  and our control channel (offer/rescind/epoch) still needs it.
  And CODE never crosses: no executable shared pages, W^X
  always. What crosses is descriptors + payload bytes that the
  far side copies out and validates; execution stays on each
  side's own code (membrane stub / NK handler). A shared page
  the guest can write must never be jumped into, dlopened, or
  trusted as a vtable/function table.

## Menger-sponge sparse holes -> sparse door slots
User idea, made concrete: most of the shared address space is
hole. Only sparse, explicitly offered door slots are live;
everything else faults / is never mapped.
- BAR2 / sealed memfd region is carved as a sparse slot table,
  not a flat arena: slot = {channel, epoch, offset, len, rights,
  writer-side}. Unoffered slots stay unmapped (host side:
  memfd subrange never mmap'd, or PROT_NONE guard pages between
  slots; guest side: BAR2 subrange with no valid descriptor —
  guest can scribble it, host never reads it). Fractal part is
  only this: channels contain sub-queues contain messages, each
  level sparse + bounded; do NOT build literal recursive
  mapping — depth cap 3 (region/channel/slot), flat table wins.
- Guard pages: one PROT_NONE page each side of every host
  mapping of a slot (overflow = fault + anomaly receipt, not
  silent neighbor corruption). Guest BAR has no guard concept —
  host-side guards protect host, descriptor checks protect logic.
- Sparse = attack surface + cache working set: a Norn only
  watches slots it is side-locked to; cold doors cost no
  mapping, no polling, no cache entries. Offer/rescind =
  map/unmap + epoch bump; rescind is unmap, not a flag the
  peer can ignore.

## Doorbell: offset selects channel (our mux) vs vector (stock)
- Stock ivshmem: ONE doorbell register; channel selection is
  the VECTOR field (low 16 bits) + peer ID. Vector = channel
  class: control/input own vectors, display/audio/clipboard
  shared (TCG card). Guest can write any vector/peer value —
  host must treat (peer,vector) as untrusted hint, check peer
  is the expected side-locked NK peer and vector is offered;
  ringing an unoffered vector = drop + counter, never dispatch.
- Our mux device (TCG card register map) improves this:
  doorbell[channel] at 0x20+8*N, OFFSET selects channel, value
  = seq<<8|op. Offset cannot be spoofed by payload. Use stock
  ivshmem first (no QEMU build), mux-offset device only if
  vector spoofing / exit cost measured as a real problem.
- Doorbell is a knock, not a message: payload already in slot
  ring before the write (release store / seq odd-even publish,
  door_shm pattern), doorbell carries at most seq/op hint.
  Receiver re-reads ring state; lost/coalesced doorbells are
  harmless because state, not the knock, is truth. Batch: one
  doorbell per ring batch (TCG exit cost, PDC watchdog lesson).

## Hostile descriptor validation (Rust boundary)
Shared slot memory is hostile concurrent-writer memory, both
directions (guest scribbles BAR2; compromised membrane process
scribbles memfd). Rules, from GuestMemory/VolatileSlice pattern:
- Never hold &[u8]/&T into shared memory (aliasing UB + TOCTOU).
  Copy descriptor out once via volatile/atomic reads into
  host-owned struct, validate the COPY, use the copy. Single
  fetch: never validate-then-reread a field.
- Descriptor = {slot_id, offset, len, seq, epoch, tag} only.
  offset+len checked_add inside slot bounds, len capped per
  channel before allocation, aggregate bytes per channel capped
  (GPADL-limit analog), ring indices modulo ring size, producer
  cannot move consumer index, chain/indirect depth bounded.
  No raw GPA/HANDLE/pointer/token ever crosses.
- Seq odd/even publish + snapshot recheck (door_shm_layout):
  torn write = hard miss, retry bounded, then anomaly receipt.
  Stale epoch / wrong side / duplicate seq = deny/dedup, never
  fake success. Bad descriptor = channel error + counter;
  repeated = rescind channel, cell stays up.
- Seccomp: host doorbell worker thread least-privilege
  (eventfd read, slot mmap already established, no socket/file
  opens in hot path); setup/control process separate from data
  worker. Membrane app threads: no seccomp in hot loop, SUD/
  stub boundary unchanged. Guard RAII: mapping released exactly
  once, generation-tagged, stale guard fails closed.

## Norns cache over the doorbell
- Norn watches door traffic as OBSERVATION: {channel, op,
  descriptor shape, seq cadence, latency, outcome} -> pattern
  cards / cache entries keyed by dependency hash (app + DLL
  hashes + epoch). Learned pure answers served membrane-side
  without ringing NK at all — the fastest doorbell is the one
  not rung. Cache is knowledge, not authority: hit still
  checked against epoch/dependency hash; mismatch = hard miss
  -> ring doorbell -> NK/heart answers -> shadow-verify ->
  promote/demote entry (3 mismatches demote, per doctrine).
- Never cached, always rung through synchronously: handles,
  tokens, identity, permission, consent, state-changing ops,
  anything never-guess class. Doorbell path for those is
  synchronous heart answer, never act-then-repair.
- Side-lock: each door Norn bound to one side (membrane-side
  or NK-side) + channel set + epoch; grant TTL+pid, peer
  identity via SO_PEERPIDFD on control socket (paravirt card),
  IVPosition/peer-ID is a hint not identity. A membrane-side
  Norn cannot ring control ops reserved to NK side and vice
  versa; wrong-side knock = deny + receipt, no fallback.
- Defer-complete timing: sender sets defer flag when it does
  not need the ack wakeup (Binder TF_DEFER_COMPLETE analog,
  paravirt card layer 2); receiver completes into slot + ack
  seq without ringing back; sender collects on next knock/poll.
  Saves one exit/interrupt roundtrip on bulk/display/audio.
  NEVER defer: control, input ack, state-changing strings ops,
  anything with a PDC-class deadline. Timing honesty: first
  (uncached) door crossing leaks VM-exit latency; Norn-learned
  answers remove it; timing-bail apps classified projection,
  not faked with delays.
- Metrics as Norn food: per-channel doorbell count, batch
  size, coalesced knocks, descriptor rejects, cache hit/miss/
  demote, defer ratio. Anomaly receipts always kept, tracing
  sampled (tracing bound).

## What NOT to do
- No executable shared memory, no code/vtable crossing, no
  guest-written function pointers honored host-side.
- No flat writable arena; no slot without epoch+rights+owner
  side; no trusting vector/peer/IVPosition as identity.
- No gala kernel/DLL adoption; no code from gala (no license
  found) or QEMU tree (GPL) into private core. ivshmem server
  shape reimplemented original or stock binary invoked separate.
- No doorbell-per-message under TCG; no blocking IO in MMIO
  write callback / eventfd handler beyond enqueue+kick.
- No WinPodX daemon shape; control socket is ours, local,
  side-locked, not a guest HTTP agent.

## Next exact steps (container-provable)
1. Stock ivshmem proof: qemu-extract 8.2.2 + ivshmem-doorbell
   (vectors=4) + minimal original ivshmem server (unix socket,
   fd passing) + host Rust/Python peer; NK/Tiny10 selftest or
   bare guest writes BAR2 slot + doorbell vector=control,
   host ack + MSI evidence via serial/NKVC. Exact counts.
   Fallback honesty: NKVC COM2 remains boot path, doorbell is
   acceleration, never boot dependency.
2. Sparse slot table over sealed memfd (host-only first):
   offer/rescind map+unmap, guard pages, hostile descriptor
   fuzz (overflow offset, stale epoch, wrong side, torn seq)
   — all denied with counters, exact counts.
3. Norn cache loop on recorded door traces: hit serves without
   knock, mismatch rings + demotes; measure knocks saved.
4. Only then: mux-offset device vs stock vector comparison
   (exit cost + spoof resistance) under TCG.
