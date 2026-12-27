//! Decides when the video encoder or the screen capture needs help.
//!
//! Pure logic with no hardware access: the video thread and the service feed it what they
//! see, and act on the answer.

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    /// The encoder keeps failing: open it again.
    Reopen,
    /// Opening it again didn't help: encode on the CPU.
    Cpu,
    /// The encoder works but can't keep up: use a lighter preset.
    Lighter,
}

const WINDOW_US: i64 = 3_000_000;
const FAIL_US: i64 = 250_000;
/// A failure this soon after reopening the encoder means reopening didn't help.
const RELAPSE_US: i64 = 30_000_000;

/// Watches how the encoder is doing, one frame at a time.
pub struct EncoderHealth {
    failing_since: Option<i64>,
    reopened_at: Option<i64>,
    window_start: i64,
    frames: u32,
    slow: u32,
    slow_windows: u32,
}

impl EncoderHealth {
    pub fn new(now_us: i64) -> Self {
        // Slow frames right after the start are normal, so the first window begins later.
        Self { failing_since: None, reopened_at: None, window_start: now_us + WINDOW_US, frames: 0, slow: 0, slow_windows: 0 }
    }

    /// Call after every frame. `slow` means the frame took longer than one frame interval.
    pub fn frame(&mut self, now_us: i64, ok: bool, slow: bool) -> Action {
        if !ok {
            let since = *self.failing_since.get_or_insert(now_us);
            if now_us - since < FAIL_US {
                return Action::None;
            }
            self.failing_since = None;
            if self.reopened_at.is_some_and(|t| now_us - t < RELAPSE_US) {
                return Action::Cpu;
            }
            self.reopened_at = Some(now_us);
            return Action::Reopen;
        }
        self.failing_since = None;
        if now_us < self.window_start {
            return Action::None;
        }
        self.frames += 1;
        self.slow += slow as u32;
        if now_us - self.window_start < WINDOW_US {
            return Action::None;
        }
        // One bad window can be a loading screen; two in a row is an overloaded encoder.
        self.slow_windows = if self.slow * 5 > self.frames { self.slow_windows + 1 } else { 0 };
        self.window_start = now_us;
        self.frames = 0;
        self.slow = 0;
        if self.slow_windows >= 2 {
            self.slow_windows = 0;
            return Action::Lighter;
        }
        Action::None
    }

    /// Call when a new encoder took over.
    pub fn swapped(&mut self, now_us: i64) {
        let reopened_at = self.reopened_at;
        *self = Self { reopened_at, ..Self::new(now_us) };
    }
}

const FROZEN_AFTER: Duration = Duration::from_secs(5);
const MAX_WAIT: Duration = Duration::from_secs(60);

/// Decides when a picture that stopped moving should have its capture restarted.
///
/// A menu can be perfectly still too, so the waits get longer while nothing changes.
#[derive(Default)]
pub struct FreezeWatch {
    still_since: Option<Instant>,
    wait: Duration,
}

impl FreezeWatch {
    /// `still`: the picture didn't change since the last call, although a game fills the screen.
    pub fn check(&mut self, now: Instant, still: bool) -> bool {
        if !still {
            *self = Self::default();
            return false;
        }
        let Some(since) = self.still_since else {
            // The picture was already still for the whole time between two calls.
            self.still_since = Some(now);
            self.wait = FROZEN_AFTER;
            return false;
        };
        if now.duration_since(since) < self.wait {
            return false;
        }
        self.still_since = Some(now);
        self.wait = (self.wait * 2).min(MAX_WAIT);
        true
    }
}

/// Notices that a game can't be captured at all: it owns the screen in exclusive fullscreen and
/// no new pictures arrive, not even after `FreezeWatch` had the capture restarted.
#[derive(Default)]
pub struct BlindWatch {
    last: Option<(Instant, u64)>,
    strikes: u32,
}

impl BlindWatch {
    /// `frames`: how many pictures the capture has delivered in total. Returns `Some(true)` if
    /// the game can't be seen, `Some(false)` if it can, and `None` if that isn't clear.
    pub fn check(&mut self, now: Instant, exclusive: bool, frames: u64) -> Option<bool> {
        let (since, before) = self.last.replace((now, frames))?;
        let secs = now.duration_since(since).as_secs_f64();
        if secs < 1.0 {
            // Too short to tell; keep measuring from the earlier point.
            self.last = Some((since, before));
            return None;
        }
        // Restarting the capture delivers a picture or two by itself.
        let rate = frames.saturating_sub(before) as f64 / secs;
        if rate >= 5.0 {
            self.strikes = 0;
            return Some(false);
        }
        // Windows doesn't report exclusive fullscreen reliably at every moment, so an unclear check
        // doesn't count, but doesn't start the counting over either.
        if !exclusive || rate >= 1.0 {
            return None;
        }
        self.strikes += 1;
        (self.strikes >= 3).then_some(true)
    }

