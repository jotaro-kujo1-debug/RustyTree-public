# Stitch slice 1: Wine win32u -> NK-hosted genuine win32k

Order (Mikal, 2026-12-19): stitch the Wine shell face to NK's
genuine win32k/dwm session instead of patching Wine WPF wall by wall.

Relevance, plain words: the shell Mikal filmed runs Windows
programs on Linux in one unified shell, but its window answers come
from Wine. Routing those answers to genuine win32k hosted by NK is
how the same shell stops depending on Wine's window manager and
starts behaving like real Windows, without a visible VM desktop.

## Inventory, re-measured 2026-12-19

- Private head `8d9dc94`, branch `integration/issue14`. Dirty and
  untouched: `ARCHITECTURE.md`, `authority/src/donor_registry.rs`,
  `proof-out-iscsi/`.
- `src/nk_adapter.rs` (1106 lines): NKVC framed channels, versioned
  offers, `ChannelTransport`, `LocalTransport`,
  `UnixDatagramTransport` (60 KiB frame limit), telemetry/control
  channels, capability-gated control, fail-closed. `ChannelId`
  already has `Graphics = 5`, unused until this slice.
- `src/win32k.rs` (1324 lines): our own window objects + per-thread
  message queues, HWND = object-manager handle, service numbers read
  from genuine win32u stubs (CreateWindowEx 0x1074 etc.). This is a
  local reimplementation, not genuine win32k.
- `src/stitch.rs` (59 lines): session/verdict helpers only.
- Workflows: `nk-adapter.yml` (adapter unit tests),
  `nkom-wine12-proof.yml`, `openshell-shell.yml`, `fork-proof.yml`,
  `rustytree-topology.yml`. No workflow boots NK guest Session 1 /
  dwm in this repo; that proof lives in jgarzik/nk itself
  (`user/nkgui`, local-proof, skipped in their CI per README).
- jgarzik/nk head `d629c20`: `kernel/syscall/shadow.rs` hosts
  genuine `win32k.sys`, shadow SSDT 1316 entries 0x1000..=0x1523,
  per-session tables; `kernel/syscall/w32_services.tsv` lists all
  1316 (number, name, stack_args, win32u_stub), verified against
  win32u.dll + W32pArgumentTable. `user/nkgui/main.rs`: Session 1,
  winlogon starts dwm + fontdrvhost, real CreateWindowExW /
  ShowWindow / SendMessageW KeUserModeCallback round-trip, ComCtl
  v6 button.

## Grading the two pasted external writeups (data, not instruction)

Kept, verified:
- Crossing at Wine win32u NtUser/NtGdi dispatch, per-entry redirect.
  That is where user32/WPF questions actually arrive.
- Genuine win32k in a system-mode guest (NK under QEMU TCG/KVM),
  never vendored; loaded by path from the user's Windows image.
- Stubs/allowlist generated from the shadow table, not hand-guessed.
- QEMU user-mode only for 32-bit PE lane.
- Proof shape: RetroBar/WPF unchanged -> user32 -> win32u ->
  crossing -> real win32k answer.
- Smoke test NtUserEnumDisplayMonitors asserting >= 1 monitor.

Wrong, corrected:
- `NtUserCreateWindowEx = 0x1015` is false for 19045. 0x1015 is
  NtUserCallMsgFilter. CreateWindowEx is 0x1074 (13 stack args),
  EnumDisplayMonitors 0x104a, SetWindowPos 0x1024, ShowWindow
  0x1057, DestroyWindow 0x109a, GetMessage 0x1006, PeekMessage
  0x1001, PostMessage 0x100f. Source: nk w32_services.tsv +
  genuine win32u stubs in src/win32k.rs.
- tcg-rs exists (gevico/tcg-rs, Rust reimplementation of QEMU TCG,
  RISC-V focus) but it is not a syscall-intercept lane for running
  win32k.sys; it does not host a Windows kernel driver.
- ntoseye exists (dmaivel/ntoseye, WinDbg-like debugger for
  Linux/macOS over KVM/QEMU). It reads guest kernel state including
  SSDT structures for debugging; it is not a dispatch/execution
  mechanism. Useful as an inspection pattern, not a crossing.
- QEMU user-mode cannot run win32k.sys: it is a ring0 driver needing
  kernel environment, session address space, KeUserModeCallback.
  System-mode only. User-mode stays the 32-bit PE lane.
