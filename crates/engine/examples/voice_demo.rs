//! Runs the "Clear voice" chain over a raw 48 kHz mono f32le file:
//! `voice_demo in.f32 out.f32`. Handy for comparing before/after on real recordings.
use clutch_engine::audio::voice::{VoiceMode, VoiceProcessor};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let x: Vec<f32> = std::fs::read(&a[1]).unwrap().chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
    let t = std::time::Instant::now();
    let y = VoiceProcessor::process_all(VoiceMode::Clear, &x);
    let cpu = t.elapsed().as_secs_f64() / (x.len() as f64 / 48_000.0) * 100.0;
    println!("{:.0}s of audio, {cpu:.2}% of one core", x.len() as f64 / 48_000.0);
    std::fs::write(&a[2], y.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
}
