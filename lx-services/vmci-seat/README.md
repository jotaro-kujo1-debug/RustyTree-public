# vmci-seat — VMCI seat channel (membrane)

Host forwards kernel-bound calls to the guest NT kernel acting as
wineserver, over VMware VMCI sockets. Shipped shape context:
VMware hosts Windows, WinApps paints per-app windows, this channel
lets host pieces ask the guest seat (registry, events,
create-process, .NET services 60-63) and get real NT answers.

## Honest state: membrane, container only

Proven in container (`cargo test`, loopback TCP stand-in, same
framing): registry-style query round-trip, ping, unknown service
fail-closed, oversize rejected both directions, timeout
fail-closed, guest-death (EOF mid-frame) detected, .vmx CID parse.

NOT proven: any real VMCI/vsock connection, Windows guest
answerer, PC run. The vsock connect code compiles and follows the
kernel `sockaddr_vm` layout; it has never talked to a VMware guest.

## Protocol

Frame (same as lx-services ring): `service u32 LE, len u32 LE,
payload`. Response payload: `status i32 LE, data`. Max frame
66560 bytes; oversize rejected before allocation. Service numbers
are the existing dispatch map (1-5 seat, 10-15 window, 20-27
files, 30-31 gpu, 40-43 stdio, 50-58 registry-deep, 60-63
dotnet, 101-103 reverse). New here: `SVC_SEAT_PING = 70` and
`SVC_WINDOW_LIST = 71` (free block; guest returns
`hwnd<TAB>pid<TAB>title` lines, oversize fails closed
`STATUS_BUFFER_TOO_SMALL`, never truncated; `seat-ping` prints
the list after the registry proof, non-fatal against an older
guest exe). Service 5 create-process is answered by the guest
answerer: payload is UTF-8 command-line bytes, no NUL, max
32767; response is the new pid as decimal text; empty/oversize/
NUL fail closed `STATUS_INVALID_PARAMETER`. `seat-ping` only
sends it with an explicit `--spawn <cmdline...>` argument and
prints the pid; without the flag nothing launches. Service 2 registry set: payload `type u32 LE, path_len u32 LE,
path, raw value`; host `reg_set`/`reg_set_sz` validate type and
DWORD/QWORD size client-side; guest creates/opens the key and
`RegSetValueEx`. `seat-listen-tcp` sets
`HKCU\Software\RustyTree\SeatProof` and queries it back.
Services 3/4 named events: payload is the event name bytes (no NUL, max
512 printable ASCII); guest creates/opens a manual-reset named
event, signal sets it, wait-check answers `STATUS_OK` signaled
or 258 not-yet. Host `event_signal`/`event_wait_check` wrap
them (`Ok(false)` = 258); `seat-listen-tcp` prints the
before/signal/after proof line. Service 73 doorbell poll:
payload version/since_seq/name_len/event-name; guest hashes
its window list, bumps seq only on change, folds in the
event state; host `client.doorbell(since, Some(name))`
returns seq/flags/window_count/hash/event_state and re-lists
71/72 only when changed. `seat-listen-tcp` prints doorbell +
repoll lines. Service 74 input injection:
32-byte event (version, hwnd, kind move/button/wheel/key, x/y,
code, flags), guest `SendInput`, response injected count; host
`InputEvent`/`client.input()` validate client-side.
`seat-listen-tcp` injects only with explicit `--input-move X Y`.
Service 75 window state: 36-byte request (version, hwnd, op
query/move-resize/minimize/maximize/restore/close, geometry,
flags=0), 32-byte reply (hwnd, state flags, rect, pid); host
`client.window_state(...)`/`query_window_state(hwnd)` validate
client-side and reject mismatched replies. Guest DWM stays
authoritative; close posts WM_CLOSE and replies pre-close
snapshot + closing flag. `seat-listen-tcp` only queries the
first surface window (non-destructive).
Service 76 gpu-adapter-caps: 8-byte request (version,
caps_mask), 200-byte host avgpu identity+caps response;
host `client.gpu_adapter_caps(mask)` validates client-side
and rejects caps-lying replies, `host_gpu_adapter_caps` /
`answer_gpu_adapter_caps` are the host source of truth /
reverse-channel answerer. All caps explicit unknown until
a host probe is wired in. `seat-listen-tcp` ledger proof
gpu-adapter-caps.
Service 77 gpu-submit: 24-byte header (queue/submit ids,
packet_count, packets_len) + NOP/CLEAR/DRAW/DISPATCH/
BARRIER packets, exact sizes and field ranges fail-closed;
36-byte response (validated/executed counts, flags,
packet_bytes, FNV-1a32 packet-stream checksum). No host
Vulkan/D3D12 executor wired yet: packets dummy-execute on
a Winlator-style software GPU (64x64 in-memory framebuffer,
`DummyGpu` / `dummy_execute_gpu_submit`), executed=validated
+ EXECUTED + DUMMY_EXECUTED, never a claim of real
GTX/Vulkan execution; parser rejects execution lies. Host
`client.gpu_submit(...)`, `validate_gpu_submit` /
`answer_gpu_submit` reverse-channel
answerer. `seat-listen-tcp` ledger proof gpu-submit.
Service 78 gpu-present: 32-byte request (frame_id, width/
height, format BGRA8, dummy-framebuffer checksum, flags/
reserved 0), 40-byte response (frame echo, flags,
presented_count, checksum, format). No host Wayland/
Vulkan presenter wired yet: frame recorded in dummy
framebuffer state (`DummyGpu::present_frame` /
`answer_gpu_present_with_state`), PRESENTED +
DUMMY_PRESENTED, never a claim of a real Wayland/Vulkan
present; parser rejects presentation lies. Host
`client.gpu_present(...)`, `validate_gpu_present` /
`answer_gpu_present` reverse-channel answerer.
`seat-listen-tcp` ledger proof gpu-present.
Service 79 dxg-fence: signal/wait-check, NTSYNC_SHAPE
honesty flag, ledger proof dxg-fence.
Service 80 reg-enum: 24-byte header (version, kind
1 subkeys / 2 values, start_index, max_count 1..256,
reserved 0, path_len) + key path; 24-byte response header
(version, kind, start, returned, flags HAS_MORE|VALIDATED,
reserved) + entries (subkey name; value name+verbatim
type+raw data). Host `client.reg_enum(...)` /
`reg_enum_all(...)` pages until HAS_MORE clears, so UE-V
capture can walk a tree recursively instead of named
values only. Bad version/kind/max/reserved/hive/path
fails closed both sides; oversize page fails whole.
`seat-listen-tcp` ledger proof reg-enum (16 proofs total).
Service 81 fence-establish: request version u32=1 + fence-root
plan text (<=16384); response 24-byte header (version,
established, steps_ok, steps_total, unwound, text_len) + arm
render text. Host `client.fence_establish(payload)`, answerer
`answer_fence_establish_with_state` over persistent stub NK arm
(duplicate establish fails closed; partial failure unwinds
reverse and established=false travels back with the record,
caller must not launch). Parser rejects header/text lies.
Membrane loopback transport only; NOT in the seat-listen-tcp
ledger (guest C answerer speaks 81 membrane-only; adding it
would break the current PC proof run). Actual NK guest mount
over vsock unproven.
Service 82 logon-arm: request version u32=1 + nk-logon
key=value plan config (user/domain/secret-ref/count/force/
target-session/existing-sessions/target, <=4096); LSA-secret
reference only, a plaintext `password=` field is refused
un-echoed as STATUS_INVALID_PARAMETER. Response 24-byte
header (version, established, steps_ok, steps_total, unwound,
text_len) + arm render text, same shape as 81. Host
`client.logon_arm(payload)`, answerer
`answer_logon_arm_with_state` over persistent stub NK logon
arm in the nk-logon crate (reuses its plan() validation:
single-session guard, nk-overlay target refused, secret
reference, count/session rules; ordered validate -> fragment
-> merge-software-hive -> lsa-secret-ref ->
delete-defaultpassword -> session-arm, partial failure
unwinds reverse, established=false travels back with the
refusal/unwind record, caller must not launch). Parser
rejects header/text lies. Membrane loopback transport only;
NOT in the seat-listen-tcp ledger (guest C answerer speaks
82 membrane-only, established=false). Autologon is not
applied in any NK guest by this service; LSA secret not
stored.
Service 83 logoff: request version u32=1 + nk-logon logoff
key=value request (session/user/force, <=4096), session+user
bound to the one session svc82 armed (same LogonArmState,
one lifecycle on one seat; no armed session, wrong session,
wrong user, or session 0 refuses whole and changes nothing;
no session-0 fallback). A plaintext password field is
refused un-echoed as STATUS_INVALID_PARAMETER. Response
24-byte header (version, logged_off, steps_ok, steps_total,
established=0, text_len) + logoff render text, same shape
as 82; established is always 0 in the membrane -- logged_off
is the stub-acceptance signal (accepted + disarmed, next
logon arm may create the session again; Winlogon values and
LSA-secret reference persist across logoff), never a claim a
real NK guest session ended. Host `client.logoff(payload)`,
answerer `answer_logoff_with_state`; parser rejects
header/text lies including established=1. `seat-session`
bin is the shell-facing client (logon-arm / logoff /
serve-stub; exit 0 accepted, 2 refused, 6 no-seat) that
dwm-top menu-launch.sh --logoff drives. Membrane loopback
transport only; NOT in the seat-listen-tcp ledger (guest C
answerer now speaks 83 in the same recorded svc82 state,
membrane harness + cross-impl E2E established=false; guest
run unproven, never a fake logoff).
Service 84 shutdown: relevance -- UE-V + NK arms + Wine
Mono + fences, one root/session/shell/profile; a real
Windows Start Menu Shut Down ends the session through the
logon authority, it does not spawn a program and it is not
a host poweroff, so wiring SHUT DOWN to the nk-logon arm
completes the menu's session lifecycle on Linux. Request
version u32=1 + nk-logon shutdown key=value request
(session/user/force, <=4096), session+user bound to the
one session svc82 armed (same LogonArmState, one lifecycle
on one seat; no armed session, wrong session, wrong user,
or session 0 refuses whole and changes nothing; no
session-0 fallback; logoff/shutdown lifecycle-exclusive,
second verb refuses no-session-armed). A plaintext
password field is refused un-echoed as
STATUS_INVALID_PARAMETER. Response 24-byte header
(version, shut_down, steps_ok, steps_total, established=0,
text_len) + shutdown render text, same shape as 83;
established is always 0 in the membrane -- shut_down is
the stub-acceptance signal (accepted + disarmed, next
logon arm may create the session again; Winlogon values
and LSA-secret reference persist across shutdown), never a
claim a real NK guest session shut down, and nothing is
powered off. Host `client.shutdown(payload)`, answerer
`answer_shutdown_with_state`; parser rejects header/text
lies including established=1. `seat-session` bin is the
shell-facing client (logon-arm / logoff / shutdown /
serve-stub; exit 0 accepted, 2 refused, 6 no-seat) that
dwm-top menu-launch.sh --shutdown drives. Membrane
loopback transport only; NOT in the seat-listen-tcp ledger
(guest C answerer now speaks 84 in the same recorded svc82
state, membrane harness + cross-impl E2E established=false;
guest run unproven, never a fake shutdown, nothing powered
off).
Service 85 clipboard: relevance -- UE-V + NK arms + Wine
Mono + fences, one root/session/shell/profile; the clipboard
is part of the one session/profile shared between guest apps
and the Linux shell, session-bound fail-closed, no session-0
fallback. Request version u32=1 + seat-clipboard key=value
request (verb arm/advertise/clear/request/supply/host-supply,
session/user bound to the one session+user that armed it;
format advertisement + delayed render, allow-list
CF_TEXT/CF_DIB/CF_UNICODETEXT/CF_HDROP/PNG/FileContents/
FileGroupDescriptorW,
generation + single-use ticket), bounded by the seat frame
cap 66560 -- a supply payload hex-encoded past one frame
(~33 KiB of bytes) refuses whole, ticket not consumed;
chunked/virtual-file streaming is the next seam. Response
24-byte header (version, accepted, generation,
formats_count, established=0, text_len) + seat-clipboard
render text, same shape as svc83/84; established is always
0 in the membrane -- accepted is the membrane-acceptance
signal, never a claim a real clipboard changed. Semantic
refusals (no owner armed, second owner, wrong session/user,
session 0, stale generation, unadvertised/unknown format,
second outstanding ticket) travel STATUS_OK accepted=0 with
the refusal record and change nothing; malformed wire (bad
version/oversize, unknown/duplicate/missing/extra key,
unknown verb, bad number/hex, a plaintext password field)
is STATUS_INVALID_PARAMETER + empty reply, un-echoed, no
state change. Payload bytes never appear in replies, only
lengths. Host `client.clipboard(payload)`, answerer
`answer_clipboard_with_state` over persistent seat-clipboard
membrane state in `StubNkSeat` (state persists across
connections); parser rejects header/render lies including
established=1 and generation/formats_count mismatch.
`seat-session clipboard <addr> --verb ...` is the
shell-facing client (exit 0 accepted, 2 semantic refusal,
6 transport/malformed incl. INVALID wire). Guest C
answerer speaks 85 with the full clipboard state machine
(unlike svc83/84 which shared one handler), same wire/
refusal/render shape, proven Rust<->C in guest
cross_e2e.sh (portable + Wine legs) and the guest harness.
Membrane loopback transport only; NOT in the seat-listen-tcp
ledger; guest agent clipboard listener + real guest change
source wired guest-side (opt-in), host Wayland data-control
bridge (seat-clipboard-wayland) wired into ClipboardState
beside the one svc85 state, membrane exact -- no real
compositor round-trip proven, no host clipboard read or
written on a real session, guest run unproven.
CF_HDROP <-> text/uri-list done 2026-12-23 (membrane):
canonical seat file list validated both implementations
(relative supply = accepted=0 reason=bad-file-list,
ticket consumed), host uri-list through ClipboardState
beside the one svc85 state, guest DROPFILES source.
Shared-root mapping + host->guest write done 2026-12-23
(membrane): `ClipboardState::set_shared_root` explicit
config, seat payload verbatim, edge translation only,
outside-root refused whole exact; svc85 `host-supply`
verb (no ticket) records host-origin bytes for the guest
agent SetClipboardData write, seat-session reasons
include stale-generation/oversize-payload. vmci-seat 41
tests. Virtual-file FileContents streaming done
2026-12-23 (membrane): svc85 stream-begin/chunk/finish/
abort verbs, bounded 16 KiB chunks counted/hashed in
the core and written incrementally by the host staging
sink under `ClipboardState::set_staging_dir` explicit
seat-owned dir; mismatch/truncation aborts whole and
discards partial staged bytes. Next seam: real
compositor + guest/PC clipboard
proof.
Membrane: loopback fake + C harness only; PC guest run
unproven, Mikal is bare-metal tester.
vsock port:
**27351**.


