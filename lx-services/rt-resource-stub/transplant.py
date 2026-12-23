#!/usr/bin/env python3
"""Own PE resource inventory + .rsrc section transplant (BRU/ResHacker pattern
credit only; no donor code/binaries).

Method exact: copy donor .rsrc section raw bytes wholesale into a new appended
.rsrc section in the stub PE, patch every IMAGE_RESOURCE_DATA_ENTRY
OffsetToData by (new_rva - donor_rsrc_rva), set data-directory[2], section
count and SizeOfImage. Resource directory structure and leaf bytes are
byte-identical; only data-entry RVAs move. Limits: stub must have >=40 bytes
header padding for one more section header (checked, refused otherwise);
stub must not already carry resources (refused); no relocations inside .rsrc
are needed because resource data entries are the only RVAs and they are
patched; named (string) resource ids are inventoried but this membrane donor
uses numeric ids.
"""
import hashlib, json, struct, sys

def parse_pe(data):
    assert data[:2] == b"MZ", "not MZ"
    pe = struct.unpack_from("<I", data, 0x3c)[0]
    assert data[pe:pe+4] == b"PE\0\0", "not PE"
    coff = pe + 4
    nsec = struct.unpack_from("<H", data, coff + 2)[0]
    optsz = struct.unpack_from("<H", data, coff + 16)[0]
    opt = coff + 20
    magic = struct.unpack_from("<H", data, opt)[0]
    assert magic == 0x20b, f"not PE32+ magic={magic:#x}"
    sect_align = struct.unpack_from("<I", data, opt + 32)[0]
    file_align = struct.unpack_from("<I", data, opt + 36)[0]
    size_image = struct.unpack_from("<I", data, opt + 56)[0]
    dirs = opt + 112
    rsrc_rva, rsrc_size = struct.unpack_from("<II", data, dirs + 2 * 8)
    sections = []
    soff = opt + optsz
    for i in range(nsec):
        o = soff + i * 40
        name = data[o:o+8].split(b"\0")[0].decode("ascii", "replace")
        vs, va, rawsz, rawptr = struct.unpack_from("<IIII", data, o + 8)
        sections.append(dict(name=name, vs=vs, va=va, rawsz=rawsz, rawptr=rawptr, hdr=o))
    return dict(pe=pe, coff=coff, opt=opt, dirs=dirs, nsec=nsec, sections=sections,
                sect_align=sect_align, file_align=file_align, size_image=size_image,
                rsrc_rva=rsrc_rva, rsrc_size=rsrc_size, sect_end=soff + nsec * 40)

def rva_to_off(info, rva):
    for s in info["sections"]:
        if s["va"] <= rva < s["va"] + max(s["vs"], s["rawsz"]):
            return s["rawptr"] + (rva - s["va"])
    raise ValueError(f"rva {rva:#x} not in any section")

def inventory(data):
    info = parse_pe(data)
    if not info["rsrc_rva"]:
        return info, []
    base = rva_to_off(info, info["rsrc_rva"])
    leaves = []
    def walk(dir_off, path):
        named, ids = struct.unpack_from("<HH", data, dir_off + 12)
        for i in range(named + ids):
            name, target = struct.unpack_from("<II", data, dir_off + 16 + i * 8)
            ident = name & 0x7fffffff
            if name & 0x80000000:
                so = base + ident
                ln = struct.unpack_from("<H", data, so)[0]
                ident = data[so+2:so+2+ln*2].decode("utf-16le")
            if target & 0x80000000:
                walk(base + (target & 0x7fffffff), path + [ident])
            else:
                de = base + target
                rva, size, cp, _ = struct.unpack_from("<IIII", data, de)
                off = rva_to_off(info, rva)
                blob = data[off:off+size]
                p = path + [ident] + [0] * (3 - len(path) - 1)
                leaves.append(dict(type=p[0], id=p[1], lang=p[2], size=size,
                                   codepage=cp, sha256=hashlib.sha256(blob).hexdigest()))
    walk(base, [])
    leaves.sort(key=lambda x: (str(x["type"]), str(x["id"]), str(x["lang"])))
    return info, leaves

def align(v, a):
    return (v + a - 1) // a * a

def transplant(donor, stub):
    dinfo, dleaves = inventory(donor)
    sinfo, sleaves = inventory(stub)
    assert dleaves, "donor has no resources"
    assert not sleaves and not sinfo["rsrc_rva"], "stub already has resources, refused"
    dsec = next(s for s in dinfo["sections"] if s["va"] <= dinfo["rsrc_rva"] < s["va"] + max(s["vs"], s["rawsz"]))
    blob = bytearray(donor[dsec["rawptr"]:dsec["rawptr"] + dsec["rawsz"]])
    first_raw = min(s["rawptr"] for s in sinfo["sections"] if s["rawptr"])
    room = first_raw - sinfo["sect_end"]
    assert room >= 40, f"no header room for new section: {room} bytes"
    new_rva = align(max(s["va"] + s["vs"] for s in sinfo["sections"]), sinfo["sect_align"])
    out = bytearray(stub)
    raw_ptr = align(len(out), sinfo["file_align"])
    out.extend(b"\0" * (raw_ptr - len(out)))
    # patch data entries inside the copied blob (offsets relative to rsrc base)
    base_off_in_blob = dinfo["rsrc_rva"] - dsec["va"]
    delta = new_rva - dinfo["rsrc_rva"]
    def walk(dir_rel):
        named, ids = struct.unpack_from("<HH", blob, base_off_in_blob + dir_rel + 12)
        for i in range(named + ids):
            target = struct.unpack_from("<I", blob, base_off_in_blob + dir_rel + 16 + i * 8 + 4)[0]
            if target & 0x80000000:
                walk(target & 0x7fffffff)
            else:
                de = base_off_in_blob + target
                rva = struct.unpack_from("<I", blob, de)[0]
                struct.pack_into("<I", blob, de, rva + delta)
    walk(0)
    raw_size = align(len(blob), sinfo["file_align"])
    out.extend(blob)
    out.extend(b"\0" * (raw_size - len(blob)))
    hdr = sinfo["sect_end"]
    out[hdr:hdr+8] = b".rsrc\0\0\0"
    struct.pack_into("<IIII", out, hdr + 8, dsec["vs"], new_rva, raw_size, raw_ptr)
    struct.pack_into("<I", out, hdr + 36, 0x40000040)  # INITIALIZED_DATA | READ
    struct.pack_into("<H", out, sinfo["coff"] + 2, sinfo["nsec"] + 1)
    struct.pack_into("<I", out, sinfo["opt"] + 56, new_rva + align(dsec["vs"], sinfo["sect_align"]))
    struct.pack_into("<I", out, sinfo["opt"] + 64, 0)  # checksum
    struct.pack_into("<II", out, sinfo["dirs"] + 2 * 8, new_rva, dinfo["rsrc_size"])
    return bytes(out), new_rva

if __name__ == "__main__":
    cmd = sys.argv[1]
    if cmd == "inventory":
        data = open(sys.argv[2], "rb").read()
        info, leaves = inventory(data)
        print(json.dumps(dict(rsrc_rva=info["rsrc_rva"], rsrc_size=info["rsrc_size"], leaves=leaves)))
    elif cmd == "transplant":
        donor = open(sys.argv[2], "rb").read()
        stub = open(sys.argv[3], "rb").read()
        out, new_rva = transplant(donor, stub)
        open(sys.argv[4], "wb").write(out)
        print(f"transplanted new_rsrc_rva={new_rva:#x} out_bytes={len(out)}")
    else:
        sys.exit(f"unknown cmd {cmd}")