- WPF `HwndSource.SetLayoutSize` does not call raw NtUser from
  RetroBar. WPF calls user32 (SetWindowPos/GetClientRect family)
  through PresentationCore P/Invoke; those land in Wine win32u.
  So the crossing point is win32u dispatch, exactly as kept above.
- "win32k as Rust crate = FFI over blob loaded by path" alone is
  not viable on the host: the blob needs a kernel. The crate is
  the host-side stub/allowlist + transport; execution is guest-side.

## First crossing design

Smallest real question first: `NtUserEnumDisplayMonitors`
(0x104a). Read-only, no HWND, no queue, no callback, no pixels,
no GDI handles. RetroBar/WPF asks monitor geometry during layout;
Wine win32u redirect sends it across; NK Session 1 agent answers
from genuine win32k; answer returns.

Transport: existing NKVC `ChannelId::Graphics` over
`UnixDatagramTransport` host-side; guest leg virtio-serial or
shared-memory ring into the NK guest (next slice wiring).
Message format in `src/win32k_crossing.rs`:
request payload = service u32, session_id u32, arg_count u32,
args u64[]; response = service u32, status i32, value_count u32,
values u64[]. Monitors marshalled as count then
[left, top, right, bottom, primary] per monitor. Session 0 fails
closed. Non-allowlisted services stay in Wine; wineserver final
deny unchanged.

Handshake requirement before HWND services cross: guest agent
reports live shadow-table identity (entry count + hash of
number/name/stack_args rows it loaded); host compares against its
allowlist generation source; mismatch fails closed. No hardcoded
indices trusted blindly.

## Hard problems, named, in order they bite

1. HWND identity: Wine HWND != guest HWND. `HwndMap` in
   win32k_crossing.rs is the contract: bind on CreateWindowEx
   answer, drop on DestroyWindow, unknown fails closed. Neither
   side sees the other's raw value as its own.
2. Message queue ownership: GetMessage/PeekMessage blocking.
   Guest win32k owns the queue for crossed windows; host thread
   must block on the channel, not spin, and wake on guest post.
   Input (mouse/keyboard from Wayland) must enter guest queue.
3. KeUserModeCallback into WndProc: guest win32k calls back into
   the app's WndProc (RetroBar/WPF) which lives host-side in Wine.
   Needs a reverse channel + reentrancy rules; deadlock risk if
   host waits on guest while guest waits on callback.
4. Surface pixels to Wayland: dwm composition in guest vs Wine
   surface host-side. First shape: guest returns window rect +
   dirty region, pixels via shared memory, host presents as
   Wayland surface. No RAIL, no visible guest desktop.
5. GDI object handles: HDC/HBITMAP/HFONT namespaces split the same
   way as HWND; needs its own map + lifetime rules.

## Slice 1 implemented

`src/win32k_crossing.rs`: allowlist (EnumDisplayMonitors only),
request/response codec on NKVC Graphics channel, monitor
marshalling, HwndMap contract, fail-closed session/allowlist.
Tests: allowlist/session-zero, EnumDisplayMonitors roundtrip over
UnixDatagramTransport pair (test responder stands in for guest
agent; labelled as such, not heart-backed), HwndMap bind/drop.
3 passed.

Not proven yet: guest agent answering from genuine win32k,
Wine win32u redirect patch, RetroBar layout answer crossing.
Next slice: guest agent in NK Session 1 (nkgui-style user process)
answering 0x104a over virtio-serial, host client in win32u patch
behind env flag, counter + monitor rect evidence from a real run.

## Slice 2 guest leg, 2026-12-19

Transport truth verified in NK source: no virtio-serial device,
no user-mode serial channel; COM1 is kernel tracing. Guest agent
therefore writes NKVC response frame + handshake witness to
C:\nk\crossing-response.bin / crossing-handshake.txt until a
guest channel device exists. Host bridge serves that frame on
unix datagram socket.

Implemented:
- guest/nkagent/main.rs: nkgui-style Session 1 agent, session 0
  fail-closed, EnumDisplayMonitors via genuine win32k, NKVC
  Graphics response frame. Builds PE32+ GUI x86-64, 5.0K.
