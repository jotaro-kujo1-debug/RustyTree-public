# KVM POST_WRITE + vm-memory + Wine grade — strings boundary (2026-12-14)

Relevance: strings program execution first — NK/heart -> membrane
Linux processes, Rust stub boundary hides VM entry/exit, Norn
learn/shadow-verify/cache-not-authority, projection for
timing/semantic bail. KDE tray later, untouched. Container only,
never Mikal PC/VM/host, nothing installed, no kernel touching,
defensive boundary only, no MS binaries in repos, pattern only,
no code copied, no code edited (NK lane running).
Cross-links: [GALA-OS-IVSHMEM-DOORBELL-NORNS.md](GALA-OS-IVSHMEM-DOORBELL-NORNS.md),
[RUST-VMM-GUESTMEMORY-SECCOMP.md](RUST-VMM-GUESTMEMORY-SECCOMP.md),
[PROJECTNORTH-JANUS-IVSHMEM-WAYLAND.md](PROJECTNORTH-JANUS-IVSHMEM-WAYLAND.md),
[SALKIM-NTSYNC-IOCP-DKMS.md](SALKIM-NTSYNC-IOCP-DKMS.md),
strings live proof `../norn-fix/live-proof/strings-live/RESULT.md`
(membrane-only charmap native_string distinct=6477; NK OS boot
zero COM2 NKVC = missing live link).
Container verified 2026-12-14: no /dev/kvm, /dev/vhost-vsock,
/dev/ntsync. **No live KVM proof claimable, none claimed. TCG only.**

## Verdict up front

- **POST_WRITE pinned: it is NOT posted interrupts/APICv, and it
  is NOT merged mainline.** It is a proposed ioeventfd flag
  (Mar-Oct 2026 patch series, v3 2026-10-28) that copies the
  guest doorbell *value* into a userspace address before
  signalling the eventfd. Pattern fit for our doorbell: high.
  Availability today: zero on stock kernel/QEMU. **Grade: B+
  pattern / F availability — design for it as optional
  acceleration, never as boot or correctness dependency.**
- **vm-memory: B pattern, C+ as dependency.** License clean
  (Apache-2.0 OR BSD-3-Clause). VolatileSlice copy discipline is
  exactly our hostile-slot rule. But it provides **no guard
  pages, no sparse offer/rescind, no epoch/rights** — that layer
  stays ours either way. Adopt pattern; dependency optional.
- **Wine uses neither.** Wine 11 uses ntsync; wineserver +
  win32u/winewayland.drv + combase are the membrane plug points.
  Doorbell endpoint belongs in membraned/nanokrnl, not Wine DLLs.

## 1. POST_WRITE exact semantics (primary sources)

### What it is
- Proposed `KVM_IOEVENTFD_FLAG_POST_WRITE` on the existing
  `KVM_IOEVENTFD` vm ioctl (capability proposed:
  `KVM_CAP_IOEVENTFD_POST_WRITE 248`, checkable via
  KVM_CHECK_EXTENSION if merged). Patch: Thanos Makatos
  (Nutanix), "[PATCH] KVM: optionally post write on ioeventfd
  write", v1 2026-03-06, v2/v3 2026-10-27/28, reviewed by
  Sean Christopherson / Stefan Hajnoczi / David Woodhouse
  (Reviewed-by Woodhouse, i82559 use). Origin: 2022 RFC
  "commit write / shadow ioeventfd", alternative to ioregionfd.
- Struct change: `struct kvm_ioeventfd` pad[36] shrinks;
  new `__aligned_u64 post_addr` (explicit pad0 before it per
  review). Validation in patch: flag set => len != 0,
  post_addr non-NULL (NULL = "no posted write" sentinel),
  untagged, `access_ok(post_addr, len)`, else -EINVAL.
- Behaviour: guest PIO/MMIO write to registered addr (len
  1/2/4/8, optional datamatch) => KVM copies the written value
  to `post_addr` in the **VMM process address space**, then
  `eventfd_signal()`. Motivation verbatim class: NVMe SQ-tail
  doorbell for out-of-VMM (vfio-user) device emulation — worker
  wakes on eventfd and finds latest doorbell value at a known
  location, VMM thread never involved. Stefan Hajnoczi wants
  it for QEMU NVMe ioeventfd (Windows guests need the value).
