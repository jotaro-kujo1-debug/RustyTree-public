# Puppeteering NK from nanokrnl

## The architecture

Reuse the existing nanokrnl/NK adapter arms. Do not link the bare-metal NK kernel into the Linux process and do not reimplement NK's NT semantics in nanokrnl.

- **NK** remains the NT kernel authority inside its existing UEFI/QEMU guest.
- **nanokrnl / orakernel** is the host-side puppeteer: it provisions and starts the guest, owns its lifecycle, connects the control/telemetry channel, and maps approved host services.
- **The existing NK adapter** remains the boundary: bounded observations flow into the Norn event bus; narrowly scoped controls flow back only after capability negotiation and explicit enablement.
- **Norns** observe and propose; they do not directly mutate guest kernel state.
- **QEMU** remains the VM owner. No second hypervisor or duplicate kernel implementation.

## Reuse discovered in upstream NK

At upstream `jgarzik/nk` commit `d629c20b38ddab86c138699ca2a3c8fb646415df`:

- `tools/boot_test.py` already provisions OVMF, builds the EFI system partition, boots QEMU, captures serial output and judges the kernel.
- The same harness already supports a bidirectional COM2 UART using `serial2 = true`, QEMU's `isa-serial,index=1`, and a Unix stream socket at `ser2.sock`.
- NK's `kernel/selftest/serial.rs` already opens the COM2 interface through the real `serial.sys` stack, writes a host-bound payload and reads a host reply. This is a proven bidirectional guest-to-host path, not just debug output.
- The current host peer in `tools/boot_test.py` only performs a fixed HELLO exchange. It is a transport proof, not yet a general command protocol.

This means we do not need to begin with IVSHMEM, virtio-vsock, or a new device driver. Use the already-working COM2 path for the first live control/telemetry bridge. A faster shared-memory transport can be added later behind the same `ChannelTransport` trait.

## What this branch implements

`src/nk_adapter.rs` gains `UnixStreamTransport`, a host-side stream implementation for the existing NKVC framed protocol. It:

- connects to the QEMU `ser2.sock` chardev endpoint;
- buffers partial UART reads until the full 24-byte NKVC header and declared payload arrive;
- preserves additional coalesced frames for subsequent reads;
- uses the existing `ChannelTransport` / `NkChannelSession` API, so the adapter and Norn policy do not change with transport location;
- reports closed sockets, oversized frames and backpressure instead of silently accepting partial writes.

Unit tests cover split frames and multiple frames coalesced into one stream read.

## What remains after the first live puppeteer runtime

The host process/lifecycle and raw COM2 self-test path are now implemented in this branch (see below). The upstream guest still exchanges only its fixed test strings; it does not yet speak NKVC, advertise channel offers, emit NK observations, or accept control requests.

Next implementation sequence:

1. **Guest protocol endpoint in NK:** extend the existing COM2 serial self-test path into a bounded, versioned NKVC endpoint while retaining the real `serial.sys`/`serenum` path.
2. **Read-only first:** emit a boot-ready event and real kernel observations; nanokrnl receives them into `NkAdapter::observe`, then the existing Norn tick drains them into the event bus.
3. **End-to-end test:** host starts guest -> guest sends a sequenced observation -> adapter receives it -> Norn event bus sees it. Test disconnect, malformed frames, replay/sequence errors, and bounded-queue overflow.
4. **Controls remain disabled:** do not enable scheduler/memory controls until the read-only path is proven and the operator explicitly authorizes a separate control milestone.

## Evidence boundary

- Upstream NK COM2 fixed-payload round trip: implemented in upstream code and included in its boot harness scenarios.
- RustyTree host-side NKVC stream transport: implemented in this branch; final-head CI passed 11/11 adapter tests (run 49197680926).
- General NKVC endpoint inside NK: not implemented.
- nanokrnl-owned guest lifecycle/pupeteer process: not implemented.
- Live NK telemetry/control through the adapter: not implemented.
- Norn guest execution: not demonstrated.

The intended result is **nanokrnl puppeteering NK**, not nanokrnl pretending to be NK. NK remains the source of NT semantics; nanokrnl's existing arms become the host-side control plane and service boundary.

## First actual puppeteer runtime added

The branch now adds a real host process path, not only a socket transport:

- `tools/nk_puppeteer.py` imports the upstream NK `boot_test.py` modules and reuses its scenario selection, ESP builder, OVMF paths, CPU policy, and QEMU command builder. It starts the persistent QEMU guest with the upstream x86_64 serial scenario, COM2 socket, and QMP socket. It does not duplicate the EFI image builder or firmware logic.
- `src/nk_puppeteer.rs` owns the Python supervisor child, waits for the QEMU COM2 socket, connects the existing `UnixStreamTransport`, answers the exact guest marker emitted by NK's `serial.sys` + `serenum` self-test, queries QMP status, and shuts the guest down through QMP.
- `src/bin/nk-puppeteer.rs` exposes this as a separate `nk-puppeteer` executable so the existing native PE runner is not overloaded with VM lifecycle responsibilities.
- The raw UART probe is deliberately separate from NKVC framed mode. It proves a real guest-to-host byte and host-to-guest reply through the guest's actual serial driver stack; it is not mislabeled as NT telemetry.
- Parent-death handling is installed for the supervisor and QEMU so an abruptly terminated nanokrnl puppeteer does not leave an orphan guest.

Run from a RustyTree checkout:
```sh
cargo run --bin nk-puppeteer -- --nk-source /path/to/nk
```
Requirements are the upstream NK source checkout, its build prerequisites, QEMU, and the OVMF files documented by NK. The run directory and `serial.log`/`qemu.err` evidence are kept under `target/nk-puppeteer/`.

### Current control boundary

The runtime only answers NK's fixed serial self-test string. It does not negotiate NKVC, publish fabricated observations, or call `NkAdapter::enable_control`. The adapter's control lane remains disabled by default. The matching guest-side NKVC endpoint and first genuine NK observation into Norn are still outstanding; only after that read-only path is proven should any reversible control capability be considered.
