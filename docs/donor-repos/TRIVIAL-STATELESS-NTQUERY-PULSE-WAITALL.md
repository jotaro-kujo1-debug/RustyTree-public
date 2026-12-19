# Plan: trivial/stateless NtQuery, Pulse, WaitAll (2026-12-14)

Relevance: which membrane doors Norns may answer from cache,
which must execute live every time. Builds on
NTSYNC-IOCP-TIMER-GAPS.md. Container only, no `/dev/ntsync`,
no live ioctl claimed.

## Classification rule

Cacheable iff answer is a pure function of (epoch, dep hash,
launch binding) and serving it mutates nothing and grants no
ownership. Everything else executes live; Norns cache the
*route*, never the result.

## Trivial stateless NtQuery (cacheable per epoch/dep)

| Door | Why stateless | Caveat |
|---|---|---|
| NtQueryInformationProcess ProcessCookie (36) | per-process constant | bind to launch_id, never share across launches |
| NtQueryVirtualMemory MemoryImageInformation (6) | loaded-image table fixed after load | invalidate on new module load (epoch bump) |
| NtQueryObject type/name info for known types | type table constant | handle-specific name is not stateless |
| NtQuerySystemInformation static classes (e.g. policy zeros, processor count shape) | boot-constant | class-by-class audit; time/memory classes excluded |
| NtQueryInformationThread priority class readback | thread-local constant until set | any NtSet* on that thread invalidates |

Not stateless, never cache the answer:
NtQuerySystemTime (time-varying), NtQueryKey/NtQueryValueKey
(registry = NK/heart truth; served-door ack is the consultation
path), NtQueryInformationFile/Volume (filesystem state),
NtQueryDirectoryFile (enumeration state), NtQueryIoCompletion
(queue state), NtQueryInformationProcess working-set/times.

Plan: tag each NtQuery handler `stateless(epoch,dep)` or `live`
in sud.rs dispatch table; Norn cache entries keyed
(door, class, epoch, dep, launch) only for tagged doors;
untagged defaults live (fail closed). Test: same query twice
across epoch bump must miss; registry query must never hit.

## Pulse (NtPulseEvent)

- Semantics: atomically set then reset; wakes waiters blocked
  *at that moment* only; a later waiter sees unsignaled.
  Latching it (set without reset) or waking future waiters is
  the classic fake.
- ntsync: EVENT_PULSE ioctl exists — backend `pulse_event`
  already wired. Table fallback must implement pulse under the
  object lock: snapshot waiter list, wake exactly those,
  leave signaled=false. No eventfd counter as pulse memory
  (doorbell-hints rule).
- Never cached, never coalesced: two pulses are two wake
  generations. Norn records route/count only.
- Tests: waiter blocked before pulse wakes; waiter arriving
  after pulse blocks; manual-reset vs auto-reset pulse both
  end unsignaled; pulse with no waiters is a no-op success.

## WaitAll (NtWaitForMultipleObjects, WaitAll=TRUE)

- Semantics: atomic acquire of the whole set or none; partial
  acquire on timeout/abandon is a correctness bug (deadlock +
  ownership leak), especially mutants.
- ntsync: WAIT_ALL ioctl does atomic acquire (max 64) —
  backend `wait_objects(wait_all=true)` exists. Table fallback
  poll must not acquire incrementally: check-all-under-lock,
  acquire-all-under-lock, else release nothing and keep
  waiting. Current multi-wait table poll is the risk site.
- PI: aggregate registration already boosts every owner
  (sud.rs PiWaitGuard); keep, and clear on every exit path.
- Abandoned mutant in set: WAIT_ABANDONED + index semantics
  with WaitAll — verify against genuine behaviour before
  claiming; do not guess the index rule.
- Never cached: ownership result is authority. Duplicate
  handles in set, count 0 / >64, alertable flag: validate
  before blocking, honest STATUS_INVALID_PARAMETER /
  NOT_IMPLEMENTED for alertable until APC exists.
- Tests: two mutants, one held — WaitAll times out owning
  neither; both free — acquires both; auto-reset event in set
  consumed exactly once; timeout releases nothing it did not
  own before the wait.

## Order of work

1. Tag stateless NtQuery handlers + cache-key gate (small).
2. Table-fallback pulse waiter-generation fix + tests.
3. Table-fallback WaitAll check-all/acquire-all + tests.
4. Live `/dev/ntsync` verification only on a host that has it;
   container results stay labelled fallback.
