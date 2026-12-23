# Registry gate — Q-01 / R-01 / R-03 (SDD-NK-UEV-WINE-001, Lane 1)

Label: **membrane/container only. Not PC-proven. Nothing here has run in
NK, in a guest, or on Mikal's PC.** Research + grep + a std-only glue
crate with unit tests. No donor code rewritten.

Relevance, plain words: this carries NT profile/registry semantics
between the Linux host and the NK guest so .NET apps run with their
settings intact.

## Tooling note (exact blocker)

`tvly` was ordered as an ordinary tool, but in this VM it is not
installed: `tvly: command not found`, no `/usr/bin/tvly`, no
`~/.local/bin/tvly` (only `~/.tavily/config.json` exists). Both ordered
queries were attempted verbatim and failed with exit 127. Research below
was done with `browser.search` instead (4 queries). Re-run the two
`tvly` queries wherever tvly actually exists if a second source pass is
wanted; the conclusions below rest on Microsoft Learn primary docs plus
one reverse-engineering writeup, cited per claim.

## Q-01: How does real UE-V actually work?

**Hypothesis: CONFIRMED with one correction.** UE-V is settings sync via
XML templates + `.pkgx` packages captured/applied by an agent service
into the real registry. It is not an App-V-style virtual store, and no
evidence was found of a kernel registry filter callback
(`CmRegisterCallback`/`CmRegisterCallbackEx`) or merged-read registry
redirection. **Correction to the hypothesis:** UE-V is not purely
user-mode — it ships a kernel driver, `uevagentdriver.sys`, described
in the one under-the-hood writeup as a *file-system* filter driver. A
filesystem filter is not a registry callback; the gate question (does
UE-V need NK to implement registry-filter callbacks / virtual store?)
still answers **no** on current evidence. What the FS filter does
exactly (file capture trigger vs. process-start interception) is
**unproven** — no primary Microsoft doc found describing its role.

Evidence:

1. Settings packages + agent service (Microsoft Learn, primary):
   "The UE-V service is the client-side component that captures
   user-personalized application and Windows settings and saves them in
   settings packages. Settings packages are built, locally stored, and
   copied to the settings storage location."
   https://learn.microsoft.com/id-id/microsoft-desktop-optimization-pack/ue-v/uev-getting-started
2. XML settings-location templates name locations, not values; only
   HKCU changes sync (Microsoft Learn, primary): templates "monitor and
   synchronize desktop application settings"; "only changes to the
   HKEY_CURRENT_USER hive are synchronized"; HKLM excluded by default.
   https://learn.microsoft.com/en-us/microsoft-desktop-optimization-pack/uev-v2/deploy-ue-v-2x-for-custom-applications-new-uevv2
3. Apply-on-start / capture-on-close into the real registry (UE-V 1.0
   reverse engineering, miru.ch — secondary, author-disclaimed):
   `AgentService.exe` core service; `mavinject64.exe` "reads settings
   from the package file at startup and injects them into the real
   registry. When the application is shut down it injects again and
   reads from the real registry to save the settings in the package
   file"; `Microsoft.Uev.AgentDriver.sys` listed as "File System
   Filter Driver"; `ApplicationXXX.xml` template = HKCU keys + profile
   folders; `ApplicationXXX.pkgx` = binary settings package.
   https://www.miru.ch/microsoft-uev-1-0-uncovered-part-one/
4. The kernel driver really ships in-box (Microsoft Learn package file
   list, primary): `agentservice.exe` in `%windir%\system32`,
   `uevagentdriver.sys` in `%windir%\system32\drivers`.
   https://learn.microsoft.com/en-us/windows/iot/iot-enterprise/optimize/removable-packages/microsoft-windows-appmanagement-uev
5. UE-V vs App-V are different mechanisms; UE-V even syncs settings
   *for* App-V apps by translating paths, it does not provide the
   bubble (Microsoft Learn, primary): "When the application starts,
   UE-V monitors the App-V process, applies any settings that are
   stored in the user's settings storage path, and then enables the
   application to start normally."
   https://learn.microsoft.com/sv-se/microsoft-desktop-optimization-pack/ue-v/uev-using-uev-with-application-virtualization-applications
   App-V by contrast "sandboxes the execution environment so that an
   application does not make changes directly to the underlying
   operating system's file system and/or Windows Registry".
   https://en.wikipedia.org/wiki/Microsoft_App-V
6. What a registry filter callback would look like, for contrast
   (Microsoft Learn, primary): `CmRegisterCallbackEx` registers a
   RegistryCallback "called every time a thread performs an operation
   on the registry", altitude-ordered, duplicate altitude returns
   `STATUS_FLT_INSTANCE_ALTITUDE_COLLISION`, unregister via
   `CmUnRegisterCallback`. No UE-V source found referencing this API.
   https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/nf-wdm-cmregistercallbackex

### Gate conclusion (R-01)

R-01 ("UE-V needs kernel registry callbacks NK doesn't have") is
**downgraded**: on current evidence UE-V needs (a) an agent service
that can read/write real HKCU and profile files, (b) XML template +
`.pkgx` package handling, (c) app start/stop + logon/logoff triggers,
and possibly (d) whatever `uevagentdriver.sys` does as an FS filter —
that last piece is the remaining unknown, and it is a filesystem/Ps
trigger question, not a Cm-callback question. If the genuine
`uevagentdriver.sys` binary is ever loaded in NK and traps on an
unimplemented import, that trap log — not this document — decides.

