//! Update checker and installer (GitHub Releases).
//!
//! Installed copies update themselves (`start_auto`). Updating downloads the release's setup
//! executable and verifies its SHA-256 against the checksum file published with the release.
//! With the window open, a small separate one (clutch-ui in updater mode) shows the progress,
//! runs the setup silently and opens the new Clutch; otherwise it all happens unseen. Updates
//! are never installed while a game is running or a recording is in progress.

use crate::app::App;
use crate::util;
use anyhow::{anyhow, Result};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const REPO: &str = "yksaionara/clutch";

#[derive(Serialize, Clone, Debug)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub available: bool,
    pub notes: String,
    pub page: String,
    pub asset_url: String,
    pub asset_name: String,
    pub checksum_url: String,
    pub size: u64,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(60))).http_status_as_error(false).build().into()
}

/// Compares dotted versions numerically ("0.10.0" > "0.9.3"). Pre-release suffixes sort lower.
pub fn is_newer(latest: &str, current: &str) -> bool {
    let parse = |v: &str| -> (Vec<u64>, bool) {
        let v = v.trim().trim_start_matches('v');
        let (core, pre) = v.split_once('-').map(|(a, _)| (a, true)).unwrap_or((v, false));
        (core.split('.').map(|p| p.parse().unwrap_or(0)).collect(), pre)
    };
    let (a, apre) = parse(latest);
    let (b, bpre) = parse(current);
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    !apre && bpre
}

fn releases_url() -> String {
    // Lets development builds run the whole update against a local server.
    #[cfg(debug_assertions)]
    if let Ok(u) = std::env::var("CLUTCH_UPDATE_URL") {
        return u;
    }
    format!("https://api.github.com/repos/{REPO}/releases/latest")
}

pub fn check(app: &App) -> Result<UpdateInfo> {
    let mut r = agent()
        .get(&releases_url())
        .header("User-Agent", "Clutch-Updater")
        .header("Accept", "application/vnd.github+json")
        .call()?;
    if r.status().as_u16() == 404 {
        return Err(anyhow!("no releases published yet"));
    }
    if r.status().as_u16() >= 400 {
        return Err(anyhow!("GitHub returned {}", r.status()));
    }
    let v: Value = r.body_mut().read_json()?;
    let latest = v["tag_name"].as_str().unwrap_or("").trim_start_matches('v').to_string();
    let assets = v["assets"].as_array().cloned().unwrap_or_default();
    let setup = assets.iter().find(|a| {
        let n = a["name"].as_str().unwrap_or("").to_ascii_lowercase();
        n.ends_with(".exe") && n.contains("setup")
    });
    let name = setup.and_then(|a| a["name"].as_str()).unwrap_or("").to_string();
    let checksum = assets.iter().find(|a| a["name"].as_str().map(|n| n.eq_ignore_ascii_case(&format!("{name}.sha256"))).unwrap_or(false));
    let info = UpdateInfo {
        current: crate::app::VERSION.to_string(),
        available: !latest.is_empty() && is_newer(&latest, crate::app::VERSION) && setup.is_some(),
        latest,
        notes: v["body"].as_str().unwrap_or("").chars().take(4000).collect(),
        page: v["html_url"].as_str().unwrap_or("").to_string(),
        asset_url: setup.and_then(|a| a["browser_download_url"].as_str()).unwrap_or("").to_string(),
        asset_name: name,
        checksum_url: checksum.and_then(|a| a["browser_download_url"].as_str()).unwrap_or("").to_string(),
        size: setup.and_then(|a| a["size"].as_u64()).unwrap_or(0),
    };
    *app.update.write() = Some(info.clone());
    app.events.emit("update", json!(info));
    Ok(info)
}

/// What the update window shows. Phases: "downloading", "verifying", "ready" (the window runs
/// the installer now), "error" and "idle".
#[derive(Serialize, Clone, Debug, Default)]
pub struct Progress {
    pub phase: &'static str,
    pub received: u64,
    pub total: u64,
    pub error: String,
}

struct Run {
    cancel: Arc<AtomicBool>,
    progress: Arc<Mutex<Progress>>,
}

static RUN: Mutex<Option<Run>> = Mutex::new(None);

pub fn progress() -> Progress {
    RUN.lock().as_ref().map(|r| r.progress.lock().clone()).unwrap_or(Progress { phase: "idle", ..Default::default() })
}

pub fn cancel() {
    if let Some(r) = RUN.lock().take() {
        r.cancel.store(true, Ordering::SeqCst);
    }
}

