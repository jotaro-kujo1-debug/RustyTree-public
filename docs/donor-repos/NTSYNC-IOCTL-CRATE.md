# Pattern card: Rust NTSYNC ioctl crate vs hand-rolled backend (2026-12-14)

Relevance: NT event/mutant/semaphore waits in the membrane need
atomic kernel acquisition where `/dev/ntsync` exists; ObjectManager
(`rustytree-gh/src/ob.rs`, integration/issue14) stays authoritative
and Linux fds are never Windows handles. Container only; no Mikal
PC, no kernel touching/modifying — NTSYNC via its userspace ioctl
interface only. No donor code copied.

## Decision: REJECT crate, KEEP hand-rolled shape, FIX its encodings

Do not adopt or wrap the `ntsync` crate. Keep
`src/ntsync_backend.rs` (probe + eventfd/table fallback + strict
mode + NTSTATUS mapping is the right shape and no crate provides
it), but its ioctl constants are **wrong on every entry** (below)
and must be corrected before any host with a device is trusted.
Until fixed, a device-present host would issue unknown ioctls:
creates fail, event set/reset/pulse fall through to eventfd
mechanics on an ntsync fd (write/read on it), waits return
INVALID_HANDLE. Fallback honesty in-container is unaffected
because no ioctl is attempted without the device.

## Verified: container + existing backend

- `/dev/ntsync` absent in this container (checked 2026-12-14,
  kernel 7.0.0-56-generic; also no `/usr/include/linux/ntsync.h`).
  **No live ioctl has run; none is claimed.**
- `cargo test --lib ntsync_backend`: 4 passed (encodings,
  selection, event roundtrip on eventfd, mutant/semaphore
  contract). The encoding test pins the backend's own constants,
  so it proves self-consistency only — it passed with wrong
  values. That is the defect this card exists to record.
- Backend shape verified by reading: `selection()` probes once
  (OnceLock, device fd held for process life — required, objects
  only wait within one device instance), `RUSTYTREE_NTSYNC=0`
  forces eventfd, `=1` strict refuses create instead of
  downgrading, fallback reasons named (`no_/dev/ntsync`,
  `forced_eventfd`), mutant/semaphore fallback is table-only
  (fd -1, no faked eventfd), `wait_objects` takes `&[i32]`
  (correct fd-array element width), EINTR retry, EOWNERDEAD ->
  STATUS_ABANDONED_WAIT_0 with index, NT timeout conversion
  (null/relative-100ns/absolute-FILETIME -> monotonic/realtime ns).
- Struct layouts in the backend match current uAPI (below):
  sem{count,max} 8B, mutex{owner,count} 8B,
  event{manual,signaled} 8B, wait{timeout,objs,count,index,
  flags,owner,alert,pad} 40B. Pre-merge patch docs show other
  orders/names (signaled-first, SEM_POST, fd-in-args); those are
  stale — do not code from them.

## Cross-checked uAPI (primary: include/uapi/linux/ntsync.h)

Type is `'N'` = 0x4e (ioctl-number registry: 'N' 0x80-0x8f),
not 0xb4. `NTSYNC_WAIT_REALTIME=0x1`, `NTSYNC_MAX_WAIT_COUNT=64`.
Header SPDX: GPL-2.0 WITH Linux-syscall-note (using the interface
is fine; no header code copied here, numbers are interface facts).

| ioctl | macro | correct encoding | backend now |
|---|---|---|---|
| CREATE_SEM | _IOW('N',0x80,sem_args) | 0x40084e80 | 0x4008b480 ✗ type |
| SEM_RELEASE | _IOWR('N',0x81,u32) | 0xc0044e81 | 0xc004b485 ✗ type+nr |
| WAIT_ANY | _IOWR('N',0x82,wait_args) | 0xc0284e82 | 0xc028b483 ✗ type+nr |
| WAIT_ALL | _IOWR('N',0x83,wait_args) | 0xc0284e83 | 0xc028b484 ✗ type+nr |
| CREATE_MUTEX | _IOW('N',0x84,mutex_args) | 0x40084e84 | 0x4008b481 ✗ type+nr |
| MUTEX_UNLOCK | _IOWR('N',0x85,mutex_args) | 0xc0084e85 | 0xc008b487 ✗ type+nr |
| MUTEX_KILL | _IOW('N',0x86,u32) | 0x40044e86 | 0x4004b48d ✗ type+nr |
| CREATE_EVENT | _IOW('N',0x87,event_args) | 0x40084e87 | 0x4008b482 ✗ type+nr |
| EVENT_SET | _IOR('N',0x88,u32) | 0x80044e88 | 0xc004b489 ✗ type+nr+dir |
| EVENT_RESET | _IOR('N',0x89,u32) | 0x80044e89 | 0xc004b48a ✗ type+nr+dir |
| EVENT_PULSE | _IOR('N',0x8a,u32) | 0x80044e8a | 0xc004b48b ✗ type+nr+dir |
| SEM_READ | _IOR('N',0x8b,sem_args) | 0x80084e8b | 0x8008b486 ✗ type+nr |
| MUTEX_READ | _IOR('N',0x8c,mutex_args) | 0x80084e8c | 0x8008b488 ✗ type+nr |
| EVENT_READ | _IOR('N',0x8d,event_args) | 0x80084e8d | 0x8008b48c ✗ type+nr |

