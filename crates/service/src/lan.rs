//! Clips on your phone: a LAN web server for single shared clips ("Send to phone") and for the
//! whole library ("phone access").
//!
//! Security model:
//! * Only clips explicitly shared (or, with phone access on, clips in the library) are
//!   reachable, always looked up by database id. No file paths are ever accepted, so nothing
//!   else on the PC can be reached. Everything is read-only.
//! * Every address contains a random 190-bit token. A single clip's expires (30 minutes by
//!   default). The library's stays the same so a phone only has to scan once; it stops working
//!   when phone access is turned off or a new code is made.
//! * The server is bound to the LAN address, and only runs while there is something to reach.

use crate::app::App;
use crate::media::{header, serve_file};
use crate::util;
use anyhow::{anyhow, Result};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use tiny_http::{Method, Request, Response, Server};

const PHONE_HTML: &str = include_str!("../assets/phone.html");
const PHONE_ICON: &[u8] = include_bytes!("../../../ui/src-tauri/icons/128x128@2x.png");
const PAGE: i64 = 60;
/// Videos and downloads being sent right now. A paused video keeps its connection open, so each
/// gets its own thread instead of blocking one of the server's few.
static SENDING: AtomicUsize = AtomicUsize::new(0);
const MAX_SENDING: usize = 32;

#[derive(Clone)]
enum ShareKind {
    Clip(String),
    Library,
}

#[derive(Clone)]
struct Share {
    kind: ShareKind,
    /// `None` = until phone access is turned off.
    expires: Option<Instant>,
}

impl Share {
    fn active(&self) -> bool {
        self.expires.is_none_or(|t| t > Instant::now())
    }
}

pub struct LanServer {
    server: Arc<Server>,
    shares: Arc<Mutex<HashMap<String, Share>>>,
    stop: Arc<AtomicBool>,
    pub port: u16,
    pub ip: String,
}

impl LanServer {
    /// `fixed_port`: fail instead of using another port, because phones remember the address.
    fn start(app: &Arc<App>, port: u16, fixed_port: bool) -> Result<Self> {
        let ip = util::lan_ip().ok_or_else(|| anyhow!("no network connection found (connect your PC to Wi-Fi/Ethernet)"))?;
        Self::listen(app, ip.into(), port, fixed_port, false)
    }

    /// The library for relay.rs: only reachable from this PC, and with lighter videos.
    pub fn start_remote(app: &Arc<App>, token: &str) -> Result<Self> {
        let s = Self::listen(app, std::net::Ipv4Addr::LOCALHOST.into(), 0, false, true)?;
        s.set_library(Some(token));
        Ok(s)
    }

