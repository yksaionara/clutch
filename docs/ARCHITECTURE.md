# Architecture

## Processes

| Process | Lifetime | Responsibilities |
|---|---|---|
| `clutch.exe` (Rust, ~8 MB) | Always (tray) | Capture, encoding, replay buffer, audio, hotkeys, game detection, library DB, local API, phone-transfer server (on demand), uploads, updates |
| `clutch-ui.exe` (Tauri + WebView2 + Svelte) | Only while the window is open | Library, recorder controls, editor, sharing, settings. Exits completely on close |
| `ffmpeg.exe` / `ffprobe.exe` | Seconds, on demand | Editor exports, combines, thumbnails, remuxing, metadata |

The UI never records. It connects to the running recorder over `http://127.0.0.1:<port>` with a
per-launch random token. Closing the window cannot stop a recording.

**Why not Electron for everything?** The recorder is the only thing that runs while you play, so it
is native Rust with no UI framework. The UI uses the system WebView2 (shared with Windows) through
Tauri, which gives a polished interface and native `<video>` playback for the editor, and it is
fully unloaded when closed.

## Video pipeline (zero copy)

```
Windows Graphics Capture (FrameArrived, MinUpdateInterval = 1/fps)
   └─ CopySubresourceRegion → "latest frame" BGRA texture (GPU)
Video thread (high-resolution waitable timer, CFR schedule)
   ├─ D3D11 Video Processor: BGRA → NV12 (BT.709 limited), GPU scaling + letterbox
   │     written straight into an FFmpeg AV_PIX_FMT_D3D11 hw frame (same D3D11 device)
   ├─ avcodec: h264/hevc/av1_nvenc | *_amf | *_qsv | *_mf | libx264/x265/svt-av1
   └─ unchanged screen → previous frame re-sent (near-zero bitrate, no GPU copy)
```

- Frames never leave the GPU on NVIDIA/AMD. Encoders that can't take D3D11 frames fall back to a
  staging-texture readback automatically.
- WGC is the supported, injection-free capture API (Snipping Tool, Game Bar, OBS). It is
  compatible with Riot Vanguard and Easy Anti-Cheat. Clutch never opens a handle to a game process;
  game detection only reads the foreground window and the system process list.
- `MinUpdateInterval` (Windows 11 24H2+) makes the compositor deliver at most N frames/s, so a
  360 Hz monitor keeps 360 Hz while Clutch encodes 60/120/240 fps.

## Audio pipeline

```
WASAPI process loopback (include tree)  ─┐   one thread per source, event-driven
WASAPI process loopback (exclude self)  ─┤   48 kHz float stereo (Windows converts)
Microphone (shared capture)             ─┘
        │  samples placed on a shared 48 kHz timeline using QPC capture timestamps
        ▼
  per-source timeline rings ── gaps = silence, >20 ms drift = re-anchor
        ▼
  mixer thread (150 ms behind real time, 1024-sample AAC frames)
   ├─ stream 1: mix of all sources (soft-clipped) ← players and phones use this
   └─ streams 2..5: one stem per track (Game / Voice chat / Microphone / Other)
```

- "All desktop audio" is process loopback in *exclude* mode targeting Clutch's own process, so
  Clutch's notification sounds never end up in clips and default-device changes need no handling.
- Apps are resolved by executable name to the root of their process tree (e.g. `Discord.exe`), and
  the include-tree mode also captures child processes. A 2 s snapshot check reconnects when the
  process restarts.
- Video and audio share one QPC clock, so A/V sync doesn't drift.

## Replay buffer

Encoded packets (not raw frames) go to a dedicated writer thread through a bounded channel, then
into rolling **segment files** (`seg-*.clb`, ~4 s each, always starting at a keyframe, created
with `FILE_ATTRIBUTE_TEMPORARY`). Segments older than the window are deleted, so disk use is
bounded to bitrate × (window + one segment). RAM stays constant regardless of replay length.
Optional RAM mode keeps segments in memory.

Saving a replay takes a snapshot (reference-counted segments plus an open handle to the current
one), finds the keyframe at or before `now − duration`, rebases timestamps, and muxes a
fast-start MP4 on a `THREAD_MODE_BACKGROUND_BEGIN` thread (low CPU and I/O priority). It writes
to `*.mp4.part` and renames, so a crash never leaves a broken clip under the final name.

Long recordings are written as **fragmented MP4** (2 s fragments): a crash or power loss leaves a
playable file. A marker file lets the next launch recover it into the library, and it's then
remuxed losslessly to a regular fast-start MP4.

## When something goes wrong while recording

`health.rs` decides, the video thread and the service act:

- **Encoder fails** for 0.25 s: it is opened again. If it fails again within 30 s, the CPU takes
  over (fastest preset, at most 60 fps) and the user is told.
- **Encoder can't keep up** (over 20 % slow frames for two 3 s windows): one preset lighter, until
  the recorder restarts.
