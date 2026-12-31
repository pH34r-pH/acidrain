# One-time interactive setup. The scheduled action runs only a protected native EXE.
[CmdletBinding()]
param(
    [ValidateSet('Install','Remove','Status')][string]$Action = 'Status',
    [string]$ExpectedUser,
    [string]$ExpectedHash
)
$ErrorActionPreference = 'Stop'
$me = [Security.Principal.WindowsIdentity]::GetCurrent()
$sid = $me.User.Value
if ($ExpectedUser -and $ExpectedUser -ne $sid) { throw 'Approve with the same desktop account.' }
$name = "AcidRain Ryzen - $($me.Name.Split('\')[-1])"
$dir = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) "AcidRain-Ryzen-$sid"
$exe = Join-Path $dir 'acidrain-ryzen.exe'
$source = Join-Path $PSScriptRoot '..\acidrain-ryzen.exe'
if (!(Test-Path -LiteralPath $source)) { $source = Join-Path $PSScriptRoot '..\target\release\acidrain-ryzen.exe' }
if ($Action -eq 'Status') {
    $task = Get-ScheduledTask -TaskPath '\' -TaskName $name -ErrorAction SilentlyContinue
    $sensor = Get-Item -LiteralPath 'HKCU:\Software\AcidRain' -ErrorAction SilentlyContinue
    $sample = $null
    if ($sensor) { $sample = $sensor.GetValue('Ryzen') }
    $fresh = $false
    if ($sample -is [byte[]] -and $sample.Length -eq 24) {
        $age = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() / 1000.0 - [BitConverter]::ToDouble($sample,0)
        $temp = [BitConverter]::ToDouble($sample,8)
        $fresh = $age -ge 0 -and $age -le 15 -and $temp -ge 1 -and $temp -le 130
    }
    [pscustomobject]@{Task=$name; State=$(if ($task) {$task.State} else {'Absent'}); Fresh=$fresh
        Reader=$(if ($sensor -and $task.State -eq 'Running') { $sensor.GetValue('RyzenStatus') })
        CpuC=$(if ($fresh) {$temp})
        PackageW=$(if ($fresh -and [BitConverter]::ToDouble($sample,16) -ge 0.1 -and [BitConverter]::ToDouble($sample,16) -le 2000) {[BitConverter]::ToDouble($sample,16)})}
    return
}
if ($Action -eq 'Install') {
    if (!(Test-Path -LiteralPath $source -PathType Leaf)) {throw 'Build acidrain-ryzen.exe before installing.'}
    $hash = (Get-FileHash -LiteralPath $source).Hash
    if ($ExpectedHash -and $hash -ne $ExpectedHash) {throw 'Build changed during setup.'}
    if (!(Test-Path -LiteralPath (Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'AMD\RyzenMasterSDK\AMDRyzenMasterCLI\bin-prebuilt\AMDRyzenMasterCLI.exe'))) {throw 'AMD Ryzen Master SDK CLI not found.'}
    if (!(Get-CimInstance Win32_SystemDriver -Filter "Name LIKE 'AMDRyzenMasterDriver%'")) {throw 'AMD Ryzen Master driver is not installed.'}
}
if (!([Security.Principal.WindowsPrincipal]::new($me)).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    $params = "-NoProfile -NonInteractive -ExecutionPolicy RemoteSigned -File ""$PSCommandPath"" -Action $Action -ExpectedUser $sid"
    if ($Action -eq 'Install') { $params += " -ExpectedHash $hash" }
    $ps = Join-Path ([Environment]::SystemDirectory) 'WindowsPowerShell\v1.0\powershell.exe'
    $p = Start-Process $ps -Verb RunAs -WindowStyle Hidden -ArgumentList $params -Wait -PassThru
    if ($p.ExitCode) {throw "Elevated setup failed ($($p.ExitCode)). Run this script from an administrator PowerShell for details."}
    return
}
$prior = Get-ScheduledTask -TaskPath '\' -TaskName $name -ErrorAction SilentlyContinue
if ($prior -and ($prior.Actions.Count -ne 1 -or $prior.Actions[0].Execute -ne $exe)) {throw 'Task name already in use.'}
if (Test-Path -LiteralPath $dir) {
    $item = Get-Item -LiteralPath $dir -Force
    if (!$item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {throw 'Unexpected install directory.'}
}
if ($prior) {
    Stop-ScheduledTask -InputObject $prior
    for ($n=0; $n -lt 30 -and (Get-ScheduledTask -TaskPath '\' -TaskName $name).State -eq 'Running'; $n++) {Start-Sleep -Milliseconds 200}
}
if ($Action -eq 'Remove') {
    if ($prior) {Unregister-ScheduledTask -InputObject $prior -Confirm:$false}
    if (Test-Path -LiteralPath $exe) {Remove-Item -LiteralPath $exe}
    if (Test-Path -LiteralPath $dir) {[IO.Directory]::Delete($dir,$false)}
    Remove-ItemProperty -LiteralPath 'HKCU:\Software\AcidRain' -Name Ryzen,RyzenStatus -ErrorAction SilentlyContinue
    return
}
if (!(Test-Path -LiteralPath $dir)) {New-Item -ItemType Directory -Path $dir | Out-Null}
$dest = Join-Path $dir ([guid]::NewGuid().ToString('N') + '.exe')
try {
    [IO.File]::Copy($source,$dest,$false)
    if ((Get-FileHash -LiteralPath $dest).Hash -ne $hash) {throw 'Unexpected helper hash.'}
    # Windows PowerShell converts $null to an empty backup path. Replace needs a null string.
    if (Test-Path -LiteralPath $exe) {[IO.File]::Replace($dest,$exe,[NullString]::Value)} else {[IO.File]::Move($dest,$exe)}
} catch {
    if ($prior -and (Test-Path -LiteralPath $exe)) { Start-ScheduledTask -InputObject $prior }
    throw
} finally {
    if (Test-Path -LiteralPath $dest) {Remove-Item -LiteralPath $dest}
}
$launch = New-ScheduledTaskAction -Execute $exe -WorkingDirectory $dir
$trigger = New-ScheduledTaskTrigger -AtLogOn -User $me.Name
$who = New-ScheduledTaskPrincipal -UserId $me.Name -LogonType Interactive -RunLevel Highest
$settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries
Register-ScheduledTask -TaskPath '\' -TaskName $name -Description 'Read Ryzen Master CPU sensors while AcidRain is running.' -Action $launch -Trigger $trigger -Principal $who -Settings $settings -Force | Out-Null
Start-ScheduledTask -TaskPath '\' -TaskName $name