Host->guest virtual-file writer + staging cleanup done
2026-12-23 (membrane): ClipboardState
host_virtual_begin/pump/abort + set_staging_policy/
staging_cleanup beside the one svc85 state; host-stream-*
verbs ride svc85 (bounded pull queue, guest pull exact),
advertise/clear run bounded staging cleanup of
stale-generation files in the seat-owned dir only.
43 tests (30 roundtrip + 10 tcp + 3 bin), cross_e2e
portable PASS with host-virtual legs, established=0.

Service 86 shell-merge guest records (2026-12-23, membrane):
relevance -- one Olive taskbar both sides use; guest
window/tray truth (ManagedShell-shaped GroupedWindows +
NotificationArea, pattern credit only, no donor code) must
cross the same seat channel as fence/logon/clipboard so the
host merge consumes real guest records, not recorded
stand-ins; presenter paint boxes carry no truth. Request
version u32=1 + one shell-merge record verbatim
(win|id|group|title|focused|surface, win-remove|id,
tray-add|id|tip, tray-update|id|tip, tray-remove|id) or
seat verbs snapshot (read merged guest truth back: grouped
taskbar line + id-sorted win/tray lines), click|id,
tray-click|id (guest-focus/guest-tray route, stale refused
exact); <=4096 printable ASCII, bounded id/group/title
(64/32/128) and counts (128 wins, 64 tray). Semantic
refusals mirror shell-merge Host::apply_guest exact
(duplicate-window, stale-window, duplicate-tray,
stale-tray, unknown-record, rail-surface-zero,
bad-surface) plus empty-id/empty-group/field-too-long/
bad-focused/too-many-*; STATUS_OK accepted=0, state
unchanged apart from refused/gen counters (snapshot
query-only, gen untouched). Malformed (bad version/size,
non-printable) = STATUS_INVALID_PARAMETER, empty reply,
un-echoed. Response 24-byte header (version, accepted,
wins, tray, established=0, text_len) + render, same shape
svc83-85; parser cross-checks header vs render, lying
established=1 fails closed. State in StubNkSeat beside
svc81-85, persistent across connections. shell-merge host
consumes svc86 beside its RTR1 recorded path (PASS=11:
original 8 + seat_records_match/seat_snapshot/
seat_click_routes; recorded records are the stub agent
payload, labelled exact). Guest C answerer speaks svc86
byte-exact (harness 295 legs, cross_e2e shell leg 19
seat-session calls, Rust-vs-C output diff clean).
Membrane exact: stub/recorded agent, not a real guest
ManagedShell agent, established=false always, no real
guest window/tray touched, no PC/VM/guest run. Next seam:
real ManagedShell agent in guest originates the records;
host snapshot/click then cross to the guest (Mikal exact
yes for any guest run). 46 tests (32 roundtrip + 11 tcp +
3 bin).
Guest shell agent origination done 2026-12-23
(membrane): guest/vmci-answerer/shell_agent.c +
shell_agent_win.c (EnumWindows/focus/group, token
SID/session/profile, Shell_TrayWnd Start marker),
opt-in RT_SHELL_AGENT=1, records into the same svc86
state via seat_shell_apply, grammar unchanged,
identity/start/profile as reserved tray markers.
Render label now "guest shell agent may originate
records, no established guest session" in Rust, guest
C, and the dwm-top presenter validator. Harness 317
legs, test_shell_agent.sh 16 legs (Wine leg SKIP,
system wine absent, labelled exact), vmci-seat 46
tests unchanged. established=false always, no
guest/PC run. Next seam: presenter lifts markers out
of the tray, focus/taskbar sync both sides (Mikal
exact yes for any guest run).
Focus/taskbar sync both sides done 2026-12-23
(membrane): relevance plain -- the seat ring owns
shared shell truth both sides paint into; guest
taskbar/focus truth shows as pressed/focused state on
the host Olive taskbar and host click/focus crosses
back through the seat to the guest, no KDE
flash/marker fallback, one root/session/shell in the
ring-between-rings plan. svc86 click|id queues a
pending focus intent and tray-click|tray:start a start
intent in seat state (deduped, cap 16,
intent-queue-full refused whole, snapshot
focus-pending line exact, win/tray-remove purge
pending; focused flags stay guest-originated, a queued
intent never fakes focus). Guest agent drains
in-process (seat_shell_drain_intent), portable
shell_agent_apply_intent parses exact, Win32 apply
(shell_agent_win_apply: restore/raise/
SetForegroundWindow verified vs GetForegroundWindow,
VK_LWIN tap for Start) labelled unproven in a real
guest; next poll originates the real new focus.
Presenter lifts identity/session/profile/Start markers
out of the tray (identity strip above taskbar, guest
Start pressed inset on host Start button, never tray
tiles), group click flips pressed paint + queues
intent, menu open queues guest Start intent once.
Proof: harness 333 legs (317 + 16 sync: drain FIFO,
bad intent never calls, closed-loop click->apply->
poll originates focus diff, start intent, queue-full),
vmci-seat 47 tests (33 roundtrip + 11 tcp + 3 bin),
shell-merge PASS=15 FAIL=0, test_shell_agent.sh
PASS=23 FAIL=1 (Wine notepad-window leg fails in this
container on clean HEAD too, pre-existing, labelled
exact; markers/pending/click legs pass, mingw clean),
test-menu-launch.sh 644 legs (640 + 4 sync). established=false always, no PC/VM/guest
run, driver not ready, not fully built. Next seam:
established one-user session binding these records to
the svc82-armed session, then frame/input ring; guest
run only Mikal exact yes.