- Wine win32u redirect behind RUSTYTREE_WIN32K_CROSSING_SOCK,
  default off; when set, errors fail closed, callback via
  KeUserModeCallback NtUserCallEnumDisplayMonitor. win32u
  compiles; patch regenerated, 34 files.
- scripts/win32k-crossing-bridge.py: validates request
  magic/channel/service/session, serves guest frame, counters.
- .github/workflows/stitch-win32k-guest.yml: builds agent + NK,
  boots x86_64-win32-gui scenario NK_REQUIRE_WINVM=1, uploads
  logs. Windows image runner-side cache only.

Host-leg run evidence (membrane, test frame stands in for guest
frame, NOT heart-backed): probe.exe under patched Wine,
MONITOR 0 0 1920 1080, ok=1 count=1 exit 0; bridge served=1
service=0x104a session=1.

Not proven: guest agent answering inside NK Session 1 from
genuine win32k (needs Windows image in guest boot), shadow-table
identity handshake beyond session/service/count witness.

Guest run 50578169896 (public Actions): agent + NK build green,
boot FAILED honestly: NK-TEST user.win32.gui:FAIL watchdog.sys
not loaded, fixtures absent, pass=0 skip=0, NK_REQUIRE_WINVM
verdict failed. Workflow was green only because tee swallowed
exit; pipefail added. Blocker: Windows fixtures/image absent on
runner; guest leg needs ISO/WIM download-on-runner wiring.

## Norns weaver: dirty bootstrap, clean broker (2026-12-19)

External writeup pasted by Mikal, graded as data, kept parts:
Strangler Fig migration. Past thread dirty: Spectre control path,
pointer-as-handle, queue peeking. Present thread: broker clean
contract, per-operation dispatch dirty or clean, dual-run
differential compare, fail closed on divergence. Future thread
clean: paravirtual channel, broker handle tables, queue ownership
protocol, KeUserModeCallback upcall registration, dmabuf surface
broker, GDI translation table.

Invariant: dirty trick never becomes the ABI. Opaque tokens not
guest pointers, correlation ID + generation on async ops,
per-operation kill switch back to dirty while clean matures.
Spectre makes the arms reachable; Norns weaver teaches the hands
to agree. Bootstrap, not architecture.

## Library-OS cut (DeepSeek paste via Mikal, 2026-12-19)

Verified against Microsoft Research Drawbridge page: picoprocess
+ library OS, NTUM user-mode NT kernel, Win32 subsystem as
user-mode library, closed ABI of 45 downcalls, 3 upcalls
(LibOsInitialize, LibOsThreadStart, LibOsExceptionDispatch).
SQL Server on Linux SQLPAL is the shipped descendant.

Grade: this cut is RustyTree's Linux-boss shape already —
translator NT semantics in userspace (NK modules) + win32u
user-mode win32k same process, PAL to Linux/Wayland. Stitch to
NK guest genuine win32k is bootstrap/oracle and driver host,
not the final boundary. Spectre control channel serves the
guest leg while library-OS pieces mature (Norns weaver).

## Slice 4: PAL boundary (2026-12-19, Mikal "build the PAL first")

`src/pal.rs`: Drawbridge-shaped boundary, 20 downcalls
implemented of the 45 (memory alloc/free/protect, thread
create/exit/yield/delay, notification event, semaphore, stream
open/read/write/close, system time, framebuffer notify, input
read), 3 upcalls as trait with honest-error defaults.
Opaque broker tokens (id+generation, stale fails closed),
async correlation+generation registry, WeaverTable per-service
dirty/dual-run/clean wired to crossing allowlist (allowlisted
starts Dirty, rest Clean, dual-run divergence fails closed,
kill switch back to Dirty).

Real Linux: mmap/munmap/mprotect, std threads, eventfd,
futex-backed semaphore, file streams, clock_gettime.
Queues only, no device yet: surface damage + input (Wayland
export / input feed later slices; no frame claimed).
Tests: pal 11 passed, full lib 139 passed.

## Slice 5: EnumDisplayMonitors dual-run (2026-12-19)

First real Norns weaver dual-run. Dirty answer = guest
crossing response (0x104a). Clean answer = local PAL
DisplayMonitorsQuery: RUSTYTREE_DISPLAY_MONITORS shell
geometry config, else connected DRM outputs from
/sys/class/drm (first mode per connector, left-to-right),
else honest NotImplemented headless — never invented
geometry. enum_display_monitors_routed dispatches on
WeaverTable route: Dirty ignores clean, Clean serves local
only, DualRun requires both and fails closed on divergence
or clean unavailability. Counters: dual_run_matches,
divergences, dirty/clean/dual served. Kill switch routes
back to Dirty.

