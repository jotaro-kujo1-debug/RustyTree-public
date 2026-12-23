#!/usr/bin/env python3
"""Mechanical PE checker for the linked rt_lxcore.sys. Own code.

Membrane only: parses the PE in the container and asserts machine,
subsystem, entry point, and the exact kernel import set. It is not
signing, not catalog generation, and proves no guest load/PnP start.
The expected import set is the driver's actual undefined-symbol set;
if the driver gains an import, this fails closed until the list is
updated deliberately.
"""
import struct
import sys
from pathlib import Path

checks = 0
failures = []

# Exact imports the four driver objects need, nothing else.
# HAL: KeStallExecutionProcessor only. ntoskrnl: the Io/Ke/Mm/Po/Rtl
# calls in rt_lxcore_drv.c plus memcpy/memset from the core objects.
# ___chkstk_ms is resolved statically from libgcc, never imported.
EXPECTED_IMPORTS = {
    "hal.dll": {"KeStallExecutionProcessor"},
    "ntoskrnl.exe": {
        "IoAttachDeviceToDeviceStack",
        "IoCreateDevice",
        "IoCreateSymbolicLink",
        "IoDeleteDevice",
        "IoDeleteSymbolicLink",
        "IoDetachDevice",
        "IofCallDriver",
        "IofCompleteRequest",
        "KeInitializeEvent",
        "KeSetEvent",
        "KeWaitForSingleObject",
        "MmMapIoSpace",
        "MmUnmapIoSpace",
        "PoCallDriver",
        "PoStartNextPowerIrp",
        "RtlInitUnicodeString",
        "memcpy",
        "memset",
    },
}


def check(cond, label):
    global checks
    checks += 1
    if not cond:
        failures.append(label)


