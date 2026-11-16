# Benchmarks

All numbers below were **measured**, not estimated, on:

- AMD Ryzen 7 9800X3D (16 threads), NVIDIA GeForce RTX 5070 Ti (driver 621.01), Windows 11 build 26200
- Clutch 0.1.0 release build, installed with the real installer
- Recording: 1080×1920 @ 60 fps (native resolution of the portrait test monitor), H.264 NVENC, Competitive preset, replay buffer 30 s on disk, 5 audio streams (mix + 4 stems)

Raw data: [`benchmarks/run-1-full.json`](benchmarks/run-1-full.json), [`benchmarks/run-2-resources.json`](benchmarks/run-2-resources.json).
Reproduce with `scripts\benchmark.ps1` and `scripts\gpu-priority-ab.ps1`.

> Medal was running (and recording) in the background on the test PC during all runs. It
> shares the GPU encoder and adds noise equally to every state. It is also measured below for
> comparison, read-only.

## Resource usage

| State | CPU (all cores) | RAM (working set) | RAM (private) | Disk writes | GPU encoder* |
|---|---|---|---|---|---|
| 1. Running, capture paused (tray only) | **0.00 %** | **40 MB** | 35 MB | 0 | — |
| 2. Replay buffer on, idle desktop | **0.11 %** | **104 MB** | 164 MB | 0.2 MB/s | +4.5 % |
| 3. Replay buffer on, while gaming | 0.29 % | 113 MB | — | 3.2 MB/s | +4.6 % |
| 4. Gaming + saving a 30 s clip every 5 s | 0.44 % | 116 MB | — | 35 MB/s (clip files) | +4.6 % |
| 5. Gaming + full session recording | 0.28 % | 123 MB | — | 5.2 MB/s | +4.5 % |
| 6. Window open (UI process tree: clutch-ui + WebView2) | 0.01 % | 342 MB | 146 MB | ~0 | — |
| 6b. After closing the window (recorder only) | 0.14 % | 105 MB | 164 MB | 0.2 MB/s | — |
| **Medal** (same PC, 8 processes) | 0.51 % | **1,290 MB** | 1,725 MB | — | — |

\* GPU encoder % is the delta over the paused state (the absolute values include Medal's own encoding).

- **Startup**: 225 ms from launching `clutch.exe` to the replay buffer recording.
- Saving a replay: ~12 ms of muxing for a 10–15 s clip plus a deliberate 220 ms wait so the
  last moments of audio are included. It runs on a background-priority thread.
- Disk writes on an idle desktop are tiny because WGC delivers no new frames when nothing changes
  and repeated frames encode to almost nothing.
- Most of the recorder's memory is the NVIDIA driver's encoder session, D3D11 device and capture
  surfaces. With capture paused, Clutch drops to 40 MB.

Targets from the spec: idle < 100–150 MB ✅ (40 MB paused, 104 MB recording), active recording
< 200–300 MB ✅ (104–123 MB), idle CPU near zero ✅, one background process ✅.

## Game impact (synthetic)

No game could be driven automatically on the test machine, so game impact was measured with
`crates/bench`: an uncapped D3D11 renderer with a heavy full-screen shader in a borderless
fullscreen window (flip-model swap chain, like modern games), tuned to ~386 FPS with the GPU at
~85 % load. Each run is 20 s after a 2 s warm-up. **This is a stress test of GPU contention, not a
real game**, so treat it as an upper bound on the impact of capture and encode.

Full benchmark (single runs):

| State | Avg FPS | 1 % low | 0.1 % low | Max frame time | Frames > 2× avg |
|---|---|---|---|---|---|
| Clutch paused (baseline) | 386.2 | 301.6 | 293.7 | 3.42 ms | 0 |
| Replay buffer | 381.7 | 282.1 | 265.5 | 3.82 ms | 0 |
| Saving a clip every 5 s | 380.2 | 277.6 | 266.0 | 3.84 ms | 0 |
| Full session recording | 378.1 | 285.7 | 277.5 | 3.64 ms | 0 |

Repeated A/B runs (2 rounds each, averaged) give a cleaner picture, since single runs vary by ±4 % on the lows:

| Case | Avg FPS | 1 % low | 0.1 % low |
|---|---|---|---|
| Clutch paused | 387.5 | 303.6 | 289.5 |
| Replay buffer (default GPU priority) | 379.2 (**−2.1 %**) | 295.2 (**−2.8 %**) | 282.3 |
| Replay buffer, GPU priority −7 | 372.0 | 293.6 | 280.3 |

Takeaways:

- With the GPU saturated, the replay buffer costs about **2 % average FPS and ~3 % on 1 % lows**.
  The cost comes from the compositor's capture work and GPU colour conversion competing with the
  game on the 3D queue. The encoder itself runs on the separate NVENC engine.
- **No stutter**: no frame exceeded 2× the average frame time in any state, including while
  saving clips.
- Lowering Clutch's GPU scheduling priority made things worse, so the default (0) is kept.
  `CLUTCH_GPU_PRIORITY` remains as an environment variable for experiments.
- In CPU-bound esports titles (VALORANT and CS2 at 360+ FPS are usually CPU-bound on a 9800X3D),
  the GPU has headroom and the impact should be smaller. Verify with your own games: run the same
  match segment with Clutch paused (tray → Pause Capture) and running, and compare with
  CapFrameX or PresentMon.

## Reproducing

```powershell
# Resource states (+ synthetic game) against a running Clutch:
powershell -ExecutionPolicy Bypass -File scripts\benchmark.ps1 -Seconds 20 -Iterations 560
# GPU priority A/B (uses target\release\clutch.exe in portable mode):
powershell -ExecutionPolicy Bypass -File scripts\gpu-priority-ab.ps1
# UI process tree memory:
powershell -ExecutionPolicy Bypass -File scripts\measure-ui.ps1
```
