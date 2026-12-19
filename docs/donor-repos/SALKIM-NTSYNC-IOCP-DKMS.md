# Pattern card: salkim ntsync IOCP DKMS (2026-12-14)

Relevance: `/dev/ntsync` membrane sync fast path. Mainline ntsync
(14 ioctls, sem/mutex/event, WAIT_ANY/ALL max 64) has NO
IOCP/timers — our IOCP is nanokrnl queue sole authority
(rustytree-gh ab025c2, `src/iocp.rs`, eventfd doorbell knock-only,
lib tests 85/85; NTSYNC-IOCTL-CRATE.md, NTSYNC-IOCP-TIMER-GAPS.md).
Question: does a DKMS ntsync variant adding IOCP exist as donor
pattern for bridge/NK sync? **Yes — real, primary-source verified
below.** Container only; nothing installed anywhere, no DKMS/module
built or loaded, never Mikal's PC/host. Container has no
`/dev/ntsync`, `/dev/kvm`, `/dev/vhost-vsock` (checked 2026-12-14):
**no live proof claimable, none claimed.** No code copied.
Kernel-module-on-Mikal-PC fence stands regardless of this card;
ntsync via userspace interface allowed, touching/modifying kernel
not. Doorbell semantics cross-ref GALA-OS-IVSHMEM-DOORBELL-NORNS.md
(knock is not truth — salkim inverts this, see comparison).

## Verified: identity, license, maintenance (GitHub API + raw files)

- Repo: `nanomatters/salkim-kernel-modules` (renamed from
  `nanomatters/ntsync-iocp`, old name redirects; PKGBUILD `url=`
  still stale). Description: "Standalone Linux ntsync module with
  experimental kernel-backed NT I/O completion ports". Created
  2026-08-28, HEAD `58b5ef54c` pushed 2026-11-14, 1 star, 0 forks,
  0 open issues, ~40MB (bundles a whole modified AMDGPU tree —
  irrelevant half, ignore). Maintainer named in PKGBUILD: Erhan
  Bilgili. "Salkim" is the project/kernel name, not the account.
- Shape: upstream `drivers/misc/ntsync.c` imported as single
  out-of-tree module (baseline torvalds/linux
  `1b78070aaef63512688aebfbc82365ef9d6660f1`), IOCP added on top.
  `ntsync.c` 1782 lines, SPDX GPL-2.0-only, MODULE_LICENSE("GPL"),
  author still Elizabeth Figura. UAPI header GPL-2.0 WITH
  Linux-syscall-note (interface use fine, same as mainline).
  Project-authored build/packaging/tests GPL-2.0-only. GitHub
  license detection NOASSERTION (mixed tree). **GPL module code
  must not enter the membrane/private core; uAPI numbers/structs
  are interface facts, same rule as prior card.**
- IOCP commit history (path-filtered, exact): import 88b8d1909 +
  "Add I/O completion port support" 4e144a19d (2026-08-28), then
  three race fixes 2026-09-05 (alert race 7c3dd76e4, rollback order
  dc0162121, concurrent removals b01dc380d), license notices
  9740f60e4 (2026-10-29). ntsync.c untouched since; Nov commits are
  AMDGPU sync. So: young (3.5 months), small, single-maintainer,
  IOCP part quiet since Sep — but sibling repos are active:
  `nanomatters/kernel-salkim` (full kernel, branches salkim-7.3 /
  salkim-7.4, pushed 2026-12-14) and `nanomatters/proton-salkim`
  (Proton Wineland, 382 stars, pushed 2026-12-11).
- Self-tests: `tests/ntsync.c` 3278 lines, 19 IOCP TEST()s
  (state, remove_batch, pending_limit, wait_all, alert_validation,
  signal_restart, copy_does_not_block, killed_waiter, two_waiters,
  remove_priority, close_does_not_shutdown, abandon_generation,
  stress, process_shared, 3x fault/abandon/mixed rollback_order,
  alert_timeout_race, shutdown_race). Their tests, run against
  their loaded module — **not run here, no device; coverage claim
  is theirs, test existence/names verified by reading.**

## Verified: ioctl surface delta vs mainline 14

Mainline 14 unchanged (0x80-0x8d, type 'N' 0x4e, same structs).
**+8 ioctls, 0x8e-0x95, total 22** (header read verbatim;
encodings recomputed locally):

| ioctl | macro | encoding | semantics |
|---|---|---|---|
| CREATE_IOCP | _IOW('N',0x8e,iocp_args{concurrency,version}) | 0x40084e8e | version must =1; concurrency retained, NOT enforced |
| IOCP_POST | _IOW('N',0x8f,packet) | 0x40204e8f | FIFO append; ENOSPC at 65536 pending |
| IOCP_REMOVE | _IOR('N',0x90,packet) | 0x80204e90 | nonblocking pop oldest; EAGAIN empty |
| IOCP_READ | _IOR('N',0x91,info{concurrency,depth}) | 0x80084e91 | depth query |
| IOCP_REMOVE_BATCH | _IOWR('N',0x92,remove_args 40B) | 0xc0284e92 | blocking batch 1..64, abs timeout, alert event, generation |
| IOCP_SHUTDOWN | _IO('N',0x93) | 0x4e93 | terminal, idempotent; posts ESHUTDOWN, removes ECANCELED, waits permanently signaled, queue discarded |
| IOCP_ABANDON | _IOW('N',0x94,abandon_args{generation}) | 0x40084e94 | generation++ wakes old blocked removers ECANCELED, queue intact |
| IOCP_POST_INTERNAL | _IOW('N',0x95,packet) | 0x40204e95 | runtime post bypassing 65536 app cap (I/O/job completions never lost to app flood) |

