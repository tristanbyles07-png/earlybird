//! Sounds for the soundboard: short, kept as Opus packets, and all about as loud as each other.

use anyhow::{Context, Result, ensure};

use crate::codec::{Decoder, Encoder};
use crate::{FRAME, MAX_PACKET, SAMPLE_RATE};

/// Longest sound, in seconds.
pub const MAX_BOARD_SECONDS: usize = 10;
/// How the file starts. After it: each packet, its length first.
const MARK: &[u8; 8] = b"EBSOUND1";
/// Samples of stereo in one packet.
const STEREO: usize = FRAME * 2;
/// How loud the loudest stretch of a sound is made, as an average over it, and the most any moment may reach. A sound is
/// levelled where it is heard, so nobody can send one that hurts.
const LEVEL: f32 = 0.12;
const PEAK: f32 = 0.5;
/// A sound that is nearly silent is not made louder than this many times over.
const MAX_GAIN: f32 = 8.0;

/// Packs a sound (48 kHz stereo) into a file to share. What is past the longest length is cut off.
pub fn pack_sound(samples: &[f32]) -> Result<Vec<u8>> {
    let most = MAX_BOARD_SECONDS * SAMPLE_RATE as usize * 2;
    let samples = &samples[..samples.len().min(most)];
    ensure!(samples.iter().any(|sample| sample.abs() > 0.001), "there is no sound in that file");
    let mut encoder = Encoder::music()?;
    let mut data = MARK.to_vec();
    for piece in samples.chunks(STEREO) {
        let mut frame = [0.0; STEREO];
        for (into, sample) in frame.iter_mut().zip(piece) {
            *into = if sample.is_finite() { sample.clamp(-1.0, 1.0) } else { 0.0 };
        }
        let packet = encoder.encode(&frame)?;
        data.extend((packet.len() as u16).to_le_bytes());
        data.extend(packet);
    }
    Ok(data)
}

/// The sound in a file, as 48 kHz stereo, ready to play. `volume` is from 0 to 1.
pub fn unpack_sound(data: &[u8], volume: f32) -> Result<Vec<f32>> {
    let mut rest = data.strip_prefix(MARK).context("not a sound of ours")?;
    let mut decoder = Decoder::music()?;
    let mut samples = Vec::new();
    while let Some((length, after)) = rest.split_first_chunk::<2>() {
        let length = usize::from(u16::from_le_bytes(*length));
        ensure!((1..=MAX_PACKET).contains(&length) && length <= after.len(), "that sound is damaged");
        ensure!(samples.len() < MAX_BOARD_SECONDS * SAMPLE_RATE as usize * 2, "that sound is too long");
        let (packet, after) = after.split_at(length);
        let mut frame = [0.0; STEREO];
        decoder.decode(Some(packet), false, &mut frame)?;
        samples.extend(frame);
        rest = after;
    }
    even_out(&mut samples, volume.clamp(0.0, 1.0));
    Ok(samples)
}

fn even_out(samples: &mut [f32], volume: f32) {
    // Over a fifth of a second, about what it takes the ear to judge how loud something is.
    let loudest = samples
        .chunks(STEREO * 10)
        .map(|part| (part.iter().map(|s| s * s).sum::<f32>() / part.len() as f32).sqrt())
        .fold(0.0, f32::max);
    let gain = (LEVEL / loudest.max(1e-6)).min(MAX_GAIN);
    samples.iter_mut().for_each(|sample| *sample = (*sample * gain).clamp(-PEAK, PEAK) * volume);
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    fn tone(seconds: f32, strength: f32) -> Vec<f32> {
        let length = (seconds * SAMPLE_RATE as f32) as usize;
        (0..length * 2).map(|n| (TAU * 440.0 * (n / 2) as f32 / SAMPLE_RATE as f32).sin() * strength).collect()
    }

    fn average(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[test]
    fn quiet_and_loud_sounds_come_out_alike() {
        let play = |strength| {
            let data = pack_sound(&tone(1.0, strength)).unwrap();
            assert!(data.len() < 40_000, "{} bytes for a second", data.len());
            unpack_sound(&data, 1.0).unwrap()
        };
        let (quiet, loud) = (play(0.05), play(1.0));
        assert_eq!(quiet.len(), SAMPLE_RATE as usize * 2);
        for sound in [&quiet, &loud] {
            assert!((average(sound) - LEVEL).abs() < 0.02, "came out at {}", average(sound));
            assert!(sound.iter().all(|sample| sample.abs() <= PEAK));
        }
        let half = unpack_sound(&pack_sound(&tone(1.0, 1.0)).unwrap(), 0.5).unwrap();
        assert!((average(&half) - LEVEL / 2.0).abs() < 0.02);
    }

    #[test]
    fn what_is_not_a_sound_is_refused() {
        assert!(pack_sound(&[]).is_err() && pack_sound(&[0.0; 9_600]).is_err());
        let long = unpack_sound(&pack_sound(&tone(11.0, 0.5)).unwrap(), 1.0).unwrap();
        assert_eq!(long.len(), MAX_BOARD_SECONDS * SAMPLE_RATE as usize * 2);
        let good = pack_sound(&tone(0.1, 0.5)).unwrap();
        assert!(unpack_sound(&good[..good.len() - 1], 1.0).is_err());
        assert!(unpack_sound(b"RIFFxxxx", 1.0).is_err());
        // Longer than any of ours may be.
        let endless = [MARK.as_slice(), &good[8..].repeat(200)].concat();
        assert!(unpack_sound(&endless, 1.0).is_err());
    }
}
