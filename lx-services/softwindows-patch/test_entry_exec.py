#!/usr/bin/env python3
"""Own synthetic MIPS/SPARC ELFs: loader + relocations/GOT + entry
execution through translator to ABI answerer stub. No closed bytes."""
import struct, os, tempfile
from entry_exec import execute_entry, load_elf, apply_relocations, StubAllocator
from abi_answerers import irix_answerer, solaris_answerer

passed = failed = 0
def check(name, cond):
    global passed, failed
    if cond: passed += 1
    else: failed += 1; print("FAIL", name)

def elf_header(machine, entry, phoff, phnum):
    return struct.pack(">16sHHIIIIIHHHHHH", b"\x7fELF\x01\x02\x01" + b"\0" * 9,
                       2, machine, 1, entry, phoff, 0, 0, 52, 32, phnum, 0, 0, 0)

def phdr(p_type, off, va, fsz, flags=5):
    return struct.pack(">IIIIIIII", p_type, off, va, va, fsz, fsz, flags, 0x1000)

def build_mips():
    # Layout: ehdr+phdrs 0x100, code at 0x400100, dynamic/sym/str/got in
    # second load at 0x10000000. Entry: lui gp,0x1000; lw t9,0(gp) GOT
    # slot relocated to getpid stub; jalr t9; nop; addiu s0,v0,1; jr ra
    code = [0x3C1C1000,          # lui $gp,0x1000
            0x8F990000,          # lw $t9,0($gp)
            0x0320F809,          # jalr $t9
            0x00000000,          # nop delay
            0x24500001,          # addiu $s0,$v0,1
            0x03E00008,          # jr $ra
            0x00000000]
    strtab = b"\0getpid\0"
    # symtab: null + getpid undefined
    symtab = b"\0" * 16 + struct.pack(">IIIBBH", 1, 0, 0, 0x12, 0, 0)
    dyn_off = 0x200
    got_va = 0x10000000
    sym_va, str_va = 0x10000100, 0x10000200
    dyn = b"".join(struct.pack(">iI", t, v) for t, v in [
        (5, str_va), (6, sym_va), (10, len(strtab)), (11, 16),
        (3, got_va), (0x70000013, 1), (0x7000000A, 0), (0x70000011, 2),
        (0, 0)])
    data = bytearray(0x400)
    data[0x100:0x100+len(code)*4] = struct.pack(">%dI" % len(code), *code)
    data[dyn_off:dyn_off+len(dyn)] = dyn
    seg2 = bytearray(0x300)
    seg2[0x100:0x100+len(symtab)] = symtab
    seg2[0x200:0x200+len(strtab)] = strtab
    hdr = elf_header(8, 0x400100, 52, 3)
    ph = phdr(1, 0, 0x400000, 0x400) + phdr(1, 0x400, got_va, 0x300, 6) \
        + phdr(2, dyn_off, 0x400000 + dyn_off, len(dyn), 4)
    data[:52] = hdr
    data[52:52+len(ph)] = ph
    return bytes(data) + bytes(seg2)

def build_sparc():
    # Entry: save; call PLT slot (JMP_SLOT reloc -> getpid stub); nop;
    # mov %o0,%l0; restore; retl-ish jmpl %o7+8,%g0; nop
    # PLT slot at 0x21000 in second load, call disp from 0x10084:
    entry = 0x10100
    plt = 0x21000
    call_pc = entry + 4
    disp = (plt - call_pc) // 4
    code = [0x9DE3BFC0,                      # save %sp,-64,%sp
            0x40000000 | (disp & 0x3FFFFFFF),  # call plt
            0x01000000,                      # nop
            0xA0100008,                      # mov %o0,%l0
            0x81E80000,                      # restore
            0x81C3E008,                      # jmpl %o7+8,%g0
            0x01000000]
    strtab = b"\0getpid\0"
    symtab = b"\0" * 16 + struct.pack(">IIIBBH", 1, 0, 0, 0x12, 0, 0)
    hash_tab = struct.pack(">II", 1, 2) + b"\0" * 8
    rel = struct.pack(">II", plt, (1 << 8) | 21)  # JMP_SLOT getpid
    seg2 = bytearray(0x400)
    seg2[0:4] = b"\0" * 4                       # plt slot at 0x21000? no:
    # second load va 0x20000; plt at +0x1000
    seg2 = bytearray(0x1400)
    seg2[0x100:0x100+len(symtab)] = symtab
    seg2[0x200:0x200+len(strtab)] = strtab
    seg2[0x300:0x300+len(hash_tab)] = hash_tab
    seg2[0x400:0x400+len(rel)] = rel
    dyn = b"".join(struct.pack(">iI", t, v) for t, v in [
        (4, 0x20300), (5, 0x20200), (6, 0x20100), (10, len(strtab)),
        (11, 16), (17, 0x20400), (18, len(rel)), (19, 8), (0, 0)])
    data = bytearray(0x400)
    data[0x100:0x100+len(code)*4] = struct.pack(">%dI" % len(code), *code)
    data[0x200:0x200+len(dyn)] = dyn
    hdr = elf_header(2, entry, 52, 3)
    ph = phdr(1, 0, 0x10000, 0x400) + phdr(1, 0x400, 0x20000, 0x1400, 6) \
        + phdr(2, 0x200, 0x10200, len(dyn), 4)
    data[:52] = hdr
    data[52:52+len(ph)] = ph
    return bytes(data) + bytes(seg2)

