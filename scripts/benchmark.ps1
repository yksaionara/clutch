# Clutch resource + game-impact benchmark.
#
# Drives a running Clutch through its local API and measures, per state:
#   CPU % (of all cores), RAM (working set / private), disk writes, GPU encoder and 3D load.
# Game impact is measured with clutch-bench.exe, a synthetic uncapped D3D11 renderer
# (see crates/bench), comparing FPS / 1% lows / spikes with recording off vs on.
#
# Usage: powershell -ExecutionPolicy Bypass -File scripts\benchmark.ps1 [-Seconds 20] [-Iterations 560] [-Out docs\benchmark-results.json]
param([int]$Seconds = 20, [int]$Iterations = 560, [string]$Out = "", [switch]$SkipGame)
$ErrorActionPreference = "Continue"
$root = Split-Path -Parent $PSScriptRoot

Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class Io {
  [StructLayout(LayoutKind.Sequential)] public struct C { public ulong R, W, O, RB, WB, OB; }
  [DllImport("kernel32.dll")] public static extern bool GetProcessIoCounters(IntPtr h, out C c);
  public static ulong WriteBytes(IntPtr h) { C c; return GetProcessIoCounters(h, out c) ? c.WB : 0; }
}
"@

function Get-Service-Info {
    $candidates = @("$env:APPDATA\Clutch\service.json", (Join-Path $root "target\release\data\service.json"))
    foreach ($c in $candidates) { if (Test-Path $c) { return Get-Content $c -Raw | ConvertFrom-Json } }
    throw "Clutch is not running"
}
$svc = Get-Service-Info
$api = "http://127.0.0.1:$($svc.port)"
$hdr = @{ Authorization = "Bearer $($svc.token)" }
function Api($method, $path, $body = $null) {
    $args = @{ Method = $method; Uri = "$api$path"; Headers = $hdr; ContentType = "application/json"; UseBasicParsing = $true }
    if ($body -ne $null) { $args.Body = ($body | ConvertTo-Json -Depth 8 -Compress) }
    try { return Invoke-RestMethod @args } catch { Write-Warning "$path : $_"; return $null }
}

$cores = [Environment]::ProcessorCount
$smi = (Get-Command nvidia-smi -ErrorAction SilentlyContinue).Source

# "clutch-ui" also includes the WebView2 processes it owns (and only those: other apps such as
# Widgets or Search also use WebView2 and must not be counted).
function Get-Procs([string[]]$names) {
    $list = @()
    foreach ($n in $names) {
        if ($n -eq "clutch-ui") {
            $ui = @(Get-Process clutch-ui -ErrorAction SilentlyContinue)
            $list += $ui
            if ($ui.Count) {
                $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name
                $ids = [System.Collections.Generic.HashSet[int]]::new()
                foreach ($u in $ui) { [void]$ids.Add($u.Id) }
                do {
                    $added = $false
                    foreach ($p in $all) { if ($ids.Contains([int]$p.ParentProcessId) -and $ids.Add([int]$p.ProcessId)) { $added = $true } }
                } while ($added)
                foreach ($u in $ui) { [void]$ids.Remove($u.Id) }
                $list += @($ids | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue })
            }
        } else {
            $list += @(Get-Process -Name $n -ErrorAction SilentlyContinue)
        }
    }
    return $list
}