## Addressing (researched)

- Linux host: `socket(AF_VSOCK=40, SOCK_STREAM, 0)`, connect to
  `sockaddr_vm { svm_family=40, svm_cid=<guest CID>, svm_port=27351 }`.
  Kernel header `linux/vm_sockets.h`: `VMADDR_CID_HOST=2`,
  `VMADDR_CID_ANY=-1U`, struct is family/reserved1/port/cid/flags.
- Guest CID is the `vmci0.id` value in the VM's .vmx. Host reads
  it with `parse_vmx_cid`. From inside the guest, the host is
  CID 2.
- Windows guest answerer: Winsock, address family from
  `VMCISock_GetAFValue()` (header `vmci_sockets.h`, installed by
  VMware Tools under `Program Files\Common Files\VMware\Drivers\vmci\sockets\include`),
  `sockaddr_vm` with `svm_cid=VMADDR_CID_ANY`, `svm_port=27351`,
  bind/listen/accept like TCP. Guest answerer does not exist yet;
  that is the next piece (small C or Rust service in guest,
  dispatching to the same service handlers).

## PC proof steps (not done yet)

1. Shut the VM down cleanly. Back up the .vmx. Ensure these lines
   exist (Workstation usually writes them already; do not invent
   a new id if one is present — the existing id IS the CID):

   ```
   vmci0.present = "TRUE"
   vmci0.unrestricted = "false"
   vmci0.id = "<existing number>"
   ```

   `vmci0.unrestricted = "false"` keeps the guest able to talk to
   the host only, not other VMs. That is the isolation we want.
2. Boot the VM, VMware Tools running in guest.
3. Host check the CID parses: grep `vmci0.id` in the .vmx.
4. Guest answerer listening on vsock port 27351 (to be built).
5. Host client `connect_vsock(cid, timeout)`, `ping()` must echo,
   then a registry query (service 1) must answer. Only then is
   this heart-backed; until then it is membrane.

## TCP transport (svc81/svc82/svc83/svc84/svc85/svc86)

`SeatClient::connect_tcp(addr, timeout)` is the real socket
transport for the seat frame: length-prefixed frames over a
TcpStream, connect/read/write bounded by the timeout, refusal
= `SeatError::Refused`, short/corrupt/oversize frames and
timeouts fail closed. `spawn_stub_nk_tcp()` / `serve_stub_nk_tcp()`
run the stub NK arm seat (svc82 logon-arm + svc83 logoff +
svc84 shutdown + svc85 clipboard + svc86 shell-merge
guest records + svc87 frame/input ring + svc81
fence-establish + svc70 ping, state
persistent across connections) on 127.0.0.1 for container
tests. Membrane exact:
loopback socket + stub answerer is not PC, not vsock, not an
NK guest; it proves the wire round-trip on the same framing
shape as the proven PC TCP seat path. Tests:
`tests/tcp_transport.rs` (11).

## svc87 frame/input ring (2026-12-23, membrane)

Seat ring owns shared truth both sides paint into: guest
frames copy to the host presenter, host input routes
back to the focused guest window, both bound to the one
svc82-armed session + svc86 identity/focus truth
(shell_session_binding gate, sid/session on every
record, refused whole exact, no session-0 fallback).
Verbs: 1 frame (hwnd/seq/geometry/format/dirty rects/
checksum, inline pixels or IVSHMEM-shaped descriptor
with container payload -- no real IVSHMEM/GPU), 2 input
(svc74 event shape, focused bound window only), 3
poll-input drain, 4 snapshot. Torn frame, stale seq,
duplicate-seq conflict, unfocused/unknown input target
refused exact; duplicate seq identical idempotent.
FramePresenter pixel-read exact on container pattern
frame (64x48 nonzero=3072 checksum=aec6b1a1), membrane
pattern not a real Windows window. svc72/73/74 stay
wired beside it, nothing snipped. Tests: 35 roundtrip
+ 12 tcp + 3 bin. established=false always, no PC/VM/
guest run, guest C answerer mirrors svc87 exact
(2026-12-25 weave, below),
not driver-ready, not fully built.

## Sources

