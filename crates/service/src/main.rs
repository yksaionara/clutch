//! Clutch — lightweight game clipping for Windows.
//!
//! `clutch.exe` is the background recorder: tray icon, hotkeys, capture/encode engine, clip
//! library and local API. The window UI (`clutch-ui.exe`) is a separate process that only
//! runs while it is open and connects to this one.
//!
//! Usage: clutch.exe [--background] [--save-replay] [--toggle-recording] [--quit]

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod app;
mod autoclip;
mod cloud;
mod db;
mod editor;
mod games;
mod hotkeys;
mod jobs;
mod lan;
mod logging;
mod media;
mod notify;
mod paths;
mod relay;
mod settings;
mod sounds;
mod storage;
mod tools;
mod update;
mod util;
mod valorant;
mod valorant_names;
mod voice;
mod winmain;

use std::time::Duration;
use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;

fn forward(paths: &paths::Paths, route: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(paths.service_file()) else { return false };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return false };
    let (Some(port), Some(token)) = (v["port"].as_u64(), v["token"].as_str()) else { return false };
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(5))).build().into();
    agent
        .post(&format!("http://127.0.0.1:{port}{route}"))
        .header("Authorization", &format!("Bearer {token}"))
        .send_json(serde_json::json!({}))
        .is_ok()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x.eq_ignore_ascii_case(a));
    let paths = paths::Paths::detect();

    // Single instance per user: a second launch forwards its command to the running recorder
    // (e.g. the Start-menu shortcut opens the window of the already-running service).
    // A portable copy has its own data folder, so it is its own instance.
    let name = if paths.portable { w!("Local\\ClutchRecorderSingletonPortable") } else { w!("Local\\ClutchRecorderSingleton") };
    let _mutex = unsafe { CreateMutexW(None, true, name) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let route = if has("--save-replay") {
            "/api/replay/save"
        } else if has("--toggle-recording") {
            "/api/recording/toggle"
        } else if has("--quit") {
            "/api/quit"
        } else if has("--background") {
            return;
        } else {
            "/api/ui/open"
        };
        for _ in 0..10 {
            if forward(&paths, route) {
                return;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        return;
    }
    if has("--quit") {
        return;
    }

    logging::init(paths.logs());
    log::info!("Clutch {} starting (portable={}, Windows build {})", app::VERSION, paths.portable, clutch_engine::os_build());
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    }

    let mut settings = settings::Settings::load(&paths);
    let first_run = !settings.first_run_done;
    if first_run {
        settings.first_run_done = true;
        let _ = settings.save(&paths);
    }
    let db = match db::Db::open(&paths.db_file()) {
        Ok(d) => d,
        Err(e) => {
            log::error!("cannot open library database: {e:#}");
            let bad = paths.db_file().with_extension("db.corrupt");
            let _ = std::fs::rename(paths.db_file(), &bad);
            db::Db::open(&paths.db_file()).expect("library database")
        }
    };
    let (tx, rx) = crossbeam_channel::unbounded();
    let app = app::App::new(paths.clone(), settings, db, tx);

    match api::start(&app) {
        Ok(port) => log::info!("API listening on 127.0.0.1:{port}"),
        Err(e) => log::error!("API failed to start: {e:#}"),
    }
    if let Err(e) = app::write_service_file(&app) {
        log::error!("service file: {e:#}");
    }
    storage::recover(&app);
    // A silent update runs the installer's "start with Windows" choice again; the setting wins.
    if !app.paths.portable && !app.settings.read().start_with_windows {
        let _ = util::set_autostart(false, &paths.exe_dir.join("clutch.exe"));
    }
    update::start_auto(&app);

    let ctl = {
        let a = app.clone();
        std::thread::Builder::new().name("clutch-controller".into()).spawn(move || app::run_controller(a, rx)).expect("controller")
    };
    if !has("--background") || first_run {
        app.open_ui(None);
    }
    winmain::run(app.clone());
    // Message loop ended (Exit from tray, shutdown, or quit request).
    if !app.quit.load(std::sync::atomic::Ordering::Relaxed) {
        app.send(app::Cmd::Quit);
    }
    let _ = ctl.join();
    log::info!("Clutch exited");
    logging::flush();
}
