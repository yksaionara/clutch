//! GPU colour conversion and scaling with the D3D11 Video Processor.
//!
//! Converts the captured BGRA frame into NV12 (BT.709, limited range) at the output
//! resolution, letterboxing if the shape on screen differs. Runs on the GPU's video processing
//! hardware, so there is no CPU readback and almost no 3D-engine load.

use anyhow::{anyhow, Result};
use std::collections::HashMap;
use windows::core::Interface;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;

pub struct Converter {
    vdev: ID3D11VideoDevice,
    vctx: ID3D11VideoContext,
    enumerator: ID3D11VideoProcessorEnumerator,
    vp: ID3D11VideoProcessor,
    pub in_w: u32,
    pub in_h: u32,
    pub out_w: u32,
    pub out_h: u32,
    dst: RECT,
    in_views: Vec<(usize, ID3D11VideoProcessorInputView)>,
    out_views: HashMap<(usize, u32), ID3D11VideoProcessorOutputView>,
}

unsafe impl Send for Converter {}

/// Computes the largest rectangle that shows the source undistorted in the output. `sa` and
/// `da` are the shapes (width / height) the source and the output have when displayed, which
/// differ from their pixel counts for stretched resolutions.
pub fn fit_rect(sa: f64, da: f64, out_w: u32, out_h: u32) -> RECT {
    let (w, h) = if (sa - da).abs() < 0.01 {
        (out_w, out_h)
    } else if sa > da {
        (out_w, ((out_h as f64 * da / sa).round() as u32).min(out_h))
    } else {
        (((out_w as f64 * sa / da).round() as u32).min(out_w), out_h)
    };
    let x = (out_w - w) / 2;
    let y = (out_h - h) / 2;
    RECT { left: x as i32, top: y as i32, right: (x + w) as i32, bottom: (y + h) as i32 }
}

