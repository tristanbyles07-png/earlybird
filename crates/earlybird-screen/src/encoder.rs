//! H.264 encoding with the graphics card's encoder (NVIDIA, AMD or Intel, through Windows), or Windows' own software
//! encoder when there isn't one.

use std::mem::ManuallyDrop;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{GUID, Interface, PWSTR};

use crate::VideoFrame;
use crate::d3d::Gpu;
use crate::mf::{device_manager, memory_sample, pair, sample_bytes, video_type};

/// How long to wait for the encoder before giving up on it.
const PATIENCE: Duration = Duration::from_secs(2);
/// How long `encode` waits for the picture it just gave to come out again.
const WAIT_FOR_OUTPUT: Duration = Duration::from_millis(30);
/// Seconds between key frames when nobody asks for one. Everyone who joins or loses their place asks, and each key frame
/// costs the pictures around it their sharpness.
const KEY_EVERY: u32 = 30;
/// How far graphics cards may run ahead of the bits a second they were given, in milliseconds. Left to itself, one sent
/// twice what it was asked for when a connection got worse. With much less than this, text is a blur after a key frame.
const AHEAD: u32 = 300;
/// For the software encoder: how many of the processor's threads it may use at most, and how much care it takes over
/// each picture, of 100. A smooth screen matters more than the last bit of sharpness.
const MOST_THREADS: usize = 8;
const CARE: u32 = 20;

#[derive(Clone, Copy)]
pub struct EncoderSettings {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Bits per second.
    pub bitrate: u32,
}

pub struct Encoder {
    transform: IMFTransform,
    controls: Option<ICodecAPI>,
    /// Hardware encoders say when they want input and have output; the software one is simply called.
    events: Option<IMFMediaEventGenerator>,
    wanted: u32,
    settings: EncoderSettings,
    /// The stream's parameter sets, put in front of key frames that lack them.
    header: Vec<u8>,
    pub name: String,
    pub hardware: bool,
    activate: Option<IMFActivate>,
    _manager: Option<IMFDXGIDeviceManager>,
}

impl Drop for Encoder {
    /// Hands the encoder back to the graphics card, which only runs a few at a time.
    fn drop(&mut self) {
        unsafe {
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            if let Ok(shutdown) = self.transform.cast::<IMFShutdown>() {
                let _ = shutdown.Shutdown();
            }
            if let Some(activate) = &self.activate {
                let _ = activate.ShutdownObject();
            }
        }
    }
}

impl Encoder {
    /// The best encoder this PC has for pictures of this size.
    pub fn new(gpu: &Gpu, settings: EncoderSettings) -> Result<Self> {
        for activate in hardware_encoders()? {
            let name = friendly_name(&activate).unwrap_or_else(|| "graphics card".into());
            // A PC with two graphics cards lists encoders that can't use this device; try the next.
            if let Ok(encoder) = Self::hardware(gpu, &activate, settings, name) {
                return Ok(encoder);
            }
        }
        Self::software(settings).context("no H.264 encoder works on this PC")
    }

