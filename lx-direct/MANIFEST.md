# lx-direct — LiberNT kernel to Linux, direct

Mikal, 2026-12-21: "Find a way to make that LiberNT kernel connect
with Linux via LX run somehow" + "make the way it communicates more
direct" + "What if the Windows in the VM thinks the Linux host is
LXCore?"

## The named shape: host-as-LXCore

The Windows/LiberNT guest thinks the Linux host is its LXCore. The
guest stub driver talks to the host seat as if the host were its
lxcore.sys equivalent — the pico provider seat — and the Linux host
answers NT/LX questions directly over the shared-memory ring. From
inside the guest it looks like a subsystem provider answering
syscalls; from outside it is Linux holding the one registry, the one
event table, the one session. No RPC framing, no socket line
protocol on the hot path: write slot, bump head word, ring doorbell.

## LXRun mapping

LXRun/WSL1 (Microsoft Learn, WSL architectural overview; Ionescu,
BlueHat 2016): the NT kernel forwards Linux syscalls from pico
processes to lxcore.sys/lxss.sys, a clean-room Linux ABI in kernel
drivers. Pico process = minimal process + provider driver notified
of syscalls, exceptions, creation, termination. LXSS Manager is the
broker; LxRun.exe is management.

Inverted here — Linux is boss underneath, the NT side is the pico
side:

| WSL1 piece | RustyTree piece |
|---|---|
| lxcore.sys pico provider | host seat (`lx-direct seat`, NK brain below) |
| pico process | ntlayer process today; pod guest app + stub driver later |
| syscall forward to provider | shared-memory ring slot + futex doorbell (this crate) |
| LXSS Manager broker | bridge/rt-pod (pod control, session setup) |
| LxRun.exe management | rt-bridge CLI |
| clean-room Linux ABI in NT kernel | clean-room NT state answers on Linux seat |

LiberNT note: LiberNT already runs Linux programs WSL1-style since
late Oct 2026 — Ubuntu terminal, GNOME apps in own windows, no VM,
no Linux kernel, no sound/GPU acceleration (visualwire.org LiberNT
investigation; it-connect.tech; windowsforum.com). So the LiberNT
kernel has its own LX subsystem equivalent already. Host-as-LXCore
is the mirror: instead of LiberNT hosting Linux programs, Linux
hosts the LiberNT/Windows side and presents the provider seat.
Mikal correction, 2026-12-21: the Linux-apps feature is not run by
the guest — the host runs the apps, the guest integrates. Working
around that shape makes integration easier, not harder: apps live
where the GPU, files, and session already are, and the guest side
only has to ask and present.

## What is built

Detached Rust workspace, offline. mmap + futex are raw x86_64
syscalls via inline asm. Seat brain is NK: path deps on the same
vendored crates (jgarzik/nk @d629c20, MIT, third_party/) the
rt-google-glue seat answers with, renamed rt-* the same way —
rt-nk-registry for the hive, rt-nk-object for the named-object
tree. Host-as-LXCore and the one-root seat share one brain; there
is no second HashMap hive to drift.

- Ring: mmap'd file, header {magic "LXDIRECT", version, req_head,
  reply_head, seat_ready}, 64 request slots + 64 reply slots, fixed
  256-byte slots, inline payload up to 240 bytes. SPSC: one client,
  one seat.
- Doorbell: futex word in the header (real futex wake/wait, not
  faked), with bounded spin (4000 pause iterations) before sleeping
  so hot bursts never enter the kernel.
- Services, same four as pod/nt-adapter: reg-query, reg-set,
  event-signal, event-wait-check, plus create-process (below). Seat state is NK: registry keys
  under \LXDirect in the nk-registry Hive (value "Value", REG_BINARY
  raw bytes so ring payloads round-trip unchanged), events as named
  objects under \BaseNamedObjects in the nk-object tree (present =
  signaled). Unknown service fails closed
  (STATUS_NOT_IMPLEMENTED). Client waits bounded (2s), fails
  closed, never hangs.
- Reverse channel (bidirectional, Mikal 2026-12-21): LXCore could
  ask the NT host NT questions too — in WSL1 lxcore used NT kernel
  APIs underneath (process creation for fork, scheduling, I/O).
  Flipped here: mirrored reverse request/reply slots (ring version
  2), seat asks, guest stub answers. First reverse service:
  nt-query-version, answered by the client stub (10.0.19045);
  unknown reverse service fails closed. In the pod the answerer is
  the guest NK kernel; here it is the stub, named honestly.
