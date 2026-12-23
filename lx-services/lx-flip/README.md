# lx-flip — guest thinks Linux host is its LXCore

Relevance: LiberNT LX is a pico provider inside an NT kernel
answering Linux syscalls. RustyTree flips direction: guest
NT/LiberNT thinks the Linux host is its LXCore provider, host seat
answers registry/events/objects/create-process, Linux boss
underneath, NK mediator inside the fence. Spec: donors/libernt-lx.md
(interface facts only, no LiberNT GPL code copied; adapt-their-code
rejected, wrapper wins).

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
  Unknown either direction, or no guest handler registered:
  fail closed STATUS_NOT_IMPLEMENTED. Handler length lies rejected.
- `test_lxflip.c` — membrane test vs in-process seat **stub** +
  guest **stub** (labelled stubs, minimal in-memory semantics,
  real service ids).
- `rt_lxcore_drv.c` — guest WDM skeleton: DriverEntry,
  `\Device\lxcore` + `\\.\lxcore` symlink, IOCTL create/query/
  dispatch + reverse-dispatch into same core. ivshmem BAR mapping
  is a named stub returning NOT_IMPLEMENTED; no guest handler
  registered in skeleton, reverse fails closed there.

## Membrane label, exact
Ran: Linux test 18 checks PASS (fwd 9 dispatches control2/data6/
unknown1; rev 6 control2/data2/unknown1), mingw driver object
compile ok.
Did not run: driver load (never, anywhere), ivshmem ring transport,
pico provider registration, guest agent, guest/PC anything.
Remaining gap to guest load: PnP AddDevice + START_DEVICE BAR
resource parse, INF + test-signing (Secure Boot off shape), ring
slot/doorbell transport replacing stub, then Mikal go-ahead PC run.
Stock Windows gate: one pico provider, core-driver/signing gate;
LiberNT guest provider seat open per pico.h shape.
