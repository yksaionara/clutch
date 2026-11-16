//! Monotonic clock shared by video and audio.
//!
//! Everything is expressed in 100-nanosecond "ticks" derived from QueryPerformanceCounter,
//! which is the same time base WASAPI reports in `u64QPCPosition`. Using one clock for both
//! video frame scheduling and audio sample placement is what keeps A/V sync stable.

use std::sync::OnceLock;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

static FREQ: OnceLock<i64> = OnceLock::new();

fn freq() -> i64 {
    *FREQ.get_or_init(|| {
        let mut f = 0i64;
        unsafe {
            let _ = QueryPerformanceFrequency(&mut f);
        }
        f.max(1)
    })
}

/// Current time in 100ns ticks (QPC based).
pub fn now() -> i64 {
    let mut c = 0i64;
    unsafe {
        let _ = QueryPerformanceCounter(&mut c);
    }
    ((c as i128) * 10_000_000 / freq() as i128) as i64
}

pub const TICKS_PER_SEC: i64 = 10_000_000;

pub fn ticks_to_us(t: i64) -> i64 {
    t / 10
}

/// High resolution waitable timer used to pace the video encoder without busy waiting.
pub struct PaceTimer {
    handle: windows::Win32::Foundation::HANDLE,
}

unsafe impl Send for PaceTimer {}

impl PaceTimer {
    pub fn new() -> anyhow::Result<Self> {
        use windows::Win32::System::Threading::*;
        let handle = unsafe {
            CreateWaitableTimerExW(
                None,
                windows::core::PCWSTR::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )
        }
        .or_else(|_| unsafe {
            // Older Windows versions without high resolution timers.
            CreateWaitableTimerExW(None, windows::core::PCWSTR::null(), 0, TIMER_ALL_ACCESS.0)
        })?;
        Ok(Self { handle })
    }

    /// Sleep until the given absolute clock time (in 100ns ticks). Returns immediately if past.
    pub fn wait_until(&self, target: i64) {
        use windows::Win32::System::Threading::*;
        let delta = target - now();
        if delta <= 0 {
            return;
        }
        let due = -delta; // negative = relative
        unsafe {
            if SetWaitableTimer(self.handle, &due, 0, None, None, false).is_ok() {
                WaitForSingleObject(self.handle, 1000);
            } else {
                std::thread::sleep(std::time::Duration::from_nanos((delta * 100) as u64));
            }
        }
    }
}

impl Drop for PaceTimer {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}
