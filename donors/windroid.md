# winDroid — donor verification map

Donor: LemonFan-maker/winDroid (github.com/LemonFan-maker/winDroid),
MIT (LICENSE file present, "Copyright (c) 2026 winDroid Contributors").
Credit: Pufan Jin (sole author, all 90 commits 2026-12-14..2026-12-22),
head 4c6d2f19. Checked 2026-12-23 by text inspection of a read-only
clone outside the repo (~/workspace/donors/windroid). Not built, not
run, no Microsoft binaries present or committed. AGENTS.md in donor
states clean-room rules and AI-assisted contribution policy with human
accountability and per-syscall end-to-end tests; commit cadence
(29 commits on 2026-12-19) is consistent with heavy AI assistance.
That is recorded honestly; the code structure below is real either way.

Relevance in plain words: this is the RustyTree shape — genuine
Windows DLLs on native CPU, NT syscalls trapped and answered by a
user-mode kernel, HWNDs composited by a session daemon, no VM, no
Wine rewrites — already built and screenshot-proven for ARM64.
RustyTree is x86_64. The question is the port seam, not the concept.

## Verified vs claim

| Claim (README v0.7.0) | Code check | Verdict |
|---|---|---|
| MIT, ARM64 Linux/Android | LICENSE MIT; CMake `-ffixed-x18`, build_arm64.sh aarch64 gnu + NDK android34 | verified |
| PE32+ loader, genuine DLLs | src/loader/pe_loader.cpp rejects non-ARM64 (Machine 0xAA64), relocations, KUSER_SHARED_DATA mmap at 0x7FFE0000 | verified in code |
| SSN harvest ntdll 489 / win32u 1474 | src/loader/ssn_resolver.cpp (47 lines): scans Nt* exports, matches svc encoding mask 0xFFE0001F/0xD4000001, extracts SSN immediate. Counts are runtime results, not in code | mechanism verified, counts unverified here |
| Inverted seccomp SIGSYS trap | src/trap/trap_arm64.cpp install_inverted_seccomp_filter: BPF on seccomp_data arch + instruction_pointer; IP inside snapshotted host exec ranges = ALLOW, everything else = SECCOMP_RET_TRAP. Guest svc therefore traps, host syscalls pass. Patch mode svc->brk SIGTRAP also present | verified, and it is the clever part |
| User-mode Win32k SERVERINFO/HANDLEENTRY/WND | No literal SERVERINFO/HANDLEENTRY/DISPLAYINFO types. Own Win32Window/Win32WindowClass structs (include/ntkernel/win32k.hpp), gdi_shared_table bound into PEB (nt_gdi.cpp bind_gdi_shared_table_to_peb), gSharedInfo/gpsi claimed in README | partially: shared-table shape real, named structures are their own, not NT-layout clones |
| COW registry overlay | src/kernel/regf.cpp RegistryManager overlay_ map, ensure_overlay_chain, mount prefixes; nt_registry.cpp handlers | verified in code |
| Multi-process session daemon, Unix socket + memfd | src/win32k/session.cpp 3,324 lines: AF_UNIX SOCK_STREAM, SYS_memfd_create surfaces, SCM_RIGHTS sections per README | verified in code |
| 349 built-in syscalls | 569 unique REGISTER_NT_SYSCALL names in tree (242 Nt*, 327 NtUser/NtGdi) — README count is stale/low vs code | code exceeds claim |
| RK3588S regedit/notepad/winver screenshots | 4 PNGs 1280x720 in docs/screenshots; multiprocess shot shows zh-CN regedit tree + notepad with typed/saved text + winver 24H2 26100.1 composited on one framebuffer | present and pixel-plausible; not re-run here |
| Guest callback trampoline | src/trap/guest_enter.S windroid_call_guest4: saves host regs, sets x18=TEB, switches stack, blr guest WndProc; called from nt_user.cpp | verified |
| Tests | tests/ 31,641 lines, ~60 entries, 43 run scripts, guest PE sources per subsystem (alpc, registry mount, win32k abi, session, token, sync...) | verified present; not run (ARM64) |

