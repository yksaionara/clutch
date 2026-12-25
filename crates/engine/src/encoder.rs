//! Video and audio encoders built on libavcodec.
//!
//! Video frames are handed to the encoder as D3D11 textures (FFmpeg `AV_PIX_FMT_D3D11`
//! hardware frames that share our D3D11 device), so NVENC/AMF read directly from GPU memory.
//! Encoders that cannot take D3D11 frames fall back to a staging-texture readback.

use crate::av::{self, check, cstr, set_opt, CodecPar};
use crate::config::*;
use crate::d3d::{create_texture, Gpu, VENDOR_AMD, VENDOR_INTEL, VENDOR_NVIDIA};
use crate::packet::{Packet, StreamDesc, StreamKind};
use anyhow::{anyhow, Result};
use ffmpeg_sys_next as ff;
use std::ptr;
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_NV12;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Input {
    D3D11,
    Nv12,
    Yuv420p,
}

struct Candidate {
    name: &'static str,
    backend: EncoderBackend,
    inputs: &'static [Input],
}

fn candidates(codec: VideoCodec, backend: EncoderBackend, vendor: u32) -> Vec<Candidate> {
    use EncoderBackend as B;
    let hw_first: &[Input] = &[Input::D3D11];
    let qsv_inputs: &[Input] = &[Input::D3D11, Input::Nv12];
    let (nv, amf, qsv, mf, sw, sw_in): (&'static str, &'static str, &'static str, &'static str, &'static str, &'static [Input]) = match codec {
        VideoCodec::H264 => ("h264_nvenc", "h264_amf", "h264_qsv", "h264_mf", "libx264", &[Input::Nv12]),
        VideoCodec::Hevc => ("hevc_nvenc", "hevc_amf", "hevc_qsv", "hevc_mf", "libx265", &[Input::Yuv420p]),
        VideoCodec::Av1 => ("av1_nvenc", "av1_amf", "av1_qsv", "av1_mf", "libsvtav1", &[Input::Yuv420p]),
    };
    let all = [
        Candidate { name: nv, backend: B::Nvenc, inputs: hw_first },
        Candidate { name: amf, backend: B::Amf, inputs: hw_first },
        Candidate { name: qsv, backend: B::Qsv, inputs: qsv_inputs },
        Candidate { name: mf, backend: B::Mf, inputs: qsv_inputs },
        Candidate { name: sw, backend: B::Software, inputs: sw_in },
    ];
    let mut list: Vec<Candidate> = all.into_iter().filter(|c| backend == B::Auto || c.backend == backend).collect();
    if backend == B::Auto {
        let preferred = match vendor {
            VENDOR_NVIDIA => B::Nvenc,
            VENDOR_AMD => B::Amf,
            VENDOR_INTEL => B::Qsv,
            _ => B::Mf,
        };
        list.sort_by_key(|c| if c.backend == preferred { 0 } else if c.backend == B::Software { 2 } else { 1 });
    }
    list
}

enum Mode {
    Hardware,
    Download { nv12: ID3D11Texture2D, staging: ID3D11Texture2D, planar: bool },
}

pub struct VideoEncoder {
    ctx: *mut ff::AVCodecContext,
    hw_device: *mut ff::AVBufferRef,
    hw_frames: *mut ff::AVBufferRef,
    pkt: *mut ff::AVPacket,
    last: *mut ff::AVFrame,
    pending: *mut ff::AVFrame,
    mode: Mode,
    context: ID3D11DeviceContext,
    pub name: String,
    pub backend: EncoderBackend,
    pub hardware: bool,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

unsafe impl Send for VideoEncoder {}

/// The texture (and array slice) the next frame should be rendered into.
pub struct Surface {
    pub texture: ID3D11Texture2D,
    pub index: u32,
}

impl VideoEncoder {
    /// `sar` is the pixel shape players should apply; (1, 1) unless the source is stretched.
    pub fn open(gpu: &Gpu, cfg: &VideoConfig, width: u32, height: u32, sar: (u32, u32)) -> Result<Self> {
        av::init();
        let mut errors = Vec::new();
        for cand in candidates(cfg.codec, cfg.backend, gpu.adapter.vendor_id) {
            for &input in cand.inputs {
                match unsafe { Self::try_open(gpu, cfg, width, height, sar, &cand, input) } {
                    Ok(enc) => {
                        log::info!("video encoder: {} ({:?}) {}x{}@{}", enc.name, input, width, height, cfg.fps);
                        return Ok(enc);
                    }
                    Err(e) => {
                        log::debug!("encoder {} {:?} unavailable: {e:#}", cand.name, input);
                        errors.push(format!("{} ({:?}): {e}", cand.name, input));
                    }
                }
            }
        }
        Err(anyhow!("no usable video encoder for {:?}: {}", cfg.codec, errors.join("; ")))
    }