def main():
    path = Path(sys.argv[1] if len(sys.argv) > 1 else "/tmp/rt_lxcore.sys")
    data = path.read_bytes()

    check(data[:2] == b"MZ", "DOS MZ signature")
    pe_off = struct.unpack_from("<I", data, 0x3C)[0]
    check(data[pe_off:pe_off + 4] == b"PE\0\0", "PE signature")

    coff = pe_off + 4
    machine, nsections, _stamp, symtab_off, nsyms, opt_size, chars = \
        struct.unpack_from("<HHIIIHH", data, coff)
    check(machine == 0x8664, "machine x86-64 (0x8664)")
    check(chars & 0x2000, "IMAGE_FILE_DLL characteristic (driver image)")
    check(chars & 0x0002, "IMAGE_FILE_EXECUTABLE_IMAGE characteristic")
    check(not chars & 0x0001,
          "RELOCS_STRIPPED clear (loader may relocate; image is "
          "RIP-relative so the reloc table has no entries to patch)")

    opt = coff + 20
    magic = struct.unpack_from("<H", data, opt)[0]
    check(magic == 0x20B, "optional header PE32+")
    entry_rva = struct.unpack_from("<I", data, opt + 16)[0]
    os_major, os_minor = struct.unpack_from("<HH", data, opt + 40)
    sub_major, sub_minor = struct.unpack_from("<HH", data, opt + 48)
    checksum = struct.unpack_from("<I", data, opt + 64)[0]
    subsystem = struct.unpack_from("<H", data, opt + 68)[0]
    dll_chars = struct.unpack_from("<H", data, opt + 70)[0]
    check(subsystem == 1, "subsystem 1 (NT native, kernel driver)")
    check((os_major, os_minor) == (6, 1), "OS version 6.1")
    check((sub_major, sub_minor) == (6, 1), "subsystem version 6.1")
    check(checksum != 0, "header checksum present")
    check(dll_chars & 0x0040, "DYNAMIC_BASE set")
    check(dll_chars & 0x0100, "NX_COMPAT set")
    check(dll_chars & 0x0020, "HIGH_ENTROPY_VA set")

    # Data directories start at opt+112 for PE32+.
    dirs = [struct.unpack_from("<II", data, opt + 112 + 8 * i)
            for i in range(16)]
    check(dirs[0] == (0, 0), "no export directory (nothing exported)")
    check(dirs[4] == (0, 0),
          "no security directory (unsigned; catalog/signing not done)")

    sections = []
    sec_off = opt + opt_size
    for i in range(nsections):
        off = sec_off + 40 * i
        name = data[off:off + 8].split(b"\0")[0].decode("ascii", "replace")
        vsize, vaddr, raw_size, raw_ptr = struct.unpack_from(
            "<IIII", data, off + 8)
        s_chars = struct.unpack_from("<I", data, off + 36)[0]
        sections.append((name, vsize, vaddr, raw_size, raw_ptr, s_chars))

    def rva_to_off(rva):
        for _name, vsize, vaddr, raw_size, raw_ptr, _c in sections:
            if vaddr <= rva < vaddr + max(vsize, raw_size):
                return raw_ptr + (rva - vaddr)
        return None

    text = [s for s in sections if s[0] == ".text"]
    check(len(text) == 1, "exactly one .text section")
    if text:
        _n, vsize, vaddr, _rs, _rp, s_chars = text[0]
        check(vaddr <= entry_rva < vaddr + vsize,
              "entry RVA inside .text")
        check(s_chars & 0x20000000 and not s_chars & 0x80000000,
              ".text executable, not writable")
    check(not any(c & 0x20000000 and c & 0x80000000
                  for *_x, c in sections),
          "no writable+executable section")

    # Entry RVA must be DriverEntry itself, per the COFF symbol table
    # (link is unstripped in the container; the .sys is never shipped
    # from here, signing would be over a rebuilt package).
    driver_entry_rva = None
    strtab = symtab_off + 18 * nsyms
    i = 0
    while i < nsyms:
        off = symtab_off + 18 * i
        name_field = data[off:off + 8]
        if name_field[:4] == b"\0\0\0\0":
            str_off = struct.unpack_from("<I", name_field, 4)[0]
            end = data.index(b"\0", strtab + str_off)
            name = data[strtab + str_off:end].decode("ascii", "replace")
        else:
            name = name_field.split(b"\0")[0].decode("ascii", "replace")
        value, sec_num = struct.unpack_from("<Ih", data, off + 8)
        naux = data[off + 17]
        if name == "DriverEntry" and 1 <= sec_num <= len(sections):
            # COFF symbol value is section-relative in this image.
            driver_entry_rva = sections[sec_num - 1][2] + value
        i += 1 + naux
    check(driver_entry_rva is not None, "DriverEntry symbol present")
    check(driver_entry_rva == entry_rva,
          "entry RVA == DriverEntry (no CRT/startup shim)")

    # Import directory: exact DLL set and exact symbol set per DLL.
    imports = {}
    imp_rva, _imp_size = dirs[1]
    check(imp_rva != 0, "import directory present")
    desc = rva_to_off(imp_rva)
    while desc is not None:
        oft_rva, _tds, _fwd, name_rva, ft_rva = struct.unpack_from(
            "<IIIII", data, desc)
        if oft_rva == 0 and name_rva == 0 and ft_rva == 0:
            break
        name_off = rva_to_off(name_rva)
        dll = data[name_off:data.index(b"\0", name_off)].decode(
            "ascii", "replace")
        thunk_rva = oft_rva or ft_rva
        thunk = rva_to_off(thunk_rva)
        names = set()
        while True:
            val = struct.unpack_from("<Q", data, thunk)[0]
            if val == 0:
                break
            check(not val & (1 << 63),
                  f"{dll}: no ordinal-only imports")
            hint_off = rva_to_off(val & 0x7FFFFFFF)
            names.add(data[hint_off + 2:
                           data.index(b"\0", hint_off + 2)].decode(
                               "ascii", "replace"))
            thunk += 8
        imports[dll.lower()] = names
        desc += 20

    check(set(imports) == set(EXPECTED_IMPORTS),
          f"import DLLs exactly {sorted(EXPECTED_IMPORTS)} "
          f"(got {sorted(imports)})")
    for dll, expected in EXPECTED_IMPORTS.items():
        got = imports.get(dll, set())
        check(got == expected,
              f"{dll} imports exactly the {len(expected)} expected "
              f"kernel symbols (extra {sorted(got - expected)}, "
              f"missing {sorted(expected - got)})")

    if failures:
        for f in failures:
            print(f"FAIL: {f}")
        print(f"check_sys: {checks - len(failures)}/{checks} PASS")
        return 1
    total = sum(len(v) for v in imports.values())
    print(f"check_sys: {checks}/{checks} PASS "
          f"(PE32+ x86-64 native subsystem, entry DriverEntry "
          f"RVA 0x{entry_rva:x}, imports {total} from "
          f"{sorted(imports)}, unsigned; linked in container only, "
          f"never loaded)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
