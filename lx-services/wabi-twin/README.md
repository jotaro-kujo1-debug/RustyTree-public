# wabi-twin — SPARC/WABI translator pieces, actual code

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

Parts only, not whole emulator (Mikal: "Not the whole emulator.
I mean like just parts of it."): upstream intp32 pieces compiled
unmodified at build time (fetched pinned, never committed):
interp_main.c (invoke_code32), interp_modrm.c (modrm/SIB operand
execution), interp_32_32.c, interp_16_32.c, interp_32_16.c,
fp87.c, emu-utils.c, external.c, dis8086.c. Own glue harness.c:
LDT descriptor base=own 64K memory, selectors CS/DS/SS/ES/FS/GS,
fail-closed Twin external stubs (FatalAppExit longjmp refusal,
PortIO/LoadSegment refuse), imm8 sequence xor/add/inc/shl/modrm-reg add/modrm-disp8 store/
push/pop/modrm load/SIB load -> edx=126, registers/stored/stack
exact, unknown UD2 refused eax unchanged. native_check.c runs
same arithmetic in native x86_64 asm, build.sh compares 126=126.
-Dsparc selects upstream SPARC target layout (C flag macros, no
i386 asm) on x86_64 host; imm8-only sequence avoids 64-bit DWORD
fetch width polluting registers. Own shim platform.h supplies
generated header container lacks. Three-DLL seam records: user/kernel/gdi native Unix
answerers under genuine upper DLLs, unknown DLL refused.

Membrane only. Not Wabi source, not whole Twin, not Win16/32 run,
not PC proof, no driver ready, not fully built. Next: guest thunk
seam where genuine DLL call crosses to native Unix answerer
records, then NK/win32k answers behind user/kernel/gdi seam.

## Thunk seam (2026-12-23, prove-name lane)

Guest x86 code executed by actual TWIN interpreter pieces calls a
thunk stub per DLL; interpreter stops (int3 stub, return_addr =
stub+1), native Unix answerer answers exact, guest resumes
eax=result, stdcall stack cleaned. Own mingw genuine-shape PE32+
guest DLLs (guest_dll.c -> rt_user/rt_kernel/rt_gdi.dll, export
RtAnswer RVA verified by own PE parser, never committed):
user(19,23)=1042 (win32k/window), kernel(6,7)=2042 (NK/object/
registry), gdi(52,15)=3059 (KWin/Qt present), sum eax=6143,
esp restored 0x8000, native x86_64 compare 6143=6143.
Unknown thunk stub refused, guest not resumed, ebx sentinel
unchanged. imm8-only guest code: -Dsparc DWORD fetch is 64-bit
wide, so no call rel32/push imm32; stub target built in eax,
call eax. NTSync: /dev/ntsync absent in container, labelled
absent, never faked; sync record only when real device exists.
Run: sh thunk_build.sh (PASS=6 FAIL=0 both clones).

Archive.org Wabi ELF identification (reference only, no binaries
downloaded/committed): item Wabi_2.0_for_Solaris_2_Sunsoft_1995
(Wabi 2.0 for Solaris 2, SunSoft, 1995); item
solaris_1.0_desktop_sparc_x86 contains Wabi 2.1, CDE 1.0.1,
ODBC 2.11, marked 704-5151-10 Rev A, AARU/BIN-CUE/ISO formats,
uploaded 2023-03-15; book wabi2openingwind0000ford (Wabi 2
Opening Windows, SunSoft Press 1996, access-restricted).
Solaris SPARC/x86 Wabi binaries are ELF shared objects in shape,
but exact file list inside those images not verified here.
License commercial: Wabi 2.1 $225 / $80 upgrade, Caldera Wabi
2.2 Linux $199, one user per licensed copy, no shareware/FTP.
Discontinued/archive presence does not make ELF DLLs free to
use or redistribute. Identification/reference only unless a
license permits; usable code remains TWIN LGPL-2.0 pieces.

Membrane only. Not Wabi source/binaries, not whole Twin, not
Win16/32 run, no genuine Microsoft DLL call, not PC proof,
no driver ready, not fully built. Next: NK/win32k real answers
behind user/kernel/gdi thunk records, genuine upper DLL call.

Wabi ELF binaries are NOT in this public repo. Provide your own
if you find them: https://archive.org/details/Wabi_2.0_for_Solaris_2_Sunsoft_1995
(WABI_2_0.ISO, Wabi 2.0 Solaris 2) and
https://archive.org/details/solaris_1.0_desktop_sparc_x86
(contains Wabi 2.1). ELF pieces inside: SUNWwabi bin/wabiprog
(main, SPARC+x86 ELF32) and bin/emuprog (translator).
Commercial license, reference only.
