//! Export engine for the editor.
//!
//! The UI sends an edit decision list (segments, crop, canvas, text, audio mix); this module
//! turns it into one FFmpeg filter graph and runs it as a child process with progress
//! reporting. Exports never contain a watermark, logo, intro or outro: the filter graph only
//! contains what the user put in the edit.

use crate::app::App;
use crate::db::Clip;
use crate::util;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(default)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    pub speed: f64,
}

impl Default for Segment {
    fn default() -> Self {
        Self { start: 0.0, end: 0.0, speed: 1.0 }
    }
}

/// Normalized (0..1) rectangle in source coordinates.
#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(default)]
pub struct TextOverlay {
    pub text: String,
    /// Normalized center position on the output canvas.
    pub x: f64,
    pub y: f64,
    /// Font size relative to output height.
    pub size: f64,
    pub color: String,
    pub background: bool,
    pub bold: bool,
    /// Output-time window in seconds (None = whole video).
    pub start: Option<f64>,
    pub end: Option<f64>,
}

impl Default for TextOverlay {
    fn default() -> Self {
        Self { text: String::new(), x: 0.5, y: 0.15, size: 0.05, color: "#FFFFFF".into(), background: false, bold: true, start: None, end: None }
    }
}

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(default)]
pub struct ImageOverlay {
    pub path: String,
    pub x: f64,
    pub y: f64,
    /// Width relative to canvas width.
    pub w: f64,
}

impl Default for ImageOverlay {
    fn default() -> Self {
        Self { path: String::new(), x: 0.5, y: 0.5, w: 0.25 }
    }
}

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(default)]
pub struct TrackMix {
    /// Audio stream index within the file (a:N).
    pub index: usize,
    pub volume: f64,
    pub muted: bool,
}

impl Default for TrackMix {
    fn default() -> Self {
        Self { index: 0, volume: 1.0, muted: false }
    }
}

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(default)]
pub struct Output {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub codec: String,
    /// high | medium | small
    pub quality: String,
    /// mp4 | gif
    pub format: String,
    pub audio_kbps: u32,
}

impl Default for Output {
    fn default() -> Self {
        Self { width: 0, height: 0, fps: 0.0, codec: "h264".into(), quality: "high".into(), format: "mp4".into(), audio_kbps: 192 }
    }
}

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(default)]
pub struct ExportSpec {
    pub clip_id: String,
    pub title: String,
    pub segments: Vec<Segment>,
    pub crop: Option<Rect>,
    pub rotate: i32,
    /// source | 9:16 | 16:9 | 1:1 | 4:5
    pub canvas: String,
    /// blur | black | fill
    pub fit: String,
    /// Foreground width relative to the canvas (vertical layouts).
    pub fg_scale: f64,
    /// Foreground vertical position 0..1 (vertical layouts).
    pub fg_y: f64,
    pub texts: Vec<TextOverlay>,
    pub image: Option<ImageOverlay>,
    pub tracks: Vec<TrackMix>,
    pub output: Output,
}

impl Default for ExportSpec {
    fn default() -> Self {
        Self {
            clip_id: String::new(),
            title: String::new(),
            segments: Vec::new(),
            crop: None,
            rotate: 0,
            canvas: "source".into(),
            fit: "blur".into(),
            fg_scale: 1.0,
            fg_y: 0.5,
            texts: Vec::new(),
            image: None,
            tracks: Vec::new(),
            output: Output::default(),
        }
    }
}

pub struct Plan {
    pub args: Vec<String>,
    pub filter: String,
    pub duration: f64,
    pub out_path: PathBuf,
    pub text_files: Vec<PathBuf>,
}

fn even(v: f64) -> u32 {
    ((v.round() as u32).max(2)) & !1
}

fn atempo_chain(speed: f64) -> String {
    let mut s = speed.clamp(0.1, 16.0);
    let mut parts = Vec::new();
    while s < 0.5 {
        parts.push("atempo=0.5".to_string());
        s /= 0.5;
    }
    while s > 2.0 {
        parts.push("atempo=2.0".to_string());
        s /= 2.0;
    }
    if (s - 1.0).abs() > 1e-6 {
        parts.push(format!("atempo={s:.6}"));
    }
    if parts.is_empty() {
        "anull".into()
    } else {
        parts.join(",")
    }
}

fn hex_color(c: &str) -> String {
    let h = c.trim().trim_start_matches('#');
    if h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()) {
        format!("0x{h}")
    } else {
        "white".into()
    }
}

/// Escapes a path for use inside an FFmpeg filter argument.
fn filter_path(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/").replace(':', "\\:").replace('\'', "\\'")
}

