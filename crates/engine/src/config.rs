//! Recording configuration types shared between the engine and the service.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum VideoCodec {
    #[default]
    H264,
    Hevc,
    Av1,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum EncoderBackend {
    #[default]
    Auto,
    Nvenc,
    Amf,
    Qsv,
    Mf,
    Software,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum RateControl {
    #[default]
    Vbr,
    Cbr,
    Cqp,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum EncoderSpeed {
    Fastest,
    Fast,
    #[default]
    Balanced,
    Quality,
    Best,
}

impl EncoderSpeed {
    /// The next preset that is easier on the encoder.
    pub fn lighter(self) -> Option<Self> {
        match self {
            Self::Best => Some(Self::Quality),
            Self::Quality => Some(Self::Balanced),
            Self::Balanced => Some(Self::Fast),
            Self::Fast => Some(Self::Fastest),
            Self::Fastest => None,
        }
    }
}

/// Clips can only start at a keyframe, so this is how far a clip's start can be off.
pub const KEYINT_SEC: f32 = 0.4;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct VideoConfig {
    pub codec: VideoCodec,
    pub backend: EncoderBackend,
    pub fps: u32,
    /// "native", "720", "1080", "1440", "2160" or "WIDTHxHEIGHT".
    pub resolution: String,
    pub bitrate_kbps: u32,
    pub rate_control: RateControl,
    /// Constant quality value used with `Cqp` (lower = better, ~18-28 typical).
    pub cq: u32,
    pub speed: EncoderSpeed,
    pub keyint_sec: f32,
    pub cursor: bool,
}

impl Default for VideoConfig {
    fn default() -> Self {
        Self {
            codec: VideoCodec::H264,
            backend: EncoderBackend::Auto,
            fps: 60,
            resolution: "1080".into(),
            bitrate_kbps: 20_000,
            rate_control: RateControl::Vbr,
            cq: 23,
            speed: EncoderSpeed::Balanced,
            keyint_sec: KEYINT_SEC,
            cursor: true,
        }
    }
}

fn even(v: u32) -> u32 {
    (v.max(2)) & !1
}

/// Computes the encoded output size for a capture source. Never upscales.
pub fn output_size(src_w: u32, src_h: u32, resolution: &str) -> (u32, u32) {
    let r = resolution.trim().to_ascii_lowercase();
    if let Some((w, h)) = r.split_once('x') {
        if let (Ok(w), Ok(h)) = (w.trim().parse::<u32>(), h.trim().parse::<u32>()) {
            return (even(w.min(8192)), even(h.min(8192)));
        }
    }
    let target: u32 = match r.trim_end_matches('p') {
        "720" => 720,
        "1080" => 1080,
        "1440" => 1440,
        "2160" | "4k" => 2160,
        _ => 0,
    };
    let short = src_w.min(src_h);
    if target == 0 || target >= short {
        return (even(src_w), even(src_h));
    }
    let scale = target as f64 / short as f64;
    (even((src_w as f64 * scale).round() as u32), even((src_h as f64 * scale).round() as u32))
}

fn reduce(mut n: u64, mut d: u64) -> (u32, u32) {
    let (mut a, mut b) = (n, d);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    n /= a.max(1);
    d /= a.max(1);
    // H.264/HEVC store each side of the ratio in 16 bits.
    while n > 65_535 || d > 65_535 {
        n = n.div_ceil(2);
        d = d.div_ceil(2);
    }
    if n == 0 || d == 0 {
        return (1, 1);
    }
    (n as u32, d as u32)
}

/// Shape (width:height) of one pixel when a `mode` sized picture is stretched over a panel of
/// `native` size. Differences under 1% (1366x768 on 1920x1080) count as square.
pub fn pixel_aspect(mode: (u32, u32), native: (u32, u32)) -> (u32, u32) {
    let n = native.0 as u64 * mode.1 as u64;
    let d = native.1 as u64 * mode.0 as u64;
    if n == 0 || d == 0 || (n as f64 / d as f64 - 1.0).abs() < 0.01 {
        return (1, 1);
    }
    reduce(n, d)
}

/// Pixel shape to store in the video so players show an `out` sized recording of a `src` sized
/// source, whose own pixels are `par` shaped, exactly like the monitor does.
pub fn output_aspect(src: (u32, u32), out: (u32, u32), par: (u32, u32), resolution: &str) -> (u32, u32) {
    if par.0 == par.1 || resolution.to_ascii_lowercase().contains('x') {
        return (1, 1);
    }
    reduce(par.0 as u64 * src.0 as u64 * out.1 as u64, par.1 as u64 * src.1 as u64 * out.0 as u64)
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AudioSourceKind {
    /// Everything the PC plays (except Clutch itself).
    System,
    /// Everything except one application's process tree.
    SystemExcept { exe: String },
    /// One application (all processes with this executable name, including child processes).
    App { exe: String },
    /// Whatever game Clutch currently detects.
    Game,
    /// A capture device. `None` = automatic: the Windows default, never a webcam or virtual mic
    /// (see `wasapi::resolve_microphone`). A set device is preferred whenever it's connected.
    Microphone { device_id: Option<String> },
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct AudioSourceSpec {
    pub id: String,
    pub name: String,
    pub kind: AudioSourceKind,
    pub enabled: bool,
    /// Index into `AudioConfig::tracks`.
    pub track: usize,
    pub volume: f32,
    pub muted: bool,
    pub noise_suppression: bool,
    /// Microphones: noise removal, tone, levelling and limiting (see `audio::voice`).
    pub enhance: bool,
}

impl Default for AudioSourceSpec {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            kind: AudioSourceKind::System,
            enabled: true,
            track: 0,
            volume: 1.0,
            muted: false,
            noise_suppression: false,
            enhance: true,
        }
    }
}

/// Which sources the "Audio Processes" setting lets through (microphones are always honoured).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum AudioMode {
    /// The game plus the app sources that are switched on (Discord, Spotify, ...).
    #[default]
    Apps,
    /// Only the detected game.
    Game,
    /// Everything the PC plays (optionally minus one app).
    All,
    /// Every enabled source exactly as configured.
    Custom,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct AudioConfig {
    pub mode: AudioMode,
    pub sources: Vec<AudioSourceSpec>,
    pub tracks: Vec<String>,
    /// Store each track as its own audio stream (in addition to the mixed stream).
    pub separate_tracks: bool,
    pub bitrate_kbps: u32,
    pub push_to_talk: bool,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            mode: AudioMode::Apps,
            sources: vec![
                AudioSourceSpec { id: "game".into(), name: "Game".into(), kind: AudioSourceKind::Game, track: 0, ..Default::default() },
                AudioSourceSpec {
                    id: "discord".into(),
                    name: "Discord".into(),
                    kind: AudioSourceKind::App { exe: "Discord.exe".into() },
                    track: 1,
                    ..Default::default()
                },
                AudioSourceSpec {
                    id: "mic".into(),
                    name: "Microphone".into(),
                    kind: AudioSourceKind::Microphone { device_id: None },
                    track: 2,
                    ..Default::default()
                },
            ],
            tracks: vec!["Game".into(), "Voice chat".into(), "Microphone".into(), "Other".into()],
            separate_tracks: true,
            bitrate_kbps: 192,
            push_to_talk: false,
        }
    }
}

