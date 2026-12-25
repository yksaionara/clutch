//! Local control API for the UI (127.0.0.1 only).
//!
//! Security: bound to loopback; every request needs the per-launch random token (Bearer
//! header, or `?t=` for <video>/<img> URLs); the Host header must be 127.0.0.1/localhost
//! (blocks DNS-rebinding attacks from web pages); CORS is only granted to the app's origin.

use crate::app::{App, Cmd};
use crate::db::Query;
use crate::media::{header, serve_file};
use crate::settings::{apply_preset, Settings, PRESETS};
use crate::{editor, tools, util};
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tiny_http::{Method, Request, Response, Server};

const PREFERRED_PORT: u16 = 47_801;
const ALLOWED_ORIGINS: &[&str] = &["http://tauri.localhost", "https://tauri.localhost", "tauri://localhost", "http://localhost:1420"];

pub fn start(app: &Arc<App>) -> anyhow::Result<u16> {
    let server = Server::http(("127.0.0.1", PREFERRED_PORT)).or_else(|_| Server::http(("127.0.0.1", 0))).map_err(|e| anyhow::anyhow!("bind API: {e}"))?;
    let port = server.server_addr().to_ip().map(|a| a.port()).unwrap_or(0);
    app.port.store(port, Ordering::SeqCst);
    let server = Arc::new(server);
    // The event long-poll and open media streams each hold a thread for a while.
    for i in 0..12 {
        let s = server.clone();
        let a = app.clone();
        std::thread::Builder::new()
            .name(format!("clutch-api-{i}"))
            .stack_size(512 * 1024)
            .spawn(move || {
                while let Ok(req) = s.recv() {
                    if a.quit.load(Ordering::Relaxed) && !req.url().starts_with("/api/status") {
                        let _ = req.respond(Response::empty(503));
                        continue;
                    }
                    handle(&a, req);
                }
            })?;
    }
    Ok(port)
}

fn cors_headers(req: &Request) -> Vec<tiny_http::Header> {
    let origin = req.headers().iter().find(|h| h.field.equiv("Origin")).map(|h| h.value.as_str().to_string());
    match origin {
        Some(o) if ALLOWED_ORIGINS.contains(&o.as_str()) => vec![
            header("Access-Control-Allow-Origin", &o),
            header("Access-Control-Allow-Headers", "Authorization, Content-Type"),
            header("Access-Control-Allow-Methods", "GET, POST, PUT, PATCH, DELETE, OPTIONS"),
            header("Vary", "Origin"),
        ],
        _ => Vec::new(),
    }
}

fn respond_json(req: Request, status: u16, v: &Value) {
    let mut headers = cors_headers(&req);
    headers.push(header("Content-Type", "application/json"));
    headers.push(header("Cache-Control", "no-store"));
    let body = serde_json::to_vec(v).unwrap_or_default();
    let mut resp = Response::from_data(body).with_status_code(status);
    for h in headers {
        resp.add_header(h);
    }
    let _ = req.respond(resp);
}

fn ok(req: Request, v: Value) {
    respond_json(req, 200, &v)
}

fn err(req: Request, status: u16, msg: &str) {
    respond_json(req, status, &json!({ "error": msg }))
}

fn query_params(url: &str) -> Vec<(String, String)> {
    let Some((_, q)) = url.split_once('?') else { return Vec::new() };
    q.split('&')
        .filter_map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            let dec = |s: &str| percent_encoding::percent_decode_str(&s.replace('+', " ")).decode_utf8_lossy().into_owned();
            Some((dec(k), dec(v)))
        })
        .collect()
}

fn param(params: &[(String, String)], k: &str) -> Option<String> {
    params.iter().find(|(a, _)| a == k).map(|(_, b)| b.clone())
}

fn read_body(req: &mut Request) -> Value {
    let mut s = String::new();
    let _ = req.as_reader().take(8 * 1024 * 1024).read_to_string(&mut s);
    serde_json::from_str(&s).unwrap_or(Value::Null)
}

fn host_ok(req: &Request, port: u16) -> bool {
    let host = req.headers().iter().find(|h| h.field.equiv("Host")).map(|h| h.value.as_str().to_ascii_lowercase());
    match host {
        Some(h) => h == format!("127.0.0.1:{port}") || h == format!("localhost:{port}"),
        None => false,
    }
}

