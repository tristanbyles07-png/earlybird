//! One person's side of a call, with no devices, threads or network, so it can
//! be driven step by step.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::f32::consts::TAU;

use anyhow::{Result, ensure};
use sonora::config::{
    AdaptiveDigital, EchoCanceller, GainController2, HighPassFilter, MaxProcessingRate, NoiseSuppression,
    NoiseSuppressionLevel, Pipeline,
};
use sonora::{AudioProcessing, Config, StreamConfig};

use crate::codec::{Decoder, Encoder};
use crate::jitter::{Jitter, MAX_CONCEALED, Slot};
use crate::noise::{Cleaner, Noise};
use crate::{BLOCK, FRAME, MAX_PACKET, PeerId, SAMPLE_RATE};

/// Left to itself, the mic opens above this loudness (about -45 dBFS) after the volume control...
const GATE_LEVEL: f32 = 0.0056;
/// ...and stays open this many frames after it drops (300 ms).
const GATE_HOLD: u32 = 15;
/// Whoever holds a key to talk lets go of it on their last word, so that is still sent (200 ms).
const KEY_HOLD: u32 = 10;
/// Frames from before it opened that are sent too, so first syllables are not clipped. A listener waits for this many
/// and one more before playing, so they cost no delay.
const LEAD_IN: usize = 2;
/// While a sound of our own plays, the microphone may be hearing just that. Those are bass notes, with next to nothing
/// above this pitch (Hz), where speech always has something...
const SPEECH_ABOVE: f32 = 1500.0;
/// ...so there has to be this much up there for the mic to open, by itself and as a share of the whole. The limits come
/// from simulated calls with recorded speech: higher ones cut into words, lower ones let the sounds through.
const SPEECH_LEVEL: f32 = 0.0025;
const SPEECH_SHARE: f32 = 0.02;
/// How many frames after it was mixed the last of our own sound may still reach the microphone (500 ms). Wireless
/// speakers are slow.
const OWN_HOLD: u32 = 25;
/// Loudness that marks someone as speaking, and for how many frames.
const SPEAKING_LEVEL: f32 = 0.01;
const SPEAKING_HOLD: u32 = 10;
/// Most people decoded at once.
const MAX_PEERS: usize = 64;
/// Frames a new encoder for weak connections hears before its packets are used (200 ms), so that changing over to it is
/// not heard.
const WARM: u32 = 10;
/// The loudest anyone can be made: twice as loud as they are sent.
pub const MAX_VOLUME: f32 = 2.0;
/// In decibels, where 0 is as loud as a microphone can be. Nothing is said to be quieter than this.
pub const SILENCE: f32 = -100.0;

/// How long sound takes to come up from nothing, per channel (5 ms).
const FADE_IN: usize = 240;

/// Sound arriving from one place: put in order, decoded, and joined up so that it comes and goes without clicks.
struct Incoming {
    jitter: Jitter,
    decoder: Decoder,
    channels: usize,
    /// How far up it was at the end of the last frame, from 0 to 1.
    volume: f32,
    /// Frames made up in a row.
    made_up: u32,
}

impl Incoming {
    fn new(decoder: Decoder, channels: usize) -> Self {
        Self { jitter: Jitter::default(), decoder, channels, volume: 0.0, made_up: 0 }
    }

    /// Puts the next 20 ms into `out`. False if there is nothing to hear.
    fn next(&mut self, out: &mut [f32]) -> bool {
        let slot = self.jitter.pop();
        self.made_up = if slot == Slot::Conceal { self.made_up + 1 } else { 0 };
        let decoded = match &slot {
            Slot::Packet(packet) => self.decoder.decode(Some(packet), false, out),
            Slot::Recover(packet) => self.decoder.decode(Some(packet), true, out),
            Slot::Conceal => self.decoder.decode(None, false, out),
            Slot::Silence => {
                self.volume = 0.0;
                return false;
            }
        };
        // A damaged packet is simply not heard.
        if decoded.is_err() {
            self.volume = 0.0;
            return false;
        }
        // One made-up frame passes for real. More would drone, so someone cut off has faded out by the last of them.
        let (end, over) = match self.made_up {
            0 | 1 => (1.0, FADE_IN),
            n => (1.0 - n.min(MAX_CONCEALED) as f32 / MAX_CONCEALED as f32, FRAME),
        };
        if (self.volume, end) != (1.0, 1.0) {
            for (n, moment) in out.chunks_exact_mut(self.channels).enumerate() {
                let along = ((n + 1) as f32 / over as f32).min(1.0);
                let volume = self.volume + (end - self.volume) * along;
                moment.iter_mut().for_each(|sample| *sample *= volume);
            }
            self.volume = end;
        }
        true
    }
}

