# Pattern card: mainline ntsync surface vs NT IOCP/timer/keyed-event (2026-12-14)

Relevance: RustyTree membrane sync — what `/dev/ntsync` can own,
what must stay nanokrnl/wineserver-shaped, and where duplicate
authority would creep in. Builds on NTSYNC-IOCTL-CRATE.md (14
encodings fixed, rustytree-gh 5dc4168), WINESERVER-SPLIT-
NTSYNC-OWNERSHIP.md (mirror/multi-wait/kill_mutant fix list),
MENGER-NTSYNC-BRIDGE.md (one owner per object). Container only;
no `/dev/ntsync` here (kernel 7.0.0-56-generic), **no live ioctl
claimed**. Wine fork read as reference only, no code copied.

## Mainline surface: exactly 3 primitives, 14 ioctls

docs.kernel.org/userspace-api/ntsync: "exposes three types of
synchronization primitives: semaphores, mutexes, and events."
CREATE_SEM/MUTEX/EVENT, SEM_RELEASE, MUTEX_UNLOCK/KILL,
EVENT_SET/RESET/PULSE, SEM/MUTEX/EVENT_READ, WAIT_ANY/WAIT_ALL
(atomic acquire, max 64, alert fd slot). That is the whole
surface. There is **no** timer, no IoCompletion queue, no keyed
event, no APC, no waitable-object-with-payload of any kind.
WAIT_ANY/ALL acquire *state*, they cannot deliver a packet
{key, value, status, information}. Any design that routes IOCP
or timers "through ntsync" is inventing a kernel object that
does not exist; the honest shapes are below.

## Gap table (verified by reading, 2026-12-14)