fn authorized(app: &App, req: &Request, params: &[(String, String)]) -> bool {
    let bearer = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("Authorization"))
        .and_then(|h| h.value.as_str().strip_prefix("Bearer ").map(|s| s.trim().to_string()));
    let token = bearer.or_else(|| param(params, "t"));
    match token {
        Some(t) => constant_eq(t.as_bytes(), app.token.as_bytes()),
        None => false,
    }
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn handle(app: &Arc<App>, mut req: Request) {
    let url = req.url().to_string();
    let path = url.split('?').next().unwrap_or("").to_string();
    let params = query_params(&url);
    let method = req.method().clone();
    let port = app.port.load(Ordering::Relaxed);

    if !host_ok(&req, port) {
        return err(req, 403, "forbidden host");
    }
    if method == Method::Options {
        let mut resp = Response::empty(204);
        for h in cors_headers(&req) {
            resp.add_header(h);
        }
        let _ = req.respond(resp);
        return;
    }
    // Counter-Strike 2 Game State Integration posts here (authenticated by a token in the body).
    if path == "/gsi/cs2" && method == Method::Post {
        let body = read_body(&mut req);
        crate::autoclip::handle_cs2(app, &body);
        let _ = req.respond(Response::empty(200));
        return;
    }
    if !authorized(app, &req, &params) {
        return err(req, 401, "unauthorized");
    }

    let seg: Vec<&str> = path.trim_matches('/').split('/').collect();
    match (method, seg.as_slice()) {
        (Method::Get, ["api", "status"]) => ok(req, app.status_json()),
        (Method::Get, ["api", "events"]) => {
            let since: u64 = param(&params, "since").and_then(|s| s.parse().ok()).unwrap_or(0);
            let events = app.events.poll(since, Duration::from_secs(20));
            ok(req, json!({ "latest": app.events.latest(), "events": events }))
        }
        (Method::Get, ["api", "settings"]) => {
            let s = app.settings.read().clone();
            let mut v = serde_json::to_value(&s).unwrap_or(Value::Null);
            // Never send the encrypted token back; only whether one is configured.
            v["cloud"]["token_protected"] = Value::Null;
            v["cloud"]["has_token"] = json!(!s.cloud.token_protected.is_empty());
            for k in ["phone_token", "phone_remote_token", "relay_key_protected"] {
                v[k] = Value::Null;
            }
            ok(req, v)
        }
        (Method::Put, ["api", "settings"]) => {
            let body = read_body(&mut req);
            match update_settings(app, body) {
                Ok(()) => ok(req, json!({ "ok": true })),
                Err(e) => err(req, 400, &format!("{e:#}")),
            }
        }
        (Method::Get, ["api", "presets"]) => {
            let list: Vec<Value> = PRESETS
                .iter()
                .map(|p| {
                    let mut v = clutch_engine::VideoConfig::default();
                    apply_preset(&mut v, p.id);
                    json!({ "id": p.id, "name": p.name, "description": p.description, "video": v })
                })
                .collect();
            ok(req, json!(list))
        }
        (Method::Get, ["api", "targets"]) => ok(req, json!({ "monitors": clutch_engine::targets::list_monitors(), "windows": clutch_engine::targets::list_windows() })),
        (Method::Get, ["api", "audio", "apps"]) => ok(req, json!(clutch_engine::audio::sessions::list_audio_apps())),
        (Method::Get, ["api", "audio", "devices"]) => ok(req, json!(clutch_engine::audio::wasapi::list_microphones())),
        (Method::Post, ["api", "audio", "mic-test"]) => {
            let body = read_body(&mut req);
            let on = body["on"].as_bool().unwrap_or(true);
            let mut probe = app.mic_probe.lock();
            *probe = None;
            if on {
                *probe = Some(clutch_engine::audio::sessions::MicProbe::start(body["device_id"].as_str().map(String::from)));
            }
            ok(req, json!({ "ok": true }))
        }
        (Method::Get, ["api", "audio", "mic-level"]) => {
            let level = app.mic_probe.lock().as_ref().map(|p| p.level()).unwrap_or(0.0);
            ok(req, json!({ "level": level }))
        }
        (Method::Get, ["api", "encoders"]) => {
            let cached = app.encoders.lock().clone();
            let v = match cached {
                Some(v) => v,
                None => {
                    let v = probe_encoders();
                    *app.encoders.lock() = Some(v.clone());
                    v
                }
            };
            ok(req, v)
        }
        (Method::Post, ["api", "replay", "save"]) => {
            let body = read_body(&mut req);
            app.send(Cmd::SaveReplay(body["seconds"].as_u64().map(|s| s as u32)));
            ok(req, json!({ "ok": true }))
        }
        (Method::Post, ["api", "recording", action]) => {
            app.send(match *action {
                "start" => Cmd::StartRecording,
                "stop" => Cmd::StopRecording,
                _ => Cmd::ToggleRecording,
            });
            ok(req, json!({ "ok": true }))
        }
        (Method::Post, ["api", "screenshot"]) => {
            app.send(Cmd::Screenshot);
            ok(req, json!({ "ok": true }))
        }
        (Method::Post, ["api", "bookmark"]) => {
            app.send(Cmd::Bookmark);
            ok(req, json!({ "ok": true }))
        }
        (Method::Post, ["api", "pause"]) => {
            let body = read_body(&mut req);
            app.send(Cmd::SetPaused(body["paused"].as_bool().unwrap_or(true)));
            ok(req, json!({ "ok": true }))
        }
        (Method::Get, ["api", "clips"]) => {
            let q = Query {
                q: param(&params, "q").unwrap_or_default(),
                game: param(&params, "game").unwrap_or_default(),
                kind: param(&params, "kind").unwrap_or_default(),
                favorites: param(&params, "favorites").map(|v| v == "1" || v == "true").unwrap_or(false),
                sort: param(&params, "sort").unwrap_or_default(),
                limit: param(&params, "limit").and_then(|v| v.parse().ok()).unwrap_or(0),
                offset: param(&params, "offset").and_then(|v| v.parse().ok()).unwrap_or(0),
            };
            match app.db.lock().list(&q) {
                Ok(list) => ok(req, json!(list)),
                Err(e) => err(req, 500, &e.to_string()),
            }
        }
        (Method::Get, ["api", "games"]) => ok(req, json!(app.db.lock().games().unwrap_or_default())),
        (Method::Get, ["api", "clips", id]) => match app.db.lock().get(id) {
            Ok(Some(c)) => ok(req, json!(c)),
            _ => err(req, 404, "clip not found"),
        },
        (Method::Patch, ["api", "clips", id]) => {
            let b = read_body(&mut req);
            let tags: Option<Vec<String>> = b.get("tags").and_then(|t| serde_json::from_value(t.clone()).ok());
            let r = app.db.lock().update_fields(id, b["title"].as_str(), b["description"].as_str(), b["favorite"].as_bool(), tags.as_deref(), b["game"].as_str());
            match r {
                Ok(()) => {
                    app.events.emit("clip_updated", json!({ "id": id }));
                    ok(req, json!({ "ok": true }))
                }
                Err(e) => err(req, 500, &e.to_string()),
            }
        }
        (Method::Delete, ["api", "clips", id]) => {
            let clip = app.db.lock().get(id).ok().flatten();
            match clip {
                Some(c) => {
                    let p = PathBuf::from(&c.path);
                    if p.exists() {
                        if let Err(e) = util::recycle(&p) {
                            return err(req, 500, &format!("could not delete file: {e}"));
                        }
                    }
                    tools::clear_cache_for(app, id);
                    let _ = app.db.lock().delete(id);
                    app.events.emit("clip_deleted", json!({ "id": id }));
                    ok(req, json!({ "ok": true, "recycled": true }))
                }
                None => err(req, 404, "clip not found"),
            }
        }
        (Method::Get, ["api", "clips", id, "match"]) => ok(req, crate::valorant::clip_json(app, id)),
        (Method::Get, ["api", "clips", id, "thumb"]) => match tools::ensure_thumbnail(app, id) {
            Ok(p) => serve_file(req, &p, None, vec![header("Cache-Control", "private, max-age=86400")]),
            Err(_) => err(req, 404, "no thumbnail"),
        },
        (Method::Get, ["media", id]) => {
            let clip = app.db.lock().get(id).ok().flatten();
            match clip {
                Some(c) => {
                    let dl = param(&params, "download").map(|_| Path::new(&c.path).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default());
                    let cors = cors_headers(&req);
                    serve_file(req, Path::new(&c.path), dl.as_deref(), cors)
                }
                None => err(req, 404, "clip not found"),
            }
        }
        (Method::Get, ["api", "clips", id, "stems"]) => match tools::extract_stems(app, id) {
            Ok(stems) => {
                let list: Vec<Value> = stems.iter().map(|s| json!({ "index": s.index, "title": s.title, "url": format!("/stem/{}/{}", id, s.index) })).collect();
                ok(req, json!({ "stems": list, "volumes": tools::saved_mix(app, id) }))
            }
            Err(e) => err(req, 500, &e.to_string()),
        },
        (Method::Post, ["api", "clips", id, "mix"]) => {
            let b = read_body(&mut req);
            let volumes: Vec<f64> = serde_json::from_value(b["volumes"].clone()).unwrap_or_default();
            match tools::remix(app, id, &volumes) {
                Ok(()) => {
                    app.events.emit("clip_updated", json!({ "id": id }));
                    ok(req, json!({ "ok": true }))
                }
                Err(e) => err(req, 500, &format!("{e:#}")),
            }
        }
        (Method::Get, ["api", "sounds"]) => ok(req, json!(crate::sounds::CLIP_SOUNDS)),
        (Method::Post, ["api", "sounds", id, "play"]) => {
            let b = read_body(&mut req);
            let volume = b["volume"].as_f64().map(|v| v as f32).unwrap_or(app.settings.read().sound_volume);
            crate::notify::play_clip_sound(id, volume);
            ok(req, json!({ "ok": true }))
        }
        (Method::Get, ["stem", id, idx]) => {
            let f = app.paths.cache().join("stems").join(id).join(format!("a{idx}.m4a"));
            let cors = cors_headers(&req);
            serve_file(req, &f, None, cors)
        }
        (Method::Post, ["api", "clips", id, "reveal"]) => {
            if let Ok(Some(c)) = app.db.lock().get(id) {
                util::reveal_in_explorer(Path::new(&c.path));
            }
            ok(req, json!({ "ok": true }))
        }
        (Method::Post, ["api", "clips", id, "open"]) => {
            if let Ok(Some(c)) = app.db.lock().get(id) {
                util::open_path(&c.path);
            }
            ok(req, json!({ "ok": true }))
        }
        (Method::Post, ["api", "clips", id, "copy-file"]) => {
            let c = app.db.lock().get(id).ok().flatten();
            match c.map(|c| util::copy_file_to_clipboard(Path::new(&c.path))) {
                Some(Ok(())) => ok(req, json!({ "ok": true })),
                Some(Err(e)) => err(req, 500, &e.to_string()),
                None => err(req, 404, "clip not found"),
            }
        }
        (Method::Post, ["api", "clipboard"]) => {
            let b = read_body(&mut req);
            let _ = util::copy_text_to_clipboard(b["text"].as_str().unwrap_or(""));
            ok(req, json!({ "ok": true }))
        }
        (Method::Post, ["api", "import"]) => {
            let b = read_body(&mut req);
            let paths: Vec<String> = serde_json::from_value(b["paths"].clone()).unwrap_or_default();
            ok(req, json!(crate::storage::import(app, &paths)))
        }
        (Method::Post, ["api", "export"]) => {
            let b = read_body(&mut req);
            match serde_json::from_value::<editor::ExportSpec>(b) {
                Ok(spec) => match editor::start_export(app, spec) {
                    Ok(job) => ok(req, json!({ "job": job })),
                    Err(e) => err(req, 400, &format!("{e:#}")),
                },
                Err(e) => err(req, 400, &format!("invalid export: {e}")),
            }
        }
        (Method::Post, ["api", "combine"]) => {
            let b = read_body(&mut req);
            match serde_json::from_value::<editor::CombineSpec>(b) {
                Ok(spec) => match editor::start_combine(app, spec) {
                    Ok(job) => ok(req, json!({ "job": job })),
                    Err(e) => err(req, 400, &format!("{e:#}")),
                },
                Err(e) => err(req, 400, &format!("invalid request: {e}")),
            }
        }
        (Method::Get, ["api", "jobs"]) => ok(req, json!(app.jobs.list())),
        (Method::Get, ["api", "jobs", id]) => match app.jobs.get(id) {
            Some(j) => ok(req, json!(j)),
            None => err(req, 404, "job not found"),
        },
        (Method::Delete, ["api", "jobs", id]) => ok(req, json!({ "cancelled": app.jobs.cancel(id) })),
        (Method::Post, ["api", "jobs", "clear"]) => {
            app.jobs.clear_finished();
            ok(req, json!({ "ok": true }))
        }
        (Method::Post, ["api", "share", "lan"]) => {
            let b = read_body(&mut req);
            match crate::lan::share(app, b["clip_id"].as_str().unwrap_or_default(), b["minutes"].as_u64().unwrap_or(30) as u32) {
                Ok(v) => ok(req, v),
                Err(e) => err(req, 500, &format!("{e:#}")),
            }
        }
        (Method::Delete, ["api", "share", "lan"]) => {
            crate::lan::stop_shares(app);
            ok(req, json!({ "ok": true }))
        }
        (Method::Get, ["api", "phone"]) => ok(req, crate::lan::phone_json(app)),
        (Method::Post, ["api", "phone"]) => {
            let b = read_body(&mut req);
            let (on, new_code) = (b["on"].as_bool().unwrap_or(true), b["new_code"].as_bool().unwrap_or(false));
            let done = if b["remote"].as_bool() == Some(true) {
                crate::relay::set(app, on, b["endpoint"].as_str(), new_code)
            } else {
                crate::lan::set_phone_access(app, on, new_code)
            };
            match done {
                Ok(()) => ok(req, crate::lan::phone_json(app)),
                Err(e) => err(req, 500, &format!("{e:#}")),
            }
        }
        (Method::Post, ["api", "share", "cloud"]) => {
            let b = read_body(&mut req);
            match crate::cloud::start_upload(app, &b) {
                Ok(job) => ok(req, json!({ "job": job })),
                Err(e) => err(req, 400, &format!("{e:#}")),
            }
        }
        (Method::Delete, ["api", "share", "cloud", id]) => match crate::cloud::revoke(app, id) {
            Ok(()) => ok(req, json!({ "ok": true })),
            Err(e) => err(req, 500, &format!("{e:#}")),
        },
        (Method::Get, ["api", "audio", "microphone"]) => {
            // Which device "the microphone source" resolves to right now.
            let pref = app.settings.read().audio.sources.iter().find_map(|s| match &s.kind {
                clutch_engine::config::AudioSourceKind::Microphone { device_id } if s.enabled => Some(device_id.clone()),
                _ => None,
            });
            let d = clutch_engine::audio::wasapi::resolve_microphone(pref.flatten().as_deref());
            ok(req, json!(d))
        }
        (Method::Post, ["api", "cloud", "test"]) => {
            let b = read_body(&mut req);
            match crate::cloud::test(app, b["endpoint"].as_str(), b["token"].as_str()) {
                Ok(v) => ok(req, v),
                Err(e) => err(req, 400, &format!("{e:#}")),
            }
        }
        (Method::Get, ["api", "qr"]) => {
            let text = param(&params, "text").unwrap_or_default();
            ok(req, json!({ "svg": qr_svg(&text) }))
        }
        (Method::Get, ["api", "storage"]) => ok(req, crate::storage::usage(app)),
        (Method::Post, ["api", "storage", "cleanup"]) => {
            let n = crate::storage::auto_cleanup_forced(app);
            ok(req, json!({ "deleted": n }))
        }
        (Method::Get, ["api", "update"]) => match crate::update::check(app) {
            Ok(info) => ok(req, json!(info)),
            Err(e) => err(req, 502, &format!("{e:#}")),
        },
        (Method::Post, ["api", "update", "install"]) => {
            let window = read_body(&mut req)["window"].as_bool().unwrap_or(true);
            match crate::update::start(app, window) {
                Ok(()) => ok(req, json!({ "ok": true })),
                Err(e) => err(req, 400, &format!("{e:#}")),
            }
        }
        (Method::Get, ["api", "update", "progress"]) => ok(req, json!(crate::update::progress())),
        (Method::Post, ["api", "update", "cancel"]) => {
            crate::update::cancel();
            ok(req, json!({ "ok": true }))
        }
        (Method::Post, ["api", "open-path"]) => {
            let b = read_body(&mut req);
            let which = b["which"].as_str().unwrap_or("clips");
            if which == "phone-guide" {
                util::open_path("https://github.com/yksaionara/clutch/blob/main/docs/PHONE_ANYWHERE.md");
                return ok(req, json!({ "ok": true }));
            }
            let s = app.settings.read();
            let p = match which {
                "logs" => app.paths.logs(),
                "data" => app.paths.data.clone(),
                _ => s.clips_dir.clone(),
            };
            drop(s);
            let _ = std::fs::create_dir_all(&p);
            util::open_path(&p.to_string_lossy());
            ok(req, json!({ "ok": true }))
        }
        (Method::Post, ["api", "ui", "open"]) => {
            crate::winmain::post(app, crate::winmain::WM_APP_OPEN_UI, 0);
            ok(req, json!({ "ok": true }))
        }
        (Method::Post, ["api", "quit"]) => {
            ok(req, json!({ "ok": true }));
            app.send(Cmd::Quit);
        }
        _ => err(req, 404, "not found"),
    }
}

