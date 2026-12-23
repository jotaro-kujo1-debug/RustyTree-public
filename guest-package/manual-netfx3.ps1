<#
.SYNOPSIS
  Manual .NET Framework 3.5 (includes 2.0 and 3.0) payload installer.

.DESCRIPTION
  Proven route on Tiny11 guest build 26300.7674, 2026-12-21, where DISM
  rejected every source (0x800f0912 / 0x800f0818) and the Windows Update
  download failed signature trust (0x80096004). This script bypasses DISM
  entirely:

    1. Get the netfx3 ondemand CAB (26100.1 payload) - either from a local
       -CabPath, or by downloading the pttocean offline installer zip and
       taking Win11_25H2\sxs\microsoft-windows-netfx3-ondemand-package*.cab.
    2. Expand the CAB to %TEMP%\netfx3x with expand.exe.
    3. Copy amd64_* component files into Framework64 v2.0.50727 / v3.0 /
       v3.5, and x86_* files into Framework same versions.
       (Guest-proven counters: 492 amd64 files, 432 x86 files.)
    4. Registry: NDP v2.0.50727 / v3.0 / v3.5 Install=1, Version, SP=1,
       under both HKLM\SOFTWARE and HKLM\SOFTWARE\WOW6432Node.
    5. Manual GAC placement into C:\Windows\assembly\GAC_MSIL plus
       GAC_64 / GAC_32\<name>\<version>__<token>, identity read with
       Reflection.AssemblyName. Native DLLs are skipped.
       (Guest-proven counters: 156 placed, 105 skipped.)
    6. Proof: compile a small program with the v3.5 csc (/noconfig) and
       run it. Expected output: net35 works: 6

  Named hole: WCF assemblies (System.ServiceModel etc.) are NOT in the
  ondemand CAB, so WCF apps will still miss them. Everything else
  2.0 / 3.0 / 3.5 is placed.

  DISM feature state stays REMOVED after this - that is expected. Apps
  check the registry and load assemblies; they do not ask DISM.

  Idempotent: safe to run again. Files are overwritten with -Force,
  registry values are rewritten, GAC entries are re-placed.

  Run as administrator.

.PARAMETER CabPath
  Path to a local microsoft-windows-netfx3-ondemand-package CAB.
  If omitted, the CAB is downloaded inside the pttocean zip.

.PARAMETER KeepTemp
  Keep the %TEMP%\netfx3x expansion and downloaded zip after finishing.
#>
[CmdletBinding()]
param(
    [string]$CabPath,
    [switch]$KeepTemp
)

$ErrorActionPreference = 'Stop'

function Fail([string]$Message) {
    Write-Host "FAILED: $Message"
    exit 1
}

# --- Admin check (fail closed) -------------------------------------------
$identity  = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = New-Object Security.Principal.WindowsPrincipal($identity)
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Fail 'run this as administrator. Right-click PowerShell, Run as administrator.'
}

Write-Host 'RustyTree manual .NET Framework 3.5 install (includes 2.0 and 3.0)'
Write-Host 'This bypasses DISM. DISM state will still say REMOVED afterwards - expected.'
Write-Host ''

$dst  = Join-Path $env:TEMP 'netfx3x'
$fw64 = Join-Path $env:WINDIR 'Microsoft.NET\Framework64'
$fw32 = Join-Path $env:WINDIR 'Microsoft.NET\Framework'
$versions = @('v2.0.50727', 'v3.0', 'v3.5')

# --- Step 1: get the CAB --------------------------------------------------
$cab = $null
$zipPath = Join-Path $env:TEMP 'net35.zip'
$zipDir  = Join-Path $env:TEMP 'net35'

if ($CabPath) {
    if (-not (Test-Path -LiteralPath $CabPath)) {
        Fail "cab not found at: $CabPath"
    }
    $cab = (Resolve-Path -LiteralPath $CabPath).Path
    Write-Host "Using local cab: $cab"
} else {
    $url = 'https://github.com/pttocean-afk/NET35-Offline-Installer/releases/download/v1.1/NET35-Offline-Installer-v1.1-full.zip'
    Write-Host 'Downloading offline installer zip (about 249 MB)...'
    & curl.exe -L -o $zipPath $url
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $zipPath)) {
        Fail 'download failed. Check guest internet, or pass -CabPath with a local cab.'
    }
    Write-Host 'Expanding zip...'
    Expand-Archive -Force -LiteralPath $zipPath -DestinationPath $zipDir
    $found = Get-ChildItem -LiteralPath $zipDir -Recurse -Filter 'microsoft-windows-netfx3-ondemand-package*.cab' |
        Where-Object { $_.FullName -like '*Win11_25H2*' } |
        Select-Object -First 1
    if (-not $found) {
        $found = Get-ChildItem -LiteralPath $zipDir -Recurse -Filter 'microsoft-windows-netfx3-ondemand-package*.cab' |
            Select-Object -First 1
    }
    if (-not $found) {
        Fail 'netfx3 ondemand cab not found inside the downloaded zip.'
    }
    $cab = $found.FullName
    Write-Host "Using cab: $cab"
}