Honest label: membrane, not heart-backed. Dirty side in
tests is a constructed crossing response, not a live NK
Session 1 genuine-win32k answer (slice 3 guest leg).
Clean side in container is headless-honest error path;
DRM path unproven on real display hardware here.

## Mikal direction 2026-12-19 ~21:34 PST
If NK already satisfies Win32 calls as ntoskrnl would for
Windows 10, Rust reimplementation of win32 is not needed.
Use NK-hosted genuine win32k answers; Wine win32u is face,
PAL/library-OS is local clean path, own-core win32k.rs is
not the goal.

## NK display/GUI/console stack (Mikal flagged important 2026-12-19 21:34 PST)
watchdog.sys, dxgkrnl.sys, BasicDisplay.sys, BasicRender.sys,
monitor.sys, win32k*.sys, condrv.sys, conhost.exe,
fontdrvhost.exe, dwm.exe, LogonUI.exe,
user32/gdi32/win32u/comctl32. UEFI GOP framebuffer handoff,
per-session address space PML4[498], 1316-entry shadow SSDT,
KeUserModeCallback, interactive cmd.exe over USB HID + live
framebuffer verification (local proof, skipped CI), installed
Win10 dwm.exe + LogonUI.exe + LSA Administrator logon.
This is why NK genuine answers beat Rust win32 reimpl.

## Slice 6: PAL 45/45 + clean route wiring (2026-12-19)

PAL downcall ABI complete: DOWN_CALLS names all 45 Drawbridge
downcalls, EXTENSION_DOWN_CALLS names 5 RustyTree extensions
(NotificationEventSet/Wait, SemaphoreWait, StreamClose,
DisplayMonitorsQuery) separately, never counted as Drawbridge.
New real Linux: synchronization event, EventClear/Peek,
SemaphorePeek, ObjectsWaitAny (poll, auto-reset winner
consumed), AbortEventRegister/trigger registry, stream
attributes query/by-handle, enumerate children, rename,
delete, set-length, flush+fsync, get-event (poll snapshot),
stream map/unmap (MAP_SHARED), map-pe-binary (MZ+PE verified,
non-PE fails closed), RandomBitsRead (/dev/urandom),
InstructionCacheFlush (x86 coherent + SeqCst fence),
ObjectReference (event/semaphore Arc, stream dup fd),
ObjectClose kind-addressed, ProcessCreate/GetExitCode (real
host child, no picoprocess isolation yet), ProcessExit,
DebugStringPrint, ThreadGetParameter, ThreadResume (real
suspended gate). Honest NotImplemented: ThreadRaiseException
(no safe host equivalent), ObjectReference on
memory/thread/surface/process tokens. Abort registry has no
signal handler yet; StreamGetEvent is snapshot, not live
readiness subscription.

Clean EnumDisplayMonitors route wired both ends:
- Wine win32u: RUSTYTREE_WIN32K_CLEAN_MONITORS geometry spec
  answers locally in NtUserEnumDisplayMonitors, precedence
  over crossing socket, malformed fails closed. sysparams.o
  compiled clean in build-x. Patch regenerated
  --binary --full-index, reverse-apply check passes.
- Rust bridge rt-clean-bridge: NKVC datagram endpoint serving
  WeaverTable-routed answer (clean PAL / dual vs dirty frame
  file / dirty), no reply on divergence/session0/headless.
  Live smoke: request -> reply values (1,0,0,1920,1080,1),
  served=1 clean=1.

Label: membrane, not heart-backed. Clean geometry from shell
config/DRM; dirty side still slice 3 guest leg.

## Slice 3 guest leg end-to-end, 2026-12-19/20

ISO/WIM wiring: scripts/nk-extracted-from-iso.py downloads the
eval ISO pinned in NK tools/oracle.py on the runner, extracts
install.wim, pulls the 39 pinned data files (same SHA-256 list
as extract_winvm_data.py) into ~/.cache/nk/extracted. Verified
extracted=39/39. No Microsoft binaries committed.