- **Latest-value only, by design:** back-to-back writes are
  discarded/coalesced, only last write visible (author,
  2026-03-12). Early version stated no read-after-write
  ordering guarantee. It is a doorbell-value latch, not a queue.
- **Not merged:** docs.kernel.org KVM API (crawled 2026-12-14)
  §4.59 KVM_IOEVENTFD still shows pad[36], flags =
  DATAMATCH/PIO/DEASSIGN/VIRTIO_CCW_NOTIFY only; POST_WRITE
  absent from the page. No stock Fedora kernel on Mikal's PC
  can be assumed to have cap 248; probing is ask-first PC work
  anyway and pointless until merged + QEMU exposes it.
- QEMU side: stock QEMU has no POST_WRITE consumer found;
  ivshmem-doorbell device handles doorbell MMIO in QEMU device
  model and signals peer eventfds itself (gala card). Using
  POST_WRITE needs QEMU (or our own VMM shim) to register the
  ioeventfd with post_addr pointing into a mapping shared with
  the membrane worker (sealed memfd slot). That is VMM work,
  not a guest or Wine change.

### What it is not: posted interrupts / APICv
- Posted-interrupt processing = Intel APICv VMX control:
  software posts virtual interrupts in a 64B descriptor
  (PIR bitmap + ON/SN/NV/NDST), notification IPI, CPU merges
  PIR into virtual-APIC IRR in VMX non-root, no VM exit.
  Direction host->guest interrupt injection. POST_WRITE is
  guest->host doorbell value copy. Different mechanism,
  different direction, no shared ABI. Conflating them is the
  relay error this card exists to kill.
- Ivy Bridge: APICv shipped commercially in Ivy Bridge-EP
  Xeon E5/E7 v2 (late 2013), **not desktop Ivy Bridge**.
  Mikal's i7-3770K: no APICv, no posted interrupts, no VT-d
  (fused off) => VT-d posted interrupts (IOMMU IRTE posted
  format -> PID) also impossible. KVM APICv needs supported
  CPU + in-kernel irqchip (`kvm_intel.enable_apicv`, default
  on where supported; APIC-access slot at 0xfee00000).
  On the 3770K, guest interrupt injection via irqfd/MSI still
  works, just with exit/kick cost. Nothing to enable, nothing
  to ask Mikal to change. POST_WRITE itself needs no APICv —
  it is plain KVM eventfd code, CPU-generation independent;
  its blocker is merge status, not silicon.

### Vs ioeventfd / irqfd / MSI-X (the actual doorbell stack)
- Plain ioeventfd (merged, KVM_CAP_IOEVENTFD): guest write
  signals eventfd instead of exiting to userspace VMM; value
  discarded unless datamatch. Still a VM exit into KVM kernel
  handling — "no exit" in docs means no exit to userspace.
  Timing is not invisible; exit cost remains, VMM wake/forward
  hop is removed. POST_WRITE adds exactly one thing: the value.
- irqfd (KVM_CAP_IRQFD): reverse direction, host eventfd ->
  guest interrupt via GSI routing (MSI route = MSI-X vector).
  This + ivshmem MSI-X is our host->NK knock. APICv would
  only cheapen its delivery on newer CPUs.
- For strings: our gala-card design already puts payload in
  the shared slot ring *before* the knock, doorbell carries
  seq/op hint, receiver re-reads ring state (state is truth,
  knock is hint, coalescing harmless). POST_WRITE fits that
  shape perfectly — seq/op latch + eventfd, coalescing
  already assumed — but is largely redundant while the worker
  can read the slot. Its real win: worker is a separate
  process from QEMU and the value lands directly in the
  shared slot via kernel copy, QEMU thread never wakes.
  Under TCG there is no KVM ioeventfd at all: QEMU device
  model handles the MMIO write and signals the eventfd.
  **Design rule: slot-ring + eventfd is the mechanism;
  POST_WRITE is an optional KVM-only accelerator behind cap
  probe, TCG/plain-ioeventfd fallback identical semantics.**
