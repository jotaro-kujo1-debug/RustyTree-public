#!/bin/sh
# avgpu host -> LiberNT dxgkrnl arm (UMDRIVERNAME) -> NekoNT direct DLL -> Vulkan.
# Membrane/Neko local. See docs/AVGPU-DIRECT-DXG.md for evidence + blockers.
# Needs: $SYSROOT (LiberNT sysroot with nekovk.dll, avgpu_umd.dll in
# system32), ./ntlayer-direct beside CWD, Lavapipe or host Vulkan ICD.
set -eu
SYSROOT=${SYSROOT:?set SYSROOT to LiberNT sysroot dir}
ICD=${VK_ICD_FILENAMES:?set VK_ICD_FILENAMES to host Vulkan ICD json}
PROG=${1:-present_probe.exe}
VK_ICD_FILENAMES="$ICD" NT_DIRECT="$PROG" NT_GPU=1 NT_AVGPU=1 \
NT_WIN32K=1 NT_W32K_SESSION=1 NT_PRESENT=1 NT_DXGLOG=1 \
timeout 60 ./ntlayer-direct "$SYSROOT" "C:\\$PROG"
# Expect: QueryAdapterInfo type=1, avgpu_umd OpenAdapter10_2,
# [gpu] route: direct driver, present device hr=0 fl=0xb000.
# Present hr=0xd00000bb = occluded when no Wayland viewer runs.
