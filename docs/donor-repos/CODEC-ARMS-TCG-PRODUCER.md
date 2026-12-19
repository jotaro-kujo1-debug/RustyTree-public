# Codec / arms — Rust values crossing, TCG producer tax

Relay graded 2026-12-14. Pattern only, no code copied, nothing live-proven
by this card. Relevance: RustyTree program strings — what crosses the
membrane/NK boundary, and what actually throttles it under TCG.

## The correction that holds

What crosses is not syscalls. It is Rust values: NK emits program strings
and task arms as Rust types, and those are the coordination payload.
Under TCG the producer is emulated — every String constructed, match arm
dispatched, arm serialized inside NK's Rust runtime runs on translated
blocks. The strings/arms are a compute tax on the guest side of the
coordination protocol, not a syscall tax. That is the barrier.

## Two separate things; KVM fixes only one

1. **The wire contract** — versioned Rust-to-Rust codec/schema for strings
   and arms across the channel. Shared type registry, canonical
   serialization, version negotiation, error/retry semantics. Written
   regardless of accelerator; KVM does nothing here. Germline: both sides
   agree on layout and evidence level, and an emitted arm is PENDING until
   the host ACKs it — the ACK/NACK state machine attaches to the arm's
   lifecycle, ACK (accepted) never conflated with COMPLETED (work done).
2. **The producer rate** — NK's Rust generating strings/arms plus guest
   ring processing. TCG: translated. KVM: native CPU. KVM does not open
   a barrier; it removes emulation from the producer so strings/arms come
   out at native rate.

The path that "just needs written" is the codec, and it is not optional:
without it strings/arms have no stable shape across the boundary and the
ledger cannot attribute which nucleus emitted what. KVM makes guest-side
generation fast enough that the codec is not the only throughput limit;
it does not make the codec unnecessary.

## Structural point

If strings/arms originate inside NK, part of the coordination loop — the
cytoplasm, the ledger writes — sits behind the accelerator boundary.
Under TCG the cell's own signaling is throttled, not just its syscalls.
That is why the trivial-offload list looked sparse: counting calls when
the emitter was slow. KVM moves the emitter to native speed; codec and
attribution still have to exist.

Tiering, same protocol both ways:
- TCG: batch arms to amortize the crossing.
- KVM: stream.

## Grade against current RustyTree state

- A- diagnosis. Matches live evidence: NK session ack took ~991-1061s of
  TCG wall to reach spawns=15; the membrane side answered in ms. The
  producer, not the wire, is the tax.
- The codec already exists in miniature and is proven: NKAR/NKAA v2
  (door + payload + SHA-256, fail-closed validation, monotonic
  request_seq, idempotent replay) and knock v2 (launch/epoch/dep binding,
  partial binding refused, never silent downgrade). Served only with
  door + nonempty payload + recomputing hash; bare served bit refused.
  That is the wire contract shape to generalize, not replace.
- Container has no /dev/kvm and no /dev/vhost-vsock: producer-rate fix
  and vsock transport are unprovable here. COM2 UART is the current
  channel; batching under TCG is already the de facto tier (one ack per
  escalation, not a stream).
- F as mechanism claim if read as "KVM opens the barrier": codec,
  attribution, ACK lifecycle, and never-guess doors remain required at
  any accelerator tier. Knowledge still never authority; an arm ACKed is
  accepted, not completed, not heart-backed.

## Next honest step

Generalize NKAR/NKAA v2 into the arm codec: arm = {launch_id, epoch,
dep_hash, request_seq, door, payload, answer_hash} with PENDING ->
ACK/NACK -> COMPLETED lifecycle in the supervisor journal, batched
emission under TCG. No new transport until a host with /dev/kvm exists
to prove producer rate.