### R-03 (merged reads)

Real UE-V does not need merged reads: it writes into real HKCU before
the app starts. Merged-read overlay is still the right shape for the
SDD's per-user-hive virtual store if we choose to build one (isolation
instead of apply/capture), and it is what this crate implements as
membrane glue. Do not confuse the two: shipping the overlay does not
make UE-V packages apply themselves.

## NK donor grep evidence (donors/code/jgarzik-nk, read-only)

- `CmRegisterCallback` / `CmRegisterCallbackEx`: **0 hits** in all
  `*.rs`. The names exist only as known ntoskrnl exports in
  `ledger/ntoskrnl.x86_64.txt:110-111` ("107 CmRegisterCallback code",
  "108 CmRegisterCallbackEx code"). No `REG_NOTIFY_CLASS` / `RegNt*`
  registry-callback surface in kernel code.
- Only `Cm*` registry DDI exports implemented:
  `CmRegisterMachineHiveLoadedNotification`
  (`kernel/registry/exports.rs:26`, invokes callback immediately via
  SEH) and `CmUnregisterMachineHiveLoadedNotification`
  (`kernel/registry/exports.rs:82`). Plus `Rtl*Registry*` helpers
  (`RtlCheckRegistryKey` :95, `RtlCreateRegistryKey` :116,
  `RtlWriteRegistryValue` :138, `RtlDeleteRegistryValue` :179,
  `RtlQueryRegistryValues` :204, `RtlQueryRegistryValuesEx` :237).
- Key-change watches exist, but they are `ZwNotifyChangeKey`-shaped,
  not Cm callbacks: `kernel/registry/notify.rs:1,209`,
  `lib/registry/notify.rs:12-20` (`REG_NOTIFY_CHANGE_*`).
- `NtLoadKey` family is implemented: `load_key`/`load_key2`/
  `load_key_ex`/`load_key3` in `kernel/registry/syscalls.rs:437,446,
  468,501`, each requiring `SE_RESTORE_PRIVILEGE` (:452,480);
  cores `load_key2_captured` (`kernel/registry/hive.rs:1056`) and
  `load_key_ex_captured` (:1072, optional root-handle publish) over
  `load_hive_internal` (:527). Semantics: mount a REGF hive file at a
  `\Registry\...` path (exact mounted roots only may unload; nested
  mounts block unload — hive.rs unload core). This is the per-user
  hive mount UE-V-style deployment would use
  (`\Registry\User\<SID>`); it is a mount, not a merged view — a key
  under the mount shows the mounted hive's content, there is no
  base+virtual union read.
- `\NK\OVERLAY` is a boot-time **text** overlay, not a live virtual
  store: path constant `boot/main.rs:43`, loaded as a boot module
  (`boot/main.rs:437`), parsed and destructively applied onto the
  SYSTEM hive during registry construction (`build`,
  `kernel/registry/mod.rs:598`; `apply_overlay`, :746 — anchors
  `Machine\Software`/`User\`/`Machine\Hardware` at `\Registry`, rest
  under `\Registry\Machine\System`). Overlay values replace hive
  values in place (selftest `kernel/selftest/cm.rs:2448-2460`); after
  boot there is one merged-in-place tree, no separate virtual layer,
  no tombstones, no per-user separation. Design doc:
  `doc/design/registry.md:7,32`.
- REGF v1.5 + `HvLE` `.LOG1`/`.LOG2` crash-safe flush:
  `doc/design/registry.md:7,9,32`; `kernel/registry/hive.rs`.

## What was built (this crate)

`lx-services/nk-uev` — standalone, std-only, no external deps
(detached `[workspace]`, edition 2021, same shape as
`lx-services/registry-deep` minus its donor dep):

- `Hive`: in-memory key/value tree, NT-style case-insensitive paths.
- `MergedHive`: base + virtual overlay. Virtual writes never touch
  base; merged read virtual-wins/base-fallback; enumeration union
  without dupes; base deletions tombstoned so they don't resurrect.
- Callback registry, `CmRegisterCallbackEx`-shaped:
  `cm_register_callback_ex(altitude, callback) -> cookie`,
  `cm_unregister_callback(cookie)`, pre/post notify on set/delete
  value and delete key, pre ascending altitude / post descending,
  duplicate altitude refused (`AltitudeCollision`), pre-callback veto
  blocks the write (`Blocked`).

Tests (`cargo test`, real run in container): 7 passed, 0 failed —
T-03, T-04, T-05, callback notification + altitude ordering,
duplicate-altitude fail-closed + unregister, veto, tombstone delete.
See README.md for the output excerpt.

## Unproven / blockers, named exactly

1. `tvly` not installed in this VM (exit 127, both queries) — research
   done via browser.search; Microsoft Learn primary + miru.ch RE.
2. `uevagentdriver.sys` exact role unproven (FS filter per RE writeup;
   no primary doc). Only a genuine-binary run in NK settles whether it
   imports anything NK lacks.
3. Callback ordering direction (pre ascending / post descending) and
   veto semantics are membrane choices, not Windows-proven.
4. Nothing wired into NK or any seat; no REGF/.pkgx/template parsing;
   no HKCU apply/capture agent. That is later lanes' work.
5. Bare-metal tester: Mikal. Nothing here is ready for his PC — it is
   a container-tested library. PC proof would be: NK guest boots,
   agent applies a real `.pkgx` into HKCU, .NET app sees its settings.
