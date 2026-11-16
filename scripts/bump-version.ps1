# Sets the Clutch version everywhere it appears.  Usage: scripts\bump-version.ps1 0.2.0
param([Parameter(Mandatory = $true)][string]$Version)
$ErrorActionPreference = "Stop"
if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "version must look like 1.2.3" }
$root = Split-Path -Parent $PSScriptRoot
$parts = $Version.Split(".")
$comma = "$($parts[0]),$($parts[1]),$($parts[2]),0"

function Edit-File($rel, [scriptblock]$fn) {
    $p = Join-Path $root $rel
    $t = [IO.File]::ReadAllText($p)
    $n = & $fn $t
    if ($n -ne $t) { [IO.File]::WriteAllText($p, $n); Write-Host "updated $rel" }
}

Edit-File "Cargo.toml" { param($t) $t -replace '(?m)^(version\s*=\s*)"[^"]+"', "`$1`"$Version`"" }
Edit-File "ui\package.json" { param($t) $t -replace '"version":\s*"[^"]+"', "`"version`": `"$Version`"" }
Edit-File "ui\src-tauri\tauri.conf.json" { param($t) $t -replace '"version":\s*"[^"]+"', "`"version`": `"$Version`"" }
Edit-File "crates\service\assets\clutch.rc" { param($t) ($t -replace '(FILEVERSION|PRODUCTVERSION) [\d,]+', "`$1 $comma") -replace '"(FileVersion|ProductVersion)", "[^"]+"', "`"`$1`", `"$Version`"" }
Edit-File "crates\service\assets\clutch.manifest" { param($t) $t -replace 'name="Clutch.Recorder" version="[^"]+"', "name=`"Clutch.Recorder`" version=`"$Version.0`"" }
Write-Host "Version set to $Version. Commit, then: git tag v$Version; git push --tags"
