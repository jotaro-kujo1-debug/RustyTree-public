#!/usr/bin/env python3
"""Generate an own 32x32 ICO (green square, black border) in the work dir."""
import struct, sys
W = H = 32
rows = []
for y in range(H - 1, -1, -1):  # BMP bottom-up
    row = b""
    for x in range(W):
        border = x in (0, W - 1) or y in (0, H - 1)
        row += bytes([0, 0, 0, 255]) if border else bytes([0, 160, 0, 255])  # BGRA
    rows.append(row)
xor = b"".join(rows)
and_mask = b"\0" * (H * 4)
bmp = struct.pack("<IiiHHIIiiII", 40, W, H * 2, 1, 32, 0, len(xor) + len(and_mask), 0, 0, 0, 0) + xor + and_mask
ico = struct.pack("<HHH", 0, 1, 1) + struct.pack("<BBBBHHII", W, H, 0, 0, 1, 32, len(bmp), 6 + 16) + bmp
open(sys.argv[1], "wb").write(ico)
print(f"icon_bytes={len(ico)}")