- Left out, named: nk-alpc/nk-executive/nk-memory seat pieces from
  rt-google-glue are not wired into lx-direct yet — registry and
  events are the smallest real NK pieces answering these four
  services; ALPC/object-lookup services join when a client asks.
- Create-process (service 5, WSL-interop shape flipped;
  microsoft/WSL MIT interop message as reference): guest forwards
  exe NUL cwd NUL arg NUL... over the ring, seat creates the
  process on the host side and replies `pid=<n>` with the real
  pid. Default deny: seat needs RT_LX_CREATE_ROOT (one-root
  session root) AND RT_LX_CREATE_ALLOW (comma exe basenames,
  case-insensitive) or every launch is STATUS_ACCESS_DENIED.
  Guest paths (C:\... or relative) resolve canonical inside
  root only; traversal outside root, non-allowlisted basename,
  missing exe/cwd, oversize/malformed fields all fail closed
  (ACCESS_DENIED / NOT_FOUND / INVALID_PARAMETER), pid never
  faked. Optional RT_LX_CREATE_LAUNCHER execs the one-root
  launcher shape `launcher run <guest-exe> -- <args...>`; unset
  execs the resolved file under root directly. Child env carries
  NT_SESSION=1 / NT_W32K_SESSION=1 (+ RUSTYTREE_SESSION_ID
  passthrough), cwd is the resolved guest cwd. Stdio relay NOT
  built: child stdin/stdout/stderr are null, no output/exit-code
  relay yet — named, not faked. Client payloads over 240 bytes
  are rejected, never truncated (ring call + lxstub + driver).
- Modes: `seat <shmfile> [stop-after-N]`,
  `client <shmfile> <service> ...` (incl.
  `create-process <exe> [cwd|-] [args...]`),
  `ask <shmfile> nt-query-version` (reverse channel from a second
  host process), `bench [N]`.

## Guest stub (host-as-LXSS)

Mikal, 2026-12-21: making the VM Windows think the Linux host is
LXSS is the best way. `guest-stub/lxstub.c` is the guest side of
that illusion: one C source, user-mode, speaks ring protocol v2
byte for byte (same header, slots, services, reverse channel).

- Opens the ring path from argv. Windows build maps it with
  CreateFile/CreateFileMapping/MapViewOfFile; Linux build of the
  same source mmaps the file. In the pod the path becomes an
  ivshmem device mapping, same layout.
- Forward: reg-set, reg-query, event-signal, event-wait-check
  (`demo` runs all four in sequence, single-service modes too).
- Reverse: answers nt-query-version with the real guest identity
  via RtlGetVersion on Windows (true version, no manifest lies).
  Linux build answers uname, named honestly by the string itself.
  Unknown reverse service fails closed STATUS_NOT_IMPLEMENTED.
- Doorbell honesty: Linux build rings the same futex words as the
  seat. Windows user mode has no futex on a shared file mapping
  (WaitOnAddress is process-local), so the Windows build polls the
  head words with Sleep(1) under bounded deadlines. The kernel
  driver form gets a real doorbell interrupt; polling is the
  user-mode stand-in, labeled as such.
- Bounded waits, fail closed, plain `status=N payload=...` output,
  exit 0/1/2.

## Driver form (wrapper for the LXCore seat)

`guest-stub/driver/` — kernel form of the wrapper. Interface facts
credited to LiberNT LX (donors/libernt-lx.md): pico provider
routines shape, lxioctl control-plane shape. Codes/structs/code
ours, no GPL copied.

- `lxdrv.c` one source, two builds. Guest: mingw-w64 `.sys`
  (ntddk.h/libntoskrnl, NT native subsystem, no msvcrt) creating
  `\Device\RustyTreeLX` + `\\.\RustyTreeLX` symlink. IOCTLs own
  codes 0x900 create-process / 0x901 query-instance / 0x902
  dispatch-marshal (FILE_DEVICE_UNKNOWN, METHOD_BUFFERED).
  Linux: same-source dispatch harness vs real seat.
- Maps ivshmem PCI BAR2 (1af4:1110 ivshmem-plain, legacy PCI scan
  + HalTranslateBusAddress + MmMapIoSpace) as ring v2 69632 bytes
  at offset 0; BAR0 regs mapped for doorbell register. BAR absent
  is not fatal: query answers bar_mapped=0, dispatch fails closed
  STATUS_DEVICE_NOT_READY.
