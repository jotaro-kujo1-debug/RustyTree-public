# Krilliac/DuetOS donor check (2026-12-15)

Relevance: RustyTree is Linux outside (KDE/Wayland, real Linux
processes), genuine Windows DLLs membrane-side, NK/Tiny10 heart
owns NT truth, Norns cache knowledge never authority. Current gate
is NK post-token profile load. Pattern only, no code copied/run.

## Source verified 2026-12-15
- github.com/Krilliac/DuetOS @ f2cd14315d7a, main, 4,553 commits,
  11 stars, 3 forks, 3 releases, created 2026-04-20.
- License: MIT (repo-level). Cleaner than most donors; per-file
  third_party (musl) keeps own license. Still pattern-first.
- Claim: from-scratch x86_64 OS booting on real PC hardware
  (GRUB/Multiboot2, BIOS+UEFI), runs Windows .exe natively — not
  VM, not Wine, not emulator on Linux. PE loader + NT syscall
  layer + 44 reimplemented Win32 DLLs (~1100 exports) as peer ABI
  beside native ABI. Also a Linux ABI subsystem (ELF, BSD sockets,
  fork fd inheritance) in same kernel.

## Mechanism (README)
1. Win32 DLLs are translators, not parallel subsystem: PE imports
   -> userland/libs DLLs -> int 0x80 -> one kernel (one VFS, one
   TCP stack, one compositor, one registry). Native app and PE
   share syscalls, address-space tables, compositor. Subsystem
   isolation rules + audit checklist in wiki/kernel/.
2. Kernel from scratch: 4-level paging, SMP scheduler, W^X,
   SMEP/SMAP, ASLR, canaries, retpoline, capability IPC, ~190
   numbered syscalls. PCIe, NVMe, AHCI, xHCI/USB, PS/2, HDA,
   e1000. No Linux kernel, no Wine vendoring, no ReactOS fork.
3. Proof claimed: third-party windows-kill.exe (80KB MSVC PE, 52
   imports / 6 DLLs) runs to clean exit unpatched; windowed PE
   CreateWindowExA/ShowWindow/MessageBoxA lands in kernel
   compositor; console CRT PEs (threads/mutex/events/printf/file
   I/O, client-area GDI paint); registry queries vs Win32 hive.
4. Honest skeleton list: ws2_32 socket INVALID_SOCKET (net stack
   skeleton), GetMessage returns WM_QUIT (no per-window queues,
   pumps exit), no keyboard/mouse routing to focused window,
   GDI 8x8 bitmap font/no regions/GetPixel, D3D11 v0
   CreateDeviceAndSwapChain/Clear/Present BitBlt only (no Draw,
   shaders, fences), CoCreateInstance CLASS_E_CLASSNOTAVAILABLE,
   no Vulkan ICD. Per-DLL/per-function status page.

## RustyTree mapping
- INVERSE topology, same family as Longene/gala-os/ReactOS:
  they replace the kernel and reimplement DLLs; RustyTree keeps
  Linux kernel + genuine DLLs and quarantines ring-0 NT in NK
  heart. Adopting DuetOS mechanism = throwing away genuine-DLL
  truth and Wine's decades of surface for ~1100 exports, no COM,
  no message pump, no input routing. F mechanism as-is.
- Useful patterns, topology grade B:
  1. One-authority rule stated as audit: translators over one
     VFS/registry/compositor, no shadow subsystem. Same rule
     RustyTree already enforces (one owner per mutable state);
     their Subsystem-Isolation checklist is a grading rubric
     shape for membrane/NK split, not new mechanism.
  2. IAT-miss decode + naming in kernel (SYS_WIN32_MISS_LOG,
     catch-all trampoline recovers IAT slot VA, names unresolved
     import): exact shape of Norn door discovery — miss is
     named, logged, never silently zero-answered. Their stub
     returns honest errors (CLASS_E, INVALID_SOCKET, WM_QUIT)
     rather than fake success; matches no-zero-placeholder rule,
     though WM_QUIT pump-exit would be a lie in membrane.
  3. Per-DLL/per-function surface-status honesty: coverage map
     as first-class artifact. RustyTree cache/door tables want
     same per-door proven/skeleton label, heart-graded.
  4. Capability IPC + peer-ABI framing: native and PE as peers
     over one syscall table is the membrane end-state shape
     (Linux process and Windows app peers over Norn/NK doors),
     minus replacing Linux.
- NOT a donor for: profile/userinit gate, SPCall/arm-exit,
  avgpu/D3D (BitBlt Present is projection-grade, no shaders),
  COM/ALPC/session machinery (absent), input (unrouted),
  networking (skeleton). Nothing here unblocks logon22 gate.
- Vs ReactOS/LiberNT: DuetOS is younger/smaller surface but MIT
  and dual-ABI (Win32+Linux peers); ReactOS chain still the
  shell-open reference. Vs NK: NK runs genuine DLLs/services;
  DuetOS reimplements — opposite bet, NK bet already paying
  (TermSrvApi, token pair, SPCall genuine answers).
- Risks: README claims unverified by local run (no ISO booted
  here, container TCG only); screenshot apps are native, not PE;
  dates/commits are 2026 in-repo. Do not cite windows-kill run
  as RustyTree-comparable proof: 52 imports, no COM/pump/input.

Verdict: B topology / F mechanism. Card the one-authority audit,
IAT-miss naming, and per-function status honesty; build nothing
from it. Profile gate first.
