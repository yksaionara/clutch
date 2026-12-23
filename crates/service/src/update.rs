//! Update checker and installer (GitHub Releases).
//!
//! Checking is opt-in (Settings) or manual ("Check now"). Updating downloads the release's setup
//! executable and verifies its SHA-256 against the checksum file published with the release.
//! A small separate window (clutch-ui in updater mode) shows the progress, runs the setup
//! silently and opens the new Clutch. Updates are never installed while a game is running or a
//! recording is in progress.

use crate::app::App;
use crate::util;
use anyhow::{anyhow, Result};
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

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

/// Starts an update: downloads and verifies the new version in the background. `window` opens
/// the update window, which shows the progress, runs the installer and reopens Clutch.
pub fn start(app: &Arc<App>, window: bool) -> Result<()> {
    // A development build with its own update server may test this from a portable copy.
    let testing = cfg!(debug_assertions) && std::env::var_os("CLUTCH_UPDATE_URL").is_some();
    if app.paths.portable && !testing {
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
    let dir = std::env::temp_dir().join("ClutchUpdate");
    std::fs::create_dir_all(&dir)?;
    // Left over from earlier updates. Files still in use simply stay until next time.
    for e in std::fs::read_dir(&dir)?.flatten() {
        let _ = if e.path().is_dir() { std::fs::remove_dir_all(e.path()) } else { std::fs::remove_file(e.path()) };
    }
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

/// The update window is a copy of clutch-ui.exe outside the install folder, so it can stay
/// open while the installer replaces the real one.
fn open_window(app: &App, dir: &Path, setup: &Path, info: &UpdateInfo) -> Result<()> {
    let exe = dir.join(format!("clutch-update-{}.exe", util::random_id(6)));
    std::fs::copy(app.paths.tool("clutch-ui.exe"), &exe)?;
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

/// Background checker: once ~1 minute after start, then daily, only when enabled.
pub fn start_auto_check(app: &Arc<App>) {
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(60));
        loop {
            if app.quit.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            if app.settings.read().check_updates && !app.game_active() {
                match check(&app) {
                    Ok(i) if i.available => {
                        log::info!("update available: {}", i.latest);
                        crate::winmain::balloon(&app, "Clutch update available", &format!("Version {} is ready. Open Clutch and press Update.", i.latest));
                    }
                    Ok(_) => {}
                    Err(e) => log::info!("update check failed: {e:#}"),
                }
                std::thread::sleep(Duration::from_secs(24 * 3600));
            } else {
                std::thread::sleep(Duration::from_secs(600));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{is_newer, parse_checksum};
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
