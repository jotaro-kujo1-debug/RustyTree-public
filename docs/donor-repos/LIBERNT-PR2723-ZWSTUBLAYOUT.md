# LiberNT PR #2723 — amd64 Zw stub layout (pattern only)

Source: LiberNT/LiberNT PR #2723 "[NTOS:KE] Give the amd64 kernel Zw
routines the Windows layout", MERGED, +234/-22. GPL-2.0-or-later /
ReactOS-derived: **pattern only, no code copied** into RustyTree/NK.

## Problem it solves
Some drivers (Avast `aswSnx` named) read the system-service entry
address and service number out of the *code bytes* of an exported
kernel `Zw*` routine, then enter services through that entry. Any
kernel whose Zw routines don't have the Windows byte layout sends
such drivers to a wrong address. LiberNT boot with Avast + NIC:
3/7 stopped before, 0/7 after.

## Layout contract (amd64, from the PR's kmtest ZwStubLayout)
- Each Zw routine: 32 bytes, 32-byte aligned.
- Fixed offsets: `+12` lea (48 8D 05), `+15` rel32 to common return
  linkage (a bare `ret`), `+20` mov eax,imm32 (B8), `+21` service
  number (ULONG), `+25` jmp rel32 (E9), `+26` rel32 to common
  service entry, `+30` ret (C3).
- Linkage and entry targets are identical across all Zw routines;
  service numbers are distinct per routine.
- Entry (`KiServiceInternal`, replacing `KiZwSystemService`):
  EAX = service number; stack carries interrupt frame ending with
  caller RSP (return addr, CS, RFLAGS, RSP), interrupts off. It
  builds the trap frame on top, takes service + argument size from
  the service table by number, and refuses an out-of-table number
  with `STATUS_INVALID_SYSTEM_SERVICE`.
- Test: kmtest ZwStubLayout **52 executed / 0 failures** on both
  Windows 11 and LiberNT-after (before: 18/11, 1 skipped). The test
  also enters a service through the extracted linkage+entry+number
  (ZwQueryInformationProcess succeeds, PreviousMode preserved) and
  with number 0xFFF (STATUS_INVALID_SYSTEM_SERVICE).
- Limits stated in PR: LiberNT service numbers differ from Windows
  (a driver reading the number from the routine gets the right one;
  hard-coded Windows numbers still fail); amd64 only; MSVC macro
  variant unbuilt.

## NK gap assessment (checked 2026-12-13, .scratch-nk/nk)
- NK Zw exports are generated Rust thunks
  (`kernel/syscall/mod.rs` define_zw_fn!: SMAP enter, PreviousMode=
  KernelMode, call Nt boundary, restore). They have **no** 32-byte
  Windows layout, no fixed number/entry offsets. A byte-reading
  driver would break on NK exactly as on pre-PR LiberNT.
- NK dispatch bounds already match KiServiceInternal semantics:
  `dispatch(index)` returns `STATUS_INVALID_SYSTEM_SERVICE` for
  `index >= SERVICE_COUNT`, selftested (oob index check in
  syscall/mod.rs). In-range absent service stops the system naming
  it (loud trap, no fake success).
- To close the layout gap NK would need asm Zw stubs (32B aligned,
  offsets above) jumping to a KiServiceInternal-equivalent that
  builds its trap frame from the interrupt frame and dispatches by
  EAX with table bounds — a kernel-side change in upstream NK, not
  RustyTree membrane code. Recorded as pattern/requirement; not
  implemented here, no NK boot claim changed (heart canonical).
