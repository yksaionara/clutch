//! Cloud share links via the self-hosted Clutch share worker (cloud/worker: a Cloudflare
//! Worker + R2 bucket you deploy to your own account; free tier is enough for most people).
//!
//! Nothing is ever uploaded automatically: uploads start only from an explicit "Create link"
//! action. Uploads pause while a game is running unless the user allows uploading in-game,
//! and are retried with backoff on network errors.

use crate::app::App;
use crate::util;
use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

const PART_SIZE: u64 = 48 * 1024 * 1024;

pub(crate) fn agent(timeout_secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(timeout_secs))).http_status_as_error(false).build().into()
}

fn creds(app: &App) -> Result<(String, String)> {
    let s = app.settings.read();
    if !s.cloud.enabled || s.cloud.endpoint.trim().is_empty() {
        return Err(anyhow!("cloud sharing is not configured (Settings → Sharing)"));
    }
    let token = util::unprotect(&s.cloud.token_protected);
    if token.is_empty() {
        return Err(anyhow!("cloud admin token is missing"));
    }
    Ok((s.cloud.endpoint.trim().trim_end_matches('/').to_string(), token))
}

pub(crate) fn check(resp: ureq::http::Response<ureq::Body>) -> Result<Value> {
    let status = resp.status().as_u16();
    let mut resp = resp;
    let text = resp.body_mut().read_to_string().unwrap_or_default();
    let v: Value = serde_json::from_str(&text).unwrap_or(json!({ "raw": text }));
    if status >= 400 {
        return Err(anyhow!("server returned {status}: {}", v["error"].as_str().unwrap_or(text.as_str())));
    }
    Ok(v)
}

pub fn test(app: &App, endpoint: Option<&str>, token: Option<&str>) -> Result<Value> {
    let (ep, tok) = match (endpoint, token) {
        (Some(e), Some(t)) if !t.is_empty() => (e.trim().trim_end_matches('/').to_string(), t.to_string()),
        (Some(e), _) => {
            let t = util::unprotect(&app.settings.read().cloud.token_protected);
            (e.trim().trim_end_matches('/').to_string(), t)
        }
        _ => creds(app)?,
    };
    let r = agent(15).get(&format!("{ep}/api/health")).header("Authorization", &format!("Bearer {tok}")).call()?;
    check(r)
}

/// Starts an upload job. Body: { clip_id, visibility, expires_days, password, title }.
pub fn start_upload(app: &Arc<App>, body: &Value) -> Result<String> {
    let (ep, tok) = creds(app)?;
    let id = body["clip_id"].as_str().ok_or_else(|| anyhow!("clip_id missing"))?.to_string();
    let clip = app.db.lock().get(&id)?.ok_or_else(|| anyhow!("unknown clip"))?;
    if !Path::new(&clip.path).exists() {
        return Err(anyhow!("the clip file is missing"));
    }
    let (job, cancel) = app.jobs.create("upload", &id, &clip.title);
    let defaults = app.settings.read().cloud.clone();
    let visibility = body["visibility"].as_str().unwrap_or(&defaults.default_visibility).to_string();
    let expires_days = body["expires_days"].as_u64().unwrap_or(defaults.default_expiry_days as u64);
    let password = body["password"].as_str().unwrap_or("").to_string();
    let title = body["title"].as_str().map(String::from).unwrap_or_else(|| clip.title.clone());
    let app2 = app.clone();
    let job2 = job.clone();
    std::thread::spawn(move || {
        let r = upload(&app2, &job2, &ep, &tok, &clip, &visibility, expires_days, &password, &title, &cancel);
        match r {
            Ok(v) => {
                let url = v["url"].as_str().unwrap_or("").to_string();
                let share_id = v["id"].as_str().unwrap_or("").to_string();
                let expires = v["expires_at"].as_i64();
                let _ = app2.db.lock().set_share(&clip.id, Some(&url), Some(&share_id), Some(&visibility), expires);
                app2.jobs.finish(&job2, Ok(v));
                app2.events.emit("clip_updated", json!({ "id": clip.id }));
            }
            Err(e) => {
                log::warn!("upload failed: {e:#}");
                app2.jobs.finish(&job2, Err(format!("{e:#}")));
            }
        }
        app2.events.emit("jobs", json!({}));
    });
    Ok(job)
}