    fn listen(app: &Arc<App>, ip: std::net::IpAddr, port: u16, fixed_port: bool, remote: bool) -> Result<Self> {
        let mut server = Server::http((ip, port));
        for _ in 0..5 {
            if server.is_ok() {
                break;
            }
            // A server that was just stopped needs a moment to let go of the port.
            std::thread::sleep(Duration::from_millis(200));
            server = Server::http((ip, port));
        }
        if server.is_err() && !fixed_port {
            server = Server::http((ip, 0));
        }
        let server = server.map_err(|e| anyhow!("port {port} can't be used ({e}). Pick another one in Settings > Uploads"))?;
        let port = server.server_addr().to_ip().map(|a| a.port()).unwrap_or(port);
        let server = Arc::new(server);
        let shares: Arc<Mutex<HashMap<String, Share>>> = Arc::new(Mutex::new(HashMap::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let weak: Weak<App> = Arc::downgrade(app);
        for i in 0..4 {
            let (s, sh, st, w) = (server.clone(), shares.clone(), stop.clone(), weak.clone());
            std::thread::Builder::new().name(format!("clutch-lan-{i}")).stack_size(512 * 1024).spawn(move || {
                while !st.load(Ordering::Relaxed) {
                    match s.recv_timeout(Duration::from_millis(500)) {
                        Ok(Some(req)) => match w.upgrade() {
                            Some(app) => handle(&app, &sh, req, remote),
                            None => return,
                        },
                        Ok(None) => {}
                        Err(_) => return,
                    }
                }
            })?;
        }
        // Housekeeping: drop expired shares; shut down when none remain.
        {
            let (sh, st, w) = (shares.clone(), stop.clone(), weak.clone());
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(15));
                if st.load(Ordering::Relaxed) {
                    return;
                }
                let empty = {
                    let mut m = sh.lock();
                    m.retain(|_, s| s.active());
                    m.is_empty()
                };
                if empty {
                    if let Some(app) = w.upgrade() {
                        log::info!("phone transfer server stopped (no active shares)");
                        *app.lan.lock() = None;
                        app.events.emit("status", json!({}));
                    }
                    return;
                }
            });
        }
        log::info!("phone transfer server listening on {ip}:{port}");
        Ok(Self { server, shares, stop, port, ip: ip.to_string() })
    }

    fn add_clip(&self, id: &str, minutes: u32) -> String {
        let token = util::random_token();
        let expires = Some(Instant::now() + Duration::from_secs(minutes.max(1) as u64 * 60));
        self.shares.lock().insert(token.clone(), Share { kind: ShareKind::Clip(id.to_string()), expires });
        token
    }

    /// Makes `token` the only one that opens the library (`None`: nothing does).
    fn set_library(&self, token: Option<&str>) {
        let mut m = self.shares.lock();
        m.retain(|_, s| !matches!(s.kind, ShareKind::Library));
        if let Some(t) = token {
            m.insert(t.to_string(), Share { kind: ShareKind::Library, expires: None });
        }
    }

    pub fn info(&self) -> Value {
        let m = self.shares.lock();
        json!({ "ip": self.ip, "port": self.port, "active_shares": m.len() })
    }
}

impl Drop for LanServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.server.unblock();
    }
}

/// Creates a link to one clip and returns its URL + QR code.
pub fn share(app: &Arc<App>, clip_id: &str, minutes: u32) -> Result<Value> {
    let c = app.db.lock().get(clip_id)?.ok_or_else(|| anyhow!("unknown clip"))?;
    if !Path::new(&c.path).exists() {
        return Err(anyhow!("the clip file is missing"));
    }
    let port = app.settings.read().lan_port;
    let mut guard = app.lan.lock();
    if guard.is_none() {
        *guard = Some(LanServer::start(app, port, false)?);
    }
    let lan = guard.as_ref().unwrap();
    let token = lan.add_clip(clip_id, minutes);
    let url = format!("http://{}:{}/s/{token}", lan.ip, lan.port);
    drop(guard);
    app.events.emit("status", json!({}));
    Ok(json!({ "url": url, "token": token, "qr": crate::api::qr_svg(&url), "expires_in_minutes": minutes }))
}

/// Ends every single-clip link. Phone access keeps working.
pub fn stop_shares(app: &App) {
    let mut guard = app.lan.lock();
    if let Some(lan) = guard.as_ref() {
        let mut m = lan.shares.lock();
        m.retain(|_, s| matches!(s.kind, ShareKind::Library));
        let empty = m.is_empty();
        drop(m);
        if empty {
            *guard = None;
        }
    }
}

/// Keeps phone access running the way the settings say. Also called every few seconds, so it
/// comes back by itself when the network appears late or the PC gets another address.
pub fn sync(app: &Arc<App>) {
    if let Err(e) = try_sync(app) {
        log::debug!("phone access: {e:#}");
    }
}

fn try_sync(app: &Arc<App>) -> Result<()> {
    let (on, token, port) = {
        let s = app.settings.read();
        (s.phone_access && !s.phone_token.is_empty(), s.phone_token.clone(), s.lan_port)
    };
    let mut guard = app.lan.lock();
    if !on {
        if let Some(lan) = guard.as_ref() {
            lan.set_library(None);
            if lan.shares.lock().is_empty() {
                *guard = None;
            }
        }
        return Ok(());
    }
    let ip = util::lan_ip().ok_or_else(|| anyhow!("this PC isn't connected to a network"))?.to_string();
    if !guard.as_ref().is_some_and(|l| l.ip == ip && l.port == port) {
        // Links to single clips that are still valid move to the new server.
        let shares = guard.take().map(|old| std::mem::take(&mut *old.shares.lock())).unwrap_or_default();
        let lan = LanServer::start(app, port, true)?;
        *lan.shares.lock() = shares;
        *guard = Some(lan);
    }
    let lan = guard.as_ref().unwrap();
    if !lan.shares.lock().contains_key(&token) {
        lan.set_library(Some(&token));
    }
    Ok(())
}

