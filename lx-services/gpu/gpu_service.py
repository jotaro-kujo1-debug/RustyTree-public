#!/usr/bin/env python3
"""LX GPU service prototype: seat answers adapter/capset queries.

Membrane only. Not wired into lx-direct dispatch yet; service numbers
below are proposed next-free values (lx-direct uses 1-5, reverse 101).
Payloads fit the ring slot DATA_MAX=240 bytes. Fail closed on unknown
query, bad version, oversize. No sockets, no binds: pure encode/decode
plus identity selection, so the seat can call dispatch() in-process.
"""
import os
import struct

SVC_GPU_QUERY_ADAPTER = 6   # proposed, not yet in lx-direct
SVC_GPU_GET_CAPSETS = 7     # proposed, not yet in lx-direct
VERSION = 1
DATA_MAX = 240

STATUS_OK = 0
STATUS_NOT_IMPLEMENTED = 0xC0000002
STATUS_INVALID_PARAMETER = 0xC000000D

CAPSET_VIRGL = 1
CAPSET_VIRGL2 = 2
CAPSET_GFXSTREAM = 3
CAPSET_VENUS = 4            # VIRTIO_GPU_CAPSET_VENUS, virtio_gpu.h
CAPSET_CROSS_DOMAIN = 5

FLAG_DUMMY = 1
FLAG_VENUS = 2
FLAG_VIRGL2 = 4
FLAG_HOST_PCI_IDENTITY = 8

# Adapter reply: vendor, device, subsys, revision, luid_lo, luid_hi,
# wddm_major, wddm_minor, vram_mb, flags, name[64], driver[64]
_ADAPTER = struct.Struct("<10I64s64s")
assert _ADAPTER.size <= DATA_MAX, _ADAPTER.size
# Capsets reply: count, then count * (capset_id, version)
_CAPSETS_HDR = struct.Struct("<I")


def _pad(text, size=64):
    raw = text.encode("utf-8")[: size - 1]
    return raw + b"\0" * (size - len(raw))


def dummy_adapter():
    """Container identity: Lavapipe software adapter, as proven in
    docs/AVGPU-DIRECT-DXG.md (1414:008c, WDDM 1.2, LUID low 0x4e544c59)."""
    return dict(vendor=0x1414, device=0x008C, subsys=0, revision=0,
                luid_lo=0x4E544C59, luid_hi=0, wddm=(1, 2), vram_mb=0,
                flags=FLAG_DUMMY, name="ntlayer software adapter (LLVMpipe)",
                driver="avgpu_umd.dll", capsets=[(CAPSET_VIRGL2, 1)])


def host_adapter_from_env(env=None):
    """GTX 1060 identity shape for PC. Device id must come from the host
    (RT_GPU_DEVICE_ID, hex) -- 3GB and 6GB cards differ, so no guessed
    default; missing id fails closed to dummy. Name/vendor are shape,
    proof is the PC run reading real PCI IDs + Vulkan deviceName."""
    env = os.environ if env is None else env
    raw = env.get("RT_GPU_DEVICE_ID", "").strip()
    if not raw:
        return None
    try:
        device = int(raw, 16)
    except ValueError:
        return None
    return dict(vendor=0x10DE, device=device, subsys=0, revision=0,
                luid_lo=0x4E544C59, luid_hi=0, wddm=(3, 1),
                vram_mb=int(env.get("RT_GPU_VRAM_MB", "3072")),
                flags=FLAG_HOST_PCI_IDENTITY | FLAG_VENUS | FLAG_VIRGL2,
                name=env.get("RT_GPU_NAME", "NVIDIA GeForce GTX 1060"),
                driver="avgpu_umd.dll",
                capsets=[(CAPSET_VIRGL2, 1), (CAPSET_VENUS, 1)])


def select_adapter(env=None):
    return host_adapter_from_env(env) or dummy_adapter()


def encode_adapter(a):
    return _ADAPTER.pack(a["vendor"], a["device"], a["subsys"],
                         a["revision"], a["luid_lo"], a["luid_hi"],
                         a["wddm"][0], a["wddm"][1], a["vram_mb"],
                         a["flags"], _pad(a["name"]), _pad(a["driver"]))


def decode_adapter(data):
    if len(data) != _ADAPTER.size:
        raise ValueError("bad adapter payload size")
    v = _ADAPTER.unpack(data)
    return dict(vendor=v[0], device=v[1], subsys=v[2], revision=v[3],
                luid_lo=v[4], luid_hi=v[5], wddm=(v[6], v[7]),
                vram_mb=v[8], flags=v[9],
                name=v[10].split(b"\0")[0].decode(),
                driver=v[11].split(b"\0")[0].decode())


def encode_capsets(capsets):
    out = _CAPSETS_HDR.pack(len(capsets))
    for cid, ver in capsets:
        out += struct.pack("<II", cid, ver)
    assert len(out) <= DATA_MAX
    return out


def decode_capsets(data):
    if len(data) < 4:
        raise ValueError("short capsets payload")
    (count,) = _CAPSETS_HDR.unpack(data[:4])
    if len(data) != 4 + count * 8:
        raise ValueError("capsets size mismatch")
    return [struct.unpack_from("<II", data, 4 + i * 8) for i in range(count)]


def dispatch(service, data, env=None):
    """Seat entry: (status, payload). Request = u32 version only.
    Unknown service / bad version / oversize fail closed."""
    if len(data) > DATA_MAX:
        return STATUS_INVALID_PARAMETER, b""
    if service not in (SVC_GPU_QUERY_ADAPTER, SVC_GPU_GET_CAPSETS):
        return STATUS_NOT_IMPLEMENTED, b""
    if len(data) != 4 or struct.unpack("<I", data)[0] != VERSION:
        return STATUS_INVALID_PARAMETER, b""
    adapter = select_adapter(env)
    if service == SVC_GPU_QUERY_ADAPTER:
        return STATUS_OK, encode_adapter(adapter)
    return STATUS_OK, encode_capsets(adapter["capsets"])


if __name__ == "__main__":
    req = struct.pack("<I", VERSION)
    status, payload = dispatch(SVC_GPU_QUERY_ADAPTER, req)
    print(hex(status), decode_adapter(payload))
    status, payload = dispatch(SVC_GPU_GET_CAPSETS, req)
    print(hex(status), decode_capsets(payload))
