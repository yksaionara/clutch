//! FFmpeg / FFprobe helpers. These run as short-lived child processes at below-normal
//! priority and only on demand (never continuously, and deferred while a game is running).

use crate::app::App;
use crate::paths::Paths;
use crate::util;
use anyhow::{anyhow, Context, Result};
use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Serialize, Clone, Debug, Default)]
pub struct Probe {
    pub duration_ms: i64,
    pub width: i64,
    pub height: i64,
    pub fps: f64,
    pub codec: String,
    pub audio_tracks: Vec<String>,
    pub size: i64,
}

pub fn probe(paths: &Paths, file: &Path) -> Result<Probe> {
    let out = util::hidden_command(&paths.tool("ffprobe.exe"))
        .args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams"])
        .arg(file)
        .output()
        .context("run ffprobe")?;
    if !out.status.success() {
        return Err(anyhow!("ffprobe failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let v: Value = serde_json::from_slice(&out.stdout)?;
    let mut p = Probe::default();
    p.duration_ms = v["format"]["duration"].as_str().and_then(|s| s.parse::<f64>().ok()).map(|d| (d * 1000.0) as i64).unwrap_or(0);
    p.size = v["format"]["size"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0);
    for s in v["streams"].as_array().cloned().unwrap_or_default() {
        match s["codec_type"].as_str() {
            Some("video") if p.width == 0 => {
                p.width = s["width"].as_i64().unwrap_or(0);
                p.height = s["height"].as_i64().unwrap_or(0);
                p.codec = s["codec_name"].as_str().unwrap_or("").to_string();
                let fr = s["avg_frame_rate"].as_str().unwrap_or("0/1");
                if let Some((n, d)) = fr.split_once('/') {
                    let (n, d) = (n.parse::<f64>().unwrap_or(0.0), d.parse::<f64>().unwrap_or(1.0));
                    if d > 0.0 {
                        p.fps = (n / d * 100.0).round() / 100.0;
                    }
                }
            }
            Some("audio") => {
                let title = s["tags"]["handler_name"].as_str().or(s["tags"]["title"].as_str()).unwrap_or("Audio");
                let title = if title.eq_ignore_ascii_case("SoundHandler") { "Audio" } else { title };
                p.audio_tracks.push(title.to_string());
            }
            _ => {}
        }
    }
    Ok(p)
}

pub fn thumb_path(app: &App, id: &str) -> PathBuf {
    app.paths.cache().join("thumbs").join(format!("{id}.jpg"))
}

/// Generates (once) a 480 px wide JPEG thumbnail for a clip.
pub fn ensure_thumbnail(app: &App, id: &str) -> Result<PathBuf> {
    let out = thumb_path(app, id);
    if out.exists() {
        return Ok(out);
    }
    let clip = app.db.lock().get(id)?.ok_or_else(|| anyhow!("unknown clip"))?;
    std::fs::create_dir_all(out.parent().unwrap())?;
    let mut cmd = util::hidden_command(&app.paths.tool("ffmpeg.exe"));
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"]);
    if clip.kind != "screenshot" {
        let at = if clip.duration_ms > 3000 { (clip.duration_ms as f64 / 1000.0 * 0.4).min(5.0) } else { 0.0 };
        cmd.args(["-ss", &format!("{at:.2}")]);
    }
    cmd.arg("-i").arg(&clip.path).args(["-frames:v", "1", "-vf", "scale=480:-2", "-q:v", "4"]).arg(&out);
    let st = cmd.output()?;
    if !st.status.success() || !out.exists() {
        return Err(anyhow!("thumbnail failed: {}", String::from_utf8_lossy(&st.stderr).trim()));
    }
    Ok(out)
}

/// Rewrites a (fragmented) MP4 as a regular fast-start MP4, losslessly.
pub fn remux_faststart(paths: &Paths, file: &Path) -> Result<(PathBuf, u64)> {
    let tmp = file.with_extension("remux.mp4");
    let st = util::hidden_command(&paths.tool("ffmpeg.exe"))
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(file)
        .args(["-map", "0", "-c", "copy", "-map_metadata", "0", "-movflags", "+faststart"])
        .arg(&tmp)
        .output()?;
    if !st.status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err(anyhow!("remux failed: {}", String::from_utf8_lossy(&st.stderr).trim()));
    }
    std::fs::rename(&tmp, file)?;
    let size = std::fs::metadata(file)?.len();
    Ok((file.to_path_buf(), size))
}

#[derive(Serialize, Clone, Debug)]
pub struct Stem {
    pub index: usize,
    pub title: String,
    pub file: String,
}

/// Extracts each separate audio track (stream a:1.. ; a:0 is the mix) to an .m4a so the
/// editor can preview per-track volume changes. Lossless stream copy, cached.
pub fn extract_stems(app: &App, id: &str) -> Result<Vec<Stem>> {
    let clip = app.db.lock().get(id)?.ok_or_else(|| anyhow!("unknown clip"))?;
    let dir = app.paths.cache().join("stems").join(id);
    std::fs::create_dir_all(&dir)?;
    let tracks = if clip.tracks.is_empty() { probe(&app.paths, Path::new(&clip.path))?.audio_tracks } else { clip.tracks.clone() };
    let mut out = Vec::new();
    for (i, title) in tracks.iter().enumerate().skip(1) {
        let f = dir.join(format!("a{i}.m4a"));
        if !f.exists() {
            let st = util::hidden_command(&app.paths.tool("ffmpeg.exe"))
                .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
                .arg(&clip.path)
                .args(["-map", &format!("0:a:{i}"), "-c", "copy", "-vn"])
                .arg(&f)
                .output()?;
            if !st.status.success() {
                continue;
            }
        }
        out.push(Stem { index: i, title: title.clone(), file: f.to_string_lossy().into_owned() });
    }
    Ok(out)
}

pub fn clear_cache_for(app: &App, id: &str) {
    let _ = std::fs::remove_file(thumb_path(app, id));
    let _ = std::fs::remove_dir_all(app.paths.cache().join("stems").join(id));
}
