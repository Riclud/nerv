# nerv for Windows: downloads the release archive and puts nerv on the user PATH.
$ErrorActionPreference = "Stop"

$repo = if ($env:NERV_REPO) { $env:NERV_REPO } else { "Riclud/nerv" }
$nervHome = if ($env:NERV_HOME) { $env:NERV_HOME } else { Join-Path $env:LOCALAPPDATA "nerv" }
$asset = "nerv-windows-x64.zip"
$url = "https://github.com/$repo/releases/latest/download/$asset"
$tmp = Join-Path $env:TEMP ("nerv-" + [guid]::NewGuid().ToString("N"))

New-Item -ItemType Directory -Force -Path $tmp, (Join-Path $nervHome "bin") | Out-Null

Write-Host "nerv: downloading $asset"
Invoke-WebRequest -Uri $url -OutFile (Join-Path $tmp $asset)

Expand-Archive -Path (Join-Path $tmp $asset) -DestinationPath (Join-Path $nervHome "bin") -Force
Remove-Item -Recurse -Force $tmp

$bin = Join-Path $nervHome "bin"
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
if (($userPath -split ";") -notcontains $bin) {
    [Environment]::SetEnvironmentVariable("Path", "$userPath;$bin", "User")
    Write-Host "  added $bin to the user PATH (open a new terminal)"
}

Write-Host "nerv: installed to $(Join-Path $bin 'nerv.exe')"