    fn hardware(gpu: &Gpu, activate: &IMFActivate, settings: EncoderSettings, name: String) -> Result<Self> {
        let transform: IMFTransform = unsafe { activate.ActivateObject()? };
        let manager = device_manager(&gpu.device)?;
        unsafe {
            let attributes = transform.GetAttributes()?;
            attributes.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
            let _ = attributes.SetUINT32(&MF_LOW_LATENCY, 1);
            transform.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize)?;
        }
        let events = transform.cast()?;
        let mut encoder = Self {
            controls: transform.cast().ok(),
            transform,
            events: Some(events),
            wanted: 0,
            settings,
            header: Vec::new(),
            name,
            hardware: true,
            activate: Some(activate.clone()),
            _manager: Some(manager),
        };
        encoder.configure()?;
        Ok(encoder)
    }

    pub fn software(settings: EncoderSettings) -> Result<Self> {
        let transform: IMFTransform = unsafe { CoCreateInstance(&CLSID_MSH264EncoderMFT, None, CLSCTX_INPROC_SERVER)? };
        let mut encoder = Self {
            controls: transform.cast().ok(),
            transform,
            events: None,
            wanted: 0,
            settings,
            header: Vec::new(),
            name: "Windows (software)".into(),
            hardware: false,
            activate: None,
            _manager: None,
        };
        encoder.configure()?;
        Ok(encoder)
    }

    fn configure(&mut self) -> Result<()> {
        let EncoderSettings { width, height, fps, bitrate } = self.settings;
        // Some encoders only listen to these before the formats are set.
        self.control(&CODECAPI_AVEncCommonRateControlMode, eAVEncCommonRateControlMode_CBR.0 as u32);
        self.control_bitrate();
        self.control(&CODECAPI_AVLowLatencyMode, true);
        self.control(&CODECAPI_AVEncMPVGOPSize, fps * KEY_EVERY);
        self.control(&CODECAPI_AVEncMPVDefaultBPictureCount, 0u32);
        if !self.hardware {
            // Half of what there is, as whatever is shared needs the processor too.
            let threads = std::thread::available_parallelism().map_or(2, |all| (all.get() / 2).clamp(1, MOST_THREADS));
            self.control(&CODECAPI_AVEncNumWorkerThreads, threads as u32);
            self.control(&CODECAPI_AVEncCommonQualityVsSpeed, CARE);
            // Fewer bits for the same picture, for hardly any work. Graphics cards do this unasked.
            self.control(&CODECAPI_AVEncH264CABACEnable, true);
        }
        unsafe {
            let output = video_type(&MFVideoFormat_H264)?;
            output.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
            output.SetUINT64(&MF_MT_FRAME_SIZE, pair(width, height))?;
            output.SetUINT64(&MF_MT_FRAME_RATE, pair(fps, 1))?;
            output.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
            output.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            output.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            self.transform.SetOutputType(0, &output, 0).context("the encoder refused the picture format")?;

            let input = video_type(&MFVideoFormat_NV12)?;
            input.SetUINT64(&MF_MT_FRAME_SIZE, pair(width, height))?;
            input.SetUINT64(&MF_MT_FRAME_RATE, pair(fps, 1))?;
            input.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
            input.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            input.SetUINT32(&MF_MT_DEFAULT_STRIDE, width)?;
            self.transform.SetInputType(0, &input, 0).context("the encoder refused NV12 pictures")?;

            self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        }
        self.read_header();
        Ok(())
    }

    /// Changes how many bits a second the pictures take, from the next one on.
    pub fn set_bitrate(&mut self, bitrate: u32) {
        if bitrate != self.settings.bitrate {
            self.settings.bitrate = bitrate;
            self.control_bitrate();
        }
    }

    fn control_bitrate(&self) {
        let bitrate = self.settings.bitrate;
        self.control(&CODECAPI_AVEncCommonMeanBitRate, bitrate);
        if self.hardware {
            // In bytes.
            self.control(&CODECAPI_AVEncCommonBufferSize, bitrate / 8 / 1000 * AHEAD);
        }
    }

    /// Best effort: not every encoder supports every setting.
    fn control(&self, setting: &GUID, value: impl Into<VARIANT>) {
        if let Some(controls) = &self.controls {
            let value = value.into();
            unsafe {
                let _ = controls.SetValue(setting, &value);
            }
        }
    }

    fn read_header(&mut self) {
        let Ok(kind) = (unsafe { self.transform.GetOutputCurrentType(0) }) else { return };
        let Ok(size) = (unsafe { kind.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER) }) else { return };
        let mut header = vec![0; size as usize];
        if unsafe { kind.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut header, None) }.is_ok() {
            self.header = header;
        }
    }

    /// Encodes one NV12 picture. Returns what has come out so far, usually the same picture.
    pub fn encode(
        &mut self,
        gpu: &Gpu,
        picture: &ID3D11Texture2D,
        time_us: u64,
        force_key: bool,
    ) -> Result<Vec<VideoFrame>> {
        let mut out = Vec::new();
        let sample = if self.hardware { surface_sample(picture)? } else { self.copied_sample(gpu, picture)? };
        unsafe {
            sample.SetSampleTime(time_us as i64 * 10)?;
            sample.SetSampleDuration(10_000_000 / i64::from(self.settings.fps))?;
        }
        if self.events.is_some() {
            let deadline = Instant::now() + PATIENCE;
            while self.wanted == 0 {
                self.handle_event(&mut out)?;
                if Instant::now() > deadline {
                    bail!("the video encoder stopped responding");
                }
            }
        }
        if force_key {
            self.control(&CODECAPI_AVEncVideoForceKeyFrame, 1u32);
        }
        unsafe { self.transform.ProcessInput(0, &sample, 0)? };
        if self.events.is_some() {
            self.wanted -= 1;
            let deadline = Instant::now() + WAIT_FOR_OUTPUT;
            let before = out.len();
            while out.len() == before && Instant::now() < deadline {
                self.handle_event(&mut out)?;
            }
        } else {
            while let Some(frame) = self.output()? {
                out.push(frame);
            }
        }
        Ok(out)
    }

    /// Anything the hardware encoder finished since the last call, without waiting.
    pub fn collect(&mut self) -> Result<Vec<VideoFrame>> {
        let mut out = Vec::new();
        if self.events.is_some() {
            while self.handle_event(&mut out)? {}
        }
        Ok(out)
    }

    /// Takes one event from a hardware encoder, pausing briefly if there is none. True if there was one.
    fn handle_event(&mut self, out: &mut Vec<VideoFrame>) -> Result<bool> {
        let Some(events) = &self.events else { return Ok(false) };
        let event = match unsafe { events.GetEvent(MF_EVENT_FLAG_NO_WAIT) } {
            Ok(event) => event,
            Err(error) if error.code() == MF_E_NO_EVENTS_AVAILABLE => {
                std::thread::sleep(Duration::from_micros(500));
                return Ok(false);
            }
            Err(error) => return Err(error.into()),
        };
        let kind = unsafe { event.GetType()? };
        if kind == METransformNeedInput.0 as u32 {
            self.wanted += 1;
        } else if kind == METransformHaveOutput.0 as u32
            && let Some(frame) = self.output()?
        {
            out.push(frame);
        }
        Ok(true)
    }

    fn output(&mut self) -> Result<Option<VideoFrame>> {
        let info = unsafe { self.transform.GetOutputStreamInfo(0)? };
        let provides = MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0;
        let sample = if info.dwFlags & provides as u32 != 0 {
            None
        } else {
            Some(memory_sample((info.cbSize as usize).max(1 << 20), |_| {})?)
        };
        if let Some(sample) = &sample {
            unsafe { sample.ConvertToContiguousBuffer()?.SetCurrentLength(0)? };
        }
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
            Ok(()) => {}
            Err(error) if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
            Err(error) if error.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                unsafe {
                    let kind = self.transform.GetOutputAvailableType(0, 0)?;
                    self.transform.SetOutputType(0, &kind, 0)?;
                }
                self.read_header();
                return Ok(None);
            }
            Err(error) => return Err(error.into()),
        }
        let Some(sample) = sample else { return Ok(None) };
        let time_us = unsafe { sample.GetSampleTime()? }.max(0) as u64 / 10;
        let mut data = sample_bytes(&sample, <[u8]>::to_vec)?;
        if data.is_empty() {
            return Ok(None);
        }
        let types = nal_types(&data);
        let key = types.contains(&5);
        if key && !types.contains(&7) {
            if self.header.is_empty() {
                self.read_header();
            }
            data.splice(0..0, self.header.iter().copied());
        }
        Ok(Some(VideoFrame { data, key, time_us }))
    }

    /// The software encoder reads pictures from ordinary memory.
    fn copied_sample(&self, gpu: &Gpu, picture: &ID3D11Texture2D) -> Result<IMFSample> {
        let (width, height) = (self.settings.width as usize, self.settings.height as usize);
        let length = width * height * 3 / 2;
        gpu.read(picture, |data, pitch| {
            memory_sample(length, |out| {
                // Brightness rows, then the colour rows (half as many), which follow them in the texture.
                for (row, line) in out.chunks_exact_mut(width).enumerate() {
                    let source = unsafe { std::slice::from_raw_parts(data.add(row * pitch), width) };
                    line.copy_from_slice(source);
                }
            })
        })?
    }
}

