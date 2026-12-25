//! VALORANT match details for clips: where you got kills, your K/D/A, the score and who you
//! played against.
//!
//! Off by default. Nothing touches the game: after a match, Clutch asks the Riot Client that is
//! already running and signed in on this PC for a session (its local API, the way the game
//! itself does), then reads *your own* match history and match records from Riot's servers.
//! The session is kept in memory for one lookup and is never written down or logged.
//!
//! Matching a kill to a moment in the video: a match record counts time from the start of the
//! match, but says only roughly when that was. VALORANT's log notes the end of every round with
//! this PC's clock. A round won by elimination ends a fixed time after its last kill, so each
//! such round gives the start of the match, and they agree within a few hundredths of a second.

use crate::app::App;
use crate::cloud::{agent, check};
use crate::util;
use crate::valorant_names::{AGENTS, MAPS, WEAPONS};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub const GAME: &str = "VALORANT";

/// From the last kill of a round until VALORANT logs that the round ended (7 s of victory
/// screen plus the switch). Measured against the kill feed in real clips.
const ROUND_END_MS: i64 = 7_180;
/// From the player's session start in the match record to the start of the match clock. Only
/// good to about half a second; used when the log is gone or has no round to go by.
const SESSION_LEAD_MS: i64 = 1_950;
const SESSION_LEAD_DEATHMATCH_MS: i64 = 2_500;
/// How long older versions took from the end of a clip to its `created_at`.
const SAVE_DELAY_MS: i64 = 1_480;
/// No match lasts longer, so by then a clip's match must be in the history.
const MATCH_MAX_MS: i64 = 2 * 3_600_000;
const HISTORY_DAYS: i64 = 60;
const HISTORY_PAGES: usize = 15;
const EVERY: i64 = 180_000;

static RUNNING: AtomicBool = AtomicBool::new(false);
static LAST_RUN: AtomicI64 = AtomicI64::new(0);
/// Why the last lookup couldn't finish, for the clip viewer.
static PROBLEM: parking_lot::Mutex<Option<String>> = parking_lot::Mutex::new(None);

/// A VALORANT clip that has no match details yet.
#[derive(Debug, Clone)]
pub struct Pending {
    pub id: String,
    pub path: String,
    pub kind: String,
    pub created_at: i64,
    pub duration_ms: i64,
    pub started_at: Option<i64>,
    /// The account whose history was already searched without a match.
    pub not_in: Option<String>,
}

// -------------------------------------------------------------------- when to look

/// Called every few seconds by the controller.
pub fn tick(app: &Arc<App>) {
    if util::now_ms() - LAST_RUN.load(Ordering::Relaxed) >= EVERY {
        // Competitive Performance Mode does no optional work while a game runs.
        if !(app.settings.read().competitive_mode && app.game_active()) {
            sync(app);
        }
    }
}

/// Looks up every clip still without match details, in the background.
pub fn sync(app: &Arc<App>) {
    if !app.settings.read().valorant_matches || RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    LAST_RUN.store(util::now_ms(), Ordering::Relaxed);
    let a = app.clone();
    std::thread::spawn(move || {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&a))).unwrap_or_else(|_| Err(anyhow!("unexpected match data")));
        let problem = match r {
            Ok(0) => None,
            Ok(n) => {
                log::info!("VALORANT match details added to {n} clip(s)");
                None
            }
            Err(e) => {
                log::info!("VALORANT match details: {e:#}");
                Some(e.to_string())
            }
        };
        *PROBLEM.lock() = problem;
        RUNNING.store(false, Ordering::SeqCst);
        a.events.emit("clip_matches", json!({}));
    });
}