fn canvas_size(spec: &ExportSpec, src_w: f64, src_h: f64) -> (u32, u32) {
    let o = &spec.output;
    let ratio = match spec.canvas.as_str() {
        "9:16" => Some(9.0 / 16.0),
        "16:9" => Some(16.0 / 9.0),
        "1:1" => Some(1.0),
        "4:5" => Some(4.0 / 5.0),
        _ => None,
    };
    match ratio {
        Some(r) => {
            if o.width > 0 && o.height > 0 {
                return (even(o.width as f64), even(o.height as f64));
            }
            // Default sizes: 1080 on the short side.
            if r < 1.0 {
                (1080, even(1080.0 / r))
            } else {
                (even(1080.0 * r), 1080)
            }
        }
        None => {
            if o.width > 0 && o.height > 0 {
                (even(o.width as f64), even(o.height as f64))
            } else if o.height > 0 {
                (even(src_w * o.height as f64 / src_h), even(o.height as f64))
            } else {
                (even(src_w), even(src_h))
            }
        }
    }
}

/// Builds the FFmpeg command for an export. `src` is the clip's on-screen size and frame rate;
/// `stretched` clips are stored in another size and are brought to `src` first, so that crops,
/// text and every app the export is uploaded to see ordinary square pixels.
#[allow(clippy::too_many_arguments)]
pub fn plan(spec: &ExportSpec, clip: &Clip, src: (f64, f64, f64), stretched: bool, audio_streams: usize, fonts: &Fonts, work: &Path, out_dir: &Path) -> Result<Plan> {
    let (src_w0, src_h0, src_fps) = src;
    let total = clip.duration_ms as f64 / 1000.0;
    let mut segs: Vec<Segment> = spec
        .segments
        .iter()
        .filter(|s| s.end > s.start + 0.05)
        .map(|s| Segment { start: s.start.max(0.0), end: if total > 0.0 { s.end.min(total) } else { s.end }, speed: if s.speed > 0.0 { s.speed.clamp(0.1, 16.0) } else { 1.0 } })
        .collect();
    if segs.is_empty() {
        segs.push(Segment { start: 0.0, end: total.max(0.1), speed: 1.0 });
    }
    // Input seeking bounds the decode to the region actually used (fast for long recordings).
    let g_start = segs.iter().map(|s| s.start).fold(f64::MAX, f64::min);
    let g_end = segs.iter().map(|s| s.end).fold(0.0, f64::max);
    let duration: f64 = segs.iter().map(|s| (s.end - s.start) / s.speed).sum();

    // Geometry after crop + rotate.
    let (mut w, mut h) = (src_w0, src_h0);
    let mut vf: Vec<String> = Vec::new();
    if stretched {
        vf.push(format!("scale={src_w0}:{src_h0}:flags=lanczos,setsar=1"));
    }
    if let Some(c) = &spec.crop {
        let cw = even((c.w.clamp(0.02, 1.0) * src_w0).min(src_w0));
        let ch = even((c.h.clamp(0.02, 1.0) * src_h0).min(src_h0));
        let cx = (c.x.clamp(0.0, 1.0) * src_w0).min(src_w0 - cw as f64).max(0.0).round();
        let cy = (c.y.clamp(0.0, 1.0) * src_h0).min(src_h0 - ch as f64).max(0.0).round();
        vf.push(format!("crop={cw}:{ch}:{cx}:{cy}"));
        w = cw as f64;
        h = ch as f64;
    }
    match spec.rotate.rem_euclid(360) {
        90 => {
            vf.push("transpose=1".into());
            std::mem::swap(&mut w, &mut h);
        }
        180 => vf.push("transpose=1,transpose=1".into()),
        270 => {
            vf.push("transpose=2".into());
            std::mem::swap(&mut w, &mut h);
        }
        _ => {}
    }
    let (cw, ch) = canvas_size(spec, w, h);
    let gif = spec.output.format == "gif";
    let out_fps = if gif {
        if spec.output.fps > 0.0 { spec.output.fps.min(30.0) } else { 20.0 }
    } else if spec.output.fps > 0.0 {
        spec.output.fps
    } else {
        src_fps.max(1.0)
    };

    let mut f: Vec<String> = Vec::new();
    let n = segs.len();
    let pre = if vf.is_empty() { "null".to_string() } else { vf.join(",") };
    f.push(format!("[0:v]{pre},split={n}{}", (0..n).map(|i| format!("[vs{i}]")).collect::<String>()));
    for (i, s) in segs.iter().enumerate() {
        let a = s.start - g_start;
        let b = s.end - g_start;
        f.push(format!("[vs{i}]trim=start={a:.4}:end={b:.4},setpts=(PTS-STARTPTS)/{:.6}[v{i}]", s.speed));
    }

    // Audio: mix the requested tracks (stems if present, otherwise the main track).
    let mut mix: Vec<TrackMix> = spec.tracks.iter().filter(|t| t.index < audio_streams && !t.muted && t.volume > 0.0).cloned().collect();
    if spec.tracks.is_empty() && audio_streams > 0 {
        mix.push(TrackMix { index: 0, volume: 1.0, muted: false });
    }
    let has_audio = !mix.is_empty() && !gif;
    if has_audio {
        for (k, t) in mix.iter().enumerate() {
            f.push(format!("[0:a:{}]volume={:.3},aresample=48000[am{k}]", t.index, t.volume.clamp(0.0, 4.0)));
        }
        let ins: String = (0..mix.len()).map(|k| format!("[am{k}]")).collect();
        if mix.len() > 1 {
            f.push(format!("{ins}amix=inputs={}:normalize=0:duration=longest,alimiter=limit=0.97[amix]", mix.len()));
        } else {
            f.push(format!("{ins}anull[amix]"));
        }
        f.push(format!("[amix]asplit={n}{}", (0..n).map(|i| format!("[as{i}]")).collect::<String>()));
        for (i, s) in segs.iter().enumerate() {
            let a = s.start - g_start;
            let b = s.end - g_start;
            f.push(format!("[as{i}]atrim=start={a:.4}:end={b:.4},asetpts=PTS-STARTPTS,{}[a{i}]", atempo_chain(s.speed)));
        }
    }
    let concat_in: String = (0..n).map(|i| if has_audio { format!("[v{i}][a{i}]") } else { format!("[v{i}]") }).collect();
    if has_audio {
        f.push(format!("{concat_in}concat=n={n}:v=1:a=1[vc][ac]"));
    } else {
        f.push(format!("{concat_in}concat=n={n}:v=1:a=0[vc]"));
    }

    // Canvas composition.
    let fg_scale = spec.fg_scale.clamp(0.2, 3.0);
    let is_canvas = spec.canvas != "source";
    if is_canvas && spec.fit == "blur" {
        f.push("[vc]split=2[bgsrc][fgsrc]".into());
        f.push(format!("[bgsrc]scale={cw}:{ch}:force_original_aspect_ratio=increase,crop={cw}:{ch},boxblur=luma_radius=min(h\\,w)/24:luma_power=2,eq=brightness=-0.06:saturation=1.15[bg]"));
        let fw = even(cw as f64 * fg_scale);
        f.push(format!("[fgsrc]scale={fw}:-2[fg]"));
        f.push(format!("[bg][fg]overlay=x=(W-w)/2:y=(H-h)*{:.4}[vcan]", spec.fg_y.clamp(0.0, 1.0)));
    } else if is_canvas && spec.fit == "fill" {
        f.push(format!("[vc]scale={cw}:{ch}:force_original_aspect_ratio=increase,crop={cw}:{ch}[vcan]"));
    } else if is_canvas {
        let fw = even(cw as f64 * fg_scale);
        f.push(format!("[vc]scale={fw}:-2,pad={cw}:{ch}:(ow-iw)/2:(oh-ih)*{:.4}:black[vcan]", spec.fg_y.clamp(0.0, 1.0)));
    } else {
        f.push(format!("[vc]scale={cw}:{ch}:flags=lanczos[vcan]"));
    }
    let mut last = "vcan".to_string();

    // Image / GIF overlay.
    let mut extra_inputs: Vec<String> = Vec::new();
    if let Some(img) = &spec.image {
        if !img.path.is_empty() && Path::new(&img.path).exists() {
            let iw = even(cw as f64 * img.w.clamp(0.02, 1.0));
            extra_inputs.push(img.path.clone());
            f.push(format!("[1:v]scale={iw}:-2,format=rgba[img]"));
            f.push(format!("[{last}][img]overlay=x=(W-w)*{:.4}:y=(H-h)*{:.4}:shortest=1:eof_action=pass[vimg]", img.x.clamp(0.0, 1.0), img.y.clamp(0.0, 1.0)));
            last = "vimg".into();
        }
    }

    // Text overlays (text goes through files so no escaping issues with user text).
    let mut text_files = Vec::new();
    for (i, t) in spec.texts.iter().enumerate() {
        if t.text.trim().is_empty() {
            continue;
        }
        let tf = work.join(format!("text{i}.txt"));
        std::fs::write(&tf, t.text.as_bytes())?;
        let size = (ch as f64 * t.size.clamp(0.01, 0.3)).round().max(8.0);
        let mut dt = format!(
            "drawtext=fontfile='{}':textfile='{}':fontsize={size}:fontcolor={}:x=(w-text_w)*{:.4}:y=(h-text_h)*{:.4}:borderw={}:bordercolor=black@0.55",
            filter_path(fonts.pick(&t.text, t.bold)),
            filter_path(&tf),
            hex_color(&t.color),
            t.x.clamp(0.0, 1.0),
            t.y.clamp(0.0, 1.0),
            (size / 14.0).round().max(1.0)
        );
        if t.background {
            dt.push_str(&format!(":box=1:boxcolor=black@0.45:boxborderw={}", (size / 3.0).round()));
        }
        if t.start.is_some() || t.end.is_some() {
            let a = t.start.unwrap_or(0.0);
            let b = t.end.unwrap_or(duration + 1.0);
            dt.push_str(&format!(":enable='between(t\\,{a:.3}\\,{b:.3})'"));
        }
        f.push(format!("[{last}]{dt}[vt{i}]"));
        last = format!("vt{i}");
        text_files.push(tf);
    }

    if gif {
        f.push(format!("[{last}]fps={out_fps},scale='min(iw,560)':-2:flags=lanczos,split[g1][g2]"));
        f.push("[g1]palettegen=stats_mode=diff[pal]".into());
        f.push("[g2][pal]paletteuse=dither=sierra2_4a[vout]".into());
    } else {
        f.push(format!("[{last}]fps={out_fps},format=yuv420p[vout]"));
    }

    let title = if spec.title.trim().is_empty() { format!("{} edit", clip.title) } else { spec.title.clone() };
    let ext = if gif { "gif" } else { "mp4" };
    let out_path = util::unique_path(&out_dir.join(format!("{} {}.{ext}", util::sanitize_filename(&title), util::file_timestamp())));

    let mut args: Vec<String> = vec!["-hide_banner".into(), "-y".into(), "-nostats".into(), "-progress".into(), "pipe:1".into()];
    args.extend(["-ss".into(), format!("{g_start:.4}"), "-to".into(), format!("{g_end:.4}"), "-i".into(), clip.path.clone()]);
    for inp in &extra_inputs {
        if inp.to_ascii_lowercase().ends_with(".gif") {
            args.extend(["-ignore_loop".into(), "0".into()]);
        } else {
            args.extend(["-loop".into(), "1".into()]);
        }
        args.extend(["-i".into(), inp.clone()]);
    }
    let script = work.join("filter.txt");
    let filter = f.join(";\n");
    std::fs::write(&script, &filter)?;
    args.extend(["-/filter_complex".into(), script.to_string_lossy().into_owned()]);
    args.extend(["-map".into(), "[vout]".into()]);
    if has_audio {
        args.extend(["-map".into(), "[ac]".into()]);
    }
    args.extend(["-t".into(), format!("{duration:.4}")]);
    if !gif {
        args.extend(encode_args(&spec.output, cw, ch, out_fps, has_audio, &title));
    } else {
        args.extend(["-loop".into(), "0".into()]);
    }
    args.push(out_path.to_string_lossy().into_owned());
    Ok(Plan { args, filter, duration, out_path, text_files })
}

