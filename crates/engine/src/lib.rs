//! Clutch recording engine.
//!
//! GPU capture (Windows Graphics Capture) → GPU colour conversion (D3D11 Video Processor) →
//! hardware encoding (NVENC / AMF / QSV via libavcodec, zero-copy D3D11 frames) → bounded
//! disk-backed replay ring. Audio: per-application WASAPI process loopback + microphones,
//! mixed into one compatible track plus separate stems.

pub mod audio;
pub mod av;
pub mod buffer;
pub mod capture;
pub mod clock;
pub mod config;
pub mod convert;
pub mod d3d;
pub mod encoder;
pub mod health;
pub mod mux;
pub mod packet;
pub mod procs;
pub mod recorder;
pub mod screenshot;
pub mod targets;

pub use config::*;
pub use recorder::{Recorder, RecorderInfo, RecorderSettings, RecorderStats, SavedFile, Target};

/// Windows build number (e.g. 26100), read via RtlGetVersion so manifests can't lie.
pub fn os_build() -> u32 {
    use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(info: *mut OSVERSIONINFOW) -> i32;
    }
    let mut v = OSVERSIONINFOW { dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    unsafe {
        RtlGetVersion(&mut v);
    }
    v.dwBuildNumber
}