    unsafe fn try_open(gpu: &Gpu, cfg: &VideoConfig, width: u32, height: u32, sar: (u32, u32), cand: &Candidate, input: Input) -> Result<Self> {
        let name = cstr(cand.name);
        let codec = ff::avcodec_find_encoder_by_name(name.as_ptr());
        if codec.is_null() {
            return Err(anyhow!("not compiled in"));
        }
        let ctx = ff::avcodec_alloc_context3(codec);
        if ctx.is_null() {
            return Err(anyhow!("alloc context"));
        }
        let mut enc = VideoEncoder {
            ctx,
            hw_device: ptr::null_mut(),
            hw_frames: ptr::null_mut(),
            pkt: ff::av_packet_alloc(),
            last: ptr::null_mut(),
            pending: ptr::null_mut(),
            mode: Mode::Hardware,
            context: gpu.context.clone(),
            name: cand.name.to_string(),
            backend: cand.backend,
            hardware: cand.backend != EncoderBackend::Software,
            width,
            height,
            fps: cfg.fps,
        };
        let fps = cfg.fps.max(1) as i32;
        let c = &mut *ctx;
        c.width = width as i32;
        c.height = height as i32;
        c.sample_aspect_ratio = av::rational(sar.0 as i32, sar.1 as i32);
        c.time_base = av::rational(1, fps);
        c.framerate = av::rational(fps, 1);
        c.gop_size = ((cfg.keyint_sec.max(0.1) * fps as f32).round() as i32).max(1);
        c.max_b_frames = 0;
        c.flags |= ff::AV_CODEC_FLAG_GLOBAL_HEADER as i32;
        c.color_range = ff::AVColorRange::AVCOL_RANGE_MPEG;
        c.colorspace = ff::AVColorSpace::AVCOL_SPC_BT709;
        c.color_primaries = ff::AVColorPrimaries::AVCOL_PRI_BT709;
        c.color_trc = ff::AVColorTransferCharacteristic::AVCOL_TRC_BT709;
        let br = cfg.bitrate_kbps.max(500) as i64 * 1000;
        match cfg.rate_control {
            RateControl::Cbr => {
                c.bit_rate = br;
                c.rc_max_rate = br;
                c.rc_buffer_size = (br * 2) as i32;
            }
            RateControl::Vbr => {
                c.bit_rate = br;
                c.rc_max_rate = br * 3 / 2;
                c.rc_buffer_size = (br * 2) as i32;
            }
            RateControl::Cqp => {}
        }

        match input {
            Input::D3D11 => {
                enc.setup_hw_frames(gpu, width, height)?;
                c.pix_fmt = ff::AVPixelFormat::AV_PIX_FMT_D3D11;
                c.sw_pix_fmt = ff::AVPixelFormat::AV_PIX_FMT_NV12;
                c.hw_frames_ctx = ff::av_buffer_ref(enc.hw_frames);
            }
            Input::Nv12 | Input::Yuv420p => {
                c.pix_fmt = if input == Input::Nv12 { ff::AVPixelFormat::AV_PIX_FMT_NV12 } else { ff::AVPixelFormat::AV_PIX_FMT_YUV420P };
                let nv12 = create_texture(&gpu.device, width, height, DXGI_FORMAT_NV12, D3D11_BIND_RENDER_TARGET, D3D11_USAGE_DEFAULT, D3D11_CPU_ACCESS_FLAG(0))?;
                let staging = create_texture(&gpu.device, width, height, DXGI_FORMAT_NV12, D3D11_BIND_FLAG(0), D3D11_USAGE_STAGING, D3D11_CPU_ACCESS_READ)?;
                enc.mode = Mode::Download { nv12, staging, planar: input == Input::Yuv420p };
                if cand.backend == EncoderBackend::Software {
                    c.thread_count = 0;
                }
            }
        }

        let p = c.priv_data;
        let q = cfg.cq.clamp(1, 51).to_string();
        match cand.backend {
            EncoderBackend::Nvenc => {
                let preset = match cfg.speed {
                    EncoderSpeed::Fastest => "p1",
                    EncoderSpeed::Fast => "p3",
                    EncoderSpeed::Balanced => "p4",
                    EncoderSpeed::Quality => "p5",
                    EncoderSpeed::Best => "p7",
                };
                set_opt(p, "preset", preset);
                set_opt(p, "tune", "hq");
                set_opt(p, "forced-idr", "1");
                set_opt(p, "zerolatency", "1");
                set_opt(p, "b_ref_mode", "disabled");
                match cfg.rate_control {
                    RateControl::Cbr => {
                        set_opt(p, "rc", "cbr");
                    }
                    RateControl::Vbr => {
                        set_opt(p, "rc", "vbr");
                    }
                    RateControl::Cqp => {
                        set_opt(p, "rc", "constqp");
                        set_opt(p, "qp", &q);
                    }
                }
                if matches!(cfg.speed, EncoderSpeed::Quality | EncoderSpeed::Best) {
                    set_opt(p, "spatial-aq", "1");
                }
            }
            EncoderBackend::Amf => {
                let quality = match cfg.speed {
                    EncoderSpeed::Fastest | EncoderSpeed::Fast => "speed",
                    EncoderSpeed::Balanced => "balanced",
                    _ => "quality",
                };
                set_opt(p, "quality", quality);
                set_opt(p, "usage", "transcoding");
                match cfg.rate_control {
                    RateControl::Cbr => {
                        set_opt(p, "rc", "cbr");
                    }
                    RateControl::Vbr => {
                        set_opt(p, "rc", "vbr_peak");
                    }
                    RateControl::Cqp => {
                        set_opt(p, "rc", "cqp");
                        set_opt(p, "qp_i", &q);
                        set_opt(p, "qp_p", &q);
                    }
                }
            }
            EncoderBackend::Qsv => {
                let preset = match cfg.speed {
                    EncoderSpeed::Fastest => "veryfast",
                    EncoderSpeed::Fast => "faster",
                    EncoderSpeed::Balanced => "medium",
                    EncoderSpeed::Quality => "slow",
                    EncoderSpeed::Best => "veryslow",
                };
                set_opt(p, "preset", preset);
                if cfg.rate_control == RateControl::Cqp {
                    c.global_quality = cfg.cq as i32;
                }
            }
            EncoderBackend::Mf => {
                set_opt(p, "hw_encoding", "1");
                set_opt(p, "scenario", "display_remoting");
                match cfg.rate_control {
                    RateControl::Cbr => {
                        set_opt(p, "rate_control", "cbr");
                    }
                    RateControl::Vbr => {
                        set_opt(p, "rate_control", "pc_vbr");
                    }
                    RateControl::Cqp => {
                        set_opt(p, "rate_control", "quality");
                        set_opt(p, "quality", &(100 - cfg.cq.min(51) * 2).to_string());
                    }
                }
            }
            EncoderBackend::Software | EncoderBackend::Auto => {
                if cand.name == "libsvtav1" {
                    let preset = match cfg.speed {
                        EncoderSpeed::Fastest => "12",
                        EncoderSpeed::Fast => "11",
                        EncoderSpeed::Balanced => "10",
                        EncoderSpeed::Quality => "8",
                        EncoderSpeed::Best => "6",
                    };
                    set_opt(p, "preset", preset);
                } else {
                    let preset = match cfg.speed {
                        EncoderSpeed::Fastest => "ultrafast",
                        EncoderSpeed::Fast => "superfast",
                        EncoderSpeed::Balanced => "veryfast",
                        EncoderSpeed::Quality => "faster",
                        EncoderSpeed::Best => "medium",
                    };
                    set_opt(p, "preset", preset);
                    // Without this the last second or so is still inside the encoder when a clip is saved.
                    set_opt(p, "tune", "zerolatency");
                }
                if cfg.rate_control == RateControl::Cqp {
                    set_opt(p, "crf", &q);
                }
            }
        }

        let r = ff::avcodec_open2(ctx, ptr::null(), ptr::null_mut());
        if r < 0 {
            // Drop impl releases everything allocated so far.
            let e = av::err_string(r);
            drop(enc);
            return Err(anyhow!("avcodec_open2: {e}"));
        }
        if input != Input::D3D11 && cand.backend != EncoderBackend::Software {
            enc.hardware = true;
        }
        Ok(enc)
    }

