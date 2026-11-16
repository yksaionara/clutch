//! Storage manager: usage stats, rule-based cleanup, imports, crash recovery.
//!
//! Automatic deletion only ever happens when the user turned on "Auto cleanup" and set a
//! limit; favorites are never deleted automatically.

use crate::app::App;
use crate::db::Clip;
use crate::{tools, util};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub fn usage(app: &App) -> Value {
    let s = app.settings.read().clone();
    let clips = app.db.lock().all().unwrap_or_default();
    let total: i64 = clips.iter().filter(|c| c.exists).map(|c| c.size).sum();
    let games = app.db.lock().games().unwrap_or_default();
    let disk = util::disk_free(&s.clips_dir);
    let buf_dir = s.buffer_dir(&app.paths);
    let buffer_bytes: u64 = std::fs::read_dir(&buf_dir).map(|rd| rd.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()).unwrap_or(0);
    let favorites: i64 = clips.iter().filter(|c| c.favorite && c.exists).map(|c| c.size).sum();
    json!({
        "clips_dir": s.clips_dir,
        "clips_bytes": total,
        "clip_count": clips.len(),
        "favorites_bytes": favorites,
        "by_game": games,
        "disk_free": disk.map(|d| d.0),
        "disk_total": disk.map(|d| d.1),
        "buffer_dir": buf_dir,
        "buffer_bytes": buffer_bytes,
        "auto_cleanup": s.auto_cleanup,
        "max_storage_gb": s.max_storage_gb,
        "delete_after_days": s.delete_after_days,
    })
}

fn delete_clip(app: &App, c: &Clip) -> bool {
    let p = Path::new(&c.path);
    if p.exists() && std::fs::remove_file(p).is_err() {
        return false;
    }
    tools::clear_cache_for(app, &c.id);
    let _ = app.db.lock().delete(&c.id);
    log::info!("auto-cleanup deleted {}", c.path);
    true
}

/// Applies the configured cleanup rules (no-op unless enabled). Returns deleted count.
pub fn auto_cleanup(app: &App) -> usize {
    if !app.settings.read().auto_cleanup {
        return 0;
    }
    run_cleanup(app)
}

pub fn auto_cleanup_forced(app: &App) -> usize {
    run_cleanup(app)
}

fn run_cleanup(app: &App) -> usize {
    let s = app.settings.read().clone();
    let mut clips = app.db.lock().all().unwrap_or_default();
    clips.sort_by_key(|c| c.created_at);
    let mut deleted = 0;
    if s.delete_after_days > 0 {
        let cutoff = util::now_ms() - s.delete_after_days as i64 * 86_400_000;
        for c in clips.iter().filter(|c| !c.favorite && c.created_at < cutoff && c.exists) {
            if delete_clip(app, c) {
                deleted += 1;
            }
        }
        clips = app.db.lock().all().unwrap_or_default();
        clips.sort_by_key(|c| c.created_at);
    }
    if s.max_storage_gb > 0.0 {
        let limit = (s.max_storage_gb * 1e9) as i64;
        let mut total: i64 = clips.iter().filter(|c| c.exists).map(|c| c.size).sum();
        for c in clips.iter().filter(|c| !c.favorite && c.exists) {
            if total <= limit {
                break;
            }
            if delete_clip(app, c) {
                total -= c.size;
                deleted += 1;
            }
        }
    }
    if deleted > 0 {
        app.events.emit("clips_changed", json!({}));
    }
    deleted
}

/// Adds existing video files to the library (files stay where they are).
pub fn import(app: &Arc<App>, paths: &[String]) -> Value {
    let mut added = Vec::new();
    let mut errors = Vec::new();
    for p in paths {
        let path = PathBuf::from(p);
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        if !matches!(ext.as_str(), "mp4" | "mov" | "m4v" | "mkv" | "webm") {
            errors.push(format!("{p}: unsupported file type"));
            continue;
        }
        if app.db.lock().by_path(p).ok().flatten().is_some() {
            continue;
        }
        match tools::probe(&app.paths, &path) {
            Ok(info) => {
                let created = std::fs::metadata(&path)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or_else(util::now_ms);
                let clip = Clip {
                    id: util::random_id(12),
                    path: p.clone(),
                    kind: "import".into(),
                    title: path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
                    game: "Imported".into(),
                    created_at: created,
                    duration_ms: info.duration_ms,
                    size: info.size,
                    width: info.width,
                    height: info.height,
                    fps: info.fps,
                    codec: info.codec,
                    tracks: info.audio_tracks,
                    exists: true,
                    ..Default::default()
                };
                if app.db.lock().insert(&clip).is_ok() {
                    added.push(clip.id);
                }
            }
            Err(e) => errors.push(format!("{p}: {e}")),
        }
    }
    app.events.emit("clips_changed", json!({}));
    json!({ "added": added, "errors": errors })
}

fn marker(app: &App) -> PathBuf {
    app.paths.data.join("recording.json")
}

pub fn mark_recording(app: &App, path: &Path, kind: &str, game: &str) {
    let _ = std::fs::write(marker(app), json!({ "path": path, "kind": kind, "game": game, "started": util::now_ms() }).to_string());
}

pub fn clear_recording_marker(app: &App) {
    let _ = std::fs::remove_file(marker(app));
}

/// Startup recovery: removes half-written clip temp files, and adds a recording that was
/// interrupted by a crash or power loss to the library (fragmented MP4 stays playable).
pub fn recover(app: &Arc<App>) {
    let dir = app.settings.read().clips_dir.clone();
    fn walk(d: &Path, depth: u32, f: &mut dyn FnMut(&Path)) {
        if depth > 2 {
            return;
        }
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, depth + 1, f);
                } else {
                    f(&p);
                }
            }
        }
    }
    walk(&dir, 0, &mut |p| {
        let n = p.to_string_lossy().to_ascii_lowercase();
        if n.ends_with(".mp4.part") || n.ends_with(".png.part") || n.ends_with(".remux.mp4") {
            log::info!("removing incomplete file {}", p.display());
            let _ = std::fs::remove_file(p);
        }
    });
    let Ok(text) = std::fs::read_to_string(marker(app)) else { return };
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    clear_recording_marker(app);
    let Some(path) = v["path"].as_str().map(PathBuf::from) else { return };
    if !path.exists() || app.db.lock().by_path(&path.to_string_lossy()).ok().flatten().is_some() {
        return;
    }
    log::warn!("recovering interrupted recording {}", path.display());
    let app = app.clone();
    std::thread::spawn(move || {
        let info = tools::probe(&app.paths, &path).unwrap_or_default();
        let _ = tools::remux_faststart(&app.paths, &path);
        let size = std::fs::metadata(&path).map(|m| m.len() as i64).unwrap_or(info.size);
        let clip = Clip {
            id: util::random_id(12),
            path: path.to_string_lossy().into_owned(),
            kind: v["kind"].as_str().unwrap_or("session").into(),
            title: format!("{} (recovered)", path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()),
            game: v["game"].as_str().unwrap_or("Desktop").into(),
            created_at: v["started"].as_i64().unwrap_or_else(util::now_ms),
            duration_ms: info.duration_ms,
            size,
            width: info.width,
            height: info.height,
            fps: info.fps,
            codec: info.codec,
            tracks: info.audio_tracks,
            exists: true,
            ..Default::default()
        };
        let _ = app.db.lock().insert(&clip);
        app.events.emit("clips_changed", json!({}));
    });
}
