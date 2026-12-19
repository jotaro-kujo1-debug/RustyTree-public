# DXVK

- URL: https://github.com/doitsujin/dxvk
- License: zlib
- Status: pattern_only
- Mapping: avgpu reference; genuine d3d11/dxgi stay user-provided, never overwritten by default
- Blocker: installing its DLLs replaces genuine DLLs; RustyTree default is genuine + avgpu
- Pieces: D3D8/9/10/11 to Vulkan translation, DXGI implementation, shader state cache
- Jobs: reference for avgpu D3D11 path, fallback graphics door
