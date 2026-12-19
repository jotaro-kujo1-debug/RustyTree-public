# Pattern card: Menger shared topology -> NTSYNC bridge (2026-12-14)

Relevance: RustyTree membrane (Linux, genuine DLLs, ObjectManager
+ `ntsync_backend.rs`) <-> NK/Tiny10 heart. User idea: code
crossing the VM boundary without a socket, shared-memory/MMIO
doorbell (ivshmem pattern), Rust boundary treating guest data as
untrusted, sparse holes / dense edges, Norns cache knowledge not
authority, side-locked door Norns, defer-complete timing.
Pattern only, no code copied. Container only; no Mikal PC.
Builds on GALA-OS-IVSHMEM-DOORBELL-NORNS.md (transport),
NTSYNC-IOCTL-CRATE.md (ioctl encodings, fixed in rustytree-gh
5dc4168), REAFUSE_NK_NTSYNC_NANOKRNL.md (broker arms).
This card grades only the fit to the NTSYNC bridge; it does not
re-grade ivshmem transport itself.

## Grade: ADOPT as topology discipline, REJECT as mechanism

B+ as an organizing pattern for *which sync state lives where*;
F as a literal mechanism — NTSYNC cannot be the crossing.
The Menger shape (sparse live slots, dense validated edges,
most of the space is hole) is exactly the right discipline for
deciding membrane-local vs heart-owned sync objects. But
`/dev/ntsync` is a Linux-local ioctl backend: its fds, owner
IDs, and wait queues exist only inside one Linux kernel and one
device instance. Nothing ntsync crosses into NK/Tiny10, and no
shared page makes it cross. Conflating the two would duplicate
mutex/event state on both sides — the one failure this bridge
must never have.

## What maps (adopt)

- **Shared sync-object topology, sparse by default.** Most NT
  sync objects are membrane-local holes: created, waited, and
  released entirely in the membrane (ntsync fd where the device
  exists, eventfd/table fallback where it does not — labelled,
  strict mode refuses). Only objects with a genuine heart-side
  counterpart get a dense edge: an offered slot in the shared
  topology. Unoffered = no slot, no mapping, no Norn watching
  it. Cold doors cost nothing, same as GALA card slot table.
- **One authoritative owner per object, named in the slot.**
  Each dense-edge object has exactly one truth owner:
  membrane-owned (ntsync/table state is truth, heart sees only
  journaled transitions) or heart-owned (genuine NT object in
  NK/Tiny10 is truth, membrane holds a proxy + cached shape).
  Never both. Owner side is part of the slot descriptor
  {capability_id, kind, owner_side, epoch, seq, rights};
  flipping ownership is rescind + re-offer with epoch bump,
  not a flag the peer can toggle.
- **No duplicate mutex/event state.** The membrane mirror in
  ob.rs (`mirror_sync_state`) is a *cache of the owner's state
  for query paths*, never a second authority: waits acquire
  only through the owner (ntsync WAIT_ANY/ALL atomic acquire
  membrane-side; brokered heart wait heart-side). If mirror
  and owner disagree, owner wins and the mirror entry demotes.
  Abandoned state especially: MUTEX_KILL / EOWNERDEAD is
  owner-side truth; a cached "abandoned" bit must never be
  served as authority to a waiter.
- **Broker capability IDs, never raw handles/fds.** What
  crosses the doorbell slot is a broker-issued capability ID +
  op + seq + epoch. Raw Windows HANDLEs, Linux fds, owner TIDs
  as identity, and tokens never cross and are never cached
  (never-guess class). Each side resolves the capability ID
  against its own table, side-locked: a membrane-side door
  Norn cannot mint heart-owned capabilities and vice versa;
  wrong-side or stale-epoch capability = deny + receipt.
- **Epoch + sequence on every transition.** Signal / release /
  unlock / kill transitions on dense-edge objects are journaled
  with monotonic seq under the slot epoch before the doorbell
  knock; receiver re-reads journal state (knock is a hint,
  state is truth — coalesced/lost doorbells harmless). Epoch
  mismatch = hard miss -> re-sync from owner, never serve
  cached state. This is what makes defer-complete safe below.
- **Side-locked door Norns cache knowledge, not authority.**
  A Norn may learn: this app's objects are almost always
  membrane-local; this named event is heart-owned; wait
  patterns / timeout shapes per dependency hash. It may use
  that to pre-offer slots and route waits without a knock.
  It may never cache: signaled state, mutex owner/count,
  semaphore count, abandoned bit, or a wait *result* — those
  are state, re-read from the owner every time. Cache hit
  routes; it does not answer.
- **Defer-complete only for non-acquiring notifications.**
  Journal append + ack collection may defer (bulk state-change
  notifications, query mirrors). A wait acquisition, mutex
  unlock that wakes a heart waiter, or MUTEX_KILL may never
  defer: the acquiring side needs the owner's atomic answer
  synchronously, or two waiters on opposite sides can both
  believe they acquired. Timing honesty: first dense-edge
  crossing leaks VM-exit latency; Norn pre-offering removes
  setup, not the acquire roundtrip. Timing-bail apps classify
  projection, not faked.

## What does not map (reject)

- **NTSYNC as VM crossing.** Ioctl backend only. No fd, wait
  queue, or owner ID is meaningful in the guest; guest NT sync
  objects are genuine kernel objects, not ntsync objects.
  Bridge = broker + journal + doorbell (GALA card); ntsync
  sits *behind* the membrane arm as its local acquire engine.
- **Code crossing.** No executable shared pages, no guest-
  written function pointers/vtables honored membrane-side,
  W^X always (GALA card). What crosses is descriptors +
  journal entries copied out and validated in Rust; hostile
  descriptor rules (single-fetch, bounds, seq/epoch checks)
  apply unchanged to sync slots.
- **Socket-free setup.** Data path can be socket-free
  (shared journal + doorbell); setup/control (offer/rescind,
  capability minting, epoch agreement) still needs the
  control channel. "Without a socket" is a hot-path property,
  not a bootstrap property.
- **Literal fractal recursion.** Depth cap 3 (region / channel
  / slot) per GALA card; sync topology is a flat slot table
  keyed by capability ID. Recursive wait graphs are the app's
  business, not the bridge's data structure.
- **Cached handles/tokens/identity.** Never, per doctrine.
  A Norn that remembers "handle 0x2c was the event" across
  epochs is a bug, not a cache.

## Container truth (no proof claimed)

- No `/dev/ntsync` in this container (checked 2026-12-14);
  backend runs eventfd/table fallback, strict refuses. The
  14 ioctl encodings were wrong (type 0xb4) and are fixed to
  uAPI 'N' in rustytree-gh commit 5dc4168, tests pin values +
  struct offsets; **no live ioctl has run**. A bridge proof
  needs, in order: (1) host/VM with `/dev/ntsync` for the
  local acquire engine, (2) ivshmem journal+doorbell proof
  (GALA card next steps), (3) one heart-owned named event
  waited membrane-side through broker capability + journal,
  with epoch-bump resync shown. None of the three is done.
- Falsifiers: two sides both acquire one mutex -> defect;
  wait served from cached signaled state -> defect; raw
  HANDLE/fd in a slot descriptor -> defect; stale-epoch
  capability honored -> defect; claiming ntsync/ivshmem
  proof from this container -> defect.
