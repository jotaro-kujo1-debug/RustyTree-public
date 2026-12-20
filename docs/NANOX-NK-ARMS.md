# Trimmed NK arms inside nanox-shaped thin emulator

Mikal, 2026-12-20: "with nanokrnl's nanox, couldn't you just
stuff nk in there if you trimmed it". Yes — trimmed. This doc
records the cut and the first glued slice.

## Sources read

- msuiche/nanokrnl @c8a1555, emu/ (nanox): MIT. ~60KB wasm
  x86-64 emulator, direct long-mode boot, no BIOS/reset,
  UART/APIC-timer/PS2 only, byte-port host-service device
  (9P 0x9F0/0x9F1), trace-driven decode growth.
- jgarzik/nk @d629c20: MIT no_std Rust NT kernel, portable
  lib/ crates already vendored under third_party/ and linked
  (nk-object, nk-registry, nk-security, ...), nk_stateful.rs
  answers object/hive/token/ALPC from live state.

## The cut

Full NK in nanox does not fit today: nkkrnl expects UEFI GOP
framebuffer, storage/HID drivers, per-session shadow SSDT,
genuine win32k/dwm/LogonUI. Nanox emulates none of that, by
design. That work stays where it is proven: QEMU/NK guest,
heart-backed stitch slices (monitor, CreateWindowEx, queue,
callback).

Trimmed NK arms fit: object directory, registry hive, token/
SID, ALPC, apiset, executive — pure-logic lib crates, already
linked, no devices needed. Nanox shape gives them a thin
in-process host: RAM + CPU slice + UART/APIC device state +
one byte-port arm channel, instead of a guest boot or a file
witness.

## Slice landed (src/nanox_arm.rs)

- NanoxArmHost: RAM (4MiB default, nanokrnl prompt size),
  regs/rip/rflags, machine_mode/cpl, UART tx/rx queues,
  APIC timer countdown, counters.
- boot_long_mode(entry, rsp): nanox boot shape, no reset.
- CPU slice stub, honest: NOP, MOV AL,imm8, OUT/IN imm8
  port, INT3 trap, HLT; anything else StepResult::Unknown
  (byte) fail-closed, RIP outside RAM Fault. Not nanox, does
  not decode NK kernel code, no paging/ring transitions.
- Arm channel ports 0xF2 data / 0xF3 status (nanox 9P-port
  shape, distinct numbers): frame RTNA + op + corr +
  payload; response echoes op/corr with status.
- Ops answered by linked NK crates via nk_stateful:
  OP_ARM_OBJECT_LOOKUP 0x2301 (nk-object tree, link follow),
  OP_ARM_HIVE_QUERY 0x2302 (nk-registry live hive),
  OP_ARM_TOKEN_SYSTEM 0x2303 (nk-security SYSTEM token).
  Bad magic / unknown op rejected and counted, never fake.
- Without nk-native: seed/dispatch honest NotImplemented
  through nk_stateful; host/channel still compile.

## Evidence

cargo test --lib: 169 passed, 0 failed (164 before + 5
nanox_arm). Channel answers: \GLOBAL??\RustyTree0 resolves
through nk-object link to object id 42; hive
Machine\Software\RustyTree Build = "nanox-arm"; SYSTEM SID
S-1-5-18, integrity 16384. Membrane, not heart-backed:
answers from linked lib crates in-process, no booted kernel.

## Next, in order

1. ALPC + apiset ops on the arm channel (same dispatch).
2. CPU slice growth trace-driven only if a real arm binary
   needs it; otherwise channel is the product, stub stays.
3. Weaver dual-run arm answers vs guest stitch answers,
   divergence fail-closed, per-operation cutover.
4. Snapshot/restore host state (nanox NXS1 shape) for
   checkpointing arm state across shell restarts.
