//! The graphics card: textures, and the video processor that resizes and converts pictures without using the CPU.

use std::mem::ManuallyDrop;

use anyhow::{Context as _, Result};
use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::{IDXGIAdapter, IDXGIDevice};
use windows::core::Interface;

/// One graphics device and the context that draws with it.
pub struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    video: ID3D11VideoDevice,
    video_context: ID3D11VideoContext1,
}

/// The highest priority there is.
const FIRST: i32 = 7;

impl Gpu {
    pub fn new() -> Result<Self> {
        let mut device = None;
        let mut context = None;
        unsafe {
            D3D11CreateDevice(
                None::<&IDXGIAdapter>,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }
        .context("this PC has no graphics device that can handle video")?;
        let device = device.context("Windows made no graphics device")?;
        let context = context.context("Windows made no graphics context")?;
        // Screen capture and the video encoder use the device from their own threads.
        let threads: ID3D11Multithread = context.cast()?;
        unsafe {
            let _ = threads.SetMultithreadProtected(true);
            // Our few pictures go ahead of a game that keeps the graphics card busy. It hardly notices them.
            let _ = device.cast::<IDXGIDevice>()?.SetGPUThreadPriority(FIRST);
        }
        Ok(Self { video: device.cast()?, video_context: context.cast()?, device, context })
    }

    pub fn texture(&self, width: u32, height: u32, format: DXGI_FORMAT) -> Result<ID3D11Texture2D> {
        let description = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut texture = None;
        unsafe { self.device.CreateTexture2D(&description, None, Some(&mut texture))? };
        texture.context("Windows made no texture")
    }

    /// Copies a texture back to ordinary memory and passes it, with how far apart its rows start, to `read`.
    pub fn read<T>(&self, texture: &ID3D11Texture2D, read: impl FnOnce(&[u8], usize) -> T) -> Result<T> {
        let mut description = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut description) };
        description.Usage = D3D11_USAGE_STAGING;
        description.BindFlags = 0;
        description.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        description.MiscFlags = 0;
        let mut staging = None;
        unsafe { self.device.CreateTexture2D(&description, None, Some(&mut staging))? };
        let staging = staging.context("Windows made no texture to read back into")?;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            self.context.CopyResource(&staging, texture);
            self.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
        }
        let (width, height, apart) =
            (description.Width as usize, description.Height as usize, mapped.RowPitch as usize);
        let (row, rows) = match description.Format {
            // The colours follow the brightness, in half as many rows.
            DXGI_FORMAT_NV12 => (width, height + height / 2),
            _ => (width * 4, height),
        };
        let value = (!mapped.pData.is_null() && apart >= row && rows > 0).then(|| {
            // SAFETY: Windows has `rows` rows there until `Unmap`, each `apart` after the one before. The last ends with
            // what is in it. Nobody else has this texture, so nothing changes meanwhile.
            read(unsafe { std::slice::from_raw_parts(mapped.pData.cast(), apart * (rows - 1) + row) }, apart)
        });
        unsafe { self.context.Unmap(&staging, 0) };
        value.context("Windows gave nothing to read")
    }
}

/// How a converter's pictures store colour.
#[derive(Clone, Copy)]
pub enum Colour {
    /// Screens and windows: red, green and blue.
    Rgb,
    /// Video: brightness and two colour differences, as H.264 expects it.
    Video,
}

impl Colour {
    fn space(self) -> DXGI_COLOR_SPACE_TYPE {
        match self {
            Colour::Rgb => DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
            Colour::Video => DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
        }
    }
}

/// Resizes and recolours pictures of one size into another, keeping their shape, with black bars where it differs.
pub struct Converter {
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    output: (u32, u32),
}

