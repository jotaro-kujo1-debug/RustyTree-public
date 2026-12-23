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

print("entry_exec PASS=%d FAIL=%d" % (passed, failed))
raise SystemExit(1 if failed else 0)
