//! Synthetic "game" for measuring recorder impact on frame rate and frame pacing.
//!
//! Renders an uncapped, GPU-heavy full-screen shader in a borderless window covering the
//! primary monitor (flip-model swap chain, like modern games) and records every frame time.
//! Prints JSON with average FPS, 1% / 0.1% lows and frame-time spike counts.
//!
//!   clutch-bench.exe [seconds=20] [shader_iterations=96]

use anyhow::{anyhow, Result};
use windows::core::{s, w, PCSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Performance::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const SHADER: &str = r#"
cbuffer C : register(b0) { float time; float iters; float2 res; };
float4 vs(uint id : SV_VertexID) : SV_Position {
    float2 p = float2((id << 1) & 2, id & 2);
    return float4(p * float2(2, -2) + float2(-1, 1), 0, 1);
}
float4 ps(float4 pos : SV_Position) : SV_Target {
    float2 uv = pos.xy / res;
    float3 c = 0;
    float2 z = uv * 3.0 - 1.5;
    [loop] for (int i = 0; i < (int)iters; i++) {
        z = float2(z.x * z.x - z.y * z.y, 2.0 * z.x * z.y) + float2(sin(time * 0.3 + i * 0.01), cos(time * 0.2));
        z = frac(z * 0.5 + 0.5) * 2.0 - 1.0;
        c += 0.5 + 0.5 * cos(float3(0, 2, 4) + dot(z, z) * 3.0 + time);
    }
    return float4(c / iters, 1);
}
"#;

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_DESTROY {
        PostQuitMessage(0);
        return LRESULT(0);
    }
    DefWindowProcW(h, m, w, l)
}

unsafe fn compile(entry: PCSTR, target: PCSTR) -> Result<ID3DBlob> {
    let mut blob = None;
    let mut err = None;
    let r = D3DCompile(SHADER.as_ptr() as *const _, SHADER.len(), None, None, None, entry, target, 0, 0, &mut blob, Some(&mut err));
    if r.is_err() {
        let msg = err.map(|e| String::from_utf8_lossy(std::slice::from_raw_parts(e.GetBufferPointer() as *const u8, e.GetBufferSize())).into_owned()).unwrap_or_default();
        return Err(anyhow!("shader: {msg}"));
    }
    blob.ok_or_else(|| anyhow!("no blob"))
}

fn qpc() -> f64 {
    let (mut c, mut f) = (0i64, 0i64);
    unsafe {
        let _ = QueryPerformanceCounter(&mut c);
        let _ = QueryPerformanceFrequency(&mut f);
    }
    c as f64 / f as f64
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let secs: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(20.0);
    let iters: f32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(96.0);
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None)?.into();
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinst, lpszClassName: w!("ClutchBench"), ..Default::default() };
        RegisterClassW(&wc);
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let r = mi.rcMonitor;
        let (w, h) = ((r.right - r.left) as u32, (r.bottom - r.top) as u32);
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), w!("ClutchBench"), w!("Clutch Bench"), WS_POPUP | WS_VISIBLE, r.left, r.top, w as i32, h as i32, None, None, Some(hinst), None)?;

        let mut device = None;
        let mut ctx = None;
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut ctx))?;
        let device: ID3D11Device = device.unwrap();
        let ctx: ID3D11DeviceContext = ctx.unwrap();
        let factory: IDXGIFactory2 = CreateDXGIFactory1()?;
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: w,
            Height: h,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 3,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            ..Default::default()
        };
        let swap = factory.CreateSwapChainForHwnd(&device, hwnd, &desc, None, None)?;
        let back: ID3D11Texture2D = swap.GetBuffer(0)?;
        let mut rtv = None;
        device.CreateRenderTargetView(&back, None, Some(&mut rtv))?;
        let rtv = rtv.unwrap();
        let vsb = compile(s!("vs"), s!("vs_5_0"))?;
        let psb = compile(s!("ps"), s!("ps_5_0"))?;
        let mut vs = None;
        let mut ps = None;
        device.CreateVertexShader(std::slice::from_raw_parts(vsb.GetBufferPointer() as *const u8, vsb.GetBufferSize()), None, Some(&mut vs))?;
        device.CreatePixelShader(std::slice::from_raw_parts(psb.GetBufferPointer() as *const u8, psb.GetBufferSize()), None, Some(&mut ps))?;
        let cbd = D3D11_BUFFER_DESC { ByteWidth: 16, Usage: D3D11_USAGE_DYNAMIC, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32, ..Default::default() };
        let mut cb = None;
        device.CreateBuffer(&cbd, None, Some(&mut cb))?;
        let cb = cb.unwrap();
        let vp = D3D11_VIEWPORT { Width: w as f32, Height: h as f32, MaxDepth: 1.0, ..Default::default() };

        let start = qpc();
        let mut last = start;
        let mut frames: Vec<f64> = Vec::with_capacity(200_000);
        let warmup = 2.0;
        loop {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    break;
                }
                DispatchMessageW(&msg);
            }
            let now = qpc();
            if now - start > secs + warmup {
                break;
            }
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&cb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m))?;
            let data = [(now - start) as f32, iters, w as f32, h as f32];
            std::ptr::copy_nonoverlapping(data.as_ptr(), m.pData as *mut f32, 4);
            ctx.Unmap(&cb, 0);
            ctx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            ctx.RSSetViewports(Some(&[vp]));
            ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(vs.as_ref(), None);
            ctx.PSSetShader(ps.as_ref(), None);
            ctx.PSSetConstantBuffers(0, Some(&[Some(cb.clone())]));
            ctx.Draw(3, 0);
            let _ = swap.Present(0, DXGI_PRESENT(0));
            let t = qpc();
            if t - start > warmup {
                frames.push((t - last) * 1000.0);
            }
            last = t;
        }
        let _ = DestroyWindow(hwnd);

        let n = frames.len().max(1);
        let total: f64 = frames.iter().sum();
        let mut sorted = frames.clone();
        sorted.sort_by(|a, b| b.partial_cmp(a).unwrap());
        let low = |pct: f64| {
            let k = ((n as f64 * pct).ceil() as usize).max(1);
            1000.0 / (sorted[..k].iter().sum::<f64>() / k as f64)
        };
        let avg_ms = total / n as f64;
        let spikes = |thr: f64| frames.iter().filter(|&&f| f > avg_ms * thr).count();
        let result = serde_json::json!({
            "resolution": format!("{w}x{h}"),
            "frames": n,
            "avg_fps": (1000.0 / avg_ms * 10.0).round() / 10.0,
            "low_1pct_fps": (low(0.01) * 10.0).round() / 10.0,
            "low_01pct_fps": (low(0.001) * 10.0).round() / 10.0,
            "avg_frametime_ms": (avg_ms * 1000.0).round() / 1000.0,
            "max_frametime_ms": (sorted[0] * 100.0).round() / 100.0,
            "spikes_over_2x_avg": spikes(2.0),
            "spikes_over_4x_avg": spikes(4.0),
        });
        println!("{result}");
    }
    Ok(())
}