pub fn set_phone_access(app: &Arc<App>, on: bool, new_code: bool) -> Result<()> {
    {
        let mut s = app.settings.write();
        s.phone_access = on;
        if on && (new_code || s.phone_token.is_empty()) {
            s.phone_token = util::random_token();
        }
        s.save(&app.paths)?;
    }
    let result = try_sync(app);
    app.events.emit("settings", json!({}));
    app.events.emit("status", json!({}));
    result
}

/// What the "Clips on your phone" window shows.
pub fn phone_json(app: &Arc<App>) -> Value {
    let error = try_sync(app).err().map(|e| format!("{e:#}"));
    let (on, token) = {
        let s = app.settings.read();
        (s.phone_access, s.phone_token.clone())
    };
    let url = app.lan.lock().as_ref().filter(|_| on && error.is_none()).map(|l| format!("http://{}:{}/lib/{token}", l.ip, l.port));
    json!({ "on": on, "qr": url.as_deref().map(crate::api::qr_svg), "url": url, "error": error, "remote": crate::relay::json(app) })
}

fn not_found(req: Request) {
    let _ = req.respond(Response::from_string("This link has expired or is invalid.").with_status_code(404));
}

fn json_resp(req: Request, v: &Value) {
    let resp = Response::from_data(serde_json::to_vec(v).unwrap_or_default())
        .with_header(header("Content-Type", "application/json"))
        .with_header(header("Cache-Control", "no-store"));
    let _ = req.respond(resp);
}

fn security_headers() -> Vec<tiny_http::Header> {
    vec![
        header("X-Content-Type-Options", "nosniff"),
        header("Referrer-Policy", "no-referrer"),
        header("X-Frame-Options", "DENY"),
        header("Content-Security-Policy", "default-src 'self'; img-src 'self' data:; media-src 'self'; style-src 'unsafe-inline'; script-src 'unsafe-inline'"),
    ]
}

/// Sends a clip on its own thread.
fn send_file(req: Request, download_name: Option<String>, path: impl FnOnce() -> PathBuf + Send + 'static) {
    if SENDING.fetch_add(1, Ordering::SeqCst) >= MAX_SENDING {
        SENDING.fetch_sub(1, Ordering::SeqCst);
        let _ = req.respond(Response::from_string("Too many clips are open. Close some and try again.").with_status_code(503));
        return;
    }
    let started = std::thread::Builder::new().name("clutch-lan-send".into()).stack_size(512 * 1024).spawn(move || {
        serve_file(req, &path(), download_name.as_deref(), security_headers());
        SENDING.fetch_sub(1, Ordering::SeqCst);
    });
    if started.is_err() {
        SENDING.fetch_sub(1, Ordering::SeqCst);
    }
}

