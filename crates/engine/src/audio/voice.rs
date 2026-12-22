//! "Clear voice": the microphone processing chain.
//!
//! A raw headset mic is boomy, noisy and jumps between far too quiet and far too loud. This
//! turns it into an even, clear voice that sits on top of the game instead of drowning it:
//!
//! ```text
//! mono ▶ rumble filter ▶ RNNoise ▶ tone EQ ▶ levelling (speech only) ▶ quiet pauses ▶ compressor ▶ limiter
//! ```
//!
//! Works on 10 ms blocks, adds no drift, and compensates RNNoise's one-block delay so the
//! voice stays in sync with the video. Everything runs locally.

use super::ring::Ring;
use super::wasapi::SAMPLE_RATE;
use nnnoiseless::DenoiseState;

const N: usize = DenoiseState::FRAME_SIZE;
/// Speech level the leveller aims for (RMS dBFS), before the user's volume slider.
const TARGET_DB: f32 = -21.0;
const MAX_BOOST_DB: f32 = 15.0;
const MAX_CUT_DB: f32 = -12.0;
const COMP_THRESHOLD_DB: f32 = -20.0;
const COMP_RATIO: f32 = 3.0;
/// Brings the voice back up after compression.
const MAKEUP_DB: f32 = 5.0;
/// How far the background is turned down while nobody is talking.
const PAUSE_DB: f32 = -20.0;
/// Keeps word endings and breaths: 300 ms.
const HOLD_BLOCKS: u32 = 30;
const LOUD_BLOCKS: u32 = 12;
const CEILING: f32 = 0.7; // -3 dBFS

/// What to do with the microphone.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VoiceMode {
    Raw,
    /// Only RNNoise noise suppression.
    Denoise,
    /// The full chain.
    Clear,
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-7).log10()
}
fn lin(d: f32) -> f32 {
    10f32.powf(d / 20.0)
}

/// RBJ biquad (transposed direct form II).
#[derive(Clone, Copy)]
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}

enum Shape {
    HighPass,
    Peak(f32),
    LowShelf(f32),
    HighShelf(f32),
}

impl Biquad {
    fn new(shape: Shape, freq: f32, q: f32) -> Self {
        let w = 2.0 * std::f32::consts::PI * freq / SAMPLE_RATE as f32;
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * q);
        let (b0, b1, b2, a0, a1, a2) = match shape {
            Shape::HighPass => ((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0, 1.0 + alpha, -2.0 * c, 1.0 - alpha),
            Shape::Peak(g) => {
                let a = 10f32.powf(g / 40.0);
                (1.0 + alpha * a, -2.0 * c, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * c, 1.0 - alpha / a)
            }
            Shape::LowShelf(g) => {
                let a = 10f32.powf(g / 40.0);
                let r = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * c + r),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * c),
                    a * ((a + 1.0) - (a - 1.0) * c - r),
                    (a + 1.0) + (a - 1.0) * c + r,
                    -2.0 * ((a - 1.0) + (a + 1.0) * c),
                    (a + 1.0) + (a - 1.0) * c - r,
                )
            }
            Shape::HighShelf(g) => {
                let a = 10f32.powf(g / 40.0);
                let r = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * c + r),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * c),
                    a * ((a + 1.0) + (a - 1.0) * c - r),
                    (a + 1.0) - (a - 1.0) * c + r,
                    2.0 * ((a - 1.0) - (a + 1.0) * c),
                    (a + 1.0) - (a - 1.0) * c - r,
                )
            }
        };
        Self { b: [b0 / a0, b1 / a0, b2 / a0], a: [a1 / a0, a2 / a0], z: [0.0; 2] }
    }

    fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        // Keep decaying tails out of denormal range (they are very slow on x86).
        if self.z[0].abs() < 1e-20 {
            self.z[0] = 0.0;
        }
        y
    }
}

