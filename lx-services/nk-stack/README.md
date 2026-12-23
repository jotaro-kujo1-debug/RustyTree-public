# nk-stack — NK + UE-V + Wine Mono host tooling (membrane)

Phase 6 of SDD-NK-UEV-WINE-001. Host orchestration that carries NT
profile/registry semantics between the Linux host and the NK guest
so .NET apps run with their settings intact: QEMU (Appendix A) +
virtio-fs share, Wine/Mono prefix provisioned on the host and read
by the guest as `Z:`, single-writer profile lock + snapshot/restore,
REGF hive provisioning, and the Phase 4 registry gate probe.

## Honest state: membrane, container only

Proven in container (`cargo test`, 19 tests): `nk-stack.toml`
parsing with Appendix B.1 defaults and fail-closed errors; QEMU
argv (q35/KVM, OVMF pflash code read-only + vars, win+ESP virtio
drives, `vhost-user-fs-pci` chardev socket `tag=hostshare`, serial
log file, `-display none`, no netdev); virtiofsd argv
(`--socket-path/--shared-dir/--cache=/--sandbox=chroot`) with the
share-dir guard (`/`, `$HOME`, `$HOME` ancestors refused);
virtiofsd-absent fail-closed with exact error; Wine prefix plan
(`wineboot --init`, `WINEPREFIX`, Mono `RuntimePath` guest value
`Z:\wineprefix\share\wine\mono\wine-mono-<ver>`); Wine `.reg` text
never accepted as REGF; profile lock single-writer + release;
snapshot/restore round-trip; `provision-regf` writing **real REGF
v1.5 bytes** read back through the donor REGF reader;
check-registry gate classification; run-state.json round-trip.

NOT proven: NK guest boot under this tool, virtio-fs mount in a
guest, UE-V agent behavior, .NET app launch, PC run. `virtiofsd`
is absent in the container, so `up` writes a labeled `blocked`
run-state.json instead of spawning anything. The real spawn path
(virtiofsd → QEMU → lock holder = QEMU pid) is written but has
never run.

## REGF provisioning (donor glue, not .reg text)

Searched the tree first: a usable hive writer already exists —
`third_party/nk-registry` (vendored jgarzik/nk, MIT), whose
`save::save` serializes a `Hive` to REGF v1.5 and whose
`manifest::parse/apply` reads NK's own overlay manifest format.
registry-deep already depends on it the same way. So
`provision-regf` emits real REGF, verified by `regf` signature +
donor reader parse before writing. It refuses a `.reg` output name
(that extension means text; SDD R-04) and refuses to overwrite.

Manifest input, two shapes:

```text
# key=value lines: last component is the value name, @ = default
Software\RustyTree\SeatProof = hello
Software\Wine\Mono\RuntimePath = Z:\wineprefix\share\wine\mono\wine-mono-5.0.0
Software\RustyTree\Count = dword:42
```

```text
key Software\RustyTree
value SeatProof sz hello
value Count dword 7
```

Types for key=value: bare/`sz:`, `expand_sz:`, `dword:`, `qword:`,
`multi_sz:a;b;c`.

## CLI (Appendix B.2)

```text
nk-stack [--config nk-stack.toml] [--state-dir dir] <command>
  up [--dry-run]     spawn virtiofsd + QEMU, or labeled dry-run/blocked state
  down               SIGTERM recorded QEMU then virtiofsd, release profile lock
  status             run-state + qemu/virtiofsd/wine presence
  logs [--lines N] [--follow]
  snapshot <name>    profile virtual_store_dir -> <state-dir>/snapshots/<name>
  restore <name>     back over the profile dir (lock held during)
  provision-regf <manifest> <out.hiv>
  provision-prefix [--execute]   dry-run plan unless --execute (wineboot --init)
  check-registry [--nk-tree donors/code/jgarzik-nk]
  launch-plan <exe> [--sdb f.sdb] [--layers '~ WINXPSP3 RUNASADMIN']
  launch <exe> [--dry-run] [--print-env] [--plan launch-plan.json]
               [--ntlayer p] [--sysroot p] [--viewer-dir p] [-- args...]
```

## AppCompat launch plan: record + consume (membrane)

`launch-plan` matches one exe against a Microsoft shim database
(SDB, via lx-services/appcompat-shims) merged with a Layers value
and records `<state-dir>/launch-plan.json`. `launch` is the
consuming half at the loader seam: it strictly re-parses that file
(bad JSON, wrong types, unknown keys/kinds/actions, duplicate keys
or trailing garbage all refuse the launch — fail closed), applies
it only when the recorded exe base name matches the exe being
launched (case-insensitive; a different exe or a missing file is
an empty plan with no tags), and exports glue env tags to the
donor ntlayer process: `__COMPAT_LAYER` (the real Windows apphelp
env var, space-joined layers), `RT_SHIM_EXE/LAYERS/FIXES/ACTIONS`,
and per-action tags (`RT_SHIM_VERSION_LIE`, `RT_SHIM_ADMIN_SPOOF=1`,
`RT_SHIM_ELEVATE=1`, `RT_SHIM_RUN_AS_INVOKER=1`,
`RT_SHIM_FILE_VIRTUALIZE=1`, `RT_SHIM_REGISTRY_VIRTUALIZE=1`,
`RT_SHIM_DPI_AWARE=1`, …; full table in src/lib.rs). The donor
invocation shape is unchanged (`ntlayer <sysroot>
C:\windows\system32\<exe>`, same `NT_PRESENT/NT_VIEWER/NT_WIN32K/
NT_W32K_SESSION/NT_SESSION` env as dwm-top/run-dwm.sh, which
consumes the same plan via `launch --print-env`).
`--dry-run` prints env + argv and spawns nothing.

NOT done, not claimed: in-process shim application (hooking APIs
inside the loaded exe). These are loader-seam tags the runtime can
see and act on; nothing yet acts on them inside the guest process,
and no real `sysmain.sdb` or ntlayer run has proven this end to
end (ntlayer/sysroot absent in container; dry-run + unit tests
only, 19 tests).

Config defaults are Appendix B.1 verbatim; see
`nk-stack.toml.example`. Unknown sections/keys, duplicates and bad
values are errors.

## Registry gate (check-registry, real donor tree)

Probes `donors/code/jgarzik-nk` for `NtLoadKeyEx` (implemented in
the syscall table), `CmRegisterCallback` (ledger listing only, no
code), and boot `OVERLAY`. Verdict it prints: kernel-mode UE-V
virtual store BLOCKED (R-01, no registry filter callbacks in NK);
isolated per-user hive mount via NtLoadKeyEx is the open path;
merged-read virtual store unproven.

## Rules kept

Donors as-is, glue only. Nothing binds a network socket (QEMU gets
no netdev from this builder). Share dir must be dedicated. Wine
`.reg` text is never mounted as a hive. Dry-run/blocked states are
labeled as such in run-state.json, never as running.