Packet 32B: `{key u64, value u64, information u64, status s32,
pad u32}` — note field order differs from NT
FILE_IO_COMPLETION_INFORMATION and from our `Completion`
{key_context, apc_context, status u64, information}; status is
s32 here (NTSTATUS-width, arguably more correct than our u64).

Object model (Documentation/iocp.rst + ntsync.c read):
- 4th object type NTSYNC_TYPE_IOCP in same device instance;
  fd duplication shares port across processes; same-instance
  boundary unchanged (cross-instance still impossible, alert fd
  must be same device). No named objects — identity stays
  userspace (wineserver/ObjectManager), same as mainline trio.
- Signaled iff depth>0 or shutdown; WAIT_ANY/ALL acquire does
  NOT dequeue (matches NT wait-on-port and our is_signaled).
  BUT grant semantics: blocking removers served **LIFO**, take
  priority over WAIT_ANY/ALL waiters; non-consuming wait signaled
  only when a packet is not granted to a remover. Ours has no
  such arbitration (condvar notify_one, wait never dequeues,
  no priority between waiter classes).
- Alert = alert *event fd* in REMOVE_BATCH (written=0 on alert
  win, packet wins ties). **No APC, no timer object, no keyed
  event** — alertable/APC gap identical to mainline. EINTR
  semantics documented (SA_RESTART restarts vs same abs timeout).
- Generation/abandon: removal-lifetime token so a port whose NT
  handle died can be reopened without stale blocked removers
  eating packets; stale generation ECANCELED, zero = don't care.
  Shutdown is separate terminal teardown. Close != shutdown
  (tested). This pair is the handle-lifetime machinery Wine
  needs because kernel queue outlives any one fd.
- Copy-out discipline: packet stays pending/reserved during
  copy_to_user, no port lock held, failed copy restores packets
  in posting order (rollback-order tests), concurrent removals
  may complete out of order. Memcg-accounted allocations
  (GFP_KERNEL_ACCOUNT). No poll fop — IOCP fd is not epollable;
  mixed waits go through WAIT_ANY/ALL only (our eventfd doorbell
  is actually better for epoll-shaped membrane waits).

## Verified: packaging / Fedora viability (packaging only)

- Arch/CachyOS: repo `package/arch/PKGBUILD` builds two split
  DKMS packages, `ntsync-iocp-dkms` (Makefile+ntsync.c+uapi header
  only, dkms.conf AUTOINSTALL=yes, DEST /updates/dkms, provides
  NTSYNC-MODULE) and `amdgpu-salkim-dkms` (7.3.x only — not our
  concern, Mikal is NVIDIA GTX 1060). AUR `ntsync-iocp-dkms-git`
  r272.g58b5ef5-1 (submitter hotline1337, 2026-11-19, 0 votes)
  tracks HEAD exactly. Same module name as in-tree: must unload
  stock ntsync / DKMS copy shadows it via updates/dkms.
- Kernel versions: README restricts only AMDGPU (7.3.x,
  CONFIG_DRM_AMDGPU=m); ntsync DKMS "builds for installed kernels
  with matching headers" with no stated floor. BUT ntsync.c has
  zero LINUX_VERSION compat ifdefs and uses kzalloc_obj/
  kmalloc_obj (recent-kernel API) off a 7.x-era upstream baseline
  — in practice it builds only against kernels close to baseline.
  Exact minimum kernel **unverified** (no build attempted here,
  container kernel headers/device absent by design).
- Fedora: **no Fedora DKMS package exists** in repo (package/arch
  only). Fedora route is Copr `darginmahkum/salkim_kernel`:
  full `kernel-salkim` 7.3.5 fc45 x86_64 RPMs (spec read:
  GPL-2.0-only, "AMDGPU sparse-mapping + ntsync IOCP", SELinux
  config retained, builds Oct-Nov 2026). That is a whole
  replacement kernel — categorically not installable on Mikal's
  PC (machine-safety fence + NVIDIA 580.196.07 pin on Ivy
  3770K/KDE; salkim value is AMDGPU-centric, his GPU is Pascal).
  A Fedora DKMS .spec for ntsync-only would be trivial to write
  from the PKGBUILD shape (3 files + dkms.conf) but writing it
  for his PC is still a kernel module on his PC: **not done, not
  proposed.** Packaging viability ≠ permission.