    unsafe fn setup_hw_frames(&mut self, gpu: &Gpu, width: u32, height: u32) -> Result<()> {
        let dev = ff::av_hwdevice_ctx_alloc(ff::AVHWDeviceType::AV_HWDEVICE_TYPE_D3D11VA);
        if dev.is_null() {
            return Err(anyhow!("av_hwdevice_ctx_alloc"));
        }
        self.hw_device = dev;
        let hwctx = (*((*dev).data as *mut ff::AVHWDeviceContext)).hwctx as *mut ff::AVD3D11VADeviceContext;
        // FFmpeg takes ownership of one reference.
        let device = gpu.device.clone();
        (*hwctx).device = device.as_raw() as *mut _;
        std::mem::forget(device);
        check(ff::av_hwdevice_ctx_init(dev), "av_hwdevice_ctx_init")?;

        let frames = ff::av_hwframe_ctx_alloc(dev);
        if frames.is_null() {
            return Err(anyhow!("av_hwframe_ctx_alloc"));
        }
        self.hw_frames = frames;
        let fctx = &mut *((*frames).data as *mut ff::AVHWFramesContext);
        fctx.format = ff::AVPixelFormat::AV_PIX_FMT_D3D11;
        fctx.sw_format = ff::AVPixelFormat::AV_PIX_FMT_NV12;
        fctx.width = width as i32;
        fctx.height = height as i32;
        // 0 = textures allocated on demand and recycled, so VRAM use adapts to the encoder's
        // actual queue depth instead of a fixed large array.
        fctx.initial_pool_size = 0;
        let d3d = &mut *(fctx.hwctx as *mut ff::AVD3D11VAFramesContext);
        d3d.BindFlags = (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32;
        check(ff::av_hwframe_ctx_init(frames), "av_hwframe_ctx_init")?;
        Ok(())
    }

    /// Returns a surface to render the next frame into.
    pub fn acquire(&mut self) -> Result<Surface> {
        unsafe {
            if !self.pending.is_null() {
                ff::av_frame_free(&mut self.pending);
            }
            match &self.mode {
                Mode::Hardware => {
                    let frame = ff::av_frame_alloc();
                    let r = ff::av_hwframe_get_buffer(self.hw_frames, frame, 0);
                    if r < 0 {
                        let mut f = frame;
                        ff::av_frame_free(&mut f);
                        return Err(anyhow!("av_hwframe_get_buffer: {}", av::err_string(r)));
                    }
                    let raw = (*frame).data[0] as *mut std::ffi::c_void;
                    let index = (*frame).data[1] as usize as u32;
                    let tex = ID3D11Texture2D::from_raw_borrowed(&raw).ok_or_else(|| anyhow!("null texture"))?.clone();
                    self.pending = frame;
                    Ok(Surface { texture: tex, index })
                }
                Mode::Download { nv12, .. } => Ok(Surface { texture: nv12.clone(), index: 0 }),
            }
        }
    }

    /// Encodes the frame previously rendered into the surface from `acquire`.
    pub fn submit(&mut self, pts: i64, force_key: bool, out: &mut dyn FnMut(Packet)) -> Result<()> {
        unsafe {
            let frame = match &self.mode {
                Mode::Hardware => {
                    let f = self.pending;
                    if f.is_null() {
                        return Err(anyhow!("submit without acquire"));
                    }
                    self.pending = ptr::null_mut();
                    f
                }
                Mode::Download { nv12, staging, planar } => self.download(nv12.clone(), staging.clone(), *planar)?,
            };
            if !self.last.is_null() {
                ff::av_frame_free(&mut self.last);
            }
            self.last = ff::av_frame_clone(frame);
            self.send(frame, pts, force_key, out)
        }
    }

    /// Re-encodes the previous frame (used when the screen content did not change).
    pub fn repeat(&mut self, pts: i64, force_key: bool, out: &mut dyn FnMut(Packet)) -> Result<bool> {
        unsafe {
            if self.last.is_null() {
                return Ok(false);
            }
            let frame = ff::av_frame_clone(self.last);
            self.send(frame, pts, force_key, out)?;
            Ok(true)
        }
    }

    unsafe fn send(&mut self, mut frame: *mut ff::AVFrame, pts: i64, force_key: bool, out: &mut dyn FnMut(Packet)) -> Result<()> {
        (*frame).pts = pts;
        (*frame).pict_type = if force_key { ff::AVPictureType::AV_PICTURE_TYPE_I } else { ff::AVPictureType::AV_PICTURE_TYPE_NONE };
        if force_key {
            (*frame).flags |= ff::AV_FRAME_FLAG_KEY as i32;
        } else {
            (*frame).flags &= !(ff::AV_FRAME_FLAG_KEY as i32);
        }
        let r = ff::avcodec_send_frame(self.ctx, frame);
        ff::av_frame_free(&mut frame);
        check(r, "avcodec_send_frame")?;
        self.drain(out)
    }

    unsafe fn download(&mut self, nv12: ID3D11Texture2D, staging: ID3D11Texture2D, planar: bool) -> Result<*mut ff::AVFrame> {
        self.context.CopyResource(&staging, &nv12);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        self.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
        let frame = ff::av_frame_alloc();
        (*frame).format = if planar { ff::AVPixelFormat::AV_PIX_FMT_YUV420P as i32 } else { ff::AVPixelFormat::AV_PIX_FMT_NV12 as i32 };
        (*frame).width = self.width as i32;
        (*frame).height = self.height as i32;
        let r = ff::av_frame_get_buffer(frame, 0);
        if r < 0 {
            self.context.Unmap(&staging, 0);
            let mut f = frame;
            ff::av_frame_free(&mut f);
            return Err(anyhow!("av_frame_get_buffer"));
        }
        let (w, h) = (self.width as usize, self.height as usize);
        let src = mapped.pData as *const u8;
        let pitch = mapped.RowPitch as usize;
        let f = &mut *frame;
        for y in 0..h {
            ptr::copy_nonoverlapping(src.add(y * pitch), f.data[0].add(y * f.linesize[0] as usize), w);
        }
        let uv = src.add(pitch * h);
        if planar {
            for y in 0..h / 2 {
                let row = uv.add(y * pitch);
                let du = f.data[1].add(y * f.linesize[1] as usize);
                let dv = f.data[2].add(y * f.linesize[2] as usize);
                for x in 0..w / 2 {
                    *du.add(x) = *row.add(2 * x);
                    *dv.add(x) = *row.add(2 * x + 1);
                }
            }
        } else {
            for y in 0..h / 2 {
                ptr::copy_nonoverlapping(uv.add(y * pitch), f.data[1].add(y * f.linesize[1] as usize), w);
            }
        }
        self.context.Unmap(&staging, 0);
        Ok(frame)
    }

    unsafe fn drain(&mut self, out: &mut dyn FnMut(Packet)) -> Result<()> {
        let fps = self.fps.max(1) as i64;
        loop {
            let r = ff::avcodec_receive_packet(self.ctx, self.pkt);
            if r == av::EAGAIN || r == ff::AVERROR_EOF {
                return Ok(());
            }
            check(r, "avcodec_receive_packet")?;
            let p = &*self.pkt;
            let data = std::slice::from_raw_parts(p.data, p.size as usize).to_vec();
            let pts = if p.pts == ff::AV_NOPTS_VALUE { 0 } else { p.pts };
            out(Packet {
                stream: 0,
                part: 0,
                key: p.flags & ff::AV_PKT_FLAG_KEY as i32 != 0,
                pts,
                dts: if p.dts == ff::AV_NOPTS_VALUE { pts } else { p.dts },
                duration: if p.duration > 0 { p.duration } else { 1 },
                time_us: pts * 1_000_000 / fps,
                data,
            });
            ff::av_packet_unref(self.pkt);
        }
    }

    pub fn flush(&mut self, out: &mut dyn FnMut(Packet)) {
        unsafe {
            ff::avcodec_send_frame(self.ctx, ptr::null());
            let _ = self.drain(out);
        }
    }

    pub fn stream_desc(&self) -> Result<StreamDesc> {
        Ok(StreamDesc {
            kind: StreamKind::Video,
            par: unsafe { CodecPar::from_context(self.ctx)? },
            time_base: (1, self.fps as i32),
            title: "Video".into(),
            default: true,
        })
    }
}

impl Drop for VideoEncoder {
    fn drop(&mut self) {
        unsafe {
            if !self.pending.is_null() {
                ff::av_frame_free(&mut self.pending);
            }
            if !self.last.is_null() {
                ff::av_frame_free(&mut self.last);
            }
            if !self.ctx.is_null() {
                ff::avcodec_free_context(&mut self.ctx);
            }
            if !self.pkt.is_null() {
                ff::av_packet_free(&mut self.pkt);
            }
            if !self.hw_frames.is_null() {
                ff::av_buffer_unref(&mut self.hw_frames);
            }
            if !self.hw_device.is_null() {
                ff::av_buffer_unref(&mut self.hw_device);
            }
        }
    }
}

/// Probes which video encoders can actually be opened on this machine.
pub fn probe_encoders(gpu: &Gpu) -> Vec<(VideoCodec, EncoderBackend, String)> {
    let mut found = Vec::new();
    for codec in [VideoCodec::H264, VideoCodec::Hevc, VideoCodec::Av1] {
        for backend in [EncoderBackend::Nvenc, EncoderBackend::Amf, EncoderBackend::Qsv, EncoderBackend::Mf, EncoderBackend::Software] {
            let cfg = VideoConfig { codec, backend, fps: 30, ..Default::default() };
            if let Ok(e) = VideoEncoder::open(gpu, &cfg, 1280, 720, (1, 1)) {
                found.push((codec, backend, e.name.clone()));
            }
        }
    }
    found
}

/// AAC encoder for one audio stream (48 kHz stereo).
pub struct AudioEncoder {
    ctx: *mut ff::AVCodecContext,
    frame: *mut ff::AVFrame,
    pkt: *mut ff::AVPacket,
    pub stream: u8,
    pub frame_size: usize,
    next_pts: i64,
}

unsafe impl Send for AudioEncoder {}

pub const SAMPLE_RATE: u32 = 48_000;

impl AudioEncoder {
    pub fn open(stream: u8, bitrate_kbps: u32) -> Result<Self> {
        unsafe {
            let codec = ff::avcodec_find_encoder(ff::AVCodecID::AV_CODEC_ID_AAC);
            if codec.is_null() {
                return Err(anyhow!("AAC encoder missing"));
            }
            let ctx = ff::avcodec_alloc_context3(codec);
            let c = &mut *ctx;
            c.sample_rate = SAMPLE_RATE as i32;
            c.sample_fmt = ff::AVSampleFormat::AV_SAMPLE_FMT_FLTP;
            ff::av_channel_layout_default(&mut c.ch_layout, 2);
            c.bit_rate = bitrate_kbps.clamp(64, 512) as i64 * 1000;
            c.time_base = av::rational(1, SAMPLE_RATE as i32);
            c.flags |= ff::AV_CODEC_FLAG_GLOBAL_HEADER as i32;
            let mut ctx_mut = ctx;
            let r = ff::avcodec_open2(ctx, ptr::null(), ptr::null_mut());
            if r < 0 {
                ff::avcodec_free_context(&mut ctx_mut);
                return Err(anyhow!("open AAC: {}", av::err_string(r)));
            }
            let frame_size = if c.frame_size > 0 { c.frame_size as usize } else { 1024 };
            let frame = ff::av_frame_alloc();
            (*frame).nb_samples = frame_size as i32;
            (*frame).format = ff::AVSampleFormat::AV_SAMPLE_FMT_FLTP as i32;
            (*frame).sample_rate = SAMPLE_RATE as i32;
            ff::av_channel_layout_default(&mut (*frame).ch_layout, 2);
            check(ff::av_frame_get_buffer(frame, 0), "audio frame buffer")?;
            Ok(Self { ctx, frame, pkt: ff::av_packet_alloc(), stream, frame_size, next_pts: 0 })
        }
    }

