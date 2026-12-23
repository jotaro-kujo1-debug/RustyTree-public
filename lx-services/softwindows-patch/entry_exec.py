#!/usr/bin/env python3
"""Execute real entry words: own ELF loader + relocations/GOT +
MIPS/SPARC translator + ABI answerer stubs. No QEMU, own code.

Loader maps PT_LOAD into sparse guest memory, parses PT_DYNAMIC
(symtab/strtab/relocations/PLTGOT), applies relocations it knows
exact (MIPS REL32/32 + GOT global entries, SPARC RELATIVE/
GLOB_DAT/JMP_SLOT/32), fills GOT slots for undefined symbols with
answerer stub addresses, then executes entry words through the
translator. Guest call to a stub stops, ABI answerer answers,
guest resumes. Unknown relocation/instruction counted/refused
exact, never faked. Original binary untouched, read-only.
"""
import struct, sys, json
from abi_answerers import (SparseMem, MipsTranslator, SparcTranslator,
                           irix_answerer, solaris_answerer)

STUB_BASE = 0x60000000
# Dynamic tags
DT_NULL, DT_NEEDED, DT_PLTRELSZ, DT_PLTGOT, DT_HASH, DT_STRTAB = 0, 1, 2, 3, 4, 5
DT_SYMTAB, DT_RELA, DT_RELASZ, DT_RELAENT, DT_STRSZ, DT_SYMENT = 6, 7, 8, 9, 10, 11
DT_REL, DT_RELSZ, DT_RELENT, DT_PLTREL, DT_JMPREL = 17, 18, 19, 20, 23
DT_MIPS_GOTSYM, DT_MIPS_LOCAL_GOTNO, DT_MIPS_SYMTABNO = 0x70000013, 0x7000000A, 0x70000011

