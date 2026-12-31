<#
.SYNOPSIS
  Fixture test for Rusty Trinket. Touches no real service/driver/registry.
  Run on Windows: powershell -ExecutionPolicy Bypass -File .\tests\Test-RustyTrinket.ps1
#>
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$tool = Join-Path $root 'RustyTrinket.ps1'

function Assert {
    param([bool]$Condition, [string]$Message)
    if (-not $Condition) { throw "ASSERT FAILED: $Message" }
    Write-Host "PASS: $Message"
}

# 1. Parse every script (syntax proof, GUI included, never shown).
foreach ($file in @('RustyTrinket.ps1', 'RustyTrinket-Gui.ps1', 'Install-RustyTrinket.ps1')) {
    $tokens = $null; $errors = $null
    [void][System.Management.Automation.Language.Parser]::ParseFile(
        (Join-Path $root $file), [ref]$tokens, [ref]$errors)
    Assert ($errors.Count -eq 0) "$file parses with no errors"
}

# 2. Build fixture: fake services, a demand driver, and a boot storage driver.
$fixture = Join-Path ([IO.Path]::GetTempPath()) ("rusty-trinket-fixture-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path (Join-Path $fixture 'drivers') | Out-Null
foreach ($name in @('vioinput', 'vioserial', 'viostor')) {
    "fake driver bytes for $name" | Set-Content -LiteralPath (Join-Path $fixture "drivers\$name.sys") -Encoding ASCII
}
$initial = [pscustomobject]@{
    services = @(
        [pscustomobject]@{ name = 'QEMU-GA';  display = 'QEMU Guest Agent'; startMode = 'Auto';   status = 'Running'; path = 'C:\qemu-ga.exe' },
        [pscustomobject]@{ name = 'vdagent';  display = 'SPICE Agent';      startMode = 'Manual'; status = 'Stopped'; path = 'C:\vdagent.exe' },
        [pscustomobject]@{ name = 'LookingGlass'; display = 'Looking Glass Host'; startMode = 'Auto'; status = 'Running'; path = 'C:\looking-glass-host.exe' }
    )
    drivers = @(
        [pscustomobject]@{ name = 'vioinput';  start = 3; imagePath = 'drivers\vioinput.sys';  group = '' },
        [pscustomobject]@{ name = 'vioserial'; start = 3; imagePath = 'drivers\vioserial.sys'; group = '' },
        [pscustomobject]@{ name = 'viostor';   start = 0; imagePath = 'drivers\viostor.sys';   group = 'SCSI miniport' }
    )
}
$initial | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $fixture 'fixture-state.json') -Encoding UTF8

function Read-Fixture { Get-Content -LiteralPath (Join-Path $fixture 'fixture-state.json') -Raw | ConvertFrom-Json }

# 3. Dry-run changes nothing.
& $tool -Action BareMetal -FixtureDir $fixture | Out-Host
$afterDry = Read-Fixture
Assert ($afterDry.services[0].startMode -eq 'Auto') 'dry-run leaves service start mode unchanged'
Assert ($afterDry.drivers[0].start -eq 3) 'dry-run leaves demand driver unchanged'

# 4. BareMetal -Apply (fixture): services disabled, demand drivers disabled,
#    boot storage driver untouched, zip + manifest with matching hashes.
& $tool -Action BareMetal -Apply -FixtureDir $fixture | Out-Host
$afterBare = Read-Fixture
Assert (@($afterBare.services | Where-Object { $_.startMode -ne 'Disabled' }).Count -eq 0) 'bare metal disables all matched services'
Assert (($afterBare.drivers | Where-Object name -eq 'vioinput').start -eq 4) 'bare metal disables vioinput'
Assert (($afterBare.drivers | Where-Object name -eq 'vioserial').start -eq 4) 'bare metal disables vioserial'
Assert (($afterBare.drivers | Where-Object name -eq 'viostor').start -eq 0) 'boot storage driver viostor NEVER disabled'

$stateDir = Join-Path $fixture 'state'
$zips = @(Get-ChildItem -LiteralPath $stateDir -Filter 'rusty-trinket-backup-*.zip')
Assert ($zips.Count -eq 1) 'exactly one backup zip created'
$manifest = Get-Content -LiteralPath (Join-Path $stateDir 'manifest-latest.json') -Raw | ConvertFrom-Json
Assert ($manifest.files.Count -ge 6) 'manifest lists driver files and registry exports'
$expand = Join-Path $fixture 'expanded'
Expand-Archive -LiteralPath $zips[0].FullName -DestinationPath $expand -Force
foreach ($entry in $manifest.files) {
    $extracted = Join-Path $expand $entry.name
    Assert (Test-Path -LiteralPath $extracted) "zip contains $($entry.name)"
    $hash = (Get-FileHash -LiteralPath $extracted -Algorithm SHA256).Hash
    Assert ($hash -eq $entry.sha256) "manifest hash matches $($entry.name)"
}
Assert (Test-Path -LiteralPath (Join-Path $expand 'manifest.json')) 'zip contains manifest.json'
Assert (Test-Path -LiteralPath ($zips[0].FullName + '.sha256')) 'zip sha256 sidecar written'
Assert (Test-Path -LiteralPath (Join-Path $stateDir 'RustyTrinket.log')) 'log file written'

# 5. VM -Apply restores exactly from manifest.
& $tool -Action VM -Apply -FixtureDir $fixture | Out-Host
$afterVm = Read-Fixture
Assert (($afterVm.services | Where-Object name -eq 'QEMU-GA').startMode -eq 'Auto') 'VM restore: QEMU-GA back to Auto'
Assert (($afterVm.services | Where-Object name -eq 'vdagent').startMode -eq 'Manual') 'VM restore: vdagent back to Manual'
Assert (($afterVm.services | Where-Object name -eq 'QEMU-GA').status -eq 'Running') 'VM restore: QEMU-GA status restored'
Assert (($afterVm.drivers | Where-Object name -eq 'vioinput').start -eq 3) 'VM restore: vioinput Start back to 3'
Assert (($afterVm.drivers | Where-Object name -eq 'viostor').start -eq 0) 'VM restore: viostor still 0'

Write-Host 'ALL RUSTY TRINKET FIXTURE TESTS PASSED'
