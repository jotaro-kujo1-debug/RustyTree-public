# NK hosted adapter boundary

## Purpose

Use RustyTree's existing Norn Kernel as the supervisory and observation layer for
the external `jgarzik/nk` NT kernel. This is an integration boundary, not a claim
that NK is already running inside RustyTree.

## Why a boundary is required

NK is a `#![no_std]` x86-64/arm64 bare-metal kernel with a UEFI loader,
architecture-specific trap/paging/interrupt/context-switch code, and a portable
`lib/` layer. The portable library components can be host-tested; that does not
make `nkkrnl.exe` itself a userspace library. Linking the whole kernel into
orakernel would require a substantial hosted port of its architecture and
platform assumptions.

## Current RustyTree implementation

`src/nk_adapter.rs` provides:

- A bounded, thread-safe observation ingress for NK telemetry.
- Sequence numbers and overflow/drop counters.
- Domain, event code, NT status, PID/TID, duration, and scalar result fields.
- Forwarding from the adapter queue into the existing Norn Kernel event bus.
  The Norn tick path drains this queue immediately before `Kernel::advance`.
- A bounded outbound control-request queue.
- Capability negotiation and explicit control enablement. Control defaults
  disabled; renegotiation disables it again.
- A registered `NkSupervisor` subsystem in the existing Norn Kernel. It watches
  NK-origin scheduler telemetry and, after three consecutive failures, proposes
  the conservative `Balanced` profile. This is capability-gated and rate-limited
  to one proposal per ten seconds.
- A framed logical-channel protocol (`NKVC`) with versioned channel offers,
  bounded frame sizes, sequence numbers, and explicit channel negotiation.
- A `ChannelTransport` interface whose only job is moving opaque frames.
  `NkChannelSession` and the caller-facing message API do not know where the
  peer lives. `LocalTransport` is the bounded in-process reference backend;
  `UnixDatagramTransport` adds a nonblocking Unix-domain datagram backend for
  separate local processes. Its current frame limit is 60 KiB; larger transfers
  need a future stream/shared-memory lane. Shared-memory and VM backends can
  implement the same trait without changing the NK/Norn message contract.
- Logical telemetry and control channels, including serialization/deserialization
  of NK observations and high-level Norn control requests. The session
  demultiplexes channels so a telemetry reader does not consume control messages.
  Backpressure retains queued Norn controls instead of silently discarding them.

The control requests are intentionally high-level (scheduling profile and
memory-pressure hint). A future NK transport must translate them only where NK
advertises matching capabilities. The adapter does not issue privileged
operations, write NK memory, or assume unsupported kernel hooks.

## Data flow

```text
NK telemetry source
      |
      v
ChannelTransport backend (LocalTransport reference backend implemented)
      |
      v
NkAdapter::observe
      |
 bounded observation queue
      |
      v
norn::tick_dt -> drain_into_kernel
      |
      v
existing Norn Kernel event bus -> registered Norn subsystems

Norn-side policy / operator
      |
      v
NkAdapter::propose_control
      |
 capability + enablement checks
      |
      v
bounded control queue -> NkChannelSession::pump_controls -> control channel -> NK endpoint
```

## Proof status

- Adapter API and RustyTree-side event-bus integration: implemented in this
  branch.
- Logical framing, channel negotiation, channel demultiplexing, and local
  end-to-end telemetry/control round trips: implemented, with unit tests added but not executed in this session.
- Unix-domain datagram transport: implemented; the local pair path has an end-to-end test added but not executed in this session.
- Shared-memory, IVSHMEM, and network transport backends: not implemented.
- Channel capability intersection currently receives peer offers through the session API; an on-wire discovery/handshake is still needed for independently launched peers.
- NK hosted execution inside RustyTree: not demonstrated.
- Control delivery to a live NK instance: not demonstrated.
- Automatic Norn supervisor policy: wired as a conservative seed rule, but it
  cannot act until a live transport negotiates scheduler-control capability and
  control is explicitly enabled.

The first live milestone should be a read-only NK telemetry session proving
that real NK events reach the Norn event bus. Only after that should a transport
enable one narrowly scoped control capability and verify the round trip.
