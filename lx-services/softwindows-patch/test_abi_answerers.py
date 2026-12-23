#!/usr/bin/env python3
from abi_answerers import (IRIX_LIBS, SOLARIS_LIBS, irix_answerer,
                           solaris_answerer, MipsTranslator, SparcTranslator)

passed = failed = 0
def check(name, cond):
    global passed, failed
    if cond: passed += 1
    else: failed += 1; print("FAIL", name)

check("irix-16-libs", len(IRIX_LIBS) == 16)
check("solaris-10-libs", len(SOLARIS_LIBS) == 10)

irix = irix_answerer()
# every IRIX lib has an answerer body (known symbol per family)
probe = {"libmd.so": ("strlen", "abc"), "libhelpmsg.so": ("SGIHelpInit", "x"),
         "libXm.so.1": ("XtCreateManagedWidget", "w"), "libgen.so": ("strlen", "ab"),
         "libXt.so": ("XtOpenDisplay", ":0"), "libXext.so": ("XFlush",),
         "libmovie.so": ("mvOpenFile", "m"), "libdmedia.so": ("dmBufferCreate", "d"),
         "libcl.so": ("ALopenport",), "libawareaudio.so": ("ALopenport",),
         "libX11.so.1": ("XOpenDisplay", ":0"), "libGL.so": ("glClear", 0),
         "libm.so": ("sqrt", 16.0), "libcurses.so": ("initscr",),
         "libaudio.so": ("ALopenport",), "libc.so.1": ("getpid",)}
check("irix-all-bodies", all(irix.call(lib, *probe[lib])["ok"] for lib in IRIX_LIBS))

sol = solaris_answerer()
probe2 = {"libdl.so.1": ("dlopen", "x.so"), "libXext.so.0": ("XFlush",),
          "libXt.so.4": ("XtOpenDisplay", ":0"), "libX11.so.4": ("XOpenDisplay", ":0"),
          "librpcsvc.so.1": ("clnt_create", "h"), "libkvm.so.1": ("kvm_open",),
          "libelf.so.1": ("elf_begin", "f"), "libsocket.so.1": ("socket", 2, 1, 0),
          "libnsl.so.1": ("gethostbyname", "localhost"),
          "libc.so.1": ("getenv", "HOME")}
check("solaris-all-bodies", all(sol.call(lib, *probe2[lib])["ok"] for lib in SOLARIS_LIBS))

# real state: file write/read through answerer
fd = irix.call("libc.so.1", "open", "/opt/SoftWindows95/t", 0o100)["result"]
irix.call("libc.so.1", "write", fd, b"rt-irix")
fd2 = irix.call("libc.so.1", "open", "/opt/SoftWindows95/t", 0)["result"]
check("irix-file-state", irix.call("libc.so.1", "read", fd2, 7)["result"] == b"rt-irix")
check("irix-enoent-honest", irix.call("libc.so.1", "open", "/nope", 0)["result"] == -2)
check("unknown-lib-refused", not irix.call("libnope.so", "x")["ok"])
check("unknown-symbol-refused", not irix.call("libc.so.1", "nope_fn")["ok"])
check("math-real", irix.call("libm.so", "sqrt", 81.0)["result"] == 9.0)
wid = irix.call("libX11.so.1", "XCreateSimpleWindow", "SoftWindows95")["result"]
check("window-map", irix.call("libX11.so.1", "XMapWindow", wid)["result"] == 0)
check("present-counts", irix.call("libGL.so", "glXSwapBuffers")["result"] >= 1)

# MIPS: addiu $t0,$zero,19 ; addiu $t1,$zero,23 ; add $t2,$t0,$t1 ; syscall
mips = MipsTranslator(irix_answerer())
words = [0x24080013, 0x24090017, 0x01095020, 0x0000000C]
out = mips.run(words)
check("mips-add-42", out["ok"] and out["regs"][10] == 42)
check("mips-syscall-trap", out["traps"] == 1 and out["regs"][2] == 4242)
# MIPS store/load round trip: lui/addiu addr, sw, lw
mips2 = MipsTranslator(irix_answerer())
out2 = mips2.run([0x2408002A, 0xAC080010, 0x8C090010])  # addiu t0,42; sw t0,16(zero); lw t1,16(zero)
check("mips-mem", out2["ok"] and out2["regs"][9] == 42)
check("mips-unknown-refused", not MipsTranslator(irix_answerer()).run([0xFC000000])["ok"])

