# lx-flip — guest thinks Linux host is its LXCore

Relevance: LiberNT LX is a pico provider inside an NT kernel
answering Linux syscalls. RustyTree flips direction: guest
NT/LiberNT thinks the Linux host is its LXCore provider, host seat
answers registry/events/objects/create-process, Linux boss
underneath, NK mediator inside the fence. Spec: donors/libernt-lx.md
(interface facts only, no LiberNT GPL code copied; adapt-their-code
rejected, wrapper wins). LiberNT ISO run is primary evidence for
the LX side (Minecraft, Steam, Ubuntu on lxcore, Mesa present);
nothing here cuts that down.

## Pieces
- `rt_lxflip.{h,c}` — shared dispatch core (Linux + mingw + kernel-ish).
  Provider routines table shape {Size, SystemCallDispatch,
  DispatchException, ThreadStart, ThreadExit, ProcessExit}.
  Dispatch numbers 0x800 create / 0x802 query-instance / 0x810-0x814
  reg/event/enum marshal (number,args[6],payload) to real vmci-seat
  service ids 5/70/1/2/3/4/80. Unknown fails closed
  STATUS_NOT_IMPLEMENTED, no fake success.
- Reverse channel seat->guest (symbiosis NT-facing half):
  0x900 NT-only query + 0x901 interop create-process (control
  plane, LXSS Manager/interop shape), 0x902 window input
  configure/close/focus/pointer/key (data plane, lxwin shape).
  Control/data planes separate tables + counters, direction-scoped.
  Guest agent handler registration: one handler, register /
  unregister / registered query; double-register and unregister-
  with-none rejected, reverse with none registered fails closed
  NOT_IMPLEMENTED. Handler length lies rejected.
- `rt_lxring.{h,c}` — transport arm over the existing lx-direct
  ring v2 layout, reused not reinvented: MAGIC "LXDIRECT",
  VERSION 2, header 4096, 64 slots x 256, DATA_MAX 240, SHM
  69632, req/reply + rev-req/rev-reply heads and slot banks,
  slot seq/kind/len/data@16. Guest forward send is an
  `rt_seat_send_fn`; host serve answers forward frames; host
  reverse send + guest reverse serve answer 0x900/0x901/0x902
  through the registered handler. Bad magic/version/ready, stale
  seq, len over DATA_MAX, unknown service/number, short frame:
  fail-closed error reply, counted bad_frames. Oversize payload:
  BUFFER_TOO_SMALL, no frame published, never truncated.
  pod/lx-doorbell rule kept: ring head is truth, doorbell a hint.
- `test_lxflip.c` — membrane test. First phase dispatch core vs
  labelled in-process stubs. Ring phase: host thread + guest-agent
  thread serving real ring frames in a shared buffer; seat and
  guest semantics at both ends are still labelled stubs with
  minimal in-memory state, transport round-trip is real.
- `rt_lxmailbox.h` — mailbox wire shape shared verbatim by
  driver skeleton and agent exe: function codes 0x805 register /
  0x806 get-pending / 0x807 complete / 0x808 unregister,
  rt_dispatch_req/resp payload 512.
- `rt_lxagent.{h,c}` — guest agent exe, real guest-side speaker
  for the reverse mailbox. Portable core: register -> bounded
  poll get-pending -> answer 0x900 NT query (build provider) /
  0x901 interop create (spawn provider, real pid or fail closed,
  no fake pid) / 0x902 window input (validate + record, no input
  injection claimed) -> complete -> unregister on every exit
  path. Unknown number/query, bad window type, embedded-NUL or
  oversize path, missing provider: fail closed. Exact exit codes
  0 ok / 2 open / 3 register / 4 get / 5 complete / 6 unregister /
  7 bad args. Windows main opens `\\.\lxcore`, DeviceIoControl
  mailbox, providers RtlGetVersion + CreateProcessA,
  --max-requests / --max-idle-polls bounds.
- `test_lxagent.c` — membrane harness: identical agent core vs
  labelled in-process mailbox stub (queue + captured responses,
  build/spawn stub providers). NOT driver, NOT guest.
- `rt_lxbar.{h,c}` — portable BAR selection from a PnP translated
  resource list. QEMU ivshmem facts: BAR0 256-byte registers,
  BAR1 MSI-X (doorbell only), BAR2 shared memory. Candidate =
  read/write memory resource, page-aligned nonzero start, length
  at least ring size (69632); exactly one must remain, zero or
  ambiguous fails closed, never guess largest. MemoryLarge
  length scales decoded (40/48/64). `test_lxbar.c`: 17 checks.
- `rt_lxcore_drv.c` — guest WDM driver: DriverEntry control device
  `\Device\lxcore` + `\\.\lxcore` symlink, IOCTL create/query/
  dispatch + reverse-dispatch into same core, guest agent mailbox
  IOCTLs 0x805 register / 0x806 get-pending / 0x807 complete /
  0x808 unregister, core handler fails closed until an agent
  registers. PnP: AddDevice attaches one FDO to the ivshmem PDO
  (second device rejected), IRP_MN_START_DEVICE forwards down,
  then `rt_lxbar_select` + MmMapIoSpace maps the ring window at
  BAR2 offset 0 (MmNonCached, ring size only, published last);
  stop/surprise-remove/remove unmap (global cleared first, ring
  zeroed). No PnP start (legacy service-load): control device +
  mailbox only, ring send fails closed NOT_IMPLEMENTED.