fn blocked(app: &App) -> Option<&'static str> {
    if app.game_active() {
        Some("Close your game first. Updates never install while you're playing.")
    } else if app.state.read().recording_kind.is_some() {
        Some("Stop the current recording first.")
    } else {
        None
    }
}

/// A development build with its own update server may test updating from a portable copy.
fn testing() -> bool {
    cfg!(debug_assertions) && std::env::var_os("CLUTCH_UPDATE_URL").is_some()
}

/// An empty folder for the download.
fn update_dir(name: &str) -> Result<PathBuf> {
    let dir = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&dir)?;
    // Left over from earlier updates. Files still in use simply stay until next time.
    for e in std::fs::read_dir(&dir)?.flatten() {
        let _ = if e.path().is_dir() { std::fs::remove_dir_all(e.path()) } else { std::fs::remove_file(e.path()) };
    }
    Ok(dir)
}

/// Starts an update: downloads and verifies the new version in the background. `window` opens
/// the update window, which shows the progress, runs the installer and reopens Clutch.
pub fn start(app: &Arc<App>, window: bool) -> Result<()> {
    if app.paths.portable && !testing() {
        return Err(anyhow!("This is the portable version. Download the new zip from the releases page instead."));
    }
    if let Some(why) = blocked(app) {
        return Err(anyhow!(why));
    }
    let info = match app.update.read().clone() {
        Some(i) if i.available => Some(i),
        _ => None,
    };
    let info = match info {
        Some(i) => i,
        None => check(app)?,
    };
    if !info.available {
        return Err(anyhow!("You're already on the latest version."));
    }
    if info.checksum_url.is_empty() {
        return Err(anyhow!("This release is missing its checksum file, so it can't be installed safely."));
    }
    cancel();
    let dir = update_dir("ClutchUpdate")?;
    let setup = dir.join(util::sanitize_filename(&info.asset_name));
    if window {
        open_window(app, &dir, &setup, &info)?;
    }
    let run = Run { cancel: Arc::new(AtomicBool::new(false)), progress: Arc::new(Mutex::new(Progress { phase: "downloading", total: info.size, ..Default::default() })) };
    let (cancel, progress) = (run.cancel.clone(), run.progress.clone());
    *RUN.lock() = Some(run);
    let app = app.clone();
    std::thread::spawn(move || {
        let r = fetch(&info, &setup, &cancel, &progress).and_then(|_| match blocked(&app) {
            Some(why) => Err(anyhow!(why)),
            None => Ok(()),
        });
        if cancel.load(Ordering::SeqCst) {
            return;
        }
        let mut p = progress.lock();
        match r {
            Ok(()) => {
                log::info!("update {} downloaded and verified", info.latest);
                p.phase = "ready";
            }
            Err(e) => {
                log::warn!("update failed: {e:#}");
                p.phase = "error";
                p.error = format!("{e}");
            }
        }
    });
    Ok(())
}

/// Copies clutch-ui.exe outside the install folder, so it can keep running while the installer
/// replaces the real one.
fn copy_window(app: &App, dir: &Path) -> Result<PathBuf> {
    let exe = dir.join(format!("clutch-update-{}.exe", util::random_id(6)));
    std::fs::copy(app.paths.tool("clutch-ui.exe"), &exe)?;
    Ok(exe)
}

fn open_window(app: &App, dir: &Path, setup: &Path, info: &UpdateInfo) -> Result<()> {
    let exe = copy_window(app, dir)?;
    std::process::Command::new(&exe)
        .current_dir(dir)
        .arg("--updater")
        .arg(setup)
        .arg(&app.paths.exe_dir)
        .args([&info.current, &info.latest])
        .env("CLUTCH_API", format!("http://127.0.0.1:{}", app.port.load(Ordering::Relaxed)))
        .env("CLUTCH_TOKEN", &app.token)
        .spawn()?;
    Ok(())
}