Encodings recomputed locally from dir/size/type/nr. Semantics
cross-checked against docs.kernel.org/userspace-api/ntsync:
create returns fd in return value; SEM_RELEASE in=add/out=prev,
EOVERFLOW leaves count unchanged; MUTEX_UNLOCK EPERM if not
owner, out=prev count; MUTEX_KILL EINVAL owner 0 / EPERM not
owner, owner death is NOT auto-tracked; EVENT_SET/RESET/PULSE
out=prev state; MUTEX_READ abandoned -> EOWNERDEAD + zeroed
args; WAIT_ANY/ALL atomic acquire, index set (alert -> index=
count), duplicates and alert-in-objs are legal, EOWNERDEAD still
acquired (owner set, count 1, index set), ETIMEDOUT acquires
nothing (ALL), EINTR possible, timeout absolute ns, U64_MAX =
infinite, count > 64 -> EINVAL.

Fix shape: change `ioc()` type byte 0xb4 -> 0x4e, renumber per
table, EVENT_SET/RESET/PULSE dir IOWR -> IOR, update the pinned
test to the correct column, add count>64 guard in
`wait_objects`. DONE 2026-12-14 in rustytree-gh commit 5dc4168
(integration/issue14; cargo test --lib ntsync_backend 4 passed,
struct offsets pinned too). Live proof still requires a host/VM
with `/dev/ntsync` — container cannot provide it, none claimed.

## Verified: the `ntsync` crate (only dedicated crate found)

Searches (crates.io/lib.rs/docs.rs phrasings) found exactly one
dedicated Rust ntsync ioctl crate; no ntsync-specific surface
found in nix/rustix/linux-raw-sys/libc (nix provides only the
generic ioctl macros the crate builds on — absence here is
"not found in search", not proof none exists).

- Exists: `ntsync` on crates.io/lib.rs/docs.rs. 6 releases,
  latest 0.4.0 (2025-10-24; 0.1.4 2025-09-20, so a young,
  fast-moving, then-quiet crate — no release in >1 year as of
  this card). Rust 2024 edition (workspace is edition 2021),
  ~876 lines, deps pull ~68K SLoC (lib.rs estimate; nix,
  derive_new, log seen in source).
- License: **LGPL-3.0-only** vs workspace MIT OR Apache-2.0.
  Dynamic-link/relink obligations are a real cost for a
  statically-linked Rust binary; not compatible with keeping
  the backend license-clean by default.
- API surface: `NtSync` (device instance) with create event /
  mutex (feature `mutex`) / semaphore (feature `semaphore`),
  `wait_any`/`wait_all`, `Event` set/reset/pulse/read/delete,
  `Mutex` unlock/kill/read/delete, `Semaphore` release/read/
  delete, `OwnerId`, `NtSyncFlags`, simple `Error` enum.
  Coverage nominally spans all 14 ioctls. Default feature set
  and repository/author/downloads: not verified from fetched
  pages; not needed given the blockers below.
- Correct in crate: wait nr 0x82/0x83 with a named magic
  constant (source comment shows `_IOWR('N',0x82,...)`),
  WaitArgs field order matches uAPI. It would have caught the
  backend's numbering error — as a cross-check reference only.

### Why reject (verified from docs.rs API + wait.rs source)