fn surface_sample(picture: &ID3D11Texture2D) -> Result<IMFSample> {
    unsafe {
        let buffer = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, picture, 0, false)?;
        let length = buffer.cast::<IMF2DBuffer>()?.GetContiguousLength()?;
        buffer.SetCurrentLength(length)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        Ok(sample)
    }
}

fn hardware_encoders() -> Result<Vec<IMFActivate>> {
    let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_NV12 };
    let output = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_H264 };
    let mut list = std::ptr::null_mut();
    let mut count = 0;
    unsafe {
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_ENCODER,
            MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
            Some(&input),
            Some(&output),
            &mut list,
            &mut count,
        )?;
        if list.is_null() {
            return Ok(Vec::new());
        }
        let found = std::slice::from_raw_parts_mut(list, count as usize).iter_mut().filter_map(Option::take).collect();
        CoTaskMemFree(Some(list.cast()));
        Ok(found)
    }
}

fn friendly_name(activate: &IMFActivate) -> Option<String> {
    let mut name = PWSTR::null();
    let mut length = 0;
    unsafe {
        activate.GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut name, &mut length).ok()?;
        let text = name.to_string().ok();
        CoTaskMemFree(Some(name.0.cast()));
        text
    }
}

/// The kinds of the units in an H.264 stream.
pub fn nal_types(data: &[u8]) -> Vec<u8> {
    let mut types = Vec::new();
    let mut index = 0;
    while index + 3 < data.len() {
        if data[index] == 0 && data[index + 1] == 0 && data[index + 2] == 1 {
            types.push(data[index + 3] & 0x1f);
            index += 3;
        } else {
            index += 1;
        }
    }
    types
}
