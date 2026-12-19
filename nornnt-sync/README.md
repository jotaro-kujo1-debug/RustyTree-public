# nornnt-sync — the Synchronization Norn

The first NornNT prototype: one Norn, one small, well-defined subsystem —
synchronization (mutexes, events, semaphores). This is the subsystem
Notepad literally needs: `CreateMutexExW` bottoms out in `NtCreateMutant`.

## What it does

- Owns `NtCreateMutant`, `NtCreateEvent`, `NtCreateSemaphore`.
- Observes every invocation as an `ApiEvent`, encodes it into a pattern
  (api, named?, caller) + a perception vector for the brain.
- Learns which patterns succeed. After `SYNTH_THRESHOLD` (10) successes
  of one pattern, and only if the Verifier approves, it starts
  synthesizing the cached handle for repeated patterns instead of calling
  the real handler.
- Never synthesizes a pattern it has not seen succeed, and never a pattern
  whose last outcome was `STATUS_OBJECT_NAME_NOT_FOUND`.
- Reward: Ok => reinforce +1.0, satisfaction +0.1; NAME_NOT_FOUND =>
  reinforce -0.3, curiosity +0.2; other errors => reinforce -1.0,
  competence -0.3. The Verifier rejects a zero handle, cross-subsystem
  reroutes, and any rewrite of `args[1]` (ObjectAttributes — it carries
  the security descriptor).

## Test

```
cargo test -p nornnt-sync
```

The key test is `learns_named_mutex_pattern`: it feeds 100 synthetic
`NtCreateMutant` events and asserts the Norn's decisions change from
`PassThrough` to `Synthesize` once the pattern has proven itself. That
decision change, measured in a test, is the prototype's evidence that a
Norn can learn.

## Runtime integration

The root `orakernel` package wires this Norn into SUD dispatch through
`src/norn.rs`. Live calls include `NtCreateMutant`, `NtCreateEvent`, and
`NtCreateSemaphore`; the runtime applies a proposed synthesis only after its
own handle-liveness checks. The Sync Norn does not own the SUD handler.

- It synthesizes cached handles only for patterns it has seen succeed
  with real handles. It does not invent behaviour for unknown patterns.
- The brain is a small spreading-activation network, not a full Creatures
  brain — see `nornnt` for what was simplified and why.
