<#
.SYNOPSIS
  Rusty Trinket shutdown popup: Bare Metal Next / VM Next / Cancel.
  Visible window, visible buttons. Applies only on an explicit button click.
  Launch from the Start Menu shortcut made by Install-RustyTrinket.ps1,
  or directly: powershell -ExecutionPolicy Bypass -File .\RustyTrinket-Gui.ps1
  Add -DryRun to preview the plan without applying anything.
#>
[CmdletBinding()]
param([switch]$DryRun)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing

$tool = Join-Path $PSScriptRoot 'RustyTrinket.ps1'
if (-not (Test-Path -LiteralPath $tool)) { throw "RustyTrinket.ps1 not found beside GUI: $tool" }

$form = New-Object System.Windows.Forms.Form
$form.Text = 'Rusty Trinket'
$form.Size = New-Object System.Drawing.Size(460, 330)
$form.StartPosition = 'CenterScreen'
$form.FormBorderStyle = 'FixedDialog'
$form.MaximizeBox = $false

$label = New-Object System.Windows.Forms.Label
$label.Text = "Where is this Windows install going next?`r`nBare metal disables VM agent services and demand VirtIO drivers (boot storage untouched). VM restores them from the manifest. Nothing is hidden or uninstalled."
$label.Location = New-Object System.Drawing.Point(16, 14)
$label.Size = New-Object System.Drawing.Size(412, 64)
$form.Controls.Add($label)

$shutdownBox = New-Object System.Windows.Forms.CheckBox
$shutdownBox.Text = 'Shut down after applying'
$shutdownBox.Checked = $true
$shutdownBox.Location = New-Object System.Drawing.Point(16, 84)
$shutdownBox.Size = New-Object System.Drawing.Size(220, 24)
$form.Controls.Add($shutdownBox)

$output = New-Object System.Windows.Forms.TextBox
$output.Multiline = $true
$output.ReadOnly = $true
$output.ScrollBars = 'Vertical'
$output.Location = New-Object System.Drawing.Point(16, 196)
$output.Size = New-Object System.Drawing.Size(412, 84)
$form.Controls.Add($output)

function Invoke-Trinket {
    param([string]$Action)
    $argsList = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $tool, '-Action', $Action)
    if (-not $DryRun) { $argsList += '-Apply' }
    if ($shutdownBox.Checked -and -not $DryRun) { $argsList += '-Shutdown' }
    $output.Text = "Running $Action ..."
    $form.Refresh()
    $result = & powershell.exe @argsList 2>&1 | Out-String
    $output.Text = $result
}

$bareButton = New-Object System.Windows.Forms.Button
$bareButton.Text = 'Bare Metal Next'
$bareButton.Location = New-Object System.Drawing.Point(16, 122)
$bareButton.Size = New-Object System.Drawing.Size(130, 44)
$bareButton.Add_Click({ Invoke-Trinket 'BareMetal' })
$form.Controls.Add($bareButton)

$vmButton = New-Object System.Windows.Forms.Button
$vmButton.Text = 'VM Next'
$vmButton.Location = New-Object System.Drawing.Point(158, 122)
$vmButton.Size = New-Object System.Drawing.Size(130, 44)
$vmButton.Add_Click({ Invoke-Trinket 'VM' })
$form.Controls.Add($vmButton)

$cancelButton = New-Object System.Windows.Forms.Button
$cancelButton.Text = 'Cancel'
$cancelButton.Location = New-Object System.Drawing.Point(300, 122)
$cancelButton.Size = New-Object System.Drawing.Size(128, 44)
$cancelButton.Add_Click({ $form.Close() })
$form.Controls.Add($cancelButton)

if ($DryRun) { $form.Text = 'Rusty Trinket (dry-run preview)' }
[void]$form.ShowDialog()