pub struct VoiceProcessor {
    mode: VoiceMode,
    rnn: Box<DenoiseState<'static>>,
    pending: Vec<f32>,
    pending_pos: i64,
    /// Previous filtered block: aligned with RNNoise's output, which is one block late.
    dry: Vec<f32>,
    block: Vec<f32>,
    out: Vec<f32>,
    stereo: Vec<f32>,
    rumble: [Biquad; 2],
    tone: [Biquad; 3],
    speech_db: f32,
    level_db: f32,
    /// Blocks left before the pause between words is turned down.
    hold: u32,
    pause_db: f32,
    /// Consecutive blocks as loud as the speaker that RNNoise threw away.
    lost: u32,
    dry_mix: f32,
    env: f32,
    limit: f32,
    channel_energy: [f32; 2],
    warm: bool,
}

impl VoiceProcessor {
    pub fn new(mode: VoiceMode) -> Self {
        Self {
            mode,
            rnn: DenoiseState::new(),
            pending: Vec::with_capacity(N * 4),
            pending_pos: 0,
            dry: vec![0.0; N],
            block: vec![0.0; N],
            out: vec![0.0; N],
            stereo: vec![0.0; N * 2],
            rumble: [Biquad::new(Shape::HighPass, 85.0, 0.54), Biquad::new(Shape::HighPass, 85.0, 1.31)],
            tone: [
                Biquad::new(Shape::LowShelf(-3.0), 220.0, 0.7),
                Biquad::new(Shape::Peak(5.0), 3000.0, 0.7),
                Biquad::new(Shape::HighShelf(4.0), 6500.0, 0.7),
            ],
            speech_db: TARGET_DB - 3.0,
            level_db: 0.0,
            hold: 0,
            pause_db: PAUSE_DB,
            lost: 0,
            dry_mix: 0.0,
            env: 0.0,
            limit: 1.0,
            channel_energy: [0.0; 2],
            warm: false,
        }
    }

    pub fn mode(&self) -> VoiceMode {
        self.mode
    }

    /// Interleaved stereo → mono. An interface that only feeds one side is used at full level
    /// instead of being halved by averaging with silence.
    fn push_mono(&mut self, s: &[f32], frames: usize) {
        let (mut l, mut r) = (0.0f32, 0.0f32);
        for f in s.chunks_exact(2).take(frames) {
            l += f[0] * f[0];
            r += f[1] * f[1];
        }
        self.channel_energy[0] = self.channel_energy[0] * 0.98 + l;
        self.channel_energy[1] = self.channel_energy[1] * 0.98 + r;
        let [el, er] = self.channel_energy;
        let (gl, gr) = if er < el * 1e-3 {
            (1.0, 0.0)
        } else if el < er * 1e-3 {
            (0.0, 1.0)
        } else {
            (0.5, 0.5)
        };
        self.pending.extend(s.chunks_exact(2).take(frames).map(|f| f[0] * gl + f[1] * gr));
    }

    /// Feeds captured audio whose first frame is at `pos`; writes processed audio to `ring`.
    pub fn process(&mut self, pos: i64, samples: Option<&[f32]>, frames: usize, ring: &Ring) {
        self.feed(pos, samples, frames, |p, s, n| ring.write(p, s, n));
    }

    fn feed(&mut self, pos: i64, samples: Option<&[f32]>, frames: usize, mut write: impl FnMut(i64, &[f32], usize)) {
        if self.pending.is_empty() || (pos - (self.pending_pos + self.pending.len() as i64)).abs() > 960 {
            self.pending.clear();
            self.pending_pos = pos;
        }
        match samples {
            Some(s) => self.push_mono(s, frames),
            None => self.pending.extend(std::iter::repeat(0.0).take(frames)),
        }
        let mut done = 0;
        while self.pending.len() - done >= N {
            self.block.copy_from_slice(&self.pending[done..done + N]);
            self.run_block();
            for i in 0..N {
                self.stereo[2 * i] = self.out[i];
                self.stereo[2 * i + 1] = self.out[i];
            }
            // RNNoise returns the previous block, so what we have now belongs 10 ms earlier.
            if self.warm {
                write(self.pending_pos - N as i64, &self.stereo, N);
            }
            self.warm = true;
            done += N;
            self.pending_pos += N as i64;
        }
        self.pending.drain(..done);
    }

