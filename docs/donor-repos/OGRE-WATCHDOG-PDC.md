# ogre-watchdog pattern evaluation for PDC/Zim/NornOT

Source: https://lib.rs/crates/ogre-watchdog ,
https://docs.rs/ogre-watchdog/latest/ogre_watchdog/ ,
https://github.com/zertyz/ogre-watchdog/tree/156dccce98cd867a7a8e0cf4f90ed91c1887c9cd/
Version 0.1.1 (2025-09-20), 2 releases. Pattern only, no code copied, crate not adopted.

## What it is
Portable (Linux + Windows) Rust watchdog, single internal thread,
O(1) per-work tracking, one time read per tick, buffer reuse.
Design target kHz event-driven services, sub-ms work units,
fail-fast if code wedges. Hooks trait, compile-time inlining:
on_started / on_stalled (exactly once per unit crossing
stall_threshold; optional demotion feature lowers OS thread
priority) / on_recovered (stalled then finished before
meltdown) / on_meltdown (final callback, must process::exit).
Hooks must be non-blocking, no app locks/heavy alloc/blocking IO.
Dead-letter repository pairing suggested.

## Fit for RustyTree PDC (0x14F ~1202s)
Steal pattern:
- Two thresholds: stall (feed/escalate early, exactly once per
  episode) << meltdown (watchdog deadline). Zim at-risk at
  half window + NornOT feed at 5% period already approximates;
  add exactly-once stalled receipt per episode + recovered
  receipt when serial/CPU progress resumes.
- Non-blocking hooks: Zim assess / NornOT tick must never block
  on VM/serial IO in the watchdog path.
- Demotion instead of kill: starved TCG executor gets priority
  demotion / vCPU throttling consideration, not VM exit.
- Dead-letter: doors that repeatedly stall PDC go to Grendel
  dead-letter, not retried blindly.

Reject:
- Crate adoption: 0.1.1, ~71K SLoC deps, kHz/sub-ms target vs
  1202s PDC period; our Python Zim/NornOT already cover shape.
- on_meltdown process::exit semantics: exiting heart/NK on PDC
  meltdown destroys the cell; meltdown = snapshot/escalate/
  controlled restart decision by boss gate, never watchdog exit.
- Async executor assumptions: NK callbacks are kernel-side,
  exact pdc.sys callback still to identify in NK lane.