Agent staging that worked: Setup CmdLine = nkagent.exe in
Session 1; agent writes stage witness, answers 0x104a via
genuine win32k, writes crossing frame+handshake to C:\nk\,
chains nkgui-real.exe --session1 so NK gui verdict stays
genuine. Userinit and Shell staging did not launch the agent
in this scenario (boot pass=1, no frame). Replacing
nkgui/wininit with agent broke gui proof (wait=0x102).
Baseline unmodified NK gui on runner: PASSED pass=1 skip=0
(run 50583169060), isolating agent staging as the variable.

End-to-end run 50586053905 (public Actions), heart-backed:
boot x86_64-win32-gui PASSED pass=1 skip=0;
NKAGENT session=1 service=0x104a monitors=1;
frame extracted from guest data.img; bridge served=1
service=0x104a session=1; client MONITOR 0 0 1280 800
primary=1, ok=1 count=1. Guest frame came from NK Session 1
genuine win32k; Wine win32u redirect leg was proven slice 2
with the same frame shape (membrane test frame then).
Not yet: Wine probe consuming this exact guest frame in one
run, HWND/CreateWindowEx crossing, RetroBar layout crossing.
Next slice: HWND identity + CreateWindowEx 0x1074 allowlist
with guest agent creating a real window, host map bind/drop
evidence; then Wine probe in same workflow as guest frame.

## NK linked answers cut to Clean (2026-12-19)
src/nk_answers.rs: five PAL answers now served by linked NK
crates per WeaverTable route, default Clean (not crossing
allowlisted), DualRun compares dirty vs NK and fails closed,
kill switch back to Dirty, counters on every route.
Ops: apiset resolve (nk-apiset), registry partial query
(nk-registry), SID validation (nk-security), object name
equality (nk-rtl), executive UUID (nk-executive).
Tests: 4 new, dual-run match all five, divergence closed.

## NK stateful answers cut to Clean (2026-12-19)
src/nk_stateful.rs: live-state answers from linked NK crates
per WeaverTable route, default Clean, DualRun divergence
fails closed, kill switch to Dirty, counters every route,
gate-off honest NotImplemented. NkState owned by caller:
nk-registry Hive (seed/open/query, mutation visible),
nk-security Token::system + Sid::new, nk-alpc Engine
(connect/accept/request/reply, sequence persists),
nk-object Tree (directory/object/link lookup + remainder).
Tests: 4 new + 1 gate-off, full lib gate green.
Not yet: hive file import (REGF) into NkState, token from
real logon session, ALPC ports named in object namespace,
wineserver/PAL callers consuming these answers.

## CreateWindowEx crossing (2026-12-19)
Allowlist now 0x104a EnumDisplayMonitors, 0x1074
NtUserCreateWindowEx, 0x109a NtUserDestroyWindow; weaver
defaults Dirty for all three. Guest nkagent in NK Session 1
creates real STATIC window via user32 CreateWindowExW
(genuine win32k), ShowWindow, IsWindow, DestroyWindow,
IsWindow-after; writes crossing-create-response.bin
values=[hwnd,is_window,x,y,w,h] and
crossing-destroy-response.bin values=[hwnd,destroyed,
is_after], handshake carries hwnd hex + destroyed/is_after.
Host HwndToken{id,generation} opaque: bind_guest on create
answer, resolve, drop_token bumps generation, stale fails
closed. Bridge serves all three frames, destroy probe arg
must match guest HWND; client asserts MONITOR + WINDOW +
DESTROYED window_ok=1. Workflow extracts/asserts all frames.
Membrane smoke locally with synthetic frames + 160 lib tests;
heart-backed proof is the Actions guest run (ISO on runner
only, no Microsoft binaries committed). Window created and
destroyed in same guest run (file-witness transport), so
host bind/drop is lifecycle proof, not a live host-owned
window yet. Next: live channel / Wine probe consuming guest
frame in one run, message queue ownership.
Heart-backed run 50587421064 (public Actions, 5m45s):
boot PASSED pass=1 skip=0; NKAGENT session=1 monitors=1
create=0x1074 hwnd=0x10016 destroy=0x109a destroyed=1
is_after=0; bridge served 0x104a/0x1074/0x109a session=1;
client MONITOR 0 0 1280 800, WINDOW hwnd=0x10016
is_window=1 rect=10,10,320x200, DESTROYED destroyed=1
is_after=0, window_ok=1. Real window created+destroyed by
genuine win32k in NK Session 1.