/// What the clip viewer shows: { state: off | ready | none | looking | waiting, problem, data }.
pub fn clip_json(app: &Arc<App>, id: &str) -> Value {
    let Ok(Some(clip)) = app.db.lock().get(id) else { return json!({ "state": "none" }) };
    if clip.game != GAME || !matches!(clip.kind.as_str(), "replay" | "session" | "manual") {
        return json!({ "state": "none" });
    }
    let stored = app.db.lock().match_get(id);
    if let Some(v) = stored.and_then(|s| serde_json::from_str::<Value>(&s).ok()) {
        return if v.get("none").is_some() { json!({ "state": "none" }) } else { json!({ "state": "ready", "data": v }) };
    }
    if !app.settings.read().valorant_matches {
        return json!({ "state": "off" });
    }
    if util::now_ms() - clip.created_at > HISTORY_DAYS * 86_400_000 {
        return json!({ "state": "none" });
    }
    // Opening a clip looks right away, but not over and over.
    if util::now_ms() - LAST_RUN.load(Ordering::Relaxed) > 20_000 {
        sync(app);
    }
    let looking = RUNNING.load(Ordering::SeqCst);
    json!({ "state": if looking { "looking" } else { "waiting" }, "problem": *PROBLEM.lock() })
}

// -------------------------------------------------------------------- the lookup

