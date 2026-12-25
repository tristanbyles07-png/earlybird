//! What to do about noise around the microphone, and strong noise cancelling: a neural network that runs on this
//! computer takes out everything that is not a voice.

mod network;
mod weights;

use std::collections::VecDeque;
use std::f32::consts::FRAC_PI_2;
use std::sync::OnceLock;

use anyhow::{Result, anyhow};
use sonora_fft::pffft::{FftType, Pffft, PffftBuffer};

use crate::BLOCK;
use crate::engine::level;
use network::{BANDS, LOW, MOMENTS, Memory, Network};

/// As published. third-party/THIRD_PARTY_NOTICES.md says by whom.
static ARCHIVE: &[u8] = include_bytes!("../assets/DeepFilterNet3_onnx.tar.gz");

/// What to do about noise around the microphone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Noise {
    /// Leave it.
    Off,
    /// Take out what is steady, such as fans, the way browsers do.
    Standard,
    /// Leave only voices.
    #[default]
    Strong,
}

/// Kept for the next call, as are the reasons if it cannot be used.
static NETWORK: OnceLock<Result<Network, String>> = OnceLock::new();

/// Takes a moment the first time.
fn network() -> Result<&'static Network> {
    let load = || Network::load(ARCHIVE).map_err(|error| format!("{error:#}"));
    NETWORK.get_or_init(load).as_ref().map_err(|error| anyhow!("{error}"))
}

/// Makes `Cleaner::new` answer at once from here on.
pub(crate) fn get_ready() {
    let _ = network();
}

pub(crate) fn is_ready() -> bool {
    NETWORK.get().is_some()
}

/// Pitches that sound is taken apart into, from 0 to 24 kHz in steps of 50 Hz.
const PITCHES: usize = BLOCK + 1;
/// How many of them are in each band.
const WIDTHS: [usize; BANDS] =
    [2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 5, 5, 7, 7, 8, 10, 12, 13, 15, 18, 20, 24, 28, 31, 37, 42, 50, 56, 67];
/// How much what is usual changes in 10 ms: it takes about a second to get used to something.
const GETTING_USED: f32 = 0.01;
/// Loudness below which there is nothing to hear (-90 dBFS), and how many blocks of that it takes until nothing else is
/// left in here.
const SILENCE: f32 = 3e-5;
const EMPTY: usize = MOMENTS + 3;
/// How loud voices were when the network was trained, roughly (-26 dBFS). It takes much softer ones for noise, so it gets
/// to see all of them this loud, but made no more than this many times louder.
const ORDINARY: f32 = 0.05;
const MOST: f32 = 100.0;
/// How fast we follow someone who speaks up, and how fast we forget how loud they were (1 dB in a second).
const SPEAKS_UP: f32 = 0.1;
const FORGETS: f32 = 0.99885;

/// How loud each pitch is and where in its wave, as complex numbers.
type Spectrum = [[f32; 2]; PITCHES];

/// Takes everything but voices out of what one microphone hears. What comes out is 30 ms late: a piece of sound is
/// looked at along with the one before it, and the network wants to know what follows.
pub(crate) struct Cleaner {
    network: &'static Network,
    memory: Memory,
    transform: Transform,
    /// The last moments, the oldest first.
    heard: VecDeque<Box<Spectrum>>,
    /// How loud each band usually is, in dB, and each low pitch.
    usual_bands: [f32; BANDS],
    usual_low: [f32; LOW],
    /// How loud it lately was, or 0 if there was nothing to hear yet.
    loud: f32,
    silent: usize,
}

impl Cleaner {
    pub fn new() -> Result<Self> {
        // What was usual at the start when the network was trained.
        let between = |from: f32, to: f32, n: usize, count: usize| from + (to - from) * n as f32 / (count - 1) as f32;
        Ok(Self {
            network: network()?,
            memory: Memory::default(),
            transform: Transform::new(),
            heard: vec![Box::new([[0.0; 2]; PITCHES]); MOMENTS].into(),
            usual_bands: std::array::from_fn(|n| between(-60.0, -90.0, n, BANDS)),
            usual_low: std::array::from_fn(|n| between(0.001, 0.0001, n, LOW)),
            loud: 0.0,
            silent: 0,
        })
    }

