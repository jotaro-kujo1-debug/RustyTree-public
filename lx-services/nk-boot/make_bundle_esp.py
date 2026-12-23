#!/usr/bin/env python3
"""Build an NK boot-bundle ESP for an installed Windows disk, without FUSE.

Donor tools/win10.py build_image() writes the bundle into the install's own
ESP through qemu-storage-daemon FUSE exports. This container has no
/dev/fuse, and the Tiny10 image on disk is MBR with a single NTFS partition
(no ESP at all). So: reuse the donor's own read_bundle()/Ntfs/closure code
as-is to extract SYSTEM hive + Start=0 closure from an extracted NTFS
partition file, then write a standalone FAT32 ESP image holding
\\EFI\\BOOT\\BOOTX64.EFI (nkload), \\NK\\nkkrnl.exe (build-os kernel),
\\NK\\cmdline.txt and \\NK\\boot\\Windows\\... (the bundle nkload flat-boots
below \\NK\\boot per donors/code/jgarzik-nk/doc/BOOT.md). The ESP is attached
as its own virtio-blk disk; the Windows disk is attached read-write only
through a qcow2 overlay, so the install image is never written.

Usage: make_bundle_esp.py <ntfs-partition.raw> <esp-out.img> [cmdline]
"""
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
NK = REPO / "donors/code/jgarzik-nk"
sys.path.insert(0, str(NK / "tools"))
import mkesp  # noqa: E402  donor module, used as-is
import win10  # noqa: E402  donor module, used as-is

ESP_MB = 512

MARVIN32_SEED = 0x82EF_4D88_7A4E_55C5


def _marvin32(data: bytes, seed: int = MARVIN32_SEED) -> int:
    """Microsoft Marvin32, mirroring donor lib/registry/log.rs marvin32()."""
    lo, hi = seed & 0xFFFFFFFF, seed >> 32

    def mix(p, q):
        q ^= p
        p = ((p << 20) | (p >> 12)) & 0xFFFFFFFF
        p = (p + q) & 0xFFFFFFFF
        q = ((q << 9) | (q >> 23)) & 0xFFFFFFFF
        q ^= p
        p = ((p << 27) | (p >> 5)) & 0xFFFFFFFF
        p = (p + q) & 0xFFFFFFFF
        q = ((q << 19) | (q >> 13)) & 0xFFFFFFFF
        return p, q

    n = len(data) - (len(data) % 4)
    for i in range(0, n, 4):
        lo = (lo + struct.unpack_from("<I", data, i)[0]) & 0xFFFFFFFF
        lo, hi = mix(lo, hi)
    tail = data[n:]
    final = {0: 0x80, 1: 0x8000 | tail[0] if tail else 0}.get(len(tail))
    if final is None:
        final = (0x80000000 | tail[0] | (tail[1] << 8)
                 | ((tail[2] << 16) if len(tail) > 2 else 0))
        if len(tail) == 2:
            final = 0x00800000 | tail[0] | (tail[1] << 8)
    lo = (lo + final) & 0xFFFFFFFF
    lo, hi = mix(lo, hi)
    lo, hi = mix(lo, hi)
    return lo | (hi << 32)


def _checksum(base: bytes) -> int:
    """REGF base-block checksum, mirroring donor lib/registry/regf.rs."""
    x = 0
    for i in range(127):
        x ^= struct.unpack_from("<I", base, i * 4)[0]
    return 1 if x == 0 else (0xFFFFFFFE if x == 0xFFFFFFFF else x)


def replay_hive(primary: bytes, logs: list[bytes]) -> tuple[bytes, int]:
    """Replay HvLE .LOG1/.LOG2 onto a dirty primary, mirroring donor
    lib/registry/log.rs replay_with_slot_capped(). Returns (image, applied).
    The Tiny10 SYSTEM hive on disk is dirty (primary 438, secondary 437,
    logs at 457/458): nkload and bootset both refuse a dirty hive, while
    the NK kernel would replay logs only for hives it loads from disk."""
    img = bytearray(primary)
    if img[:4] != b"regf" or struct.unpack_from("<I", img, 0x1FC)[0] != _checksum(bytes(img[:512])):
        raise SystemExit("SYSTEM hive: bad primary base block")
    primary_seq, secondary_seq = struct.unpack_from("<II", img, 4)
    if primary_seq == secondary_seq:
        return bytes(img), 0
    entries = []  # (sequence, log_base_sequence, bins_size, root_cell, descs, payload)
    for log in logs:
        if len(log) < 512 or log[:4] != b"regf":
            continue
        if struct.unpack_from("<I", log, 0x1FC)[0] != _checksum(log[:512]):
            continue
        if struct.unpack_from("<I", log, 0x1C)[0] != 6:
            continue
        root_cell = struct.unpack_from("<I", log, 0x24)[0]
        log_base_seq = struct.unpack_from("<I", log, 4)[0]
        off = 512
        while off + 40 <= len(log) and log[off:off + 4] == b"HvLE":
            size = struct.unpack_from("<I", log, off + 4)[0]
            if size < 40 or size % 512 or off + size > len(log):
                break
            e = log[off:off + size]
            hash1, hash2 = struct.unpack_from("<QQ", e, 0x18)
            if _marvin32(e[:0x20]) != hash2 or _marvin32(e[40:]) != hash1:
                break
            seq, bins_size, dirty = struct.unpack_from("<III", e, 0x0C)
            if bins_size == 0 or bins_size % 4096:
                break
            descs = [struct.unpack_from("<II", e, 40 + i * 8) for i in range(dirty)]
            total = sum(sz for _, sz in descs)
            if any(o % 4096 or sz == 0 or sz % 4096 or o + sz > bins_size
                   for o, sz in descs) or 40 + dirty * 8 + total > size:
                break
            payload = e[40 + dirty * 8:40 + dirty * 8 + total]
            entries.append((seq, log_base_seq, bins_size, root_cell, descs, payload))
            off += size
    entries = [e for e in entries if e[0] >= e[1] and e[0] >= secondary_seq]
    if not entries:
        raise SystemExit("SYSTEM hive dirty and no valid HvLE entries (MissingLog)")
    entries.sort(key=lambda e: e[0])
    expected = entries[0][0]
    applied = 0
    last_seq = secondary_seq
    for seq, _base, bins_size, root_cell, descs, payload in entries:
        if seq != expected:
            if applied and seq == last_seq:
                continue
            break
        target = 4096 + bins_size
        if len(img) < target:
            img.extend(b"\0" * (target - len(img)))
        else:
            del img[target:]
        p = 0
        for o, sz in descs:
            img[4096 + o:4096 + o + sz] = payload[p:p + sz]
            p += sz
        if root_cell:
            struct.pack_into("<I", img, 0x24, root_cell)
        struct.pack_into("<I", img, 0x28, bins_size)
        last_seq = seq
        applied += 1
        expected = seq + 1 if seq + 1 != 0 else 1
    if not applied:
        raise SystemExit("SYSTEM hive dirty and HvLE chain did not apply")
    struct.pack_into("<II", img, 4, last_seq, last_seq)
    struct.pack_into("<I", img, 0x1FC, _checksum(bytes(img[:512])))
    print(f"hive replay: primary {primary_seq}/{secondary_seq} -> {last_seq}, "
          f"{applied} HvLE entries applied")
    return bytes(img), applied


