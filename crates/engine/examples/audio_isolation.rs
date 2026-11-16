//! Verifies per-application audio isolation on real hardware.
//!
//! While scripts/verify-audio-isolation.ps1 plays a 440 Hz tone from `tone_a.exe` and a
//! 1000 Hz tone from `tone_b.exe` (copies of ffplay), this records with only tone_a selected on track "Game" and System (everything) on
//! track "Other", saves a replay, and writes it to the path given as the first argument.
//! The analysis is done by scripts/verify-audio-isolation.ps1 using ffmpeg filters.

use clutch_engine::*;
use std::time::Duration;

fn main() -> anyhow::Result<()> {
    let out = std::path::PathBuf::from(std::env::args().nth(1).expect("output path"));
    // The tone players are started by the script (not by us) so they are not in our own
    // process tree, which "all desktop audio" deliberately excludes.
    std::thread::sleep(Duration::from_millis(300));

    let mon = targets::resolve_monitor(None).expect("monitor");
    let audio = AudioConfig {
        sources: vec![
            AudioSourceSpec { id: "a".into(), name: "Tone A".into(), kind: AudioSourceKind::App { exe: "tone_a.exe".into() }, track: 0, ..Default::default() },
            AudioSourceSpec { id: "sys".into(), name: "Everything".into(), kind: AudioSourceKind::System, track: 3, muted: false, ..Default::default() },
        ],
        ..Default::default()
    };
    let rec = Recorder::start(RecorderSettings {
        target: Target::Monitor { handle: mon.handle, name: mon.name },
        video: VideoConfig { fps: 30, resolution: "720".into(), ..Default::default() },
        audio,
        replay_enabled: true,
        replay_seconds: 30,
        buffer_dir: None,
        game_exe: None,
    })?;
    std::thread::sleep(Duration::from_secs(6));
    for s in rec.stats().audio {
        println!("source {} state={} pid={:?} detail={} peak={:.3}", s.id, s.state, s.pid, s.detail, s.peak);
    }
    let saved = rec.save_replay(5, &out)?;
    println!("saved {:?}", saved);
    drop(rec);
    Ok(())
}