    /// Encodes one frame of interleaved stereo samples (`frame_size * 2` floats) at sample
    /// position `pos` (in samples since the clock origin).
    pub fn encode(&mut self, interleaved: &[f32], pos: i64, out: &mut dyn FnMut(Packet)) -> Result<()> {
        unsafe {
            check(ff::av_frame_make_writable(self.frame), "make writable")?;
            let f = &mut *self.frame;
            let l = std::slice::from_raw_parts_mut(f.data[0] as *mut f32, self.frame_size);
            let r = std::slice::from_raw_parts_mut(f.data[1] as *mut f32, self.frame_size);
            for i in 0..self.frame_size {
                l[i] = interleaved.get(2 * i).copied().unwrap_or(0.0);
                r[i] = interleaved.get(2 * i + 1).copied().unwrap_or(0.0);
            }
            f.pts = pos;
            self.next_pts = pos + self.frame_size as i64;
            check(ff::avcodec_send_frame(self.ctx, self.frame), "audio send_frame")?;
            self.drain(out)
        }
    }

    unsafe fn drain(&mut self, out: &mut dyn FnMut(Packet)) -> Result<()> {
        loop {
            let r = ff::avcodec_receive_packet(self.ctx, self.pkt);
            if r == av::EAGAIN || r == ff::AVERROR_EOF {
                return Ok(());
            }
            check(r, "audio receive_packet")?;
            let p = &*self.pkt;
            let pts = if p.pts == ff::AV_NOPTS_VALUE { self.next_pts } else { p.pts };
            out(Packet {
                stream: self.stream,
                key: true,
                part: 0,
                pts,
                dts: if p.dts == ff::AV_NOPTS_VALUE { pts } else { p.dts },
                duration: if p.duration > 0 { p.duration } else { self.frame_size as i64 },
                time_us: pts * 1_000_000 / SAMPLE_RATE as i64,
                data: std::slice::from_raw_parts(p.data, p.size as usize).to_vec(),
            });
            ff::av_packet_unref(self.pkt);
        }
    }

    pub fn flush(&mut self, out: &mut dyn FnMut(Packet)) {
        unsafe {
            ff::avcodec_send_frame(self.ctx, ptr::null());
            let _ = self.drain(out);
        }
    }

    pub fn stream_desc(&self, title: &str, default: bool) -> Result<StreamDesc> {
        Ok(StreamDesc {
            kind: StreamKind::Audio,
            par: unsafe { CodecPar::from_context(self.ctx)? },
            time_base: (1, SAMPLE_RATE as i32),
            title: title.to_string(),
            default,
        })
    }
}

impl Drop for AudioEncoder {
    fn drop(&mut self) {
        unsafe {
            ff::av_frame_free(&mut self.frame);
            ff::av_packet_free(&mut self.pkt);
            ff::avcodec_free_context(&mut self.ctx);
        }
    }
}