impl Converter {
    /// `src_aspect` and `out_aspect` are the displayed shapes, see `fit_rect`.
    #[allow(clippy::too_many_arguments)]
    pub fn new(device: &ID3D11Device, context: &ID3D11DeviceContext, in_w: u32, in_h: u32, src_aspect: f64, out_w: u32, out_h: u32, out_aspect: f64, fps: u32) -> Result<Self> {
        let vdev: ID3D11VideoDevice = device.cast()?;
        let vctx: ID3D11VideoContext = context.cast()?;
        let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: DXGI_RATIONAL { Numerator: fps, Denominator: 1 },
            InputWidth: in_w,
            InputHeight: in_h,
            OutputFrameRate: DXGI_RATIONAL { Numerator: fps, Denominator: 1 },
            OutputWidth: out_w,
            OutputHeight: out_h,
            Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
        };
        let enumerator = unsafe { vdev.CreateVideoProcessorEnumerator(&desc)? };
        let vp = unsafe { vdev.CreateVideoProcessor(&enumerator, 0)? };
        unsafe {
            vctx.VideoProcessorSetStreamAutoProcessingMode(&vp, 0, false);
            vctx.VideoProcessorSetStreamFrameFormat(&vp, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            // Black in limited-range YCbCr.
            let black = D3D11_VIDEO_COLOR {
                Anonymous: D3D11_VIDEO_COLOR_0 { YCbCr: D3D11_VIDEO_COLOR_YCbCrA { Y: 0.0625, Cb: 0.5, Cr: 0.5, A: 1.0 } },
            };
            vctx.VideoProcessorSetOutputBackgroundColor(&vp, true, &black);
            if let Ok(v1) = vctx.cast::<ID3D11VideoContext1>() {
                v1.VideoProcessorSetStreamColorSpace1(&vp, 0, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
                v1.VideoProcessorSetOutputColorSpace1(&vp, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
            } else {
                // Bitfield: Usage=0, RGB_Range=0 (full), YCbCr_Matrix=1 (BT.709), Nominal_Range=1 (16-235)
                let cs = D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: (1 << 2) | (1 << 4) };
                vctx.VideoProcessorSetOutputColorSpace(&vp, &cs);
            }
            let full = RECT { left: 0, top: 0, right: out_w as i32, bottom: out_h as i32 };
            vctx.VideoProcessorSetOutputTargetRect(&vp, true, Some(&full));
        }
        Ok(Self { vdev, vctx, enumerator, vp, in_w, in_h, out_w, out_h, dst: fit_rect(src_aspect, out_aspect, out_w, out_h), in_views: Vec::new(), out_views: HashMap::new() })
    }

    fn input_view(&mut self, tex: &ID3D11Texture2D) -> Result<ID3D11VideoProcessorInputView> {
        let key = tex.as_raw() as usize;
        if let Some((_, v)) = self.in_views.iter().find(|(k, _)| *k == key) {
            return Ok(v.clone());
        }
        let desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: 0 } },
        };
        let mut view = None;
        unsafe { self.vdev.CreateVideoProcessorInputView(tex, &self.enumerator, &desc, Some(&mut view))? };
        let view = view.ok_or_else(|| anyhow!("null input view"))?;
        if self.in_views.len() > 4 {
            self.in_views.remove(0);
        }
        self.in_views.push((key, view.clone()));
        Ok(view)
    }

    fn output_view(&mut self, tex: &ID3D11Texture2D, index: u32) -> Result<ID3D11VideoProcessorOutputView> {
        let key = (tex.as_raw() as usize, index);
        if let Some(v) = self.out_views.get(&key) {
            return Ok(v.clone());
        }
        let mut tdesc = D3D11_TEXTURE2D_DESC::default();
        unsafe { tex.GetDesc(&mut tdesc) };
        let desc = if tdesc.ArraySize > 1 {
            D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2DARRAY,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2DArray: D3D11_TEX2D_ARRAY_VPOV { MipSlice: 0, FirstArraySlice: index, ArraySize: 1 },
                },
            }
        } else {
            D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 } },
            }
        };
        let mut view = None;
        unsafe { self.vdev.CreateVideoProcessorOutputView(tex, &self.enumerator, &desc, Some(&mut view))? };
        let view = view.ok_or_else(|| anyhow!("null output view"))?;
        if self.out_views.len() > 64 {
            self.out_views.clear();
        }
        self.out_views.insert(key, view.clone());
        Ok(view)
    }

    /// Converts `input` (BGRA, `in_w`x`in_h` or smaller) into slice `index` of `output` (NV12).
    pub fn convert(&mut self, input: &ID3D11Texture2D, src_w: u32, src_h: u32, output: &ID3D11Texture2D, index: u32) -> Result<()> {
        let iv = self.input_view(input)?;
        let ov = self.output_view(output, index)?;
        let src = RECT { left: 0, top: 0, right: src_w as i32, bottom: src_h as i32 };
        unsafe {
            self.vctx.VideoProcessorSetStreamSourceRect(&self.vp, 0, true, Some(&src));
            self.vctx.VideoProcessorSetStreamDestRect(&self.vp, 0, true, Some(&self.dst));
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: std::mem::ManuallyDrop::new(Some(iv)),
                ..Default::default()
            };
            let r = self.vctx.VideoProcessorBlt(&self.vp, &ov, 0, std::slice::from_ref(&stream));
            std::mem::ManuallyDrop::drop(&mut stream.pInputSurface);
            r?;
        }
        Ok(())
    }

    pub fn reset_views(&mut self) {
        self.in_views.clear();
        self.out_views.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(src: f64, out: f64, w: u32, h: u32) -> (i32, i32, i32, i32) {
        let r = fit_rect(src, out, w, h);
        (r.left, r.top, r.right, r.bottom)
    }

    #[test]
    fn stretched_game_fills_the_frame_without_bars() {
        let wide = 16.0 / 9.0;
        let stretched = 1568.0 * (60.0 / 49.0) / 1080.0;
        // Recorder started at 1568x1080, and recorder started before the game changed mode.
        assert_eq!(rect(stretched, stretched, 1568, 1080), (0, 0, 1568, 1080));
        assert_eq!(rect(stretched, wide, 1920, 1080), (0, 0, 1920, 1080));
        // Alt-tab back to a 2560x1440 desktop while recording 1568x1080.
        assert_eq!(rect(wide, stretched, 1568, 1080), (0, 0, 1568, 1080));
    }

    #[test]
    fn genuinely_different_shapes_still_get_bars() {
        assert_eq!(rect(4.0 / 3.0, 16.0 / 9.0, 1920, 1080), (240, 0, 1680, 1080));
        assert_eq!(rect(16.0 / 9.0, 4.0 / 3.0, 1440, 1080), (0, 135, 1440, 945));
    }
}