    pub fn clean(&mut self, sound: &mut [f32; BLOCK]) {
        let loud = level(sound);
        self.silent = if loud < SILENCE { self.silent + 1 } else { 0 };
        if self.silent > EMPTY {
            sound.fill(0.0);
            return;
        }
        if self.loud == 0.0 && loud > 0.0 {
            // What the network takes for usual at first is meant for a voice of ordinary loudness.
            self.loud = loud;
            let louder = (ORDINARY / loud).min(MOST);
            self.usual_bands.iter_mut().for_each(|usual| *usual -= 20.0 * louder.log10());
            self.usual_low.iter_mut().for_each(|usual| *usual /= louder);
        }
        self.loud = (self.loud * FORGETS).max(self.loud + (loud - self.loud) * SPEAKS_UP);
        let louder = (ORDINARY / self.loud).min(MOST);
        let spectrum = self.transform.apart(sound);
        let bands = self.compare_bands(&spectrum, louder);
        let low = self.compare_low(&spectrum, louder);
        self.heard.pop_front();
        self.heard.push_back(spectrum);

        let voice = self.network.hear(bands, &low, &mut self.memory);
        let mut clean = self.heard[MOMENTS / 2].clone();
        let mut rest = &mut clean[..];
        for (gain, width) in voice.bands.iter().zip(WIDTHS) {
            let (pitches, others) = rest.split_at_mut(width);
            pitches.as_flattened_mut().iter_mut().for_each(|part| *part *= gain);
            rest = others;
        }
        for (pitch, parts) in voice.low.iter().enumerate() {
            let heard = self.heard.iter().map(|moment| moment[pitch]);
            clean[pitch] = heard.zip(parts).fold([0.0; 2], |[real, imaginary], ([a, b], [c, d])| {
                [real + a * c - b * d, imaginary + a * d + b * c]
            });
        }
        self.transform.together(&clean, sound);
    }

    /// How much louder than usual each band is.
    fn compare_bands(&mut self, spectrum: &Spectrum, louder: f32) -> [f32; BANDS] {
        let mut rest = &spectrum[..];
        std::array::from_fn(|band| {
            let (pitches, others) = rest.split_at(WIDTHS[band]);
            rest = others;
            let power = pitches.as_flattened().iter().map(|part| part * part).sum::<f32>() / WIDTHS[band] as f32;
            let loud = (power + 1e-10 / (louder * louder)).log10() * 10.0;
            let usual = &mut self.usual_bands[band];
            *usual = loud * GETTING_USED + *usual * (1.0 - GETTING_USED);
            (loud - *usual) / 40.0
        })
    }

    /// The low pitches, made more equally loud.
    fn compare_low(&mut self, spectrum: &Spectrum, louder: f32) -> [[f32; 2]; LOW] {
        std::array::from_fn(|pitch| {
            let [real, imaginary] = spectrum[pitch];
            let usual = &mut self.usual_low[pitch];
            *usual = real.hypot(imaginary) * GETTING_USED + *usual * (1.0 - GETTING_USED);
            [real, imaginary].map(|part| part * (louder / *usual).sqrt())
        })
    }
}

/// Takes sound apart into its pitches, and puts it together again.
struct Transform {
    fourier: Pffft,
    sound: PffftBuffer,
    pitches: PffftBuffer,
    /// Fades each piece in and out, so that one goes over into the next.
    fade: [f32; 2 * BLOCK],
    /// The sound before, and the end of what was put together, which the next is added to.
    before: [f32; BLOCK],
    end: [f32; BLOCK],
}

impl Transform {
    fn new() -> Self {
        let fourier = Pffft::new(2 * BLOCK, FftType::Real);
        let (sound, pitches) = (fourier.create_buffer(), fourier.create_buffer());
        let fade = |n: usize| (FRAC_PI_2 * (FRAC_PI_2 * (n as f32 + 0.5) / BLOCK as f32).sin().powi(2)).sin();
        let fade = std::array::from_fn(fade);
        Self { fourier, sound, pitches, fade, before: [0.0; BLOCK], end: [0.0; BLOCK] }
    }

    fn apart(&mut self, sound: &[f32; BLOCK]) -> Box<Spectrum> {
        let both = self.before.iter().chain(sound).zip(&self.fade);
        self.sound.as_mut_slice().iter_mut().zip(both).for_each(|(to, (sample, fade))| *to = sample * fade);
        self.before = *sound;
        self.fourier.forward(&self.sound, &mut self.pitches, true);
        // The lowest and the highest come first, and are not complex.
        let (ends, between) = self.pitches.as_slice().split_at(2);
        let mut spectrum = Box::new([[0.0; 2]; PITCHES]);
        spectrum[1..BLOCK].copy_from_slice(between.as_chunks().0);
        (spectrum[0][0], spectrum[BLOCK][0]) = (ends[0], ends[1]);
        spectrum.as_flattened_mut().iter_mut().for_each(|part| *part /= (2 * BLOCK) as f32);
        spectrum
    }

