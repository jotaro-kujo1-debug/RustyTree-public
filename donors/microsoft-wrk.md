# Microsoft WRK (Windows Research Kernel v1.2)

- URL: https://github.com/ayyucedemirbas/Windows-Research-Kernel-WRK- (mirror; donor clone local only `~/workspace/donors/wrk` @26b524b, 38M, 907 files, NEVER committed)
- License: Microsoft WRK Source Code License, personal/research use, source read-only
- Status: donor arm, compile-proven (membrane)
- Relevance: genuine NTOS source (Server 2003 SP1 / XP x64) — registry `config\`, object manager, LPC, security, cache, VM. Semantics Wine guesses at; mediator/fence root reference. Arms off NK, NK upstream untouched.
- Shortcut chosen: whole-kernel nmake/VS build is not the shortcut. Extracted compile-check of `config\` TUs is.
- Proof 2026-12-22 (container, membrane): clang x86_64-pc-windows-msvc + own shim header (`lx-services/wrk-arm/`, SEH try/except/leave stubbed, ETW constants, interlocked renames, verifier headers stubbed in /tmp): **50/52 config TUs compile** (52 files, 71,706 lines). Failures: `cmtree.c` MSVC &rvalue (lines 211,275), `ntapi.c` dllimport on definition (NtQueryMultipleValueKey).
- Hive proof: WRK `hivesum.o` (HvpHeaderCheckSum) linked into own harness, run under Wine against real `SYSTEM.hive` (10,223,616 B, regf, seq 438/437, v1.5, rootcell 0x20): stored=0x4b3a22b0 calc=0x4b3a22b0 MATCH, exit 0.
- Seam fit: hive layer (`hive*.c`: bin/cell/chek/free/hint/init/load/map/sum/sync) is the mediator registry core candidate; `cm*.c` needs executive/object/security services stubbed or NK-provided.
- Next: link hive*.o set, stub pool/file callbacks, HvLoadHive on real hive in harness; then cm parse/query over it.