# --- Step 2: expand the CAB ----------------------------------------------
Write-Host "Expanding cab to $dst ..."
if (Test-Path -LiteralPath $dst) {
    Remove-Item -LiteralPath $dst -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $dst | Out-Null
& expand.exe $cab -F:* $dst | Out-Null
if ($LASTEXITCODE -ne 0) {
    Fail "expand.exe failed with exit code $LASTEXITCODE"
}
$componentDirs = @(Get-ChildItem -LiteralPath $dst -Directory)
if ($componentDirs.Count -eq 0) {
    Fail "cab expanded but no component folders in $dst - wrong cab?"
}
Write-Host "Component folders: $($componentDirs.Count)"

# --- Step 3: copy payload files by architecture ---------------------------
foreach ($v in $versions) {
    New-Item -ItemType Directory -Force -Path (Join-Path $fw64 $v), (Join-Path $fw32 $v) | Out-Null
}

$a = 0
$x = 0
foreach ($dir in $componentDirs) {
    if ($dir.Name -like 'amd64_*') {
        foreach ($file in (Get-ChildItem -LiteralPath $dir.FullName -File)) {
            foreach ($v in $versions) {
                Copy-Item -LiteralPath $file.FullName -Destination (Join-Path $fw64 "$v\$($file.Name)") -Force
            }
            $a++
        }
    } elseif ($dir.Name -like 'x86_*') {
        foreach ($file in (Get-ChildItem -LiteralPath $dir.FullName -File)) {
            foreach ($v in $versions) {
                Copy-Item -LiteralPath $file.FullName -Destination (Join-Path $fw32 "$v\$($file.Name)") -Force
            }
            $x++
        }
    }
}
Write-Host "amd64files=$a x86files=$x"
if ($a -eq 0 -or $x -eq 0) {
    Fail 'no payload files copied - cab layout not recognized. Nothing registered.'
}
if (-not (Test-Path -LiteralPath (Join-Path $fw64 'v2.0.50727\mscorlib.dll'))) {
    Fail 'mscorlib.dll missing in Framework64 after copy.'
}
if (-not (Test-Path -LiteralPath (Join-Path $fw32 'v2.0.50727\mscorlib.dll'))) {
    Fail 'mscorlib.dll missing in Framework after copy.'
}
Write-Host 'mscorlib.dll present both sides.'

# --- Step 4: registry NDP keys --------------------------------------------
$ndpVersions = @(
    @('v2.0.50727', '2.0.50727.4927'),
    @('v3.0',       '3.0.30729.4926'),
    @('v3.5',       '3.5.30729.4926')
)
foreach ($root in 'HKLM:\SOFTWARE\Microsoft\NET Framework Setup\NDP',
                  'HKLM:\SOFTWARE\WOW6432Node\Microsoft\NET Framework Setup\NDP') {
    foreach ($v in $ndpVersions) {
        $key = "$root\$($v[0])"
        New-Item -Path $key -Force | Out-Null
        Set-ItemProperty -Path $key -Name Install -Value 1      -Type DWord
        Set-ItemProperty -Path $key -Name Version -Value $v[1]  -Type String
        Set-ItemProperty -Path $key -Name SP      -Value 1      -Type DWord
    }
}
Write-Host 'Registry NDP keys set (Install=1, both views).'

# --- Step 5: manual GAC placement -----------------------------------------
$done = 0
$skip = 0
foreach ($dir in (Join-Path $fw64 'v3.5'), (Join-Path $fw32 'v3.5')) {
    foreach ($file in (Get-ChildItem -LiteralPath $dir -Filter *.dll)) {
        try {
            $an = [Reflection.AssemblyName]::GetAssemblyName($file.FullName)
        } catch {
            $skip++
            continue
        }
        $tok = -join ($an.GetPublicKeyToken() | ForEach-Object { $_.ToString('x2') })
        if (-not $tok) {
            $skip++
            continue
        }
        $arch = if ($dir -like '*Framework64*') { 'GAC_64' } else { 'GAC_32' }
        foreach ($g in 'GAC_MSIL', $arch) {
            $dest = Join-Path $env:WINDIR "assembly\$g\$($an.Name)\$($an.Version)__$tok"
            New-Item -ItemType Directory -Force -Path $dest | Out-Null
            Copy-Item -LiteralPath $file.FullName -Destination (Join-Path $dest $file.Name) -Force
        }
        $done++
    }
}
Write-Host "gac=$done skipped=$skip"
if ($done -eq 0) {
    Fail 'no assemblies placed in GAC.'
}

# --- Step 6: compile + run proof ------------------------------------------
$src = Join-Path $env:TEMP 'rt-net35-test.cs'
$exe = Join-Path $env:TEMP 'rt-net35-test.exe'
@'
using System; using System.Linq;
class P { static void Main(){ Console.WriteLine("net35 works: " + new[]{1,2,3}.Sum()); } }
'@ | Set-Content -LiteralPath $src

$csc = Join-Path $fw64 'v3.5\csc.exe'
if (-not (Test-Path -LiteralPath $csc)) {
    Fail 'csc.exe missing in Framework64 v3.5 after copy.'
}
& $csc /nologo /noconfig /r:mscorlib.dll /r:System.dll /r:System.Core.dll "/out:$exe" $src
if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $exe)) {
    Fail 'proof compile failed.'
}
$output = & $exe
Write-Host $output
if ($output -notmatch 'net35 works: 6') {
    Fail 'proof program ran but output was not "net35 works: 6".'
}

# --- Cleanup ---------------------------------------------------------------
if (-not $KeepTemp) {
    Remove-Item -LiteralPath $src, $exe -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $dst -Recurse -Force -ErrorAction SilentlyContinue
    if (-not $CabPath) {
        Remove-Item -LiteralPath $zipPath -Force -ErrorAction SilentlyContinue
        Remove-Item -LiteralPath $zipDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}

Write-Host ''
Write-Host 'Done. .NET Framework 2.0 / 3.0 / 3.5 payload installed manually.'
Write-Host 'Named hole: WCF (System.ServiceModel) is not in the cab and is still missing.'
Write-Host 'DISM will still report NetFx3 REMOVED - expected, apps do not ask DISM.'
exit 0
