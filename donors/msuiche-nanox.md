# msuiche/nanokrnl — nanox thin emulator

- URL: https://github.com/msuiche/nanokrnl (emu/ = nanox)
- License: MIT (root LICENSE, Copyright 2026 Matt Suiche, read @c8a1555 2026-12-20)
- Status: pattern adopted, no code copied; glue slice in src/nanox_arm.rs
- Pieces: bespoke ~60KB wasm x86-64 emulator, boots kernel image
  directly in long mode (no BIOS/reset/real-mode), builds page
  tables/GDT/TSS/IDT/control registers, bootloader_api handoff,
  devices only what kernel touches (16550 UART, Local APIC +
  timer, PS/2), byte-port device for host service (9P at
  0x9F0/0x9F1), snapshot blob, GDB stub, trace-driven decode
  growth (Unknown opcode names next instruction to implement)
- Jobs: thin-emulator host shape for trimmed NK arms in-process;
  QEMU-lineage (Bellard shout-out on site) without QEMU weight
- Not adopted: nanox code itself, wasm/browser target, nanokrnl
  kernel (Suiche) as NT authority — jgarzik NK crates answer,
  genuine win32k/dwm stays in QEMU/NK guest stitch
- Blocker for full NK-in-nanox: NK expects UEFI GOP, storage,
  HID, shadow SSDT session devices nanox does not emulate;
  trimmed arms (object/registry/token) need none of those
