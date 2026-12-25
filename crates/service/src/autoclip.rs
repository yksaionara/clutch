//! Optional automatic clipping, using only official game integrations:
//!
//! * **Counter-Strike 2** — Valve's Game State Integration (GSI). CS2 itself POSTs game state
//!   to Clutch's local API; Clutch only writes the documented `gamestate_integration_*.cfg`.
//!   Detects multi-kills (3K, 4K, ace) for the local player.
//! * **League of Legends** — Riot's Live Client Data API (https://127.0.0.1:2999), polled once
//!   per second only while a match is running. Detects multikills, aces, first blood, and
//!   epic monster kills by the local player.
//!
//! VALORANT has no official real-time event API, so auto-clipping is not offered for it
//! (kills are added to its clips after the match, see `valorant`).
//! Everything here is off by default and costs nothing unless enabled.

use crate::app::{App, Cmd};
use crate::games::Game;
use parking_lot::Mutex;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct AutoClipper {
    stop: Arc<AtomicBool>,
    pub game: String,
}

impl Drop for AutoClipper {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct Cs2State {
    round_kills: i64,
    first_kill_at: Option<Instant>,
    last_kill_at: Option<Instant>,
    clipped_this_round: bool,
}

static CS2: Mutex<Option<Cs2State>> = Mutex::new(None);

pub fn gsi_token(app: &App) -> String {
    let db = app.db.lock();
    if let Some(t) = db.meta_get("gsi_token") {
        return t;
    }
    let t = crate::util::random_token();
    let _ = db.meta_set("gsi_token", &t);
    t
}

pub fn on_game_start(app: &Arc<App>, game: &Game) {
    let (s, competitive) = {
        let st = app.settings.read();
        (st.autoclip.clone(), st.competitive_mode)
    };
    // Competitive Performance Mode disables optional event detection entirely.
    if !s.enabled || competitive {
        return;
    }
    let exe = game.exe.to_ascii_lowercase();
    if exe == "cs2.exe" && s.cs2 {
        if let Err(e) = install_cs2_config(app) {
            log::warn!("CS2 GSI config: {e:#}");
        }
        *CS2.lock() = Some(Cs2State::default());
        *app.autoclip.lock() = Some(AutoClipper { stop: Arc::new(AtomicBool::new(false)), game: "cs2".into() });
    } else if exe == "league of legends.exe" && s.league {
        let stop = Arc::new(AtomicBool::new(false));
        let st = stop.clone();
        let a = app.clone();
        std::thread::spawn(move || league_loop(a, st));
        *app.autoclip.lock() = Some(AutoClipper { stop, game: "league".into() });
    }
}

pub fn on_game_end(app: &App) {
    *app.autoclip.lock() = None;
    *CS2.lock() = None;
}

/// Writes the CS2 GSI config into every CS2 install found in the Steam libraries.
pub fn install_cs2_config(app: &App) -> anyhow::Result<()> {
    let port = app.port.load(Ordering::Relaxed);
    let token = gsi_token(app);
    let cfg = format!(
        "\"Clutch\"\n{{\n  \"uri\" \"http://127.0.0.1:{port}/gsi/cs2\"\n  \"timeout\" \"5.0\"\n  \"buffer\" \"0.1\"\n  \"throttle\" \"0.25\"\n  \"heartbeat\" \"30.0\"\n  \"auth\"\n  {{\n    \"token\" \"{token}\"\n  }}\n  \"data\"\n  {{\n    \"provider\" \"1\"\n    \"map\" \"1\"\n    \"round\" \"1\"\n    \"player_id\" \"1\"\n    \"player_state\" \"1\"\n  }}\n}}\n"
    );
    let mut written = 0;
    for lib in steam_libraries() {
        let dir = lib.join("steamapps/common/Counter-Strike Global Offensive/game/csgo/cfg");
        if dir.is_dir() {
            let f = dir.join("gamestate_integration_clutch.cfg");
            if std::fs::read_to_string(&f).ok().as_deref() != Some(cfg.as_str()) {
                std::fs::write(&f, &cfg)?;
                log::info!("wrote {}", f.display());
            }
            written += 1;
        }
    }
    if written == 0 {
        anyhow::bail!("CS2 installation not found in Steam libraries");
    }
    Ok(())
}

fn steam_libraries() -> Vec<PathBuf> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::*;
    let mut steam = None;
    unsafe {
        let mut buf = [0u16; 520];
        let mut len = (buf.len() * 2) as u32;
        if RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from("Software\\Valve\\Steam"), &HSTRING::from("SteamPath"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut len)).is_ok() {
            let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
            steam = Some(PathBuf::from(String::from_utf16_lossy(&buf[..n])));
        }
    }
    let steam = steam.unwrap_or_else(|| PathBuf::from("C:/Program Files (x86)/Steam"));
    let mut libs = vec![steam.clone()];
    if let Ok(vdf) = std::fs::read_to_string(steam.join("steamapps/libraryfolders.vdf")) {
        for line in vdf.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("\"path\"") {
                let p = rest.trim().trim_matches('"').replace("\\\\", "\\");
                libs.push(PathBuf::from(p));
            }
        }
    }
    libs.sort();
    libs.dedup();
    libs
}