    fn run_block(&mut self) {
        let clear = self.mode == VoiceMode::Clear;
        for v in self.block.iter_mut() {
            if clear {
                *v = self.rumble.iter_mut().fold(*v, |x, f| f.run(x));
            }
            *v *= 32768.0;
        }
        let speech = self.rnn.process_frame(&mut self.out, &self.block);
        // A little of the original keeps the voice natural (full suppression sounds watery).
        // RNNoise also deletes yelling and whistling. Those are as loud as speech and last, so
        // bring them back; keyboard clicks are too short to count.
        let block_db = |b: &[f32]| db((b.iter().map(|v| v * v).sum::<f32>() / N as f32).sqrt() / 32768.0);
        let (in_db, out_db) = (block_db(&self.dry), block_db(&self.out));
        self.lost = if clear && in_db > (self.speech_db - 6.0).max(-32.0) && out_db < in_db - 8.0 { self.lost + 1 } else { 0 };
        let keep = self.lost >= LOUD_BLOCKS;
        let from = self.dry_mix;
        self.dry_mix = match (clear, keep) {
            (false, _) => 0.0,
            (_, true) => (from + 0.25).min(0.8),
            _ => (from - 0.05).max(0.06),
        };
        for i in 0..N {
            let d = from + (self.dry_mix - from) * i as f32 / N as f32;
            self.out[i] = (self.out[i] * (1.0 - d) + self.dry[i] * d) / 32768.0;
        }
        std::mem::swap(&mut self.dry, &mut self.block);
        if !clear {
            for v in self.out.iter_mut() {
                *v = v.clamp(-1.0, 1.0);
            }
            return;
        }
        for v in self.out.iter_mut() {
            *v = self.tone.iter_mut().fold(*v, |x, f| f.run(x));
        }
        // Levelling: follows the speaker's level, frozen between words so noise never swells up.
        let rms = db((self.out.iter().map(|v| v * v).sum::<f32>() / N as f32).sqrt());
        if speech > 0.6 && rms > -55.0 {
            let k = if rms > self.speech_db { 0.03 } else { 0.012 };
            self.speech_db += (rms - self.speech_db) * k;
        }
        let from = self.level_db + self.pause_db;
        if speech > 0.4 || keep {
            self.hold = HOLD_BLOCKS;
        } else {
            self.hold = self.hold.saturating_sub(1);
        }
        // Opens within a block or two (RNNoise's delay gives 10 ms of lookahead), closes gently.
        self.pause_db = if self.hold > 0 { self.pause_db * 0.3 } else { (self.pause_db - 0.5).max(PAUSE_DB) };
        self.level_db += ((TARGET_DB - self.speech_db).clamp(MAX_CUT_DB, MAX_BOOST_DB) - self.level_db) * 0.05;
        let (g0, g1) = (lin(from), lin(self.level_db + self.pause_db));

        let sr = SAMPLE_RATE as f32;
        let attack = 1.0 - (-1.0 / (0.004 * sr)).exp();
        let release = 1.0 - (-1.0 / (0.120 * sr)).exp();
        let recover = 1.0 - (-1.0 / (0.060 * sr)).exp();
        let makeup = lin(MAKEUP_DB);
        let mut comp = 1.0;
        for (i, v) in self.out.iter_mut().enumerate() {
            let mut x = *v * (g0 + (g1 - g0) * i as f32 / N as f32);
            let p = x * x;
            self.env += (p - self.env) * if p > self.env { attack } else { release };
            if i % 16 == 0 {
                let over = db(self.env.sqrt()) - COMP_THRESHOLD_DB;
                comp = if over > 0.0 { lin(-over * (1.0 - 1.0 / COMP_RATIO)) } else { 1.0 };
            }
            x *= comp * makeup;
            // Peak limiter: clamps instantly, lets go slowly.
            let need = CEILING / x.abs().max(CEILING);
            self.limit = if need < self.limit { need } else { self.limit + (1.0 - self.limit) * recover };
            *v = (x * self.limit).clamp(-CEILING, CEILING);
        }
    }