fn handle(app: &Arc<App>, shares: &Mutex<HashMap<String, Share>>, req: Request, remote: bool) {
    if *req.method() != Method::Get && *req.method() != Method::Head {
        let _ = req.respond(Response::empty(405));
        return;
    }
    let url = req.url().to_string();
    let path = url.split('?').next().unwrap_or("").to_string();
    let q = url.split_once('?').map(|(_, q)| q.to_string()).unwrap_or_default();
    let seg: Vec<&str> = path.trim_matches('/').split('/').collect();
    if seg.len() < 2 {
        return not_found(req);
    }
    let token = seg[1];
    let share = {
        let m = shares.lock();
        m.get(token).filter(|s| s.active()).cloned()
    };
    let Some(share) = share else { return not_found(req) };
    // Uploading would slow the game down. The page itself still opens, to say so.
    if remote && matches!(seg.get(2), Some(&"clips" | &"c")) && app.game_active() {
        let s = app.settings.read();
        if s.competitive_mode || !s.cloud.upload_while_gaming {
            drop(s);
            let _ = req.respond(Response::from_string("in a game").with_status_code(423));
            return;
        }
    }

    let page = |req: Request| {
        let mut resp = Response::from_string(PHONE_HTML).with_header(header("Content-Type", "text/html; charset=utf-8"));
        for h in security_headers() {
            resp.add_header(h);
        }
        let _ = req.respond(resp);
    };
    let serve_clip = |req: Request, id: &str, what: &str| {
        let clip = app.db.lock().get(id).ok().flatten();
        let Some(c) = clip else { return not_found(req) };
        match what {
            "video" if remote => {
                let app = app.clone();
                send_file(req, None, move || crate::tools::ensure_light(&app, &c))
            }
            "video" => send_file(req, None, || c.path.into()),
            "download" => {
                let name = Path::new(&c.path).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| "clip.mp4".into());
                send_file(req, Some(name), || c.path.into())
            }
            "thumb" => match crate::tools::ensure_thumbnail(app, id) {
                Ok(p) => serve_file(req, &p, None, security_headers()),
                Err(_) => not_found(req),
            },
            "info" => {
                let mut v = clip_json(&c);
                v["look"] = look(app);
                json_resp(req, &v)
            }
            _ => not_found(req),
        }
    };

    match (&share.kind, seg[0], &seg[2..]) {
        (ShareKind::Clip(_), "s", []) => page(req),
        (ShareKind::Clip(id), "s", [what]) => serve_clip(req, id, what),
        (ShareKind::Library, "lib", []) => page(req),
        (ShareKind::Library, "lib", ["clips"]) => {
            let params: HashMap<String, String> = q
                .split('&')
                .filter_map(|kv| kv.split_once('='))
                .map(|(k, v)| (k.to_string(), percent_encoding::percent_decode_str(&v.replace('+', " ")).decode_utf8_lossy().into_owned()))
                .collect();
            let get = |k: &str| params.get(k).cloned().unwrap_or_default();
            let offset = get("offset").parse::<i64>().unwrap_or(0).max(0);
            let query = crate::db::Query {
                q: get("q"),
                game: get("game"),
                kind: get("kind"),
                favorites: get("favorites") == "1",
                limit: PAGE,
                offset,
                ..Default::default()
            };
            let clips = app.db.lock().list(&query).unwrap_or_default();
            let next = (clips.len() as i64 == PAGE).then_some(offset + PAGE);
            let list: Vec<Value> = clips.iter().filter(|c| c.exists).map(clip_json).collect();
            let games = app.db.lock().games().unwrap_or_default();
            json_resp(req, &json!({ "clips": list, "games": games, "next": next, "look": look(app) }))
        }
        (ShareKind::Library, "lib", ["manifest.json"]) => {
            // "browser": opened from the home screen it is a normal browser tab, where downloads work.
            let bg = app.settings.read().appearance.bg.clone();
            let v = json!({
                "name": "Clutch", "short_name": "Clutch", "display": "browser",
                "start_url": format!("/lib/{token}"), "background_color": bg, "theme_color": bg,
                "icons": [{ "src": format!("/lib/{token}/icon.png"), "sizes": "256x256", "type": "image/png" }],
            });
            json_resp(req, &v)
        }
        (ShareKind::Library, "lib", ["icon.png"]) => {
            let _ = req.respond(Response::from_data(PHONE_ICON).with_header(header("Content-Type", "image/png")));
        }
        (ShareKind::Library, "lib", ["c", id, what]) => serve_clip(req, id, what),
        _ => not_found(req),
    }
}

/// The PC's theme, which the phone uses unless another one is picked there.
fn look(app: &App) -> Value {
    let a = &app.settings.read().appearance;
    json!({ "bg": a.bg, "accent": a.accent })
}

fn clip_json(c: &crate::db::Clip) -> Value {
    json!({
        "id": c.id, "title": c.title, "game": c.game, "created_at": c.created_at,
        "duration_ms": c.duration_ms, "size": c.size, "width": c.width, "height": c.height, "kind": c.kind, "favorite": c.favorite,
    })
}
