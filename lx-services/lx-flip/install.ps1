# install.ps1 - RustyTree lx-flip rt_lxcore guest install.
# Own code. GUEST ONLY, run by Mikal only after his exact
# go-ahead (gate step 3/4). Never run in container/CI.
# Fail closed: every step checked, nonzero exit on failure,
# no silent success. TESTSIGNING requires Secure Boot off.
# Expected markers: RT_LXCORE_INSTALL_OK at end; reboot note
# printed because TESTSIGNING takes effect after reboot, so
# the device may not start until then (rerun is idempotent,
# then run verify.ps1).
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Fail([string]$msg) {
    Write-Host "RT_LXCORE_INSTALL_FAIL: $msg"
    exit 1
}

$pkg = $PSScriptRoot
if (-not $pkg) { Fail 'cannot determine package directory' }

# 1. Admin check.
$principal = New-Object Security.Principal.WindowsPrincipal(
    [Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $principal.IsInRole(
        [Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Fail 'not elevated: run PowerShell as Administrator'
}
Write-Host 'RT_LXCORE_STEP_OK admin'

# 2. Package completeness + MANIFEST.txt SHA-256 verify.
$required = @('rt_lxcore.inf', 'rt_lxcore.sys', 'rt_lxcore.cat',
              'rt_testsign.cer', 'install.ps1', 'verify.ps1',
              'rollback.ps1', 'MANIFEST.txt')
foreach ($name in $required) {
    if (-not (Test-Path -LiteralPath (Join-Path $pkg $name))) {
        Fail "missing package member $name"
    }
}
$manifest = Get-Content -LiteralPath (Join-Path $pkg 'MANIFEST.txt')
$seen = @{}
foreach ($line in $manifest) {
    if ($line -match '^([0-9a-f]{64})  (\S+)$') {
        $seen[$Matches[2]] = $Matches[1]
    }
}
foreach ($name in $required) {
    if ($name -eq 'MANIFEST.txt') { continue }
    if (-not $seen.ContainsKey($name)) {
        Fail "MANIFEST.txt has no entry for $name"
    }
    $actual = (Get-FileHash -Algorithm SHA256 `
        -LiteralPath (Join-Path $pkg $name)).Hash.ToLowerInvariant()
    if ($actual -ne $seen[$name]) {
        Fail "SHA-256 mismatch for $name (manifest $($seen[$name]), actual $actual)"
    }
}
Write-Host 'RT_LXCORE_STEP_OK manifest-sha256'

# 3. Secure Boot must be off for TESTSIGNING.
$secureBoot = $null
try {
    $secureBoot = Confirm-SecureBootUEFI
} catch {
    if ($_.Exception.Message -match 'not supported') {
        # BIOS / non-UEFI guest: no Secure Boot to disable.
        $secureBoot = $false
        Write-Host 'RT_LXCORE_STEP_OK secure-boot-absent-non-uefi'
    } else {
        Fail "cannot determine Secure Boot state: $($_.Exception.Message)"
    }
}
if ($secureBoot -eq $true) {
    Fail 'Secure Boot is ON: TESTSIGNING will not take effect. Disable Secure Boot in firmware settings, reboot, rerun install.ps1'
}
Write-Host 'RT_LXCORE_STEP_OK secure-boot-off'

# 4. Trust test certificate (public .cer only, no private key
#    in package) in LocalMachine Root + TrustedPublisher.
$cerPath = Join-Path $pkg 'rt_testsign.cer'
$cert = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2($cerPath)
$thumbprint = $cert.Thumbprint
Write-Host "RT_LXCORE_CERT_THUMBPRINT $thumbprint"
foreach ($store in @('Root', 'TrustedPublisher')) {
    Import-Certificate -FilePath $cerPath `
        -CertStoreLocation "Cert:\LocalMachine\$store" | Out-Null
    $found = Get-ChildItem "Cert:\LocalMachine\$store" |
        Where-Object { $_.Thumbprint -eq $thumbprint }
    if (-not $found) {
        Fail "certificate $thumbprint not present in LocalMachine\$store after import"
    }
    Write-Host "RT_LXCORE_STEP_OK cert-store-$store"
}

# 5. Enable TESTSIGNING (takes effect after reboot).
& bcdedit.exe /set testsigning on
if ($LASTEXITCODE -ne 0) {
    Fail "bcdedit /set testsigning on exited $LASTEXITCODE"
}
$enum = & bcdedit.exe /enum '{current}'
if ($LASTEXITCODE -ne 0) {
    Fail "bcdedit /enum {current} exited $LASTEXITCODE"
}
if (($enum -join "`n") -notmatch '(?im)^testsigning\s+Yes\s*$') {
    Fail 'bcdedit enum does not show testsigning Yes after set'
}
Write-Host 'RT_LXCORE_STEP_OK testsigning-on-pending-reboot'

# 6. Install driver package via PnP. Exit 0 = installed,
#    3010 = installed, reboot required. Anything else fails.
& pnputil.exe /add-driver (Join-Path $pkg 'rt_lxcore.inf') /install
if ($LASTEXITCODE -eq 3010) {
    Write-Host 'RT_LXCORE_STEP_OK pnputil-add-driver reboot-required-3010'
} elseif ($LASTEXITCODE -ne 0) {
    Fail "pnputil /add-driver rt_lxcore.inf /install exited $LASTEXITCODE"
} else {
    Write-Host 'RT_LXCORE_STEP_OK pnputil-add-driver'
}

Write-Host 'RT_LXCORE_REBOOT_REQUIRED: reboot the guest now (TESTSIGNING takes effect after reboot; device VEN_1AF4 DEV_1110 may show Code 52 until then), then run verify.ps1. Rerunning install.ps1 after reboot is safe.'
Write-Host 'RT_LXCORE_INSTALL_OK'
exit 0
