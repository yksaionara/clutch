//! Audio engine: one capture thread per source, one mixing/encoding thread.
//!
//! Sources are tracked by *application identity* (executable name), not PID. If Discord
//! restarts, a game relaunches, or the default microphone changes, the source thread notices
//! (process snapshot every 2 s / device errors) and reconnects automatically.
//!
//! The mixer produces stream 1 = the mix of every enabled source (what players and phones
//! play by default) and, optionally, streams 2.. = one stem per track (Game / Voice / Mic /
//! Other) so individual sources can be rebalanced or removed in the editor after recording.

use super::ring::Ring;
use super::wasapi::{self, Capture, Endpoint, SAMPLE_RATE};
use crate::clock;
use crate::config::{AudioConfig, AudioSourceKind, AudioSourceSpec};
use crate::encoder::AudioEncoder;
use crate::packet::{Packet, StreamDesc};
use crate::procs;
use anyhow::Result;
use parking_lot::{Mutex, RwLock};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const FRAME: usize = 1024;
const LATENCY_FRAMES: i64 = 48_000 * 150 / 1000; // mix 150 ms behind real time
const RING_FRAMES: usize = 48_000 * 2;

#[derive(Clone, Debug, Serialize, Default)]
pub struct SourceStatus {
    pub id: String,
    pub name: String,
    pub state: String,
    pub detail: String,
    pub pid: Option<u32>,
    pub peak: f32,
    pub track: usize,
    pub volume: f32,
    pub muted: bool,
}

pub struct Source {
    pub spec: RwLock<AudioSourceSpec>,
    ring: Ring,
    stop: AtomicBool,
    status: Mutex<(String, String, Option<u32>)>,
    thread: Mutex<Option<JoinHandle<()>>>,
    gain: Mutex<f32>,
}

impl Source {
    fn set_status(&self, state: &str, detail: impl Into<String>, pid: Option<u32>) {
        *self.status.lock() = (state.to_string(), detail.into(), pid);
    }
}

pub struct Shared {
    pub origin: i64,
    pub sources: RwLock<Vec<Arc<Source>>>,
    pub game_exe: RwLock<Option<String>>,
    pub ptt_enabled: AtomicBool,
    pub ptt_down: AtomicBool,
    pub stop: AtomicBool,
}

pub struct AudioEngine {
    pub shared: Arc<Shared>,
    mixer: Option<JoinHandle<()>>,
    pub streams: Vec<StreamDesc>,
}

fn pos_now(origin: i64) -> i64 {
    ((clock::now() - origin) as i128 * SAMPLE_RATE as i128 / clock::TICKS_PER_SEC as i128) as i64
}

impl AudioEngine {
    /// Starts capture. Stream indices start at `first_stream` (1 when video is stream 0).
    pub fn start(cfg: &AudioConfig, origin: i64, first_stream: u8, game_exe: Option<String>, sink: Arc<dyn Fn(Packet) + Send + Sync>) -> Result<Self> {
        let mut encoders = vec![AudioEncoder::open(first_stream, cfg.bitrate_kbps)?];
        let mut streams = vec![encoders[0].stream_desc("Mix", true)?];
        let ntracks = cfg.tracks.len().clamp(1, 6);
        if cfg.separate_tracks {
            for (i, name) in cfg.tracks.iter().take(ntracks).enumerate() {
                let e = AudioEncoder::open(first_stream + 1 + i as u8, cfg.bitrate_kbps)?;
                streams.push(e.stream_desc(name, false)?);
                encoders.push(e);
            }
        }
        let shared = Arc::new(Shared {
            origin,
            sources: RwLock::new(Vec::new()),
            game_exe: RwLock::new(game_exe),
            ptt_enabled: AtomicBool::new(cfg.push_to_talk),
            ptt_down: AtomicBool::new(false),
            stop: AtomicBool::new(false),
        });
        let mut engine = AudioEngine { shared: shared.clone(), mixer: None, streams };
        engine.set_sources(&cfg.sources);
        let separate = cfg.separate_tracks;
        engine.mixer = Some(
            std::thread::Builder::new()
                .name("clutch-audio-mix".into())
                .spawn(move || mixer_thread(shared, encoders, ntracks, separate, sink))?,
        );
        Ok(engine)
    }

