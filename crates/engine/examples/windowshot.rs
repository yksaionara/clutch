//! Captures a single application window (by executable name) to PNG using Windows Graphics
//! Capture. Used to take clean documentation screenshots of the Clutch window only.
//!
//!   cargo run -p clutch-engine --example windowshot --release -- clutch-ui.exe out.png

use clutch_engine::capture::{CaptureOptions, CaptureSession, CaptureSource};
use clutch_engine::{d3d, screenshot, targets};
use std::time::{Duration, Instant};

fn main() -> anyhow::Result<()> {
    let exe = std::env::args().nth(1).unwrap_or_else(|| "clutch-ui.exe".into());
    let out = std::env::args().nth(2).unwrap_or_else(|| "window.png".into());
    clutch_engine::audio::wasapi::com_init();
    let win = targets::list_windows()
        .into_iter()
        .filter(|w| w.exe.eq_ignore_ascii_case(&exe))
        .max_by_key(|w| w.width * w.height)
        .ok_or_else(|| anyhow::anyhow!("no window for {exe}"))?;
    let gpu = d3d::create_gpu(None)?;
    let cap = CaptureSession::start(&gpu, &CaptureSource::Window(win.hwnd), &CaptureOptions { cursor: false, fps: 30 }, Default::default())?;
    let start = Instant::now();
    // Skip the first frames so the window has fully painted.
    std::thread::sleep(Duration::from_millis(400));
    loop {
        if let Some(l) = cap.latest() {
            let (w, h) = screenshot::save_texture_png(&gpu, &l.texture, l.width, l.height, std::path::Path::new(&out))?;
            println!("{w}x{h} -> {out}");
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(3) {
            anyhow::bail!("no frame");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