fn run(app: &App) -> Result<usize> {
    let since = util::now_ms() - HISTORY_DAYS * 86_400_000;
    let pending = app.db.lock().match_pending(since)?;
    if pending.iter().all(|p| p.not_in.is_some()) {
        return Ok(0);
    }
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).ok_or_else(|| anyhow!("no LOCALAPPDATA"))?;
    let (me, access, entitlement) = session(&local)?;
    let pending: Vec<Pending> = pending.into_iter().filter(|p| p.not_in.as_deref() != Some(me.as_str())).collect();
    let Some(oldest) = pending.iter().map(|p| clip_start(p)).min() else { return Ok(0) };
    let log = read_logs(&local.join("VALORANT").join("Saved").join("Logs"), oldest);
    let shard = log.shard.as_deref().ok_or_else(|| anyhow!("Play a match first so Clutch knows your region"))?;

    let http = agent(20);
    let get = |path: &str| -> Result<Value> {
        let r = http
            .get(format!("https://pd.{shard}.a.pvp.net{path}"))
            .header("Authorization", format!("Bearer {access}"))
            .header("X-Riot-Entitlements-JWT", &entitlement)
            .header("X-Riot-ClientVersion", &log.version)
            .header("X-Riot-ClientPlatform", PLATFORM)
            .call()
            .context("Couldn't reach Riot's servers")?;
        let status = r.status().as_u16();
        if status >= 400 {
            bail!("Riot's servers answered {status}");
        }
        check(r)
    };

    // Newest first: (match id, when it was created).
    let mut history: Vec<(String, i64)> = Vec::new();
    for page in 0..HISTORY_PAGES {
        let v = get(&format!("/match-history/v1/history/{me}?startIndex={}&endIndex={}", page * 20, page * 20 + 20))?;
        let list = v["History"].as_array().cloned().unwrap_or_default();
        history.extend(list.iter().filter_map(|m| Some((m["MatchID"].as_str()?.to_string(), m["GameStartTime"].as_i64()?))));
        // Asking past the end is an error, so stop at the total.
        let total = v["Total"].as_u64().unwrap_or(0) as usize;
        if list.is_empty() || (page + 1) * 20 >= total || history.last().is_some_and(|h| h.1 < oldest) {
            break;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    history.sort_by_key(|h| -h.1);

    let mut cache: HashMap<String, Option<Match>> = HashMap::new();
    let mut found = 0;
    for p in &pending {
        if app.quit.load(Ordering::Relaxed) {
            break;
        }
        let start = clip_start(p);
        let ids = candidates(&history, start, start + p.duration_ms);
        for id in &ids {
            if !cache.contains_key(id) {
                let m = parse_match(&get(&format!("/match-details/v1/matches/{id}"))?, &me, &log.rounds);
                cache.insert(id.clone(), m);
                std::thread::sleep(Duration::from_millis(150));
            }
        }
        let matches: Vec<&Match> = ids.iter().rev().filter_map(|id| cache[id].as_ref()).collect();
        match clip_data(&matches, start, p.duration_ms) {
            Some(data) => {
                app.db.lock().match_set(&p.id, &data.to_string())?;
                found += 1;
            }
            // The range, the menus, or a custom game: remember that there is nothing to find.
            None if util::now_ms() - p.created_at > MATCH_MAX_MS => app.db.lock().match_set(&p.id, &json!({ "none": me }).to_string())?,
            None => {}
        }
    }
    Ok(found)
}

/// {"platformType":"PC","platformOS":"Windows","platformOSVersion":"10.0.19042.1.256.64bit","platformChipset":"Unknown"}
const PLATFORM: &str = "eyJwbGF0Zm9ybVR5cGUiOiJQQyIsInBsYXRmb3JtT1MiOiJXaW5kb3dzIiwicGxhdGZvcm1PU1ZlcnNpb24iOiIxMC4wLjE5MDQyLjEuMjU2LjY0Yml0IiwicGxhdGZvcm1DaGlwc2V0IjoiVW5rbm93biJ9";

/// Asks the running Riot Client who is signed in: (player id, access token, entitlement token).
fn session(local: &Path) -> Result<(String, String, String)> {
    const CLOSED: &str = "Open the Riot Client and sign in";
    let lock = std::fs::read_to_string(local.join("Riot Games").join("Riot Client").join("Config").join("lockfile")).map_err(|_| anyhow!(CLOSED))?;
    // name:pid:port:password:protocol
    let f: Vec<&str> = lock.trim().split(':').collect();
    let (port, password) = match f.as_slice() {
        [_, _, port, password, _] => (port.parse::<u16>().map_err(|_| anyhow!(CLOSED))?, *password),
        _ => bail!(CLOSED),
    };
    let local_api: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .http_status_as_error(false)
        // Served on localhost with Riot's self-signed certificate.
        .tls_config(ureq::tls::TlsConfig::builder().disable_verification(true).build())
        .build()
        .into();
    let r = local_api
        .get(format!("https://127.0.0.1:{port}/entitlements/v1/token"))
        .header("Authorization", format!("Basic {}", base64(format!("riot:{password}").as_bytes())))
        .call()
        .map_err(|_| anyhow!(CLOSED))?;
    if r.status().as_u16() >= 400 {
        bail!(CLOSED);
    }
    let v = check(r)?;
    match (v["subject"].as_str(), v["accessToken"].as_str(), v["token"].as_str()) {
        (Some(s), Some(a), Some(t)) if is_id(s) => Ok((s.into(), a.into(), t.into())),
        _ => bail!(CLOSED),
    }
}

fn is_id(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    data.chunks(3)
        .flat_map(|c| {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            (0..4).map(move |i| if i <= c.len() { T[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' })
        })
        .collect()
}

// -------------------------------------------------------------------- VALORANT's log

#[derive(Default)]
struct Logs {
    shard: Option<String>,
    version: String,
    /// (when, round number) of every logged round end.
    rounds: Vec<(i64, i64)>,
}

fn read_logs(dir: &Path, since: i64) -> Logs {
    let mut files: Vec<(i64, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            n.starts_with("ShooterGame") && n.ends_with(".log")
        })
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64, e.path())))
        .collect();
    files.sort();
    let newest = files.last().map(|f| f.0).unwrap_or(0);
    let mut out = Logs::default();
    for (_, path) in files.iter().filter(|f| f.0 >= since || f.0 == newest) {
        let Ok(f) = std::fs::File::open(path) else { continue };
        let mut r = BufReader::with_capacity(256 * 1024, f);
        let mut line = Vec::new();
        let mut shard = None;
        while matches!(r.read_until(b'\n', &mut line), Ok(n) if n > 0) {
            log_line(&line, &mut shard, &mut out);
            line.clear();
        }
        out.shard = shard.or(out.shard);
    }
    out
}

