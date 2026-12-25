<p align="center">
  <img src="docs/images/logo-256.png" width="96" alt="Clutch logo">
</p>

<h1 align="center">Clutch</h1>

<p align="center"><b>Lightweight, watermark-free game clipping for Windows.</b><br>
Instant replay · per-app audio with separate tracks · TikTok-ready editor · QR transfer to your phone · share links</p>

<p align="center">
  <a href="https://github.com/yksaionara/clutch/releases/latest">Download</a> ·
  <a href="docs/BENCHMARKS.md">Benchmarks</a> ·
  <a href="docs/ARCHITECTURE.md">Architecture</a> ·
  <a href="docs/CLOUD_SHARING.md">Cloud links setup</a> ·
  <a href="docs/PRIVACY.md">Privacy</a>
</p>

---

Press **F8** after a great play and Clutch saves what already happened: no lag, no watermark, audio
in sync. Trim it, rebalance Discord vs. game audio, export a 1080×1920 TikTok version, and scan a QR
code to get it onto your iPhone.

<p align="center"><img src="docs/images/library.png" width="49%" alt="Library"> <img src="docs/images/editor-vertical.png" width="49%" alt="Vertical editor"></p>

## Why Clutch

| | Clutch (measured) | Typical Electron-based clipper |
|---|---|---|
| Background recorder RAM, replay buffer on | **~104 MB** (one process) | Medal measured **~1.3 GB across 8 processes** on the same PC |
| Background RAM, capture paused | **~40 MB** | |
| Recorder CPU while recording 1080p60 | **~0.1–0.3 % of the CPU** | |
| Window/UI | Separate process, **0 MB when closed** | Always resident |
| Watermarks, ads, accounts, telemetry | **None. Ever.** | Varies |

Numbers are from [docs/BENCHMARKS.md](docs/BENCHMARKS.md) (Ryzen 7 9800X3D, RTX 5070 Ti, Windows 11).

## Features

**Recording**
- Instant replay from 5 s to 60 min (15 s, 30 s, 45 s, 1/2/5/10/20 min presets), saved from a disk-backed rolling buffer: RAM stays flat no matter how long.
- Full-session recording (automatic per game or manual) into crash-safe fragmented MP4. Recordings interrupted by a crash or power loss are recovered on the next start.
- Monitor, game-window-only, or desktop capture; multi-monitor; screenshots (PNG); bookmarks.
- 720p → 4K / native, 30 to 240 fps, H.264 / HEVC / AV1, VBR / CBR / constant quality.
- **Zero-copy GPU pipeline**: Windows Graphics Capture → D3D11 Video Processor (scale + NV12) → NVENC (AMD AMF / Intel QSV / Media Foundation / x264 fallbacks).
- Your 360 Hz monitor keeps running at 360 Hz; only the video frame rate is limited.
- Automatic game detection (event-driven, no polling), per-game profiles, competitive performance mode.

**Audio**
- Per-application capture (WASAPI process loopback): record VALORANT + Discord + mic while **Spotify stays out**, and you still hear everything.
- Separate tracks (Game / Voice chat / Microphone / Other) plus a compatible mixed track that phones and players use automatically.
- Apps are tracked by identity, not PID: Discord restarts or game relaunches reconnect automatically.
- Clear Voice microphone processing (RNNoise noise removal, tone, levelling, limiter; all local), push-to-talk (raw input, no keyboard hook), mic test.
- Live mixer with volume, mute and meters per source, and per-track volume for clips you already saved.

**Editor** (loads only when opened)
- Trim, split, delete sections, combine clips, speed / slow motion, crop & zoom, rotate.
- 9:16 / 1:1 / 16:9 canvases with blurred-background fill, manual reframing, text captions (emoji supported), image/GIF overlays.
- Per-track volume and mute with live preview; undo/redo; exports to TikTok/Shorts 1080×1920, original quality, small, or GIF.

**Sharing**
- **Send to Phone**: QR code → download directly over Wi-Fi. No cloud, expiring one-clip links. Or turn on **phone access**: scan once and your whole library stays on your phone, at home or [from anywhere](docs/PHONE_ANYWHERE.md).
- **Share links** via your own free Cloudflare R2 bucket: clean browser player, Discord embeds, unlisted/public/private, expiry, passwords, revoke.
- Copy file to clipboard (paste into Discord), show in folder, drag-and-drop import.

**App**
- Tray app with Save Replay / Record / Pause / Competitive mode / Exit; global hotkeys with conflict detection.
- In-game "clip saved" toast and sound (never recorded into the clip), automatic updates from GitHub Releases with SHA-256 verification.
- Storage manager with usage by game, optional auto-cleanup (favorites protected), low-disk protection.
- Optional VALORANT match details: your kills and deaths marked on the clip's timeline, K/D/A, score and both teams. Uses your own signed-in Riot Client, not an official Riot API. Off by default.
- Optional auto-clipping (CS2 Game State Integration, League of Legends Live Client API) and voice clipping ("clip that", offline). Both are off by default.