with tempfile.TemporaryDirectory() as td:
    mp = os.path.join(td, "mips.elf")
    open(mp, "wb").write(build_mips())
    out = execute_entry(mp, max_steps=100)
    check("mips-entry-got-stub", out["traps"] == 1
          and out["stub_calls"] == ["getpid"])
    check("mips-entry-reloc", out["reloc"]["got_filled"] == 1
          and out["reloc"]["stubs"] == 1)
    check("mips-entry-executed", out["executed"] >= 5)
    sp = os.path.join(td, "sparc.elf")
    open(sp, "wb").write(build_sparc())
    out2 = execute_entry(sp, max_steps=100)
    check("sparc-entry-plt-stub", out2["traps"] == 1
          and out2["stub_calls"] == ["getpid"])
    check("sparc-entry-reloc", out2["reloc"]["applied"] == 1)
    check("unknown-format-refused",
          not execute_entry(__file__)["ok"])

# stateful bodies formerly record-only
irix = irix_answerer()
addr = irix.call("libc.so.1", "malloc", 64)["result"]
check("heap-stateful", addr >= 0x20000000
      and irix.call("libc.so.1", "free", addr)["result"] == 0
      and irix.call("libc.so.1", "free", addr)["result"] == -1)
sid = irix.call("libc.so.1", "fopen", "/opt/x", "w")["result"]
irix.call("libc.so.1", "fwrite", b"hello", 1, 5, sid)
irix.call("libc.so.1", "fclose", sid)
sid2 = irix.call("libc.so.1", "fopen", "/opt/x", "r")["result"]
check("stream-stateful",
      irix.call("libc.so.1", "fread", None, 1, 5, sid2)["result"] == b"hello")
check("stat-stateful",
      irix.call("libc.so.1", "stat", "/opt/x")["result"]["size"] == 5)
atom = irix.call("libX11.so.1", "XInternAtom", 0, "WM_DELETE")["result"]
check("atom-stateful",
      irix.call("libX11.so.1", "XGetAtomName", 0, atom)["result"] == "WM_DELETE")
wid = irix.call("libX11.so.1", "XCreateSimpleWindow", "w")["result"]
irix.call("libX11.so.1", "XtAddCallback", wid, "activate", 123)
check("callback-stateful", irix.windows[wid]["callbacks"]["activate"] == [123])
check("draw-stateful",
      irix.call("libX11.so.1", "XDrawLine", 0, 0, 0, 0, 0, 0)["result"] >= 1)
sol = solaris_answerer()
fd = sol.call("libsocket.so.1", "socket", 2, 1, 0)["result"]
sol.call("libsocket.so.1", "send", fd, b"ping")
check("socket-stateful",
      sol.call("libsocket.so.1", "recv", fd, 4)["result"] == b"ping")
hid = sol.call("libdl.so.1", "dlopen", "x.so")["result"]
check("dl-stateful", sol.call("libdl.so.1", "dlsym", hid, "foo")["result"]
      >= 0x60000000 and sol.call("libdl.so.1", "dlclose", hid)["result"] == 0)


# guest string marshalling + widened stop-point ops (own synthetic)
from abi_answerers import MipsTranslator, SparcTranslator
mt = MipsTranslator(irix_answerer())
mt.mem[0x10000:0x10005] = b"HOME\0"
mt.mem[0x10080:0x10085] = b"swin\0"
mt.mem[0x10090:0x10098] = b"x=%d %s\0"
mt.stubs = {0x60000000 + 16 * i: ("libc.so.1", sym) for i, sym in
            enumerate(["getenv", "strcpy", "sprintf", "exit"])}
mt.r[29] = 0x20000
def m_lui(rt, imm): return 0x3C000000 | (rt << 16) | imm
def m_addiu(rt, rs, imm): return 0x24000000 | (rs << 21) | (rt << 16) | (imm & 0xFFFF)
def m_jalr_stub(i):
    return [m_lui(25, 0x6000), m_addiu(25, 25, 16 * i), 0x0320F809, 0]
