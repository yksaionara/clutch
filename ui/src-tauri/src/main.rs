//! Clutch window. A thin WebView2 shell that connects to the already-running recorder
//! service (clutch.exe). It never records anything itself, and when it is closed the whole
//! process exits, so no browser engine stays in memory while you play.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::Serialize;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Serialize, Clone)]
struct Connection {
    api: String,
    token: String,
    page: Option<String>,
}

fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_else(|| PathBuf::from("."))
}

fn service_file() -> PathBuf {
    let dir = exe_dir();
    if dir.join("portable").exists() || dir.join("portable.txt").exists() {
        return dir.join("data").join("service.json");
    }
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or(dir);
    appdata.join("Clutch").join("service.json")
}

fn read_service() -> Option<Connection> {
    let text = std::fs::read_to_string(service_file()).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    // A crash can leave a stale file behind: make sure something is really listening.
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], v["port"].as_u64()? as u16));
    std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(400)).ok()?;
    Some(Connection { api: format!("http://127.0.0.1:{}", v["port"].as_u64()?), token: v["token"].as_str()?.to_string(), page: None })
}

/// Finds the running recorder (env vars when launched by it, otherwise service.json), and
/// starts it in the background if it is not running.
#[tauri::command]
fn connection() -> Result<Connection, String> {
    if let (Ok(api), Ok(token)) = (std::env::var("CLUTCH_API"), std::env::var("CLUTCH_TOKEN")) {
        return Ok(Connection { api, token, page: std::env::var("CLUTCH_PAGE").ok() });
    }
    if let Some(c) = read_service() {
        return Ok(c);
    }
    let service = exe_dir().join("clutch.exe");
    std::process::Command::new(&service).arg("--background").spawn().map_err(|e| format!("Couldn't start the Clutch recorder ({}): {e}", service.display()))?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(250));
        if let Some(c) = read_service() {
            return Ok(c);
        }
    }
    Err("The Clutch recorder did not start.".into())
}

/// How much memory the browser engine may use right now.
#[derive(Clone, Copy, PartialEq)]
enum Activity {
    /// In front of the user.
    Active,
    /// Visible but not in use (e.g. on a second monitor while playing): drop caches.
    Background,
    /// Minimised: the page is frozen and its memory handed back to Windows.
    Suspended,
}

static CURRENT: Mutex<Activity> = Mutex::new(Activity::Active);

/// Hands unused memory of this window (our process and the browser engine it started) back to
/// Windows. Anything still needed is mapped back in on demand.
fn trim_memory() {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
    use windows::Win32::System::Threading::*;
    let mut tree = vec![std::process::id()];
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut all = Vec::new();
        let mut more = Process32FirstW(snap, &mut e).is_ok();
        while more {
            let n = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
            all.push((e.th32ProcessID, e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..n]).eq_ignore_ascii_case("msedgewebview2.exe")));
            more = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
        let mut i = 0;
        while i < tree.len() {
            let parent = tree[i];
            tree.extend(all.iter().filter(|(pid, p, web)| *web && *p == parent && *pid != parent).map(|x| x.0));
            i += 1;
        }
        for pid in tree {
            if let Ok(h) = OpenProcess(PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                let _ = EmptyWorkingSet(h);
                let _ = CloseHandle(h);
            }
        }
    }
}

fn set_activity(win: &tauri::WebviewWindow, to: Activity) {
    if std::mem::replace(&mut *CURRENT.lock().unwrap(), to) == to {
        return;
    }
    if to != Activity::Active {
        // Give the page a moment to settle; skip it if you came straight back.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(3));
            if *CURRENT.lock().unwrap() == to {
                trim_memory();
            }
        });
    }
    let _ = win.with_webview(move |view| {
        use webview2_com::Microsoft::Web::WebView2::Win32::*;
        use windows_core::Interface;
        // Every call is optional: older WebView2 runtimes simply keep their defaults.
        unsafe {
            let controller = view.controller();
            let Ok(core) = controller.CoreWebView2() else { return };
            let _ = controller.SetIsVisible(to != Activity::Suspended);
            if let Ok(w) = core.cast::<ICoreWebView2_3>() {
                if to == Activity::Suspended {
                    let done = webview2_com::TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(())));
                    let _ = w.TrySuspend(&done);
                } else {
                    let _ = w.Resume();
                }
            }
            if let Ok(w) = core.cast::<ICoreWebView2_19>() {
                let level = if to == Activity::Active { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW };
                let _ = w.SetMemoryUsageTargetLevel(level);
            }
        }
    });
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            use tauri::Manager;
            // Fit the window on small or portrait monitors.
            if let Some(win) = app.get_webview_window("main") {
                if let Ok(Some(mon)) = win.current_monitor() {
                    let scale = mon.scale_factor();
                    let area = mon.work_area().size.to_logical::<f64>(scale);
                    let (w, h) = (1280f64.min(area.width * 0.94), 820f64.min(area.height * 0.92));
                    let _ = win.set_size(tauri::LogicalSize::new(w.max(800.0), h.max(560.0)));
                    let _ = win.center();
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            use tauri::{Manager, WindowEvent};
            // While a focus event is being delivered, is_focused() still gives the old answer.
            let focused = match event {
                WindowEvent::Focused(f) => *f,
                WindowEvent::Resized(_) => window.is_focused().unwrap_or(true),
                _ => return,
            };
            if let Some(win) = window.app_handle().get_webview_window(window.label()) {
                let to = if win.is_minimized().unwrap_or(false) {
                    Activity::Suspended
                } else if focused {
                    Activity::Active
                } else {
                    Activity::Background
                };
                set_activity(&win, to);
            }
        })
        .invoke_handler(tauri::generate_handler![connection])
        .run(tauri::generate_context!())
        .expect("error while running Clutch");
}