- Broadcom KB, vsock on Workstation Linux, vmx lines:
  https://knowledge.broadcom.com/external/article/315625/how-to-ssh-to-a-vm-from-wsfusion-using-v.html
- Kernel vm_sockets.h (CID values, sockaddr_vm):
  https://cregit.origin.kernel.org/code/4.19/include/uapi/linux/vm_sockets.h.html
- VMware VMCI Sockets Programming Guide (VMCISock_GetAFValue,
  sockaddr_vm, Winsock guest side):
  http://jerryching.spdns.de/Software/Dial%20Up/VMware/VMware%20Workstation%2012%20Player%20for%20Windows%2064-bit/VMware%20Workstation%2012%20Player%20for%20Windows%2064-bit/VMCI%20Sockets%20Programming%20Guide.pdf
- open-vm-tools asyncsocket VMCI listen shape:
  https://raw.githubusercontent.com/vmware/open-vm-tools/HEAD/open-vm-tools/lib/asyncsocket/asyncsocket.c

## svc87 pull-pixels verb 5 (2026-12-23, membrane)

Relevance plain: seat ring owns shared truth both sides
paint into, one root/session/shell/profile; deposited
guest frames must reach the host presenter as actual
pixels for the bound session. Verb 5 pull-pixels:
hwnd+seq+expected checksum from the snapshot record,
same shell_session_binding gate + sid/session exact,
reply 24-byte header + render (pull bound line + pixels
line) + deposited bytes exact bounded
FRAME_MAX_PIXEL_BYTES=61440. Seq/checksum drift =
pixel-drift, no surface = unknown-surface, refused
whole with empty pixels; parse_frame_pull_result
revalidates geometry/format/length/FNV-checksum/nonzero
exact (torn/short/oversize tail = None), generic
parse_frame_input_result refuses accepted pull replies
(binary tail). SeatClient::frame_pull added. Consumers:
plasma-shell shell_bridge frame_pixels_from_seat +
dwm_top paint (their READMEs exact). Tests: 35 roundtrip
+ 12 tcp + 3 bin, pull exact-bytes + drift/torn legs in
roundtrip/tcp svc87 tests. established=false always,
stub seat is not a guest, no real IVSHMEM/GPU/Wayland/
KWin, no PC/VM/guest run, not driver-ready, not fully
built. Next seam: live presenter pull/paint loop on seq
change; guest agent originates frames live (Mikal exact
yes).

Popup/owned parenting svc86 (2026-12-24, membrane):
relevance plain -- seat ring owns shared truth both
sides paint into; guest dialog/menu paints under its
owner host surface, no own taskbar button. Win record
optional trailing |owner|kind (top|owned|popup, owner
"-" iff top, dangling allowed, 6-field = top,
bad-kind/bad-owner refuse whole, seat-session reason
tokens added); snapshot win line appends owner/kind
non-top only; taskbar groups top-only, wins counts
all. Rust + guest C byte-exact (cross_e2e portable
PASS), guest shell agent originates owner/kind
(captioned owned=owned, uncaptioned owned=popup).
Proof: cargo test 36+12+3 PASS, guest harness 346
PASS, window-host PASS=101 (Weston headless xdg_popup
+ set_parent), shell-merge PASS=20, plasma PASS=49,
shell_bridge PASS=185. established=false always, no
PC/VM/guest run, not driver-ready, not fully built.
Next seam: modal focus redirect + popup geometry in
seat truth; guest run only Mikal exact yes.

Modal focus redirect + popup geometry svc86
(2026-12-24, membrane): relevance plain -- modal
dialogs/popup placement are Windows semantics the seat
must own so host focus/taskbar and host surfaces match
guest truth, no KDE flash/marker fallback. Win record
optional trailing |modal|geom after |owner|kind
(10-field; modal 1 only owned else bad-modal; geom "-"
or x,y,w,h exact, x/y -100000..100000, w/h 1..16384,
else bad-geometry refuse whole, never fake placement).
Snapshot/win-added append modal=1 / geom=x,y,w,h only
when set. Click on a window with a modal owned child
redirects focus intent to the modal (chain descended,
smallest id first, cycle modal-cycle refused,
route=guest-focus-modal modal=<id>); removing a modal
queues focus-return to its owner (queue full refuses
whole, modal stays). Rust + guest C byte-exact
(cross_e2e portable PASS), guest shell agent originates
modal (owned + owner disabled) + GetWindowRect geom,
shell-merge/plasma/bridge/seat.js/weston-nest/dwm-top
mirror redirect, wl_client popup positioner uses seat
geom (size + anchor relative to owner rect; geometry
absent defers exact, drift recreates, malformed refuses
whole snapshot). Proof container: vmci-seat cargo
37+12+3 PASS, guest harness 357 PASS, shell-merge
PASS=22, plasma PASS=59, shell_bridge PASS=190,
weston-nest PASS=19, window-host PASS=108 (Weston
headless), dwm-top menu-launch PASS=683 FAIL=0,
test_shell_agent.sh PASS=24 FAIL=0 (Wine notepad
originates geom=0,0,972,729), mingw compile clean. established=false always, no PC/VM/guest/KWin
run, not driver-ready, not fully built. Next seam:
popup grab/dismiss sync to seat + owned
minimize/restore coupling; guest run Mikal exact yes.

Popup grab/dismiss + owned minimize/restore svc86
(2026-12-24, membrane): relevance plain -- popup
grab/dismiss and owned-window minimize coupling are
Windows semantics the seat must own so host
focus/taskbar/surfaces match guest truth, no KDE
flash/marker fallback. Win record optional trailing
|grab|min after |modal|geom (12-field; grab 1 only
popup else bad-grab, min 0|1 else bad-minimized).
grab|id|0|1 guest-originated grab begin/end;
dismiss|id host-originated queues dismiss intent to
guest (bad-dismiss/not-grabbed refuse whole, grab
stays guest truth). minimize|id/restore|id
guest-originated truth, coupled=<owned/popup
descendants>; snapshot appends grab=1/min=1/
hidden=1 (hidden derived under minimized owner,
taskbar top-only unchanged, minimized top keeps
button unpressed host-side). Click on minimized
owner queues restore intents for the minimized
chain then focus to the modal target (restore=[...]
exact, queue full refuses whole). Rust + guest C
byte-exact (cross_e2e portable PASS), guest shell
agent originates grab (popup + GetCapture heuristic
labelled) + minimized (IsIconic), dismiss/restore
intents apply Win32 WM_CANCELMODE/SW_RESTORE
unproven in guest. Host mirrors: shell-merge,
plasma/bridge/seat.js, weston-nest, dwm-top,
window-host wl_client (xdg_popup_grab with last
input serial or grab-deferred labelled; min/hidden
surfaces destroy/defer, recreate on restore).
Proof container: vmci-seat cargo 38+12+3 PASS,
guest harness 370 PASS, shell-merge PASS=23,
plasma PASS=67, shell_bridge PASS=195,
weston-nest PASS=21, window-host PASS=118 (Weston
headless), dwm-top menu-launch PASS=685 FAIL=0.
established=false always, no PC/VM/guest/KWin run,
not driver-ready, not fully built. Next seam:
frame/input ring live presenter pull/paint loop +
guest frame origination; guest run Mikal exact yes.

Live presenter pull/paint + concurrent stub seat
(2026-12-24, membrane): relevance plain -- seat
ring owns shared truth both sides paint into; guest
arm deposits frames while host presenter pulls, so
both must be connected at once. window-host
wl_client live-seat mode now pulls svc87 verb 5
per visible hwnd on seq change under svc86 armed
binding revalidated exact every tick (its README
exact). Named blocker: serve_stub_nk_tcp served
one connection at a time, presenter held socket
starved guest-side svc87 deposit/svc86 shell/svc83
logoff connections (deposit timed out in joined
leg); smallest wiring fix in own stub code:
thread per connection, StubNkSeat locked per
frame, state persists across connections, bad
connection fails alone. Proof container:
window-host PASS=149 FAIL=0 (real seat-session
stub svc82 arm + svc86 markers/windows + svc87
seq1/seq2 deposits paint exact, unchanged no
recommit, torn/drift/unarmed refuse whole last
good kept, pulls=3 commits=3 refused=2
unchanged=3; Weston headless), vmci-seat cargo
38+12+3 PASS, shell_bridge PASS=195, plasma
PASS=67, weston-nest PASS=21. established=false
always, stub seat is not a guest, no PC/VM/guest/
KWin run, not driver-ready, not fully built. Next
seam: guest agent originates svc87 frames live +
input ring under same binding; guest run Mikal
exact yes.

