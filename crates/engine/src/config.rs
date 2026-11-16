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
            keyint_sec: 1.0,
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
    /// A capture device. `None` = Windows default communications/console microphone.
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
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct AudioConfig {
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
    fn output_sizes() {
        assert_eq!(output_size(2560, 1440, "1080"), (1920, 1080));
        assert_eq!(output_size(1920, 1080, "1440"), (1920, 1080));
        assert_eq!(output_size(1080, 1920, "720"), (720, 1280));
        assert_eq!(output_size(2560, 1440, "native"), (2560, 1440));
        assert_eq!(output_size(1921, 1081, "native"), (1920, 1080));
        assert_eq!(output_size(3440, 1440, "1080"), (2580, 1080));
        assert_eq!(output_size(2560, 1440, "1280x720"), (1280, 720));
    }
}
