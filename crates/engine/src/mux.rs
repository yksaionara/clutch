//! MP4 writer (libavformat).
//!
//! Clips are written with `+faststart` (moov at the front) so they stream instantly in
//! browsers and phones. Long recordings use fragmented MP4 so a crash or power loss never
//! leaves an unplayable file: every fragment already on disk stays decodable.

use crate::av::{self, check, cstr, rational};
use crate::packet::{Packet, StreamDesc, StreamKind};
use anyhow::{anyhow, Result};
use ffmpeg_sys_next as ff;
use std::path::Path;
use std::ptr;

pub struct Mp4Writer {
    fmt: *mut ff::AVFormatContext,
    pkt: *mut ff::AVPacket,
    enc_tb: Vec<ff::AVRational>,
    header_written: bool,
    finished: bool,
    pub bytes_hint: u64,
}

unsafe impl Send for Mp4Writer {}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mp4Mode {
    /// Regular MP4 with the index moved to the front after writing.
    FastStart,
    /// Fragmented MP4, crash-safe, used for long recordings.
    Fragmented,
}

impl Mp4Writer {
    pub fn create(path: &Path, streams: &[StreamDesc], mode: Mp4Mode) -> Result<Self> {
        av::init();
        unsafe {
            let path_c = cstr(&path.to_string_lossy());
            let mut fmt: *mut ff::AVFormatContext = ptr::null_mut();
            let mp4 = cstr("mp4");
            check(ff::avformat_alloc_output_context2(&mut fmt, ptr::null(), mp4.as_ptr(), path_c.as_ptr()), "alloc output")?;
            let mut w = Mp4Writer { fmt, pkt: ff::av_packet_alloc(), enc_tb: Vec::new(), header_written: false, finished: false, bytes_hint: 0 };
            for s in streams {
                let st = ff::avformat_new_stream(fmt, ptr::null());
                if st.is_null() {
                    return Err(anyhow!("avformat_new_stream"));
                }
                check(ff::avcodec_parameters_copy((*st).codecpar, s.par.0), "codecpar copy")?;
                (*(*st).codecpar).codec_tag = 0;
                (*st).time_base = rational(s.time_base.0, s.time_base.1);
                if s.kind == StreamKind::Video {
                    (*st).avg_frame_rate = rational(s.time_base.1, s.time_base.0);
                    // Stretched resolutions: tells players which shape to show the video in.
                    (*st).sample_aspect_ratio = (*(*st).codecpar).sample_aspect_ratio;
                }
                (*st).disposition = if s.default { ff::AV_DISPOSITION_DEFAULT as i32 } else { 0 };
                // handler_name is what players show as the MP4 track name.
                let v = cstr(&s.title);
                let k = cstr("handler_name");
                ff::av_dict_set(&mut (*st).metadata, k.as_ptr(), v.as_ptr(), 0);
                w.enc_tb.push(rational(s.time_base.0, s.time_base.1));
            }
            let enc = cstr("encoder");
            let encv = cstr("Clutch");
            ff::av_dict_set(&mut (*fmt).metadata, enc.as_ptr(), encv.as_ptr(), 0);
            check(ff::avio_open(&mut (*fmt).pb, path_c.as_ptr(), ff::AVIO_FLAG_WRITE as i32), "avio_open")?;
            let mut opts: *mut ff::AVDictionary = ptr::null_mut();
            let mf = cstr("movflags");
            let flags = cstr(match mode {
                Mp4Mode::FastStart => "+faststart",
                Mp4Mode::Fragmented => "+frag_keyframe+empty_moov+default_base_moof",
            });
            ff::av_dict_set(&mut opts, mf.as_ptr(), flags.as_ptr(), 0);
            if mode == Mp4Mode::Fragmented {
                // Fragment at least every 2 seconds so very little is lost on a crash.
                let k = cstr("frag_duration");
                let v = cstr("2000000");
                ff::av_dict_set(&mut opts, k.as_ptr(), v.as_ptr(), 0);
            }
            let r = ff::avformat_write_header(fmt, &mut opts);
            ff::av_dict_free(&mut opts);
            check(r, "avformat_write_header")?;
            w.header_written = true;
            Ok(w)
        }
    }

    /// Writes a packet. `pts`/`dts` must already be relative to the start of this file, in the
    /// encoder time base of the packet's stream.
    pub fn write(&mut self, p: &Packet, pts: i64, dts: i64) -> Result<()> {
        unsafe {
            let idx = p.stream as usize;
            if idx >= self.enc_tb.len() {
                return Ok(());
            }
            check(ff::av_new_packet(self.pkt, p.data.len() as i32), "av_new_packet")?;
            ptr::copy_nonoverlapping(p.data.as_ptr(), (*self.pkt).data, p.data.len());
            let pk = &mut *self.pkt;
            pk.stream_index = idx as i32;
            pk.pts = pts;
            pk.dts = dts;
            pk.duration = p.duration;
            pk.flags = if p.key { ff::AV_PKT_FLAG_KEY as i32 } else { 0 };
            let st = *(*self.fmt).streams.add(idx);
            ff::av_packet_rescale_ts(self.pkt, self.enc_tb[idx], (*st).time_base);
            self.bytes_hint += p.data.len() as u64;
            let r = ff::av_interleaved_write_frame(self.fmt, self.pkt);
            check(r, "write frame")?;
            Ok(())
        }
    }

    pub fn finish(mut self) -> Result<()> {
        self.finish_inner()
    }

    fn finish_inner(&mut self) -> Result<()> {
        if self.finished {
            return Ok(());
        }
        self.finished = true;
        unsafe {
            let mut res = Ok(());
            if self.header_written {
                res = check(ff::av_write_trailer(self.fmt), "write trailer").map(|_| ());
            }
            if !(*self.fmt).pb.is_null() {
                ff::avio_closep(&mut (*self.fmt).pb);
            }
            res
        }
    }
}

impl Drop for Mp4Writer {
    fn drop(&mut self) {
        let _ = self.finish_inner();
        unsafe {
            ff::avformat_free_context(self.fmt);
            ff::av_packet_free(&mut self.pkt);
        }
    }
}

/// Rebases packets so a file starts at `start_us`, keeping streams aligned.
pub struct Rebaser {
    /// Start in each stream's own time base.
    starts: Vec<i64>,
    last_dts: Vec<i64>,
}

impl Rebaser {
    pub fn new(streams: &[StreamDesc], start_us: i64) -> Self {
        let starts = streams
            .iter()
            .map(|s| {
                let (num, den) = s.time_base;
                // start_us * den / (num * 1e6), rounded
                ((start_us as i128 * den as i128 + (num as i128 * 500_000)) / (num as i128 * 1_000_000)) as i64
            })
            .collect();
        Self { starts, last_dts: vec![i64::MIN; streams.len()] }
    }

    /// Returns rebased (pts, dts) or None if the packet lies before the start.
    pub fn rebase(&mut self, p: &Packet) -> Option<(i64, i64)> {
        let i = p.stream as usize;
        let s = *self.starts.get(i)?;
        if p.pts < s {
            return None;
        }
        let pts = p.pts - s;
        let mut dts = (p.dts - s).min(pts);
        if dts <= self.last_dts[i] {
            dts = self.last_dts[i] + 1;
            if dts > pts {
                return None;
            }
        }
        self.last_dts[i] = dts;
        Some((pts, dts))
    }
}