## Live channel + queue ownership (2026-12-19)
Allowlist adds NtUserPostMessage 0x100f, NtUserGetMessage
0x1006, NtUserPeekMessage 0x1001. MessageQueueTable:
QueueToken{id,generation}, owner thread, broker-issued
monotonic correlation, FIFO get, peek non-consuming, drop
bumps generation, wrong owner/stale fails closed, counters.
Guest nkagent posts WM_USER+7 corr=7 to real window, retrieves
via PeekMessage PM_REMOVE from genuine win32k queue, writes
crossing-queue-response.bin values=[hwnd,posted,got,msg,
wparam,lparam,corr], handshake queue fields.
Live transport host-side: scripts/win32k-live-bridge.py TCP
length-prefixed NKVC, Wine win32u crossing client supports
RUSTYTREE_WIN32K_CROSSING_TCP (monitors/create/destroy/post/
get, env-gated CREATE=1, fail closed). Guest leg still
file-witness: NK gui scenario has no virtio-serial/net device
for guest user mode (COM1 kernel tracing only) — exact
blocker, not hidden. TCP replaces unix-datagram serving so
Wine probe consumes guest frames live in same workflow run.
Wine probe scripts/win32k-wine-probe.c: EnumDisplayMonitors,
CreateWindowEx STATIC 320x200, PostMessage, GetMessage,
DestroyWindow, PROBE lines. Membrane local smoke (synthetic
frames, Xvfb): MONITOR 0 0 1280 800, WINDOW hwnd=0x10016,
QUEUE got=1 msg=0x407 corr=7, ok=1; bridge served
0x104a/0x1074/0x100f/0x1006/0x109a session=1. Heart-backed
proof is stitch workflow run with guest frames + probe same
run. Note unix wchar_t is 4 bytes: class compare must be
UTF-16 bytes, L"STATIC" never matches.
Heart-backed run 50591514347 (public Actions, success):
NKAGENT session=1 monitors=1 create hwnd=0x10016 destroyed=1
queue posted=1 got=1 msg=0x407 corr=7; Wine probe same run
PROBE MONITOR 0 0 1280 800, WINDOW hwnd=0x10016, QUEUE got=1
corr=7, ok=1; live bridge served 0x104a/0x1074/0x100f/
0x1006/0x109a session=1. First run 50588462454 failed only
missing librustytree_nk_om.a in Wine build; fixed b6cc9d7.

Persistent window + callback slice (2026-12-20): allowlist
adds NtUserMessageCall 0x1007 (verified jgarzik/nk
w32_services.tsv). PersistentHwndMap binds wine<->guest HWND
under opaque token+generation, duplicate live/zero/stale
fail closed. CallbackChannel issues broker monotonic
correlation for a live token; completion requires token,
message, wndproc magic 0x52544342; replay rejected.
Guest nkagent registers custom RustyTreeCb class, window
stays alive across SendMessageW WM_USER+8 corr=8, genuine
win32k KeUserModeCallback into cb_wndproc records seen and
returns magic, frame crossing-callback-response.bin
values=[hwnd,seen,msg,corr,result,is_window_after=1],
destroyed only after witness. Client asserts CALLBACK line
same run. Membrane local smoke synthetic frames: CALLBACK
seen=1 msg=0x408 corr=8 result=0x52544342 alive=1,
callback_ok=1, bridge served 0x1007 session=1. Heart label
only from stitch workflow guest run. Host WndProc forward
(not guest wndproc) and live guest channel remain next.
Heart-backed run 50601913706 (public Actions, success,
15m28s): NKAGENT session=1 monitors=1 hwnd=0x10016
destroyed=1 queue posted=1 got=1 msg=0x407 corr=7
callback=0x1007 seen=1 msg=0x408 corr=8 alive=1; client
CALLBACK hwnd=0x10020 seen=1 result=0x52544342 alive=1,
callback_ok=1; bridge served 0x104a/0x1074/0x1006/0x1007/
0x109a session=1; Wine probe same run PROBE MONITOR
1280x800, WINDOW hwnd=0x10016, QUEUE corr=7, ok=1.
Guest wndproc callback proven; host WndProc forward and
live guest channel still next, guest leg file-witness.