- **Picture frozen** while a game fills the screen: the service compares 16 lines of pixels every
  5 s and restarts only the capture. The waits grow to 60 s, because a menu can be still too.
- **Game can't be captured**: with fullscreen optimizations disabled, a game in exclusive fullscreen
  bypasses the compositor and WGC delivers nothing (`examples/exclusive.rs` shows it). After three
  checks without pictures the user is told to use Windowed Fullscreen. Don't fall back to DXGI
  Desktop Duplication: there it loses access after every frame, and reopening it that often made
  the game stutter within ten seconds and then threw it out of fullscreen.
- **Graphics driver reset**: the whole recorder restarts, which empties the replay buffer.

New encoders open on their own thread and take over between two frames, so the replay buffer
survives. Every packet carries the number of its encoder (`EncoderPart`); a clip that spans two gets
the codec headers in front of each keyframe.

## Service internals

- **Controller thread** owns recorder lifecycle decisions (game start/stop, settings changes,
  target lost, pause), fed by a command channel. Hotkeys, the tray, the API and window events
  all post commands; slow work runs on short-lived worker threads.
- **Message loop thread**: hidden window, tray icon, `RegisterHotKey` (no low-level keyboard
  hook, so no input latency), `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` for game detection,
  raw-input push-to-talk (registered only while PTT is enabled), overlay toast.
- **API**: `tiny_http` on 127.0.0.1 with 6 worker threads; token auth, Host-header check (DNS
  rebinding protection), CORS only for the app origin; Range support for `<video>`.
- **Library**: SQLite (WAL). Thumbnails and stems are generated lazily and cached; while a game is
  running, thumbnail generation is deferred until it closes.
- **VALORANT match details** (`valorant.rs`) run after a match, never inside the game. Every clip
  stores the wall-clock time of its first frame (`clip_match.started_at`). A match record counts time
  from the match's start, whose wall-clock time comes from VALORANT's log: a round won by elimination
  is logged 7.18 s after its last kill. The median over all such rounds is used if at least two
  agree within 250 ms; otherwise the session start in the record, good to a second or two.
- **Optional modules** (auto-clip, voice, LAN server, uploads) don't exist in memory unless enabled
  or in use.

## Editor and exports

The editor renders a live preview on a `<canvas>` using the same geometry formulas as the export
(crop → rotate → canvas fill/blur → foreground scale/position → text). Separate audio stems are
played through WebAudio gain nodes kept in sync with the video, so volume changes are heard
immediately.

Exports are a single FFmpeg filter graph: input seeking bounds decoding to the used range; per
segment `trim`/`setpts` and `atrim`/`atempo` (speed), `concat`, the canvas composition (`boxblur`
background + `overlay`), `drawtext` from text files (no escaping issues; emoji via Segoe UI
Emoji), optional image/GIF overlay, then NVENC (or x264/x265/SVT-AV1) with `+faststart`.
HEVC exports get the `hvc1` tag for iPhone playback. Nothing in the graph adds branding.

## Sharing

- **LAN (clips on your phone)**: a second `tiny_http` server bound to the LAN IP, running only while
  phone access is on or a single-clip link is open. Routes only resolve clip IDs from the database,
  never paths, and are read-only. Tokens are 190-bit random strings: a single clip's expires after
  30 minutes, the library's is kept in the settings. The controller's tick calls `lan::sync`, which
  restarts the server when the PC's address changes. Videos are sent on their own threads.
- **Phone from anywhere**: `relay.rs` keeps one outgoing WebSocket to `cloud/phone`, a Worker with a
  Durable Object on the user's account. The phone's requests arrive on it, go to a second phone
  server bound to 127.0.0.1 with its own token, and the answers are posted back in pieces of up to
  48 MB. The relay stores nothing and knows only the token's SHA-256. Videos are 720p copies
  (`tools::ensure_light`, cached); downloads are the original. Paused in games like uploads.
- **Cloud**: `cloud/worker` is a Cloudflare Worker + R2 bucket owned by the user. Multipart
  uploads (48 MB parts, retried with backoff, paused while gaming), viewer page with OG/Twitter
  player tags, Range streaming, PBKDF2 password protection with HMAC cookies, private mode,
  expiry and a daily cleanup cron.

## Updates

GitHub Releases API → the version comparison finds `Clutch-Setup-x.y.z.exe` and its `.sha256` →
download → hash verification → run silently with `/RESTARTAPP`. The installer asks the running
Clutch to quit (finalizing recordings), replaces files, and restarts it. Updates never install
during a game or recording.

Installed copies do this by themselves: a check at start and then every hour. An update found
right as the window opens goes in straight away with the update window; otherwise
`clutch-ui --install` (a copy outside the install folder) installs it unseen once the window is
closed and nothing is recording, exporting or uploading. A version that keeps failing is retried
after an hour, then daily. Portable copies only get a notification.