#[allow(clippy::too_many_arguments)]
fn upload(
    app: &Arc<App>,
    job: &str,
    ep: &str,
    tok: &str,
    clip: &crate::db::Clip,
    visibility: &str,
    expires_days: u64,
    password: &str,
    title: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Value> {
    let path = Path::new(&clip.path);
    let size = std::fs::metadata(path)?.len();
    let a = agent(120);
    let auth = format!("Bearer {tok}");
    app.jobs.update(job, "running", 0.0, "Starting upload");
    let init = check(
        a.post(&format!("{ep}/api/uploads"))
            .header("Authorization", &auth)
            .send_json(json!({
                "filename": path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(),
                "size": size, "title": title, "game": clip.game, "duration_ms": clip.duration_ms,
                "width": clip.width, "height": clip.height, "visibility": visibility,
                "expires_days": expires_days, "password": password,
                "content_type": crate::media::content_type(path),
            }))?,
    )?;
    let share_id = init["id"].as_str().ok_or_else(|| anyhow!("bad init response"))?.to_string();
    let upload_id = init["upload_id"].as_str().unwrap_or("").to_string();
    let parts = upload_parts(app, job, &a, &auth, path, size, PART_SIZE, |n| format!("{ep}/api/uploads/{share_id}/parts/{n}?upload_id={upload_id}"), cancel)
        .inspect_err(|_| {
            let _ = a.delete(&format!("{ep}/api/uploads/{share_id}?upload_id={upload_id}")).header("Authorization", &auth).call();
        })?;
    let done = check(a.post(&format!("{ep}/api/uploads/{share_id}/complete")).header("Authorization", &auth).send_json(json!({ "upload_id": upload_id, "parts": parts }))?)?;
    // Thumbnail for link previews (best effort).
    if let Ok(thumb) = crate::tools::ensure_thumbnail(app, &clip.id) {
        if let Ok(bytes) = std::fs::read(thumb) {
            let _ = a.put(&format!("{ep}/api/uploads/{share_id}/thumb")).header("Authorization", &auth).header("Content-Type", "image/jpeg").send(&bytes[..]);
        }
    }
    Ok(done)
}

/// Uploads a file in parts. Pauses while a game
/// runs unless allowed, retries each part with backoff, and reports progress on `job`.
/// Returns the `[{part, etag}]` list for the completion call.
#[allow(clippy::too_many_arguments)]
pub(crate) fn upload_parts(
    app: &Arc<App>,
    job: &str,
    a: &ureq::Agent,
    auth: &str,
    path: &Path,
    size: u64,
    part_size: u64,
    part_url: impl Fn(u64) -> String,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<Value>> {
    let mut file = std::fs::File::open(path)?;
    let mut parts = Vec::new();
    let nparts = size.div_ceil(part_size).max(1);
    let mut sent = 0u64;
    for n in 0..nparts {
        // Pause while gaming unless explicitly allowed.
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(anyhow!("cancelled"));
            }
            // Competitive mode always pauses uploads during a match.
            let (allow, competitive) = {
                let s = app.settings.read();
                (s.cloud.upload_while_gaming, s.competitive_mode)
            };
            let gaming = app.game_active() && (!allow || competitive);
            if !gaming {
                break;
            }
            app.jobs.update(job, "paused", sent as f64 / size.max(1) as f64, "Paused while you're in a game");
            std::thread::sleep(Duration::from_secs(2));
        }
        let len = part_size.min(size - n * part_size);
        let mut buf = vec![0u8; len as usize];
        file.seek(SeekFrom::Start(n * part_size))?;
        file.read_exact(&mut buf)?;
        let mut attempt = 0;
        let etag = loop {
            attempt += 1;
            let r = a.put(&part_url(n + 1)).header("Authorization", auth).header("Content-Type", "application/octet-stream").send(&buf[..]);
            match r.map_err(anyhow::Error::from).and_then(check) {
                Ok(v) => break v["etag"].as_str().unwrap_or("").to_string(),
                Err(e) if attempt < 5 => {
                    app.jobs.update(job, "running", sent as f64 / size.max(1) as f64, &format!("Retrying ({attempt}/5)…"));
                    log::info!("upload part {} retry {attempt}: {e:#}", n + 1);
                    std::thread::sleep(Duration::from_secs(2u64.pow(attempt)));
                }
                Err(e) => return Err(e),
            }
        };
        parts.push(json!({ "part": n + 1, "etag": etag }));
        sent += len;
        app.jobs.update(job, "running", (sent as f64 / size.max(1) as f64) * 0.97, &format!("Uploading {} / {}", util::human_bytes(sent), util::human_bytes(size)));
    }
    Ok(parts)
}

pub fn revoke(app: &App, clip_id: &str) -> Result<()> {
    let clip = app.db.lock().get(clip_id)?.ok_or_else(|| anyhow!("unknown clip"))?;
    if let Some(share_id) = clip.share_id.as_deref().filter(|s| !s.is_empty()) {
        let (ep, tok) = creds(app)?;
        check(agent(30).delete(&format!("{ep}/api/clips/{share_id}")).header("Authorization", &format!("Bearer {tok}")).call()?)?;
    }
    app.db.lock().set_share(clip_id, None, None, None, None)?;
    app.events.emit("clip_updated", json!({ "id": clip_id }));
    Ok(())
}
