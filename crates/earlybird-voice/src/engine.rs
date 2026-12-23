//! One person's side of a call, with no devices, threads or network, so it can
//! be driven step by step.

use std::collections::{BTreeSet, HashMap, VecDeque};

use anyhow::{Result, ensure};
use sonora::config::{
    AdaptiveDigital, EchoCanceller, GainController2, HighPassFilter, NoiseSuppression, NoiseSuppressionLevel,
};
use sonora::{AudioProcessing, Config, StreamConfig};

use crate::codec::{Decoder, Encoder};
use crate::jitter::{Jitter, Slot};
use crate::{FRAME, MAX_PACKET, PeerId, SAMPLE_RATE};

/// 10 ms at 48 kHz, the piece the audio processing works in.
const BLOCK: usize = 480;
/// The mic opens above this loudness (about -45 dBFS)...
const GATE_LEVEL: f32 = 0.0056;
/// ...and stays open this many frames after it drops (300 ms).
const GATE_HOLD: u32 = 15;
/// Loudness that marks someone as speaking, and for how many frames.
const SPEAKING_LEVEL: f32 = 0.01;
const SPEAKING_HOLD: u32 = 10;
/// Most people decoded at once.
const MAX_PEERS: usize = 64;

struct Remote {
    jitter: Jitter,
    decoder: Decoder,
    speaking: u32,
}

pub struct Engine {
    processing: AudioProcessing,
    capture_rate: u32,
    /// Microphone samples not yet processed, at the microphone's rate.
    raw: Vec<f32>,
    /// Processed samples building up to one frame.
    frame: Vec<f32>,
    /// The last frame not sent, in case the next one opens the mic.
    held: Option<(u32, Box<[f32; FRAME]>)>,
    open_for: u32,
    encoder: Encoder,
    number: u32,
    sending: bool,
    peers: HashMap<PeerId, Remote>,
    /// The sound of a screen being watched, kept apart from voices as it is stereo.
    screen: Option<(Jitter, Decoder)>,
    /// Mixed stereo sound waiting to be played.
    mixed: VecDeque<f32>,
    muted: bool,
    deafened: bool,
}

fn level(samples: &[f32]) -> f32 {
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32).sqrt()
}

/// Leaves quiet sound alone and bends loud sums so they never clip harshly.
fn soften(sample: f32) -> f32 {
    const KNEE: f32 = 0.8;
    let size = sample.abs();
    if size <= KNEE {
        return sample;
    }
    (KNEE + (1.0 - KNEE) * ((size - KNEE) / (1.0 - KNEE)).tanh()).copysign(sample)
}