Tray hidden/overflow (2026-12-24 weave): relevance plain --
seat ring owns shared truth both taskbars paint into under
one root/session/shell/profile, Linux boss underneath; a
hidden Explorer tray icon painted in the host Olive tray
main row like a visible one. Now tray-add/update carry
optional trailing hidden:0|1 (4-field no-owner, 8-field
with owner suffix; old 3/7-field parse visible, update
without field keeps hidden, malformed refuses
bad-tray-hidden whole) in vmci-seat Rust + guest C
seat_core + shell-merge byte-exact; snapshot tray line
carries ' hidden=1' suffix, tray-click on a hidden icon
still queues kind-7. Guest agent originates hidden:1 for
NotifyIconOverflowWindow toolbar icons and TBSTATE_HIDDEN
buttons, hidden:0 main TrayNotifyWnd toolbar. Host paint
excludes hidden from main row (plasma tray_buttons +
trayclock seat.js/QML model, shell-merge taskbar list,
dwm-top presenter list), hidden count in paint model
only, no invented overflow UI. Proof container:
vmci-seat cargo 40+12+3 PASS (was 39+12+3), shell-merge
PASS=26 (was 25), guest C harness 425 PASS (was 414),
plasma PASS=113 (was 108), shell_bridge PASS=248 (was
247), trayclock/tasks/start seat.js under bun exact,
mingw guest exe compiles, dwm-top presenter list against
stub seat excludes hidden + click routes. Membrane,
established=false, QML unrendered, no real guest run,
not driver-ready, not fully built.

Task-button toggle (2026-12-24): svc86 click|id on the
already-focused top window (guest focused truth, not
minimized, no modal child) queues the existing minimize
intent (guest kind 5) with detail route=guest-minimize-
toggle minimize-pending=N, deduped, queue-full refuses
whole; focused/min truth never flips seat-side, guest
applies and re-originates. Minimized click restores via
restore chain + focus. Guest C seat_core mirrors exact.
Proof container: vmci-seat 43+12+3 PASS, shell-merge
PASS=29, guest C harness 446 PASS, cross_e2e PASS.
Membrane, established=false, no real guest run, not
driver-ready, not fully built.

Tray double-click (2026-12-24): svc86 tray-dblclick|id
queues distinct pending kind tray-dblclick (guest kind
9 WM_LBUTTONDBLCLK) beside tray (7) and tray-context
(8); dedup per kind, owner suffix exact, markers incl.
tray:start + stale refuse whole, tray-remove purges
all three, snapshot ids carry tray-dblclick:. Guest C
seat_core + shell-merge mirror exact. Proof container:
vmci-seat cargo 43+12+3 PASS, shell-merge PASS=31,
guest C harness 454 PASS, cross_e2e PASS, plasma
PASS=137, shell_bridge PASS=263. Membrane,
established=false, no real guest run, not
driver-ready, not fully built.

Tray middle-click (2026-12-24): svc86
tray-middleclick|id queues distinct pending kind
tray-middleclick (guest kind 10 WM_MBUTTONUP) beside
tray (7), tray-context (8) and tray-dblclick (9);
dedup per kind, owner suffix exact, markers incl.
tray:start + stale refuse whole, tray-remove purges
all four, snapshot ids carry tray-middleclick:. Guest
C seat_core + shell-merge mirror exact. Proof
container: vmci-seat cargo 43+12+3 PASS, shell-merge
PASS=33, guest C harness 462 PASS, cross_e2e PASS,
plasma PASS=140, shell_bridge PASS=268. Membrane,
established=false, no real guest run, not
driver-ready, not fully built.

Start choose-side launch (2026-12-24): svc86
launch|app-id|guest queues distinct pending kind
launch (guest kind 11) beside tray kinds; dedup
exact, snapshot ids carry launch:<id>, host/local
side + markers + bad catalog id refuse whole
byte-exact with shell-merge + guest C seat_core.
Catalog/side truth is host sink-side (not svc86
state, no purge source); guest launcher truth
landed guest-side same day (Start .lnk registry +
ShellExecuteA exact target, unknown/stale refuses;
see guest/vmci-answerer/README), seat wire
unchanged. Proof container: vmci-seat
cargo 43+12+3 PASS, shell-merge PASS=34, guest C
harness 470 PASS, cross_e2e PASS, plasma PASS=146,
shell_bridge PASS=274. Membrane, established=false,
no real guest run, not driver-ready, not fully built.

Task menu Maximize (2026-12-24): svc86 win optional
13-field trailing max:0|1 (max:1 top only,
bad-maximized whole), snapshot/win-added max=1,
task-maximize|id queues pending kind maximize (guest
kind 12 SW_MAXIMIZE) beside minimize/close; already-
minimized/already-maximized/not-task-window/stale
refuse whole, modal does not block, dedup exact,
win-remove purges, snapshot ids carry maximize:.
Guest C seat_core + shell-merge mirror exact; guest
agent originates IsZoomed truth, applies kind 12.
Proof container: vmci-seat cargo 44+12+3 PASS,
shell-merge PASS=35, guest C harness 488 PASS,
cross_e2e PASS, plasma PASS=148, shell_bridge
PASS=277. Membrane, established=false, no real guest
run, not driver-ready, not fully built.

Task menu Restore-from-maximized (2026-12-24):
task-restore|id queues pending kind task-restore
(guest kind 13 SW_RESTORE verified not-IsZoomed and
not-IsIconic) beside minimize/maximize/close;
minimized or maximized guest truth required, neither
refuses not-restorable whole, not-task-window/stale/
marker refuse whole, modal does not block, dedup
exact, win-remove purges, snapshot ids carry
task-restore:. Guest C seat_core + shell-merge mirror
exact; guest agent applies kind 13, next poll
re-originates clearing max/min truth. Proof container:
vmci-seat cargo 45+12+3 PASS, shell-merge PASS=36,
guest C harness 507 PASS, cross_e2e PASS, plasma
PASS=149, shell_bridge PASS=279. Membrane,
established=false, no real guest run, not
driver-ready, not fully built.

Tray tooltip (2026-12-24): tray-add/update trailing
|tooltip:<text|-> after icon (real szTip hover text,
'-' none, absent keep, tooltip:- clears, markers
refuse, bad-tray-tooltip whole, snapshot tooltip=
last, seat-session reason bad-tray-tooltip). Guest C
seat_core + shell-merge mirror exact; guest agent
originates it from Explorer szIconText. Proof
container: vmci-seat cargo 46+12+3 PASS, shell-merge
PASS=37, guest C harness 518 PASS, cross_e2e PASS,
plasma PASS=159, shell_bridge PASS=286. Membrane,
established=false, no real guest run, not
driver-ready, not fully built.

Window attention/flashing (2026-12-24): win 14-field
trailing |flash:0|1 after max (flash:1 top+unfocused
only, bad-flashing whole, snapshot/win-added flash=1,
seat-session reason bad-flashing). Guest C seat_core
+ shell-merge mirror exact; guest agent originates
it from HSHELL_FLASH shell-hook truth, clears on
activation. Proof container: vmci-seat cargo
47+12+3 PASS, shell-merge PASS=38, guest C harness
527 PASS, cross_e2e PASS, plasma PASS=162,
shell_bridge PASS=288. Membrane, established=false,
no real guest run, not driver-ready, not fully built.

Task-button tooltip (2026-12-24 weave): relevance
plain -- one Olive taskbar both sides paint into;
hovering a guest window's host task button shows that
window's real full title from guest seat truth, never
stale/marker/exe-label. Win record optional trailing
|tooltip:<text|-> after any form (top only text,
tooltip:- explicit none, absent old-record none,
malformed/misplaced/non-top bad-win-tooltip whole,
seat-session reason bad-win-tooltip). Snapshot/
win-added append tooltip= last. Guest C seat_core +
shell-merge mirror exact; guest agent always carries
it sanitized at origination. Proof container:
vmci-seat cargo 48+12+3 PASS, shell-merge PASS=39,
guest C harness 535 PASS, cross_e2e PASS, plasma
PASS=166, shell_bridge PASS=290. Membrane,
established=false, no real guest run, not
driver-ready, not fully built.

