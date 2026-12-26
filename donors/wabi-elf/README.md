# Wabi ELF — PRIVATE ONLY, never public

Mikal 2026-12-23: ELF files (not ELKS), archive.org, private repo
allowed, public links/provide-own only. Private visibility verified
before commit: hillhank111-create/RustyTree PRIVATE (gh repo view).

Source: https://archive.org/details/Wabi_2.0_for_Solaris_2_Sunsoft_1995
File WABI_2_0.ISO 104196096 bytes
sha256 9cef67adfd85f5462fe03485d9b19a8327ac178026c85595ab73de1be551c89b
ISO 9660 'WABI_2_0', publisher SUN MICROSYSTEMS INC (SUNSOFT),
created 1995-03-14. Also: https://archive.org/details/solaris_1.0_desktop_sparc_x86
(Solaris 1.0 Desktop SPARC/x86, contains Wabi 2.1).

Extracted ELF (SUNWwabi reloc bin/):
- sparc/wabiprog 2731748 ELF 32-bit MSB SPARC SYSV stripped
  sha256 df7dbca3615247d7221370e2afa2632a69af1ecac468e49d7fb3edd99d4a7b6f
- sparc/emuprog 144228 ELF 32-bit MSB SPARC SYSV not stripped
  sha256 cbff49b1e58b66bdfb39ff984f55ff8cba7273b4219cb6452db53f2e6cbdffbf
- x86/wabiprog 2209040 ELF 32-bit LSB Intel 80386 SYSV stripped
  sha256 20187e9a6bddbb08d9cdbf397341b06841a31fa033bc4fa237ceb35c1ae998cb
- x86/emuprog 145020 ELF 32-bit LSB Intel 80386 SYSV not stripped
  sha256 0a294d46a7ea3d9cb76dd3bd7e41b35e67cb5228fea4f4a60f488ada3921e748

wabiprog is the main Wabi ELF (user/kernel/gdi native answers
inside); emuprog is the x86 code translator/emulator piece.
Commercial SunSoft binaries, license not free: identification/
reference, personal use. Never copy to public repo, never
redistribute. Public side: links + provide-your-own note only.
Local full ISO outside repo: ~/workspace/donors/wabi-archive/
