<#
.SYNOPSIS
  Rusty Trinket - visible VM/bare-metal driver profile toggle for one Windows install.

.DESCRIPTION
  Same disk, same Windows account, same files. Two profiles:
    BareMetal : stop+disable QEMU guest agent / SPICE agent / Looking Glass host
                services, disable demand-start VirtIO drivers (never boot/system
                storage drivers), zip driver files + registry exports + a hashed
                manifest for rollback.
    VM        : restore service start modes and driver Start values exactly
                from the manifest captured before the bare-metal toggle.
    Status    : print what would be captured, change nothing.
    Backup    : capture manifest + zip only, change no service/driver state.

  Dry-run is the default. Nothing changes unless -Apply is passed.
  Shutdown happens only with -Apply -Shutdown together.
  No passwords are read, stored, or typed anywhere in this tool.
  This is a visible profile toggle only. It makes no anti-cheat claims and
  hides nothing: services and drivers stay installed, just toggled.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File .\RustyTrinket.ps1 -Action Status
  powershell -ExecutionPolicy Bypass -File .\RustyTrinket.ps1 -Action BareMetal          # dry-run plan
  powershell -ExecutionPolicy Bypass -File .\RustyTrinket.ps1 -Action BareMetal -Apply   # admin
  powershell -ExecutionPolicy Bypass -File .\RustyTrinket.ps1 -Action VM -Apply          # admin, restore
#>
[CmdletBinding()]
param(
    [ValidateSet('BareMetal','VM','Status','Backup')]
    [string]$Action = 'Status',
    [switch]$Apply,
    [switch]$Shutdown,
    [string]$StateDir = '',
    [string]$LogFile = '',
    # Test fixture: a folder holding fixture-state.json + fake driver files.
    # With -FixtureDir no real service, driver, or registry is touched.
    [string]$FixtureDir = ''
)

$ErrorActionPreference = 'Stop'
$script:Fixture = -not [string]::IsNullOrWhiteSpace($FixtureDir)

# Services toggled for bare metal. Matched by name or display-name pattern.
$script:ServicePatterns = @(
    'QEMU-GA', 'qemu-ga', 'QEMU Guest Agent',
    'vdagent', 'spice-agent', 'SPICE Agent', 'vdservice',
    'LookingGlass', 'looking-glass', 'Looking Glass'
)
# Demand-start VirtIO drivers that may be disabled for bare metal.
$script:DemandDrivers = @(
    'vioinput', 'vioserial', 'viofs', 'viogpudo', 'viohid',
    'NetKVM', 'balloon', 'qemupciserial', 'viorng', 'pvpanic'
)
# NEVER disabled: boot/system storage and core bus drivers. Disabling these
# can make Windows unbootable in the VM. They are captured in the manifest
# for information only.
$script:NeverDisable = @(
    'viostor', 'vioscsi', 'storport', 'stornvme', 'disk', 'partmgr',
    'pci', 'acpi', 'volmgr', 'mountmgr', 'fvevol', 'rdyboost'
)

