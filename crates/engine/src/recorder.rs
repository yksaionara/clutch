//! Recording pipeline.
//!
//! ```text
//!  WGC frame ──copy──▶ latest BGRA texture ──VideoProcessor (NV12, scale)──▶ encoder surface
//!                                   ▲ sampled at N fps by the video thread        │ NVENC
//!  WASAPI sources ─▶ timeline rings ─▶ mixer (mix + stems) ─▶ AAC ──┐            ▼
//!                                                                   └──▶ packet channel ──▶ writer thread
//!                                                                                         ├─ replay ring (disk segments)
//!                                                                                         └─ session MP4 (fragmented)
//! ```
//!
//! The video thread only waits on a high-resolution timer; it never polls. Disk I/O happens
//! on the writer thread so a slow disk can't stall encoding, and clip saving runs on a
//! background-priority thread so it can't cause frame-time spikes in the game.

use crate::audio::mixer::{AudioEngine, SourceStatus};
use crate::buffer::{ReplayBuffer, Snapshot};
use crate::capture::{CaptureOptions, CaptureSession, CaptureSource, CaptureShared};
use crate::clock;
use crate::config::*;
use crate::convert::Converter;
use crate::d3d::{create_gpu, Gpu};
use crate::encoder::VideoEncoder;
use crate::health::{Action, EncoderHealth};
use crate::mux::{Mp4Mode, Mp4Writer, Rebaser};
use crate::packet::{Packet, StreamDesc};
use anyhow::{anyhow, Context, Result};
use crossbeam_channel::{bounded, Receiver, Sender, TryRecvError};
use parking_lot::Mutex;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub enum Target {
    Monitor { handle: isize, name: String },
    Window { hwnd: isize, name: String },
}

impl Target {
    pub fn name(&self) -> &str {
        match self {
            Target::Monitor { name, .. } | Target::Window { name, .. } => name,
        }
    }
}

