# Guest provisioning (run elevated in NK/Win10 guest, once).
# Verifies the SMB-server blocker first: LanmanServer + srv2/srvnet
# under NK. If absent, exits 3 BLOCKED - fallback is a guest file
# broker (vsock agent / WinFsp), NOT virtiofs ACL flattening (SCOPE.md).
# No secrets in repo: nkprobe password via -ProbePassword SecureString
# prompt or env NKPROBE_PASS set only in the guest session.
param(
  [string]$GuestPortal = "10.0.2.2",   # QEMU user-net host; NOT 127.0.0.1
  [string]$TargetIqn = "iqn.2026-12.local.rustytree:win10-root",
  [switch]$AttachLun,
  [SecureString]$ProbePassword
)
$ErrorActionPreference = "Stop"

# 1. Dirty-state traps off: real shutdown, no Fast Startup/hibernation.
powercfg /h off
reg add "HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Power" /v HiberbootEnabled /t REG_DWORD /d 0 /f | Out-Null

# 2. Optional chain-boot LUN attach via inbox msiscsi/storport.
if ($AttachLun) {
  Set-Service MSiSCSI -StartupType Automatic; Start-Service MSiSCSI
  iscsicli qloginsession $GuestPortal 3260 $TargetIqn
  Get-Disk | Format-Table
}

# 3. SMB server blocker check (srv2.sys/srvnet.sys/LanmanServer).
$svc = Get-Service LanmanServer -ErrorAction SilentlyContinue
$drivers = Get-CimInstance Win32_SystemDriver -Filter "Name='srv2' OR Name='srvnet'" -ErrorAction SilentlyContinue
if (-not $svc -or -not $drivers) {
  Write-Error "BLOCKED LanmanServer/srv2/srvnet absent under NK; SMB leg impossible, guest broker fallback required"
  exit 3
}
Set-Service LanmanServer -StartupType Automatic
Start-Service LanmanServer
Enable-NetFirewallRule -DisplayGroup "File and Printer Sharing" -ErrorAction SilentlyContinue | Out-Null

# 4. Restricted probe identity (deny-write must not run as Administrator).
if (-not $ProbePassword) {
  if ($env:NKPROBE_PASS) { $ProbePassword = ConvertTo-SecureString $env:NKPROBE_PASS -AsPlainText -Force }
  else { $ProbePassword = Read-Host "nkprobe password" -AsSecureString }
}
if (-not (Get-LocalUser nkprobe -ErrorAction SilentlyContinue)) {
  New-LocalUser -Name nkprobe -Password $ProbePassword | Out-Null
}
New-Item -ItemType Directory -Force C:\Users\nkprobe\Protected | Out-Null
"protected" | Set-Content C:\Users\nkprobe\Protected\protected-save.dat
icacls C:\Users\nkprobe\Protected /inheritance:r /grant:r "nkprobe:(OI)(CI)(RX)" | Out-Null
icacls C:\Users\nkprobe\Protected /deny "nkprobe:(OI)(CI)(W)" | Out-Null

# 5. Share profile tree; ACLs on files decide, share grants nkprobe.
if (-not (Get-SmbShare Users -ErrorAction SilentlyContinue)) {
  New-SmbShare -Name Users -Path C:\Users -FullAccess "BUILTIN\Administrators" -ChangeAccess "nkprobe" | Out-Null
}

# 6. Ready marker AFTER logon token/session: host waits for this via
# SMB before rw mount (SMB-up alone does not prove authority-ready).
New-Item -ItemType Directory -Force C:\ProgramData\rustytree | Out-Null
$marker = @{ session = 1; token = $env:USERNAME; dirty = $false;
             lanman = (Get-Service LanmanServer).Status.ToString() } | ConvertTo-Json -Compress
Set-Content C:\ProgramData\rustytree\ready.json $marker
Set-Content C:\Users\rustytree-ready.json $marker   # share root, host-readable
Write-Output "guest provisioned: LanmanServer up, nkprobe restricted, marker $marker"
