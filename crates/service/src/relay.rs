//! Clips on your phone from anywhere, through the relay worker in cloud/phone on your own
//! Cloudflare account (free plan).
//!
//! The PC opens one outgoing WebSocket and requests from the phone arrive on it, so no port is
//! opened and nothing else has to be installed. Each request is passed to a phone page server
//! that only listens on this PC, under its own code, and the answer is posted back. The relay
//! stores nothing.

use crate::app::App;
use crate::lan::LanServer;
use crate::util;
use anyhow::{anyhow, bail, Context, Result};
use parking_lot::Mutex;
use serde_json::{json, Value};
use sha2::Digest;
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use tungstenite::client::IntoClientRequest;
use tungstenite::Message;

const MAX_ANSWERS: usize = 24;
const PING: Duration = Duration::from_secs(25);

#[derive(Clone, PartialEq)]
struct Config {
    endpoint: String,
    token: String,
    key: String,
}

pub struct Relay {
    config: Config,
    stop: Arc<AtomicBool>,
    /// `None` until the first attempt has finished.
    state: Arc<Mutex<Option<Result<(), String>>>>,
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn sha256(s: &str) -> String {
    util::hex(&sha2::Sha256::digest(s.as_bytes()))
}

/// `https://name.account.workers.dev`, however it was pasted. Plain http only for testing here.
pub fn clean_endpoint(s: &str) -> Result<String> {
    let s = s.trim().trim_end_matches('/');
    let s = if s.contains("://") { s.to_string() } else { format!("https://{s}") };
    let (scheme, rest) = s.split_once("://").unwrap();
    let host = rest.split('/').next().unwrap_or("");
    let local = host.starts_with("127.0.0.1:") || host.starts_with("localhost:");
    if !(scheme == "https" || scheme == "http" && local) || !(host.contains('.') || local) || host.contains(['@', '?', '#', ' ']) {
        bail!("that doesn't look like a worker address. It ends in .workers.dev");
    }
    Ok(format!("{scheme}://{host}"))
}

fn config(app: &App) -> Option<Config> {
    let s = app.settings.read();
    let key = util::unprotect(&s.relay_key_protected);
    (s.phone_remote && !s.phone_remote_url.is_empty() && !s.phone_remote_token.is_empty() && !key.is_empty())
        .then(|| Config { endpoint: s.phone_remote_url.clone(), token: s.phone_remote_token.clone(), key })
}

/// Keeps the connection running the way the settings say.
pub fn sync(app: &Arc<App>) {
    let want = config(app);
    let mut guard = app.relay.lock();
    if guard.as_ref().map(|r| &r.config) == want.as_ref() {
        return;
    }
    *guard = want.map(|config| {
        let r = Relay { config: config.clone(), stop: Arc::default(), state: Arc::default() };
        let (weak, stop, state) = (Arc::downgrade(app), r.stop.clone(), r.state.clone());
        let _ = std::thread::Builder::new().name("clutch-relay".into()).stack_size(512 * 1024).spawn(move || run(weak, config, stop, state));
        r
    });
}

/// Turns it on or off, or changes the worker's address. `new_code` disconnects every phone.
pub fn set(app: &Arc<App>, on: bool, endpoint: Option<&str>, new_code: bool) -> Result<()> {
    let endpoint = endpoint.map(clean_endpoint).transpose()?;
    {
        let mut s = app.settings.write();
        if let Some(e) = endpoint {
            s.phone_remote_url = e;
        }
        if on && s.phone_remote_url.is_empty() {
            bail!("paste your worker's address first");
        }
        s.phone_remote = on;
        if on && (new_code || s.phone_remote_token.is_empty()) {
            s.phone_remote_token = util::random_token();
        }
        s.save(&app.paths)?;
    }
    sync(app);
    app.events.emit("settings", json!({}));
    Ok(())
}

/// What the phone page in Clutch shows.
pub fn json(app: &Arc<App>) -> Value {
    // The key is made the first time the page is opened, because the deploy command needs its hash.
    let key = {
        let saved = util::unprotect(&app.settings.read().relay_key_protected);
        if saved.is_empty() {
            let key = util::random_token();
            let mut s = app.settings.write();
            s.relay_key_protected = util::protect(&key);
            let _ = s.save(&app.paths);
            key
        } else {
            saved
        }
    };
    let (on, endpoint, token) = {
        let s = app.settings.read();
        (s.phone_remote, s.phone_remote_url.clone(), s.phone_remote_token.clone())
    };
    let state = app.relay.lock().as_ref().and_then(|r| r.state.lock().clone());
    let url = (on && !token.is_empty()).then(|| format!("{endpoint}/lib/{token}"));
    json!({
        "on": on, "endpoint": endpoint, "connected": state == Some(Ok(())), "error": state.and_then(|s| s.err()),
        "qr": url.as_deref().map(crate::api::qr_svg), "url": url,
        "command": format!("npx wrangler deploy --var OWNER:{}", sha256(&key)),
    })
}

fn run(app: Weak<App>, c: Config, stop: Arc<AtomicBool>, state: Arc<Mutex<Option<Result<(), String>>>>) {
    let mut wait = 2;
    while !stop.load(Ordering::Relaxed) {
        let started = Instant::now();
        let result = connect(&app, &c, &stop, &|| set_state(&app, &state, Ok(())));
        if stop.load(Ordering::Relaxed) || app.strong_count() == 0 {
            return;
        }
        if let Err(e) = result {
            log::info!("phone relay: {e:#}");
            set_state(&app, &state, Err(format!("{e:#}")));
        }
        wait = if started.elapsed() > Duration::from_secs(60) { 2 } else { (wait * 2).min(60) };
        for _ in 0..wait * 2 {
            std::thread::sleep(Duration::from_millis(500));
            if stop.load(Ordering::Relaxed) {
                return;
            }
        }
    }
}

fn set_state(app: &Weak<App>, state: &Mutex<Option<Result<(), String>>>, new: Result<(), String>) {
    let changed = state.lock().replace(new.clone()) != Some(new);
    if let Some(app) = app.upgrade().filter(|_| changed) {
        app.events.emit("phone", json!({}));
    }
}

/// Stays connected until something goes wrong or `stop` is set.
fn connect(app: &Weak<App>, c: &Config, stop: &AtomicBool, connected: &dyn Fn()) -> Result<()> {
    let room = sha256(&c.token);
    let secure = c.endpoint.starts_with("https://");
    let host = c.endpoint.split("://").nth(1).unwrap_or_default();
    let addr = if host.contains(':') { host.to_string() } else { format!("{host}:{}", if secure { 443 } else { 80 }) };
    let offline = "no internet connection, or the worker's address is wrong";
    let tcp = addr
        .to_socket_addrs()
        .context(offline)?
        .find_map(|a| TcpStream::connect_timeout(&a, Duration::from_secs(10)).ok())
        .ok_or_else(|| anyhow!(offline))?;
    tcp.set_read_timeout(Some(Duration::from_secs(15)))?;
    tcp.set_write_timeout(Some(Duration::from_secs(15)))?;
    tcp.set_nodelay(true)?;
    let mut request = format!("{}://{host}/connect/{room}", if secure { "wss" } else { "ws" }).into_client_request()?;
    request.headers_mut().insert("Authorization", format!("Bearer {}", c.key).parse()?);
    let timeouts = tcp.try_clone()?;
    let mut ws = match tungstenite::client_tls(request, tcp) {
        Ok((ws, _)) => ws,
        Err(tungstenite::HandshakeError::Failure(tungstenite::Error::Http(r))) => bail!(match r.status().as_u16() {
            401 => "the worker was set up for another PC. Run the deploy command again".to_string(),
            404 => "no Clutch phone worker at that address".to_string(),
            s => format!("the worker answered {s}"),
        }),
        Err(e) => bail!("couldn't connect to the worker ({e})"),
    };
    timeouts.set_read_timeout(Some(Duration::from_secs(1)))?;

    let server = Arc::new(LanServer::start_remote(&app.upgrade().ok_or_else(|| anyhow!("closing"))?, &c.token)?);
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(3600))).output_buffer_size(256 * 1024).http_status_as_error(false).build().into();
    let answering = Arc::new(AtomicUsize::new(0));
    connected();
    log::info!("phone relay connected");
    let (mut pinged, mut heard) = (Instant::now(), Instant::now());
    while !stop.load(Ordering::Relaxed) && app.strong_count() > 0 {
        match ws.read() {
            Ok(Message::Text(text)) => {
                heard = Instant::now();
                let Ok(ask) = serde_json::from_str::<Value>(&text) else { continue };
                if ask["id"].is_null() {
                    continue;
                }
                // Over the limit the relay times out and the phone tries again.
                if answering.fetch_add(1, Ordering::SeqCst) >= MAX_ANSWERS {
                    answering.fetch_sub(1, Ordering::SeqCst);
                    continue;
                }
                let (c, room, agent, server, n) = (c.clone(), room.clone(), agent.clone(), server.clone(), answering.clone());
                let spawned = std::thread::Builder::new().name("clutch-relay-send".into()).stack_size(512 * 1024).spawn(move || {
                    if let Err(e) = answer(&c, &room, &agent, server.port, &ask) {
                        // Normal when somebody skips to the next clip.
                        log::debug!("phone relay: {e:#}");
                    }
                    n.fetch_sub(1, Ordering::SeqCst);
                });
                if spawned.is_err() {
                    answering.fetch_sub(1, Ordering::SeqCst);
                }
            }
            Ok(Message::Close(_)) => bail!("the connection was closed"),
            Ok(_) => heard = Instant::now(),
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(e) => {
                log::debug!("phone relay: {e}");
                bail!("the connection was lost")
            }
        }
        if pinged.elapsed() > PING {
            pinged = Instant::now();
            ws.send(Message::text("ping")).context("the connection was lost")?;
        }
        if heard.elapsed() > PING * 3 {
            bail!("the connection was lost");
        }
    }
    let _ = ws.close(None);
    let _ = ws.flush();
    Ok(())
}