/// Video/audio encoder arguments shared by exports and combines.
fn encode_args(out: &Output, cw: u32, ch: u32, out_fps: f64, has_audio: bool, title: &str) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    let q = match out.quality.as_str() {
        "small" => 28,
        "medium" => 23,
        _ => 19,
    };
    let pixels = (cw as f64) * (ch as f64) * out_fps;
    // Cap peak bitrate relative to resolution*fps: ~0.12 bits/pixel at "high".
    let cap_kbps = ((pixels * 0.12 / 1000.0) as u32).clamp(4_000, 120_000);
    let (enc, hw) = video_encoder(&out.codec);
    args.extend(["-c:v".into(), enc.into()]);
    if hw {
        args.extend(["-preset".into(), "p6".into(), "-tune".into(), "hq".into(), "-rc".into(), "vbr".into(), "-cq".into(), q.to_string(), "-b:v".into(), "0".into()]);
        args.extend(["-maxrate".into(), format!("{cap_kbps}k"), "-bufsize".into(), format!("{}k", cap_kbps * 2)]);
        args.extend(["-spatial-aq".into(), "1".into(), "-bf".into(), "2".into()]);
    } else if enc == "libsvtav1" {
        args.extend(["-preset".into(), "8".into(), "-crf".into(), (q + 8).to_string()]);
    } else {
        args.extend(["-preset".into(), "medium".into(), "-crf".into(), (q - 1).to_string()]);
        args.extend(["-maxrate".into(), format!("{cap_kbps}k"), "-bufsize".into(), format!("{}k", cap_kbps * 2)]);
    }
    if out.codec == "h264" {
        args.extend(["-profile:v".into(), "high".into()]);
    }
    if out.codec == "hevc" {
        // hvc1 tag is required for playback on iPhone/QuickTime.
        args.extend(["-tag:v".into(), "hvc1".into()]);
    }
    args.extend(["-g".into(), format!("{}", (out_fps * 2.0).round() as u32)]);
    args.extend(["-color_primaries".into(), "bt709".into(), "-color_trc".into(), "bt709".into(), "-colorspace".into(), "bt709".into()]);
    if has_audio {
        args.extend(["-c:a".into(), "aac".into(), "-b:a".into(), format!("{}k", out.audio_kbps.clamp(96, 320)), "-ar".into(), "48000".into(), "-ac".into(), "2".into()]);
    }
    args.extend(["-movflags".into(), "+faststart".into(), "-map_metadata".into(), "-1".into(), "-metadata".into(), format!("title={title}")]);
    args
}

