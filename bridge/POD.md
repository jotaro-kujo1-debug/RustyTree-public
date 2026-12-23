# Special pod — decisions 2026-12-21 evening

Mikal's call after the WinBoat Venus attempt: WinBoat and the Venus
setup are incompatible in practice. WinBoat goes back to stock.
The thin VM becomes our own special pod with LSW shape.

## Disk

- Same install, different pod. `/home/mikal/winboat/data.img` is a
  raw disk file; it does not belong to WinBoat. Our pod points QEMU
  at the same storage folder (`/home/mikal/winboat`, mounted as
  `/storage`), so Windows boots as the same install: Venera driver,
  manual .NET 3.5 fix, profile, everything.
- Whole folder matters, not just data.img: windows.rom,
  windows.vars (UEFI firmware + settings), windows.boot,
  windows.mac, windows.base, windows.ver.
- One at a time. Two QEMUs writing the same disk corrupts it.
  WinBoat stopped while our pod runs it, and the reverse.
- Optional later, Mikal's idea: copy the folder, paste beside the
  original, rename on paste — a cloned second install. Clone only
  with Windows fully shut down. Not the current plan; same-disk
  taking turns is.

## Pod home

- `/home/mikal/POD/` on his PC holds our compose/config.
- Fixed loopback ports, nothing bound to 0.0.0.0 on the host.
- Venus wiring baked into our image/config so a GUI settings save
  cannot erase it (WinBoat GUI rewrites its compose on save).

## Venus facts proven 2026-12-21 (WinBoat attempt, stock dockur 6.05)

Gates cleared in order, each by his pasted logs:

1. nvidia_drm modeset unreadable in container -> software fallback,
   Code 43. Readable copy of `Y` mounted over
   `/sys/module/nvidia_drm/parameters/modeset` -> hardware rendering
   enabled on /dev/dri/renderD128.
2. No NVIDIA GBM backend in stock image -> `gbm_create_device
   failed` loop. 53 CDI bind mounts from /etc/cdi/nvidia.yaml plus
   GBM aliases (libnvidia-allocator.so.1 as nvidia-drm_gbm.so and
   nvidia_gbm.so) -> cleared.
3. Stock 6.05 display.sh maps VGA=virtio to bare virtio-vga-gl,
   appends nothing. Venus needs blob/venus/hostmem/max_hostmem
   (hostmem power of two; 2G used under GTX 1060 3GB).
4. Stock image libvirglrenderer contains Venus, but image has no
   libvulkan loader and no libXext.so.6, which the NVIDIA ICD
   library needs. Mounting host libvulkan.so.1.4.363 and host
   libXext -> vkCreateInstance 0, one physical device enumerated
   in the compose container for the first time.
5. QEMU still aborted (signal 6) after Windows boot with Venus
   globals, assertion text never captured. Shared memfd guest RAM
   (`-object memory-backend-memfd,id=mem,size=8G,share=on` +
   `-numa node,memdev=mem`) got container up ~1 minute, Windows
   started successfully, no abort; guest API had not answered yet
   when Mikal called the revert.

Guest proof still pending everywhere: Venera panel beyond baseline
3 passed / 33 failed (D3D9 only; D3D11 0/21, D3D12 0/10,
Vulkan 0/2). Container up, RDP login, Vulkan enumeration, or a
hardware-rendering log line is not proof.

## Revert

WinBoat compose restored from
`~/.winboat/podman-compose.yml.bak-before-venus`; Venus version kept
as `podman-compose.yml.venus-attempt` for the mount list.

## Setup must find the existing disk first

Mikal, 2026-12-21 ~20:35 PST: the pod setup should use the disk
already on his machine, look for an existing data image in the pod
folder and known places, and ask whether he already has a pod —
not assume fresh.

Order of operations for setup/GUI first run:

1. Look in `/home/mikal/POD/` for an existing data.img / storage
   set. If found, use it.
2. Look in known existing locations (`~/winboat/` and other pod
   storage folders) for a data.img with its windows.* set.
3. Ask: do you already have a pod / Windows disk to use? Show what
   was found with paths and sizes, let him pick.
4. Fresh install is the last option, only when nothing exists or
   he explicitly chooses it. Never silently create a new disk
   beside an existing install (that is how setups get replaced).
