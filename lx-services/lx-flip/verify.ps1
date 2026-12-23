# verify.ps1 - RustyTree lx-flip rt_lxcore guest verify.
# Own code. GUEST ONLY, run by Mikal after install.ps1 +
# reboot (gate step 4). Never run in container/CI.
# Fail closed: collects every failure, prints
# RT_LXCORE_VERIFY_FAIL lines, exits nonzero if any check
# fails. RT_LXCORE_VERIFY_OK only when all checks pass.
# Device-open test plus rt_lxprobe.exe (same package dir):
# probe opens \\.\lxcore and issues query-instance/dispatch
# IOCTLs, so its RT_LXPROBE_* lines + exit code distinguish
# open fail / IOCTL fail / ring timeout / fail-closed status /
# real ring reply. Probe nonzero exit fails verify.
# Then rt_lxagent.exe bounded (--max-requests 16
# --max-idle-polls 50): registers mailbox 0x805, polls
# get-pending 0x806, completes 0x807 any host-posted reverse
# request, unregisters 0x808. Pass is exact exit 0 plus its
# 'rt_lxagent: exit=0 handled=N failed=M' line; handled>=1
# is the only complete-pending proof, handled=0 proves
# register/poll-timeout/unregister only and says so.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$failures = New-Object System.Collections.Generic.List[string]
function Check([string]$name, [bool]$ok, [string]$detail) {
    if ($ok) {
        Write-Host "RT_LXCORE_VERIFY_OK_STEP $name $detail"
    } else {
        Write-Host "RT_LXCORE_VERIFY_FAIL $name $detail"
        $failures.Add($name)
    }
}

# 1. Driver package present in driver store.
$enumDrivers = & pnputil.exe /enum-drivers
Check 'pnputil-enum-drivers-exit' ($LASTEXITCODE -eq 0) `
    "exit=$LASTEXITCODE"
$enumText = $enumDrivers -join "`n"
Write-Host $enumText
Check 'driver-store-has-rt_lxcore' `
    ($enumText -match '(?im)^Original Name:\s+rt_lxcore\.inf\s*$') `
    'Original Name rt_lxcore.inf in pnputil /enum-drivers'

# 2. TESTSIGNING active in current boot entry.
$enum = & bcdedit.exe /enum '{current}'
Check 'bcdedit-enum-exit' ($LASTEXITCODE -eq 0) "exit=$LASTEXITCODE"
Check 'testsigning-yes' `
    (($enum -join "`n") -match '(?im)^testsigning\s+Yes\s*$') `
    'bcdedit /enum {current} testsigning Yes'

# 3. ivshmem device VEN_1AF4 DEV_1110 present and started.
$devices = @(Get-PnpDevice -PresentOnly -ErrorAction SilentlyContinue |
    Where-Object { $_.InstanceId -like '*VEN_1AF4&DEV_1110*' })
Check 'device-present' ($devices.Count -ge 1) `
    "count=$($devices.Count) VEN_1AF4&DEV_1110"
foreach ($dev in $devices) {
    Write-Host "RT_LXCORE_DEVICE $($dev.InstanceId) Status=$($dev.Status) Problem=$($dev.Problem) FriendlyName=$($dev.FriendlyName)"
    Check 'device-status-ok' ($dev.Status -eq 'OK') `
        "$($dev.InstanceId) Status=$($dev.Status) Problem=$($dev.Problem) (Code 52 = signature/trust, reboot after TESTSIGNING)"
}

