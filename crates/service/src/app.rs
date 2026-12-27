//! Application state and the controller thread.
//!
//! All recorder lifecycle decisions happen on one controller thread, fed by a command
//! channel (hotkeys, tray, API, foreground-window events, a 5 s housekeeping tick). Slow work
//! (saving a clip, remuxing, thumbnails) runs on short-lived worker threads so the controller
//! and hotkeys always stay responsive.

use crate::db::{Clip, Db};
use crate::games::{self, Game};
use crate::paths::Paths;
use crate::settings::{apply_preset, CaptureMode, ReplayMode, Settings};
use crate::{notify, tools, util};
use anyhow::{anyhow, Result};
use clutch_engine::{procs, targets, Recorder, RecorderSettings, Target};
use crossbeam_channel::{Receiver, Sender};
use parking_lot::{Condvar, Mutex, RwLock};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU16, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug)]
pub enum Cmd {
    SaveReplay(Option<u32>),
    ToggleRecording,
    StartRecording,
    StopRecording,
    Screenshot,
    Bookmark,
    Foreground(isize),
    SettingsChanged,
    SetPaused(bool),
    AutoClip { seconds: u32, reason: String },
    Quit,
}

#[derive(Serialize, Clone, Default, Debug)]
pub struct State {
    pub game: Option<Game>,
    pub paused: bool,
    pub recorder_error: Option<String>,
    pub recording_kind: Option<String>,
    pub recording_game: Option<String>,
    pub saving: bool,
    pub last_clip_id: Option<String>,
    pub low_disk: bool,
    /// Name of the game Windows doesn't let Clutch see (exclusive fullscreen). Stays after the
    /// game ends, until it is seen again or another game starts.
    pub capture_blocked: Option<String>,
    pub quitting: bool,
}

/// Simple event queue for the UI (long-polled via /api/events).
pub struct Events {
    seq: AtomicU64,
    queue: Mutex<VecDeque<(u64, Value)>>,
    cv: Condvar,
}

impl Events {
    fn new() -> Self {
        Self { seq: AtomicU64::new(0), queue: Mutex::new(VecDeque::new()), cv: Condvar::new() }
    }

    pub fn emit(&self, kind: &str, data: Value) {
        let id = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
        let mut q = self.queue.lock();
        q.push_back((id, json!({ "id": id, "type": kind, "data": data })));
        while q.len() > 200 {
            q.pop_front();
        }
        self.cv.notify_all();
    }

    pub fn latest(&self) -> u64 {
        self.seq.load(Ordering::SeqCst)
    }

    /// Returns events newer than `since`, waiting up to `timeout` for one to arrive.
    pub fn poll(&self, since: u64, timeout: Duration) -> Vec<Value> {
        let deadline = Instant::now() + timeout;
        let mut q = self.queue.lock();
        loop {
            let out: Vec<Value> = q.iter().filter(|(id, _)| *id > since).map(|(_, v)| v.clone()).collect();
            if !out.is_empty() {
                return out;
            }
            if self.cv.wait_until(&mut q, deadline).timed_out() {
                return Vec::new();
            }
        }
    }
}

#[derive(PartialEq, Clone, Debug)]
struct RecSig {
    target: String,
    video: String,
    audio_layout: String,
    replay: String,
}

/// What the last tick saw of the running recorder.
#[derive(Default)]
struct RecorderWatch {
    recorder: std::sync::Weak<Recorder>,
    picture: Option<u64>,
    freeze: clutch_engine::health::FreezeWatch,
    blind: clutch_engine::health::BlindWatch,
    told_cpu: bool,
}

pub struct App {
    pub paths: Paths,
    pub settings: RwLock<Settings>,
    pub db: Mutex<Db>,
    pub token: String,
    pub port: AtomicU16,
    pub tx: Sender<Cmd>,
    pub rec: Mutex<Option<Arc<Recorder>>>,
    rec_sig: Mutex<Option<RecSig>>,
    pub state: RwLock<State>,
    pub events: Events,
    pub hwnd: AtomicIsize,
    pub hotkey_errors: RwLock<Vec<String>>,
    pub jobs: crate::jobs::Jobs,
    pub lan: Mutex<Option<crate::lan::LanServer>>,
    pub relay: Mutex<Option<crate::relay::Relay>>,
    pub mic_probe: Mutex<Option<clutch_engine::audio::sessions::MicProbe>>,
    pub encoders: Mutex<Option<Value>>,
    pub update: RwLock<Option<crate::update::UpdateInfo>>,
    pub ui_child: Mutex<Option<std::process::Child>>,
    pub started: Instant,
    replay_bookmarks: Mutex<Vec<i64>>,
    session_bookmarks: Mutex<Vec<i64>>,
    pub autoclip: Mutex<Option<crate::autoclip::AutoClipper>>,
    pub voice: Mutex<Option<crate::voice::VoiceClipper>>,
    pending_thumbs: Mutex<Vec<String>>,
    watch: Mutex<RecorderWatch>,
    /// A message about `capture_blocked` that waits until the game is out of the way.
    blocked_notice: AtomicBool,
    last_disk_check: Mutex<Instant>,
    pub quit: AtomicBool,
}