function Measure-State([string]$name, [int]$secs, [string[]]$procNames, [scriptblock]$during = $null) {
    $procs = @(Get-Procs $procNames)
    if ($procs.Count -eq 0) { Write-Warning "no processes for $name"; return $null }
    $cpu0 = ($procs | ForEach-Object { $_.TotalProcessorTime.TotalSeconds } | Measure-Object -Sum).Sum
    $io0 = ($procs | ForEach-Object { [Io]::WriteBytes($_.Handle) } | Measure-Object -Sum).Sum
    $ws = New-Object System.Collections.Generic.List[double]
    $priv = New-Object System.Collections.Generic.List[double]
    $enc = New-Object System.Collections.Generic.List[double]
    $gpu = New-Object System.Collections.Generic.List[double]
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $job = $null
    if ($during) { $job = Start-Job -ScriptBlock $during }
    while ($sw.Elapsed.TotalSeconds -lt $secs) {
        $p = @(Get-Procs $procNames)
        $ws.Add((($p | Measure-Object WorkingSet64 -Sum).Sum) / 1MB)
        $priv.Add((($p | Measure-Object PrivateMemorySize64 -Sum).Sum) / 1MB)
        if ($smi) {
            $line = & $smi --query-gpu=utilization.encoder,utilization.gpu --format=csv,noheader,nounits 2>$null
            if ($line) { $parts = $line.Split(","); $enc.Add([double]$parts[0]); $gpu.Add([double]$parts[1]) }
        }
        Start-Sleep -Milliseconds 1000
    }
    $elapsed = $sw.Elapsed.TotalSeconds
    $procs = @(Get-Procs $procNames)
    $cpu1 = ($procs | ForEach-Object { $_.TotalProcessorTime.TotalSeconds } | Measure-Object -Sum).Sum
    $io1 = ($procs | ForEach-Object { [Io]::WriteBytes($_.Handle) } | Measure-Object -Sum).Sum
    $gameResult = $null
    if ($job) { $gameResult = Receive-Job -Wait -AutoRemoveJob $job }
    $r = [ordered]@{
        state = $name
        processes = ($procNames -join ",")
        cpu_pct_all_cores = [math]::Round(($cpu1 - $cpu0) / $elapsed / $cores * 100, 2)
        cpu_pct_one_core = [math]::Round(($cpu1 - $cpu0) / $elapsed * 100, 1)
        ram_ws_avg_mb = [math]::Round(($ws | Measure-Object -Average).Average, 1)
        ram_ws_max_mb = [math]::Round(($ws | Measure-Object -Maximum).Maximum, 1)
        ram_private_avg_mb = [math]::Round(($priv | Measure-Object -Average).Average, 1)
        disk_write_mb_s = [math]::Round(([double]$io1 - [double]$io0) / 1MB / $elapsed, 2)
        gpu_encoder_pct_avg = if ($enc.Count) { [math]::Round(($enc | Measure-Object -Average).Average, 1) } else { $null }
        gpu_3d_pct_avg = if ($gpu.Count) { [math]::Round(($gpu | Measure-Object -Average).Average, 1) } else { $null }
    }
    if ($gameResult) { $r.game = $gameResult | ConvertFrom-Json }
    Write-Host ("{0,-42} CPU {1,6}%  RAM {2,6} MB  disk {3,5} MB/s  ENC {4,4}%  GPU {5,4}%" -f $name, $r.cpu_pct_all_cores, $r.ram_ws_avg_mb, $r.disk_write_mb_s, $r.gpu_encoder_pct_avg, $r.gpu_3d_pct_avg)
    return [pscustomobject]$r
}

$bench = Join-Path $root "target\release\clutch-bench.exe"
$benchCmd = [scriptblock]::Create("& '$bench' $Seconds $Iterations")
$results = @()
$status = Api GET "/api/status"
Write-Host "Clutch $($status.version) | $($status.recorder.info.encoder) $($status.recorder.info.width)x$($status.recorder.info.height)@$($status.recorder.info.fps) | GPU: $($status.recorder.info.gpu) | cores: $cores" -ForegroundColor Cyan