- Consumer: Proton Wineland (nanomatters/proton-salkim, fork of
  Proton-CachyOS) auto-detects extended ntsync, log line
  `ntsync: IOCP acceleration enabled.`, moves IOCP queue out of
  wineserver (release notes 11.0-20261103 onward, relayed via
  playingtux; detection code itself not read — confidence medium).
  Upstream Wine/Proton: no salkim IOCP support found; mainline
  ntsync trio only. Their own doc states the integration rule:
  every producer for an accelerated port must route through the
  same kernel queue, split kernel/wineserver queues = undefined
  FIFO. That is our sole-authority rule stated from the other side.

## Comparison vs our src/iocp.rs — what transfers, what rejects

Convergent (independent same answers, confidence up):
FIFO queue, cap exactly 65536 (theirs ENOSPC / ours
INSUFFICIENT_RESOURCES), concurrency recorded not gated,
signaled-iff-nonempty, wait never dequeues, batch remove =
block-for-first then drain-available (theirs max 64 / ours
caller max), depth query. Our ab025c2 shape needs no correction
from this donor.

Transfers (pattern only, original code):
1. **POST_INTERNAL split cap** — highest-value piece. App posts
   capped, runtime/I/O completions uncapped so a guest flooding
   NtSetIoCompletion cannot starve real overlapped-I/O packets.
   Ours currently caps both identically; when file->IOCP
   association lands (prior card open item 2), io.rs completions
   need this bypass or the cap becomes a correctness bug.
2. **Generation/abandon + shutdown pair** for handle-lifetime:
   when cross-process port sharing / named reopen arrives,
   stale-remover cancellation without queue loss (abandon) vs
   terminal teardown (shutdown, permanently signaled) is the
   right two-state answer; ours has neither (Arc drop only).
3. **Alert-event in batch remove** (written=0, packet wins tie)
   as the honest alertable subset — but only once an APC/alert
   event exists membrane-side; today alertable NOT_IMPLEMENTED
   stays more honest than faking it.
4. LIFO remover priority + grant-vs-wait arbitration, if mixed
   WAIT_ANY{port,event} + blocking remove contention ever shows
   in traces. Not before; condvar notify_one is the honest subset.
5. Packet status s32 width if Completion layout is ever revised
   for wire compat; internal u64 is harmless now.

Rejects:
- **Kernel queue as authority in membrane path.** Salkim moves
  truth into a GPL out-of-tree module; RustyTree doctrine is
  nanokrnl/NK owns truth, cache/doorbell owns latency. Adopting
  the module duplicates authority the day NK heart also has the
  port (split-queue FIFO undefined — their doc says so), and
  breaks VMless/container/heart portability: IOCP must work with
  no /dev/ntsync at all, which ours does and theirs cannot.
- **DKMS on Mikal's PC / Fedora full-kernel Copr**: hard fence,
  plus AMDGPU-centric, plus same-name module shadowing stock
  ntsync, plus unproven min-kernel. Never.
- GPL ntsync.c code into private core; LGPL-crate precedent from
  prior card applies a fortiori. Interface numbers only.
- No-poll fd: regresses epoll mixed-wait shape vs eventfd
  doorbell. If a future host probe ever detects 0x8e answering
  (salkim module present on some non-Mikal test host), treat as
  optional acceleration behind ObjectManager identity with
  queue-authority handoff journaled — do not build that now;
  detection itself is unproven (no device anywhere we control).

## Nearest real DKMS ntsync without IOCP (graded separately)

Cat-Lady/winesync-dkms (mainline ntsync.c as external DKMS,
pre-6.14 backport shape) and Debian ntsync-kernel-dkms
(morgwai OBS, 6.12 backport): trio only, no IOCP, superseded by
in-tree 6.14+ module. Pattern value: DKMS packaging shape only,
already covered by salkim PKGBUILD above. Not donors for IOCP.

## Sources / confidence / unresolved

- https://github.com/nanomatters/salkim-kernel-modules
  (README, LICENSE, Makefile, Documentation/iocp.rst,
  include/uapi/linux/ntsync.h, ntsync.c, tests/ntsync.c,
  package/arch/PKGBUILD — read raw via gh API 2026-12-14;
  commit/branch metadata same) — HIGH.
- https://aur.archlinux.org/packages/ntsync-iocp-dkms-git — HIGH
  (version pins HEAD).
- https://download.copr.fedorainfracloud.org/results/darginmahkum/salkim_kernel/fedora-45-x86_64/11342038-kernel-salkim/kernel-salkim.spec
  — HIGH for Fedora packaging shape.
- https://playingtux.com/en/articles/2026/11/proton-wineland-11-0-20261103-released/
  + proton-salkim repo metadata — MEDIUM (consumer behavior
  relayed, Wine-side detection code not read).
- https://docs.kernel.org/userspace-api/ntsync.html — mainline
  baseline, HIGH (prior cards).
- Unresolved: exact min kernel for DKMS build; whether Wineland
  routes ALL producers (file/job/threadpool) through kernel queue
  or splits (their doc warns, compliance unverified); any
  upstream lkml submission of IOCP ioctls (none found in search —
  absence of evidence, stated as not-found); performance numbers
  (none verified, none claimed); live behavior (no device).
