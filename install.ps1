# nerv for Windows: downloads the release archive and puts nerv on the user PATH.
$ErrorActionPreference = "Stop"

$Repo = if ($env:NERV_REPO) { $env:NERV_REPO } else { "Riclud/nerv" }
$NervHome = if ($env:NERV_HOME) { $env:NERV_HOME } else { Join-Path $env:LOCALAPPDATA "nerv" }
$asset = "nerv-windows-x64.zip"
$url = "https://github.com/$Repo/releases/latest/download/$asset"
$tmp = Join-Path $env:TEMP ("nerv-" + [guid]::NewGuid().ToString("N"))

function Write-Step([string]$text) {
    Write-Host "-> " -ForegroundColor Cyan -NoNewline
    Write-Host $text
}

function Write-Ok([string]$text) {
    Write-Host "ok " -ForegroundColor Green -NoNewline
    Write-Host $text
}

Write-Host ""
Write-Host "  nerv" -ForegroundColor White -NoNewline
Write-Host "  small JavaScript and TypeScript runtime in Rust" -ForegroundColor DarkGray
Write-Host ""

try {
    New-Item -ItemType Directory -Force -Path $tmp, (Join-Path $NervHome "bin") | Out-Null

    Write-Step "platform: windows-x64"
    Write-Step "downloading $asset"

    $archive = Join-Path $tmp $asset
    Invoke-WebRequest -Uri $url -OutFile $archive

    Expand-Archive -Path $archive -DestinationPath (Join-Path $NervHome "bin") -Force

    $bin = Join-Path $NervHome "bin"
    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (($userPath -split ";") -notcontains $bin) {
        [Environment]::SetEnvironmentVariable("Path", "$userPath;$bin", "User")
        Write-Host "  added $bin to the user PATH; open a new terminal to use it" -ForegroundColor Yellow
    }

    Write-Ok "installed nerv (windows-x64)"
    Write-Host ""
    Write-Host "  binary   $(Join-Path $bin 'nerv.exe')"
    Write-Host ""
    Write-Host "  Try it:  " -NoNewline
    Write-Host "nerv run hello.ts" -ForegroundColor Cyan
    Write-Host ""
}
finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