def load_elf(data):
    if data[:4] != b"\x7fELF" or data[4] != 1:
        return None
    e = ">" if data[5] == 2 else "<"
    machine, = struct.unpack(e + "H", data[18:20])
    entry, = struct.unpack(e + "I", data[24:28])
    phoff, = struct.unpack(e + "I", data[28:32])
    phentsize, phnum = struct.unpack(e + "HH", data[42:46])
    loads, dynamic, interp = [], None, None
    for i in range(phnum):
        o = phoff + i * phentsize
        p_type, p_off, p_va, _, p_fsz, p_msz, p_flags, _ = \
            struct.unpack(e + "IIIIIIII", data[o:o+32])
        if p_type == 1:
            loads.append({"off": p_off, "va": p_va, "fsz": p_fsz,
                          "msz": p_msz, "flags": p_flags})
        elif p_type == 2:
            dynamic = (p_off, p_fsz)
        elif p_type == 3:
            interp = data[p_off:p_off+p_fsz].split(b"\0")[0].decode(errors="replace")
    mem = SparseMem()
    for seg in loads:
        mem[seg["va"]:seg["va"]+seg["fsz"]] = data[seg["off"]:seg["off"]+seg["fsz"]]
    def v2o(v):
        for seg in loads:
            if seg["va"] <= v < seg["va"] + seg["fsz"]:
                return seg["off"] + (v - seg["va"])
        return None
    tags = {}
    if dynamic:
        for j in range(dynamic[1] // 8):
            tag, val = struct.unpack(e + "iI", data[dynamic[0]+j*8:dynamic[0]+j*8+8])
            if tag == DT_NULL:
                break
            tags.setdefault(tag, []).append(val)
    def tag1(t, default=None):
        return tags.get(t, [default])[0]
    # Symbol table
    symbols = []
    symtab, strtab = tag1(DT_SYMTAB), tag1(DT_STRTAB)
    if symtab and strtab:
        count = tag1(DT_MIPS_SYMTABNO)
        if count is None and tag1(DT_HASH):
            ho = v2o(tag1(DT_HASH))
            count = struct.unpack(e + "I", data[ho+4:ho+8])[0] if ho else 0
        so, stro = v2o(symtab), v2o(strtab)
        for i in range(count or 0):
            o = so + i * 16
            name_off, value, size, info, other, shndx = \
                struct.unpack(e + "IIIBBH", data[o:o+16])
            name = data[stro+name_off:stro+name_off+128].split(b"\0")[0] \
                .decode(errors="replace") if name_off else ""
            symbols.append({"name": name, "value": value, "shndx": shndx})
    return {"machine": machine, "entry": entry, "loads": loads,
            "interp": interp, "tags": tags, "symbols": symbols,
            "mem": mem, "endian": e, "data": data}

class StubAllocator:
    def __init__(self, lib):
        self.lib = lib
        self.by_symbol = {}
        self.stubs = {}
    def stub_for(self, symbol):
        if symbol not in self.by_symbol:
            addr = STUB_BASE + len(self.by_symbol) * 16
            self.by_symbol[symbol] = addr
            self.stubs[addr] = (self.lib, symbol)
        return self.by_symbol[symbol]

def apply_relocations(img, alloc):
    """Apply known relocations exact; count skipped by type."""
    e, mem, tags, symbols = img["endian"], img["mem"], img["tags"], img["symbols"]
    machine = img["machine"]
    applied = skipped = 0
    skipped_types = {}
    def sym_value(idx):
        if idx >= len(symbols):
            return 0, ""
        s = symbols[idx]
        if s["shndx"] == 0 and s["name"]:  # undefined -> answerer stub
            return alloc.stub_for(s["name"]), s["name"]
        return s["value"], s["name"]
    entries = []
    for base_tag, size_tag, is_rela in ((DT_REL, DT_RELSZ, False),
                                        (DT_RELA, DT_RELASZ, True),
                                        (DT_JMPREL, DT_PLTRELSZ, None)):
        base = tags.get(base_tag, [None])[0]
        size = tags.get(size_tag, [0])[0]
        if base is None or not size:
            continue
        if is_rela is None:
            is_rela = tags.get(DT_PLTREL, [DT_REL])[0] == DT_RELA
        entsz = 12 if is_rela else 8
        # relocation entries live in guest memory image (mapped)
        raw = mem[base:base+size]
        for j in range(size // entsz):
            r_off, r_info = struct.unpack(e + "II", raw[j*entsz:j*entsz+8])
            r_add = struct.unpack(e + "i", raw[j*entsz+8:j*entsz+12])[0] \
                if is_rela else 0
            entries.append((r_off, r_info, r_add))
    for r_off, r_info, r_add in entries:
        if machine == 8:  # MIPS: sym = info>>8, type = info&0xff (o32 rel)
            sym_idx, r_type = r_info >> 8, r_info & 0xFF
            # MIPS REL32 composite types pack 3 types; low byte is first
            if r_type in (2, 3):  # R_MIPS_32 / R_MIPS_REL32: S + A(stored)
                sval, _ = sym_value(sym_idx)
                cur = mem.read32(r_off, "big" if e == ">" else "little")
                mem.write32(r_off, sval + cur, "big" if e == ">" else "little")
                applied += 1
            elif r_type == 0:
                applied += 1
            else:
                skipped += 1
                skipped_types[r_type] = skipped_types.get(r_type, 0) + 1
        elif machine in (2, 43):  # SPARC: sym = info>>8, type = info&0xff
            sym_idx, r_type = r_info >> 8, r_info & 0xFF
            if r_type == 22:  # R_SPARC_RELATIVE: B + A (B=0 non-PIE)
                mem.write32(r_off, r_add, "big")
                applied += 1
            elif r_type in (20, 21):  # GLOB_DAT / JMP_SLOT -> stub/value
                sval, _ = sym_value(sym_idx)
                mem.write32(r_off, sval, "big")
                applied += 1
            elif r_type == 3:  # R_SPARC_32: S + A
                sval, _ = sym_value(sym_idx)
                mem.write32(r_off, sval + r_add, "big")
                applied += 1
            elif r_type == 0:
                applied += 1
            else:
                skipped += 1
                skipped_types[r_type] = skipped_types.get(r_type, 0) + 1
        else:
            skipped += 1
    # MIPS GOT: global entries map to symtab[GOTSYM + i]
    got_filled = got_local = 0
    if machine == 8:
        pltgot = tags.get(DT_PLTGOT, [None])[0]
        gotsym = tags.get(DT_MIPS_GOTSYM, [None])[0]
        local_no = tags.get(DT_MIPS_LOCAL_GOTNO, [0])[0]
        if pltgot and gotsym is not None:
            got_local = local_no
            for i in range(max(0, len(symbols) - gotsym)):
                idx = gotsym + i
                s = symbols[idx]
                slot = pltgot + (local_no + i) * 4
                if s["shndx"] == 0 and s["name"]:
                    mem.write32(slot, alloc.stub_for(s["name"]), "big")
                    got_filled += 1
                elif s["value"]:
                    mem.write32(slot, s["value"], "big")
                    got_filled += 1
    return {"applied": applied, "skipped": skipped,
            "skipped_types": skipped_types, "got_filled": got_filled,
            "got_local": got_local, "stubs": len(alloc.by_symbol)}

def execute_entry(path, max_steps=2000):
    data = open(path, "rb").read()
    img = load_elf(data)
    if img is None:
        return {"ok": False, "reason": "unknown-format fail-closed"}
    machine = img["machine"]
    if machine == 8:
        answerer, lib = irix_answerer(), "libc.so.1"
    elif machine in (2, 43):
        answerer, lib = solaris_answerer(), "libc.so.1"
    else:
        return {"ok": False, "reason": "unknown-machine", "machine": machine}
    alloc = StubAllocator(lib)
    reloc = apply_relocations(img, alloc)
    # executable segment containing entry
    seg = next((s for s in img["loads"]
                if s["va"] <= img["entry"] < s["va"] + s["fsz"]), None)
    if seg is None:
        return {"ok": False, "reason": "entry-not-in-load"}
    e = img["endian"]
    raw = img["data"][seg["off"]:seg["off"]+seg["fsz"]]
    words = list(struct.unpack(e + "%dI" % (len(raw) // 4),
                               raw[:len(raw) // 4 * 4]))
    entry_idx = (img["entry"] - seg["va"]) // 4
    run_words = words
    if machine == 8:
        tr = MipsTranslator(answerer)
        tr.origin = seg["va"]
        tr.mem = img["mem"]
        tr.stubs = alloc.stubs
        sp = 0x7FFF0000
        tr.r[29] = sp
        tr.mem.write32(sp, 1, "big")            # argc
        tr.mem.write32(sp + 4, sp + 64, "big")  # argv[0] ptr
        tr.mem.write32(sp + 8, 0, "big")        # argv NULL
        tr.mem.write32(sp + 12, 0, "big")       # envp NULL
        tr.mem[sp+64:sp+72] = b"rt-guest\0"
        tr.r[4] = 1
        tr.r[5] = sp + 4
    else:
        tr = SparcTranslator(answerer)
        tr.origin = seg["va"]
        tr.mem = img["mem"]
        tr.stubs = alloc.stubs
        sp = 0x7FFF0000
        tr.r[14] = sp
        tr.mem.write32(sp + 64, 1, "big")       # argc (SPARC stack frame)
        tr.mem.write32(sp + 68, sp + 128, "big")
        tr.mem.write32(sp + 72, 0, "big")
        tr.mem[sp+128:sp+136] = b"rt-guest\0"
    out = tr.run(run_words, max_steps=max_steps, start_pc=entry_idx)
    stop_pc = out.get("pc")
    return {"ok": out["ok"], "machine": machine, "entry": hex(img["entry"]),
            "interp": img["interp"], "symbols": len(img["symbols"]),
            "reloc": reloc, "executed": out.get("executed", tr.executed),
            "traps": tr.traps, "stub_calls": tr.stub_calls[:32],
            "stub_args": tr.stub_arg_log[:16],
            "stub_refused": tr.stub_refused[:16],
            "stop": out.get("reason", "ran-off-end-or-step-cap"),
            "stop_addr": hex(seg["va"] + 4 * stop_pc)
                if isinstance(stop_pc, int) else None,
            "stop_word": hex(run_words[stop_pc])
                if isinstance(stop_pc, int) and 0 <= stop_pc < len(run_words)
                else None,
            "answerer_calls": answerer.calls,
            "answerer_refused": answerer.refused}

if __name__ == "__main__":
    for p in sys.argv[1:]:
        print(json.dumps(execute_entry(p), indent=1, default=str))