/// `[2026.12.25-18.57.23:534][544]LogShooterGameState: ...`
fn log_line(line: &[u8], shard: &mut Option<String>, out: &mut Logs) {
    if line.first() != Some(&b'[') || line.len() < 40 {
        return;
    }
    let Some(end) = line[25..].iter().take(8).position(|&b| b == b']') else { return };
    let text = &line[25 + end + 1..];
    let interesting = text.starts_with(b"LogShooterGameState") || text.starts_with(b"LogShooter:") || (shard.is_none() && text.starts_with(b"LogPlatformCommon"));
    if !interesting {
        return;
    }
    let text = String::from_utf8_lossy(text);
    if let Some((_, r)) = text.split_once("OnRoundEnded for round '") {
        let n = r.split('\'').next().and_then(|n| n.parse().ok());
        if let (Some(t), Some(n)) = (std::str::from_utf8(&line[1..24]).ok().and_then(log_time), n) {
            out.rounds.push((t, n));
        }
    } else if let Some((_, v)) = text.split_once("CI server version: ") {
        out.version = v.trim().to_string();
    } else if let Some((_, r)) = text.split_once("https://pd.") {
        // The session is only ever sent to Riot's own host, so accept nothing but a region name.
        *shard = r.split_once(".a.pvp.net/").map(|(s, _)| s).filter(|s| (2..=5).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase())).map(String::from);
    }
}

/// `2026.12.25-18.57.23:534` (UTC) in Unix milliseconds.
fn log_time(s: &str) -> Option<i64> {
    let n: Vec<i64> = s.split(['.', '-', ':']).map(|p| p.parse().ok()).collect::<Option<_>>()?;
    match n[..] {
        [y, mo, d, h, mi, s, ms] => Some(unix_ms(y, mo, d, h, mi, s) + ms),
        _ => None,
    }
}

/// `2026-12-25T11:07:55.731Z` in Unix milliseconds.
fn iso_time(s: &str) -> Option<i64> {
    let (main, frac) = s.strip_suffix('Z')?.split_once('.').unwrap_or((s.strip_suffix('Z')?, "0"));
    let n: Vec<i64> = main.split(['-', 'T', ':']).map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let ms: i64 = format!("{frac:0<3}").get(..3)?.parse().ok()?;
    match n[..] {
        [y, mo, d, h, mi, s] => Some(unix_ms(y, mo, d, h, mi, s) + ms),
        _ => None,
    }
}

fn unix_ms(y: i64, mo: i64, d: i64, h: i64, mi: i64, s: i64) -> i64 {
    // Days since 1970 in the proleptic Gregorian calendar, counting years from March.
    let (y, m) = if mo > 2 { (y, mo - 3) } else { (y - 1, mo + 9) };
    let days = y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (m * 153 + 2) / 5 + d - 1 - 719_468;
    (((days * 24 + h) * 60 + mi) * 60 + s) * 1000
}

// -------------------------------------------------------------------- match records

struct Match {
    /// The match clock's zero and the moment you left, on this PC's clock.
    zero: i64,
    end: i64,
    info: Value,
    /// (time on the match clock, event without its time)
    events: Vec<(i64, Value)>,
}

fn name(table: &[(&'static str, &'static str)], id: &str) -> &'static str {
    table.iter().find(|(k, _)| k.eq_ignore_ascii_case(id)).map(|(_, v)| *v).unwrap_or("")
}

fn queue_name(q: &str) -> String {
    match q {
        "" => "Custom game".into(),
        "hurm" => "Team Deathmatch".into(),
        "spikerush" => "Spike Rush".into(),
        "ggteam" => "Escalation".into(),
        "onefa" => "Replication".into(),
        "newmap" => "New map".into(),
        q => q[..1].to_uppercase() + &q[1..],
    }
}

