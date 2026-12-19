# nornnt-mem — the Memory Norn

The second NornNT prototype: one Norn, one small, well-defined subsystem
— virtual memory and allocation. This is the subsystem every Windows
application uses from its first breath: `VirtualAlloc` bottoms out in
`NtAllocateVirtualMemory`.

## What it is

NornNT is an NT subsystem, LSW-like in purpose and substantially more
capable through adaptive, learning components. It is NOT a game with an
operating system attached: the operating system compatibility layer is
the actual product. The Memory Norn is one adaptive subsystem component
inside that stack. It understands its assigned API contracts, observes
actual execution, learns recurring behavior, remembers successful
adaptations, recognizes when previous adaptations stop being valid,
shares useful discoveries, and improves compatibility without abandoning
Windows semantics.

## What it does

- Owns `NtAllocateVirtualMemory`, `NtFreeVirtualMemory`,
  `NtProtectVirtualMemory`, `NtQueryVirtualMemory`,
  `NtReadVirtualMemory`, `NtWriteVirtualMemory`.
- Observes every invocation as an `ApiEvent`, encodes it into a pattern
  (api, size class, protection, allocation type, caller) + a perception
  vector for the brain.
- Learns which patterns succeed. After `SYNTH_THRESHOLD` (10) successes
  of one pattern, and only if the Verifier approves, it starts reusing a
  previously freed region for repeated allocations of the same shape
  instead of calling the real handler. That is a region cache — the same
  adaptation a real allocator makes with a free list.
- Never reuses a region it has not seen freed, and never a region that
  is live. Free, protect, query, read and write are never synthesized:
  they must actually happen.
- Maintains a live-region model of the address space, shared with the
  Verifier, so a proposed synthesis is checked against the actual
  address space.
- Attributes later failures to past adaptations: a synthesized region
  that fails a later read, or a protection change that breaks a later
  read, earns severe negative feedback and the responsible pattern must
  re-prove itself.

## Fitness objective

Increase correctly functioning Windows compatibility.

- Rewarded: correct API behavior (Ok → reinforce +1.0, satisfaction
  +0.1), validated compatibility improvements (a proven pattern reused
  = reduced overhead without semantic regressions), recovery from
  previously failing conditions (a pattern that re-proves itself
  synthesizes again).
- Penalized: incorrect return values (a pattern that starts failing
  stops synthesizing immediately), broken object lifetimes
  (synthesizing a live/overlapping address is blocked by the Verifier;
  a synthesized region that fails a read → severe feedback -2.0,
  competence -0.5), invalid adaptations (a protection change that
  breaks a read → the pattern is marked harmful), regressions caused by
  its decisions.
- Anti-cheating: the tests drive a real simulated address space and
  check every synthesized address against it; the Verifier rejects
  synthesis for anything but allocate, rejects overlapping addresses
  using the live-region model, and rejects protection downgrades. The
  Norn never returns a constant — synthesis requires >= 10 observed
  successes of that exact pattern plus a genuinely freed region of
  matching shape.

## The three product principles

1. Windows applications come first. They see Windows-compatible APIs
   and behavior. They shouldn't need to know Norns exist.
2. Norns improve the implementation internally. They observe execution,
   learn patterns, adapt permitted integration behavior and share
   discoveries.
3. Correctness never depends on a Norn guessing correctly. The
   Verifier enforces contracts, and the subsystem falls back to its
   ordinary implementation (PassThrough) whenever an adaptation isn't
   trustworthy.

## Test

```bash
cargo test -p nornnt-mem
```

The key test is `learns_allocation_pattern`: it feeds 100 synthetic
`NtAllocateVirtualMemory` events through the Norn and a simulated
address space, and asserts the Norn's decisions change from
PassThrough to Synthesize once a pattern has proven itself — and that
every synthesized address was a region the sim had freed. That
decision change, measured against a real simulated address space, is
the prototype's evidence that a Norn can learn.

## Runtime integration and limits

- The root `orakernel` package wires `NtAllocateVirtualMemory`,
  `NtFreeVirtualMemory`, and `NtQueryVirtualMemory` through `src/norn.rs`.
  `NtProtectVirtualMemory`, `NtReadVirtualMemory`, and
  `NtWriteVirtualMemory` are not currently routed to this Norn by live
  dispatch.
- It does not propose `ModifyArgs` for memory calls: changing an
  allocation's size or protection would change Windows semantics, and
  the Verifier would block a downgrade anyway. The adaptation it makes
  is reuse of a freed region, nothing more.
- The runtime can record a cross-subsystem signal when a caller creates
  synchronization and then allocates memory. Signals are currently exposed
  for inspection; they are not yet fed back into either Norn's learning.
