# lx-services/nested-wsl-bridge — nested WSL socket bridge

Membrane only, container-tested, established=false. No PC/guest touch.

Relevance plain: host Fedora owns nested WSL Ubuntu kernel; interop
calls become host calls. RustyTree stays pattern archive; this is
starting point (Mikal 2026-12-24).

Chain: WSL Ubuntu (L2, paravirtualized, NAT + sockets already
offered) --AF_VSOCK CID 2 port 40001--> guest Windows forwarder
(AF_HYPERV, service GUID 00009c41-facb-11e6-bd58-64006a7986d3,
registry GuestCommunicationServices entry needed guest-side)
--IVSHMEM ring record--> host Fedora ring reader. Socket is
doorbell/control; payload record rides shared ring pages guest
grants once. No direct WSL->Fedora kernel call exists; search
2026-12-24 found pieces only (virtio-fs, Kata vsock+virtio-fs,
WSL interop vsock 50000s, SMC ivshmem, DVH research, KVM relay
RFC), no shipped nested-kernel-to-outer-host project.

Built: `nested_wsl_bridge.py` — bounded record codec (magic RTNW,
kind interop-call/result/seat, session, seq, FNV checksum,
64KiB cap, torn/drift/checksum refuse whole), `WslVsockClient`
(real AF_VSOCK when present, injected stub in tests),
`GuestForwarder` shape model (validate, ring write, result),
`HostRingReader` (established=false).
Test: `test_nested_wsl_bridge.py` loopback socketpair stub e2e.

Interop cache (2026-12-24): kinds 10 push / 11 pull / 12 served.
WSL pushes changed state (`epoch=<n> lsn=<n>` header, `key\tvalue`
rows), guest `GuestInteropCache` serves, Fedora pulls since-LSN
(served header `epoch=<e> head=<h> established=false`, rows
`lsn\tkey\tvalue`). Same envelope semantics as svc86 seat: strictly
increasing LSN per epoch, duplicate/stale refuse whole atomically,
newer epoch resets, gap labelled by head jump. Forwarder routes
cache kinds only when a cache is wired; refused record writes no
ring bytes and consumes no LSN. Stream split/coalesce covered.
Test: `test_interop_cache.py` PASS=22.

Fedora puller (2026-12-24): `FedoraCachePuller` consumes kind-12
served rows into host/seat truth. Epoch adopted explicitly
(adopt resets; served epoch other than adopted refuses whole,
stale or newer -- resync is a decision, never silent), head
regression / replay LSN / LSN beyond head / head beyond rows
(push ack is not truth) / unsorted / dup key / established=true
all refuse whole atomically, truth untouched. applied advances
to head only after rows land; LSN gaps accepted. Stream intake
buffers split frames, applies coalesced frames in order, served
seq strictly increasing; `pull_once(sock)` exact-read form.
Test: `test_fedora_puller.py` PASS=31 (unit + split/coalesce +
e2e WSL push -> guest cache -> Fedora pull through forwarder).

Cache tombstones (2026-12-24): empty value = delete (grammar
previously refused, so no collision with real data). Guest
retains the tombstone at its LSN so pull-since serves the
delete to a puller already holding the key; puller removes it
from host truth atomically, unknown-key delete is a no-op with
applied still advancing, later set resurrects, epoch reset
clears tombstones, dup set+delete in one batch refuses whole.
`WslVsockClient.cache_push` takes None as the delete value.
Test: `test_cache_tombstone.py` PASS=16 (guest + puller + e2e
WSL set -> pull -> delete -> host truth key gone).

Limits: stub transport, python forwarder model not guest service,
ring is bytearray not IVSHMEM BAR2, no custom WSL kernel, no
interop handler, cache and puller truth are in-memory python
models (no guest service, no persistence, puller not yet wired
to seat/plasma-shell paint), no live guest/WSL/Fedora run.
Next: guest forwarder service + WSL client run between guest and
WSL (allowed 2026-12-24), puller truth into seat paint, then host
ring reader on real IVSHMEM.

## dotnet_sandwich.py — .NET sandwich channel (membrane)

Kinds 4-9 added to the RTNW record: registry ask/answer (4/5),
UE-V apply/capture (6/7), managed callback invocation/result (8/9).
Host Mono asks, guest genuine .NET answers (labelled in-memory stub
here); callback is guest event -> host Mono delegate, the mono-split
reverse-callback shape. Session/seq/checksum/torn/oversize/malformed
refuse whole, nothing written. C# twin:
`lx-services/mono-split/SandwichChannel.cs`, golden frames byte-exact
in `test_dotnet_sandwich.py`. Membrane only, established=false.