#[derive(Deserialize, Debug)]
pub struct CombineSpec {
    pub clip_ids: Vec<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub output: Output,
}

/// Joins several clips back to back into one video (resolution/frame rate of the first clip;
/// others are scaled and letterboxed to match). Uses each clip's main (mixed) audio track.
pub fn start_combine(app: &Arc<App>, spec: CombineSpec) -> Result<String> {
    if spec.clip_ids.len() < 2 {
        return Err(anyhow!("select at least two clips"));
    }
    let mut clips = Vec::new();
    for id in &spec.clip_ids {
        let c = app.db.lock().get(id)?.ok_or_else(|| anyhow!("unknown clip {id}"))?;
        if c.kind == "screenshot" || !Path::new(&c.path).exists() {
            return Err(anyhow!("\"{}\" can't be combined (missing file or a screenshot)", c.title));
        }
        clips.push(c);
    }
    let title = if spec.title.trim().is_empty() { format!("{} montage", clips[0].game) } else { spec.title.clone() };
    let (job, cancel) = app.jobs.create("export", &clips[0].id, &title);
    let app = app.clone();
    let job2 = job.clone();
    std::thread::spawn(move || {
        let r = run_combine(&app, &job2, &clips, &title, &spec.output, &cancel);
        match r {
            Ok(id) => {
                app.jobs.finish(&job2, Ok(json!({ "clip_id": id })));
                app.events.emit("clip_saved", json!({ "id": id }));
            }
            Err(e) => app.jobs.finish(&job2, Err(format!("{e:#}"))),
        }
        app.events.emit("jobs", json!({}));
    });
    Ok(job)
}

