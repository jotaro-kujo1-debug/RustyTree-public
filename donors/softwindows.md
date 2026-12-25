# SoftWindows / SoftPC — private archive map

Mikal 2026-12-23 ~13:12 PST. Private only. Do not point archive.org
links in public repo (Mikal repeated order). Public repo is
the Actions space: code runs Actions there and syncs back here.
Binaries are not put there. No generic wording.

## Archive.org software items found (not magazines/docs)

- SoftWindows 95 for UNIX 4.0 (1997-03-21):
  https://archive.org/details/SoftWindows_95_for_UNIX
  Install CD + WIN95DATA AIF images.
- SGI SoftWindows 95 4.0 IRIX 6.3/6.4:
  https://archive.org/details/sgi_Insignia_SoftWindows_95_4.0_for_IRIX_6.3_and_6.4
  .img 204,152,832 bytes.
- SGI SoftWindows 95 5.0 IRIX 6.5:
  https://archive.org/details/sgi_SoftWindows_95_5.0_for_IRIX_6.5
  .img 205,152,256 bytes.
- SoftWindows 2.0 for Unix (1995-10-23):
  https://archive.org/details/softwin2-unix
  softwin2.iso 270,776,320 bytes.
- Insignia SoftWindows 1.0 & 2.0:
  https://archive.org/details/softwindows
  ISO RARs 73,005,031 / 74,092,542 bytes.
- SoftWindows 2 for AIX RS/6000:
  https://archive.org/details/soft-windows-2-aix
  SoftWindows2.tar 128,942,080 bytes.
- Motorola SoftWindows 32 PowerPC v1.01:
  https://archive.org/details/softwindows-32-powerpc-v1.01
  ISO 21,477,376 bytes.
- SoftWindows 1.0 VMS:
  https://archive.org/details/insignia-soft-windows-1.0-vms.tar
- Real PC 1.0 Solaris (Insignia successor):
  https://archive.org/details/insignia-real-pc-1.0-solaris.tar
- SoftPC NeXTSTEP:
  https://archive.org/details/softpc-for-nextstep
- SoftPC with Windows v3.0/v3.1, SoftPC 3.1 Mac m68k: software items.
Docs/magazines separate: SoftWindows Power Macintosh manuals (texts),
HP Professional / MacUser magazine mentions, SoftWindows OCR (texts).

## Downloaded locally outside repo

~/workspace/donors/softwindows-archive/softwin2.iso
270,776,320 bytes, ISO9660 volume "SoftWindows 2.0",
publisher/preparer INSIGNIA SOLUTIONS, created 1995-10-23,
sha256 7bfb1c083b38fac6929728d47629800caf90fe538fcb80a7d9eed9c3b7a90e5b.
Contents: base/, clients/, dec/, hp/, ibm/, sgi/, solaris/, sunos/,
local/, wfwupg/. Readme exact: X application, emulates IBM 486 PC,
supplied Microsoft Windows 3.11 + MS-DOS 6.22 installed ready.
solaris/hinst POSIX shell installer, DEFAULT_INST_DIR=/opt/SoftWindows2,
PORT=solaris, sha256
19053176b432b34e3f034bfe8a4e29553bb241c1753b547c07cc54ff2bc324a6.
ELF inventory: installer packages are vendor .cor/.cus/.man/.psf and
SGI .sw inst packages, not loose ELF in ISO root; loose ELF not
extracted/committed this lane. No binary committed private this lane
(270MB ISO stays local outside repo); private visibility verified
hillhank111-create/RustyTree PRIVATE before any future binary commit.

License: closed commercial Insignia, archive presence does not make
free/redistributable. Reference/personal private only.

## Patch-layer distinction (Mikal question)

Updates/patches on top closed source, not touching source:
- Own wrapper/shim/overlay: our code beside closed binary, calls it,
  intercepts at documented/observed seams, config/registry/file overlay
  in our layer, original binary untouched. This is our code, can be
  public with credits, closed piece stays provide-your-own.
