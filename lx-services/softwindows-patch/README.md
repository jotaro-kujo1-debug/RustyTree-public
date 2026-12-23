# softwindows-patch — own wrapper/shim/overlay layer

Own code beside a closed SoftWindows install. Original binary
untouched, hash-verified, fail closed missing/mismatch. Overlay
config/env is our layer only. No binary patching, no closed files
in repo. Public repo is the Actions space: code runs Actions here and syncs back to the private repo. Binaries are not put here.

Fedora note: default install root `/opt/SoftWindows2`; point
`install_root` at your own install, set `binary_sha256` to your
binary hash, run `python3 patch_layer.py config.json` for launch
plan JSON. Test: `python3 test_patch_layer.py` PASS=3.

## Patch seam (seam.py)

RustyTree as patches that use that seam: guest shim (WI*) paired
host thunk (WH*) per Win32 DLL — kernel32 WIKRNL32/WHKRNL32 to
NK object/registry, user32 WIUSER32/WHUSER32 to win32k/window,
gdi32 WIGDI32/WHGDI32 to KWin/Qt present, ntdll WINTDLL/WHNTDLL
to NT syscall trap. Translator seam: guest call stops, host
answers, guest resumes eax. Unknown DLL/bad call fail closed,
guest not resumed, no zero placeholder, binary never patched.
Reference shape only, own code. Test: `python3 test_seam.py` PASS=8.

Base/install: none installed on PC. Reference binaries are
MIPS/SPARC/PowerPC and do not run on x86_64 Fedora base; they
are seam reference only. Actual open translator piece in tree
is TWIN intp32 (lx-services/wabi-twin).

## Make-them-install route (no QEMU)

Foreign reference binaries install through RustyTree's own loader, not a
foreign-CPU emulator: `install_route.py` parses ELF/PE itself, reads
interpreter + needed libraries exact, assigns the ABI answerer
(IRIX / Solaris / NT WH-WI), layout under `/opt`, original binary
untouched, guest x86 through the TWIN translator seam. Missing library =
answerer work item listed exact, never a refusal. Public repo is the
Actions space; binaries are not put there; code syncs back private.

## ABI answerer bodies + MIPS/SPARC translation (abi_answerers.py)

No QEMU. `rt-irix-answerer` answers IRIX o32 for the 16 needed
libraries exact; `rt-solaris-answerer` answers Solaris SPARC for
the 10 needed exact. Family bodies: posix-core (real virtual
file/env state, honest ENOENT), math, loader, x11-window
(window records + present), gl-present, audio, media, terminal,
help, rpc, kernel-mem (records only), socket. Unknown
library/symbol fail closed, no zero placeholder.

MIPS (o32 entry subset) and SPARC (V8 entry subset) instruction
translators beside the TWIN x86 seam: guest executes, syscall/ta
stops to the ABI answerer, guest resumes. Entry shapes covered:
MIPS lui/addiu address build, addu/or/sll, lb/sb/lh/sh/lw/sw,
regimm/blez/bgtz, jal/jalr/jr, mult/div hi/lo, delay slot;
SPARC save/restore register windows, sethi/or, ld/st/ldub/stb/
lduh/sth, cc arithmetic, sll/srl/sra, call/jmpl, branch delay
slot + annul. Unknown instruction fail closed.

Symbol-level coverage: `coverage(imports)` routes imported API
names to answerer families (posix-core, math, loader, x11-window,
gl-present, audio, media, terminal, help, rpc, kernel-mem,
socket) by named sets + API prefix; known names get a family
body or record, unknown names stay refused. Routing coverage is
not full semantics for every symbol.
Test: `python3 test_abi_answerers.py` PASS=32.
Limits: membrane answerer records/subset translation, no closed
binary executed, no driver ready, not fully built.

## Real entry execution (entry_exec.py)

Own ELF loader maps PT_LOAD into sparse guest memory, parses
PT_DYNAMIC symtab/strtab/relocations/PLTGOT, applies relocations
exact (MIPS REL32/32 + GOT global entries to answerer stubs;
SPARC RELATIVE/GLOB_DAT/JMP_SLOT/32, PLT slot to stub), then
executes real entry words through the MIPS/SPARC translator.
Guest GOT/PLT call stops at the stub, ABI answerer answers,
guest resumes. Record-only symbols deepened to stateful bodies:
heap, streams, stat/dir, atoms/events/callbacks/timers/GC/draw,
GL/audio/media/terminal/help/RPC/socket buffers, dl handles.
Test: `python3 test_entry_exec.py` PASS=14 (own synthetic ELFs).
Limits: subset translation, stub args are guest registers not
marshalled strings yet, no driver ready, not fully built.
