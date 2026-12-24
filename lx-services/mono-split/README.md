# mono-split — can Wine Mono cut out the kernel?

Mikal, 2026-12-23 voice: ".NET already handles memory pointers and
callbacks" → "We might be able to cut out the fucking kernel if you do
the right shit with Wine Mono." UE-V + Wine Mono are in the stack.

Boundary this lane proves, membrane only: for a **managed** app, Mono
supplies the pointer/callback/registry semantics itself — P/Invoke
marshaling (struct + buffer pointer, native mutates in place),
reverse P/Invoke (native calls a C# delegate with pointer+length,
exact value back), and UE-V-shaped HKCU set/query/delete through
Mono's Win32 layer. No NT kernel, no trap, no guest in that loop.
Missing helper / bad entry point fail closed with exact exception
types, no fake success.

What it does **not** cut out: native EXE/DLL execution, drivers,
win32k windows/input, object/security truth. Those still need the
trap (windroid-seam / app-split router) or the guest. Kernel cut is
real only inside the managed boundary.

Run: `./build.sh` — fresh throwaway Wine prefix, Wine Mono 9 runtime
read-only from `~/workspace/nk-share/wineprefix` (original never
mutated), mingw native helper DLL, Mono `csc.exe` build, artifacts in
`~/workspace/.rt-mono-split`, never committed.

Shape exact (Mikal 2026-12-23 09:59 PST): **RAIL and guest-side .NET
and host-side .NET.** This lane is the host-side .NET half only.
Guest-side .NET agent and RAIL windows are the other two pieces, with
the .NET-to-.NET channel between the agents: host Mono marshals
pointers/callbacks, guest .NET answers registry/object truth, RAIL
carries the windows. Kernel cut out of the managed loop; guest kernel
still owns what Linux would only fake.

Next piece: .NET-to-.NET agent over the seat with this callback
channel, then RAIL window from the guest agent.

## SandwichChannel.cs — .NET-to-.NET sandwich channel (membrane)

Next piece above, wired as membrane: `SandwichChannel.cs` is the C#
twin of `lx-services/nested-wsl-bridge/dotnet_sandwich.py`. One RTNW
frame format (bridge record discipline: session binding, seq,
FNV checksum, 64KiB cap, torn/drift/oversize/replay refuse whole,
nothing written), kinds 4-9 carrying registry ask/answer, UE-V
settings package apply/capture, and managed callback invocation.
Host asks, guest answers. Guest-authority side is a labelled
in-memory stub in both languages — not genuine guest .NET, not Wine
proof, not PC. Golden frames in the Python test are byte-exact; the
C# selftest asserts the same bytes. Run: `./build-sandwich.sh`
(Wine Mono csc, same throwaway-prefix pattern as build.sh).
established=false, not driver-ready, not fully built.
