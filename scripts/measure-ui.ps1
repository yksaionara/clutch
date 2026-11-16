# Opens the Clutch window through the running recorder and reports the memory of the UI
# process tree (clutch-ui.exe + the WebView2 processes it owns), then closes it.
param([int]$Wait = 8)
$svcFile = @("$env:APPDATA\Clutch\service.json", (Join-Path (Split-Path -Parent $PSScriptRoot) "target\release\data\service.json")) | Where-Object { Test-Path $_ } | Select-Object -First 1
$s = Get-Content $svcFile -Raw | ConvertFrom-Json
Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:$($s.port)/api/ui/open" -Headers @{ Authorization = "Bearer $($s.token)" } | Out-Null
Start-Sleep $Wait
$ui = Get-Process clutch-ui -ErrorAction Stop
$all = @(Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId)
$ids = [System.Collections.Generic.HashSet[int]]::new()
[void]$ids.Add($ui.Id)
do {
    $added = $false
    foreach ($p in $all) { if ($ids.Contains([int]$p.ParentProcessId) -and $ids.Add([int]$p.ProcessId)) { $added = $true } }
} while ($added)
$procs = @($ids | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue })
$procs | Select-Object ProcessName, Id, @{ n = "WS_MB"; e = { [math]::Round($_.WorkingSet64 / 1MB) } }, @{ n = "Private_MB"; e = { [math]::Round($_.PrivateMemorySize64 / 1MB) } } | Format-Table -AutoSize
"UI total: working set {0} MB, private {1} MB, {2} processes" -f [math]::Round(($procs | Measure-Object WorkingSet64 -Sum).Sum / 1MB), [math]::Round(($procs | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB), $procs.Count
$ui | Stop-Process -Force
