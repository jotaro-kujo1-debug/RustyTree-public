# CachyOS WSL kernel wiring

Membrane/wiring only, container-tested, established=false.
No PC/guest touch, no kernel built or booted by this lane.

Relevance plain: nested WSL kernel owned by Fedora host;
interop calls become host calls through nested-wsl-bridge.

Fact shape (search 2026-12-24): CachyOS WSL is a rootfs image
(CachyOS/cachyos-wsl, .wsl file, distro name cachyos, WSL
>=2.4.4 for double-click install). It does NOT bring its own
kernel: WSL always runs the Microsoft kernel, linux-cachyos
and its schedulers cannot load inside WSL. Kernel is global
for all WSL2 distros, set in %USERPROFILE%\.wslconfig
[wsl2] kernel= (doubled backslashes), kernelModules= for
modules vhdx on newer WSL. Changing it changes Ubuntu too.
Rollback = remove/rename .wslconfig kernel lines, wsl --shutdown.

So "CachyOS WSL kernel" = microsoft/WSL2-Linux-Kernel built
with Microsoft/config-wsl as base (never generic distro config:
missing HYPERV/VSOCK hangs WSL, HCS_E_CONNECTION_TIMEOUT),
plus `rustytree-wsl.config` fragment merged on top, plus
CachyOS config donor notes below. CachyOS rootfs gives
optimized userspace (v3/v4/znver4 repos probed at first setup,
fish default); kernel side stays Microsoft-shaped.

Files:
- rustytree-wsl.config — fragment: HYPERV, HYPERV_VSOCKETS,
  VSOCKETS, VIRTIO+VIRTIO_FS+FUSE, 9P, NTSYNC if present.
- build-wsl-kernel.sh — clone microsoft/WSL2-Linux-Kernel,
  merge fragment via scripts/kconfig/merge_config.sh when
  present else append+olddefconfig, verify required symbols,
  build bzImage+modules vhdx shape, stage only. --dry-run
  prints plan, builds nothing (container test uses this).
- wslconfig.template — .wslconfig with kernel/kernelModules,
  nestedVirtualization, localhostForwarding; placeholders.
- rollback-wslconfig.ps1 — guest PowerShell: backup .wslconfig,
  strip kernel lines, wsl --shutdown. Not run by this lane.
- rustytree-nested-bridge.service — systemd unit for CachyOS
  distro (needs systemd=true in /etc/wsl.conf, see
  wsl.conf.snippet; boot.command fallback noted there).
- bridge-client.py — autostart client: AF_VSOCK CID2:40001
  interop ping via ../nested_wsl_bridge.py, bounded retry,
  logs established=false, exits clean if no server.
- test_cachyos_wiring.py — container tests.

CachyOS config donor notes (notes only, nothing copied):
linux-cachyos config ideas worth checking against WSL base:
sched-ext/BORE/LAVD do not carry (no CachyOS kernel in WSL);
HZ=1000/preempt choices conflict with Hyper-V guest tuning,
keep Microsoft values; x86-64-v3 codegen is userspace repo
side, kernel stays generic x86-64 for the 3770K (v2 level,
no AVX2 — do not set v3/v4 kernel march). Donor value here
is package/userspace optimization, not kernel config transplant.

Limits: no kernel compiled, no bzImage, no .wslconfig applied,
no CachyOS distro installed/run, no vsock server guest-side,
bridge client unproven against real guest forwarder.
Next seam (needs exact yes): build kernel in container/Actions,
then guest+WSL test only per 2026-12-24 rule; Fedora host
tests still no.
