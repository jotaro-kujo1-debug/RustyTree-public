# nk-uev — UE-V / NK registry gate glue (Lane 1)

**Membrane/container only. Not PC-proven. Not wired into NK or any
seat.** Standalone std-only Rust crate, no external dependencies.
Full evidence: [GATE.md](GATE.md).

Relevance, plain words: this carries NT profile/registry semantics
between the Linux host and the NK guest so .NET apps run with their
settings intact.

## Gate conclusion (evidence-based, short form)

Real UE-V is **settings sync, not a virtual store**: XML
settings-location templates name HKCU keys/profile files, `.pkgx`
settings packages carry values, and the agent service applies them
into the **real** registry at app start/logon and captures them back
at app close/logoff. No evidence it registers a registry filter
callback (`CmRegisterCallbackEx`) or needs merged-read redirection.
Correction to the starting hypothesis: UE-V does ship a kernel driver
(`uevagentdriver.sys`), described in reverse-engineering writeups as a
**file-system** filter — its exact role is unproven, and it is not a
Cm-callback question. So R-01 is downgraded; R-03 merged reads are
only needed if we choose the SDD's per-user virtual-store shape.

Sources:
- https://learn.microsoft.com/id-id/microsoft-desktop-optimization-pack/ue-v/uev-getting-started
- https://learn.microsoft.com/en-us/microsoft-desktop-optimization-pack/uev-v2/deploy-ue-v-2x-for-custom-applications-new-uevv2
- https://www.miru.ch/microsoft-uev-1-0-uncovered-part-one/
- https://learn.microsoft.com/en-us/windows/iot/iot-enterprise/optimize/removable-packages/microsoft-windows-appmanagement-uev
- https://learn.microsoft.com/sv-se/microsoft-desktop-optimization-pack/ue-v/uev-using-uev-with-application-virtualization-applications
- https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/nf-wdm-cmregistercallbackex

NK side (donor grep, details in GATE.md): no
`CmRegisterCallback`/`CmRegisterCallbackEx` implementation (0 hits in
`*.rs`; ledger-only at `ledger/ntoskrnl.x86_64.txt:110-111`); only
`CmRegisterMachineHiveLoadedNotification`
(`kernel/registry/exports.rs:26`); `NtLoadKey*` implemented with
`SE_RESTORE_PRIVILEGE` (`kernel/registry/syscalls.rs:437-501`,
`kernel/registry/hive.rs:1056,1072`) as a hive mount, not a merged
view; `\NK\OVERLAY` is a boot-time text overlay destructively layered
into the SYSTEM hive (`boot/main.rs:43`,
`kernel/registry/mod.rs:746`), not a live virtual store.

## What this crate is

- `Hive` — in-memory key/value tree, case-insensitive NT-style paths.
- `MergedHive` — base + virtual (per-user) overlay: virtual writes
  never touch base (T-03), merged read virtual-wins/base-fallback
  (T-04), enumeration union without duplicates (T-05), base deletions
  tombstoned so they don't resurrect.
- `CmRegisterCallbackEx`-shaped callbacks: altitude-ordered
  register/unregister with cookies, pre/post notify on set/delete,
  duplicate altitude refused fail-closed, pre-callback veto blocks.

Unproven stays labeled unproven: ordering direction and veto
semantics are membrane choices; no REGF/.pkgx/template parsing; no
apply/capture agent; nothing runs in a guest yet.

## Tests

`cargo test` in this directory (container run, cargo 1.100.1):

```
running 7 tests
test tests::callback_veto_blocks_write ... ok
test tests::callback_duplicate_altitude_fail_closed_and_unregister ... ok
test tests::callback_notification_altitude_ordering ... ok
test tests::delete_base_entry_tombstones_without_touching_base ... ok
test tests::t04_merged_read_virtual_wins_base_fallback ... ok
test tests::t03_virtual_write_does_not_touch_base ... ok
test tests::t05_enumeration_union_no_dupes ... ok

test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

## Bare-metal tester note

Mikal is the bare-metal tester. Nothing in this lane is ready for his
PC and nothing here should be run on it: it is a container-tested
library plus research. Real proof, when later lanes wire it, looks
like: NK guest boots, a UE-V-style agent applies a real settings
package into HKCU, and a .NET app comes up with its settings intact —
seen on screen, not inferred from a log line.
