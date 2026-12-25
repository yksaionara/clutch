//! Windows Graphics Capture (WGC) source.
//!
//! WGC is the supported, non-invasive capture API (the same one used by the Snipping Tool,
//! Xbox Game Bar and OBS). It does not inject into games, so it coexists with anti-cheat
//! systems such as Riot Vanguard and Easy Anti-Cheat.
//!
//! Each arriving frame is copied GPU-to-GPU into a single "latest frame" texture and released
//! immediately. The encoder thread samples that texture at the configured frame rate, so a
//! 360 Hz monitor keeps running at 360 Hz while we only process e.g. 60 frames per second
//! (`MinUpdateInterval` additionally asks the compositor to deliver frames at most that often).

use crate::d3d::{create_texture, texture_size, Gpu};
use anyhow::{anyhow, Context, Result};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use windows::core::Interface;
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

#[derive(Clone)]
pub struct LatestFrame {
    pub texture: ID3D11Texture2D,
    pub width: u32,
    pub height: u32,
    pub seq: u64,
}
unsafe impl Send for LatestFrame {}
unsafe impl Sync for LatestFrame {}

#[derive(Default)]
pub struct CaptureShared {
    pub latest: Mutex<Option<LatestFrame>>,
    pub frames_arrived: AtomicU64,
    pub closed: AtomicBool,
}

pub enum CaptureSource {
    Monitor(isize),
    Window(isize),
}

pub struct CaptureOptions {
    pub cursor: bool,
    pub fps: u32,
}

struct SendBox<T>(T);
unsafe impl<T> Send for SendBox<T> {}
unsafe impl<T> Sync for SendBox<T> {}

pub struct CaptureSession {
    session: GraphicsCaptureSession,
    pool: Direct3D11CaptureFramePool,
    item: GraphicsCaptureItem,
    arrived_token: i64,
    closed_token: i64,
    pub shared: Arc<CaptureShared>,
    pub initial_size: (u32, u32),
}

pub fn is_supported() -> bool {
    GraphicsCaptureSession::IsSupported().unwrap_or(false)
}

impl CaptureSession {
    /// Frames go to `shared`, which can outlive this session: a restarted capture continues there.
    pub fn start(gpu: &Gpu, source: &CaptureSource, opts: &CaptureOptions, shared: Arc<CaptureShared>) -> Result<Self> {
        if !is_supported() {
            return Err(anyhow!("Windows Graphics Capture is not supported on this system"));
        }
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        let item: GraphicsCaptureItem = unsafe {
            match source {
                CaptureSource::Monitor(h) => interop.CreateForMonitor(HMONITOR(*h as _)).context("CreateForMonitor")?,
                CaptureSource::Window(h) => interop.CreateForWindow(HWND(*h as _)).context("CreateForWindow")?,
            }
        };
        let size = item.Size()?;
        if size.Width <= 0 || size.Height <= 0 {
            return Err(anyhow!("capture target has no size"));
        }
        let fmt = DirectXPixelFormat::B8G8R8A8UIntNormalized;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&gpu.winrt, fmt, 2, size)?;
        let session = pool.CreateCaptureSession(&item)?;
        let _ = session.SetIsCursorCaptureEnabled(opts.cursor);
        // Windows 11: no yellow capture border.
        let _ = session.SetIsBorderRequired(false);
        if matches!(source, CaptureSource::Window(_)) {
            let _ = session.SetIncludeSecondaryWindows(true);
        }
        // Windows 11 24H2+: limit how often the compositor hands us frames.
        let fps = opts.fps.clamp(1, 1000) as i64;
        let _ = session.SetMinUpdateInterval(TimeSpan { Duration: 10_000_000 / fps });

        let st = SendBox((gpu.device.clone(), gpu.context.clone(), gpu.winrt.clone()));
        let sh = shared.clone();
        let last_size = Mutex::new(size);
        let handler = TypedEventHandler::<Direct3D11CaptureFramePool, windows::core::IInspectable>::new(
            move |pool, _| {
                let Some(pool) = pool.as_ref() else { return Ok(()) };
                let boxed = &st;
                let (device, context, winrt) = &boxed.0;
                let frame = match pool.TryGetNextFrame() {
                    Ok(f) => f,
                    Err(_) => return Ok(()),
                };
                let csize = frame.ContentSize()?;
                if csize.Width > 0 && csize.Height > 0 {
                    let surface = frame.Surface()?;
                    let access: IDirect3DDxgiInterfaceAccess = surface.cast()?;
                    let src: ID3D11Texture2D = unsafe { access.GetInterface()? };
                    let (sw, shh) = texture_size(&src);
                    let w = (csize.Width as u32).min(sw);
                    let h = (csize.Height as u32).min(shh);
                    let mut latest = sh.latest.lock();
                    let need_new = match latest.as_ref() {
                        Some(l) => l.width != w || l.height != h,
                        None => true,
                    };
                    if need_new {
                        match create_texture(
                            device,
                            w,
                            h,
                            DXGI_FORMAT_B8G8R8A8_UNORM,
                            D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET,
                            D3D11_USAGE_DEFAULT,
                            D3D11_CPU_ACCESS_FLAG(0),
                        ) {
                            Ok(t) => {
                                let seq = latest.as_ref().map(|l| l.seq).unwrap_or(0);
                                *latest = Some(LatestFrame { texture: t, width: w, height: h, seq })
                            }
                            Err(e) => {
                                log::error!("capture texture alloc failed: {e:#}");
                                return Ok(());
                            }
                        }
                    }
                    if let Some(l) = latest.as_mut() {
                        let bx = D3D11_BOX { left: 0, top: 0, front: 0, right: w, bottom: h, back: 1 };
                        unsafe { context.CopySubresourceRegion(&l.texture, 0, 0, 0, 0, &src, 0, Some(&bx)) };
                        l.seq += 1;
                    }
                    drop(latest);
                    sh.frames_arrived.fetch_add(1, Ordering::Relaxed);
                }
                drop(frame);
                let mut ls = last_size.lock();
                if csize.Width > 0 && csize.Height > 0 && (csize.Width != ls.Width || csize.Height != ls.Height) {
                    *ls = csize;
                    let _ = pool.Recreate(winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, SizeInt32 { Width: csize.Width, Height: csize.Height });
                }
                Ok(())
            },
        );
        let arrived_token = pool.FrameArrived(&handler)?;
        let sh2 = shared.clone();
        let closed_token = item.Closed(&TypedEventHandler::<GraphicsCaptureItem, windows::core::IInspectable>::new(move |_, _| {
            sh2.closed.store(true, Ordering::SeqCst);
            Ok(())
        }))?;
        session.StartCapture()?;
        Ok(Self {
            session,
            pool,
            item,
            arrived_token,
            closed_token,
            shared,
            initial_size: (size.Width as u32, size.Height as u32),
        })
    }

    pub fn latest(&self) -> Option<LatestFrame> {
        self.shared.latest.lock().clone()
    }
}

impl Drop for CaptureSession {
    fn drop(&mut self) {
        let _ = self.pool.RemoveFrameArrived(self.arrived_token);
        let _ = self.item.RemoveClosed(self.closed_token);
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}
