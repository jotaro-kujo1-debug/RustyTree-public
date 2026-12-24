# Seat plan: flipped WSLg + flipped lxrun

Shape in one line: guest NT/DWM on top thinks Linux host is its
WSL2/lxcore provider underneath; host seat owns GPU (GTX 1060),
files, and KWin composition; seat wire carries questions both ways.
Not one exe: guest stub process + host seat process + wrapper
protocol between them, lxss shape reversed.

Proven 2026-12-22: seat over NAT TCP (VMCI host routing
unavailable in Workstation 26H2), ping/registry/window-list/spawn
answered by real guest, Notepad spawned from host.

## Donor shapes (research)

WSLg (microsoft/wslg): Weston Wayland compositor in guest, RDP
backend (FreeRDP) remotes individual windows via RAIL; VAIL
variant shares pixels through shared memory (virtio-fs) instead of
copying over RDP transport. RAIL shell is minimal: no widgets,
no shell pixels, just per-window remoting. Host mstsc + plugin
integrates windows into host desktop/start menu.
Flipped for RustyTree: guest stub = Weston-side role (surface
producer), host seat = mstsc-side role (integrates surfaces into
KWin). VAIL lesson: shared-memory surface handoff beats pixel
copy; native surface first, RAIL copy only as fallback.

LiberNT lxrun / NT pico: NT kernel hosts a pico provider
(PsPicoRegisterProvider, one provider), provider answers
syscalls for pico processes; lxcore device is the user-mode
door. Flipped: guest NT registers our wrapper as its provider
shape; questions that would go to lxcore go over seat wire to
Linux host, which answers registry/events/objects/GPU. Guest
does PE loading and NT semantics; Linux never loads PE, never
guesses NT answers. Reverse channel: host asks guest NT-only
questions (already service 1/71 shape).

Weston is the cross-platform compositor piece: RDP backend,
RAIL shell, renderer abstraction. DWM stays on top in guest for
window logic; composition underneath is host KWin. Real DWM
rendered on Linux was a NekoNT piece; NekoNT is Linux running
LiberNT pieces, this plan gives it the host underneath it needed.

## Existing seat services (proven)

Wire: u32 service LE, u32 length LE, payload; reply i32 status
+ data; max 66560. Port 27351. Transport TCP NAT now, VMCI or
shared-memory ring later, same framing.

| svc | name | guest answerer | host caller | status |
|-----|------|----------------|-------------|--------|
| 70 | seat ping | echo payload | seat-listen-tcp | proven |
| 1 | registry query | RegQueryValueExA read-only | seat-listen-tcp | proven, CurrentBuild 26300 |
| 71 | window list | EnumWindows visible titled | seat-listen-tcp | proven, real titles |
| 5 | create process | CreateProcessA, returns pid | --spawn | proven, Notepad |

Reserved already: 2 reg set, 3/4 events, 60-63 dotnet,
101-103 reverse.

## Next services (code-level)