# SPARC: mov 19,%l0 (or %g0,19,%l0); mov 23,%l1; add %l0,%l1,%l2; ta 0
sparc = SparcTranslator(solaris_answerer())
words = [0xA0102013, 0xA2102017, 0xA4040011, 0x91D02000]
out3 = sparc.run(words)
check("sparc-add-42", out3["ok"] and out3["regs"][18] == 42)
check("sparc-ta-trap", out3["traps"] == 1 and out3["regs"][8] == 4242)
# SPARC sethi/or build 0x12345678 in %l0; st %l0,[%g0+16]; ld [%g0+16],%l1
sparc2 = SparcTranslator(solaris_answerer())
out4 = sparc2.run([0x21048D15, 0xA0142278, 0xE0202010, 0xE2002010])
check("sparc-mem", out4["ok"] and out4["regs"][17] == 0x12345678)
check("sparc-unknown-refused", not SparcTranslator(solaris_answerer()).run([0xBFFFFFFF])["ok"])

# --- entry-code shapes + symbol coverage (widened subsets) ---
cov = irix.coverage(["malloc", "XCreateWindow", "XtVaCreateManagedWidget",
                     "errno", "nope_fn_xyz"])
check("coverage-counts", cov["total"] == 5 and cov["covered"] == 4
      and cov["missing"] == ["nope_fn_xyz"])
check("known-symbol-record", irix.call("libX11.so.1", "XDrawLine")["ok"])
check("known-data-record", irix.call("libc.so.1", "errno")["ok"])
check("posix-string-body", irix.call("libc.so.1", "strcmp", "a", "b")["result"] == -1)

# MIPS entry shape: lui/addiu gp build, addu, sll, sb/lb, mult/mflo,
# bgez with delay slot (delay executes, skipped word does not)
m3 = MipsTranslator(irix_answerer())
out5 = m3.run([0x3C1C1000, 0x279C7C64,          # lui/addiu $gp
               0x24080013, 0x24090017,          # t0=19 t1=23
               0x01095021,                      # addu t2,t0,t1 =42
               0x000A5880,                      # sll t3,t2,2 =168
               0xA00A0010,                      # sb t2,16(zero)
               0x800B0010,                      # lb t3? -> t3=42 (rt=11)
               0x01090018,                      # mult t0,t1
               0x00006012])                     # mflo t4 =437
check("mips-entry-gp", out5["ok"] and out5["regs"][28] == 0x10007C64)
check("mips-entry-addu-sll", out5["regs"][10] == 42)
check("mips-entry-byte", out5["regs"][11] == 42)
check("mips-entry-mult", out5["regs"][12] == 437)
m4 = MipsTranslator(irix_answerer())
out6 = m4.run([0x24080001,        # t0=1
               0x05010002,        # bgez t0,+2 -> pc4
               0x24090007,        # delay slot: t1=7 (executes)
               0x24090063,        # skipped: t1=99
               0x240A002A])       # t2=42
check("mips-delay-slot", out6["ok"] and out6["regs"][9] == 7
      and out6["regs"][10] == 42)

# SPARC entry shape: save window, sll, stb/ldub, cmp+bne delay slot,
# restore window. save %sp,-64,%sp = 0x9DE3BFC0, restore = 0x81E80000
s3 = SparcTranslator(solaris_answerer())
s3.r[14] = 4096  # %sp
out7 = s3.run([0x9DE3BFC0,        # save %sp,-64,%sp
               0xA0102013,        # mov 19,%l0
               0xA12C2003,        # sll %l0,3,%l0 =152
               0xC2202010,        # stb %l0,[%g0+16]
               0xE2002010])       # ld [%g0+16],%l1 (word, low byte 152)
check("sparc-entry-save", out7["ok"] and out7["regs"][30] == 4032)
check("sparc-entry-sll", out7["regs"][16] == 152)
s4 = SparcTranslator(solaris_answerer())
out8 = s4.run([0xA0102001,        # mov 1,%l0
               0x80A42001,        # cmp %l0,1 (subcc %l0,1,%g0)
               0x22800003,        # be +3 -> pc5
               0xA2102007,        # delay: mov 7,%l1
               0xA2102063,        # skipped mov 99,%l1
               0xA410202A])       # mov 42,%l2
check("sparc-delay-slot", out8["ok"] and out8["regs"][17] == 7
      and out8["regs"][18] == 42)
check("sparc-restore-word", SparcTranslator(solaris_answerer()).run(
      [0x81E80000])["ok"])


print("PASS=%d FAIL=%d" % (passed, failed))
raise SystemExit(1 if failed else 0)