- `rt_lxcore.inf` + `check_inf.py` — PnP INF matching
  `PCI\VEN_1AF4&DEV_1110` (QEMU ivshmem), System class
  `{4d36e97d-e325-11ce-bfc1-08002be10318}` (no narrower class fits
  a shared-memory seat device), NTamd64 models, CopyFiles
  `rt_lxcore.sys` to dirid 12, AddService `rt_lxcore` flag 2
  (SPSVCINST_ASSOCSERVICE, the one function driver),
  ServiceType 1 / StartType 3 demand / ErrorControl 1,
  ServiceBinary `%12%\rt_lxcore.sys`. Driver code names no
  service and no device-interface GUID and reads no parameters
  (`reg_path` unused), so INF defines the service/binary name
  and carries no AddReg and no invented GUID. CatalogFile
  `rt_lxcore.cat` is named but NOT generated/signed here.
  Checker (wired into build.sh) parses the INF and asserts
  VEN/DEV, service==binary stem, referenced sections exist,
  CopyFiles source in SourceDisksFiles, tokens defined, no
  placeholders: 43/43 PASS. Text validation only, not InfVerif.
- Linked `rt_lxcore.sys` (build.sh, mingw, `/tmp` only, never
  committed): the four driver objects link `-nostdlib -shared`,
  native subsystem, `--entry DriverEntry`, no exports, OS/
  subsystem version 6.1, DYNAMIC_BASE/NX/HIGH_ENTROPY_VA,
  imports only from mingw `libntoskrnl.a`/`libhal.a`
  (`___chkstk_ms` static from libgcc). `check_sys.py` (wired
  into build.sh) parses the PE and asserts machine x86-64,
  PE32+, subsystem 1, entry RVA == DriverEntry symbol, no
  exports, no security directory (unsigned), no W+X section,
  and the exact import set: `ntoskrnl.exe` 18 symbols
  (Io/Ke/Mm/Po/Rtl calls + memcpy/memset), `HAL.dll` 1
  (KeStallExecutionProcessor), nothing else: 45/45 PASS.
  Image has no absolute relocations (RIP-relative + RVA
  tables; RELOCS_STRIPPED clear), so the reloc directory is
  empty. Linked in container only: never loaded anywhere, no
  catalog, no signature, no guest PnP start.

## Test-signing gate (stock guest)
INF alone does not make the driver ready to test. A stock
Windows guest loads only production-signed kernel drivers;
this package has no catalog and no signature. Gate, in order:
(1) build/link `rt_lxcore.sys` — DONE in container (mingw link
to /tmp, check_sys 45/45, unsigned, never loaded), (2) generate catalog over
INF+SYS and self-sign it with a test certificate, (3) guest
with TESTSIGNING enabled and that certificate trusted — which
requires Secure Boot disabled (Microsoft: TESTSIGNING requires
disabling Secure Boot; preproduction WHQL signing is the
Secure-Boot-on alternative and is not available here),
(4) install INF, PnP-start on the ivshmem PDO, prove BAR2 map
+ ring round-trip in that guest. LiberNT service-load route
skips PnP/signing shape but has no BAR, so ring send stays
fail-closed there. Driver ready-to-test bar stays: membrane/
Actions proof + guest PnP start proven. Not met. Driver is
NOT ready for Mikal to test yet.

## Membrane label, exact
Ran: Linux lx-flip test 39 checks PASS (dispatch/reverse 18;
ring 21: fwd req=8 reply=8 control2/data5 bad1, rev req=7
reply=7, agent bad4) + agent harness 15 checks PASS (register/
get/complete/unregister x4, 0x900 build 26300, 0x901 pid 7000,
0x902 pointer 640,480, unknown/bad/oversize fail closed, exit
codes 3/4/5/6, bounded idle) + BAR selection 17 checks PASS
(doorbell/plain shapes pick BAR2, exact/under ring size, regs
only, ambiguous two-large, ro/wo/unaligned/zero excluded,
MemoryLarge 40/48/64 decode, null/empty invalid), mingw
driver+core+ring+bar object compile ok (-Werror clean), mingw
link rt_lxcore.sys to /tmp ok + check_sys 45/45 PASS (PE32+
x86-64, native subsystem, entry DriverEntry RVA 0x1b50,
imports 19: ntoskrnl.exe 18 + HAL.dll 1, no exports, unsigned),
mingw agent exe PE32+ compile ok (/tmp only).
INF checker 43/43 PASS (container text validation only).
Did not run: driver load (never, anywhere), PnP start in a guest,
actual ivshmem BAR mapping, catalog generation/signing, pico
provider registration, agent exe in any guest, guest/PC
anything. Window input recorded only, no injection claimed.
Sources: QEMU ivshmem-spec (BAR0 regs/BAR1 MSI-X/BAR2 shared,
1af4:1110); Microsoft Learn INF AddService directive (flag 2 =
function driver, exactly one associated service, ServiceType/
StartType/ErrorControl/ServiceBinary required), INF sections
(Version/Manufacturer/Models/DDInstall/DDInstall.Services,
SourceDisksNames/Files, DestinationDirs dirid 12 = drivers),
System class GUID, preproduction/TESTSIGNING + Secure Boot.
Remaining: test-signed catalog + TESTSIGNING guest
PnP start proof (LiberNT service-load route has no BAR), pico
registration, then Mikal go-ahead PC run with driver + agent.
Driver is NOT ready for Mikal to test yet: .sys linked and INF
validated in container only, unsigned, no catalog, no guest
PnP start proven. Not fully built.
