# Unreleased

**New look**
- Redesigned window: icon rail, status bar with live hotkey chips (Clip / Long Recording / Auto Clip), back/forward navigation, and an activity bell for uploads and exports.
- Settings rebuilt into searchable categories (Recording, Cloud & Storage, App Settings) with Capture Hotkeys, Recorder Settings, Quality presets, Audio, Screen Recording, PC Storage, Windows OS Settings and more.
- Library with collections (Clips, Long recordings, Screenshots, Edits, Favorites, Shared links, per game), day-grouped grid and one-click Create/Copy Link.

**Audio**
- Microphone "Auto" now prefers your headset and never picks a webcam or virtual mic. A chosen mic is used whenever it's connected; if it drops out Clutch falls back to the next best mic and switches back automatically. No more silent fallback to the Windows default device.
- "Audio Processes": Game + apps you pick (Discord, Spotify, browsers, any app) / Game only / All PC audio (optionally minus one app), with per-source volume.

# Clutch 0.1.0

First release: a lightweight, watermark-free game clipper for Windows.

**Recording**
- Instant replay (5 s – 60 min) from a disk-backed rolling buffer with flat RAM use; F8 to save.
- Full-session and manual recording into crash-safe fragmented MP4 with automatic recovery.
- Zero-copy GPU pipeline: Windows Graphics Capture → D3D11 Video Processor → NVENC (AMF/QSV/MF/x264 fallbacks).
- 720p–4K/native, 30–240 fps, H.264/HEVC/AV1, presets from Competitive (1080p60) to Maximum.
- Monitor, game-window and desktop capture, screenshots, bookmarks, automatic game detection, per-game profiles.

**Audio**
- Per-application capture (process loopback): include VALORANT + Discord + mic, exclude Spotify.
- Mixed track plus separate stems (Game / Voice chat / Microphone / Other); push-to-talk; RNNoise noise suppression.

**Editor**
- Trim, split, combine, speed/slow-mo, crop/zoom, rotate, captions, image/GIF overlays, per-track volume, undo/redo.
- TikTok/Shorts 1080×1920 export with blurred-background fill; original, small and GIF exports. No watermark.

**Sharing**
- Send to Phone via QR code over Wi-Fi (no cloud), phone library, and self-hosted share links (Cloudflare R2).

**Measured**: ~40 MB RAM when paused, ~104 MB while recording 1080p60, ~0.1–0.3 % CPU; window process exits when closed. See docs/BENCHMARKS.md.

Downloads: `Clutch-Setup-0.1.0.exe` (installer, no admin needed) or `Clutch-0.1.0-portable.zip`. Verify with the `.sha256` files.
