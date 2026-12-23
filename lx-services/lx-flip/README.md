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
- `rt_lxcore_drv.c` — guest WDM skeleton: DriverEntry,
  `\Device\lxcore` + `\\.\lxcore` symlink, IOCTL create/query/
  dispatch + reverse-dispatch into same core. Guest agent mailbox
  IOCTLs 0x805 register / 0x806 get-pending / 0x807 complete /
  0x808 unregister; core handler is the mailbox and fails closed
  until an agent registers. Ring send attaches to ivshmem BAR2
  base when mapped; BAR is never mapped in the skeleton, so send
  fails closed NOT_IMPLEMENTED there.

## Membrane label, exact
Ran: Linux lx-flip test 39 checks PASS (dispatch/reverse 18;
ring 21: fwd req=8 reply=8 control2/data5 bad1, rev req=7
reply=7, agent bad4) + agent harness 15 checks PASS (register/
get/complete/unregister x4, 0x900 build 26300, 0x901 pid 7000,
0x902 pointer 640,480, unknown/bad/oversize fail closed, exit
codes 3/4/5/6, bounded idle), mingw driver+core+ring object
compile ok, mingw agent exe PE32+ compile ok (/tmp only).
Did not run: driver load (never, anywhere), ivshmem BAR mapping,
pico provider registration, agent exe in any guest, guest/PC
anything. Window input recorded only, no injection claimed.
LiberNT guest route per code check: in-tree lxcore service-load
driver, PsPicoRegisterProvider, no INF/test-signing in subsystem
tree — PnP/INF/test-signing is a stock Windows gate, not a
LiberNT gap. Remaining: BAR2 mapping in the LiberNT guest, pico
registration, then Mikal go-ahead PC run with driver + agent.
