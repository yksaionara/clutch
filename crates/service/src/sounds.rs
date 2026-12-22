//! Clutch's own sounds, synthesised in code (nothing is sampled from anywhere).
//!
//! Each clip sound is a handful of decaying partials plus a small stereo room, the way small
//! struck objects (glass, wood, a bubble) really ring. That is what makes a notification
//! sound "nice" rather than like a computer beep.

use serde::Serialize;
use std::f32::consts::TAU;

const SR: usize = 48_000;

#[derive(Serialize, Clone, Copy, Debug)]
pub struct ClipSound {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
}

pub const CLIP_SOUNDS: &[ClipSound] = &[
    ClipSound { id: "crystal", name: "Crystal", description: "Two bright glass notes" },
    ClipSound { id: "bubble", name: "Bubble", description: "A soft, round double pop" },
    ClipSound { id: "marimba", name: "Marimba", description: "Warm wooden notes going up" },
    ClipSound { id: "snap", name: "Snap", description: "A crisp shutter with a light ping" },
    ClipSound { id: "glow", name: "Glow", description: "A smooth, airy chord" },
];

pub const DEFAULT_CLIP_SOUND: &str = "crystal";

/// Stereo mix buffer.
struct Mix {
    l: Vec<f32>,
    r: Vec<f32>,
}

impl Mix {
    fn new(secs: f32) -> Self {
        let n = (secs * SR as f32) as usize;
        Self { l: vec![0.0; n], r: vec![0.0; n] }
    }

    fn add(&mut self, at: f32, pan: f32, f: impl Fn(f32) -> f32) {
        let start = (at * SR as f32) as usize;
        let (gl, gr) = (((1.0 - pan) * 0.5).sqrt(), ((1.0 + pan) * 0.5).sqrt());
        for i in start..self.l.len() {
            let v = f((i - start) as f32 / SR as f32);
            self.l[i] += v * gl;
            self.r[i] += v * gr;
        }
    }

    /// A struck note: partials given as (frequency ratio, level, decay seconds).
    fn strike(&mut self, at: f32, freq: f32, gain: f32, pan: f32, attack: f32, partials: &[(f32, f32, f32)]) {
        for (k, &(ratio, level, decay)) in partials.iter().enumerate() {
            let f = freq * ratio;
            if f > 18_000.0 {
                continue;
            }
            // Spread the overtones slightly so the note has width.
            let p = (pan + if k % 2 == 0 { 0.12 } else { -0.12 } * k.min(3) as f32).clamp(-1.0, 1.0);
            self.add(at, p, |t| (TAU * f * t).sin() * (t / attack).min(1.0) * (-t / decay).exp() * level * gain);
        }
    }

    /// Filtered noise burst (clicks and breath).
    fn noise(&mut self, at: f32, gain: f32, decay: f32, cutoff: f32, pan: f32) {
        let start = (at * SR as f32) as usize;
        let n = ((decay * 8.0) * SR as f32) as usize;
        let k = 1.0 - (-TAU * cutoff / SR as f32).exp();
        let (gl, gr) = (((1.0 - pan) * 0.5).sqrt(), ((1.0 + pan) * 0.5).sqrt());
        let (mut seed, mut low, mut slow) = (0x9E37_79B9u32 ^ start as u32, 0.0f32, 0.0f32);
        for i in start..(start + n).min(self.l.len()) {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let t = (i - start) as f32 / SR as f32;
            low += (seed as f32 / u32::MAX as f32 * 2.0 - 1.0 - low) * k;
            slow += (low - slow) * 0.03; // removes rumble
            let v = (low - slow) * gain * (t / 0.0006).min(1.0) * (-t / decay).exp();
            self.l[i] += v * gl;
            self.r[i] += v * gr;
        }
    }

    /// Small bright room: four damped combs and two all-passes per side.
    fn room(&mut self, wet: f32, feedback: f32) {
        for (side, offset) in [(&mut self.l, 0usize), (&mut self.r, 37)] {
            let mut sum = vec![0.0f32; side.len()];
            for d in [1123usize, 1307, 1493, 1619] {
                let d = d + offset;
                let (mut line, mut damp) = (vec![0.0f32; d], 0.0f32);
                for (i, x) in side.iter().enumerate() {
                    let y = line[i % d];
                    damp += (y - damp) * 0.55;
                    line[i % d] = x + damp * feedback;
                    sum[i] += y * 0.25;
                }
            }
            for d in [241usize, 83] {
                let d = d + offset;
                let mut line = vec![0.0f32; d];
                for (i, v) in sum.iter_mut().enumerate() {
                    let y = line[i % d];
                    let x = *v;
                    line[i % d] = x + y * 0.5;
                    *v = y - x * 0.5;
                }
            }
            for (x, w) in side.iter_mut().zip(sum) {
                *x += w * wet;
            }
        }
    }

    /// Normalises to `peak`, fades the end out and packs a 16-bit stereo WAV.
    fn wav(mut self, peak: f32) -> Vec<u8> {
        let n = self.l.len();
        let fade = (0.06 * SR as f32) as usize;
        let max = self.l.iter().chain(&self.r).fold(1e-6f32, |m, v| m.max(v.abs()));
        let g = peak.clamp(0.0, 0.98) / max;
        for i in 0..n {
            let e = g * ((n - 1 - i) as f32 / fade as f32).min(1.0);
            self.l[i] *= e;
            self.r[i] *= e;
        }
        let bytes = (n * 4) as u32;
        let mut w = Vec::with_capacity(44 + bytes as usize);
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + bytes).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&(SR as u32).to_le_bytes());
        w.extend_from_slice(&(SR as u32 * 4).to_le_bytes());
        w.extend_from_slice(&4u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&bytes.to_le_bytes());
        for (l, r) in self.l.iter().zip(&self.r) {
            w.extend_from_slice(&((l * 32767.0) as i16).to_le_bytes());
            w.extend_from_slice(&((r * 32767.0) as i16).to_le_bytes());
        }
        w
    }
}