    /// Processes a whole mono recording (used by tests and the `voice_demo` example).
    pub fn process_all(mode: VoiceMode, mono: &[f32]) -> Vec<f32> {
        let mut p = Self::new(mode);
        let mut out = vec![0.0; mono.len()];
        for (i, c) in mono.chunks(N).enumerate() {
            let st: Vec<f32> = c.iter().flat_map(|&v| [v, v]).collect();
            p.feed((i * N) as i64, Some(&st), c.len(), |pos, s, n| {
                for k in 0..n {
                    if let Some(o) = usize::try_from(pos + k as i64).ok().and_then(|j| out.get_mut(j)) {
                        *o = s[2 * k];
                    }
                }
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Something RNNoise accepts as a voice: a gliding glottal pulse train through formants.
    fn voice(secs: f32, level: f32) -> Vec<f32> {
        let sr = SAMPLE_RATE as f32;
        let mut phase = 0.0f32;
        let mut f = [Biquad::new(Shape::Peak(18.0), 600.0, 4.0), Biquad::new(Shape::Peak(16.0), 1300.0, 5.0), Biquad::new(Shape::Peak(12.0), 2600.0, 5.0)];
        let raw: Vec<f32> = (0..(secs * sr) as usize)
            .map(|i| {
                let t = i as f32 / sr;
                phase = (phase + (125.0 + 18.0 * (t * 5.0).sin()) / sr).fract();
                let syllable = (0.5 - 0.5 * (2.0 * std::f32::consts::PI * 3.2 * t).cos()).powf(0.7);
                let mut x = (1.0 - phase).powi(3) - 0.25;
                for b in f.iter_mut() {
                    x = b.run(x);
                }
                x * syllable
            })
            .collect();
        let r = rms(&raw);
        raw.iter().map(|v| v * level / r).collect()
    }
    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn quiet_and_loud_talkers_end_up_at_a_similar_level() {
        let tail = |x: Vec<f32>| db(rms(&x[x.len() / 2..]));
        let quiet = tail(VoiceProcessor::process_all(VoiceMode::Clear, &voice(12.0, 0.02)));
        let loud = tail(VoiceProcessor::process_all(VoiceMode::Clear, &voice(12.0, 0.2)));
        assert!((quiet - loud).abs() < 6.0, "20 dB apart going in, {quiet:.1} vs {loud:.1} coming out");
    }

    #[test]
    fn never_clips_and_never_boosts_silence() {
        let hot: Vec<f32> = voice(4.0, 0.9);
        let out = VoiceProcessor::process_all(VoiceMode::Clear, &hot);
        assert!(out.iter().all(|v| v.is_finite() && v.abs() <= CEILING));
        let mut seed = 1u32;
        let noise: Vec<f32> = (0..SAMPLE_RATE * 5)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed as f32 / u32::MAX as f32 - 0.5) * 0.01
            })
            .collect();
        let out = VoiceProcessor::process_all(VoiceMode::Clear, &noise);
        let n = noise.len() / 2;
        assert!(db(rms(&out[n..])) < db(rms(&noise[n..])) - 6.0, "background noise must go down");
    }

    #[test]
    fn a_long_yell_is_kept() {
        let mut x = voice(6.0, 0.08);
        for (i, v) in x.iter_mut().enumerate().skip(48_000 * 3) {
            *v = 0.35 * (2.0 * std::f32::consts::PI * 620.0 * i as f32 / 48_000.0).sin();
        }
        let y = VoiceProcessor::process_all(VoiceMode::Clear, &x);
        let l = db(rms(&y[48_000 * 4..48_000 * 5]));
        assert!(l > -26.0, "yell came out at {l:.1} dB");
    }

    #[test]
    fn stays_in_sync() {
        // Best alignment between input and output must be within 1 ms.
        let x = voice(3.0, 0.1);
        let y = VoiceProcessor::process_all(VoiceMode::Denoise, &x);
        let score = |lag: i64| -> f32 { (48_000..96_000).map(|i| x[i as usize] * y[(i + lag) as usize]).sum() };
        let best = (-600..=600).step_by(4).max_by(|a, b| score(*a).total_cmp(&score(*b))).unwrap();
        assert!(best.abs() <= 48, "voice is shifted by {best} samples");
    }

    #[test]
    fn one_sided_mic_is_not_halved() {
        let mut p = VoiceProcessor::new(VoiceMode::Clear);
        let s: Vec<f32> = (0..200).flat_map(|_| [0.5, 0.0]).collect();
        p.push_mono(&s, 200);
        assert_eq!(p.pending[0], 0.5);
    }
}
