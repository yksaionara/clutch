//! User settings (JSON in the data folder). Every field has a default so older settings
//! files keep working after updates.

use crate::paths::Paths;
use clutch_engine::config::*;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ReplayMode {
    /// Replay buffer runs all the time (desktop when no game is running).
    Always,
    /// Replay buffer runs only while a game is detected (lowest idle overhead).
    GamesOnly,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum CaptureMode {
    /// Capture the monitor the game is on (most compatible, includes overlays).
    Monitor,
    /// Capture only the game window (no notifications or other windows in clips).
    GameWindow,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct ExtraReplayHotkey {
    pub key: String,
    pub seconds: u32,
}

impl Default for ExtraReplayHotkey {
    fn default() -> Self {
        Self { key: String::new(), seconds: 60 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Hotkeys {
    pub save_replay: String,
    pub extra_replays: Vec<ExtraReplayHotkey>,
    pub toggle_recording: String,
    pub screenshot: String,
    pub bookmark: String,
    pub push_to_talk: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            save_replay: "F8".into(),
            extra_replays: vec![ExtraReplayHotkey { key: "Shift+F8".into(), seconds: 120 }],
            toggle_recording: "F9".into(),
            screenshot: "F10".into(),
            bookmark: "F7".into(),
            push_to_talk: String::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct GameProfile {
    pub exe: String,
    pub name: String,
    /// Record the whole session automatically while this game runs.
    pub auto_record: bool,
    /// Preset id to use for this game ("" = use the global setting).
    pub preset: String,
    pub capture_mode: Option<CaptureMode>,
    pub replay_seconds: Option<u32>,
    pub enabled: bool,
}

impl Default for GameProfile {
    fn default() -> Self {
        Self { exe: String::new(), name: String::new(), auto_record: false, preset: String::new(), capture_mode: None, replay_seconds: None, enabled: true }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct CloudSettings {
    pub enabled: bool,
    /// Base URL of the deployed Clutch share worker, e.g. https://clips.example.workers.dev
    pub endpoint: String,
    /// DPAPI-encrypted admin token (never stored in plain text).
    pub token_protected: String,
    pub default_visibility: String,
    pub default_expiry_days: u32,
    pub upload_while_gaming: bool,
}

impl Default for CloudSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            endpoint: String::new(),
            token_protected: String::new(),
            default_visibility: "unlisted".into(),
            default_expiry_days: 0,
            upload_while_gaming: false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct AutoClipSettings {
    pub enabled: bool,
    pub cs2: bool,
    pub league: bool,
    pub seconds: u32,
}

impl Default for AutoClipSettings {
    fn default() -> Self {
        Self { enabled: false, cs2: true, league: true, seconds: 20 }
    }
}

/// How the window and the phone page look. Every colour comes from a background and an accent.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Appearance {
    /// A theme from ui/src/lib/theme.ts, or "custom".
    pub theme: String,
    pub bg: String,
    pub accent: String,
    pub animations: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self { theme: "black".into(), bg: "#000000".into(), accent: "#ffb239".into(), animations: true }
    }
}


#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Settings {
    pub version: u32,
    pub first_run_done: bool,
    // Application behaviour
    pub appearance: Appearance,
    pub start_with_windows: bool,
    pub close_ui_stops_recording: bool,
    // Recording
    pub replay_enabled: bool,
    pub replay_mode: ReplayMode,
    pub replay_seconds: u32,
    pub replay_in_memory: bool,
    pub buffer_dir: Option<PathBuf>,
    pub preset: String,
    pub video: VideoConfig,
    pub audio: AudioConfig,
    pub capture_mode: CaptureMode,
    pub monitor: Option<String>,
    pub detect_unknown_fullscreen: bool,
    pub auto_record_sessions: bool,
    // Hotkeys & notifications
    pub hotkeys: Hotkeys,
    pub notify_overlay: bool,
    pub notify_sound: bool,
    /// One of `sounds::CLIP_SOUNDS`.
    pub clip_sound: String,
    /// 0..=1
    pub sound_volume: f32,
    pub notify_toast: bool,
    // Storage
    pub clips_dir: PathBuf,
    pub organize_by_game: bool,
    pub auto_cleanup: bool,
    pub max_storage_gb: f64,
    pub delete_after_days: u32,
    pub low_disk_warning_gb: f64,
    // Performance
    pub competitive_mode: bool,
    // Games
    pub game_profiles: Vec<GameProfile>,
    // Sharing
    pub cloud: CloudSettings,
    pub lan_port: u16,
    /// "Clips on your phone": the library stays reachable from paired phones on the home network.
    pub phone_access: bool,
    /// Secret part of the paired phones' address. Made when phone access is first turned on.
    pub phone_token: String,
    /// The same through the relay worker (relay.rs), with its own code.
    pub phone_remote: bool,
    pub phone_remote_url: String,
    pub phone_remote_token: String,
    /// Proves to the worker that this is the PC it was set up for (DPAPI).
    pub relay_key_protected: String,
    // Optional features (all off by default: no overhead unless enabled)
    pub autoclip: AutoClipSettings,
    /// Kills, score and enemies on VALORANT clips, read with the Riot Client's own session.
    pub valorant_matches: bool,
    pub voice_clip: bool,
    pub voice_phrase: String,
}

impl Settings {
    pub fn defaults(paths: &Paths) -> Self {
        let mut s = Settings {
            version: 1,
            first_run_done: false,
            appearance: Appearance::default(),
            start_with_windows: true,
            close_ui_stops_recording: false,
            replay_enabled: true,
            replay_mode: ReplayMode::Always,
            replay_seconds: 30,
            replay_in_memory: false,
            buffer_dir: None,
            preset: "competitive".into(),
            video: VideoConfig::default(),
            audio: AudioConfig::default(),
            capture_mode: CaptureMode::Monitor,
            monitor: None,
            detect_unknown_fullscreen: true,
            auto_record_sessions: false,
            hotkeys: Hotkeys::default(),
            notify_overlay: true,
            notify_sound: true,
            clip_sound: crate::sounds::DEFAULT_CLIP_SOUND.into(),
            sound_volume: 0.6,
            notify_toast: false,
            clips_dir: paths.default_clips_dir(),
            organize_by_game: true,
            auto_cleanup: false,
            max_storage_gb: 100.0,
            delete_after_days: 0,
            low_disk_warning_gb: 5.0,
            competitive_mode: false,
            game_profiles: Vec::new(),
            cloud: CloudSettings::default(),
            lan_port: 47_800,
            phone_access: false,
            phone_token: String::new(),
            phone_remote: false,
            phone_remote_url: String::new(),
            phone_remote_token: String::new(),
            relay_key_protected: String::new(),
            autoclip: AutoClipSettings::default(),
            valorant_matches: false,
            voice_clip: false,
            voice_phrase: "clip that".into(),
        };
        apply_preset(&mut s.video, "competitive");
        s
    }

    pub fn load(paths: &Paths) -> Self {
        let defaults = Self::defaults(paths);
        let Ok(text) = std::fs::read_to_string(paths.settings_file()) else { return defaults };
        // Merge onto defaults field-by-field so new settings get sensible values.
        let mut base = serde_json::to_value(&defaults).unwrap();
        match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(mut user) => {
                // Settings from before "Audio Processes" existed: keep what they recorded.
                if user["audio"].is_object() && user["audio"].get("mode").is_none() {
                    let all = user["audio"]["sources"].as_array().is_some_and(|l| {
                        l.iter().any(|s| s["enabled"].as_bool().unwrap_or(true) && matches!(s["kind"]["type"].as_str(), Some("system" | "system_except")))
                    });
                    user["audio"]["mode"] = serde_json::json!(if all { "all" } else { "apps" });
                }
                merge(&mut base, user)
            }
            Err(e) => {
                log::warn!("settings.json is invalid ({e}); keeping a backup and using defaults");
                let _ = std::fs::copy(paths.settings_file(), paths.settings_file().with_extension("json.bad"));
                return defaults;
            }
        }
        let mut s: Settings = serde_json::from_value(base).unwrap_or(defaults);
        s.sanitize();
        s
    }

    pub fn save(&self, paths: &Paths) -> anyhow::Result<()> {
        let tmp = paths.settings_file().with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, paths.settings_file())?;
        Ok(())
    }

    pub fn sanitize(&mut self) {
        let hex = |c: &str| c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit());
        let look = Appearance::default();
        if !hex(&self.appearance.bg) {
            self.appearance.bg = look.bg;
        }
        if !hex(&self.appearance.accent) {
            self.appearance.accent = look.accent;
        }
        self.replay_seconds = self.replay_seconds.clamp(5, 3600);
        for e in &mut self.hotkeys.extra_replays {
            e.seconds = e.seconds.clamp(5, 3600);
        }
        for p in &mut self.game_profiles {
            p.replay_seconds = p.replay_seconds.map(|s| s.clamp(5, 3600));
        }
        self.video.fps = self.video.fps.clamp(10, 240);
        // Not a setting anyone can change; older versions saved 1.0 here.
        self.video.keyint_sec = KEYINT_SEC;
        self.video.bitrate_kbps = self.video.bitrate_kbps.clamp(1_000, 300_000);
        self.audio.bitrate_kbps = self.audio.bitrate_kbps.clamp(64, 320);
        if self.audio.tracks.is_empty() {
            self.audio.tracks = AudioConfig::default().tracks;
        }
        self.audio.tracks.truncate(6);
        for s in &mut self.audio.sources {
            s.volume = s.volume.clamp(0.0, 4.0);
            s.track = s.track.min(self.audio.tracks.len() - 1);
            if s.id.is_empty() {
                s.id = crate::util::random_id(8);
            }
        }
        if !crate::sounds::CLIP_SOUNDS.iter().any(|c| c.id == self.clip_sound) {
            self.clip_sound = crate::sounds::DEFAULT_CLIP_SOUND.into();
        }
        self.sound_volume = self.sound_volume.clamp(0.0, 1.0);
        if self.lan_port < 1024 {
            self.lan_port = 47_800;
        }
        self.autoclip.seconds = self.autoclip.seconds.clamp(5, 120);
    }

    pub fn profile_for(&self, exe: &str) -> Option<&GameProfile> {
        self.game_profiles.iter().find(|p| p.exe.eq_ignore_ascii_case(exe))
    }

    /// Length of a normal clip in this game.
    pub fn clip_seconds(&self, exe: Option<&str>) -> u32 {
        exe.and_then(|e| self.profile_for(e)).and_then(|p| p.replay_seconds).unwrap_or(self.replay_seconds)
    }

    /// How far back the replay buffer has to reach so that no way of clipping comes up short.
    pub fn buffer_seconds(&self, exe: Option<&str>) -> u32 {
        let keys = self.hotkeys.extra_replays.iter().filter(|e| !e.key.is_empty()).map(|e| e.seconds);
        let auto = self.autoclip.enabled.then_some(self.autoclip.seconds);
        keys.chain(auto).fold(self.clip_seconds(exe), u32::max)
    }

    pub fn buffer_dir(&self, paths: &Paths) -> PathBuf {
        self.buffer_dir.clone().unwrap_or_else(|| paths.default_buffer_dir())
    }
}

fn merge(base: &mut serde_json::Value, over: serde_json::Value) {
    match (base, over) {
        (serde_json::Value::Object(b), serde_json::Value::Object(o)) => {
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

#[derive(Serialize, Clone, Debug)]
pub struct PresetInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
}

pub const PRESETS: &[PresetInfo] = &[
    PresetInfo { id: "competitive", name: "Competitive Lightweight", description: "1080p60 · H.264 · hardware encoding · smallest overhead" },
    PresetInfo { id: "balanced", name: "Balanced", description: "1080p120 · H.264 · excellent motion clarity" },
    PresetInfo { id: "high", name: "High Quality", description: "1440p60 · H.264 · high bitrate, crisp details" },
    PresetInfo { id: "max", name: "Maximum Quality", description: "Native up to 4K · 60 fps · HEVC · very high bitrate" },
    PresetInfo { id: "custom", name: "Custom", description: "Your own resolution, frame rate, codec and bitrate" },
];

pub fn apply_preset(v: &mut VideoConfig, id: &str) {
    match id {
        "competitive" => {
            v.resolution = "1080".into();
            v.fps = 60;
            v.codec = VideoCodec::H264;
            v.bitrate_kbps = 20_000;
            v.rate_control = RateControl::Vbr;
            v.speed = EncoderSpeed::Fast;
        }
        "balanced" => {
            v.resolution = "1080".into();
            v.fps = 120;
            v.codec = VideoCodec::H264;
            v.bitrate_kbps = 35_000;
            v.rate_control = RateControl::Vbr;
            v.speed = EncoderSpeed::Balanced;
        }
        "high" => {
            v.resolution = "1440".into();
            v.fps = 60;
            v.codec = VideoCodec::H264;
            v.bitrate_kbps = 50_000;
            v.rate_control = RateControl::Vbr;
            v.speed = EncoderSpeed::Quality;
        }
        "max" => {
            v.resolution = "native".into();
            v.fps = 60;
            v.codec = VideoCodec::Hevc;
            v.bitrate_kbps = 90_000;
            v.rate_control = RateControl::Vbr;
            v.speed = EncoderSpeed::Quality;
        }
        _ => {}
    }
    v.backend = EncoderBackend::Auto;
    v.keyint_sec = KEYINT_SEC;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Settings {
        Settings::defaults(&Paths { exe_dir: ".".into(), data: std::env::temp_dir(), local: std::env::temp_dir(), portable: false })
    }

    #[test]
    fn the_buffer_covers_every_clip_length() {
        let mut s = sample();
        s.hotkeys.extra_replays = vec![ExtraReplayHotkey { key: "F7".into(), seconds: 120 }, ExtraReplayHotkey { key: String::new(), seconds: 900 }];
        assert_eq!((s.clip_seconds(None), s.buffer_seconds(None)), (30, 120), "a hotkey that isn't set needs no buffer");
        s.game_profiles = vec![GameProfile { exe: "game.exe".into(), replay_seconds: Some(300), ..Default::default() }];
        assert_eq!((s.clip_seconds(Some("GAME.exe")), s.buffer_seconds(Some("GAME.exe"))), (300, 300));
        assert_eq!(s.clip_seconds(Some("other.exe")), 30);
        s.autoclip.enabled = true;
        s.autoclip.seconds = 90;
        s.hotkeys.extra_replays.clear();
        assert_eq!(s.buffer_seconds(None), 90);
    }

    #[test]
    fn colours_are_always_valid() {
        let mut s = sample();
        s.appearance.bg = "#12345g".into();
        s.appearance.accent = "red;}".into();
        s.sanitize();
        assert_eq!(s.appearance, Appearance::default());
        s.appearance.bg = "#A1b2C3".into();
        s.sanitize();
        assert_eq!(s.appearance.bg, "#A1b2C3");
    }

    #[test]
    fn extra_clip_lengths_stay_in_range() {
        let mut s = sample();
        s.hotkeys.extra_replays = vec![ExtraReplayHotkey { key: "F7".into(), seconds: 0 }, ExtraReplayHotkey { key: "F6".into(), seconds: 99_999 }];
        s.sanitize();
        assert_eq!(s.hotkeys.extra_replays.iter().map(|e| e.seconds).collect::<Vec<_>>(), [5, 3600]);
    }
    #[test]
    fn partial_settings_merge_with_defaults() {
        let paths = Paths { exe_dir: ".".into(), data: std::env::temp_dir().join("clutch-settings-test"), local: std::env::temp_dir(), portable: false };
        std::fs::create_dir_all(&paths.data).unwrap();
        std::fs::write(paths.settings_file(), r#"{"replay_seconds": 120, "hotkeys": {"save_replay": "F6"}, "unknown_future_key": 5}"#).unwrap();
        let s = Settings::load(&paths);
        assert_eq!(s.replay_seconds, 120);
        assert_eq!(s.hotkeys.save_replay, "F6");
        assert_eq!(s.hotkeys.screenshot, "F10", "unspecified nested fields keep defaults");
        assert_eq!(s.video.fps, 60);
        std::fs::write(paths.settings_file(), r#"{"preset":"custom","video":{"keyint_sec":1.0,"bitrate_kbps":50000}}"#).unwrap();
        let s = Settings::load(&paths);
        assert_eq!((s.video.keyint_sec, s.video.bitrate_kbps), (KEYINT_SEC, 50_000), "older settings get exact clip starts");
    }
}