1. Semaphore create forces count == max (docs: "count that is
   the same as the maximum") — NT needs initial < max.
2. Mutex create is unowned-only — NT needs initial-owner create;
   unlock returns `()` — NT needs previous count.
3. `wait_any/all(HashSet<EventSources>, Option<SystemTime>, ...)`
   loses caller order (NT wait-any index must map to the
   caller's handle array) and bans duplicates the kernel and NT
   both allow.
4. Timeout bug: `duration_since(UNIX_EPOCH).as_secs()` passed
   where kernel wants absolute **nanoseconds** — finite waits
   effectively expire immediately. No monotonic/relative shape.
5. Wait fd array built as `Vec<u64>`; kernel reads an array of
   32-bit fds — element 2+ reads as 0/garbage. Multi-object
   wait is broken as written.
6. `wait_any` returns `index: args.count` instead of
   `args.index` on success.
7. EOWNERDEAD mapped to plain `Err(OwnerDead)` — acquired
   index/ownership lost; NT needs STATUS_ABANDONED_WAIT_0+index.
   EINTR not retried (wait_all does not even map it).
8. Objects are Clone (Mutex also Copy) raw-fd wrappers with
   `delete()` invalidating all copies — fights ObjectManager
   refcounting; fd lifetime would be a second authority.
9. No fallback, no strict mode, no NTSTATUS mapping, no
   probe/selection record — wrapping it still leaves all of
   `ntsync_backend.rs` to write, plus an LGPL dependency.

## Fallback honesty (keep, do not regress)

- No device -> eventfd (events) / dispatcher table (mutant,
  semaphore), reason named in `selection()`; strict mode
  refuses rather than downgrade. Never claim an ioctl ran
  without the device; never expose the backend fd as a Windows
  handle (ob handle base stays disjoint from host fds).
- Known backend gaps to state, not hide: alert event always 0
  (no alertable wait), count>64 unguarded, event prev-state
  discarded, probe does not validate the opened node answers
  ntsync ioctls, created-fd CLOEXEC unverified (no device),
  pulse on eventfd is set+drain approximation (labelled in code).

## Sources

- https://docs.kernel.org/userspace-api/ntsync.html (uAPI semantics, structs)
- https://mirrors.hust.edu.cn/git/linux-next.git/tree/include/uapi/linux/ntsync.h?h=fs-current&id=88819619688c5cc76dc38f65003898200ddd590a (header: type 'N', nr/dir table, MAX 64)
- https://lib.rs/crates/ntsync (releases, LGPL-3.0-only, Rust 2024, size/deps)
- https://docs.rs/ntsync/latest/ntsync/ (+ struct.NtSync/Event/Mutex/Semaphore pages: API, count==max, unowned-only)
- https://docs.rs/ntsync/latest/src/ntsync/wait.rs.html (HashSet wait, as_secs timeout, Vec<u64> ids, index bug, nr 0x82/0x83)
- Local: rustytree-gh/src/ntsync_backend.rs, src/ob.rs (read; 4 tests run, container has no /dev/ntsync)

## Update 2026-12-14 lane D: IOCP + timer bridge (container)

- Ioctl fix re-verified, not re-applied: commit 5dc4168 already
  carries all 14 correct encodings + pinned test + count>64
  guard; `cargo test --lib` 85/85 includes ntsync_backend 4/4.
  Container still has no /dev/ntsync, /dev/kvm, /dev/vhost-vsock
  (checked): live ioctl proof remains impossible here, none
  claimed. Highest blocker unchanged: host/VM with /dev/ntsync.
- Timer: already landed 449dd1b (due/period/manual-vs-sync,
  APC refused, table sole authority, timer_tests 2/2). No
  timerfd: deadline is FILETIME table state refreshed on
  wait/query, so no second clock authority to diverge.
- IOCP: implemented ab025c2. ntsync has no completion-port
  object, so nanokrnl queue is sole authority (timer shape).
  ObjectType::IoCompletion (type name "IoCompletion", access
  0x3 = QUERY|MODIFY_STATE) in ObjectManager; queue + condvar
  + per-port eventfd doorbell in src/iocp.rs. Doorbell is
  knock-only fallback wakeup (draining it loses no packet,
  tested), deliberately NOT in Object backend_fd slot (that
  slot means ntsync fd; eventfd there would get ntsync ioctls
  on a device host). On a /dev/ntsync host the slot would
  pulse a manual-reset ntsync event -- NOT implemented, NOT
  claimed, no device to prove against.
  Handlers complete + tested: NtCreateIoCompletion,
  NtOpenIoCompletion (typed named open), NtSetIoCompletion,
  NtRemoveIoCompletion, NtRemoveIoCompletionEx (batch,
  FILE_IO_COMPLETION_INFORMATION 32B entries), NtQueryIoCompletion
  (class 0 depth). Honest refusals/bounds: alertable remove ->
  NOT_IMPLEMENTED (no APC queue), queue cap 65536 ->
  INSUFFICIENT_RESOURCES, concurrency recorded not gated
  (kernel32 threadpool throttling would duplicate authority),
  wait-on-port signaled iff queue non-empty and never dequeues.
  Tests: iocp 3/3, sud::iocp_tests 1/1, lib 85/85.
- UNPROVEN / open: (1) SSN dispatch arms absent on purpose --
  numbers must be read from genuine 19045 ntdll stubs, no
  winroot in container, web syscall table values not
  extractable; guessing misroutes another syscall. Handlers
  are reachable only from tests until then. (2) No file-handle
  association (CreateIoCompletionPort file binding /
  NtSetInformationFile completion class) -- packets only via
  NtSetIoCompletion; overlapped file I/O posting into the port
  is the next piece, NK/io.rs territory. (3) Cross-instance /
  cross-process port sharing, ALPC, file/section objects stay
  NK object manager, unchanged. (4) Live ntsync ioctl + epoll
  waiter over doorbell+ntsync fds: needs device host.
