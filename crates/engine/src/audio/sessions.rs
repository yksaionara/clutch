//! Lists applications that currently have audio sessions, with live peak meters.
//! Used by the audio-source picker in the UI. Only runs when the UI asks for it.

use super::wasapi::{self, Capture, Endpoint};
use crate::procs;
use serde::Serialize;
use windows::core::Interface;
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

#[derive(Clone, Debug, Serialize)]
pub struct AudioApp {
    pub exe: String,
    pub name: String,
    pub pids: Vec<u32>,
    pub active: bool,
    pub peak: f32,
}

fn pretty_name(exe: &str) -> String {
    let base = exe.trim_end_matches(".exe").trim_end_matches(".EXE");
    match base.to_ascii_lowercase().as_str() {
        "discord" | "discordptb" | "discordcanary" => "Discord".into(),
        "spotify" => "Spotify".into(),
        "chrome" => "Google Chrome".into(),
        "msedge" => "Microsoft Edge".into(),
        "firefox" => "Firefox".into(),
        "valorant-win64-shipping" => "VALORANT".into(),
        "cs2" => "Counter-Strike 2".into(),
        "robloxplayerbeta" => "Roblox".into(),
        _ => {
            let mut c = base.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => exe.to_string(),
            }
        }
    }
}

pub fn list_audio_apps() -> Vec<AudioApp> {
    wasapi::com_init();
    let procs = procs::snapshot();
    let mut apps: Vec<AudioApp> = Vec::new();
    unsafe {
        let Ok(en): windows::core::Result<IMMDeviceEnumerator> = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) else {
            return apps;
        };
        let Ok(devices) = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else { return apps };
        let n = devices.GetCount().unwrap_or(0);
        for d in 0..n {
            let Ok(dev) = devices.Item(d) else { continue };
            let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
            let Ok(sessions) = mgr.GetSessionEnumerator() else { continue };
            let count = sessions.GetCount().unwrap_or(0);
            for i in 0..count {
                let Ok(ctl) = sessions.GetSession(i) else { continue };
                let Ok(ctl2) = ctl.cast::<IAudioSessionControl2>() else { continue };
                if ctl2.IsSystemSoundsSession().0 == 0 {
                    continue; // S_OK means "is system sounds"
                }
                let Ok(pid) = ctl2.GetProcessId() else { continue };
                if pid == 0 || pid == std::process::id() {
                    continue;
                }
                // Attribute child processes (browser/Discord helpers) to the top-level app.
                let mut root = pid;
                let mut exe = procs::exe_of(pid, &procs).unwrap_or_default();
                for _ in 0..8 {
                    let parent = procs.iter().find(|p| p.pid == root).map(|p| p.parent).unwrap_or(0);
                    match procs::exe_of(parent, &procs) {
                        Some(pe) if pe.eq_ignore_ascii_case(&exe) => root = parent,
                        _ => break,
                    }
                }
                if exe.is_empty() {
                    continue;
                }
                let state = ctl.GetState().unwrap_or(AudioSessionStateInactive);
                let peak = ctl.cast::<IAudioMeterInformation>().ok().and_then(|m| m.GetPeakValue().ok()).unwrap_or(0.0);
                let _ = root;
                match apps.iter_mut().find(|a| a.exe.eq_ignore_ascii_case(&exe)) {
                    Some(a) => {
                        if !a.pids.contains(&pid) {
                            a.pids.push(pid);
                        }
                        a.active |= state == AudioSessionStateActive;
                        a.peak = a.peak.max(peak);
                    }
                    None => {
                        apps.push(AudioApp {
                            name: pretty_name(&exe),
                            exe: std::mem::take(&mut exe),
                            pids: vec![pid],
                            active: state == AudioSessionStateActive,
                            peak,
                        });
                    }
                }
            }
        }
    }
    apps.sort_by(|a, b| b.active.cmp(&a.active).then(a.name.cmp(&b.name)));
    apps
}

/// Live input level for the microphone test in settings.
pub struct MicProbe {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub level: std::sync::Arc<std::sync::atomic::AtomicU32>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl MicProbe {
    pub fn start(device: Option<String>) -> Self {
        use std::sync::atomic::*;
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let level = std::sync::Arc::new(AtomicU32::new(0));
        let (s, l) = (stop.clone(), level.clone());
        let thread = std::thread::spawn(move || {
            wasapi::com_init();
            let Ok(mut cap) = Capture::open(&Endpoint::Microphone { id: device }) else { return };
            while !s.load(Ordering::Relaxed) {
                let mut peak = 0f32;
                if cap.read(50, |c| {
                    for v in c.samples {
                        peak = peak.max(v.abs());
                    }
                })
                .is_err()
                {
                    break;
                }
                let old = f32::from_bits(l.load(Ordering::Relaxed));
                l.store(peak.max(old * 0.8).to_bits(), Ordering::Relaxed);
            }
        });
        Self { stop, level, thread: Some(thread) }
    }

    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(std::sync::atomic::Ordering::Relaxed))
    }
}

impl Drop for MicProbe {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
