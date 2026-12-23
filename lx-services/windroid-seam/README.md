# windroid-seam — x86_64 inverted-seccomp trap

Relevance: RustyTree one root/session/shell/profile, genuine DLLs native
on Linux. If this trap ports to x86_64, ordinary apps may not need the
NK guest mediator/seat/driver. Redundant pieces park side by side,
nothing snipped.

Pattern credit: winDroid (LemonFan-maker/winDroid, MIT License,
Copyright (c) 2026 winDroid Contributors), `src/trap/trap_arm64.cpp`:
snapshot host exec ranges, BPF `instruction_pointer` check, host IP
`SECCOMP_RET_ALLOW`, guest IP `SECCOMP_RET_TRAP`, SIGSYS handler decodes
SSN from stub bytes. Donor verified read-only at head 4c6d2f1.
This lane is own code for the x86_64 seam; no donor code copied.

## Seam

- `rt_wdtrap_snapshot_host_ranges()` — host exec ranges from
  `/proc/self/maps`, before any guest range is mapped.
- `rt_wdtrap_install(handler, user)` — SIGSYS handler + BPF filter:
  arch must be `AUDIT_ARCH_X86_64`, IP in a host range allows,
  everything else traps. Fail-closed on unsnapshotted ranges or a
  range crossing a 4GB hi-word boundary.
- Guest stub shape is the genuine ntdll x64 shape
  `mov r10,rcx; mov eax,SSN; syscall; ret`. Signal RIP is past the
  syscall insn (run-verified), stub base `rip-10`, SSN decoded from
  stub bytes and cross-checked against RAX, args r10/rdx/r8/r9,
  handler return placed in RAX verbatim. Bad shape or SSN mismatch
  refused with `STATUS_INVALID_PARAMETER` (0xC000000D), counted.
  Unknown SSN is the handler's honest `STATUS_NOT_IMPLEMENTED`
  (0xC0000002), never a zero placeholder.
- GS TEB: Windows x64 TEB is GS-based (`NtTib.Self` at GS:0x30),
  Linux host TLS is FS-based, so `ARCH_SET_GS` sets/clears a
  caller-owned TEB buffer for guest entry.

## Proof (membrane/container only)

`./build.sh` — cc -O2 -Wall -Wextra -Werror, runs test:

```
host_ranges=5
host_getpid=<pid> traps=0
guest_known ssn=0x123 args=10,20,30,40 ret=100 traps=1
guest_unknown ssn=0x999 ret=0xffffffffc0000002
gs_teb_self=<teb> teb=<teb>
guest_badshape ret=0xffffffffc000000d refused=1
test_wdtrap PASS=14 FAIL=0
```

Exit 0. Host syscall untrapped before and after guest traps.

Limits exact: seam only. No genuine DLL run, no PE loader, no
win32k/syscall table, no stack args beyond r9, single-thread filter
install (TSYNC), guest range is an mmap membrane stub, not PC,
not fully built, no driver-ready claim.

Next piece: guest PE stub range from a real mapped image section +
SSN dispatch table entry (one Nt service end to end), then stack-arg
frame (arg5+ at rsp+0x28 NT convention).
