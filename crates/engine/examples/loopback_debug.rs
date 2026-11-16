//! Prints raw packet statistics from the process-loopback modes, for diagnosing capture.
use clutch_engine::audio::wasapi::*;
fn main() -> anyhow::Result<()> {
    com_init();
    let pid: u32 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(std::process::id());
    let exclude = std::env::args().nth(2).map(|s| s == "exclude").unwrap_or(true);
    println!("pid={pid} exclude={exclude} build={}", clutch_engine::os_build());
    let mut cap = Capture::open(&Endpoint::Process { pid, exclude })?;
    let t = std::time::Instant::now();
    let (mut packets, mut frames, mut silent, mut peak, mut ts) = (0, 0, 0, 0f32, 0);
    while t.elapsed().as_secs() < 3 {
        cap.read(100, |c| {
            packets += 1;
            frames += c.frames;
            if c.silent { silent += 1; }
            if c.qpc.is_some() { ts += 1; }
            for v in c.samples { peak = peak.max(v.abs()); }
        })?;
    }
    println!("packets={packets} frames={frames} silent_packets={silent} with_timestamp={ts} peak={peak:.4}");
    Ok(())
}
