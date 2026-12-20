# avgpu host -> NK -> LiberNT dxgkrnl arm -> NekoNT direct DLL -> Vulkan

Membrane / Neko local. Not heart-backed. LiberNT is ReactOS-derived, not
genuine Microsoft. Dummy GPU = Lavapipe (llvmpipe) in container. GTX 1060
proof is PC-only, later, Mikal's run.

## Chain, avgpu host side first

1. avgpu host UMD (`avgpu_umd.dll`, own code, D3D11 FL11): imports only
   kernel32/ucrtbase/user32. Loads `vulkan-1.dll` at runtime
   (`LoadLibraryA("vulkan-1.dll")`, avgpu main.c:312), GetProcAddress for
   Vulkan incl. vkCreateWin32SurfaceKHR/swapchain/present. Boundary:
   genuine-or-LiberNT dxgi/d3d11 above, avgpu DDI below, Windows
   vulkan-1.dll loader -> ICD below that. DXVK/vkd3d-proton are
   reference/fallback only, never overwrite genuine DLLs by default.
2. NK authority/session/object: NK crates already linked (registry, alpc,
   executive, process, memory, io, security, apiset, object, rtl, ntabi;
   stateful hive query, SYSTEM token S-1-5-18 integrity 16384, ALPC
   connect/request/reply, object symlink follow). Exact seam: LiberNT
   syscalls are answered only by NekoNT ntlayer SUD handler today. NK
   should answer authority/session/object/registry/token/ALPC where
   ntlayer invents/local-answers; ntlayer keeps PE loading, memory,
   threads, win32k hosting, minimal dxgkrnl adapter, direct Vulkan gate.
   Route: ntlayer syscall dispatch -> NK adapter for
   object/session/token/registry/ALPC; dxgkrnl D3DKMT adapter
   identity/session checks -> NK session/object authority; avgpu
   present/resource identity -> NK object handles, not fake zeros.
   Not implemented yet. LiberNT stack does not listen to NK yet.
3. LiberNT dxgkrnl/win32k stack: real `dxgkrnl.sys` (1.1M) in sysroot is
   NOT hosted. NekoNT `dxgkrnl.inc` is a minimal dxgkrnl answering
   adapter-level D3DKMT (enumerate/open/close, QueryAdapterInfo,
   CreateDevice/DestroyDevice, VidPn owner, vblank, video memory);
   everything else STATUS_NOT_SUPPORTED. Adapter LUID low 0x4e544c59
   ("NTLY"); nekovk asks D3DKMT for it so DXGI reports the same.
   Software identity: Microsoft Basic Render Driver 1414:008c,
   "ntlayer software adapter (LLVMpipe)", WDDM 1.2. With NT_DXVK=1 and
   host DRM boot_vga IDs it reports host GPU PCI IDs/name/driver,
   WDDM 3.1, DEVPKEY_Gpu_Luid — the GTX 1060 identity seam: host PCI
   IDs + Vulkan deviceName + same LUID across DXGI/D3DKMT/nekovk.
   Arm operating DXG directly = this minimal dxgkrnl presenting one
   normal adapter; D3D12 adapter identity comes from DXGI enum +
   D3DKMT QueryAdapterInfo + Vulkan physical device, feature level
   from the D3D12 runtime/UMD caps.
4. NekoNT direct DLL: `ntlayer-direct` + `nekovk.dll` ICD. Windows
   vulkan-1.dll loader -> nekovk -> generated direct driver functions
   in the ntlayer-direct process (one assembly gate, like a syscall)
   -> host Vulkan. No ntgpu bridge hop.
5. Host Vulkan/Wayland: Lavapipe dummy here; NVIDIA Vulkan on PC later.
   Wayland present needs ntview-wl + compositor; container has no
   sway/grim, so present returns occluded (below), device/frames real.

## Wiring seam that was missing

