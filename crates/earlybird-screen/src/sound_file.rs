//! Reading a sound someone picked, in any format Windows can play: WAV, MP3, M4A, FLAC and more.

use std::path::Path;

use anyhow::{Context as _, Result, ensure};
use windows::Win32::Media::MediaFoundation::*;
use windows::core::HSTRING;

use crate::mf::{Media, sample_bytes};

const RATE: u32 = 48_000;
const SOUND: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

/// The first `seconds` of a file, as 48 kHz stereo, left and right in turn.
pub fn read_sound(path: &Path, seconds: usize) -> Result<Vec<f32>> {
    let _media = Media::start()?;
    let most = seconds * RATE as usize * 2;
    let mut samples: Vec<f32> = Vec::new();
    // SAFETY: plain calls into Media Foundation, which `_media` keeps running until the reader is gone.
    unsafe {
        let reader =
            MFCreateSourceReaderFromURL(&HSTRING::from(path), None).context("that is not a sound Windows can play")?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(SOUND, true).context("there is no sound in that file")?;
        let wanted = MFCreateMediaType()?;
        wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        wanted.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
        wanted.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        wanted.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
        wanted.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 32)?;
        wanted.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 8)?;
        wanted.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * 8)?;
        reader.SetCurrentMediaType(SOUND, None, &wanted).context("that is not a sound Windows can play")?;
        let given = reader.GetCurrentMediaType(SOUND)?;
        let shape = (
            given.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?,
            given.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?,
            given.GetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE)?,
        );
        ensure!(shape == (RATE, 2, 32), "Windows could not convert that sound");
        while samples.len() < most {
            let (mut flags, mut sample) = (0, None);
            reader.ReadSample(SOUND, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if let Some(sample) = sample {
                sample_bytes(&sample, |bytes| {
                    samples.extend(bytes.as_chunks::<4>().0.iter().map(|four| f32::from_le_bytes(*four)));
                })?;
            }
            if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 | MF_SOURCE_READERF_ERROR.0) as u32 != 0 {
                break;
            }
        }
    }
    samples.truncate(most);
    Ok(samples)
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use tempfile::TempDir;

    use super::*;

    /// One channel of 16-bit sound at 22,050 Hz: nothing about it is as we want it.
    fn wav(seconds: f32, pitch: f32) -> Vec<u8> {
        let rate = 22_050u32;
        let sound: Vec<u8> = (0..(seconds * rate as f32) as usize)
            .flat_map(|n| (((TAU * pitch * n as f32 / rate as f32).sin() * 16_000.0) as i16).to_le_bytes())
            .collect();
        let mut file = b"RIFF".to_vec();
        file.extend((36 + sound.len() as u32).to_le_bytes());
        file.extend(b"WAVEfmt ");
        file.extend(16u32.to_le_bytes());
        file.extend([1u16, 1].iter().flat_map(|n| n.to_le_bytes()));
        file.extend([rate, rate * 2].iter().flat_map(|n| n.to_le_bytes()));
        file.extend([2u16, 16].iter().flat_map(|n| n.to_le_bytes()));
        file.extend(b"data");
        file.extend((sound.len() as u32).to_le_bytes());
        file.extend(sound);
        file
    }

    #[test]
    fn a_wav_becomes_stereo_at_our_rate() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("a sound é.wav");
        std::fs::write(&path, wav(1.0, 500.0)).unwrap();
        let samples = read_sound(&path, 10).unwrap();
        assert!((90_000..=100_000).contains(&samples.len()), "{} samples", samples.len());
        // Count how often it passes zero upwards: once for each wave.
        let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
        let waves = left.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        assert!((490..=505).contains(&waves), "{waves} waves in a second");
        let strongest = left.iter().fold(0.0f32, |most, s| most.max(s.abs()));
        assert!((0.3..0.6).contains(&strongest), "peaks at {strongest}");
        assert_eq!(read_sound(&path, 0).unwrap().len(), 0);
        std::fs::write(&path, b"just words").unwrap();
        assert!(read_sound(&path, 10).is_err());
    }
}
