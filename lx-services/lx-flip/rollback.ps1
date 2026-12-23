# rollback.ps1 - RustyTree lx-flip rt_lxcore guest rollback.
# Own code. GUEST ONLY, run by Mikal to undo install.ps1.
# Never run in container/CI. Fail closed: every step
# checked, nonzero exit on failure. Removes the driver
# package from the store, removes the test certificate by
# thumbprint from LocalMachine Root + TrustedPublisher,
# turns TESTSIGNING off. Reboot after.
param([string]$Thumbprint = '')
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Fail([string]$msg) {
    Write-Host "RT_LXCORE_ROLLBACK_FAIL: $msg"
    exit 1
}

$principal = New-Object Security.Principal.WindowsPrincipal(
    [Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $principal.IsInRole(
        [Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Fail 'not elevated: run PowerShell as Administrator'
}
Write-Host 'RT_LXCORE_STEP_OK admin'

# Thumbprint: explicit param wins, else derive from package
# .cer next to this script. Neither = fail, never guess.
if (-not $Thumbprint) {
    $cerPath = Join-Path $PSScriptRoot 'rt_testsign.cer'
    if (-not (Test-Path -LiteralPath $cerPath)) {
        Fail 'no -Thumbprint given and rt_testsign.cer not next to rollback.ps1'
    }
    $cert = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2($cerPath)
    $Thumbprint = $cert.Thumbprint
}
Write-Host "RT_LXCORE_CERT_THUMBPRINT $Thumbprint"

# 1. Delete driver package(s) whose Original Name is
#    rt_lxcore.inf. Parse pnputil /enum-drivers blocks.
$enumDrivers = & pnputil.exe /enum-drivers
if ($LASTEXITCODE -ne 0) {
    Fail "pnputil /enum-drivers exited $LASTEXITCODE"
}
$published = $null
$targets = New-Object System.Collections.Generic.List[string]
foreach ($line in $enumDrivers) {
    if ($line -match '^Published Name:\s+(\S+)\s*$') {
        $published = $Matches[1]
    } elseif ($line -match '^Original Name:\s+rt_lxcore\.inf\s*$') {
        if (-not $published) {
            Fail 'rt_lxcore.inf block has no Published Name'
        }
        $targets.Add($published)
    }
}
if ($targets.Count -eq 0) {
    Write-Host 'RT_LXCORE_STEP_OK driver-store-already-clean'
}
foreach ($oem in $targets) {
    & pnputil.exe /delete-driver $oem /uninstall /force
    if ($LASTEXITCODE -eq 3010) {
        Write-Host "RT_LXCORE_STEP_OK pnputil-delete-driver $oem reboot-required-3010"
    } elseif ($LASTEXITCODE -ne 0) {
        Fail "pnputil /delete-driver $oem /uninstall /force exited $LASTEXITCODE"
    } else {
        Write-Host "RT_LXCORE_STEP_OK pnputil-delete-driver $oem"
    }
}

# 2. Remove test certificate by thumbprint from both stores,
#    verify gone.
foreach ($store in @('Root', 'TrustedPublisher')) {
    $path = "Cert:\LocalMachine\$store\$Thumbprint"
    if (Test-Path $path) {
        Remove-Item $path -Force
    }
    if (Test-Path $path) {
        Fail "certificate $Thumbprint still in LocalMachine\$store after remove"
    }
    Write-Host "RT_LXCORE_STEP_OK cert-removed-$store"
}

# 3. TESTSIGNING off, verify enum no longer shows Yes.
& bcdedit.exe /set testsigning off
if ($LASTEXITCODE -ne 0) {
    Fail "bcdedit /set testsigning off exited $LASTEXITCODE"
}
$enum = & bcdedit.exe /enum '{current}'
if ($LASTEXITCODE -ne 0) {
    Fail "bcdedit /enum {current} exited $LASTEXITCODE"
}
if (($enum -join "`n") -match '(?im)^testsigning\s+Yes\s*$') {
    Fail 'bcdedit enum still shows testsigning Yes after set off'
}
Write-Host 'RT_LXCORE_STEP_OK testsigning-off-pending-reboot'

Write-Host 'RT_LXCORE_REBOOT_REQUIRED: reboot the guest to finish rollback.'
Write-Host 'RT_LXCORE_ROLLBACK_OK'
exit 0