function Write-Log {
    param([string]$Message)
    $line = '{0} {1}' -f (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'), $Message
    Write-Host $line
    if ($script:LogPath) {
        Add-Content -LiteralPath $script:LogPath -Value $line -Encoding UTF8
    }
}

function Test-IsAdmin {
    $id = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($id)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Get-DesktopPath {
    $desktop = [Environment]::GetFolderPath('Desktop')
    if ([string]::IsNullOrWhiteSpace($desktop)) {
        $desktop = Join-Path $env:USERPROFILE 'Desktop'
    }
    return $desktop
}

# ---------- state capture ----------

function Get-FixtureState {
    $path = Join-Path $FixtureDir 'fixture-state.json'
    if (-not (Test-Path -LiteralPath $path)) { throw "Fixture state not found: $path" }
    return (Get-Content -LiteralPath $path -Raw | ConvertFrom-Json)
}

function Save-FixtureState {
    param($State)
    $path = Join-Path $FixtureDir 'fixture-state.json'
    $State | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $path -Encoding UTF8
}

function Get-CurrentState {
    if ($script:Fixture) {
        $fx = Get-FixtureState
        return [pscustomobject]@{
            Services = @($fx.services)
            Drivers  = @($fx.drivers)
        }
    }
    $services = @()
    foreach ($svc in (Get-CimInstance Win32_Service)) {
        foreach ($pat in $script:ServicePatterns) {
            if ($svc.Name -like "*$pat*" -or $svc.DisplayName -like "*$pat*") {
                $services += [pscustomobject]@{
                    name      = $svc.Name
                    display   = $svc.DisplayName
                    startMode = $svc.StartMode   # Auto / Manual / Disabled
                    status    = $svc.State       # Running / Stopped
                    path      = $svc.PathName
                }
                break
            }
        }
    }
    $drivers = @()
    $svcRoot = 'HKLM:\SYSTEM\CurrentControlSet\Services'
    foreach ($name in ($script:DemandDrivers + $script:NeverDisable)) {
        $key = Join-Path $svcRoot $name
        if (Test-Path -LiteralPath $key) {
            $props = Get-ItemProperty -LiteralPath $key
            $drivers += [pscustomobject]@{
                name      = $name
                start     = [int]$props.Start   # 0 boot, 1 system, 2 auto, 3 demand, 4 disabled
                imagePath = [string]$props.ImagePath
                group     = [string]$props.Group
            }
        }
    }
    return [pscustomobject]@{ Services = $services; Drivers = $drivers }
}

function Test-DriverSafeToDisable {
    param($Driver)
    if ($script:NeverDisable -contains $Driver.name) { return $false }
    if ($Driver.start -le 1) { return $false }        # boot/system: never touch
    if ($Driver.start -eq 4) { return $false }        # already disabled
    return ($script:DemandDrivers -contains $Driver.name)
}

# ---------- backup zip + manifest ----------

function New-Backup {
    param($State, [string]$Stamp)
    $stage = Join-Path $script:StateRoot "stage-$Stamp"
    New-Item -ItemType Directory -Force -Path $stage | Out-Null
    $files = @()

    foreach ($drv in $State.Drivers) {
        $src = $null
        if ($script:Fixture) {
            $candidate = Join-Path $FixtureDir ("drivers\{0}.sys" -f $drv.name)
            if (Test-Path -LiteralPath $candidate) { $src = $candidate }
        } else {
            $candidate = Join-Path $env:SystemRoot ("System32\drivers\{0}.sys" -f $drv.name)
            if (Test-Path -LiteralPath $candidate) { $src = $candidate }
        }
        if ($src) {
            $destName = "{0}.sys" -f $drv.name
            Copy-Item -LiteralPath $src -Destination (Join-Path $stage $destName) -Force
            $files += [pscustomobject]@{
                name   = $destName
                source = $src
                sha256 = (Get-FileHash -LiteralPath $src -Algorithm SHA256).Hash
                bytes  = (Get-Item -LiteralPath $src).Length
            }
        }
        # Registry export for rollback (real machine) or fixture text stand-in.
        $regName = "service-{0}.reg" -f $drv.name
        $regPath = Join-Path $stage $regName
        if ($script:Fixture) {
            "Windows Registry Editor Version 5.00`r`n`r`n[HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Services\$($drv.name)]`r`n`"Start`"=dword:$('{0:x8}' -f [int]$drv.start)`r`n" |
                Set-Content -LiteralPath $regPath -Encoding ASCII
        } else {
            & reg.exe export "HKLM\SYSTEM\CurrentControlSet\Services\$($drv.name)" $regPath /y | Out-Null
        }
        if (Test-Path -LiteralPath $regPath) {
            $files += [pscustomobject]@{
                name   = $regName
                source = "HKLM\SYSTEM\CurrentControlSet\Services\$($drv.name)"
                sha256 = (Get-FileHash -LiteralPath $regPath -Algorithm SHA256).Hash
                bytes  = (Get-Item -LiteralPath $regPath).Length
            }
        }
    }
    foreach ($svc in $State.Services) {
        $regName = "service-{0}.reg" -f $svc.name
        $regPath = Join-Path $stage $regName
        if ($script:Fixture) {
            "Windows Registry Editor Version 5.00`r`n`r`n[HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Services\$($svc.name)]`r`n`"StartMode`"=`"$($svc.startMode)`"`r`n" |
                Set-Content -LiteralPath $regPath -Encoding ASCII
        } else {
            & reg.exe export "HKLM\SYSTEM\CurrentControlSet\Services\$($svc.name)" $regPath /y | Out-Null
        }
        if (Test-Path -LiteralPath $regPath) {
            $files += [pscustomobject]@{
                name   = $regName
                source = "HKLM\SYSTEM\CurrentControlSet\Services\$($svc.name)"
                sha256 = (Get-FileHash -LiteralPath $regPath -Algorithm SHA256).Hash
                bytes  = (Get-Item -LiteralPath $regPath).Length
            }
        }
    }

    $manifest = [pscustomobject]@{
        tool        = 'RustyTrinket'
        version     = 1
        created     = (Get-Date).ToString('o')
        computer    = $env:COMPUTERNAME
        fixture     = [bool]$script:Fixture
        services    = @($State.Services)
        drivers     = @($State.Drivers)
        files       = $files
    }
    $manifestPath = Join-Path $stage 'manifest.json'
    $manifest | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $manifestPath -Encoding UTF8

    $zipPath = Join-Path $script:StateRoot "rusty-trinket-backup-$Stamp.zip"
    if (Test-Path -LiteralPath $zipPath) { Remove-Item -LiteralPath $zipPath -Force }
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zipPath
    $zipHash = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash
    "$zipHash  $(Split-Path $zipPath -Leaf)" |
        Set-Content -LiteralPath "$zipPath.sha256" -Encoding ASCII
    Copy-Item -LiteralPath $manifestPath -Destination (Join-Path $script:StateRoot 'manifest-latest.json') -Force
    Remove-Item -LiteralPath $stage -Recurse -Force
    Write-Log "Backup zip: $zipPath"
    Write-Log "Backup zip SHA256: $zipHash"
    return $manifest
}

function Get-LatestManifest {
    $path = Join-Path $script:StateRoot 'manifest-latest.json'
    if (-not (Test-Path -LiteralPath $path)) {
        throw "No manifest found at $path. Run -Action Backup or BareMetal -Apply first."
    }
    return (Get-Content -LiteralPath $path -Raw | ConvertFrom-Json)
}

# ---------- profile toggles ----------

function Set-BareMetalProfile {
    param($State)
    if ($script:Fixture) {
        $fx = Get-FixtureState
        foreach ($svc in $fx.services) { $svc.startMode = 'Disabled'; $svc.status = 'Stopped' }
        foreach ($drv in $fx.drivers) {
            if (Test-DriverSafeToDisable $drv) { $drv.start = 4 }
        }
        Save-FixtureState $fx
        return
    }
    foreach ($svc in $State.Services) {
        Write-Log "Service $($svc.name): stop + disable (was $($svc.startMode)/$($svc.status))"
        Stop-Service -Name $svc.name -Force -ErrorAction SilentlyContinue
        Set-Service -Name $svc.name -StartupType Disabled
    }
    foreach ($drv in $State.Drivers) {
        if (Test-DriverSafeToDisable $drv) {
            Write-Log "Driver $($drv.name): Start $($drv.start) -> 4 (disabled)"
            Set-ItemProperty -LiteralPath "HKLM:\SYSTEM\CurrentControlSet\Services\$($drv.name)" -Name Start -Value 4
        } else {
            Write-Log "Driver $($drv.name): left untouched (Start=$($drv.start), protected or already disabled)"
        }
    }
}

function Set-VmProfile {
    param($Manifest)
    if ($script:Fixture) {
        $fx = Get-FixtureState
        foreach ($saved in $Manifest.services) {
            foreach ($svc in $fx.services) {
                if ($svc.name -eq $saved.name) { $svc.startMode = $saved.startMode; $svc.status = $saved.status }
            }
        }
        foreach ($saved in $Manifest.drivers) {
            foreach ($drv in $fx.drivers) {
                if ($drv.name -eq $saved.name) { $drv.start = [int]$saved.start }
            }
        }
        Save-FixtureState $fx
        return
    }
    $modeMap = @{ 'Auto' = 'Automatic'; 'Manual' = 'Manual'; 'Disabled' = 'Disabled' }
    foreach ($saved in $Manifest.services) {
        $mode = $modeMap[[string]$saved.startMode]
        if (-not $mode) { $mode = 'Manual' }
        Write-Log "Service $($saved.name): startup -> $mode (manifest)"
        Set-Service -Name $saved.name -StartupType $mode -ErrorAction SilentlyContinue
        if ($saved.status -eq 'Running') {
            Start-Service -Name $saved.name -ErrorAction SilentlyContinue
        }
    }
    foreach ($saved in $Manifest.drivers) {
        if ($script:NeverDisable -contains $saved.name) { continue }
        Write-Log "Driver $($saved.name): Start -> $($saved.start) (manifest)"
        Set-ItemProperty -LiteralPath "HKLM:\SYSTEM\CurrentControlSet\Services\$($saved.name)" -Name Start -Value ([int]$saved.start) -ErrorAction SilentlyContinue
    }
}

function Show-Plan {
    param($State)
    Write-Log "Services matched: $($State.Services.Count)"
    foreach ($svc in $State.Services) {
        Write-Log "  service $($svc.name) [$($svc.display)] startMode=$($svc.startMode) status=$($svc.status)"
    }
    Write-Log "Drivers captured: $($State.Drivers.Count)"
    foreach ($drv in $State.Drivers) {
        $safe = Test-DriverSafeToDisable $drv
        Write-Log "  driver $($drv.name) Start=$($drv.start) disableForBareMetal=$safe"
    }
}

# ---------- main ----------

if ([string]::IsNullOrWhiteSpace($StateDir)) {
    if ($script:Fixture) { $StateDir = Join-Path $FixtureDir 'state' }
    else { $StateDir = Join-Path (Get-DesktopPath) 'RustyTrinket-State' }
}
$script:StateRoot = $StateDir
New-Item -ItemType Directory -Force -Path $script:StateRoot | Out-Null

if ([string]::IsNullOrWhiteSpace($LogFile)) {
    if ($script:Fixture) { $LogFile = Join-Path $script:StateRoot 'RustyTrinket.log' }
    else { $LogFile = Join-Path (Get-DesktopPath) 'RustyTrinket.log' }
}
$script:LogPath = $LogFile

Write-Log "RustyTrinket action=$Action apply=$([bool]$Apply) shutdown=$([bool]$Shutdown) fixture=$script:Fixture"
if (-not $Apply) { Write-Log 'DRY-RUN: no service, driver, registry, or shutdown change will be made.' }

if ($Apply -and -not $script:Fixture -and -not (Test-IsAdmin)) {
    throw 'Administrator rights required for -Apply. Right-click PowerShell, Run as administrator.'
}

$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$state = Get-CurrentState
Show-Plan $state

switch ($Action) {
    'Status' {
        Write-Log 'Status only. Nothing changed.'
    }
    'Backup' {
        if ($Apply) { [void](New-Backup $state $stamp) }
        else { Write-Log 'DRY-RUN: would write manifest + zip to state folder.' }
    }
    'BareMetal' {
        if ($Apply) {
            [void](New-Backup $state $stamp)
            Set-BareMetalProfile $state
            Write-Log 'Bare-metal profile applied. VM services disabled, demand VirtIO drivers disabled, boot storage untouched.'
        } else {
            Write-Log 'DRY-RUN: would backup, then stop+disable matched services and disable demand VirtIO drivers.'
        }
    }
    'VM' {
        if ($Apply) {
            $manifest = Get-LatestManifest
            Set-VmProfile $manifest
            Write-Log 'VM profile restored from manifest.'
        } else {
            Write-Log 'DRY-RUN: would restore service start modes and driver Start values from manifest-latest.json.'
        }
    }
}

if ($Shutdown) {
    if ($Apply -and -not $script:Fixture) {
        Write-Log 'Shutdown requested: shutdown.exe /s /t 10'
        & shutdown.exe /s /t 10 /c 'Rusty Trinket profile applied'
    } else {
        Write-Log 'Shutdown ignored: requires -Apply on a real machine (never in fixture/dry-run).'
    }
}
Write-Log 'Done.'