def read_bundle_recovered(ntfs) -> dict:
    """win10.read_bundle(), except a dirty SYSTEM hive is first recovered
    from its .LOG1/.LOG2 (donor read_bundle/bootset refuse dirty hives)."""
    hive_real = ntfs.resolve("Windows/System32/config/SYSTEM")
    if hive_real is None:
        raise SystemExit("install has no Windows/System32/config/SYSTEM")
    hive = ntfs.read(hive_real)
    logs = []
    for suffix in (".LOG1", ".LOG2"):
        real = ntfs.resolve("Windows/System32/config/SYSTEM" + suffix)
        if real is not None:
            logs.append(ntfs.read(real))
    hive, _ = replay_hive(hive, logs)
    with tempfile.NamedTemporaryFile(suffix=".hive") as f:
        f.write(hive)
        f.flush()
        r = subprocess.run([str(win10.BOOTSET), f.name],
                           capture_output=True, text=True, check=True)
    start = [ln.split(" ", 2)[2] for ln in r.stdout.splitlines()
             if ln.startswith("boot ")]
    print(f"bootset: {len(start)} boot-start drivers")
    files = win10.closure(start + list(win10.BOOT_FS),
                          win10.windows_fetch(ntfs), win10.peinfo_imports)
    files[hive_real.split("/", 1)[1]] = hive
    return files


def main() -> int:
    ntfs_part, esp_out = Path(sys.argv[1]), Path(sys.argv[2])
    cmdline = sys.argv[3] if len(sys.argv) > 3 else "trace=miss,token"
    loader, kernel = mkesp.binaries("x86_64", "os")
    for p in (loader, kernel):
        if not p.exists():
            raise SystemExit(f"missing NK binary: {p} (make build / build-os first)")

    files = read_bundle_recovered(win10.Ntfs(ntfs_part))
    total = sum(len(d) for d in files.values())
    print(f"bundle: {len(files)} files, {total} bytes")
    for rel in sorted(files):
        print(f"  Windows/{rel} {len(files[rel])}")

    esp_out.parent.mkdir(parents=True, exist_ok=True)
    esp_out.unlink(missing_ok=True)
    with open(esp_out, "wb") as f:
        f.truncate(ESP_MB << 20)

    def mt(*args):
        subprocess.run([str(a) for a in args], check=True, capture_output=True)

    mt("mformat", "-i", esp_out, "-F", "::")
    for d in ("EFI", "EFI/BOOT", "NK", "NK/boot", "NK/boot/Windows"):
        mt("mmd", "-i", esp_out, f"::/{d}")
    mt("mcopy", "-i", esp_out, loader, "::/EFI/BOOT/BOOTX64.EFI")
    mt("mcopy", "-i", esp_out, kernel, "::/NK/nkkrnl.exe")
    cmd = esp_out.with_suffix(".cmdline")
    cmd.write_text(cmdline + "\n")
    try:
        mt("mcopy", "-i", esp_out, cmd, "::/NK/cmdline.txt")
    finally:
        cmd.unlink()
    made = {"NK/boot/Windows"}
    for rel, data in sorted(files.items()):
        parts = rel.replace("\\", "/").split("/")
        for i in range(1, len(parts)):
            d = "NK/boot/Windows/" + "/".join(parts[:i])
            if d not in made:
                mt("mmd", "-i", esp_out, f"::/{d}")
                made.add(d)
        tmp = esp_out.with_suffix(".tmpfile")
        tmp.write_bytes(data)
        try:
            mt("mcopy", "-i", esp_out, tmp, "::/NK/boot/Windows/" + "/".join(parts))
        finally:
            tmp.unlink()
    print(f"esp: {esp_out} ({ESP_MB} MiB FAT32)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