    /// Applies a new source list: new sources start, removed ones stop, existing ones get
    /// their volume/mute/track updated live without interrupting capture.
    pub fn set_sources(&self, specs: &[AudioSourceSpec]) {
        let mut list = self.shared.sources.write();
        list.retain(|s| {
            let id = s.spec.read().id.clone();
            let keep = specs.iter().any(|n| n.id == id && n.enabled && n.kind == s.spec.read().kind);
            if !keep {
                s.stop.store(true, Ordering::SeqCst);
            }
            keep
        });
        for spec in specs.iter().filter(|s| s.enabled) {
            if let Some(existing) = list.iter().find(|s| s.spec.read().id == spec.id) {
                let mut w = existing.spec.write();
                w.volume = spec.volume;
                w.muted = spec.muted;
                w.track = spec.track;
                w.name = spec.name.clone();
                w.noise_suppression = spec.noise_suppression;
                continue;
            }
            let src = Arc::new(Source {
                spec: RwLock::new(spec.clone()),
                ring: Ring::new(RING_FRAMES, pos_now(self.shared.origin) - LATENCY_FRAMES),
                stop: AtomicBool::new(false),
                status: Mutex::new(("starting".into(), String::new(), None)),
                thread: Mutex::new(None),
                gain: Mutex::new(0.0),
            });
            let s2 = src.clone();
            let sh = self.shared.clone();
            let h = std::thread::Builder::new().name(format!("clutch-audio-{}", spec.id)).spawn(move || source_thread(s2, sh));
            if let Ok(h) = h {
                *src.thread.lock() = Some(h);
            }
            list.push(src);
        }
    }

    pub fn set_game(&self, exe: Option<String>) {
        *self.shared.game_exe.write() = exe;
    }

