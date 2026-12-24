# Guest PowerShell rollback. Not run by container lane.
# Backs up .wslconfig, strips kernel/kernelModules lines, shuts WSL down
# so stock Microsoft kernel returns on next start.
$cfg = Join-Path $env:USERPROFILE ".wslconfig"
if (Test-Path $cfg) {
  Copy-Item $cfg "$cfg.rustytree-bak" -Force
  (Get-Content $cfg) | Where-Object { $_ -notmatch '^\s*kernel(Modules)?\s*=' } |
    Set-Content $cfg
  Write-Host "kernel lines stripped, backup $cfg.rustytree-bak"
} else { Write-Host "no .wslconfig, already stock" }
wsl --shutdown
Write-Host "rollback done established=false"