- Dispatch-marshal: (number, args<=240) into ring slot under
  KMUTEX (SPSC), bounded 2s poll for reply, status/payload out.
  Oversize args rejected STATUS_INVALID_PARAMETER, never
  truncated. Create-process forwards exe NUL cwd(empty) NUL
  argv-blob as ring service 5 and parses the seat's `pid=<n>`
  reply into pid/handle_token; denial leaves both 0.
- Provider seat: tries PsPicoRegisterProvider resolved via
  MmGetSystemRoutineAddress (LiberNT guest exports it; stock
  Windows seat locked by lxss.sys, routine absent, fail closed,
  IOCTL path works beside it). Trap-frame arg layout not yet
  mapped: pico dispatch callback named fail-closed, IOCTL
  dispatch is the proven path.
- Doorbell honesty: ivshmem-plain has no host peer, so no IRQ
  either way. BAR0 doorbell write is a named stub, bounded poll
  is the truth; `rt_lx_connect_doorbell_interrupt()` returns
  STATUS_NOT_IMPLEMENTED naming the blocker (needs
  ivshmem-doorbell device + host server). No fake ISR.
- Proof: `guest-stub/driver/test-driver.sh` PASS=9 FAIL=0 —
  mingw .sys built (NT native, ntoskrnl imports, no msvcrt;
  built, never loaded in a guest here), Linux harness inner
  PASS=10 vs real seat (reg-set/query RustyTree, event
  258->signal->0, unknown NOT_IMPLEMENTED, create-process
  spawned allowlisted fixture with real pid reply, non-
  allowlisted denied, oversize rejected), absent ring fail
  closed.

## Proof (membrane, container, 2026-12-21)

- `cargo test --offline`: 7 passed, 0 failed (unknown-service
  fail-closed, NK hive set/query, NK object-tree event signal/wait,
  in-process ring, reverse channel seat-asks-guest
  nt-query-version + unknown reverse fail-closed, create-process
  spawns real pid in root with session env/cwd/arg marker,
  create-process fail-closed matrix: unconfigured, non-allowlist,
  traversal, missing, oversize, too-many-args, empty).
- `test-lx-direct.sh`: PASS=14 FAIL=0. Two real processes: reg-set,
  reg-query returns RustyTree, event wait 258 before signal / 0
  after, create-process real pid + child marker (NT_SESSION=1,
  guest cwd, arg), non-allowlist denied, traversal denied,
  oversize rejected, seat killed -> client fails closed rc=1 in
  2s, absent shm fails closed.
- `guest-stub/test-guest-stub.sh`: PASS=10 FAIL=0. mingw-w64 exe
  builds for Windows (260604 bytes, `-lntdll` for RtlGetVersion;
  built, not run — no Wine claim). Linux build of the same source
  against a real seat process: reg-set/reg-query round trip
  (RustyTree), event wait 258 before signal / 0 after, reverse
  nt-query-version answered (Linux uname string in container),
  seat `ask` mode reads it back status=0, absent ring fails
  closed rc=1.
- Benchmark, 10000 round trips, same payload
  (reg-query bench-key -> bench-value), seat/server in a thread:
- With NK brain answering (2026-12-21, last-key cache in seat):
  shm ring 1190 ns/op, repeat 1103 ns/op; unix socket 11089 /
  10222 ns/op. NK answers cost ~100ns over the old HashMap hive;
  still ~9-10x the socket path.
  - HashMap-hive era: shm ring 1039 / 1057 ns/op, socket
    12864 / 10573 ns/op
  - Direct path is roughly 10-12x the socket path. Before the spin
    stage both were ~12.5us/op: futex wake per request costs the
    same as a socket round trip; the win is staying out of the
    kernel while both sides are hot.

## Not proven / next forms

- Membrane only. The LiberNT kernel itself is not modified; guest
  stub user-mode + driver form both built, neither has run/loaded
  in a Windows/LiberNT guest; Linux same-source builds are the run
  proof. Driver load needs test-signing/Secure Boot off in pod
  guest (named, PC proof). Seat brain is the NK hive/object tree,
  but this seat process is not yet the same process as the
  rt-google-glue one-root seat — same brain, two seats, until the
  ring is wired into that dispatch.