fn run_combine(app: &Arc<App>, job: &str, clips: &[Clip], title: &str, output: &Output, cancel: &Arc<AtomicBool>) -> Result<String> {
    app.jobs.update(job, "running", 0.0, "Preparing");
    detect_nvenc(app);
    let probes: Vec<crate::tools::Probe> = clips.iter().map(|c| crate::tools::probe(&app.paths, Path::new(&c.path))).collect::<Result<_>>()?;
    let (w, h) = probes[0].display_size();
    let (w, h) = (even(w as f64), even(h as f64));
    let fps = if output.fps > 0.0 { output.fps } else { probes[0].fps.max(1.0) };
    let total: f64 = probes.iter().map(|p| p.duration_ms as f64 / 1000.0).sum();
    let mut f = Vec::new();
    let mut args: Vec<String> = vec!["-hide_banner".into(), "-y".into(), "-nostats".into(), "-progress".into(), "pipe:1".into()];
    for (i, (c, p)) in clips.iter().zip(&probes).enumerate() {
        args.extend(["-i".into(), c.path.clone()]);
        let (dw, dh) = p.display_size();
        f.push(format!("[{i}:v]scale={dw}:{dh},setsar=1,scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:black,setsar=1,fps={fps},format=yuv420p[v{i}]"));
        if p.audio_tracks.is_empty() {
            f.push(format!("anullsrc=r=48000:cl=stereo,atrim=duration={:.3}[a{i}]", p.duration_ms as f64 / 1000.0));
        } else {
            f.push(format!("[{i}:a:0]aresample=48000,aformat=channel_layouts=stereo[a{i}]"));
        }
    }
    let ins: String = (0..clips.len()).map(|i| format!("[v{i}][a{i}]")).collect();
    f.push(format!("{ins}concat=n={}:v=1:a=1[vout][ac]", clips.len()));
    let work = app.paths.cache().join("export").join(job);
    std::fs::create_dir_all(&work)?;
    let script = work.join("filter.txt");
    std::fs::write(&script, f.join(";\n"))?;
    let out_dir = app.settings.read().clips_dir.join("Exports");
    std::fs::create_dir_all(&out_dir)?;
    let out_path = util::unique_path(&out_dir.join(format!("{} {}.mp4", util::sanitize_filename(title), util::file_timestamp())));
    args.extend(["-/filter_complex".into(), script.to_string_lossy().into_owned(), "-map".into(), "[vout]".into(), "-map".into(), "[ac]".into()]);
    args.extend(encode_args(output, w, h, fps, true, title));
    args.push(out_path.to_string_lossy().into_owned());
    let mut child = util::hidden_command(&app.paths.tool("ffmpeg.exe")).args(&args).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn()?;
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                break;
            }
            if let Some(v) = line.strip_prefix("out_time_us=") {
                if let Ok(us) = v.trim().parse::<f64>() {
                    app.jobs.update(job, "running", (us / 1e6 / total.max(0.01)).clamp(0.0, 0.99), "Combining");
                }
            }
        }
    }
    let ok = child.wait()?.success();
    let _ = std::fs::remove_dir_all(&work);
    if cancel.load(Ordering::Relaxed) || !ok || !out_path.exists() {
        let _ = std::fs::remove_file(&out_path);
        return Err(anyhow!(if cancel.load(Ordering::Relaxed) { "cancelled" } else { "ffmpeg failed to combine the clips" }));
    }
    let info = crate::tools::probe(&app.paths, &out_path).unwrap_or_default();
    let new = Clip {
        id: util::random_id(12),
        path: out_path.to_string_lossy().into_owned(),
        kind: "export".into(),
        title: out_path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
        game: clips[0].game.clone(),
        created_at: util::now_ms(),
        duration_ms: info.duration_ms,
        size: info.size,
        width: info.width,
        height: info.height,
        fps: info.fps,
        codec: info.codec,
        tracks: info.audio_tracks,
        parent_id: Some(clips[0].id.clone()),
        exists: true,
        ..Default::default()
    };
    let id = new.id.clone();
    app.db.lock().insert(&new)?;
    let _ = crate::tools::ensure_thumbnail(app, &id);
    Ok(id)
}

