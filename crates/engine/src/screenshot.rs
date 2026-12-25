//! Lossless PNG screenshots from the capture texture.

use crate::capture::{CaptureOptions, CaptureSession, CaptureSource};
use crate::d3d::{create_gpu, create_texture, Gpu};
use anyhow::{anyhow, Result};
use std::path::Path;
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

pub fn save_texture_png(gpu: &Gpu, tex: &ID3D11Texture2D, w: u32, h: u32, path: &Path) -> Result<(u32, u32)> {
    let staging = create_texture(&gpu.device, w, h, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_FLAG(0), D3D11_USAGE_STAGING, D3D11_CPU_ACCESS_READ)?;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    unsafe {
        let bx = D3D11_BOX { left: 0, top: 0, front: 0, right: w, bottom: h, back: 1 };
        gpu.context.CopySubresourceRegion(&staging, 0, 0, 0, 0, tex, 0, Some(&bx));
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        gpu.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
        let src = m.pData as *const u8;
        for y in 0..h as usize {
            let row = std::slice::from_raw_parts(src.add(y * m.RowPitch as usize), w as usize * 4);
            let dst = &mut rgba[y * w as usize * 4..(y + 1) * w as usize * 4];
            for x in 0..w as usize {
                dst[4 * x] = row[4 * x + 2];
                dst[4 * x + 1] = row[4 * x + 1];
                dst[4 * x + 2] = row[4 * x];
                dst[4 * x + 3] = 255;
            }
        }
        gpu.context.Unmap(&staging, 0);
    }
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("png.part");
    {
        let f = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        let mut enc = png::Encoder::new(f, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut wr = enc.write_header()?;
        wr.write_image_data(&rgba)?;
        wr.finish()?;
    }
    std::fs::rename(&tmp, path)?;
    Ok((w, h))
}

/// Captures a single frame without a running recorder.
pub fn screenshot_once(source: CaptureSource, monitor: isize, path: &Path) -> Result<(u32, u32)> {
    crate::audio::wasapi::com_init();
    let gpu = create_gpu(Some(windows::Win32::Graphics::Gdi::HMONITOR(monitor as _)))?;
    let cap = CaptureSession::start(&gpu, &source, &CaptureOptions { cursor: false, fps: 60 }, Default::default())?;
    let start = Instant::now();
    loop {
        if let Some(l) = cap.latest() {
            return save_texture_png(&gpu, &l.texture, l.width, l.height, path);
        }
        if start.elapsed() > Duration::from_secs(2) {
            return Err(anyhow!("no frame received from capture"));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Hashes 16 evenly spaced lines of a picture.
pub fn fingerprint(gpu: &Gpu, tex: &ID3D11Texture2D, w: u32, h: u32) -> Result<u64> {
    use std::hash::Hasher;
    const LINES: u32 = 16;
    let staging = create_texture(&gpu.device, w, LINES, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_FLAG(0), D3D11_USAGE_STAGING, D3D11_CPU_ACCESS_READ)?;
    unsafe {
        for i in 0..LINES {
            let y = (h * (2 * i + 1) / (2 * LINES)).min(h - 1);
            let line = D3D11_BOX { left: 0, top: y, front: 0, right: w, bottom: y + 1, back: 1 };
            gpu.context.CopySubresourceRegion(&staging, 0, 0, i, 0, tex, 0, Some(&line));
        }
        gpu.context.Flush();
        // Waiting inside Map would hold up the video thread, which shares this context.
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        let mut tries = 0;
        while let Err(e) = gpu.context.Map(&staging, 0, D3D11_MAP_READ, D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32, Some(&mut m)) {
            tries += 1;
            if tries > 100 {
                return Err(e.into());
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        for i in 0..LINES as usize {
            hash.write(std::slice::from_raw_parts((m.pData as *const u8).add(i * m.RowPitch as usize), w as usize * 4));
        }
        gpu.context.Unmap(&staging, 0);
        Ok(hash.finish())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs a graphics card"]
    fn the_fingerprint_follows_the_picture() {
        let gpu = crate::d3d::create_gpu(None).unwrap();
        let tex = create_texture(&gpu.device, 1920, 1080, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_RENDER_TARGET, D3D11_USAGE_DEFAULT, D3D11_CPU_ACCESS_FLAG(0)).unwrap();
        let mut view = None;
        unsafe { gpu.device.CreateRenderTargetView(&tex, None, Some(&mut view)).unwrap() };
        let paint = |v: f32| {
            unsafe { gpu.context.ClearRenderTargetView(view.as_ref().unwrap(), &[v, v, v, 1.0]) };
            fingerprint(&gpu, &tex, 1920, 1080).unwrap()
        };
        let t = std::time::Instant::now();
        let (a, b, c) = (paint(0.2), paint(0.2), paint(0.3));
        println!("three fingerprints in {:?}", t.elapsed());
        assert!(a == b && a != c);
    }
}
