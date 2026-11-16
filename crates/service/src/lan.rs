//! "Send to Phone": a LAN web server that starts only when you share something and stops
//! by itself when every share has expired.
//!
//! Security model:
//! * Only clips explicitly shared (or, in phone-library mode, clips in the library) are
//!   reachable, always looked up by database id. No file paths are ever accepted, so nothing
//!   else on the PC can be reached.
//! * Every share is a random 190-bit token that expires (default 30 minutes; library sessions
//!   expire 60 minutes after the last use). Revoking stops the server immediately.
//! * The server is bound to the LAN address only while shares exist.

use crate::app::App;
use crate::media::{header, serve_file};
use crate::util;
use anyhow::{anyhow, Result};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use tiny_http::{Method, Request, Response, Server};

const PHONE_HTML: &str = include_str!("../assets/phone.html");

#[derive(Clone)]
enum ShareKind {
    Clip(String),
    Library,
}

#[derive(Clone)]
struct Share {
    kind: ShareKind,
    expires: Instant,
    extend_on_use: Option<Duration>,
}

pub struct LanServer {
    server: Arc<Server>,
    shares: Arc<Mutex<HashMap<String, Share>>>,
    stop: Arc<AtomicBool>,
    pub port: u16,
    pub ip: String,
}

impl LanServer {
    fn start(app: &Arc<App>, port: u16) -> Result<Self> {
        let ip = util::lan_ip().ok_or_else(|| anyhow!("no network connection found (connect your PC to Wi-Fi/Ethernet)"))?;
        let server = Server::http((ip, port)).or_else(|_| Server::http((ip, 0))).map_err(|e| anyhow!("could not start phone transfer server: {e}"))?;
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
                            Some(app) => handle(&app, &sh, req),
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
                    m.retain(|_, s| s.expires > Instant::now());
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

    fn add(&self, kind: ShareKind, minutes: u32, extend: Option<Duration>) -> String {
        let token = util::random_token();
        self.shares.lock().insert(token.clone(), Share { kind, expires: Instant::now() + Duration::from_secs(minutes.max(1) as u64 * 60), extend_on_use: extend });
        token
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

/// Creates a share link (clip or whole library) and returns its URL + QR code.
pub fn share(app: &Arc<App>, clip_id: Option<&str>, minutes: u32) -> Result<Value> {
    if let Some(id) = clip_id {
        let c = app.db.lock().get(id)?.ok_or_else(|| anyhow!("unknown clip"))?;
        if !Path::new(&c.path).exists() {
            return Err(anyhow!("the clip file is missing"));
        }
    }
    let port = app.settings.read().lan_port;
    let mut guard = app.lan.lock();
    if guard.is_none() {
        *guard = Some(LanServer::start(app, port)?);
    }
    let lan = guard.as_ref().unwrap();
    let (token, path) = match clip_id {
        Some(id) => {
            let t = lan.add(ShareKind::Clip(id.to_string()), minutes, None);
            let p = format!("/s/{t}");
            (t, p)
        }
        None => {
            let t = lan.add(ShareKind::Library, minutes, Some(Duration::from_secs(60 * 60)));
            let p = format!("/lib/{t}");
            (t, p)
        }
    };
    let url = format!("http://{}:{}{}", lan.ip, lan.port, path);
    drop(guard);
    app.events.emit("status", json!({}));
    Ok(json!({ "url": url, "token": token, "qr": crate::api::qr_svg(&url), "expires_in_minutes": minutes }))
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

fn handle(app: &Arc<App>, shares: &Mutex<HashMap<String, Share>>, req: Request) {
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
        let mut m = shares.lock();
        match m.get_mut(token) {
            Some(s) if s.expires > Instant::now() => {
                if let Some(ext) = s.extend_on_use {
                    s.expires = s.expires.max(Instant::now() + ext);
                }
                Some(s.clone())
            }
            _ => None,
        }
    };
    let Some(share) = share else { return not_found(req) };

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
            "video" => serve_file(req, Path::new(&c.path), None, security_headers()),
            "download" => {
                let name = Path::new(&c.path).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| "clip.mp4".into());
                serve_file(req, Path::new(&c.path), Some(&name), security_headers())
            }
            "thumb" => match crate::tools::ensure_thumbnail(app, id) {
                Ok(p) => serve_file(req, &p, None, security_headers()),
                Err(_) => not_found(req),
            },
            "info" => json_resp(req, &clip_json(&c)),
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
            let query = crate::db::Query {
                q: params.get("q").cloned().unwrap_or_default(),
                game: params.get("game").cloned().unwrap_or_default(),
                limit: 300,
                ..Default::default()
            };
            let clips = app.db.lock().list(&query).unwrap_or_default();
            let list: Vec<Value> = clips.iter().filter(|c| c.exists && c.kind != "screenshot").map(clip_json).collect();
            let games = app.db.lock().games().unwrap_or_default();
            json_resp(req, &json!({ "clips": list, "games": games }))
        }
        (ShareKind::Library, "lib", ["c", id, what]) => serve_clip(req, id, what),
        _ => not_found(req),
    }
}

fn clip_json(c: &crate::db::Clip) -> Value {
    json!({
        "id": c.id, "title": c.title, "game": c.game, "created_at": c.created_at,
        "duration_ms": c.duration_ms, "size": c.size, "width": c.width, "height": c.height, "kind": c.kind,
    })
}