fn update_settings(app: &Arc<App>, body: Value) -> anyhow::Result<()> {
    let current = app.settings.read().clone();
    let mut merged = serde_json::to_value(&current)?;
    let mut body = body;
    // Cloud token arrives in plain text once and is stored DPAPI-encrypted.
    if let Some(tok) = body.get("cloud").and_then(|c| c.get("token")).and_then(|t| t.as_str()).map(String::from) {
        if let Some(c) = body.get_mut("cloud").and_then(|c| c.as_object_mut()) {
            c.remove("token");
            c.insert("token_protected".into(), json!(if tok.is_empty() { String::new() } else { util::protect(&tok) }));
        }
    } else if let Some(c) = body.get_mut("cloud").and_then(|c| c.as_object_mut()) {
        c.remove("token_protected");
        c.remove("has_token");
    }
    // Only changed through /api/phone.
    if let Some(b) = body.as_object_mut() {
        for k in ["phone_token", "phone_access", "phone_remote", "phone_remote_url", "phone_remote_token", "relay_key_protected"] {
            b.remove(k);
        }
    }
    merge(&mut merged, body);
    let mut s: Settings = serde_json::from_value(merged)?;
    if s.preset != "custom" && s.preset != current.preset {
        apply_preset(&mut s.video, &s.preset);
    }
    s.sanitize();
    s.save(&app.paths)?;
    *app.settings.write() = s;
    app.send(Cmd::SettingsChanged);
    Ok(())
}