# Startup time: quit and relaunch, time until the recorder is running.
$exe = (Get-Process clutch -ErrorAction SilentlyContinue | Select-Object -First 1).Path
if ($exe) {
    Api POST "/api/quit" | Out-Null
    Start-Sleep 3
    $sw = [Diagnostics.Stopwatch]::StartNew()
    Start-Process $exe -ArgumentList "--background"
    $ready = $false
    while ($sw.Elapsed.TotalSeconds -lt 20 -and -not $ready) {
        Start-Sleep -Milliseconds 50
        try { $svc = Get-Service-Info; $api = "http://127.0.0.1:$($svc.port)"; $hdr = @{ Authorization = "Bearer $($svc.token)" }; $s = Invoke-RestMethod -Uri "$api/api/status" -Headers $hdr -TimeoutSec 1; if ($s.recorder) { $ready = $true } } catch {}
    }
    $startup = [math]::Round($sw.Elapsed.TotalMilliseconds)
    Write-Host "startup to recording: $startup ms"
    Get-Process clutch-ui -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep 3
}

# 1. Recorder paused (app running, no capture)
Api POST "/api/pause" @{ paused = $true } | Out-Null; Start-Sleep 3
$results += Measure-State "1. Running, recorder paused (idle tray)" 15 @("clutch")
if (-not $SkipGame) { $results += Measure-State "3a. Game, Clutch paused (baseline)" ($Seconds + 4) @("clutch") $benchCmd }

# 2. Replay buffer active on idle desktop
Api POST "/api/pause" @{ paused = $false } | Out-Null; Start-Sleep 5
$results += Measure-State "2. Replay buffer, idle desktop" 20 @("clutch")

if (-not $SkipGame) {
    # 3. Replay buffer active while the synthetic game runs
    $results += Measure-State "3b. Game + replay buffer" ($Seconds + 4) @("clutch") $benchCmd
    # 4. Saving replays while gaming (one save every 5 s)
    $saver = [scriptblock]::Create("Start-Sleep 4; for (`$i=0; `$i -lt $([math]::Floor($Seconds / 5)); `$i++) { try { Invoke-RestMethod -Method Post -Uri '$api/api/replay/save' -Headers @{Authorization='Bearer $($svc.token)'} -ContentType 'application/json' -Body '{`"seconds`":30}' | Out-Null } catch {}; Start-Sleep 5 }")
    $saveJob = Start-Job -ScriptBlock $saver
    $results += Measure-State "4. Game + saving a replay every 5 s" ($Seconds + 4) @("clutch") $benchCmd
    Receive-Job -Wait -AutoRemoveJob $saveJob | Out-Null
    # 5. Full session recording while gaming
    Api POST "/api/recording/start" | Out-Null; Start-Sleep 2
    $results += Measure-State "5. Game + full session recording" ($Seconds + 4) @("clutch") $benchCmd
    Api POST "/api/recording/stop" | Out-Null; Start-Sleep 3
}

# 6. UI open (library)
Api POST "/api/ui/open" | Out-Null; Start-Sleep 6
$results += Measure-State "6. UI open (library), separate process" 10 @("clutch-ui")
Get-Process clutch-ui -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 2
$results += Measure-State "6b. After closing the UI (recorder only)" 8 @("clutch")

# Medal comparison on the same machine (read-only), if it is installed and running.
$medal = @(Get-Process | Where-Object { $_.ProcessName -match '^Medal' })
if ($medal.Count) {
    $results += Measure-State "Medal (same machine, for comparison)" 10 ($medal | Select-Object -ExpandProperty ProcessName -Unique)
}

$report = [ordered]@{
    date = (Get-Date).ToString("s")
    clutch_version = $status.version
    machine = @{ cpu = (Get-CimInstance Win32_Processor).Name; gpu = $status.recorder.info.gpu; cores = $cores; os_build = $status.os_build }
    recording = $status.recorder.info
    startup_ms = $startup
    bench = @{ seconds = $Seconds; shader_iterations = $Iterations; note = "Synthetic uncapped D3D11 renderer (crates/bench), not a real game." }
    results = $results
}
if (-not $Out) { $Out = Join-Path $root "docs\benchmark-results.json" }
$report | ConvertTo-Json -Depth 8 | Set-Content -Path $Out -Encoding utf8
Write-Host "Saved $Out" -ForegroundColor Green
