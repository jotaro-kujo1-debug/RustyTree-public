# Castle peer DLL under Mono — harness

Membrane only, `established=false`. No claim HomeGroup works until real peer
register/resolve between seats (XP guest / LiberNT / bare-metal Windows / Linux)
is proven with frames/logs.

Order: Mikal 2026-12-31 20:14 PST "setting up getting the dll running under mono"
(HomeGroup/Castle `p2p.dll`).

## Shape
Mono/.NET host (`src/PeerHost.cs`, P/Invoke surface matching
Vanara.PInvoke.P2P 109-function coverage / `System.Net.PeerToPeer`)
-> native library named `p2p`
-> Windows seat: real `p2p.dll` from user-provided ISO (never committed)
-> Linux: `shim/p2p_shim.c` built as `libp2p.so`, logs calls, honest errors.

## Boundary: first functions needed
| Order | Function | Why |
|---|---|---|
| 1 | PeerPnrpStartup/Shutdown | engine on/off, version |
| 2 | PeerPnrpRegister | publish peer name + endpoints in cloud |
| 3 | PeerPnrpResolve | find peer name -> IPv6 endpoint |
| 4 | PeerGroupCreate | Castle/HomeGroup group identity |
| 5 | PeerGroupConnect/Close | join group, sync records |
Later: PeerGroupJoin/PasswordJoin, PeerGroupAddRecord/GetRecord/EnumRecords,
PeerCollab* (People Near Me), PeerIdentity*.

## Wire notes (specs, not yet implemented)
- MS-PNRP: IPv6 only, UDP 3540, clouds Global_ / LinkLocal_<iface>,
  SOLICIT/ADVERTISE/REQUEST/ACK/FLOOD, cache sync, 256-bit PNRP ID
  (128-bit peer-name hash + 128-bit service location).
- MS-PPGRH: peer grouping graph, records replicated between members.
- MS-PPSEC: grouping security, certificates, invitation/password join.
- MS-HGRP: HomeGroup trust + content advertisement over grouping;
  files themselves move over SMB, not PNRP.
- Wireshark `packet-pnrp.c` dissector exists for capture proof.

## Build/run (container)
```sh
gcc -shared -fPIC -o libp2p.so shim/p2p_shim.c
mcs -out:PeerHost.exe src/PeerHost.cs
LD_LIBRARY_PATH=. mono PeerHost.exe        # shim present
mono PeerHost.exe                          # absent: exact DllNotFound capture
```
Mono dllmap: `PeerHost.exe.config` maps `p2p` -> `libp2p.so` on Linux;
on Windows seat no map, real `p2p.dll` loads.

## Next proof steps
1. XP guest (installing 2026-12-31): IPv6 + p2p.dll version + services,
   register/resolve peer name inside XP.
2. Same PeerHost.exe under Mono on Linux with shim: load + boundary log (this).
3. Wire engine in shim: PNRP link-local cloud UDP 3540 vs XP seat capture.
4. Grouping records = registry/profile sync payload (Castle shape).

## Wire piece (2026-12-31 continuation)
`shim/pnrp_wire.{c,h}`: MS-PNRP v4 SOLICIT (0x01) / ADVERTISE (0x02)
encode+decode from open spec: 12-byte header (FieldID 0x0010, len 0x000C,
0x51, v4.0, type, message ID), HASHED_NONCE 0x0092/0x0018+20B,
ADVERTISE acked 0x0018/8 + PNRP_ID_ARRAY 0x0060 (32B IDs) + nonce.
Network byte order, 4-byte element boundaries.
`tests/pnrp_wire_test.c`: roundtrip + truncated-reject + UDP IPv6 ::1:3540
SOLICIT->ADVERTISE loopback simulation. Container sandbox blocks UDP send
(EPERM, logged exact); GitHub Actions run must pass UDP for green.
Still membrane, established=false: no XP/Windows seat register/resolve yet.

## Wire piece 2 (2027-01-01 continuation)
REQUEST (0x03, NONCE 0x0093/20B 16-byte nonce + PNRP_ID_ARRAY),
FLOOD (0x04, FLOOD_CONTROLS 0x0043 len7 D-bit + VALIDATE_PNRP_ID 0x0039
+ ROUTING_ENTRY 0x009A + IPV6_ENDPOINT_ARRAY 0x009E flooded list),
Encoded CPA encode/decode (little-endian internals, C/A flags, service
address list 18B entries, payload header, opaque pubkey/signature tail),
ROUTE_ENTRY = 32B PNRP ID + CPA. Shim PeerPnrpRegister now builds
CPA/route/FLOOD bytes and logs lengths (no socket, no seat).
Tests: request/flood/cpa/route roundtrips + corrupt-length rejects.
XP VM deleted by Mikal 2026-12-31; no seat proof, established=false.
Next: ACK + LOOKUP/AUTHORITY, then a real Windows 7 seat register/resolve
capture (XP x64 only had PNRP v1; HomeGroup stack is v4).
ACK (0x09) + LOOKUP (0x0B controls/target/validate/flagged-path) codec,
peer cache (insert/find/closest over route entries), and full UDP
cache-sync conversation test SOLICIT->ADVERTISE->REQUEST->ACK->FLOOD->
cache insert. Remaining functional gaps: AUTHORITY/INQUIRE, CPA signing
+ validation (pubkey/signature still opaque), PNRP ID derivation from
peer name, cloud join/leaf-set maintenance, grouping graph records
(MS-PPGRH/PPSEC), HomeGroup trust (MS-HGRP), real seat register/resolve.

## Wire piece 3 (2027-01-01 iteration)
SHA-1 + PNRP ID derivation per [MS-PNRP] 3.1.4.4.1 (authority "0" or
40-hex, classifier UTF-16LE hash, P2PID formula, service-location low
half), CPA->ID reconstruction, INQUIRE (0x07 flags/validate-id/nonce)
and AUTHORITY (0x08 acked/flags/route-entry) codec. Shim now keeps an
in-process registry/cache + IPv6 UDP socket: PeerPnrpRegister derives
the ID, builds CPA/FLOOD, sends toward ::1:3540 best-effort;
PeerPnrpResolve finds the registered name in cache and returns the
loopback endpoint. PeerHost registers/resolves "0.CastleTest".
Still membrane established=false: no cloud join/leaf set, no CPA
signing/validation, no grouping/HomeGroup, no real Windows seat.
Next: cloud join cache-sync against a second node process, CPA
signature, grouping records.
