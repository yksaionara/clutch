//! Hardware test harness: records the primary monitor (plus audio) for a few seconds,
//! saves an instant replay and optionally a session file, and prints pipeline statistics.
//!
//!   cargo run -p clutch-engine --example probe --release -- [seconds] [fps] [res] [codec]

use clutch_engine::*;
use std::time::{Duration, Instant};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let secs: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(12);
    let fps: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(60);
    let res = args.get(3).cloned().unwrap_or_else(|| "1080".into());
    let codec = match args.get(4).map(|s| s.as_str()) {
        Some("hevc") => VideoCodec::Hevc,
        Some("av1") => VideoCodec::Av1,
        _ => VideoCodec::H264,
    };
    let out_dir = std::env::temp_dir().join("clutch-probe");
    std::fs::create_dir_all(&out_dir)?;

    println!("monitors: {:#?}", targets::list_monitors());
    println!("mics: {:?}", audio::wasapi::list_microphones());
    println!("audio apps: {:?}", audio::sessions::list_audio_apps());
    let mon = targets::resolve_monitor(None).expect("monitor");
    let mut audio = AudioConfig::default();
    audio.sources = vec![
        AudioSourceSpec { id: "sys".into(), name: "Desktop".into(), kind: AudioSourceKind::System, track: 0, ..Default::default() },
        AudioSourceSpec { id: "mic".into(), name: "Mic".into(), kind: AudioSourceKind::Microphone { device_id: None }, track: 2, ..Default::default() },
    ];
    let settings = RecorderSettings {
        target: Target::Monitor { handle: mon.handle, name: mon.name.clone() },
        video: VideoConfig { fps, resolution: res, codec, ..Default::default() },
        audio,
        replay_enabled: true,
        replay_seconds: 30,
        buffer_dir: Some(out_dir.join("buffer")),
        game_exe: None,
    };
    let t0 = Instant::now();
    let rec = Recorder::start(settings)?;
    println!("started in {:?}: {:#?}", t0.elapsed(), rec.info());
    std::thread::sleep(Duration::from_secs(2));
    let session = out_dir.join("session.mp4");
    rec.start_file(&session)?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_secs(2));
        let s = rec.stats();
        println!(
            "t={:>4.1}s enc={} drop={} rep={} cap={} buf={:.1}s/{}KB rec={:.1}s mem={}MB audio={:?}",
            start.elapsed().as_secs_f32(),
            s.frames_encoded,
            s.frames_dropped,
            s.frames_repeated,
            s.frames_captured,
            s.buffer_secs,
            s.buffer_bytes / 1024,
            s.recording_secs,
            mem_mb(),
            s.audio.iter().map(|a| format!("{}:{}:{:.2}", a.id, a.state, a.peak)).collect::<Vec<_>>()
        );
    }
    let t = Instant::now();
    let clip = rec.save_replay(10, &out_dir.join("replay.mp4"))?;
    println!("replay saved in {:?}: {:?}", t.elapsed(), clip);
    let file = rec.stop_file()?;
    println!("session saved: {:?}", file);
    rec.screenshot(&out_dir.join("shot.png")).map(|r| println!("screenshot {r:?}"))?;
    let s = rec.stats();
    println!("final: {:?}", (s.frames_encoded, s.frames_dropped, s.last_error));
    drop(rec);
    println!("stopped; mem={}MB", mem_mb());
    Ok(())
}

fn mem_mb() -> u64 {
    use windows::Win32::System::ProcessStatus::*;
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS::default();
    unsafe {
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut c, std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32);
    }
    (c.WorkingSetSize / (1024 * 1024)) as u64
}
