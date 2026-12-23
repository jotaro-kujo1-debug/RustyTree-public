#!/usr/bin/env python3
"""Make-them-install route, no QEMU: own ELF/PE loader + ABI answerers.

Foreign reference binaries (MIPS IRIX, SPARC Solaris, PowerPC NT) are not
run by a foreign-CPU emulator. RustyTree loads them with its own loader,
reads interpreter + needed libraries exact, answers that ABI itself
(IRIX/Solaris/NT answerers), and guest x86 code goes through the TWIN
translator seam (lx-services/wabi-twin). Install layout is /opt patches:
original binary untouched, our overlay beside it.
"""
import struct, sys, os, json

MACHINES = {8: "MIPS", 2: "SPARC", 20: "PowerPC", 3: "i386", 62: "x86_64", 43: "SPARCv9"}
PE_MACHINES = {0x1f0: "PowerPC", 0x14c: "i386", 0x8664: "x86_64", 0x1a2: "MIPS"}

# ABI answerers: what RustyTree must answer for each foreign ABI.
# Missing library = answerer work item, never a refusal to install.
ABI_ANSWERERS = {
    "IRIX": {"interp": "/usr/lib/libc.so.1", "syscalls": "IRIX SVR4 MIPS o32",
             "answerer": "rt-irix-answerer", "layout": "/opt/SoftWindows95"},
    "Solaris": {"interp": "/usr/lib/ld.so.1", "syscalls": "Solaris SPARC SVR4",
                "answerer": "rt-solaris-answerer", "layout": "/opt/SUNWwabi"},
    "NT": {"interp": None, "syscalls": "NT WH/WI thunk pairs",
           "answerer": "rt-nt-answerer (WH host / WI guest)", "layout": "/opt/Wx86"},
}

def parse_elf(data):
    if data[:4] != b"\x7fELF":
        return None
    cls, endian = data[4], data[5]
    e = ">" if endian == 2 else "<"
    machine = struct.unpack(e + "H", data[18:20])[0]
    if cls == 1:
        phoff = struct.unpack(e + "I", data[28:32])[0]
        phentsize, phnum = struct.unpack(e + "HH", data[42:46])
        entry = struct.unpack(e + "I", data[24:28])[0]
    else:
        phoff = struct.unpack(e + "Q", data[32:40])[0]
        phentsize, phnum = struct.unpack(e + "HH", data[54:58])
        entry = struct.unpack(e + "Q", data[24:32])[0]
    interp, loads, dynamic = None, [], None
    for i in range(phnum):
        off = phoff + i * phentsize
        p_type = struct.unpack(e + "I", data[off:off+4])[0]
        if cls == 1:
            p_offset, p_vaddr, _, p_filesz = struct.unpack(e + "IIII", data[off+4:off+20])
        else:
            p_offset, p_vaddr, _, p_filesz = struct.unpack(e + "QQQQ", data[off+8:off+40])
        if p_type == 3:  # PT_INTERP
            interp = data[p_offset:p_offset+p_filesz].split(b"\0")[0].decode(errors="replace")
        elif p_type == 1:  # PT_LOAD
            loads.append((p_vaddr, p_filesz))
        elif p_type == 2:  # PT_DYNAMIC
            dynamic = (p_offset, p_filesz)
    needed = []
    if dynamic:
        doff, dsz = dynamic
        entsz = 8 if cls == 1 else 16
        strtab, strsz, need_offs = None, 0, []
        for j in range(dsz // entsz):
            o = doff + j * entsz
            if cls == 1:
                tag, val = struct.unpack(e + "iI", data[o:o+8])
            else:
                tag, val = struct.unpack(e + "qQ", data[o:o+16])
            if tag == 0: break
            if tag == 1: need_offs.append(val)
            elif tag == 5: strtab = val
            elif tag == 10: strsz = val
        if strtab is not None:
            # vaddr -> file offset via PT_LOAD
            foff = None
            for vaddr, fsz in loads:
                pass
            # PT_LOAD file offsets recomputed:
            for i in range(phnum):
                off = phoff + i * phentsize
                if struct.unpack(e + "I", data[off:off+4])[0] != 1: continue
                if cls == 1:
                    p_offset, p_vaddr, _, p_filesz = struct.unpack(e + "IIII", data[off+4:off+20])
                else:
                    p_offset, p_vaddr, _, p_filesz = struct.unpack(e + "QQQQ", data[off+8:off+40])
                if p_vaddr <= strtab < p_vaddr + p_filesz:
                    foff = p_offset + (strtab - p_vaddr); break
            if foff is not None:
                for no in need_offs:
                    needed.append(data[foff+no:foff+no+128].split(b"\0")[0].decode(errors="replace"))
    return {"kind": "ELF", "class": cls, "machine": MACHINES.get(machine, machine),
            "entry": hex(entry), "interp": interp, "needed": needed, "loads": len(loads)}

def parse_pe(data):
    if data[:2] != b"MZ":
        return None
    peoff = struct.unpack("<I", data[0x3c:0x40])[0]
    if data[peoff:peoff+4] != b"PE\0\0":
        return None
    machine, nsec = struct.unpack("<HH", data[peoff+4:peoff+8])
    optsz = struct.unpack("<H", data[peoff+20:peoff+22])[0]
    opt = peoff + 24
    magic = struct.unpack("<H", data[opt:opt+2])[0]
    dd = opt + (96 if magic == 0x10b else 112)
    imp_rva, imp_sz = struct.unpack("<II", data[dd+8:dd+16])
    secs = []
    for i in range(nsec):
        o = opt + optsz + i * 40
        vsize, vaddr, rawsz, rawptr = struct.unpack("<IIII", data[o+8:o+24])
        secs.append((vaddr, max(vsize, rawsz), rawptr))
    def rva2off(rva):
        for vaddr, vsize, rawptr in secs:
            if vaddr <= rva < vaddr + vsize:
                return rawptr + (rva - vaddr)
        return None
    imports = []
    if imp_rva:
        o = rva2off(imp_rva)
        while o is not None and o + 20 <= len(data):
            name_rva = struct.unpack("<I", data[o+12:o+16])[0]
            if name_rva == 0: break
            no = rva2off(name_rva)
            if no is not None:
                imports.append(data[no:no+64].split(b"\0")[0].decode(errors="replace"))
            o += 20
    return {"kind": "PE", "machine": PE_MACHINES.get(machine, hex(machine)),
            "sections": nsec, "imports": imports}

def abi_for(parsed):
    if parsed["kind"] == "PE":
        return "NT"
    interp = parsed.get("interp") or ""
    if parsed["machine"] == "MIPS" or "libc.so.1" in interp:
        return "IRIX"
    return "Solaris"

def install_plan(path):
    data = open(path, "rb").read()
    parsed = parse_elf(data) or parse_pe(data)
    if not parsed:
        return {"path": path, "error": "unknown-format fail-closed"}
    abi = abi_for(parsed)
    ans = ABI_ANSWERERS[abi]
    missing = parsed.get("needed") or parsed.get("imports") or []
    return {"path": os.path.basename(path), "parsed": parsed, "abi": abi,
            "answerer": ans["answerer"], "layout": ans["layout"],
            "missing_libs_exact": missing,
            "route": "own ELF/PE loader -> %s -> TWIN translator seam for guest x86; no QEMU" % ans["answerer"],
            "installable": True}

if __name__ == "__main__":
    for p in sys.argv[1:]:
        print(json.dumps(install_plan(p), indent=1))
