//! Update checker and installer (GitHub Releases).
//!
//! Checking is opt-in (Settings → General) or manual ("Check now"). Installing downloads the
//! release's setup executable, verifies its SHA-256 against the checksum file published with
//! the release, and runs it silently; the installer restarts Clutch afterwards. Updates are
//! never installed while a game is running or a recording is in progress.

use crate::app::{App, Cmd};
use crate::util;
use anyhow::{anyhow, Result};
use serde::Serialize;
use serde_json::{json, Value};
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

pub fn check(app: &App) -> Result<UpdateInfo> {
    let mut r = agent()
        .get(&format!("https://api.github.com/repos/{REPO}/releases/latest"))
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

pub fn install(app: &Arc<App>) -> Result<()> {
    if app.game_active() {
        return Err(anyhow!("close your game first — updates never install while you're playing"));
    }
    if app.state.read().recording_kind.is_some() {
        return Err(anyhow!("stop the current recording first"));
    }
    let info = match app.update.read().clone() {
        Some(i) if i.available => i,
        _ => {
            let i = check(app)?;
            if !i.available {
                return Err(anyhow!("you're already on the latest version"));
            }
            i
        }
    };
    if info.checksum_url.is_empty() {
        return Err(anyhow!("release is missing its .sha256 checksum; refusing to install"));
    }
    let dir = std::env::temp_dir().join("ClutchUpdate");
    std::fs::create_dir_all(&dir)?;
    let target = dir.join(util::sanitize_filename(&info.asset_name));
    let a = agent();
    let mut r = a.get(&info.asset_url).header("User-Agent", "Clutch-Updater").call()?;
    if r.status().as_u16() >= 400 {
        return Err(anyhow!("download failed ({})", r.status()));
    }
    {
        let mut f = std::fs::File::create(&target)?;
        std::io::copy(&mut r.body_mut().with_config().limit(1 << 31).reader(), &mut f)?;
    }
    let mut c = a.get(&info.checksum_url).header("User-Agent", "Clutch-Updater").call()?;
    let expected = c.body_mut().read_to_string()?.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    let actual = util::sha256_file(&target)?;
    if expected.len() != 64 || expected != actual {
        let _ = std::fs::remove_file(&target);
        return Err(anyhow!("checksum mismatch — the download was corrupted or tampered with"));
    }
    log::info!("installing update {} from {}", info.latest, target.display());
    std::process::Command::new(&target).args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/RESTARTAPP"]).spawn()?;
    app.send(Cmd::Quit);
    Ok(())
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
                        crate::winmain::balloon(&app, "Clutch update available", &format!("Version {} is ready to install from Settings.", i.latest));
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
    use super::is_newer;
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
