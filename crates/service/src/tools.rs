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
    /// Pixel shape (width, height); not square for clips recorded in a stretched resolution.
    pub sar: (i64, i64),
}

impl Probe {
    /// Size the clip has on screen, in square pixels.
    pub fn display_size(&self) -> (i64, i64) {
        let (n, d) = self.sar;
        if n <= 0 || d <= 0 || n == d {
            return (self.width, self.height);
        }
        let even = |v: f64| ((v / 2.0).round() as i64 * 2).max(2);
        if n > d {
            (even(self.width as f64 * n as f64 / d as f64), self.height)
        } else {
            (self.width, even(self.height as f64 * d as f64 / n as f64))
        }
    }
}

fn parse_sar(s: &str) -> (i64, i64) {
    s.split_once(':').and_then(|(n, d)| Some((n.parse().ok()?, d.parse().ok()?))).filter(|&(n, d)| n > 0 && d > 0).unwrap_or((1, 1))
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
                p.sar = parse_sar(s["sample_aspect_ratio"].as_str().unwrap_or(""));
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
    cmd.arg("-i").arg(&clip.path).args(["-frames:v", "1", "-vf", "scale=iw*sar:ih,scale=480:-2,setsar=1", "-q:v", "4"]).arg(&out);
    let st = cmd.output()?;
    if !st.status.success() || !out.exists() {
        return Err(anyhow!("thumbnail failed: {}", String::from_utf8_lossy(&st.stderr).trim()));
    }
    Ok(out)
}

/// Recordings longer than this are sent as they are; converting them would take too long.
const LIGHT_MAX_MS: i64 = 10 * 60_000;
const LIGHT_KEEP: usize = 40;

/// A 720p copy (about 5 Mbps) for watching over mobile data, made once and kept for a while.
/// Falls back to the original.
pub fn ensure_light(app: &App, clip: &crate::db::Clip) -> PathBuf {
    let original = PathBuf::from(&clip.path);
    let kbps = clip.size * 8 / clip.duration_ms.max(1);
    if clip.kind == "screenshot" || kbps < 8_000 || clip.duration_ms > LIGHT_MAX_MS {
        return original;
    }
    make_light(app, clip, &original).unwrap_or_else(|e| {
        log::warn!("couldn't make a light copy of {}: {e:#}", clip.id);
        original
    })
}

fn make_light(app: &App, clip: &crate::db::Clip, original: &Path) -> Result<PathBuf> {
    // One at a time: a phone asks for the same clip more than once while it waits.
    static BUSY: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
    let dir = app.paths.cache().join("light");
    // The size changes when a clip is trimmed or its sound is remixed.
    let out = dir.join(format!("{}-{}.mp4", clip.id, std::fs::metadata(original)?.len()));
    let _one = BUSY.lock();
    if out.exists() {
        return Ok(out);
    }
    std::fs::create_dir_all(&dir)?;
    let mut old: Vec<_> = std::fs::read_dir(&dir)?.flatten().filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path()))).collect();
    old.sort();
    for (_, f) in old.iter().rev().skip(LIGHT_KEEP - 1) {
        let _ = std::fs::remove_file(f);
    }
    crate::editor::detect_nvenc(app);
    let (encoder, nvenc) = crate::editor::video_encoder("h264");
    let tmp = out.with_extension("tmp.mp4");
    let mut cmd = util::hidden_command(&app.paths.tool("ffmpeg.exe"));
    cmd.args(["-hide_banner", "-loglevel", "error", "-y", "-hwaccel", "auto", "-i"]).arg(original);
    cmd.args(["-map", "0:v:0", "-map", "0:a:0?", "-vf", "scale=iw*sar:ih,scale=-2:'min(720,ih)',setsar=1", "-fpsmax", "60", "-c:v", encoder]);
    cmd.args(["-preset", if nvenc { "p4" } else { "veryfast" }, "-b:v", "5M", "-maxrate", "7M", "-bufsize", "10M", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "160k", "-movflags", "+faststart"]);
    let done = cmd.arg(&tmp).output()?;
    if !done.status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err(anyhow!("{}", String::from_utf8_lossy(&done.stderr).trim()));
    }
    std::fs::rename(&tmp, &out)?;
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

