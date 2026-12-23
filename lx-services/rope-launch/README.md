# rope-launch — one end-to-end launch path

Existing pieces twisted into one rope, in sequence, each stage
calling the next with real data. No new donors.

Knot pattern: Microsoft's UE-V + App-V integration — UE-V
monitors application open by program name and optionally
file/product version, applies stored settings before the app
starts normally, translates file/registry paths to the
virtualized location. The shims matcher's identity (exe name +
version) is that process-start trigger key here.

Stages: fence-root plan pre-launch (box folder, RegHive, key/IPC roots, object dirs, symlinks, process-tag, token rule, trap list; bad name/session/traversal fails closed, launch does not proceed; then NK logon arm seat svc82 over the seat frame (membrane loopback transport, stub NK answerer other end; Winlogon autologon plan, LSA-secret reference only, single-session guard, ordered validate/fragment/merge/lsa-secret-ref/delete-defaultpassword/session-arm, reverse unwind, refusal/established=false = no launch; autologon not applied in NK guest) then NK arm seat svc81 fence-establish over the seat frame (membrane loopback transport, stub NK answerer other end) ordered mount/dirs/symlinks/tag/token, partial primitives labelled partial, reverse unwind on failure, arm failure/established=false = no launch; actual NK guest autologon/mount over vsock unproven) -> trigger -> appcompat shims plan (SDB + Layers) -> NK
mediator merged hive (plan in virtual store, base untouched,
Mono RuntimePath guest path) -> UE-V apply pre-launch into the
mediator hive -> .NET launch under host Wine/Mono -> UE-V
capture on exit -> seat dxg-fence svc79 signal/wait-check.

Run:
  cargo run -- Hello.exe --layers '~ RUNASADMIN WINXPSP3' \
    --prefix ~/workspace/nk-share/wineprefix \
    --dotnet-exe ~/workspace/nk-share/hello/Hello.exe \
    --work /tmp/rope-run

Proven in container 2026-12-22: two consecutive runs, second
applying the first run's captured package pre-launch; Mono
hello exit 42; fence signaled. Membrane only — NK guest
logon, .NET inside NK, real UE-V agent, in-process shim
hooking, and PC run remain unproven. Mikal bare-metal tester.

Seat transport selection: stub NK seat on 127.0.0.1 by
default (membrane loopback, one connection svc82 then svc81);
`--seat-tcp <addr> [--seat-timeout-ms n]` connects the same
length-prefixed frame to an external seat address over a real
TcpStream. Refusal/timeout/short-or-corrupt frame/
established=false = no launch, either way. Loopback stub
proof is not PC/vsock/NK-guest proof.
