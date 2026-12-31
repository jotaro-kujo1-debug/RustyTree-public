# Rusty Trinket

One Windows install, two profiles. Same disk, same account, same files —
no overlay, no reinstall loop, no uninstall/reinstall of drivers.

- **Bare Metal Next** — stop + disable QEMU guest agent, SPICE agent, and
  Looking Glass host services; disable demand-start VirtIO drivers
  (vioinput, vioserial, viofs, viogpudo, NetKVM, balloon, ...). Boot/system
  storage drivers (viostor, vioscsi, storport, ...) are **never** disabled —
  disabling those can make the VM unbootable. Before toggling, driver files
  and registry exports are zipped with a SHA256-hashed manifest for rollback.
- **VM Next** — restore service start modes and driver Start values exactly
  from that manifest.
- **Cancel** — do nothing.

This is a visible profile toggle only. Services and drivers stay installed;
nothing is hidden, no passwords are handled, and it makes no anti-cheat
claims. Idle installed driver packages are a different thing from loaded
drivers/services — this tool controls the loaded/running side per boot.

## Use

Dry-run is the default everywhere. Nothing changes without `-Apply`
(admin required on a real machine). Shutdown only with `-Apply -Shutdown`.

```powershell
# See what would be captured / toggled (changes nothing)
powershell -ExecutionPolicy Bypass -File .\RustyTrinket.ps1 -Action Status
powershell -ExecutionPolicy Bypass -File .\RustyTrinket.ps1 -Action BareMetal

# Apply bare-metal profile (admin PowerShell), then shut down clean
powershell -ExecutionPolicy Bypass -File .\RustyTrinket.ps1 -Action BareMetal -Apply -Shutdown

# Back in the VM, restore exact VM profile from manifest (admin)
powershell -ExecutionPolicy Bypass -File .\RustyTrinket.ps1 -Action VM -Apply
```

Popup + Start Menu shortcut ("Rusty Trinket Shutdown"):

```powershell
powershell -ExecutionPolicy Bypass -File .\Install-RustyTrinket.ps1          # dry-run
powershell -ExecutionPolicy Bypass -File .\Install-RustyTrinket.ps1 -Apply   # create shortcut
powershell -ExecutionPolicy Bypass -File .\RustyTrinket-Gui.ps1 -DryRun      # preview popup
```

State (manifest, backup zip + `.sha256`, log) lands on the Desktop:
`Desktop\RustyTrinket-State\` and `Desktop\RustyTrinket.log`.

## Proof limits

Membrane only, `established=false`. GitHub Actions (Windows runner) proves:
script parsing, dry-run no-op, fixture bare-metal toggle with boot-driver
protection, zip/manifest hash round-trip, and fixture VM restore.
Real PC proof (actual services/drivers on Mikal's install, bare-metal boot,
VM boot back) is still pending and needs his exact go on his machine.