fn merge(base: &mut Value, over: Value) {
    match (base, over) {
        (Value::Object(b), Value::Object(o)) => {
            for (k, v) in o {
                match b.get_mut(&k) {
                    Some(bv) if bv.is_object() && v.is_object() => merge(bv, v),
                    _ => {
                        b.insert(k, v);
                    }
                }
            }
        }
        (b, o) => *b = o,
    }
}

fn probe_encoders() -> Value {
    let gpu = clutch_engine::d3d::create_gpu(None);
    match gpu {
        Ok(g) => {
            let list = clutch_engine::encoder::probe_encoders(&g);
            let recommended = if list.iter().any(|(_, b, _)| *b == clutch_engine::EncoderBackend::Nvenc) {
                "NVIDIA NVENC detected — hardware encoding with near-zero game impact. Recommended: Competitive Lightweight (1080p60) for ranked play, Balanced (1080p120) otherwise."
            } else if list.iter().any(|(_, b, _)| *b != clutch_engine::EncoderBackend::Software) {
                "Hardware encoder detected. Recommended: Competitive Lightweight (1080p60)."
            } else {
                "No hardware encoder found; software encoding uses CPU. Recommended: 720p/1080p at 30–60 fps."
            };
            json!({
                "gpu": g.adapter,
                "encoders": list.iter().map(|(c, b, n)| json!({ "codec": c, "backend": b, "name": n })).collect::<Vec<_>>(),
                "recommendation": recommended,
            })
        }
        Err(e) => json!({ "error": format!("{e:#}"), "encoders": [] }),
    }
}

pub fn qr_svg(text: &str) -> String {
    use qrcode::render::svg;
    match qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M) {
        Ok(code) => code.render::<svg::Color>().min_dimensions(240, 240).quiet_zone(true).dark_color(svg::Color("#0b0b10")).light_color(svg::Color("#ffffff")).build(),
        Err(_) => String::new(),
    }
}
