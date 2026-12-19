# Longene → RustyTree existing-system map (Issue #14, 2026-12-13)

Relevance: Longene put NT object/handle/syscall semantics in a Linux
kernel module; RustyTree answers SUD traps in userspace NanoKernel.
Pattern only (GPL-2.0-or-later, mixed ReactOS/Wine provenance).
No code copied, no duplicate subsystem created. Every Longene piece
maps onto an existing RustyTree owner below; gaps are extensions of
that owner, never a second system.

Source verified: tsuibin/longene mirror HEAD c4b7ddf (2013-02-28,
Longene 0.3.2, module/ + wine-1.0-longene/ + linux-2.6.34 diff);
SourceForge project page GPLv2; LWN 0.2.4 announcement.
1.0-rc2 source unverified. tvly absent in container.

## Object (module/include/object.h, ob/)
Longene: object_ops vtable (get_fd/map_access/lookup_name/
close_handle/destroy/signaled/satisfied/signal/security) + NT type
callbacks; header pointer-count vs handle-count; 37-bucket directory
namespace, symlinks, device map, parse-remaining-name.
Existing owner: rustytree-gh src/ob.rs (987 lines, integration/issue14
f3175de): ObjectType (Directory/SymbolicLink/Mutant/Event/Semaphore/
Timer/Section/File/Key/Device/Driver/Window/Dc/Process/Thread/Type),
valid_access masks, grant_access, ObjectData per type, one
ObjectManager handle table, create_or_open identity, per-handle
granted access, RootDirectory-relative names, symlink target on link
object, one owned backend fd per Object closed on last Arc drop.
Gap (extend ob.rs, do not duplicate): type-ops registry
(signaled/satisfied/signal per type instead of match arms),
generation-tagged handles (Longene lacks this too — anti-pattern),
DACL parsing, NtQueryObject. NTSYNC stays substrate under ob
(src/ntsync_backend.rs), not a second object universe.

## Handle (module/include/handle.h)
Longene: 3-level table, entry flags in low pointer bits, kernel
handles top-bit, CID table, side handle_info (object + Unix fd),
pseudo-handles, ref-by-handle + ops type check. No generation.
Existing owner: ob.rs handle table (same table, f3175de identity:
named create STATUS_OBJECT_NAME_EXISTS, NtOpen* typed/access-checked,
NtDuplicateObject same-process, cross-process NOT_IMPLEMENTED honest).
Gap: generation counter on reuse, protect-from-close/inheritable
entry flags, CID for process/thread ids.

## Registry (module/reg/reg.c)
Longene: keys are Ob objects, generic access mapping, root/system/
user roots, change notify via event object, Wine text persistence;
parse/security/query-name callbacks NULL FIXME.
Existing owners: src/reg.rs (1213) create/open/set/query/enumerate/
delete + Nt* entry points; src/hive.rs (767) regf parse;
src/reg_hive.rs (553) mount/overlay journal/replay; heart truth via
norn-fix/heart_registry_sync.py (allowlist, epoch-bound).
Gap: NtNotifyChangeKey (Longene notify-by-event shape: key object
holds watcher event list, set on mutation — implement in reg.rs on
ob Key objects, no new registry), key security descriptor.

## Thread (module/ps/thread.c, include/thread.h)
Longene: fused w32thread (msg queue/last-error/desktop/token) +
ethread/kthread (dispatcher header, wait blocks, APC queues, TEB);
patched-kernel task_struct hooks; fixed 32-bit TEB 0x7FFDE000.
Existing owners: src/teb.rs (1214) TEB; src/win32k.rs thread state/
message queue; src/sud.rs dispatch NtCreateThread/NtTerminateThread/
NtQueryInformationThread currently STATUS_NOT_IMPLEMENTED (lines
2475-2485); Wine membrane threads are real Linux threads.
Gap: implement those three in sud.rs over win32k thread table +
ob Thread objects (no ethread clone, no fixed TEB). APC queue shape
from Longene ke/ maps to existing SUD callback stack (sud.rs
thread-local redirect, LIFO).

## Rundown (ke/ APC + exit paths)
Longene: asymmetric teardown (leak-on-unload anti-pattern);
task exit/execve/fork notifications via ops table.
Existing: ntshim_gen.rs Ex* RundownProtection shims are generated
stubs (shim_fn!, no semantics); ob.rs Drop closes backend fd on last
Arc; proxy_manager_destroy / apartment disconnect in Wine combase.
Gap: real rundown counter in ob.rs Object (acquire/release/wait,
waiters woken on zero + closing flag) backing the Ex* shims;
thread/process rundown = ob Thread/Process object closing state,
not a new rundown subsystem.

## Service inventory (w32init.c init order → existing owners)
Longene w32init order: root dir → binfmt → handle tables → Ob →
symlinks → IO → directories → named pipes → CID → process →
sections → sync types → registry → task ops → msg/desktop/
winstation/atoms/async/completion/console/clipboard/pipes/serial/
snapshot/timer → timer thread. IDT 0x2E gate rejected (SUD instead).
Existing service owners, no duplicates:
- Syscall dispatch: src/sud.rs NT_TABLE + minimal_dispatch.rs
  (rustytree/) — Longene w32syscall -ENOSYS stubs rejected, NTSTATUS
  shape required.
- Sync: src/ntsync_backend.rs + norn-fix/ntsync_event.py.
- Registry/COM/services truth: heart (Tiny10) + heart_registry_sync;
  membrane Wine services.exe (RpcSs/SamSs/UserManager RUNNING,
  sihost fd6b unpublished 80004001).
- NK supervision: nk_adapter.rs / nk_puppeteer.rs / norn-fix
  nk_supervisory.py + nk_live_com2.py (3-frame COM2 live).
- Norn doors/cache: norn-fix/norn_fix.py, membraned.py; learn
  routing only, never handle validity/access/signaled state;
  invalidation at unlink/close/notify points.
- Window/desktop: src/win32k.rs + Wine membrane Explorer
  (tray 166x52 vis=0 distinct=1, pixels not passed).
- Init order steal: handle table → object types → namespace/
  symlinks → CID → process/thread → sync → registry → session/
  window → timers, for NanoKernel startup in userspace.

## Anti-patterns rejected
Kernel-module/IDT placement, -ENOSYS returns, NULL security/parse
callbacks, fixed TEB, asymmetric teardown, generation-less handles,
transliterated GPL structs (re-derive from NT semantics).
