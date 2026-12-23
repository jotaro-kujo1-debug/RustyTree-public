# LX GPU service — seat answers adapter query (membrane)

Plain shape: guest asks the host seat "what GPU do I have?", seat
answers with one adapter identity. Same identity across DXGI /
D3DKMT / Vulkan, which is the seam `docs/AVGPU-DIRECT-DXG.md` proved
in container with the dummy and named for the GTX 1060 on PC.

Not wired into lx-direct dispatch yet. Proposed service numbers
(next free; lx-direct uses 1–5, reverse 101):

| Service | Number | Request | Reply |
|---|---|---|---|
| GPU_QUERY_ADAPTER | 6 | u32 version=1 | fixed adapter struct, 168 B ≤ ring DATA_MAX 240 |
| GPU_GET_CAPSETS | 7 | u32 version=1 | count + (capset_id, version) pairs |

Adapter reply fields: vendor, device, subsys, revision, LUID lo/hi,
WDDM major/minor, VRAM MB, flags (dummy / venus / virgl2 /
host-PCI-identity), name[64], UMD driver name[64] (`avgpu_umd.dll`,
the QueryAdapterInfo type-1 seam from the avgpu doc).

Identity selection, fail closed:
- No host identity in env → dummy: 1414:008c Lavapipe software
  adapter, WDDM 1.2, LUID low 0x4e544c59 ("NTLY"), VIRGL2 capset.
  This is the container-proven identity, not a guess.
- `RT_GPU_DEVICE_ID` (hex) set by host probe → GTX 1060 shape:
  vendor 10de, device from env (3GB/6GB cards differ — never
  guessed), WDDM 3.1, VENUS+VIRGL2 capsets. PC proof still owed:
  real PCI IDs + Vulkan deviceName read on Mikal's machine.
- Bad/missing device id → dummy, never invented identity.
- Unknown service → STATUS_NOT_IMPLEMENTED; bad version/oversize →
  STATUS_INVALID_PARAMETER. No sockets, no binds; seat calls
  `dispatch()` in-process over the ring.

## Venus capset facts (searched 2026-12-21)

- `VIRTIO_GPU_CAPSET_VENUS = 4` in virtio_gpu.h (VIRGL=1, VIRGL2=2,
  GFXSTREAM=3, VENUS=4, CROSS_DOMAIN=5):
  https://chromium.googlesource.com/chromiumos/platform/minigbm/+/958cd774ae1afe3daf688ee3dd0ca221b1cfa121/virtgpu.h
  and kernel UAPI patch context:
  https://lore.kernel.org/dri-devel/4eda682a-f5b9-418a-a0a9-2adbff3f1b55@collabora.com/T/
- Venus exposes Vulkan through virglrenderer (`VIRGL_RENDERER_VENUS`,
  `-Dvenus=enabled`), guest discovers capsets via
  VIRTIO_GPU_CMD_GET_CAPSET_INFO / GET_CAPSET — the same
  query-then-caps shape this service mirrors:
  https://gist.github.com/mildsunrise/ad48bc19c30b36197b57756b7fd98bba
- QEMU: Venus capset needs host blob support,
  `-device virtio-gpu-gl,hostmem=8G,blob=true,venus=true`;
  Vulkan translation since virglrenderer v1.0.0:
  https://QEMU-project.gitlab.io/QEMU/system/devices/virtio/virtio-gpu.html
- LiberNT map (donors/libernt-lx.md): lxgpu channel IOCTL
  0x820–0x822, messages GET_CAPS/CTX_CREATE/RES_CREATE/SUBMIT/
  TRANSFER/BLOB_CREATE, capsets VIRGL2=2, VENUS=4, header
  {Type, Size, Serial, Status}, max 16 MiB. Same Venus family,
  opposite direction. Our service is the identity/caps head of that
  channel; submit/transfer stay with avgpu/Venus data plane, not
  the ring (ring slot is 240 B, frames never cross it).

## avgpu donor overlap

| Piece | Donor / existing | This service |
|---|---|---|
| Adapter identity (PCI IDs, LUID, WDDM) | NekoNT dxgkrnl.inc minimal D3DKMT, NT_DXVK host-identity seam | Seat answers same fields over ring; one authority |
| UMD name seam | QueryAdapterInfo type 1 → avgpu_umd.dll (524 B layout) | driver[64] field carries same name |
| D3D11 UMD | avgpu_umd.dll FL11, OpenAdapter10/10_2/11, no OpenAdapter12 | Unchanged; service only names the adapter |
| Vulkan data plane | nekovk direct DLL → host Vulkan; Lavapipe dummy proven, readback 0xC0FFEE42 | Unchanged; VENUS capset advertised only with host identity |
| Venus transport | Pod virtio-gpu-gl venus=true (parked, host Venus not answering on PC yet) | Capset query shape ready; transport proof is PC |
| LiberNT lxgpu | GET_CAPS/CTX_CREATE/SUBMIT over IOCTL channel, GPL-3.0 map only | Shape credited; no code copied |

## Blockers / honest limits

- Membrane: protocol + identity selection tested in container;
  no guest has asked this service; lx-direct dispatch not wired
  (ownership: this lane is lx-services/gpu/ only).
- GTX 1060 identity is shape until PC probe reads real device id;
  avgpu D3D12 (OpenAdapter12) still absent, per avgpu doc.
- Host Venus answering on PC unproven (pod GPU parked Dec 21);
  capset advertisement must stay gated on host identity until then.

Test: `python3 lx-services/gpu/test_gpu_service.py`
