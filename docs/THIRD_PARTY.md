# Third-party components

Clutch is licensed under the GNU GPL v3 (or later). It bundles or links:

| Component | Use | License |
|---|---|---|
| [FFmpeg](https://ffmpeg.org) (BtbN GPL shared build) | Hardware/software encoding, MP4 muxing, editor exports, thumbnails | GPL v3 (build includes x264, x265 and others) |
| [Tauri](https://tauri.app) + Microsoft Edge WebView2 | Window UI shell (only runs while the window is open) | MIT / Apache-2.0 |
| [Svelte](https://svelte.dev) | UI framework | MIT |
| [windows-rs](https://github.com/microsoft/windows-rs) | Windows API bindings (WGC, D3D11, WASAPI, Win32) | MIT / Apache-2.0 |
| [rusqlite](https://github.com/rusqlite/rusqlite) / SQLite | Clip library database | MIT / Public domain |
| [nnnoiseless](https://github.com/jneem/nnnoiseless) (RNNoise port) | Optional microphone noise suppression | BSD-3-Clause |
| [tiny_http](https://github.com/tiny-http/tiny-http) | Local API and phone transfer server | MIT / Apache-2.0 |
| [ureq](https://github.com/algesten/ureq) + rustls | Update checks and cloud uploads | MIT / Apache-2.0 |
| [qrcode](https://github.com/kennytm/qrcode-rust) | QR codes for phone transfer | MIT / Apache-2.0 |
| [ffmpeg-sys-next](https://github.com/zmwangx/rust-ffmpeg-sys) | FFmpeg bindings | WTFPL |

The FFmpeg license text is installed in `licenses/FFmpeg-LICENSE.txt`. FFmpeg source code is
available from https://ffmpeg.org and the exact build scripts from
https://github.com/BtbN/FFmpeg-Builds.

Clutch is an independent project. It is not affiliated with, endorsed by, or derived from
Medal.tv; no Medal code, artwork or branding is used.
