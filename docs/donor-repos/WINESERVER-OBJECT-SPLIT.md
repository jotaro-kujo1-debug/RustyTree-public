# Pattern card: splitting the wineserver object model (2026-12-14)

Relevance: RustyTree membrane (Wine fork, genuine DLLs native on
Linux/Wayland) + NK/Tiny10 heart truth + NanoKernel arms.
Question: which objects stay in wineserver, which move to
nanokrnl/NK/NTSYNC, without duplicating authority.
Pattern/grade only, no code copied. Container only; no Mikal PC.
Builds on MENGER-NTSYNC-BRIDGE.md (sync topology, one owner per
object, capability IDs) and REAFUSE_NK_NTSYNC_NANOKRNL.md
(broker arms); this card grades only the wineserver split.
Live evidence: WNF store moved in-process -> wineserver
(commit 3299393) fixed HamConnect c0000034 cross-process;
token AuthenticationId moved into wineserver token same commit.

## Grade: ADOPT split by authority, REJECT split by object type

B+ if the cut is "who is the one authoritative owner of this
mutable state"; F if the cut is "sync objects go here, handles
go there" — that creates two handle tables and two mutex/event
authorities, the exact failure Menger card forbids. Wineserver
today is accidentally the membrane's ObjectManager: process/
thread objects, handle table, named objects, tokens, sync
objects, registry, window/desktop state, WNF now. Splitting it
is really deciding, per state, membrane-local truth vs
heart truth vs kernel-backend truth.

## Stay in wineserver (membrane-local authority)

- Process/thread lifecycle, handle table, object refcounts for
  membrane processes. One handle table, existing ob.rs
  ObjectManager is the same authority seen from nanokrnl side;
  no second table in nanokrnl. Handles are membrane-local
  names; only broker capability IDs cross to heart.
- Named-object namespace for membrane-only objects
  (events/mutexes/sections with no heart counterpart), WNF
  state store (3299393 proves the shape: publish/query/create
  server-backed, unpublished = NOT_FOUND, no invented state).
- Token objects for membrane processes, incl. AuthenticationId
  / logon-session allocation (3299393): membrane session truth,
  allocated once, shared by process tokens. Heart tokens are a
  different authority; pairing is by broker identity mapping,
  never by copying a token object across.
- Window/desktop/input state that is presentation-local
  (HWND -> Wayland surface mapping). Heart owns shell truth
  (Explorer/sihost services), membrane owns pixels/latency.

## Move / delegate

- Sync wait/acquire mechanics -> NTSYNC backend under the NT
  object layer where /dev/ntsync exists: wineserver/ob.rs keeps
  identity, naming, security, refcount; ntsync fd is the wait
  engine, not a second object. Linux fds are backend plumbing,
  never Windows handles, never cross to heart. Absent device =
  wineserver wait fallback, labelled, same object identity.
- Heart-truth state -> NK/Tiny10 via broker: registry hives
  (genuine, COW overlay writes), COM/service registration
  truth, driver/activation/identity. Membrane caches shape
  (Norn DoorCache, exact-hash epoch), heart answer wins on
  mismatch, demote + shadow re-verify.
- Shared/cross-boundary objects -> broker capability slots
  (Menger card): owner_side named in descriptor, journal before
  signal, epoch bump on ownership flip = rescind + re-offer.

## Bridge risks (the actual grade criteria)

1. Handle identity: same numeric handle in membrane, heart,
   and ntsync fd space are three unrelated namespaces. Any
   code passing a raw HANDLE/fd across a boundary is a defect;
   capability ID + epoch + rights is the only crossing form.
2. Security/token: wineserver token (AuthId, logon SID) vs
   heart token vs Linux uid. Impersonation across the bridge
   must be broker-mediated with explicit rights; a cached
   "is admin / is SYSTEM" bit is never authority (never-guess
   door: identity/permission/consent).
3. Sync ownership: abandoned-mutex, auto-reset event consume,
   wait-all atomicity are owner-side truth. Mirror state
   (ob.rs mirror_sync_state) is query cache only; waits acquire
   through owner (ntsync WAIT_ANY/ALL membrane-side, brokered
   heart wait heart-side). Duplicate signal state = split-brain
   wakeups, the WNF in-process store bug in sync form.
4. Epoch: wineserver restart, heart reboot, DLL hash change,
   ownership flip all bump epoch; cached answers/handles from
   old epoch are hard misses, not stale hits. WNF names,
   registered COM class objects (rpcss table), and Norn cache
   entries all need the same epoch discipline — stale OXID
   800706ba in sihost runs is this failure already observed.
5. Strings stub boundary: membrane stubs at the stub point hide
   VM entry/exit; object split must not leak which side served
   a wait/handle op into app-visible timing/semantics beyond
   documented NT behavior. Projection fallback stays for
   timing/semantic-bail apps.

## Falsifiers

- Two places can signal/reset the same event -> defect.
- A wait succeeds from mirror/cache without owner acquire ->
  defect.
- Raw HANDLE, fd, OXID, or token crosses boundary -> defect.
- Cached answer served after epoch bump / hash change -> defect.
- Claiming ntsync path proven without /dev/ntsync -> defect;
  container has none, prep only.

## Next exact door

sihost fd6b publish (shell-services214): ShellServiceHost
{6b3b8d23} is runtime-registered, no LocalServer32 in genuine
hive; rpcss registration table is membrane COM authority and
its stale-entry epoch handling is the live test of risk 4.
