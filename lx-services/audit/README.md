# Whole-stack audit — head c44d9d4, 2026-12-21 (membrane)

Run: `bash lx-services/audit/audit.sh` (read-only).

## Service numbers

Seat wired (lx-direct/src/lib.rs, 19 constants): registry 1-2, event 3-4,
create-process 5, window 10-15, files 20-23, gpu 30-31, reverse 101-102.
Collision-free in the seat.

Collisions in unwired prototypes (must renumber before wiring):
- stdio 20-23 collides files 20-23. Proposed: stdio 40-43.
- registry-deep 20-28 collides files 20-27. Proposed: registry-deep 50-58.
- files list/delete/rename/stat 24-27 exist in lx-services/files,
  not wired in seat (seat stops at 23).
- Stale prototype numbers: window python 6-11 (seat 10-15),
  gpu python 6-7 (seat 30-31). window-host tests import the stale
  python constants — internal consistency only, not seat truth.

## Binds

Live stack (lx-direct, lx-services, pod, guest-package, bridge):
zero 0.0.0.0 binds. Two 0.0.0.0 strings in bridge are test fixtures
asserting rejection. Loopback only: pod RDP 8005, screen 8007,
pod GUI 18765, host-launch 18766, unified GUI, nt-adapter 9527
(htonl 0x7f000001). Only real 0.0.0.0 binds in repo: leo-crates
nt-adapter:482 + display:217 — donor text, never run.

## Fail-closed

107 fail-closed markers (NOT_IMPLEMENTED / ACCESS_DENIED / fail-closed /
default-deny) in lx-direct/src + lx-services; 239 including
INVALID_PARAMETER. Unknown service -> NOT_IMPLEMENTED + audit record.
Create-process default-deny without root+allowlist. Security gate
check_service per ring request. 186 unwrap/expect in lx-direct+lx-services,
mostly tests; services.rs slice conversions are length-checked before.

## TODO / blockers ranked

1. PC proof: driver never loaded in guest, pod never booted on PC,
   seat never answered a real guest. Everything membrane until then.
2. Renumber stdio 40-43 + registry-deep 50-58, wire files 24-27,
   stdio, registry-deep into seat dispatch + security allowlist.
3. Stale READMEs: gpu/security/norn-cache/files say "not wired" —
   integration wave wired them; docs lag code.
4. Stdio relay not connected to create-process children (null stdio).
5. Doorbell: seat ivshmem client + PnP MSI driver exist as prototypes,
   not merged into pod compose / guest package zip.
6. GPU: GTX 1060 identity + Venus answering unproven on PC;
   gpu-probe script ready to run there.
7. Window: no Wayland pixels from seat HWNDs yet; HWND authority
   split (seat-issued vs guest) unresolved.
8. One TODO in live stack: bridge keyring lookup, named not faked.