impl Converter {
    pub fn new(gpu: &Gpu, input: (u32, u32), from: Colour, output: (u32, u32), to: Colour) -> Result<Self> {
        let rate = DXGI_RATIONAL { Numerator: 60, Denominator: 1 };
        let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: input.0,
            InputHeight: input.1,
            OutputFrameRate: rate,
            OutputWidth: output.0,
            OutputHeight: output.1,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        unsafe {
            let enumerator = gpu.video.CreateVideoProcessorEnumerator(&content)?;
            let processor = gpu.video.CreateVideoProcessor(&enumerator, 0)?;
            let context = &gpu.video_context;
            context.VideoProcessorSetStreamColorSpace1(&processor, 0, from.space());
            context.VideoProcessorSetOutputColorSpace1(&processor, to.space());
            // No driver "enhancements": a screen should arrive as it looks.
            context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            let black = D3D11_VIDEO_COLOR {
                Anonymous: D3D11_VIDEO_COLOR_0 { RGBA: D3D11_VIDEO_COLOR_RGBA { R: 0.0, G: 0.0, B: 0.0, A: 1.0 } },
            };
            context.VideoProcessorSetOutputBackgroundColor(&processor, false, &black);
            Ok(Self { enumerator, processor, output })
        }
    }

    /// Draws the `source` part of `input` (array slice `slice`) over the whole of `output`.
    pub fn draw(
        &self,
        gpu: &Gpu,
        input: &ID3D11Texture2D,
        slice: u32,
        source: RECT,
        output: &ID3D11Texture2D,
    ) -> Result<()> {
        let input_view = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: slice },
            },
        };
        let output_view = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 } },
        };
        let size = ((source.right - source.left) as u32, (source.bottom - source.top) as u32);
        let whole = RECT { left: 0, top: 0, right: self.output.0 as i32, bottom: self.output.1 as i32 };
        let placed = fit(size, self.output);
        unsafe {
            let mut view = None;
            gpu.video.CreateVideoProcessorInputView(input, &self.enumerator, &input_view, Some(&mut view))?;
            let mut target = None;
            gpu.video.CreateVideoProcessorOutputView(output, &self.enumerator, &output_view, Some(&mut target))?;
            let target = target.context("Windows made no view to draw into")?;
            let context = &gpu.video_context;
            context.VideoProcessorSetStreamSourceRect(&self.processor, 0, true, Some(&source));
            context.VideoProcessorSetStreamDestRect(&self.processor, 0, true, Some(&placed));
            context.VideoProcessorSetOutputTargetRect(&self.processor, true, Some(&whole));
            let mut streams = [D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: ManuallyDrop::new(view),
                ..Default::default()
            }];
            let drawn = context.VideoProcessorBlt(&self.processor, &target, 0, &streams);
            ManuallyDrop::drop(&mut streams[0].pInputSurface);
            drawn?;
        }
        Ok(())
    }
}

/// The largest rectangle shaped like `inner` that fits in the middle of `outer`.
pub fn fit(inner: (u32, u32), outer: (u32, u32)) -> RECT {
    let (inner_width, inner_height) = (inner.0.max(1) as u64, inner.1.max(1) as u64);
    let (outer_width, outer_height) = (outer.0 as u64, outer.1 as u64);
    let (width, height) = if inner_width * outer_height >= inner_height * outer_width {
        (outer_width, outer_width * inner_height / inner_width)
    } else {
        (outer_height * inner_width / inner_height, outer_height)
    };
    let left = ((outer_width - width) / 2) as i32;
    let top = ((outer_height - height) / 2) as i32;
    RECT { left, top, right: left + width as i32, bottom: top + height as i32 }
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn pictures_keep_their_shape() {
        let same = fit((2560, 1440), (1920, 1080));
        assert_eq!((same.left, same.top, same.right, same.bottom), (0, 0, 1920, 1080));
        let tall = fit((1000, 1000), (1920, 1080));
        assert_eq!((tall.left, tall.top, tall.right, tall.bottom), (420, 0, 1500, 1080));
        let wide = fit((3440, 1440), (1920, 1080));
        assert_eq!((wide.left, wide.right, wide.bottom - wide.top), (0, 1920, 803));
    }
}