impl AudioConfig {
    /// The config the recorder should run: sources switched on/off according to `mode`.
    pub fn effective(&self) -> AudioConfig {
        let mut c = self.clone();
        let is_system = |k: &AudioSourceKind| matches!(k, AudioSourceKind::System | AudioSourceKind::SystemExcept { .. });
        match self.mode {
            AudioMode::Custom => {}
            AudioMode::Apps => c.sources.iter_mut().filter(|s| is_system(&s.kind)).for_each(|s| s.enabled = false),
            AudioMode::Game | AudioMode::All => {
                let all = self.mode == AudioMode::All;
                for s in c.sources.iter_mut() {
                    match s.kind {
                        AudioSourceKind::Microphone { .. } => {}
                        ref k if is_system(k) => s.enabled = all && s.enabled,
                        AudioSourceKind::Game => s.enabled = !all,
                        _ => s.enabled = false,
                    }
                }
                let want_system = all && !c.sources.iter().any(|s| s.enabled && is_system(&s.kind));
                let want_game = !all && !c.sources.iter().any(|s| s.enabled && s.kind == AudioSourceKind::Game);
                if want_system {
                    c.sources.push(AudioSourceSpec { id: "pc-audio".into(), name: "PC audio".into(), kind: AudioSourceKind::System, track: 0, ..Default::default() });
                }
                if want_game {
                    c.sources.push(AudioSourceSpec { id: "game".into(), name: "Game".into(), kind: AudioSourceKind::Game, track: 0, ..Default::default() });
                }
            }
        }
        c
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ReplayConfig {
    pub enabled: bool,
    pub seconds: u32,
    pub in_memory: bool,
    pub dir: std::path::PathBuf,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn audio_modes_filter_sources() {
        let mut a = AudioConfig::default();
        a.sources.push(AudioSourceSpec { id: "pc".into(), kind: AudioSourceKind::System, ..Default::default() });
        let on = |c: &AudioConfig| c.sources.iter().filter(|s| s.enabled).map(|s| s.id.clone()).collect::<Vec<_>>();
        assert_eq!(on(&a.effective()), ["game", "discord", "mic"]);
        a.mode = AudioMode::Game;
        assert_eq!(on(&a.effective()), ["game", "mic"]);
        a.mode = AudioMode::All;
        assert_eq!(on(&a.effective()), ["mic", "pc"]);
        a.sources.retain(|s| s.id != "pc");
        assert_eq!(on(&a.effective()), ["mic", "pc-audio"], "All synthesises a PC audio source");
    }

    #[test]
    fn output_sizes() {
        assert_eq!(output_size(2560, 1440, "1080"), (1920, 1080));
        assert_eq!(output_size(1920, 1080, "1440"), (1920, 1080));
        assert_eq!(output_size(1080, 1920, "720"), (720, 1280));
        assert_eq!(output_size(2560, 1440, "native"), (2560, 1440));
        assert_eq!(output_size(1921, 1081, "native"), (1920, 1080));
        assert_eq!(output_size(3440, 1440, "1080"), (2580, 1080));
        assert_eq!(output_size(2560, 1440, "1280x720"), (1280, 720));
    }

    #[test]
    fn stretched_resolution_keeps_its_size_and_plays_back_at_the_monitor_shape() {
        // 1568x1080 stretched over a 2560x1440 panel.
        let par = pixel_aspect((1568, 1080), (2560, 1440));
        assert_eq!(par, (60, 49));
        assert_eq!(output_size(1568, 1080, "1080"), (1568, 1080));
        assert_eq!(output_aspect((1568, 1080), (1568, 1080), par, "1080"), (60, 49));
        // Scaled down, the picture still has to come out 16:9.
        let (w, h) = output_size(1568, 1080, "720");
        let (n, d) = output_aspect((1568, 1080), (w, h), par, "720");
        assert!((w as f64 * n as f64 / d as f64 / h as f64 - 16.0 / 9.0).abs() < 0.001);
    }

    #[test]
    fn normal_resolutions_keep_square_pixels() {
        assert_eq!(pixel_aspect((2560, 1440), (2560, 1440)), (1, 1));
        assert_eq!(pixel_aspect((1920, 1080), (2560, 1440)), (1, 1));
        assert_eq!(pixel_aspect((1366, 768), (1920, 1080)), (1, 1), "almost 16:9 is not a stretch");
        assert_eq!(output_aspect((3440, 1440), (2580, 1080), (1, 1), "1080"), (1, 1));
        // A fixed output size is always square pixels.
        assert_eq!(output_aspect((1568, 1080), (1920, 1080), (60, 49), "1920x1080"), (1, 1));
    }
}