Seat envelope epoch/LSN idempotency (2026-12-24
minimal interop): relevance plain -- seat ring owns
shared truth both sides paint into; a replayed click
or guest record must not apply twice. svc86 record may
ride env|host|epoch|lsn|<record> or env|guest|...;
per-origin monotonic LSN inside an epoch, newer epoch
resets LSN, stale-epoch / duplicate-lsn (replay) /
bad-envelope (malformed, nested, enveloped snapshot)
refuse whole. LSN commits only on inner accept, so a
refused inner record retries same LSN. Snapshot
carries shell envelope host/guest epoch/lsn lines
(host first, only origins seen). Guest C seat_core
mirrors exact; guest agent seat_shell_apply
auto-envelopes the guest stream; host sink allocates
host LSN from snapshot truth (shell_bridge). Bare
legacy records still apply, no replay protection
claimed for them. Proof container: vmci-seat cargo
49+12+3 PASS, guest C harness 546 PASS, shell_bridge
PASS=318, plasma PASS=182, weston PASS=28.
Membrane, established=false, no real guest run, not
driver-ready, not fully built.

Tray icon pixels (2026-12-24 weave): relevance plain
-- seat ring owns shared truth both sides paint
into; guest tray icons painted from win-<exe>
catalog icon-ref show wrong art when the real tray
icon differs, so real guest pixels cross the seat.
svc86 tray-add/update trailing |px:<-|16:<2048
lowercase hex>> after icon, before tooltip: exactly
16x16 BGRA top-down row-major, 1024 bytes (32x32
exceeds the 4096 SHELL_MAX record cap), '-' none,
absent keeps, px:- clears, markers refuse,
malformed refuses bad-tray-px whole (seat-session
reason exact), snapshot px= before tooltip= last,
click/context/tooltip verbs unchanged, icon-ref
fallback identity. Guest C seat_core + shell-merge
mirror byte-exact. Proof container: vmci-seat cargo
50+12+3 PASS, shell-merge PASS=40, guest C harness
560 PASS, cross_e2e Rust<->C PASS. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built.

Pinned / quick-launch truth (2026-12-24 weave):
svc86 pin-add|id|order / pin-update / pin-remove
guest truth (catalog grammar id, order canonical
0..63 unique, marker-app/bad-app-id/bad-pin-order/
duplicate-pin/duplicate-pin-order/stale-pin/
too-many-pins refuse whole), host pin|id / unpin|id
queue kind 14/15 intents only (already-pinned /
not-pinned refuse, state never flips seat-side),
snapshot `pinned [id@order,...]` order-sorted after
tray lines, pin-add/remove purge stale pin/unpin
intents. Guest C seat_core + shell-merge mirror
exact. Proof container: vmci-seat cargo 66 passed
(51+12+3), shell-merge PASS=41 FAIL=0, guest
harness RESULT PASS all. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built.

Task-order host verb (2026-12-25 weave): svc86
task-order|top-id[|top-id...] drag-reorder full
painted order, grammar mirrors nested vsock intent
arm / plasma parse_state exact (1..128 ids, no
duplicates, linux:/hwnd: prefixed, clean fields,
>=1 hwnd:, else bad-task-order whole; hwnd ids
current top else stale-window/not-task-window;
linux: ids host paint positions, relative order
only). Queues kind task-order id=joined order,
newer drag replaces pending in place latest-wins,
win-remove drops a pending order naming the closed
window whole. sink_to_seat forwards the drag line
env|host (linux-only stays seat|none). Guest C
seat_core + shell-merge mirrors landed same day
(below / shell-merge PASS=44).
Proof container: vmci-seat cargo 69 passed
(54+12+3), shell_bridge 421/0, plasma 320/0,
nested seat_vsock 668/0. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built.

Task-order guest C mirror (2026-12-25 weave):
relevance plain -- seat ring owns shared truth
both sides paint into, one taskbar; the host drag
order crossed to the Rust seat last beat but the
guest C seat_core refused it unknown-record, so
the guest face never consumed the order. seat_core
now mirrors the Rust arm exact: task-order|ids
grammar (1..128, no dup, linux:/hwnd:, >=1 hwnd:,
else bad-task-order whole), hwnd ids current top
else stale-window/not-task-window, queues kind 17
joined order latest-wins in place, snapshot
task-order:<joined>, win-remove drops a pending
order naming the closed window whole, drain yields
kind 17 joined id (pending id buffer record-sized,
field splitter 129). Guest agent apply fails
closed: no Explorer taskbar reorder apply wired,
never claims guest repaint. Proof container:
guest C harness 619 PASS (605+14 task-order legs),
mingw guest exe compile clean, vmci-seat cargo 69
passed (54+12+3). Membrane, established=false,
no PC/VM/guest run, not driver-ready, not fully
built. Next seam: guest shell agent svc86 live
origination / Explorer reorder apply (Mikal exact
yes for guest run).

Click/tray shell-merge mirror (2026-12-25 weave):
shell-merge apply_guest now consumes the record-form
click|id / tray-click|id / tray-context|id /
tray-dblclick|id / tray-middleclick|id host verbs this
seat already accepted (Start tray-click|tray:start
queues kind start in the merged face too; marker/
stale/empty-id/field-too-long refuse whole).
Proof container: shell-merge PASS=45 FAIL=0.
Membrane, established=false, no PC/VM/guest run, not
driver-ready, not fully built.

Seat envelope shell-merge mirror (2026-12-25 weave):
shell-merge apply_guest now consumes the
env|origin|epoch|lsn|<record> envelope this seat
already accepted (per-origin epoch/lsn, replay and
stale-epoch refuse whole, lsn commits only on inner
accept, bad-envelope exact, bare legacy unchanged),
so enveloped records reach the merged face instead
of refusing unknown-record. Proof container:
shell-merge PASS=46 FAIL=0. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built.

Guest C svc87 mirror (2026-12-25 weave): relevance
plain -- seat ring owns shared truth both sides paint
into; guest frames must reach the host presenter and
host input must route back to the focused guest
window under the one armed session, but the guest C
answerer refused svc87 NOT_IMPLEMENTED, so the ring
only existed host-side. seat_core now mirrors
answer_frame_input_with_state exact: binding gate
(svc82 record + svc86 identity/profile markers,
unarmed/incomplete/missing/malformed/mismatch refuse
whole), frame deposit (geometry/format/dirty/torn/
stale/duplicate-conflict refuse, duplicate identical
idempotent, hwnd-sorted surfaces, pixel bytes kept),
input (svc74 validation, focused bound window only,
queue + poll-input drain, duplicate idempotent),
snapshot, pull-pixels (seq/checksum exact or
pixel-drift/unknown-surface whole, deposited bytes
tail exact), render/header byte-exact, malformed
INVALID empty. Proof container: guest C harness 645
PASS (619+26 svc87 legs), mingw guest exe compile
clean. Membrane, established=false, container
pattern payload only, no real Windows window/
IVSHMEM/GPU/Wayland/KWin, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: guest
shell agent originates real window frames + applies
drained input in guest (Mikal exact yes for guest
run).

Guest catalog origination on svc86 (2026-12-25 weave):
relevance plain -- seat ring owns shared truth both
sides paint into; the guest Start Menu app table must
originate over the seat or host Start paints a
presenter-injected list the guest never said (nested
vsock consumer already carried app| truth, this seat
refused unknown-record). svc86 now accepts
app|id|name|icon-ref|sha|guest|guest|profile|save|start
and app-remove|id exact nested _app / catalog.py
grammar and refusal order (bad-app-record, bad-id,
bad-icon-sha256, bad-sides, preferred-not-in-sides,
bad-name/icon-ref/profile-ref/save-ref, too-many-apps
cap 512, stale-app; re-add updates in place). Snapshot
carries apps [ids] segment + app| lines byte-exact
after jumps, before focus-pending; shell_bridge parses
them fail-closed (segment/line mismatch or host-claim
refuses whole) into catalog_records merged with the
host catalog, same id paints host+guest. No assoc
state on this seat yet, so no assoc cascade here.
Proof container: vmci-seat cargo 70 passed (55+12+3,
+1 catalog leg), shell_bridge PASS=424 FAIL=0 (+3
catalog legs), plasma-shell PASS=320 FAIL=0;
app-catalog PASS=28 FAIL=1 pre-existing at head
(bridge launch argv would-run, verified clean head).
Membrane, established=false, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: guest C
seat_core app| mirror / assoc origination on this
seat; guest agent originates catalog live (Mikal
exact yes for guest run).