static NVENC_OK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// Returns (encoder name, is_nvenc). NVENC availability is detected once.
pub fn video_encoder(codec: &str) -> (&'static str, bool) {
    let nv = *NVENC_OK.get().unwrap_or(&false);
    match (codec, nv) {
        ("hevc", true) => ("hevc_nvenc", true),
        ("hevc", false) => ("libx265", false),
        ("av1", true) => ("av1_nvenc", true),
        ("av1", false) => ("libsvtav1", false),
        (_, true) => ("h264_nvenc", true),
        _ => ("libx264", false),
    }
}

pub fn detect_nvenc(app: &App) {
    if NVENC_OK.get().is_some() {
        return;
    }
    let ok = util::hidden_command(&app.paths.tool("ffmpeg.exe"))
        .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "color=c=black:s=256x256:d=0.1", "-c:v", "h264_nvenc", "-f", "null", "-"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    let _ = NVENC_OK.set(ok);
}

/// Caption fonts. Text containing emoji uses Segoe UI Emoji (which also covers Latin text),
/// because FFmpeg's drawtext has no per-glyph font fallback.
pub struct Fonts {
    pub bold: PathBuf,
    pub regular: PathBuf,
    pub emoji: PathBuf,
}

impl Fonts {
    pub fn system() -> Self {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        let dir = Path::new(&windir).join("Fonts");
        let first = |names: &[&str]| names.iter().map(|n| dir.join(n)).find(|p| p.exists()).unwrap_or_else(|| dir.join(names[names.len() - 1]));
        Fonts { bold: first(&["segoeuib.ttf", "arialbd.ttf"]), regular: first(&["segoeui.ttf", "arial.ttf"]), emoji: first(&["seguiemj.ttf", "segoeui.ttf"]) }
    }

    pub fn pick(&self, text: &str, bold: bool) -> &Path {
        let has_emoji = text.chars().any(|c| {
            let u = c as u32;
            u >= 0x1F000 || (0x2600..=0x27BF).contains(&u) || (0x2B00..=0x2BFF).contains(&u) || u == 0xFE0F
        });
        if has_emoji {
            &self.emoji
        } else if bold {
            &self.bold
        } else {
            &self.regular
        }
    }
}

