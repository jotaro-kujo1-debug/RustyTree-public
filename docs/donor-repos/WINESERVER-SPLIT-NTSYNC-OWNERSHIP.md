# Pattern card: wineserver split, NTSYNC/ObjectManager ownership side (2026-12-14)

Scope: sync-object authority only — wineserver vs nanokrnl
ObjectManager vs NTSYNC fd, no duplicate state. This is the
ownership half of the bridge split; membrane/process shape is
the membrane lane's card, not duplicated here. Pattern only,
no Wine code copied (LGPL fork read as reference:
wine-fork/server/inproc_sync.c, server/event.c, server/mutex.c,
dlls/ntdll/unix/sync.c). Container only; no /dev/ntsync, no
live ioctl claimed. Encodings fixed in rustytree-gh 5dc4168
(see NTSYNC-IOCTL-CRATE.md); topology grade in
MENGER-NTSYNC-BRIDGE.md.

## Grade: ADOPT Wine's ownership split, adapted to nanokrnl

A- as the model for who owns what; our current code is B-
against it (two real divergences below). Wine's split is the
proven answer to "server object model + kernel sync backend
without duplicate state," and it maps onto nanokrnl almost
1:1 because our ObjectManager already plays the wineserver
role (identity, handle table, named lookup, refcount) inside
the membrane process instead of a separate server process.

## Wine's split (verified by reading the fork)

- **Wineserver owns identity and lifetime, not state.** The
  server object (`inproc_sync`) holds only {type, fd} plus
  the object header (refcount, handle table entry, named
  lookup). It stores no signaled flag, no count, no owner.
  Create goes through the server (event.c/mutex.c: if the
  ntsync device fd exists, create the inproc object wrapping
  a fresh ntsync fd; the initial owner/count/manual/signaled
  are passed to CREATE_* once and never stored server-side).
- **Kernel ntsync object owns all sync state.** Signaled,
  semaphore count/max, mutex owner/recursion/abandoned live
  only in the ntsync fd. Client ntdll caches {handle -> fd,
  type, access} (refcounted cache, closed flag on NtClose)
  after one `get_inproc_sync_fd` server request that passes
  the fd to the client; after that, wait/set/reset/pulse/
  release/unlock/query are direct ioctls, server not involved.
  Access is checked once at fd-fetch time against the handle.
- **Server keeps only what the kernel cannot know:**
  thread-death abandonment (`abandon_inproc_mutexes(tid)`
  walks the server mutex list issuing MUTEX_KILL — driver
  does not track thread death), internal-event signaling,
  and destroy (close fd at refcount zero). Fallback with no
  device/header: create returns NULL and the classic
  server-side sync objects own state in wineserver instead —
  one authority either way, chosen at create, never both.

## Mapping to RustyTree (adopt)

- **nanokrnl ObjectManager = wineserver role.** Identity,
  handle table, named open, access, refcount, backend-fd
  attach/destroy. It must not be a second state store when a
  backend fd is attached.
- **NTSYNC fd = state authority when attached.** Wait acquire,
  set/reset/pulse, release, unlock, query read the kernel
  (EVENT_READ/SEM_READ/MUTEX_READ), exactly as Wine queries.
  Table `ObjectData` fields become create-time parameters +
  fallback authority only (fd -1: table owns state, labelled;
  eventfd fd deliberately not kept for events so table stays
  sole authority — already done in sud.rs create_sync_object).
- **No fd passing needed** (same process, unlike Wine's
  client/server split) — but the cache lesson applies: resolve
  handle -> {object, fd, type, access} once per operation,
  never re-derive state from a mirror.
- **Thread-death abandon is nanokrnl's job**, mirroring
  wineserver: on thread exit, walk owned mutants, MUTEX_KILL
  each backend fd (and mark table abandoned in fallback).

## Current divergences in rustytree-gh (fix list, not done here)

1. **Mirror state is read as authority on some paths.**
   `mirror_sync_state` copies kernel state into ObjectData
   after backend ops, but nt_set_event/nt_reset_event read
   *previous state* from the mirror instead of the ioctl
   out-param (backend `event_ioctl` discards prev), and
   query/multi-wait table readers can see stale state if any
   path forgets to mirror. Fix shape: return prev from
   set/clear/pulse; treat ObjectData as fallback-only when
   fd attached; query paths read via *_READ ioctls.
2. **Multi-object wait bypasses the kernel.** sud.rs
   nt_wait_for_multiple_objects poll-loops `obj_try_acquire`
   on table state even for ntsync-backed objects;
   `wait_objects` (WAIT_ANY/WAIT_ALL) has no dispatcher
   caller. On a device host that acquires in the table
   without consuming kernel state — duplicate authority,
   auto-reset/semaphore/mutex state diverges. Fix shape:
   all-backend-fd sets go through wait_objects (atomic,
   index/abandoned semantics); mixed sets need an explicit
   rule (heart/table objects journaled per Menger card),
   never silent table acquire of a kernel-owned object.
3. **Abandon on thread death not wired.** `kill_mutant`
   exists in the backend with no dispatcher caller; Wine
   wires it from thread exit. Until wired, an owned mutant
   whose thread dies stays owned in kernel state.
4. Single-object wait already follows the model (kernel
   wait, then mirror for query readers) — keep, minus the
   mirror-as-authority reads in (1).

## Falsifiers

- ObjectData and ntsync fd disagree and a wait/query serves
  ObjectData -> defect.
- Multi-wait acquires a backend-backed object without a
  WAIT_ANY/WAIT_ALL ioctl -> defect.
- Thread exit leaves backend mutant owned (no MUTEX_KILL)
  -> defect.
- Fallback (no device) claiming kernel state, or strict mode
  silently downgrading -> defect (already guarded).