## Size

src+include 50,052 lines C++: win32k 22,070, syscalls 19,275,
kernel 3,312, include 3,474, loader 801, trap 545, main 575.
Tests 31,641 lines. Whole tree 4.2 MB excluding .git.

## x86_64 port seam (exact files)

Portable as-is (arch-neutral C++): nearly all of src/syscalls/,
src/kernel/ (object, regf/COW, vfs, vm), src/win32k/ logic
(win32k_core, nt_user, nt_gdi, session daemon), dispatch table
(name-registered handlers, dynamic SSN binding, fail-closed
STATUS_NOT_IMPLEMENTED with diagnostic — same doctrine as ours).

Arch-bound, must be rewritten for x86_64:
- src/trap/trap_arm64.cpp (454) + guest_enter.S (91): seccomp IP-range
  filter itself ports (AUDIT_ARCH_X86_64, same BPF shape — guest
  `syscall` from non-host IP traps SIGSYS), but SIGSYS handler register
  extraction, svc decode, EL0/pmccntr SIGILL emulation do not.
  x86_64 equivalent is SUD (PR_SET_SYSCALL_USER_DISPATCH) or this same
  inverted-seccomp trick; either is a known RustyTree route.
- include/ntkernel/syscall.hpp TrapFrame {x[31], sp, pc, pstate} and
  arg_at (args x0..x7, stack from sp): x86_64 NT ABI is rax=SSN,
  r10/rdx/r8/r9 + stack args, return rax. 254 tf.x/tf.sp/tf.pc
  references across 10 files ride on this struct — the seam is the
  struct + arg_at, handlers mostly read through arg_at.
- src/loader/ssn_resolver.cpp: svc-immediate decode becomes x86_64
  stub pattern (mov eax,SSN; syscall / int 2e variants in ntdll/win32u).
- src/loader/pe_loader.cpp Machine check 0xAA64 -> 0x8664; TEB/PEB
  setup and thread boot in src/main.cpp + nt_process.cpp: x18 TEB
  (-ffixed-x18, 120 x18 references) becomes GS-segment TEB
  (arch_prctl ARCH_SET_GS), no fixed-register tax on host code.
- Scattered x18/tf.x[18] touches in nt_user.cpp, nt_gdi.cpp,
  win32k_core.cpp, remote_display.cpp, ttf_font.cpp, nt_alpc.cpp,
  nt_system.cpp, nt_types.hpp: mechanical, behind TrapFrame.

Estimate: arch-bound core is ~600 lines trap/asm + TrapFrame/arg_at
+ SSN decode + TEB boot; the other ~49k lines are portable logic.
That ratio is the finding.

## Vs RustyTree current

- NK mediator: winDroid has no NK; its user-mode kernel answers
  directly in-process. RustyTree fence/NK-mediator root is ours;
  winDroid proves the in-process answerer shape at GUI scale.
- lx-flip: unrelated direction (guest thinks host is LXCore);
  winDroid trap is host-side SUD/seccomp, complementary.
- Fence svc81: winDroid COW registry overlay + session-shared named
  objects/sections/registry is the same one-root truth problem,
  solved per-session in session.cpp; our fence plan/arm is ahead on
  object-dir/symlink/token shape, behind on actual establishment.
- Presenter: session daemon memfd surfaces + compositor is a working
  multi-process presenter; ours is harness-only so far.

## One actionable weave piece

Port the inverted-seccomp trap + TrapFrame seam to x86_64 as a
membrane test against genuine x64 ntdll stub pattern: host IP ranges
ALLOW, guest syscall traps SIGSYS, SSN from rax, dispatch by harvested
name, unknown fail-closed. That single piece converts winDroid from
ARM64 proof into RustyTree's x86_64 trap engine candidate and tests
the port ratio claim on real code. MIT license permits lifting with
credit; no donor code committed by this map.

Limits: text inspection only, nothing built or run, ARM64 claims
(screenshots, counts, RK3588S) not independently reproduced, Explorer
shell explicitly incomplete in donor README.
