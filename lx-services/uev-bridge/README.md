# uev-bridge — UE-V + Wine Mono semantics bridge (membrane)

Lane 3 of the ordered build, SDD-NK-UEV-WINE-001 Phases 3–5 shape:
carry NT per-user profile/registry semantics between the Linux host
and the NK guest so .NET apps run with their settings intact.

## Honest state: membrane, container only

Proven in container (`cargo test --offline`, 22 tests): UE-V
template parse + exclusions, capture→package→apply round-trip
between two profile dirs, last-write-wins refusal, hostile-package
re-validation, registry backends, seat payload shapes against a
fake guest, Mono resolution order over injected probes.

NOT proven: real UE-V agent or template catalog, NK guest hive
mounting (`NtLoadKeyEx` per SDD Phase 4 gate), registry filter
callbacks (SDD Risk R-01 — this bridge deliberately needs none; it
captures/applies at app start/stop like UE-V itself), virtio-fs
carriage, Wine Mono payload, any .NET app run, PC run.
Mikal is the bare-metal tester. Nothing here binds a socket.

## Wine Mono in this container: ABSENT (checked 2026-12-22)

- `wine --version` → `wine-9.0 (Ubuntu 9.0~repack-4build3)`
  (with the wine32-missing warning); `which mono wine-mono` →
  nothing; `mono --version` → command not found.
- `find ~/workspace /usr/share/wine /usr/lib/wine /opt -iname
  '*wine-mono*' -o -iname 'mono-2.0'` → no hits.
  `/usr/share/wine/` holds only applications/fonts/nls/wine.inf.
- `dpkg -l | grep -i mono` → fonts only (DejaVu/Noto/ubuntu-mono
  theme), no Mono runtime package. `~/.wine/drive_c` has no mono
  directory.
- Therefore: no .NET hello test was run. Claiming one would be
  fake proof. The resolver is tested against injected directory
  listings instead; first real payload test waits for a prefix
  with Wine Mono provisioned (SDD Phase 3) on Mikal's PC.

## Template shape (researched, not guessed)

`tvly` was not on PATH in this container (`command not found`),
so the shape was verified against Microsoft Learn directly:
"Application template schema reference for UE-V 2.1 SP1",
https://learn.microsoft.com/en-us/microsoft-desktop-optimization-pack/uev-v2/application-template-schema-reference-for-ue-v-2x-both-uevv2
(root `SettingsLocationTemplate`, namespace
`.../UserExperienceVirtualization/2012/SettingsLocationTemplate`;
`Registry` = Path+Recursive attr, Name*, Exclude; `File` = Root
[KnownFolder GUID | EnvironmentVariable | RegistryEntry] + Path +
FileMask* + Exclude; shipped registry paths are HKCU-relative,
e.g. Adobe's `Software\Adobe\Adobe Acrobat\DC\...` template via
https://www.adobe.com/devnet-docs/acrobatetk/tools/DesktopDeployment/uev.html).

Parser subset: hand-rolled XML (elements/attrs/text/comments/
self-closing), no external DTD. Explicit `HKCU\` /
`HKEY_CURRENT_USER\` prefixes also accepted and normalized.

## Fail-closed exclusions (tested, with recorded reasons)

Rejected into `Template::rejected` / apply report, never captured
or applied: HKLM/HKEY_LOCAL_MACHINE and other machine hives, bare
HKCU root, Program Files / ProgramData, AppData\Local,
AppData\LocalLow, SystemRoot/Windir/Windows/System32 paths,
LocalAppData KnownFolder GUID, unknown KnownFolder GUIDs,
RegistryEntry file roots, `..` traversal. Apply re-validates the
package itself, so a hand-edited package cannot write HKLM or
escape `AppData\Roaming`.

## Settings package

Directory: `manifest.txt` (format/template id/name/version/
capture timestamp), `registry.tsv`
(`path<TAB>name<TAB>type<TAB>hex`), `files/` tree
(Roaming-relative). Profile root shape:
`<profile>/AppData/Roaming/...` + registry behind
`RegistryBackend`. Last-write-wins: apply refuses a package older
than the last applied timestamp for that template
(`<profile>/.uev-bridge/<id>.applied`) unless `force`; equal
timestamps re-apply.

## Registry backends + seat adapter

`RegistryBackend` trait: `get` / `set` / `list_under`.
Implementations: `MemoryBackend`, `FileBackend` (atomic rewrite),
`SeatBackend` over a transport closure speaking vmci-seat
services 1/2 exactly as in `lx-services/vmci-seat/src/lib.rs`
(service 1 payload = raw path with value name as last component;
service 2 = `type u32 LE, path_len u32 LE, path, value`).
No crate dependency on rt-vmci-seat (lx-services crates are
detached; seat owner wires `SeatClient::call` as the closure).
Honest limits: service 1 returns no type tag (queried values are
REG_BINARY), and no seat enumeration service exists, so
`list_under` over the seat fails closed — named-value
capture/apply works, all-values/recursive capture needs a guest
enumeration service that does not exist yet.

## Mono RuntimePath resolution order (tested, pure)

1. Registry `HKCU\Software\Wine\Mono` / `RuntimePath` (Unix path,
   or `C:\`/`Z:\` mapped into the prefix; stale/missing falls
   through).
2. `<prefix>/share/wine/mono/wine-mono-<ver>` scan, highest
   version wins.
3. `<prefix>/drive_c/windows/mono/mono-2.0`.
4. `MONO_PATH` first existing entry, then `WINEDATADIR`
   (`mono/wine-mono-*`, `wine/mono/wine-mono-*` scans).

`resolve_mono` is pure over injected `exists`/`list_dir`/`env`
probes; `resolve_mono_fs` wires the real filesystem.