    pub fn set_push_to_talk(&self, enabled: bool) {
        self.shared.ptt_enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn set_ptt_down(&self, down: bool) {
        self.shared.ptt_down.store(down, Ordering::Relaxed);
    }

    pub fn status(&self) -> Vec<SourceStatus> {
        self.shared
            .sources
            .read()
            .iter()
            .map(|s| {
                let spec = s.spec.read();
                let st = s.status.lock();
                SourceStatus {
                    id: spec.id.clone(),
                    name: spec.name.clone(),
                    state: st.0.clone(),
                    detail: st.1.clone(),
                    pid: st.2,
                    peak: s.ring.peak(),
                    track: spec.track,
                    volume: spec.volume,
                    muted: spec.muted,
                }
            })
            .collect()
    }

    pub fn stop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        let sources: Vec<Arc<Source>> = self.shared.sources.read().clone();
        for s in &sources {
            s.stop.store(true, Ordering::SeqCst);
        }
        if let Some(h) = self.mixer.take() {
            let _ = h.join();
        }
        for s in &sources {
            if let Some(h) = s.thread.lock().take() {
                let _ = h.join();
            }
        }
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

fn mixer_thread(shared: Arc<Shared>, mut encoders: Vec<AudioEncoder>, ntracks: usize, separate: bool, sink: Arc<dyn Fn(Packet) + Send + Sync>) {
    let timer = clock::PaceTimer::new().ok();
    let mut pos = (pos_now(shared.origin) - LATENCY_FRAMES).max(0) / FRAME as i64 * FRAME as i64;
    let mut tmp = vec![0f32; FRAME * 2];
    let mut tracks = vec![vec![0f32; FRAME * 2]; ntracks];
    let mut mix = vec![0f32; FRAME * 2];
    let mut emit = |p: Packet| sink(p);
    while !shared.stop.load(Ordering::Relaxed) {
        let target = pos_now(shared.origin) - LATENCY_FRAMES;
        // If we fell far behind (system suspend), jump ahead instead of encoding a backlog.
        if target - pos > 48_000 * 2 {
            pos = target / FRAME as i64 * FRAME as i64;
        }
        while pos + FRAME as i64 <= target {
            for t in tracks.iter_mut() {
                t.fill(0.0);
            }
            let sources = shared.sources.read().clone();
            let ptt_gate = shared.ptt_enabled.load(Ordering::Relaxed) && !shared.ptt_down.load(Ordering::Relaxed);
            for s in &sources {
                s.ring.read(pos, FRAME, &mut tmp);
                let spec = s.spec.read();
                let is_mic = matches!(spec.kind, AudioSourceKind::Microphone { .. });
                let target_gain = if spec.muted || (is_mic && ptt_gate) { 0.0 } else { spec.volume.clamp(0.0, 4.0) };
                let track = spec.track.min(ntracks - 1);
                drop(spec);
                let mut g = s.gain.lock();
                let g0 = *g;
                let mut peak = 0f32;
                let t = &mut tracks[track];
                for i in 0..FRAME {
                    // Linear ramp over one frame avoids clicks on mute/PTT/volume changes.
                    let gain = g0 + (target_gain - g0) * (i as f32 / FRAME as f32);
                    let l = tmp[2 * i] * gain;
                    let r = tmp[2 * i + 1] * gain;
                    peak = peak.max(l.abs()).max(r.abs());
                    t[2 * i] += l;
                    t[2 * i + 1] += r;
                }
                *g = target_gain;
                s.ring.set_peak(peak);
            }
            mix.fill(0.0);
            for t in &tracks {
                for (m, v) in mix.iter_mut().zip(t.iter()) {
                    *m += *v;
                }
            }
            for m in mix.iter_mut() {
                *m = soft_clip(*m);
            }
            if let Err(e) = encoders[0].encode(&mix, pos, &mut emit) {
                log::warn!("mix encode: {e:#}");
            }
            if separate {
                for (i, t) in tracks.iter_mut().enumerate() {
                    for v in t.iter_mut() {
                        *v = v.clamp(-1.0, 1.0);
                    }
                    if let Some(e) = encoders.get_mut(1 + i) {
                        if let Err(err) = e.encode(t, pos, &mut emit) {
                            log::warn!("stem encode: {err:#}");
                        }
                    }
                }
            }
            pos += FRAME as i64;
        }
        match &timer {
            Some(t) => t.wait_until(clock::now() + 100_000), // 10 ms
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    for e in encoders.iter_mut() {
        e.flush(&mut emit);
    }
}

fn soft_clip(x: f32) -> f32 {
    // Transparent below 0.9, smooth saturation above, never exceeds 1.0.
    let a = x.abs();
    if a <= 0.9 {
        x
    } else {
        let over = (a - 0.9) / 0.1;
        let y = 0.9 + 0.1 * (over / (1.0 + over));
        y.min(1.0).copysign(x)
    }
}

enum Resolved {
    Endpoint(Endpoint, Option<String>),
    Waiting(String),
}

fn resolve(kind: &AudioSourceKind, shared: &Shared) -> Resolved {
    let own = std::process::id();
    match kind {
        AudioSourceKind::System => Resolved::Endpoint(Endpoint::Process { pid: own, exclude: true }, None),
        AudioSourceKind::SystemExcept { exe } => {
            let ps = procs::snapshot();
            match procs::roots_for_exe(exe, &ps).first() {
                Some(&pid) => Resolved::Endpoint(Endpoint::Process { pid, exclude: true }, Some(exe.clone())),
                // App not running: capture everything (our own process excluded).
                None => Resolved::Endpoint(Endpoint::Process { pid: own, exclude: true }, None),
            }
        }
        AudioSourceKind::App { exe } => {
            let ps = procs::snapshot();
            match procs::roots_for_exe(exe, &ps).first() {
                Some(&pid) => Resolved::Endpoint(Endpoint::Process { pid, exclude: false }, Some(exe.clone())),
                None => Resolved::Waiting(format!("waiting for {exe}")),
            }
        }
        AudioSourceKind::Game => {
            let exe = shared.game_exe.read().clone();
            match exe {
                Some(exe) => {
                    let ps = procs::snapshot();
                    match procs::roots_for_exe(&exe, &ps).first() {
                        Some(&pid) => Resolved::Endpoint(Endpoint::Process { pid, exclude: false }, Some(exe)),
                        None => Resolved::Waiting(format!("waiting for {exe}")),
                    }
                }
                None => Resolved::Waiting("no game detected".into()),
            }
        }
        AudioSourceKind::Microphone { device_id } => match wasapi::resolve_microphone(device_id.as_deref()) {
            Some(d) => Resolved::Endpoint(Endpoint::Microphone { id: Some(d.id) }, Some(d.name)),
            None if device_id.is_some() => Resolved::Waiting("waiting for your microphone to connect".into()),
            None => Resolved::Waiting("no headset or microphone found (webcam microphones are skipped)".into()),
        },
    }
}

fn sleep_unless_stopped(src: &Source, shared: &Shared, ms: u64) {
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        if src.stop.load(Ordering::Relaxed) || shared.stop.load(Ordering::Relaxed) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn source_thread(src: Arc<Source>, shared: Arc<Shared>) {
    wasapi::com_init();
    let stopped = || src.stop.load(Ordering::Relaxed) || shared.stop.load(Ordering::Relaxed);
    let mut denoise: Option<Denoiser> = None;
    while !stopped() {
        let kind = src.spec.read().kind.clone();
        let (ep, watched_exe) = match resolve(&kind, &shared) {
            Resolved::Endpoint(ep, exe) => (ep, exe),
            Resolved::Waiting(msg) => {
                src.set_status("waiting", msg, None);
                sleep_unless_stopped(&src, &shared, 2000);
                continue;
            }
        };
        let pid = match &ep {
            Endpoint::Process { pid, exclude } if !*exclude || watched_exe.is_some() => Some(*pid),
            _ => None,
        };
        let mut cap = match Capture::open(&ep) {
            Ok(c) => c,
            Err(e) => {
                let unsupported = !wasapi::process_loopback_supported() && matches!(ep, Endpoint::Process { .. });
                src.set_status(if unsupported { "unsupported" } else { "error" }, format!("{e:#}"), pid);
                log::warn!("audio source {} failed: {e:#}", src.spec.read().id);
                sleep_unless_stopped(&src, &shared, if unsupported { 30_000 } else { 3000 });
                continue;
            }
        };
        src.ring.reset_anchor();
        src.set_status("active", watched_exe.clone().unwrap_or_default(), pid);
        let mut last_check = Instant::now();
        let game_at_start = shared.game_exe.read().clone();
        loop {
            if stopped() {
                return;
            }
            let ns = src.spec.read().noise_suppression;
            if ns && denoise.is_none() {
                denoise = Some(Denoiser::new());
            } else if !ns {
                denoise = None;
            }
            let res = cap.read(100, |c| {
                let frames = c.frames;
                if frames == 0 {
                    return;
                }
                let pos = match c.qpc {
                    Some(q) => ((q - shared.origin) as i128 * SAMPLE_RATE as i128 / clock::TICKS_PER_SEC as i128) as i64,
                    None => pos_now(shared.origin) - frames as i64,
                };
                match (&mut denoise, c.silent) {
                    (Some(d), _) => d.process(pos, if c.silent { None } else { Some(c.samples) }, frames, &src.ring),
                    (None, true) => src.ring.write(pos, &[], frames),
                    (None, false) => src.ring.write(pos, c.samples, frames),
                }
            });
            if let Err(e) = res {
                log::info!("audio source {} disconnected: {e:#}", src.spec.read().id);
                src.set_status("reconnecting", format!("{e:#}"), pid);
                sleep_unless_stopped(&src, &shared, 500);
                break;
            }
            if last_check.elapsed() > Duration::from_secs(2) {
                last_check = Instant::now();
                if src.spec.read().kind != kind {
                    break;
                }
                if matches!(kind, AudioSourceKind::Game) && *shared.game_exe.read() != game_at_start {
                    break;
                }
                if let Some(p) = pid {
                    let ps = procs::snapshot();
                    if !procs::is_alive(p, &ps) {
                        src.set_status("reconnecting", "process exited", None);
                        break;
                    }
                }
                if let (AudioSourceKind::Microphone { .. }, Endpoint::Microphone { id: Some(current) }) = (&kind, &ep) {
                    // Switch back to the preferred mic (e.g. a wireless headset turned on after
                    // Clutch started) or away from a device that was replaced as the best choice.
                    if let Resolved::Endpoint(Endpoint::Microphone { id: Some(best) }, _) = resolve(&kind, &shared) {
                        if &best != current {
                            src.set_status("reconnecting", "switching microphone", None);
                            break;
                        }
                    }
                }
                if matches!(kind, AudioSourceKind::SystemExcept { .. }) && watched_exe.is_none() {
                    // The excluded app may have started since; re-resolve so it gets excluded.
                    if let Resolved::Endpoint(_, Some(_)) = resolve(&kind, &shared) {
                        break;
                    }
                }
            }
        }
    }
}

/// RNNoise (via nnnoiseless) noise suppression for microphones. Opt-in.
struct Denoiser {
    state: Box<nnnoiseless::DenoiseState<'static>>,
    pending: Vec<f32>,
    pending_pos: i64,
    out: Vec<f32>,
    stereo: Vec<f32>,
}

impl Denoiser {
    fn new() -> Self {
        Self {
            state: nnnoiseless::DenoiseState::new(),
            pending: Vec::with_capacity(4096),
            pending_pos: 0,
            out: vec![0.0; nnnoiseless::DenoiseState::FRAME_SIZE],
            stereo: vec![0.0; nnnoiseless::DenoiseState::FRAME_SIZE * 2],
        }
    }

    fn process(&mut self, pos: i64, samples: Option<&[f32]>, frames: usize, ring: &Ring) {
        let n = nnnoiseless::DenoiseState::FRAME_SIZE;
        if self.pending.is_empty() || (pos - (self.pending_pos + self.pending.len() as i64)).abs() > 960 {
            self.pending.clear();
            self.pending_pos = pos;
        }
        match samples {
            Some(s) => {
                for i in 0..frames {
                    self.pending.push((s[2 * i] + s[2 * i + 1]) * 0.5 * 32767.0);
                }
            }
            None => self.pending.extend(std::iter::repeat(0.0).take(frames)),
        }
        while self.pending.len() >= n {
            self.state.process_frame(&mut self.out, &self.pending[..n]);
            for i in 0..n {
                let v = (self.out[i] / 32767.0).clamp(-1.0, 1.0);
                self.stereo[2 * i] = v;
                self.stereo[2 * i + 1] = v;
            }
            ring.write(self.pending_pos, &self.stereo, n);
            self.pending.drain(..n);
            self.pending_pos += n as i64;
        }
    }
}
