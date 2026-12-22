# Downloads the FFmpeg shared build (headers, import libs, DLLs, ffmpeg.exe) used to build and run Clutch.
# Pinned to a dated month-end build: the builder's "latest" release drops old FFmpeg versions.
param(
    [string]$Release = "autobuild-2026-10-31-12-59",
    [string]$Name = "ffmpeg-n9.0.2-39-g7adfbe40dc-win64-gpl-shared-9.0",
    [string]$Sha256 = "1d9823c35c7a7e2f54d1438cf61030d6efabe3278de01c191309d1e828bb74df"
)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$dest = Join-Path $root "third_party\ffmpeg"
if (Test-Path (Join-Path $dest "include\libavcodec\avcodec.h")) { Write-Host "FFmpeg already present at $dest"; exit 0 }
$url = "https://github.com/BtbN/FFmpeg-Builds/releases/download/$Release/$Name.zip"
$tmp = Join-Path $env:TEMP "$Name.zip"
Write-Host "Downloading $url"
$ProgressPreference = "SilentlyContinue"
Invoke-WebRequest -Uri $url -OutFile $tmp
if ((Get-FileHash $tmp -Algorithm SHA256).Hash -ne $Sha256) { Remove-Item $tmp; throw "FFmpeg download does not match its expected checksum" }
$extract = Join-Path $env:TEMP "clutch-ffmpeg-extract"
if (Test-Path $extract) { Remove-Item -Recurse -Force $extract }
Expand-Archive -Path $tmp -DestinationPath $extract
New-Item -ItemType Directory -Force (Split-Path $dest) | Out-Null
if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
Move-Item (Join-Path $extract $Name) $dest
Remove-Item $tmp
Write-Host "FFmpeg installed to $dest"
