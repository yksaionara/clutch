//! Direct3D 11 device creation. One device is shared by capture, colour conversion and the
//! hardware encoder so frames never leave GPU memory.

use anyhow::{anyhow, Context, Result};
use serde::Serialize;
use windows::core::Interface;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11DeviceFromDXGIDevice;

pub const VENDOR_NVIDIA: u32 = 0x10DE;
pub const VENDOR_AMD: u32 = 0x1002;
pub const VENDOR_INTEL: u32 = 0x8086;
const VENDOR_MICROSOFT: u32 = 0x1414;

#[derive(Clone, Debug, Serialize)]
pub struct AdapterInfo {
    pub name: String,
    pub vendor_id: u32,
    pub device_id: u32,
    pub dedicated_vram_mb: u64,
}

impl AdapterInfo {
    pub fn vendor(&self) -> &'static str {
        match self.vendor_id {
            VENDOR_NVIDIA => "nvidia",
            VENDOR_AMD => "amd",
            VENDOR_INTEL => "intel",
            _ => "other",
        }
    }
}

pub struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    pub winrt: IDirect3DDevice,
    pub adapter: AdapterInfo,
}

// ID3D11Device is free threaded. The immediate context is made thread safe through
// ID3D11Multithread::SetMultithreadProtected below, which is also what FFmpeg relies on.
unsafe impl Send for Gpu {}
unsafe impl Sync for Gpu {}

fn adapter_info(adapter: &IDXGIAdapter1) -> Result<AdapterInfo> {
    let desc = unsafe { adapter.GetDesc1()? };
    let end = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
    Ok(AdapterInfo {
        name: String::from_utf16_lossy(&desc.Description[..end]),
        vendor_id: desc.VendorId,
        device_id: desc.DeviceId,
        dedicated_vram_mb: (desc.DedicatedVideoMemory / (1024 * 1024)) as u64,
    })
}

/// Lists hardware adapters (excluding the Microsoft Basic Render Driver).
pub fn list_adapters() -> Result<Vec<AdapterInfo>> {
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1()? };
    let mut out = Vec::new();
    let mut i = 0;
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(i) } {
        i += 1;
        let info = adapter_info(&adapter)?;
        if info.vendor_id != VENDOR_MICROSOFT {
            out.push(info);
        }
    }
    Ok(out)
}

fn adapter_owns_monitor(adapter: &IDXGIAdapter1, monitor: HMONITOR) -> bool {
    let mut j = 0;
    while let Ok(output) = unsafe { adapter.EnumOutputs(j) } {
        j += 1;
        if let Ok(desc) = unsafe { output.GetDesc() } {
            if desc.Monitor == monitor {
                return true;
            }
        }
    }
    false
}

/// Creates the shared device. Prefers the adapter that drives `monitor` (avoids cross-adapter
/// copies), otherwise the first discrete hardware adapter.
pub fn create_gpu(monitor: Option<HMONITOR>) -> Result<Gpu> {
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1()? };
    let mut adapters = Vec::new();
    let mut i = 0;
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(i) } {
        i += 1;
        let info = adapter_info(&adapter)?;
        if info.vendor_id == VENDOR_MICROSOFT {
            continue;
        }
        adapters.push((adapter, info));
    }
    if adapters.is_empty() {
        return Err(anyhow!("no hardware Direct3D 11 adapter found"));
    }
    let mut chosen = None;
    if let Some(m) = monitor {
        chosen = adapters.iter().position(|(a, _)| adapter_owns_monitor(a, m));
    }
    let idx = chosen.unwrap_or_else(|| {
        // Prefer the adapter with the most dedicated VRAM (usually the discrete GPU).
        adapters
            .iter()
            .enumerate()
            .max_by_key(|(_, (_, info))| info.dedicated_vram_mb)
            .map(|(i, _)| i)
            .unwrap_or(0)
    });
    let (adapter, info) = adapters.swap_remove(idx);

    let mut device = None;
    let mut context = None;
    let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
    unsafe {
        D3D11CreateDevice(
            &adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .context("D3D11CreateDevice")?;
    }
    let device: ID3D11Device = device.ok_or_else(|| anyhow!("no device"))?;
    let context: ID3D11DeviceContext = context.ok_or_else(|| anyhow!("no context"))?;
    if let Ok(mt) = context.cast::<ID3D11Multithread>() {
        unsafe {
            let _ = mt.SetMultithreadProtected(true);
        }
    }
    let dxgi: IDXGIDevice = device.cast()?;
    // GPU scheduling priority relative to other processes (-7..7). Negative values make the
    // recorder yield to the game when the GPU is saturated.
    let prio = gpu_priority();
    if prio != 0 {
        unsafe {
            let _ = dxgi.SetGPUThreadPriority(prio);
        }
    }
    let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)? };
    let winrt: IDirect3DDevice = inspectable.cast()?;
    Ok(Gpu { device, context, winrt, adapter: info })
}

static GPU_PRIORITY: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(i32::MIN);

/// Sets the GPU priority used for devices created afterwards (-7..=7, 0 = default).
pub fn set_gpu_priority(p: i32) {
    GPU_PRIORITY.store(p.clamp(-7, 7), std::sync::atomic::Ordering::Relaxed);
}

fn gpu_priority() -> i32 {
    let v = GPU_PRIORITY.load(std::sync::atomic::Ordering::Relaxed);
    if v != i32::MIN {
        return v;
    }
    std::env::var("CLUTCH_GPU_PRIORITY").ok().and_then(|s| s.parse().ok()).unwrap_or(0)
}

pub fn create_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT,
    bind: D3D11_BIND_FLAG,
    usage: D3D11_USAGE,
    cpu: D3D11_CPU_ACCESS_FLAG,
) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: usage,
        BindFlags: bind.0 as u32,
        CPUAccessFlags: cpu.0 as u32,
        MiscFlags: 0,
    };
    let mut tex = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut tex))? };
    tex.ok_or_else(|| anyhow!("CreateTexture2D returned null"))
}

pub fn texture_size(tex: &ID3D11Texture2D) -> (u32, u32) {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { tex.GetDesc(&mut desc) };
    (desc.Width, desc.Height)
}
