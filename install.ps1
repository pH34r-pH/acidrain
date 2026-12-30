<#
.SYNOPSIS
Installs acidrain for the current user in ~\.acidrain and starts it. No admin rights needed.
.PARAMETER Autostart
Start acidrain when you sign in.
.PARAMETER Ryzen
Register the optional windowless AMD reader at sign-in. Requires one administrator approval.
.PARAMETER Style
Also theme Windows, Windows Terminal, VS Code and OBS. `acidrain.exe --undo` restores what was there.
.PARAMETER Uninstall
Restore theming, remove the startup entry and the program. Your config.json, history and plates stay.
#>
param([switch]$Ryzen, [switch]$Autostart, [switch]$Style, [switch]$Uninstall)
$ErrorActionPreference = 'Stop'
$to = Join-Path $env:USERPROFILE '.acidrain'
$exe = Join-Path $to 'acidrain.exe'

function Invoke-AcidrainOption([string]$Option) {
    $p = Start-Process -FilePath $exe -ArgumentList $Option -WindowStyle Hidden -Wait -PassThru
    if ($p.ExitCode) { throw "acidrain $Option failed. Check $to\acidrain.log and retry." }
}

function Stop-Acidrain {
    if (Test-Path $exe) { Invoke-AcidrainOption '--quit' }
    # A background refresh can hold the file for a few seconds.
    for ($i = 0; $i -lt 60 -and (Get-Process acidrain -ErrorAction SilentlyContinue); $i++) { Start-Sleep 1 }
}

if ($Uninstall) {
    if ($Ryzen) { & (Join-Path $PSScriptRoot 'tools\Manage-Ryzen.ps1') -Action Remove }
    if (Test-Path $exe) {
        Invoke-AcidrainOption '--undo'
        Invoke-AcidrainOption '--no-autostart'
        Stop-Acidrain
        Remove-Item $exe
        Remove-Item (Join-Path $to 'fonts') -Recurse
    }
    Write-Output "Removed. Your settings, history and plates are still in $to."
    return
}

# From a release, acidrain.exe is beside this script. From source, it is built first.
$new = Join-Path $PSScriptRoot 'acidrain.exe'
if (-not (Test-Path $new)) {
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { throw 'acidrain.exe is not here and Rust is not installed. Download a release, or install Rust from https://rustup.rs.' }
    Push-Location $PSScriptRoot
    try { cargo build --release --locked; if ($LASTEXITCODE) { throw 'The build failed.' } } finally { Pop-Location }
    $new = Join-Path $PSScriptRoot 'target\release\acidrain.exe'
}
New-Item -ItemType Directory -Force $to | Out-Null
Stop-Acidrain
Copy-Item $new $exe -Force
Copy-Item (Join-Path $PSScriptRoot 'rates') $to -Recurse -Force
Copy-Item (Join-Path $PSScriptRoot 'fonts') $to -Recurse -Force
# Plates you have already, painted by you or not, stay as they are.
if (-not (Test-Path (Join-Path $to 'plates'))) { Copy-Item (Join-Path $PSScriptRoot 'plates') $to -Recurse }
if ($Autostart -or $Ryzen) { Invoke-AcidrainOption '--autostart' }
if ($Style) { Invoke-AcidrainOption '--style' }
Start-Process $exe -WindowStyle Hidden
if ($Ryzen) { & (Join-Path $PSScriptRoot 'tools\Manage-Ryzen.ps1') -Action Install }
Write-Output "acidrain is running from $to. Settings: $to\config.json"