<p align="center"><img src="docs/images/record.png" width="49%" alt="Record page with audio mixer"> <img src="docs/images/clip.png" width="49%" alt="Clip view"></p>

## Install

1. Download **`Clutch-Setup-x.y.z.exe`** from [Releases](https://github.com/yksaionara/clutch/releases/latest) and run it. It installs per-user, so no admin prompt.
2. Clutch starts in the tray and opens the library. Play a game and press **F8**.

Prefer no installer? Use **`Clutch-x.y.z-portable.zip`**: unzip anywhere and run `clutch.exe`. Settings and the library stay in the folder.

Requirements: Windows 10 21H1+ or Windows 11, a DirectX 11 GPU. Per-app audio needs Windows 11 or Windows 10 build 20348+. The window needs the WebView2 runtime (built into Windows 11).

### Default hotkeys

| Action | Key |
|---|---|
| Save instant replay | `F8` |
| Save last 2 minutes | `Shift+F8` |
| Start / stop recording | `F9` |
| Screenshot | `F10` |
| Bookmark | `F7` |

## Status

Everything listed above is implemented. Verification status:

| Area | Status |
|---|---|
| GPU capture → NVENC, replay buffer, session recording, screenshots | ✅ Verified on RTX 5070 Ti: 0 dropped frames, valid MP4s with 4 stems + mix |
| Per-app audio isolation | ✅ Verified with an automated test: excluded app at −128 dB (silence) in the isolated track ([script](scripts/verify-audio-isolation.ps1)) |
| Library, thumbnails, search, favorites, tags, import, combine | ✅ Verified via API and UI |
| Editor exports (vertical canvas, blur, captions, speed, stem mix) | ✅ Verified (exact durations, 1080×1920 H.264 High + AAC) |
| Send to Phone (LAN), phone library | ✅ Verified (tokens, expiry, Range streaming, no path access) |
| Clips from anywhere (relay worker) | ✅ Verified end-to-end against the worker running locally in Wrangler; not yet deployed to a real Cloudflare account |
| Cloud links (Worker + R2) | ✅ Verified end-to-end against the worker running locally in Wrangler; not yet deployed to a real Cloudflare account |
| Installer, silent update + restart, uninstaller | ✅ Verified |
| Game detection / auto-recording in real games | ⚠️ Implemented; needs a real game session to verify |
| AMD AMF / Intel QSV encoders | ⚠️ Implemented with automatic fallback; only NVIDIA hardware was available for testing |
| CS2 / League auto-clipping, voice clipping | ⚠️ Implemented from the official APIs; not yet tested in a live match |
| Game FPS impact | ✅ Measured with a synthetic GPU-bound renderer (≈2 % avg FPS); real-game numbers welcome |

VALORANT has no official real-time event API, so automatic VALORANT highlight detection is intentionally **not** offered. Manual clipping (F8) works everywhere.

## How it works

```
clutch.exe (always running, ~40–110 MB)                 clutch-ui.exe (only while open)
 ├─ tray, RegisterHotKey hotkeys, foreground-window hook  ├─ Tauri + WebView2 + Svelte
 ├─ capture: Windows Graphics Capture (no injection)      └─ talks to clutch.exe over 127.0.0.1
 ├─ GPU: D3D11 Video Processor → NVENC (zero copy)            (token-authenticated)
 ├─ audio: WASAPI process loopback + mic → AAC mix + stems
 ├─ replay ring: encoded packets in rolling disk segments
 ├─ SQLite library, local API, on-demand LAN server
 └─ FFmpeg child processes for exports/thumbnails (on demand)
```

Details in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). Clutch never injects into games, opens handles to game processes, or touches anti-cheat. It uses the same capture APIs as the Windows Snipping Tool and Xbox Game Bar.

## Build from source

Requirements: Rust (MSVC), Node 20+, LLVM/libclang, Visual Studio Build Tools with the Windows SDK, Inno Setup 6 (installer only).

```powershell
git clone https://github.com/yksaionara/clutch && cd clutch
powershell -ExecutionPolicy Bypass -File scripts\fetch-ffmpeg.ps1     # FFmpeg 9 shared build
cd ui; npm ci; npx tauri build --no-bundle; cd ..                     # window UI
cargo build --release -p clutch                                       # recorder service
powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1    # installer + portable zip
```

Tests: `cargo test --workspace` (unit tests), `scripts\verify-audio-isolation.ps1` (hardware audio test), `scripts\benchmark.ps1` (resource + FPS benchmark). See [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

## Privacy

No telemetry, no account, no ads, nothing uploaded unless you click **Create link**. The local API only listens on 127.0.0.1 with a random token; phone transfer only serves clips you share, through expiring random links. Cloud credentials are encrypted with Windows DPAPI. Full details in [docs/PRIVACY.md](docs/PRIVACY.md).

## License

GPL-3.0-or-later. Clutch is an independent project and is not affiliated with Medal.tv. See [docs/THIRD_PARTY.md](docs/THIRD_PARTY.md) for bundled components (including FFmpeg).
