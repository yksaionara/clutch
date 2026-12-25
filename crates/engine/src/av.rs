//! Small helpers around the raw FFmpeg API.

use anyhow::{anyhow, Result};
use ffmpeg_sys_next as ff;
use std::ffi::{c_void, CStr, CString};

pub const EAGAIN: i32 = -11; // AVERROR(EAGAIN) on Windows (EAGAIN = 11)

pub fn err_string(code: i32) -> String {
    let mut buf = [0i8; 256];
    unsafe {
        ff::av_strerror(code, buf.as_mut_ptr() as *mut _, buf.len());
        CStr::from_ptr(buf.as_ptr() as *const _).to_string_lossy().into_owned()
    }
}

pub fn check(code: i32, what: &str) -> Result<i32> {
    if code < 0 {
        Err(anyhow!("{what} failed: {} ({code})", err_string(code)))
    } else {
        Ok(code)
    }
}

pub fn cstr(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap()
}

/// Sets a private codec/format option; returns false if the option does not exist.
pub unsafe fn set_opt(obj: *mut c_void, key: &str, val: &str) -> bool {
    let k = cstr(key);
    let v = cstr(val);
    let r = ff::av_opt_set(obj, k.as_ptr(), v.as_ptr(), 0);
    if r < 0 {
        log::debug!("option {key}={val} rejected: {}", err_string(r));
    }
    r >= 0
}

pub fn init() {
    unsafe {
        ff::av_log_set_level(if cfg!(debug_assertions) { ff::AV_LOG_ERROR as i32 } else { ff::AV_LOG_QUIET as i32 });
    }
}

pub fn rational(num: i32, den: i32) -> ff::AVRational {
    ff::AVRational { num, den }
}

/// Owned copy of codec parameters (SPS/PPS, sample rate, ...) used to create output streams.
pub struct CodecPar(pub *mut ff::AVCodecParameters);
unsafe impl Send for CodecPar {}
unsafe impl Sync for CodecPar {}

impl CodecPar {
    pub unsafe fn from_context(ctx: *const ff::AVCodecContext) -> Result<Self> {
        let p = ff::avcodec_parameters_alloc();
        if p.is_null() {
            return Err(anyhow!("avcodec_parameters_alloc"));
        }
        check(ff::avcodec_parameters_from_context(p, ctx), "avcodec_parameters_from_context")?;
        Ok(Self(p))
    }
}

impl CodecPar {
    /// The codec headers (SPS/PPS or similar) a player needs before the first frame.
    pub fn headers(&self) -> &[u8] {
        unsafe {
            let p = &*self.0;
            if p.extradata.is_null() || p.extradata_size <= 0 {
                return &[];
            }
            std::slice::from_raw_parts(p.extradata, p.extradata_size as usize)
        }
    }
}

impl Clone for CodecPar {
    fn clone(&self) -> Self {
        unsafe {
            let p = ff::avcodec_parameters_alloc();
            ff::avcodec_parameters_copy(p, self.0);
            Self(p)
        }
    }
}

impl Drop for CodecPar {
    fn drop(&mut self) {
        unsafe { ff::avcodec_parameters_free(&mut self.0) };
    }
}