- Binary patch: modifying closed binary bytes, or shipping patched
  copy / patch that only works applied to it. Derivative/redistribution
  risk, personal private only, never public, never point public at
  where to get closed piece.
Rule: wrapper/shim/overlay public-safe shape; binary patch private
personal only. Same for Wabi/SoftWindows/Microsoft DLLs.

## Motorola SoftWindows 32 for PowerPC v1.01 — downloaded/inventoried

Mikal 2026-12-23 ~13:16 PST: "Find it. Motorola Soft Windows."
Private reference only. No public archive reference, no binaries
public; public repo is Actions space, code syncs back private.

Exact identity: Motorola SoftWindows 32 for PowerPC v1.01 (1996).
Not the Unix SoftWindows. Description exact: 32-bit emulator to run
Intel Win32-compliant 32-bit applications under Windows NT 4.0 for
PowerPC. READWX86.TXT title: "Win32 x86 emulation on PowerPC V1.01
(Wx86) 10/18/96". WX86.INF copyright Microsoft 1994-1996 — this is
the Wx86 x86-on-RISC NT layer, Motorola-branded CD.

Downloaded local outside repo:
~/workspace/donors/softwindows-archive/motorola-softwindows32-powerpc-v1.01/
- SoftWindows_32_V1.01.iso 21,477,376 bytes, ISO9660 volume
  "SoftWindows32 V1.01", publisher Motorola, system id
  "Windows NT Build 1381", no Joliet/Rock Ridge.
  sha256 f407bbd7240a9e0427ff89fb40e9252a76998706969c02462598cb7406184063
  md5 69533da05a4ea668b1887d86e4345123 (matches item metadata)
- READWX86.TXT 2,525 bytes
  sha256 9fde5f173bedaacb5f99bd69a39104d9eac4c5c3554c40b0cf2505863c811007
- extract/ 107 files, 20,995,978 bytes; SHA256SUMS.txt beside ISO
  (107 entries, local only, not committed).

Inventory by PE machine type: 43 PowerPC PE (4,359,056 bytes),
60 i386 PE (9,062,512 bytes), 4 other (7,574,410 bytes).
- SETUP.EXE 667,136 PowerPC; AUTORUN.INF OPEN=setup.exe
- SUPPORT/WX86INSTALL 7,556,850 bytes, data (installer payload)
- WX86SHL/INSTWX86.EXE 62,736 PowerPC installer/uninstaller
- WX86SHL/WX86CPU.DLL 1,566,208 PowerPC — x86 CPU translator
  sha256 b24845b617a657eb46a624c82df94c09f46a2fb1c933402ba4a25195ad7b9c87
- WX86SHL/WX86.DLL 43,280 PowerPC
  sha256 b36b62ceac7d8a6c06fe83085f7c336520bb6057a10b49b2ef9d03c5085d93f3
- WX86SHL/WH*.DLL 39 PowerPC host-side thunk DLLs (WHKRNL32,
  WHUSER32, WHGDI32, WHNTDLL, WHOLE32, WHSHLL32, ...)
- WX86SHL/WI* 60 i386 guest-side DLLs (WIKRNL32, WIUSER32,
  WIGDI32, WINTDLL, WIMFC40/42, WIREGEDT.EXE, WIWHLP32.EXE, ...)
- WX86SHL/WX86.INF 14,977 install INF; reboot required for Wx86
  emulation to become active. Caveats exact: Win95/NT4 common Win32
  APIs intended, no Ntoskrnl APIs, ntsd+Wx86e.dll debug only,
  PROCESSOR_ARCHITECTURE=x86 / IDENTIFIER=80486-1 workaround.

Relevance: WH host thunk + WI guest shim pair per Win32 DLL with a
CPU translator underneath is the same seam shape as Wabi
user/kernel/gdi and our wabi-twin thunk records, on NT/PowerPC
instead of Unix/SPARC. Reference pattern only; closed commercial,
archive presence does not make free/redistributable. Nothing
executed, no binary committed anywhere, no PC/VM touched.