const GLASS: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.24), (2.0, 0.32, 0.15), (2.76, 0.2, 0.09), (5.4, 0.1, 0.04), (0.5, 0.18, 0.12)];
const WOOD: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.17), (3.93, 0.22, 0.045), (9.2, 0.07, 0.014)];
const SOFT: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.34), (2.0, 0.22, 0.2), (3.0, 0.07, 0.12)];

/// Renders the sound played when a clip is saved. `volume` is 0..=1.
pub fn clip_sound(id: &str, volume: f32) -> Vec<u8> {
    let peak = level(volume);
    match id {
        "bubble" => {
            let mut m = Mix::new(0.55);
            // A bubble is a sine whose pitch rises quickly while it fades.
            for (at, from, to, gain, pan) in [(0.0f32, 340.0f32, 620.0f32, 0.9f32, -0.15f32), (0.095, 520.0, 1040.0, 1.0, 0.15)] {
                m.add(at, pan, |t| {
                    let tau = 0.028;
                    let phase = TAU * (to * t - (to - from) * tau * (1.0 - (-t / tau).exp()));
                    (phase.sin() + 0.16 * (2.0 * phase).sin()) * (t / 0.003).min(1.0) * (-t / 0.06).exp() * gain
                });
            }
            m.room(0.22, 0.55);
            m.wav(peak)
        }
        "marimba" => {
            let mut m = Mix::new(0.85);
            for (at, f, g, pan) in [(0.0, 587.33, 0.75, -0.25), (0.085, 880.0, 0.85, 0.0), (0.17, 1174.66, 1.0, 0.25)] {
                m.strike(at, f, g, pan, 0.0015, WOOD);
                m.noise(at, 0.12, 0.004, 3000.0, pan);
            }
            m.room(0.28, 0.66);
            m.wav(peak)
        }
        "snap" => {
            let mut m = Mix::new(0.65);
            m.noise(0.0, 1.5, 0.007, 7000.0, -0.2);
            m.noise(0.055, 1.1, 0.012, 4500.0, 0.2);
            m.add(0.0, 0.0, |t| (TAU * 190.0 * t).sin() * (t / 0.001).min(1.0) * (-t / 0.018).exp() * 0.45);
            m.strike(0.06, 1567.98, 0.42, 0.1, 0.002, GLASS);
            m.room(0.2, 0.55);
            m.wav(peak)
        }
        "glow" => {
            let mut m = Mix::new(1.15);
            for (i, f) in [523.25f32, 783.99, 987.77, 1318.51].into_iter().enumerate() {
                let at = i as f32 * 0.032;
                let pan = [-0.4, 0.3, -0.15, 0.45][i];
                m.strike(at, f, [0.8, 0.7, 0.55, 0.5][i], pan, 0.012, SOFT);
                m.strike(at, f * 1.0035, 0.3, -pan, 0.02, SOFT); // gentle chorus
            }
            m.room(0.4, 0.74);
            m.wav(peak)
        }
        // "crystal", and anything unknown.
        _ => {
            let mut m = Mix::new(0.95);
            m.strike(0.0, 1318.51, 0.7, -0.2, 0.002, GLASS);
            m.strike(0.09, 1975.53, 0.9, 0.2, 0.002, GLASS);
            m.noise(0.0, 0.05, 0.004, 9000.0, 0.0);
            m.room(0.32, 0.7);
            m.wav(peak)
        }
    }
}

/// Slider position to peak level (perceived loudness is roughly quadratic).
fn level(volume: f32) -> f32 {
    volume.clamp(0.0, 1.0).powi(2) * 0.85
}

/// Short notes for everything that isn't a saved clip: (frequency, start time).
pub fn notes(list: &[(f32, f32)], volume: f32) -> Vec<u8> {
    let mut m = Mix::new(list.last().map_or(0.0, |n| n.1) + 0.5);
    for &(f, at) in list {
        m.strike(at, f, 1.0, 0.0, 0.004, SOFT);
    }
    m.room(0.18, 0.55);
    m.wav(level(volume) * 0.7)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_clip_sound_is_clean() {
        let mut seen = Vec::new();
        for s in CLIP_SOUNDS {
            let w = clip_sound(s.id, 1.0);
            assert_eq!(&w[..4], b"RIFF");
            assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()) as usize, w.len() - 44);
            let v: Vec<f32> = w[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
            let peak = v.iter().fold(0f32, |m, x| m.max(x.abs()));
            assert!((0.8..0.9).contains(&peak), "{} peaks at {peak}", s.id);
            assert!(v[0].abs() < 0.01 && v[v.len() - 1].abs() < 0.001, "{} must start and end silently", s.id);
            assert!(w.len() < 48_000 * 4 * 3 / 2, "{} is too long", s.id);
            assert!(!seen.contains(&w), "{} is a duplicate", s.id);
            seen.push(w);
        }
        assert!(clip_sound("crystal", 0.0)[44..].iter().all(|b| *b == 0));
    }

    /// Writes the sounds as WAV files: `CLUTCH_SOUNDS_DIR=... cargo test export_wavs`.
    #[test]
    fn export_wavs() {
        let Some(dir) = std::env::var_os("CLUTCH_SOUNDS_DIR") else { return };
        for (i, s) in CLIP_SOUNDS.iter().enumerate() {
            std::fs::write(std::path::Path::new(&dir).join(format!("{} {}.wav", i + 1, s.name)), clip_sound(s.id, 1.0)).unwrap();
        }
    }
}