`QueryAdapterInfo` type 1 KMTQAITYPE_UMDRIVERNAME returned
0xc0000034 NOT_FOUND ("no user-mode D3D driver DLL -> wined3d").
avgpu never loads through DXGI until type 1 returns `avgpu_umd.dll`
in D3DKMT_UMDFILENAMEINFO layout (u32 Version, WCHAR name[260],
size 524) and avgpu_umd.dll sits in sysroot system32. Proven in
scratch with NT_AVGPU=1 gate in dxgkrnl.inc; donor code in repo
unchanged. Land as RustyTree patch/script layer, not silent donor
rewrite. Credits: NekoNT GPL-3.0, LiberNT GPL-3.0/ReactOS headers.

## Verified runs, 2026-12-20 container, Lavapipe dummy GPU

Build: ntlayer, ntlayer-direct, ntgpu from vendored NekoNT scratch;
vkb_gen.h 616 commands, vkd_gen.h 600 direct commands, vkd layout
1299 structs / 6531 offsets match, vkd_enter/leave PASS. nekovk.dll
64-bit built; 32-bit blocked (no i686 mingw in container).

Direct Vulkan (vkfill.exe, LiberNT vulkan-1.dll -> nekovk direct):
`[gpu] route: direct driver`, llvmpipe api=1.4.318,
`readback[0]=0xC0FFEE42 [1023]=0xC0FFEE42 -> GPU OK`, rc=0.

avgpu chain (present_probe.exe, LiberNT dxgi/d3d11 labelled LiberNT,
avgpu_umd.dll, NT_AVGPU=1):
`[dxg] QueryAdapterInfo type=1 size=524`,
`avgpu_umd: OpenAdapter10_2`, `vulkan: procs loaded from vulkan-1.dll`,
`[gpu] route: direct driver [present_probe.exe]`,
`vulkan: device ready`, `present device hr=0x0 fl=0xb000` (FL11_0),
frames GetBuffer/CreateRTV hr=0, Present hr=0xd00000bb occluded
(no Wayland viewer in container), `present done`, rc=0.
Genuine dxgi/d3d11 in LiberNT sysroot blocked earlier: genuine
d3d11 snaps msvcrt.dll!_Wcsftime, LiberNT msvcrt lacks it; Wine
msvcrt snaps ntdll!__wine_dbg_get_channel_flags. Genuine-above-avgpu
is already proven in the Wine avgpu prefix (RESULT.md: FL11, VS/PS/CS
5.0, Present1, Wayland grim frame, VLC D3D11). No Microsoft binaries
committed.

D3D12 dummy GPU (d3d12probe.exe, LiberNT d3d12.dll = Wine
native12/vkd3d-shader -> Vulkan, labelled LiberNT):
`factory hr=0x0`, `adapter 0 NVIDIA GeForce GTX 470 vendor=0x1414
device=0x8c flags=0x2` (software adapter identity, dummy),
`[gpu] route: direct driver`, `D3D12CreateDevice FL11_0 hr=0x0`,
`maxFL hr=0x0 level=0xb100` (FL11_1), rc=0. avgpu itself is D3D11
UMD only (OpenAdapter10/10_2/11, no OpenAdapter12), so genuine
d3d12core -> avgpu D3D12 is not proven; jump-one-step today is
LiberNT d3d12 -> direct Vulkan. Real D3D12 normal adapter on GTX
1060 = same identity seam with host PCI IDs + NVIDIA Vulkan, PC run.

## Bridge vs direct differential, same vkfill workload

heaptrack/perf/valgrind unavailable in container; strace -c + wall,
3 runs each, both GPU OK rc=0.

| route | wall median | syscalls (strace -f -c total) | hop |
|---|---|---|---|
| bridge (ntlayer + ntgpu process) | 0.173s | 3912 | nekovk -> ntgpu marshalling |
| direct (ntlayer-direct) | 0.123s | 3752 | nekovk -> in-process gate |

Direct: 160 fewer syscalls (-4.1%), one less process hop. Small
workload, startup-dominated; no bigger claim without bigger data.

## Reproduce

`scripts/avgpu-direct-dxg.sh` documents env/route; needs LiberNT
sysroot + built ntlayer-direct/nekovk.dll/avgpu_umd.dll + Lavapipe
ICD json. Screenshot proof owed on a Wayland host (ntview-wl +
grim); container log proof above is the current evidence.
