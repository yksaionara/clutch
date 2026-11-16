//! Clutch window. A thin WebView2 shell that connects to the already-running recorder
//! service (clutch.exe). It never records anything itself, and when it is closed the whole
//! process exits, so no browser engine stays in memory while you play.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::Serialize;
use std::path::PathBuf;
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
        .invoke_handler(tauri::generate_handler![connection])
        .run(tauri::generate_context!())
        .expect("error while running Clutch");
}
