# LiberNT LX — interface map for the flip wrapper

Donor: LiberNT/LiberNT (github.com/LiberNT/LiberNT), GPL-3.0 repo,
per-file GPL-3.0-or-later headers, master, checked 2026-12-21 via
GitHub API text reads (sparse clone root only; subsystems not checked
out — execution-risk check on the clone, so no git/checkout inside it).
Interface facts only below; no GPL code copied into RustyTree core.
Credit: Ahmed ARIF / LiberNT contributors, ReactOS heritage.

Mikal correction 2026-12-21: the lx-direct guest stub has NOT used
LXCore. Correct — stub speaks our ring v2 to our seat. This map is
what using/wrapping their LX interface would actually mean.

## What their LX is

A full WSL1-style subsystem inside the LiberNT NT kernel: Linux ELF
programs run as pico processes, NT kernel forwards their syscalls to
the lxcore driver, lxcore answers with a clean-room Linux ABI.
`subsystems/linux/lxcore/` alone is 2,510,948 bytes of C. This is
not a stub — it is a Linux kernel personality (fs 128,941 B,
vfs 193,254 B, procfs 209,873 B, mm 157,059 B, sys 160,424 B,
netlink/inet/socket/ipc, bpf, seccomp, ptrace, tty, drm).

## Exact interface

### Pico provider seat (kernel side)
- `sdk/include/libernt/pico.h` — the provider contract.
  `PICO_PROVIDER_ROUTINES { Size; SystemCallDispatch;
  DispatchException; ThreadStart; ThreadExit; ProcessExit; }`
  Registration: `PsPicoRegisterProvider(Routines)`. Also
  `PsPicoCreateProcess(CloneCurrent, PicoContext, &Handle)`,
  `PsPicoCreateThread`, `PsPicoTerminateCurrentThread/Thread`,
  `PsPicoGetProcessContext/GetThreadContext`, `PsPicoSetProcessName`.
- `ntos/ps/pico.c` — kernel side. One provider only: state machine
  NONE/REGISTERING/REGISTERED, second registration refused.
  `PspPicoSystemCallDispatch(TrapFrame, ExceptionFrame)` forwards
  straight to the registered `SystemCallDispatch`. Same for
  exception dispatch and thread startup. This is Microsoft's
  one-provider lock, rebuilt clean-room: whoever registers first
  owns every pico syscall.
- Syscall path: Linux program executes `syscall` → NT trap →
  `PspPicoSystemCallDispatch` → lxcore `driver.c`
  `LxPicoSystemCallDispatch`: `LxArchGetSyscall(TrapFrame, ...,
  &Call.Number, Call.Args)` extracts number+args from trap frame,
  dispatch table lookup, handler runs in kernel context,
  `LxArchSetSyscallResult(TrapFrame, Raw)` writes result back into
  trap frame, signal check, return to user. No IPC, no ring, no
  doorbell — direct function call in ring 0.
- Syscall table: `lxcore/amd64/lxsyscall.c` (20,726 B) `LX_ENTRY(nr,
  handler, "name")` rows; declarations `lxcore/lxsys.h` (7,858 B)
  `LX_SYSCALL(LxSysOpenat)` etc. Arch layers amd64/arm64/riscv64
  (`lxarch.c` 26,720 / 41,003 / 13,345 B).

### Control plane (user side)
- `subsystems/linux/include/lxioctl.h` (2,652 B): device
  `\Device\lxcore`, user name `\\.\lxcore`, PTY `\\.\lxcore\pty`.
  IOCTLs: `IOCTL_LX_CREATE_PROCESS` 0x800, `IOCTL_LX_PTY_RESIZE`
  0x801, `IOCTL_LX_QUERY_INSTANCE` 0x802, window channel
  0x810–0x812, GPU channel 0x820–0x822 (in lxgpu.h).
  `LX_CREATE_PROCESS_IN` version 5: std handles, pty, root/cwd/file
  offsets, argv/env offsets+counts, tty rows/cols, flags
  (BOOT/NEW_INSTANCE/TRACE/JOIN/USER/SEARCH_PATH/RUNTIME_DIR),
  uid/gid/groups[32]. Out: process handle + pid.
- `lxrun/lxrun.c` (4,764 B) — thin launcher, the LxRun.exe shape.
- `lxlaunch/` (account.c 10,938 B, lxlaunch.c 22,162 B, resolv.c
  5,185 B) — shared launcher code, `lxlaunch.h` `LX_LAUNCH` struct.
- `lxterm/` (install.c 58,594 B, lxterm.c 12,909 B) — terminal +
  distro install.

