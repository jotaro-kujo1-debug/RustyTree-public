# NekoNT

- URL: https://github.com/m0nnnna/NekoNT
- License: GPL-3.0; LiberNT parts keep own headers
- Status: pattern_only
- Mapping: membrane pattern only; Tiny10 heart stays truth, genuine user DLLs stay genuine, LiberNT DLLs never replace them
- Blocker: GPL-3.0 code never copied into private core; LiberNT is ReactOS-derived, not genuine Windows; experimental, one machine, anti-cheat unassessed
- Pieces: NT syscalls trapped with Linux Syscall User Dispatch, answered by ntlayer userspace process, handles/memory/threads/files/registry stand-ins, LiberNT hive engine registry, win32k.sys host, shared window-station session arena, ntview-wl Wayland windows/input, ntgpu Vulkan bridge or direct driver, 64-bit and WoW64 programs, Qt app manager
- Jobs: membrane NT-door answering shape, HWND to Wayland surface pattern, GPU bridge versus direct-driver tradeoff

- Arm (2026-12-20): LiberNT win32k userspace tendril + Open-Shell StartMenu plug-in screenshot test, docs/LIBERNT-WIN32K-ARM.md; blocker Progman/Shell_TrayWnd (LiberNT explorer IsWindow assert), menu paint not proven.
