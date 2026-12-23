# version-lie arm — rt_versionlie.dll

One actionable thing, done: the plan action WinPriv could not
apply (`version-lie(WINXPSP3)`, previously reported unmapped) now
has an in-process applier of our own. Arm off NK; NK untouched.
Pattern only from the old seam literature (intercept at the import
seam, genuine DLLs untouched underneath) — no donor code.

- `rt_versionlie.c` — DLL. On load, reads `RT_SHIM_VERSION_LIE`
  (the tag nk-stack already emits), patches IAT entries for
  `GetVersion`, `GetVersionExA/W`, `RtlGetVersion`,
  `GetProcAddress` across the process's modules. Unknown/absent
  name = inert, fail closed.
- `test_versionlie.c` — proof harness, prints before/after.
- `build.sh` — MinGW build to `out/` (binaries gitignored).

Proof (container, Wine, 2026-12-22): before `6.2.9200 / Rtl
10.0.19043`, after `RT_SHIM_VERSION_LIE=WINXPSP3` load:
`GetVersionExW=5.1.2600 sp3 RtlGetVersion=5.1.2600 sp3 PASS`,
exit 0. WIN7SP1 likewise `6.1.7601 sp1 PASS`. Unknown name:
unchanged, inert. Membrane/container only — guest/PC injection
(load DLL into target beside WinPrivCmd) is Mikal's run.

Limits: modules loaded after install need another
`RtVersionLieInstall()` call; `VerifyVersionInfo` not
intercepted in v1. Stated, not faked.

Wiring: `nk-stack winpriv-argv` now maps `version-lie(X)` to
this arm (`version_lie` field + CLI line) instead of `unmapped`.
