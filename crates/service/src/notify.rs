//! Clip-saved feedback: a tiny click-through overlay toast and short synthesized sounds.
//!
//! The overlay is a layered, transparent, no-activate window that exists for ~2 seconds and
//! then is destroyed (no permanent overlay, nothing injected into the game). It is skipped in
//! Competitive Performance Mode, where only the sound plays. Sounds are played by Clutch's own
//! process, which "all desktop audio" capture excludes, so they never end up in clips.

use crate::app::App;
use std::sync::OnceLock;
use windows::core::PCWSTR;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

#[derive(Clone, Copy)]
pub enum Tone {
    Saved,
    Start,
    Stop,
    Error,
    Mark,
}

fn synth(notes: &[(f32, f32)], volume: f32) -> Vec<u8> {
    let sr = 44_100u32;
    let mut samples: Vec<i16> = Vec::new();
    for &(freq, dur) in notes {
        let n = (sr as f32 * dur) as usize;
        for i in 0..n {
            let t = i as f32 / sr as f32;
            let attack = (t / 0.006).min(1.0);
            let release = ((dur - t) / 0.04).clamp(0.0, 1.0);
            let env = attack * release;
            let v = (2.0 * std::f32::consts::PI * freq * t).sin() * 0.8 + (4.0 * std::f32::consts::PI * freq * t).sin() * 0.2;
            samples.push((v * env * volume * 32767.0) as i16);
        }
    }
    let data_len = (samples.len() * 2) as u32;
    let mut w = Vec::with_capacity(44 + data_len as usize);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data_len).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&sr.to_le_bytes());
    w.extend_from_slice(&(sr * 2).to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        w.extend_from_slice(&s.to_le_bytes());
    }
    w
}

fn sound_data(t: Tone) -> &'static [u8] {
    static SAVED: OnceLock<Vec<u8>> = OnceLock::new();
    static START: OnceLock<Vec<u8>> = OnceLock::new();
    static STOP: OnceLock<Vec<u8>> = OnceLock::new();
    static ERROR: OnceLock<Vec<u8>> = OnceLock::new();
    static MARK: OnceLock<Vec<u8>> = OnceLock::new();
    match t {
        Tone::Saved => SAVED.get_or_init(|| synth(&[(880.0, 0.07), (1318.5, 0.11)], 0.22)),
        Tone::Start => START.get_or_init(|| synth(&[(660.0, 0.08), (990.0, 0.08)], 0.2)),
        Tone::Stop => STOP.get_or_init(|| synth(&[(990.0, 0.08), (660.0, 0.1)], 0.2)),
        Tone::Error => ERROR.get_or_init(|| synth(&[(330.0, 0.12), (262.0, 0.16)], 0.2)),
        Tone::Mark => MARK.get_or_init(|| synth(&[(1174.7, 0.06)], 0.18)),
    }
}

pub fn play(t: Tone) {
    let data = sound_data(t);
    unsafe {
        let _ = PlaySoundW(PCWSTR(data.as_ptr() as *const u16), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

pub struct Toast {
    pub title: String,
    pub subtitle: String,
    pub accent: u32,
}

fn show(app: &App, title: &str, subtitle: &str, accent: u32, tone: Tone) {
    let s = app.settings.read();
    if s.notify_sound {
        play(tone);
    }
    let overlay = s.notify_overlay && !s.competitive_mode;
    let toast = s.notify_toast;
    drop(s);
    if overlay {
        crate::winmain::show_toast(app, Toast { title: title.into(), subtitle: subtitle.into(), accent });
    }
    if toast {
        crate::winmain::balloon(app, title, subtitle);
    }
}

pub fn clip_saved(app: &App, title: &str, game: &str) {
    show(app, title, game, 0x7C3AED, Tone::Saved);
}

pub fn recording(app: &App, started: bool) {
    if started {
        show(app, "Recording started", "Press the record hotkey again to stop", 0xFF3B5C, Tone::Start);
    } else {
        show(app, "Recording saved", "Find it in your library", 0x22C55E, Tone::Stop);
    }
}

pub fn bookmark(app: &App) {
    show(app, "Bookmark added", "", 0x06B6D4, Tone::Mark);
}

pub fn error(app: &App, msg: &str) {
    log::warn!("notify: {msg}");
    show(app, "Clutch", msg, 0xF59E0B, Tone::Error);
}
