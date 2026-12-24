//! Opus, through its C-style interface.

use std::ptr::{self, NonNull};

use anyhow::{Result, bail, ensure};
use unsafe_libopus::{
    OPUS_APPLICATION_AUDIO, OPUS_APPLICATION_VOIP, OPUS_OK, OPUS_SET_BITRATE_REQUEST, OPUS_SET_COMPLEXITY_REQUEST,
    OPUS_SET_INBAND_FEC_REQUEST, OPUS_SET_PACKET_LOSS_PERC_REQUEST, OPUS_SET_SIGNAL_REQUEST, OPUS_SIGNAL_VOICE,
    OpusDecoder, OpusEncoder, opus_decode_float, opus_decoder_create, opus_decoder_destroy, opus_encode_float,
    opus_encoder_create, opus_encoder_ctl, opus_encoder_destroy,
};

use crate::{FRAME, MAX_PACKET, SAMPLE_RATE};

/// Bits a second for a voice. Friends connect straight to each other, so there is no server to spare: this is about
/// where more stops making a measurable difference.
const VOICE_BITRATE: i32 = 256_000;
/// The same over a connection that loses packets or cannot carry that much. Each packet then also has a rough copy of
/// the one before it.
const LIGHT_BITRATE: i32 = 40_000;
const LIGHT_EXPECTED_LOSS: i32 = 15;
/// The largest packet we make. One that does not fit a single network packet, which can be as small as 1,200 bytes with
/// everything around it, would not be sent at all.
pub(crate) const MAX_SENT: usize = 1_000;

pub struct Encoder {
    state: NonNull<OpusEncoder>,
    channels: usize,
}

// SAFETY: the state is a block of memory that only this value points to.
unsafe impl Send for Encoder {}

impl Encoder {
    /// For one person's voice, one channel.
    pub fn voice() -> Result<Self> {
        // Meant for music, and so for keeping sound as it is. The setting meant for voices rebuilds them from a model.
        let mut encoder = Self::create(1, OPUS_APPLICATION_AUDIO)?;
        encoder.set(OPUS_SET_BITRATE_REQUEST, VOICE_BITRATE)?;
        encoder.set(OPUS_SET_COMPLEXITY_REQUEST, 10)?;
        Ok(encoder)
    }

    /// For a voice sent to someone with a weak connection.
    pub fn light_voice() -> Result<Self> {
        let mut encoder = Self::create(1, OPUS_APPLICATION_VOIP)?;
        encoder.set(OPUS_SET_BITRATE_REQUEST, LIGHT_BITRATE)?;
        encoder.set(OPUS_SET_COMPLEXITY_REQUEST, 10)?;
        encoder.set(OPUS_SET_SIGNAL_REQUEST, OPUS_SIGNAL_VOICE)?;
        encoder.set(OPUS_SET_INBAND_FEC_REQUEST, 1)?;
        encoder.set(OPUS_SET_PACKET_LOSS_PERC_REQUEST, LIGHT_EXPECTED_LOSS)?;
        Ok(encoder)
    }

    /// For music and games, in stereo.
    pub fn music() -> Result<Self> {
        let mut encoder = Self::create(2, OPUS_APPLICATION_AUDIO)?;
        encoder.set(OPUS_SET_BITRATE_REQUEST, 128_000)?;
        Ok(encoder)
    }

    fn create(channels: usize, application: i32) -> Result<Self> {
        let mut error = OPUS_OK;
        // SAFETY: the arguments are ones libopus documents as valid.
        let state = unsafe { opus_encoder_create(SAMPLE_RATE as i32, channels as i32, application, &mut error) };
        let Some(state) = NonNull::new(state) else { bail!("cannot create the audio encoder ({error})") };
        Ok(Self { state, channels })
    }

    fn set(&mut self, request: i32, value: i32) -> Result<()> {
        // SAFETY: the encoder is alive and these requests take one integer.
        let result = unsafe { opus_encoder_ctl!(self.state.as_ptr(), request, value) };
        ensure!(result == OPUS_OK, "the audio encoder refused a setting ({result})");
        Ok(())
    }

    /// Encodes 20 ms: `FRAME` samples for each channel, interleaved.
    pub fn encode(&mut self, frame: &[f32]) -> Result<Vec<u8>> {
        ensure!(frame.len() == FRAME * self.channels, "not 20 ms of sound");
        let mut packet = vec![0u8; MAX_SENT];
        // SAFETY: the input holds `FRAME` samples per channel, as checked, and the output is as long as we say.
        let length = unsafe {
            let size = FRAME as i32;
            opus_encode_float(self.state.as_ptr(), frame.as_ptr(), size, packet.as_mut_ptr(), MAX_SENT as i32)
        };
        ensure!(length > 0, "cannot encode audio ({length})");
        packet.truncate(length as usize);
        Ok(packet)
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: created by opus_encoder_create and destroyed once.
        unsafe { opus_encoder_destroy(self.state.as_ptr()) }
    }
}

pub struct Decoder {
    state: NonNull<OpusDecoder>,
    channels: usize,
}

// SAFETY: as for the encoder.
unsafe impl Send for Decoder {}

impl Decoder {
    pub fn voice() -> Result<Self> {
        Self::create(1)
    }

    /// Stereo, for shared screens' sound.
    pub fn music() -> Result<Self> {
        Self::create(2)
    }

    fn create(channels: usize) -> Result<Self> {
        let mut error = OPUS_OK;
        // SAFETY: the arguments are ones libopus documents as valid.
        let state = unsafe { opus_decoder_create(SAMPLE_RATE as i32, channels as i32, &mut error) };
        let Some(state) = NonNull::new(state) else { bail!("cannot create the audio decoder ({error})") };
        Ok(Self { state, channels })
    }

    /// `None` fills in for a lost packet. With `recover`, `packet` is the one
    /// after the lost one, and the lost one is rebuilt from its spare copy.
    pub fn decode(&mut self, packet: Option<&[u8]>, recover: bool, frame: &mut [f32]) -> Result<()> {
        ensure!(packet.is_none_or(|p| !p.is_empty() && p.len() <= MAX_PACKET), "not an audio packet");
        ensure!(frame.len() == FRAME * self.channels, "not room for 20 ms of sound");
        let (data, length) = packet.map_or((ptr::null(), 0), |p| (p.as_ptr(), p.len() as i32));
        // SAFETY: the buffers are as long as we say (the output has `FRAME` samples per channel, as checked), and
        // libopus checks the packet's contents against `length`.
        let samples = unsafe {
            opus_decode_float(self.state.as_ptr(), data, length, frame.as_mut_ptr(), FRAME as i32, i32::from(recover))
        };
        ensure!(samples == FRAME as i32, "cannot decode audio ({samples})");
        Ok(())
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: created by opus_decoder_create and destroyed once.
        unsafe { opus_decoder_destroy(self.state.as_ptr()) }
    }
}