Assoc origination on svc86 (2026-12-25 weave):
relevance plain -- seat ring owns shared truth both
sides paint into; guest file-association truth must
originate over the seat or host double-click resolves
a presenter-injected list the guest never said
(nested vsock consumer already carried assoc| truth,
this seat refused unknown-record). svc86 now accepts
assoc|id|ext|priority|enabled|mime and
assoc-remove|id|ext exact nested _assoc /
publish_bridge parse_assoc_line grammar and refusal
order (bad-assoc-record, bad-id, stale-app for
enabled naming no guest catalog app, too-many-assocs
cap 512, stale-assoc; disabled may name no app,
re-add updates in place, app-remove cascades assocs
naming it). Snapshot carries assocs [id:ext] segment
+ assoc| lines byte-exact after app lines, before
focus-pending; shell_bridge parses them fail-closed
(segment/line mismatch or enabled-unknown-app
refuses whole) into assoc_records merged with caller
assocs (duplicate key refuses whole at build_state).
Guest C seat_core mirrors exact. Proof container:
vmci-seat cargo 71 passed (56+12+3, +1 assoc leg),
shell_bridge PASS=427 FAIL=0 (+3 assoc legs),
plasma-shell PASS=320 FAIL=0, nested seat_vsock
668/0, guest C harness 691 PASS, mingw guest exe
compile clean. Membrane, established=false, no
PC/VM/guest run, not driver-ready, not fully built.
Next seam: guest agent originates catalog+assoc live
(Mikal exact yes for guest run).

Shell-merge catalog mirror (2026-12-25 weave): the
merged face now consumes app|/app-remove| exact as
this seat (grammar/refusal order/cap 512/re-add in
place/stale-app), taskbar apps=[ids] guest stack
order; no assoc state there yet, no assoc cascade,
labelled exact. Proof container: shell-merge
PASS=47 FAIL=0. Membrane, established=false, no
PC/VM/guest run, not driver-ready, not fully built.
Next seam: assoc mirror in shell-merge.

Shell-merge assoc mirror (2026-12-25 weave): the
merged face now consumes assoc|/assoc-remove| exact
as this seat (grammar/refusal order/cap 512/re-add
in place/stale-assoc/enabled stale-app), app-remove
cascades there too, taskbar assocs=[id:ext] guest
stack order. Proof container: shell-merge PASS=48
FAIL=0, vmci-seat cargo 71 passed. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: guest
agent originates catalog+assoc live (Mikal exact
yes for guest run).

Focus flip on svc86 (2026-12-25 weave): relevance
plain -- seat ring owns shared truth both faces paint
into, one taskbar; nested vsock consumer already
accepted guest focus|id, this seat refused it
unknown-record, so svc86 snapshot kept painting the
old window pressed after the guest applied a host
click. svc86 now accepts focus|id exact nested
_inner/apply_focus grammar and refusal order
(empty-id, field-too-long, stale-window,
already-focused sole+not-minimized; target sole
focused, minimized clears, flashing stops on
foreground). Shell-merge mirror same beat (linux:
ids stale-window there). Proof container: vmci-seat
cargo 72 passed (57+12+3, +1 focus leg), shell-merge
PASS=49 FAIL=0, nested seat_vsock PASS=668 FAIL=0.
Membrane, established=false, no PC/VM/guest run,
not driver-ready, not fully built. Next seam: guest
C seat_core focus| mirror / maximize|unmaximize|
guest flips (same gap family).

Maximize flip on svc86 (2026-12-25 weave): relevance
plain -- seat ring owns shared truth both faces paint
into, one taskbar; nested vsock consumer already
accepted guest maximize|id / unmaximize|id, this seat
refused them unknown-record, so svc86 snapshot kept
painting max= truth from win-add only after the guest
applied a host task-maximize/task-restore. svc86 now
accepts both exact nested _inner grammar and refusal
order (empty-id, field-too-long, stale-window,
not-task-window; maximize already-minimized before
already-maximized; unmaximize not-restorable; refusals
whole, enveloped flip applies, replay refuses).
Shell-merge mirror same beat (linux: ids stale-window
there). Proof container: vmci-seat cargo 73 passed
(58+12+3, +1 maximize leg), shell-merge PASS=50
FAIL=0, nested seat_vsock PASS=668 FAIL=0. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: guest C
seat_core focus|/maximize|/unmaximize| mirrors (same
gap family).

Guest C focus/maximize mirror (2026-12-25 weave):
guest seat_core now consumes focus|id and
maximize|id / unmaximize|id exact as this seat
(refusal order, sole focused, minimized/flashing
clear on focus, max= flip, detail byte-exact), so
the flip family is wired on all three faces
(vmci-seat, shell-merge, guest C). Proof container:
guest C harness 710 PASS (691+19), mingw clean,
vmci-seat cargo 73 passed (58+12+3), shell-merge
PASS=50 FAIL=0. Membrane, established=false, no
PC/VM/guest run, not driver-ready, not fully built.
Next seam: guest agent originates flips live /
drained-close apply (Mikal exact yes for guest run).

Agent focus flip origination (2026-12-25 weave):
guest shell agent poll now originates one focus|id
for a focus-only diff (identical window set/fields
except focused, sole cur focused, target not
minimized/flashing) instead of win-remove+win pairs,
so this seat's focus arm is fed live by the agent
shape; other diffs fall through remove+add exact.
Proof container: guest C harness 713 PASS, mingw
clean, test_shell_agent.sh PASS=59 FAIL=10 identical
at clean HEAD (presenter legs pre-existing).
Membrane, established=false, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: agent
maximize/minimize flip origination same shape.

Agent maximize flip origination (2026-12-25 weave):
guest shell agent poll now originates one maximize|id
/ unmaximize|id per differing top window for a
maximized-only diff (identical set/fields except
maximized, geometry included; minimized target or
non-top falls through remove+add exact) instead of
win-remove+win teardown, so this seat's maximize arm
is fed live by the agent shape. Proof container:
guest C harness 718 PASS (713+5), mingw clean.
Membrane, established=false, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: agent
minimize/restore flip origination same shape.

Agent minimize flip origination (2026-12-25 weave):
guest shell agent poll now originates one minimize|id
/ restore|id per differing window for a minimized-
only diff (identical set/fields except minimized,
geometry/focused included; any other change falls
through remove+add exact) instead of win-remove+win
teardown, so this seat's minimize arm is fed live by
the agent shape. Flip family complete: focus/
maximize/minimize all originate live. Proof
container: guest C harness 722 PASS (718+4), mingw
clean. Membrane, established=false, no PC/VM/guest
run, not driver-ready, not fully built. Next seam:
drained-close apply / agent catalog+assoc live
(Mikal exact yes for guest run).

Agent catalog+assoc live origination (2026-12-25
weave): guest shell agent poll now originates
app|/app-remove| from its real Start enumeration
launch registry and assoc|/assoc-remove| from its
source assoc set exact this seat's grammar, after
identity/profile markers + pins, so this seat's
catalog/assoc arms are fed live by the agent shape
instead of hand-fed records. Win32 assoc source
honestly zero until UserChoice/ProgId mapping is
proven. Proof container: guest C harness 731 PASS
(722+9, seat closed loop incl.), mingw clean.
Membrane, established=false, no PC/VM/guest run,
not driver-ready, not fully built. Next seam:
Win32 assoc enumeration / guest run (Mikal exact
yes).

Win32 assoc enumeration (2026-12-25 weave): guest
shell agent Win32 source now feeds this seat's assoc
arm live: per-user FileExts/UserChoice ProgId
(fallback HKCR ext default), ProgId shell-open
command + HKCR Content Type mapped portable-side
(command exe basename = catalog id exact, named
launch entry required, prio 0 enabled 1, bad/unmapped
skip never invented). Proof container: guest C
harness 734 PASS (731+3), mingw clean. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built. Next seam: guest run
(Mikal exact yes) / Jump List app-id mapping.