72 window-surface: guest stub sends {hwnd, w, h, format,
shm-id}; host maps shared buffer (VAIL shape) or falls back to
dirty-rect pixel copy (RAIL shape). Host creates KWin surface
per hwnd, title from svc 71. Frame ready = svc 73 doorbell
{hwnd, seq}; host presents, replies seq ack for pacing.
74 input: host -> guest {hwnd, kind, x, y, key/button}; guest
injects via PostMessage/SendInput into real window.
75 window-state: move/resize/min/max/close both ways; guest
DWM logic stays authoritative, host mirrors geometry.
Implemented membrane 2026-12-22: 36-byte request (query /
move-resize / minimize / maximize / restore / close), 32-byte
re-read state reply (flags/rect/pid), SetWindowPos
no-zorder/no-activate + ShowWindow + WM_CLOSE guest-side,
host query proof non-destructive. PC guest pending.
76 gpu-adapter: guest dxgkrnl stub queries adapter; host
avgpu answers GTX 1060 identity/caps (D3D12 feature level).
Implemented membrane 2026-12-22, reconciled with service 30
(guest-asserted 168-byte identity, lx-direct shape): 76 is
the host-answered identity+caps query, 8-byte request
(version, caps_mask), 200-byte response (identity, flags,
caps_known/unknown masks, d3d_feature_level, vulkan_api,
shader_model, ray_tracing, name/driver). Caps honesty: a
value counts only with its known bit; no host probe/Vulkan
query is wired into the seat yet, so every requested cap
answers explicit unknown (known=0, value=0) instead of an
invented feature level. Host builder/answerer in vmci-seat
(host_gpu_adapter_caps / answer_gpu_adapter_caps), guest
core mirrors the shape, seat-listen-tcp ledger proof
gpu-adapter-caps. PC guest pending; wiring gpu-probe/Vulkan
caps into the known mask is the next step, then 77/78.
77 gpu-submit: command buffer packets; cheap half (state
tracking, shader cache lookup) guest-side, heavy half
(execute, present) host avgpu on real GTX via Vulkan/D3D12.
Implemented membrane 2026-12-22: 24-byte header (queue_id,
submit_id, packet_count, packets_len) + packets (NOP /
CLEAR / DRAW / DISPATCH / BARRIER, exact payload sizes,
field ranges fail-closed), 36-byte response (validated /
executed counts, flags, packet_bytes, FNV-1a32 checksum of
the packet stream). Execution honesty like 76 caps: no
host Vulkan/D3D12 executor is wired into the seat yet, so
packets dummy-execute on a Winlator-style software GPU
(64x64 in-memory framebuffer/state, CLEAR fills, DRAW
raster-stubs, DISPATCH/BARRIER count) and the answerer
reports executed=validated + DUMMY_EXECUTED, never a
claim of real GTX/Vulkan execution; parser rejects
executed-without-flag, executed>validated, and
dummy-without-full-execution lies. Host validator/
answerer in vmci-seat (validate_gpu_submit /
dummy_execute_gpu_submit / answer_gpu_submit), guest core
mirrors, seat-listen-tcp ledger proof gpu-submit.
PC guest pending; wiring the avgpu executor so executed
counts become real GTX work is the next step, then 78.
78 gpu-present: {hwnd, surface-id, seq} ties GPU output to
svc 72 surface, zero copy when shm path live.
Implemented membrane 2026-12-22 (frame shape first, hwnd/
surface tie when shm path live): 32-byte request (frame_id,
width/height 1..8192 product <=7680*4320, format BGRA8,
dummy-framebuffer checksum, flags/reserved 0), 40-byte
response (frame echo, flags, presented_count, checksum,
format). Presentation honesty like 76/77: no host Wayland/
Vulkan presenter is wired into the seat yet, so the frame
is recorded in the dummy framebuffer state shared with 77
(presented_count bumps, last frame/dims/checksum kept) and
the answerer reports PRESENTED + DUMMY_PRESENTED, never a
claim of a real Wayland surface or Vulkan swapchain
present; parser rejects presented-without-flag,
dummy-without-presented, and unavailable-with-presentation
lies. Host validator/answerer in vmci-seat
(validate_gpu_present / answer_gpu_present_with_state),
guest core mirrors, seat-listen-tcp ledger proof
gpu-present (14 proofs). PC guest pending; wiring the
avgpu/Wayland presenter so presented frames land on a real
KWin surface (svc 72 shm) is the next step.

87 frame/input ring: implemented membrane 2026-12-23,
bound ring beside 72/73/74 (kept wired): guest frame
records (hwnd/seq/geometry/format/dirty/checksum,
inline or IVSHMEM-shaped descriptor, container payload
only) paint into host FramePresenter, host input
(svc74 shape) queues only for the focused svc86 window
and guest poll drains it; every verb bound to the one
svc82-armed session via shell_session_binding, torn/
stale/duplicate-conflict/unfocused refused whole exact,
duplicate identical idempotent. Container pattern
pixel-read exact, not a real Windows window, no real
IVSHMEM/GPU/Wayland surface, guest C answerer does not
speak svc87 yet, established=false. Presenter chain
2026-12-24: bridge presenter_loop repaints pixel file on
seq change, dwm_top reload-paints + scripted pointer,
window-host wl_client frame mode repaints in-process on
a real Weston headless Wayland surface + real-pointer
record writer (hook-proven, no wl_seat headless).
Registry mode 2026-12-24: svc86 snapshot file (armed
binding + identity/profile markers exact, refuse whole
otherwise) drives per-HWND xdg_toplevels on Weston
headless, per-HWND pixel files paint each surface,
reconcile create/retitle/focus/destroy, pointer records
route by entered hwnd (scripted hook; PASS=67).
Membrane, established=false; snapshot/pixel files are
recorded handoffs, not live seat socket/guest frames.
Next: live seat-socket snapshot fetch or bridge writer
feeding the file, popup/owned parenting, guest agent
originates real frames + applies drained input (Mikal
exact yes), KWin/PC real pointer + focus proof.

