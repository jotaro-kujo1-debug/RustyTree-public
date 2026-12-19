# Barrer LSW

- URL: https://github.com/barrersoftware/lsw
- License: BFSL-1.2 custom free-only, attribution, no commercialization
- Status: pattern_only
- Mapping: membrane pattern only; genuine DLLs and Tiny10 heart stay truth, stubs never replace genuine DLLs by default
- Blocker: custom BFSL not standard FOSS, derivative must stay free/attributed; kernel module never straight host; GUI/DirectX thin, claims unverified by us
- Pieces: PE loader sections/imports/exports/relocations/IAT patching, DLL chain, 1235+ Win32 stubs 15 DLLs, TEB/PEB/registry emulation, path translation, x64 ABI crossing, optional kernel module syscall routing, MSI installer, .NET CLR bridge claim
- Jobs: membrane PE-loader/stub coverage reference, console System32 target checklist shape
