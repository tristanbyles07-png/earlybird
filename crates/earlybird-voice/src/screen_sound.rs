//! The sound of a shared screen: 48 kHz stereo cut into 20 ms packets. Silence is not sent.

use anyhow::Result;

use crate::FRAME;
use crate::codec::Encoder;

/// Quieter than this is silence (about -80 dBFS).
const SILENCE: f32 = 0.0001;
/// Packets still sent after it falls silent, so endings are not cut off (500 ms).
const HOLD: u32 = 25;

#[derive(Default)]
pub struct ScreenSound {
    encoder: Option<Encoder>,
    pending: Vec<f32>,
    number: u32,
    open_for: u32,
}

impl ScreenSound {
    /// Takes interleaved stereo samples and appends the numbered packets to send.
    pub fn encode(&mut self, samples: &[f32], packets: &mut Vec<(u32, Vec<u8>)>) -> Result<()> {
        self.pending.extend_from_slice(samples);
        let mut used = 0;
        for frame in self.pending.as_chunks::<{ FRAME * 2 }>().0 {
            used += frame.len();
            // Numbered sent or not, so a listener can tell a pause from a loss.
            let number = self.number;
            self.number = self.number.wrapping_add(1);
            let loudest = frame.iter().fold(0.0f32, |loudest, sample| loudest.max(sample.abs()));
            self.open_for = if loudest > SILENCE { HOLD } else { self.open_for.saturating_sub(1) };
            if self.open_for == 0 {
                continue;
            }
            let encoder = match &mut self.encoder {
                Some(encoder) => encoder,
                none => none.insert(Encoder::music()?),
            };
            packets.push((number, encoder.encode(frame)?));
        }
        self.pending.drain(..used);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sound_is_sent_in_whole_frames() {
        let mut sound = ScreenSound::default();
        let mut packets = Vec::new();
        sound.encode(&vec![0.0; FRAME * 4], &mut packets).unwrap();
        assert!(packets.is_empty(), "silence was sent");
        // One and a half frames of sound: one packet now, the rest waits.
        sound.encode(&vec![0.1; FRAME * 3], &mut packets).unwrap();
        assert_eq!(packets.iter().map(|p| p.0).collect::<Vec<_>>(), [2]);
        sound.encode(&vec![0.1; FRAME], &mut packets).unwrap();
        assert_eq!(packets.len(), 2);
        // Then silence, trailing off after half a second.
        packets.clear();
        sound.encode(&vec![0.0; FRAME * 2 * 40], &mut packets).unwrap();
        assert_eq!(packets.len(), HOLD as usize - 1);
    }
}