88 unified icons/catalog: implemented membrane 2026-12-23
(app-catalog/): one app record (id/name/icon-ref+sha256/
sides/preferred side/profile/save/Start marker) merging
host .desktop + guest svc86 Start markers, dedupe with
right-click side choice preserved, conflicts refuse whole;
rides shell-state.txt, Plasma core parses, bridge sink
routes launch intent stale/asleep refused. established=
false, no svc88 transport/guest originator/PC face yet.
Next: launch split consuming catalog, overlay watcher.

89 launch split: implemented membrane 2026-12-23
(launch-split/): catalog app + requested auto/local/guest
(explicit = right-click choice, no silent fallback) + guest
warm/asleep + session binding -> instant-local host or
warm-guest intent, refused fail closed unknown/conflict/
unavailable/guest-asleep/session-mismatch; auto preferred-
guest-asleep with host side falls to instant host. Bridge
sink emits intent + would-run argv, dispatch only via
injected executor (fake in tests). established=false, no
svc89 transport, no real launcher/guest executor, no launch
executed. Next: overlay watcher/profile swap-back, session
markers from svc86 state into sink.

90 overlay watcher/profile swap-back: implemented membrane
2026-12-23 (profile-overlay/): snapshot host profile dir +
guest overlay dir (uev-bridge Roaming shape, svc88
profile/save refs), diff vs agreed baseline manifest, one
side changed swaps back, delete propagates only vs
unchanged, both-changed/delete-vs-modify/hive conflicts
refuse whole copy nothing (mtime never wins), atomic apply
+ baseline, session binding like svc89, sink profile-sync
watch request. established=false, no svc90 transport, no
real guest overlay/UE-V capture, one tick per call. Next:
session markers from svc86 state into sink, watcher tick
driven by seat/UE-V capture events.

svc86 markers into sink: implemented membrane 2026-12-23
(plasma-shell/shell_bridge.py session_markers): sink parses
tray:identity/tray:profile/tray:start out of state (grammar +
refusal names mirror shell_session_binding), every accepted
click/start/tray/launch/profile-sync record carries
session|sid/session/profile/start established=false, absent
markers = session|unbound (never fake established), broken
markers or armed-session mismatch/absent refuse whole.
test_shell_bridge PASS=41 FAIL=0. established=false, markers
are state records, no live guest origination into this sink
yet. Next: watcher tick driven by seat/UE-V capture events,
guest agent originates markers into live state writer.

svc86 seat-wired bridge: implemented membrane 2026-12-23
(plasma-shell/shell_bridge.py seat_shell/write_state_from_seat/
sink_to_seat): live writer pulls svc86 snapshot off the seat
wire (vmci-seat framing glued as-is, parse mirrors Rust,
lying/established=true replies refuse), converts render to
guest records incl identity/profile/start markers, merges
KWin/catalog, atomic publish only after marker + optional
armed-session validation, refusal keeps old state; sink sends
emitted click/tray-click intents over svc86 after local
stale/broken/armed checks (zero seat traffic on local
refusal), seat accept line only on accept, linux/launch/
profile-sync send nothing exact. test_shell_bridge PASS=73
FAIL=0 + cross-impl vs Rust serve-stub loopback (seed,
write-seat, click/start accepted, session-2 mismatch
refused). established=false, stub is not a guest, one
snapshot per call no poll loop, no PC/VM/guest run. Next:
svc90 watcher tick on seat/UE-V capture events; dwm-top/
weston-nest binding gate still owed; guest agent originates
markers only Mikal exact yes.

## avgpu DX12 split

Guest thinks Linux owns GTX 1060. Guest stub driver presents
adapter, catches D3D12 calls. Split: validation/state guest,
execution host. Frames land in svc 72 surface, KWin composites
native, no RDP frame grab, no guest DWM in pixel path.
Fallback order: shm surface -> dirty-rect copy -> WinApps RAIL.

## Build order

1. svc 72/73 surface+doorbell, software pixels, one window.
2. svc 74 input, click/type proof in guest app from host.
3. svc 75 state sync with svc 71 list as ground truth.
4. svc 76 adapter identity, guest dxdiag sees GTX 1060.
5. svc 77/78 submit/present, triangle, then real D3D12 app.
6. Transport swap TCP -> VMCI/ring when host routing works;
   framing unchanged.

Fail closed everywhere: unknown svc, oversize, guest death =
honest error, never zero-filled surface, never fake adapter.
