# Downloads the FFmpeg shared build (headers, import libs, DLLs, ffmpeg.exe) used to build and run Clutch.
param([string]$Version = "9.0")
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$dest = Join-Path $root "third_party\ffmpeg"
if (Test-Path (Join-Path $dest "include\libavcodec\avcodec.h")) { Write-Host "FFmpeg already present at $dest"; exit 0 }
$name = "ffmpeg-n$Version-latest-win64-gpl-shared-$Version"
$url = "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/$name.zip"
$tmp = Join-Path $env:TEMP "$name.zip"
Write-Host "Downloading $url"
$ProgressPreference = "SilentlyContinue"
Invoke-WebRequest -Uri $url -OutFile $tmp
$extract = Join-Path $env:TEMP "clutch-ffmpeg-extract"
if (Test-Path $extract) { Remove-Item -Recurse -Force $extract }
Expand-Archive -Path $tmp -DestinationPath $extract
New-Item -ItemType Directory -Force (Split-Path $dest) | Out-Null
if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
Move-Item (Join-Path $extract $name) $dest
Remove-Item $tmp
Write-Host "FFmpeg installed to $dest"