struct Remote {
    sound: Incoming,
    speaking: u32,
    loudness: Loudness,
}

/// How loud we like someone, and how loud they were at the end of the last frame.
#[derive(Clone, Copy)]
struct Loudness {
    wanted: f32,
    now: f32,
}

impl Loudness {
    fn new(wanted: f32) -> Self {
        Self { wanted, now: wanted }
    }

    /// Goes to the loudness wanted within the frame, so that a change does not click.
    fn apply(&mut self, frame: &mut [f32], channels: usize) {
        if (self.now, self.wanted) != (1.0, 1.0) {
            let moments = (frame.len() / channels) as f32;
            for (n, moment) in frame.chunks_exact_mut(channels).enumerate() {
                let volume = self.now + (self.wanted - self.now) * (n + 1) as f32 / moments;
                moment.iter_mut().for_each(|sample| *sample *= volume);
            }
        }
        self.now = self.wanted;
    }
}

/// How loud each person's voice should be here, and the screen being watched. One is as they are sent.
#[derive(Clone, Debug, PartialEq)]
pub struct Volumes {
    pub voices: HashMap<PeerId, f32>,
    pub screen: f32,
}

impl Default for Volumes {
    fn default() -> Self {
        Self { voices: HashMap::new(), screen: 1.0 }
    }
}

impl Volumes {
    fn of(&self, person: &PeerId) -> f32 {
        self.voices.get(person).map_or(1.0, |volume| volume.clamp(0.0, MAX_VOLUME))
    }
}

/// 20 ms of what we say.
pub struct Spoken {
    pub number: u32,
    pub packet: Vec<u8>,
    /// The same for weak connections, while anyone has one.
    pub light: Option<Vec<u8>>,
}

pub struct Engine {
    processing: AudioProcessing,
    noise: Noise,
    /// The network of strong noise cancelling.
    cleaner: Option<Cleaner>,
    /// The volume control, which comes after all that takes something out.
    volume: AudioProcessing,
    capture_rate: u32,
    /// Microphone samples not yet processed, at the microphone's rate.
    raw: Vec<f32>,
    /// Processed samples building up to one frame.
    frame: Vec<f32>,
    /// The sum of the squares of the same samples before the volume control.
    energy: f32,
    /// The loudest frame before the volume control since we were last asked, and how many times louder that makes them.
    loudest: f32,
    gain: f32,
    /// What is quieter than this before the volume control is not sent, if someone has chosen so.
    cut: Option<f32>,
    /// The last frames not sent, in case the next one opens the mic.
    held: VecDeque<(u32, Box<[f32; FRAME]>)>,
    open_for: u32,
    encoder: Encoder,
    /// The encoder for weak connections, and how many frames it has heard.
    light: Option<(Encoder, u32)>,
    number: u32,
    sending: bool,
    peers: HashMap<PeerId, Remote>,
    /// The sound of a screen being watched, kept apart from voices as it is stereo.
    screen: Option<Incoming>,
    screen_loudness: Loudness,
    volumes: Volumes,
    /// Soundboard sounds (stereo) still to be mixed in. They are treated as someone's voice is.
    board: VecDeque<f32>,
    /// Sounds of our own (stereo), such as the one for someone joining, still to be mixed in.
    own: VecDeque<f32>,
    /// For how many more frames the microphone may be hearing one of those, and how many in a row were speech as well.
    own_for: u32,
    speech_for: usize,
    treble: HighPass,
    /// Mixed stereo sound waiting to be played.
    mixed: VecDeque<f32>,
    muted: bool,
    deafened: bool,
    /// Whether the key is held that one holds to talk, if there is one.
    key: Option<bool>,
}

pub(crate) fn level(samples: &[f32]) -> f32 {
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32).sqrt()
}

fn decibels(level: f32) -> f32 {
    (20.0 * level.log10()).max(SILENCE)
}

fn from_decibels(decibels: f32) -> f32 {
    10f32.powf(decibels / 20.0)
}

/// Lets through what is above a pitch, and 24 dB less with each octave below it (a fourth-order Butterworth filter).
struct HighPass {
    stages: [HighPassStage; 2],
}

