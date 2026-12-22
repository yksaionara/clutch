//! Clip-saved feedback: a tiny click-through overlay toast and short synthesized sounds.
//!
//! The overlay is a layered, transparent, no-activate window that exists for ~2 seconds and
//! then is destroyed (no permanent overlay, nothing injected into the game). It is skipped in
//! Competitive Performance Mode, where only the sound plays. Sounds are played by Clutch's own
//! process, which "all desktop audio" capture excludes, so they never end up in clips.

use crate::app::App;
use crate::sounds;
use parking_lot::Mutex;
use windows::core::PCWSTR;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FLAGS, SND_MEMORY, SND_NODEFAULT};

#[derive(Clone, Copy, Debug)]
pub enum Tone {
    Saved,
    Start,
    Stop,
    Error,
    Mark,
}

/// The rendered sound that was played last. PlaySound reads it while playing, so it is only
/// replaced after playback is stopped.
static CURRENT: Mutex<Option<(String, Vec<u8>)>> = Mutex::new(None);

fn play_rendered(key: String, render: impl FnOnce() -> Vec<u8>) {
    let mut cur = CURRENT.lock();
    unsafe {
        if cur.as_ref().is_none_or(|(k, _)| *k != key) {
            let _ = PlaySoundW(PCWSTR::null(), None, SND_FLAGS(0));
            *cur = Some((key, render()));
        }
        if let Some((_, wav)) = cur.as_ref() {
            let _ = PlaySoundW(PCWSTR(wav.as_ptr() as *const u16), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
        }
    }
}

pub fn play_clip_sound(id: &str, volume: f32) {
    play_rendered(format!("{id}@{volume:.2}"), || sounds::clip_sound(id, volume));
}

pub fn play(app: &App, t: Tone) {
    let (id, volume) = {
        let s = app.settings.read();
        if !s.notify_sound {
            return;
        }
        (s.clip_sound.clone(), s.sound_volume)
    };
    let notes: &[(f32, f32)] = match t {
        Tone::Saved => return play_clip_sound(&id, volume),
        Tone::Start => &[(659.26, 0.0), (987.77, 0.09)],
        Tone::Stop => &[(987.77, 0.0), (659.26, 0.09)],
        Tone::Error => &[(329.63, 0.0), (261.63, 0.13)],
        Tone::Mark => &[(1174.66, 0.0)],
    };
    play_rendered(format!("{t:?}@{volume:.2}"), || sounds::notes(notes, volume));
}

pub struct Toast {
    pub title: String,
    pub subtitle: String,
    pub accent: u32,
}

fn show(app: &App, title: &str, subtitle: &str, accent: u32, tone: Option<Tone>) {
    if let Some(t) = tone {
        play(app, t);
    }
    let s = app.settings.read();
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

/// Shown when the file is written. The sound already played when the hotkey was pressed.
pub fn clip_saved(app: &App, title: &str, game: &str) {
    show(app, title, game, 0xFFB239, None);
}

pub fn recording(app: &App, started: bool) {
    if started {
        show(app, "Recording started", "Press the record hotkey again to stop", 0xFF3B5C, Some(Tone::Start));
    } else {
        show(app, "Recording saved", "Find it in your library", 0x22C55E, Some(Tone::Stop));
    }
}

pub fn bookmark(app: &App) {
    show(app, "Bookmark added", "", 0x06B6D4, Some(Tone::Mark));
}

pub fn error(app: &App, msg: &str) {
    log::warn!("notify: {msg}");
    show(app, "Clutch", msg, 0xF59E0B, Some(Tone::Error));
}
