#!/usr/bin/env python3
# RustyTree reskin splice (Mikal 2026-12-20 23:46 PST:
# "Wines logo get it out / It's alcohol / I want rustytree
# as logo / Make rustytree a reskin that brings the
# Microsoft stuff that could be showing back and gets rid
# of the wine incentivising").
#
# Visible surface only: what shows reads Microsoft/Windows
# (WordPad, DirectX Options, Minesweeper) or carries the
# RustyTree tree logo (Oliver Tree-faced tree, no
# wineglass, assets/rustytree-logo.png derived from his
# canonical 1080px original). No Wine name, W icon, or
# wine glass in the UI. Wine credit stays in docs/notices
# and About-box copyright lines -- credit is not branding.
#
# Splice layer only, same pattern as the ntdll weave:
# patch the ROOT copy, atomic replace (breaks the seed
# hardlink), seed sysroot never mutated, no binaries
# committed. All string swaps are same-length UTF-16LE
# in-place (RT_STRING/RT_MENU/RT_VERSION safe); icon
# swaps replace RT_ICON DIB pixel data at identical size.
# Idempotent: already-reskinned files are left alone.
#
# Usage: libernt-reskin.py <logo.png> <file> [file...]
# File kind is picked by basename; unknown names skipped.
import os
import struct
import sys
import zlib

# basename -> same-length (old, new) UTF-16LE swaps.
# Longer names first so substrings do not pre-empt them.
SWAPS = {
    "wined3dcfg.cpl": [
        ("LiberNT WineD3D Configuration Control Panel",
         "Windows DirectX Configuration Control Panel"),
        ("Configures WineD3D runtime settings.",
         "Configures DirectX runtime settings."),
        ("WineD3D Options", "DirectX Options"),
        ("WineD3Dcfg.cpl", "DirectXcfg.cpl"),
        ("WineD3Dcfg", "DirectXcfg"),
        ("WineD3D", "DirectX"),
    ],
    "wordpad.exe": [
        ("Wordpad de Wine", "WordPad        "),
        ("Wine Wordpad", "WordPad     "),
        ("Wine WordPad", "WordPad     "),
        ("Wine", "    "),  # locale menu fragments, no functional hits
    ],
    "winmine.exe": [
        ("LiberNT WineMine Game", "Windows Minesweeper  "),
        ("mineur de Wine", "Minesweeper   "),
        ("&Over WineMine", "&About Mines  "),
        ("WineMine", "Mines   "),
        ("Wine", "    "),
    ],
    "appwiz.cpl": [
        ("Wine Gecko", "Web Engine"),
    ],
}
# Files whose RT_ICON set becomes the RustyTree tree logo.
ICON_FILES = {"wined3dcfg.cpl"}