### Window path
- `include/lxwin.h` (4,550 B): message protocol between Linux
  compositor and Windows window host. Types 1–17 guest→host
  (CREATE/DESTROY/TITLE/SHOW/GEOMETRY/PIXELS/MOVE/RESIZE/STATE/
  CURSOR/CLIPBOARD/APP_ID/ICON/READY), 100–109 host→guest
  (HELLO/CONFIGURE/CLOSE/FOCUS/POINTER/BUTTON/AXIS/KEY/CLIPBOARD_SET),
  200–203 attach/detach. Header `{Type, Size, Window, Reserved}`,
  max message 64 MiB (pixels inline).
- `lxwayland/lxwayland.c` (143,117 B) — Wayland compositor inside
  the Linux side speaking lxwin out; `lxwinhost/lxwinhost.c`
  (53,659 B) — Windows-side host creating real windows.
  `lxcore/lxwin.c` (23,143 B) kernel end of the channel.
  This is their RAIL equivalent, message-shaped, pixels shipped.

### GPU path
- `include/lxgpu.h` (3,079 B): virtio-gpu DRM device in Linux side
  ↔ Windows GPU renderer. IOCTL attach/receive/send 0x820–0x822,
  messages GET_CAPS/CTX_CREATE/RES_CREATE/SUBMIT/TRANSFER/
  BLOB_CREATE, replies 100–102, capsets VIRGL2=2, VENUS=4,
  header `{Type, Size, Serial, Status}`, max 16 MiB.
- `lxgpu/lxgpu.c` (25,530 B) renderer host; `lxcore/drm.c`
  (55,746 B) kernel DRM end. Venus capset present in protocol —
  same Venus family as our pod GPU work, opposite direction.

## Overlap with lx-direct (ring v2 / seat / stub)

| LiberNT LX | lx-direct today |
|---|---|
| Pico provider seat, one registrant, callback table | Host seat, one authority, service dispatch table |
| Syscall forward = ring-0 function call, trap frame in/out | Ring slot + futex doorbell, 256 B slots, ~1.0–1.4 µs |
| lxcore answers Linux ABI on NT kernel | Seat answers NT state (NK registry/object) on Linux |
| IOCTL create-process control plane | rt-bridge / pod control, no guest IOCTL yet |
| lxwin pixel messages to window host | RAIL stand-in; stub composition later |
| lxgpu Venus channel to renderer | avgpu / Venus pod GPU, host-side |
| Reverse: none named (host→guest = window input msgs) | Reverse channel built, nt-query-version |
| ADSS-like bus: none — direct calls + IOCTL channels | Ring is the bus |

Shape match is real: one provider, callback/message dispatch,
control plane separate from data plane, window+GPU channels beside
syscall channel. Direction is flipped and transport differs
(function call vs ring) because the provider lives across a VM
boundary in ours, inside the kernel in theirs.

## Flip grade

Two ways to "use LXCore":

1. **Wrapper driver in guest presenting host seat as LXCore**
   (Mikal's shape). Guest-side driver registers/occupies the
   provider-shaped seat — in LiberNT guest via `PsPicoRegisterProvider`
   contract shape, in stock Windows guest via stub beside locked
   lxss.sys — and forwards each dispatch over ivshmem ring to host
   seat. Guest thinks host is its LXCore. Work: driver form of
   lxstub (kernel, maps ivshmem BAR, real doorbell interrupt),
   dispatch numbers mapped to ring services, trap-frame arg/result
   marshalling. Their interface facts (callback shape, IOCTL
   numbers, message types) are the spec; code is ours. GPL clean.
2. **Adapt their LX code flipped** (NT questions → Linux host).
   Means porting/reversing 2.5 MB of Linux-ABI-on-NT into
   NT-ABI-on-Linux. Wrong direction: their code answers the
   questions we never ask (Linux syscalls), on the kernel we
   don't run underneath. GPL-3.0 copyleft on top. Rejected.

Grade: wrapper wins, and it is mostly built — ring v2, NK seat,
reverse channel, user-mode stub. Missing piece is exactly the
driver form + ivshmem so the stub sits in the provider seat
instead of beside it.

## Concrete next build step

Guest driver form of lxstub: KMDF/WDM skeleton registering a
device `\\.\lxcore`-shaped control IOCTL (create/attach/query,
our numbers), mapping ivshmem BAR as ring v2, interrupt doorbell
replacing Sleep(1) poll, dispatch entry that marshals
(number, args) into ring slot and writes status/payload back.
Membrane first: mingw driver build + Linux same-source dispatch
test against real seat, PASS count, then pod ivshmem + PC proof.