/// Downloads the installer to `target`, which only exists once its checksum matched.
fn fetch(info: &UpdateInfo, target: &Path, cancel: &AtomicBool, progress: &Mutex<Progress>) -> Result<()> {
    let offline = |_| anyhow!("Couldn't reach the download server. Check your internet connection and try again.");
    // No overall limit: slow connections are fine as long as data keeps arriving.
    let a: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_per_read(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .build()
        .into();
    let get = |url: &str| -> Result<ureq::http::Response<ureq::Body>> {
        let r = a.get(url).header("User-Agent", "Clutch-Updater").call().map_err(offline)?;
        if r.status().as_u16() >= 400 {
            return Err(anyhow!("The download failed (error {}). Try again in a minute.", r.status().as_u16()));
        }
        Ok(r)
    };
    let expected = parse_checksum(&get(&info.checksum_url)?.body_mut().read_to_string()?).ok_or_else(|| anyhow!("The release's checksum file can't be read."))?;
    let part = target.with_extension(format!("{}.part", util::random_id(6)));
    let result = (|| {
        let mut r = get(&info.asset_url)?;
        let mut body = r.body_mut().with_config().limit(1 << 31).reader();
        let mut f = std::fs::File::create(&part)?;
        let mut buf = vec![0u8; 128 * 1024];
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(anyhow!("cancelled"));
            }
            let n = body.read(&mut buf).map_err(|_| anyhow!("The connection dropped during the download. Try again."))?;
            if n == 0 {
                break;
            }
            f.write_all(&buf[..n])?;
            progress.lock().received += n as u64;
        }
        drop(f);
        progress.lock().phase = "verifying";
        if util::sha256_file(&part)? != expected {
            return Err(anyhow!("The download was damaged, so it wasn't installed. Try again."));
        }
        std::fs::rename(&part, target)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

/// Reads the hash from "<sha256>  <file name>".
fn parse_checksum(text: &str) -> Option<String> {
    let h = text.trim_start_matches('\u{feff}').split_whitespace().next()?.to_ascii_lowercase();
    (h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())).then_some(h)
}

const HOUR: Duration = Duration::from_secs(3600);
/// How often the background thread looks at whether an update could go in now.
const TICK: Duration = Duration::from_secs(if cfg!(debug_assertions) { 2 } else { 20 });
/// Ticks in a row without anything to interrupt before a quiet install.
const CALM_TICKS: u32 = 3;

/// How often this version was tried, kept on disk because installing restarts Clutch.
#[derive(Serialize, Deserialize, Clone, Default)]
struct Attempts {
    version: String,
    count: u32,
    at: i64,
}

impl Attempts {
    fn load(app: &App) -> Self {
        std::fs::read(app.paths.data.join("update-attempts.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// An update that keeps failing must not restart Clutch over and over: an hour between the
    /// first tries, then once a day.
    fn allows(&self, version: &str, now: i64) -> bool {
        let wait = match self.count {
            _ if self.version != version => 0,
            0 => 0,
            1 | 2 => HOUR.as_millis() as i64,
            _ => 24 * HOUR.as_millis() as i64,
        };
        now - self.at >= wait
    }

    /// Fails when it can't be saved; then nothing may be installed, or it could repeat forever.
    fn add(app: &App, version: &str) -> Result<()> {
        let old = Self::load(app);
        let count = if old.version == version { old.count + 1 } else { 1 };
        let new = Attempts { version: version.into(), count, at: util::now_ms() };
        Ok(std::fs::write(app.paths.data.join("update-attempts.json"), serde_json::to_vec(&new)?)?)
    }
}

/// Only a copy the installer put there updates itself: not a portable or a self-built one.
fn installs_itself(app: &App) -> bool {
    testing() || (!app.paths.portable && app.paths.exe_dir.join("unins000.exe").exists())
}

fn window_open(app: &App) -> bool {
    app.ui_child.lock().as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None)))
}

/// Something a restart would interrupt.
fn in_use(app: &App) -> bool {
    blocked(app).is_some()
        || app.state.read().saving
        || window_open(app)
        || app.jobs.list().iter().any(|j| matches!(j.state.as_str(), "queued" | "running" | "paused"))
        // It may be a game Clutch didn't recognise.
        || util::fullscreen_app()
        || matches!(progress().phase, "downloading" | "verifying" | "ready")
}

/// Installs without showing anything. A helper outside the install folder runs the setup and
/// starts the recorder again if that fails.
fn install_quietly(app: &App, setup: &Path) -> Result<()> {
    let helper = copy_window(app, setup.parent().ok_or_else(|| anyhow!("no folder"))?)?;
    std::process::Command::new(&helper).current_dir(std::env::temp_dir()).arg("--install").arg(setup).arg(&app.paths.exe_dir).spawn()?;
    Ok(())
}

/// Keeps Clutch up to date by itself. Checks at start and then every hour. An update found right
/// as Clutch is opened goes in straight away with the update window; otherwise it is installed
/// quietly as soon as nothing is in use.
pub fn start_auto(app: &Arc<App>) {
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(5));
        let mut next_check = Instant::now();
        let mut next_download = Instant::now();
        let mut launching = true;
        let mut calm = 0;
        let mut ready: Option<(String, PathBuf)> = None;
        while !app.quit.load(Ordering::Relaxed) {
            if Instant::now() >= next_check && !app.game_active() {
                let known = app.update.read().as_ref().filter(|i| i.available).map(|i| i.latest.clone());
                next_check = Instant::now() + match check(&app) {
                    Ok(i) => {
                        if i.available && known.as_ref() != Some(&i.latest) {
                            log::info!("update available: {}", i.latest);
                            if !installs_itself(&app) {
                                crate::winmain::balloon(&app, "Clutch update available", &format!("Version {} is out. Download it from the releases page.", i.latest));
                            }
                        }
                        HOUR
                    }
                    Err(e) => {
                        log::info!("update check failed: {e:#}");
                        HOUR / 6
                    }
                };
            }
            let info = app.update.read().clone().filter(|i| i.available && installs_itself(&app) && Attempts::load(&app).allows(&i.latest, util::now_ms()));
            if let Some(info) = info {
                let opening = std::mem::take(&mut launching) && app.started.elapsed() < Duration::from_secs(30) && window_open(&app);
                if opening && blocked(&app).is_none() {
                    log::info!("updating to {} while opening", info.latest);
                    match Attempts::add(&app, &info.latest).and_then(|_| start(&app, true)) {
                        // The update window opens Clutch again when it's done.
                        Ok(()) => {
                            if let Some(mut c) = app.ui_child.lock().take() {
                                let _ = c.kill();
                            }
                        }
                        Err(e) => log::warn!("update couldn't start: {e:#}"),
                    }
                }
                calm = if in_use(&app) { 0 } else { calm + 1 };
                if calm >= CALM_TICKS {
                    let have = ready.as_ref().is_some_and(|(v, p)| *v == info.latest && p.exists());
                    if !have && Instant::now() >= next_download {
                        next_download = Instant::now() + HOUR;
                        let got = update_dir("ClutchUpdateAuto").and_then(|dir| {
                            let setup = dir.join(util::sanitize_filename(&info.asset_name));
                            fetch(&info, &setup, &app.quit, &Mutex::default()).map(|_| setup)
                        });
                        match got {
                            Ok(p) => ready = Some((info.latest.clone(), p)),
                            Err(e) => log::warn!("update download failed: {e:#}"),
                        }
                    }
                    // The download took a while, so look again.
                    if let Some((_, setup)) = ready.as_ref().filter(|(v, p)| *v == info.latest && p.exists() && !in_use(&app)) {
                        log::info!("installing update {} quietly", info.latest);
                        match Attempts::add(&app, &info.latest).and_then(|_| install_quietly(&app, setup)) {
                            Ok(()) => return, // the setup closes and restarts Clutch
                            Err(e) => log::warn!("update couldn't be installed: {e:#}"),
                        }
                        calm = 0;
                    }
                }
            }
            std::thread::sleep(TICK);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{is_newer, parse_checksum, Attempts};
    #[test]
    fn a_failing_update_is_not_retried_in_a_loop() {
        let h = 3_600_000;
        let tried = |count| Attempts { version: "0.6.0".into(), count, at: 1000 * h };
        assert!(Attempts::default().allows("0.6.0", 1000 * h));
        assert!(!tried(1).allows("0.6.0", 1000 * h + 60_000));
        assert!(tried(1).allows("0.6.0", 1001 * h));
        assert!(!tried(3).allows("0.6.0", 1023 * h));
        assert!(tried(3).allows("0.6.0", 1024 * h));
        assert!(tried(3).allows("0.6.1", 1000 * h), "a newer version starts over");
    }
    #[test]
    fn checksums() {
        let h = "A".repeat(64);
        assert_eq!(parse_checksum(&format!("{h}  Clutch-Setup-1.0.0.exe")), Some("a".repeat(64)));
        assert_eq!(parse_checksum(&h[..63]), None);
        assert_eq!(parse_checksum("<html>not found</html>"), None);
        assert_eq!(parse_checksum(""), None);
    }
    #[test]
    fn versions() {
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(is_newer("0.10.0", "0.9.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0-beta", "0.1.0"));
        assert!(is_newer("0.1.0", "0.1.0-beta"));
    }
}