Guest frame origination (2026-12-25 weave): guest
shell agent now captures current windows
(PrintWindow PW_RENDERFULLCONTENT), downscales to
the svc87 inline cap, and deposits through
seat_frame_deposit -- the exact verb 1 payload
through the same binding gate as the wire, no
side door -- so this seat's surfaces can originate
from the guest arm instead of stub deposits only.
Proof container: guest C harness 766 PASS,
cross_e2e portable PASS; mingw absent, guest exe
not compiled here. Membrane, established=false,
no PC/VM/guest run, not driver-ready, not fully
built.

Native chunked frame transport (2026-12-25 weave):
relevance plain -- seat ring owns shared truth both
sides paint into; guest frames originated downscaled
to the 61440 inline cap because no real IVSHMEM
host/guest surface exists in tree (descriptor shape
only, pixels rode the container payload), so native
windows could never paint native size on the Olive
face. svc87 verbs 6-10 now carry native frames over
the existing wire, clipboard stream shape glued
as-is: frame-begin (dims <=8192, pixel-bytes
=w*h*4 <=33177600, checksum named), frame-chunk
(sequential offset, <=61440, mismatch discards
staging last good kept), frame-finish (complete+
checksum or torn-frame, seq stale/duplicate exact
verb 1, surface replaced only at finish),
frame-abort, pull-chunk (slice exact, drift/
unknown/out-of-range refuse empty tail). Verb 5 on
native refuses frame-too-large-for-pull. Guest C
mirror exact (heap surface pixels, staging per
hwnd), agent deposits native (downscale only past
native cap), wl presenter pulls chunked assembled
+ checksum/nonzero verified before paint. Proof
container: vmci-seat cargo 73 passed (58+12+3,
native 256x192 legs in svc87 test), guest C harness
769 PASS, cross_e2e portable PASS, window-host
PASS=90 FAIL=0 (weston absent, live leg SKIP);
mingw absent, guest exe not compiled here.
Membrane, established=false, no PC/VM/guest run,
not driver-ready, not fully built. Next seam:
dwm-top/shell_bridge native snapshot+pull mirror /
drained guest run (Mikal exact yes).

Hover-move coalescing (2026-12-25 weave): svc87 verb2
kind=1 move replacing an undrained tail move same hwnd
in place (input-coalesced detail, newer seq/pos wins,
drain order kept, queue length unchanged); full 64-deep
queue still accepts a coalescable move, other kinds
refuse input-queue-full exact. Guest C seat_core mirror
exact. Proof container: cargo 61+12+3, guest harness
784 PASS. Membrane, established=false, no PC/VM/guest
run, not driver-ready, not fully built. Next seam:
drained guest run (Mikal exact yes) / cursor shape.

Cursor shape (2026-12-25 weave): svc87 verb 11
guest->host shape codes standard IDC_* only (0 hidden
.. 14 help, cursor_shape_name), unknown refuses
unknown-cursor-shape whole, known window only, seq
rules as input, snapshot cursor lines live windows
only (closed purged), mouse-leave input clears.
Guest C mirror exact. Proof: cargo 61+12+3, harness
798 PASS. Membrane, established=false, no PC/VM/
guest run, not driver-ready, not fully built.

Key release-all (2026-12-25 weave): svc87 input
kind 6 (x/y/code/flags 0) keyboard focus-loss reset;
pressed VKs tracked per hwnd from accepted kind=4
down/up, snapshot keys-down lines sorted codes
e=extended live only (closed purged), kind 6 clears;
kind 6 + tracked kind=4 up exempt focused gate
(known window only). Guest C mirror exact. Proof:
cargo pass (roundtrip legs added), harness 810 PASS.
Membrane, established=false, no PC/VM/guest run,
not driver-ready, not fully built.

Button release-all (2026-12-25 weave): svc87 input
kind 7 (x/y/code/flags 0) pointer/focus-loss reset,
mirror of kind 6; pressed buttons tracked per hwnd
from accepted kind=2 down/up (codes 0..4), snapshot
buttons-down lines sorted live only (closed purged),
kind 7 clears (kind=5 leave alone does not); kind 7
+ tracked kind=2 up exempt focused gate (known
window only). Guest C mirror exact. Proof: cargo
61+12+3 pass (roundtrip legs added), harness 824
PASS. Membrane, established=false, no PC/VM/guest
run, not driver-ready, not fully built.

Key repeat (2026-12-25 weave): INPUT_FLAG_REPEAT=16
kind=4 down only; encode refuses repeat+up, seat
queues repeat only for a VK in pressed truth
(refusal repeat-not-pressed), pressed set unchanged,
key_repeat constructor. Guest C mirror exact.
Proof: cargo 61+12+3 pass, harness 832 PASS.
Membrane, established=false, no PC/VM/guest run,
not driver-ready, not fully built.

Char-text (2026-12-25 weave): INPUT_CHAR_TEXT=8,
code = Unicode scalar (0x20..=0x10FFFF except 0x7F/
surrogates), x/y/flags 0, char_text constructor,
focused gate exact, no pressed truth. Guest C
mirror exact. Proof: cargo 61+12+3 pass, harness
838 PASS. Membrane, established=false, no PC/VM/
guest run, not driver-ready, not fully built.

Focus-request (2026-12-25 weave):
INPUT_FOCUS_REQUEST=9, x/y/code/flags 0, hwnd
required, focus_request constructor, exempt from
focused gate (known unfocused target), focused truth
unchanged. Guest C mirror exact. Proof: cargo
61+12+3 pass, harness 846 PASS. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built.

Close-request (2026-12-25 weave):
INPUT_CLOSE_REQUEST=10, x/y/code/flags 0, hwnd
required, close_request constructor, exempt from
focused gate (known unfocused X-button target),
window truth unchanged. Guest C mirror exact.
Proof: cargo 61+12+3 pass, harness 854 PASS.
Membrane, established=false, no PC/VM/guest run,
not driver-ready, not fully built.

Resize-request (2026-12-25 weave):
INPUT_RESIZE_REQUEST=11, x=width y=height
1..=8192, code/flags 0, hwnd required,
resize_request constructor, exempt from focused
gate (known unfocused configure target), tail
resize coalesces like hover move, geometry truth
unchanged. Guest C mirror exact. Proof: cargo
61+12+3 pass, harness 864 PASS. Membrane,
established=false, no PC/VM/guest run, not
driver-ready, not fully built.

Maximize/unmaximize-request (2026-12-25 weave):
INPUT_MAXIMIZE_REQUEST=12 /
INPUT_UNMAXIMIZE_REQUEST=13, x/y/code/flags 0,
hwnd required, constructors, exempt from focused
gate (known unfocused configure target),
maximized truth unchanged. Guest C mirror exact.
Proof: cargo 61+12+3 pass, harness 872 PASS.
Membrane, established=false, no PC/VM/guest run,
not driver-ready, not fully built.

Fullscreen/unfullscreen-request (2026-12-25
weave): INPUT_FULLSCREEN_REQUEST=14 /
INPUT_UNFULLSCREEN_REQUEST=15, x/y/code/flags
0, hwnd required, constructors, exempt from
focused gate (known unfocused configure
target), seat truth unchanged -- no svc86 fs=
field yet, labelled limit, intent never fakes
fullscreen. Distinct from shell pending pin/
unpin kind 14/15 (svc86 channel). Guest C
mirror exact. Proof: cargo 61+12+3 pass,
harness 880 PASS. Membrane, established=false,
no PC/VM/guest run, not driver-ready, not
fully built.

Guest fullscreen truth fs= (2026-12-25 weave):
svc86 win 15-field |fs:0|1 after flash (fs:1 top
only, never minimized, bad-fullscreen whole),
fullscreen|id / unfullscreen|id flips mirror
maximize refusal order exact, snapshot/win-added
fs=1 after flash=1, reply fs=0|1, minimize
clears fs. Seat ring owns shared window truth
both faces paint into; presenter drives host
fullscreen from this truth, intent never fakes
it. Proof: cargo 62+12+3 pass, harness 899 PASS.
Membrane, established=false, no PC/VM/guest run,
not driver-ready, not fully built.
