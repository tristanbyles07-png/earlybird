//! Sound packs: one file with the sounds for someone joining, leaving and going live, to send to a friend.

use anyhow::{Context, Result, ensure};

use crate::{Chime, SAMPLE_RATE, pack_sound, unpack_sound};

/// How the file starts. After it: the name, then each sound that is not Earlybird's own, both with their length first.
const MARK: &[u8; 8] = b"EBSNDS01";
/// Longest sound, in seconds. It is heard often.
pub const MAX_CHIME_SECONDS: usize = 5;
const MAX_NAME_CHARS: usize = 40;
/// Far more than three sounds of that length take.
pub const MAX_SOUND_PACK_BYTES: usize = 2 << 20;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SoundPack {
    pub name: String,
    /// In the order of `Chime::ALL`, packed. Where there is none, Earlybird's own is played.
    sounds: [Option<Vec<u8>>; 3],
}

impl SoundPack {
    /// Takes a sound (48 kHz stereo) for `chime`. What is past the longest length is cut off.
    pub fn set(&mut self, chime: Chime, samples: &[f32]) -> Result<()> {
        let most = MAX_CHIME_SECONDS * SAMPLE_RATE as usize * 2;
        self.sounds[chime as usize] = Some(pack_sound(&samples[..samples.len().min(most)])?);
        Ok(())
    }

    pub fn clear(&mut self, chime: Chime) {
        self.sounds[chime as usize] = None;
    }

    pub fn has(&self, chime: Chime) -> bool {
        self.sounds[chime as usize].is_some()
    }

    /// The sound for `chime` at full volume, made about as loud as any other. `None` stands for Earlybird's own.
    pub fn samples(&self, chime: Chime) -> Option<Vec<f32>> {
        unpack_sound(self.sounds[chime as usize].as_ref()?, 1.0).ok()
    }

    pub fn write(&self) -> Result<Vec<u8>> {
        let name = tidy(&self.name);
        ensure!(!name.is_empty(), "give the sounds a name");
        ensure!(self.sounds.iter().any(Option::is_some), "pick at least one sound");
        let mut data = MARK.to_vec();
        for part in std::iter::once(name.as_bytes()).chain(self.sounds.iter().map(|s| s.as_deref().unwrap_or(&[]))) {
            data.extend(u32::try_from(part.len()).context("that sound is too long")?.to_le_bytes());
            data.extend(part);
        }
        Ok(data)
    }

    pub fn read(data: &[u8]) -> Result<Self> {
        let mut rest = data.strip_prefix(MARK).context("that is not a sound pack")?;
        let mut part = || -> Option<&[u8]> {
            let (length, after) = rest.split_first_chunk::<4>()?;
            let (part, after) = after.split_at_checked(u32::from_le_bytes(*length) as usize)?;
            rest = after;
            Some(part)
        };
        let damaged = "that sound pack is damaged";
        let name = tidy(std::str::from_utf8(part().context(damaged)?).context(damaged)?);
        let mut pack = Self { name, sounds: Default::default() };
        for sound in &mut pack.sounds {
            let data = part().context(damaged)?;
            if !data.is_empty() {
                unpack_sound(data, 1.0).context(damaged)?;
                *sound = Some(data.to_vec());
            }
        }
        ensure!(!pack.name.is_empty() && pack.sounds.iter().any(Option::is_some), damaged);
        Ok(pack)
    }
}

fn tidy(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).take(MAX_NAME_CHARS).collect();
    name.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    fn tone(seconds: usize) -> Vec<f32> {
        let rate = SAMPLE_RATE as usize;
        (0..seconds * rate).flat_map(|n| [(n as f32 * TAU * 440.0 / rate as f32).sin() * 0.3; 2]).collect()
    }

    #[test]
    fn a_pack_survives_its_file() {
        let mut pack = SoundPack { name: " Frogs\n".into(), ..Default::default() };
        pack.set(Chime::Join, &tone(1)).unwrap();
        pack.set(Chime::Live, &tone(9)).unwrap();
        let data = pack.write().unwrap();
        assert!(data.len() < MAX_SOUND_PACK_BYTES, "{} bytes", data.len());
        let again = SoundPack::read(&data).unwrap();
        assert_eq!(again.name, "Frogs");
        assert_eq!(again.sounds, pack.sounds);
        assert!(again.has(Chime::Join) && !again.has(Chime::Leave));
        assert!(again.samples(Chime::Leave).is_none());
        let seconds = |chime| again.samples(chime).unwrap().len() as f32 / 2.0 / SAMPLE_RATE as f32;
        assert!((seconds(Chime::Join) - 1.0).abs() < 0.03 && (seconds(Chime::Live) - 5.0).abs() < 0.03);
    }

    #[test]
    fn what_is_no_pack_is_turned_away() {
        let mut pack = SoundPack { name: "Frogs".into(), ..Default::default() };
        assert!(pack.write().unwrap_err().to_string().contains("at least one sound"));
        assert!(pack.set(Chime::Join, &[0.0; 9600]).is_err(), "there is nothing to hear");
        pack.set(Chime::Join, &tone(1)).unwrap();
        let data = pack.write().unwrap();
        // Cut short anywhere, or changed at the start.
        assert!((0..data.len()).step_by(97).all(|length| SoundPack::read(&data[..length]).is_err()));
        let huge = [&MARK[..], &u32::MAX.to_le_bytes(), b"Frogs"].concat();
        assert!(SoundPack::read(&huge).is_err());
        pack.name = "\u{7} ".into();
        assert!(pack.write().unwrap_err().to_string().contains("a name"));
    }
}
