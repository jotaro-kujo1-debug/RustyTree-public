# ARCH_ABI.md — PE32 vs PE32+

## Two formats, not one

| | PE32 (0x10B, x86, 32-bit) | PE32+ (0x20B, x64, 64-bit) |
|---|---|---|
| Optional-header magic | 0x10B | 0x20B |
| COFF Machine | 0x14C (I386) | 0x8664 (AMD64) |
| ImageBase field | u32 @ +28 | u64 @ +24 |
| Optional header size | 224 bytes | 240 bytes |
| DataDirectory offset | +96 | +112 |
| Import thunk entry | 4 bytes | 8 bytes |
| Ordinal flag bit | 0x80000000 | 0x8000000000000000 |
| Relocation type | IMAGE_REL_BASED_HIGHLOW (3), 32-bit slot | IMAGE_REL_BASED_DIR64 (10), 64-bit slot |
| Pointer size / alignment | 4-byte pointers, 4-byte natural alignment | 8-byte pointers, 8-byte natural alignment |
| Calling convention | `__cdecl`/`__stdcall`/`__fastcall` (x86, caller/callee cleanup rules differ) | Single x64 convention: RCX, RDX, R8, R9 + stack, 32-byte shadow space |
| TLS | TLS directory, `__tls_array` via FS segment | TLS directory, `__tls_array` via GS segment |
| Exception handling | x86 SEH: handler chains on the stack (`FS:[0]`), frame-based | x64: `.pdata` + `.xdata` unwind tables, `RUNTIME_FUNCTION` entries, no stack handler chains |

## Validation in code

`pe_loader::parse_pe` reads the optional-header magic and rejects
anything other than 0x10B/0x20B with an `Unsupported` error.
`pe_loader::require_arch` rejects architecture mismatches explicitly:
a 32-bit image is never silently treated as 64-bit or vice versa.
`Architecture::reloc_type`, `thunk_size`, and `ordinal_flag` keep the
per-format differences in one place.

**A 32-bit test proves nothing about 64-bit support.** The fixture
suite covers both: `build_dll_pe_named(true, …)` (PE32+) and
`build_dll_pe_named(false, …)` (PE32) exercise their respective
relocation types and thunk sizes, and the arch-mismatch test asserts
the rejection path.

## Struct layouts

- The PEB struct in `spoof_nt.rs` implements the **64-bit** layout
  (OSMajorVersion 0x118, OSMinorVersion 0x11C, OSBuildNumber 0x120).
  The 32-bit layout (0x0A4/0x0A8/0x0AC) is documented but not
  implemented; a 32-bit PEB is a separate struct if ever needed.
- `RTL_OSVERSIONINFOW` (276 bytes) and `OSVERSIONINFOEXW` (284 bytes)
  are architecture-independent (ULONG/WCHAR/USHORT/UCHAR fields only).
- KUSER_SHARED_DATA offsets (0x260/0x26C/0x270) are the same on x86
  and x64 (the page layout is architecture-independent for these
  fields).
- Version state is single-source: `spoof_nt::KernelVersionState`
  holds the one triple from which the KUSER, PEB, and version-API
  views are derived on every read, and mapped-page updates happen
  in place in the same update call (see
  docs/EXECUTION_BOUNDARY.md). This is same-process only; it is
  not a shared cross-process KUSER page.

## TLS and SEH status

TLS callbacks are detected as imports/requirements but never
executed (see `nt_services::unsupported_apis`). x64 unwind data
(`.pdata`) is not parsed yet: exception dispatch is a stage-4 ladder
item and is BLOCKED. x86 SEH is likewise unimplemented. Both are
documented blockers, not silent gaps.