/// When the match clock started, and whether that is exact.
fn match_zero(d: &Value, session: Option<(i64, i64)>, rounds: &[(i64, i64)], single_round: bool) -> Option<(i64, bool)> {
    let created = d["matchInfo"]["gameStartMillis"].as_i64()?;
    let length = d["matchInfo"]["gameLengthMillis"].as_i64()?;
    let lead = if single_round { SESSION_LEAD_DEATHMATCH_MS } else { SESSION_LEAD_MS };
    let rough = session.map(|s| s.0 + lead);
    if !single_round {
        let kills = d["kills"].as_array()?;
        let from = rough.unwrap_or(created);
        // Rounds of this match in the log, by elimination: end of round minus its last kill.
        let mut zeros: Vec<i64> = rounds
            .iter()
            .filter(|(t, _)| *t > from && *t < from + length + if rough.is_some() { 20_000 } else { 240_000 })
            .filter(|(_, n)| d["roundResults"].as_array().is_some_and(|r| r.iter().any(|r| r["roundNum"].as_i64() == Some(*n) && r["roundResultCode"] == "Elimination")))
            .filter_map(|(t, n)| {
                let last = kills.iter().filter(|k| k["round"].as_i64() == Some(*n)).filter_map(|k| k["gameTime"].as_i64()).max()?;
                Some(t - ROUND_END_MS - last)
            })
            .collect();
        zeros.sort_unstable();
        // The odd round ends differently (a kill after the win), so trust the middle one, and
        // only if a second round agrees with it.
        if let Some(&mid) = zeros.get(zeros.len() / 2) {
            let agree = zeros.iter().filter(|z| (*z - mid).abs() < 250).count();
            if agree >= 2 && rough.is_none_or(|r| (r - mid).abs() < 5_000) {
                return Some((mid, true));
            }
        }
    }
    rough.map(|r| (r, false))
}

fn parse_match(d: &Value, me: &str, rounds: &[(i64, i64)]) -> Option<Match> {
    let info = &d["matchInfo"];
    let players = d["players"].as_array()?;
    let mine = players.iter().find(|p| p["subject"] == me)?;
    let queue = info["queueID"].as_str().unwrap_or("");
    let single_round = matches!(queue, "deathmatch" | "hurm");
    let free_for_all = queue == "deathmatch";
    let session = mine["participationPeriods"].as_array().and_then(|p| Some((iso_time(p.first()?["sessionStartTime"].as_str()?)?, iso_time(p.last()?["sessionEndTime"].as_str()?)?)));
    let (zero, exact) = match_zero(d, session, rounds, single_round)?;
    let length = info["gameLengthMillis"].as_i64()?;
    let end = session.map(|s| s.1).unwrap_or(i64::MAX).min(zero + length) + 10_000;

    let agent = |subject: &Value| players.iter().find(|p| p["subject"] == *subject).map(|p| name(AGENTS, p["characterId"].as_str().unwrap_or(""))).unwrap_or("");
    let mut list: Vec<Value> = players
        .iter()
        .filter(|p| !p["isObserver"].as_bool().unwrap_or(false))
        .map(|p| {
            let s = &p["stats"];
            let played = s["roundsPlayed"].as_i64().unwrap_or(0);
            let you = p["subject"] == me;
            json!({
                "agent": name(AGENTS, p["characterId"].as_str().unwrap_or("")),
                "you": you,
                "ally": you || (!free_for_all && p["teamId"] == mine["teamId"]),
                "kills": s["kills"], "deaths": s["deaths"], "assists": s["assists"],
                "score": s["score"],
                // Average combat score, as on the game's own scoreboard.
                "acs": (!single_round && played > 0).then(|| s["score"].as_i64().unwrap_or(0) / played),
            })
        })
        .collect();
    list.sort_by_key(|p| -p["score"].as_i64().unwrap_or(0));

    let teams = d["teams"].as_array().filter(|t| t.len() == 2 && !free_for_all);
    let ours = teams.and_then(|t| t.iter().find(|t| t["teamId"] == mine["teamId"]));
    let theirs = teams.and_then(|t| t.iter().find(|t| t["teamId"] != mine["teamId"]));
    let (result, score) = match (ours, theirs) {
        (Some(o), Some(t)) => {
            let result = match (o["won"].as_bool(), t["won"].as_bool()) {
                (Some(true), _) => "won",
                (_, Some(true)) => "lost",
                _ => "draw",
            };
            (Some(result), Some([o["numPoints"].as_i64(), t["numPoints"].as_i64()]))
        }
        _ => (None, None),
    };

    let events = d["kills"]
        .as_array()?
        .iter()
        .filter_map(|k| {
            let assisted = k["assistants"].as_array().is_some_and(|a| a.iter().any(|a| a == me));
            // Dying to your own ability or a fall is a death, not a kill.
            let (kind, other) = if k["victim"] == me {
                ("death", &k["killer"])
            } else if k["killer"] == me {
                ("kill", &k["victim"])
            } else if assisted {
                ("assist", &k["victim"])
            } else {
                return None;
            };
            let f = &k["finishingDamage"];
            let how = match f["damageType"].as_str().unwrap_or("") {
                "Weapon" => name(WEAPONS, f["damageItem"].as_str().unwrap_or("")),
                "Melee" => "Knife",
                "Ability" => "Ability",
                "Bomb" => "Spike",
                "Fall" => "Fall",
                _ => "",
            };
            let round = (!single_round).then(|| k["round"].as_i64().unwrap_or(0) + 1);
            Some((k["gameTime"].as_i64()?, json!({ "kind": kind, "agent": agent(other), "how": how, "round": round })))
        })
        .collect();

    let map = info["mapId"].as_str().unwrap_or("").rsplit('/').next().unwrap_or("").to_string();
    Some(Match {
        zero,
        end,
        info: json!({
            "id": info["matchId"],
            "map": name(MAPS, &map),
            "mode": queue_name(queue),
            "result": result,
            "score": score,
            "exact": exact,
            "players": list,
        }),
        events,
    })
}

