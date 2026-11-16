//! Timestamp-addressed audio ring.
//!
//! Each source writes samples at absolute positions on the shared 48 kHz timeline (derived
//! from QPC capture timestamps), and the mixer reads contiguous blocks a fixed latency behind
//! "now". Gaps (an app that is silent and delivers no packets) read back as silence, and
//! clock drift is corrected by re-anchoring to the timestamp when it exceeds 20 ms, so audio
//! never slowly drifts out of sync with the video.

use parking_lot::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

const RESYNC_FRAMES: i64 = 960; // 20 ms

struct Inner {
    data: Vec<f32>,
    cap: i64,
    write_next: Option<i64>,
    read_pos: i64,
}

pub struct Ring {
    inner: Mutex<Inner>,
    peak: AtomicU32,
}

impl Ring {
    pub fn new(cap_frames: usize, start_pos: i64) -> Self {
        Self {
            inner: Mutex::new(Inner { data: vec![0.0; cap_frames * 2], cap: cap_frames as i64, write_next: None, read_pos: start_pos }),
            peak: AtomicU32::new(0),
        }
    }

    /// Writes interleaved stereo samples whose first frame was captured at `pos`.
    /// `samples` empty + `frames > 0` means `frames` of silence.
    pub fn write(&self, pos: i64, samples: &[f32], frames: usize) {
        let mut g = self.inner.lock();
        let start = match g.write_next {
            Some(p) if (pos - p).abs() < RESYNC_FRAMES => p,
            _ => pos,
        };
        let cap = g.cap;
        let read_pos = g.read_pos;
        for i in 0..frames as i64 {
            let abs = start + i;
            if abs < read_pos {
                continue; // too late, already mixed
            }
            if abs >= read_pos + cap {
                break; // mixer stalled; drop rather than overwrite unread audio
            }
            let idx = (abs.rem_euclid(cap) * 2) as usize;
            if samples.is_empty() {
                g.data[idx] = 0.0;
                g.data[idx + 1] = 0.0;
            } else {
                g.data[idx] = samples[2 * i as usize];
                g.data[idx + 1] = samples[2 * i as usize + 1];
            }
        }
        g.write_next = Some(start + frames as i64);
    }

    /// Forget the continuity anchor (e.g. after the source reconnects).
    pub fn reset_anchor(&self) {
        self.inner.lock().write_next = None;
    }

    /// Reads `frames` frames starting at `start` into `out` (interleaved) and clears them.
    pub fn read(&self, start: i64, frames: usize, out: &mut [f32]) {
        let mut g = self.inner.lock();
        let cap = g.cap;
        // Clear anything skipped so it cannot reappear one lap later.
        if start > g.read_pos {
            let gap = (start - g.read_pos).min(cap);
            for i in 0..gap {
                let idx = ((g.read_pos + i).rem_euclid(cap) * 2) as usize;
                g.data[idx] = 0.0;
                g.data[idx + 1] = 0.0;
            }
        }
        for i in 0..frames as i64 {
            let idx = ((start + i).rem_euclid(cap) * 2) as usize;
            out[2 * i as usize] = g.data[idx];
            out[2 * i as usize + 1] = g.data[idx + 1];
            g.data[idx] = 0.0;
            g.data[idx + 1] = 0.0;
        }
        g.read_pos = start + frames as i64;
    }

    pub fn set_peak(&self, v: f32) {
        // Simple decay so the UI meter falls smoothly.
        let old = f32::from_bits(self.peak.load(Ordering::Relaxed));
        let nv = v.max(old * 0.85);
        self.peak.store(nv.to_bits(), Ordering::Relaxed);
    }

    pub fn peak(&self) -> f32 {
        f32::from_bits(self.peak.load(Ordering::Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaps_are_silent_and_positions_align() {
        let r = Ring::new(4800, 0);
        let s = vec![0.5f32; 960 * 2];
        r.write(960, &s, 960); // 20ms..40ms
        let mut out = vec![1.0f32; 1920 * 2];
        r.read(0, 1920, &mut out);
        assert!(out[..960 * 2].iter().all(|&v| v == 0.0));
        assert!(out[960 * 2..].iter().all(|&v| v == 0.5));
    }

    #[test]
    fn jitter_is_absorbed_but_large_jumps_resync() {
        let r = Ring::new(48000, 0);
        let s = vec![0.25f32; 480 * 2];
        r.write(0, &s, 480);
        r.write(490, &s, 480); // 10 frames of jitter: continues at 480
        let mut out = vec![0.0; 960 * 2];
        r.read(0, 960, &mut out);
        assert!(out.iter().all(|&v| v == 0.25));
        r.write(5000, &s, 480); // big jump: re-anchor
        let mut out = vec![0.0; 5480 * 2 - 960 * 2];
        r.read(960, 5480 - 960, &mut out);
        let at = (5000 - 960) * 2;
        assert_eq!(out[at], 0.25);
        assert_eq!(out[at - 2], 0.0);
    }

    #[test]
    fn late_writes_are_dropped() {
        let r = Ring::new(4800, 1000);
        r.write(0, &vec![1.0; 200], 100);
        let mut out = vec![9.0; 200];
        r.read(1000, 100, &mut out);
        assert!(out.iter().all(|&v| v == 0.0));
    }
}