- Safety: post_addr is a raw userspace pointer the kernel
  writes a guest-controlled value through. It must point at a
  dedicated latch slot, never a struct containing pointers/
  lengths the host trusts. Value is hostile input: validate
  seq/epoch against ring state, wrong/stale = drop + counter
  (gala descriptor rules unchanged). Never let the latch be
  authority; Norn cache-not-authority applies to it too.

## 2. vm-memory (rust-vmm) exact grade

Verified via GitHub API + source read 2026-12-14:
- Repo rust-vmm/vm-memory, 366 stars, pushed 2026-07-13,
  Cargo version 0.18.0 on main, latest release v0.17.1
  (2025-10-11). Active but slow-moving; Firecracker/rust-vmm
  lineage. License **Apache-2.0 OR BSD-3-Clause** (Cargo.toml
  + LICENSE files) — clean for private core, unlike GPL QEMU/
  salkim. Not MIT; relay "Apache/MIT?" corrected.
- API: `GuestMemoryMmap::from_ranges / from_ranges_with_files`
  (backend-mmap feature; file-backed = MAP_SHARED|MAP_NORESERVE,
  anonymous = MAP_PRIVATE), `GuestMemoryBackend`/`Bytes` traits
  (read/write/read_slice/write_slice/read_obj/write_obj,
  volatile io variants), `VolatileSlice`/`VolatileRef`/
  `VolatileArrayRef` over raw pointer + len + bitmap.
- **Guard pages: none.** No PROT_NONE anywhere in mmap/unix.rs
  (grep verified). Its "guard" is `ptr_guard()` — a lifetime/
  unmap-protection guard, not a fault guard. Sparse offered
  slots, offer/rescind = map/unmap, epoch, rights, side-lock:
  all absent, all still ours (gala card design stands).
- Unsafe surface: concentrated and auditable — volatile_memory.rs
  2342 lines / 83 `unsafe` mentions, mmap/unix.rs 659/17,
  bytes.rs 673/11, guest_memory.rs 1198/5 (counts include
  comments/tests). Entry points that matter: unsafe
  `VolatileSlice::new(ptr, len)` (caller proves validity for
  lifetime), unsafe `ByteValued` impls, unsafe
  `with_raw_mmap_pointer`. Safe path exists:
  `VolatileSlice::from(&mut [u8])` — but shared memfd slots
  are not `&mut [u8]`, so our shim does the one unsafe
  construction per offered slot, lifetime tied to our RAII
  guard, generation-tagged, stale guard fails closed.
