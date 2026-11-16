# Hardware test: per-application audio isolation.
# Plays 440 Hz from tone_a.exe and 1000 Hz from tone_b.exe, records only tone_a on the "Game"
# stem (stream 2) and all desktop audio on the "Other" stem (stream 5), then measures how much
# of each frequency ended up in each stem.
$ErrorActionPreference = "Continue"
$root = Split-Path -Parent $PSScriptRoot
$ff = Join-Path $root "third_party\ffmpeg\bin"
$work = Join-Path $env:TEMP "clutch-audio-test"
New-Item -ItemType Directory -Force $work | Out-Null
Copy-Item (Join-Path $ff "ffplay.exe") (Join-Path $work "tone_a.exe") -Force
Copy-Item (Join-Path $ff "ffplay.exe") (Join-Path $work "tone_b.exe") -Force
$env:PATH = "$ff;$env:PATH"
$clip = Join-Path $work "isolation.mp4"
$toneArgs = { param($f) @("-hide_banner","-loglevel","quiet","-nodisp","-autoexit","-volume","8","-f","lavfi","sine=frequency=${f}:duration=14:sample_rate=48000") }
$a = Start-Process -PassThru -WindowStyle Hidden (Join-Path $work "tone_a.exe") -ArgumentList (& $toneArgs 440)
$b = Start-Process -PassThru -WindowStyle Hidden (Join-Path $work "tone_b.exe") -ArgumentList (& $toneArgs 1000)
Start-Sleep -Milliseconds 800
cargo run -q -p clutch-engine --release --example audio_isolation -- $clip
$code = $LASTEXITCODE
Stop-Process -Id $a.Id,$b.Id -ErrorAction SilentlyContinue
if ($code -ne 0) { Write-Host "recording failed"; exit 1 }

function Get-BandLevel([int]$stream, [int]$freq) {
    $ffexe = Join-Path $ff "ffmpeg.exe"
    $out = cmd /c "`"$ffexe`" -hide_banner -nostats -i `"$clip`" -map 0:$stream -af bandpass=f=${freq}:width_type=h:w=40,bandpass=f=${freq}:width_type=h:w=40,bandpass=f=${freq}:width_type=h:w=40,astats=metadata=0:reset=0 -f null - 2>&1"
    $line = $out | Select-String "RMS level dB" | Select-Object -Last 1
    if (-not $line) { return -200.0 }
    $v = ($line.ToString() -split ":")[-1].Trim()
    if ($v -eq "-inf") { return -200.0 }
    return [double]$v
}

$results = @()
foreach ($s in @(@{n="Game stem (tone_a only)"; i=2}, @{n="Other stem (all desktop)"; i=5})) {
    $a = Get-BandLevel $s.i 440
    $b = Get-BandLevel $s.i 1000
    $results += [pscustomobject]@{ Track = $s.n; "440Hz dB (app A)" = $a; "1000Hz dB (app B)" = $b }
}
$results | Format-Table -AutoSize
$game = $results[0]; $other = $results[1]
$ok = ($game."440Hz dB (app A)" -gt -60) -and (($game."440Hz dB (app A)" - $game."1000Hz dB (app B)") -gt 30) -and ($other."1000Hz dB (app B)" -gt -60)
if ($ok) { Write-Host "PASS: app A captured in isolation, app B excluded from its track but present in desktop audio" -ForegroundColor Green; exit 0 }
Write-Host "FAIL: isolation check did not meet thresholds" -ForegroundColor Red; exit 1

