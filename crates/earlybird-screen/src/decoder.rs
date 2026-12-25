//! H.264 decoding with Windows' decoder, which uses the graphics card when it can.

use std::mem::ManuallyDrop;

use anyhow::{Context as _, Result, bail};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::{D3D11_TEXTURE2D_DESC, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_NV12;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::Interface;

use crate::d3d::Gpu;
use crate::mf::{device_manager, memory_sample, video_type};

/// The newest decoded picture: an NV12 texture, and the part of it that is visible.
pub struct Picture<'a> {
    pub texture: &'a ID3D11Texture2D,
    pub visible: RECT,
}

impl Picture<'_> {
    pub fn size(&self) -> (u32, u32) {
        ((self.visible.right - self.visible.left) as u32, (self.visible.bottom - self.visible.top) as u32)
    }
}

/// The part of a picture that its sender says is to be seen, or all of it if they name one that is not there.
fn within((left, top): (i32, i32), (width, height): (i32, i32), coded: (u32, u32)) -> RECT {
    let whole = RECT { left: 0, top: 0, right: coded.0 as i32, bottom: coded.1 as i32 };
    let (right, bottom) = (left.saturating_add(width), top.saturating_add(height));
    let fits = left >= 0 && top >= 0 && right <= whole.right && bottom <= whole.bottom && width > 0 && height > 0;
    if fits { RECT { left, top, right, bottom } } else { whole }
}

pub struct Decoder {
    transform: IMFTransform,
    /// The stored size of pictures (rounded up to whole blocks) and the visible part.
    coded: (u32, u32),
    visible: RECT,
    picture: Option<ID3D11Texture2D>,
    _manager: IMFDXGIDeviceManager,
}

