# Builds a complete Clutch release:
#   dist/Clutch-Setup-<version>.exe          (installer, per-user, no admin)
#   dist/Clutch-<version>-portable.zip       (unzip and run; data stays in the folder)
#   *.sha256                                 (checksums used by the in-app updater)
#
# Usage:  powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1 [-SkipUi]
param([switch]$SkipUi)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$version = (Select-String -Path "Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
Write-Host "== Building Clutch $version" -ForegroundColor Cyan

# 1. FFmpeg (headers + import libs for linking, DLLs + ffmpeg.exe for runtime)
& powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot "fetch-ffmpeg.ps1")
if ($LASTEXITCODE -ne 0) { throw "fetch-ffmpeg failed" }

# 2. Window UI (Svelte + Tauri)
if (-not $SkipUi) {
    Push-Location ui
    if (-not (Test-Path node_modules)) { npm ci; if ($LASTEXITCODE -ne 0) { throw "npm ci failed" } }
    npx tauri build --no-bundle
    if ($LASTEXITCODE -ne 0) { throw "UI build failed" }
    Pop-Location
}

# 3. Recorder service
cargo build --release -p clutch
if ($LASTEXITCODE -ne 0) { throw "service build failed" }

# 4. Stage files
$dist = Join-Path $root "dist"
$stage = Join-Path $dist "stage"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force $stage | Out-Null
$ff = Join-Path $root "third_party\ffmpeg"
Copy-Item "target\release\clutch.exe", "target\release\clutch-ui.exe" $stage
Get-ChildItem (Join-Path $ff "bin") -Filter *.dll | Copy-Item -Destination $stage
Copy-Item (Join-Path $ff "bin\ffmpeg.exe"), (Join-Path $ff "bin\ffprobe.exe") $stage
New-Item -ItemType Directory -Force (Join-Path $stage "licenses") | Out-Null
Copy-Item "LICENSE" (Join-Path $stage "licenses\Clutch-LICENSE.txt")
Copy-Item (Join-Path $ff "LICENSE.txt") (Join-Path $stage "licenses\FFmpeg-LICENSE.txt")
Copy-Item "docs\THIRD_PARTY.md" (Join-Path $stage "licenses\THIRD_PARTY.md")

# 5. Installer
$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw "Inno Setup 6 not found (winget install JRSoftware.InnoSetup)" }
& $iscc "/DAppVersion=$version" "/DStageDir=$stage" "/DOutputDir=$dist" "installer\clutch.iss" | Out-Host
if ($LASTEXITCODE -ne 0) { throw "installer build failed" }

# 6. Portable zip
$portable = Join-Path $dist "Clutch-$version-portable.zip"
if (Test-Path $portable) { Remove-Item $portable }
Set-Content -Path (Join-Path $stage "portable") -Value "Delete this file to store data in %APPDATA% instead of next to clutch.exe."
Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $portable -CompressionLevel Optimal
Remove-Item (Join-Path $stage "portable")

# 7. Checksums
foreach ($f in @("Clutch-Setup-$version.exe", "Clutch-$version-portable.zip")) {
    $p = Join-Path $dist $f
    $h = (Get-FileHash $p -Algorithm SHA256).Hash.ToLower()
    Set-Content -Path "$p.sha256" -Value "$h  $f" -NoNewline -Encoding ascii
    "{0,-38} {1,8:N1} MB  {2}" -f $f, ((Get-Item $p).Length / 1MB), $h
}
Write-Host "== Done: $dist" -ForegroundColor Green