// -------------------------------------------------------------------- clips

/// When the first frame of a clip happened.
fn clip_start(p: &Pending) -> i64 {
    if let Some(s) = p.started_at {
        return s;
    }
    let mut delay = 300;
    if p.kind == "replay" {
        delay = SAVE_DELAY_MS;
        // Clips from older versions: the file name has the second the hotkey was pressed, which
        // limits how long the save can have taken. (Time zones are whole minutes.)
        let secs = Path::new(&p.path).file_stem().and_then(|s| s.to_str()).and_then(|s| s.rsplit_once('-')).and_then(|(_, s)| s.parse::<i64>().ok());
        if let Some(secs) = secs {
            let since_name = (p.created_at - secs * 1000).rem_euclid(60_000);
            if since_name < 10_000 {
                delay = delay.clamp((since_name - 1000).max(0), since_name);
            }
        }
    }
    p.created_at - delay - p.duration_ms
}

/// Matches that can contain part of a clip. `history` is newest first.
fn candidates(history: &[(String, i64)], start: i64, end: i64) -> Vec<String> {
    let mut next = i64::MAX;
    let mut out = Vec::new();
    for (id, created) in history {
        if *created < end && next > start && start - created < MATCH_MAX_MS {
            out.push(id.clone());
        }
        next = *created;
    }
    out
}

