//! Media Foundation: the parts of Windows that encode and decode video.

use std::sync::OnceLock;

use anyhow::{Context as _, Result, ensure};
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoIncrementMTAUsage, CoInitializeEx, CoUninitialize};
use windows::core::GUID;

/// Readies this thread for COM and Media Foundation. Make it first and drop it last.
///
/// Both are kept running until the program ends: capture and the graphics card's encoder have threads of their own, and
/// shutting either down under them crashes.
pub struct Media;

impl Media {
    pub fn start() -> Result<Self> {
        static STARTED: OnceLock<Result<(), windows::core::Error>> = OnceLock::new();
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }.context("Windows would not start COM")?;
        STARTED
            .get_or_init(|| unsafe {
                CoIncrementMTAUsage()?;
                MFStartup(MF_VERSION, MFSTARTUP_FULL)
            })
            .clone()
            .context("Windows' video parts are missing (on \"N\" editions, install the Media Feature Pack)")?;
        Ok(Self)
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

/// Lets video transforms use the graphics device.
pub fn device_manager(device: &ID3D11Device) -> Result<IMFDXGIDeviceManager> {
    let mut token = 0;
    let mut manager = None;
    unsafe {
        MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
        let manager = manager.context("Windows made no device manager")?;
        manager.ResetDevice(device, token)?;
        Ok(manager)
    }
}

pub fn video_type(format: &GUID) -> Result<IMFMediaType> {
    unsafe {
        let kind = MFCreateMediaType()?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        kind.SetGUID(&MF_MT_SUBTYPE, format)?;
        Ok(kind)
    }
}

/// Media Foundation stores pairs (sizes, rates) as one 64-bit number.
pub fn pair(high: u32, low: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

/// A sample of `length` bytes holding `data`, ready to feed to a transform.
pub fn memory_sample(length: usize, fill: impl FnOnce(&mut [u8])) -> Result<IMFSample> {
    unsafe {
        let buffer = MFCreateMemoryBuffer(length as u32)?;
        let mut data = std::ptr::null_mut();
        let mut room = 0;
        buffer.Lock(&mut data, Some(&mut room), None)?;
        ensure!(!data.is_null() && room as usize >= length, "Windows gave too little memory");
        // SAFETY: just checked, and nobody else has the buffer yet. What is in it from before are only bytes.
        fill(std::slice::from_raw_parts_mut(data, length));
        buffer.Unlock()?;
        buffer.SetCurrentLength(length as u32)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        Ok(sample)
    }
}

/// The bytes of a sample.
pub fn sample_bytes<T>(sample: &IMFSample, read: impl FnOnce(&[u8]) -> T) -> Result<T> {
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let mut data = std::ptr::null_mut();
        let mut length = 0;
        buffer.Lock(&mut data, None, Some(&mut length))?;
        ensure!(!data.is_null(), "Windows gave nothing to read");
        // SAFETY: Windows says that there is this much, and it stays as it is until `Unlock`.
        let value = read(std::slice::from_raw_parts(data, length as usize));
        buffer.Unlock()?;
        Ok(value)
    }
}
