# Clutch 0.6.1

- "Show in folder" opens the clip's folder. It opened Documents when the path had a space in it.
- Some games in Fullscreen can't be recorded, and their clips showed a frozen picture (often the menu). Clutch now notices, plays the error sound and tells you which setting to change.

# Clutch 0.6.0

**A whole new look**
- Clutch has been redesigned. Bigger clips, no side panels, and the recorder always within reach at the bottom of the window.
- Themes: full black, white, graphite, midnight, forest, crimson, violet and sand, or make your own from any background and accent colour. The palette button at the top switches them.
- Smooth animations everywhere: clips grow out of their thumbnail into the player, pages slide, menus and buttons react. You can turn them off in Settings > Appearance.
- Competitive mode now only pauses animations while a game is running. Before, it turned them off all the time.
- Clips you haven't named show the game and time instead of the file name.

**New phone version**
- Rebuilt to feel like an app: tap a clip and swipe up for the next one, with favorites, search and themes at the bottom. It matches your PC's theme unless you pick another.

**Your clips from anywhere**
- Open your clips on mobile data or any Wi-Fi, through a small relay on your own free Cloudflare account. No card, no storage, no router settings. Set it up in Phone > Anywhere.
- Away from home, clips play in 720p so they don't stutter. Saving one gives you the original, and on a phone it goes straight to the share sheet.
- It pauses while you're in a game.

**Updates install by themselves**
- Clutch now updates itself, no button needed. If an update is waiting when you open Clutch, it goes in right then. Otherwise it installs in the background once the window is closed.
- It never updates during a game or recording, or while a clip is exporting or uploading.
- The portable version still has to be downloaded by hand; it tells you when there's a new one.

# Clutch 0.5.0

**Kills on your VALORANT clips**
- Your kills, deaths and assists are marked on the timeline, right where they happened. Click a marker to jump to two seconds before it.
- The top of the player shows your K/D/A and the result. Click it for the map, the score, the weapon used for each kill, and both teams with their stats.
- Shows up a few minutes after the match ends. Older clips get it too, as far back as Riot still lists the match (roughly your last 100).
- Off until you turn it on: open a VALORANT clip and click "Show kills", or go to Settings > Auto Clipping. The Riot Client has to be open and signed in.
- Players are shown by agent. Riot doesn't include names in match records.

# Clutch 0.4.0

**Clips on your phone**
- New phone tab: scan one code and all your clips, recordings and screenshots are on your phone, over your own Wi-Fi. You only scan once, and you can add it to your home screen.
- The tab walks you through it step by step for iPhone and Android, with fixes for common problems.
- Search, filter by game or favorites, watch, and download. Turn it off or disconnect every phone at any time.

**Recording**
- Clips start within 0.4 seconds of the moment you asked for, instead of within 1 second.
- If the picture freezes while you're in a game, Clutch restarts the capture and keeps your replay.
- If the graphics card's encoder fails, Clutch switches to the CPU and tells you. If it is overloaded, it switches to lighter compression without cutting the recording.

**Fixes**
- Dropdown lists in Settings and everywhere else could open empty. They are now drawn by Clutch itself.
- Microphone "Auto" now uses the microphone Windows is set to instead of preferring headsets. It still never picks a webcam or virtual mic.
- With voice clipping on, Clutch could freeze when you closed it or turned voice clipping off.

# Clutch 0.3.0

**Updates**
- New one-click updater: an Update button appears at the top when a new version is out. Clutch downloads it, installs it and opens again by itself, with the progress shown in its own window.
- Slow connections no longer make an update fail, and you can cancel or try again.

**Stretched resolutions**
- Clips recorded in a stretched resolution such as 1568x1080 now fill the screen when you play them, without black bars. They keep the resolution you play in.
- If a game changes the screen's resolution after recording started, Clutch switches to it.
- Exports of stretched clips are saved in normal 16:9 so they look right everywhere.

**Clip length**
- Pick 15 or 30 seconds, 1, 2, 3 or 5 minutes, or Custom with separate minutes and seconds.
- Fixed: a second clip hotkey set longer than your normal clip length saved a clip that was too short.
- Fixed: the clip length set for a single game was ignored.

# Clutch 0.2.0

**Clip viewer**
- New full-window player with previous / next arrows on both sides, fullscreen that stays on while you move between clips, hover-to-seek with bookmarks on the timeline, speed, loop and frame stepping. Works from the Library and the Record page.
- "Audio" button in the player: change how loud the game, voice chat, your mic and other apps are in a clip you already saved, hear it live, then save it. The picture isn't re-encoded and you can change it again later.

**Audio**
- Clear Voice (on by default): your microphone gets noise and rumble removal, added clarity, even loudness and a limiter. Choose Clear Voice, noise suppression only, or off in Settings > Audio.
- One live mixer on the Record page and in Settings: volume from 0 to 200%, mute and level meters for every source.
- Fixed: voice chat was silent when you use Discord PTB, Canary, "Discord Obsidian", Vesktop or another Discord client.
- Fixed: a game that was also added as an app was recorded twice, which doubled its volume and distorted the clip.
- Microphone "Auto" prefers your headset and never picks a webcam or virtual mic, and switches back to your chosen mic when it reconnects.
- "Audio Processes": Game + apps you pick / Game only / All PC audio (optionally minus one app).

**Game detection**
- Discord clients, browsers and other Electron apps, overlays, maximised windows and parts of Windows are no longer mistaken for games. A fullscreen app can't take over from the game you're playing.
- Switching between games no longer restarts the replay buffer when they're on the same screen.
- Games that open in a window first and go fullscreen later are picked up. "Not a game?" in the title bar ignores an app for good.

**Sounds**
- Five new clip sounds (Crystal, Bubble, Marimba, Snap, Glow) with a volume slider in Settings > Sound Alerts. The sound plays the moment you press the hotkey.

**Look**
- Neutral black theme, compact title bar with live hotkey chips, one continuous library grid with the date above the first clip of each day, single filter row and Create Link on every card.
- Settings rebuilt into searchable categories.

**Memory**
- The recorder hands its memory back when a game closes.
- The window hands memory back when it isn't in focus and is suspended while minimised: about 17 MB in RAM instead of about 345 MB in 0.1.0.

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
