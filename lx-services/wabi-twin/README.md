# wabi-twin — SPARC/WABI translator piece, actual code

Identification (Mikal 2026-12-23): "Spark translator... from emulator
that is not around anymore... WAPI or something... translated stuff
to Unix" = Sun **Wabi** (Windows Application Binary Interface),
SPARC/Solaris, discontinued Dec 1997. Wabi implemented Win16
user.dll/kernel.dll/gdi.dll natively on Unix, genuine upper DLLs,
dynamic x86->SPARC code translation on RISC. Closed commercial:
no source to vendor (prior lane 7484e6a).

Grabbable code in that family: Willows **TWIN** (LGPL-2.0,
COPYING.LIB; mirror github.com/nepx/twin @ 0a4a6839), Win32 API
emulator/library, processors x86/Sparc/Alpha/PowerPC, built-in
instruction interpreter intp32/ (29,193 lines).

Actual piece used here: upstream `intp32/dis8086.c` compiled
unmodified at build time (fetched pinned, never committed;
DOSEMU-team header in file). Own glue harness.c calls dis_8086
on x86 bytes = translator front-end decode seam. Next seam:
intp32 interp_main/modrm execution + three-DLL native seam shape
(user/kernel/gdi -> NK/win32k answers under genuine DLLs).

Membrane only. Not Wabi source, not Win16/32 run, not PC proof.
