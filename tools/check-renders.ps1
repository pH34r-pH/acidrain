# Run against the release executable with fonts and plates already in the profile.
$ErrorActionPreference = 'Stop'
$exe = Join-Path $PSScriptRoot '../target/release/acidrain.exe'
$root = Join-Path ([System.IO.Path]::GetTempPath()) ("acidrain-" + [guid]::NewGuid().ToString('N'))
function Test-SceneRender([string]$name, [switch]$Bare) {
    $dir = Join-Path $root $name
    $arguments = @('--shot', ('"' + $dir + '"'), '--demo', '--pair', '--at', '2026-12-15T10:00:00-08:00')
    if ($name -eq 'netrunner') { $arguments += '--layout', 'netrunner' }
    if ($Bare) { $arguments += '--bare' }
    $p = Start-Process -FilePath $exe -ArgumentList $arguments -WindowStyle Hidden -Wait -PassThru
    if ($p.ExitCode) { throw "$name failed to render (exit $($p.ExitCode))" }
    $files = if ($Bare) { 'block-0', 'block-1' } else { 'wall-0', 'wall-1', 'wall-0-live', 'wall-1-live' }
    foreach ($file in $files) {
        $path = Join-Path $dir "$file.bmp"
        $image = Get-Item -LiteralPath $path
        if ($image.Length -ne (54 + 2560*1440*4)) { throw "Wrong BMP size for $path" }
        $reader = [System.IO.BinaryReader]::new([System.IO.File]::OpenRead($path))
        try {
            if ($reader.ReadUInt16() -ne 0x4D42) { throw "Invalid BMP header for $path" }
            $reader.BaseStream.Position = 18
            if ($reader.ReadInt32() -ne 2560 -or $reader.ReadInt32() -ne -1440) { throw "Wrong dimensions for $path" }
        } finally { $reader.Dispose() }
    }
    Write-Output "Verified $name ($($files.Count) images)"
}
Test-SceneRender 'painted'
Test-SceneRender 'bare' -Bare
Test-SceneRender 'netrunner'
if ((Get-FileHash "$root/painted/wall-1.bmp").Hash -eq (Get-FileHash "$root/netrunner/wall-1.bmp").Hash) {
    throw 'The alternate layout did not render'
}
if ((Get-FileHash "$root/netrunner/wall-0.bmp").Hash -eq (Get-FileHash "$root/netrunner/wall-0-live.bmp").Hash) {
    throw 'The alternate live panel is missing'
}
if ((Get-FileHash "$root/painted/wall-0.bmp").Hash -eq (Get-FileHash "$root/painted/wall-0-live.bmp").Hash) {
    throw 'The live panel is missing'
}
# Remove only the files this test created.
foreach ($name in 'painted', 'bare', 'netrunner') {
    $path = Join-Path $root $name
    Get-ChildItem -LiteralPath $path -Filter '*.bmp' -File | Remove-Item
    [System.IO.Directory]::Delete($path)
}
[System.IO.Directory]::Delete($root)