## SGI SoftWindows 95 5.0 for IRIX 6.5 — downloaded/inventoried

Mikal 2026-12-23 ~13:18 PST supplied exact item
sgi_SoftWindows_95_5.0_for_IRIX_6.5. Private reference only.
No public archive reference, no binaries public, no generic
wording; public repo is Actions space, code syncs back private.
Private visibility re-verified PRIVATE (gh api .private=true).

Downloaded local outside repo:
~/workspace/donors/softwindows-archive/sgi-softwindows95-5.0-irix6.5/
- "SoftWindows 95 5.0 for IRIX 6.5.img" 205,152,256 bytes
  sha256 b818f6c2849ab9b754026a9fd443d6f71365d0b1d2f5dd88b1b1df29d32ea081
  md5 ac4bb7e0b20913d31fd11f3f25541fb0 / sha1
  7ced001cc9c34a2c99c230dcc12f64147468629f (both match item metadata)
- SGI disk label (volume header), not ISO9660. EFS partition at
  block 64, 400,024 blocks (204,812,288 bytes, extracted local as
  efs-partition.img sha256 059fede5...). EFS superblock: fs_size
  392,128 blocks, firstcg 128, cg_size 8,000, cgisize 32.
  Own EFS reader walked root/dist/insight/relnotes (114 inodes).
- RELEASE.info exact: "SoftWindows95: Insignia SoftWindows95 5.0 /
  SoftWindows95_MS: Insignia Windows 95 files".
- dist/ IRIX inst packages extracted local (SHA256SUMS.txt beside):
  SoftWindows95.idb 110,584 (613 file entries), SoftWindows95.sw
  7,679,762, SoftWindows95.sw2 7,464, SoftWindows95.books
  1,186,311, SoftWindows95.man 25,807, SoftWindows95_MS.idb
  18,865 (120 entries), SoftWindows95_MS.sw 170,703,690
  (Windows 95 payload: win95/ setup, disk2-28.dmf, io.sys, ...).
  Subsystems: sw.eoe 175, sw.local 412, sw.help 1, sw2.reg 7,
  books.adminguide 28, books.userguide 35, man.eoe 2,
  man.relnotes 7; MS sw.win 119, sw.harddisk 1.
- .sw entry format: u16 pathlen + path + compress(.Z LZW) payload,
  cmpsize excludes header. Decompressed exact-size verified.

ELF inventory (extract/bin/, local only, nothing committed):
- bin/SoftWindows95 4,252,728 bytes, ELF32 MSB MIPS-II, stripped,
  interpreter /usr/lib/libc.so.1, entry 0x43a4a0, mode 4755 in idb
  (setuid root), source name swin.a4opd,
  sha256 2dc6dfe3ce706d7f18d77665916295c434c5f152d9619d7eb02e366adc631917
- FLEXlm/insignia 332,708 MIPS-II stripped sha256 6efc7d87...
- FLEXlm/lmgrd 291,560 MIPS-I stripped sha256 82294e2b...
- FLEXlm/lmutil 189,348 MIPS-II stripped sha256 ee2fc1d4...
- bin/DiskInfo 31,428 N32 MIPS-IV (/usr/lib32) sha256 3233c399...
- bin/PSfilter 13,688 N32 MIPS-IV sha256 5aa08120...
- bin/dostounix / unixtodos 13,220 each MIPS-II
  sha256 765f6fb7... / ce958a5e...
Symlinks in idb: bin/swin -> SoftWindows95, /usr/sbin/SoftWindows,
SoftWindows95, swin -> ../lib/SoftWindows/bin/SoftWindows95.

Relevance: MIPS/IRIX SoftWindows 95 5.0 is the full-PC-emulator
shape (486 + preinstalled Win95 payload in _MS.sw, UNIX folders as
network drives per guides) next to Wabi translator shape and
Motorola Wx86 thunk shape. Reference pattern only; closed
commercial Insignia/SGI, archive presence does not make
free/redistributable. Nothing executed, no binary committed
anywhere, no PC/VM touched.
