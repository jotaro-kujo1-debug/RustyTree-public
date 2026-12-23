# winpriv-guest — rt_launch.exe (WinPriv+version guest launcher)

Relevance: UE-V+NK arms+Wine Mono+fences, one
root/session/shell/profile. WinPriv applies registry/file/admin
lies in target+descendants but has no version switch;
`rt_versionlie.dll` (`../version-lie`) has the version lie but
nothing loaded it into the target. `rt_launch.exe` is that
missing in-guest applier verb. Arm off NK; NK upstream
untouched; glue of proven pieces; own code only.

```
rt_launch [--winpriv <WinPrivCmd.exe>] [--winpriv-switch <arg>]...
          [--version-lie <NAME>] [--dll <rt_versionlie.dll>]
          [--winpriv-versionlie=fail|watch]
          -- <target.exe> [args...]
```
Env fallbacks: `RT_WINPRIV_CMD`, `RT_SHIM_VERSION_LIE`,
`RT_VERSIONLIE_DLL` (default DLL: beside `rt_launch.exe`).
`nk-stack winpriv-argv` already emits the switches + lie name;
this consumes them in-guest.

Modes, exact:
- **No WinPriv + lie:** target `CREATE_SUSPENDED`, DLL injected
  (remote `LoadLibraryA`), verified in target module list, then
  resumed. Entry point has not run before the lie installs.
- **WinPriv, no lie:** `WinPrivCmd [switches] target args`,
  exit code propagated.
- **WinPriv + lie, default:** fail closed, exit 93, nothing
  launched. WinPriv owns target creation and gives no verified
  PID contract, so the DLL cannot be placed reliably; running
  unlied and claiming both applied would be fake.
- **WinPriv + lie, `--winpriv-versionlie=watch`:** unproven
  opt-in. Polls WinPrivCmd's descendant tree for the target exe
  name, injects into that descendant. Racy: target runs before
  injection; version reads / entry-point resolutions in earliest
  startup beat the lie (observed, see proof). Watch failure
  terminates WinPrivCmd+descendant, exit 92.
- **Lie requested, DLL missing:** checked before any launch,
  target not run, exit 91. Injection failure: target terminated
  before resume, exit 92. Never run unlied.
- **Unknown lie name:** passed through; DLL inert by its own
  contract.
- Same-bitness only (Wow64 mismatch fails closed).
- Exit codes: target/WinPrivCmd code propagated verbatim;
  launcher failures 90 usage / 91 missing / 92 injection /
  93 fail-closed / 94 create (stderr says which side).

Proof (container, Wine 9.0, MinGW, 2026-12-22; membrane only,
not PC proof). Target loads nothing itself:
1. No lie: `GetVersionExW=6.2.9200 sp0 RtlGetVersion=10.0.19045
   sp0`, exit 0.
2. `--version-lie WINXPSP3`: injected pid, `5.1.2600 sp3` both
   APIs, exit 0.
3. Missing DLL + lie: target not run (no target output),
   exit 91.
4. `--exit 7` with lie: launcher exit 7.
5. Unknown lie `BOGUS99`: inert, real version, exit 0.
6. WinPriv+lie default: exit 93, nothing launched (refusal
   path only; WinPriv itself not run — not in container).
7. Missing WinPrivCmd: exit 91, target not run.
8. Watch vs generic spawn-parent stand-in (**not WinPriv**):
   injected into descendant, `5.1.2600 sp3` both APIs, exit 5
   propagated. Earlier variant where the target resolved
   `RtlGetVersion` before injection: `GetVersionExW` lied,
   `RtlGetVersion=10.0.19045` real — the watch race, observed.
9. `RT_SHIM_VERSION_LIE=WIN7SP1` env: `6.1.7601 sp1` both.

Unproven / guest-PC step: real WinPrivCmd run (switches +
descendants), watch mode against real WinPriv, 32-bit targets,
DLL beside-target deployment in guest. Driver not ready to
test; RustyTree not fully built. This is membrane/container
proof of the launcher verb only.
