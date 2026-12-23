# appcompat-shims

Microsoft application-compatibility shim database (`.sdb`) parser,
per-executable fix matcher, and `AppCompatFlags\Layers` parser for
RustyTree. Std-only Rust, detached workspace.

## Why

Mikal's stated real goal (2026-11-18): Microsoft's own shims running on
Linux, not just the genuine DLLs. Windows decides which compatibility
fixes an executable gets by matching it against a shim database
(`C:\Windows\AppPatch\sysmain.sdb`, plus custom databases installed by
`sdbinst`) in apphelp.dll, merged with per-executable overrides from
`HKCU/HKLM\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers`.
This crate is the reading half of that: parse the database, match an
executable identity, return the shim/flag/layer fix list with each fix
mapped to a RustyTree action tag (version lie, admin spoof, file/registry
virtualize, DPI, …). Unknown fixes are preserved, never dropped.

Relevance: this moves RustyTree toward running Windows apps natively on
Linux by giving the loader/runtime the same per-executable fix-matching
Windows applies before the app's first instruction runs.

## What exists already (searched 2026-12-22)

- In this repo: no SDB parser anywhere, no `.sdb` sample. Only
  `NtApphelpCacheControl` stubs (`ourdlls/ntdll`, seat route checks) and
  an `api-ms-win-core-appcompat` apiset mapping (`src/pe.rs`). Donors
  (accel-lsw, barrer-lsw, jgarzik-nk, nekont) contain no apphelp/SDB code.
- Upstream open implementations exist — Wine's `dlls/apphelp` and
  ReactOS `dll/appcompat/apphelp` (Sdb* API, shimlib) — but neither is a
  donor in this tree, so nothing was copied; this parser is written from
  the documented format.

## Format implemented

- 12-byte header: major, minor, `sdbf` signature. Majors 1–3 accepted.
- Tag tree: u16 tag, high nibble = type (null/byte/word/dword/qword/
  stringref/list/string/binary), explicit u32 sizes for list/string/
  binary, v2+ word-alignment padding for byte and odd binary data.
- String table (0x7801/0x8801); stringref = byte offset from the
  string-table tag to the item tag. Dangling refs fail closed.
- Matching: EXE name or wildcard, then every MATCHING_FILE attribute
  asserted (size, checksum, PE checksum, CRC checksum, bin file/product
  version exact/from/upto, company/product/original/internal name) must
  hold; unsupplied identity data fails the match. Associated files can
  satisfy MATCHING_FILE entries naming other files.
- Fixes collected from SHIM_REF / FLAG_REF / PATCH_REF / LAYER children
  and SHIM/FLAG/LAYER TAGID references; layers expand through the
  library definition. Deduplicated, order preserved.
- Layers registry values (`~ RUNASADMIN WINXPSP3 HIGHDPIAWARE`) parse
  into the same fix list and merge over SDB results.

Sources: Microsoft Learn "Application Compatibility Database" and TAG
documentation; Geoff Chappell's SDB file format and TAG studies
(geoffchappell.com/studies/windows/win32/apphelp/sdb/); Layers value
format from Microsoft/PCA documentation of the Compatibility tab.

## CLI

```
appcompat-shims dump <file.sdb>
appcompat-shims match <file.sdb> <exe-name> [--size N] [--checksum N]
                [--pe-checksum N] [--layers "~ RUNASADMIN WINXPSP3"]
appcompat-shims fixes [file.sdb]     # no file: built-in known-fix registry
appcompat-shims layers "~ RUNASADMIN WINXPSP3"
```

`match` exits 1 on no match, 2 on usage/IO/parse error.

## Proof status — membrane only

`cargo test` passes against synthetic SDB bytes constructed in-code
(two apps, one matched one not; wildcard; fail-closed attributes;
malformed-input rejection). No Microsoft binaries are committed and no
real `sysmain.sdb` has been parsed: that proof needs the file from
Mikal's PC (`C:\Windows\AppPatch\sysmain.sdb` in the guest), where real
index tags, TAGID references, and newer tag values will either confirm
this parser or show exactly where it breaks. Mikal is the bare-metal
tester; this piece stays wired side-by-side, unproven on his PC, until
he runs it there. Not yet wired into the loader — integration after the
UE-V+NK+Wine Mono coordinator lands on `integration/issue14`.