/// ffmpeg filter that sums the separate tracks at the given volumes. The limiter only acts on
/// peaks that would otherwise distort.
fn mix_filter(volumes: &[f64]) -> String {
    let mut f = String::new();
    for (i, v) in volumes.iter().enumerate() {
        f += &format!("[0:a:{}]volume={:.3}[s{i}];", i + 1, v.clamp(0.0, 2.0));
    }
    for i in 0..volumes.len() {
        f += &format!("[s{i}]");
    }
    f + &format!("amix=inputs={}:normalize=0:dropout_transition=0,alimiter=limit=0.95:level=0[mix]", volumes.len())
}

pub fn saved_mix(app: &App, id: &str) -> Option<Vec<f64>> {
    app.db.lock().meta_get(&format!("mix:{id}")).and_then(|v| serde_json::from_str(&v).ok())
}

/// Rebuilds the clip's main audio (what every player plays) from its separate tracks at new
/// volumes. Picture and separate tracks are copied untouched, so this is fast and can be
/// changed again at any time.
pub fn remix(app: &App, id: &str, volumes: &[f64]) -> Result<()> {
    let clip = app.db.lock().get(id)?.ok_or_else(|| anyhow!("unknown clip"))?;
    let file = PathBuf::from(&clip.path);
    let before = probe(&app.paths, &file)?;
    let n = before.audio_tracks.len();
    if n < 2 || volumes.len() != n - 1 {
        return Err(anyhow!("this clip has no separate audio tracks to adjust"));
    }
    let tmp = file.with_extension("remix.tmp.mp4");
    let mut cmd = util::hidden_command(&app.paths.tool("ffmpeg.exe"));
    cmd.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]).arg(&file);
    cmd.args(["-filter_complex", &mix_filter(volumes), "-map", "0:v:0", "-map", "[mix]"]);
    for i in 1..n {
        cmd.args(["-map", &format!("0:a:{i}")]);
    }
    cmd.args(["-c", "copy", "-c:a:0", "aac", "-b:a:0", "256k", "-map_metadata", "0", "-metadata:s:a:0", "handler_name=Mix"]);
    cmd.args(["-disposition:a:0", "default", "-movflags", "+faststart"]).arg(&tmp);
    let out = cmd.output()?;
    let check = || -> Result<()> {
        if !out.status.success() {
            return Err(anyhow!("{}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        // Never replace a clip with something incomplete.
        let after = probe(&app.paths, &tmp)?;
        if after.audio_tracks.len() != n || after.width != before.width || (after.duration_ms - before.duration_ms).abs() > 500 {
            return Err(anyhow!("the new file didn't match the original"));
        }
        // The player may be reading the file for a moment longer.
        let mut last = None;
        for _ in 0..20 {
            match std::fs::rename(&tmp, &file) {
                Ok(()) => return Ok(()),
                Err(e) => last = Some(e),
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        Err(anyhow!("the clip is in use: {}", last.unwrap()))
    };
    if let Err(e) = check() {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.context("couldn't change the clip's audio"));
    }
    let size = std::fs::metadata(&file)?.len();
    let db = app.db.lock();
    db.update_media(id, &clip.path, clip.duration_ms, size as i64)?;
    db.meta_set(&format!("mix:{id}"), &serde_json::to_string(volumes)?)?;
    Ok(())
}

pub fn clear_cache_for(app: &App, id: &str) {
    let _ = std::fs::remove_file(thumb_path(app, id));
    let _ = std::fs::remove_dir_all(app.paths.cache().join("stems").join(id));
    for f in std::fs::read_dir(app.paths.cache().join("light")).into_iter().flatten().flatten() {
        if f.file_name().to_string_lossy().starts_with(&format!("{id}-")) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn display_size_applies_the_pixel_shape() {
        let p = |w, h, sar: &str| Probe { width: w, height: h, sar: parse_sar(sar), ..Default::default() }.display_size();
        assert_eq!(p(1568, 1080, "60:49"), (1920, 1080));
        assert_eq!(p(1080, 1568, "49:60"), (1080, 1920));
        assert_eq!(p(1568, 1080, "1:1"), (1568, 1080));
        assert_eq!(p(1568, 1080, "0:1"), (1568, 1080), "unknown means square");
        assert_eq!(p(1568, 1080, ""), (1568, 1080));
    }

    #[test]
    fn mix_filter_sums_tracks_without_rescaling() {
        assert_eq!(
            mix_filter(&[1.0, 5.0]),
            "[0:a:1]volume=1.000[s0];[0:a:2]volume=2.000[s1];[s0][s1]amix=inputs=2:normalize=0:dropout_transition=0,alimiter=limit=0.95:level=0[mix]"
        );
    }
}