impl Decoder {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        let transform: IMFTransform = unsafe { CoCreateInstance(&CLSID_MSH264DecoderMFT, None, CLSCTX_INPROC_SERVER) }
            .context("Windows' H.264 decoder is missing (on \"N\" editions, install the Media Feature Pack)")?;
        let manager = device_manager(&gpu.device)?;
        unsafe {
            if let Ok(attributes) = transform.GetAttributes() {
                // Give each picture out as soon as it is decoded.
                let _ = attributes.SetUINT32(&MF_LOW_LATENCY, 1);
            }
            transform.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize)?;
            let input = video_type(&MFVideoFormat_H264)?;
            transform.SetInputType(0, &input, 0)?;
        }
        let mut decoder = Self { transform, coded: (0, 0), visible: RECT::default(), picture: None, _manager: manager };
        decoder.choose_output()?;
        unsafe {
            decoder.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            decoder.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        }
        Ok(decoder)
    }

    /// Asks for NV12 pictures and notes their size; the decoder calls for this again when the size changes.
    fn choose_output(&mut self) -> Result<()> {
        for index in 0.. {
            let kind = unsafe { self.transform.GetOutputAvailableType(0, index) }
                .context("the decoder offers no NV12 pictures")?;
            if unsafe { kind.GetGUID(&MF_MT_SUBTYPE)? } != MFVideoFormat_NV12 {
                continue;
            }
            unsafe { self.transform.SetOutputType(0, &kind, 0)? };
            let size = unsafe { kind.GetUINT64(&MF_MT_FRAME_SIZE) }.unwrap_or_default();
            self.coded = ((size >> 32) as u32, size as u32);
            self.visible = RECT { left: 0, top: 0, right: self.coded.0 as i32, bottom: self.coded.1 as i32 };
            let mut area = MFVideoArea::default();
            // SAFETY: it is made of whole numbers only, so any bytes will do, and `area` is not used until they are written.
            let bytes =
                unsafe { std::slice::from_raw_parts_mut((&raw mut area).cast::<u8>(), size_of::<MFVideoArea>()) };
            if unsafe { kind.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, bytes, None) }.is_ok() {
                let left = i32::from(area.OffsetX.value);
                let top = i32::from(area.OffsetY.value);
                self.visible = within((left, top), (area.Area.cx, area.Area.cy), self.coded);
            }
            return Ok(());
        }
        unreachable!("the loop ends by returning")
    }

    /// Feeds one encoded picture. True if a new picture is ready.
    pub fn decode(&mut self, gpu: &Gpu, data: &[u8], time_us: u64) -> Result<bool> {
        let sample = memory_sample(data.len(), |out| out.copy_from_slice(data))?;
        unsafe { sample.SetSampleTime((time_us as i64).wrapping_mul(10))? };
        let mut fresh = false;
        for _ in 0..4 {
            match unsafe { self.transform.ProcessInput(0, &sample, 0) } {
                Ok(()) => return Ok(self.drain(gpu)? || fresh),
                Err(error) if error.code() == MF_E_NOTACCEPTING => fresh |= self.drain(gpu)?,
                Err(error) => return Err(error.into()),
            }
        }
        bail!("the video decoder is stuck")
    }

    fn drain(&mut self, gpu: &Gpu) -> Result<bool> {
        let mut fresh = false;
        loop {
            let info = unsafe { self.transform.GetOutputStreamInfo(0)? };
            let provides = MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0;
            let sample = if info.dwFlags & provides as u32 != 0 {
                None
            } else {
                let sample = memory_sample(info.cbSize as usize, |_| {})?;
                unsafe { sample.ConvertToContiguousBuffer()?.SetCurrentLength(0)? };
                Some(sample)
            };
            let mut buffers = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: ManuallyDrop::new(sample),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            }];
            let mut status = 0;
            let result = unsafe { self.transform.ProcessOutput(0, &mut buffers, &mut status) };
            let sample = unsafe { ManuallyDrop::take(&mut buffers[0].pSample) };
            unsafe { ManuallyDrop::drop(&mut buffers[0].pEvents) };
            match result {
                Ok(()) => {
                    if let Some(sample) = sample {
                        self.keep(gpu, &sample)?;
                        fresh = true;
                    }
                }
                Err(error) if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(fresh),
                Err(error) if error.code() == MF_E_TRANSFORM_STREAM_CHANGE => self.choose_output()?,
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// Copies a decoded picture into our own texture, as the decoder reuses its ones.
    fn keep(&mut self, gpu: &Gpu, sample: &IMFSample) -> Result<()> {
        let buffer = unsafe { sample.GetBufferByIndex(0)? };
        if let Ok(surface) = buffer.cast::<IMFDXGIBuffer>() {
            let mut texture: Option<ID3D11Texture2D> = None;
            let slice = unsafe {
                surface.GetResource(&ID3D11Texture2D::IID, (&raw mut texture).cast())?;
                surface.GetSubresourceIndex()?
            };
            let texture = texture.context("the decoder gave no picture")?;
            let mut description = D3D11_TEXTURE2D_DESC::default();
            unsafe { texture.GetDesc(&mut description) };
            let own = self.own_texture(gpu, description.Width, description.Height)?;
            unsafe { gpu.context.CopySubresourceRegion(&own, 0, 0, 0, 0, &texture, slice, None) };
        } else {
            // No graphics decoding: the picture is in ordinary memory.
            let (width, height) = self.coded;
            let own = self.own_texture(gpu, width, height)?;
            crate::mf::sample_bytes(sample, |bytes| {
                if bytes.len() >= width as usize * height as usize * 3 / 2 {
                    // SAFETY: there are as many bytes as the texture takes, as just checked.
                    unsafe { gpu.context.UpdateSubresource(&own, 0, None, bytes.as_ptr().cast(), width, 0) };
                }
            })?;
        }
        Ok(())
    }

    fn own_texture(&mut self, gpu: &Gpu, width: u32, height: u32) -> Result<ID3D11Texture2D> {
        if let Some(texture) = &self.picture {
            let mut description = D3D11_TEXTURE2D_DESC::default();
            unsafe { texture.GetDesc(&mut description) };
            if (description.Width, description.Height) == (width, height) {
                return Ok(texture.clone());
            }
        }
        let texture = gpu.texture(width, height, DXGI_FORMAT_NV12)?;
        self.picture = Some(texture.clone());
        Ok(texture)
    }

    pub fn picture(&self) -> Option<Picture<'_>> {
        self.picture.as_ref().map(|texture| Picture { texture, visible: self.visible })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_there_is_shown() {
        let part = |at, size| {
            let RECT { left, top, right, bottom } = within(at, size, (1920, 1088));
            (left, top, right, bottom)
        };
        let whole = (0, 0, 1920, 1088);
        assert_eq!(part((0, 0), (1920, 1080)), (0, 0, 1920, 1080));
        assert_eq!(part((8, 4), (100, 50)), (8, 4, 108, 54));
        assert_eq!(part((0, 0), (1921, 1080)), whole);
        assert_eq!(part((-1, 0), (100, 100)), whole);
        assert_eq!(part((1900, 0), (i32::MAX, 100)), whole);
        assert_eq!(part((0, 0), (0, -5)), whole);
    }
}