#[derive(Clone, Debug)]
pub struct RecorderSettings {
    pub target: Target,
    pub video: VideoConfig,
    pub audio: AudioConfig,
    pub replay_enabled: bool,
    pub replay_seconds: u32,
    /// None = keep the replay buffer in RAM.
    pub buffer_dir: Option<PathBuf>,
    pub game_exe: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RecorderInfo {
    pub encoder: String,
    pub hardware: bool,
    pub codec: VideoCodec,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub target: String,
    pub gpu: String,
    pub audio_tracks: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct RecorderStats {
    pub frames_encoded: u64,
    pub frames_dropped: u64,
    pub frames_repeated: u64,
    pub frames_captured: u64,
    pub buffer_bytes: u64,
    pub buffer_secs: f64,
    pub recording_path: Option<String>,
    pub recording_secs: f64,
    pub recording_bytes: u64,
    pub target_lost: bool,
    /// The graphics encoder failed and the CPU took over.
    pub cpu_fallback: bool,
    pub last_error: Option<String>,
    pub audio: Vec<SourceStatus>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SavedFile {
    pub path: PathBuf,
    pub duration_ms: u64,
    pub size: u64,
    /// Offset of the file start on the recorder clock (microseconds), for bookmarks.
    pub start_us: i64,
}

enum Msg {
    Packet(Packet),
    Snapshot(Sender<Result<Snapshot>>),
    StartFile(PathBuf, Sender<Result<()>>),
    StopFile(Sender<Result<SavedFile>>),
    SetWindow(u32),
    Stop,
}

/// One video encoder of a recording. There is more than one only if the encoder had to be
/// replaced along the way; the replay buffer then holds packets from each.
#[derive(Clone)]
pub struct EncoderPart {
    pub stream: StreamDesc,
    pub start_us: i64,
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    force_key: AtomicBool,
    encoded: AtomicU64,
    dropped: AtomicU64,
    repeated: AtomicU64,
    buffer_bytes: AtomicU64,
    buffer_ms: AtomicU64,
    rec_bytes: AtomicU64,
    rec_start_us: AtomicI64,
    last_video_us: AtomicI64,
    recording: Mutex<Option<PathBuf>>,
    last_error: Mutex<Option<String>>,
    device_lost: AtomicBool,
    cpu_fallback: AtomicBool,
    encoder: Mutex<(String, bool)>,
    parts: Mutex<Vec<EncoderPart>>,
    /// Tests only: 1 = the graphics encoder fails, 2 = every preset but the lightest is too slow,
    /// 3 = swap encoders four times a second.
    #[cfg(test)]
    fault: std::sync::atomic::AtomicU8,
}

pub struct Recorder {
    gpu: Arc<Gpu>,
    capture: Mutex<Option<CaptureSession>>,
    source: CaptureSource,
    capture_opts: CaptureOptions,
    capture_shared: Arc<CaptureShared>,
    audio: Option<AudioEngine>,
    video_thread: Option<JoinHandle<()>>,
    writer_thread: Option<JoinHandle<()>>,
    tx: Sender<Msg>,
    shared: Arc<Shared>,
    streams: Arc<Vec<StreamDesc>>,
    info: RecorderInfo,
    source_size: (u32, u32),
    origin: i64,
    save_lock: Mutex<()>,
}

struct SendPtr<T>(T);
unsafe impl<T> Send for SendPtr<T> {}

fn set_thread_priority(p: windows::Win32::System::Threading::THREAD_PRIORITY) {
    unsafe {
        let _ = windows::Win32::System::Threading::SetThreadPriority(windows::Win32::System::Threading::GetCurrentThread(), p);
    }
}

impl Recorder {
    pub fn start(s: RecorderSettings) -> Result<Self> {
        crate::av::init();
        crate::audio::wasapi::com_init();
        let (source, monitor) = match &s.target {
            Target::Monitor { handle, .. } => (CaptureSource::Monitor(*handle), *handle),
            Target::Window { hwnd, .. } => (CaptureSource::Window(*hwnd), crate::targets::monitor_for_window(*hwnd)),
        };
        let gpu = Arc::new(create_gpu(Some(windows::Win32::Graphics::Gdi::HMONITOR(monitor as _)))?);
        let fps = s.video.fps.clamp(10, 240);
        let capture_opts = CaptureOptions { cursor: s.video.cursor, fps };
        let capture_shared = Arc::new(CaptureShared::default());
        let capture = CaptureSession::start(&gpu, &source, &capture_opts, capture_shared.clone()).context("start capture")?;
        let (sw, sh) = capture.initial_size;
        let (ow, oh) = output_size(sw, sh, &s.video.resolution);
        let mut vcfg = s.video.clone();
        vcfg.fps = fps;
        let par = crate::targets::monitor_pixel_aspect(monitor);
        let sar = output_aspect((sw, sh), (ow, oh), par, &s.video.resolution);
        if sar != (1, 1) {
            log::info!("stretched resolution {sw}x{sh}: pixel shape {}:{}", sar.0, sar.1);
        }
        let encoder = VideoEncoder::open(&gpu, &vcfg, ow, oh, sar)?;
        let out_aspect = ow as f64 * sar.0 as f64 / (oh as f64 * sar.1 as f64);
        let origin = clock::now();

        let (tx, rx) = bounded::<Msg>(4096);
        let shared = Arc::new(Shared::default());
        *shared.encoder.lock() = (encoder.name.clone(), encoder.hardware);
        shared.parts.lock().push(EncoderPart { stream: encoder.stream_desc()?, start_us: 0 });
        let tx_audio = tx.clone();
        let sink: Arc<dyn Fn(Packet) + Send + Sync> = Arc::new(move |p| {
            let _ = tx_audio.send(Msg::Packet(p));
        });
        let has_audio = s.audio.sources.iter().any(|x| x.enabled);
        let audio = if has_audio { Some(AudioEngine::start(&s.audio, origin, 1, s.game_exe.clone(), sink)?) } else { None };

        let mut streams = vec![encoder.stream_desc()?];
        if let Some(a) = &audio {
            streams.extend(a.streams.iter().cloned());
        }
        let streams = Arc::new(streams);
        let info = RecorderInfo {
            encoder: encoder.name.clone(),
            hardware: encoder.hardware,
            codec: vcfg.codec,
            width: ow,
            height: oh,
            fps,
            target: s.target.name().to_string(),
            gpu: gpu.adapter.name.clone(),
            audio_tracks: streams.iter().skip(1).map(|s| s.title.clone()).collect(),
        };

        let buffer = if s.replay_enabled {
            if let Some(d) = &s.buffer_dir {
                std::fs::create_dir_all(d)?;
                ReplayBuffer::clean_dir(d);
            }
            Some(ReplayBuffer::new(s.buffer_dir.as_deref(), s.replay_seconds)?)
        } else {
            None
        };
        let writer_thread = {
            let shared = shared.clone();
            let streams = streams.clone();
            std::thread::Builder::new().name("clutch-writer".into()).spawn(move || writer_thread(rx, buffer, streams, shared))?
        };

        let video_thread = {
            let shared = shared.clone();
            let tx = tx.clone();
            let cs = capture_shared.clone();
            let g = gpu.clone();
            let enc = SendPtr(encoder);
            let setup = EncoderSetup { cfg: vcfg, sar };
            std::thread::Builder::new()
                .name("clutch-video".into())
                .spawn(move || {
                    let enc = enc;
                    video_thread(g, cs, enc.0, setup, shared, tx, origin, fps, monitor, out_aspect)
                })?
        };

        Ok(Self {
            gpu,
            capture: Mutex::new(Some(capture)),
            source,
            capture_opts,
            capture_shared,
            audio,
            video_thread: Some(video_thread),
            writer_thread: Some(writer_thread),
            tx,
            shared,
            streams,
            info,
            source_size: (sw, sh),
            origin,
            save_lock: Mutex::new(()),
        })
    }

    pub fn info(&self) -> RecorderInfo {
        let (encoder, hardware) = self.shared.encoder.lock().clone();
        RecorderInfo { encoder, hardware, ..self.info.clone() }
    }

    pub fn stats(&self) -> RecorderStats {
        let sh = &self.shared;
        let rec = sh.recording.lock().clone();
        let rec_secs = if rec.is_some() {
            let st = sh.rec_start_us.load(Ordering::Relaxed);
            if st > 0 {
                ((sh.last_video_us.load(Ordering::Relaxed) - st) as f64 / 1e6).max(0.0)
            } else {
                0.0
            }
        } else {
            0.0
        };
        RecorderStats {
            frames_encoded: sh.encoded.load(Ordering::Relaxed),
            frames_dropped: sh.dropped.load(Ordering::Relaxed),
            frames_repeated: sh.repeated.load(Ordering::Relaxed),
            frames_captured: self.capture_shared.frames_arrived.load(Ordering::Relaxed),
            buffer_bytes: sh.buffer_bytes.load(Ordering::Relaxed),
            buffer_secs: sh.buffer_ms.load(Ordering::Relaxed) as f64 / 1000.0,
            recording_path: rec.map(|p| p.to_string_lossy().into_owned()),
            recording_secs: rec_secs,
            recording_bytes: sh.rec_bytes.load(Ordering::Relaxed),
            target_lost: self.is_target_lost(),
            cpu_fallback: sh.cpu_fallback.load(Ordering::Relaxed),
            last_error: sh.last_error.lock().clone(),
            audio: self.audio.as_ref().map(|a| a.status()).unwrap_or_default(),
        }
    }

    /// The captured screen or window is gone, or the graphics driver was reset. Either way
    /// this recorder can't continue and a new one is needed.
    pub fn is_target_lost(&self) -> bool {
        self.capture_shared.closed.load(Ordering::Relaxed) || self.shared.device_lost.load(Ordering::Relaxed)
    }

    /// A number that changes when the captured picture does. Reads a few lines of pixels, so
    /// it's cheap enough for every couple of seconds but not for every frame.
    pub fn picture_fingerprint(&self) -> Option<u64> {
        let l = self.capture_shared.latest.lock().clone()?;
        crate::screenshot::fingerprint(&self.gpu, &l.texture, l.width, l.height).ok()
    }

    /// Starts the screen capture over without touching the encoder or the replay buffer.
    pub fn restart_capture(&self) -> Result<()> {
        // The new session starts before the old one goes away, so there is no gap.
        let new = CaptureSession::start(&self.gpu, &self.source, &self.capture_opts, self.capture_shared.clone())?;
        let old = self.capture.lock().replace(new);
        drop(old);
        Ok(())
    }

    /// True if the captured screen or window now has a different size than when the recorder
    /// started, so the video is being scaled to a size that no longer matches the game.
    pub fn source_resized(&self) -> bool {
        self.capture_shared.latest.lock().as_ref().is_some_and(|l| (l.width, l.height) != self.source_size)
    }

    /// Microseconds since the recorder started (same clock as packet timestamps).
    pub fn now_us(&self) -> i64 {
        clock::ticks_to_us(clock::now() - self.origin)
    }

    pub fn is_recording_file(&self) -> bool {
        self.shared.recording.lock().is_some()
    }

    pub fn recording_start_us(&self) -> Option<i64> {
        let v = self.shared.rec_start_us.load(Ordering::Relaxed);
        if self.is_recording_file() && v > 0 {
            Some(v)
        } else {
            None
        }
    }

    pub fn set_replay_window(&self, secs: u32) {
        let _ = self.tx.send(Msg::SetWindow(secs));
    }

    pub fn set_audio_sources(&self, specs: &[AudioSourceSpec]) {
        if let Some(a) = self.audio.as_ref() {
            a.set_sources(specs);
        }
    }

    pub fn set_game(&self, exe: Option<String>) {
        if let Some(a) = &self.audio {
            a.set_game(exe);
        }
    }

    pub fn set_ptt(&self, enabled: bool) {
        if let Some(a) = &self.audio {
            a.set_push_to_talk(enabled);
        }
    }

    pub fn set_ptt_down(&self, down: bool) {
        if let Some(a) = &self.audio {
            a.set_ptt_down(down);
        }
    }

    pub fn streams(&self) -> Arc<Vec<StreamDesc>> {
        self.streams.clone()
    }

    /// Saves the last `seconds` of the replay buffer to `out` (MP4). Blocking; call it from
    /// a worker thread. Recording continues uninterrupted.
    pub fn save_replay(&self, seconds: u32, out: &Path) -> Result<SavedFile> {
        let _g = self.save_lock.lock();
        // Let audio for "now" (mixed 150 ms behind real time) reach the buffer.
        std::thread::sleep(Duration::from_millis(220));
        let (rtx, rrx) = bounded(1);
        self.tx.send(Msg::Snapshot(rtx)).map_err(|_| anyhow!("recorder stopped"))?;
        let snap = rrx.recv_timeout(Duration::from_secs(5)).map_err(|_| anyhow!("replay buffer not responding"))??;
        if snap.is_empty() {
            return Err(anyhow!("the replay buffer is empty (recording just started?)"));
        }
        set_thread_priority(windows::Win32::System::Threading::THREAD_MODE_BACKGROUND_BEGIN);
        let r = write_snapshot(&snap, &self.streams, &self.shared.parts.lock().clone(), seconds, out);
        set_thread_priority(windows::Win32::System::Threading::THREAD_MODE_BACKGROUND_END);
        r
    }

    /// Starts writing everything to a crash-safe (fragmented) MP4 until `stop_file`.
    pub fn start_file(&self, path: &Path) -> Result<()> {
        if self.is_recording_file() {
            return Err(anyhow!("already recording"));
        }
        let (rtx, rrx) = bounded(1);
        self.tx.send(Msg::StartFile(path.to_path_buf(), rtx)).map_err(|_| anyhow!("recorder stopped"))?;
        self.shared.force_key.store(true, Ordering::SeqCst);
        rrx.recv_timeout(Duration::from_secs(5)).map_err(|_| anyhow!("writer not responding"))?
    }

    pub fn stop_file(&self) -> Result<SavedFile> {
        std::thread::sleep(Duration::from_millis(200));
        let (rtx, rrx) = bounded(1);
        self.tx.send(Msg::StopFile(rtx)).map_err(|_| anyhow!("recorder stopped"))?;
        rrx.recv_timeout(Duration::from_secs(30)).map_err(|_| anyhow!("writer not responding"))?
    }

    /// Saves the most recent captured frame as a PNG (full source resolution).
    pub fn screenshot(&self, path: &Path) -> Result<(u32, u32)> {
        let latest = self.capture_shared.latest.lock().clone().ok_or_else(|| anyhow!("no frame captured yet"))?;
        crate::screenshot::save_texture_png(&self.gpu, &latest.texture, latest.width, latest.height, path)
    }

    pub fn stop(mut self) -> Option<SavedFile> {
        self.shutdown()
    }

    fn shutdown(&mut self) -> Option<SavedFile> {
        let mut saved = None;
        if self.is_recording_file() {
            saved = self.stop_file().ok();
        }
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.video_thread.take() {
            let _ = h.join();
        }
        if let Some(mut a) = self.audio.take() {
            a.stop();
        }
        let _ = self.tx.send(Msg::Stop);
        if let Some(h) = self.writer_thread.take() {
            let _ = h.join();
        }
        self.capture.lock().take();
        saved
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct EncoderSetup {
    cfg: VideoConfig,
    sar: (u32, u32),
}

/// The most frames per second worth asking of the CPU while a game runs.
const CPU_FPS: u32 = 60;

/// Opens an encoder on its own thread so the recording continues meanwhile.
fn open_encoder(gpu: &Arc<Gpu>, cfg: VideoConfig, size: (u32, u32), sar: (u32, u32)) -> Receiver<Result<(SendPtr<VideoEncoder>, VideoConfig)>> {
    let (tx, rx) = bounded(1);
    let gpu = gpu.clone();
    std::thread::spawn(move || {
        let r = VideoEncoder::open(&gpu, &cfg, size.0, size.1, sar);
        let _ = tx.send(r.map(|e| (SendPtr(e), cfg)));
    });
    rx
}

#[allow(clippy::too_many_arguments)]
fn video_thread(
    gpu: Arc<Gpu>,
    cs: Arc<CaptureShared>,
    mut enc: VideoEncoder,
    mut setup: EncoderSetup,
    shared: Arc<Shared>,
    tx: Sender<Msg>,
    origin: i64,
    fps: u32,
    monitor: isize,
    out_aspect: f64,
) {
    set_thread_priority(windows::Win32::System::Threading::THREAD_PRIORITY_ABOVE_NORMAL);
    let timer = match clock::PaceTimer::new() {
        Ok(t) => t,
        Err(e) => {
            *shared.last_error.lock() = Some(format!("timer: {e}"));
            return;
        }
    };
    let period = clock::TICKS_PER_SEC as f64 / fps as f64;
    let mut idx: i64 = (((clock::now() - origin) as f64) / period).ceil() as i64;
    let mut last_seq = u64::MAX;
    let mut conv: Option<Converter> = None;
    let part = std::cell::Cell::new(0u8);
    let mut sink = |mut p: Packet| {
        p.part = part.get();
        shared.last_video_us.store(p.time_us, Ordering::Relaxed);
        let _ = tx.send(Msg::Packet(p));
    };
    let mut errors = 0u32;
    let now_us = || clock::ticks_to_us(clock::now() - origin);
    let mut health = EncoderHealth::new(now_us());
    let mut opening: Option<Receiver<Result<(SendPtr<VideoEncoder>, VideoConfig)>>> = None;
    // Only every n-th frame is encoded once the CPU has taken over.
    let mut stride = 1i64;
    while !shared.stop.load(Ordering::Relaxed) {
        let due = origin + (idx as f64 * period) as i64;
        timer.wait_until(due);
        let now_idx = (((clock::now() - origin) as f64) / period) as i64;
        if now_idx > idx + 2 {
            // We were starved (e.g. system hitch): skip ahead instead of bursting frames.
            shared.dropped.fetch_add((now_idx - idx) as u64, Ordering::Relaxed);
            idx = now_idx;
        }
        if idx % stride != 0 {
            idx += 1;
            continue;
        }
        let latest = cs.latest.lock().clone();
        let Some(l) = latest else {
            idx += 1;
            continue;
        };

        match opening.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(Ok((new, cfg)))) => {
                opening = None;
                match new.0.stream_desc() {
                    Ok(stream) => {
                        enc.flush(&mut sink);
                        enc = new.0;
                        last_seq = u64::MAX; // the new encoder has no previous frame to repeat
                        conv = None;
                        let mut parts = shared.parts.lock();
                        let same = parts.last().is_some_and(|p| p.stream.par.headers() == stream.par.headers());
                        if !same && parts.len() < 255 {
                            parts.push(EncoderPart { stream, start_us: idx * 1_000_000 / fps as i64 });
                        }
                        part.set((parts.len() - 1) as u8);
                        drop(parts);
                        if cfg.backend == EncoderBackend::Software && setup.cfg.backend != EncoderBackend::Software {
                            stride = fps.div_ceil(CPU_FPS) as i64;
                            shared.cpu_fallback.store(true, Ordering::Relaxed);
                        }
                        setup.cfg = cfg;
                        *shared.encoder.lock() = (enc.name.clone(), enc.hardware);
                        log::info!("now encoding with {} ({:?})", enc.name, setup.cfg.speed);
                    }
                    Err(e) => log::error!("new encoder unusable: {e:#}"),
                }
                health.swapped(now_us());
            }
            Some(Ok(Err(e))) => {
                log::error!("could not open a new encoder: {e:#}");
                opening = None;
            }
            Some(Err(TryRecvError::Disconnected)) => opening = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }

        let force = shared.force_key.swap(false, Ordering::SeqCst);
        let began = clock::now();
        let res: Result<()> = (|| {
            #[cfg(test)]
            match shared.fault.load(Ordering::Relaxed) {
                1 if enc.hardware => return Err(anyhow!("simulated encoder failure")),
                2 if setup.cfg.speed != EncoderSpeed::Fastest => std::thread::sleep(Duration::from_secs_f64(1.5 / fps as f64)),
                _ => {}
            }
            if l.seq != last_seq {
                let need = match &conv {
                    Some(c) => c.in_w != l.width || c.in_h != l.height,
                    None => true,
                };
                if need {
                    // The screen's mode may have changed, and with it the shape of its pixels.
                    let par = crate::targets::monitor_pixel_aspect(monitor);
                    let src_aspect = l.width as f64 * par.0 as f64 / (l.height as f64 * par.1 as f64);
                    conv = Some(Converter::new(&gpu.device, &gpu.context, l.width, l.height, src_aspect, enc.width, enc.height, out_aspect, fps)?);
                }
                let surf = enc.acquire()?;
                conv.as_mut().unwrap().convert(&l.texture, l.width, l.height, &surf.texture, surf.index)?;
                enc.submit(idx, force, &mut sink)?;
                last_seq = l.seq;
            } else {
                enc.repeat(idx, force, &mut sink)?;
                shared.repeated.fetch_add(1, Ordering::Relaxed);
            }
            Ok(())
        })();
        let slow = (clock::now() - began) as f64 > period * stride as f64;
        #[allow(unused_mut)]
        let mut action = health.frame(now_us(), res.is_ok(), slow);
        #[cfg(test)]
        if shared.fault.load(Ordering::Relaxed) == 3 && idx % (fps as i64 / 4) == 0 {
            action = Action::Reopen;
        }
        match res {
            Ok(()) => {
                errors = 0;
                shared.encoded.fetch_add(1, Ordering::Relaxed);
            }
            Err(e) => {
                errors += 1;
                shared.dropped.fetch_add(1, Ordering::Relaxed);
                if force {
                    shared.force_key.store(true, Ordering::SeqCst);
                }
                if errors == 1 || errors % 300 == 0 {
                    log::error!("video frame failed: {e:#}");
                    *shared.last_error.lock() = Some(format!("{e:#}"));
                }
                if let Some(c) = conv.as_mut() {
                    c.reset_views();
                }
            }
        }
        if action != Action::None && opening.is_none() {
            let cfg = &setup.cfg;
            let next = match action {
                // After a driver reset nothing works on this device; the service starts over.
                Action::Reopen | Action::Cpu if unsafe { gpu.device.GetDeviceRemovedReason() }.is_err() => {
                    if !shared.device_lost.swap(true, Ordering::Relaxed) {
                        log::error!("the graphics driver was reset");
                    }
                    None
                }
                Action::Cpu if cfg.backend != EncoderBackend::Software => {
                    log::warn!("the graphics encoder keeps failing; moving to the CPU");
                    Some(VideoConfig {
                        backend: EncoderBackend::Software,
                        speed: EncoderSpeed::Fastest,
                        // Counted in encoded frames, and there are fewer of those now.
                        keyint_sec: cfg.keyint_sec / fps.div_ceil(CPU_FPS) as f32,
                        ..cfg.clone()
                    })
                }
                Action::Reopen | Action::Cpu => {
                    log::warn!("the encoder is failing; opening it again");
                    Some(cfg.clone())
                }
                Action::Lighter => cfg.speed.lighter().map(|speed| {
                    log::warn!("the encoder can't keep up; switching from {:?} to {speed:?}", cfg.speed);
                    VideoConfig { speed, ..cfg.clone() }
                }),
                Action::None => None,
            };
            opening = next.map(|cfg| open_encoder(&gpu, cfg, (enc.width, enc.height), setup.sar));
        }
        idx += 1;
    }
    enc.flush(&mut sink);
}

/// Puts the codec headers in front of a keyframe, so a file can hold video from encoders with
/// different settings.
fn add_headers(p: &mut Packet, parts: &[EncoderPart]) {
    let Some(h) = parts.get(p.part as usize).map(|x| x.stream.par.headers()) else { return };
    // Headers that start with 1 are in MP4's own layout, which can't go into the stream.
    if p.stream == 0 && p.key && h.first().is_some_and(|b| *b != 1) && !p.data.starts_with(h) {
        p.data.splice(0..0, h.iter().copied());
    }
}

/// The stream list for a file whose video starts with encoder `part`.
fn streams_from(streams: &[StreamDesc], parts: &[EncoderPart], part: u8) -> Vec<StreamDesc> {
    let mut v = streams.to_vec();
    if let (Some(first), Some(p)) = (v.first_mut(), parts.get(part as usize)) {
        *first = p.stream.clone();
    }
    v
}

struct FileRec {
    part: u8,
    writer: Mp4Writer,
    rebaser: Option<Rebaser>,
    start_us: i64,
    path: PathBuf,
    last_us: i64,
}

fn writer_thread(rx: Receiver<Msg>, mut buffer: Option<ReplayBuffer>, streams: Arc<Vec<StreamDesc>>, shared: Arc<Shared>) {
    let mut file: Option<FileRec> = None;
    let mut last_stats = Instant::now();
    let finish_file = |f: FileRec, shared: &Shared| -> Result<SavedFile> {
        let path = f.path.clone();
        let start_us = f.start_us;
        let dur = (f.last_us - f.start_us).max(0) as u64 / 1000;
        f.writer.finish()?;
        *shared.recording.lock() = None;
        shared.rec_start_us.store(0, Ordering::Relaxed);
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Ok(SavedFile { path, duration_ms: dur, size, start_us })
    };
    while let Ok(msg) = rx.recv() {
        match msg {
            Msg::Packet(mut p) => {
                if let Some(b) = buffer.as_mut() {
                    if let Err(e) = b.push(&p) {
                        *shared.last_error.lock() = Some(format!("replay buffer: {e:#}"));
                    }
                }
                if let Some(f) = file.as_mut() {
                    if f.rebaser.is_none() && p.stream == 0 && p.key {
                        f.rebaser = Some(Rebaser::new(&streams, p.time_us));
                        f.start_us = p.time_us;
                        shared.rec_start_us.store(p.time_us.max(1), Ordering::Relaxed);
                    }
                    if p.stream == 0 && p.part != f.part {
                        add_headers(&mut p, &shared.parts.lock());
                    }
                    if let Some(rb) = f.rebaser.as_mut() {
                        if let Some((pts, dts)) = rb.rebase(&p) {
                            if let Err(e) = f.writer.write(&p, pts, dts) {
                                *shared.last_error.lock() = Some(format!("recording: {e:#}"));
                            }
                            if p.stream == 0 {
                                f.last_us = p.time_us;
                            }
                            shared.rec_bytes.store(f.writer.bytes_hint, Ordering::Relaxed);
                        }
                    }
                }
                if last_stats.elapsed() > Duration::from_millis(500) {
                    last_stats = Instant::now();
                    if let Some(b) = &buffer {
                        shared.buffer_bytes.store(b.bytes(), Ordering::Relaxed);
                        shared.buffer_ms.store((b.buffered_secs() * 1000.0) as u64, Ordering::Relaxed);
                    }
                }
            }
            Msg::Snapshot(reply) => {
                let r = match buffer.as_mut() {
                    Some(b) => b.snapshot(),
                    None => Err(anyhow!("instant replay is disabled")),
                };
                let _ = reply.send(r);
            }
            Msg::StartFile(path, reply) => {
                let parts = shared.parts.lock().clone();
                let part = (parts.len() - 1) as u8;
                let r = Mp4Writer::create(&path, &streams_from(&streams, &parts, part), Mp4Mode::Fragmented).map(|w| {
                    *shared.recording.lock() = Some(path.clone());
                    shared.rec_bytes.store(0, Ordering::Relaxed);
                    file = Some(FileRec { part, writer: w, rebaser: None, start_us: 0, path, last_us: 0 });
                });
                let _ = reply.send(r);
            }
            Msg::StopFile(reply) => {
                let r = match file.take() {
                    Some(f) => finish_file(f, &shared),
                    None => Err(anyhow!("not recording")),
                };
                let _ = reply.send(r);
            }
            Msg::SetWindow(secs) => {
                if let Some(b) = buffer.as_mut() {
                    b.set_window(secs);
                }
            }
            Msg::Stop => break,
        }
    }
    if let Some(f) = file.take() {
        let _ = finish_file(f, &shared);
    }
}

/// Muxes the last `seconds` of a snapshot into an MP4 (written to a temp name, then renamed,
/// so a crash never leaves a half-written clip under the final name).
pub fn write_snapshot(snap: &Snapshot, streams: &[StreamDesc], parts: &[EncoderPart], seconds: u32, out: &Path) -> Result<SavedFile> {
    let end_us = snap.end_us;
    let target = end_us - seconds as i64 * 1_000_000;
    let (part, off, start_us) = snap.find_start(target).ok_or_else(|| anyhow!("no keyframe in replay buffer"))?;
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = out.with_extension("mp4.part");
    let first_part = parts.iter().rposition(|p| p.start_us <= start_us).unwrap_or(0);
    let mixed = parts[first_part + 1..].iter().any(|p| p.start_us <= end_us);
    let mut writer = Mp4Writer::create(&tmp, &streams_from(streams, parts, first_part as u8), Mp4Mode::FastStart)?;
    let mut rb = Rebaser::new(streams, start_us);
    let mut last_video_us = start_us;
    snap.read_from(part, off, |mut p| {
        if p.time_us > end_us + 100_000 {
            return Ok(());
        }
        if let Some((pts, dts)) = rb.rebase(&p) {
            if mixed {
                add_headers(&mut p, parts);
            }
            writer.write(&p, pts, dts)?;
            if p.stream == 0 {
                last_video_us = p.time_us;
            }
        }
        Ok(())
    })?;
    writer.finish()?;
    std::fs::rename(&tmp, out).or_else(|_| {
        std::fs::copy(&tmp, out)?;
        std::fs::remove_file(&tmp)
    })?;
    let size = std::fs::metadata(out)?.len();
    Ok(SavedFile { path: out.to_path_buf(), duration_ms: ((last_video_us - start_us).max(0) / 1000) as u64, size, start_us })
}

#[cfg(test)]
mod tests {
    //! These record the real screen, so they need a desktop and a hardware encoder:
    //! `cargo test -p clutch-engine recorder -- --ignored --test-threads=1`
    use super::*;

    fn start(codec: VideoCodec, speed: EncoderSpeed, dir: &Path) -> Recorder {
        // Every test has its own thread. Without this, Windows unloads the capture library when
        // one ends, and the next test crashes. The app records from one permanent thread.
        let _ = unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() };
        let mon = crate::targets::resolve_monitor(None).expect("monitor");
        Recorder::start(RecorderSettings {
            target: Target::Monitor { handle: mon.handle, name: mon.name },
            video: VideoConfig { fps: 144, codec, speed, bitrate_kbps: 50_000, ..Default::default() },
            audio: AudioConfig { sources: vec![], ..Default::default() },
            replay_enabled: true,
            replay_seconds: 30,
            buffer_dir: Some(dir.join("buffer")),
            game_exe: None,
        })
        .unwrap()
    }

    fn wait_for(what: &str, secs: u64, f: impl Fn() -> bool) {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed().as_secs() < secs, "timed out: {what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Decodes the whole file, and once more from the end, and expects not a single complaint.
    fn assert_plays(file: &Path) {
        let ffmpeg = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/ffmpeg/bin/ffmpeg.exe");
        for seek in [&["-ss", "0"][..], &["-sseof", "-2"][..]] {
            let o = std::process::Command::new(&ffmpeg).args(["-v", "error"]).args(seek).arg("-i").arg(file).args(["-map", "0:v", "-fps_mode", "passthrough", "-f", "null", "-"]).output().unwrap();
            let err = String::from_utf8_lossy(&o.stderr);
            assert!(o.status.success() && err.trim().is_empty(), "{}: {err}", file.display());
        }
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join("clutch-recorder-test").join(name);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    #[ignore = "needs a desktop and a hardware encoder"]
    fn a_failing_encoder_moves_to_the_cpu_and_keeps_the_replay() {
        for codec in [VideoCodec::H264, VideoCodec::Hevc] {
            let d = dir(&format!("{codec:?}"));
            let r = start(codec, EncoderSpeed::Fast, &d);
            assert!(r.info().hardware, "no hardware encoder here");
            r.start_file(&d.join("session.mp4")).unwrap();
            std::thread::sleep(Duration::from_secs(5));
            r.shared.fault.store(1, Ordering::Relaxed);
            let t = Instant::now();
            wait_for("CPU fallback", 10, || r.stats().cpu_fallback);
            println!("{codec:?}: on the CPU after {:?}", t.elapsed());
            std::thread::sleep(Duration::from_secs(4));
            assert!(!r.info().hardware);
            let clip = r.save_replay(30, &d.join("clip.mp4")).unwrap();
            assert!(clip.duration_ms > 8_000, "footage from before the failure is gone: {clip:?}");
            assert_plays(&clip.path);
            assert_plays(&r.stop_file().unwrap().path);
        }
    }

    #[test]
    #[ignore = "needs a desktop and a hardware encoder"]
    fn an_overloaded_encoder_gets_a_lighter_preset() {
        let d = dir("lighter");
        let r = start(VideoCodec::H264, EncoderSpeed::Fast, &d);
        r.shared.fault.store(2, Ordering::Relaxed);
        std::thread::sleep(Duration::from_secs(12));
        let before = r.stats().frames_dropped;
        std::thread::sleep(Duration::from_secs(3));
        assert!(before > 0 && r.stats().frames_dropped - before < 10, "still dropping frames");
        assert!(r.info().hardware);
        assert_plays(&r.save_replay(30, &d.join("clip.mp4")).unwrap().path);
    }

    #[test]
    #[ignore = "needs a desktop and a hardware encoder"]
    fn swapping_encoders_again_and_again_is_safe() {
        let d = dir("swaps");
        let r = start(VideoCodec::H264, EncoderSpeed::Fast, &d);
        r.shared.fault.store(3, Ordering::Relaxed);
        std::thread::sleep(Duration::from_secs(12));
        let s = r.stats();
        println!("encoded {} dropped {}", s.frames_encoded, s.frames_dropped);
        let clip = r.save_replay(30, &d.join("clip.mp4")).unwrap();
        assert!(clip.duration_ms > 10_000);
        assert_plays(&clip.path);
    }

    #[test]
    #[ignore = "needs a desktop and a hardware encoder"]
    fn restarting_the_capture_keeps_the_replay() {
        let d = dir("capture");
        let r = start(VideoCodec::H264, EncoderSpeed::Fast, &d);
        for _ in 0..4 {
            std::thread::sleep(Duration::from_secs(1));
            let frames = r.stats().frames_captured;
            r.restart_capture().unwrap();
            wait_for("a frame from the new capture", 2, || r.stats().frames_captured > frames);
        }
        assert!(!r.is_target_lost());
        let s = r.stats();
        println!("encoded {} repeated {} dropped {}", s.frames_encoded, s.frames_repeated, s.frames_dropped);
        let clip = r.save_replay(30, &d.join("clip.mp4")).unwrap();
        assert!(clip.duration_ms > 3_500);
        assert_plays(&clip.path);
    }
}