    fn together(&mut self, spectrum: &Spectrum, sound: &mut [f32; BLOCK]) {
        let (ends, between) = self.pitches.as_mut_slice().split_at_mut(2);
        between.copy_from_slice(spectrum[1..BLOCK].as_flattened());
        ends.copy_from_slice(&[spectrum[0][0], spectrum[BLOCK][0]]);
        self.fourier.backward(&self.pitches, &mut self.sound, true);
        let mut faded = self.sound.as_slice().iter().zip(&self.fade).map(|(sample, fade)| sample * fade);
        for (sample, end) in sound.iter_mut().zip(&mut self.end) {
            *sample = *end + faded.next().unwrap_or(0.0);
        }
        self.end.iter_mut().zip(faded).for_each(|(end, sample)| *end = sample);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SAMPLE_RATE;
    use crate::synth::voice;

    const SECOND: usize = SAMPLE_RATE as usize;
    /// How much later sound comes out.
    const LATE: usize = 3 * BLOCK;

    /// What is left of a sound.
    fn cleaned(cleaner: &mut Cleaner, sound: &[f32]) -> Vec<f32> {
        let clean = |block: &[f32; BLOCK]| {
            let mut block = *block;
            cleaner.clean(&mut block);
            block
        };
        sound.as_chunks::<BLOCK>().0.iter().flat_map(clean).collect()
    }

    fn talking(seconds: usize, loudness: f32) -> Vec<f32> {
        (0..seconds * SECOND).map(|n| voice(n, SAMPLE_RATE) * loudness).collect()
    }

    /// Hiss, and a keyboard: about eight clicks in a second.
    fn din(seconds: usize) -> Vec<f32> {
        let mut dice = 1u32;
        let mut noise = move || {
            dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (dice >> 8) as f32 / (1 << 23) as f32 - 1.0
        };
        let click = |n: usize| (-((n % (SECOND / 8)) as f32) / 60.0).exp();
        (0..seconds * SECOND).map(|n| noise() * (0.005 + 0.3 * click(n))).collect()
    }

    /// The size of a sound against that of the mistake in what was heard of it, in dB.
    fn closeness(said: &[f32], heard: &[f32]) -> f32 {
        let mistake: Vec<f32> = said.iter().zip(heard).map(|(said, heard)| heard - said).collect();
        20.0 * (level(said) / level(&mistake)).log10()
    }

    #[test]
    fn voices_stay_and_all_else_goes() {
        let mut cleaner = Cleaner::new().unwrap();
        let (said, din) = (talking(4, 0.5), din(8));
        let both: Vec<f32> =
            din.iter().zip(said.iter().chain(&[0.0; 4 * SECOND])).map(|(din, said)| din + said).collect();
        let heard = cleaned(&mut cleaner, &both);
        // The first second is for getting used to it, and so is the one after the voice.
        let talking = SECOND..4 * SECOND - LATE;
        let voice = closeness(&said[talking.clone()], &heard[talking.start + LATE..talking.end + LATE]);
        let before = closeness(&said[talking.clone()], &both[talking]);
        let left = level(&heard[5 * SECOND..]) / level(&din[5 * SECOND..]);
        println!("the voice: {before:.1} dB before, {voice:.1} dB after; {:.1} dB of the noise", 20.0 * left.log10());
        assert!(voice > before + 5.0, "the voice was {before} dB above the noise, and is {voice} dB");
        assert!(left < 0.01, "{left} of the noise is left");
    }

    /// The network alone would take a voice from a microphone that is turned down for noise, and leave nothing of it.
    #[test]
    fn soft_and_loud_voices_stay_alike() {
        for loudness in [0.003, 0.03, 0.3, 2.0] {
            let said = talking(3, loudness);
            let heard = cleaned(&mut Cleaner::new().unwrap(), &said);
            let close = closeness(&said[SECOND..3 * SECOND - LATE], &heard[SECOND + LATE..]);
            println!("{loudness}: {close:.1} dB");
            assert!(close > 25.0, "at {loudness} only {close} dB");
        }
    }

    #[test]
    fn someone_who_leans_back_and_forth_is_heard() {
        let (near, far) = (talking(3, 0.5), talking(3, 0.05));
        let said = [&near[..], &far, &near].concat();
        let heard = cleaned(&mut Cleaner::new().unwrap(), &said);
        for second in 1..8 {
            let moment = second * SECOND..(second + 1) * SECOND;
            let close = closeness(&said[moment.clone()], &heard[moment.start + LATE..moment.end + LATE]);
            println!("second {second}: {close:.1} dB");
            assert!(close > 20.0, "in second {second} only {close} dB");
        }
    }

    #[test]
    fn silence_stays_silent_and_ends_without_a_click() {
        let mut cleaner = Cleaner::new().unwrap();
        assert!(cleaned(&mut cleaner, &[0.0; SECOND]).iter().all(|sample| *sample == 0.0));
        let said = talking(1, 0.5);
        cleaned(&mut cleaner, &said);
        let after = cleaned(&mut cleaner, &[0.0; SECOND]);
        assert!(after[(EMPTY + 1) * BLOCK..].iter().all(|sample| *sample == 0.0));
        // The end of the sound comes out before that.
        let jump = |sound: &[f32]| sound.windows(2).fold(0.0f32, |most, pair| most.max((pair[1] - pair[0]).abs()));
        let again = cleaned(&mut cleaner, &said);
        assert!(jump(&after) < 0.01, "clicks: {}", jump(&after));
        assert!(jump(&again) < jump(&said) * 1.5, "clicks: {} in a voice with {}", jump(&again), jump(&said));
    }
}