# 4. Kernel service rt_lxcore exists; report exact state.
$svc = Get-Service -Name 'rt_lxcore' -ErrorAction SilentlyContinue
Check 'service-exists' ($null -ne $svc) 'Get-Service rt_lxcore'
if ($null -ne $svc) {
    Write-Host "RT_LXCORE_SERVICE rt_lxcore Status=$($svc.Status) StartType=$($svc.StartType)"
    Check 'service-running' ($svc.Status -eq 'Running') `
        "Status=$($svc.Status)"
}

# 5. Open \\.\lxcore (driver symlink) via CreateFile.
Add-Type -Namespace RtLxcore -Name Native -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("kernel32.dll", SetLastError=true, CharSet=System.Runtime.InteropServices.CharSet.Unicode)]
public static extern System.IntPtr CreateFileW(string name, uint access, uint share, System.IntPtr sec, uint disp, uint flags, System.IntPtr tmpl);
[System.Runtime.InteropServices.DllImport("kernel32.dll", SetLastError=true)]
public static extern bool CloseHandle(System.IntPtr h);
'@
# GENERIC_READ|GENERIC_WRITE, share 0, OPEN_EXISTING (3).
$handle = [RtLxcore.Native]::CreateFileW('\\.\lxcore',
    [uint32]0xC0000000, [uint32]0, [IntPtr]::Zero,
    [uint32]3, [uint32]0, [IntPtr]::Zero)
if ($handle -eq [IntPtr]::new(-1)) {
    $err = [System.Runtime.InteropServices.Marshal]::GetLastWin32Error()
    Check 'device-open' $false "\\.\lxcore CreateFileW Win32Error=$err"
} else {
    Check 'device-open' $true '\\.\lxcore opened'
    Write-Host 'RT_LXCORE_DEVICE_OPEN_OK'
    [void][RtLxcore.Native]::CloseHandle($handle)
}

# 6. Run rt_lxprobe.exe from this package dir; report its exact
# output lines and exit code. RT_LXPROBE_OK + exit 0 is the only
# pass: open/IOCTL/ring-timeout/fail-closed outcomes all fail.
$probe = Join-Path $PSScriptRoot 'rt_lxprobe.exe'
Check 'probe-exe-present' (Test-Path -LiteralPath $probe) $probe
if (Test-Path -LiteralPath $probe) {
    $probeOut = @()
    $probeExit = -1
    try {
        $probeOut = @(& $probe)
        $probeExit = $LASTEXITCODE
    } catch {
        Write-Host "RT_LXCORE_PROBE_EXCEPTION $($_.Exception.Message)"
    }
    foreach ($line in $probeOut) {
        Write-Host $line
    }
    Write-Host "RT_LXCORE_PROBE_EXIT exit=$probeExit"
    Check 'probe-exit-ok' ($probeExit -eq 0) `
        "rt_lxprobe.exe exit=$probeExit (2 open, 3 ioctl, 4 ring timeout, 5 fail-closed, 6 malformed)"
    Check 'probe-ring-reply-ok' `
        (($probeOut -join "`n") -match '(?m)^RT_LXPROBE_OK\s*$') `
        'RT_LXPROBE_OK line from rt_lxprobe.exe'
}

# 7. Run rt_lxagent.exe bounded from this package dir; report
# its exact output lines and exit code. Agent prints its exit
# line to stderr, so redirect stderr to a temp file (PS 5.1
# wraps native stderr as errors under ErrorActionPreference
# Stop). Exit 0 + exact exit line is the only pass: open (2),
# register (3), get-pending (4), complete (5), unregister (6),
# bad args (7) all fail verify, never claimed as success.
$agent = Join-Path $PSScriptRoot 'rt_lxagent.exe'
Check 'agent-exe-present' (Test-Path -LiteralPath $agent) $agent
if (Test-Path -LiteralPath $agent) {
    $agentErr = Join-Path $env:TEMP 'rt_lxagent-verify.txt'
    $agentOut = @()
    $agentExit = -1
    try {
        $agentOut = @(& $agent --max-requests 16 --max-idle-polls 50 2>$agentErr)
        $agentExit = $LASTEXITCODE
    } catch {
        Write-Host "RT_LXCORE_AGENT_EXCEPTION $($_.Exception.Message)"
    }
    if (Test-Path -LiteralPath $agentErr) {
        $agentOut += @(Get-Content -LiteralPath $agentErr)
        Remove-Item -LiteralPath $agentErr -Force
    }
    foreach ($line in $agentOut) {
        Write-Host $line
    }
    Write-Host "RT_LXCORE_AGENT_EXIT exit=$agentExit"
    Check 'agent-exit-ok' ($agentExit -eq 0) `
        "rt_lxagent.exe exit=$agentExit (2 open, 3 register, 4 get-pending, 5 complete, 6 unregister, 7 bad args)"
    $agentText = $agentOut -join "`n"
    $agentLine = [regex]::Match($agentText,
        '(?m)^rt_lxagent: exit=0 handled=(\d+) failed=(\d+)\s*$')
    Check 'agent-mailbox-line-ok' $agentLine.Success `
        'rt_lxagent: exit=0 handled=N failed=M line from rt_lxagent.exe'
    if ($agentLine.Success) {
        $handled = [int]$agentLine.Groups[1].Value
        $completeProven = $handled -ge 1
        Write-Host "RT_LXCORE_AGENT_MAILBOX handled=$handled failed=$($agentLine.Groups[2].Value) complete_proven=$completeProven (register 0x805/get-pending 0x806/unregister 0x808 proven by exit 0; complete 0x807 proven only if handled>=1)"
    }
}

if ($failures.Count -gt 0) {
    Write-Host "RT_LXCORE_VERIFY_FAIL total=$($failures.Count) failed=$($failures -join ',')"
    exit 1
}
Write-Host 'RT_LXCORE_VERIFY_OK'
exit 0
