# NT adapter — guest oracle arm (extracted core, graded)

Source design was pasted external-AI text (relayed data, graded
2026-12-21). Verdict per claim, checked against Wine 12.0-rc2
in-tree (`~/workspace/wine12-work/wine-12.0-rc2`):

## Grade

- **"NT kernel is the server, adapter is a thin decoder" — core
  holds, scope wrong.** A guest process translating requests into
  real NT calls is exactly our oracle/arm shape. But it cannot
  replace wineserver for Wine clients (below).
- **"20-min version, handshake + one registry read" — fails.**
  Wine server protocol (`server/protocol.def`): **310 @REQ
  requests**, `SERVER_PROTOCOL_VERSION 998`. First contact is not
  a request at all: server sends the thread's request-pipe fd plus
  version over the fd socket via **SCM_RIGHTS** (`dlls/ntdll/unix/
  server.c` wine_server_receive_fd, version check, then
  `init_first_thread` with reply_fd/wait_fd passed as fds).
  Requests carry fixed struct (max 16 ints) + variable data
  (`request_size`/`reply_size` in request_header; 227 @REPLY/
  @VARARGS markers), replies on a per-thread pipe, wakeups on a
  wait fifo, fd passing both ways (424 handle-typed fields).
  Process/thread init, atoms, windows, queues, tokens, security
  descriptors, debug events — all server state. A TCP byte pipe
  cannot carry SCM_RIGHTS, reply pipes, or wait fds. regedit
  would die at version/fd handshake before any registry request;
  the pasted case IDs (0x12 CreateKey etc.) are invented — real
  order is protocol.def sequence (create_key is request ~#200+,
  select/create_event likewise), with struct layouts, not
  length-prefixed blobs.
- **"Symlink the Wine server socket" — fails.** Socket path is
  `/tmp/.wine-<uid>/server-<dev>-<ino>/socket` derived from the
  prefix dir's device/inode (init_server_dir), ownership-checked;
  `/tmp/.wine-$USER-wine-server` is not a Wine path. Even a correct
  symlink only moves bytes; fd passing still breaks.
- **"WSL2 socat OPEN:\\.\pipe\..." — fails.** WSL2 is a separate
  VM; Linux socat cannot open a Windows named pipe by path. Real
  shape needs a Windows-side relay process (npiperelay pattern:
  socat EXEC npiperelay.exe). Also irrelevant here: no WSL2 in
  our shape, no LAN.
- **"Codegen all handlers from protocol.def, weekend" — fails as
  stated.** Handlers are the easy part; the state machine
  (handle tables per process, object lifetime, wait queues,
  window/message state, security) is wineserver itself. Guest NT
  kernel answering does not give Wine's client-side object model
  (obj/user handles, atoms, session) for free.

## Extracted core, our shape

Guest NT adapter inside **our pod** (`pod/rustytree-pod`), NT
kernel in guest as authority for hard questions, seat dispatch
routes candidate services to the adapter when present, fail-closed
when absent. No WSL2, no LAN: loopback/vsock/unix only; seat
socket `/run/rt-seat/seat.sock` already shared into the pod.

`nt_adapter.c` speaks the seat line protocol
(`<service> <arg>` -> `OK source=guest:nt-adapter result=...` /
`ERR ...`), services: reg-create/set/query, event-create/
signal/wait. Guest build (mingw) calls real Reg/Event APIs
against the guest kernel; host build uses a fake in-memory
backend for container tests. `seat_route.py` prototypes the
seat-side routing contract (candidates -> adapter, absent/dead/
unknown -> ERR fail-closed) mirroring rt-google-glue dispatch.

## Proof (membrane)

`bash pod/nt-adapter/test-adapter.sh`: host build PASS, mingw
guest build PASS (411440 bytes), seat-route 10/10 PASS
(reg create/set/query round-trip, event wait timeout 258,
signal, wait 0, unknown/absent/dead fail-closed).

NOT proven: adapter running in guest (own pod boot on PC first),
vsock/hostfwd transport from seat to guest, rt-google-glue
dispatch wire to adapter (prototype is seat_route.py), any Wine
protocol compatibility (explicitly not a goal), heart-backed.