/// Starts an export job in the background; returns the job id.
pub fn start_export(app: &Arc<App>, spec: ExportSpec) -> Result<String> {
    let clip = app.db.lock().get(&spec.clip_id)?.ok_or_else(|| anyhow!("unknown clip"))?;
    if !Path::new(&clip.path).exists() {
        return Err(anyhow!("the clip file is missing"));
    }
    let (job, cancel) = app.jobs.create("export", &clip.id, if spec.title.is_empty() { &clip.title } else { &spec.title });
    let app = app.clone();
    let job2 = job.clone();
    std::thread::spawn(move || {
        let r = run_export(&app, &job2, &spec, &clip, &cancel);
        match r {
            Ok(new_id) => {
                app.jobs.finish(&job2, Ok(json!({ "clip_id": new_id })));
                app.events.emit("clip_saved", json!({ "id": new_id }));
            }
            Err(e) => {
                log::warn!("export failed: {e:#}");
                app.jobs.finish(&job2, Err(format!("{e:#}")));
            }
        }
        app.events.emit("jobs", json!({}));
    });
    Ok(job)
}

fn run_export(app: &Arc<App>, job: &str, spec: &ExportSpec, clip: &Clip, cancel: &Arc<AtomicBool>) -> Result<String> {
    app.jobs.update(job, "running", 0.0, "Preparing");
    detect_nvenc(app);
    let probe = crate::tools::probe(&app.paths, Path::new(&clip.path))?;
    let mut clip = clip.clone();
    if clip.duration_ms == 0 {
        clip.duration_ms = probe.duration_ms;
    }
    let work = app.paths.cache().join("export").join(job);
    std::fs::create_dir_all(&work)?;
    let out_dir = app.settings.read().clips_dir.join("Exports");
    std::fs::create_dir_all(&out_dir)?;
    let (dw, dh) = probe.display_size();
    let stretched = (dw, dh) != (probe.width, probe.height);
    let p = plan(spec, &clip, (dw as f64, dh as f64, probe.fps), stretched, probe.audio_tracks.len(), &Fonts::system(), &work, &out_dir)?;
    log::info!("export {job}: {} -> {}", clip.path, p.out_path.display());
    let mut child = util::hidden_command(&app.paths.tool("ffmpeg.exe"))
        .args(&p.args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;
    let stderr = child.stderr.take();
    let err_thread = std::thread::spawn(move || {
        let mut tail = std::collections::VecDeque::new();
        if let Some(e) = stderr {
            for line in BufReader::new(e).lines().map_while(Result::ok) {
                tail.push_back(line);
                if tail.len() > 12 {
                    tail.pop_front();
                }
            }
        }
        tail.into_iter().collect::<Vec<_>>().join("\n")
    });
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                break;
            }
            if let Some(v) = line.strip_prefix("out_time_us=").or_else(|| line.strip_prefix("out_time_ms=")) {
                if let Ok(us) = v.trim().parse::<f64>() {
                    let prog = (us / 1e6 / p.duration.max(0.01)).clamp(0.0, 0.99);
                    app.jobs.update(job, "running", prog, "Encoding");
                }
            }
        }
    }
    let status = child.wait()?;
    let err_text = err_thread.join().unwrap_or_default();
    let _ = std::fs::remove_dir_all(&work);
    if cancel.load(Ordering::Relaxed) {
        let _ = std::fs::remove_file(&p.out_path);
        return Err(anyhow!("cancelled"));
    }
    if !status.success() || !p.out_path.exists() {
        let _ = std::fs::remove_file(&p.out_path);
        return Err(anyhow!("ffmpeg failed: {}", err_text.lines().last().unwrap_or("unknown error")));
    }
    let info = crate::tools::probe(&app.paths, &p.out_path).unwrap_or_default();
    let new = Clip {
        id: util::random_id(12),
        path: p.out_path.to_string_lossy().into_owned(),
        kind: "export".into(),
        title: p.out_path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
        game: clip.game.clone(),
        created_at: util::now_ms(),
        duration_ms: info.duration_ms,
        size: info.size,
        width: info.width,
        height: info.height,
        fps: info.fps,
        codec: info.codec,
        tracks: info.audio_tracks,
        parent_id: Some(clip.id.clone()),
        exists: true,
        ..Default::default()
    };
    let id = new.id.clone();
    app.db.lock().insert(&new)?;
    let _ = crate::tools::ensure_thumbnail(app, &id);
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip() -> Clip {
        Clip { id: "x".into(), path: "C:/clips/a.mp4".into(), title: "Ace".into(), duration_ms: 30_000, ..Default::default() }
    }

    #[test]
    fn tiktok_plan_has_blur_canvas_and_mix() {
        let spec = ExportSpec {
            clip_id: "x".into(),
            segments: vec![Segment { start: 2.0, end: 10.0, speed: 1.0 }, Segment { start: 20.0, end: 24.0, speed: 0.5 }],
            canvas: "9:16".into(),
            fit: "blur".into(),
            texts: vec![TextOverlay { text: "ACE: 1v5".into(), ..Default::default() }],
            tracks: vec![TrackMix { index: 1, volume: 1.0, muted: false }, TrackMix { index: 2, volume: 0.0, muted: false }, TrackMix { index: 3, volume: 0.6, muted: false }],
            ..Default::default()
        };
        let dir = std::env::temp_dir().join("clutch-plan-test");
        std::fs::create_dir_all(&dir).unwrap();
        let p = plan(&spec, &clip(), (1920.0, 1080.0, 60.0), false, 5, &Fonts::system(), &dir, &dir).unwrap();
        assert!((p.duration - 16.0).abs() < 1e-6, "8s + 4s at half speed = 16s, got {}", p.duration);
        assert!(p.filter.contains("crop=1080:1920"), "{}", p.filter);
        assert!(p.filter.contains("boxblur"));
        assert!(p.filter.contains("[0:a:1]volume=1.000"));
        assert!(!p.filter.contains("[0:a:2]"), "zero-volume track must be dropped");
        assert!(p.filter.contains("amix=inputs=2"));
        assert!(p.filter.contains("atempo=0.5"));
        assert!(p.filter.contains("drawtext"));
        assert!(p.args.iter().any(|a| a == "+faststart"));
        assert!(p.args.windows(2).any(|w| w[0] == "-ss" && w[1] == "2.0000"));
        assert!(!p.filter.to_lowercase().contains("watermark"));
    }

    #[test]
    fn atempo_handles_extremes() {
        assert_eq!(atempo_chain(1.0), "anull");
        for speed in [0.1, 0.25, 0.5, 0.75, 1.5, 2.0, 4.0, 10.0] {
            let chain = atempo_chain(speed);
            let factors: Vec<f64> = chain.split(',').map(|p| p.trim_start_matches("atempo=").parse().unwrap()).collect();
            // Each atempo instance must stay within FFmpeg's supported 0.5..2.0 range.
            assert!(factors.iter().all(|f| (0.5..=2.0).contains(f)), "{speed}: {chain}");
            let product: f64 = factors.iter().product();
            assert!((product - speed).abs() < 1e-4, "{speed}: {chain}");
        }
    }

    #[test]
    fn crop_and_rotate_geometry() {
        let spec = ExportSpec { crop: Some(Rect { x: 0.25, y: 0.0, w: 0.5, h: 1.0 }), rotate: 90, ..Default::default() };
        let dir = std::env::temp_dir();
        let p = plan(&spec, &clip(), (1920.0, 1080.0, 60.0), false, 1, &Fonts::system(), &dir, &dir).unwrap();
        assert!(p.filter.contains("crop=960:1080:480:0"), "{}", p.filter);
        assert!(p.filter.contains("transpose=1"));
        assert!(p.filter.contains("scale=1080:960"), "rotated canvas: {}", p.filter);
    }

    #[test]
    fn stretched_clips_become_square_pixels_before_editing() {
        let spec = ExportSpec { crop: Some(Rect { x: 0.25, y: 0.0, w: 0.5, h: 1.0 }), ..Default::default() };
        let dir = std::env::temp_dir().join("clutch-plan-stretch");
        std::fs::create_dir_all(&dir).unwrap();
        let p = plan(&spec, &clip(), (1920.0, 1080.0, 60.0), true, 1, &Fonts::system(), &dir, &dir).unwrap();
        assert!(p.filter.starts_with("[0:v]scale=1920:1080:flags=lanczos,setsar=1,crop=960:1080:480:0"), "{}", p.filter);
    }
}

#[cfg(test)]
mod font_tests {
    use super::Fonts;
    #[test]
    fn emoji_text_uses_emoji_font() {
        let f = Fonts::system();
        let fire = format!("ACE {}", char::from_u32(0x1F525).unwrap());
        assert!(f.pick(&fire, true).to_string_lossy().to_lowercase().contains("seguiemj"));
        assert!(!f.pick("ACE", true).to_string_lossy().to_lowercase().contains("seguiemj"));
    }
}
