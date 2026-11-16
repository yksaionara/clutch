# A/B test: synthetic game FPS with the replay buffer running at different GPU priorities.
param([int]$Seconds = 20, [int]$Iterations = 560, [int]$Rounds = 2)
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root "target\release\clutch.exe"
$bench = Join-Path $root "target\release\clutch-bench.exe"
$svcFile = Join-Path $root "target\release\data\service.json"

function Stop-Clutch {
    if (Test-Path $svcFile) {
        $s = Get-Content $svcFile -Raw | ConvertFrom-Json
        try { Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:$($s.port)/api/quit" -Headers @{ Authorization = "Bearer $($s.token)" } | Out-Null } catch {}
    }
    Start-Sleep 3
    Get-Process clutch, clutch-ui -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
}
function Start-Clutch([int]$prio, [bool]$paused) {
    $env:CLUTCH_GPU_PRIORITY = "$prio"
    Start-Process $exe -ArgumentList "--background"
    Start-Sleep 5
    Get-Process clutch-ui -ErrorAction SilentlyContinue | Stop-Process -Force
    $s = Get-Content $svcFile -Raw | ConvertFrom-Json
    Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:$($s.port)/api/pause" -Headers @{ Authorization = "Bearer $($s.token)" } -ContentType "application/json" -Body (@{ paused = $paused } | ConvertTo-Json) | Out-Null
    Start-Sleep 4
}

Stop-Clutch
$rows = @()
for ($r = 1; $r -le $Rounds; $r++) {
    foreach ($case in @(@{ n = "baseline (paused)"; p = 0; paused = $true }, @{ n = "replay, GPU priority 0"; p = 0; paused = $false }, @{ n = "replay, GPU priority -7"; p = -7; paused = $false })) {
        Start-Clutch $case.p $case.paused
        $g = & $bench $Seconds $Iterations | ConvertFrom-Json
        $rows += [pscustomobject]@{ round = $r; case = $case.n; avg_fps = $g.avg_fps; low1 = $g.low_1pct_fps; low01 = $g.low_01pct_fps; max_ms = $g.max_frametime_ms; spikes2x = $g.spikes_over_2x_avg }
        Write-Host ("round {0}  {1,-26} avg {2,6}  1% {3,6}  0.1% {4,6}  max {5,5} ms" -f $r, $case.n, $g.avg_fps, $g.low_1pct_fps, $g.low_01pct_fps, $g.max_frametime_ms)
        Stop-Clutch
    }
}
$rows | Group-Object case | ForEach-Object {
    [pscustomobject]@{ case = $_.Name; avg_fps = [math]::Round(($_.Group | Measure-Object avg_fps -Average).Average, 1); low_1pct = [math]::Round(($_.Group | Measure-Object low1 -Average).Average, 1); low_01pct = [math]::Round(($_.Group | Measure-Object low01 -Average).Average, 1) }
} | Format-Table -AutoSize
