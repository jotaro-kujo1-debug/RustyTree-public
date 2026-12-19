# Raven (Project-Colony)

- URL: https://github.com/Project-Colony/Raven
- License: GPL-3.0
- Status: pattern_only
- Mapping: winroot pattern only; symlink winroot + heart truth stay
- Blocker: GPL; full-tree mount write risk vs our read-only winroot/staged writes; claims unverified
- Pieces: real Windows install mounted C: read-only overlay write, Wine ntdll/win32u syscall boundary only, registry hive projection, binfmt_misc
- Jobs: genuine winroot overlay comparison, shadow-only-boundary-DLL shape
