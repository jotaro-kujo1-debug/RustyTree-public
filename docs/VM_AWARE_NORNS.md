# VM-aware Norns: fastest KVM + TCG path

Status: implementation plan, not a claim that a VM bridge is already running.

## Decision: keep QEMU as the VM owner

Do not build separate KVM and TCG execution engines or a Rust hypervisor abstraction first. Use one QEMU machine definition and select its accelerator:

- KVM: `-accel kvm` when available.
- TCG: `-accel tcg` as the portable/fallback execution engine.

QEMU already owns the CPU execution loop, guest RAM, devices, interrupts, and accelerator-specific details. RustyTree should integrate at QEMU's stable machine/device boundary. This gives both accelerators the same guest-facing Norn transport and avoids duplicating the VM control plane.

## Architecture

```text
Linux host
  RustyTree / nanokrnl
    Host Norn coordinator
      NT semantic state + policy
      VM lifecycle / QMP client
      Guest channel endpoint
      Shared-memory ring (later)
             |
             | QMP: lifecycle/configuration, not hot-path data
             |
           QEMU
       accelerator selector
        /             \
     KVM               TCG
        \             /
       common virtual devices
       virtio-serial (first)
       shared-memory device (later)
             |
        Windows guest
       Guest Norn agent
       NT-aware operations
```

The host remains authoritative for Linux resources. The guest agent is a participant, not a second authority over host processes or host memory.

## Control and data planes

### Control plane (first milestone)

Use QMP for start/stop, reset, status, device discovery, and accelerator diagnostics. QMP is not the syscall path and must not carry high-frequency NT events.

### Guest control channel (first milestone)

Use a virtio-serial port for a framed, versioned host<->guest protocol. It works with both KVM and TCG because QEMU presents the same device independent of accelerator. Reuse the existing RustyTree logical-channel framing/transport concepts where practical; do not invent a second message format.

Minimum messages:
- HELLO(version, guest build, capabilities)
- HEARTBEAT(sequence)
- NT_EVENT(sequence, type, object id, payload)
- NT_REPLY(sequence, status, payload)
- TRACE(sequence, timestamp, event)
- QUIESCE / RESUME

Every message carries a protocol version and sequence number. Bound frame sizes, reject unknown mandatory message types, and make reconnect/reset explicit.

### Shared data plane (second milestone)

After the serial prototype works, add a shared-memory ring for bulk state and high-rate observations. QEMU can expose shared memory to the guest under either accelerator (for example, an IVSHMEM device). Use a small doorbell/notification path for ring indices; batch notifications and avoid one interrupt per record.

Shared memory does **not** eliminate all VM exits. Device notifications, privileged guest operations, and emulated devices can still exit. The goal is to keep bulk payloads out of the control channel and amortize notifications.

## Ownership rules

- Host Norns: canonical host-side NT policy/state, resource mediation, VM lifecycle, audit/tracing.
- Guest Norns: guest-local NT observations and guest-local coordination; report proposals/events to host.
- nanokrnl: executes the host-side runtime and dispatches host NT operations; it does not become a hypervisor.
- QEMU: CPU execution, guest physical memory, virtual devices, and accelerator implementation.
- KVM/TCG: interchangeable QEMU accelerators, not separate RustyTree semantic implementations.

Do not let both sides independently mutate the same authoritative object. Define ownership and sequence/ack rules per message.

## Fastest implementation sequence

1. **Inventory existing work before coding.** Check current RustyTree QMP, virtio, Unix-socket, channel framing, and NK adapter code. Reuse the existing framed logical channel if it can be transported over a QEMU chardev.
2. **Boot one unchanged guest under TCG.** Start QEMU with a virtio-serial port and prove HELLO/HEARTBEAT round-trip. TCG first gives a baseline that does not depend on host virtualization support.
3. **Run the same image/config under KVM.** No protocol or guest-agent changes should be needed. Record accelerator selection and QEMU version.
4. **Add a host Norn endpoint.** Route only explicitly defined NT semantic messages; initially use a harmless query/trace operation, not arbitrary host memory access.
5. **Add IVSHMEM/shared ring only after measurements show serial is limiting.** Reuse QEMU's device; do not implement a PCI device or shared-memory protocol from scratch.
6. **Measure.** Capture round-trip latency, throughput, notifications per batch, guest exits where available, CPU cost under TCG and KVM, reconnect/reset behavior.

## Acceptance gates

- Same guest image and protocol pass on QEMU TCG and KVM.
- Host can detect which accelerator is active; guest protocol is accelerator-agnostic.
- Guest reset/reconnect cannot leave stale NT object ownership or accept replayed sequence numbers.
- Malformed/oversized frames are rejected.
- No claim of "zero VM exits"; publish measured exit/notification behavior.
- No direct host-memory mapping into the guest without an explicit, bounded shared-memory contract.

## Explicit non-goals

- Writing a hypervisor.
- Replacing QEMU's KVM or TCG execution engines.
- Making every NT syscall cross into a VM.
- Treating QMP as a high-frequency RPC bus.
- Assuming IVSHMEM is automatically zero-copy, zero-exit, or secure by itself.


## Existing RustyTree pieces discovered (reuse, don't duplicate)

The current tree already has `src/oracle.rs` with `OracleTransport::{Unix,Tcp,Vsock}`, a 4-byte little-endian length-prefixed UTF-8 JSON frame, and a registry-query request/response path. `tools/oracle-vm.sh` already invokes the oracle test over VSock or TCP. This is a real starting transport, not a blank slate.

Fastest next implementation should therefore be:

1. Extend the existing oracle framing/protocol with HELLO and HEARTBEAT, preserving the current 4-byte framing and bounded-frame checks.
2. Reuse Unix/TCP transport for the first TCG round-trip. It avoids assuming a vhost-vsock backend is available under TCG.
3. Test VSock under KVM using the existing transport implementation and VM setup.
4. Only then add a QEMU virtio-serial chardev adapter if it is needed for a uniform guest transport, or IVSHMEM if measured throughput requires a shared ring.

Important correction to the initial sketch: do not assume VSock is equally available in every QEMU accelerator/backend configuration. Keep transport selection explicit and test the actual QEMU device/backend combination. The protocol must remain independent of whether bytes arrive over Unix, TCP, VSock, or a virtio-serial bridge.

The existing oracle is currently a narrow registry query client; it is **not yet** a general bidirectional Norn event channel, QMP lifecycle manager, guest Norn agent, or shared-memory ring. Those are the actual gaps.


The guest side also already exists in `tools/oracle-agent.ps1`: it accepts TCP or AF_VSOCK connections and serves the same framed registry-query request. Therefore the immediate proof-of-path is even smaller than a new guest agent: reuse this script and `src/oracle.rs`, launch the same Windows guest with TCG and KVM, and compare transport round-trips. What is missing is a persistent bidirectional session and general Norn messages; the current agent handles one request per accepted connection and only implements `registry.query`.