| NT need | ntsync | Wine fork (authority) | rustytree-gh now |
|---|---|---|---|
| Event/mutant/semaphore + wait any/all | yes, 14 ioctls | inproc_sync fd, server identity only | backend + table fallback; multi-wait still table poll (prior card #2) |
| IoCompletion: NtCreate/Open/Set/SetEx/Remove/RemoveExIoCompletion | **no** | server/completion.c (636 lines): queue + wait_queue in wineserver; sync.c all SERVER_START_REQ | **absent**: no ObjectType, no SSN, no handler; unknown SSN -> STATUS_NOT_IMPLEMENTED (honest) |
| Waitable timer: NtCreate/Open/Set/Cancel/QueryTimer, NtSetTimerEx | **no** | server/timer.c (262): server timeout + internal sync object; sync.c all server reqs | Create/Set/Cancel existed but **fake**: Set ignored due/period/APC and signaled instantly, Create ignored type/name/access, acquire never auto-reset. Fixed this lane (below). Query/Open/SetEx still absent -> NOT_IMPLEMENTED |
| Keyed event: NtCreate/Open/WaitFor/ReleaseKeyedEvent (SRW/condvar substrate) | **no** (alert fd is not this) | server select op SELECT_KEYED_EVENT_WAIT/RELEASE; loader.c creates the process keyed event at startup | **absent** -> NOT_IMPLEMENTED. Genuine ntdll SRW/condition-variable slow paths will hit this |
| Threadpool TpAllocIoCompletion/Timer/Wait/Work | no (user-mode ntdll) | dlls/ntdll/threadpool.c (3507) built **on** NtCreateIoCompletion + NtCreateTimer + NtRemoveIoCompletion | no Tp* surface; blocked transitively on IOCP + timer, not on ntsync |
| ALPC completion (WaitCompletionPacket association) | no | server/alpc.c (2768): wake packets bound to handles, fired into completion ports | no ALPC port/completion association; io.rs IRP completion routines are driver-stack only, not IoCompletion packets |
| Alertable wait / APC delivery (STATUS_USER_APC 0xC0, STATUS_ALERTED 0x101) | alert fd slot only | server wait + APC queue | alertable arg ignored in both waits + NtDelayExecution; backend alert always 0 |

NK checkout: not findable in container as a separate tree;
rustytree-gh/src/nk_adapter.rs has no completion/timer surface.
Heart-side genuine objects remain the truth for heart-owned
objects per Menger card; nothing here changes that.

## Ownership rules for the gaps (adopt)

- **IOCP queue lives in nanokrnl, packet state nowhere else.**
  ObjectData::IoCompletion { queue: VecDeque<packet>,
  concurrent: u32 } under the object lock is sole authority,
  exactly wineserver's completion.c shape moved in-process.
  An eventfd may be attached as a *wake doorbell only* (poll
  integration for mixed waits); its counter must never be read
  as queue depth — drain-and-recheck the queue under lock, or
  two authorities diverge the first time a packet is removed
  without a matching eventfd read. Same rule as mirror state
  in the ownership card: doorbell hints, queue decides.
- **Timer state lives in the table; timerfd is optional
  doorbell, same rule.** Deadline/period/signaled in
  ObjectData::Timer (done this lane). A timerfd per timer only
  pays off when waits become fd-poll-based (epoll mixed sets);
  while waits poll at 1ms it is a second state store for zero
  gain. Do not attach one until the wait path is fd-driven,
  and then expiry still re-checks the table deadline.
- **Keyed event lives in nanokrnl** as a key->waiter-queue map
  (server select-op shape). It cannot be emulated with an
  ntsync event per key: keys are guest pointers, unbounded,
  and release must wake exactly the waiter on that key with
  STATUS_SUCCESS vs timeout semantics per waiter.
- **Threadpool is genuine-ntdll user mode** once IOCP + timer
  doors exist; do not reimplement Tp* in the membrane. Its
  timer queue (threadpool.c ABS/REL timers) is why timer
  due-time honesty matters: an instantly-signaling timer makes
  every Tp timer fire immediately.
- **Fallback labelling:** timer/IOCP/keyed-event are
  table-authoritative in *both* backend modes — selection()
  must not imply ntsync covers them. Strict mode
  (RUSTYTREE_NTSYNC=1) governs event/mutant/semaphore only;
  it must not refuse timer/IOCP creation (no kernel object
  exists to be strict about) and must not claim kernel backing
  for them.

## Duplicate-authority risks specific to these gaps

1. Eventfd counter read as IOCP depth / timer expiry (above).
2. Mixed wait set {ntsync event, timer, IOCP-associated file}:
   table poll-loop acquiring the ntsync object without
   WAIT_ANY (prior card #2) gets worse once timers join sets —
   a timer expiring mid-poll must not let the loop consume an
   auto-reset event it then abandons on timeout. Wait-all
   needs check-all-then-acquire-all under one discipline;
   current obj_signaled-then-acquire split is racy across
   objects even table-only.
3. File->IOCP association (NtSetInformationFile
   FileCompletionInformation, absent here) + synchronous
   completion shortcut: packet posted by io.rs completion
   routine AND signaled event on the file object = two
   deliveries for one IRP. Pick packet-only when associated,
   per NT.
4. Heart-owned timer/IOCP mirrored membrane-side: packets and
   expirations are state, never cacheable (Menger rule);
   journal transitions, epoch-check, or route the wait.

## Fixed this lane (rustytree-gh, integration/issue14)

Timer fake-success removed; table is sole authority, labelled
in code. NtCreateTimer validates type (0 notification/manual,
1 synchronization/auto-reset), named create + access via
create_sync_object (NAME_EXISTS, no backend fd). NtSetTimer
honors due time (negative relative / positive absolute
FILETIME / 0 immediate), period (sync timers; manual forces
period 0 + clears signaled, Wine shape), previous-state out,
Resume -> STATUS_TIMER_RESUME_IGNORED (0x40000025), non-null
APC routine -> STATUS_NOT_IMPLEMENTED instead of dropped.
NtCancelTimer disarms + reports prev. Wait acquire auto-resets
sync timers; periodic re-arm coalesces missed periods.
Tests: sud::timer_tests 2/2 (future due not signaled, blocking
wait >=200ms of 300ms due, auto-reset, manual stays signaled,
periodic re-signals, cancel, APC/type rejection);
ntsync_backend 4/4 and object_identity 2/2 still pass.
No live ioctl; container has no device.

## Exact next doors (in order)

1. NtOpenTimer + NtQueryTimer (TimerBasicInformation:
   remaining time + signaled) — small, table-only.
2. IOCP object + NtCreate/Open/Set/RemoveIoCompletion, then
   RemoveEx (batch) + SetEx (reserve handle); condvar wake,
   no eventfd until fd-poll waits exist. Unlocks TpAlloc*
   in genuine ntdll and overlapped-I/O apps.
3. Keyed event (create/open/wait/release) — unlocks genuine
   ntdll SRW/condvar slow paths.
4. Prior-card fix list unchanged and still first for the
   ntsync-backed trio: mirror-as-authority reads, multi-wait
   WAIT_ANY/ALL dispatcher caller, kill_mutant on thread exit.
5. Alertable waits + APC queue (timer APC, NtQueueApcThread)
   — STATUS_USER_APC/ALERTED paths; until then alertable is
   ignored and must stay labelled as such.

Falsifiers: IOCP/timer/keyed-event claimed ntsync-backed ->
defect; eventfd counter served as queue depth -> defect;
timer signals before due -> defect (regression test exists);
Tp* reimplemented membrane-side -> defect.