impl App {
    pub fn new(paths: Paths, settings: Settings, db: Db, tx: Sender<Cmd>) -> Arc<Self> {
        Arc::new(App {
            paths,
            settings: RwLock::new(settings),
            db: Mutex::new(db),
            token: util::random_token(),
            port: AtomicU16::new(0),
            tx,
            rec: Mutex::new(None),
            rec_sig: Mutex::new(None),
            state: RwLock::new(State::default()),
            events: Events::new(),
            hwnd: AtomicIsize::new(0),
            hotkey_errors: RwLock::new(Vec::new()),
            jobs: crate::jobs::Jobs::default(),
            lan: Mutex::new(None),
            relay: Mutex::new(None),
            mic_probe: Mutex::new(None),
            encoders: Mutex::new(None),
            update: RwLock::new(None),
            ui_child: Mutex::new(None),
            started: Instant::now(),
            replay_bookmarks: Mutex::new(Vec::new()),
            session_bookmarks: Mutex::new(Vec::new()),
            autoclip: Mutex::new(None),
            voice: Mutex::new(None),
            pending_thumbs: Mutex::new(Vec::new()),
            watch: Mutex::default(),
            blocked_notice: AtomicBool::new(false),
            last_disk_check: Mutex::new(Instant::now() - Duration::from_secs(3600)),
            quit: AtomicBool::new(false),
        })
    }

    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }

    pub fn recorder(&self) -> Option<Arc<Recorder>> {
        self.rec.lock().clone()
    }

    pub fn game_active(&self) -> bool {
        self.state.read().game.is_some()
    }

    /// Asks the message-loop thread to refresh tray icon, menu state and hotkeys.
    pub fn refresh_shell(&self) {
        crate::winmain::post(self, crate::winmain::WM_APP_REFRESH, 0);
    }

    pub fn status_json(&self) -> Value {
        let st = self.state.read().clone();
        let rec = self.recorder();
        let s = self.settings.read().clone();
        let lan = self.lan.lock().as_ref().map(|l| l.info());
        let update = self.update.read().clone();
        let hotkey_errors = self.hotkey_errors.read().clone();
        let (ws, private) = util::process_memory();
        let disk = util::disk_free(&s.clips_dir);
        json!({
            "version": VERSION,
            "uptime_s": self.started.elapsed().as_secs(),
            "memory": { "working_set": ws, "private": private },
            "state": st,
            "recorder": rec.as_ref().map(|r| json!({ "info": r.info(), "stats": r.stats() })),
            "replay": { "enabled": s.replay_enabled, "seconds": self.clip_seconds(), "mode": s.replay_mode },
            "competitive_mode": s.competitive_mode,
            "autoclip": s.autoclip.enabled,
            "hotkeys": s.hotkeys,
            "hotkey_errors": hotkey_errors,
            "update": update,
            "disk": disk.map(|(free, total)| json!({ "free": free, "total": total })),
            "clips_dir": s.clips_dir,
            "lan": lan,
            "os_build": clutch_engine::os_build(),
            "process_loopback": clutch_engine::audio::wasapi::process_loopback_supported(),
        })
    }

    fn clip_path(&self, game: &str, suffix: &str, ext: &str, sub: Option<&str>) -> PathBuf {
        let s = self.settings.read();
        let mut dir = s.clips_dir.clone();
        if let Some(sub) = sub {
            dir.push(sub);
        } else if s.organize_by_game {
            dir.push(util::sanitize_filename(game));
        }
        let name = format!("{} {}{}.{}", util::sanitize_filename(game), util::file_timestamp(), suffix, ext);
        util::unique_path(&dir.join(name))
    }

    /// Length of a normal clip right now (the running game may have its own).
    pub fn clip_seconds(&self) -> u32 {
        let exe = self.state.read().game.as_ref().map(|g| g.exe.clone());
        self.settings.read().clip_seconds(exe.as_deref())
    }

    fn current_game_name(&self) -> String {
        self.state.read().game.as_ref().map(|g| g.name.clone()).unwrap_or_else(|| "Desktop".into())
    }

    // ---------------------------------------------------------------- recorder lifecycle

    fn desired(&self) -> Option<(RecorderSettings, RecSig)> {
        let st = self.state.read().clone();
        let s = self.settings.read().clone();
        let recording = st.recording_kind.is_some();
        if st.paused && !recording {
            return None;
        }
        if !recording {
            if !s.replay_enabled {
                return None;
            }
            if s.replay_mode == ReplayMode::GamesOnly && st.game.is_none() {
                return None;
            }
        }
        let profile = st.game.as_ref().and_then(|g| s.profile_for(&g.exe).cloned());
        let mode = profile.as_ref().and_then(|p| p.capture_mode.clone()).unwrap_or(s.capture_mode.clone());
        let target = match (&st.game, mode) {
            (Some(g), CaptureMode::GameWindow) if targets::is_window_valid(g.hwnd) => Target::Window { hwnd: g.hwnd, name: g.name.clone() },
            (Some(g), _) => {
                let hmon = targets::monitor_for_window(g.hwnd);
                let name = targets::list_monitors().into_iter().find(|m| m.handle == hmon).map(|m| m.name).unwrap_or_else(|| "Game monitor".into());
                Target::Monitor { handle: hmon, name }
            }
            (None, _) => {
                let m = targets::resolve_monitor(s.monitor.as_deref())?;
                Target::Monitor { handle: m.handle, name: m.name }
            }
        };
        let mut video = s.video.clone();
        if let Some(p) = &profile {
            if !p.preset.is_empty() && p.preset != "custom" {
                apply_preset(&mut video, &p.preset);
            }
        }
        if s.competitive_mode && video.backend == clutch_engine::EncoderBackend::Software {
            video.backend = clutch_engine::EncoderBackend::Auto;
        }
        let replay_seconds = s.buffer_seconds(st.game.as_ref().map(|g| g.exe.as_str()));
        let buffer_dir = if s.replay_in_memory { None } else { Some(s.buffer_dir(&self.paths)) };
        let target_key = match &target {
            Target::Monitor { handle, .. } => format!("m{handle}"),
            Target::Window { hwnd, .. } => format!("w{hwnd}"),
        };
        let audio = s.audio.effective();
        let sig = RecSig {
            target: target_key,
            video: serde_json::to_string(&video).unwrap_or_default(),
            audio_layout: format!("{:?}|{}|{}|{}", s.audio.tracks, s.audio.separate_tracks, s.audio.bitrate_kbps, audio.sources.iter().any(|x| x.enabled)),
            replay: format!("{}|{:?}", s.replay_enabled, buffer_dir),
        };
        let settings = RecorderSettings {
            target,
            video,
            audio,
            replay_enabled: s.replay_enabled,
            replay_seconds,
            buffer_dir,
            game_exe: st.game.as_ref().map(|g| g.exe.clone()),
        };
        Some((settings, sig))
    }

    /// Starts, stops or restarts the recorder so it matches the current settings and state.
    pub fn ensure_recorder(&self) {
        let desired = self.desired();
        let current_sig = self.rec_sig.lock().clone();
        let recording = self.state.read().recording_kind.is_some();
        match desired {
            None => {
                if self.rec.lock().is_some() {
                    self.stop_recorder();
                }
            }
            Some((cfg, sig)) => {
                let running = self.rec.lock().is_some();
                if running && current_sig.as_ref() == Some(&sig) {
                    // Same pipeline: apply live-updatable settings only.
                    if let Some(r) = self.recorder() {
                        let s = self.settings.read();
                        r.set_replay_window(cfg.replay_seconds);
                        r.set_ptt(s.audio.push_to_talk);
                        drop(s);
                        r.set_audio_sources(&cfg.audio.sources);
                        r.set_game(cfg.game_exe.clone());
                    }
                    return;
                }
                if running && recording {
                    // Never interrupt an active recording for a non-critical change.
                    let lost = self.recorder().map(|r| r.is_target_lost()).unwrap_or(false);
                    if !lost {
                        return;
                    }
                }
                self.stop_recorder();
                self.start_recorder(cfg, sig);
            }
        }
    }

    fn start_recorder(&self, cfg: RecorderSettings, sig: RecSig) {
        let t = Instant::now();
        let ptt = cfg.audio.push_to_talk;
        match Recorder::start(cfg) {
            Ok(r) => {
                log::info!("recorder started in {:?}: {:?}", t.elapsed(), r.info());
                r.set_ptt(ptt);
                *self.rec.lock() = Some(Arc::new(r));
                *self.rec_sig.lock() = Some(sig);
                self.state.write().recorder_error = None;
            }
            Err(e) => {
                log::error!("recorder failed to start: {e:#}");
                self.state.write().recorder_error = Some(format!("{e:#}"));
                *self.rec_sig.lock() = None;
            }
        }
        self.events.emit("status", json!({}));
        self.refresh_shell();
    }

    fn stop_recorder(&self) {
        let r = self.rec.lock().take();
        *self.rec_sig.lock() = None;
        if let Some(r) = r {
            if r.is_recording_file() {
                self.finish_recording(&r);
            }
            drop(r); // threads stop when the last reference goes away
            log::info!("recorder stopped");
            util::release_memory();
        }
        self.events.emit("status", json!({}));
        self.refresh_shell();
    }

    // ---------------------------------------------------------------- actions

    fn save_replay(self: &Arc<Self>, seconds: Option<u32>) {
        let Some(rec) = self.recorder() else {
            let reason = if self.state.read().paused {
                "Capture is paused"
            } else if self.settings.read().replay_mode == ReplayMode::GamesOnly {
                "Instant replay runs only while a game is open"
            } else {
                "Instant replay is not running"
            };
            notify::error(self, reason);
            return;
        };
        if self.state.read().saving {
            return; // ignore key repeats while a save is in flight
        }
        let secs = seconds.unwrap_or_else(|| self.clip_seconds());
        let game = self.current_game_name();
        let path = self.clip_path(&game, "", "mp4", None);
        self.state.write().saving = true;
        // Confirm the key press right away; writing the file takes most of a second.
        let blind = self.state.read().capture_blocked.is_some() && self.game_fills_screen();
        notify::play(self, if blind { notify::Tone::Error } else { notify::Tone::Saved });
        let app = self.clone();
        std::thread::spawn(move || {
            let t = Instant::now();
            let res = rec.save_replay(secs, &path);
            app.state.write().saving = false;
            match res {
                Ok(saved) => {
                    let started_at = started_at(&saved, &rec);
                    let marks: Vec<i64> = {
                        let mut b = app.replay_bookmarks.lock();
                        let end = saved.start_us + saved.duration_ms as i64 * 1000;
                        let within: Vec<i64> = b.iter().filter(|&&t| t >= saved.start_us && t <= end).map(|t| (t - saved.start_us) / 1000).collect();
                        b.retain(|&t| t > end - 600_000_000);
                        within
                    };
                    let clip = app.clip_from_saved(&saved, "replay", &game, &rec, marks);
                    log::info!("replay saved in {:?}: {} ({} KB)", t.elapsed(), saved.path.display(), saved.size / 1024);
                    let id = clip.id.clone();
                    if let Err(e) = app.db.lock().insert(&clip) {
                        log::error!("db insert: {e:#}");
                    }
                    let _ = app.db.lock().set_started_at(&id, started_at);
                    app.state.write().last_clip_id = Some(id.clone());
                    notify::clip_saved(&app, &format!("Last {}s saved", secs), &game);
                    app.events.emit("clip_saved", json!({ "id": id }));
                    app.after_new_clip(&id);
                }
                Err(e) => {
                    log::error!("save replay failed: {e:#}");
                    notify::error(&app, &format!("Couldn't save clip: {e}"));
                }
            }
        });
    }

    fn clip_from_saved(&self, saved: &clutch_engine::SavedFile, kind: &str, game: &str, rec: &Recorder, bookmarks: Vec<i64>) -> Clip {
        let info = rec.info();
        let title = saved.path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        Clip {
            id: util::random_id(12),
            path: saved.path.to_string_lossy().into_owned(),
            kind: kind.into(),
            title,
            game: game.into(),
            created_at: util::now_ms(),
            duration_ms: saved.duration_ms as i64,
            size: saved.size as i64,
            width: info.width as i64,
            height: info.height as i64,
            fps: info.fps as f64,
            codec: format!("{:?}", info.codec).to_lowercase(),
            tracks: info.audio_tracks.clone(),
            bookmarks,
            exists: true,
            ..Default::default()
        }
    }

    /// Deferred work after a clip is saved. Heavy work waits until no game is running.
    fn after_new_clip(self: &Arc<Self>, id: &str) {
        if self.game_active() {
            self.pending_thumbs.lock().push(id.to_string());
        } else {
            let app = self.clone();
            let id = id.to_string();
            std::thread::spawn(move || {
                let _ = tools::ensure_thumbnail(&app, &id);
                crate::storage::auto_cleanup(&app);
            });
        }
    }

    fn start_recording(self: &Arc<Self>, kind: &str) {
        if self.state.read().recording_kind.is_some() {
            return;
        }
        let game_name = self.current_game_name();
        {
            let mut st = self.state.write();
            st.recording_kind = Some(kind.to_string());
            st.recording_game = Some(game_name);
        }
        self.ensure_recorder();
        let Some(rec) = self.recorder() else {
            self.state.write().recording_kind = None;
            notify::error(self, "Recorder is not available");
            return;
        };
        let game = self.current_game_name();
        let suffix = if kind == "session" { " Session" } else { " Recording" };
        let path = self.clip_path(&game, suffix, "mp4", None);
        if let Some(free) = util::disk_free(&path).map(|d| d.0) {
            if free < 1_000_000_000 {
                self.state.write().recording_kind = None;
                notify::error(self, "Not enough disk space to record (less than 1 GB free)");
                return;
            }
        }
        match rec.start_file(&path) {
            Ok(()) => {
                self.session_bookmarks.lock().clear();
                crate::storage::mark_recording(self, &path, kind, &game);
                log::info!("recording started: {}", path.display());
                notify::recording(self, true);
            }
            Err(e) => {
                self.state.write().recording_kind = None;
                notify::error(self, &format!("Couldn't start recording: {e}"));
            }
        }
        self.events.emit("status", json!({}));
        self.refresh_shell();
    }

    fn stop_recording(self: &Arc<Self>) {
        if let Some(r) = self.recorder() {
            if r.is_recording_file() {
                self.finish_recording(&r);
            }
        }
        self.state.write().recording_kind = None;
        notify::recording(self, false);
        self.ensure_recorder();
        self.events.emit("status", json!({}));
        self.refresh_shell();
    }

    fn finish_recording(&self, rec: &Arc<Recorder>) {
        let (kind, game) = {
            let st = self.state.read();
            (st.recording_kind.clone().unwrap_or_else(|| "manual".into()), st.recording_game.clone().unwrap_or_else(|| "Desktop".into()))
        };
        let result = rec.stop_file();
        crate::storage::clear_recording_marker(self);
        match result {
            Ok(saved) => {
                let marks = std::mem::take(&mut *self.session_bookmarks.lock());
                let clip = self.clip_from_saved(&saved, &kind, &game, rec, marks);
                let id = clip.id.clone();
                let _ = self.db.lock().insert(&clip);
                let _ = self.db.lock().set_started_at(&id, started_at(&saved, rec));
                self.state.write().last_clip_id = Some(id.clone());
                self.events.emit("clip_saved", json!({ "id": id }));
                // Convert the crash-safe fragmented MP4 into a regular fast-start MP4 for the
                // best player/editor compatibility (lossless remux, background priority).
                let paths = self.paths.clone();
                let db_path = self.paths.db_file();
                std::thread::spawn(move || {
                    if let Ok((path, size)) = tools::remux_faststart(&paths, &saved.path) {
                        if let Ok(db) = Db::open(&db_path) {
                            let _ = db.update_media(&id, &path.to_string_lossy(), saved.duration_ms as i64, size as i64);
                        }
                    }
                });
            }
            Err(e) => log::error!("stop recording: {e:#}"),
        }
        self.state.write().recording_kind = None;
    }

    fn screenshot(self: &Arc<Self>) {
        let game = self.current_game_name();
        let path = self.clip_path(&game, "", "png", Some("Screenshots"));
        let rec = self.recorder();
        let monitor = self.settings.read().monitor.clone();
        let app = self.clone();
        std::thread::spawn(move || {
            let res = match rec {
                Some(r) => r.screenshot(&path),
                None => match targets::resolve_monitor(monitor.as_deref()) {
                    Some(m) => clutch_engine::screenshot::screenshot_once(clutch_engine::capture::CaptureSource::Monitor(m.handle), m.handle, &path),
                    None => Err(anyhow!("no monitor")),
                },
            };
            match res {
                Ok((w, h)) => {
                    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    let clip = Clip {
                        id: util::random_id(12),
                        path: path.to_string_lossy().into_owned(),
                        kind: "screenshot".into(),
                        title: path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
                        game: game.clone(),
                        created_at: util::now_ms(),
                        size: size as i64,
                        width: w as i64,
                        height: h as i64,
                        exists: true,
                        ..Default::default()
                    };
                    let id = clip.id.clone();
                    let _ = app.db.lock().insert(&clip);
                    notify::play(&app, notify::Tone::Saved);
                    notify::clip_saved(&app, "Screenshot saved", &game);
                    app.events.emit("clip_saved", json!({ "id": id }));
                }
                Err(e) => notify::error(&app, &format!("Screenshot failed: {e}")),
            }
        });
    }

    fn bookmark(self: &Arc<Self>) {
        let Some(rec) = self.recorder() else { return };
        let now = rec.now_us();
        if let Some(start) = rec.recording_start_us() {
            self.session_bookmarks.lock().push((now - start) / 1000);
        }
        self.replay_bookmarks.lock().push(now);
        notify::bookmark(self);
    }

    // ---------------------------------------------------------------- games

    fn on_foreground(self: &Arc<Self>, hwnd: isize) {
        let pid = targets::window_pid(hwnd);
        if pid == 0 || pid == std::process::id() {
            return;
        }
        if let Some(g) = &self.state.read().game {
            if g.pid == pid {
                return;
            }
        }
        let ps = procs::snapshot();
        let Some(exe) = procs::exe_of(pid, &ps) else { return };
        let s = self.settings.read().clone();
        let profile = s.profile_for(&exe).cloned();
        if let Some(p) = &profile {
            if !p.enabled {
                return;
            }
        }
        let known = games::known_name(&exe);
        if profile.is_none() && known.is_none() {
            // Something that merely fills the screen never takes over from a real game.
            let playing = self.state.read().game.as_ref().is_some_and(|g| g.known);
            if playing || !s.detect_unknown_fullscreen || !games::looks_like_game(&exe, &games::window_traits(hwnd, pid)) {
                return;
            }
        }
        let name = profile.as_ref().map(|p| p.name.clone()).filter(|n| !n.is_empty()).or(known.map(String::from)).unwrap_or_else(|| games::guess_name(&exe));
        let game = Game { exe: exe.clone(), name, known: known.is_some() || profile.is_some(), pid, hwnd };
        if self.state.read().game.is_some() {
            // A different game came to the front: end the old session, but go straight to the
            // new game so the replay buffer keeps running.
            self.end_session();
        }
        self.on_game_start(game, profile.map(|p| p.auto_record).unwrap_or(false) || s.auto_record_sessions);
    }

    fn on_game_start(self: &Arc<Self>, game: Game, auto_record: bool) {
        log::info!("game detected: {} ({}, pid {})", game.name, game.exe, game.pid);
        {
            let mut st = self.state.write();
            if st.capture_blocked.as_ref() != Some(&game.name) {
                st.capture_blocked = None;
            }
            st.game = Some(game.clone());
        }
        logging_quiet(self);
        self.ensure_recorder();
        if let Some(r) = self.recorder() {
            r.set_game(Some(game.exe.clone()));
        }
        if auto_record {
            self.start_recording("session");
        }
        crate::autoclip::on_game_start(self, &game);
        self.events.emit("game", json!({ "game": game }));
        self.refresh_shell();
    }

    fn end_session(self: &Arc<Self>) {
        let game = self.state.read().game.clone();
        let Some(game) = game else { return };
        log::info!("game ended: {}", game.name);
        if self.state.read().recording_kind.as_deref() == Some("session") {
            self.stop_recording();
        }
        crate::autoclip::on_game_end(self);
    }

    fn on_game_end(self: &Arc<Self>) {
        if self.state.read().game.is_none() {
            return;
        }
        self.end_session();
        self.state.write().game = None;
        if let Some(r) = self.recorder() {
            r.set_game(None);
        }
        logging_quiet(self);
        self.ensure_recorder();
        self.events.emit("game", json!({ "game": null }));
        self.refresh_shell();
        // Catch up on work deferred while playing.
        crate::valorant::sync(self);
        let pending: Vec<String> = std::mem::take(&mut *self.pending_thumbs.lock());
        let app = self.clone();
        std::thread::spawn(move || {
            for id in pending {
                let _ = tools::ensure_thumbnail(&app, &id);
            }
            crate::storage::auto_cleanup(&app);
        });
    }

    fn tick(self: &Arc<Self>) {
        crate::lan::sync(self);
        crate::relay::sync(self);
        crate::valorant::tick(self);
        if self.blocked_notice.load(Ordering::Relaxed) && !self.game_fills_screen() {
            self.blocked_notice.store(false, Ordering::Relaxed);
            if let Some(name) = self.state.read().capture_blocked.clone() {
                notify::error(self, &format!("Can't record {name} in Fullscreen. Use Windowed Fullscreen"));
            }
        }
        let game = self.state.read().game.clone();
        if let Some(g) = game {
            let ps = procs::snapshot();
            if !procs::is_alive(g.pid, &ps) {
                self.on_game_end();
            } else if !targets::is_window_valid(g.hwnd) {
                if let Some(h) = targets::main_window_for_pid(g.pid) {
                    if let Some(gm) = self.state.write().game.as_mut() {
                        gm.hwnd = h;
                    }
                }
            }
        } else {
            // Games often open in a small window and go fullscreen later, which doesn't change
            // the foreground window.
            let h = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }.0 as isize;
            if h != 0 && games::is_fullscreen(h) {
                self.on_foreground(h);
            }
        }
        if let Some(r) = self.recorder() {
            if r.is_target_lost() {
                log::info!("capture target lost; restarting recorder");
                self.stop_recorder();
                self.ensure_recorder();
            } else if r.source_resized() && self.game_fills_screen() && self.can_restart_recorder() {
                // The game switched the screen to its own resolution after the recorder started.
                // Only done while the game is in front, so alt-tabbing never empties the replay.
                log::info!("game changed the resolution; restarting recorder to match it");
                drop(r);
                self.stop_recorder();
                self.ensure_recorder();
            } else {
                self.watch_recorder(&r);
            }
        } else if self.state.read().recorder_error.is_some() {
            // Retry periodically (e.g. GPU driver was updating, monitor was off).
            let mut last = self.last_disk_check.lock();
            if last.elapsed() > Duration::from_secs(30) {
                *last = Instant::now();
                drop(last);
                self.ensure_recorder();
            }
        }
        let mut last = self.last_disk_check.lock();
        if last.elapsed() > Duration::from_secs(60) {
            *last = Instant::now();
            drop(last);
            let s = self.settings.read();
            let low = util::disk_free(&s.clips_dir).map(|(f, _)| (f as f64) < s.low_disk_warning_gb * 1e9).unwrap_or(false);
            drop(s);
            let was = self.state.read().low_disk;
            if low != was {
                self.state.write().low_disk = low;
                if low {
                    notify::error(self, "Low disk space on the clips drive");
                }
            }
            if low && self.state.read().recording_kind.is_some() {
                if util::disk_free(&self.settings.read().clips_dir).map(|(f, _)| f < 500_000_000).unwrap_or(false) {
                    log::warn!("stopping recording: disk almost full");
                    self.stop_recording();
                }
            }
        }
    }

    /// Restarts a frozen capture and tells the user when the CPU had to take over.
    fn watch_recorder(self: &Arc<Self>, r: &Arc<Recorder>) {
        let st = r.stats();
        let mut w = self.watch.lock();
        if !std::sync::Weak::ptr_eq(&w.recorder, &Arc::downgrade(r)) {
            *w = RecorderWatch { recorder: Arc::downgrade(r), ..Default::default() };
        }
        // Only a game in front counts: a desktop is allowed to be still.
        let picture = if self.game_fills_screen() { r.picture_fingerprint() } else { None };
        let still = picture.is_some() && picture == w.picture;
        w.picture = picture;
        if w.freeze.check(Instant::now(), still) {
            match r.restart_capture() {
                Ok(()) => log::info!("the picture stopped moving; restarted the capture"),
                Err(e) => log::warn!("the picture stopped moving, and restarting the capture failed: {e:#}"),
            }
        }
        if self.game_fills_screen() {
            let seen = w.blind.check(Instant::now(), util::exclusive_fullscreen(), st.frames_captured);
            let was = self.state.read().capture_blocked.is_some();
            if seen == Some(true) && !was {
                let name = self.current_game_name();
                log::warn!("{name} runs in exclusive fullscreen and Windows doesn't show it to the recorder");
                self.state.write().capture_blocked = Some(name);
                // Nothing can be drawn over the game now, so the text comes when it is out of the way.
                self.blocked_notice.store(true, Ordering::Relaxed);
                notify::play(self, notify::Tone::Error);
                self.events.emit("status", json!({}));
            } else if seen == Some(false) && was {
                log::warn!("the game can be recorded again");
                self.state.write().capture_blocked = None;
                self.blocked_notice.store(false, Ordering::Relaxed);
                self.events.emit("status", json!({}));
            }
        } else {
            w.blind.reset();
        }
        if st.cpu_fallback && !w.told_cpu {
            w.told_cpu = true;
            notify::error(self, "Graphics encoder failed. Recording on the CPU for now");
        }
    }

    /// False while a recording or a clip save is in flight.
    fn can_restart_recorder(&self) -> bool {
        let st = self.state.read();
        st.recording_kind.is_none() && !st.saving
    }

    fn game_fills_screen(&self) -> bool {
        let Some(pid) = self.state.read().game.as_ref().map(|g| g.pid) else { return false };
        let h = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }.0 as isize;
        h != 0 && targets::window_pid(h) == pid && games::is_fullscreen(h)
    }

    pub fn apply_settings_side_effects(self: &Arc<Self>) {
        let s = self.settings.read().clone();
        if !self.paths.portable {
            if let Ok(exe) = std::env::current_exe() {
                let _ = util::set_autostart(s.start_with_windows, &exe);
            }
        }
        logging_quiet(self);
        crate::voice::sync(self);
        crate::lan::sync(self);
        crate::relay::sync(self);
        self.refresh_shell();
    }

    pub fn shutdown(self: &Arc<Self>) {
        self.state.write().quitting = true;
        self.quit.store(true, Ordering::SeqCst);
        crate::autoclip::on_game_end(self);
        *self.voice.lock() = None;
        *self.lan.lock() = None;
        self.stop_recorder();
        if let Some(mut c) = self.ui_child.lock().take() {
            let _ = c.kill();
        }
        let _ = std::fs::remove_file(self.paths.service_file());
    }

    // ---------------------------------------------------------------- UI process

    pub fn open_ui(&self, page: Option<&str>) {
        let mut child = self.ui_child.lock();
        if let Some(c) = child.as_mut() {
            if matches!(c.try_wait(), Ok(None)) {
                // A minimised window is suspended and can't react to events, so restore it here.
                util::bring_to_front(c.id());
                self.events.emit("focus", json!({ "page": page }));
                return;
            }
        }
        let exe = self.paths.tool("clutch-ui.exe");
        let mut cmd = std::process::Command::new(&exe);
        cmd.env("CLUTCH_API", format!("http://127.0.0.1:{}", self.port.load(Ordering::Relaxed)))
            .env("CLUTCH_TOKEN", &self.token);
        if let Some(p) = page {
            cmd.env("CLUTCH_PAGE", p);
        }
        match cmd.spawn() {
            Ok(c) => *child = Some(c),
            Err(e) => {
                log::error!("could not launch UI ({}): {e}", exe.display());
                notify::error(self, "Couldn't open the Clutch window (clutch-ui.exe missing?)");
            }
        }
    }
}