/// Handles a CS2 GSI POST.
pub fn handle_cs2(app: &Arc<App>, body: &Value) {
    if body["auth"]["token"].as_str() != Some(gsi_token(app).as_str()) {
        return;
    }
    let mut guard = CS2.lock();
    let Some(st) = guard.as_mut() else { return };
    let me = body["provider"]["steamid"].as_str();
    let player = body["player"]["steamid"].as_str();
    let seconds = app.settings.read().autoclip.seconds;
    let phase = body["round"]["phase"].as_str().unwrap_or("");
    if me.is_some() && me == player {
        let kills = body["player"]["state"]["round_kills"].as_i64().unwrap_or(0);
        if kills > st.round_kills {
            let now = Instant::now();
            if st.round_kills == 0 {
                st.first_kill_at = Some(now);
            }
            st.last_kill_at = Some(now);
        }
        if kills < st.round_kills {
            *st = Cs2State::default(); // new round
        }
        st.round_kills = kills;
    }
    let settled = st.last_kill_at.map(|t| t.elapsed() > Duration::from_secs(5)).unwrap_or(false);
    if st.round_kills >= 3 && !st.clipped_this_round && (phase == "over" || settled) {
        st.clipped_this_round = true;
        let span = st.first_kill_at.map(|t| t.elapsed().as_secs() as u32 + 4).unwrap_or(seconds);
        let label = match st.round_kills {
            5 => "CS2 ace".to_string(),
            k => format!("CS2 {k}K"),
        };
        app.send(Cmd::AutoClip { seconds: span.clamp(seconds, 90), reason: label });
    }
    if phase == "freezetime" {
        *st = Cs2State::default();
    }
}

fn league_loop(app: Arc<App>, stop: Arc<AtomicBool>) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(2)))
        .http_status_as_error(false)
        // The Live Client API is served on localhost with Riot's self-signed certificate.
        .tls_config(ureq::tls::TlsConfig::builder().disable_verification(true).build())
        .build()
        .into();
    let mut seen = 0usize;
    let mut me = String::new();
    let mut started = false;
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_secs(1));
        if me.is_empty() {
            if let Ok(mut r) = agent.get("https://127.0.0.1:2999/liveclientdata/activeplayername").call() {
                if r.status().as_u16() == 200 {
                    me = r.body_mut().read_json::<String>().unwrap_or_default();
                    // Events use the game name without the "#tag" part.
                    if let Some((n, _)) = me.split_once('#') {
                        me = n.to_string();
                    }
                }
            }
            continue;
        }
        let Ok(mut r) = agent.get("https://127.0.0.1:2999/liveclientdata/eventdata").call() else { continue };
        if r.status().as_u16() != 200 {
            continue;
        }
        let Ok(v) = r.body_mut().read_json::<Value>() else { continue };
        let events = v["Events"].as_array().cloned().unwrap_or_default();
        if !started {
            // Skip history when Clutch attaches mid-game.
            seen = events.len();
            started = true;
            continue;
        }
        let seconds = app.settings.read().autoclip.seconds;
        for e in events.iter().skip(seen) {
            let name = e["EventName"].as_str().unwrap_or("");
            let killer = e["KillerName"].as_str().unwrap_or("");
            let mine = killer.eq_ignore_ascii_case(&me) || e["Acer"].as_str().map(|a| a.eq_ignore_ascii_case(&me)).unwrap_or(false) || e["Recipient"].as_str().map(|a| a.eq_ignore_ascii_case(&me)).unwrap_or(false);
            let reason = match name {
                "Multikill" if mine && e["KillStreak"].as_i64().unwrap_or(0) >= 3 => Some(format!("League {}-kill", e["KillStreak"].as_i64().unwrap_or(3))),
                "Ace" if mine => Some("League ace".into()),
                "FirstBlood" if mine => Some("League first blood".into()),
                "BaronKill" | "DragonKill" | "HeraldKill" if mine && e["Stolen"].as_str() == Some("True") => Some(format!("League {name} steal")),
                _ => None,
            };
            if let Some(reason) = reason {
                app.send(Cmd::AutoClip { seconds, reason });
            }
        }
        seen = events.len();
    }
}