    /// The game isn't in front: nothing can be said, and counting starts over.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_that_cant_be_captured_is_noticed_after_three_checks() {
        let (mut w, t) = (BlindWatch::default(), Instant::now());
        let at = |s: u64| t + Duration::from_secs(s);
        assert_eq!(w.check(at(0), true, 100), None);
        assert_eq!(w.check(at(5), true, 400), Some(false));
        assert_eq!(w.check(at(10), true, 400), None);
        assert_eq!(w.check(at(15), true, 401), None, "one picture from restarting");
        assert_eq!(w.check(at(20), true, 401), Some(true));
        assert_eq!(w.check(at(25), true, 700), Some(false), "it can be seen again");
        // One unclear moment in between doesn't lose the count.
        let mut u = BlindWatch::default();
        let seen: Vec<_> = [true, true, true, false, true].iter().enumerate().map(|(i, e)| u.check(at(i as u64 * 5), *e, 100)).collect();
        assert_eq!(seen, [None, None, None, None, Some(true)]);
        // A still picture without exclusive fullscreen is just a still picture.
        for s in (30..60).step_by(5) {
            assert_eq!(w.check(at(s), false, 700), None);
        }
    }

    const FRAME: i64 = 16_667;

    /// Runs `secs` of frames from `t`; returns the actions asked for.
    fn run(h: &mut EncoderHealth, t: &mut i64, secs: i64, ok: bool, slow_every: i64) -> Vec<Action> {
        let mut out = Vec::new();
        for i in 0..secs * 60 {
            *t += FRAME;
            let a = h.frame(*t, ok, slow_every > 0 && i % slow_every == 0);
            if a != Action::None {
                out.push(a);
            }
        }
        out
    }

    #[test]
    fn a_healthy_encoder_is_left_alone() {
        let (mut h, mut t) = (EncoderHealth::new(0), 0);
        assert!(run(&mut h, &mut t, 60, true, 10).is_empty(), "10% slow frames is fine");
    }

    #[test]
    fn a_short_hiccup_is_ignored_but_a_dead_encoder_moves_to_the_cpu() {
        let (mut h, mut t) = (EncoderHealth::new(0), 0);
        for _ in 0..5 {
            t += FRAME;
            assert_eq!(h.frame(t, false, false), Action::None);
        }
        assert!(run(&mut h, &mut t, 5, true, 0).is_empty());
        assert_eq!(run(&mut h, &mut t, 1, false, 0)[..2], [Action::Reopen, Action::Cpu]);
    }

    #[test]
    fn failing_again_much_later_tries_the_graphics_card_first() {
        let (mut h, mut t) = (EncoderHealth::new(0), 0);
        t += FRAME;
        h.frame(t, false, false);
        t += FAIL_US;
        assert_eq!(h.frame(t, false, false), Action::Reopen);
        h.swapped(t);
        run(&mut h, &mut t, 60, true, 0);
        assert_eq!(run(&mut h, &mut t, 1, false, 0)[0], Action::Reopen);
    }

    #[test]
    fn only_a_lasting_overload_lowers_the_quality() {
        let (mut h, mut t) = (EncoderHealth::new(0), 0);
        run(&mut h, &mut t, 6, true, 0);
        assert!(run(&mut h, &mut t, 3, true, 2).is_empty(), "one bad moment");
        run(&mut h, &mut t, 6, true, 0);
        assert_eq!(run(&mut h, &mut t, 9, true, 2), [Action::Lighter]);
    }

    #[test]
    fn a_frozen_picture_is_retried_with_longer_waits() {
        let (mut w, t0) = (FreezeWatch::default(), Instant::now());
        let hits: Vec<u64> = (0..=200).step_by(5).filter(|&s| w.check(t0 + Duration::from_secs(s), true)).collect();
        assert_eq!(hits, [5, 15, 35, 75, 135, 195]);
        let t1 = t0 + Duration::from_secs(205);
        assert!(!w.check(t1, false));
        assert!(!w.check(t1 + Duration::from_secs(5), true), "starts over once the picture moved");
        assert!(w.check(t1 + Duration::from_secs(10), true));
    }
}
