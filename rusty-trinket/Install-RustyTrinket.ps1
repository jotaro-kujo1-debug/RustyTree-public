<#
.SYNOPSIS
  Installs a visible Start Menu shortcut: "Rusty Trinket Shutdown".
  Dry-run by default; pass -Apply to create the shortcut.
  No registry Run keys, no hidden hooks, no password handling.
#>
[CmdletBinding()]
param([switch]$Apply)

$ErrorActionPreference = 'Stop'
$gui = Join-Path $PSScriptRoot 'RustyTrinket-Gui.ps1'
if (-not (Test-Path -LiteralPath $gui)) { throw "GUI script not found: $gui" }

$startMenu = [Environment]::GetFolderPath('Programs')
$shortcutPath = Join-Path $startMenu 'Rusty Trinket Shutdown.lnk'
Write-Host "Shortcut target: powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$gui`""
Write-Host "Shortcut path:   $shortcutPath"
if (-not $Apply) {
    Write-Host 'DRY-RUN: pass -Apply to create the Start Menu shortcut.'
    return
}
$shell = New-Object -ComObject WScript.Shell
$shortcut = $shell.CreateShortcut($shortcutPath)
$shortcut.TargetPath = 'powershell.exe'
$shortcut.Arguments = "-NoProfile -ExecutionPolicy Bypass -File `"$gui`""
$shortcut.WorkingDirectory = $PSScriptRoot
$shortcut.Description = 'Rusty Trinket: choose Bare Metal Next or VM Next before shutdown'
$shortcut.Save()
Write-Host "Created: $shortcutPath"
