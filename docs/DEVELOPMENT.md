# Development

## Layout

```
crates/engine     capture (WGC), GPU convert (D3D11 VP), encoders (libavcodec), audio (WASAPI),
                  replay ring, MP4 muxing, recorder orchestration. Examples: probe, audio_isolation,
                  loopback_debug, windowshot.
crates/service    clutch.exe: tray/hotkeys/game detection, controller, SQLite library, local API,
                  editor exports, LAN transfer, cloud uploads, updater, storage manager.
crates/bench      synthetic GPU frame-pacing benchmark.
ui/               Svelte 5 frontend (src/) + Tauri 2 shell (src-tauri/) → clutch-ui.exe
cloud/worker      Cloudflare Worker + R2 share backend.
cloud/phone       Cloudflare Worker that relays the phone page to the PC.
installer/        Inno Setup script.
scripts/          fetch-ffmpeg, build-release, benchmark, audio isolation test, bump-version.
```

## Prerequisites

- Rust stable (MSVC toolchain), Visual Studio 2022 Build Tools with the Windows 11 SDK
- LLVM (for `bindgen`, used by `ffmpeg-sys-next`): `winget install LLVM.LLVM`
- Node.js 20+
- Inno Setup 6 for the installer: `winget install JRSoftware.InnoSetup`

`scripts\fetch-ffmpeg.ps1` downloads the FFmpeg 9 shared GPL build into `third_party/ffmpeg`.
`.cargo/config.toml` points `FFMPEG_DIR` there. At runtime the DLLs must sit next to the exe or
be on `PATH`. The service also finds `third_party/ffmpeg/bin` automatically during development.

## Running during development

```powershell
$env:PATH = "$PWD\third_party\ffmpeg\bin;$env:PATH"
cargo build -p clutch
New-Item target\debug\portable -ItemType File -Force   # keep dev data in target\debug\data
.\target\debug\clutch.exe
# UI with hot reload (in another terminal):
cd ui; npm run dev        # Vite on :1420
cargo run -p clutch-ui    # debug build loads http://localhost:1420
```

The UI can be deep-linked for testing: `CLUTCH_PAGE=record`, `editor:<clipId>`,
`vertical:<clipId>`, `clip:<clipId>` (with `CLUTCH_API` and `CLUTCH_TOKEN`).

## Tests

```powershell
cargo test --workspace                                   # unit tests (buffer, ring, mux, settings, db, editor plans, hotkeys, ...)
cargo run -p clutch-engine --example probe --release     # real capture + NVENC + replay + session + screenshot
powershell -File scripts\verify-audio-isolation.ps1      # per-app audio isolation (hardware)
powershell -File scripts\benchmark.ps1                   # resource + synthetic game benchmark
cd ui; npx svelte-check                                  # frontend type check
```

## Releasing

1. `powershell -File scripts\bump-version.ps1 0.2.0` updates every version field.
2. Commit, then tag: `git tag v0.2.0 && git push --tags`.
3. The **Release** workflow builds the installer, portable zip and checksums and publishes a
   GitHub release. Installed copies update themselves within about an hour, or
   immediately via Settings → General → Check now.

Local release build: `powershell -File scripts\build-release.ps1` → `dist/`.