/// Gets the page or file from the server on this PC and sends it to the relay.
fn answer(c: &Config, room: &str, agent: &ureq::Agent, port: u16, ask: &Value) -> Result<()> {
    let (id, path) = (ask["id"].as_str().unwrap_or(""), ask["path"].as_str().unwrap_or(""));
    if !path.starts_with("/lib/") {
        bail!("unexpected request");
    }
    let mut req = agent.get(format!("http://127.0.0.1:{port}{path}"));
    if let Some(r) = ask["range"].as_str() {
        req = req.header("Range", r);
    }
    let resp = req.call()?;
    let mut headers = serde_json::Map::new();
    for name in ["content-type", "content-range", "accept-ranges", "cache-control", "content-disposition", "content-security-policy", "x-content-type-options", "referrer-policy", "x-frame-options"] {
        if let Some(v) = resp.headers().get(name).and_then(|v| v.to_str().ok()) {
            headers.insert(name.into(), json!(v));
        }
    }
    let mut post = agent
        .post(format!("{}/reply/{room}/{id}", c.endpoint))
        .header("Authorization", format!("Bearer {}", c.key))
        .header("x-status", resp.status().as_str())
        .header("x-headers", Value::Object(headers).to_string())
        .header("Content-Type", "application/octet-stream");
    if let Some(n) = resp.headers().get("content-length") {
        post = post.header("Content-Length", n);
    }
    let (_, body) = resp.into_parts();
    let sent = post.send(ureq::SendBody::from_owned_reader(body.into_reader()))?;
    if sent.status() != 200 {
        bail!("the relay answered {}", sent.status());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_addresses() {
        let ok = |s| clean_endpoint(s).ok();
        assert_eq!(ok(" clutch-phone.me.workers.dev/ ").as_deref(), Some("https://clutch-phone.me.workers.dev"));
        assert_eq!(ok("https://clips.example.com/lib/abc").as_deref(), Some("https://clips.example.com"));
        assert_eq!(ok("http://127.0.0.1:8787").as_deref(), Some("http://127.0.0.1:8787"));
        // The key would travel unencrypted.
        assert_eq!(ok("http://clutch-phone.me.workers.dev"), None);
        assert_eq!(ok("http://127.0.0.1.evil.com"), None);
        assert_eq!(ok("https://user@evil.com"), None);
        assert_eq!(ok("hello"), None);
    }
}