- Guest form: ivshmem device wired in pod compose/entrypoint
  (pod/rustytree-pod, RT_POD_LX_RING default on) backed by the
  session ring file ($RT_SEAT_DIR/lx-ring.bin); ring v2 69632 bytes
  at offset 0 of a 1M power-of-two BAR backing, share=on, no socket.
  Host seat serves the same file (start seat before pod; seat
  truncates at create, pod.sh extends content-preserving; do not
  restart seat under a running pod). Membrane: QEMU ivshmem not
  boot-proven here; driver form now maps BAR2 in source but has
  never loaded in guest. Next: load driver in pod guest (test
  signing), IOCTL dispatch against host seat, PC proof. Real
  doorbell interrupt needs ivshmem-doorbell + host server.
- Multi-client (MPSC) not built; one client per ring. Per-process
  rings are the LXRun-instance-shaped answer if needed.
- No 0.0.0.0, no sockets in the direct path at all; the shm file
  lives in the session directory.

## Integration lane 1/8 (2026-12-21): services wired, renumbered

Collision-free blocks: 1-5 existing, window 10-15, files 20-23,
gpu 30-31, reverse 101 version / 102 input. Old prototype numbers
(6-11 window, 6-9 files, 6-7 gpu) are dead at the seat; dispatch
6 returns NOT_IMPLEMENTED, tested.

- Window/gpu Python prototypes ported to src/services.rs, same
  wire shapes (CREATE header 52B, WinMsg64 48B, adapter 168B).
- Files/security/norn-cache link as path-dep crates. File service
  configured via RT_PROFILE_DIR (from_env seat) or with_profile;
  unconfigured denies. lx-files also carries 24-27
  list/delete/rename/stat (parallel lane) — not wired here, task
  block was 20-23.
- Security check_service gate per ring request + audit log
  (audit_lines()). Create-process joins allowlist only when
  create configured. Ring v2 carries no token: seat holds its
  session token internally (RT_LX_SEAT_SECRET or generated);
  guest token provisioning is a blocker, not faked.
- Norn cache wraps pure reg-query (promotion, provisional hits,
  mutation invalidation, counters via norn_counters()). GPU pure
  queries bypass: classification table lives in
  lx-services/norn-cache (other ownership) and does not know
  30/31 yet — named blocker.
- Reverse 102 input: inject_input queues to owner tid + INPUT
  frame; serve_reverse validates 40B frame, acks hwnd. Guest
  WndProc delivery not built.
- Proof: cargo test 11 PASS; test-lx-direct.sh ring legs for
  gpu/window/file through real seat process. Membrane: no guest
  asked yet, no Wayland pixels, PC proof pending.

## Polish wave lane 1 (2026-12-21, membrane)

Remaining services wired into seat dispatch, collision-free
numbers, security allowlist + audit on every arm, mutations
invalidate norn provisional answers:

- Files 24-27 list/delete/rename/stat join 20-23 (lx-files
  crate numbers already seat numbers, pass through).
- Stdio renumbered 40-43 poll/stdin-write/stdin-close/wait
  (lx-stdio crate proposed 20-23, collided with files; seat
  translates 40-43 -> crate 20-23). Create-process now spawns
  piped stdio and registers the child with the relay: guest
  polls stdout/stderr chunks + exit code back, bounded queues
  are the backpressure. Relay full (16) kills + denies plainly.
- Registry-deep renumbered 50-58 enum-keys/enum-values/
  query-value/set-value/delete-value/delete-key/notify-
  register/notify-poll/create-key (crate proposed 20-28; seat
  translates 50-58 -> crate 20-28). Shared hive: RegistryDeep
  owns the seat Hive; shallow reg-query/set (1/2) and deep
  50-58 are two doors into one brain, proven both directions
  in tests. Notify fires for deep-door mutations; shallow
  reg-set still bypasses watch firing (named, next seam).
- GPU norn seam note: gpu 30/31 are pure identity/caps queries
  but norn-cache classify() (other ownership) has no 30/31 arm,
  so they classify Unknown and bypass the cache fail-closed.
  Seam: add 30/31 => PureQuery there, route through cache.serve
  like reg-query. Never cached unclassified.
- Ring header bytes 40..56 reserved for ivshmem-doorbell peer
  publish: seat peer id @40, guest peer id @44, vector count
  @48, reserved @52, zero until doorbell transport lands.
  Polling ring never reads/writes them; lxring.h mirrors the
  offsets + new service numbers for the guest stub/driver.

Proof: cargo test lx-direct 15 passed (4 new: files 24-27,
stdio 40-43 piped poll/wait exit 7 byte-identical, registry-
deep 50-58 shared hive both doors, header reserve zero).
Membrane: container only, no guest load, PC proof pending.