- Fit vs hand-rolled: GuestMemory GPA-region abstraction is
  the wrong shape for strings slots (our addresses are
  slot_id+offset+epoch, not guest-physical; NK BAR2 GPA is
  QEMU's business). Importing GuestMemoryMmap buys region
  bookkeeping we would fight. VolatileSlice+Bytes copy
  discipline is the right shape: copy descriptor out once,
  validate the copy, never hold references into shared memory.
  Two cautions: (1) `Bytes::read_obj<T: ByteValued>` reinterprets
  bytes as T — never for hostile descriptors (padding/invalid
  bit patterns); copy bytes, parse fields, checked_add bounds.
  (2) Pin minimal features (backend-mmap off if only
  VolatileSlice used; default rawfd pulls libc) and audit the
  exact version — pattern-only adoption needs no audit gate,
  dependency adoption does.
- **Grade: pattern A- (already in gala/Rust-VMM cards),
  dependency C+.** Highest-value transfer is not the crate,
  it is the rule set + the one-unsafe-construction shim shape.

## 3. Wine grade: uses neither; plug points

Verified: wine-mirror/wine pushed 2026-12-11; dlls/ contains
combase, ntdll, win32u, winewayland.drv (no avgpu — ours);
ntsync code present (6 search hits), Wine 11.0 release notes:
"NTSync Linux kernel module is used when available" (kernel
6.14+), fallback wineserver sync. No KVM, no ioeventfd, no
vm-memory anywhere in Wine's architecture — it is a userspace
Win32 reimplementation; wineserver holds global state
(handles, registry, window stations, sync objects not in
ntsync). Expecting Wine to donor VM-boundary code is a
category error; Wine donors the membrane, not the door.
- Plug points, in strings order: (1) **combase unixlib knock**
  — already proven live (charmap CoCreateInstance knock over
  AF_UNIX, distinct=6477, membrane-only label). (2) **win32u +
  winewayland.drv** — HWND->Wayland surface path; avgpu-in-
  win32u graphics-driver knock for D3DKMT-shaped ops later.
  (3) **ntdll SUD/stub boundary** — genuine DLL syscall trap
  surface where the Rust stub hides VM entry/exit.
- Doorbell endpoint ownership: membraned/nanokrnl worker
  process (seccomp least-privilege, eventfd read + slot mmap,
  gala card), never inside Wine DLLs and never wineserver —
  wineserver is membrane-internal authority for Wine objects,
  not NK truth. NK/heart stays authority for session,
  identity, handles/tokens, never-guess doors; nanokrnl owns
  IOCP queue authority (salkim card); Norns cache knowledge
  over door traffic, shadow-verify against NK, demote on
  mismatch. POST_WRITE latch / vm-memory slice change none
  of these ownership lines — they are transport + copy
  discipline only.

## Highest transferable piece

**POST_WRITE's latch semantics as a design constraint, usable
today without the patch:** doorbell = latest-value latch
(seq/op) in the shared slot + eventfd knock, coalescing
assumed, state-in-ring is truth, value validated as hostile.
Implement that over stock ivshmem-doorbell (TCG) / plain
ioeventfd (KVM) now; if cap 248 merges and QEMU exposes it,
the kernel writes the latch for us and the QEMU thread leaves
the path — zero protocol change. Second: vm-memory
VolatileSlice one-unsafe-construction shim + copy-out-once
descriptor parse. Third: Wine combase/win32u knock placement
(already live-proven for combase).

## Rejects

- POST_WRITE as merged/available, as APICv/posted-interrupt,
  or as timing-invisibility. It is unmerged, guest->host,
  exit-into-kernel remains.
- Any design requiring POST_WRITE, APICv, VT-d posted
  interrupts, or /dev/kvm for correctness — dead on container
  (TCG), dead on 3770K (no APICv/VT-d), ask-first on PC anyway.
- post_addr pointing at trusted structs; latch as authority;
  per-message queue semantics over a coalescing latch.
- vm-memory as guard-page/sparse-slot provider (it has
  neither); read_obj on hostile descriptors; GuestMemoryMmap
  GPA abstraction for slot addressing.
- Wine/wineserver as doorbell endpoint or NK-truth holder;
  GPL QEMU/kernel patch code into private core (interface
  numbers/flags are facts, code is not taken).

## Sources / confidence / unresolved

- https://docs.kernel.org/virt/kvm/api.html §4.59/4.75
  (crawled 2026-12-14, POST_WRITE absent) — HIGH, merged state.
- https://lore.kernel.org/kvm/20260306125651.2485-1-thanos.makatos@nutanix.com/
  + thread (v2/v3 2026-10-27/28, cap 248, coalescing, struct)
  — HIGH for proposal semantics, merge status as of thread end.
- Intel APICv datasheet text (Process Posted Interrupts
  control) via edc.intel.com; Ivy-EP-only APICv launch —
  MEDIUM-HIGH (secondary for 3770K specifically; no PC probe,
  ask-first, and conclusion does not depend on it: POST_WRITE
  needs no APICv either way).
- https://github.com/rust-vmm/vm-memory (API + source grep,
  license, versions) — HIGH.
- https://list.winehq.org/archives/list/wine-devel@list.winehq.org/message/7TE3YCSNN3HJ33UQ2MEIUMHVQKJTWKB5/attachment/2/release-notes.md
  (Wine 11 ntsync) + wine-mirror tree — HIGH.
- Unresolved: POST_WRITE merge timing/final ABI (flag bit,
  ordering guarantee wording in v3 not fully read); QEMU
  consumer status; whether cap 248 number survives review;
  vm-memory minimal-feature build audit if dependency adopted;
  live doorbell proof still blocked on NK COM2 NKVC endpoint
  (strings RESULT.md) — neither POST_WRITE nor vm-memory
  moves that blocker.