mcode = []
mcode += [m_lui(4, 1)] + m_jalr_stub(0)          # getenv("HOME")
mcode += [0x00408021]                             # addu s0,v0,zero
mcode += [m_lui(4, 1), m_addiu(4, 4, 0x100),
          m_lui(5, 1), m_addiu(5, 5, 0x80)] + m_jalr_stub(1)  # strcpy
mcode += [m_lui(4, 1), m_addiu(4, 4, 0x200),
          m_lui(5, 1), m_addiu(5, 5, 0x90),
          m_addiu(6, 0, 42),
          m_lui(7, 1), m_addiu(7, 7, 0x80)] + m_jalr_stub(2)  # sprintf
mcode += [m_addiu(8, 0, 1),                       # t0=1
          0x51000002,                             # beql t0,zero,+2
          m_addiu(17, 0, 99),                     # annulled delay slot
          m_addiu(17, 0, 7)]                      # s1=7
mcode += [m_addiu(4, 0, 3)] + m_jalr_stub(3)      # exit(3)
mcode += [m_addiu(18, 0, 99)]                     # never reached
mout = mt.run(mcode, max_steps=200)
check("mips-marshal-getenv", mt.mem[mt.r[16]:mt.r[16]+5] == b"/opt\0")
check("mips-marshal-strcpy", mt.mem[0x10100:0x10105] == b"swin\0")
check("mips-marshal-sprintf", mt.mem[0x10200:0x1020A] == b"x=42 swin\0")
check("mips-beql-annul", mt.r[17] == 7)
check("mips-guest-exit", mout.get("reason") == "guest-exit"
      and mout.get("exit_code") == 3 and mt.r[18] == 0)
check("mips-marshal-args-log", mt.stub_arg_log[0][1][0] == "HOME")

st = SparcTranslator(solaris_answerer())
st.mem[0x10000:0x10005] = b"HOME\0"
st.stubs = {0x60000000 + 16 * i: ("libc.so.1", sym) for i, sym in
            enumerate(["getenv", ".div", "exit"])}
st.r[14] = 0x20000
def s_arith(rd, op3, rs1, imm):
    return (2 << 30) | (rd << 25) | (op3 << 19) | (rs1 << 14) | 0x2000 | (imm & 0x1FFF)
def s_jmpl_stub(i):
    # sethi %g1,0x60000000>>10 ; jmpl %g1+16i,%o7 ; nop
    return [(0 << 30) | (1 << 25) | (4 << 22) | (0x60000000 >> 10),
            (2 << 30) | (15 << 25) | (0x38 << 19) | (1 << 14) | 0x2000 | (16 * i),
            0x01000000]
scode = []
scode += [(0 << 30) | (8 << 25) | (4 << 22) | (0x10000 >> 10)]  # sethi o0
scode += s_jmpl_stub(0)                          # getenv("HOME")
scode += [0xA0100008]                             # mov o0,l0
scode += [s_arith(8, 0x02, 0, -1),                # or o0,g0,-1
          s_arith(8, 0x10, 8, 1),                 # addcc o0,o0,1 -> 0 carry
          s_arith(9, 0x08, 0, 0)]                 # addx o1,g0,0 -> 1
scode += [s_arith(0, 0x14, 8, 0),                 # subcc g0,o0,0
          (0x0B << 25) | (2 << 22) | 2,           # bge +2 (cond 11)
          0x01000000,
          s_arith(17, 0x02, 0, 7)]                # mov 7,l1 (skipped? no: target)
scode += [0xA6100009]  # mov o1,l3 (addx result)
scode += [s_arith(8, 0x02, 0, 100), s_arith(9, 0x02, 0, 7)]
scode += s_jmpl_stub(1)                          # .div 100/7
scode += [0xA0100008, 0xA2100009]                 # mov o0,l0 ; mov o1,l1
scode += [s_arith(8, 0x02, 0, 5)] + s_jmpl_stub(2)  # exit(5)
scode += [s_arith(20, 0x02, 0, 99)]
sout = st.run(scode, max_steps=200)
check("sparc-marshal-getenv", st.stub_arg_log[0][1][0] == "HOME")
check("sparc-addx-carry", st.r[19] == 1)
check("sparc-div-rem", st.r[16] == 14 and st.r[17] == 2)
check("sparc-guest-exit", sout.get("reason") == "guest-exit"
      and sout.get("exit_code") == 5 and st.r[20] == 0)

print("entry_exec PASS=%d FAIL=%d" % (passed, failed))
raise SystemExit(1 if failed else 0)
