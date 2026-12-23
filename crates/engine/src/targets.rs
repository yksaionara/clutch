//! Enumerates capturable monitors and windows.

use serde::{Deserialize, Serialize};
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CaptureTarget {
    /// A monitor identified by its GDI device name (e.g. `\\.\DISPLAY1`). `None` = primary.
    Monitor { device: Option<String> },
    /// A specific window handle (only valid for the current session).
    Window { hwnd: isize },
}

impl Default for CaptureTarget {
    fn default() -> Self {
        CaptureTarget::Monitor { device: None }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct MonitorInfo {
    pub device: String,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub primary: bool,
    #[serde(skip)]
    pub handle: isize,
}

#[derive(Clone, Debug, Serialize)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub title: String,
    pub pid: u32,
    pub exe: String,
    pub width: u32,
    pub height: u32,
}

pub fn list_monitors() -> Vec<MonitorInfo> {
    unsafe extern "system" fn cb(hmon: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        let list = &mut *(data.0 as *mut Vec<MonitorInfo>);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmon, &mut info as *mut _ as *mut MONITORINFO).as_bool() {
            let end = info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len());
            let device = String::from_utf16_lossy(&info.szDevice[..end]);
            let r = info.monitorInfo.rcMonitor;
            let mut mode = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
            let mut hz = 60;
            if EnumDisplaySettingsW(windows::core::PCWSTR(info.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode).as_bool() {
                hz = mode.dmDisplayFrequency.max(1);
            }
            let idx = list.len() + 1;
            list.push(MonitorInfo {
                name: format!("Display {} ({}x{} @ {}Hz)", idx, r.right - r.left, r.bottom - r.top, hz),
                device,
                x: r.left,
                y: r.top,
                width: (r.right - r.left) as u32,
                height: (r.bottom - r.top) as u32,
                refresh_hz: hz,
                primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
                handle: hmon.0 as isize,
            });
        }
        true.into()
    }
    let mut list: Vec<MonitorInfo> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut list as *mut _ as isize));
    }
    list
}

/// Resolves a monitor target to an HMONITOR, falling back to the primary monitor.
pub fn resolve_monitor(device: Option<&str>) -> Option<MonitorInfo> {
    let mons = list_monitors();
    if let Some(d) = device {
        if let Some(m) = mons.iter().find(|m| m.device.eq_ignore_ascii_case(d)) {
            return Some(m.clone());
        }
    }
    mons.iter().find(|m| m.primary).cloned().or_else(|| mons.first().cloned())
}

fn device_name(monitor: isize) -> Option<[u16; 32]> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    let ok = unsafe { GetMonitorInfoW(HMONITOR(monitor as _), &mut info as *mut _ as *mut MONITORINFO) }.as_bool();
    ok.then_some(info.szDevice)
}

/// Native size of the panel behind a GDI device, turned the way the desktop is, or `None` if
/// Windows shows other resolutions with black bars (or centered) instead of stretching them.
fn stretched_native_size(device: &[u16; 32]) -> Option<(u32, u32)> {
    use windows::Win32::Devices::Display::*;
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm).ok().ok()?;
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None).ok().ok()?;
        for p in paths.iter().take(np as usize) {
            let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            name.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            name.header.size = std::mem::size_of_val(&name) as u32;
            name.header.adapterId = p.sourceInfo.adapterId;
            name.header.id = p.sourceInfo.id;
            if DisplayConfigGetDeviceInfo(&mut name.header) != 0 || name.viewGdiDeviceName != *device {
                continue;
            }
            let t = &p.targetInfo;
            if t.scaling == DISPLAYCONFIG_SCALING_ASPECTRATIOCENTEREDMAX || t.scaling == DISPLAYCONFIG_SCALING_CENTERED {
                return None;
            }
            let mut pref = DISPLAYCONFIG_TARGET_PREFERRED_MODE::default();
            pref.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_PREFERRED_MODE;
            pref.header.size = std::mem::size_of_val(&pref) as u32;
            pref.header.adapterId = t.adapterId;
            pref.header.id = t.id;
            if DisplayConfigGetDeviceInfo(&mut pref.header) != 0 || pref.width == 0 || pref.height == 0 {
                return None;
            }
            let sideways = t.rotation == DISPLAYCONFIG_ROTATION_ROTATE90 || t.rotation == DISPLAYCONFIG_ROTATION_ROTATE270;
            return Some(if sideways { (pref.height, pref.width) } else { (pref.width, pref.height) });
        }
    }
    None
}

/// Shape (width:height) of a pixel on this monitor in its current mode: (1, 1) normally, wider
/// or narrower while a stretched resolution such as 1568x1080 on a 16:9 screen is active.
pub fn monitor_pixel_aspect(monitor: isize) -> (u32, u32) {
    let Some(device) = device_name(monitor) else { return (1, 1) };
    let mut mode = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
    if !unsafe { EnumDisplaySettingsW(windows::core::PCWSTR(device.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode) }.as_bool() {
        return (1, 1);
    }
    match stretched_native_size(&device) {
        Some(native) => crate::config::pixel_aspect((mode.dmPelsWidth, mode.dmPelsHeight), native),
        None => (1, 1),
    }
}

pub fn monitor_for_window(hwnd: isize) -> isize {
    unsafe { MonitorFromWindow(HWND(hwnd as _), MONITOR_DEFAULTTONEAREST).0 as isize }
}

pub fn window_title(hwnd: HWND) -> String {
    let mut buf = [0u16; 512];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

pub fn window_pid(hwnd: isize) -> u32 {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(HWND(hwnd as _), Some(&mut pid)) };
    pid
}

pub fn window_client_size(hwnd: isize) -> (u32, u32) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(HWND(hwnd as _), &mut r);
    }
    ((r.right - r.left).max(0) as u32, (r.bottom - r.top).max(0) as u32)
}

pub fn is_window_valid(hwnd: isize) -> bool {
    unsafe { IsWindow(Some(HWND(hwnd as _))).as_bool() }
}

fn is_capturable(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return false;
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if ex & WS_EX_TOOLWINDOW.0 != 0 {
            return false;
        }
        if GetAncestor(hwnd, GA_ROOT) != hwnd {
            return false;
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
        if cloaked != 0 {
            return false;
        }
    }
    !window_title(hwnd).trim().is_empty()
}

pub fn list_windows() -> Vec<WindowInfo> {
    unsafe extern "system" fn cb(hwnd: HWND, data: LPARAM) -> BOOL {
        let list = &mut *(data.0 as *mut Vec<HWND>);
        if is_capturable(hwnd) {
            list.push(hwnd);
        }
        true.into()
    }
    let mut hwnds: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut hwnds as *mut _ as isize));
    }
    let procs = crate::procs::snapshot();
    let own = std::process::id();
    hwnds
        .into_iter()
        .filter_map(|h| {
            let pid = window_pid(h.0 as isize);
            if pid == own {
                return None;
            }
            let (w, hgt) = window_client_size(h.0 as isize);
            if w < 64 || hgt < 64 {
                return None;
            }
            Some(WindowInfo {
                hwnd: h.0 as isize,
                title: window_title(h),
                pid,
                exe: procs.iter().find(|p| p.pid == pid).map(|p| p.exe.clone()).unwrap_or_default(),
                width: w,
                height: hgt,
            })
        })
        .collect()
}

/// Returns the largest visible top-level window owned by `pid`.
pub fn main_window_for_pid(pid: u32) -> Option<isize> {
    list_windows()
        .into_iter()
        .filter(|w| w.pid == pid)
        .max_by_key(|w| w.width as u64 * w.height as u64)
        .map(|w| w.hwnd)
}