/// When the first frame of a saved file happened (Unix milliseconds).
fn started_at(saved: &clutch_engine::SavedFile, rec: &Recorder) -> i64 {
    util::now_ms() - (rec.now_us() - saved.start_us) / 1000
}

fn logging_quiet(app: &App) {
    let quiet = app.settings.read().competitive_mode && app.state.read().game.is_some();
    crate::logging::QUIET.store(quiet, Ordering::Relaxed);
}

/// Runs the controller loop until Quit.
pub fn run_controller(app: Arc<App>, rx: Receiver<Cmd>) {
    app.ensure_recorder();
    app.apply_settings_side_effects();
    loop {
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(cmd) => match cmd {
                Cmd::SaveReplay(secs) => app.save_replay(secs),
                Cmd::ToggleRecording => {
                    if app.state.read().recording_kind.is_some() {
                        app.stop_recording();
                    } else {
                        app.start_recording("manual");
                    }
                }
                Cmd::StartRecording => app.start_recording("manual"),
                Cmd::StopRecording => app.stop_recording(),
                Cmd::Screenshot => app.screenshot(),
                Cmd::Bookmark => app.bookmark(),
                Cmd::Foreground(h) => app.on_foreground(h),
                Cmd::SettingsChanged => {
                    // "This isn't a game" was chosen for what is running now.
                    let game = app.state.read().game.clone();
                    if game.is_some_and(|g| app.settings.read().profile_for(&g.exe).is_some_and(|p| !p.enabled)) {
                        app.on_game_end();
                    }
                    app.ensure_recorder();
                    app.apply_settings_side_effects();
                    crate::valorant::tick(&app);
                    app.events.emit("settings", json!({}));
                }
                Cmd::SetPaused(p) => {
                    app.state.write().paused = p;
                    app.ensure_recorder();
                }
                Cmd::AutoClip { seconds, reason } => {
                    log::info!("auto-clip: {reason}");
                    app.save_replay(Some(seconds));
                }
                Cmd::Quit => {
                    app.shutdown();
                    crate::winmain::post(&app, windows::Win32::UI::WindowsAndMessaging::WM_CLOSE, 0);
                    return;
                }
            },
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => app.tick(),
            Err(_) => return,
        }
    }
}

pub fn write_service_file(app: &App) -> Result<()> {
    let info = json!({
        "port": app.port.load(Ordering::Relaxed),
        "token": app.token,
        "pid": std::process::id(),
        "version": VERSION,
    });
    let path = app.paths.service_file();
    std::fs::write(&path, serde_json::to_vec(&info)?)?;
    Ok(())
}
