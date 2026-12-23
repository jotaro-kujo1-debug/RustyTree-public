# RT-Remote — our own remote-app protocol (membrane)

Mikal order 2026-12-23 10:06 PST: make our own badass remote app
protocol, DLLs on either side, not the slow way, patterns from the
protocols already written, compiled with Rust, .NET remoting offloads
data handling, Windows kernel keeps the parts Windows is good at and
Linux sucks at, LXSS inside because Windows already knows what Linux
can't run from WSL1/WSL2.

Own code only. Pattern credit, no donor copied: RAIL window orders +
per-window surface map (MS-RDPERP/MS-RDPEGFX shape), Blazor Server
UI-diff over a SignalR circuit, .NET Remoting delegate flavour, LXSS
provider flip (guest thinks host is its LXCore/LXSS provider).

## Shape

- **Rust core** (`src/lib.rs`): length-prefixed binary frames
  `RTR1 | opcode u16 | seq u32 | len u32 | payload`, 64 KiB cap,
  no JSON on the hot path. Opcodes: HELLO/HELLO_ACK (version+caps),
  UI_DIFF (Blazor-style control-tree diff, validate-then-apply),
  SURFACE_MAP (RAIL-style surfaceId→windowId + RGBA + FNV checksum),
  INPUT, CALL/CALL_RESULT, ERROR, PAGE_FAULT/PAGE_DATA (Cloudpaging
  slice pattern, below).
- **Route table** (LXSS seam): FileRead/FileWrite/Time/Process answer
  host-local (Linux-capable); Registry/Win32kWindow/ObjectSecurity/
  Driver answer guest-side (NT-only truth). Unknown kind/opcode and
  oversize frames fail closed.
- **DLLs either side** (`dll/`): host and guest PE32+ stubs exporting
  `RtRemoteVersion/Route/FrameSize/Caps`; guest also registry
  set/get cell. Own code, not genuine DLLs.
- **.NET host agent** (`RtRemote.cs`): Wine Mono P/Invoke into the
  host DLL, mono-split pattern. .NET handles marshaling; the route
  table decides local vs guest per call.

## Cloudpaging slice placement (pattern only)

Key point per Mikal 2026-12-23 10:08 PST: slice part of the app and
put that part wherever, other part hosted elsewhere, don't use the
entirety of pages. Own code, pattern only — no Numecent code/product.

Package = 16 fragments × 4 KiB. Placement map explicit in run output:
pages 0,1,4,8 resident host-local (integrated); 2,3,6 resident
guest-hosted (isolated, execute guest-side, no bytes move); 5,9,12
demand-fetched on touch only (isolated/install/integrated); 7,10,11,
13,14,15 untouched, never fetched. Disposition decides route:
isolated→guest, integrated→local, install→install store. Second
touch is a cache/install hit, zero wire. Fetched bytes counted exact
vs whole package.

## Run

`./build.sh` — Rust core over real TCP loopback (guest answerer
thread + host client), DLL export checks via objdump, Mono agent
under Wine. Artifacts in `~/workspace/.rt-remote`, never committed.

## Limits exact

Membrane loopback/processes only. No real LXSS/WSL, no guest, no PC,
DLL stubs own code not genuine, surface pixels synthetic labelled,
UI tree from membrane guest agent not UIA. Not fully built, no driver
ready. Next piece: same protocol over seat TCP to the Mikals guest
agent (exact PC/VM yes first).