impl Engine {
    /// `capture_rate` is the microphone's sample rate.
    pub fn new(capture_rate: u32) -> Result<Self> {
        let config = Config {
            high_pass_filter: Some(HighPassFilter::default()),
            echo_canceller: Some(EchoCanceller::default()),
            noise_suppression: Some(NoiseSuppression { level: NoiseSuppressionLevel::High, ..Default::default() }),
            gain_controller2: Some(GainController2 {
                adaptive_digital: Some(AdaptiveDigital::default()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let stream = StreamConfig::new(SAMPLE_RATE, 1);
        let processing = AudioProcessing::builder().config(config).capture_config(stream).render_config(stream).build();
        let mut engine = Self {
            processing,
            capture_rate: SAMPLE_RATE,
            raw: Vec::new(),
            frame: Vec::with_capacity(FRAME),
            held: None,
            open_for: 0,
            encoder: Encoder::voice()?,
            number: 0,
            sending: false,
            peers: HashMap::new(),
            screen: None,
            mixed: VecDeque::new(),
            muted: false,
            deafened: false,
        };
        engine.set_capture_rate(capture_rate)?;
        Ok(engine)
    }

    /// Call when the microphone changes.
    pub fn set_capture_rate(&mut self, rate: u32) -> Result<()> {
        ensure!(
            (8_000..=384_000).contains(&rate) && rate.is_multiple_of(100),
            "this microphone's sample rate ({rate} Hz) is not supported"
        );
        self.capture_rate = rate;
        self.raw.clear();
        Ok(())
    }

    /// Roughly how long after we play something the microphone hears it.
    pub fn set_echo_delay_ms(&mut self, delay: i32) {
        // Only a hint: the echo canceller measures the delay itself.
        let _ = self.processing.set_stream_delay_ms(delay);
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        if muted {
            self.held = None;
            self.open_for = 0;
        }
    }

    pub fn set_deafened(&mut self, deafened: bool) {
        self.deafened = deafened;
    }

    /// The microphone is gone, so nothing is being said.
    pub(crate) fn stop_capture(&mut self) {
        self.raw.clear();
        self.frame.clear();
        self.held = None;
        self.open_for = 0;
        self.sending = false;
    }

    /// Takes microphone samples and appends the numbered packets to send.
    pub fn capture(&mut self, samples: &[f32], packets: &mut Vec<(u32, Vec<u8>)>) -> Result<()> {
        self.raw.extend_from_slice(samples);
        let block = self.capture_rate as usize / 100;
        let from = StreamConfig::new(self.capture_rate, 1);
        let to = StreamConfig::new(SAMPLE_RATE, 1);
        let mut at = 0;
        while at + block <= self.raw.len() {
            let mut clean = [0.0; BLOCK];
            self.processing.process_capture_f32_with_config(
                &[&self.raw[at..at + block]],
                &from,
                &to,
                &mut [&mut clean],
            )?;
            at += block;
            self.frame.extend_from_slice(&clean);
            if self.frame.len() >= FRAME {
                self.gate(packets)?;
                self.frame.clear();
            }
        }
        self.raw.drain(..at);
        Ok(())
    }

    /// Sends the finished frame if someone is talking into the microphone.
    fn gate(&mut self, packets: &mut Vec<(u32, Vec<u8>)>) -> Result<()> {
        let mut frame = Box::new([0.0; FRAME]);
        frame.copy_from_slice(&self.frame[..FRAME]);
        // Every frame is numbered, sent or not, so listeners can tell a pause
        // from a loss.
        let number = self.number;
        self.number = self.number.wrapping_add(1);
        self.open_for = if level(&frame[..]) > GATE_LEVEL { GATE_HOLD } else { self.open_for.saturating_sub(1) };
        let open = self.open_for > 0 && !self.muted;
        if open {
            // The moment before goes too, so first syllables are not clipped.
            if !self.sending
                && let Some((number, before)) = self.held.take()
            {
                packets.push((number, self.encoder.encode(&before[..])?));
            }
            packets.push((number, self.encoder.encode(&frame[..])?));
        }
        self.sending = open;
        self.held = (!open && !self.muted).then_some((number, frame));
        Ok(())
    }

    /// Takes a packet from someone in the call.
    pub fn receive(&mut self, from: PeerId, number: u32, packet: Vec<u8>) {
        if packet.is_empty() || packet.len() > MAX_PACKET {
            return;
        }
        if !self.peers.contains_key(&from) {
            if self.peers.len() >= MAX_PEERS {
                return;
            }
            let Ok(decoder) = Decoder::voice() else { return };
            self.peers.insert(from, Remote { jitter: Jitter::default(), decoder, speaking: 0 });
        }
        if let Some(remote) = self.peers.get_mut(&from) {
            remote.jitter.push(number, packet);
        }
    }

    /// Takes a packet of the sound of a screen being watched.
    pub fn receive_screen_sound(&mut self, number: u32, packet: Vec<u8>) {
        if packet.is_empty() || packet.len() > MAX_PACKET {
            return;
        }
        if self.screen.is_none() {
            let Ok(decoder) = Decoder::music() else { return };
            self.screen = Some((Jitter::default(), decoder));
        }
        if let Some((jitter, _)) = &mut self.screen {
            jitter.push(number, packet);
        }
    }

    /// Fills `out` (48 kHz stereo, left and right in turn) with everyone mixed together.
    pub fn render(&mut self, out: &mut [f32]) -> Result<()> {
        while self.mixed.len() < out.len() {
            self.mix()?;
        }
        out.iter_mut().for_each(|sample| *sample = self.mixed.pop_front().unwrap_or(0.0));
        Ok(())
    }

    /// Mixes the next 20 ms of everyone's sound.
    fn mix(&mut self) -> Result<()> {
        let mut sum = [0.0; FRAME];
        let mut frame = [0.0; FRAME];
        for remote in self.peers.values_mut() {
            remote.speaking = remote.speaking.saturating_sub(1);
            let decoded = match remote.jitter.pop() {
                Slot::Packet(packet) => remote.decoder.decode(Some(&packet), false, &mut frame),
                Slot::Recover(packet) => remote.decoder.decode(Some(&packet), true, &mut frame),
                Slot::Conceal => remote.decoder.decode(None, false, &mut frame),
                Slot::Silence => continue,
            };
            // A damaged packet is simply not heard.
            if decoded.is_err() {
                continue;
            }
            if level(&frame) > SPEAKING_LEVEL {
                remote.speaking = SPEAKING_HOLD;
            }
            sum.iter_mut().zip(&frame).for_each(|(total, sample)| *total += sample);
        }
        // Voices in the middle, under the screen's sound if one is playing.
        let mut stereo = [0.0; FRAME * 2];
        if let Some((jitter, decoder)) = &mut self.screen {
            let decoded = match jitter.pop() {
                Slot::Packet(packet) => decoder.decode(Some(&packet), false, &mut stereo),
                Slot::Recover(packet) => decoder.decode(Some(&packet), true, &mut stereo),
                Slot::Conceal => decoder.decode(None, false, &mut stereo),
                Slot::Silence => Ok(()),
            };
            if decoded.is_err() {
                stereo = [0.0; FRAME * 2];
            }
        }
        for (pair, voice) in stereo.as_chunks_mut::<2>().0.iter_mut().zip(sum) {
            pair.iter_mut().for_each(|sample| *sample = if self.deafened { 0.0 } else { soften(*sample + voice) });
        }
        // The processing has to hear what we play to take it out of the mic.
        for block in stereo.as_chunks::<{ BLOCK * 2 }>().0 {
            let mut mono = [0.0; BLOCK];
            mono.iter_mut().zip(block.as_chunks::<2>().0).for_each(|(one, [left, right])| *one = (left + right) / 2.0);
            let mut unused = [0.0; BLOCK];
            self.processing.process_render_f32(&[&mono], &mut [&mut unused])?;
        }
        self.mixed.extend(stereo);
        Ok(())
    }

    /// Whether our own voice is being sent right now.
    pub fn talking(&self) -> bool {
        self.sending
    }

    /// Who can be heard right now.
    pub fn speakers(&self) -> BTreeSet<PeerId> {
        self.peers.iter().filter(|(_, remote)| remote.speaking > 0).map(|(id, _)| *id).collect()
    }
}

#[cfg(test)]
mod tests;