/// What is stored for a clip. `matches` is oldest first.
fn clip_data(matches: &[&Match], start: i64, duration: i64) -> Option<Value> {
    let mut infos = Vec::new();
    let mut events = Vec::new();
    for m in matches.iter().filter(|m| m.zero < start + duration && m.end > start) {
        for (t, e) in &m.events {
            let at = m.zero + t - start;
            if (0..=duration).contains(&at) {
                let mut e = e.clone();
                e["t"] = json!(at);
                e["match"] = json!(infos.len());
                events.push(e);
            }
        }
        let mut info = m.info.clone();
        // Where the match begins in the clip (0 if it was already running).
        info["from"] = json!((m.zero - start).max(0));
        infos.push(info);
    }
    (!infos.is_empty()).then(|| json!({ "matches": infos, "events": events }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_base64() {
        assert_eq!(log_time("2026.12.25-15.36.57:274"), Some(1_798_213_017_274));
        assert_eq!(iso_time("2026-12-25T15:36:57.274Z"), Some(1_798_213_017_274));
        assert_eq!(iso_time("2026-12-25T15:36:57Z"), Some(1_798_213_017_000));
        assert_eq!(iso_time("2026-12-25T15:36:57.2Z"), Some(1_798_213_017_200));
        assert_eq!(log_time("2028.02.29-00.00.00:000"), Some(1_835_395_200_000));
        assert_eq!(log_time("garbage"), None);
        for (i, o) in [("riot:a", "cmlvdDph"), ("riot:ab", "cmlvdDphYg=="), ("riot:abc", "cmlvdDphYmM=")] {
            assert_eq!(base64(i.as_bytes()), o);
        }
    }

    #[test]
    fn log_lines() {
        let mut out = Logs::default();
        let mut shard = None;
        for l in [
            "[2026.12.25-14.14.36:786][  0]LogShooter: Display: CI server version: release-13.11-shipping-8-6022148\r\n",
            "[2026.12.25-14.14.37:000][ 12]LogPlatformCommon: Platform HTTP Query End. URL [GET https://pd.eu.a.pvp.net/mmr/v1/x]\r\n",
            "[2026.12.25-15.36.57:274][255]LogShooterGameState: Warning: AShooterGameState::OnRoundEnded for round '11'\r\n",
            "\tRound 5 Performance:\r\n",
            "[\r\n",
        ] {
            log_line(l.as_bytes(), &mut shard, &mut out);
        }
        assert_eq!(out.version, "release-13.11-shipping-8-6022148");
        assert_eq!(shard.as_deref(), Some("eu"));
        assert_eq!(out.rounds, vec![(1_798_213_017_274, 11)]);
        // Anything that isn't Riot's own host is refused.
        for host in ["evil.com/.a.pvp.net", "eu@evil.com", "e.u.a.pvp.net"] {
            let mut s = None;
            log_line(format!("[2026.12.25-14.14.37:000][ 12]LogPlatformCommon: URL [GET https://pd.{host}/x]").as_bytes(), &mut s, &mut out);
            assert_eq!(s, None, "{host}");
        }
    }

    fn record(queue: &str) -> Value {
        let player = |id: &str, team: &str, agent: &str, k: i64| {
            json!({ "subject": id, "teamId": team, "characterId": agent, "stats": { "score": k * 200, "roundsPlayed": 2, "kills": k, "deaths": 1, "assists": 0 },
                "participationPeriods": [{ "sessionStartTime": "2026-12-25T11:00:00.000Z", "sessionEndTime": "2026-12-25T11:05:00.000Z" }] })
        };
        let kill = |t: i64, round: i64, a: &str, b: &str| json!({ "gameTime": t, "round": round, "killer": a, "victim": b, "assistants": ["mate"], "finishingDamage": { "damageType": "Weapon", "damageItem": "9C82E19D-4575-0200-1A81-3EACF00CF872" } });
        json!({
            "matchInfo": { "matchId": "m", "mapId": "/Game/Maps/Triad/Triad", "queueID": queue, "gameStartMillis": iso_time("2026-12-25T10:58:20.000Z"), "gameLengthMillis": 200_000 },
            "players": [player("me", "Blue", "ADD6443A-41BD-E414-F6AD-E58D267F4E95", 3), player("mate", "Blue", "x", 0), player("foe", "Red", "a3bfb853-43b2-7238-a4f1-ad90e9e46bcc", 1)],
            "teams": [{ "teamId": "Red", "won": false, "numPoints": 0 }, { "teamId": "Blue", "won": true, "numPoints": 2 }],
            "roundResults": [{ "roundNum": 0, "roundResultCode": "Elimination" }, { "roundNum": 1, "roundResultCode": "Elimination" }, { "roundNum": 2, "roundResultCode": "Defuse" }],
            "kills": [kill(50_000, 0, "me", "foe"), kill(110_000, 1, "foe", "me"), kill(112_000, 1, "me", "foe"), kill(150_000, 2, "me", "foe")],
        })
    }

    #[test]
    fn rounds_in_the_log_give_the_exact_time() {
        let d = record("competitive");
        let zero = iso_time("2026-12-25T11:00:02.300Z").unwrap();
        let log = [(zero + 57_180, 0), (zero + 112_000 + 7_190, 1), (zero + 153_000, 2), (zero - 900_000, 0)];
        let m = parse_match(&d, "me", &log).unwrap();
        assert!((m.zero - zero).abs() <= 10, "{}", m.zero - zero);
        assert_eq!(m.info["exact"], true);
        assert_eq!((m.info["map"].as_str(), m.info["result"].as_str()), (Some("Haven"), Some("won")));
        assert_eq!(m.info["score"], json!([2, 0]));
        assert_eq!(m.info["players"][0]["agent"], "Jett");
        assert_eq!(m.info["players"][0]["acs"], 300);
        // Without the log the session start is close enough.
        let m = parse_match(&d, "me", &[]).unwrap();
        assert_eq!((m.info["exact"].as_bool(), (m.zero - zero).abs() < 1_000), (Some(false), true));
        // One stray round isn't trusted.
        assert_eq!(parse_match(&d, "me", &log[..1]).unwrap().info["exact"], false);
        assert!(parse_match(&d, "someone else", &log).is_none());
    }

    #[test]
    fn a_clip_gets_the_events_inside_it() {
        let m = parse_match(&record("competitive"), "me", &[]).unwrap();
        let start = m.zero + 105_000;
        let v = clip_data(&[&m], start, 30_000).unwrap();
        let e = v["events"].as_array().unwrap();
        assert_eq!(e.iter().map(|e| (e["kind"].as_str().unwrap(), e["t"].as_i64().unwrap())).collect::<Vec<_>>(), [("death", 5_000), ("kill", 7_000)]);
        assert_eq!((e[1]["agent"].as_str(), e[1]["how"].as_str(), e[1]["round"].as_i64()), (Some("Reyna"), Some("Vandal"), Some(2)));
        assert!(clip_data(&[&m], m.end + 1, 30_000).is_none(), "a clip after the match isn't part of it");
        let helper = parse_match(&record("competitive"), "mate", &[]).unwrap();
        assert_eq!(helper.events[0].1["kind"], "assist");
        // Deathmatch: everyone is an enemy and there is no team score.
        let dm = parse_match(&record("deathmatch"), "me", &[]).unwrap();
        assert_eq!((dm.info["result"].is_null(), dm.info["players"].as_array().unwrap().iter().filter(|p| p["ally"] == true).count()), (true, 1));
    }

    #[test]
    fn finds_the_right_matches() {
        let h: Vec<(String, i64)> = [("c", 9_000_000), ("b", 5_000_000), ("a", 1_000_000)].iter().map(|(i, t)| (i.to_string(), *t)).collect();
        assert_eq!(candidates(&h, 5_100_000, 5_160_000), ["b"]);
        assert_eq!(candidates(&h, 4_990_000, 5_050_000), ["b", "a"]);
        assert_eq!(candidates(&h, 1_100_000, 9_100_000), ["c", "b", "a"]);
        assert!(candidates(&h, 500_000, 560_000).is_empty());
        assert!(candidates(&h, 90_000_000, 90_060_000).is_empty());
    }

    #[test]
    fn start_of_clips_from_older_versions() {
        let p = |created_at, path: &str| Pending { id: String::new(), path: path.into(), kind: "replay".into(), created_at, duration_ms: 60_000, started_at: None, not_in: None };
        let c = 1_798_213_017_274; // ...:57.274
        assert_eq!(clip_start(&p(c, "D:/V/VALORANT 2026-12-25 19-36-56.mp4")), c - 1_274 - 60_000);
        assert_eq!(clip_start(&p(c, "D:/V/VALORANT 2026-12-25 19-36-54.mp4")), c - 2_274 - 60_000);
        assert_eq!(clip_start(&p(c, "D:/V/renamed.mp4")), c - 1_480 - 60_000);
        assert_eq!(clip_start(&Pending { started_at: Some(5), ..p(c, "x") }), 5);
    }
}