struct HighPassStage {
    /// How much of the sample now and two before, how much of the one between, and how much of the last two results.
    gains: [f32; 4],
    /// The last two samples, and the last two results.
    before: [f32; 4],
}

impl HighPass {
    fn new(pitch: f32) -> Self {
        let (sin, cos) = (TAU * pitch / SAMPLE_RATE as f32).sin_cos();
        let stage = |sharpness: f32| {
            let alpha = sin / (2.0 * sharpness);
            let gains = [(1.0 + cos) / 2.0, -(1.0 + cos), 2.0 * cos, alpha - 1.0].map(|gain| gain / (1.0 + alpha));
            HighPassStage { gains, before: [0.0; 4] }
        };
        Self { stages: [stage(0.5412), stage(1.3066)] }
    }

    fn run(&mut self, samples: &mut [f32]) {
        for HighPassStage { gains: [outer, middle, last, earlier], before } in &mut self.stages {
            for sample in &mut *samples {
                let [x1, x2, y1, y2] = *before;
                let y = *outer * (*sample + x2) + *middle * x1 + *last * y1 + *earlier * y2;
                *before = [*sample, x1, y, y1];
                *sample = y;
            }
        }
    }
}

/// Mixes a sound into one that is still to be played.
fn add_to(waiting: &mut VecDeque<f32>, sound: &[f32]) {
    if waiting.len() < sound.len() {
        waiting.resize(sound.len(), 0.0);
    }
    waiting.iter_mut().zip(sound).for_each(|(already, sample)| *already += sample);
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

/// Left alone, the processing would drop everything above 16 kHz.
fn full_range() -> Config {
    Config {
        pipeline: Pipeline { maximum_internal_processing_rate: MaxProcessingRate::Rate48kHz, ..Default::default() },
        ..Default::default()
    }
}

/// How much louder the volume control makes someone before it has heard them, in decibels.
const FIRST_GAIN: f32 = 15.0;

/// Makes quiet people louder and loud ones quieter.
fn volume_control() -> Config {
    let adaptive = AdaptiveDigital { initial_gain_db: FIRST_GAIN, ..Default::default() };
    Config {
        gain_controller2: Some(GainController2 { adaptive_digital: Some(adaptive), ..Default::default() }),
        ..full_range()
    }
}

/// The processing of the microphone, but for the network of strong noise cancelling and the volume control.
fn processing_with(noise: Noise) -> Config {
    Config {
        high_pass_filter: Some(HighPassFilter::default()),
        echo_canceller: Some(EchoCanceller::default()),
        noise_suppression: (noise == Noise::Standard)
            .then(|| NoiseSuppression { level: NoiseSuppressionLevel::High, ..Default::default() }),
        ..full_range()
    }
}

fn process_with(config: Config) -> AudioProcessing {
    let stream = StreamConfig::new(SAMPLE_RATE, 1);
    AudioProcessing::builder().config(config).capture_config(stream).render_config(stream).build()
}

impl Engine {
    /// `capture_rate` is the microphone's sample rate. Noise cancelling starts out as `Noise::Standard`.
    pub fn new(capture_rate: u32) -> Result<Self> {
        let noise = Noise::Standard;
        let mut engine = Self {
            processing: process_with(processing_with(noise)),
            noise,
            cleaner: None,
            volume: process_with(volume_control()),
            capture_rate: SAMPLE_RATE,
            raw: Vec::new(),
            frame: Vec::with_capacity(FRAME),
            energy: 0.0,
            loudest: 0.0,
            gain: from_decibels(FIRST_GAIN),
            cut: None,
            held: VecDeque::new(),
            open_for: 0,
            encoder: Encoder::voice()?,
            light: None,
            number: 0,
            sending: false,
            peers: HashMap::new(),
            screen: None,
            screen_loudness: Loudness::new(1.0),
            volumes: Volumes::default(),
            board: VecDeque::new(),
            own: VecDeque::new(),
            own_for: 0,
            speech_for: 0,
            treble: HighPass::new(SPEECH_ABOVE),
            mixed: VecDeque::new(),
            muted: false,
            deafened: false,
            key: None,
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

    /// What to do about noise. `Noise::Strong` takes a moment the first time.
    pub fn set_noise(&mut self, noise: Noise) -> Result<()> {
        if noise == self.noise {
            return Ok(());
        }
        self.cleaner = (noise == Noise::Strong).then(Cleaner::new).transpose()?;
        self.processing.apply_config(processing_with(noise));
        self.noise = noise;
        Ok(())
    }

    pub(crate) fn noise(&self) -> Noise {
        self.noise
    }

    /// What is quieter than this many decibels, once noise is taken out, is not sent. With `None` it is the volume
    /// control that decides: whoever speaks quietly is let through sooner.
    pub fn set_cut(&mut self, cut: Option<f32>) {
        self.cut = cut.map(from_decibels);
    }

    /// Where that is now, either way.
    pub fn cut(&self) -> f32 {
        decibels(self.cut.unwrap_or(GATE_LEVEL / self.gain))
    }

    /// How loud the microphone has been at the most since this was last asked, once noise is taken out. In decibels.
    pub fn take_loudest(&mut self) -> f32 {
        decibels(std::mem::take(&mut self.loudest))
    }

    /// Roughly how long after we play something the microphone hears it.
    pub fn set_echo_delay_ms(&mut self, delay: i32) {
        // Only a hint: the echo canceller measures the delay itself.
        let _ = self.processing.set_stream_delay_ms(delay);
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        if muted {
            self.held.clear();
            self.open_for = 0;
        }
    }

    /// With a key to hold, what the microphone hears is sent while it is held, and never otherwise.
    pub fn set_key(&mut self, held: Option<bool>) {
        self.key = held;
    }

    pub fn set_deafened(&mut self, deafened: bool) {
        self.deafened = deafened;
    }

    /// Whether to encode our voice for weak connections as well.
    pub fn set_light(&mut self, wanted: bool) -> Result<()> {
        if wanted != self.light.is_some() {
            self.light = wanted.then(Encoder::light_voice).transpose()?.map(|encoder| (encoder, 0));
        }
        Ok(())
    }

    pub fn set_volumes(&mut self, volumes: Volumes) {
        for (person, remote) in &mut self.peers {
            remote.loudness.wanted = volumes.of(person);
        }
        self.screen_loudness.wanted = volumes.screen.clamp(0.0, MAX_VOLUME);
        self.volumes = volumes;
    }

    /// The microphone is gone, so nothing is being said.
    pub(crate) fn stop_capture(&mut self) {
        self.raw.clear();
        self.frame.clear();
        self.energy = 0.0;
        self.held.clear();
        self.open_for = 0;
        self.sending = false;
    }

    /// Takes microphone samples and appends the numbered packets to send.
    pub fn capture(&mut self, samples: &[f32], packets: &mut Vec<Spoken>) -> Result<()> {
        // A faulty driver may hand us what is not a number. The processing cannot take that.
        self.raw.extend(samples.iter().map(|sample| if sample.is_finite() { *sample } else { 0.0 }));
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
            if let Some(cleaner) = &mut self.cleaner {
                cleaner.clean(&mut clean);
            }
            self.energy += clean.iter().map(|sample| sample * sample).sum::<f32>();
            let before = clean;
            self.volume.process_capture_f32(&[&before], &mut [&mut clean])?;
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
    fn gate(&mut self, packets: &mut Vec<Spoken>) -> Result<()> {
        let mut frame = Box::new([0.0; FRAME]);
        frame.copy_from_slice(&self.frame[..FRAME]);
        let before = (std::mem::take(&mut self.energy) / FRAME as f32).sqrt();
        self.loudest = self.loudest.max(before);
        // Every frame is numbered, sent or not, so listeners can tell a pause
        // from a loss.
        let number = self.number;
        self.number = self.number.wrapping_add(1);
        let speech = self.is_speech(&frame, before);
        self.open_for = match self.key {
            None if speech => GATE_HOLD,
            Some(true) => KEY_HOLD,
            _ => self.open_for.saturating_sub(1),
        };
        let open = self.open_for > 0 && !self.muted;
        self.sending = open;
        if open {
            self.held.push_back((number, frame));
            while let Some((number, frame)) = self.held.pop_front() {
                packets.push(self.encode(number, &frame[..])?);
            }
        } else if self.key.is_some() {
            // Nothing from before the key was pressed.
            self.held.clear();
        } else if !self.muted {
            if self.held.len() == LEAD_IN {
                self.held.pop_front();
            }
            self.held.push_back((number, frame));
        }
        Ok(())
    }

    fn encode(&mut self, number: u32, frame: &[f32]) -> Result<Spoken> {
        let light = match &mut self.light {
            Some((encoder, heard)) => {
                let packet = encoder.encode(frame)?;
                *heard = heard.saturating_add(1);
                (*heard > WARM).then_some(packet)
            }
            None => None,
        };
        Ok(Spoken { number, packet: self.encoder.encode(frame)?, light })
    }

    /// Whether someone is talking in a frame from the microphone, and it is not just one of our own sounds coming out of
    /// the speakers. `before` is how loud it was before the volume control.
    fn is_speech(&mut self, frame: &[f32; FRAME], before: f32) -> bool {
        // Always run, so that it has settled by the time it matters.
        let mut treble = *frame;
        self.treble.run(&mut treble);
        self.own_for = self.own_for.saturating_sub(1);
        let loudness = level(frame);
        if decibels(before) > SILENCE {
            self.gain = loudness / before;
        }
        let loud = self.cut.map_or(loudness > GATE_LEVEL, |cut| before > cut);
        if self.own_for == 0 {
            return loud;
        }
        let speech = loud && level(&treble) >= SPEECH_LEVEL.max(SPEECH_SHARE * loudness);
        self.speech_for = if speech { self.speech_for + 1 } else { 0 };
        // What is left of an echo can sound like speech, but not for long. Waiting for as many frames as are sent from
        // before the mic opens cuts nothing off.
        speech && (self.open_for > 0 || self.speech_for > LEAD_IN)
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
            let loudness = Loudness::new(self.volumes.of(&from));
            self.peers.insert(from, Remote { sound: Incoming::new(decoder, 1), speaking: 0, loudness });
        }
        if let Some(remote) = self.peers.get_mut(&from) {
            remote.sound.jitter.push(number, packet);
        }
    }

    /// Takes a packet of the sound of a screen being watched.
    pub fn receive_screen_sound(&mut self, number: u32, packet: Vec<u8>) {
        if packet.is_empty() || packet.len() > MAX_PACKET {
            return;
        }
        if self.screen.is_none() {
            let Ok(decoder) = Decoder::music() else { return };
            self.screen = Some(Incoming::new(decoder, 2));
        }
        if let Some(screen) = &mut self.screen {
            screen.jitter.push(number, packet);
        }
    }

    /// Plays a sound of our own (48 kHz stereo) along with everyone. One that is still playing carries on under it.
    pub fn play(&mut self, sound: &[f32]) {
        add_to(&mut self.own, sound);
    }

    /// Plays a soundboard sound (48 kHz stereo). Unlike ours, the others hear it too, so it is kept out of our microphone.
    pub fn play_board(&mut self, sound: &[f32]) {
        add_to(&mut self.board, sound);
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
            if !remote.sound.next(&mut frame) {
                continue;
            }
            if level(&frame) > SPEAKING_LEVEL {
                remote.speaking = SPEAKING_HOLD;
            }
            remote.loudness.apply(&mut frame, 1);
            sum.iter_mut().zip(&frame).for_each(|(total, sample)| *total += sample);
        }
        // Voices in the middle, under the screen's sound if one is playing.
        let mut stereo = [0.0; FRAME * 2];
        if let Some(screen) = &mut self.screen {
            if screen.next(&mut stereo) {
                self.screen_loudness.apply(&mut stereo, 2);
            } else {
                stereo = [0.0; FRAME * 2];
            }
        }
        if !self.own.is_empty() && !self.deafened {
            self.own_for = OWN_HOLD;
        }
        let mut others = [0.0; FRAME];
        for ((pair, voice), others) in stereo.as_chunks_mut::<2>().0.iter_mut().zip(sum).zip(&mut others) {
            for sample in pair {
                let own = self.own.pop_front().unwrap_or(0.0);
                let board = self.board.pop_front().unwrap_or(0.0);
                if self.deafened {
                    *sample = 0.0;
                    continue;
                }
                let theirs = *sample + voice + board;
                *others += soften(theirs) / 2.0;
                *sample = soften(theirs + own);
            }
        }
        // The processing has to hear what we play to take it out of the mic. It does not get to hear our own sounds: given
        // those, it also takes out much of what we say meanwhile, even on headphones. The gate deals with them.
        for block in others.as_chunks::<BLOCK>().0 {
            let mut unused = [0.0; BLOCK];
            self.processing.process_render_f32(&[block], &mut [&mut unused])?;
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
