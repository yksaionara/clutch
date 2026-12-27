//! Does the screen capture still see a game that takes the screen in exclusive fullscreen?
//!
//! Opens a window that changes colour every frame, first borderless and then in exclusive
//! fullscreen, and prints how many frames and different pictures the capture delivers per second.
//!
//!   cargo run -p clutch-engine --example exclusive --release -- [blt|flip]
//!   (add `game 40` to only run the game's side, for 40 seconds)
//!
//! Set __COMPAT_LAYER=DISABLEDXMAXIMIZEDWINDOWEDMODE to turn off Windows' fullscreen
//! optimizations, like the "Disable fullscreen optimizations" checkbox does.

use anyhow::Result;
use clutch_engine::capture::*;
use clutch_engine::d3d::{create_gpu, Gpu};
use clutch_engine::screenshot::fingerprint;
use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{w, Interface};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::UI::WindowsAndMessaging::*;

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, w, l)
}

fn pictures(gpu: &Gpu, s: &CaptureShared, t: Duration) -> (u64, usize) {
    let before = s.frames_arrived.load(Ordering::Relaxed);
    let (start, mut seen) = (Instant::now(), HashSet::new());
    while start.elapsed() < t {
        let l = s.latest.lock().clone();
        if let Some(f) = l.and_then(|l| fingerprint(gpu, &l.texture, l.width, l.height).ok()) {
            seen.insert(f);
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    (s.frames_arrived.load(Ordering::Relaxed) - before, seen.len())
}

/// The recorder's side, in its own process like in real life.
fn watch(mon: &clutch_engine::targets::MonitorInfo) -> Result<()> {
    clutch_engine::audio::wasapi::com_init();
    let gpu = create_gpu(Some(HMONITOR(mon.handle as _)))?;
    let opts = CaptureOptions { cursor: true, fps: 60 };
    let second = Duration::from_millis(1000);
    let shared = Arc::new(CaptureShared::default());
    let first = CaptureSession::start(&gpu, &CaptureSource::Monitor(mon.handle), &opts, shared.clone())?;
    std::thread::sleep(Duration::from_millis(500));
    println!("borderless | monitor capture:            {:?}", pictures(&gpu, &shared, second));
    std::thread::sleep(Duration::from_millis(2000));
    println!("exclusive  | same monitor capture:       {:?}", pictures(&gpu, &shared, second));
    drop(first);
    let again = CaptureSession::start(&gpu, &CaptureSource::Monitor(mon.handle), &opts, shared.clone())?;
    std::thread::sleep(Duration::from_millis(300));
    println!("exclusive  | monitor capture restarted:  {:?}", pictures(&gpu, &shared, second));
    drop(again);
    Ok(())
}

fn main() -> Result<()> {
    let flip = std::env::args().nth(1).as_deref() == Some("flip");
    let mon = clutch_engine::targets::list_monitors().into_iter().find(|m| m.width > m.height).expect("a landscape monitor");
    if !std::env::args().any(|a| a == "game") {
        let mut game = std::process::Command::new(std::env::current_exe()?).args(std::env::args().skip(1)).arg("game").spawn()?;
        let r = watch(&mon);
        game.wait()?;
        return r;
    }
    let hwnd = unsafe {
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), lpszClassName: w!("ClutchExclusive"), ..Default::default() };
        RegisterClassW(&wc);
        CreateWindowExW(WS_EX_TOPMOST, w!("ClutchExclusive"), w!("Clutch exclusive test"), WS_POPUP | WS_VISIBLE, mon.x, mon.y, mon.width as i32, mon.height as i32, None, None, None, None)?
    };
    let game = create_gpu(Some(HMONITOR(mon.handle as _)))?;
    let desc = DXGI_SWAP_CHAIN_DESC {
        BufferDesc: DXGI_MODE_DESC { Width: mon.width, Height: mon.height, Format: DXGI_FORMAT_B8G8R8A8_UNORM, ..Default::default() },
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 2,
        OutputWindow: hwnd,
        Windowed: true.into(),
        SwapEffect: if flip { DXGI_SWAP_EFFECT_FLIP_DISCARD } else { DXGI_SWAP_EFFECT_DISCARD },
        Flags: DXGI_SWAP_CHAIN_FLAG_ALLOW_MODE_SWITCH.0 as u32,
    };
    let dxgi: IDXGIDevice = game.device.cast()?;
    let factory: IDXGIFactory = unsafe { dxgi.GetAdapter()?.GetParent()? };
    let mut swap = None;
    unsafe { factory.CreateSwapChain(&game.device, &desc, &mut swap).ok()? };
    let swap = swap.unwrap();

    let secs = std::env::args().filter_map(|a| a.parse().ok()).next().unwrap_or(10);
    let mut state = (0, false);
    let (mut count, mut worst, mut tick, mut shown) = (0, Duration::ZERO, Instant::now(), Instant::now());
    let (mut exclusive, mut tries, start, mut frames) = (false, 0, Instant::now(), 0u32);
    unsafe {
        let _ = SetForegroundWindow(hwnd);
        while start.elapsed() < Duration::from_secs(secs) {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            if start.elapsed() > Duration::from_millis(1800) && !exclusive {
                // Only the window in front may take the screen, and Windows can take a moment to agree.
                let _ = SetForegroundWindow(hwnd);
                let r = swap.SetFullscreenState(true, None);
                tries += 1;
                if r.is_err() && tries < 5 {
                    let _ = swap.Present(1, DXGI_PRESENT(0));
                    continue;
                }
                exclusive = true;
                println!("SetFullscreenState after {tries} tries: {r:?}, in front: {}", GetForegroundWindow() == hwnd);
                swap.ResizeBuffers(0, 0, 0, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(desc.Flags as i32))?;
            }
            let back: ID3D11Texture2D = swap.GetBuffer(0)?;
            let mut rtv = None;
            game.device.CreateRenderTargetView(&back, None, Some(&mut rtv))?;
            frames += 1;
            let v = |n: u32| (frames / n % 64) as f32 / 256.0;
            game.context.ClearRenderTargetView(rtv.as_ref().unwrap(), &[v(1), v(64), 0.1, 1.0]);
            let hr = swap.Present(0, DXGI_PRESENT(0));
            // 300 fps, like a real game would run.
            while shown.elapsed() < Duration::from_micros(3333) {
                std::hint::spin_loop();
            }
            worst = worst.max(shown.elapsed());
            shown = Instant::now();
            count += 1;
            if tick.elapsed() >= Duration::from_secs(1) {
                println!("             game: {count} fps, slowest frame {worst:?}");
                (count, worst, tick) = (0, Duration::ZERO, Instant::now());
            }
            let mut on = windows::core::BOOL(0);
            let _ = swap.GetFullscreenState(Some(&mut on), None);
            if state != (hr.0, on.as_bool()) {
                state = (hr.0, on.as_bool());
                println!("             game: present {:#x}, exclusive {}, frame {frames}", hr.0, on.as_bool());
            }
        }
        println!("game frames: {frames} in {:?}", start.elapsed());
        let mut fs = windows::core::BOOL(0);
        let _ = swap.GetFullscreenState(Some(&mut fs), None);
        println!("still exclusive at the end: {}", fs.as_bool());
        let _ = swap.SetFullscreenState(false, None);
        let _ = DestroyWindow(hwnd);
    }
    Ok(())
}