def decode_png_rgba(path):
    """Stdlib PNG decode: 8-bit RGB/RGBA, non-interlaced."""
    data = open(path, "rb").read()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", "not a PNG"
    pos, idat, w, h, depth, ctype = 8, b"", 0, 0, 0, 0
    while pos < len(data):
        ln, typ = struct.unpack_from(">I4s", data, pos)
        chunk = data[pos + 8:pos + 8 + ln]
        if typ == b"IHDR":
            w, h, depth, ctype, _, _, inter = struct.unpack(">IIBBBBB", chunk)
            assert depth == 8 and ctype in (2, 6) and inter == 0, \
                "logo PNG must be 8-bit RGB/RGBA non-interlaced"
        elif typ == b"IDAT":
            idat += chunk
        pos += 12 + ln
    bpp = 4 if ctype == 6 else 3
    raw = zlib.decompress(idat)
    stride = w * bpp
    out = bytearray(h * stride)
    prev = bytearray(stride)
    p = 0
    for y in range(h):
        filt = raw[p]; p += 1
        line = bytearray(raw[p:p + stride]); p += stride
        for i in range(stride):
            a = line[i - bpp] if i >= bpp else 0
            b = prev[i]
            c = prev[i - bpp] if i >= bpp else 0
            if filt == 1:
                line[i] = (line[i] + a) & 0xFF
            elif filt == 2:
                line[i] = (line[i] + b) & 0xFF
            elif filt == 3:
                line[i] = (line[i] + (a + b) // 2) & 0xFF
            elif filt == 4:
                pa, pb, pc = abs(b - c), abs(a - c), abs(a + b - 2 * c)
                pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                line[i] = (line[i] + pr) & 0xFF
        out[y * stride:(y + 1) * stride] = line
        prev = line
    if bpp == 3:  # expand to RGBA, opaque
        rgba = bytearray(w * h * 4)
        for i in range(w * h):
            rgba[i * 4:i * 4 + 3] = out[i * 3:i * 3 + 3]
            rgba[i * 4 + 3] = 255
        out = rgba
    return w, h, bytes(out)


def resize_rgba(w, h, px, size):
    """Bilinear resize of square RGBA to size x size."""
    if w == size and h == size:
        return px
    out = bytearray(size * size * 4)
    for y in range(size):
        sy = (y + 0.5) * h / size - 0.5
        y0 = max(0, int(sy)); y1 = min(h - 1, y0 + 1); fy = sy - int(sy)
        for x in range(size):
            sx = (x + 0.5) * w / size - 0.5
            x0 = max(0, int(sx)); x1 = min(w - 1, x0 + 1); fx = sx - int(sx)
            o = (y * size + x) * 4
            for ch in range(4):
                v = (px[(y0 * w + x0) * 4 + ch] * (1 - fx) * (1 - fy)
                     + px[(y0 * w + x1) * 4 + ch] * fx * (1 - fy)
                     + px[(y1 * w + x0) * 4 + ch] * (1 - fx) * fy
                     + px[(y1 * w + x1) * 4 + ch] * fx * fy)
                out[o + ch] = int(v + 0.5)
    return bytes(out)


def icon_dib(size, rgba):
    """RT_ICON image: BITMAPINFOHEADER + BGRA bottom-up +
    zero AND mask, exactly the layout Wine/LiberNT ships."""
    hdr = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32,
                      0, size * size * 4, 0, 0, 0, 0)
    xor = bytearray()
    for y in range(size - 1, -1, -1):
        for x in range(size):
            r, g, b, a = rgba[(y * size + x) * 4:(y * size + x) * 4 + 4]
            xor += bytes((b, g, r, a))
    mask_row = ((size + 31) // 32) * 4
    return hdr + bytes(xor) + b"\0" * (mask_row * size)


def rt_icons(b):
    """Yield (file_offset, size) for each RT_ICON resource."""
    pe = struct.unpack_from("<I", b, 0x3C)[0]
    nsec = struct.unpack_from("<H", b, pe + 6)[0]
    opt = struct.unpack_from("<H", b, pe + 20)[0]
    magic = struct.unpack_from("<H", b, pe + 24)[0]
    dd = pe + 24 + (112 if magic == 0x20B else 96)
    rsrc_rva, _ = struct.unpack_from("<II", b, dd + 2 * 8)
    secs = []
    for i in range(nsec):
        o = pe + 24 + opt + i * 40
        vs, va, rs, rp = struct.unpack_from("<IIII", b, o + 8)
        secs.append((va, vs, rp, rs))

    def off(rva):
        for va, vs, rp, rs in secs:
            if va <= rva < va + max(vs, rs):
                return rp + (rva - va)
        raise ValueError("rva outside sections")

    base = off(rsrc_rva)
    found = []

    def walk(d, path):
        named, ids = struct.unpack_from("<HH", b, base + d + 12)
        for i in range(named + ids):
            name, data = struct.unpack_from("<II", b, base + d + 16 + i * 8)
            if data & 0x80000000:
                walk(data & 0x7FFFFFFF, path + [name])
            elif path and path[0] == 3:  # RT_ICON
                rva, sz, _, _ = struct.unpack_from("<IIII", b, base + data)
                found.append((off(rva), sz))

    walk(0, [])
    return found


def reskin(path, logo):
    name = os.path.basename(path).lower()
    if name not in SWAPS:
        return "%s: skipped (no reskin rule)" % name
    b = bytearray(open(path, "rb").read())
    changed = []
    for old, new in SWAPS[name]:
        assert len(old) == len(new), (old, new)
        o, n = old.encode("utf-16le"), new.encode("utf-16le")
        hits = b.count(o)
        if hits:
            b = bytearray(bytes(b).replace(o, n))
            changed.append("%r->%r x%d" % (old, new, hits))
    if name in ICON_FILES:
        w, h, px = logo
        for off, sz in rt_icons(bytes(b)):
            # DIB header: width at +4, height (2x) at +8.
            iw = struct.unpack_from("<i", b, off + 4)[0]
            dib = icon_dib(iw, resize_rgba(w, h, px, iw))
            if len(dib) != sz:
                return "%s: FAIL icon %dpx size %d != resource %d" % (
                    name, iw, len(dib), sz)
            if bytes(b[off:off + sz]) != dib:
                b[off:off + sz] = dib
                changed.append("icon %dpx -> tree logo" % iw)
    if not changed:
        return "%s: already reskinned" % name
    tmp = path + ".reskin-tmp"
    with open(tmp, "wb") as f:
        f.write(b)
    os.chmod(tmp, os.stat(path).st_mode)
    os.replace(tmp, path)  # breaks seed hardlink, seed untouched
    return "%s: %s" % (name, "; ".join(changed))


def main():
    logo = decode_png_rgba(sys.argv[1])
    for path in sys.argv[2:]:
        if os.path.isfile(path):
            print("[reskin]", reskin(path, logo))


if __name__ == "__main__":
    main()
