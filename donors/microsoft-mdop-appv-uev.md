# Microsoft MDOP — App-V / UE-V (MED-V dropped)

- Status: pattern_only, woven 2026-12-21 into `mdop-weave/`
  (own Rust implementation, no Microsoft binaries, no code copied)
- License: Microsoft proprietary (MDOP); concepts from public
  Microsoft Learn docs only, credited here. RustyTree code MIT/Apache-2.0.

## Primary sources (Microsoft Learn, verified 2026-12-21)

- App-V package files / manifest / Registry.dat / StreamMap:
  https://learn.microsoft.com/en-us/microsoft-desktop-optimization-pack/app-v/appv-application-publishing-and-client-interaction
- App-V dynamic configuration precedence (user > deployment > manifest):
  https://learn.microsoft.com/pt-br/microsoft-desktop-optimization-pack/appv-v5/about-app-v-50-dynamic-configuration
- UE-V settings location templates (HKCU + AppData\Roaming, apply on
  start/logon, save on close):
  https://learn.microsoft.com/en-us/microsoft-desktop-optimization-pack/uev-v2/deploy-ue-v-2x-for-custom-applications-new-uevv2
  https://learn.microsoft.com/en-us/microsoft-desktop-optimization-pack/uev-v2/working-with-custom-ue-v-2x-templates-and-the-ue-v-2x-generator-new-uevv2

## Woven (overlap with one-root only)

- App-V: package manifest (name/id/version/entry, shortcuts, file
  type associations), isolated filesystem view over the one root
  (package wins, opaque dirs hide root, else root shows through),
  isolated registry view, dynamic-config precedence, stream-map
  primary-block launch bytes. Fits bottle.yml/root seeding shape:
  a package is a named manifest over the one root, not a new root.
- UE-V: settings-location templates restricted to HKCU +
  AppData\Roaming, capture on close / apply on start-or-logon,
  profile name carried and enforced (Mikal Walton preserved,
  fresh-user apply refused).

## Rejected / dropped

- MED-V seamless pod shape: DROPPED per Mikal correction
  2026-12-21 — "we don't need RAIL". No RAIL/FreeRDP seamless
  added anywhere. Pod stays kernel room via existing shape only.
- App-V Sequencer capture, streaming server, .appv/OPC container
  compatibility, App-V client: not woven (would replace the
  LiberNT/NekoNT root, restart pivot).
- UE-V agent, WMI/PowerShell template registration, GPO/catalog
  deployment, settings storage share: not woven (enterprise
  deployment machinery, no overlap need).
- Microsoft App-V/UE-V binaries: none used, none committed.

## Proof (membrane/container, not PC)

- `cargo test` in `mdop-weave/`: 2 passed
  (manifest view+precedence, UE-V round-trip+profile refusal)
- `cargo run`: `APPV: PASS (membrane) package=WordPad files=2
  launch_bytes=409600 shortcuts=1 fta=1`
  `UEV: PASS (membrane) captured=2 applied=2 profile=Mikal Walton`
- Folder/devmgmt/acceptance legs untouched by this weave
  (no shell/root script changes; paint lane files preserved).
